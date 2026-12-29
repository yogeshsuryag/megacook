//! Cross-platform PTY terminal wrapper (`megacook run <agent> [args...]`) and optional shell shims.
//!
//! Privacy & safety invariants:
//! - Observes ONLY the explicitly wrapped agent PTY session (no system-wide keyboard hook or keylogger).
//! - Never writes keystrokes or drafts to disk; VT screen state lives strictly in memory.
//! - Passes through raw mode, resize, signals, bracketed paste, and exit codes transparently.
//! - Intercepts Tab ONLY when a suggestion is active for the current prompt at end-of-line;
//!   otherwise forwards Tab untouched to the wrapped agent.

use crate::analyzer::{Suggestion, analyze_offline};
use crate::config::KNOWN_AGENTS;
use crate::context::ipc::{PtyDraftMessage, PtySuggestionReply, query_pty_suggestion, send_pty_draft};
use crate::vocab::VocabStore;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Common prompt prefixes used by coding-agent CLIs/TUIs (Codex, Cursor Agent, Grok Build, agy, opencode).
const PROMPT_PREFIXES: &[&str] = &[
    "│ > ", "┃ > ", "│ ❯ ", "┃ ❯ ", "│ › ", "┃ › ",
    "> ", "❯ ", "› ", "» ", "$ ",
];

/// Extracted prompt input from a VT100 terminal screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedPrompt {
    pub text: String,
    pub caret_offset: usize,
}

/// Normalize an agent alias (`codex`, `cursor`, `cursor-agent`, `grok`, `grok-build`, `agy`,
/// `antigravity`, `opencode`) into `(canonical_agent_id, candidate_binaries)`.
pub fn resolve_agent_binaries(agent: &str) -> (&'static str, Vec<&'static str>) {
    let low = agent.trim().to_ascii_lowercase();
    for desc in KNOWN_AGENTS {
        if desc.id == low || desc.cli_binaries.iter().any(|b| *b == low) {
            return (desc.id, desc.cli_binaries.to_vec());
        }
    }
    match low.as_str() {
        "agent" => ("cursor", vec!["cursor-agent", "agent"]),
        _ => ("custom", vec![]),
    }
}

/// Extract the active prompt line and cursor char offset from the rendered VT100 screen.
/// Pure and unit-tested so prompt extraction never depends on raw keystroke logging.
pub fn extract_prompt_from_screen(screen: &vt100::Screen) -> Option<ExtractedPrompt> {
    let (cur_row, cur_col) = screen.cursor_position();
    let (rows, cols) = screen.size();
    if cur_row >= rows {
        return None;
    }

    let row_text = read_row_text(screen, cur_row, cols);
    let trimmed_end = row_text.trim_end();
    if trimmed_end.is_empty() {
        return None;
    }

    // Strip optional left TUI box border + prompt prefix.
    let (prefix_cols, body) = strip_prompt_prefix(&row_text)?;
    let body_trimmed = body.trim_end();
    if body_trimmed.is_empty() {
        return None;
    }

    // Compute caret char offset relative to the stripped prompt text.
    let rel_col = usize::from(cur_col).saturating_sub(prefix_cols);
    let caret_offset = rel_col.min(body_trimmed.chars().count());

    Some(ExtractedPrompt {
        text: body_trimmed.to_string(),
        caret_offset,
    })
}

fn read_row_text(screen: &vt100::Screen, row: u16, cols: u16) -> String {
    let mut out = String::with_capacity(usize::from(cols));
    for col in 0..cols {
        if let Some(cell) = screen.cell(row, col) {
            let c = cell.contents();
            if c.is_empty() {
                out.push(' ');
            } else {
                out.push_str(&c);
            }
        } else {
            out.push(' ');
        }
    }
    out
}

fn strip_prompt_prefix(row: &str) -> Option<(usize, &str)> {
    let leading_spaces = row.chars().take_while(|c| *c == ' ').count();
    let rest = &row[leading_spaces..];
    for prefix in PROMPT_PREFIXES {
        if let Some(after) = rest.strip_prefix(prefix) {
            let prefix_chars = leading_spaces + prefix.chars().count();
            return Some((prefix_chars, after));
        }
    }
    None
}

/// Compute the exact PTY input bytes (DEL/Backspace + replacement text + trailing suffix)
/// needed to replace `sug.vague_phrase` with `sug.suggested_term` when the caret is at the
/// end of `prompt`. Returns `None` if offsets are out of bounds.
pub fn compute_pty_replacement_bytes(
    prompt: &str,
    start_byte: usize,
    end_byte: usize,
    suggested_term: &str,
) -> Option<Vec<u8>> {
    if start_byte >= end_byte || end_byte > prompt.len() {
        return None;
    }
    let tail = prompt.get(start_byte..)?;
    let suffix = prompt.get(end_byte..)?;
    let backspaces = tail.chars().count();
    let mut out = Vec::with_capacity(backspaces + suggested_term.len() + suffix.len());
    // 0x7f (DEL) is standard Backspace across Unix PTYs and Windows ConPTY.
    out.resize(backspaces, 0x7f);
    out.extend_from_slice(suggested_term.as_bytes());
    out.extend_from_slice(suffix.as_bytes());
    Some(out)
}

