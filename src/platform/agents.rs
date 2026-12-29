//! Lightweight cross-platform process detector for the 6 supported coding agents
//! (Codex, Cursor, Grok Build, Antigravity, t3code, opencode).
//!
//! Used by the background observer loop so megacook idles cheaply (~2s sleep, zero accessibility
//! calls) whenever none of the 6 agents are running, and wakes immediately when one opens.
//! Also detects unwrapped CLI agents so megacook can surface a single one-time setup hint.

use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunningAgents {
    /// GUI agent IDs currently running (detected by process / executable identity).
    pub gui_agents: Vec<&'static str>,
    /// CLI agent IDs currently running (detected by process name).
    pub cli_agents: Vec<&'static str>,
}

impl RunningAgents {
    pub fn has_any_gui(&self) -> bool {
        !self.gui_agents.is_empty()
    }

    pub fn has_any(&self) -> bool {
        !self.gui_agents.is_empty() || !self.cli_agents.is_empty()
    }
}

fn classify_process_name(comm_lower: &str, cmdline_lower: &str, gui: &mut BTreeSet<&'static str>, cli: &mut BTreeSet<&'static str>) {
    // Skip megacook itself
    if comm_lower.contains("megacook") {
        return;
    }
    // Cursor IDE vs cursor-agent CLI
    if comm_lower == "cursor-agent" || cmdline_lower.contains("cursor-agent") {
        cli.insert("cursor");
    } else if comm_lower == "cursor" || comm_lower == "cursor.exe" || cmdline_lower.contains("/cursor.app/") || cmdline_lower.contains("cursor/resources/app") {
        gui.insert("cursor");
    }

    // Codex CLI vs Codex desktop app
    if comm_lower == "codex" || comm_lower == "codex.exe" {
        if cmdline_lower.contains("codex.app") || cmdline_lower.contains("electron") {
            gui.insert("codex");
        } else {
            cli.insert("codex");
        }
    } else if cmdline_lower.contains("@openai/codex") {
        cli.insert("codex");
    } else if cmdline_lower.contains("codex.app") {
        gui.insert("codex");
    }

    // Grok Build CLI vs Grok Build desktop app
    if comm_lower == "grok" || comm_lower == "grok.exe" {
        cli.insert("grok-build");
    } else if comm_lower.contains("grok-build") || comm_lower.contains("grok build") || cmdline_lower.contains("grok build.app") || cmdline_lower.contains("@xai-official/grok") {
        if cmdline_lower.contains("@xai-official/grok") {
            cli.insert("grok-build");
        } else {
            gui.insert("grok-build");
        }
    }

    // Antigravity IDE vs agy CLI
    if comm_lower == "agy" || comm_lower == "agy.exe" {
        cli.insert("antigravity");
    } else if comm_lower.contains("antigravity") || cmdline_lower.contains("antigravity") {
        gui.insert("antigravity");
    }

    // t3code desktop (Electron)
    if comm_lower.contains("t3code") || comm_lower.contains("t3 code") || cmdline_lower.contains("t3code") || cmdline_lower.contains("t3-code") {
        gui.insert("t3code");
    }

    // opencode TUI vs OpenCode Desktop
    if comm_lower == "opencode-desktop" || comm_lower == "opencode-desktop.exe" || cmdline_lower.contains("opencode.app") {
        gui.insert("opencode");
    } else if comm_lower == "opencode" || comm_lower == "opencode.exe" {
        cli.insert("opencode");
    }
}

/// Detect which of the 6 supported coding agents are currently running on this machine.
pub fn detect_running_agents() -> RunningAgents {
    let mut gui = BTreeSet::new();
    let mut cli = BTreeSet::new();

    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(s) = name.to_str() else { continue };
                if !s.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let proc_path = entry.path();
                let comm = std::fs::read_to_string(proc_path.join("comm"))
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if comm.is_empty() {
                    continue;
                }
                // Only read cmdline for node/electron/relevant binaries to keep scan < 1ms.
                let cmdline = if comm == "node"
                    || comm == "electron"
                    || comm == "codex"
                    || comm == "cursor"
                    || comm == "grok"
                    || comm == "opencode"
                    || comm == "agy"
                    || comm.contains("t3")
                    || comm.contains("antigravity")
                {
                    std::fs::read(proc_path.join("cmdline"))
                        .map(|b| {
                            String::from_utf8_lossy(&b)
                                .replace('\0', " ")
                                .to_ascii_lowercase()
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                classify_process_name(&comm, &cmdline, &mut gui, &mut cli);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("ps")
            .args(["-A", "-o", "comm="])
            .output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let full = line.trim().to_ascii_lowercase();
                if full.is_empty() {
                    continue;
                }
                let base = full.rsplit('/').next().unwrap_or(&full);
                classify_process_name(base, &full, &mut gui, &mut cli);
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
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut pe = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if Process32FirstW(snap, &mut pe).is_ok() {
                    loop {
                        let len = pe
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(pe.szExeFile.len());
                        let exe = String::from_utf16_lossy(&pe.szExeFile[..len]).to_ascii_lowercase();
                        classify_process_name(&exe, &exe, &mut gui, &mut cli);
                        if Process32NextW(snap, &mut pe).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snap);
            }
        }
    }

    RunningAgents {
        gui_agents: gui.into_iter().collect(),
        cli_agents: cli.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_gui_and_cli_agents_accurately() {
        let mut gui = BTreeSet::new();
        let mut cli = BTreeSet::new();
        classify_process_name("cursor", "/usr/share/cursor/cursor", &mut gui, &mut cli);
        classify_process_name("cursor-agent", "cursor-agent", &mut gui, &mut cli);
        classify_process_name("codex", "codex", &mut gui, &mut cli);
        classify_process_name("t3code", "t3code", &mut gui, &mut cli);
        classify_process_name("opencode", "opencode", &mut gui, &mut cli);
        classify_process_name("opencode-desktop", "opencode-desktop", &mut gui, &mut cli);
        classify_process_name("agy", "agy", &mut gui, &mut cli);
        classify_process_name("megacook", "megacook --background", &mut gui, &mut cli);

        assert!(gui.contains("cursor"));
        assert!(gui.contains("t3code"));
        assert!(gui.contains("opencode"));
        assert!(cli.contains("cursor"));
        assert!(cli.contains("codex"));
        assert!(cli.contains("opencode"));
        assert!(cli.contains("antigravity"));
    }
}
