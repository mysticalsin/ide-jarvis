#!/usr/bin/env bash
# Build jarvisd, listen on 127.0.0.1:7341, and start the web client on 127.0.0.1:4173.
# Stops the daemon this script started when the web client exits.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

port="${JARVIS_PORT:-7341}"
web_port="${JARVIS_WEB_PORT:-4173}"
data_dir="${JARVIS_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/ide-jarvis}"

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required. rust-toolchain.toml pins Rust 1.100.1." >&2
  exit 1
fi
if ! command -v pnpm >/dev/null 2>&1; then
  echo "pnpm 10.33.4 is required. See apps/web/package.json packageManager." >&2
  exit 1
fi
if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required to wait for /v1/health." >&2
  exit 1
fi

mkdir -p "$data_dir"

echo "Building jarvisd..."
cargo build -p jarvisd

daemon_pid=""
started=0

cleanup() {
  if [[ "$started" -eq 1 && -n "$daemon_pid" ]]; then
    kill "$daemon_pid" 2>/dev/null || true
    wait "$daemon_pid" 2>/dev/null || true
  fi
}
trap cleanup EXIT INT TERM

health_ok() {
  curl -fsS "http://127.0.0.1:${port}/v1/health" >/dev/null 2>&1
}

if health_ok; then
  echo "jarvisd is already healthy on 127.0.0.1:${port}"
else
  echo "Starting jarvisd on 127.0.0.1:${port}"
  echo "Event log: ${data_dir}"
  JARVIS_DATA_DIR="$data_dir" "$root/target/debug/jarvisd" --port "$port" --data-dir "$data_dir" &
  daemon_pid=$!
  started=1
  ready=0
  for _ in $(seq 1 50); do
    if health_ok; then
      ready=1
      break
    fi
    if ! kill -0 "$daemon_pid" 2>/dev/null; then
      wait "$daemon_pid" || true
      started=0
      echo "jarvisd exited before /v1/health returned ok. If the port is taken, the process prints \`port ${port} in use\` and exits 2." >&2
      exit 1
    fi
    sleep 0.1
  done
  if [[ "$ready" -ne 1 ]]; then
    echo "jarvisd did not become healthy on 127.0.0.1:${port}" >&2
    exit 1
  fi
fi

if [[ ! -d "$root/apps/web/node_modules" ]]; then
  echo "Installing apps/web dependencies..."
  (cd "$root/apps/web" && pnpm install --frozen-lockfile)
fi

echo
echo "Daemon  http://127.0.0.1:${port}/v1/health"
echo "Web     http://127.0.0.1:${web_port}/"
echo "Board   http://127.0.0.1:${web_port}/board"
echo "Sample  curl -fsS -X POST --data-binary @${root}/examples/events.jsonl http://127.0.0.1:${port}/v1/projects/jarvis/import"
echo "        then open http://127.0.0.1:${web_port}/board?project=jarvis"
echo
echo "This script does not start Claude Code or Codex. US-011, US-014, and US-023 stay blocked without those CLIs."
echo

cd "$root/apps/web"
JARVIS_API="http://127.0.0.1:${port}" pnpm exec vite --host 127.0.0.1 --port "$web_port" --strictPort
