# US-014 Approve / Deny / Reply (stub)

This is a MOCK screen for the blocked Stage 1 story US-014. Detailed Stage 2 stories are not written yet. They wait until the Stage 1 gate passes and the owner approves the Stage 2 story list.

Nothing in `docs/pack/prd.json` is marked `passes: true` by this scaffold. US-014 stays `passes: false`. There is no cross-family `VERDICT: PASS`.

## What is on screen

- Route `/approve-deny`, linked from home as `Needs-you answer (MOCK)`.
- Banner: `MOCK · US-014 BLOCKED · Stage 2 prep`.
- A waiting card and an exited card. Each shows the request text and Approve, Deny, and Reply.
- Clicking a button updates that card only. The result says the action was not sent.
- The exited card's Approve result is the text `agent no longer running`. `data-event-emitted` is `false`.
- The five US-014 acceptance criteria are listed with status `stub`, `unmet`, `gate`, or `blocked`.

## What is not real

- No Claude Code session. The CLI was not on `PATH` when this stub was written (`docs/evidence/us-014/BLOCKED.md`).
- No sidecar `session.answer`. No `agent_resumed`. No lane change.
- The live `/board` Needs-you cards do not gain these buttons.
- A green `pnpm test` checks the stub. It does not pass the story.

## Not checked

- Approving a real permission prompt in the browser.
- The card returning to its previous lane.
- Cross-family verification. Do not treat this scaffold as a passed story.
