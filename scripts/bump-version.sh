#!/usr/bin/env bash
# Write one X.Y.Z into the workspace, the desktop shell, and the web package.
# Does not tag, publish, or edit docs/pack/prd.json.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: scripts/bump-version.sh X.Y.Z" >&2
  exit 2
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/release_version.py" --root "${JARVIS_ROOT:-$ROOT}" bump "$1"
