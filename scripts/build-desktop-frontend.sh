#!/usr/bin/env bash
# Build apps/web for the Tauri shell.
#
# `cargo test` and clippy compile jarvis-desktop and therefore run
# beforeBuildCommand. This script returns immediately unless
# JARVIS_DESKTOP_BUNDLE=1, which `pnpm --dir apps/desktop build` sets.
# A plain `pnpm --dir apps/web build` does not set it, and keeps site-root URLs.
set -euo pipefail

if [[ "${JARVIS_DESKTOP_BUNDLE:-}" != "1" ]]; then
  exit 0
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
web="$root/apps/web"

if ! command -v pnpm >/dev/null 2>&1; then
  echo "pnpm is required to build the desktop frontend." >&2
  exit 1
fi
if [[ ! -d "$web/node_modules" ]]; then
  echo "apps/web/node_modules is missing. From the repo root run:" >&2
  echo "  pnpm --dir apps/web install --frozen-lockfile" >&2
  exit 1
fi

cd "$web"
# pnpm build runs scripts/build-prod.mjs, which opens the production bundle in Chromium.
if [[ "${CI:-}" == "true" ]]; then
  pnpm exec playwright install --with-deps chromium
else
  pnpm exec playwright install chromium
fi
pnpm build
test -f dist/index.html

if grep -Eq '(src|href)="/' dist/index.html; then
  echo "desktop frontend dist has absolute asset URLs. Vite did not see JARVIS_DESKTOP_BUNDLE=1." >&2
  exit 1
fi
if ! grep -Eq '(src|href)="\./' dist/index.html; then
  echo "desktop frontend dist has no relative asset URLs." >&2
  exit 1
fi
