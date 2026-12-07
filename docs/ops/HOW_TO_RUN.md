# How to run IDE Jarvis

Local run: the `jarvisd` daemon on `127.0.0.1:7341`, and the web client on `127.0.0.1:4173`. The client proxies `/v1` to the daemon.

## Install Rust

`rust-toolchain.toml` pins Rust **1.100.1** with `rustfmt` and `clippy`. `cargo` inside this repo selects that toolchain.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
# open a new shell so cargo is on PATH
rustup toolchain install 1.100.1 --profile minimal --component rustfmt,clippy
rustc --version
cargo --version
```

## Install Node.js and pnpm

`apps/web` uses Vite 8.4.1. That package declares Node.js `^20.19.0 || >=22.12.0` (`apps/web/pnpm-lock.yaml`). `apps/web/package.json` pins `pnpm@10.33.4`.

Install a Node.js build in that range, then:

```sh
corepack enable
corepack prepare pnpm@10.33.4 --activate
node --version
pnpm --version
```

The smoke script also needs `curl`.

## Build the daemon

From the repository root:

```sh
cargo build -p jarvisd
```

That writes the debug binary to `target/debug/jarvisd`. `cargo build -p jarvisd --release` writes `target/release/jarvisd` instead. The steps below use the debug binary.

## Start jarvisd

```sh
./target/debug/jarvisd --data-dir "$HOME/.local/share/jarvisd"
```

The process binds `127.0.0.1:7341`. `--port <n>` (or `--port=<n>`) selects another port. If that port is taken, the process exits 2 and prints `port <port> in use`.

`--data-dir` is the event log directory (`events.sqlite`). Without it, the log goes to a new directory named `jarvisd-<pid>` under the system temp directory. That directory lasts for the life of the process.

Leave this process running.

## Start the web client

In a second shell:

```sh
cd apps/web
pnpm install --frozen-lockfile
pnpm dev
```

`pnpm dev` runs `vite --host 127.0.0.1 --port 4173 --strictPort`. Open `http://127.0.0.1:4173/`. Vite proxies `/v1` to `http://127.0.0.1:7341`. Set `JARVIS_API` to point the proxy at another daemon origin.

## Health check

```sh
curl -fsS -D - http://127.0.0.1:7341/v1/health
```

Expect HTTP 200 and `{"status":"ok","version":"0.1.0"}`. `version` is the `jarvisd` crate version from the workspace (`0.1.0`). This is the liveness and version check. It can return 200 while the process is not ready to serve the board.

The same check through the web proxy, once `pnpm dev` is up:

```sh
curl -fsS http://127.0.0.1:4173/v1/health
```

## Readiness probe

`GET /healthz` is the readiness probe on the daemon port. It returns 200 when the event log, the enterprise directory, and the memory stub are readable. It returns 503 when any of those checks fail. The probe does not create those files. The web client proxies `/v1` only, so this route stays on `127.0.0.1:7341`.

```sh
curl -fsS -D - http://127.0.0.1:7341/healthz
```

A ready body is `{"status":"ok","ready":true,"checks":[{"name":"event_log","status":"ok"},{"name":"enterprise","status":"ok"},{"name":"memory","status":"ok"}]}`. `curl -fsS` exits non-zero on 503.

## Open the board

Open `http://127.0.0.1:4173/board`. The page requests project `jarvis`. Add `?project=<id>` for another project. A new data directory has twelve empty lanes.

The board document from the daemon:

```sh
curl -fsS http://127.0.0.1:7341/v1/projects/jarvis/board
```

The header reads `factory not connected` until `JARVIS_FACTORY_ROOT` is a software-factory checkout. These steps do not set that variable, and they do not set `JARVIS_ORG_TOKENS` or `JARVIS_GITHUB_TOKEN`.

## Smoke

`scripts/smoke-prod.sh` runs the path above and exits non-zero if any step fails:

1. `cargo`, `node`, `pnpm`, and `curl` are on `PATH`.
2. `cargo build -p jarvisd`.
3. Start `target/debug/jarvisd` on `127.0.0.1:7341` with a temporary data directory.
4. `pnpm install --frozen-lockfile` and `pnpm dev` in `apps/web` (`127.0.0.1:4173`).
5. `GET /v1/health` returns 200 with `"status":"ok"` and the workspace version.
6. Open `http://127.0.0.1:4173/board?project=jarvis` in Chromium and require the Board heading plus 12 lanes.

Ports 7341 and 4173 must be free. The script installs Playwright's Chromium (`pnpm exec playwright install chromium` in `apps/web`) and stops both processes when it finishes, including on failure. It starts `jarvisd` and Vite with `JARVIS_ORG_TOKENS`, `JARVIS_GITHUB_TOKEN`, `JARVIS_GITHUB_API`, `JARVIS_FACTORY_ROOT`, `JARVIS_FACTORY`, and `JARVIS_T4_COMMAND` unset, so the smoke uses `sidecars/t4/server` and does not read a factory checkout or those credentials.

```sh
scripts/smoke-prod.sh
```

Stdout from one passing run is `docs/evidence/prod/smoke-prod.txt`.

## Release checksums

`scripts/check-release-checksums.sh` checks a directory of release files against `SHA256SUMS`.

```sh
scripts/check-release-checksums.sh --write dist/release
scripts/check-release-checksums.sh dist/release
```

`--write` rewrites `SHA256SUMS` from the regular files in that directory (SHA-256, two spaces, relative path). The check exits 0 only when every listed file matches and every regular file is listed. Exit 1 means the directory is not intact. Exit 2 means the path is missing or is not a directory. Symlinks, paths that leave the directory, and an empty manifest are rejected. The acceptance script is `scripts/check-release-checksums.test.sh`.

This exit is the checksum check. It is not a Stage 1 gate pass.
