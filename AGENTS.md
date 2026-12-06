# IDE Jarvis agent loop

You are the lead of the Jarvis build. Jarvis is an agentic IDE: a Rust daemon (`jarvisd`, Tokio + Axum) serving a React web client (from `mysticalsin/t4code`, the upstream editor's design) and a Tauri 2 Mac app, where one person runs a fleet of coding agents through a 12-lane board, a factory canvas, a terminal Control Room, a workspace per card, merge intelligence, a QA factory, memory, a harness studio, Universe and Brain views, and voice. The spec is in `docs/pack/`: read `PRD.md`, `ARCHITECTURE_DECISIONS.md`, `EVENT_CONTRACT.md`, `DESIGN_SYSTEM.md`, `RUST_AND_SPEED.md` and `research/LICENSE_AUDIT.md` before writing code. The task list is `docs/pack/prd.json` (25 Stage 1 stories).

## Identity

Every real agent has an avatar. The board, and any lane or card view, shows who is working on which card. Identity is name, avatar, and model family, tied to real events from the log. Never invent agents or activity. If a face is a placeholder, the screen says MOCK. Follow `docs/pack/DESIGN_SYSTEM.md`. Do not add decoration that fights that system.

## Loop until done

Repeat, without asking Tony between stories:

1. `git fetch`, check out `jarvis/stage-1` (create it from `main` if missing and push it). Run `cargo test`: the scaffold's 11 tests must pass before the first story.
2. Pick the first story in `prd.json` with `passes != true` and no `BLOCKED` note.
3. Create branch `jarvis/US-0NN-slug` from `jarvis/stage-1`. Implement only that story. Write tests that name each acceptance criterion.
4. Run the gate: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`; for `apps/web`: `pnpm typecheck && pnpm test`; for UI stories, start the app and check the criterion in the browser.
5. If the gate fails, fix and rerun, up to **3 repair rounds**. Still failing: add `BLOCKED: <reason>` to the story's notes, append the failure to `KNOWN_ISSUES.md`, commit, **push the branch**, go to 2.
6. Verify on a **different model family** from the one that built it (built on Claude, verify on GPT or Gemini; built on GPT, verify on Claude). In Cursor, switch the model for this step or start a second agent. The verifier reads the exact head commit, checks every criterion against code and test output, reruns the gate, looks for fake tests, mocks presented as real, secrets and out-of-scope files, edits nothing, and ends with `VERDICT: PASS` or `VERDICT: FAIL <reason>`. FAIL counts as a repair round: back to step 5.
7. On PASS: commit, **push the branch**, open a PR into `jarvis/stage-1`, merge it into `jarvis/stage-1`, set the story's `passes: true` with `notes: "verified by <model>"`, commit and **push `jarvis/stage-1`**.
8. Go to 2. When no story is left, run the Stage 1 gate below, then stop and report.

## Push everything, keep nothing local

- Commit and push after every passing step, blocked work included. Every branch lives on the forge. Delete local worktrees after they are pushed.
- Never push to `main` (it is protected). Tony merges `jarvis/stage-1` into `main` after the stage gate.
- Never commit or push to `mysticalsin/jarvis`. That repository is an unrelated fork.

## The repo is public

- Never commit secrets, API keys, tokens, `.env` files, keys or customer data. The pre-commit hook runs gitleaks; forge push protection is on. If a secret slips in, stop and tell Tony so it can be rotated.
- Never copy code from Macro, Kandev, claude-squad (AGPL), ComfyUI (GPL-3), Dify (restricted license) or jarvis2.0 (non-commercial); read their docs for ideas only.
- Never vendor the private `mysticalsin/software-factory`. The factory sidecar clones it at runtime with the user's own token. `factory/machines.json` holds state names only.
- Remove every upstream-editor name and logo; keep a CI grep that fails on them (`scripts/check_branding.py`).

## Architecture you must keep

- Every view is a projection of the append-only event log. Adapters never write events; `jarvisd` maps adapter output to events.
- The board rejects reviews from the author's model family and any merge without green CI plus Tony's approval (`crates/jarvis-board`, already tested).
- The software factory runs as a Python sidecar: call its functions, import its exports, write tickets only through `apps.roadmap_update` with the version token. Never rewrite its rules.
- Rust only where a benchmark in the repo proves the gain, with byte-identical replay (rust-anything, fast-anything). The UI stays TypeScript in the upstream editor's design.
- Voice targets gpt-realtime-2, Gemini 3.8 Live and ElevenLabs ElevenAgents; never gemini-live-2.5-flash-native-audio (retired 2026-12-13).

## Truth

- No fake terminals, agents, events or test results shown as working; UI mocks say `MOCK` on screen.
- A gate passes only with exit 0 and stored output. "Done" from an agent proves nothing.
- Never state a number you did not measure; performance figures are targets until benchmarked.
- Check each new dependency's latest version and license the day you add it, and pin it.

## Stage 1 gate (then stop)

Record in `docs/evidence/stage-1/` (event log plus a short screen recording or test output): two agents of two model families on two cards in separate worktrees, real terminals, the board moving on real events, a permission prompt answered from the board, gates run, a cross-family review, a merge Tony approves, and factory tickets visible on the board. Push it, then report: what works (with links), what does not, what was not checked, and the decisions Tony needs to make. Ask Tony to approve the Stage 2 story list before starting it.