/// Stateful stdin filter that tracks bracketed paste (`\x1b[200~` .. `\x1b[201~`) so Tab
/// inside pasted text is never intercepted.
#[derive(Default)]
pub struct PasteAwareInputFilter {
    in_bracketed_paste: bool,
    tail: Vec<u8>,
}

impl PasteAwareInputFilter {
    pub fn should_intercept_tab(&mut self, chunk: &[u8]) -> bool {
        self.tail.extend_from_slice(chunk);
        if self.tail.len() > 32 {
            let drop_n = self.tail.len() - 32;
            self.tail.drain(..drop_n);
        }
        if self.tail.windows(6).any(|w| w == b"\x1b[200~") {
            self.in_bracketed_paste = true;
            self.tail.clear();
        }
        if self.tail.windows(6).any(|w| w == b"\x1b[201~") {
            self.in_bracketed_paste = false;
            self.tail.clear();
        }
        !self.in_bracketed_paste && chunk == b"\t"
    }
}

struct RawModeGuard {
    enabled: bool,
}

impl RawModeGuard {
    fn acquire() -> Self {
        let enabled = crossterm::terminal::enable_raw_mode().is_ok();
        Self { enabled }
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        if self.enabled {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
}

fn make_session_id(agent: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("pty-{}-{}-{}", agent, std::process::id(), nanos % 1_000_000)
}

fn find_executable_skipping_shims(name: &str) -> Option<PathBuf> {
    let shims_dir = default_shims_dir();
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir == shims_dir {
            continue;
        }
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat"] {
            let with_ext = dir.join(format!("{name}.{ext}"));
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

/// Pick the best active suggestion for the current PTY prompt: asks the running megacook
/// daemon over IPC first (which includes AI context-aware terms), falling back to local
/// offline vocabulary analysis if the GUI daemon is not running.
fn resolve_active_suggestion(
    session_id: &str,
    prompt: &ExtractedPrompt,
    vocab: &VocabStore,
) -> Option<PtySuggestionReply> {
    // Only accept when caret is at the end of the prompt input so backspaces never eat text.
    if prompt.caret_offset < prompt.text.chars().count() {
        return None;
    }
    if let Some(reply) = query_pty_suggestion(session_id)
        && prompt.text.get(reply.start..reply.end) == Some(reply.vague_phrase.as_str())
    {
        return Some(reply);
    }
    let analysis = analyze_offline(&prompt.text, vocab.terms(), None);
    analysis.suggestions.into_iter().next().map(|s: Suggestion| PtySuggestionReply {
        vague_phrase: s.vague_phrase,
        suggested_term: s.suggested_term,
        start: s.start,
        end: s.end,
    })
}

/// Run a coding agent CLI inside a transparent PTY wrapper, forwarding live prompt drafts
/// over IPC and supporting Tab-to-accept when a suggestion is active. Returns the child exit code.
pub fn run_wrapped_agent(
    agent: &str,
    binary_override: Option<&str>,
    args: &[String],
) -> Result<i32, String> {
    let (canonical_agent, candidates) = resolve_agent_binaries(agent);
    let program: String = if let Some(bin) = binary_override {
        bin.to_string()
    } else {
        candidates
            .iter()
            .find_map(|c| find_executable_skipping_shims(c).map(|p| p.to_string_lossy().into_owned()))
            .or_else(|| find_executable_skipping_shims(agent).map(|p| p.to_string_lossy().into_owned()))
            .unwrap_or_else(|| candidates.first().copied().unwrap_or(agent).to_string())
    };

    let (cols, rows) = crossterm::terminal::size().unwrap_or((120, 36));
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("openpty failed: {e}"))?;

    let mut cmd = CommandBuilder::new(&program);
    cmd.args(args);
    if let Ok(cwd) = std::env::current_dir() {
        cmd.cwd(cwd);
    }
    cmd.env("MEGACOOK_SHIM_ACTIVE", "1");

    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("failed to spawn `{program}`: {e}"))?;
    drop(pair.slave);

    let _raw_guard = RawModeGuard::acquire();

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("clone pty reader: {e}"))?;
    let writer = Arc::new(Mutex::new(
        pair.master
            .take_writer()
            .map_err(|e| format!("take pty writer: {e}"))?,
    ));
    let master = Arc::new(Mutex::new(pair.master));

