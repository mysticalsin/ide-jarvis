#!/usr/bin/env bash
# Start jarvisd, GET /v1/health, and exit 0 only when the body is status ok
# at the release version. Any failure exits non-zero and the process is stopped.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

TIMEOUT="${JARVIS_SMOKE_TIMEOUT:-20}"
if ! [[ "$TIMEOUT" =~ ^[1-9][0-9]*$ ]]; then
  echo "smoke: JARVIS_SMOKE_TIMEOUT must be a positive integer" >&2
  exit 1
fi

if ! EXPECTED="$(python3 "$ROOT/scripts/release_version.py" --root "$ROOT" check)"; then
  echo "smoke: release version surfaces disagree" >&2
  exit 1
fi

if [[ -n "${JARVISD_BIN:-}" ]]; then
  BIN="$JARVISD_BIN"
else
  PROFILE="${JARVIS_SMOKE_PROFILE:-debug}"
  case "$PROFILE" in
    debug)
      cargo build -p jarvisd --bin jarvisd
      BIN="$ROOT/target/debug/jarvisd"
      ;;
    release)
      cargo build --release -p jarvisd --bin jarvisd
      BIN="$ROOT/target/release/jarvisd"
      ;;
    *)
      echo "smoke: JARVIS_SMOKE_PROFILE must be debug or release" >&2
      exit 1
      ;;
  esac
fi

if [[ ! -x "$BIN" ]]; then
  echo "smoke: cannot start $BIN" >&2
  exit 1
fi

if [[ -n "${JARVIS_SMOKE_PORT:-}" ]]; then
  PORT="$JARVIS_SMOKE_PORT"
  if ! [[ "$PORT" =~ ^[1-9][0-9]*$ ]] || (( PORT > 65535 )); then
    echo "smoke: invalid JARVIS_SMOKE_PORT: $PORT" >&2
    exit 1
  fi
else
  PORT="$(python3 - <<'PY'
import socket
sock = socket.socket()
sock.bind(("127.0.0.1", 0))
print(sock.getsockname()[1])
sock.close()
PY
)"
fi

DATA_DIR="$(mktemp -d "${TMPDIR:-/tmp}/jarvis-smoke.XXXXXX")"
STDOUT_LOG="$(mktemp "${TMPDIR:-/tmp}/jarvis-smoke-out.XXXXXX")"
STDERR_LOG="$(mktemp "${TMPDIR:-/tmp}/jarvis-smoke-err.XXXXXX")"
PID=""

cleanup() {
  local status=$?
  if [[ -n "$PID" ]] && kill -0 "$PID" 2>/dev/null; then
    kill -- "-$PID" 2>/dev/null || kill "$PID" 2>/dev/null || true
    wait "$PID" 2>/dev/null || true
  fi
  rm -rf "$DATA_DIR" "$STDOUT_LOG" "$STDERR_LOG"
  exit "$status"
}
trap cleanup EXIT

set -m
JARVIS_DATA_DIR="$DATA_DIR" "$BIN" --port "$PORT" --data-dir "$DATA_DIR" \
  >"$STDOUT_LOG" 2>"$STDERR_LOG" &
PID=$!
set +m

fail() {
  echo "smoke: $*" >&2
  echo "--- jarvisd stdout ---" >&2
  cat "$STDOUT_LOG" >&2 || true
  echo "--- jarvisd stderr ---" >&2
  cat "$STDERR_LOG" >&2 || true
  exit 1
}

deadline=$((SECONDS + TIMEOUT))
while (( SECONDS < deadline )); do
  if ! kill -0 "$PID" 2>/dev/null; then
    fail "process exited before GET /v1/health returned ok"
  fi
  set +e
  BODY="$(python3 - "$PORT" "$EXPECTED" 2>/dev/null <<'PY'
import json
import sys
import urllib.error
import urllib.request

port, expected = sys.argv[1], sys.argv[2]
url = f"http://127.0.0.1:{port}/v1/health"
try:
    with urllib.request.urlopen(url, timeout=1) as resp:
        body = resp.read().decode()
        code = resp.status
except Exception as exc:
    print(f"wait {exc}", file=sys.stderr)
    sys.exit(2)
if code != 200:
    print(body)
    sys.exit(1)
try:
    payload = json.loads(body)
except json.JSONDecodeError:
    print(body)
    sys.exit(1)
if payload.get("status") != "ok" or payload.get("version") != expected:
    print(body)
    sys.exit(1)
print(body)
sys.exit(0)
PY
)"
  probe=$?
  set -e
  if [[ "$probe" -eq 0 ]]; then
    printf '%s\n' "$BODY"
    exit 0
  fi
  if [[ "$probe" -eq 1 ]]; then
    fail "GET /v1/health was not status ok at version $EXPECTED: ${BODY:-<empty>}"
  fi
  sleep 0.1
done

fail "GET /v1/health did not return status ok within ${TIMEOUT}s"
