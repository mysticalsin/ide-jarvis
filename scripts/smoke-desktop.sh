#!/usr/bin/env bash
# Smoke the Linux desktop build. Static checks always run.
# A GUI check runs when a display or xvfb is available, unless --no-gui is passed.
#
# This does not start Claude Code or Codex.
# It does not set passes for US-011, US-014, or US-023.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

gui="auto"
if [[ "${1:-}" == "--no-gui" ]]; then
  gui="off"
elif [[ "${1:-}" == "--gui" ]]; then
  gui="on"
elif [[ -n "${1:-}" ]]; then
  echo "usage: scripts/smoke-desktop.sh [--no-gui | --gui]" >&2
  exit 2
fi

fail() {
  echo "FAIL: $1" >&2
  exit 1
}

bin="$root/target/release/jarvis-desktop"
daemon="$root/target/release/jarvisd"
index="$root/apps/web/dist/index.html"

[[ -x "$bin" ]] || fail "missing $bin (run scripts/package-desktop.sh)"
[[ -x "$daemon" ]] || fail "missing $daemon"
[[ -f "$index" ]] || fail "missing $index"
grep -q '<title>Jarvis</title>' "$index" || fail "built index title is not Jarvis"
if grep -Eq '(src|href)="/' "$index"; then
  fail "dist/index.html still has absolute asset URLs"
fi
grep -Eq '(src|href)="\./' "$index" || fail "dist/index.html has no relative asset URLs"
file "$bin" | grep -q ELF || fail "jarvis-desktop is not an ELF binary"
ldd "$bin" | grep -q 'libwebkit2gtk-4.1' || fail "jarvis-desktop is not linked to libwebkit2gtk-4.1"
echo "static smoke ok: $bin"

if [[ "$gui" == "off" ]]; then
  echo "GUI smoke: NOT RUN (--no-gui)"
  exit 0
fi

run_gui() {
  local port
  port="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)"
  local out
  out="$(mktemp)"
  echo "GUI smoke on 127.0.0.1:$port DISPLAY=${DISPLAY:-unset}"
  set +e
  timeout --signal=KILL 60s \
    env JARVIS_PORT="$port" \
    JARVISD_BIN="$daemon" \
    JARVIS_DESKTOP_MEASURE=1 \
    "$bin" >"$out" 2>&1
  local code=$?
  set -e
  if command -v fuser >/dev/null 2>&1; then
    fuser -k "${port}/tcp" >/dev/null 2>&1 || true
  fi
  cat "$out"
  if [[ "$code" -ne 0 ]]; then
    echo "FAIL: jarvis-desktop exited $code" >&2
    exit 1
  fi
  grep -Eq '^interactive_ms [0-9]+$' "$out" || fail "no interactive_ms line"
  echo "GUI smoke ok"
}

if [[ -n "${DISPLAY:-}" ]]; then
  run_gui
  exit 0
fi

if command -v xvfb-run >/dev/null 2>&1; then
  echo "No DISPLAY. Retrying GUI smoke under xvfb-run."
  exec xvfb-run -a bash "$root/scripts/smoke-desktop.sh" --gui
fi

if [[ "$gui" == "on" ]]; then
  fail "GUI smoke requested, but DISPLAY is unset and xvfb-run is missing"
fi
echo "GUI smoke: NOT RUN (no DISPLAY and no xvfb-run)"
exit 0
