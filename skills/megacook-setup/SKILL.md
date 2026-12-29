---
name: megacook-setup
description: Download, install, and configure megacook (native prompt precision assistant and ghost overlay) on macOS, Linux (Wayland/Hyprland & X11), or Windows, including agent hooks, accessibility permissions, and diagnostics.
---

# megacook Setup Skill

Follow this skill to install and configure **megacook** on the user's machine from a GitHub release, a local checkout, or a source zip archive.

Default repository: `https://github.com/yogeshsuryag/megacook` (override with `MEGACOOK_REPO`).

---

## 1. Choose the Install Source

### Option A — From GitHub Releases (once published)
- **macOS / Linux:**
  ```bash
  curl -fsSL "${MEGACOOK_REPO:-https://github.com/yogeshsuryag/megacook}/raw/main/install.sh" | bash
  ```
- **Windows (PowerShell):**
  ```powershell
  $repo = if ($env:MEGACOOK_REPO) { $env:MEGACOOK_REPO } else { "https://github.com/yogeshsuryag/megacook" }
  irm "$repo/raw/main/install.ps1" | iex
  ```

### Option B — From a Local Git Checkout
- **macOS / Linux:**
  ```bash
  ./install.sh --local /path/to/megacook
  ```
- **Windows (PowerShell):**
  ```powershell
  .\install.ps1 -Local C:\path\to\megacook
  ```

### Option C — From a Source Zip (`megacook-v2.zip`)
- **macOS / Linux:**
  ```bash
  ./install.sh --zip /path/to/megacook-v2.zip
  # Or extract manually and run: cargo install --path ./megacook
  ```
- **Windows (PowerShell):**
  ```powershell
  .\install.ps1 -Zip C:\path\to\megacook-v2.zip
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

## 3. Platform Permissions & Compositor Rules

### Linux (Hyprland / Wayland & X11)
1. **Accessibility (AT-SPI2):** Ensure `at-spi2-core` is running so megacook can read focused prompt drafts and character coordinates in editors. For Electron-based editors (Cursor, Grok Build, t3code), launch with `--force-renderer-accessibility` if inline ghost text falls back to the strip.
2. **Wayland Layer Shell & Hyprland Rules:** Rune uses `zwlr_layer_shell_v1` for click-through overlays when supported. Add optional blur/opacity rules to `~/.config/hypr/hyprland.conf`:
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
