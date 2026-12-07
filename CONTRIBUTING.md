# Contributing to IDE Jarvis (Stage 2)

This guide is for people adding Stage 2 factory-canvas work. It records the rules already in `AGENTS.md`, `seed/JARVIS_CURSOR_LOOP.md`, and `docs/pack/`. It does not mark a story passed, and it does not approve a Stage 2 story list.

Canonical branch: `main`. Short-lived story branches land into `main` via pull request once CI is green, and are deleted after merge. Historical pre-consolidation state is tagged `archive/pre-consolidation`.

## Read before writing code

1. `seed/JARVIS_CURSOR_LOOP.md` — the build loop.
2. `AGENTS.md` and `docs/pack/MASTER_BUILD_PROMPT.md`.
3. `docs/pack/PRD.md` (section 13 stage table, module M5, section 15 epic E2), `ARCHITECTURE_DECISIONS.md` (ADR-003 and ADR-006), `EVENT_CONTRACT.md`, `DESIGN_SYSTEM.md`, `RUST_AND_SPEED.md`, `FACTORY_INTEGRATION.md`, and `research/LICENSE_AUDIT.md`.
4. `docs/pack/prd.json` — the Stage 1 task list. `passes: true` appears only after a cross-family verifier.
5. `KNOWN_ISSUES.md`, `docs/evidence/stage-1/README.md`, and `docs/evidence/prod/STAGE1_GATE_STATUS.md`.

## Stage 1 status you must keep

`docs/pack/prd.json` has 25 Stage 1 stories. Twenty-two are already recorded as `passes: true`, each with a Composer note. This guide does not re-verify those notes and does not add a pass.

Three stories stay `passes: false`. Skip them. Leave their `passes` field false. Leave their notes as the recorded blocker. Do not open a repair branch that claims they passed.

| Story | Why it stays open |
|---|---|
| US-011 Start Claude Code on a card | A real Claude Code session has not edited a file in the worktree. Composer recorded `VERDICT: FAIL` at `7d4f28473af3d65f795bd6f852247a264a5810c1`. |
| US-014 Answer a Needs-you card from the board | A real Claude Code permission prompt has not been approved from the board. Composer recorded `VERDICT: FAIL` at `8ea67c313a76808ad043994d47dbb636688ef7e7`. |
| US-023 Stage 1 gate run | The screen recording and slice event log are absent. Composer recorded `VERDICT: FAIL` at `cc33b39a28e45666a85061e64d875f4b6a38d1dc`. |

