#!/usr/bin/env bash
# Build the Jarvis macOS .app (Tauri 2) that bundles the web client and jarvisd.
# On any OS other than macOS this script exits 2 and writes nothing.
# See docs/desktop/PACKAGE_MAC.md.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

usage() {
  cat <<'EOF'
usage: scripts/package-mac.sh [--check | --self-test | --help]

Build Jarvis.app (Tauri 2) with the web client and jarvisd.
See docs/desktop/PACKAGE_MAC.md.

  (no args)     on macOS, build the .app, or write a MOCK stub if tools are missing
  --check       on macOS, report the toolchain and do not write a bundle
  --self-test   check the MOCK stub writer (any OS, temp directory only)
  --help        show this text

Exit codes:
  0  built Jarvis.app, or --check found a complete toolchain, or --help, or --self-test
  2  not macOS. No file is written. This script does not produce a binary here.
  3  macOS toolchain incomplete. Build mode writes dist/macos/MOCK-Jarvis.app (text only).
EOF
}

refuse_non_macos() {
  local os="$1"
  echo "package-mac: refusing to package a Mac .app on ${os}." >&2
  echo "package-mac: this script runs only on macOS with Xcode. It does not produce a binary on other systems." >&2
  echo "package-mac: see docs/desktop/PACKAGE_MAC.md" >&2
  exit 2
}

write_mock_stub() {
  local dest="$1"
  local reason="$2"
  mkdir -p "$dest/Contents"
  cat > "$dest/Contents/MOCK" <<EOF
MOCK
This directory is not a Jarvis application.
No executable was built.
scripts/package-mac.sh wrote this stub because the macOS toolchain is incomplete.
See docs/desktop/PACKAGE_MAC.md
Missing:
$reason
EOF
}

self_test() {
  local tmp dest marker
  tmp=$(mktemp -d)
  dest="$tmp/MOCK-Jarvis.app"
  write_mock_stub "$dest" "self-test"
  marker="$dest/Contents/MOCK"
  if [[ ! -f "$marker" ]]; then
    echo "package-mac: self-test expected $marker" >&2
    rm -rf "$tmp"
    exit 1
  fi
  if [[ "$(head -n 1 "$marker")" != "MOCK" ]]; then
    echo "package-mac: self-test stub is not labeled MOCK" >&2
    rm -rf "$tmp"
    exit 1
  fi
  if ! grep -q "not a Jarvis application" "$marker"; then
    echo "package-mac: self-test stub does not say it is not an application" >&2
    rm -rf "$tmp"
    exit 1
  fi
  local extra
  extra=$(find "$dest" -type f ! -name MOCK -print)
  if [[ -n "$extra" ]]; then
    echo "package-mac: self-test stub created extra files: $extra" >&2
    rm -rf "$tmp"
    exit 1
  fi
  if command -v file >/dev/null 2>&1; then
    if file "$marker" | grep -qi 'mach-o'; then
      echo "package-mac: self-test MOCK marker looks like a Mach-O binary" >&2
      rm -rf "$tmp"
      exit 1
    fi
  fi
  rm -rf "$tmp"
  echo "package-mac: self-test ok (MOCK stub is labeled and is not a binary)"
}

version_has_2_13_0() {
  echo "$1" | grep -E '(^|[^0-9])2\.13\.0([^0-9]|$)' >/dev/null 2>&1
}

collect_missing() {
  missing=()
  if ! xcode-select -p >/dev/null 2>&1; then
    missing+=("Xcode Command Line Tools (xcode-select --install)")
  elif ! xcrun --show-sdk-path >/dev/null 2>&1; then
    missing+=("macOS SDK (xcrun --show-sdk-path). Install Xcode Command Line Tools.")
  fi
  if ! command -v rustc >/dev/null 2>&1 || ! command -v cargo >/dev/null 2>&1; then
    missing+=("Rust (rustup, toolchain 1.100.1 from rust-toolchain.toml, host aarch64-apple-darwin or x86_64-apple-darwin)")
  fi
  if ! command -v node >/dev/null 2>&1; then
    missing+=("Node.js 22 (node -v)")
  else
    local node_major
    node_major=$(node -p 'process.versions.node.split(".")[0]')
    if [[ "$node_major" -lt 20 ]]; then
      missing+=("Node.js 20 or newer (found $(node -v))")
    fi
  fi
  if ! command -v pnpm >/dev/null 2>&1; then
    missing+=("pnpm 10.33.4 (apps/web packageManager). corepack enable && corepack prepare pnpm@10.33.4 --activate")
  else
    local pnpm_ver
    pnpm_ver=$(pnpm --version)
    case "$pnpm_ver" in
      10.*) ;;
      *) missing+=("pnpm 10 (apps/web pins pnpm@10.33.4; found $pnpm_ver)") ;;
    esac
  fi
  local cli_out=""
  if cli_out=$(cargo tauri --version 2>/dev/null); then
    :
  elif cli_out=$(tauri --version 2>/dev/null); then
    :
  fi
  if ! version_has_2_13_0 "$cli_out"; then
    missing+=("tauri-cli 2.13.0 (Apache-2.0 OR MIT). cargo install tauri-cli --version 2.13.0 --locked")
  fi
}

resolve_tauri_bin() {
  local out=""
  tauri_bin=()
  if out=$(cargo tauri --version 2>/dev/null) && version_has_2_13_0 "$out"; then
    tauri_bin=(cargo tauri)
    return
  fi
  if out=$(tauri --version 2>/dev/null) && version_has_2_13_0 "$out"; then
    tauri_bin=(tauri)
    return
  fi
  echo "package-mac: tauri-cli 2.13.0 is not available" >&2
  exit 1
}

