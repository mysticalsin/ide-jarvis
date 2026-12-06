# IDE Jarvis: PRD pack

Built 2026-12-06 for Tony. Everything here rests on repositories cloned and read on that date, real user comments, and code that runs.

## Start here

1. **PRD.md** opens with the four decisions only you can make (license, frontend, how much Rust, first users). Answer those first.
2. **MASTER_BUILD_PROMPT.md** is the prompt for an Opus session and its agent swarm. It points at every other file.
3. The Cargo workspace at the repository root is the first real code: the event contract, the board and the factory lane mapping, 11 tests (`cargo test`). Notes are in `SCAFFOLD.md`.

## Contents

| File | What it is |
|---|---|
| PRD.md | Product requirements: 20 modules in EARS form, NFRs, metrics, 7-stage roadmap, 25 build-ready Stage 1 stories |
| prd.json | The same 25 stories for an agent loop (`passes` flags) |
| MASTER_BUILD_PROMPT.md | Swarm prompt merging your Factory OS prompt, the earlier Jarvis prompt and the audit findings |
| ARCHITECTURE_DECISIONS.md | ADR-001 to ADR-011, each with alternatives and what would reverse it |
| EVENT_CONTRACT.md | The event schema every subsystem speaks |
| FACTORY_INTEGRATION.md | Your factory read module by module: health check, and how each part plugs into Jarvis |
| DESIGN_SYSTEM.md | Tokens, motion, the orb, and the AstroCortex-style Universe and Brain views |
| RUST_AND_SPEED.md | What goes in Rust, what stays, and the multiplier stack behind the speed goal |
| SCAFFOLD.md | How to run the Rust workspace at the repository root: `jarvis-events`, `jarvis-board`, `jarvisctl`, sample log |
| research/REPOSITORY_AUDIT.md | 38 repos: commit, license, stack, what it really is, verdict |
| research/REPOSITORY_LOCK.json | Exact commits for every audited repo |
| research/LICENSE_AUDIT.md | What can be reused, what can only be studied, and why |
| research/BOARD_LANDSCAPE.md | Existing agent boards compared, and the Jarvis Board lane rules |
| research/PAIN_POINTS.md | 1,089 HN comments ranked with the replica-entrepreneur skill, with verbatim linked quotes |
| research/CAPABILITY_MATRIX.md | Feature by tool, and where Jarvis is new |
| research/raw/ | The data behind PAIN_POINTS.md |

## Findings that changed the plan

- **Vibe Kanban is sunsetting.** Orca (MIT) and Orchestrator.inc (Apache-2.0) are the boards to borrow from. Your factory has the rules and a Swarm overview page, but no lane board you can act from.
- **OpenBot uses containers, not VMs** (Docker, optional gVisor). The real Firecracker microVM layer is in **Macro**, which is **AGPL**.
- **jarvis2.0 is licensed non-commercial** (Ethan Rogers). Rebuild the orb look clean-room or buy a license.
- **ComfyUI is GPL-3** and **Dify forbids multi-tenant use**. The factory canvas is built on React Flow with ComfyUI's interaction patterns.
- **The upstream editor is TypeScript and Electron.** Jarvis keeps its UX and provider layer and puts a Rust daemon underneath (ADR-001, ADR-002).
- **Gemini 2.5 Flash native audio retires 2026-12-13.** Voice targets gpt-realtime-2, Gemini 3.8 Live and ElevenAgents.
- Your forks of hindsight, codegraph, rust-anything and fast-anything are behind upstream.
- **Your factory is healthy but has two loose ends:** 2,060 of 2,065 tests pass (4 failures are this Linux sandbox), the architecture map has drifted from the code, and `docs/lessons.json` holds 0 lessons.
- **The factory already declares 14 state machines and already does harness evolution correctly** (`evolve.py`). Jarvis imports and calls them instead of rebuilding them.

## Not verified

- MXterm: no repository was given, so it is a UX reference only.
- Star counts and issue counts: the GitHub API was unreachable from the build environment.
- Pain-point shares come from one source (Hacker News) and are biased by the search queries.
- Every performance number in the PRD is a target, not a measurement.
- Model weight licenses for Kokoro, WhisperKit models and GLiNER.
