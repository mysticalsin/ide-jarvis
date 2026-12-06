# Event contract

Source of truth: `scaffold/crates/jarvis-events/src/lib.rs`. This page explains it.

## Envelope

| Field | Type | Required | Meaning |
|---|---|---|---|
| `id` | string | yes | Globally unique event id |
| `seq` | u64 | yes | Strictly increasing per card; the board rejects anything not greater than the last |
| `ts_ms` | i64 | yes | Wall-clock milliseconds |
| `org_id`, `project_id` | string | yes | Tenant and project; every query is scoped by `org_id` |
| `card_id` | string | yes | The board card the event belongs to |
| `repo_id`, `mission_id`, `agent_id`, `session_id`, `run_id`, `parent_run_id`, `harness_version` | string | no | Correlation for tracing and replay |
| `model_id` | string | no | Model id that actually ran (registry runs) |
| `adapter_version` | string | no | Adapter build that served the run |
| `workspace_snapshot_id` | string | no | Workspace snapshot for this run. A restart reuses it |
| `request_kind` | string | no | On `agent_needs_input`: `file_write_outside_workspace`, `command`, `network`, or `secret` |
| `exit_code` | i32 | no | On unexpected `blocked`. Omitted when the process died by signal |
| `output_tail` | string | no | On unexpected `blocked`: the last 200 lines of output |
| `restart_workspace_id` | string | no | On unexpected `blocked`: workspace a restart must reuse |
| `kind` | object | yes | Tagged by `type` |

## Kinds

| `type` | Payload | Emitted by |
|---|---|---|
| `idea_captured` | `title` | User, voice, Slack or GitHub intake, replica-entrepreneur |
| `spec_approved` | `spec_ref`, `size` (s, m, l), optional `touched_paths` (empty when omitted) | User |
| `task_ready` | none | Planner or user |
| `agent_started` | `family`, `workspace` (worktree, container, micro_vm, remote), `branch` | Workspace manager + adapter |
| `agent_needs_input` | `reason` | Adapter permission request, terminal heuristic |
| `agent_resumed` | none | User answer |
| `agent_finished` | none | Adapter. A claim only |
| `gate_result` | `gate`, `passed`, `evidence`, optional `advisory` (default false) | Gate runner |
| `factory_observed` | `machine`, `state` | Factory sidecar. The board places the card with `lane_for`. It does not set CI or merge approval. |
| `review_verdict` | `family`, `passed`, `head_sha` | Reviewer agent or human |
| `hunk_decision` | `path`, `hunk_id`, `action` (`accept`, `reject`, `comment`), optional `comment`, optional `agent_handoff` (`sent`, `mock`) | Human review of one diff hunk. The board records it and does not move the lane. `mock` means the comment is stored and no live agent session received it. |
| `qa_result` | `passed`, `evidence` | QA factory |
| `qa_started` | `run_id` | QA factory, written by `jarvisd` from adapter observations. The card stays in QA |
| `qa_passed` | `run_id`, `evidence` | QA factory, written by `jarvisd`. Empty evidence is rejected |
| `qa_return_to_build` | `run_id`, `evidence`, `reason` | QA factory, written by `jarvisd`. The card returns to Working |
| `pr_opened` | `number`, `url` | Git service |
| `ci_result` | `passed` | CI webhook |
| `merge_approved` | `by` | Human only |
| `merged` | `sha` | Git service |
| `deployed` | `env` | Deploy provider |
| `lesson_captured` | `lesson_id` | Lesson engine |
| `blocked` / `unblocked` | `reason` / none | Any subsystem |
| `dropped` | `reason` | User |
| `card_archived` | `reason` | User. Hides the card. The lane does not change |
| `card_restored` | none | User. Puts the card back on that same lane |

## Example

```json
{"id":"e57","seq":57,"ts_ms":60000000,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}
```

## Rules

1. Adapters never write events; `jarvisd` maps adapter output to events (ADR-010).
2. Events are never updated or deleted.
3. Unknown `type` values fail parsing with the line number; they are never skipped.
4. Model reasoning is never stored; decision summaries are.
5. The agent registry is its own append-only log. `jarvisd` replays it and is the only writer that turns a hire, a run, a permission request, or an unexpected exit into envelopes. Adapters do not append to either log.

## Board projection

The board is a pure projection of the log (`crates/jarvis-board`). `jarvisd` does not persist lanes. Startup, and `POST /v1/projects/{id}/import`, rebuild each project by reading every card in ascending card id and applying that card's events in ascending `seq` (`Board::apply_all`). A restart replays to the same board.

`seq` is per card. A gap is legal (`1` then `5`). Replay order is `seq`, not file order. `(card_id, seq)` is unique in the log; a batch that repeats a pair is rejected and stored in no part.

Two write paths disagree about rejected events:

| Path | On `Err(Rejection)` | After restart |
|---|---|---|
| `POST /v1/events` | `409` with the rejection name. The event is not appended. `last_seq` does not advance. | Replay does not list the rejection. A later accepted `seq` may leave a gap. |
| `POST /v1/projects/{id}/import` | The event is stored, then replay records the rejection on the board. | The same rejection is listed again. |

`POST /v1/events` applies on its own gate. The durable board is always the replay of what was appended.

### Acceptance order

For each event, in order:

