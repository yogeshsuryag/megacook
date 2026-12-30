#!/usr/bin/env bash
set -euo pipefail

# megacook installer for Linux and macOS
# Pipe-safe: when run as `curl ... | bash`, BASH_SOURCE[0] is unset; there is no script dir then.
SCRIPT_DIR=""
if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi
REPO="${MEGACOOK_REPO:-https://github.com/yogeshsuryag/megacook}"
PREFIX="${MEGACOOK_PREFIX:-$HOME/.local/bin}"
INSTALL_HOOKS=1
INSTALL_SHIMS=1
INSTALL_AUTOSTART=1
START_BG=1
FORCE_LOCAL=0
ZIP_FILE=""
PREBUILT_BIN=""
UNINSTALL=0
FROM_SOURCE=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --local) FORCE_LOCAL=1; shift ;;
    --zip) ZIP_FILE="$2"; shift 2 ;;
    --prefix) PREFIX="$2"; shift 2 ;;
    --bin) PREBUILT_BIN="$2"; shift 2 ;;
    --no-hooks) INSTALL_HOOKS=0; shift ;;
    --with-shims) INSTALL_SHIMS=1; shift ;;
    --no-shims) INSTALL_SHIMS=0; shift ;;
    --no-autostart) INSTALL_AUTOSTART=0; shift ;;
    --start) START_BG=1; shift ;;
    --no-start) START_BG=0; shift ;;
    --uninstall) UNINSTALL=1; shift ;;
    --from-source) FROM_SOURCE=1; shift ;;
    -h|--help)
      cat <<'EOF'
Usage: install.sh [OPTIONS]
  By default, downloads the prebuilt megacook release binary for this OS/CPU from
  GitHub Releases (verified against SHA256SUMS) and falls back to a cargo source
  build if no matching prebuilt binary is available.
  --from-source      Skip the prebuilt download and build from source with cargo
  --local            Build and install from the local megacook checkout (script dir or cwd)
  --zip <path>       Install from a local megacook source zip
  --prefix <dir>     Binary install directory (default: ~/.local/bin)
  --bin <path>       Install an existing prebuilt megacook binary (skips cargo build)
  --no-hooks         Skip coding-agent hook and SKILL.md setup
  --no-shims         Opt out of automatic CLI wrapper shims (still adds PREFIX to PATH)
  --no-autostart     Opt out of launch-at-login registration
  --no-start         Do not start megacook in the background after installing
  --uninstall        Remove megacook binary, app entry, autostart, icons, shims, and shell PATH block
EOF
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
done

OS_NAME="$(uname -s)"
if [[ "$OS_NAME" == "Darwin" ]]; then
  SHIMS_DIR="$HOME/Library/Application Support/megacook/shims"
  APP_BUNDLE="$HOME/Applications/megacook.app"
else
  SHIMS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/megacook/shims"
  APP_BUNDLE=""
fi

SHIM_MARK_START="# >>> megacook shims >>>"
SHIM_MARK_END="# <<< megacook shims <<<"

stop_running_megacook() {
  if [[ -x "$PREFIX/megacook" ]]; then
    "$PREFIX/megacook" quit >/dev/null 2>&1 || true
  fi
  if [[ -n "$APP_BUNDLE" && -x "$APP_BUNDLE/Contents/MacOS/megacook" ]]; then
    "$APP_BUNDLE/Contents/MacOS/megacook" quit >/dev/null 2>&1 || true
  fi
  sleep 0.3
}

remove_shell_shim_block() {
  local rc="$1"
  if [[ -f "$rc" ]] && grep -qF "$SHIM_MARK_START" "$rc" 2>/dev/null; then
    local tmp_rc
    tmp_rc="$(mktemp)"
    awk -v s="$SHIM_MARK_START" -v e="$SHIM_MARK_END" '
      $0 == s { skip=1; next }
      $0 == e { skip=0; next }
      !skip { print }
    ' "$rc" > "$tmp_rc"
    # Write back in place so symlinked dotfiles and file permissions survive
    cat "$tmp_rc" > "$rc"
    rm -f "$tmp_rc"
    echo "Removed megacook PATH block from $rc"
  fi
}

add_shell_path_block_posix() {
  local rc="$1"
  local include_shims="$2"
  [[ -f "$rc" ]] || return 0
  remove_shell_shim_block "$rc"
  if [[ "$include_shims" -eq 1 ]]; then
    cat >> "$rc" <<EOF
$SHIM_MARK_START
export PATH="$SHIMS_DIR:$PREFIX:\$PATH"
$SHIM_MARK_END
EOF
  else
    cat >> "$rc" <<EOF
$SHIM_MARK_START
export PATH="$PREFIX:\$PATH"
$SHIM_MARK_END
EOF
  fi
  echo "Added reversible megacook PATH block to $rc"
}