    let parser = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 0)));
    let latest_prompt: Arc<Mutex<Option<ExtractedPrompt>>> = Arc::new(Mutex::new(None));
    let running = Arc::new(AtomicBool::new(true));
    let session_id = make_session_id(canonical_agent);
    let vocab = Arc::new(VocabStore::load_default());

    // Thread 1: PTY stdout -> host stdout + VT100 screen tracker + IPC draft updates.
    let parser_out = Arc::clone(&parser);
    let prompt_out = Arc::clone(&latest_prompt);
    let running_out = Arc::clone(&running);
    let session_out = session_id.clone();
    let agent_out = canonical_agent.to_string();
    let out_thread = std::thread::spawn(move || {
        let mut stdout = std::io::stdout();
        let mut buf = [0u8; 4096];
        let mut last_sent = String::new();
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let _ = stdout.write_all(&buf[..n]);
            let _ = stdout.flush();

            let extracted = {
                let mut p = parser_out.lock().unwrap_or_else(|e| e.into_inner());
                p.process(&buf[..n]);
                extract_prompt_from_screen(p.screen())
            };

            let next_text = extracted.as_ref().map(|e| e.text.clone()).unwrap_or_default();
            let next_caret = extracted.as_ref().map(|e| e.caret_offset);
            *prompt_out.lock().unwrap_or_else(|e| e.into_inner()) = extracted;

            if next_text != last_sent {
                last_sent = next_text.clone();
                let _ = send_pty_draft(&PtyDraftMessage {
                    session_id: session_out.clone(),
                    agent: agent_out.clone(),
                    text: next_text,
                    caret_offset: next_caret,
                    active: true,
                });
            }
        }
        running_out.store(false, Ordering::Release);
    });

    // Thread 2: Terminal resize watcher (forwards host terminal size changes to PTY + VT parser).
    let master_resize = Arc::clone(&master);
    let parser_resize = Arc::clone(&parser);
    let running_resize = Arc::clone(&running);
    let resize_thread = std::thread::spawn(move || {
        let mut prev = (cols, rows);
        while running_resize.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(120));
            if let Ok(curr) = crossterm::terminal::size()
                && curr != prev
                && curr.0 > 0
                && curr.1 > 0
            {
                prev = curr;
                if let Ok(m) = master_resize.lock() {
                    let _ = m.resize(PtySize {
                        rows: curr.1,
                        cols: curr.0,
                        pixel_width: 0,
                        pixel_height: 0,
                    });
                }
                if let Ok(mut p) = parser_resize.lock() {
                    p.set_size(curr.1, curr.0);
                }
            }
        }
    });

    // Thread 3: Host stdin -> child PTY (intercepting Tab only when a suggestion is active).
    let writer_in = Arc::clone(&writer);
    let prompt_in = Arc::clone(&latest_prompt);
    let running_in = Arc::clone(&running);
    let session_in = session_id.clone();
    let vocab_in = Arc::clone(&vocab);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 1024];
        let mut filter = PasteAwareInputFilter::default();
        while running_in.load(Ordering::Acquire) {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = &buf[..n];
                    if filter.should_intercept_tab(chunk) {
                        let cur_prompt = prompt_in.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        if let Some(ref p) = cur_prompt
                            && let Some(sug) = resolve_active_suggestion(&session_in, p, &vocab_in)
                            && let Some(bytes) = compute_pty_replacement_bytes(
                                &p.text,
                                sug.start,
                                sug.end,
                                &sug.suggested_term,
                            )
                        {
                            if let Ok(mut w) = writer_in.lock() {
                                let _ = w.write_all(&bytes);
                                let _ = w.flush();
                            }
                            continue;
                        }
                    }
                    if let Ok(mut w) = writer_in.lock() {
                        if w.write_all(chunk).is_err() {
                            break;
                        }
                        let _ = w.flush();
                    }
                }
            }
        }
    });

    let status = child.wait().map_err(|e| format!("wait child: {e}"))?;
    running.store(false, Ordering::Release);
    let _ = out_thread.join();
    let _ = resize_thread.join();

    // Clear the PTY draft in the running megacook overlay when the wrapped session exits.
    let _ = send_pty_draft(&PtyDraftMessage {
        session_id,
        agent: canonical_agent.to_string(),
        text: String::new(),
        caret_offset: None,
        active: false,
    });

    Ok(status.exit_code() as i32)
}

// ---------------------------------------------------------------------------
// Optional Shell Shims (`megacook shim install|uninstall|status`)
// ---------------------------------------------------------------------------

pub const SHIM_TARGETS: &[(&str, &str)] = &[
    ("codex", "codex"),
    ("cursor-agent", "cursor"),
    ("grok", "grok-build"),
    ("agy", "antigravity"),
    ("opencode", "opencode"),
];

