# IDE Jarvis

IDE Jarvis is an agentic IDE: a Rust daemon (`jarvisd`) and a React client, where one person runs a fleet of coding agents through a 12-lane board, a factory canvas, a terminal Control Room, a workspace per card, merge intelligence, a QA factory, memory, a harness studio, Universe and Brain views, and voice.

Slug when published: `ide-jarvis`.

Default and canonical working branch: `main`. Historical pre-consolidation state is tagged `archive/pre-consolidation`.

`CONTRIBUTING.md` is the contributor guide. It does not record a pass.

## Run the IDE

Pinned tools: Rust **1.100.1** (`rust-toolchain.toml`, with rustfmt and clippy), Node.js **22.23.5**, pnpm **10.33.4** (`apps/web/package.json` `packageManager`). Do not float those.

[docs/ops/HOW_TO_RUN.md](docs/ops/HOW_TO_RUN.md) is the production runbook: install Rust and Node, `cargo build -p jarvisd`, start the daemon on `127.0.0.1:7341`, start `apps/web`, `GET /v1/health`, and open the board. `scripts/smoke-prod.sh` runs that path and exits non-zero if a step fails. A sample log is [docs/evidence/prod/smoke-prod.txt](docs/evidence/prod/smoke-prod.txt). `scripts/dev.sh` below is the one-command path.