add_shell_path_block_fish() {
  local rc="$1"
  local include_shims="$2"
  [[ -f "$rc" ]] || return 0
  remove_shell_shim_block "$rc"
  if [[ "$include_shims" -eq 1 ]]; then
    cat >> "$rc" <<EOF
$SHIM_MARK_START
fish_add_path -p "$PREFIX"
fish_add_path -p "$SHIMS_DIR"
$SHIM_MARK_END
EOF
  else
    cat >> "$rc" <<EOF
$SHIM_MARK_START
fish_add_path -p "$PREFIX"
$SHIM_MARK_END
EOF
  fi
  echo "Added reversible megacook PATH block to $rc"
}

ensure_login_shell_rc_exists() {
  local login_shell
  login_shell="$(basename "${SHELL:-bash}")"
  case "$login_shell" in
    zsh)
      [[ -e "$HOME/.zshrc" ]] || touch "$HOME/.zshrc"
      ;;
    fish)
      local fish_rc="${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"
      mkdir -p "$(dirname "$fish_rc")"
      [[ -e "$fish_rc" ]] || touch "$fish_rc"
      ;;
    *)
      [[ -e "$HOME/.bashrc" ]] || touch "$HOME/.bashrc"
      ;;
  esac
}

if [[ "$UNINSTALL" -eq 1 ]]; then
  echo "Uninstalling megacook..."
  stop_running_megacook
  if [[ -x "$PREFIX/megacook" ]]; then
    "$PREFIX/megacook" shim uninstall >/dev/null 2>&1 || true
    "$PREFIX/megacook" uninstall --agent all >/dev/null 2>&1 || true
  fi

  rm -f "$PREFIX/megacook"
  rm -rf "$SHIMS_DIR"

  remove_shell_shim_block "$HOME/.bashrc"
  remove_shell_shim_block "$HOME/.zshrc"
  remove_shell_shim_block "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"

  if [[ "$OS_NAME" == "Darwin" ]]; then
    PLIST="$HOME/Library/LaunchAgents/tech.hacx.megacook.plist"
    if [[ -f "$PLIST" ]]; then
      launchctl unload -w "$PLIST" >/dev/null 2>&1 || true
      rm -f "$PLIST"
    fi
    rm -rf "$APP_BUNDLE"
  else
    rm -f "${XDG_DATA_HOME:-$HOME/.local/share}/applications/megacook.desktop"
    rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/megacook.desktop"
    for sz in 16 32 48 64 128 256 512; do
      rm -f "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/${sz}x${sz}/apps/megacook.png"
    done
  fi

  echo "megacook uninstalled cleanly."
  exit 0
fi

mkdir -p "$PREFIX"
SRC_DIR=""
BUILT_BIN=""

find_local_source_dir() {
  if [[ -n "$SCRIPT_DIR" && -f "$SCRIPT_DIR/Cargo.toml" ]] && grep -q 'name = "megacook"' "$SCRIPT_DIR/Cargo.toml" 2>/dev/null; then
    echo "$SCRIPT_DIR"
    return 0
  fi
  if [[ -f "./Cargo.toml" ]] && grep -q 'name = "megacook"' ./Cargo.toml 2>/dev/null; then
    pwd
    return 0
  fi
  return 1
}

build_from_source_dir() {
  local dir="$1"
  SRC_DIR="$dir"
  echo "Building megacook from source in $dir..."
  (cd "$dir" && cargo build --release --bin megacook)
  BUILT_BIN="$dir/target/release/megacook"
}

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

download_file() {
  local url="$1" out="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 2 -o "$out" "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$out" "$url"
  else
    return 1
  fi
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    return 1
  fi
}

detect_release_target() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os" in
    Linux)
      case "$arch" in
        x86_64|amd64) echo "x86_64-unknown-linux-gnu" ;;
        aarch64|arm64) echo "aarch64-unknown-linux-gnu" ;;
        *) return 1 ;;
      esac
      ;;
    Darwin)
      case "$arch" in
        arm64|aarch64) echo "aarch64-apple-darwin" ;;
        x86_64) echo "x86_64-apple-darwin" ;;
        *) return 1 ;;
      esac
      ;;
    *) return 1 ;;
  esac
}

