//! Cross-platform PTY terminal wrapper (`megacook run <agent> [args...]`) and opt-in shell shims.
//!
//! Architecture & privacy invariants:
//! - Runs ONLY the explicitly wrapped CLI agent inside a pseudo-terminal (`portable-pty`:
//!   Unix `openpty` on Linux/macOS, ConPTY on Windows). No system-wide keyboard hook or keylogger.
//! - Tracks the terminal screen in memory with `vt100` plus an in-memory input buffer cross-check
//!   for that wrapped child only. Never logs or persists keystrokes to disk.
//! - Streams extracted drafts to the running megacook GUI over authenticated local IPC on a
//!   debounced background thread so terminal output never stalls.
//! - Only intercepts unmodified `Tab` (raw `0x09`, Kitty `CSI 9 u`, xterm `CSI 27;1;9~`) when a
//!   suggestion is visibly shown (either by the GUI overlay or by the standalone in-terminal hint),
//!   the caret is at end-of-line, no bracketed paste is active, and no slash/file completion menu
//!   is open. Otherwise `Tab` passes through untouched.
//! - Exposes an authenticated per-session callback so clicking Replace or pressing Ctrl+Alt+Enter
//!   in the GUI overlay applies the replacement directly into the wrapped child PTY.
//! - Sanitizes all injected text (no control chars or newlines), counts Backspaces by Unicode
//!   grapheme cluster, and wraps replacements in bracketed paste when the child enabled `?2004h`.

use crate::analyzer::analyze_offline;
use crate::context::ipc::{
    PtyApplyReplacement, PtyDraftMessage, PtySuggestionReply, ping_running_instance,
    query_pty_suggestion, send_pty_draft, start_pty_callback_server,
};
use crate::vocab::VocabStore;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, size as terminal_size};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::collections::HashSet;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use unicode_segmentation::UnicodeSegmentation;

/// CLI agent binaries supported by `megacook run` and optional `megacook shim`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliAgentSpec {
    pub agent_id: &'static str,
    pub default_bin: &'static str,
    pub aliases: &'static [&'static str],
    pub shim_names: &'static [&'static str],
}

pub const CLI_AGENT_SPECS: &[CliAgentSpec] = &[
    CliAgentSpec {
        agent_id: "codex",
        default_bin: "codex",
        aliases: &["codex"],
        shim_names: &["codex"],
    },
    CliAgentSpec {
        agent_id: "cursor",
        default_bin: "cursor-agent",
        aliases: &["cursor", "cursor-agent", "agent"],
        shim_names: &["cursor-agent"],
    },
    CliAgentSpec {
        agent_id: "grok-build",
        default_bin: "grok",
        aliases: &["grok", "grok-build"],
        shim_names: &["grok"],
    },
    CliAgentSpec {
        agent_id: "antigravity",
        default_bin: "agy",
        aliases: &["agy", "antigravity"],
        shim_names: &["agy"],
    },
    CliAgentSpec {
        agent_id: "opencode",
        default_bin: "opencode",
        aliases: &["opencode"],
        shim_names: &["opencode"],
    },
];

/// Subcommands and flags that indicate non-interactive CLI invocations where megacook should
/// exec the real binary directly without PTY wrapping.
const NON_INTERACTIVE_SUBCOMMANDS: &[&str] = &[
    "exec",
    "run",
    "mcp",
    "login",
    "logout",
    "auth",
    "config",
    "version",
    "help",
    "completion",
    "completions",
    "update",
    "upgrade",
    "doctor",
    "models",
    "serve",
    "server",
    "export",
    "import",
    "stats",
    "whoami",
];

const NON_INTERACTIVE_FLAGS: &[&str] = &[
    "--version",
    "-V",
    "--help",
    "-h",
    "--print",
    "-p",
    "--json",
    "--headless",
    "--non-interactive",
    "--quiet",
    "-q",
];

const PLACEHOLDER_PREFIXES: &[&str] = &[
    "ask anything",
    "type a message",
    "ask codex",
    "ask cursor",
    "ask grok",
    "plan, search, build",
    "send a message",
    "enter a prompt",
    "write a prompt",
    "describe a task",
    "what would you like",
];

pub fn lookup_cli_agent(name: &str) -> Option<CliAgentSpec> {
    let lower = name.trim().to_ascii_lowercase();
    CLI_AGENT_SPECS
        .iter()
        .copied()
        .find(|spec| spec.aliases.iter().any(|a| *a == lower))
}

/// Returns true when the CLI arguments indicate a non-interactive command that should bypass
/// PTY wrapping and exec the real binary directly.
pub fn is_non_interactive_invocation(args: &[String]) -> bool {
    if let Some(first) = args.first() {
        let lower = first.to_ascii_lowercase();
        if NON_INTERACTIVE_SUBCOMMANDS.contains(&lower.as_str()) {
            return true;
        }
    }
    args.iter().any(|arg| {
        NON_INTERACTIVE_FLAGS.contains(&arg.as_str())
            || arg.starts_with("--output-format")
            || arg.starts_with("--print=")
    })
}

pub fn shims_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("megacook").join("shims")
}

