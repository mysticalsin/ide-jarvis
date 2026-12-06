# Stage 1 gate

US-023 asks for one recorded run: a screen capture plus an event log of two agents from two model families, on two cards, in separate worktrees, with a permission prompt answered from the board, gates, a cross-family review, and an owner-approved merge.

That run was not recorded. On 2026-12-06 this machine has no `claude` binary and no `codex` binary. Starting either agent from a Ready card returns 424. The responses are in `start-probe.txt`.

## What is on `jarvis/stage-1`

Stories US-001 through US-010, US-012, US-013, and US-015 through US-022, US-024, and US-025 have `passes: true` after a Composer (`composer-2.5`) check. Merged pull requests:

- US-001 https://github.com/mysticalsin/ide-jarvis/pull/1
- US-010 https://github.com/mysticalsin/ide-jarvis/pull/2
- US-012 https://github.com/mysticalsin/ide-jarvis/pull/3
- US-013 https://github.com/mysticalsin/ide-jarvis/pull/4
- US-018 https://github.com/mysticalsin/ide-jarvis/pull/5
- US-015 https://github.com/mysticalsin/ide-jarvis/pull/6
- US-019 https://github.com/mysticalsin/ide-jarvis/pull/7
- US-016 https://github.com/mysticalsin/ide-jarvis/pull/8
- US-021 https://github.com/mysticalsin/ide-jarvis/pull/9
- US-017 https://github.com/mysticalsin/ide-jarvis/pull/10
- US-020 https://github.com/mysticalsin/ide-jarvis/pull/12 (sandbox squash of https://github.com/mysticalsin/ide-jarvis/pull/11 onto `jarvis/sandbox-us020-base`)
- US-025 https://github.com/mysticalsin/ide-jarvis/pull/13
- US-022 https://github.com/mysticalsin/ide-jarvis/pull/14

Stored checks that do exist:

- `docs/evidence/us-020/merge.json` — squash merge of sandbox pull request 11, sha `03d5ec092b6e35ecaf2bf7407bdf5a9bdbf2c23d`
- `docs/evidence/us-022/cold-start.json` — Linux webkit cold start, not a Mac
- `docs/evidence/us-024/benchmark.json` — editor choice

## What was not checked

- A real Claude Code session editing a file (US-011)
- A real Claude Code permission prompt answered from the board (US-014)
- Codex CLI is also not installed, so the two-agent screen recording cannot be made
- No screen recording of the Stage 1 slice
- No event log of that slice, so `jarvisctl board` was not replayed against it

`passes` for US-023 stays false. Stage 2 should wait until Tony decides whether to install Claude Code and Codex and rerun this gate.