build_app() {
  local triple target_dir config_file app daemon bundle_dir code
  triple=$(rustc -vV | awk '/^host: / { print $2 }')
  case "$triple" in
    aarch64-apple-darwin | x86_64-apple-darwin) ;;
    *)
      echo "package-mac: Rust host $triple is not a macOS target. This script does not cross-compile." >&2
      exit 1
      ;;
  esac
  target_dir="${CARGO_TARGET_DIR:-$root/target}"

  echo "package-mac: building web client"
  bash "$root/scripts/build-web-client.sh"

  echo "package-mac: building jarvisd --release"
  cargo build -p jarvisd --release --manifest-path "$root/Cargo.toml"
  if [[ ! -x "$target_dir/release/jarvisd" ]]; then
    echo "package-mac: missing $target_dir/release/jarvisd" >&2
    exit 1
  fi

  mkdir -p "$root/apps/desktop/src-tauri/binaries"
  cp "$target_dir/release/jarvisd" "$root/apps/desktop/src-tauri/binaries/jarvisd-$triple"
  chmod 755 "$root/apps/desktop/src-tauri/binaries/jarvisd-$triple"

  config_file=$(mktemp)
  cat > "$config_file" <<'EOF'
{
  "build": {
    "beforeBuildCommand": ""
  },
  "bundle": {
    "externalBin": ["binaries/jarvisd"]
  }
}
EOF

  echo "package-mac: tauri build --bundles app (host $triple)"
  export TAURI_APP_PATH="$root/apps/desktop/src-tauri"
  export TAURI_FRONTEND_PATH="$root/apps/desktop"
  set +e
  if [[ "${JARVIS_MAC_SIGN:-}" == "1" ]]; then
    echo "package-mac: JARVIS_MAC_SIGN=1, leaving signing to tauri-cli. Do not commit certificates."
    (
      cd "$root/apps/desktop/src-tauri"
      "${tauri_bin[@]}" build --bundles app --ci --config "$config_file"
    )
  else
    (
      cd "$root/apps/desktop/src-tauri"
      "${tauri_bin[@]}" build --bundles app --no-sign --ci --config "$config_file"
    )
  fi
  code=$?
  set -e
  rm -f "$config_file"
  if [[ "$code" -ne 0 ]]; then
    exit "$code"
  fi

  bundle_dir="$target_dir/release/bundle/macos"
  app="$bundle_dir/Jarvis.app"
  if [[ ! -d "$app" ]]; then
    echo "package-mac: expected $app" >&2
    exit 1
  fi
  if ! find "$app/Contents" -name 'index.html' -type f | grep -q .; then
    echo "package-mac: $app has no web client index.html" >&2
    exit 1
  fi
  daemon="$app/Contents/MacOS/jarvisd"
  if [[ ! -x "$daemon" ]]; then
    if [[ "${JARVIS_MAC_SIGN:-}" == "1" ]]; then
      echo "package-mac: signed bundle is missing Contents/MacOS/jarvisd" >&2
      exit 1
    fi
    cp "$target_dir/release/jarvisd" "$daemon"
    chmod 755 "$daemon"
  fi

  mkdir -p "$root/dist/macos"
  rm -rf "$root/dist/macos/Jarvis.app" "$root/dist/macos/MOCK-Jarvis.app"
  ditto "$app" "$root/dist/macos/Jarvis.app"
  echo "package-mac: built $app"
  echo "package-mac: copied to $root/dist/macos/Jarvis.app"
}

mode="build"
case "${1:-}" in
  "") mode="build" ;;
  --check) mode="check" ;;
  --self-test) mode="self-test" ;;
  -h | --help) mode="help" ;;
  *)
    echo "package-mac: unknown argument: $1" >&2
    usage >&2
    exit 2
    ;;
esac

case "$mode" in
  help)
    usage
    exit 0
    ;;
  self-test)
    self_test
    exit 0
    ;;
esac

os=$(uname -s)
if [[ "$os" != "Darwin" ]]; then
  refuse_non_macos "$os"
fi

missing=()
collect_missing

if [[ ${#missing[@]} -gt 0 ]]; then
  echo "package-mac: macOS toolchain incomplete." >&2
  local_i=0
  while [[ "$local_i" -lt ${#missing[@]} ]]; do
    echo "package-mac: missing: ${missing[$local_i]}" >&2
    local_i=$((local_i + 1))
  done
  if [[ "$mode" == "check" ]]; then
    echo "package-mac: --check does not write a bundle." >&2
    exit 3
  fi
  reason=""
  local_i=0
  while [[ "$local_i" -lt ${#missing[@]} ]]; do
    reason="${reason}${missing[$local_i]}"$'\n'
    local_i=$((local_i + 1))
  done
  dest="$root/dist/macos/MOCK-Jarvis.app"
  rm -rf "$dest"
  write_mock_stub "$dest" "$reason"
  echo "package-mac: MOCK stub written to $dest" >&2
  echo "package-mac: MOCK means this is not a Jarvis application and contains no binary." >&2
  exit 3
fi

if [[ "$mode" == "check" ]]; then
  triple=$(rustc -vV | awk '/^host: / { print $2 }')
  echo "package-mac: toolchain ok ($triple). Run scripts/package-mac.sh to build Jarvis.app."
  exit 0
fi

resolve_tauri_bin
build_app
