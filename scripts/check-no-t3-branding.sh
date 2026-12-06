#!/usr/bin/env bash
# Fail if distributed IDE Jarvis surfaces use the upstream editor's name or logo.
# docs/pack is the spec and license audit; it is allowed to name that upstream project.
set -euo pipefail
cd "$(dirname "$0")/.."

pattern='T3 Code|T3'"'"'s|t3code|T3 logo|T3 name|pingdotgg/t3code'

if grep -RInE \
  --exclude-dir=target \
  --exclude-dir=.git \
  --exclude-dir=pack \
  --exclude-dir=node_modules \
  --exclude=check-no-t3-branding.sh \
  -e "$pattern" \
  README.md HOW_TO_RUN.md AGENTS.md CONTRIBUTING.md crates apps examples factory scripts seed .github 2>/dev/null; then
  echo "Upstream editor branding found in a distributed surface." >&2
  exit 1
fi

echo "No upstream editor branding in distributed surfaces."
