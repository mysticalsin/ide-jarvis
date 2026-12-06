#!/usr/bin/env bash
# Build jarvisd, serve it on 127.0.0.1:7341, start apps/web, check GET /v1/health,
# and open the board. Exits non-zero if any step fails.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

DATA_DIR=""
JARVISD_PID=""
WEB_PID=""
CHECKER=""

die() {
  echo "FAIL: $*" >&2
  exit 1
}

step() {
  echo "==> $*"
}

kill_tree() {
  local pid=$1
  local child
  for child in $(ps -o pid= --ppid "$pid" 2>/dev/null || true); do
    kill_tree "$child"
  done
  kill "$pid" 2>/dev/null || true
}

cleanup() {
  local status=$?
  if [[ -n "$WEB_PID" ]]; then
    kill_tree "$WEB_PID"
    wait "$WEB_PID" 2>/dev/null || true
  fi
  if [[ -n "$JARVISD_PID" ]]; then
    kill_tree "$JARVISD_PID"
    wait "$JARVISD_PID" 2>/dev/null || true
  fi
  if [[ -n "$CHECKER" ]]; then
    rm -f "$CHECKER"
  fi
  if [[ "$status" -ne 0 && -n "$DATA_DIR" && -d "$DATA_DIR" ]]; then
    if [[ -f "$DATA_DIR/jarvisd.log" ]]; then
      echo "---- jarvisd log ----" >&2
      tail -n 80 "$DATA_DIR/jarvisd.log" >&2 || true
    fi
    if [[ -f "$DATA_DIR/web.log" ]]; then
      echo "---- web log ----" >&2
      tail -n 80 "$DATA_DIR/web.log" >&2 || true
    fi
  fi
  if [[ -n "$DATA_DIR" ]]; then
    rm -rf "$DATA_DIR"
  fi
}
trap cleanup EXIT

require_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "missing command: $1 (see docs/ops/HOW_TO_RUN.md)"
}

port_in_use() {
  node --input-type=commonjs -e '
    const net = require("net");
    const port = Number(process.argv[1]);
    const socket = net.connect({ host: "127.0.0.1", port });
    const done = (code) => { socket.destroy(); process.exit(code); };
    socket.on("connect", () => done(0));
    socket.on("error", () => done(1));
  ' "$1"
}

wait_http() {
  local url=$1
  local pid=$2
  local attempts=$3
  local i
  for ((i = 1; i <= attempts; i++)); do
    if ! kill -0 "$pid" 2>/dev/null; then
      return 1
    fi
    if curl -fsS --max-time 2 -o /dev/null "$url" 2>/dev/null; then
      return 0
    fi
    sleep 1
  done
  return 1
}

step "check tools"
require_cmd cargo
require_cmd node
require_cmd pnpm
require_cmd curl
echo "$(rustc --version)"
echo "$(cargo --version)"
echo "node $(node --version)"
echo "pnpm $(pnpm --version)"

