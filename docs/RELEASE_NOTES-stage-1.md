# Stage 1 release notes

Written 2026-12-06 for `mysticalsin/ide-jarvis`, branch `jarvis/stage-1` at `cc84fef`.

`docs/pack/prd.json` has 26 entries. 23 have `passes: true`. US-011, US-014, and US-023 have `passes: false`. The Stage 1 gate is blocked. This note does not set `passes` to true.

`docs/evidence/prod/STAGE1_GATE_STATUS.md` counted 25 stories at `bf4f2f3`, before `E8-SCAFFOLD` was added. The count in this file is a fresh read of `prd.json` at `cc84fef`.

## Smoke

Command: `scripts/smoke.sh`

Run on 2026-12-06 against `jarvisd` built from `e6fedaa`. The only commits between that smoke and `cc84fef` are the AstroCortex web tokens (pull request 19). They do not change the daemon. Exit code: 0.

```
REAL  GET /v1/health -> 200 {"status":"ok","version":"0.1.0"}
REAL  GET /v1/projects/smoke/board -> 200 project_id=smoke lanes=12 cards=0 factory_status='factory not connected'
REAL  POST /v1/events idea_captured -> 201 {"id":"smoke-1796569696-7117"}
REAL  events.sqlite row id=smoke-1796569696-7117 card_id=smoke-card project_id=smoke kind=idea_captured
SPLIT board projection does not list smoke-card after POST /v1/events stored the row (cards=0). The event route and the board route do not share one in-memory board.
REAL  GET /v1/enterprise -> 200 {"multi_org_rbac":false,"mode":"single-org","default_org_id":"local","migration":1}
STUB  GET /v1/orgs/org-smoke/projects/smoke/brain -> 200 source=local_stub (local SQLite fold, not a live memory process)
NOT INSTALLED  claude (US-011, US-014, and US-023 stay blocked)
NOT INSTALLED  codex (US-023 cannot record two agents)
NOT CHECKED  web Universe page, Apple VM provider, mobile approval decision, and voice. This script does not start them.
SMOKE: ok. Health, board, and one event append succeeded. This is not the Stage 1 gate.
```

Exit 0 means health, the board route, and one stored event succeeded. The live board did not show the new card. `claude` and `codex` were absent from `PATH`.

## What works

These stories have `passes: true` after a Composer (`composer-2.5`) note in `prd.json`. This release pass did not rerun those verifiers.

| Story | Pull request or merge |
| --- | --- |
| US-001 Freeze the event contract | https://github.com/mysticalsin/ide-jarvis/pull/1 |
| US-002 Enforce board lane rules | merge `9651136` on `jarvis/stage-1`. No pull request number in the closed list read on 2026-12-06. |
| US-003 Persist events in an append-only log | merge `f0df97f`. No pull request number in that list. |
| US-004 Start the daemon with health and version endpoints | merge `4b7d3a6`. No pull request number in that list. |
| US-005 Accept and stream events over the API | merge `f3a0629`. No pull request number in that list. |
| US-006 Serve the board projection | merge `aee7c54`. No pull request number in that list. |
| US-007 Create a git worktree per card | merge `e8513e4`. No pull request number in that list. |
| US-008 Own PTY sessions in the daemon | merge `daf393e`. No pull request number in that list. |
| US-009 Detect a terminal waiting for input | merge `a66a488`. No pull request number in that list. |
| US-010 Run the provider sidecar | https://github.com/mysticalsin/ide-jarvis/pull/2 |
| US-012 Start Codex on a card | https://github.com/mysticalsin/ide-jarvis/pull/3 |
| US-013 Board mode renders live lanes | https://github.com/mysticalsin/ide-jarvis/pull/4 |
| US-015 Show rejected events | https://github.com/mysticalsin/ide-jarvis/pull/6 |
| US-016 Card inspector with live terminal and diff | https://github.com/mysticalsin/ide-jarvis/pull/8 |
| US-017 Capture ideas and approve specs | https://github.com/mysticalsin/ide-jarvis/pull/10 |
| US-018 Run gates from gates.json | https://github.com/mysticalsin/ide-jarvis/pull/5 |
| US-019 Record a cross-family review | https://github.com/mysticalsin/ide-jarvis/pull/7 |
| US-020 Approve and record a merge | https://github.com/mysticalsin/ide-jarvis/pull/12 |
| US-021 Estimate ETA in the UI | https://github.com/mysticalsin/ide-jarvis/pull/9 |
| US-022 Desktop shell | https://github.com/mysticalsin/ide-jarvis/pull/14 |
| US-024 Pick the editor component by benchmark | merge `3a2b641`. No pull request number in that list. |
| US-025 Read factory tickets as board cards | https://github.com/mysticalsin/ide-jarvis/pull/13 |
| E8-SCAFFOLD Plugins and skills | https://github.com/mysticalsin/ide-jarvis/pull/23 |

Limits already on those records:

- US-012 is `passes: true` at `01d3d91`. This machine still has no `codex` binary. The smoke did not start Codex.
- US-020 evidence is the sandbox squash in `docs/evidence/us-020/merge.json` (sha `03d5ec092b6e35ecaf2bf7407bdf5a9bdbf2c23d`). Pull request 11 landed on `jarvis/sandbox-us020-base`.
- US-022 cold start was measured on Linux webkit2gtk: 873, 785, 788, 743 ms in `docs/evidence/us-022/cold-start.json`.
- US-025's recorded pass includes the missing-checkout path. The smoke board said `factory not connected`. `JARVIS_FACTORY_ROOT` was unset. Live `RM-*` tickets were not synced.

