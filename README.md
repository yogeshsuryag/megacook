# megacook

Native, always-on prompt precision assistant and floating overlay for coding agents — built in Rust on [Rune](https://github.com/anomalyco/rune).

Like Raycast, `megacook` starts quietly at login, stays running in the background (with a system tray / menu-bar icon and global hotkey), idles cheaply when no coding agent is open, and activates automatically whenever any of the 6 supported coding agents (**Codex, Cursor, Grok Build, Antigravity, t3code, opencode**) is open — CLI or GUI — across **Linux, Windows, and macOS**.

---

## Install & Uninstall

The installers download the prebuilt `v0.1.0` release binary for your OS and CPU from [GitHub Releases](https://github.com/yogeshsuryag/megacook/releases/latest), verify it against `SHA256SUMS`, and install it. No Rust toolchain is needed. If no matching prebuilt binary can be downloaded, they fall back to building from source with cargo (Rust >= 1.99).

| Platform | Release asset |
|---|---|
| Linux x86_64 | `megacook-x86_64-unknown-linux-gnu.tar.gz` |
| macOS Apple Silicon | `megacook-aarch64-apple-darwin.tar.gz` |
| macOS Intel | `megacook-x86_64-apple-darwin.tar.gz` |
| Windows x86_64 | `megacook-x86_64-pc-windows.zip` |

All assets are listed with checksums in `SHA256SUMS`.

### Linux / macOS
```bash
# Download and install the prebuilt binary, app entry (.desktop + icons / ~/Applications/megacook.app),
# login autostart, coding-agent hooks, and automatic CLI wrapper shims (opt out with --no-shims or --no-autostart)
curl -fsSL https://raw.githubusercontent.com/yogeshsuryag/megacook/main/install.sh | bash

# From a checkout: --local builds from source; --from-source forces a cargo build; --zip installs from a source zip
bash install.sh --local

# Remove everything cleanly (binary, app entry, autostart, icons, shims, and shell PATH block)
bash install.sh --uninstall
```

### Windows (PowerShell)
```powershell
# Installs the prebuilt megacook.exe (CLI) + megacook-gui.exe (zero-console GUI launcher), Start Menu shortcut,
# HKCU Run autostart, hooks, and automatic CLI shims (opt out with -NoShims or -NoAutostart)
irm https://raw.githubusercontent.com/yogeshsuryag/megacook/main/install.ps1 | iex

# From a checkout: -Local builds from source; -FromSource forces a cargo build; -Zip installs from a source zip
.\install.ps1 -Local

# Remove everything cleanly
.\install.ps1 -Uninstall
```

### Setup skill for coding agents

Agents can install the optional setup skill with `npx skills add yogeshsuryag/megacook --skill setup-megacook` (source: [`skills/setup-megacook/SKILL.md`](skills/setup-megacook/SKILL.md)). megacook itself does not need any skill to work.

Release binaries are unsigned, so Windows SmartScreen and macOS Gatekeeper may warn on first launch.

---

## Always-On Background Behavior

- **Launch at login**: Starts hidden with `--background` (toggle anytime in **Settings -> General -> Launch at login**).
- **Close-to-hide & single-instance**: Closing the Vocabulary or Settings window hides it without quitting. Launching `megacook` again opens and focuses the existing instance's Vocabulary window.
- **Global launcher hotkey**: Press **`Ctrl+Alt+M`** (Linux/Windows) or **`Cmd+Alt+M`** (macOS) from anywhere to open Vocabulary (configurable in **Settings -> General -> Shortcuts**).
- **System tray / menu bar**: Open Vocabulary, Settings, Pause/Resume observation, or Quit.
- **Clean exit**: Run `megacook quit` or choose **Quit megacook** from the tray menu.
- **Cheap idle**: Automatically detects running agent processes (`/proc` on Linux, `ps` on macOS, Win32 ToolHelp on Windows) and skips all OS accessibility polling when none of the 6 GUI agents are open.
- **Automatic CLI wrapping**: The installer sets up reversible shims for `codex`, `cursor-agent`, `grok`, `agy`, and `opencode` (auto-starting the background daemon if it isn't running yet). If you launch a CLI agent unwrapped, megacook shows a single one-time hint.

---

## Why Each OS Permission Is Needed

- **macOS Accessibility**: Needed only so megacook can read the prompt box and character caret coordinates inside your enabled GUI coding agents. megacook checks the allowlist *before* querying Accessibility, refuses secure/password fields, and never logs keystrokes. Because `install.sh` ad-hoc signs `~/Applications/megacook.app`, macOS Gatekeeper may ask you to confirm on first launch (unsigned / ad-hoc app).
- **Linux AT-SPI2**: Standard D-Bus accessibility bus used to read/replace prompt drafts in GTK and Electron/Chromium editors.
- **Windows UI Automation & SmartScreen**: UIA works without elevation for standard apps (do not run your editor as Administrator while megacook runs unelevated). Unsigned release builds may show a one-time SmartScreen prompt until signed with a code-signing certificate (optional signing hooks are built into `.github/workflows/release.yml`).