/// Resolve the real executable on PATH, skipping megacook's own shims directory.
/// On Windows, honors PATHEXT (.exe, .cmd, .bat, .com).
pub fn resolve_real_binary(bin_name: &str) -> Option<PathBuf> {
    let direct = Path::new(bin_name);
    if direct.components().count() > 1 {
        return direct.exists().then(|| direct.to_path_buf());
    }
    let shim_dir = shims_dir();
    let shim_canon = std::fs::canonicalize(&shim_dir).unwrap_or(shim_dir);
    let path_var = std::env::var_os("PATH")?;

    #[cfg(windows)]
    let exts: Vec<String> = {
        let has_ext = Path::new(bin_name).extension().is_some();
        if has_ext {
            vec![String::new()]
        } else {
            let pathext = std::env::var("PATHEXT")
                .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
            let mut list: Vec<String> = pathext
                .split(';')
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_ascii_lowercase())
                .collect();
            if list.is_empty() {
                list = vec![".exe".into(), ".cmd".into(), ".bat".into(), ".com".into()];
            }
            list.push(String::new());
            list
        }
    };

    for dir in std::env::split_paths(&path_var) {
        let dir_canon = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if dir_canon == shim_canon {
            continue;
        }
        #[cfg(windows)]
        {
            for ext in &exts {
                let candidate = dir.join(format!("{bin_name}{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let candidate = dir.join(bin_name);
            if candidate.is_file() && is_executable_unix(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable_unix(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_windows_batch_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
        .unwrap_or(false)
}

/// Execute the real binary directly without PTY wrapping (used for non-TTY, non-interactive
/// subcommands, and nested shim calls).
fn exec_real_binary_direct(real_bin: &Path, args: &[String]) -> Result<i32, String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(real_bin).args(args).exec();
        Err(format!("Failed to exec {}: {err}", real_bin.display()))
    }
    #[cfg(windows)]
    {
        let mut cmd = if is_windows_batch_script(real_bin) {
            let mut c = std::process::Command::new("cmd.exe");
            c.arg("/C").arg(real_bin).args(args);
            c
        } else {
            let mut c = std::process::Command::new(real_bin);
            c.args(args);
            c
        };
        let status = cmd
            .status()
            .map_err(|e| format!("Failed to run {}: {e}", real_bin.display()))?;
        Ok(status.code().unwrap_or(1))
    }
}

/// Extracted prompt draft from a VT100 screen + in-memory input cross-check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedPrompt {
    pub text: String,
    pub caret_at_end: bool,
    pub completion_menu_open: bool,
}

fn is_box_border_char(c: char) -> bool {
    matches!(
        c,
        '│' | '┃'
            | '║'
            | '┆'
            | '┇'
            | '┊'
            | '┋'
            | '╭'
            | '╮'
            | '╰'
            | '╯'
            | '┌'
            | '┐'
            | '└'
            | '┘'
            | '├'
            | '┤'
            | '┬'
            | '┴'
            | '┼'
            | '─'
            | '━'
            | '═'
            | '▀'
            | '▄'
            | '╹'
            | '╻'
            | '▏'
            | '▎'
            | '▍'
            | '▌'
            | '▋'
            | '▊'
            | '▉'
            | '█'
    )
}

fn is_horizontal_rule_row(row: &str) -> bool {
    let trimmed = row.trim();
    if trimmed.is_empty() {
        return false;
    }
    let rule_chars = trimmed
        .chars()
        .filter(|c| is_box_border_char(*c) || c.is_whitespace())
        .count();
    let total = trimmed.chars().count();
    rule_chars == total
}

/// Metadata/status lines that appear inside agent composer boxes (e.g. OpenCode's
/// `Build · Big Pickle OpenCode`, Codex's model/context footer) and must not be merged into the prompt.
fn is_composer_metadata_line(clean: &str) -> bool {
    let lower = clean.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.contains(" · ")
        && (lower.starts_with("build ")
            || lower.starts_with("plan ")
            || lower.starts_with("agent ")
            || lower.contains("opencode")
            || lower.contains("claude")
            || lower.contains("gpt-")
            || lower.contains("grok"))
    {
        return true;
    }
    if lower.contains("tab agents")
        || lower.contains("ctrl+p commands")
        || lower.contains("? for shortcuts")
        || lower.contains("ctrl+c to exit")
        || lower.contains("ctrl+q  quit")
    {
        return true;
    }
    false
}

fn is_placeholder_text(clean: &str) -> bool {
    let lower = clean.trim().to_ascii_lowercase();
    PLACEHOLDER_PREFIXES.iter().any(|p| lower.starts_with(p))
}

/// Strip left/right box borders and trailing right-aligned UI hints (separated by >= 4 spaces).
fn strip_row_chrome(raw: &str) -> (String, usize) {
    // Strip leading whitespace + optional single vertical box border + padding.
    let mut left_chars = 0usize;
    let mut slice = raw;

    // Count leading spaces
    let lead_ws = slice.len() - slice.trim_start_matches(' ').len();
    left_chars += lead_ws;
    slice = &slice[lead_ws..];

    // Optional left vertical bar (e.g. OpenCode `┃`, boxed TUIs `│`, `║`, `▌`)
    if let Some(first) = slice.chars().next()
        && is_box_border_char(first)
    {
        left_chars += 1;
        slice = &slice[first.len_utf8()..];
    }

    // Strip right-side box border(s) and trailing spaces
    let mut right_trimmed = slice.trim_end();
    while let Some(last) = right_trimmed.chars().last() {
        if is_box_border_char(last) {
            right_trimmed = right_trimmed[..right_trimmed.len() - last.len_utf8()].trim_end();
        } else {
            break;
        }
    }

    // Strip right-aligned hints separated by >= 4 spaces (e.g., "my prompt      ⏎ send  tab")
    if let Some(gap_idx) = right_trimmed.find("    ") {
        let before = right_trimmed[..gap_idx].trim_end();
        let after = right_trimmed[gap_idx..].trim();
        if !before.is_empty() && !after.is_empty() {
            right_trimmed = before;
        }
    }

    // Strip leading spaces after left border
    let inner_ws = right_trimmed.len() - right_trimmed.trim_start_matches(' ').len();
    left_chars += inner_ws;
    let inner = &right_trimmed[inner_ws..];

    (inner.to_string(), left_chars)
}

fn strip_prompt_prefix(line: &str) -> (&str, usize) {
    for prefix in [">>> ", "› ", "❯ ", "» ", "> ", "$ ", "λ "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return (rest, prefix.chars().count());
        }
    }
    for prefix in ["›", "❯", "»", ">"] {
        if line == prefix {
            return ("", prefix.chars().count());
        }
    }
    (line, 0)
}

fn screen_row_string(screen: &vt100::Screen, row: u16, cols: u16) -> String {
    let mut out = String::with_capacity(cols as usize);
    for col in 0..cols {
        if let Some(cell) = screen.cell(row, col) {
            let s = cell.contents();
            if s.is_empty() {
                out.push(' ');
            } else {
                out.push_str(&s);
            }
        } else {
            out.push(' ');
        }
    }
    out
}

/// Find a reverse-video/block fake cursor cell when the TUI hides the hardware cursor.
fn find_inverse_cursor(screen: &vt100::Screen, rows: u16, cols: u16) -> Option<(u16, u16)> {
    // Search bottom-up since interactive composers live in the lower half of the screen.
    for r in (0..rows).rev() {
        let mut inv_cols = Vec::new();
        for c in 0..cols {
            if let Some(cell) = screen.cell(r, c)
                && cell.inverse()
            {
                inv_cols.push(c);
            }
        }
        // A fake cursor is typically 1-2 cells wide (unlike a full-row highlighted menu bar).
        if !inv_cols.is_empty() && inv_cols.len() <= 2 {
            return Some((r, inv_cols[0]));
        }
    }
    None
}

/// Detect whether the TUI is currently displaying a slash-command or file-completion menu
/// (e.g. OpenCode's `┃ /agents  Switch agent ┃` popup or a `/cmd` / `@file` prefix).
pub fn is_completion_menu_active(screen: &vt100::Screen, draft: &str) -> bool {
    let trimmed = draft.trim();
    if trimmed.starts_with('/') && !trimmed.contains(' ') {
        return true;
    }
    if let Some(last_tok) = trimmed.split_whitespace().last()
        && (last_tok.starts_with('/') || last_tok.starts_with('@'))
    {
        return true;
    }

    let (rows, cols) = screen.size();
    let mut slash_menu_rows = 0usize;
    for r in 0..rows {
        let raw = screen_row_string(screen, r, cols);
        let (clean, _) = strip_row_chrome(&raw);
        // Popup menu rows like "/agents     Switch agent" or "/connect    Connect provider"
        if clean.starts_with('/') && clean.contains("  ") {
            slash_menu_rows += 1;
            if slash_menu_rows >= 2 {
                return true;
            }
        }
    }
    false
}

/// Extract the active prompt text from a rendered VT100 screen, handling:
/// - Borderless, left-bar (`┃`), and boxed (`│ ... │`) composers
/// - Wrapped & multi-line prompts
/// - Right-aligned hints and composer metadata footers
/// - Hidden hardware cursors (via fake-cursor detection and in-memory input cross-check)
/// - Placeholder text and slash/file completion popups
pub fn extract_prompt_from_screen(
    screen: &vt100::Screen,
    input_hint: Option<&str>,
) -> ExtractedPrompt {
    let (rows, cols) = screen.size();
    if rows == 0 || cols == 0 {
        return ExtractedPrompt {
            text: String::new(),
            caret_at_end: true,
            completion_menu_open: false,
        };
    }

    // 1. Determine the active cursor row/col:
    //    - If hardware cursor is visible and on a non-rule row, use it.
    //    - If hardware cursor is hidden, check for a 1-2 cell inverse fake cursor, OR
    //      match the in-memory input buffer against screen rows bottom-up.
    let (hw_row, hw_col) = screen.cursor_position();
    let mut active_row = hw_row.min(rows - 1);
    let mut active_col = hw_col.min(cols);
    let mut cursor_known = !screen.hide_cursor();

    if screen.hide_cursor() {
        if let Some((ir, ic)) = find_inverse_cursor(screen, rows, cols) {
            active_row = ir;
            active_col = ic;
            cursor_known = true;
        } else if let Some(hint) = input_hint
            && !hint.trim().is_empty()
        {
            let tail: String = hint
                .chars()
                .rev()
                .take(24)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            for r in (0..rows).rev() {
                let raw = screen_row_string(screen, r, cols);
                let (clean, _) = strip_row_chrome(&raw);
                if !clean.is_empty()
                    && !is_composer_metadata_line(&clean)
                    && (clean.contains(&tail) || hint.ends_with(clean.as_str()))
                {
                    active_row = r;
                    active_col = cols;
                    cursor_known = false;
                    break;
                }
            }
        }
    }

    // Read active row and check if it's a valid input row.
    let active_raw = screen_row_string(screen, active_row, cols);
    let (active_clean, active_left_cols) = strip_row_chrome(&active_raw);
    if active_clean.is_empty()
        || is_horizontal_rule_row(&active_raw)
        || is_composer_metadata_line(&active_clean)
        || is_placeholder_text(&active_clean)
    {
        let menu = is_completion_menu_active(screen, "");
        return ExtractedPrompt {
            text: String::new(),
            caret_at_end: true,
            completion_menu_open: menu,
        };
    }

    // 2. Collect contiguous wrapped/multiline prompt rows sharing the same input box
    //    (same left-border / indent column within +-2 cells), scanning upward and downward.
    let mut top_row = active_row;
    while top_row > 0 {
        // Stop upward scan if current top_row already starts with an explicit prompt prefix.
        let cur_raw = screen_row_string(screen, top_row, cols);
        let (cur_clean, _) = strip_row_chrome(&cur_raw);
        if strip_prompt_prefix(&cur_clean).1 > 0 {
            break;
        }
        let prev = top_row - 1;
        let prev_raw = screen_row_string(screen, prev, cols);
        if is_horizontal_rule_row(&prev_raw) {
            break;
        }
        let (prev_clean, prev_left) = strip_row_chrome(&prev_raw);
        if prev_clean.is_empty()
            || is_composer_metadata_line(&prev_clean)
            || is_placeholder_text(&prev_clean)
        {
            break;
        }
        // Must share roughly the same left column (same composer box)
        if prev_left.abs_diff(active_left_cols) > 3 {
            break;
        }
        // Don't swallow a slash-command popup menu above the composer
        if prev_clean.starts_with('/') && prev_clean.contains("  ") {
            break;
        }
        top_row = prev;
        if active_row - top_row >= 6 {
            break;
        }
    }

    let mut bottom_row = active_row;
    while bottom_row + 1 < rows {
        let next = bottom_row + 1;
        let next_raw = screen_row_string(screen, next, cols);
        if is_horizontal_rule_row(&next_raw) {
            break;
        }
        let (next_clean, next_left) = strip_row_chrome(&next_raw);
        if next_clean.is_empty()
            || is_composer_metadata_line(&next_clean)
            || is_placeholder_text(&next_clean)
            || strip_prompt_prefix(&next_clean).1 > 0
        {
            break;
        }
        if next_left.abs_diff(active_left_cols) > 3 {
            break;
        }
        bottom_row = next;
        if bottom_row - top_row >= 8 {
            break;
        }
    }

    // 3. Join the collected rows cleanly, stripping the prompt prefix from the first row.
    let mut joined = String::new();
    let mut last_row_content_end_col = 0usize;
    for r in top_row..=bottom_row {
        let raw = screen_row_string(screen, r, cols);
        let (clean, left_cols) = strip_row_chrome(&raw);
        let (body, prefix_cols) = if r == top_row {
            strip_prompt_prefix(&clean)
        } else {
            (clean.as_str(), 0)
        };
        if r == bottom_row {
            last_row_content_end_col = left_cols + prefix_cols + body.chars().count();
        }
        if !body.is_empty() {
            if !joined.is_empty() && !joined.ends_with(' ') && !body.starts_with(' ') {
                joined.push(' ');
            }
            joined.push_str(body);
        }
    }

    // 4. Reconcile with in-memory input buffer if available:
    //    - If the screen text is a suffix of the input buffer (horizontal scroll) or matches
    //      closely, keep the more complete text.
    let final_text = if let Some(hint) = input_hint
        && !hint.is_empty()
        && !joined.is_empty()
    {
        if hint.ends_with(&joined) && hint.len() > joined.len() {
            hint.to_string()
        } else {
            joined
        }
    } else {
        joined
    };

    let caret_at_end = if cursor_known {
        active_row == bottom_row && (active_col as usize) + 1 >= last_row_content_end_col
    } else {
        true
    };

    let completion_menu_open = is_completion_menu_active(screen, &final_text);

    ExtractedPrompt {
        text: final_text,
        caret_at_end,
        completion_menu_open,
    }
}

/// Strictly in-memory mirror of bytes forwarded to the wrapped child PTY, used ONLY as a
/// cross-check for screen prompt extraction (e.g. when a TUI hides the hardware cursor or
/// scrolls horizontally). Never persisted or logged.
#[derive(Default, Debug)]
pub struct PtyInputBuffer {
    buf: String,
    cursor_at_end: bool,
}

impl PtyInputBuffer {
    pub fn new() -> Self {
        Self {
            buf: String::new(),
            cursor_at_end: true,
        }
    }

    pub fn text(&self) -> &str {
        &self.buf
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.cursor_at_end = true;
    }

    pub fn apply_replacement(&mut self, tail_graphemes_deleted: usize, replacement: &str) {
        let mut graphemes: Vec<&str> = self.buf.graphemes(true).collect();
        let keep = graphemes.len().saturating_sub(tail_graphemes_deleted);
        graphemes.truncate(keep);
        let mut next = graphemes.concat();
        next.push_str(replacement);
        self.buf = next;
        self.cursor_at_end = true;
    }

    pub fn feed_forwarded_bytes(&mut self, bytes: &[u8]) {
        // Ignore pure escape sequences (arrows, CSI, etc.) except cursor-movement detection.
        if bytes.starts_with(b"\x1b") {
            if bytes == b"\x1b[D" || bytes == b"\x1b[H" || bytes == b"\x1bOH" {
                self.cursor_at_end = false;
            } else if bytes == b"\x1b[F" || bytes == b"\x1bOF" {
                self.cursor_at_end = true;
            }
            return;
        }
        let s = String::from_utf8_lossy(bytes);
        for ch in s.chars() {
            match ch {
                '\r' | '\n' | '\x03' | '\x04' | '\x15' => {
                    self.clear();
                }
                '\x7f' | '\x08' => {
                    if self.cursor_at_end {
                        let mut g: Vec<&str> = self.buf.graphemes(true).collect();
                        g.pop();
                        self.buf = g.concat();
                    }
                }
                '\x17' => {
                    // Ctrl+W: delete last word
                    if self.cursor_at_end {
                        let trimmed = self.buf.trim_end();
                        if let Some(pos) = trimmed.rfind(char::is_whitespace) {
                            self.buf.truncate(pos + 1);
                        } else {
                            self.buf.clear();
                        }
                    }
                }
                c if !c.is_control() && self.cursor_at_end && self.buf.len() < 8192 => {
                    self.buf.push(c);
                }
                _ => {}
            }
        }
    }
}

/// Sanitize replacement text before injecting into a child PTY: strip ALL control characters
/// (including `\r`, `\n`, `\x1b`, `\x03`, `\x04`, `\x00`) so injected bytes can never
/// submit the prompt or emit escape sequences.
pub fn sanitize_pty_replacement(text: &str) -> Result<String, String> {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    if clean.is_empty() {
        return Err("Replacement text is empty after stripping control characters.".to_string());
    }
    Ok(clean)
}

/// Build the exact byte sequence to send into the child PTY to replace `start..end` of `draft`
/// with `replacement`, assuming the caret is at the end of `draft`:
/// - Uses Unicode grapheme cluster count for Backspaces (`0x7f`).
/// - Strips all control characters from injected text.
/// - Wraps the inserted text in bracketed paste (`ESC[200~` ... `ESC[201~`) when enabled by child.
pub fn build_pty_replacement_bytes(
    draft: &str,
    start: usize,
    end: usize,
    replacement: &str,
    bracketed_paste_enabled: bool,
) -> Option<(Vec<u8>, usize, String)> {
    if start > end || end > draft.len() || !draft.is_char_boundary(start) || !draft.is_char_boundary(end) {
        return None;
    }
    let clean_replacement = sanitize_pty_replacement(replacement).ok()?;
    let suffix = sanitize_pty_replacement(&draft[end..]).unwrap_or_default();
    let tail_to_delete = &draft[start..];
    let backspaces = tail_to_delete.graphemes(true).count();
    let mut inserted = String::with_capacity(clean_replacement.len() + suffix.len());
    inserted.push_str(&clean_replacement);
    inserted.push_str(&suffix);

    let mut out = Vec::with_capacity(backspaces + inserted.len() + 16);
    out.resize(backspaces, 0x7f);
    if bracketed_paste_enabled {
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(inserted.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
    } else {
        out.extend_from_slice(inserted.as_bytes());
    }
    Some((out, backspaces, inserted))
}

/// Tracks whether the child TUI has enabled bracketed paste mode (`ESC[?2004h` / `ESC[?2004l`).
#[derive(Default)]
struct BracketedPasteTracker {
    tail: Vec<u8>,
    enabled: bool,
}

impl BracketedPasteTracker {
    fn feed(&mut self, chunk: &[u8]) -> bool {
        let mut combined = Vec::with_capacity(self.tail.len() + chunk.len());
        combined.extend_from_slice(&self.tail);
        combined.extend_from_slice(chunk);

        let enable_seq = b"\x1b[?2004h";
        let disable_seq = b"\x1b[?2004l";
        let mut i = 0;
        while i + 8 <= combined.len() {
            if combined[i..].starts_with(enable_seq) {
                self.enabled = true;
                i += 8;
            } else if combined[i..].starts_with(disable_seq) {
                self.enabled = false;
                i += 8;
            } else {
                i += 1;
            }
        }
        let keep = combined.len().min(12);
        self.tail = combined[combined.len() - keep..].to_vec();
        self.enabled
    }
}

/// Events emitted by the paste-aware, Kitty/modifyOtherKeys-aware input filter.
#[derive(Debug, PartialEq, Eq)]
pub enum InputAction {
    Forward(Vec<u8>),
    /// Unmodified Tab key (raw `0x09`, Kitty `CSI 9 u`, or xterm `CSI 27;1;9~`) with its
    /// original wire bytes preserved for exact passthrough when no suggestion is accepted.
    TabCandidate(Vec<u8>),
    /// Standalone Escape key (used to dismiss a standalone in-terminal hint before forwarding).
    EscapeCandidate(Vec<u8>),
}

/// Stateful input parser that:
/// - Passes Tab through untouched while inside bracketed paste (`ESC[200~` .. `ESC[201~`)
/// - Recognizes raw `0x09`, Kitty keyboard protocol Tab (`ESC[9u`, `ESC[9;1u`, `ESC[9;1:1u`),
///   and xterm modifyOtherKeys Tab (`ESC[27;1;9~`)
/// - Never misclassifies Shift+Tab (`ESC[9;2u`, `ESC[Z`) as accept Tab.
#[derive(Default)]
pub struct PasteAwareInputFilter {
    in_paste: bool,
    pending: Vec<u8>,
}

impl PasteAwareInputFilter {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<InputAction> {
        let mut actions = Vec::new();
        self.pending.extend_from_slice(chunk);

        let mut i = 0usize;
        let mut plain_start = 0usize;
        let flush_plain = |buf: &[u8], start: usize, end: usize, out: &mut Vec<InputAction>| {
            if end > start {
                out.push(InputAction::Forward(buf[start..end].to_vec()));
            }
        };

        while i < self.pending.len() {
            let b = self.pending[i];

            if !self.in_paste && b == 0x09 {
                flush_plain(&self.pending, plain_start, i, &mut actions);
                actions.push(InputAction::TabCandidate(vec![0x09]));
                i += 1;
                plain_start = i;
                continue;
            }

            if b == 0x1b {
                let rem = &self.pending[i..];
                // Standalone ESC at end of read chunk (not part of CSI)
                if !self.in_paste && rem.len() == 1 {
                    flush_plain(&self.pending, plain_start, i, &mut actions);
                    actions.push(InputAction::EscapeCandidate(vec![0x1b]));
                    i += 1;
                    plain_start = i;
                    continue;
                }
                // Bracketed paste start/end
                if rem.starts_with(b"\x1b[200~") {
                    self.in_paste = true;
                    i += 6;
                    continue;
                }
                if rem.starts_with(b"\x1b[201~") {
                    self.in_paste = false;
                    i += 6;
                    continue;
                }
                // Incomplete bracketed paste marker at end of chunk: wait for more bytes
                if b"\x1b[200~".starts_with(rem) || b"\x1b[201~".starts_with(rem) {
                    flush_plain(&self.pending, plain_start, i, &mut actions);
                    let leftover = self.pending[i..].to_vec();
                    self.pending = leftover;
                    return actions;
                }

                // Kitty keyboard protocol unmodified Tab: ESC[9u, ESC[9;1u, ESC[9;1:1u
                // xterm modifyOtherKeys unmodified Tab: ESC[27;1;9~
                if !self.in_paste {
                    if let Some(seq_len) = match_encoded_tab(rem) {
                        flush_plain(&self.pending, plain_start, i, &mut actions);
                        actions.push(InputAction::TabCandidate(rem[..seq_len].to_vec()));
                        i += seq_len;
                        plain_start = i;
                        continue;
                    }
                    // Kitty Escape: ESC[27u or ESC[27;1u
                    if let Some(seq_len) = match_kitty_escape(rem) {
                        flush_plain(&self.pending, plain_start, i, &mut actions);
                        actions.push(InputAction::EscapeCandidate(rem[..seq_len].to_vec()));
                        i += seq_len;
                        plain_start = i;
                        continue;
                    }
                    if is_partial_tab_or_esc_csi(rem) {
                        flush_plain(&self.pending, plain_start, i, &mut actions);
                        let leftover = self.pending[i..].to_vec();
                        self.pending = leftover;
                        return actions;
                    }
                }
            }

            i += 1;
        }

        flush_plain(&self.pending, plain_start, self.pending.len(), &mut actions);
        self.pending.clear();
        actions
    }
}

fn match_encoded_tab(rem: &[u8]) -> Option<usize> {
    for seq in [
        b"\x1b[9u".as_slice(),
        b"\x1b[9;1u".as_slice(),
        b"\x1b[9;1:1u".as_slice(),
        b"\x1b[27;1;9~".as_slice(),
    ] {
        if rem.starts_with(seq) {
            return Some(seq.len());
        }
    }
    None
}

fn match_kitty_escape(rem: &[u8]) -> Option<usize> {
    for seq in [b"\x1b[27u".as_slice(), b"\x1b[27;1u".as_slice()] {
        if rem.starts_with(seq) {
            return Some(seq.len());
        }
    }
    None
}

fn is_partial_tab_or_esc_csi(rem: &[u8]) -> bool {
    if rem.len() < 2 || rem.len() > 10 {
        return false;
    }
    [
        b"\x1b[9u".as_slice(),
        b"\x1b[9;1u".as_slice(),
        b"\x1b[9;1:1u".as_slice(),
        b"\x1b[27;1;9~".as_slice(),
        b"\x1b[27u".as_slice(),
        b"\x1b[27;1u".as_slice(),
    ]
    .iter()
    .any(|seq| seq.len() > rem.len() && seq.starts_with(rem))
}

struct RawModeGuard {
    #[cfg(windows)]
    prev_in_mode: Option<u32>,
    #[cfg(windows)]
    prev_out_mode: Option<u32>,
}

impl RawModeGuard {
    fn enter() -> Result<Self, String> {
        enable_raw_mode().map_err(|e| format!("failed to enable raw terminal mode: {e}"))?;
        #[cfg(windows)]
        let (prev_in_mode, prev_out_mode) = enable_windows_vt_console();
        Ok(Self {
            #[cfg(windows)]
            prev_in_mode,
            #[cfg(windows)]
            prev_out_mode,
        })
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        restore_windows_vt_console(self.prev_in_mode, self.prev_out_mode);
        let _ = disable_raw_mode();
    }
}

#[cfg(windows)]
fn enable_windows_vt_console() -> (Option<u32>, Option<u32>) {
    use windows::Win32::System::Console::{
        CONSOLE_MODE, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
    };
    let mut prev_in = None;
    let mut prev_out = None;
    unsafe {
        if let Ok(h_in) = GetStdHandle(STD_INPUT_HANDLE) {
            let mut mode = CONSOLE_MODE(0);
            if GetConsoleMode(h_in, &mut mode).is_ok() {
                prev_in = Some(mode.0);
                let _ = SetConsoleMode(h_in, mode | ENABLE_VIRTUAL_TERMINAL_INPUT);
            }
        }
        if let Ok(h_out) = GetStdHandle(STD_OUTPUT_HANDLE) {
            let mut mode = CONSOLE_MODE(0);
            if GetConsoleMode(h_out, &mut mode).is_ok() {
                prev_out = Some(mode.0);
                let _ = SetConsoleMode(h_out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
    (prev_in, prev_out)
}

#[cfg(windows)]
fn restore_windows_vt_console(prev_in: Option<u32>, prev_out: Option<u32>) {
    use windows::Win32::System::Console::{
        CONSOLE_MODE, GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
    };
    unsafe {
        if let Some(m) = prev_in
            && let Ok(h_in) = GetStdHandle(STD_INPUT_HANDLE)
        {
            let _ = SetConsoleMode(h_in, CONSOLE_MODE(m));
        }
        if let Some(m) = prev_out
            && let Ok(h_out) = GetStdHandle(STD_OUTPUT_HANDLE)
        {
            let _ = SetConsoleMode(h_out, CONSOLE_MODE(m));
        }
    }
}

fn make_session_id(agent_id: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{agent_id}-{}-{ts}", std::process::id())
}

/// Shared live state for a wrapped PTY session.
struct SessionState {
    draft: ExtractedPrompt,
    input_buf: PtyInputBuffer,
    bracketed_paste_enabled: bool,
    /// Currently visible standalone in-terminal hint (only set when GUI daemon is NOT running
    /// AND the hint was rendered onto the terminal bottom status line).
    standalone_visible_suggestion: Option<PtySuggestionReply>,
    dismissed_pairs: HashSet<(String, String)>,
    rows: u16,
    cols: u16,
}

/// Draw a dim, non-corrupting single-line suggestion hint on the bottom row of the terminal
/// using DEC save/restore cursor (`ESC 7` / `ESC 8`). Only used when the GUI daemon is not
/// running so Tab is NEVER intercepted without a visible suggestion.
fn render_standalone_hint(stdout: &mut impl Write, rows: u16, cols: u16, sug: &PtySuggestionReply) {
    let msg = format!(
        " megacook: \"{}\" -> \"{}\"  [Tab replace · Esc dismiss]",
        sug.vague_phrase, sug.suggested_term
    );
    let max_len = (cols as usize).saturating_sub(1);
    let clipped: String = msg.chars().take(max_len).collect();
    // Save cursor, move to bottom row col 1, dim gray on dark bar, clear to EOL, reset, restore cursor.
    let seq = format!("\x1b7\x1b[{rows};1H\x1b[2;37;48;5;236m{clipped}\x1b[K\x1b[0m\x1b8");
    let _ = stdout.write_all(seq.as_bytes());
    let _ = stdout.flush();
}

/// Clear the standalone bottom-row hint without disturbing the child's cursor.
fn clear_standalone_hint(stdout: &mut impl Write, rows: u16) {
    let seq = format!("\x1b7\x1b[{rows};1H\x1b[0m\x1b[K\x1b8");
    let _ = stdout.write_all(seq.as_bytes());
    let _ = stdout.flush();
}

/// Debounced background IPC publisher so `send_pty_draft` NEVER runs on or stalls the PTY output thread.
struct DebouncedIpcPublisher {
    pending: Arc<(Mutex<Option<PtyDraftMessage>>, Condvar)>,
    stop: Arc<AtomicBool>,
    daemon_online: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl DebouncedIpcPublisher {
    fn start() -> Self {
        let pending = Arc::new((Mutex::new(None::<PtyDraftMessage>), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let daemon_online = Arc::new(AtomicBool::new(false));

        let p_bg = Arc::clone(&pending);
        let s_bg = Arc::clone(&stop);
        let online_bg = Arc::clone(&daemon_online);

        let handle = thread::spawn(move || {
            let (lock, cvar) = &*p_bg;
            while !s_bg.load(Ordering::Relaxed) {
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                while guard.is_none() && !s_bg.load(Ordering::Relaxed) {
                    let (g, _) = cvar
                        .wait_timeout(guard, Duration::from_millis(120))
                        .unwrap_or_else(|e| e.into_inner());
                    guard = g;
                }
                if s_bg.load(Ordering::Relaxed) {
                    break;
                }
                // Coalesce rapid screen redraws for 50ms before sending over IPC.
                drop(guard);
                thread::sleep(Duration::from_millis(50));
                let msg = lock.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(m) = msg {
                    let ok = send_pty_draft(&m).is_ok();
                    online_bg.store(ok, Ordering::Relaxed);
                }
            }
        });

        Self {
            pending,
            stop,
            daemon_online,
            handle: Some(handle),
        }
    }

    fn shutdown(&mut self, final_msg: PtyDraftMessage) {
        self.stop.store(true, Ordering::SeqCst);
        let (_, cvar) = &*self.pending;
        cvar.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = send_pty_draft(&final_msg);
    }
}

/// Run `agent` inside a transparent PTY wrapper, streaming prompts to megacook over IPC
/// and supporting Tab-to-accept (only when a suggestion is visible) plus GUI overlay accept.
fn spawn_background_daemon() {
    let Ok(cur) = std::env::current_exe() else {
        return;
    };
    #[cfg(windows)]
    let daemon_exe = cur
        .parent()
        .map(|p| p.join("megacook-gui.exe"))
        .filter(|p| p.is_file())
        .unwrap_or(cur);
    #[cfg(target_os = "macos")]
    let daemon_exe = dirs::home_dir()
        .map(|h| h.join("Applications/megacook.app/Contents/MacOS/megacook"))
        .filter(|p| p.is_file())
        .unwrap_or(cur);
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let daemon_exe = cur;

    let mut cmd = std::process::Command::new(daemon_exe);
    cmd.arg("--background")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    let _ = cmd.spawn();
}

pub fn run_wrapped_agent(
    agent: &str,
    bin_override: Option<&str>,
    args: &[String],
) -> Result<i32, String> {
    let spec = lookup_cli_agent(agent);
    let agent_id = spec
        .map(|s| s.agent_id.to_string())
        .unwrap_or_else(|| agent.to_ascii_lowercase());
    let requested_bin = bin_override
        .or_else(|| spec.map(|s| s.default_bin))
        .unwrap_or(agent);
    let real_bin = resolve_real_binary(requested_bin).ok_or_else(|| {
        format!(
            "Could not find executable '{requested_bin}' on PATH. Install it or pass --bin <path>."
        )
    })?;

    // Item 6: Transparent direct passthrough when:
    // - stdin or stdout is not a TTY (pipes, scripts, CI)
    // - non-interactive subcommand or flag (exec, run, --version, --help, mcp, login, etc.)
    // - nested inside an already-wrapped megacook session (MEGACOOK_SHIM_ACTIVE=1)
    let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let nested = std::env::var("MEGACOOK_SHIM_ACTIVE").ok().as_deref() == Some("1");
    if !is_tty || nested || is_non_interactive_invocation(args) {
        return exec_real_binary_direct(&real_bin, args);
    }

    if std::env::var("MEGACOOK_NO_AUTOSTART").ok().as_deref() != Some("1")
        && !ping_running_instance()
    {
        spawn_background_daemon();
    }

    let (cols, rows) = terminal_size().unwrap_or((120, 36));
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("Failed to open PTY: {e}"))?;

    #[cfg(windows)]
    let mut cmd = if is_windows_batch_script(&real_bin) {
        let mut c = CommandBuilder::new("cmd.exe");
        c.arg("/C");
        c.arg(real_bin.as_os_str());
        c
    } else {
        CommandBuilder::new(real_bin.as_os_str())
    };
    #[cfg(not(windows))]
    let mut cmd = CommandBuilder::new(real_bin.as_os_str());

    for arg in args {
        cmd.arg(arg);
    }
    if let Ok(cwd) = std::env::current_dir() {
        cmd.cwd(cwd);
    }
    cmd.env("MEGACOOK_SHIM_ACTIVE", "1");

    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("Failed to spawn '{}': {e}", real_bin.display()))?;
    drop(pair.slave);

    let session_id = make_session_id(&agent_id);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
    let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(
        pair.master
            .take_writer()
            .map_err(|e| format!("Failed to take PTY writer: {e}"))?,
    ));
    let stdout_lock: Arc<Mutex<std::io::Stdout>> = Arc::new(Mutex::new(std::io::stdout()));

    let state = Arc::new(Mutex::new(SessionState {
        draft: ExtractedPrompt {
            text: String::new(),
            caret_at_end: true,
            completion_menu_open: false,
        },
        input_buf: PtyInputBuffer::new(),
        bracketed_paste_enabled: false,
        standalone_visible_suggestion: None,
        dismissed_pairs: HashSet::new(),
        rows,
        cols,
    }));

    // Item 4: Authenticated callback server so GUI overlay Replace / Ctrl+Alt+Enter applies
    // the replacement directly into this child PTY.
    let cb_writer = Arc::clone(&writer);
    let cb_state = Arc::clone(&state);
    let cb_stdout = Arc::clone(&stdout_lock);
    let cb_session_id = session_id.clone();
    let callback_handle = start_pty_callback_server(
        &session_id,
        Arc::new(move |req: PtyApplyReplacement| {
            if req.session_id != cb_session_id {
                return Err("PTY session ID mismatch.".to_string());
            }
            let mut st = cb_state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.draft.caret_at_end {
                return Err(
                    "Caret is not at end of prompt in terminal; move to end before replacing."
                        .to_string(),
                );
            }
            if st.draft.completion_menu_open {
                return Err("Completion menu is open in terminal.".to_string());
            }
            if st.draft.text != req.expected_draft {
                return Err(
                    "Terminal prompt changed before replacement could be applied.".to_string(),
                );
            }
            let (bytes, backspaces, inserted) = build_pty_replacement_bytes(
                &st.draft.text,
                req.start,
                req.end,
                &req.suggested_term,
                st.bracketed_paste_enabled,
            )
            .ok_or_else(|| "Invalid replacement range or unsafe control characters.".to_string())?;

            {
                let mut w = cb_writer.lock().unwrap_or_else(|e| e.into_inner());
                w.write_all(&bytes)
                    .map_err(|e| format!("Failed writing replacement to PTY: {e}"))?;
                let _ = w.flush();
            }
            st.input_buf.apply_replacement(backspaces, &inserted);
            if st.standalone_visible_suggestion.take().is_some()
                && let Ok(mut out) = cb_stdout.lock()
            {
                clear_standalone_hint(&mut *out, st.rows);
            }
            Ok(())
        }),
    );
    let reply_endpoint = callback_handle.as_ref().map(|h| h.endpoint.clone());

    let mut ipc_pub = DebouncedIpcPublisher::start();
    let daemon_online_flag = Arc::clone(&ipc_pub.daemon_online);

    let _raw_guard = RawModeGuard::enter()?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let parser = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 0)));

    // Preload offline vocab once for standalone in-terminal hint mode (when GUI daemon is offline).
    let offline_vocab = Arc::new(Some(VocabStore::load_default()));

    // Thread 1: Child PTY output -> real stdout + VT100 screen tracker + debounced IPC publish
    //           (and standalone in-terminal hint rendering when GUI daemon is not running).
    let stop_out = Arc::clone(&stop_flag);
    let parser_out = Arc::clone(&parser);
    let state_out = Arc::clone(&state);
    let stdout_out = Arc::clone(&stdout_lock);
    let vocab_out = Arc::clone(&offline_vocab);
    let sid_out = session_id.clone();
    let aid_out = agent_id.clone();
    let reply_ep_out = reply_endpoint.clone();
    let pub_pending = Arc::clone(&ipc_pub.pending);
    let out_handle = thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut paste_tracker = BracketedPasteTracker::default();
        let mut last_sent_text = String::new();
        let mut last_hint_key: Option<(String, String)> = None;

        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let chunk = &buf[..n];
            let bp_enabled = paste_tracker.feed(chunk);

            // Write child output to real stdout immediately (never blocked by IPC!).
            {
                let mut out = stdout_out.lock().unwrap_or_else(|e| e.into_inner());
                let _ = out.write_all(chunk);
                let _ = out.flush();
            }

            let hint_text = {
                let st = state_out.lock().unwrap_or_else(|e| e.into_inner());
                st.input_buf.text().to_string()
            };
            let extracted = {
                let mut p = parser_out.lock().unwrap_or_else(|e| e.into_inner());
                p.process(chunk);
                let hint_opt = (!hint_text.is_empty()).then_some(hint_text.as_str());
                extract_prompt_from_screen(p.screen(), hint_opt)
            };

            let (rows_now, cols_now, standalone_sug_to_draw, should_clear_hint) = {
                let mut st = state_out.lock().unwrap_or_else(|e| e.into_inner());
                st.bracketed_paste_enabled = bp_enabled;
                st.draft = extracted.clone();

                let daemon_up = daemon_online_flag.load(Ordering::Relaxed);
                let mut to_draw = None;
                let mut clear_hint = false;

                if daemon_up {
                    if st.standalone_visible_suggestion.take().is_some() {
                        clear_hint = true;
                    }
                    last_hint_key = None;
                } else if !extracted.completion_menu_open
                    && extracted.caret_at_end
                    && extracted.text.trim().len() >= 4
                {
                    let offline_sug = vocab_out.as_ref().as_ref().and_then(|v| {
                        let analysis = analyze_offline(&extracted.text, v.terms(), None);
                        analysis
                            .suggestions
                            .into_iter()
                            .find(|s| {
                                !st.dismissed_pairs.contains(&(
                                    s.vague_phrase.to_ascii_lowercase(),
                                    s.suggested_term.to_ascii_lowercase(),
                                ))
                            })
                            .map(|s| PtySuggestionReply {
                                vague_phrase: s.vague_phrase,
                                suggested_term: s.suggested_term,
                                start: s.start,
                                end: s.end,
                            })
                    });
                    if let Some(sug) = offline_sug {
                        let key = (sug.vague_phrase.clone(), sug.suggested_term.clone());
                        st.standalone_visible_suggestion = Some(sug.clone());
                        // Redraw hint after child output so it stays visible without corrupting screen.
                        last_hint_key = Some(key);
                        to_draw = Some(sug);
                    } else if st.standalone_visible_suggestion.take().is_some() {
                        last_hint_key = None;
                        clear_hint = true;
                    }
                } else if st.standalone_visible_suggestion.take().is_some() {
                    last_hint_key = None;
                    clear_hint = true;
                }

                (st.rows, st.cols, to_draw, clear_hint)
            };

            if let Some(sug) = standalone_sug_to_draw {
                let mut out = stdout_out.lock().unwrap_or_else(|e| e.into_inner());
                render_standalone_hint(&mut *out, rows_now, cols_now, &sug);
            } else if should_clear_hint {
                let mut out = stdout_out.lock().unwrap_or_else(|e| e.into_inner());
                clear_standalone_hint(&mut *out, rows_now);
            }

            if extracted.text != last_sent_text {
                last_sent_text = extracted.text.clone();
                let (lock, cvar) = &*pub_pending;
                if let Ok(mut g) = lock.lock() {
                    let caret_offset = extracted.caret_at_end.then(|| extracted.text.chars().count());
                    *g = Some(PtyDraftMessage {
                        session_id: sid_out.clone(),
                        agent: aid_out.clone(),
                        text: extracted.text,
                        caret_offset,
                        active: true,
                        reply_endpoint: reply_ep_out.clone(),
                    });
                    cvar.notify_one();
                }
            }
        }
        let _ = last_hint_key;
        stop_out.store(true, Ordering::SeqCst);
    });

    // Thread 2: Real stdin -> child PTY with visible-only Tab-to-accept & Esc dismiss.
    let stop_in = Arc::clone(&stop_flag);
    let state_in = Arc::clone(&state);
    let writer_in = Arc::clone(&writer);
    let stdout_in = Arc::clone(&stdout_lock);
    let sid_in = session_id.clone();
    let daemon_online_in = Arc::clone(&ipc_pub.daemon_online);
    let _in_handle = thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 512];
        let mut filter = PasteAwareInputFilter::default();

        while !stop_in.load(Ordering::Relaxed) {
            let n = match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            for action in filter.feed(&buf[..n]) {
                match action {
                    InputAction::Forward(bytes) => {
                        {
                            let mut st = state_in.lock().unwrap_or_else(|e| e.into_inner());
                            st.input_buf.feed_forwarded_bytes(&bytes);
                        }
                        let mut w = writer_in.lock().unwrap_or_else(|e| e.into_inner());
                        if w.write_all(&bytes).is_err() {
                            return;
                        }
                        let _ = w.flush();
                    }
                    InputAction::EscapeCandidate(raw_esc) => {
                        let dismissed_standalone = {
                            let mut st = state_in.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(sug) = st.standalone_visible_suggestion.take() {
                                st.dismissed_pairs.insert((
                                    sug.vague_phrase.to_ascii_lowercase(),
                                    sug.suggested_term.to_ascii_lowercase(),
                                ));
                                Some(st.rows)
                            } else {
                                None
                            }
                        };
                        if let Some(rows_now) = dismissed_standalone {
                            if let Ok(mut out) = stdout_in.lock() {
                                clear_standalone_hint(&mut *out, rows_now);
                            }
                            // Consume Esc when dismissing our standalone hint so we don't cancel
                            // the user's child TUI state.
                        } else {
                            let mut w = writer_in.lock().unwrap_or_else(|e| e.into_inner());
                            if w.write_all(&raw_esc).is_err() {
                                return;
                            }
                            let _ = w.flush();
                        }
                    }
                    InputAction::TabCandidate(raw_tab) => {
                        let (snap, bp_enabled, standalone_sug, rows_now) = {
                            let st = state_in.lock().unwrap_or_else(|e| e.into_inner());
                            (
                                st.draft.clone(),
                                st.bracketed_paste_enabled,
                                st.standalone_visible_suggestion.clone(),
                                st.rows,
                            )
                        };

                        // Never intercept Tab when a completion menu is open or caret isn't at end.
                        let accepted = if snap.caret_at_end
                            && !snap.completion_menu_open
                            && !snap.text.trim().is_empty()
                        {
                            // Visible-only gate:
                            // 1) If GUI daemon is running, ONLY accept if daemon reports an active
                            //    visible suggestion (respecting daemon pause & dismiss).
                            // 2) If GUI daemon is NOT running, ONLY accept if we visibly rendered
                            //    our standalone in-terminal hint.
                            let active_sug = if daemon_online_in.load(Ordering::Relaxed) {
                                query_pty_suggestion(&sid_in)
                            } else {
                                standalone_sug
                            };

                            if let Some(sug) = active_sug
                                && let Some((rep_bytes, backspaces, inserted)) =
                                    build_pty_replacement_bytes(
                                        &snap.text,
                                        sug.start,
                                        sug.end,
                                        &sug.suggested_term,
                                        bp_enabled,
                                    )
                            {
                                let mut w = writer_in.lock().unwrap_or_else(|e| e.into_inner());
                                if w.write_all(&rep_bytes).is_err() {
                                    return;
                                }
                                let _ = w.flush();
                                drop(w);

                                let mut st = state_in.lock().unwrap_or_else(|e| e.into_inner());
                                st.input_buf.apply_replacement(backspaces, &inserted);
                                if st.standalone_visible_suggestion.take().is_some()
                                    && let Ok(mut out) = stdout_in.lock()
                                {
                                    clear_standalone_hint(&mut *out, rows_now);
                                }
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };

                        if !accepted {
                            let mut w = writer_in.lock().unwrap_or_else(|e| e.into_inner());
                            if w.write_all(&raw_tab).is_err() {
                                return;
                            }
                            let _ = w.flush();
                        }
                    }
                }
            }
        }
    });

    // Main loop: wait for child exit while forwarding terminal resize events.
    let mut last_size = (cols, rows);
    let mut last_resize_check = Instant::now();
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.exit_code() as i32,
            Ok(None) => {}
            Err(_) => break 1,
        }
        if last_resize_check.elapsed() >= Duration::from_millis(120) {
            last_resize_check = Instant::now();
            if let Ok((nc, nr)) = terminal_size()
                && (nc, nr) != last_size
            {
                last_size = (nc, nr);
                let _ = pair.master.resize(PtySize {
                    rows: nr,
                    cols: nc,
                    pixel_width: 0,
                    pixel_height: 0,
                });
                if let Ok(mut p) = parser.lock() {
                    p.set_size(nr, nc);
                }
                if let Ok(mut st) = state.lock() {
                    st.rows = nr;
                    st.cols = nc;
                }
            }
        }
        thread::sleep(Duration::from_millis(25));
    };

    stop_flag.store(true, Ordering::SeqCst);

    // Item 7: Drop PTY master BEFORE joining the output thread so Windows ConPTY closes
    // its output pipe cleanly and never hangs on exit!
    drop(callback_handle);
    drop(writer);
    drop(pair.master);

    let _ = out_handle.join();

    // Notify daemon that this PTY session ended.
    ipc_pub.shutdown(PtyDraftMessage {
        session_id,
        agent: agent_id,
        text: String::new(),
        caret_offset: None,
        active: false,
        reply_endpoint: None,
    });

    Ok(exit_code)
}

