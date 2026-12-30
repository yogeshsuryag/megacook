---
name: setup-megacook
description: Download and install megacook (native prompt precision assistant and ghost overlay) on macOS, Linux (Wayland/Hyprland & X11), or Windows, including agent hooks, accessibility permissions, and diagnostics.
---

# setup-megacook — megacook Setup Skill

Use this skill when asked to download, install, update, or uninstall **megacook** on a user's machine. megacook works fully without this skill; the skill only installs it. By default the installers download the prebuilt release binary for the user's OS and CPU from GitHub Releases and verify its SHA256, so Rust is not required. They fall back to building from source with cargo only if no matching prebuilt binary can be downloaded.

Default repository: `https://github.com/yogeshsuryag/megacook` (override with `MEGACOOK_REPO`).

---

## 0. Get This Skill (optional)

Any agent can install this setup skill with Vercel's skills CLI:

```bash
npx skills add yogeshsuryag/megacook --skill setup-megacook
```

`npx skills add yogeshsuryag/megacook` lists the skills in the repository.

---

## 1. Choose the Install Source

### Option A — Prebuilt release binaries (default, recommended)
- **macOS / Linux:**
  ```bash
  curl -fsSL "${MEGACOOK_REPO:-https://github.com/yogeshsuryag/megacook}/raw/main/install.sh" | bash
  ```
- **Windows (PowerShell):**
  ```powershell
  $repo = if ($env:MEGACOOK_REPO) { $env:MEGACOOK_REPO } else { "https://github.com/yogeshsuryag/megacook" }
  irm "$repo/raw/main/install.ps1" | iex
  ```

To force a source build instead, add `--from-source` (macOS/Linux) or `-FromSource` (Windows).

### Option B — From a Local Git Checkout (builds from source)
- **macOS / Linux:**
  ```bash
  ./install.sh --local /path/to/megacook
  ```
- **Windows (PowerShell):**
  ```powershell
  .\install.ps1 -Local C:\path\to\megacook
  ```

### Option C — From a Source Zip (`megacook-v3.zip`)
- **macOS / Linux (after unzipping `megacook-v3.zip`):**
  ```bash
  unzip megacook-v3.zip
  cd megacook && bash install.sh --local .
  # Add --with-shims to also install opt-in PTY shims for CLI agents
  ```
  Or directly from the zip if you already have `install.sh`:
  ```bash
  bash install.sh --zip /path/to/megacook-v3.zip
  ```
- **Windows (PowerShell, after extracting `megacook-v3.zip`):**
  ```powershell
  Expand-Archive megacook-v3.zip -DestinationPath .
  cd megacook; .\install.ps1 -Local .
  # Add -WithShims to also install opt-in PTY shims for CLI agents
  ```

> **Build prerequisites (source builds only):** Rust toolchain >= 1.99 (`rustup update stable`). On Linux, ensure Wayland/X11 & D-Bus dev libs are installed (`libdbus-1-dev`, `libxkbcommon-dev`, `libwayland-dev`).

---

## 2. Install Agent Hooks & Prompt Skill

After `megacook` is on `PATH`:

```bash
# Preview changes first (optional)
megacook install --agent all --dry-run

# Install fail-open hooks + the portable megacook prompt skill for all detected agents
megacook install --agent all
```

To install for a single agent: `megacook install --agent <cursor|codex|opencode|grok-build|antigravity|t3code>`.
To remove cleanly without touching other hooks: `megacook uninstall --agent all`.

---

## 2b. CLI & GUI Agent Support

- **GUI apps** (Cursor IDE, Codex desktop app, Grok Build desktop app, OpenCode desktop, Antigravity IDE, T3 Code desktop/web) are observed automatically via OS accessibility (AT-SPI2 on Linux, UIA on Windows, AXUIElement on macOS) with inline ghost text and caret/range bounds.
- **CLI / TUI agents** (`codex`, `cursor-agent`, `grok`, `agy`, `opencode`) run through megacook's transparent PTY wrapper (no system-wide keylogger, never writes keystrokes to disk):
  ```bash
  megacook run codex
  megacook run cursor-agent
  megacook run grok
  megacook run agy
  megacook run opencode
  ```
  Press `Tab` while a suggestion is active to replace in-place inside that PTY; otherwise `Tab` passes through untouched.
