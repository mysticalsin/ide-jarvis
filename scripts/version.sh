#!/usr/bin/env bash
# Print the IDE Jarvis release version.
# Exits 1 when the workspace, desktop shell, Tauri config, and web package disagree.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/release_version.py" --root "${JARVIS_ROOT:-$ROOT}" check