pub fn default_shims_dir() -> PathBuf {
    shims_dir()
}

pub fn installed_shims(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for spec in CLI_AGENT_SPECS {
        for shim_name in spec.shim_names {
            #[cfg(windows)]
            let path = dir.join(format!("{shim_name}.cmd"));
            #[cfg(not(windows))]
            let path = dir.join(shim_name);
            if path.exists() {
                found.push((*shim_name).to_string());
            }
        }
    }
    found
}

/// Install optional shell shims into `dir` calling the absolute megacook binary path.
pub fn install_shims(dir: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Failed to create shims dir {}: {e}", dir.display()))?;
    let megacook_bin = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "megacook".to_string());

    let mut installed = Vec::new();
    for spec in CLI_AGENT_SPECS {
        for shim_name in spec.shim_names {
            #[cfg(windows)]
            {
                let path = dir.join(format!("{shim_name}.cmd"));
                let content = format!(
                    "@echo off\r\n\"{megacook_bin}\" run {} --bin {shim_name} -- %*\r\n",
                    spec.agent_id
                );
                std::fs::write(&path, content)
                    .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
                installed.push(path);
            }
            #[cfg(not(windows))]
            {
                use std::os::unix::fs::PermissionsExt;
                let path = dir.join(shim_name);
                let escaped_bin = megacook_bin.replace('\'', "'\\''");
                let content = format!(
                    "#!/usr/bin/env bash\nexec '{escaped_bin}' run {} --bin {shim_name} -- \"$@\"\n",
                    spec.agent_id
                );
                std::fs::write(&path, content)
                    .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("Failed to chmod {}: {e}", path.display()))?;
                installed.push(path);
            }
        }
    }
    Ok(installed)
}

