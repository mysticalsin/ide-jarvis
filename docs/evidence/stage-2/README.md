# Stage 2 evidence pack

A Stage 2 run is a directory under `runs/<run-id>/`. The stage gate, from the roadmap, is two criteria:

1. One ticket runs the Software factory 12-stage template end to end.
2. A QA failure returns work to the build stage.

End to end means one card's event log replays through Ideas, Specced, Ready, Working, In review, QA, Ready to merge, Merged, Shipped, and Learned. Needs you and Dropped are lanes on the template. They are not part of that forward path.

The build stage is Working. A QA failure is an accepted `qa_result` with `passed: false` whose replay leaves the card in Working, with QA as the previous lane.

## Verdicts

FAIL is a complete record. A missing run is not a pass.

NOT_RUN means the criterion was not part of this run. A run whose criteria are all NOT_RUN uses verdict NOT_RUN. Any mix that is not all PASS and not all NOT_RUN uses verdict FAIL.

PASS is accepted only when every criterion is PASS, each artifact contains a single line `exit: 0`, and the event log named in that artifact replays to the criterion. The checker reads the log with the board projection. It does not rewrite a verdict.

UI stand-ins marked `MOCK` are not a pass.

## Layout

```
docs/evidence/stage-2/
  README.md
  runs/<run-id>/
    manifest.json
    criteria.json
    notes.md
    <artifact>.txt      # only when a criterion is PASS
    <event-log>.jsonl   # only when a criterion is PASS
```

`<run-id>` matches `[a-z0-9][a-z0-9._-]*` and is at most 64 characters. It equals `manifest.json` `run_id`.

Do not edit a recorded run into PASS. Add a new run id.

`e4-container-gate.txt` is a command log from the container provider scaffold. It records command exits for that scaffold. It is not a run and it is not a stage verdict.

## manifest.json

`schema_version` is `1`. `verdict` is PASS, FAIL, or NOT_RUN. `base_commit` is the 40-character commit the run was recorded against. `recorded_on` is `YYYY-MM-DD`. `reason`, `what_works`, `what_does_not`, `what_was_not_checked`, and `owner_decisions` are non-empty. Unknown fields are rejected.

## criteria.json

Exactly two criteria, with these ids and statements:

| id | statement |
| --- | --- |
| `full_template` | One ticket runs the Software factory 12-stage template end to end |
| `qa_failure_returns_to_build` | A QA failure returns work to the build stage |

`status` uses the same three names. FAIL and NOT_RUN set `artifact` to null and give a reason. PASS sets `artifact` to a relative path inside the run directory.

## Artifact

```
command: <what produced the log>
recorded_on: YYYY-MM-DD
event_log: <relative path>
card: <card id>
exit: 0
lane: Learned
---
<stored output>
```

The QA artifact uses these lines instead of `lane: Learned`:

```
event: qa_result
passed: false
lane_after: Working
```

`exit: 0` is the recorded exit of the observation. The checker also replays `event_log`. A log the board rejects, a card that does not end in Learned, or a QA result that does not return to Working, is not a pass.

## Notes

`notes.md` has four headings, and each section repeats the matching manifest field:

- `## What works`
- `## What does not`
- `## What was not checked`
- `## Owner decisions`

## Check

```
cargo run -q -p jarvisctl -- evidence stage2
```

Exit 0 means the pack is well-formed. It does not mean the stage gate passed. The current run `2026-12-06-stage2-gate` is FAIL.

This pack does not change `docs/pack/prd.json`. US-011, US-014, and US-023 stay unpassed. Pull request 30 is not a pass and is not merged from this branch.
