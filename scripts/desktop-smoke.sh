#!/usr/bin/env bash
# Smoke-build the Tauri 2 shell. Compiles jarvisd and jarvis-desktop after the web bundle.
# Does not launch a window: that needs a desktop session (macOS, or Linux with a display).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required. rust-toolchain.toml pins Rust 1.100.1." >&2
  exit 1
fi
if ! command -v pnpm >/dev/null 2>&1; then
  echo "pnpm 10.33.4 is required. See apps/web/package.json packageManager." >&2
  exit 1
fi

if [[ "$(uname -s)" == "Linux" ]]; then
  if ! command -v pkg-config >/dev/null 2>&1 || ! pkg-config --exists webkit2gtk-4.1 gtk+-3.0; then
    echo "WebKitGTK 4.1 is missing. Run: bash scripts/linux-desktop-deps.sh" >&2
    exit 1
  fi
fi

if [[ ! -d "$root/apps/web/node_modules" ]]; then
  (cd "$root/apps/web" && pnpm install --frozen-lockfile)
fi

echo "Building the web client into apps/web/dist..."
(cd "$root/apps/web" && pnpm build)

echo "Building jarvisd and the desktop shell..."
cargo build -p jarvisd -p jarvis-desktop

daemon="$root/target/debug/jarvisd"
app="$root/target/debug/jarvis-desktop"
if [[ "$(uname -s)" == "Windows_NT" || "$(uname -o 2>/dev/null || true)" == "Msys" ]]; then
  daemon="${daemon}.exe"
  app="${app}.exe"
fi

echo
echo "Smoke build finished."
echo "Daemon binary: ${daemon}"
echo "Desktop binary: ${app}"
echo "On a machine with a display:"
echo "  JARVISD_BIN=${daemon} ${app}"
echo "The window loads apps/web/dist and attaches to 127.0.0.1:7341."
echo "If a daemon is already healthy on that port, the shell attaches instead of starting a second one."
echo "This script does not launch the window and does not record a cold-start time."
