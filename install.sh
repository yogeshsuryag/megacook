#!/usr/bin/env bash
set -euo pipefail

REPO="${MEGACOOK_REPO:-https://github.com/yogeshsuryag/megacook}"
PREFIX="${MEGACOOK_PREFIX:-$HOME/.local/bin}"
VERSION="latest"
LOCAL_DIR=""
ZIP_FILE=""
INSTALL_HOOKS=1
INSTALL_SHIMS=0

usage() {
  cat <<'EOF'
Install megacook (macOS & Linux)

Usage:
  install.sh [options]

Options:
  --repo <url>       GitHub repo URL (default: $MEGACOOK_REPO or https://github.com/yogeshsuryag/megacook)
  --version <tag>    Release tag (default: latest)
  --local <dir>      Build and install from a local megacook checkout
  --zip <file>       Extract and build from a megacook source zip
  --prefix <dir>     Install directory for the binary (default: ~/.local/bin)
  --no-hooks         Skip running 'megacook install --agent all'
  --with-shims       Install opt-in PTY wrapper shims for codex, cursor-agent, grok, agy, opencode
  -h, --help         Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --repo) REPO="$2"; shift 2 ;;
    --version) VERSION="$2"; shift 2 ;;
    --local) LOCAL_DIR="$2"; shift 2 ;;
    --zip) ZIP_FILE="$2"; shift 2 ;;
    --prefix) PREFIX="$2"; shift 2 ;;
    --no-hooks) INSTALL_HOOKS=0; shift ;;
    --with-shims) INSTALL_SHIMS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage; exit 1 ;;
  esac
done

mkdir -p "$PREFIX"

install_from_source_dir() {
  local src_dir="$1"
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo not found on PATH. Install Rust via https://rustup.rs first." >&2
    exit 1
  fi
  echo "Building megacook from source in $src_dir..."
  (cd "$src_dir" && cargo build --release)
  install -m 755 "$src_dir/target/release/megacook" "$PREFIX/megacook"
  echo "Installed megacook -> $PREFIX/megacook"
}

try_download_release() {
  local os arch target asset url tmpdir
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os" in
    Linux)
      case "$arch" in
        x86_64|amd64) target="x86_64-unknown-linux-gnu" ;;
        *) return 1 ;;
      esac
      ;;
    Darwin)
      case "$arch" in
        arm64|aarch64) target="aarch64-apple-darwin" ;;
        x86_64) target="x86_64-apple-darwin" ;;
        *) return 1 ;;
      esac
      ;;
    *) return 1 ;;
  esac

  asset="megacook-${target}.tar.gz"
  if [[ "$VERSION" == "latest" ]]; then
    url="${REPO%/}/releases/latest/download/${asset}"
  else
    url="${REPO%/}/releases/download/${VERSION}/${asset}"
  fi

  tmpdir="$(mktemp -d)"
  trap 'rm -rf "$tmpdir"' RETURN
  echo "Checking for prebuilt release at $url..."
  if curl -fsSL "$url" -o "$tmpdir/$asset" 2>/dev/null; then
    tar -xzf "$tmpdir/$asset" -C "$tmpdir"
    if [[ -f "$tmpdir/megacook" ]]; then
      install -m 755 "$tmpdir/megacook" "$PREFIX/megacook"
      echo "Installed prebuilt megacook -> $PREFIX/megacook"
      return 0
    fi
  fi
  return 1
}

if [[ -n "$LOCAL_DIR" ]]; then
  install_from_source_dir "$LOCAL_DIR"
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
  if ! try_download_release; then
    echo "No prebuilt release found; building from current checkout..."
    install_from_source_dir "."
  fi
else
  if ! try_download_release; then
    echo "No prebuilt release found at $REPO; cloning source to build..."
    TMP_CLONE="$(mktemp -d)"
    trap 'rm -rf "$TMP_CLONE"' EXIT
    git clone --depth 1 "$REPO" "$TMP_CLONE/megacook"
    install_from_source_dir "$TMP_CLONE/megacook"
  fi
fi

ORIG_PATH="$PATH"
export PATH="$PREFIX:$PATH"

if [[ "$INSTALL_HOOKS" -eq 1 ]]; then
  echo "Configuring coding-agent hooks and prompt skill..."
  "$PREFIX/megacook" install --agent all || true
fi

if [[ "$INSTALL_SHIMS" -eq 1 ]]; then
  echo "Installing opt-in CLI PTY wrapper shims..."
  "$PREFIX/megacook" shim install || true
  if [[ "$(uname -s)" == "Darwin" ]]; then
    SHIMS_DIR="$HOME/Library/Application Support/megacook/shims"
  else
    SHIMS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/megacook/shims"
  fi
  if [[ ":$ORIG_PATH:" != *":$SHIMS_DIR:"* ]]; then
    echo ""
    echo "To activate CLI shims ahead of real agent binaries, prepend the shims dir to PATH:"
    echo "  # bash (~/.bashrc) or zsh (~/.zshrc):"
    echo "  export PATH=\"$SHIMS_DIR:\$PATH\""
    echo "  # fish (~/.config/fish/config.fish):"
    echo "  fish_add_path -p \"$SHIMS_DIR\""
  fi
fi

echo ""
"$PREFIX/megacook" doctor || true

if [[ ":$ORIG_PATH:" != *":$PREFIX:"* ]]; then
  echo ""
  echo "Add $PREFIX to your shell PATH:"
  echo "  export PATH=\"$PREFIX:\$PATH\""
fi
