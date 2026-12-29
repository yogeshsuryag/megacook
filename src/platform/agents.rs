//! Lightweight cross-platform process detector for the 6 supported coding agents
//! (Codex, Cursor, Grok Build, Antigravity, t3code, opencode).
//!
//! IMPORTANT: Process scanning is used ONLY as:
//! 1. An idle-interval hint (poll foreground window slightly faster when an agent process is alive).
//! 2. Unwrapped interactive CLI detection (only when attached to a real terminal/TTY and NOT
//!    launched under megacook or a desktop app's background server).
//!
//! Accessibility gating itself is ALWAYS driven by the foreground window's app/process identity
//! (`platform::foreground_agent`), so a missed or renamed process can never disable megacook.

use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunningAgents {
    /// Any of the 6 supported agents hinted as running (GUI or CLI).
    pub hinted_agents: Vec<&'static str>,
    /// Interactive CLI agents attached to a real terminal whose parent is NOT megacook.
    pub unwrapped_cli_agents: Vec<&'static str>,
}

impl RunningAgents {
    pub fn has_any(&self) -> bool {
        !self.hinted_agents.is_empty() || !self.unwrapped_cli_agents.is_empty()
    }
}

/// Verified desktop & CLI identifiers across Linux, macOS, and Windows:
/// - Cursor:      macOS bundle `com.todesktop.230313mzl4w4u92`, exe `Cursor` / `Cursor.exe` / `cursor`; CLI `cursor-agent`
/// - Codex:       macOS bundle `com.openai.codex`, exe `Codex` / `Codex.exe` / `codex`; CLI `codex` / `@openai/codex`
/// - opencode:    macOS/Linux bundle `ai.opencode.desktop`, exe `OpenCode` / `OpenCode.exe` / `opencode-desktop`; CLI `opencode`
/// - t3code:      macOS bundle `com.t3tools.t3code` (`.dev`), exe `T3 Code` / `T3 Code.exe` / `t3code`; desktop Electron app
/// - Antigravity: macOS bundle `com.google.antigravity`, exe `Antigravity` / `Antigravity.exe` / `antigravity`; CLI `agy`
/// - Grok Build:  exe `Grok Build` / `grok-build` / `grok-build-desktop`; CLI `grok` / `@xai-official/grok`
fn is_server_subcommand(cmdline_lower: &str) -> bool {
    cmdline_lower.contains("mcp-server")
        || cmdline_lower.contains("app-server")
        || cmdline_lower.contains(" --serve")
        || cmdline_lower.contains(" serve")
        || cmdline_lower.contains("language-server")
}

fn match_hinted_agent(exe_name_lower: &str, cmdline_lower: &str) -> Option<&'static str> {
    if exe_name_lower.contains("megacook") {
        return None;
    }
    if exe_name_lower == "cursor"
        || exe_name_lower == "cursor.exe"
        || exe_name_lower == "cursor-agent"
        || cmdline_lower.contains("/cursor.app/")
        || cmdline_lower.contains("com.todesktop.230313mzl4w4u92")
    {
        return Some("cursor");
    }
    if exe_name_lower == "codex"
        || exe_name_lower == "codex.exe"
        || cmdline_lower.contains("codex.app")
        || cmdline_lower.contains("com.openai.codex")
        || cmdline_lower.contains("@openai/codex")
    {
        return Some("codex");
    }
    if exe_name_lower == "opencode"
        || exe_name_lower == "opencode.exe"
        || exe_name_lower.starts_with("opencode-desk")
        || cmdline_lower.contains("opencode.app")
        || cmdline_lower.contains("ai.opencode.desktop")
    {
        return Some("opencode");
    }
    if exe_name_lower.contains("t3code")
        || exe_name_lower.contains("t3 code")
        || cmdline_lower.contains("t3code")
        || cmdline_lower.contains("t3-code")
        || cmdline_lower.contains("com.t3tools.t3code")
    {
        return Some("t3code");
    }
    if exe_name_lower == "agy"
        || exe_name_lower == "agy.exe"
        || exe_name_lower.contains("antigravity")
        || cmdline_lower.contains("antigravity")
        || cmdline_lower.contains("com.google.antigravity")
    {
        return Some("antigravity");
    }
    if exe_name_lower == "grok"
        || exe_name_lower == "grok.exe"
        || exe_name_lower.contains("grok-build")
        || exe_name_lower.contains("grok build")
        || cmdline_lower.contains("grok build.app")
        || cmdline_lower.contains("@xai-official/grok")
    {
        return Some("grok-build");
    }
    None
}