Also on `jarvis/stage-1`, outside the original 25 stories:

- Voice provider trait: https://github.com/mysticalsin/ide-jarvis/pull/16. The smoke did not open a voice session.
- Factory canvas projection: https://github.com/mysticalsin/ide-jarvis/pull/18
- Board shell depth: https://github.com/mysticalsin/ide-jarvis/pull/22
- Board chrome polish: https://github.com/mysticalsin/ide-jarvis/pull/29
- Event-contract edge cases: https://github.com/mysticalsin/ide-jarvis/pull/31
- Merge intelligence from the event log: https://github.com/mysticalsin/ide-jarvis/pull/24
- ACP adapter contract: merge `50130ad`
- AstroCortex web tokens: https://github.com/mysticalsin/ide-jarvis/pull/19
- Blocker record (does not set `passes`): https://github.com/mysticalsin/ide-jarvis/pull/41

## MOCK and stubs

Labeled from code on this branch, plus the smoke lines above.

- Universe page (`apps/web/src/universe/UniversePage.tsx`) renders `data-stub="MOCK"` and the banner `MOCK fixture · STUB layout worker · Stage 2 prep`. The home link stays off unless `?universe=1` or the env value `1`. The smoke did not open the web client.
- Brain HTTP fold answered `source=local_stub`. `StubStore` is local SQLite. The smoke did not talk to a Hindsight process.
- CodeGraph fixtures and projection lines are labeled `MOCK` (`crates/jarvis-codegraph`). The loader refuses a fixture that is not labeled `MOCK`. The smoke did not load a fixture.
- Apple Virtualization provider (`crates/jarvis-workspace/src/apple_vz.rs`) labels its backend `MOCK` and does not link Virtualization.framework. The smoke did not call it.
- Mobile approval `POST` returns `"status":"stub"` and does not append an event (`crates/jarvisd/src/mobile.rs`). The smoke did not call it.
- Plugin approval records a name and does not consult an identity provider (`crates/jarvis-plugins`). Privileged entries stay disabled until that approval. The smoke did not install a plugin.
- Enterprise route is real and the flag is off: `multi_org_rbac` false, mode `single-org`, migration 1.
- Factory status on the empty smoke board was `factory not connected`.

## Blocked

US-023 stays `passes: false`. Composer returned `VERDICT: FAIL` at `cc33b39` because the screen capture, the slice event log, and the `jarvisctl board` replay are absent. Evidence on this branch: `docs/evidence/stage-1/README.md` and `docs/evidence/stage-1/start-probe.txt`. Both start calls in that probe returned 424.

Pull request 30 (https://github.com/mysticalsin/ide-jarvis/pull/30) is closed. `merged_at` is null. Its body records Composer `VERDICT: FAIL` at `ff61c81` on `jarvis/US-023-stage-1-gate`, with MOCK stand-ins. That branch is evidence. It is not merged as a success. Pull request 15 (https://github.com/mysticalsin/ide-jarvis/pull/15) recorded the same blocker on `jarvis/stage-1` and did not set `passes`.

US-011 stays `passes: false`. Composer `VERDICT: FAIL` at `7d4f284` on `jarvis/US-011-start-claude`. The missing piece is a real Claude Code session editing a file in the worktree. `claude` is not on `PATH` and no login is available.

US-014 stays `passes: false`. Composer `VERDICT: FAIL` at `8ea67c3` on `jarvis/US-014-answer-needs-you`. The missing piece is approving a real Claude Code permission prompt from the board. The browser check on that branch used a stand-in binary.

The Stage 1 gate wants two agents of two model families, separate worktrees, a permission prompt answered from the board, gates, a cross-family review, an owner-approved merge, and factory tickets on the board. That run is not in `docs/evidence/stage-1/` on this branch.

## Open Stage 2 pull requests

GitHub search `repo:mysticalsin/ide-jarvis is:open` returned `total_count` 10 and `incomplete_results` false on 2026-12-06, after pull request 19 had merged. The list moves as other agents merge.

- https://github.com/mysticalsin/ide-jarvis/pull/21 — Scaffold Stage 2 M9 QA factory
- https://github.com/mysticalsin/ide-jarvis/pull/26 — FR-1.4 multi-file diff with per-hunk accept, reject, and comment
- https://github.com/mysticalsin/ide-jarvis/pull/28 — Control Room terminal wall
- https://github.com/mysticalsin/ide-jarvis/pull/32 — Map gates.json and factory lanes onto the board
- https://github.com/mysticalsin/ide-jarvis/pull/34 — Stage 2 agent registry
- https://github.com/mysticalsin/ide-jarvis/pull/35 — Stage 2 factory 12-stage workflow projection
- https://github.com/mysticalsin/ide-jarvis/pull/36 — E4 container workspace provider
- https://github.com/mysticalsin/ide-jarvis/pull/37 — M13 model gateway and privacy router
- https://github.com/mysticalsin/ide-jarvis/pull/39 — Harness Studio evals, replay, rollout, and promotion stubs
- https://github.com/mysticalsin/ide-jarvis/pull/42 — E7 Control Room SSH, processes, ports, and scrollback

Stage 2 still waits on a real Claude Code and Codex gate run. This note does not start it.