VERSION=$(awk '
  $0 == "[workspace.package]" { inpkg = 1; next }
  inpkg && $1 == "version" { gsub(/"/, "", $3); print $3; exit }
' "$ROOT/Cargo.toml")
[[ -n "$VERSION" ]] || die "could not read workspace package version from Cargo.toml"

step "cargo build -p jarvisd"
cargo build -p jarvisd
BIN="$ROOT/target/debug/jarvisd"
[[ -x "$BIN" ]] || die "build did not produce $BIN"

if port_in_use 7341; then
  die "127.0.0.1:7341 is already in use"
fi
if port_in_use 4173; then
  die "127.0.0.1:4173 is already in use"
fi

DATA_DIR=$(mktemp -d "${TMPDIR:-/tmp}/jarvisd-smoke.XXXXXX")

step "start jarvisd on 127.0.0.1:7341"
# Credential and factory variables stay out of this process. The provider
# sidecar is the repo script sidecars/t4/server.
env \
  -u JARVIS_ORG_TOKENS \
  -u JARVIS_GITHUB_TOKEN \
  -u JARVIS_GITHUB_API \
  -u JARVIS_FACTORY_ROOT \
  -u JARVIS_FACTORY \
  -u JARVIS_T4_COMMAND \
  "$BIN" --data-dir "$DATA_DIR" >"$DATA_DIR/jarvisd.log" 2>&1 &
JARVISD_PID=$!

if ! wait_http "http://127.0.0.1:7341/v1/health" "$JARVISD_PID" 30; then
  die "jarvisd did not accept GET /v1/health on 127.0.0.1:7341"
fi

node --input-type=commonjs -e '
  const fs = require("fs");
  const port = 7341;
  const text = fs.readFileSync("/proc/net/tcp", "utf8");
  const found = [];
  for (const line of text.split("\n").slice(1)) {
    const parts = line.trim().split(/\s+/);
    if (parts.length < 4) continue;
    const [ip, hexPort] = parts[1].split(":");
    if (parseInt(hexPort, 16) !== port) continue;
    if (parts[3] !== "0A") continue;
    found.push(ip.toUpperCase());
  }
  if (found.length === 0) {
    console.error("no LISTEN socket on port 7341");
    process.exit(1);
  }
  for (const ip of found) {
    if (ip !== "0100007F") {
      console.error("port 7341 is not bound to 127.0.0.1 (" + ip + ")");
      process.exit(1);
    }
  }
  console.log("listening 127.0.0.1:7341");
'

step "install and start apps/web"
(
  cd "$ROOT/apps/web"
  pnpm install --frozen-lockfile
  pnpm exec playwright install chromium
)
(
  cd "$ROOT/apps/web"
  env \
    -u JARVIS_ORG_TOKENS \
    -u JARVIS_GITHUB_TOKEN \
    -u JARVIS_API \
    pnpm dev
) >"$DATA_DIR/web.log" 2>&1 &
WEB_PID=$!

if ! wait_http "http://127.0.0.1:4173/" "$WEB_PID" 90; then
  die "apps/web did not serve http://127.0.0.1:4173/"
fi

step "GET /v1/health"
health_code=$(curl -sS --max-time 5 -o "$DATA_DIR/health.json" -w "%{http_code}" "http://127.0.0.1:7341/v1/health") || die "GET /v1/health failed"
[[ "$health_code" == "200" ]] || die "GET /v1/health returned HTTP $health_code"
node --input-type=commonjs -e '
  const fs = require("fs");
  const body = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
  const expected = process.argv[2];
  if (body.status !== "ok") {
    console.error("health status " + JSON.stringify(body.status));
    process.exit(1);
  }
  if (body.version !== expected) {
    console.error("health version " + JSON.stringify(body.version) + " expected " + expected);
    process.exit(1);
  }
  console.log("GET /v1/health " + JSON.stringify(body));
' "$DATA_DIR/health.json" "$VERSION"

proxy_code=$(curl -sS --max-time 5 -o "$DATA_DIR/health-proxy.json" -w "%{http_code}" "http://127.0.0.1:4173/v1/health") || die "proxied GET /v1/health failed"
[[ "$proxy_code" == "200" ]] || die "proxied GET /v1/health returned HTTP $proxy_code"
cmp -s "$DATA_DIR/health.json" "$DATA_DIR/health-proxy.json" || die "proxied /v1/health did not match the daemon"

step "open the board"
board_code=$(curl -sS --max-time 5 -o "$DATA_DIR/board.json" -w "%{http_code}" "http://127.0.0.1:7341/v1/projects/jarvis/board") || die "GET /v1/projects/jarvis/board failed"
[[ "$board_code" == "200" ]] || die "GET /v1/projects/jarvis/board returned HTTP $board_code"
node --input-type=commonjs -e '
  const fs = require("fs");
  const body = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
  if (body.project_id !== "jarvis") {
    console.error("project_id " + JSON.stringify(body.project_id));
    process.exit(1);
  }
  if (!Array.isArray(body.lanes) || body.lanes.length !== 12) {
    console.error("expected 12 lanes, got " + (body.lanes && body.lanes.length));
    process.exit(1);
  }
  console.log("GET /v1/projects/jarvis/board lanes=" + body.lanes.length);
' "$DATA_DIR/board.json"

page_code=$(curl -sS --max-time 5 -o "$DATA_DIR/board.html" -w "%{http_code}" "http://127.0.0.1:4173/board?project=jarvis") || die "GET /board failed"
[[ "$page_code" == "200" ]] || die "GET /board returned HTTP $page_code"
grep -q 'id="root"' "$DATA_DIR/board.html" || die "GET /board did not return the web client"

CHECKER="$ROOT/apps/web/.smoke-board.mjs"
cat >"$CHECKER" <<'EOF'
import { chromium } from "playwright";

const url = "http://127.0.0.1:4173/board?project=jarvis";
const browser = await chromium.launch({ headless: true });
try {
  const page = await browser.newPage();
  const response = await page.goto(url, { waitUntil: "domcontentloaded", timeout: 20000 });
  if (!response || response.status() !== 200) {
    throw new Error(`board navigation status ${response ? response.status() : "none"}`);
  }
  await page.waitForSelector("main.board-page h1", { timeout: 15000 });
  const heading = (await page.locator("main.board-page h1").innerText()).trim();
  if (heading !== "Board") {
    throw new Error(`board heading ${JSON.stringify(heading)}`);
  }
  await page.waitForSelector("[data-lane]", { timeout: 15000 });
  const lanes = await page.locator("[data-lane]").count();
  if (lanes !== 12) {
    throw new Error(`expected 12 rendered lanes, got ${lanes}`);
  }
  const project = await page.locator("[data-project]").getAttribute("data-project");
  if (project !== "jarvis") {
    throw new Error(`project ${JSON.stringify(project)}`);
  }
  const banners = await page.locator(".banner").count();
  if (banners !== 0) {
    const text = await page.locator(".banner").first().innerText();
    throw new Error(`board error banner: ${text}`);
  }
  const viaProxy = await page.evaluate(async () => {
    const res = await fetch("/v1/projects/jarvis/board", { cache: "no-store" });
    const body = await res.json();
    return { status: res.status, lanes: Array.isArray(body.lanes) ? body.lanes.length : -1, project_id: body.project_id };
  });
  if (viaProxy.status !== 200 || viaProxy.lanes !== 12 || viaProxy.project_id !== "jarvis") {
    throw new Error(`board fetch via web proxy ${JSON.stringify(viaProxy)}`);
  }
  console.log("board open: project=jarvis heading=Board lanes=12");
} finally {
  await browser.close();
}
EOF

(
  cd "$ROOT/apps/web"
  node .smoke-board.mjs
)

echo "smoke-prod: ok"
