# US-014 is blocked

Story: Answer a Needs-you card from the board.

`docs/pack/prd.json` still has `passes: false` for US-014. This stub does not change that file and does not set `passes` to true. There is no `VERDICT: PASS`.

## Why it stays blocked

The story requires a browser check that approves a real Claude Code permission prompt and sees the card return to its previous lane.

Checked on this machine on 2026-12-06 while writing the stub:

- `command -v claude` printed nothing. `type claude` reported `not found`.
- `command -v codex` printed nothing. `type codex` reported `not found`.

No login is available. No permission prompt was shown. No `agent_resumed` event was emitted. The card was not moved.

Composer already recorded `VERDICT: FAIL` at `8ea67c313a76808ad043994d47dbb636688ef7e7` on `jarvis/US-014-answer-needs-you`. That branch is not this stub, and that verdict is not a pass.

## What this branch adds

`/approve-deny` is a Stage 2 prep screen. The banner reads `MOCK · US-014 BLOCKED · Stage 2 prep`.

The screen shows a MOCK request and Approve, Deny, and Reply. Those buttons call `answerStub` in the page. The function returns local text only:

- Approve on the waiting card: `MOCK. Approval was not sent. agent_resumed was not emitted.`
- Deny: `MOCK. Denial was not sent. No event was emitted.`
- Reply: the draft stays in the field. No event is emitted.
- Approve on the exited MOCK card: `agent no longer running`, and `data-event-emitted` stays `false`.

The screen does not call `/v1/`. It does not write the event log. Adapters still never write events. The live board route is unchanged.

Each acceptance criterion is listed on the screen with status `stub`, `unmet`, `gate`, or `blocked`. None of those statuses is a pass.

## What a green web gate means

`pnpm typecheck && pnpm test` includes `scripts/check-approve-deny.mjs`. Exit 0 means the stub stayed a stub: MOCK is on screen, no sidecar call, no `agent_resumed`, and the story flag on the page stays false. Exit 0 does not mean US-014 passed.

## Not checked

- A real Claude Code permission prompt.
- A card returning to its previous lane.
- A logged-in Claude Code CLI.
- Cross-family verification of this stub. Do not treat this scaffold as a passed story.