On 2026-12-06 the gate machine had no `claude` binary and no `codex` binary. `docs/evidence/stage-1/start-probe.txt` records `POST /v1/cards/{id}/start` returning 424. Pull request 30 (https://github.com/mysticalsin/ide-jarvis/pull/30) is closed, unmerged, and is a FAIL record that used stand-ins. It is not a pass.

US-012 is already `passes: true` in `prd.json`. That flag is the recorded verifier result. A live Codex session was not started on the 2026-12-06 gate machine. Do not file a second pass for it.

The Stage 1 gate in `AGENTS.md` is not passed. Stage 2 story implementation waits until Claude Code and Codex are installed and logged in, US-011, US-014, and US-023 have been rerun, a factory checkout is available for live ticket sync, and Tony has approved the Stage 2 story list.

## What Stage 2 is

PRD section 13 names Stage 2 "Factory": a canvas with live state, the 12-stage template, the `gates.json` runner, two-family review, merge approval, and Needs-you actions.

The stage acceptance gate, once Tony says to run it, is: one ticket runs the full template end to end, and a QA failure returns work to build. Evidence goes in `docs/evidence/stage-2/` (event log plus a short screen recording or test output). A projection test is not that gate.

Epic E2 in PRD section 15 is the factory canvas: a React Flow canvas, the node types in FR-5.1, workflow JSON storage, templates, live node state from events, and rerun from a node. Stories for E2 are written one per session, in dependency order, as Given/When/Then, and they are built only after Tony approves the list. Until that approval, do not append US-026 or later to `prd.json`.

FR-5.1 node types, when those stories exist: Agent, Script, Gate, Human approval, Review (other family), QA, Merge, Condition, Loop, Parallel, Join, Subflow, Memory read, Memory write, Lesson capture.

## What is already on `jarvis/stage-1`

The factory page is a projection of the board, which is a projection of the event log. Extend this path. Do not add a second store for canvas state.

| Path | Role |
|---|---|
| `crates/jarvis-board/src/canvas.rs` | Template `Software factory 12-stage`, source `event_log`. Stages are board lanes. The module does not write events. Token counts and cost are omitted because the event contract does not carry them. |
| `GET /v1/projects/{id}/factory` | Daemon route in `crates/jarvisd/src/board_route.rs`. |
| `apps/web/src/factory/FactoryPage.tsx` | Route `/factory`. The canvas follows the event stream. With a `card` query, the workflow strip projects node state and labels tokens and cost `MOCK`. |
| `apps/web/scripts/check-factory-canvas.mjs` | Checks the projection: twelve stages, card lane, live state, Needs-you on the human gate, QA failure back on the builder stage, elapsed time visible, no invented token or cost figures. |

`@xyflow/react` is not a dependency yet. `.jarvis/workflows/*.json` is not in the tree. Editable nodes, drag-from-registry, workflow save and load, the other FR-5.5 templates, cycle and failure-edge checks, retry and rerun, and the node library are the E2 work still to be written as stories. ADR-006 names `@xyflow/react` (MIT) as the canvas library when that work starts. Check its version and license on the day you add it, and pin it.

Do not invent token or cost numbers. When the event contract grows a measured field, project that field. Until then the canvas shows elapsed time only, and the workflow strip labels tokens and cost `MOCK`.

## Story loop (after the list is approved)

1. Branch `jarvis/US-0NN-slug` from `jarvis/stage-1`. One story on that branch.
2. Tests name each acceptance criterion in the test name or a comment the test file quotes.
3. Run the gates below. On failure, fix and rerun, up to three repair rounds. Still failing: set the story note to `BLOCKED: <reason>`, append the failure to `KNOWN_ISSUES.md`, commit, and push the branch.
4. A verifier from a different model family than the builder reads that head commit, checks every criterion against code and test output, reruns the gates, looks for fake tests, mocks presented as real, secrets, and out-of-scope files, edits nothing, and ends with `VERDICT: PASS` or `VERDICT: FAIL <reason>`.
5. You do not write `VERDICT: PASS` yourself, and you do not set `passes: true` in the same change as the implementation. `passes: true` and `notes: "verified by <model>"` land only after that verifier's PASS, on `jarvis/stage-1`, with the evidence commit.
6. Open the pull request into `jarvis/stage-1`. The board rejects a review from the author's model family, and it rejects a merge without green CI plus owner approval.

A missing verifier, a self-written verdict, or a green unit test is not a pass.

## Gates

Run these on every story branch. A gate counts only with exit code 0 and stored output. An agent's "done" moves nothing.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

In `apps/web`:

```sh
pnpm typecheck
pnpm test
```

Branding:

```sh
bash scripts/check-no-t3-branding.sh
```

UI stories also need a browser check of the criterion: exercise the flow, not a single screenshot. Performance figures in the PRD are targets until a benchmark in this repo measures them. State only numbers you measured, and point at the evidence file.

## Architecture that does not move

- Every view is a projection of the append-only event log. Adapters never write events. `jarvisd` maps adapter output to events.
- The board rejects a review from the author's model family, and any merge without green CI plus owner approval.
- The software factory stays a Python sidecar. Call its functions, import its exports, and write tickets only through `apps.roadmap_update` with the version token. Do not rewrite its rules. Do not vendor `mysticalsin/software-factory`. `factory/machines.json` holds state names only. A missing checkout shows `factory not connected` and leaves Jarvis-native cards working. Live `RM-*` sync needs `JARVIS_FACTORY_ROOT` set to the user's own checkout.
- Rust only where a benchmark in this repo proves the gain, with byte-identical replay. The UI stays TypeScript.
- Voice targets `gpt-realtime-2`, Gemini 3.8 Live, and ElevenLabs ElevenAgents. The retired model `gemini-live-2.5-flash-native-audio` stays out of config and code.

## Licenses

Read `docs/pack/research/LICENSE_AUDIT.md` before adding a dependency or a port.

Do not copy code from Macro, Kandev, claude-squad, ComfyUI, Dify, or jarvis2.0. Their docs are for design ideas only. ComfyUI's interaction model is the reference in ADR-006; its executor and its sources stay out of this repo. Dify's canvas is a reference for node semantics; its UI stays out. The Firecracker host agent, when that stage starts, is written from FR-7 and ADR-005 by someone who has not read Macro's source.

No secrets, API keys, tokens, `.env` files, or customer data. The historical license notes that name the upstream editor live only under `docs/pack/`.

## Upstream editor name

Distributed surfaces carry neither that editor's name nor its logo. That includes `README.md`, `AGENTS.md`, `CONTRIBUTING.md`, `crates/`, `apps/`, `examples/`, `factory/`, `scripts/`, `seed/`, and `.github/`. `scripts/check-no-t3-branding.sh` fails the branch when those strings appear outside `docs/pack/`.

## MOCK labels

A UI fixture says `MOCK` on screen. The Universe prep view does this (`MOCK fixture · STUB layout worker · Stage 2 prep`). The factory workflow strip (`/factory` with a `card` query) projects node state from the event log and labels tokens and cost `MOCK`. `apps/web/scripts/check-workflow.mjs` requires those labels. The factory canvas shows elapsed time and fails `apps/web/scripts/check-factory-canvas.mjs` if a token or cost figure appears. The Control Room terminal wall is a live session projection; labelling that wall `MOCK` fails `apps/web/scripts/check-control-room.mjs`.

Do not present a fake terminal, a stand-in agent, an invented event, or a simulated test result as a working agent. A stand-in used in an automated test is named as a stand-in in the test output and is not the manual check a story asks for.

## Pull requests

- Branch from `jarvis/stage-1`. Push the branch to origin. Do not push `main`.
- The pull request target is `jarvis/stage-1`.
- Describe the story id, the criteria the tests name, and the gate output you stored. Link the evidence file.
- Say what you did not check. For Stage 2 that includes US-011, US-014, and US-023 until those blockers clear, and any FR-5 clause the story does not cover.
- The owner approves the merge. Same-family review does not.
