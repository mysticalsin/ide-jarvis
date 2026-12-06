#!/usr/bin/env bash
# Build jarvisd, the web client, and the desktop shell into dist/release/<version>/.
# The directory is a local build, not an installer. Tauri bundling stays off.
# This script does not edit docs/pack/prd.json and does not mark the Stage 1 gate passed.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SKIP_WEB=0
SKIP_DESKTOP=0
for arg in "$@"; do
  case "$arg" in
    --skip-web) SKIP_WEB=1 ;;
    --skip-desktop) SKIP_DESKTOP=1 ;;
    -h|--help)
      echo "usage: scripts/package-release.sh [--skip-web] [--skip-desktop]"
      exit 0
      ;;
    *)
      echo "package-release: unknown argument: $arg" >&2
      exit 2
      ;;
  esac
done

VERSION="$(python3 "$ROOT/scripts/release_version.py" --root "$ROOT" check)"
OUT="$ROOT/dist/release/$VERSION"
SHA="$(git rev-parse HEAD)"
BUILT_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

echo "package-release: building $VERSION at $SHA"

cargo build --release -p jarvisd --bin jarvisd

if [[ "$SKIP_WEB" -eq 0 ]]; then
  if [[ ! -d "$ROOT/apps/web/node_modules" ]]; then
    pnpm --dir "$ROOT/apps/web" install --frozen-lockfile
  fi
  # Leave Universe/Brain off. VITE_JARVIS_UNIVERSE=1 bakes the MOCK prep screen in.
  env -u VITE_JARVIS_UNIVERSE pnpm --dir "$ROOT/apps/web" build
fi

if [[ "$SKIP_DESKTOP" -eq 0 ]]; then
  if [[ ! -f "$ROOT/apps/web/dist/index.html" ]]; then
    echo "package-release: apps/web/dist is missing. Build the web client before the desktop shell." >&2
    exit 1
  fi
  missing=()
  for pkg in webkit2gtk-4.1 gtk+-3.0; do
    if ! pkg-config --exists "$pkg"; then
      missing+=("$pkg")
    fi
  done
  if [[ ${#missing[@]} -gt 0 ]]; then
    echo "package-release: desktop build needs pkg-config entries: ${missing[*]}" >&2
    echo "package-release: on Debian/Ubuntu install libwebkit2gtk-4.1-dev, build-essential, libxdo-dev, libssl-dev, libayatana-appindicator3-dev, librsvg2-dev, patchelf" >&2
    exit 1
  fi
  cargo build --release -p jarvis-desktop
fi

rm -rf "$OUT"
mkdir -p "$OUT/bin" "$OUT/sidecars/t4" "$OUT/sidecars/factory" "$OUT/web"

cp "$ROOT/target/release/jarvisd" "$OUT/bin/jarvisd"
chmod 755 "$OUT/bin/jarvisd"
cp "$ROOT/sidecars/t4/server" "$OUT/sidecars/t4/server"
cp "$ROOT/sidecars/factory/server" "$OUT/sidecars/factory/server"
chmod 755 "$OUT/sidecars/t4/server" "$OUT/sidecars/factory/server"

if [[ "$SKIP_WEB" -eq 0 ]]; then
  cp -a "$ROOT/apps/web/dist/." "$OUT/web/"
fi

if [[ "$SKIP_DESKTOP" -eq 0 ]]; then
  cp "$ROOT/target/release/jarvis-desktop" "$OUT/bin/jarvis-desktop"
  chmod 755 "$OUT/bin/jarvis-desktop"
fi

cat >"$OUT/run-jarvisd.sh" <<'EOF'
#!/usr/bin/env bash
# Run the packaged jarvisd. Sets the provider sidecar and the data directory
# together. --data-dir is the board log; JARVIS_DATA_DIR is the events router.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
export JARVIS_DATA_DIR="${JARVIS_DATA_DIR:-$HERE/data}"
export JARVIS_T4_COMMAND="${JARVIS_T4_COMMAND:-$HERE/sidecars/t4/server}"
mkdir -p "$JARVIS_DATA_DIR"
exec "$HERE/bin/jarvisd" --data-dir "$JARVIS_DATA_DIR" "$@"
EOF
chmod 755 "$OUT/run-jarvisd.sh"

if [[ "$SKIP_DESKTOP" -eq 0 ]]; then
  cat >"$OUT/run-desktop.sh" <<'EOF'
#!/usr/bin/env bash
# Run the packaged desktop shell. It starts jarvisd with --port only.
# JARVIS_DATA_DIR applies to the events router. The board log stays on the
# daemon's default temp directory unless jarvisd is started by run-jarvisd.sh.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
export JARVISD_BIN="${JARVISD_BIN:-$HERE/bin/jarvisd}"
export JARVIS_DATA_DIR="${JARVIS_DATA_DIR:-$HERE/data}"
export JARVIS_T4_COMMAND="${JARVIS_T4_COMMAND:-$HERE/sidecars/t4/server}"
mkdir -p "$JARVIS_DATA_DIR"
exec "$HERE/bin/jarvis-desktop" "$@"
EOF
  chmod 755 "$OUT/run-desktop.sh"
fi

cat >"$OUT/RELEASE.txt" <<EOF
version: $VERSION
git: $SHA
built_at: $BUILT_AT

Local build of jarvisd, the web client, and the desktop shell.
This is not an installer. apps/desktop/src-tauri/tauri.conf.json has bundle.active false.

jarvisd resolves sidecars/factory/server from the compile-time crate path.
Moving this directory off the checkout does not move that path.
JARVIS_T4_COMMAND in run-jarvisd.sh points at the copied t4 sidecar.

The Stage 1 gate is not passed.
US-011, US-014, and US-023 remain blocked. passes stays false.
This package does not start Claude Code or Codex.
EOF

(
  cd "$OUT"
  find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 -r sha256sum
) >"$OUT/SHA256SUMS"
(
  cd "$OUT"
  sha256sum -c SHA256SUMS >/dev/null
)

echo "package-release: smoking $OUT/bin/jarvisd"
JARVISD_BIN="$OUT/bin/jarvisd" "$ROOT/scripts/smoke-jarvisd.sh"

echo "package-release: $OUT"