pub fn uninstall_shims(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut removed = Vec::new();
    for spec in CLI_AGENT_SPECS {
        for shim_name in spec.shim_names {
            #[cfg(windows)]
            let path = dir.join(format!("{shim_name}.cmd"));
            #[cfg(not(windows))]
            let path = dir.join(shim_name);
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("Failed to remove {}: {e}", path.display()))?;
                removed.push(path);
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_prompt_from_opencode_wrapped_multiline_box() {
        let mut p = vt100::Parser::new(30, 100, 0);
        // Reproduces the real OpenCode 1.19.6 TUI capture (left bar ┃, no > prefix, wrapped 2 lines)
        p.process(
            "\x1b[15;14H┃\x1b[16;14H┃  Before refactoring this handler, audit it for hidden assumptions and\x1b[17;14H┃  edge cases in the retry loop when timeouts occur\x1b[18;14H┃\x1b[19;14H┃  Build · Big Pickle OpenCode\x1b[17;65H".as_bytes(),
        );
        let ext = extract_prompt_from_screen(p.screen(), None);
        assert_eq!(
            ext.text,
            "Before refactoring this handler, audit it for hidden assumptions and edge cases in the retry loop when timeouts occur"
        );
        assert!(ext.caret_at_end);
        assert!(!ext.completion_menu_open);
    }

    #[test]
    fn detects_opencode_slash_completion_menu() {
        let mut p = vt100::Parser::new(30, 100, 0);
        p.process(
            "\x1b[5;14H┃ /agents     Switch agent                                                ┃\x1b[6;14H┃ /connect    Connect provider                                            ┃\x1b[16;14H┃  /\x1b[16;18H".as_bytes(),
        );
        let ext = extract_prompt_from_screen(p.screen(), None);
        assert!(ext.completion_menu_open);
    }

    #[test]
    fn strips_right_border_and_trailing_hints() {
        let mut p = vt100::Parser::new(24, 100, 0);
        p.process("\x1b[20;1H│ › audit for hidden assumptions         tab agents  ctrl+p │\x1b[20;33H".as_bytes());
        let ext = extract_prompt_from_screen(p.screen(), None);
        assert_eq!(ext.text, "audit for hidden assumptions");
        assert!(ext.caret_at_end);
    }

    #[test]
    fn extracts_when_hardware_cursor_is_hidden_using_input_buffer() {
        let mut p = vt100::Parser::new(24, 80, 0);
        p.process(b"\x1b[?25l\x1b[20;1H> audit for hidden assumptions\x1b[24;1Hstatus bar");
        let ext = extract_prompt_from_screen(p.screen(), Some("audit for hidden assumptions"));
        assert_eq!(ext.text, "audit for hidden assumptions");
        assert!(ext.caret_at_end);
    }

    #[test]
    fn ignores_placeholder_text() {
        let mut p = vt100::Parser::new(24, 80, 0);
        p.process("\x1b[15;14H┃  Ask anything… \"Fix a TODO in the codebase\"\x1b[15;17H".as_bytes());
        let ext = extract_prompt_from_screen(p.screen(), None);
        assert!(ext.text.is_empty());
    }

    #[test]
    fn builds_grapheme_safe_and_sanitized_replacement_bytes() {
        let draft = "audit for hidden assumptions 👨‍💻"; // 👨‍💻 is 1 grapheme, 3 chars!
        let start = draft.find("hidden assumptions").unwrap();
        let end = start + "hidden assumptions".len();
        let (bytes, backspaces, inserted) = build_pty_replacement_bytes(
            draft,
            start,
            end,
            "implicit\ninvariants\r\x1b[31m",
            true,
        )
        .unwrap();
        // "hidden assumptions " (19) + "👨‍💻" (1 grapheme) = 20 backspaces
        assert_eq!(backspaces, 20);
        assert_eq!(bytes[..20], vec![0x7f; 20]);
        assert!(bytes[20..].starts_with(b"\x1b[200~"));
        assert!(bytes.ends_with(b"\x1b[201~"));
        assert!(!inserted.contains('\n'));
        assert!(!inserted.contains('\r'));
        assert!(!inserted.contains('\x1b'));
    }

    #[test]
    fn recognizes_kitty_and_modify_other_keys_tab_and_ignores_shift_tab() {
        let mut f = PasteAwareInputFilter::default();
        assert_eq!(
            f.feed(b"\x1b[9u"),
            vec![InputAction::TabCandidate(b"\x1b[9u".to_vec())]
        );
        assert_eq!(
            f.feed(b"\x1b[9;1u"),
            vec![InputAction::TabCandidate(b"\x1b[9;1u".to_vec())]
        );
        assert_eq!(
            f.feed(b"\x1b[27;1;9~"),
            vec![InputAction::TabCandidate(b"\x1b[27;1;9~".to_vec())]
        );
        // Shift+Tab must NOT be intercepted
        assert_eq!(
            f.feed(b"\x1b[9;2u"),
            vec![InputAction::Forward(b"\x1b[9;2u".to_vec())]
        );
    }

    #[test]
    fn paste_filter_ignores_tabs_inside_bracketed_paste() {
        let mut f = PasteAwareInputFilter::default();
        let actions = f.feed(b"\x1b[200~hello\tworld\x1b[201~\t");
        assert_eq!(
            actions,
            vec![
                InputAction::Forward(b"\x1b[200~hello\tworld\x1b[201~".to_vec()),
                InputAction::TabCandidate(vec![0x09]),
            ]
        );
    }

    #[test]
    fn non_interactive_subcommands_bypass_wrapper() {
        assert!(is_non_interactive_invocation(&["--version".into()]));
        assert!(is_non_interactive_invocation(&["exec".into(), "fix tests".into()]));
        assert!(is_non_interactive_invocation(&["mcp".into(), "list".into()]));
        assert!(!is_non_interactive_invocation(&[]));
        assert!(!is_non_interactive_invocation(&["--model".into(), "o3".into()]));
    }
}
