#!/usr/bin/env bash
# Verify a release directory against SHA256SUMS, or write that manifest.
# Exit 0 means every listed file matches and every regular file is listed.
# That exit is the checksum check. It does not mark a story passed.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
exec python3 "$here/check-release-checksums.py" "$@"
