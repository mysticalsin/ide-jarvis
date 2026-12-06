#!/usr/bin/env bash
# Build the Linux desktop package: web client, jarvisd, Tauri shell, deb.
#
# macOS .app/.dmg and Windows installers are not produced here.
# This script does not start Claude Code or Codex and does not mark a story passed.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

mode="deb"
if [[ "${1:-}" == "--no-bundle" ]]; then
  mode="none"
elif [[ -n "${1:-}" ]]; then
  echo "usage: scripts/package-desktop.sh [--no-bundle]" >&2
  exit 2
fi

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "This host is $(uname -s). scripts/package-desktop.sh builds the Linux binary and, without --no-bundle, a deb. A macOS .app/.dmg was not produced." >&2
  exit 2
fi

if ! pkg-config --exists webkit2gtk-4.1; then
  echo "libwebkit2gtk-4.1-dev is missing. Install the packages in scripts/desktop-linux-deps.txt." >&2
  exit 1
fi
if [[ "$mode" == "deb" ]] && ! command -v patchelf >/dev/null 2>&1; then
  echo "patchelf is required to build the deb. It is listed in scripts/desktop-linux-deps.txt." >&2
  exit 1
fi
if ! command -v pnpm >/dev/null 2>&1; then
  echo "pnpm is required." >&2
  exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required." >&2
  exit 1
fi

pnpm --dir apps/web install --frozen-lockfile
pnpm --dir apps/desktop install --frozen-lockfile

cargo build --locked --release -p jarvisd --bin jarvisd

triple="$(rustc -vV | awk '/^host:/{print $2}')"
sidecar_dir="$root/apps/desktop/src-tauri/binaries"
mkdir -p "$sidecar_dir"
cp -f "$root/target/release/jarvisd" "$sidecar_dir/jarvisd-$triple"
chmod +x "$sidecar_dir/jarvisd-$triple"

if [[ "$mode" == "none" ]]; then
  pnpm --dir apps/desktop run build:nobundle
else
  pnpm --dir apps/desktop run build
fi

test -x "$root/target/release/jarvis-desktop"
test -x "$root/target/release/jarvisd"
echo "desktop binary: $root/target/release/jarvis-desktop"
echo "daemon binary:  $root/target/release/jarvisd"
if [[ "$mode" == "deb" ]]; then
  find "$root/target/release/bundle/deb" -name '*.deb' -print
fi