1. `idea_captured` on a new card creates it in **Ideas** and sets `last_seq` to that event's `seq`. It does not look at any earlier `seq`. The title is the payload title.
2. `idea_captured` on a card that already exists is `DuplicateIdea`, including when the card is **Learned** or **Dropped**. The terminal check does not run. Title, lane, and `last_seq` stay.
3. Any other kind for an unknown card is `UnknownCard`. Nothing is created. An event whose `seq` is lower than the card's `idea_captured` is applied first on replay and is `UnknownCard`; it is not applied again after the idea.
4. If the card exists and `seq <= last_seq`, the result is `OutOfOrder { got, last }`. Because replay sorts by `seq` and stored seqs are unique, replay itself does not produce `OutOfOrder`. Arrival order on `POST /v1/events` does: a `seq` equal to or lower than the last **accepted** seq. A rejection does not advance `last_seq`.
5. **Learned** and **Dropped** reject every later event as `IllegalTransition`, except a duplicate idea (rule 2), `card_archived` when the card is not already archived, and `card_restored` when it is. `dropped` on **Learned** is rejected. `unblocked` on **Dropped** is rejected. After `card_restored`, the lane is still terminal, so the next event is rejected again unless it is another archive or a duplicate idea.
6. Otherwise the pair (kind, lane) below applies, or the result is `IllegalTransition { from, event }` and `last_seq` stays.

### Lane changes

| Kind | From | Effect |
|---|---|---|
| `spec_approved` | Ideas | Record `size`. Move to **Specced**. |
| `task_ready` | Specced | **Ready**. |
| `agent_started` | Ready, Working | Set author family, branch, and `agent_id`. A `worktree` workspace records its path; `container`, `micro_vm`, and `remote` clear it. Clear `gates_note`. Move to **Working** (already there is not a new visit). |
| `agent_needs_input` | Working, Review, QA | Remember that lane, record `reason`, move to **Needs you**. |
| `agent_resumed` | Needs you | Clear `needs_input`. Return to the lane that was left. If that memory is missing, return to **Working**. |
| `agent_finished` | Working | Clear `ci_passed`. Move to **In review**. A claim only. |
| `gate_result` passed, or `advisory: true` | Working, Review, QA, Ready to merge | Stay. `gate_failures` unchanged. Clear `gates_note`. |
| `gate_result` failed, `advisory` false | Working, Review, QA, Ready to merge | `gate_failures += 1`. Move to **Working**. The result is recorded. It does not mark any other gate passed. |
| `factory_observed` | any lane that is not Learned or Dropped | `lane_for(machine, state)` places the card. An unknown state is `IllegalTransition` and the card stays. This does not set `ci_passed`, `merge_approved_by`, or a gate pass. |
| `review_verdict` | In review | Author family equals reviewer family, including `other` with the same string: `SameFamilyReview`, stay. Else pass moves to **QA** and fail moves to **Working**. |
| `qa_result` | QA | Pass moves to **Ready to merge**. Fail moves to **Working**. |
| `merged` | Ready to merge | Requires `merge_approved_by`. Moves to **Merged**. |
| `deployed` | Merged | **Shipped**. |
| `lesson_captured` | Shipped | Append `lesson_id`. Move to **Learned**. |
| `dropped` | any lane that is not Learned or Dropped | **Dropped**. Other fields (including `needs_input`) stay. |

**Shipped** is not terminal: `dropped` from **Shipped** moves to **Dropped**, and a later event is then illegal.

### Flags, not lanes

These do not change the lane when they are accepted:

| Kind | From | Effect |
|---|---|---|
| `pr_opened` | Working, Review, QA, Ready to merge, Needs you | Record `url` on `pr`. |
| `ci_result` passed, or failed outside Ready to merge | Working, Review, QA, Ready to merge, Needs you | Record `ci_passed`. The card stays. A `false` recorded here is still `false` after a later move to Ready to merge. |
| `ci_result` failed | Ready to merge | Record `ci_passed: false`, clear `merge_approved_by`, move to **Working**. |
| `merge_approved` | Ready to merge | Only when `ci_passed` is exactly `true`. Record `by`. Missing or `false` is `CiNotGreen` and does not record `by`. |
| `lesson_captured` | any non-terminal lane except Shipped | Append `lesson_id`. Stay. |
| `blocked` | any non-terminal lane | Reason `no gates configured` sets `gates_note` and does not set `blocked`. Any other reason sets `blocked`. |
| `unblocked` | any non-terminal lane | Clear `blocked`. Does not clear `gates_note`. |

### Archive

`card_archived` and `card_restored` are flags, not a thirteenth lane. The board still has the twelve lanes.

| Kind | From | Effect |
|---|---|---|
| `card_archived` | any existing card that is not archived, including **Learned** and **Dropped** | Set `archived`. Record `reason`. The lane stays. The card leaves the lane column. |
| `card_restored` | an archived card | Clear `archived` and the reason. The lane stays. The card returns to that column. |

A second `card_archived`, a `card_restored` on a card that is not archived, and any other kind while the card is archived are `IllegalTransition`. `last_seq` does not advance. A duplicate `idea_captured` is still `DuplicateIdea`.

`GET /v1/projects/{id}/board` lists archived cards on `archive` in card id order. Each one still carries its lane. Replay of the log produces the same lanes and the same archive. The factory canvas reads the lane projection, so an archived card leaves its stage until restore. An archived card is not an open card for conflict risk.

`POST /v1/projects/{id}/commands` with `action` `archive` or `restore` is how the board records those events. `jarvisd` appends them. An empty archive reason is stored as `archived`.

`merged` with no `merge_approved_by` is `MergeWithoutApproval`. The card stays in **Ready to merge**.

`agent_needs_input` outside Working, Review, and QA is `IllegalTransition`. `agent_resumed` outside **Needs you** is `IllegalTransition`. `agent_finished` outside **Working** is `IllegalTransition`. `deployed` outside **Merged** is `IllegalTransition`.

Needs you is ordered longest current wait first. That wait is not part of the ETA. ETA is p50 and p80 of completed Working, Review, and QA visits for the card's size, and it is absent until each of those lanes has at least five completed visits.
