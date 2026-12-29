# megacook

Native, context-aware prompt precision assistant and floating overlay for coding agents — built in Rust on [Rune](https://github.com/anomalyco/rune).

`megacook` works with both **CLI** and **GUI** coding agents across **Linux, Windows, and macOS**, surfacing sharper technical terminology in a compact non-focus-stealing overlay (inline ghost text or fallback strip) and inside wrapped terminal sessions (`megacook run`).

---

## Install

### Linux / macOS
```bash
# Install from source zip (add --with-shims for opt-in CLI wrapper shims)
bash install.sh --zip /path/to/megacook-v3.zip --with-shims
```

### Windows (PowerShell)
```powershell
# Install from source zip (add -WithShims for opt-in CLI wrapper shims)
.\install.ps1 -Zip .\megacook-v3.zip -WithShims
```

---

## CLI Agents (PTY Wrapper & Opt-In Shims)

Accessibility APIs cannot reliably read or edit terminal TUI prompts. Use `megacook run` to wrap any supported CLI agent inside a transparent pseudo-terminal (Unix `openpty` / Windows ConPTY):

```bash
megacook run codex
megacook run cursor-agent
megacook run grok
megacook run agy
megacook run opencode
```

- **Visible-only `Tab` accept**: `Tab` (raw `0x09`, Kitty `CSI 9 u`, xterm `CSI 27;1;9~`) is only intercepted when a suggestion is visibly shown (either in the GUI overlay or the standalone dim bottom-row terminal hint when the GUI daemon is not running), the caret is at end-of-line, no bracketed paste is active, and no `/` or `@` completion menu is open.
- **Safe replacement**: Strips all control characters/newlines, counts Backspaces by Unicode grapheme cluster, and uses bracketed paste (`ESC[200~` ... `ESC[201~`) when the child TUI enabled it.
- **Transparent passthrough**: Non-TTY pipes, non-interactive subcommands (`exec`, `run`, `mcp`, `login`, `--version`, `--help`, etc.), and nested calls exec the real binary directly.
- **Opt-in shell shims**: Run `megacook shim install` / `megacook shim status` / `megacook shim uninstall`. Prepend the shims directory ahead of real binaries on `PATH`.
- **Privacy**: Only observes the explicitly wrapped session. No system-wide keyboard hook or keylogger; keystrokes are never written to disk.

---

## Supported Coding Agents (CLI + GUI)

| Agent | CLI Form | GUI Form | Hook / Plugin | Local Session Reader |
| --- | --- | --- | --- | --- |
| **Codex** (OpenAI) | `codex` TUI | Codex Desktop App | `~/.codex/hooks.json` (`UserPromptSubmit`) | `~/.codex/sessions/**/rollout-*.jsonl` |
| **Cursor** | `cursor-agent` / `agent` | Cursor IDE | `~/.cursor/hooks.json` (`beforeSubmitPrompt`) | `~/.cursor/projects/*/agent-transcripts/*.jsonl` |
| **Grok Build** (xAI) | `grok` | Grok Build Desktop App | `~/.grok/hooks/megacook.json` (`UserPromptSubmit`) | Hook `UserPromptSubmit` + `transcript_path` |
| **Antigravity** (Google) | `agy` | Antigravity IDE | `~/.gemini/config/hooks.json` (`PreInvocation`) | Hook `PreInvocation` + `transcript_path` |
| **T3 Code** | — (GUI / Web only) | T3 Code Desktop App | Inherits underlying agent hooks | `~/.t3/userdata/statev2.sqlite` |
| **OpenCode** | `opencode` TUI | OpenCode Desktop App | `~/.config/opencode/plugins/megacook.js` | `~/.local/share/opencode/opencode.db` |

---

## Commands

```bash
megacook                 # Launch main Vocabulary / Settings window + auto-hiding ghost overlay
megacook overlay         # Launch floating overlay only
megacook settings        # Open Settings window directly
megacook composer        # Open native Composer (prefilled from clipboard)
megacook doctor          # Check OS accessibility, IPC, hooks, and CLI shims
megacook run <agent>     # Run a CLI agent inside the transparent PTY wrapper
megacook shim install    # Install opt-in CLI shims
megacook analyze "<txt>" # Analyze a prompt from the command line (--ai to use agent CLI quota)
```

### Hyprland / Wayland Keybinds

```ini
bind = CTRL ALT, Return, exec, megacook accept
bind = CTRL ALT, K, exec, megacook actions
bind = CTRL ALT, A, exec, megacook add-top
bind = CTRL ALT, BackSpace, exec, megacook dismiss
bind = CTRL ALT, P, exec, megacook toggle-pause
```

---

## Security & Privacy

- **Authenticated local IPC**: Unix domain sockets use `0700` parent dir + `0600` socket permissions; all IPC requests (including Windows loopback TCP and per-session PTY callbacks) require a per-user random 256-bit token stored in `<config_dir>/ipc.token` (`0600` on Unix).
- **Allowlist-first GUI reading**: Checks the app allowlist before querying OS accessibility APIs, refuses password/secure fields on all 3 OSes, verifies accessibility writes actually changed the target field, never runs select-all + paste on terminals, skips paste fallback if the clipboard contains non-text data (images/files), and restores the clipboard via an RAII guard on both success and failure.
