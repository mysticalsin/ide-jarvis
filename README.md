# IDE Jarvis

Jarvis is an agentic IDE: a Rust daemon (`jarvisd`) and a React / Tauri client. One person runs a fleet of coding agents through a 12-lane board, a factory canvas, a terminal Control Room, a workspace per card, merge intelligence, a QA factory, memory, a harness studio, Universe and Brain views, and voice.

Built from the 2026-12-06 pack for Tony. The claims in that pack rest on repositories read that day, real user comments, and code that runs.

## Start here

1. `docs/pack/PRD.md` opens with the four decisions only Tony can make (license, frontend, how much Rust, first users).
2. `docs/pack/MASTER_BUILD_PROMPT.md` is the swarm prompt. `AGENTS.md` and `.cursor/rules/jarvis-loop.mdc` carry the build loop.
3. This repository root is the Cargo workspace: the event contract, the board, and the factory lane mapping. `cargo test` runs the scaffold tests. Notes are in `docs/pack/SCAFFOLD.md`.

## Pack

| Path | What it is |
|---|---|
| docs/pack/PRD.md | Product requirements: 20 modules in EARS form, NFRs, metrics, 7-stage roadmap, 25 build-ready Stage 1 stories |
| docs/pack/prd.json | The same 25 stories for an agent loop (`passes` flags) |
| docs/pack/MASTER_BUILD_PROMPT.md | Swarm prompt merging the Factory OS prompt, the earlier Jarvis prompt, and the audit findings |
| docs/pack/ARCHITECTURE_DECISIONS.md | ADR-001 to ADR-011, each with alternatives and what would reverse it |
| docs/pack/EVENT_CONTRACT.md | The event schema every subsystem speaks |
| docs/pack/FACTORY_INTEGRATION.md | Factory read module by module: health check, and how each part plugs into Jarvis |
| docs/pack/DESIGN_SYSTEM.md | Tokens, motion, identity, the orb, and the Universe and Brain views |
| docs/pack/RUST_AND_SPEED.md | What goes in Rust, what stays, and the multiplier stack behind the speed goal |
| docs/pack/SCAFFOLD.md | How to run `jarvis-events`, `jarvis-board`, and `jarvisctl` |
| docs/pack/research/ | Repository audit, license audit, board landscape, pain points, capability matrix |

## What the scaffold enforces

- Every view is a projection of the append-only event log.
- The board rejects a review from the author's model family, and any merge without green CI plus Tony's approval.
- Real agents on a card are name, avatar, and model family from the log. A placeholder face says MOCK.
- Names and logos of the upstream editor are stripped. `scripts/check_branding.py` fails CI if they return.

## Not verified

- Performance numbers in the PRD are targets, not measurements.
- Star counts and issue counts were not available when the pack was written.
- Pain-point shares come from one source (Hacker News).