# Try to fetch the prebuilt release archive for this platform. Returns non-zero
# (so the caller falls back to a source build) when no matching asset exists or
# the download fails. Aborts on a checksum mismatch.
try_prebuilt_release() {
  local target asset base sums expected actual dl
  target="$(detect_release_target)" || { echo "No prebuilt megacook target for $(uname -s)/$(uname -m)."; return 1; }
  asset="megacook-${target}.tar.gz"
  base="${REPO%.git}"
  base="${base%/}"
  if [[ -n "${MEGACOOK_VERSION:-}" ]]; then
    base="$base/releases/download/$MEGACOOK_VERSION"
  else
    base="$base/releases/latest/download"
  fi
  dl="$WORK_DIR/download"
  mkdir -p "$dl"
  echo "Looking for prebuilt megacook ($asset) at $base ..."
  if ! download_file "$base/$asset" "$dl/$asset"; then
    echo "Prebuilt download unavailable."
    return 1
  fi
  if ! download_file "$base/SHA256SUMS" "$dl/SHA256SUMS"; then
    echo "Could not download SHA256SUMS for verification."
    return 1
  fi
  expected="$(awk -v f="$asset" '{ n=$2; sub(/^\*/, "", n); if (n == f) { print $1; exit } }' "$dl/SHA256SUMS")"
  actual="$(sha256_of "$dl/$asset" || true)"
  if [[ -z "$expected" || -z "$actual" ]]; then
    echo "No checksum available for $asset."
    return 1
  fi
  if [[ "$expected" != "$actual" ]]; then
    echo "Error: SHA256 mismatch for $asset (expected $expected, got $actual). Aborting." >&2
    exit 1
  fi
  echo "Verified SHA256 of $asset."
  mkdir -p "$WORK_DIR/prebuilt"
  tar -xzf "$dl/$asset" -C "$WORK_DIR/prebuilt"
  if [[ ! -f "$WORK_DIR/prebuilt/megacook" ]]; then
    echo "Prebuilt archive did not contain megacook."
    return 1
  fi
  chmod +x "$WORK_DIR/prebuilt/megacook"
  SRC_DIR="$WORK_DIR/prebuilt"
  BUILT_BIN="$WORK_DIR/prebuilt/megacook"
  echo "Using prebuilt megacook release binary for $target."
  return 0
}

build_from_source_fallback() {
  if local_src="$(find_local_source_dir 2>/dev/null)"; then
    build_from_source_dir "$local_src"
  else
    command -v git >/dev/null 2>&1 || { echo "Error: git is required to build megacook from source." >&2; exit 1; }
    command -v cargo >/dev/null 2>&1 || { echo "Error: cargo is required to build megacook from source (install Rust >= 1.99 from https://rustup.rs)." >&2; exit 1; }
    git clone --depth 1 "$REPO" "$WORK_DIR/megacook"
    build_from_source_dir "$WORK_DIR/megacook"
  fi
}

if [[ -n "$PREBUILT_BIN" ]]; then
  BUILT_BIN="$PREBUILT_BIN"
  if local_src="$(find_local_source_dir 2>/dev/null)"; then
    SRC_DIR="$local_src"
  fi
elif [[ -n "$ZIP_FILE" ]]; then
  unzip -q "$ZIP_FILE" -d "$WORK_DIR/zip"
  CARGO_TOML="$(find "$WORK_DIR/zip" -maxdepth 2 -name Cargo.toml | head -n 1)"
  if [[ -z "$CARGO_TOML" ]]; then
    echo "Error: Cargo.toml not found inside $ZIP_FILE" >&2
    exit 1
  fi
  build_from_source_dir "$(dirname "$CARGO_TOML")"
elif [[ "$FORCE_LOCAL" -eq 1 ]]; then
  if local_src="$(find_local_source_dir 2>/dev/null)"; then
    build_from_source_dir "$local_src"
  else
    echo "Error: --local specified, but Cargo.toml for megacook was not found in $SCRIPT_DIR or cwd." >&2
    exit 1
  fi
elif [[ "$FROM_SOURCE" -eq 0 ]] && try_prebuilt_release; then
  :
else
  if [[ "$FROM_SOURCE" -eq 0 ]]; then
    echo "Falling back to building megacook from source with cargo..."
  fi
  build_from_source_fallback
fi

# Stop any running megacook instance cleanly before replacing binaries
stop_running_megacook

