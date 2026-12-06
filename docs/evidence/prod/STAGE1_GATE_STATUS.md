# Stage 1 gate status

Recorded 2026-12-06 from `jarvis/stage-1` at `bf4f2f343e1e675fa8648d48d2ce7539f053ca14`.

This file is a count of `docs/pack/prd.json`. It does not change that file. It does not set `passes` to true. The Stage 1 gate is not passed.

## 22 of 25 stories are recorded as passing

`docs/pack/prd.json` has 25 stories. 22 have `passes: true`. Each of those notes names a Composer (`composer-2.5`) verifier commit. This pass did not rerun those verifiers, `cargo test`, `pnpm test`, or a browser gate.

| Story | Title |
| --- | --- |
| US-001 | Freeze the event contract |
| US-002 | Enforce board lane rules |
| US-003 | Persist events in an append-only log |
| US-004 | Start the daemon with health and version endpoints |
| US-005 | Accept and stream events over the API |
| US-006 | Serve the board projection |
| US-007 | Create a git worktree per card |
| US-008 | Own PTY sessions in the daemon |
| US-009 | Detect a terminal waiting for input |
| US-010 | Run T4's provider layer as a sidecar |
| US-012 | Start Codex on a card |
| US-013 | Board mode renders live lanes |
| US-015 | Show rejected events |
| US-016 | Card inspector with live terminal and diff |
| US-017 | Capture ideas and approve specs |
| US-018 | Run gates from gates.json |
| US-019 | Record a cross-family review |
| US-020 | Approve and record a merge |
| US-021 | Estimate ETA in the UI |
| US-022 | Desktop shell |
| US-024 | Pick the editor component by benchmark |
| US-025 | Read factory tickets as board cards |

Limits already written on those stories, still true:

- US-020 merge evidence is the sandbox squash in `docs/evidence/us-020/merge.json` (sha `03d5ec092b6e35ecaf2bf7407bdf5a9bdbf2c23d`).
- US-022 cold start was measured on Linux webkit2gtk, not a Mac: 873, 785, 788, 743 ms in `docs/evidence/us-022/cold-start.json`.
- US-012 is `passes: true` in `prd.json`. On this machine `codex` is still not on `PATH`, so that flag is the recorded verifier result. A live Codex session was not started here.

Commits on `jarvis/stage-1` after the Stage 1 story merges (Hindsight memory-bank scaffold, Apple Virtualization scaffold) are on the branch. They are outside the 25 stories. This file does not mark them passed.

## 3 stories stay blocked

`passes` stays false. They stay blocked until Claude Code and Codex are installed and logged in.

Checked on this machine on 2026-12-06: `claude` is not on `PATH`, and `codex` is not on `PATH`.

| Story | `passes` | Blocker recorded in `prd.json` |
| --- | --- | --- |
| US-011 Start Claude Code on a card | false | Claude Code is not installed and no login is available, so a real session cannot edit a file in the worktree. Composer `VERDICT: FAIL` at `7d4f28473af3d65f795bd6f852247a264a5810c1`. |
| US-014 Answer a Needs-you card from the board | false | A real Claude Code permission prompt cannot be approved from the board. Composer `VERDICT: FAIL` at `8ea67c313a76808ad043994d47dbb636688ef7e7`. |
| US-023 Stage 1 gate run | false | Claude Code and Codex are not installed, so the screen recording cannot be made. Composer `VERDICT: FAIL` at `cc33b39a28e45666a85061e64d875f4b6a38d1dc`. |

On-branch probe: `docs/evidence/stage-1/start-probe.txt`. Both start calls returned 424 (`claude code not available: not installed`, `codex not available: not installed`). The cards stayed in Ready. No screen recording and no slice event log are on `jarvis/stage-1`.

## Pull request 30 is evidence of FAIL

https://github.com/mysticalsin/ide-jarvis/pull/30 is closed. `merged_at` is null. It was not merged.

- Head `5df6815bd9ac77bc30571f9d64ad46d8a3c459f5` on `jarvis/US-023-stage-1-gate`.
- The pull request body records Composer `VERDICT: FAIL` at `ff61c81`.
- That attempt used MOCK stand-ins. The body says `claude` and `codex` were not installed and no login was available.
- `apps/web/scripts/check-stage1.mjs` on that branch prints `FAIL` for the compound recorded-run criterion. The body says exit 0 means the record matches the daemon, and that US-023 did not pass.

The branch remains as evidence. Closing the pull request keeps that FAIL off `jarvis/stage-1`.

## Factory checkout is still required for live ticket sync

US-025 is one of the 22 recorded passes. The verifier covered the adapter, including the missing-checkout behavior: the board shows `factory not connected` and Jarvis-native cards keep working.

Live `RM-*` sync needs `JARVIS_FACTORY_ROOT` pointing at a `mysticalsin/software-factory` checkout. The sidecar imports `apps.roadmap_items` and writes only through `apps.roadmap_update`. On 2026-12-06 `JARVIS_FACTORY` and `JARVIS_FACTORY_ROOT` are unset, and this worktree has no software-factory checkout. Live tickets were not synced. `passes` for US-025 stays as already recorded. This is not a new pass, and it is not a live ticket sync.

## What this pass did not do

- Did not edit `docs/pack/prd.json`.
- Did not set any story to `passes: true`.
- Did not install or log in to Claude Code or Codex.
- Did not merge pull request 30.
- Did not rerun the story quality gate or a browser recording.
- Did not retest the Origin credential failure in `KNOWN_ISSUES.md`.

Stage 2 waits until Claude Code and Codex are installed and logged in, US-011, US-014, and US-023 are rerun, and a factory checkout is available for live ticket sync.
