#!/usr/bin/env bash
# Build the React client that the Tauri shell bundles from apps/web/dist.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root/apps/web"

if ! command -v pnpm >/dev/null 2>&1; then
  echo "build-web-client: pnpm is not on PATH. See docs/desktop/PACKAGE_MAC.md" >&2
  exit 1
fi

pnpm install --frozen-lockfile
pnpm build

if [[ ! -f dist/index.html ]]; then
  echo "build-web-client: apps/web/dist/index.html is missing after pnpm build" >&2
  exit 1
fi

echo "build-web-client: wrote $root/apps/web/dist"
