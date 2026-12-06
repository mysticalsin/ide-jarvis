#!/usr/bin/env bash
# Loopback smoke for the jarvisd process in this checkout.
#
# Starts the daemon, calls GET /v1/health, GET /healthz,
# GET /v1/projects/smoke/board, and POST /v1/events (one idea_captured).
# Exits 1 when one of those fails. Exit 0 means those calls succeeded.
# It is not a Stage 1 gate pass and it is not VERDICT: PASS.
#
# Labels printed by this script:
#   REAL            this process answered the live route
#   STUB            the route answered and named a local stub
#   NOT INSTALLED   the agent binary is not on PATH
#   SPLIT           the event was stored and the live board did not list the card
#   FAIL            a required check failed

set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

failures=0
note() { printf '%s\n' "$*"; }
fail_line() {
  failures=$((failures + 1))
  printf 'FAIL %s\n' "$*"
}

if ! command -v cargo >/dev/null 2>&1; then
  fail_line "cargo is not on PATH"
  note "SMOKE: failed ($failures)"
  exit 1
fi

note "REAL  building jarvisd from $root"
if ! cargo build -p jarvisd --bin jarvisd; then
  fail_line "cargo build -p jarvisd --bin jarvisd"
  note "SMOKE: failed ($failures)"
  exit 1
fi

bin="$root/target/debug/jarvisd"
if [[ ! -x "$bin" ]]; then
  fail_line "missing binary $bin"
  note "SMOKE: failed ($failures)"
  exit 1
fi

data="$(mktemp -d "${TMPDIR:-/tmp}/jarvis-smoke.XXXXXX")"
port="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
pid=""

cleanup() {
  if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  if [[ -n "${data:-}" && -d "$data" ]]; then
    rm -rf "$data"
  fi
}
trap cleanup EXIT

export JARVIS_DATA_DIR="$data"
export JARVIS_ORG_TOKENS="smoke-token=org-smoke"
unset JARVIS_ENTERPRISE_RBAC || true

"$bin" --port "$port" --data-dir "$data" >"$data/stdout.log" 2>"$data/stderr.log" &
pid=$!

ready=0
for _ in $(seq 1 50); do
  if ! kill -0 "$pid" 2>/dev/null; then
    break
  fi
  if curl -sf -o "$data/health-wait.json" "http://127.0.0.1:${port}/v1/health"; then
    ready=1
    break
  fi
  sleep 0.1
done

if [[ "$ready" -ne 1 ]]; then
  fail_line "jarvisd did not serve /v1/health on 127.0.0.1:${port}"
  note "--- stdout ---"
  cat "$data/stdout.log" || true
  note "--- stderr ---"
  cat "$data/stderr.log" || true
  note "SMOKE: failed ($failures)"
  exit 1
fi

note "REAL  jarvisd pid=$pid 127.0.0.1:${port} data=$data"

health_body="$data/health.json"
health_code="$(curl -sS -o "$health_body" -w '%{http_code}' "http://127.0.0.1:${port}/v1/health")"
health_ok="$(python3 -c 'import json,sys; body=json.load(open(sys.argv[1])); sys.exit(0 if body.get("status")=="ok" and body.get("version") else 1)' "$health_body" 2>/dev/null && echo yes || echo no)"
if [[ "$health_code" == "200" && "$health_ok" == "yes" ]]; then
  note "REAL  GET /v1/health -> 200 $(tr -d '\n' <"$health_body")"
else
  fail_line "GET /v1/health -> ${health_code} $(tr -d '\n' <"$health_body")"
fi

healthz_body="$data/healthz.json"
healthz_code="$(curl -sS -o "$healthz_body" -w '%{http_code}' "http://127.0.0.1:${port}/healthz")"
healthz_ok="$(python3 - "$healthz_body" <<'PY' 2>/dev/null && echo yes || echo no
import json, sys
body = json.load(open(sys.argv[1]))
checks = body.get("checks")
names = [item.get("name") for item in checks] if isinstance(checks, list) else []
ok = (
    body.get("status") == "ok"
    and body.get("ready") is True
    and names == ["event_log", "enterprise", "memory"]
    and all(item.get("status") == "ok" for item in checks)
)
sys.exit(0 if ok else 1)
PY
)"
if [[ "$healthz_code" == "200" && "$healthz_ok" == "yes" ]]; then
  note "REAL  GET /healthz -> 200 $(tr -d '\n' <"$healthz_body")"
else
  fail_line "GET /healthz -> ${healthz_code} $(tr -d '\n' <"$healthz_body")"
fi

board_body="$data/board.json"
board_code="$(curl -sS -o "$board_body" -w '%{http_code}' "http://127.0.0.1:${port}/v1/projects/smoke/board")"
board_summary="$(python3 - "$board_body" <<'PY' || true
import json, sys
body = json.load(open(sys.argv[1]))
lanes = body.get("lanes")
cards = 0
if isinstance(lanes, list):
    for lane in lanes:
        cards += len(lane.get("cards") or [])
print(f"project_id={body.get('project_id')} lanes={len(lanes) if isinstance(lanes, list) else 'missing'} cards={cards} factory_status={body.get('factory_status')!r}")
sys.exit(0 if body.get("project_id") == "smoke" and isinstance(lanes, list) and len(lanes) == 12 else 1)
PY
)"
board_shape=$?
if [[ "$board_code" == "200" && "$board_shape" -eq 0 ]]; then
  note "REAL  GET /v1/projects/smoke/board -> 200 ${board_summary}"
