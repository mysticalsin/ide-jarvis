# jarvisd performance budget checks

This wires the jarvisd rows of `docs/pack/RUST_AND_SPEED.md` into a checker. It is not a Stage 1 story and it does not mark `docs/pack/prd.json`. There is no cross-family `VERDICT: PASS` for it.

## What the checker does

`crates/jarvis-speed` holds the six gates from the "What goes in Rust" table that land in jarvisd:

| Id | Gate text in the note | How a submitted sample is judged |
|---|---|---|
| `event_log_board_p95` | Board update p95 < 250 ms at 20 agents | Nearest-rank p95 of `update_ms`, and at least 20 agents. 250 ms is missed. |
| `pty_streams` | 50 MB/s on one pane without UI freeze | At least 50,000,000 bytes/s and `ui_frozen: false`. The byte count is the US-008 payload size. |
| `diff_10k_worktree` | Diff of a 10k-file worktree under budget | A 10,000-file sample with a duration is `limit_not_set`. The note states no numeric ceiling. |
| `workspace_restore` | Isolation tests + restore time measured | Isolation passed and a restore time was recorded. No restore ceiling is applied. |
| `gate_replay` | Same verdicts as the factory's `gates.py` on 100 recorded runs | 100 or more compared runs and zero mismatches. |
| `line_checks` | fast-anything replay: identical findings, faster | The replay ran, findings matched, and it was faster. |

`GET /v1/speed/budgets` and `GET /v1/speed/checks` return that catalog. A fresh process has every verdict `not_measured` and `cleared: false`. `POST /v1/speed/samples` stores one sample in memory and returns that one check. The suite stays uncleared while any budget is not `within_budget`. The diff row cannot become `within_budget` until the note gains a numeric ceiling, so a full set of favorable samples still leaves `cleared` false.

`POST /v1/speed/gate-cache` remembers a gate verdict under a tree hash. A later `GET` with the same hash and gate id returns that verdict and `reuse: true`. A miss has no `gate_passed`. Empty evidence is refused. A second store with a different verdict is a conflict and the first row stays. The cache does not run gates.

The checker does not append board events. `jarvis-speed` does not depend on the event log.

## What is not real

- No sample in this repo was measured on a running fleet. The figures above are the note's targets.
- The daemon does not time board updates, stream a terminal, diff a worktree, boot a workspace, or replay `gates.py`. It only compares a sample the caller submits.
- The gate cache is process-local. A restart drops it.
- No UI was added. There is no on-screen MOCK because there is no speed screen in this change.
- `cleared: true` is not produced by the catalog as written, because the diff gate has no numeric ceiling.

## Not checked

- A 20-agent board benchmark.
- Terminal throughput on a pane.
- A 10,000-file diff.
- Workspace isolation or a restore timer.
- One hundred factory gate replays.
- A fast-anything line-check replay.
- Browser. No web client files changed.