/// Classify a process as an interactive CLI agent candidate (returns agent id).
/// Caller MUST additionally verify:
/// 1. Process is attached to a real terminal/TTY (or launched by a terminal/shell on Windows).
/// 2. No ancestor process is `megacook` (and env does not have `MEGACOOK_SHIM_ACTIVE=1`).
fn match_cli_candidate(exe_name_lower: &str, cmdline_lower: &str) -> Option<&'static str> {
    if exe_name_lower.contains("megacook") || is_server_subcommand(cmdline_lower) {
        return None;
    }
    // Exclude desktop app bundles / Electron / Tauri GUI binaries
    if cmdline_lower.contains(".app/contents/macos/")
        || cmdline_lower.contains("electron")
        || exe_name_lower.starts_with("opencode-desk")
    {
        return None;
    }
    if exe_name_lower == "cursor-agent"
        || exe_name_lower == "cursor-agent.exe"
        || cmdline_lower.contains("cursor-agent")
    {
        return Some("cursor");
    }
    if exe_name_lower == "codex"
        || exe_name_lower == "codex.exe"
        || cmdline_lower.contains("@openai/codex")
    {
        return Some("codex");
    }
    if exe_name_lower == "opencode" || exe_name_lower == "opencode.exe" {
        return Some("opencode");
    }
    if exe_name_lower == "grok"
        || exe_name_lower == "grok.exe"
        || cmdline_lower.contains("@xai-official/grok")
    {
        return Some("grok-build");
    }
    if exe_name_lower == "agy" || exe_name_lower == "agy.exe" {
        return Some("antigravity");
    }
    None
}

