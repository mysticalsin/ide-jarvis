# The agent board: what already exists

You asked for a board that shows what is working, what needs you, what is in review, what is merged and the idea backlog, "the full thing". Five open-source projects already ship part of it. None ships the whole loop.

## What each one does (from source, 2026-12-06)

| Project | License | Board columns found in code | Data source for the columns | What is missing for Jarvis |
|---|---|---|---|---|
| **Orca** (`src/renderer/src/components/dashboard/board/AgentKanbanBoard.tsx`) | MIT | Needs You, Working, Done, Idle | Agent status snapshots per pane | No backlog or spec lanes, no review or QA or merge lanes, no gates |
| **Orchestrator.inc** (`frontend/src`, Go daemon) | Apache-2.0 | working, needs input, review, CI failed, ready to merge, merged, blocked, idle, done | Agent state plus its PR, CI checks and reviews | No ideas backlog, no spec stage, no two-family rule, no lessons, no ETA |
| **Kandev** | AGPL-3.0 | Full kanban plus pipeline views with gates and agent profiles | Tasks and workflow steps | AGPL, so reference only |
| **Vibe Kanban** | Apache-2.0 | Issue kanban, workspaces per issue | Issues | **Sunsetting** |
| **Your software factory** (`code/pilot.py`, README "Ticket states") | Private | wanted, ready, in-progress (research, plan, debate, execute, validate, QA), review, done, dropped; pilot states incl. awaiting-approval, parked, qa-blocked | Harness logs and gates | **A Swarm page, not a lane board.** `view/swarm.js` shows In flight, Blocked and Waiting figures, a stage strip, waiting-for-Tony oldest first, a 7-day agent timeline and checker tallies. Cards do not move across lanes, and you cannot act from it |

Real users ask for exactly this gap. From the Hacker News sample in PAIN_POINTS.md:

- "I kept forgetting which agent was working on which branch/worktree, which sessions were waiting for me, and which changes I still needed to review among the many chats I have open." ([2026-11-02](https://news.ycombinator.com/item?id=50343932))
- "I've been looking for a basic harness that uses a kanban board for durable agent handoff." ([2026-10-18](https://news.ycombinator.com/item?id=50137381))
- "It took me like 500k tokens to vibe a similar kanban board for OpenCode desktop (I took orca and herdr as references)." ([2026-11-08](https://news.ycombinator.com/item?id=50415125))

## The Jarvis Board

Twelve lanes, all derived from events. Humans move cards only in the first two lanes (capture an idea, approve a spec). After that a card moves because something happened: an agent started, a gate failed, a reviewer passed the head SHA, CI went green, you approved the merge.

| Lane | Enters when | Leaves when | Factory rule enforced |
|---|---|---|---|
| Ideas | `idea_captured` (typed, spoken, Slack, GitHub issue, replica-entrepreneur finding) | spec approved | none |
| Specced | `spec_approved` (OpenSpec change or Spec Kit spec, with size S/M/L) | `task_ready` | Chief of Staff lane decides auto, packet or Tony |
| Ready | `task_ready` | `agent_started` | none |
| Working | `agent_started`, or any failed gate, review or QA (`qa_return_to_build`) | `agent_finished` | Own branch, never main |
| Needs you | `agent_needs_input` from Working, Review or QA | `agent_resumed`, back to the lane it left | Sorted longest wait first |
| In review | `agent_finished` | `review_verdict` | **Reviewer family must differ from author family**, or the verdict is rejected |
| QA | review passed | `qa_result`, `qa_passed`, or `qa_return_to_build` | Real app, like a user; evidence pointer required |
| Ready to merge | QA passed | `merged` | **CI green and a human `merge_approved`**, or the merge is rejected |
| Merged | `merged` | `deployed` | none |
| Shipped | `deployed` | `lesson_captured` | none |
| Learned | `lesson_captured` | terminal | Lesson enters the candidate, active, encoded lifecycle |
| Dropped | `dropped` from any lane | terminal | Reason required |

Blocked and CI-failed are **flags on a card**, not lanes, so a blocked card stays where its work is.

Every card shows: agent and model, branch, workspace (worktree, container or microVM), time in lane, last message, gate failures, PR link, cost so far, and an ETA. Opening a card shows its live terminal, diff, gate evidence and event timeline.

**ETA rule:** p50 and p80 agent time to "Ready to merge", computed from this project's own lane history for tasks of the same size. With fewer than 5 samples per lane the card says "not enough history" instead of guessing. Time spent waiting on you is reported separately, so a slow approval never looks like a slow agent.

This state machine is implemented and tested in `scaffold/crates/jarvis-board` (7 tests, including the two-family rule, the merge gate and the ETA refusal).

## What to borrow

- **Orca** (MIT): the virtualised lane list, card layout, terminal-preview dialog and popout dashboard. Port the components into the Jarvis web client.
- **Orchestrator.inc** (Apache-2.0): how lanes derive from PR, CI and review state, and routing CI failures and review comments back to the worker that owns the branch.
- **Software factory**: the 14 declared state machines (imported via `factory/machines.json`), gates, Chief of Staff lanes and colours, `flow.do_first`, laws, and the Swarm page's figures and stage strip as the board header. Jarvis enforces the same rules in the board instead of in the harness alone.
- **Kandev** (AGPL): study the pipeline view and gate editing UX; write your own.