- **Optional shell shims** (opt-in):
  ```bash
  megacook shim install   # writes wrappers to ~/.local/share/megacook/shims (or %LOCALAPPDATA%\megacook\shims)
  megacook shim status
  megacook shim uninstall
  ```

---

## 3. Platform Permissions & Compositor Rules

### Linux (Hyprland / Wayland & X11)
1. **Accessibility (AT-SPI2):** Ensure `at-spi2-core` is running so megacook can read focused prompt drafts and character coordinates in editors. For Electron-based desktop editors (Cursor, t3code, Antigravity), launch with `--force-renderer-accessibility` if inline ghost text falls back to the strip. CLI agents (Codex, opencode, Grok Build) automatically use the compact fallback strip above the terminal prompt.
2. **Wayland Layer Shell, Shortcuts & Hyprland Rules:** megacook uses Rune's native `OverlaySpec` (`zwlr_layer_shell_v1` on Wayland) for click-through overlays. On Wayland, modifier shortcuts (`Ctrl+Alt+Enter` to accept, `Ctrl+Alt+K` for actions, `Ctrl+Alt+A` to add to vocab, `Ctrl+Alt+Backspace` to dismiss) are registered once through the portal without grabbing bare `Tab` or `Esc`. Add optional blur/opacity rules to `~/.config/hypr/hyprland.conf`:
   ```ini
   # Optional: frosted blur behind megacook overlays and launcher
   layerrule = blur, megacook
   windowrulev2 = float, class:^(megacook)$
   windowrulev2 = opacity 0.92 0.90, class:^(megacook)$

   # Optional: compositor-level IPC keybinds (useful if Wayland portal blocks global shortcuts)
   bind = CTRL ALT, Return, exec, megacook accept
   bind = CTRL ALT, K, exec, megacook actions
   bind = CTRL ALT, A, exec, megacook add-top
   bind = CTRL ALT, BackSpace, exec, megacook dismiss
   bind = CTRL ALT, P, exec, megacook toggle-pause
   ```
3. **Clipboard / Fallback Paste Helpers:** On Wayland install `wl-clipboard` (and optionally `wtype`); on X11 install `xclip` (and optionally `xdotool`).

### macOS
1. Open **System Settings -> Privacy & Security -> Accessibility** and enable **megacook** (and your terminal if launching from CLI).
2. If global `Tab` interception is restricted on your macOS setup, megacook automatically falls back to `Cmd+Alt+Enter` for Accept.

### Windows
1. Windows UI Automation works out of the box for non-elevated apps. Do not run your editor as Administrator while megacook runs unelevated (UIPI blocks cross-elevation UIA).
2. Terminals (Windows Terminal running Codex or opencode) automatically use the compact fallback strip above the prompt.

---

## 4. Verify with `megacook doctor`

Run diagnostics and resolve any `[WARN]` or `[FAIL]` items:

```bash
megacook doctor
# Machine-readable output for agents:
megacook doctor --json
```

Then launch megacook:
- `megacook` — opens the Vocabulary Launcher (with the background ghost overlay running)
- `megacook settings` — opens the Settings window directly
- `megacook overlay` — runs only the floating ghost overlay

---

## 5. Always-On Background Mode, Hotkey & Uninstall

- **Background launch at login:** Installed automatically by `install.sh` (Linux `~/.config/autostart/megacook.desktop`, macOS `~/Library/LaunchAgents/tech.hacx.megacook.plist`) and `install.ps1` (Windows `HKCU\...\Run`, launching `megacook-gui.exe --background` with no console flash). Toggle anytime in **Settings -> General -> Launch at login**.
- **Global launcher hotkey:** Press `Ctrl+Alt+M` (Linux/Windows) or `Cmd+Alt+M` (macOS) to open the Vocabulary window from anywhere (configurable in Settings).
- **Close-to-hide & single-instance:** Closing the window hides it without quitting; launching `megacook` again opens the running instance's window.
- **Tray / menu bar & quit:** Use the tray icon menu or run `megacook quit` to stop the background app.
- **Clean uninstall:** Run `bash install.sh --uninstall` (Linux/macOS) or `.\install.ps1 -Uninstall` (Windows).