1. Install Rust with rustup. The toolchain file selects 1.100.1 on the next `cargo` command.
2. Install Node.js 22.23.5 and pnpm 10.33.4 (`corepack enable && corepack prepare pnpm@10.33.4 --activate`, or `npm install -g pnpm@10.33.4`).
3. On Debian or Ubuntu, install the desktop libraries once: `bash scripts/linux-desktop-deps.sh`. `cargo test` compiles the Tauri shell, so this step is required on Linux even if you only want the web client. macOS uses the system WebKit and skips that script.
4. From a checkout of `main`, start the daemon and the web client: `bash scripts/dev.sh`.
5. Open IDE Jarvis at [http://127.0.0.1:4173/](http://127.0.0.1:4173/) (Board command center, also at `/board`). The daemon listens on `127.0.0.1:7341`. Health is [http://127.0.0.1:7341/v1/health](http://127.0.0.1:7341/v1/health) and readiness is [http://127.0.0.1:7341/healthz](http://127.0.0.1:7341/healthz).
6. Load the sample event log, then open the same project:

   ```sh
   curl -fsS -X POST --data-binary @examples/events.jsonl \
     http://127.0.0.1:7341/v1/projects/jarvis/import
   ```

   [http://127.0.0.1:4173/board?project=jarvis](http://127.0.0.1:4173/board?project=jarvis)

`scripts/dev.sh` builds `target/debug/jarvisd`, binds `127.0.0.1:7341` unless `JARVIS_PORT` is set, stores the event log under `${XDG_DATA_HOME:-$HOME/.local/share}/ide-jarvis` unless `JARVIS_DATA_DIR` is set, and starts Vite on `127.0.0.1:4173` (`JARVIS_WEB_PORT` overrides the web port). The web client proxies `/v1` to the daemon. Stopping the script stops the daemon it started. If port 7341 is already taken, `jarvisd` exits 2 and prints `port 7341 in use`.

`POST /v1/events` returns 401 unless `JARVIS_ORG_TOKENS` is a comma-separated list of `token=org_id` pairs and the client sends `Authorization: Bearer <token>`. The board, import, and health routes do not use that header. The web client does not send a bearer token.

Manual equivalents, without `scripts/dev.sh`:

```sh
cargo build -p jarvisd
./target/debug/jarvisd --data-dir "$HOME/.local/share/ide-jarvis"
```

```sh
cd apps/web
pnpm install --frozen-lockfile
pnpm dev
```

## Desktop smoke build

`bash scripts/desktop-smoke.sh` installs web dependencies if needed, runs `pnpm build` in `apps/web`, then `cargo build -p jarvisd -p jarvis-desktop`.

It does not open a window and does not record a cold start. On a machine with a display:

```sh
JARVISD_BIN="$PWD/target/debug/jarvisd" ./target/debug/jarvis-desktop
```

The shell loads `apps/web/dist` and attaches to `127.0.0.1:7341`. If that port is already healthy, it attaches instead of starting a second daemon. Linux needs the packages from `scripts/linux-desktop-deps.sh`. A Mac build uses the same commands; this smoke script does not produce an installer. The Linux deb path is `scripts/package-desktop.sh`.

## Tests

Linux first: `bash scripts/linux-desktop-deps.sh`.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

```sh
cd apps/web
pnpm install --frozen-lockfile
pnpm exec playwright install chromium
pnpm typecheck
pnpm test
```

Pull requests into `main` run that gate in `.github/workflows/ci.yml`, plus `scripts/check-no-t3-branding.sh`.

## What is not ready

US-011, US-014, and US-023 stay `passes: false` with `BLOCKED` notes in `docs/pack/prd.json`. `claude` and `codex` are not on `PATH` in the build environment, and no login is available, so a real Claude Code session, a real permission prompt answered from the board, and the Stage 1 two-agent recording were not produced. `scripts/dev.sh` does not start those CLIs. Details are in `KNOWN_ISSUES.md` and `docs/evidence/stage-1/README.md`. This packaging work does not mark those stories passing.

## Layout

| Path | What it is |
|---|---|
| `crates/jarvisd` | Localhost daemon. Default bind is `127.0.0.1:7341`. |
| `apps/web` | React client (Vite). Dev server is `127.0.0.1:4173`. |
| `apps/desktop` | Tauri 2 shell that bundles the web client and attaches to `jarvisd`. |
| `crates/` | Event contract, board rules, store, PTY, workspace, voice, factory helpers, `jarvisctl`. |
| `factory/machines.json` | Factory state names only. The factory sidecar clones the private factory at runtime. |
| `examples/events.jsonl` | Sample event log |
| `docs/pack/` | PRD, ADRs, event contract, design system, research |
| `docs/pack/prd.json` | 25 Stage 1 stories. `passes: true` only after a cross-family verify |
| `scripts/dev.sh` | One command: daemon plus web client. |
| `scripts/desktop-smoke.sh` | Compile the desktop shell. Does not launch it. |
| `scripts/linux-desktop-deps.sh` | Debian/Ubuntu libraries for the Tauri crate. |

## Build

```sh
bash scripts/check-no-t3-branding.sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

In `apps/web`: `pnpm typecheck && pnpm test`.

GitHub Actions runs that set as one matrix. The branding cell scans every top-level path except `docs/pack`, and it rejects spaced, punctuated, joined, and logo-filename forms of the upstream editor name. `docs/pack` is the only tree allowed to carry the historical name.

## Desktop package (Linux)

The supported path builds the web client with `pnpm build`, then the Tauri 2 shell, and on Linux emits a deb. macOS `.app` / `.dmg` bundles are not produced by this Linux command.

```sh
# Linux packages listed in scripts/desktop-linux-deps.txt
bash scripts/package-desktop.sh
bash scripts/smoke-desktop.sh
```

`apps/desktop` `pnpm build` is `tauri build --bundles deb`. It sets `JARVIS_DESKTOP_BUNDLE=1` so `apps/web` `pnpm build` emits relative asset URLs for the desktop webview. A plain `pnpm --dir apps/web build` stays on site-root URLs for the browser. `cargo test` does not run that frontend build.

`bash scripts/package-desktop.sh --no-bundle` stops after the release binaries. The smoke does not start Claude Code or Codex, and it does not mark US-011, US-014, or US-023 passed.

## Mac app

`scripts/package-mac.sh` builds a Tauri 2 `Jarvis.app` that bundles the web client and `jarvisd`. It runs only on macOS with Xcode. On any other OS it exits 2 and does not write a binary. Toolchain, signing, and the MOCK stub are in `docs/desktop/PACKAGE_MAC.md`. CI runs `scripts/check-package-mac.sh`.

Release directory checksums:

```sh
scripts/check-release-checksums.sh --write <release-dir>
scripts/check-release-checksums.sh <release-dir>
```

Exit 0 means every file matches `SHA256SUMS`. That exit is the checksum check. It is not a story pass.

Canonical branch: `main`. Short-lived story branches merge into `main` via green PRs and are deleted after merge.

## Release

`scripts/version.sh` prints the release version. `scripts/bump-version.sh X.Y.Z` writes that version into the workspace, the desktop shell, and the web package. `scripts/smoke-jarvisd.sh` starts `jarvisd` and exits non-zero unless `GET /v1/health` returns `"status":"ok"` at that version. `scripts/package-release.sh` builds the daemon, the web client, and the desktop shell into `dist/release/<version>/`.

Environment variables are listed in `docs/ENV.md`. What a package does and does not prove is in `docs/RELEASE.md`.

US-011, US-014, and US-023 stay blocked. These scripts do not mark the Stage 1 gate passed.

## Rules that do not move

- Every view is a projection of the append-only event log. Adapters never write events.
- The board rejects a review from the author's model family, and any merge without green CI plus owner approval.
- The software factory is a Python sidecar. Tickets are written only through `apps.roadmap_update` with the version token.
- Rust only where a benchmark in this repo proves the gain, with byte-identical replay.
- Voice targets gpt-realtime-2, Gemini 3.8 Live, and ElevenLabs ElevenAgents.

## Not in this repository

No secrets. No vendored copy of the private software factory. No code copied from Macro, Kandev, claude-squad, ComfyUI, Dify, or jarvis2.0.