pub fn default_shims_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("MEGACOOK_SHIMS_DIR")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    #[cfg(windows)]
    {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("megacook")
            .join("shims")
    }
    #[cfg(not(windows))]
    {
        dirs::data_local_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("megacook")
            .join("shims")
    }
}

/// Install opt-in shell shims for CLI coding agents into `dir`.
pub fn install_shims(dir: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create shims dir: {e}"))?;
    let mut written = Vec::new();
    for &(bin_name, agent_id) in SHIM_TARGETS {
        #[cfg(windows)]
        {
            let path = dir.join(format!("{bin_name}.cmd"));
            let body = format!(
                "@echo off\r\nif defined MEGACOOK_SHIM_ACTIVE (\r\n  echo megacook shim recursion guard triggered >&2\r\n  exit /b 1\r\n)\r\nmegacook run {agent_id} -- %*\r\n"
            );
            std::fs::write(&path, body).map_err(|e| format!("write {}: {e}", path.display()))?;
            written.push(path);
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join(bin_name);
            let body = format!(
                "#!/usr/bin/env bash\n# megacook opt-in PTY wrapper shim for {bin_name}\nset -euo pipefail\nif [[ -n \"${{MEGACOOK_SHIM_ACTIVE:-}}\" ]]; then\n  echo \"megacook shim recursion guard triggered for {bin_name}\" >&2\n  exit 1\nfi\nexec megacook run {agent_id} -- \"$@\"\n"
            );
            std::fs::write(&path, body).map_err(|e| format!("write {}: {e}", path.display()))?;
            let mut perms = std::fs::metadata(&path)
                .map_err(|e| e.to_string())?
                .permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).map_err(|e| e.to_string())?;
            written.push(path);
        }
    }
    Ok(written)
}

/// Remove megacook shims cleanly from `dir`.
pub fn uninstall_shims(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut removed = Vec::new();
    for &(bin_name, _) in SHIM_TARGETS {
        #[cfg(windows)]
        let path = dir.join(format!("{bin_name}.cmd"));
        #[cfg(not(windows))]
        let path = dir.join(bin_name);
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("remove {}: {e}", path.display()))?;
            removed.push(path);
        }
    }
    Ok(removed)
}

pub fn installed_shims(dir: &Path) -> Vec<String> {
    SHIM_TARGETS
        .iter()
        .filter_map(|&(bin_name, _)| {
            #[cfg(windows)]
            let path = dir.join(format!("{bin_name}.cmd"));
            #[cfg(not(windows))]
            let path = dir.join(bin_name);
            path.exists().then(|| bin_name.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_prompt_from_vt100_screen_with_various_prefixes() {
        let mut parser = vt100::Parser::new(24, 80, 0);
        parser.process(b"Welcome to Codex\r\n> audit it for hidden assumptions");
        let extracted = extract_prompt_from_screen(parser.screen()).expect("prompt extracted");
        assert_eq!(extracted.text, "audit it for hidden assumptions");
        assert_eq!(extracted.caret_offset, extracted.text.chars().count());

        let mut parser2 = vt100::Parser::new(24, 80, 0);
        parser2.process("│ ❯ check for stuff that shouldn't break".as_bytes());
        let extracted2 = extract_prompt_from_screen(parser2.screen()).expect("boxed prompt");
        assert_eq!(extracted2.text, "check for stuff that shouldn't break");
    }

    #[test]
    fn computes_exact_backspace_and_replacement_bytes() {
        let prompt = "audit it for hidden assumptions";
        let start = prompt.find("hidden assumptions").unwrap();
        let end = start + "hidden assumptions".len();
        let bytes = compute_pty_replacement_bytes(prompt, start, end, "implicit invariants").unwrap();
        assert_eq!(&bytes[..18], &[0x7f; 18]);
        assert_eq!(&bytes[18..], b"implicit invariants");
    }

    #[test]
    fn paste_filter_suppresses_tab_inside_bracketed_paste() {
        let mut f = PasteAwareInputFilter::default();
        assert!(f.should_intercept_tab(b"\t"));
        assert!(!f.should_intercept_tab(b"\x1b[200~hello"));
        assert!(!f.should_intercept_tab(b"\t"));
        assert!(!f.should_intercept_tab(b"world\x1b[201~"));
        assert!(f.should_intercept_tab(b"\t"));
    }

    #[test]
    fn shims_install_list_and_uninstall_cleanly() {
        let dir = std::env::temp_dir().join(format!("megacook-shims-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let written = install_shims(&dir).expect("install shims");
        assert_eq!(written.len(), SHIM_TARGETS.len());
        assert_eq!(installed_shims(&dir).len(), SHIM_TARGETS.len());
        let removed = uninstall_shims(&dir).expect("uninstall shims");
        assert_eq!(removed.len(), SHIM_TARGETS.len());
        assert!(installed_shims(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
