# Stage 2 run 2026-12-06-stage2-gate

Recorded against `b8719ce1c0ef8c0efdfced0261c119681d03d19a` on branch `jarvis/stage2-evidence-pack`. Verdict: FAIL.

## What works

The Stage 2 evidence pack records a run without changing its verdict. This run's layout is complete, and the checker accepts a FAIL record.

## What does not

The Stage 2 gate does not pass. No ticket ran the Software factory 12-stage template end to end, and no QA failure was observed returning work to the build stage.

## What was not checked

Live agents, a screen recording, factory ticket sync, and pull request 30. US-011, US-014, and US-023 stay passes false in docs/pack/prd.json. Pull request 30 is not a pass and is not merged here.

## Owner decisions

Tony decides when the Stage 1 gate is rerun. This pack does not start Stage 2 stories and does not mark the Stage 2 gate passed.