install_binary_and_app_entry() {
  local bin_src="$1"
  local icon_dir=""
  if [[ -n "$SRC_DIR" ]]; then
    icon_dir="$SRC_DIR/assets/icons"
  fi

  if [[ "$OS_NAME" == "Darwin" ]]; then
    # Install the single canonical Mach-O binary inside megacook.app and symlink $PREFIX/megacook
    # to it so CLI invocations and Finder/LaunchAgent launches share one TCC Accessibility identity
    # and one single running instance.
    mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"
    install -m 755 "$bin_src" "$APP_BUNDLE/Contents/MacOS/megacook"
    if [[ -n "$icon_dir" && -f "$icon_dir/megacook.icns" ]]; then
      cp "$icon_dir/megacook.icns" "$APP_BUNDLE/Contents/Resources/megacook.icns"
    fi
    cat > "$APP_BUNDLE/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>megacook</string>
  <key>CFBundleDisplayName</key>
  <string>megacook</string>
  <key>CFBundleIdentifier</key>
  <string>tech.hacx.megacook</string>
  <key>CFBundleVersion</key>
  <string>0.1.0</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleExecutable</key>
  <string>megacook</string>
  <key>CFBundleIconFile</key>
  <string>megacook</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSAccessibilityUsageDescription</key>
  <string>megacook uses Accessibility to read and refine prompt drafts only inside your enabled coding agents.</string>
</dict>
</plist>
PLIST
    if command -v codesign >/dev/null 2>&1; then
      codesign --force --deep --sign - "$APP_BUNDLE" >/dev/null 2>&1 || true
    fi
    ln -sf "$APP_BUNDLE/Contents/MacOS/megacook" "$PREFIX/megacook"
    echo "Installed macOS app bundle: $APP_BUNDLE (symlinked at $PREFIX/megacook)"

    if [[ "$INSTALL_AUTOSTART" -eq 1 ]]; then
      mkdir -p "$HOME/Library/LaunchAgents"
      cat > "$HOME/Library/LaunchAgents/tech.hacx.megacook.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>tech.hacx.megacook</string>
  <key>ProgramArguments</key>
  <array>
    <string>$APP_BUNDLE/Contents/MacOS/megacook</string>
    <string>--background</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
EOF
      echo "Installed LaunchAgent: $HOME/Library/LaunchAgents/tech.hacx.megacook.plist"
    fi
  else
    install -m 755 "$bin_src" "$PREFIX/megacook"
    local data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    local config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
    mkdir -p "$data_home/applications"
    if [[ -n "$icon_dir" ]]; then
      for sz in 16 32 48 64 128 256 512; do
        if [[ -f "$icon_dir/megacook-${sz}.png" ]]; then
          mkdir -p "$data_home/icons/hicolor/${sz}x${sz}/apps"
          cp "$icon_dir/megacook-${sz}.png" "$data_home/icons/hicolor/${sz}x${sz}/apps/megacook.png"
        fi
      done
    fi

    cat > "$data_home/applications/megacook.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=megacook
Comment=Context-aware prompt precision assistant for coding agents
Exec="$PREFIX/megacook"
Icon=megacook
Terminal=false
Categories=Development;Utility;
StartupNotify=false
EOF
    echo "Installed desktop entry: $data_home/applications/megacook.desktop"

    if [[ "$INSTALL_AUTOSTART" -eq 1 ]]; then
      mkdir -p "$config_home/autostart"
      cat > "$config_home/autostart/megacook.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=megacook
Comment=Context-aware prompt precision assistant for coding agents
Exec="$PREFIX/megacook" --background
Icon=megacook
Terminal=false
X-GNOME-Autostart-enabled=true
Categories=Development;Utility;
EOF
      echo "Installed login autostart: $config_home/autostart/megacook.desktop"
    fi
  fi
}

install_binary_and_app_entry "$BUILT_BIN"

export PATH="$PREFIX:$PATH"

if [[ "$INSTALL_HOOKS" -eq 1 ]]; then
  echo "Configuring coding-agent hooks and prompt skill..."
  "$PREFIX/megacook" install --agent all || true
fi

if [[ "$INSTALL_SHIMS" -eq 1 ]]; then
  echo "Installing automatic CLI PTY wrapper shims (opt out anytime with 'megacook shim uninstall')..."
  "$PREFIX/megacook" shim install || true
fi

# Ensure user's login shell rc exists and receives a reversible PATH block (shims + PREFIX)
ensure_login_shell_rc_exists
add_shell_path_block_posix "$HOME/.bashrc" "$INSTALL_SHIMS"
add_shell_path_block_posix "$HOME/.zshrc" "$INSTALL_SHIMS"
add_shell_path_block_fish "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish" "$INSTALL_SHIMS"

if [[ "$START_BG" -eq 1 ]]; then
  nohup "$PREFIX/megacook" --background >/dev/null 2>&1 &
  echo "Started megacook in the background (quit anytime with 'megacook quit')."
fi

echo ""
"$PREFIX/megacook" doctor || true
