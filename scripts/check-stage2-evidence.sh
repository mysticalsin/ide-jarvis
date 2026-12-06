#!/usr/bin/env bash
# Check the Stage 2 evidence pack. Exit 0 means the pack is well-formed.
# A recorded FAIL stays FAIL. This script does not upgrade a verdict.
set -euo pipefail
cd "$(dirname "$0")/.."
exec cargo run -q -p jarvisctl -- evidence stage2 "$@"
