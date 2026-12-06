# Known issues

Recorded against `jarvis/stage-1` at `bf4f2f343e1e675fa8648d48d2ce7539f053ca14` on 2026-12-06. The production count is in `docs/evidence/prod/STAGE1_GATE_STATUS.md`.

`docs/pack/prd.json` is unchanged. US-011, US-014, and US-023 stay `passes: false`. This file does not set `passes` to true.

## Blocked until Claude Code and Codex are installed and logged in

US-011, US-014, and US-023 stay blocked until the Claude Code CLI and the Codex CLI are installed and logged in on the machine that runs the gate.

Checked on this machine on 2026-12-06: `claude` is not on `PATH`, and `codex` is not on `PATH`. `docs/evidence/stage-1/start-probe.txt` records `POST /v1/cards/{id}/start` returning 424 `claude code not available: not installed` and `codex not available: not installed`. The cards were in Ready. No worktree edit, permission prompt, or review happened in that probe.

As of the production packaging work on 2026-12-06, these three stories stay `passes: false`. `scripts/dev.sh`, the Tauri smoke build, and CI do not install those CLIs and do not record the Stage 1 screen capture. They are not marked passing.

## US-023 Stage 1 gate run

The gate wants a screen capture and event log of Claude Code and Codex on two cards in separate worktrees, a permission prompt answered from the board, gates, a cross-family review, and an owner-approved merge.

On 2026-12-06 `claude` and `codex` are not on `PATH`. `POST /v1/cards/{id}/start` returns 424 `claude code not available: not installed` and `codex not available: not installed` (`docs/evidence/stage-1/start-probe.txt`). No screen recording and no slice event log were produced on `jarvis/stage-1`. US-011 and US-014 are the same blocker. Composer verified `cc33b39` and returned `VERDICT: FAIL` because the screen capture, the slice event log, and the `jarvisctl board` replay are absent.

`passes` stays false. A later attempt is evidence only: pull request 30 is closed below.

## US-014 real Claude Code permission prompt

Needs-you cards on `jarvis/US-014-answer-needs-you` (`8ea67c3`) show the request and Approve, Deny, and Reply. Approve writes to the live terminal and sends `session.answer` through the sidecar, which emits `agent_resumed` and returns the card to its previous lane. An exited agent shows `agent no longer running` and stores no event.

The story also requires approving a real Claude Code permission prompt in the browser. `claude` is not on `PATH` and no login is available. The browser check uses a stand-in binary. Composer verified the commit and returned `VERDICT: FAIL` for that criterion. `passes` stays false until Claude Code is installed and logged in.

## US-011 manual Claude Code session

`POST /v1/cards/{id}/start` is implemented on `jarvis/US-011-start-claude` (`7d4f284`). It ensures a worktree, opens a PTY, and sends `session.start` through the provider sidecar. A card not in Ready returns 409 with the lane. A missing or logged-out Claude Code returns 424 with `claude code not available: <reason>` and leaves the card in Ready.

The story also requires a recorded manual check: a real Claude Code session edits a file in the worktree. `claude` is not on `PATH` here, and no Claude login is available. A Python stand-in covers the automated path and is not that session. Composer verified the commit and returned `VERDICT: FAIL` for that criterion. Further repair rounds cannot create the real session without a logged-in Claude Code CLI. `passes` stays false.

## Factory checkout for full ticket sync

US-025 stays `passes: true` as already recorded (Composer at `87f1778ffdc0b87284fe665f331393651de619fc`). That record includes the missing-checkout path: the board shows `factory not connected` and Jarvis-native cards keep working.

Full ticket sync needs `JARVIS_FACTORY_ROOT` set to a checkout of `mysticalsin/software-factory`. The sidecar imports `apps.roadmap_items` from that checkout and writes only through `apps.roadmap_update`. On 2026-12-06 this machine has `JARVIS_FACTORY` unset and `JARVIS_FACTORY_ROOT` unset. No software-factory checkout is in the worktree. Live `RM-*` tickets were not synced. This note does not change `passes`.

## Pull request 30 is a FAIL record

https://github.com/mysticalsin/ide-jarvis/pull/30 is closed. `merged_at` is null. Head `5df6815bd9ac77bc30571f9d64ad46d8a3c459f5` remains on `jarvis/US-023-stage-1-gate`. The pull request body records Composer `VERDICT: FAIL` at `ff61c81`, with MOCK stand-ins for Claude Code and Codex. That branch is evidence of the failed gate. It is not merged into `jarvis/stage-1`, and it is not a pass.