/// Parse `(ppid, tty_nr)` from Linux `/proc/<pid>/stat`.
/// Handles process names containing spaces or parentheses by splitting on the final `')'`.
#[cfg(any(target_os = "linux", test))]
fn parse_linux_stat_ppid_tty(stat: &str) -> Option<(u32, i32)> {
    let close_paren = stat.rfind(')')?;
    let rest = stat.get(close_paren + 1..)?.trim();
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?; // field 3: state
    let ppid: u32 = fields.next()?.parse().ok()?; // field 4: ppid
    let _pgrp = fields.next()?; // field 5: pgrp
    let _session = fields.next()?; // field 6: session
    let tty_nr: i32 = fields.next()?.parse().ok()?; // field 7: tty_nr
    Some((ppid, tty_nr))
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows", test))]
fn has_megacook_ancestor(pid: u32, procs: &HashMap<u32, (u32, String)>) -> bool {
    let mut cur = pid;
    for _ in 0..5 {
        let Some((ppid, _)) = procs.get(&cur) else {
            break;
        };
        if *ppid == 0 || *ppid == cur {
            break;
        }
        if let Some((_, pname)) = procs.get(ppid)
            && pname.contains("megacook")
        {
            return true;
        }
        cur = *ppid;
    }
    false
}

#[cfg(any(target_os = "windows", test))]
fn has_terminal_or_shell_ancestor(pid: u32, procs: &HashMap<u32, (u32, String)>) -> bool {
    const SHELLS: &[&str] = &[
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "bash.exe",
        "sh.exe",
        "zsh.exe",
        "fish.exe",
        "windowsterminal.exe",
        "wt.exe",
        "wezterm-gui.exe",
        "alacritty.exe",
        "mintty.exe",
        "conhost.exe",
    ];
    let mut cur = pid;
    for _ in 0..4 {
        let Some((ppid, _)) = procs.get(&cur) else {
            break;
        };
        if *ppid == 0 || *ppid == cur {
            break;
        }
        if let Some((_, pname)) = procs.get(ppid) {
            if SHELLS.iter().any(|s| pname == s) {
                return true;
            }
            // If spawned by a desktop coding agent (e.g. t3code, Electron, Cursor), not an unwrapped CLI.
            if pname.contains("t3code")
                || pname.contains("t3 code")
                || pname.contains("electron")
                || pname.contains("cursor")
                || pname.contains("antigravity")
            {
                return false;
            }
        }
        cur = *ppid;
    }
    false
}

/// Detect which of the 6 supported coding agents are hinted as running, plus any unwrapped
/// interactive CLI agents attached to a terminal whose parent is not megacook.
pub fn detect_running_agents() -> RunningAgents {
    let mut hinted = BTreeSet::new();
    let mut unwrapped_cli = BTreeSet::new();

    #[cfg(target_os = "linux")]
    {
        struct ProcInfo {
            pid: u32,
            tty_nr: i32,
            exe_name: String,
            cmdline: String,
            shim_active: bool,
        }

        let mut proc_tree: HashMap<u32, (u32, String)> = HashMap::new();
        let mut items: Vec<ProcInfo> = Vec::new();

        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(s) = name.to_str() else { continue };
                let Ok(pid) = s.parse::<u32>() else { continue };
                let proc_path = entry.path();

                // Prefer real executable basename from /proc/<pid>/exe to avoid 15-char /proc/<pid>/comm truncation
                let exe_name = std::fs::read_link(proc_path.join("exe"))
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
                    .or_else(|| {
                        std::fs::read_to_string(proc_path.join("comm"))
                            .ok()
                            .map(|c| c.trim().to_lowercase())
                    })
                    .unwrap_or_default();
                if exe_name.is_empty() {
                    continue;
                }

                let (ppid, tty_nr) = std::fs::read_to_string(proc_path.join("stat"))
                    .ok()
                    .and_then(|st| parse_linux_stat_ppid_tty(&st))
                    .unwrap_or((0, 0));

                proc_tree.insert(pid, (ppid, exe_name.clone()));

                let cmdline = std::fs::read(proc_path.join("cmdline"))
                    .map(|bytes| {
                        bytes
                            .split(|&b| b == 0)
                            .filter(|s| !s.is_empty())
                            .map(|s| String::from_utf8_lossy(s).to_lowercase())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();

                let shim_active = tty_nr != 0
                    && std::fs::read(proc_path.join("environ"))
                        .map(|b| {
                            b.split(|&x| x == 0)
                                .any(|kv| kv == b"MEGACOOK_SHIM_ACTIVE=1")
                        })
                        .unwrap_or(false);

                items.push(ProcInfo {
                    pid,
                    tty_nr,
                    exe_name,
                    cmdline,
                    shim_active,
                });
            }
        }

        for item in &items {
            if let Some(agent) = match_hinted_agent(&item.exe_name, &item.cmdline) {
                hinted.insert(agent);
            }
            if item.tty_nr != 0
                && !item.shim_active
                && let Some(cli_agent) = match_cli_candidate(&item.exe_name, &item.cmdline)
                && !has_megacook_ancestor(item.pid, &proc_tree)
            {
                unwrapped_cli.insert(cli_agent);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("ps")
            .args(["-eo", "pid=,ppid=,tty=,comm=,args="])
            .output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut proc_tree: HashMap<u32, (u32, String)> = HashMap::new();
            let mut rows: Vec<(u32, bool, String, String)> = Vec::new();

            for line in text.lines() {
                let mut parts = line.split_whitespace();
                let Some(pid) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                let Some(ppid) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                let Some(tty) = parts.next() else { continue };
                let Some(comm_raw) = parts.next() else { continue };
                let comm_base = std::path::Path::new(comm_raw)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(comm_raw)
                    .to_lowercase();
                let args_lower = parts.collect::<Vec<_>>().join(" ").to_lowercase();
                let has_tty = tty != "??" && tty != "-";

                proc_tree.insert(pid, (ppid, comm_base.clone()));
                rows.push((pid, has_tty, comm_base, args_lower));
            }

            for (pid, has_tty, comm_base, args_lower) in &rows {
                if let Some(agent) = match_hinted_agent(comm_base, args_lower) {
                    hinted.insert(agent);
                }
                if *has_tty
                    && let Some(cli_agent) = match_cli_candidate(comm_base, args_lower)
                    && !has_megacook_ancestor(*pid, &proc_tree)
                {
                    unwrapped_cli.insert(cli_agent);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        };

        let mut proc_tree: HashMap<u32, (u32, String)> = HashMap::new();
        let mut rows: Vec<(u32, String)> = Vec::new();

        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if Process32FirstW(snap, &mut entry).is_ok() {
                    loop {
                        let len = entry
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(entry.szExeFile.len());
                        let exe = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                        proc_tree.insert(
                            entry.th32ProcessID,
                            (entry.th32ParentProcessID, exe.clone()),
                        );
                        rows.push((entry.th32ProcessID, exe));
                        if Process32NextW(snap, &mut entry).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snap);
            }
        }

        for (pid, exe) in &rows {
            if let Some(agent) = match_hinted_agent(exe, "") {
                hinted.insert(agent);
            }
            if let Some(cli_agent) = match_cli_candidate(exe, "")
                && !has_megacook_ancestor(*pid, &proc_tree)
                && has_terminal_or_shell_ancestor(*pid, &proc_tree)
            {
                unwrapped_cli.insert(cli_agent);
            }
        }
    }

    RunningAgents {
        hinted_agents: hinted.into_iter().collect(),
        unwrapped_cli_agents: unwrapped_cli.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_and_unwrapped_cli_filtering_work() {
        assert_eq!(match_hinted_agent("opencode-deskto", ""), Some("opencode"));
        assert_eq!(match_hinted_agent("codex.exe", ""), Some("codex"));
        assert_eq!(
            match_hinted_agent("electron", "/applications/t3 code.app com.t3tools.t3code"),
            Some("t3code")
        );
        // Background server subcommands are never flagged as interactive unwrapped CLIs
        assert_eq!(match_cli_candidate("codex", "codex app-server"), None);
        assert_eq!(match_cli_candidate("opencode", "opencode serve --port 4096"), None);
        assert_eq!(match_cli_candidate("codex", "codex"), Some("codex"));
    }

    #[test]
    fn parses_linux_stat_ppid_and_tty_with_spaces_in_comm() {
        let stat = "12345 (T3 Code (Alpha)) S 4321 12345 4321 34816 12345 4194304";
        assert_eq!(parse_linux_stat_ppid_tty(stat), Some((4321, 34816)));
        let no_tty = "999 (codex) S 888 999 888 0 0 4194304";
        assert_eq!(parse_linux_stat_ppid_tty(no_tty), Some((888, 0)));
    }

    #[test]
    fn ancestor_checks_exclude_wrapped_and_desktop_spawned_clis() {
        let mut procs = HashMap::new();
        procs.insert(1, (0, "systemd".to_string()));
        procs.insert(10, (1, "bash".to_string()));
        procs.insert(20, (10, "megacook".to_string()));
        procs.insert(30, (20, "codex".to_string()));
        assert!(has_megacook_ancestor(30, &procs));

        procs.insert(40, (10, "codex".to_string()));
        assert!(!has_megacook_ancestor(40, &procs));

        // Windows desktop vs shell ancestor
        let mut win_procs = HashMap::new();
        win_procs.insert(1, (0, "explorer.exe".to_string()));
        win_procs.insert(2, (1, "t3code.exe".to_string()));
        win_procs.insert(3, (2, "codex.exe".to_string()));
        assert!(!has_terminal_or_shell_ancestor(3, &win_procs));

        win_procs.insert(4, (1, "windowsterminal.exe".to_string()));
        win_procs.insert(5, (4, "pwsh.exe".to_string()));
        win_procs.insert(6, (5, "codex.exe".to_string()));
        assert!(has_terminal_or_shell_ancestor(6, &win_procs));
    }
}
