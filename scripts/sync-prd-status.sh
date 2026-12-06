#!/usr/bin/env bash
# Sync story status in docs/pack/prd.json from stored evidence files.
# Dry-run unless --apply is passed through.
# A story is marked passing only when its verdict file and gate file qualify.
# Default skip list: US-011, US-014, US-023.
# This script has no switch that marks a story passing by itself.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build -q -p jarvisctl
exec target/debug/jarvisctl prd-sync "$@"
