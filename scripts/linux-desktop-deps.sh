#!/usr/bin/env bash
# Debian/Ubuntu packages the Tauri 2 shell needs before `cargo test` or a desktop build.
# `jarvis-desktop` is a workspace member, so a clean Linux checkout fails `cargo test`
# until WebKitGTK 4.1 is installed. macOS does not use this script.
set -euo pipefail

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "No apt packages to install on $(uname -s)."
  exit 0
fi

if ! command -v apt-get >/dev/null 2>&1; then
  echo "apt-get is not available. Install WebKitGTK 4.1, GTK 3, and the other Tauri 2 libraries yourself." >&2
  exit 1
fi

packages=(
  libwebkit2gtk-4.1-dev
  libgtk-3-dev
  libayatana-appindicator3-dev
  librsvg2-dev
  patchelf
  build-essential
  pkg-config
  libssl-dev
  libxdo-dev
  file
  curl
  ca-certificates
)

if [[ "$(id -u)" -eq 0 ]]; then
  apt-get update
  DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "${packages[@]}"
else
  sudo apt-get update
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "${packages[@]}"
fi

echo "Linux desktop libraries are installed."
