# How to run IDE Jarvis

Operator steps for this tree. This file does not mark a story passed. US-011, US-014, and US-023 stay open.

## What you need

- Rust `1.100.1` with rustfmt and clippy, from `rust-toolchain.toml`.
- Node and pnpm `10.33.4`, from `apps/web/package.json`.
- `python3` on `PATH`. The daemon starts the provider sidecar at `sidecars/t4/server` (shebang `python3`). The factory sidecar is `sidecars/factory/server`.
- Optional: `claude` and `codex` on `PATH`, each able to run `auth status` with exit 0. `JARVIS_CLAUDE_BIN` and `JARVIS_CODEX_BIN` point at those binaries when they are not on `PATH`.
- Optional: `JARVIS_FACTORY_ROOT` set to your own software-factory checkout. This repo does not vendor that checkout.

## Start the daemon

From the repo root:

```sh
cargo run -p jarvisd -- --data-dir .jarvis-data
```

`jarvisd` binds `127.0.0.1:7341`. `--port` and `--port=<n>` choose another port. `--data-dir` is the event log directory. Omit it and the process uses a temp directory named `jarvisd-<pid>`. The log file is `events.sqlite` in that directory. `.jarvis-data/` is gitignored.

Health:

```sh
curl -sS http://127.0.0.1:7341/v1/health
```

A live daemon returns `{"status":"ok","version":"<crate version>"}`. The version field is the `jarvisd` crate version (`0.1.0` in the workspace `Cargo.toml` until that version changes).

If the port is already taken, the process exits 2 and prints `port <port> in use`.

`JARVIS_T4_COMMAND` overrides the provider sidecar command. Tests use it to point at a stand-in. Leave it unset for the sidecar in this repo.

## Start the web client

In a second terminal, from the repo root:

```sh
pnpm --dir apps/web install
pnpm --dir apps/web dev
```

The client listens on `127.0.0.1:4173` and proxies `/v1` (including the event WebSocket) to `http://127.0.0.1:7341`. When the daemon is on another port, set `JARVIS_API` before `pnpm dev`:

```sh
JARVIS_API=http://127.0.0.1:7350 pnpm --dir apps/web dev
```

Open `http://127.0.0.1:4173/`. The start screen probes `GET /v1/health`. It shows `Daemon ok` and the version when that probe returns `status: ok`. It shows `daemon not reachable` when the probe fails. That line is the probe. It is not a stored status.

The desktop shell can set `window.__JARVIS_DAEMON__`, and a `daemon` query parameter does the same. Either one sends `/v1` requests straight to that origin instead of through the dev proxy.

## Replay a board without an agent

```sh
cargo run -p jarvisctl -- board examples/events.jsonl
```

`--json` prints the same projection. `--now <ms>` fixes the clock used for time-in-lane.

To load that file into a running daemon, the project id in the file is `jarvis`:

```sh
curl -sS -X POST --data-binary @examples/events.jsonl \
  http://127.0.0.1:7341/v1/projects/jarvis/import
```

Then open `http://127.0.0.1:4173/board?project=jarvis`.

`examples/events.jsonl` is a sample log for replay. It is not a live agent session.

## Surfaces

| Address | What you get |
|---|---|
| `http://127.0.0.1:4173/` | Start screen. Live health probe and the commands above. |
| `/board?project=jarvis` | Board projection of the event log for that project. |
| `/factory?project=jarvis` | Factory stage projection of the same log. |
| `/registry` | Marketplace catalog and the runtime registry. |
| `/control-room` | Terminals the daemon owns. An empty list means none are open. |
| `/codemirror` and `/monaco` | Editor benchmark. The file is generated in the browser. It is not a repository. |
| `/universe?universe=1` | MOCK fixture for Universe and Brain. Off unless the address has `universe=1` or `VITE_JARVIS_UNIVERSE=1`. The page says MOCK. |

## Desktop shell

Dev mode loads `http://127.0.0.1:4173` (`apps/desktop/src-tauri/tauri.conf.json`). Start the web client first, then:

```sh
cargo run -p jarvis-desktop
```

The shell calls `GET /v1/health`. If that is already ok, it attaches. If not, it starts `jarvisd`. `JARVISD_BIN` selects the daemon binary. `JARVIS_PORT` selects the port (default 7341). `bundle.active` is false, so this command does not produce an installer. A Linux host needs the Tauri webview libraries. This file does not record a cold-start time.

## Agents

`POST /v1/cards/{id}/start` starts `claude-code` or `codex` on a card that is in Ready. The body names `agent_id`, `project_id`, `org_id`, `repo_id`, `repo_path`, `slug`, and `base_commit`.

The daemon runs `<bin> auth status` before it creates a worktree. A missing binary returns 424 with `claude code not available: not installed` or `codex not available: not installed`, and the card stays Ready. A failed auth status returns 424 with `not logged in`, or with the program's stderr when that text is present. A card that is not in Ready returns 409 with the lane.

US-011, US-014, and US-023 stay open. A stand-in binary is not those stories. Do not treat a 424 as a passed gate.

## Factory tickets

`JARVIS_FACTORY_ROOT` is your checkout. The sidecar imports `apps.roadmap_items` and writes only through `apps.roadmap_update`. When the checkout is missing, the board shows `factory not connected` and Jarvis-native cards keep working.

`JARVIS_FACTORY` is the checkout used to find the review prompt. Unset, a review request reports that the prompt was not found.

## Gates

From the repo root:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
pnpm --dir apps/web typecheck
pnpm --dir apps/web test
bash scripts/check-no-t3-branding.sh
```

A gate counts only when the command exits 0. This file does not record one.

## Rules that stay in force

- Do not push this work to `main`. The integration branch is `jarvis/stage-1`.
- No secrets, tokens, or `.env` files.
- Do not copy code from Macro, Kandev, claude-squad, ComfyUI, Dify, or jarvis2.0.
- Do not vendor `mysticalsin/software-factory`.
- A fixture that is not live data says MOCK on screen.
