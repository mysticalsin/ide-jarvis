# IDE Jarvis

IDE Jarvis is an agentic IDE: a Rust daemon (`jarvisd`) and a React client, where one person runs a fleet of coding agents through a 12-lane board, a factory canvas, a terminal Control Room, a workspace per card, merge intelligence, a QA factory, memory, a harness studio, Universe and Brain views, and voice.

Slug when published: `ide-jarvis`.

## Start here

1. `docs/pack/PRD.md` is the product requirements.
2. `docs/pack/MASTER_BUILD_PROMPT.md` and `AGENTS.md` are the build loop.
3. The Rust workspace at the repo root is the Stage 1 scaffold: event contract, board rules, and factory lane mapping. `cargo test` runs 11 tests and must stay green.
4. [docs/ops/HOW_TO_RUN.md](docs/ops/HOW_TO_RUN.md) is the runbook: install Rust and Node, `cargo build -p jarvisd`, start the daemon on `127.0.0.1:7341`, start `apps/web`, `GET /v1/health`, and open the board. `scripts/smoke-prod.sh` runs that path and exits non-zero if a step fails. A sample log is [docs/evidence/prod/smoke-prod.txt](docs/evidence/prod/smoke-prod.txt).

## Layout

| Path | What it is |
|---|---|
| `crates/` | `jarvis-events`, `jarvis-board`, `jarvisctl` |
| `factory/machines.json` | Factory state names only. The factory sidecar clones the private factory at runtime. |
| `examples/events.jsonl` | Sample event log |
| `docs/pack/` | PRD, ADRs, event contract, design system, research |
| `docs/pack/prd.json` | 25 Stage 1 stories. `passes: true` only after a cross-family verify |

## Build

```sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

Integration branch: `jarvis/stage-1`. Story branches: `jarvis/US-0NN-slug`. `main` is protected; story work does not land there.

## Rules that do not move

- Every view is a projection of the append-only event log. Adapters never write events.
- The board rejects a review from the author's model family, and any merge without green CI plus owner approval.
- The software factory is a Python sidecar. Tickets are written only through `apps.roadmap_update` with the version token.
- Rust only where a benchmark in this repo proves the gain, with byte-identical replay.
- Voice targets gpt-realtime-2, Gemini 3.8 Live, and ElevenLabs ElevenAgents.

## Not in this repository

No secrets. No vendored copy of the private software factory. No code copied from Macro, Kandev, claude-squad, ComfyUI, Dify, or jarvis2.0.