## Origin remote is not writable from this agent

`mantu-team/ide-jarvis` does not exist on Origin. Creating it failed.

- This VM's Origin session is rejected by `api.origin.cursor.com` (`ERROR_NOT_LOGGED_IN` / session invalid). `git push` to `https://origin.cursor.com/mantu-team/ide-jarvis.git` returns 403.
- A cloud session on `mantu-team/zeus-native` has a valid Origin token, but that token is scoped to `zeus-native` only. `origin repo create mantu-team/ide-jarvis` returns: "Your Origin token is not scoped for this operation on mantu-team." `origin ssh-key add` returns: "Attenuated sessions cannot manage SSH public keys." The account itself can create repositories (`viewerCanCreateRepositories: true` on `mantu-team`); this session cannot.

GitHub `https://github.com/mysticalsin/ide-jarvis` holds `jarvis/stage-1`. On 2026-12-06 the head read for this note was `cc84fef` (the earlier snapshot in this file was `bf4f2f3`). The Origin credential failure above was not retested on this pass. `main` stays protected. The Origin `mantu-team/ide-jarvis` failure is historical. `https://github.com/mysticalsin/jarvis` is still not this repository.

## Loopback smoke

`scripts/smoke.sh` was run on 2026-12-06 against `jarvisd` built from `e6fedaa`. Exit code 0. Commits from `e6fedaa` to `cc84fef` change the web client only.

Measured lines:

- `GET /v1/health` returned 200 `{"status":"ok","version":"0.1.0"}`.
- `GET /v1/projects/smoke/board` returned 200 with 12 lanes, 0 cards, and `factory_status` `factory not connected`.
- `POST /v1/events` with `idea_captured` returned 201. The row was in `events.sqlite` (`kind=idea_captured`).
- The next `GET /v1/projects/smoke/board` still listed 0 cards. The event route and the board route do not share one in-memory board. The script prints that as `SPLIT` and still exits 0.
- `GET /v1/enterprise` returned 200 `{"multi_org_rbac":false,"mode":"single-org","default_org_id":"local","migration":1}`.
- `GET /v1/orgs/org-smoke/projects/smoke/brain` returned 200 with `source` `local_stub`.
- `claude` and `codex` were not on `PATH`.

Exit 0 covers those HTTP checks. It does not set US-023 to passing. The full output is in `docs/RELEASE_NOTES-stage-1.md`.

## Story count after E8-SCAFFOLD

`docs/evidence/prod/STAGE1_GATE_STATUS.md` counts 25 stories at `bf4f2f3`. `prd.json` at `cc84fef` has 26 entries: those 25 plus `E8-SCAFFOLD` with `passes: true` (Composer at `49e4732`). US-011, US-014, and US-023 stay `passes: false`. This file does not edit `prd.json`.

## Terminal heuristic reaches the event log

`jarvisd` now reads the PTY heuristic channel and appends `agent_needs_input` or `agent_resumed` when the card's lane allows it. A prompt that arrives while the card is still Ready is held and is not stored. Evidence: `docs/evidence/stage-2/needs-input-path.txt`.

The test child is a MOCK shell stand-in. The prompt line is `MOCK Continue? [y/n]`. On 2026-12-06 `claude` and `codex` are not on `PATH`. US-011, US-014, and US-023 stay `passes: false`. This note does not change `docs/pack/prd.json`. Answering a real Claude Code permission prompt from the board was not done.

## Mac disk image was not built

On 2026-12-06 `scripts/package-mac.sh` on Linux x86_64 exited 2. No `.app` and no `.dmg` were produced. The Tauri config targets those bundles and leaves `signingIdentity` null. A signed or notarized installer was not created. Cold start was not measured on a Mac. The record is `docs/evidence/stage2-tauri-mac/README.md`.

This note does not set `passes` to true. US-011, US-014, and US-023 stay `passes: false`.

## Board clicks under Playwright

On an earlier 2026-12-06 run, `pnpm --dir apps/web test` stopped in `scripts/check-ideas.mjs`. Playwright found Approve spec and reported that the ideas lane and the event projection intercept the pointer. `scripts/check-merge.mjs` reported the same interception on Approve merge. Replayed onto the current `jarvis/stage-1` tip, `pnpm --dir apps/web test` exited 0. That does not set `passes` to true.
