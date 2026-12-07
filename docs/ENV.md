# Environment variables

Read from the code on `main`. A name not listed here is not read by `jarvisd`, the desktop shell, or the web client.

`GET /v1/health` does not read any of these. `jarvisd` starts with an empty environment. Health returning `"status":"ok"` does not mean an agent, a factory checkout, or a GitHub token is configured.

Nothing in this file sets `passes` in `docs/pack/prd.json`. US-011, US-014, and US-023 stay blocked. The Stage 1 gate is not passed.

## Required for a feature, optional for boot

| Variable | When it is required | When it is unset |
|---|---|---|
| `JARVIS_ORG_TOKENS` | `POST /v1/events` and mobile pairing. Comma-separated `token=org_id` pairs. The token is `Authorization: Bearer`. | The map is empty. Event posts return 401 `unauthorized`. Health, the board projection, and card start do not read it. |
| `JARVIS_FACTORY_ROOT` | Live `RM-*` ticket sync. Path to a checkout of `mysticalsin/software-factory` that contains `apps.py` (`code/apps.py` or at the checkout root). The sidecar imports `apps.roadmap_items` and writes only through `apps.roadmap_update`. | The factory sidecar replies `factory not connected`. The board shows that label. No ticket list is invented. |
| `JARVIS_FACTORY` | Cross-family review. Path to the same checkout; the prompt file is `agents/factory-task-reviewer.md`. This is not `JARVIS_FACTORY_ROOT`. | `POST /v1/cards/{id}/review` fails with `factory review prompt not found`. |
| `JARVIS_GITHUB_TOKEN` | Recording a GitHub merge from the board. Sent only as `Authorization`. | The merge route returns an error that the token is not set. No merge is recorded. |
| `claude` on `PATH`, or `JARVIS_CLAUDE_BIN` | Starting a Claude Code card. The file must exist and `auth status` must exit 0. | `POST /v1/cards/{id}/start` returns 424 `claude code not available: not installed` or `not logged in`. The card stays in Ready. This is the US-011 and US-014 blocker. A stand-in binary in a test is not a Claude Code session. |
| `codex` on `PATH`, or `JARVIS_CODEX_BIN` | Starting a Codex card. Same `auth status` check. | 424 `codex not available: …`. This is part of the US-023 blocker. |

On 2026-12-06 the gate machine had `claude` and `codex` off `PATH`, and `JARVIS_FACTORY` and `JARVIS_FACTORY_ROOT` unset. That is still the recorded blocker. This document does not claim those tools were installed later.

## Optional overrides

| Variable | Default | What it changes |
|---|---|---|
| `JARVIS_DATA_DIR` | A directory named `jarvisd-<pid>` under the temp dir | Unified data directory (`events.sqlite`, enterprise migration, `memory.sqlite`, and PTY scrollback) when `--data-dir` is not passed on the command line. |
| `--data-dir` | Falls back to `JARVIS_DATA_DIR`, then a temp-dir default | Command-line flag overriding `JARVIS_DATA_DIR` for all `jarvisd` state (both `/v1/events` and board projections share the same store and live in-memory projection). |
| `JARVIS_PORT` | `7341` | Port the desktop shell passes when it starts `jarvisd`. The `jarvisd` binary does not read this variable; it uses `--port` or 7341. |
| `JARVIS_AGENTS` | `claude-code,codex` | Comma-separated ids the daemon will start. Unknown ids are ignored. |
| `JARVIS_T4_COMMAND` | `sidecars/t4/server` next to the crate, path fixed at compile time | Program and arguments of the provider sidecar. Tests point this at a fake provider. Unset, the daemon runs the Python sidecar in this repo. That process answers `session.start` and `session.answer`. It is not Claude Code or Codex. |
| `JARVIS_FACTORY_PYTHON` | `python3` | Interpreter for `sidecars/factory/server`. |
| `JARVIS_GITHUB_API` | `https://api.github.com` | GitHub API origin for the merge route. |
| `JARVIS_ENTERPRISE_RBAC` | off | The only on value is `1`. Otherwise the release is the single org `local` and role checks are not applied. |
| `JARVISD_BIN` | A `jarvisd` next to the desktop executable, else `jarvisd` on `PATH` | Binary the desktop shell starts. |
| `JARVIS_DESKTOP_MEASURE` | unset | `1` makes the desktop shell exit after the first page load and print `interactive_ms`. It is a measurement hook. |
| `JARVIS_API` | `http://127.0.0.1:7341` | Vite dev-server and preview proxy target for `/v1`. It is not baked into `vite build`. |
| `VITE_JARVIS_UNIVERSE` | unset | Build-time flag. `1`, or the query `?universe=1`, turns on the Universe and Brain prep screen. |