else
  fail_line "GET /v1/projects/smoke/board -> ${board_code} ${board_summary}"
fi

event_id="smoke-$(date +%s)-$$"
event_body="$data/event.json"
cat >"$data/event-req.json" <<EOF
{"id":"${event_id}","seq":1,"ts_ms":0,"org_id":"org-smoke","project_id":"smoke","card_id":"smoke-card","kind":{"type":"idea_captured","title":"smoke"}}
EOF
event_code="$(curl -sS -o "$event_body" -w '%{http_code}' \
  -X POST "http://127.0.0.1:${port}/v1/events" \
  -H 'content-type: application/json' \
  -H 'authorization: Bearer smoke-token' \
  --data-binary @"$data/event-req.json")"
event_match="$(python3 -c 'import json,sys; body=json.load(open(sys.argv[1])); sys.exit(0 if body.get("id")==sys.argv[2] else 1)' "$event_body" "$event_id" 2>/dev/null && echo yes || echo no)"
if [[ "$event_code" == "201" && "$event_match" == "yes" ]]; then
  note "REAL  POST /v1/events idea_captured -> 201 $(tr -d '\n' <"$event_body")"
else
  fail_line "POST /v1/events idea_captured -> ${event_code} $(tr -d '\n' <"$event_body")"
fi

python3 - "$data/events.sqlite" "$event_id" <<'PY'
import sqlite3, sys, time
path, event_id = sys.argv[1], sys.argv[2]
last = "sqlite unread"
for _ in range(20):
    try:
        con = sqlite3.connect(f"file:{path}?mode=ro", uri=True, timeout=1)
        row = con.execute(
            "SELECT id, card_id, project_id, kind FROM events WHERE id = ?",
            (event_id,),
        ).fetchone()
        con.close()
        if row is None:
            print(f"FAIL  events.sqlite has no row for {event_id}")
            sys.exit(2)
        print(f"REAL  events.sqlite row id={row[0]} card_id={row[1]} project_id={row[2]} kind={row[3]}")
        sys.exit(0)
    except sqlite3.Error as err:
        last = str(err)
        time.sleep(0.1)
print(f"FAIL  events.sqlite unreadable: {last}")
sys.exit(2)
PY
sqlite_rc=$?
if [[ "$sqlite_rc" -ne 0 ]]; then
  failures=$((failures + 1))
fi

after_body="$data/board-after.json"
after_code="$(curl -sS -o "$after_body" -w '%{http_code}' "http://127.0.0.1:${port}/v1/projects/smoke/board")"
python3 - "$after_body" "$after_code" <<'PY'
import json, sys
body = json.load(open(sys.argv[1]))
code = sys.argv[2]
found = False
cards = 0
for lane in body.get("lanes") or []:
    for card in lane.get("cards") or []:
        cards += 1
        if card.get("id") == "smoke-card":
            found = True
if code == "200" and found:
    print(f"REAL  board projection lists smoke-card after the append (cards={cards})")
elif code == "200":
    print(f"SPLIT board projection does not list smoke-card after POST /v1/events stored the row (cards={cards}). The event route and the board route do not share one in-memory board.")
else:
    print(f"FAIL  GET /v1/projects/smoke/board after append -> {code}")
    sys.exit(2)
PY
after_rc=$?
if [[ "$after_rc" -ne 0 ]]; then
  failures=$((failures + 1))
fi

enterprise_body="$data/enterprise.json"
enterprise_code="$(curl -sS -o "$enterprise_body" -w '%{http_code}' "http://127.0.0.1:${port}/v1/enterprise")"
if [[ "$enterprise_code" == "200" ]]; then
  note "REAL  GET /v1/enterprise -> 200 $(tr -d '\n' <"$enterprise_body")"
else
  fail_line "GET /v1/enterprise -> ${enterprise_code} $(tr -d '\n' <"$enterprise_body")"
fi

brain_body="$data/brain.json"
brain_code="$(curl -sS -o "$brain_body" -w '%{http_code}' "http://127.0.0.1:${port}/v1/orgs/org-smoke/projects/smoke/brain")"
brain_source="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("source"))' "$brain_body" 2>/dev/null || echo missing)"
if [[ "$brain_code" == "200" && "$brain_source" == "local_stub" ]]; then
  note "STUB  GET /v1/orgs/org-smoke/projects/smoke/brain -> 200 source=local_stub (local SQLite fold, not a live memory process)"
elif [[ "$brain_code" == "200" ]]; then
  note "REAL  GET /v1/orgs/org-smoke/projects/smoke/brain -> 200 source=${brain_source}"
else
  fail_line "GET brain -> ${brain_code} $(tr -d '\n' <"$brain_body")"
fi

if command -v claude >/dev/null 2>&1; then
  note "REAL  claude on PATH: $(command -v claude)"
else
  note "NOT INSTALLED  claude (US-011, US-014, and US-023 stay blocked)"
fi
if command -v codex >/dev/null 2>&1; then
  note "REAL  codex on PATH: $(command -v codex)"
else
  note "NOT INSTALLED  codex (US-023 cannot record two agents)"
fi

note "NOT CHECKED  web Universe page, Apple VM provider, mobile approval decision, and voice. This script does not start them."

if [[ "$failures" -eq 0 ]]; then
  note "SMOKE: ok. Health, board, and one event append succeeded. This is not the Stage 1 gate."
  exit 0
fi
note "SMOKE: failed ($failures)"
exit 1
