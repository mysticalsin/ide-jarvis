#!/usr/bin/env bash
# Build an installable Linux package of the Jarvis desktop IDE.
# Writes dist/linux/jarvis_<version>_<arch>.deb and dist/linux/Jarvis.AppDir.
set -euo pipefail
cd "$(dirname "$0")/.."

version=0.1.0
arch="$(dpkg --print-architecture)"
case "$arch" in
  amd64|arm64) ;;
  *)
    echo "unsupported dpkg architecture: $arch" >&2
    exit 1
    ;;
esac

if ! pkg-config --exists webkit2gtk-4.1 gtk+-3.0; then
  echo "webkit2gtk-4.1 and gtk+-3.0 development files are required to compile the desktop shell" >&2
  exit 1
fi

if [[ ! -d apps/web/node_modules ]]; then
  (cd apps/web && pnpm install --frozen-lockfile)
fi
(cd apps/web && pnpm build)

if [[ ! -f apps/web/dist/index.html ]]; then
  echo "web client build did not write apps/web/dist/index.html" >&2
  exit 1
fi

profile="${JARVIS_PACKAGE_PROFILE:-release}"
case "$profile" in
  release) cargo_profile=(--release) ;;
  debug) cargo_profile=() ;;
  *)
    echo "JARVIS_PACKAGE_PROFILE must be release or debug" >&2
    exit 1
    ;;
esac

cargo build "${cargo_profile[@]}" -p jarvisd -p jarvis-desktop -p jarvis-package

target="target/$profile"
desktop="$target/jarvis-desktop"
daemon="$target/jarvisd"

mapfile -t asset_dirs < <(find "$target/build" -type d -name tauri-codegen-assets -path '*jarvis-desktop*')
asset_dir="${asset_dirs[0]:-}"
if [[ -z "$asset_dir" ]]; then
  echo "desktop shell did not embed the web client (missing tauri-codegen-assets)" >&2
  exit 1
fi
mapfile -t html_assets < <(find "$asset_dir" -name '*.html' -size +20c)
if [[ ${#html_assets[@]} -eq 0 ]]; then
  echo "embedded web client is missing index.html" >&2
  exit 1
fi
mapfile -t js_assets < <(find "$asset_dir" -name '*.js' -size +10000c)
if [[ ${#js_assets[@]} -eq 0 ]]; then
  echo "embedded web client is missing the script bundle" >&2
  exit 1
fi
for bin in "$desktop" "$daemon"; do
  if ! file "$bin" | grep -q 'ELF'; then
    echo "not an ELF executable: $bin" >&2
    file "$bin" >&2 || true
    exit 1
  fi
done

mkdir -p dist/linux
cargo run "${cargo_profile[@]}" -p jarvis-package --bin jarvis-linux-pack -- \
  --desktop-bin "$desktop" \
  --daemon-bin "$daemon" \
  --icon-32 apps/desktop/src-tauri/icons/32x32.png \
  --icon-128 apps/desktop/src-tauri/icons/128x128.png \
  --version "$version" \
  --arch "$arch" \
  --out-dir dist/linux

deb="dist/linux/jarvis_${version}_${arch}.deb"
dpkg-deb -I "$deb"
dpkg-deb -c "$deb"
echo "package: $deb"
echo "appdir: dist/linux/Jarvis.AppDir"
