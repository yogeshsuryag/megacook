# megacook

Native, context-aware prompt precision assistant and floating overlay for coding agents — built in Rust on [Rune](https://github.com/anomalyco/rune).

`megacook` reads the active coding-agent chat context and the prompt you are typing, surfaces sharper technical terminology in a compact non-focus-stealing overlay, defaults to Lauren Tan (@poteto)'s 43 prompt engineering & game-design terms, and lets you add AI-suggested terms to your personal vocabulary.

---

## Features

- **Shared-state native desktop app + auto-hiding floating overlay**: One shared `AppState` drives both the main Vocabulary/Agents/Composer window and the floating overlay via Rune's `open_shared_window`. The overlay stays hidden until an allowlisted coding agent is focused and has at least one non-dismissed suggestion.
- **Two-pass suggestion engine**:
  - **Offline instant pass**: Zero-latency local matcher over your vocabulary (starts with poteto's 43 terms).
  - **Debounced AI pass**: Runs on typing pauses in a background thread with stale cancellation, LRU caching, rate limiting, and a one-click **AI On / Off** toggle, using your installed coding agent CLI's existing quota and the active chat context.
- **Strict privacy & verified in-place Accept**:
  - Checks the app allowlist **before** connecting to OS accessibility APIs or reading any text.
  - Refuses password / secure text fields on every OS (AT-SPI2 `ROLE_PASSWORD_TEXT`, macOS `AXSecureTextField` role/subrole, Windows `CurrentIsPassword()`).
  - Atomic pause flag stops background observation immediately and hides the overlay.
  - **Verified Accept** re-checks that the exact same allowlisted app/field is still focused and still holds the expected draft before writing — never writes into an arbitrary window.
  - Persistent dismissals stay dismissed across subsequent keystrokes for the current draft/session.
- **Native Composer & Vocabulary Manager**:
  - Real editable text field in the **Composer** tab (accepting updates the Composer draft directly without touching other apps).
  - Live search and inline **Add / Edit / Delete** in the **Vocabulary** tab.
- **Modifier global shortcuts + Hyprland / Wayland CLI commands**:
  - Dynamically registers `Ctrl+Alt+Enter` (Accept), `Ctrl+Alt+Backspace` (Dismiss), and `Ctrl+Alt+A` (+Vocab) — or `Cmd+Alt+...` on macOS — **only while the overlay is visible**, and unregisters them as soon as it hides.
  - Exposes `megacook accept`, `megacook dismiss`, `megacook add-top`, and `megacook toggle-pause` over local IPC for Hyprland / Sway keybinds.

---

## Build & Run

Requires a recent Rust toolchain (Rune currently targets nightly / rustc >= 1.99).

```bash
cd megacook
cargo build --release

# Launch main window + shared auto-hiding floating overlay
./target/release/megacook

# Launch floating overlay only
./target/release/megacook overlay

# Launch native Composer prefilled from clipboard (ideal for terminal CLIs)
./target/release/megacook composer

# CLI analysis (offline, or --ai to use installed agent CLI quota)
./target/release/megacook analyze "Don't guess why it's slow, fix these confusing flags"
./target/release/megacook analyze --ai --agent cursor "Add realistic bounced lighting"

# Preview & install fail-open hooks + portable SKILL.md
./target/release/megacook install --agent all --dry-run
./target/release/megacook install --agent all

# Check detected agents, hooks, skills, and active chat context
./target/release/megacook status
```

### Hyprland / Omarchy Linux Keybinds

On Wayland/Hyprland, add these binds to `~/.config/hypr/bindings.conf` (or `hyprland.conf`) for instant keyboard control without relying on the XDG GlobalShortcuts portal:

```ini
bind = CTRL ALT, Return, exec, megacook accept
bind = CTRL ALT, BackSpace, exec, megacook dismiss
bind = CTRL ALT, A, exec, megacook add-top
bind = CTRL ALT, P, exec, megacook toggle-pause
```

For live draft reading and in-place replacement on Linux, ensure AT-SPI2 is enabled for Electron/Chromium apps (`ACCESSIBILITY_ENABLED=1`) and `wl-clipboard` / `wtype` (Wayland) or `xclip` / `xdotool` (X11) are available for the clipboard fallback.

---

## Supported Coding Agents

| Agent | Hook / Plugin | Skill Path | Local Session Reader |
| --- | --- | --- | --- |
| **Codex** | `~/.codex/hooks.json` (`hooks.UserPromptSubmit`) | `~/.agents/skills/megacook/SKILL.md` | `~/.codex/sessions/**/rollout-*.jsonl`, `history.jsonl`, + hook `transcript_path` |
| **Cursor** | `~/.cursor/hooks.json` (`version: 1`, `hooks.beforeSubmitPrompt`) | `~/.cursor/skills/megacook/SKILL.md` | `~/.cursor/projects/*/agent-transcripts/*.jsonl` + hook `transcript_path` |
| **Grok Build** | `~/.grok/hooks/megacook.json` (`hooks.UserPromptSubmit`) | `~/.grok/skills/megacook/SKILL.md` | Hook `UserPromptSubmit` + `transcript_path` (internal session storage is opaque) |
| **Antigravity (agy)** | `~/.gemini/config/hooks.json` (`megacook.PreInvocation`, prints `{}`) | `~/.agents/skills/megacook/SKILL.md` | Hook `PreInvocation` + `transcript_path` (internal session storage is opaque) |
| **OpenCode** | `~/.config/opencode/plugins/megacook.js` (`chat.message`) | `~/.config/opencode/skills/megacook/SKILL.md` | `~/.local/share/opencode/opencode.db` (`session`/`message`/`part`) |
| **T3 Code** | Inherits hooks from underlying agent | `~/.agents/skills/megacook/SKILL.md` | `~/.t3/userdata/statev2.sqlite` (`projection_threads`/`projection_thread_messages`) + Codex fallback |

All JSON hook installers refuse to overwrite malformed JSON or JSONC (comments / trailing commas) and preserve other hooks on both install and uninstall.

---

## Platform Support & Limitations

- **Linux (Hyprland / Sway / X11)**: Full build, unit & integration tests, and headless Rune PNG rendering verified on Linux. Active window detection uses `hyprctl`, `swaymsg`, or `xdotool`; live draft reading/writing uses AT-SPI2 over D-Bus (`zbus`). Live desktop AT-SPI2 interaction with Electron apps depends on accessibility being enabled in the target app.
- **Windows**: `src/platform/windows.rs` (Win32 `GetForegroundWindow` + `QueryFullProcessImageNameW` + UI Automation `ValuePattern`/`TextPattern` + `CurrentIsPassword()`) is typechecked against `windows 0.61` for `x86_64-pc-windows-msvc`, but has not been run on a live Windows desktop here.
- **macOS**: `src/platform/macos.rs` (`AXIsProcessTrusted`, `AXUIElement`, `AXSecureTextField` role/subrole guard, `osascript` frontmost app + title) is typechecked for `aarch64-apple-darwin`, but has not been run on a live macOS desktop here (requires Accessibility permission in System Settings).
- **Terminal CLIs**: Live accessibility reading inside terminal emulators is off by default; use `megacook composer` or enable terminal title matching in `PrivacyPolicy`.
- **Agent CLIs**: Real agent CLIs (Codex, Cursor, Grok Build, Antigravity, OpenCode, T3 Code) are not installed in this build environment, so hook payloads and AI CLI calls are verified against official documentation and integration-tested with fake platform/AI harnesses.
