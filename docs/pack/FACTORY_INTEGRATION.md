# Software factory inside Jarvis

Read from `mysticalsin/software-factory` at commit `1eb2060` (2026-12-01): 1,042 files, 44 modules in `code/`, 68 in `code/harness/`, 56 skills, 4 approved laws, 14 declared state machines.

## Health check (run 2026-12-06 on Linux)

| Check | Result |
|---|---|
| `python3 -m unittest discover -s tests` | 2,065 tests, 2,060 pass |
| 3 errors in `test_pilot_sandbox` | Need macOS `/usr/bin/sandbox-exec`. Environment, not a bug. Rerun on your Mac |
| 1 error in `test_sp_time_boundary` | `hypothesis` not installed here. Environment |
| 1 failure in `test_arch_map` | **Real.** `docs/architecture/architecture.json` and `index.html` drifted from the code. Fix: `python3 -I scripts/arch_map.py`, commit |
| `docs/lessons.json` | **0 lessons committed.** The lessons engine is built and tested, but the register in the repo is empty. Check whether live lessons sit in your state dir and should be committed |

## The principle

The factory is the brain; Jarvis is the body and the cockpit. Your README already says the cockpit is T3 Code and Inflight is a section of it. Jarvis is that cockpit grown up: same T3 lineage, plus a board, a canvas, a Rust runtime and voice. **No factory rule is rewritten in Jarvis.** Jarvis either calls the factory's code or imports what the factory exports.

Three integration modes:

- **Call:** Jarvis runs the factory's own CLI or Python function in a sidecar and reads its JSON output.
- **Import:** the factory exports a definition (state machines, gates, lanes, laws), and Jarvis loads it at build time with a test that fails on drift.
- **Port:** a measured hot path moves to Rust with fast-anything (already vendored in `tools/fast-anything`), proven on recorded calls.

## Component map

| Factory component | What it does (from its docstring) | Jarvis module | Mode |
|---|---|---|---|
| `code/machines.py` + `code/harness/machines.py` | 14 state machines with every transition, guard, effect and source line | M3 Board | **Import.** Exported to `scaffold/factory/machines.json`; `jarvis-board::factory::lane_for` places all 43 card states; test fails on any new unplaced state (built, passing) |
| `code/harness/statemachine.py` | `allowed`, `check`, `exits`, `validate`, `mermaid` | M3, M5 | Import semantics; the canvas draws machines with the same rules |
| `code/chief.py` | Lane (auto, packet, tony), priority score, colour (green one-key, yellow judgment, red blocked) | M3 card colour and lane routing | **Call** `lane()`, `queue()`, `colour()`; config from `chief.json` |
| `code/flow.py` | Lead time, stalls, stale reviews, `do_first` (up to 3 actions for Tony, by wait) | M3 "Do first" strip above the board | **Call** |
| `code/apps.py` | Roadmap tickets as `RM-*.md` files with frontmatter and log, compare-and-set writes | M2/M3 ticket source | **Call** `roadmap_items`, `roadmap_update`. A file watcher turns new log lines into events. Jarvis never edits ticket files directly |
| `code/pilot.py` + `pilot_*` | Autopilot ticket machine (20 states), ports for phases, verify, approval, sandbox, red-green | M4 runtime, M17 autopilot | **Call** in Stage 2; the Rust runtime implements the `Ports` contract later |
| `code/autopilot*.py` | Nightly run of N ready tickets in worktrees with cost caps | M17 | Call; Jarvis schedules and shows it live on the board |
| `code/process.py` | Phases, model tiers, `POLICY` (Claude, OpenAI, Gemini, local) | M13 gateway | **Import** `POLICY` and `ROLE_TIER` into the router config |
| `code/decide.py` | Typed decisions: LLM writes, typed decision decides, code acts | ADR-010 adapter mapping | Same pattern in Rust: adapters cannot emit verdict events |
| `code/laws.py` + `laws/*.py` + `laws/ledger.json` | 4 approved laws with SHA-pinned sentences, mutants that must be caught | M3, M8 | Laws stay Python and run as gates. The board mirrors the two lane laws (two families, Vera plus Tony before merge) |
| `code/ledger.py` | Two-family findings ledger, dispute resolution, one queue for Tony | M8 review panel | Call; UI shows only real disputes |
| `code/bets.py` | Riskiest-assumption experiments with frozen test cards | M3 Specced lane | Call; a "Bet" badge on spec cards |
| `code/civ*.py` | Codebase intelligence per task, risk class R0 to R3, approval bound to a revision | M8 conflict prediction, M10 | Call `civ_map` and `civ_risk`; risk shows on cards |
| `code/graph.py` | Lineage: change → ticket, decision, review, evidence | M16 linked workspace | Call; becomes the backlinks panel |
| `code/context.py` + `relay_hook.py` | Context profiles (40/80), compaction checkpoints, relay baton so another AI continues | M4 runtime | Call; "baton" visible on the card when an agent hands off |
| `code/observatory.py` | Local AI usage scan | M13 cost view | Call |
| `code/voice.py` | Messages to Tony: short, act-first | M14 voice | **Import** the rules into Jarvis's spoken summaries |
| `code/harness/gates.py`, `extragates.py`, `linechecks.py`, `gates.json` | One gate run, every failure with its fix | M9 QA factory | **Call** first (US-018 reads `gates.json`); port `linechecks` to Rust when profiled |
| `code/harness/guard*.py`, `hooks/` | PreToolUse guard: config protection, write freeze, big-read router, reviewer read-only | M18 security | Call as the agent hook in every workspace |
| `code/harness/loop.py`, `stopgate.py`, `progress.py` | Bounded loop, stall detection, the Stop hook | M4 runtime | Call; LOOP_RUN states show as card badges |
| `code/harness/lessons.py`, `learn.py`, `harden.py` | Evidence-gated lessons, effect measurement, lesson to skill draft | M10 memory | Call; Hindsight stores memories, the factory's register stays the lesson authority (ADR-007) |
| `code/harness/evolve.py`, `evalset.py`, `evalrun.py` | Train and held-out split, K candidate edits, scored on held-out only, margin, no regression, proposal for Tony | M11 Harness Studio | **Call.** Studio is the UI for this. It already meets every safeguard in the Factory OS prompt |
| `code/harness/delegate.py` | Bulk reads to a cheap worker so files skip the expensive context | M4, M13 | Call; this is one of the cost multipliers in RUST_AND_SPEED.md |
| `code/harness/discover.py` | Find model CLIs on the machine, bind roles | M4 registry | Call on first run to prefill the agent registry |
| `code/harness/packet.py`, `runlog.py`, `criteria.py` | Review packet, hash-chained run log, AC-n test mapping | M9 evidence | Call; packet renders in the card inspector |
| `code/harness/surface.py` | Shared colours: pass, fail, wait, accent, light and dark | DESIGN_SYSTEM.md | **Import** the semantic status colours |
| `view/swarm.js`, `swarm-model.js` | Swarm page: In flight, Blocked, Waiting figures, stage strip, waiting-for-Tony oldest first, 7-day agent timeline, checker tallies | M3 board header and M15 | **Port to React.** The figures and stage strip go above the board lanes |
| `cockpit/` | Electron shell and Inflight fallback | Replaced by the Tauri app | Retire once Jarvis Stage 1 passes |
| `seven-agent-chain/` | Installable 7-role chain: researcher, spec-writer, story-writer, frontend-builder, backend-builder, test-verifier, validator | M5 canvas template | Template "Seven-agent chain" with one node per role |
| `skills/` (56) | 100x family, coordinator, sf, i-have-adhd, antialgorithm, engineering skills | M12 skills library | Import as the default skill pack |
| `evals/harness-plugin` | Eval cases for the harness skill | M11 frozen eval set | Import as the first frozen set |

