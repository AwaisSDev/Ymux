#!/bin/sh
# YMUX installer for macOS and Linux.
#   curl -fsSL https://ymux.site/install.sh | sh
# Installs the latest release to ~/.local/bin (set YMUX_INSTALL_DIR to change).
set -eu

os=$(uname -s)
arch=$(uname -m)
case "$os" in
  Darwin) key=macos ;;
  Linux) key=linux ;;
  *) echo "YMUX: this installer is for macOS and Linux. On Windows, download it from https://ymux.site" >&2; exit 1 ;;
esac
if [ "$key" = linux ] && [ "$arch" != x86_64 ] && [ "$arch" != amd64 ]; then
  echo "YMUX: Linux builds are x86_64 only for now (this machine is $arch)." >&2
  exit 1
fi

dir="${YMUX_INSTALL_DIR:-$HOME/.local/bin}"
mkdir -p "$dir"
tmp="$dir/.ymux-download.$$"
trap 'rm -f "$tmp"' EXIT INT TERM

echo "Downloading YMUX for $key..."
curl -fSL --progress-bar "https://ymux.site/api/dl?os=$key&via=script" -o "$tmp"
chmod +x "$tmp"
mv -f "$tmp" "$dir/ymux"
# Files fetched with curl are not quarantined, but clear the flag in case.
if [ "$key" = macos ]; then xattr -d com.apple.quarantine "$dir/ymux" 2>/dev/null || true; fi

echo "Installed $("$dir/ymux" --version 2>/dev/null || echo ymux) to $dir/ymux"
case ":$PATH:" in
  *":$dir:"*) echo "Run: ymux" ;;
  *) echo "Add it to your PATH, then run ymux:"; echo "  export PATH=\"$dir:\$PATH\"" ;;
esac
