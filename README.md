# megacook

Native, context-aware prompt precision assistant and non-focus-stealing floating overlay for coding agents — built in Rust with Anomaly's [Rune](https://github.com/anomalyco/rune) UI framework.

- **Defaults to Lauren Tan (@poteto)'s 43 agent terms** (16 Engineering + 27 Game Design) and grows as you choose to add novel AI-suggested terms to your personal vocabulary.
- **Knows both your active chat context and the draft you're typing**, then surfaces Grammarly-like suggestions in a floating overlay without stealing focus.
- **Applies accepted suggestions in place** with one keystroke (`Tab` / `Accept`), or via the native Composer fallback for terminal CLIs.
- **Uses your existing coding-agent quota** (Codex, Grok Build, OpenCode, Cursor, Antigravity/agy) with debouncing, stale-request cancellation, LRU caching, rate limiting, and isolated read-only execution — plus an instant zero-latency offline matcher.
- **Strict privacy boundaries**: observes only explicitly allowlisted coding-agent apps, never reads password fields, logs zero keystrokes, sends zero telemetry, keeps drafts strictly in RAM, and is one click to pause.

---

## Quick Start

### Prerequisites

- **Rust 1.99+** (edition 2024; tested with `rustc 1.101.0` via [rustup](https://rustup.rs)).
- **Linux (Omarchy / Arch / Wayland / X11)**:
  - Wayland/X11 & Vulkan/OpenGL headers (`wayland`, `libxkbcommon`, `libx11`, `vulkan-icd-loader`, `fontconfig`, `freetype2`).
  - Optional for clipboard/paste fallback: `wl-clipboard` + `wtype` (Wayland/Hyprland) or `xclip` + `xdotool` (X11).
  - For live draft reading: AT-SPI2 accessibility bus enabled (`at-spi2-core`).
- **Windows**:
  - MSVC Build Tools (Visual Studio 2022+ C++ workload). Uses native Windows UI Automation (`IUIAutomation`) — no extra permissions required.
- **macOS**:
  - Xcode Command Line Tools (`xcode-select --install`).
  - Grant Accessibility permission in **System Settings -> Privacy & Security -> Accessibility** for `megacook`.

### Build & Run

```bash
# Build release binary
cargo build --release

# Launch the native Vocabulary & Settings window + non-focus-stealing floating overlay
./target/release/megacook

# Launch only the floating overlay
./target/release/megacook overlay

# Open the native Composer prefilled from clipboard (ideal for terminal CLIs)
./target/release/megacook composer
```

### Auto-Detect & Install Agent Hooks + Portable Skill

```bash
# Check auto-detected agents, available AI quota CLIs, and hook/skill status
./target/release/megacook status

# Preview hook & SKILL.md installation without touching disk
./target/release/megacook install --agent all --dry-run

# Install fail-open hooks and portable SKILL.md for all supported agents
./target/release/megacook install --agent all

# Uninstall cleanly (preserves your other hooks)
./target/release/megacook uninstall --agent all
```

### CLI Prompt Analysis & Vocabulary Management

```bash
# Instant offline analysis
./target/release/megacook analyze "Don't guess why it's slow, clean up these confusing flags."

# Context-aware AI analysis using your installed coding agent's quota
./target/release/megacook analyze --ai --agent cursor "Add realistic bounced lighting to the preview"

# Manage your personal vocabulary (~/.config/megacook/vocab.json)
./target/release/megacook vocab list
./target/release/megacook vocab add "global illumination" "Indirect light bouncing between surfaces." --replaces "realistic bounced lighting"
./target/release/megacook vocab remove "global illumination"
./target/release/megacook vocab reset
```

### Headless UI Verification (Rune)

```bash
cargo run -- --snap megacook-overlay.png --scene overlay --settle --size 540x470 --scale 2
cargo run -- --snap megacook-vocab.png --scene vocab --settle --size 980x680 --scale 2
```

---

## Required OS Permissions & Notes

| OS | Live Draft Reading | In-Place Replacement | Floating Overlay (No Focus Steal) | Setup / Permission |
| --- | --- | --- | --- | --- |
| **Linux (Wayland / Hyprland — Omarchy)** | AT-SPI2 over D-Bus + `hyprctl activewindow -j` | AT-SPI2 `EditableText::SetTextContents`, fallback `wl-copy` + `wtype` | Rune native `wlr-layer-shell` / non-activating panel | Ensure `at-spi2-core` is running; Chromium/Electron apps may need `--force-renderer-accessibility` |
| **Linux (X11)** | AT-SPI2 over D-Bus + `xdotool` | AT-SPI2 `EditableText`, fallback `xclip` + `xdotool` | Rune override-redirect overlay | Ensure `at-spi2-core` is running |
| **Windows 10/11** | Windows UI Automation (`IUIAutomation` ValuePattern / TextPattern) | UIA `ValuePattern::SetValue`, fallback clipboard | Rune `WS_EX_NOACTIVATE \| WS_EX_TOOLWINDOW` | No special permission prompt needed |
| **macOS** | Accessibility API (`AXUIElement`) | `AXUIElementSetAttributeValue(AXValue)`, fallback `pbcopy` | Rune non-activating `NSPanel` | Enable in *System Settings -> Privacy & Security -> Accessibility* |

> **Terminal CLIs** (e.g. Codex CLI, Grok Build CLI, OpenCode TUI, `agy`): terminal emulators generally do not expose an editable accessibility text box for the in-progress prompt line. Bind a compositor/OS shortcut (e.g. in Hyprland: `bind = SUPER SHIFT, M, exec, megacook composer`) to open the native Composer prefilled from your clipboard/selection and copy/paste the improved prompt back.

---

## Agent Compatibility Matrix

| Agent | Chat Context Source | Hook / Plugin | Portable Skill | AI Quota CLI |
| --- | --- | --- | --- | --- |
| **OpenAI Codex** | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (+ `history.jsonl`) + Hook IPC | `~/.codex/hooks.json` (`UserPromptSubmit`, fail-open) | `~/.agents/skills/megacook/SKILL.md` | `codex exec --sandbox read-only --ephemeral` |
| **Cursor** | `~/.cursor/projects/*/agent-transcripts/*.jsonl` + Hook IPC | `~/.cursor/hooks.json` (`beforeSubmitPrompt`, fail-open) | `~/.cursor/skills/megacook/SKILL.md` | `agent -p ... --output-format text` |
| **OpenCode** | `~/.local/share/opencode/opencode.db` (read-only SQLite) + Hook IPC | `~/.config/opencode/plugins/megacook.js` (`chat.message`, fail-open) | `~/.config/opencode/skills/megacook/SKILL.md` | `opencode run ...` (+ local service probe) |
| **Grok Build** | `~/.grok/*.jsonl` + Hook IPC | `~/.grok/hooks/megacook.json` (fail-open) | `~/.grok/skills/megacook/SKILL.md` | `grok --no-auto-update -p ... --output-format plain` |
| **Antigravity (`agy`)** | `~/.gemini/antigravity/*.jsonl` + Hook IPC | `~/.gemini/config/hooks.json` (`UserPromptSubmit`, fail-open) | `~/.agents/skills/megacook/SKILL.md` | `agy -p ... --output-format json --sandbox` |
| **T3 Code** | `~/.t3code/*.jsonl` + inherits Codex session + Hook IPC | Uses underlying agent hook | `~/.agents/skills/megacook/SKILL.md` | Uses underlying agent CLI |

---

## Privacy Guarantees

1. **Allowlist-only observation**: `megacook` only reads inputs when the focused window matches an allowlisted coding agent (`Cursor`, `Codex`, `OpenCode`, `Grok`, `Antigravity`, `T3 Code`). Terminals are off by default unless explicitly opted in.
2. **Never reads password fields**: hard-blocked at the OS accessibility layer (`ROLE_PASSWORD_TEXT` on Linux AT-SPI2, `AXSecureTextField` on macOS, `CurrentIsPassword()` on Windows UIA).
3. **Always visible & easy to pause**: live `Observing` / `Paused` indicator in both the overlay header and main window sidebar.
4. **Local-only & ephemeral drafts**: zero telemetry, zero keystroke logging, drafts stay in memory only; only your vocabulary is persisted to `~/.config/megacook/vocab.json`.
5. **Fail-open hooks**: `megacook hook <agent>` streams context over a `0600` local Unix socket (or loopback port on Windows) and always exits `0` so it never blocks your coding agent.

## License

MIT
