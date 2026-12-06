#!/usr/bin/env bash
# CI check for the Mac packaging path.
# On Linux (and any non-macOS host) this exits 0 only when scripts/package-mac.sh
# refuses with a clear error and writes no bundle. It never treats that refusal
# as a built .app.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

bash -n scripts/package-mac.sh
bash -n scripts/build-web-client.sh
bash -n apps/desktop/src-tauri/before-build.sh
bash -n scripts/check-package-mac.sh

doc="docs/desktop/PACKAGE_MAC.md"
if [[ ! -f "$doc" ]]; then
  echo "check-package-mac: missing $doc" >&2
  exit 1
fi

needles=(
  "Xcode"
  "Command Line Tools"
  "aarch64-apple-darwin"
  "pnpm@10.33.4"
  "tauri-cli 2.13.0"
  "MOCK"
  "jarvisd"
  "apps/web"
  "does not produce a binary"
  "minimumSystemVersion"
)
for needle in "${needles[@]}"; do
  if ! grep -q -F -- "$needle" "$doc"; then
    echo "check-package-mac: $doc is missing: $needle" >&2
    exit 1
  fi
done

if ! grep -q -F 'does not produce a binary' scripts/package-mac.sh; then
  echo "check-package-mac: package-mac.sh lost its non-macOS refusal" >&2
  exit 1
fi

bash scripts/package-mac.sh --self-test

help_out=$(bash scripts/package-mac.sh --help)
if ! echo "$help_out" | grep -q 'docs/desktop/PACKAGE_MAC.md'; then
  echo "check-package-mac: --help does not point at the packaging doc" >&2
  exit 1
fi

os=$(uname -s)
if [[ "$os" == "Darwin" ]]; then
  echo "check-package-mac: host is macOS. This check does not build Jarvis.app."
  echo "check-package-mac: run scripts/package-mac.sh to build, or --check to inspect the toolchain."
  exit 0
fi

snapshot=$(git status --porcelain)
set +e
before_artifacts=$(find dist apps/desktop/src-tauri/binaries target/release/bundle \( -name '*.app' -o -name 'jarvisd-*' \) -print 2>/dev/null | sort)
set -e

assert_refusal() {
  local label="$1"
  shift
  local out code
  set +e
  out=$("$@" 2>&1)
  code=$?
  set -e
  if [[ "$code" -eq 0 ]]; then
    echo "check-package-mac: $label exited 0 on $os; it must refuse" >&2
    echo "$out" >&2
    exit 1
  fi
  if [[ "$code" -ne 2 ]]; then
    echo "check-package-mac: $label exited $code on $os; expected 2" >&2
    echo "$out" >&2
    exit 1
  fi
  if ! echo "$out" | grep -q 'refusing'; then
    echo "check-package-mac: $label did not say it is refusing" >&2
    echo "$out" >&2
    exit 1
  fi
  if ! echo "$out" | grep -q 'macOS'; then
    echo "check-package-mac: $label did not name macOS" >&2
    echo "$out" >&2
    exit 1
  fi
  if ! echo "$out" | grep -q 'does not produce a binary'; then
    echo "check-package-mac: $label did not say it does not produce a binary" >&2
    echo "$out" >&2
    exit 1
  fi
}

assert_refusal "package-mac.sh" bash scripts/package-mac.sh
assert_refusal "package-mac.sh --check" bash scripts/package-mac.sh --check
assert_refusal "package-mac.sh with JARVIS_MAC_SIGN=1" env JARVIS_MAC_SIGN=1 CI=true bash scripts/package-mac.sh

after=$(git status --porcelain)
if [[ "$snapshot" != "$after" ]]; then
  echo "check-package-mac: package-mac.sh changed the worktree on $os" >&2
  echo "before:" >&2
  echo "$snapshot" >&2
  echo "after:" >&2
  echo "$after" >&2
  exit 1
fi

set +e
after_artifacts=$(find dist apps/desktop/src-tauri/binaries target/release/bundle \( -name '*.app' -o -name 'jarvisd-*' \) -print 2>/dev/null | sort)
set -e
if [[ "$before_artifacts" != "$after_artifacts" ]]; then
  echo "check-package-mac: package-mac.sh created bundle artifacts on $os" >&2
  echo "before:" >&2
  echo "$before_artifacts" >&2
  echo "after:" >&2
  echo "$after_artifacts" >&2
  exit 1
fi

echo "check-package-mac: non-macOS refusal is clear (exit 2, no binary) on $os."
