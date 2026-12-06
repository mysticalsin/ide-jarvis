# Jarvis scaffold: event contract and board

Current run steps are in `HOW_TO_RUN.md` at the repo root. This file describes the original scaffold.

The first slice of real code: the event types every subsystem emits, and the board that turns them into lanes while enforcing the factory's laws.

```
crates/jarvis-events   Envelope, Correlation, EventKind, JSONL parser
crates/jarvis-board    12-lane state machine, rejections, ETA estimator, factory lane mapping
factory/machines.json  the factory's 14 state machines, exported from code/machines.py
crates/jarvisctl       replay an event log and print the board
examples/events.jsonl  sample log: 6 finished cards, 6 live ones, 1 rule break
```

## Run it

```bash
cargo test                       # 11 tests
cargo clippy --all-targets -- -D warnings
cargo run -p jarvisctl -- help
cargo run -p jarvisctl -- board examples/events.jsonl --now 63600000
cargo run -p jarvisctl -- replay examples/events.jsonl --now 63600000
cargo run -p jarvisctl -- board examples/events.jsonl --json
```

`jarvisctl` with no arguments prints help and exits 0. A command-line mistake exits 2 and names the problem on stderr (`unknown command`, `missing <events.jsonl>`, `unknown argument`, `missing value for --now`, `invalid --now`). A log that cannot be read, or a JSONL line that fails to parse, exits 1. Parse errors keep the `line N` prefix from the event contract. `replay` prints one line per event and then the same board text as `board` for that log and `--now`.

Expected output of `board examples/events.jsonl --now 63600000` (verified 2026-12-06):

```
Working (1)
  auth-fix       devon      in lane 59m | ETA p50 49m p80 55m (n=7)
Needs you (1)
  pty-pool       devon-2    in lane 50m | waiting on you: permission: run docker compose up
In review (1)
  merge-q        devon-3    in lane 30m | ETA p50 20m p80 20m (n=7)
Ready to merge (1)
  qa-route       codex-1    in lane 26m
...
Rejected events (1):
  e90: SameFamilyReview
```

`merge-q` stays in review because its author reviewed its own work with the same model family; the board refused the verdict.

## What the tests prove

| Test | Rule |
|---|---|
| `happy_path_reaches_learned` | A card that earns every step reaches Learned with no rejections |
| `same_family_review_is_rejected` | Reviewer must be another model family |
| `merge_needs_green_ci_and_human_approval` | No approval without green CI; no merge without approval |
| `failed_gate_sends_work_back_and_needs_you_resumes_in_place` | Failures return to Working; Needs you returns to the lane it left |
| `out_of_order_and_unknown_cards_are_kept_for_audit` | Stale and orphan events are rejected, not applied |
| `needs_you_sorts_longest_wait_first` | The longest wait is on top |
| `eta_refuses_to_guess_without_history_then_uses_percentiles` | No ETA under 5 samples; p50 and p80 from real history after |
| `every_card_state_in_the_factory_has_a_lane` | All 43 ROADMAP, EXECUTION, AUTOPILOT, SHIP and PROPOSAL states map to a lane; fails on factory drift |
| `tony_states_land_in_needs_you` | awaiting-approval, parked, pending and qa-blocked all show in Needs you |
| `round_trips_through_json`, `bad_line_is_reported_with_its_number` | Contract stability and loud parse errors |

## Known limits

- ETA counts the full median of the current lane, not the remaining part of it.
- These notes describe the original scaffold. Persistence and the daemon landed in later stage-1 stories. Follow `HOW_TO_RUN.md`.
- `license = "UNLICENSED"` until decision 1 in the PRD is made.
