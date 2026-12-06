#!/usr/bin/env bash
# Acceptance checks for the release scripts.
# Each line names the criterion it checks. Exits non-zero on the first failure.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $*" >&2; exit 1; }

copy_surfaces() {
  local dest="$1"
  mkdir -p "$dest/apps/desktop/src-tauri" "$dest/apps/web"
  cp "$ROOT/Cargo.toml" "$dest/Cargo.toml"
  cp "$ROOT/apps/desktop/src-tauri/Cargo.toml" "$dest/apps/desktop/src-tauri/Cargo.toml"
  cp "$ROOT/apps/desktop/src-tauri/tauri.conf.json" "$dest/apps/desktop/src-tauri/tauri.conf.json"
  cp "$ROOT/apps/web/package.json" "$dest/apps/web/package.json"
}

fingerprint() {
  local dest="$1"
  sha256sum \
    "$dest/Cargo.toml" \
    "$dest/apps/desktop/src-tauri/Cargo.toml" \
    "$dest/apps/desktop/src-tauri/tauri.conf.json" \
    "$dest/apps/web/package.json"
}

# version helper prints the workspace version when the release surfaces agree
AGREED="$("$ROOT/scripts/version.sh")"
if [[ ! "$AGREED" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  fail "version helper prints the workspace version when the release surfaces agree (got $AGREED)"
fi
pass "version helper prints the workspace version when the release surfaces agree ($AGREED)"

# version helper exits non-zero when a release surface disagrees
DRIFT="$(mktemp -d "${TMPDIR:-/tmp}/jarvis-version-drift.XXXXXX")"
copy_surfaces "$DRIFT"
python3 - "$DRIFT/apps/web/package.json" <<'PY'
import pathlib, re, sys
path = pathlib.Path(sys.argv[1])
text, count = re.subn(r'("version"\s*:\s*")([^"]+)(")', r"\g<1>9.9.9\3", path.read_text(), count=1)
if count != 1:
    raise SystemExit("web package has no version")
path.write_text(text)
PY
set +e
JARVIS_ROOT="$DRIFT" "$ROOT/scripts/version.sh" >/dev/null 2>"$DRIFT/err"
drift_code=$?
set -e
if [[ "$drift_code" -eq 0 ]]; then
  fail "version helper exits non-zero when a release surface disagrees"
fi
if ! grep -q "disagree" "$DRIFT/err"; then
  fail "version helper exits non-zero when a release surface disagrees (no disagree message)"
fi
pass "version helper exits non-zero when a release surface disagrees"

# bump helper writes X.Y.Z into every release surface
BUMP="$(mktemp -d "${TMPDIR:-/tmp}/jarvis-version-bump.XXXXXX")"
copy_surfaces "$BUMP"
JARVIS_ROOT="$BUMP" "$ROOT/scripts/bump-version.sh" 1.2.3 >"$BUMP/out"
if ! grep -q "1.2.3" "$BUMP/out"; then
  fail "bump helper writes X.Y.Z into every release surface (no output)"
fi
bumped="$(JARVIS_ROOT="$BUMP" "$ROOT/scripts/version.sh")"
if [[ "$bumped" != "1.2.3" ]]; then
  fail "bump helper writes X.Y.Z into every release surface (check printed $bumped)"
fi
for file in \
  "$BUMP/Cargo.toml" \
  "$BUMP/apps/desktop/src-tauri/Cargo.toml" \
  "$BUMP/apps/desktop/src-tauri/tauri.conf.json" \
  "$BUMP/apps/web/package.json"
do
  if ! grep -q '1.2.3' "$file"; then
    fail "bump helper writes X.Y.Z into every release surface ($file)"
  fi
done
live_after="$("$ROOT/scripts/version.sh")"
if [[ "$live_after" != "$AGREED" ]]; then
  fail "bump helper writes X.Y.Z into every release surface (live tree changed to $live_after)"
fi
pass "bump helper writes X.Y.Z into every release surface"

# bump helper exits non-zero when the version is not X.Y.Z
BAD="$(mktemp -d "${TMPDIR:-/tmp}/jarvis-version-bad.XXXXXX")"
copy_surfaces "$BAD"
before="$(fingerprint "$BAD")"
set +e
JARVIS_ROOT="$BAD" "$ROOT/scripts/bump-version.sh" v1.2.3 >/dev/null 2>"$BAD/err"
bad_code=$?
set -e
after="$(fingerprint "$BAD")"
if [[ "$bad_code" -eq 0 ]]; then
  fail "bump helper exits non-zero when the version is not X.Y.Z"
fi
if [[ "$before" != "$after" ]]; then
  fail "bump helper exits non-zero when the version is not X.Y.Z (files changed)"
fi
set +e
JARVIS_ROOT="$BAD" "$ROOT/scripts/bump-version.sh" 1.2 >/dev/null 2>"$BAD/short.err"
short_code=$?
set -e
if [[ "$short_code" -eq 0 ]]; then
  fail "bump helper exits non-zero when the version is not X.Y.Z (1.2 accepted)"
fi
pass "bump helper exits non-zero when the version is not X.Y.Z"

# smoke script exits non-zero when jarvisd cannot be started
set +e
JARVISD_BIN="/no/such/jarvisd" "$ROOT/scripts/smoke-jarvisd.sh" >/tmp/jarvis-smoke-missing.out 2>/tmp/jarvis-smoke-missing.err
missing_code=$?
set -e
if [[ "$missing_code" -eq 0 ]]; then
  fail "smoke script exits non-zero when jarvisd cannot be started"
fi
if ! grep -q "cannot start" /tmp/jarvis-smoke-missing.err; then
  fail "smoke script exits non-zero when jarvisd cannot be started (no cannot start message)"
fi
pass "smoke script exits non-zero when jarvisd cannot be started"

# smoke script exits non-zero when GET /v1/health is not ok
BAD_BIN="$(mktemp "${TMPDIR:-/tmp}/jarvis-bad-health.XXXXXX")"
cat >"$BAD_BIN" <<'PY'
#!/usr/bin/env python3
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port = None
args = sys.argv[1:]
index = 0
while index < len(args):
    if args[index] == "--port":
        port = int(args[index + 1])
        index += 2
    elif args[index].startswith("--port="):
        port = int(args[index].split("=", 1)[1])
        index += 1
    else:
        index += 1

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b'{"status":"down","version":"0.1.0"}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, fmt, *args):
        return

ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
PY
chmod 755 "$BAD_BIN"
set +e
JARVISD_BIN="$BAD_BIN" JARVIS_SMOKE_TIMEOUT=5 "$ROOT/scripts/smoke-jarvisd.sh" \
  >/tmp/jarvis-smoke-bad.out 2>/tmp/jarvis-smoke-bad.err
bad_health=$?
set -e
if [[ "$bad_health" -eq 0 ]]; then
  fail "smoke script exits non-zero when GET /v1/health is not ok"
fi
pass "smoke script exits non-zero when GET /v1/health is not ok"

# smoke script exits 0 when GET /v1/health returns status ok at the release version
OK_BIN="$(mktemp "${TMPDIR:-/tmp}/jarvis-ok-health.XXXXXX")"
cat >"$OK_BIN" <<PY
#!/usr/bin/env python3
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port = None
args = sys.argv[1:]
index = 0
while index < len(args):
    if args[index] == "--port":
        port = int(args[index + 1])
        index += 2
    elif args[index].startswith("--port="):
        port = int(args[index].split("=", 1)[1])
        index += 1
    else:
        index += 1

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b'{"status":"ok","version":"$AGREED"}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, fmt, *args):
        return

ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
PY
chmod 755 "$OK_BIN"
OK_BODY="$(JARVISD_BIN="$OK_BIN" JARVIS_SMOKE_TIMEOUT=5 "$ROOT/scripts/smoke-jarvisd.sh")"
if [[ "$OK_BODY" != "{\"status\":\"ok\",\"version\":\"$AGREED\"}" ]]; then
  fail "smoke script exits 0 when GET /v1/health returns status ok at the release version (got $OK_BODY)"
fi
pass "smoke script exits 0 when GET /v1/health returns status ok at the release version"

# smoke script starts the jarvisd binary and matches its health version
if [[ ! -x "$ROOT/target/debug/jarvisd" ]]; then
  cargo build -p jarvisd --bin jarvisd
fi
REAL_BODY="$(JARVISD_BIN="$ROOT/target/debug/jarvisd" "$ROOT/scripts/smoke-jarvisd.sh")"
if [[ "$REAL_BODY" != "{\"status\":\"ok\",\"version\":\"$AGREED\"}" ]]; then
  fail "smoke script starts the jarvisd binary and matches its health version (got $REAL_BODY)"
fi
pass "smoke script starts the jarvisd binary and matches its health version ($REAL_BODY)"

rm -rf "$DRIFT" "$BUMP" "$BAD" "$BAD_BIN" "$OK_BIN"
echo "check-release: ok"