`scripts/package-release.sh` writes `run-jarvisd.sh`, which sets `JARVIS_DATA_DIR` and passes the same path as `--data-dir`, and sets `JARVIS_T4_COMMAND` to the copied sidecar. Because `jarvisd` falls back to `JARVIS_DATA_DIR` when `--data-dir` is omitted, both `POST /v1/events` and the live board projection share the same SQLite store and in-memory board state.

`JARVIS_FACTORY` and the factory sidecar path have no relocate switch. `sidecars/factory/server` is the compile-time crate path. Copying `dist/release/<version>/` off the checkout does not move it.

## MOCK and stubs

These are labeled or they refuse. They are not turned on by a missing variable pretending to be the real service.

- **Universe and Brain screen.** Off unless `VITE_JARVIS_UNIVERSE=1` at build time or the page is opened with `?universe=1`. When on, the screen is a fixture. It shows `MOCK` and says there are no live agents and no memory service. `scripts/package-release.sh` unsets `VITE_JARVIS_UNIVERSE` so a shell export does not bake that screen in.
- **Apple Virtualization provider.** This build does not link Virtualization.framework. The framework backend refuses every call. The MOCK backend records a guest directory and labels it `MOCK`. It does not start a Linux VM. The readiness figure in that code is a target, not a measurement.
- **Container provider.** `ContainerProvider::mock` records supervisor state labeled `MOCK` and does not start `docker` or `runsc`. The Docker engine builds a plan and does not execute it. Card workspaces started by `jarvisd` use the git worktree provider, not this container engine.
- **Memory file.** `memory.sqlite` under the board data directory is a local SQLite store (`StubStore`). Recall is token overlap, not an embedding service. The Universe and Brain screen does not read it.
- **Mobile approvals.** `POST` of a mobile approval returns 501 with `"status":"stub"` and does not append an event. Pairing tokens are real rows in `mobile.sqlite`. Voice is not part of that route.
- **Voice crate.** No environment variable, no socket, and no credential. Settings name `gpt-realtime-2`, `gemini-3.8-live`, or ElevenAgents. `gemini-live-2.5-flash-native-audio` is rejected. Naming a model here does not open a session.

## Dev and test only

Not read by a packaged `jarvisd`:

| Variable | Used by |
|---|---|
| `JARVIS_WRITE_SCHEMA` | `cargo test -p jarvis-events` regenerates `schema/events.schema.json` when set to `1`. |
| `JARVIS_WRITE_REPLAY` | Codegraph tests rewrite a replay fixture when set to `1`. |
| `JARVIS_STORE_CHILD`, `JARVIS_STORE_DB`, `JARVIS_STORE_READY` | Append-only store test subprocess. |
| `JARVIS_PTY_MARKER` | PTY session test. |
| `JARVIS_REVIEW_LOG` | Review test double, not the daemon. |
| `US024_SMOKE`, `US024_LINES`, `US024_KEYS` | Editor benchmark script. `US024_SMOKE=1` writes under `/tmp` and does not touch `docs/evidence`. |
