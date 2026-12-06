#!/usr/bin/env bash
# Tauri beforeBuildCommand. The CLI runs this with cwd = apps/desktop.
# Walk up from this file so the hook still works if that cwd changes.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
d=$here
while [[ "$d" != "/" ]]; do
  if [[ -f "$d/scripts/build-web-client.sh" ]]; then
    exec bash "$d/scripts/build-web-client.sh"
  fi
  d=$(dirname "$d")
done

echo "before-build: cannot find scripts/build-web-client.sh from $here" >&2
exit 1
