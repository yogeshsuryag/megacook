#!/usr/bin/env bash
set -euo pipefail

# megacook installer for Linux and macOS
REPO="${MEGACOOK_REPO:-https://github.com/yogeshsuryag/megacook}"
PREFIX="${MEGACOOK_PREFIX:-$HOME/.local/bin}"
INSTALL_HOOKS=1
INSTALL_SHIMS=1
INSTALL_AUTOSTART=1
START_BG=0
ZIP_FILE=""
PREBUILT_BIN=""
UNINSTALL=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --zip) ZIP_FILE="$2"; shift 2 ;;
    --prefix) PREFIX="$2"; shift 2 ;;
    --bin) PREBUILT_BIN="$2"; shift 2 ;;
    --no-hooks) INSTALL_HOOKS=0; shift ;;
    --with-shims) INSTALL_SHIMS=1; shift ;;
    --no-shims) INSTALL_SHIMS=0; shift ;;
    --no-autostart) INSTALL_AUTOSTART=0; shift ;;
    --start) START_BG=1; shift ;;
    --uninstall) UNINSTALL=1; shift ;;
    -h|--help)
      cat <<'EOF'
Usage: install.sh [OPTIONS]
  --zip <path>       Install from a local megacook source zip
  --prefix <dir>     Binary install directory (default: ~/.local/bin)
  --bin <path>       Install an existing prebuilt megacook binary (skips cargo build)
  --no-hooks         Skip coding-agent hook and SKILL.md setup
  --no-shims         Opt out of automatic CLI wrapper shims and shell PATH block
  --no-autostart     Opt out of launch-at-login registration
  --start            Start megacook in the background right after installing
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
else
  SHIMS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/megacook/shims"
fi

SHIM_MARK_START="# >>> megacook shims >>>"
SHIM_MARK_END="# <<< megacook shims <<<"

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
    mv "$tmp_rc" "$rc"
    echo "Removed megacook PATH block from $rc"
  fi
}

add_shell_shim_block_posix() {
  local rc="$1"
  [[ -f "$rc" ]] || return 0
  remove_shell_shim_block "$rc"
  cat >> "$rc" <<EOF
$SHIM_MARK_START
export PATH="$SHIMS_DIR:\$PATH"
$SHIM_MARK_END
EOF
  echo "Added reversible megacook shims PATH block to $rc"
}

add_shell_shim_block_fish() {
  local rc="$1"
  [[ -f "$rc" ]] || return 0
  remove_shell_shim_block "$rc"
  cat >> "$rc" <<EOF
$SHIM_MARK_START
fish_add_path -p "$SHIMS_DIR"
$SHIM_MARK_END
EOF
  echo "Added reversible megacook shims PATH block to $rc"
}

if [[ "$UNINSTALL" -eq 1 ]]; then
  echo "Uninstalling megacook..."
  if [[ -x "$PREFIX/megacook" ]]; then
    "$PREFIX/megacook" quit >/dev/null 2>&1 || true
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
    rm -rf "$HOME/Applications/megacook.app"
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

install_icons_and_app_entry() {
  local src_root="$1"
  local icon_dir="$src_root/assets/icons"

  if [[ "$OS_NAME" == "Darwin" ]]; then
    local app_bundle="$HOME/Applications/megacook.app"
    mkdir -p "$app_bundle/Contents/MacOS" "$app_bundle/Contents/Resources"
    cp "$PREFIX/megacook" "$app_bundle/Contents/MacOS/megacook"
    chmod +x "$app_bundle/Contents/MacOS/megacook"
    if [[ -f "$icon_dir/megacook.icns" ]]; then
      cp "$icon_dir/megacook.icns" "$app_bundle/Contents/Resources/megacook.icns"
    fi
    cat > "$app_bundle/Contents/Info.plist" <<'PLIST'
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
      codesign --force --deep --sign - "$app_bundle" >/dev/null 2>&1 || true
    fi
    echo "Installed macOS app bundle: $app_bundle"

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
    <string>$app_bundle/Contents/MacOS/megacook</string>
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
    local data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    local config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
    mkdir -p "$data_home/applications"
    for sz in 16 32 48 64 128 256 512; do
      if [[ -f "$icon_dir/megacook-${sz}.png" ]]; then
        mkdir -p "$data_home/icons/hicolor/${sz}x${sz}/apps"
        cp "$icon_dir/megacook-${sz}.png" "$data_home/icons/hicolor/${sz}x${sz}/apps/megacook.png"
      fi
    done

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

install_from_source_dir() {
  local dir="$1"
  SRC_DIR="$dir"
  echo "Building megacook from source in $dir..."
  (cd "$dir" && cargo build --release --bin megacook)
  install -m 755 "$dir/target/release/megacook" "$PREFIX/megacook"
}

if [[ -n "$PREBUILT_BIN" ]]; then
  install -m 755 "$PREBUILT_BIN" "$PREFIX/megacook"
  if [[ -d "./assets/icons" ]]; then
    SRC_DIR="."
  fi
elif [[ -n "$ZIP_FILE" ]]; then
  TMP_ZIP="$(mktemp -d)"
  trap 'rm -rf "$TMP_ZIP"' EXIT
  unzip -q "$ZIP_FILE" -d "$TMP_ZIP"
  CARGO_TOML="$(find "$TMP_ZIP" -maxdepth 2 -name Cargo.toml | head -n 1)"
  if [[ -z "$CARGO_TOML" ]]; then
    echo "Error: Cargo.toml not found inside $ZIP_FILE" >&2
    exit 1
  fi
  install_from_source_dir "$(dirname "$CARGO_TOML")"
elif [[ -f "./Cargo.toml" ]] && grep -q 'name = "megacook"' ./Cargo.toml 2>/dev/null; then
  install_from_source_dir "."
else
  TMP_CLONE="$(mktemp -d)"
  trap 'rm -rf "$TMP_CLONE"' EXIT
  git clone --depth 1 "$REPO" "$TMP_CLONE/megacook"
  install_from_source_dir "$TMP_CLONE/megacook"
fi

if [[ -n "$SRC_DIR" ]]; then
  install_icons_and_app_entry "$SRC_DIR"
fi

ORIG_PATH="$PATH"
export PATH="$PREFIX:$PATH"

if [[ "$INSTALL_HOOKS" -eq 1 ]]; then
  echo "Configuring coding-agent hooks and prompt skill..."
  "$PREFIX/megacook" install --agent all || true
fi

if [[ "$INSTALL_SHIMS" -eq 1 ]]; then
  echo "Installing automatic CLI PTY wrapper shims (opt out anytime with 'megacook shim uninstall')..."
  "$PREFIX/megacook" shim install || true
  add_shell_shim_block_posix "$HOME/.bashrc"
  add_shell_shim_block_posix "$HOME/.zshrc"
  add_shell_shim_block_fish "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"
fi

if [[ "$START_BG" -eq 1 ]]; then
  nohup "$PREFIX/megacook" --background >/dev/null 2>&1 &
fi

echo ""
"$PREFIX/megacook" doctor || true

if [[ ":$ORIG_PATH:" != *":$PREFIX:"* ]]; then
  echo ""
  echo "Add $PREFIX to your shell PATH:"
  echo "  export PATH="$PREFIX:\$PATH""
fi