## How the board reads the factory

```mermaid
flowchart LR
  RM[RM-*.md tickets in TOTO OS] -->|file watcher: new log line| EV[(Jarvis event log)]
  PIL[pilot / autopilot runs] -->|phase logged| EV
  G[gates.json run] -->|gate_result| EV
  L[ledger + Vera] -->|review_verdict| EV
  EV --> B[Board projection]
  MJ[factory/machines.json] -->|lane_for| B
  CH[chief.py colour + lane] --> B
  FL[flow.py do_first] --> B
  B -->|Approve / Reply / Pick| API[jarvisd]
  API -->|roadmap_update, sf approve, decision file| RM
```

Writes always go through the factory's own functions (`roadmap_update` with its version token, `sf approve`, decision files bound to a packet SHA), so an approval in Jarvis is the same approval the factory already trusts.

## Board projection bridge

`jarvis-board::bridge` reads a repo's `gates.json` in the factory's shape (`commands[]` and `builtin[]`; `fix`, `serial`, `policy` and the other keys stay the factory's). The board projection lists each id. A `gate_result` overlays that id with the recorded exit and evidence. An id with no `gate_result` stays `passed: null`. That is not a pass. Builtin gates are listed and are not run here; US-018 still runs only `commands[]`.

A factory ticket status is appended as `factory_observed` for machine `ROADMAP`. `lane_for` places the card on the board. The same event places any other card machine state. A state `lane_for` does not know is rejected and the card stays put. The placement does not set `ci_passed`, `merge_approved_by`, or a gate pass. `SHIP.merge` can sit in Ready to merge with CI still unknown, so Approve merge stays off.

## Stage 1 additions from this read

- US-002 gains a criterion: `jarvis-board::factory` places every ROADMAP, EXECUTION, AUTOPILOT, SHIP and PROPOSAL state (done).
- New story US-025: read `RM-*.md` tickets into events through the factory's `roadmap_items`, and write status through `roadmap_update`, never by editing files.
- US-018 is unchanged: it already reads `gates.json` in the factory's format and runs `commands[]`.
- The board projection now maps that file, plus `factory_observed` through `lane_for`, onto the card. Unrun gates stay not-run.

## Stage 2 M9 scaffold

`crates/jarvis-qa` plans `gates.json` and classifies adapter observations. It does not vendor `mysticalsin/software-factory` and it does not call `packet.py` or `criteria.py`. `jarvisd` maps the skeleton's signals onto `qa_started`, `qa_passed`, and `qa_return_to_build`. Detailed Stage-2 stories wait for the Stage 1 gate and the owner's story-list approval. See `docs/pack/stage-2-qa-factory.md`.
