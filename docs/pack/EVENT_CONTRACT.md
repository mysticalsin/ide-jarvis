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
| `review_verdict` | `family`, `passed`, `head_sha` | Reviewer agent or human |
| `qa_result` | `passed`, `evidence` | QA factory |
| `pr_opened` | `number`, `url` | Git service |
| `ci_result` | `passed` | CI webhook |
| `merge_approved` | `by` | Human only |
| `merged` | `sha` | Git service |
| `deployed` | `env` | Deploy provider |
| `lesson_captured` | `lesson_id` | Lesson engine |
| `blocked` / `unblocked` | `reason` / none | Any subsystem |
| `dropped` | `reason` | User |

## Example

```json
{"id":"e57","seq":57,"ts_ms":60000000,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}
```

## Rules

1. Adapters never write events; `jarvisd` maps adapter output to events (ADR-010).
2. Events are never updated or deleted.
3. Unknown `type` values fail parsing with the line number; they are never skipped.
4. Model reasoning is never stored; decision summaries are.
