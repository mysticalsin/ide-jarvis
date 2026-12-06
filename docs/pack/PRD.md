# PRD: Jarvis, the agentic IDE

| | |
|---|---|
| Owner | Tony (Chief of Staff, Innovation and AI, Americas) |
| Status | Draft v1 for decision, 2026-12-06 |
| Codename | Jarvis (see the trademark note in research/LICENSE_AUDIT.md before any public launch) |
| Evidence | `research/` folder: 38 repositories cloned and read, 1,089 real user comments ranked, licenses checked |
| Built so far | `scaffold/`: Rust event contract, board state machine, factory lane mapping (all 43 card states of your factory's machines), 11 passing tests, CLI replay |
| Companion specs | FACTORY_INTEGRATION.md, DESIGN_SYSTEM.md (incl. AstroCortex Universe and Brain), RUST_AND_SPEED.md |

## 0. Decisions this PRD needs from you

Four forks change what gets built. My recommendation is in bold. The rest of the PRD assumes it. Decision 3 was settled by you on 2026-12-06.

1. **License of Jarvis.** **Proprietary or Apache-2.0.** The alternative, AGPL, unlocks Macro's Firecracker code but blocks a closed commercial product. (research/LICENSE_AUDIT.md)
2. **Frontend framework.** **React, from T4 and Orca.** Macro is SolidJS. You cannot keep both component libraries, so Macro becomes the visual and interaction reference and T4/Orca supply the code.
3. **How much Rust, and when. Settled:** keep T3 and Macro's design; Rust wherever it measurably pays (daemon, PTYs, event log, diffs, search, workspaces, VM host, privacy router, local TTS), TypeScript for the UI, Python for the factory engine, Swift for WhisperKit. Each port is gated by a benchmark and byte-identical replay. RUST_AND_SPEED.md lays out the full multiplier stack; the largest gains come from avoided work and avoided human waits, which no language provides on its own.
4. **First users.** **You, then the Hybrid builders team, then Amaris clients.** Multi-tenancy is in the data model from the first migration, but the first release is single-org.

## 1. Introduction

Coding agents made writing code cheap. Coordinating them did not get cheaper. People now run three to ten agents at once across worktrees, terminals and chats, and they lose track of which agent is on which branch, what is waiting on them and what is safe to merge. Every tool on the market is still built around one conversation.

Jarvis is an IDE for running a fleet of coding agents the way your software factory already runs work: every change moves from idea to spec to build to independent review to QA to a human-approved merge, on evidence, and every run makes the system better. It keeps what people like about Cursor and T3 Code (a fast editor, agent chat, worktrees, a clean Mac-quality UI) and adds what is missing: one board for the whole fleet, a visual factory where each stage is a named agent, a sandbox or microVM per task, memory that learns, merge intelligence, and a voice.

**Assumptions made instead of asking**

- A1. Jarvis is proprietary or Apache-2.0 (decision 1).
- A2. Stack: Rust core (`jarvisd`, Tokio + Axum), React web client derived from T4, Tauri 2 desktop shell, T4's TypeScript server as a provider sidecar (decisions 2 and 3).
- A3. Primary platform: macOS on Apple silicon for the desktop; Linux servers for microVM workspaces; any modern browser for the web client.
- A4. Your `software-factory` repo is the source of rules. Jarvis reads its `gates.json`, `chief.json`, laws and lessons rather than reinventing them.
- A5. Models are reached through the user's own subscriptions (Claude Code, Codex logins) and BYO API keys. Jarvis resells nothing in v1.

## 2. Problem and evidence

From the Hacker News sample (research/PAIN_POINTS.md; one source, so treat shares as direction, not market size):

| Pain | Share of 1,089 comments |
|---|---|
| Running many agents in parallel is chaos | 24% |
| No visibility into what agents are doing (request) | 13% |
| Context loss between sessions | 12% |
| Quality drift and AI slop | 12% |
| Cost and usage limits | 11% |
| Destructive actions on the host | 10% |
| Babysitting permission prompts | 8% |
| Merge conflicts between agents | 5% |

"I've been running multiple Claude code sessions in parallel and found the bigger bottleneck eventually becomes coordination rather than compute or use limits." ([HN, 2026-11-28](https://news.ycombinator.com/item?id=50676519))

The open-source field (research/BOARD_LANDSCAPE.md, CAPABILITY_MATRIX.md) has pieces: Orca and Orchestrator.inc have agent boards, LoopForge has gated loops and replay-based self-improvement, OpenBot has governed computers, Macro has microVMs, your factory has the rules, 14 declared state machines and a Swarm overview page. Nobody combines them into one board you can act from.

## 3. Goals

- G1. You can see every agent across every project on one board, and answer "what needs me?" in under 5 seconds.
- G2. No card reaches Merged without passing gates, a review by a different model family, QA evidence, green CI and your approval. The board enforces it, not convention.
- G3. Time cards spend in "Needs you" drops by half within 8 weeks of daily use, measured from the event log.
- G4. First-pass gate rate (cards that pass all gates without rework) rises month over month, driven by lessons that are measured, not assumed.
- G5. The IDE feels native: interaction budgets in section 9 hold with 20 concurrent agents on a 32 GB Apple silicon Mac.

## 4. Non-goals (v1)

- Email, CRM, calendar, calls. Macro's breadth is out; only its linked-object model comes in, for dev objects. (Scope control.)
- Training or fine-tuning models (LlamaFactory, Unsloth). (Harness and prompts give faster returns; revisit in v3.)
- Selling tokens or model access. (A5.)
- Windows desktop. (Web client covers it; Tauri keeps the door open.)
- Media generation workflows. ComfyUI can be added later as a sidecar node pack. (GPL boundary, focus.)
- Replacing GitHub. Jarvis drives GitHub, GitLab and others through adapters.

## 5. Users and jobs

| Persona | Job to be done |
|---|---|
| **Fleet operator** (Tony) | Run 5 to 20 agents across several projects; spend time only on decisions that need a human |
| **Builder** (Hybrid builders, non-specialist devs) | Ship an app with agents without reading every line; understand what changed and whether it is safe |
| **Tech lead** | Keep quality up while throughput rises; review only what is risky |
| **Admin** (Amaris IT, client IT) | Control models, data egress, permissions and audit |

## 6. Product principles

1. **Events are the truth.** Every pixel on the board, timeline and canvas comes from an event in the log. No event, no state.
2. **Evidence over opinion.** An agent saying "done" moves nothing. Gate output, review verdicts on a head SHA and QA runs move cards.
3. **Fail closed.** Unknown input goes to the safest lane. Rejected events are kept and shown.
4. **Human on the loop.** Agents run; you decide at one-way doors (merge, deploy, data deletion, billing).
5. **Rust where it pays.** Measured, not ideological. rust-anything and fast-anything prove each port.
6. **Plug and play.** Agents, skills, MCP servers, workspace providers and QA modules install without touching core code.
7. **Calm interface.** T3's simplicity, Macro's density, keyboard first, no decoration that does not carry information.

## 7. Experience overview

**Layout (from T3/T4):** left rail with projects and threads, centre work area, right inspector. Every area is a dockable, splittable pane with saved layouts.

**Eight modes, one shortcut each (Cmd+1 to Cmd+8):**

| Mode | What you see |
|---|---|
| Code | Editor, agent chat, diff, terminal: Cursor-style, with agent activity shimmering in the file tree |
| Board | The 12-lane fleet board across all projects, filterable by project, agent, model, risk |
| Factory | The node canvas: each pipeline stage is a named agent; live state on every node |
| Control Room | Terminal wall: every agent's PTY, multi-machine, with "waiting for input" highlighted |
| Memory | Lessons, decisions, Hindsight banks, CodeGraph and the architecture map |
| Studio | Harness versions, evals, replays, rollouts; skills and design systems |
| Universe | AstroCortex-style 3D sky: repos as galaxies, files as stars, agents as comets moving to the files they touch; G replays the project's growth |
| Brain | The Universe folded by meaning: Hindsight banks as lobes, lessons as neurons lit by measured effect, recalls as sparks |

**Jarvis presence:** a small particle orb (clean-room rebuild of the jarvis2.0 look) sits in the title bar. It shows state (idle, listening, thinking, speaking, attention) and opens voice with push-to-talk (Fn or a chosen key) or a wake phrase where enabled.

**Command palette (Cmd+K):** every action is a command, so every command is reachable by keyboard and by voice.

## 8. Modules and functional requirements

Each module lists what is reused, the requirements (EARS), and its acceptance gate.

### M1. Code mode: editor and agent chat

Reuse: T4 web client (chat, files, PR and settings components), claude-code-filetree activity overlay idea, CodeMirror 6 or Monaco chosen by benchmark (US-024).

- FR-1.1 The system shall open any file in a project with syntax highlighting, LSP diagnostics, go-to-definition and find-references for TypeScript, Rust, Python, Go and Swift.
- FR-1.2 When an agent reads or writes a file, the system shall highlight that file in the tree within 500 ms and keep the highlight for 5 seconds.
- FR-1.3 When the user selects code and presses Cmd+I, the system shall open an inline edit prompt that sends the selection, file path and project rules to the chosen agent.
- FR-1.4 The system shall show every agent change as a reviewable multi-file diff with accept, reject and comment-to-agent per hunk.
- FR-1.5 Where a project has a design system imported (M12), the system shall inject its tokens and rules into every UI-touching agent prompt.
- FR-1.6 If the editor process stalls for more than 200 ms, then the system shall log a performance event with the stack sample.

Gate: open a 50k-line repo, edit with an agent inline, accept two hunks and reject one; budgets in section 9 hold.

### M2. Projects and GitHub fleet

Reuse: T4 GitHub integration, Armada's multi-repo missions (reference), Floorplan for maps.

- FR-2.1 The system shall let the user connect GitHub (OAuth app or PAT) and import any number of repositories into projects; a project can hold several repositories.
- FR-2.2 The system shall show, per repository, branches with ahead and behind counts, open PRs with CI and review state, and the agent (if any) that owns each branch.
- FR-2.3 When a repository is imported, the system shall index it with CodeGraph in the background and show progress.
- FR-2.4 Where GitLab, Bitbucket or Azure DevOps adapters are installed, the system shall offer the same functions through them.
- FR-2.5 If a GitHub token expires, then the system shall mark the project "reconnect needed" and pause agent pushes instead of failing silently.

Gate: import 3 repos into one project, see branches and PRs, CodeGraph index completes.

### M3. Jarvis Board (fleet board)

Reuse: `scaffold/crates/jarvis-board` (built), the factory's 14 declared state machines imported through `factory/machines.json` (FACTORY_INTEGRATION.md), the factory's Swarm view (figures, stage strip, waiting-for-Tony list, 7-day agent timeline, checker) as the board header, `chief.colour()` for card colour and `flow.do_first()` for a "Do first" strip, Orca's board components (MIT), Orchestrator.inc lane derivation and CI routing (Apache-2.0). Full lane table in research/BOARD_LANDSCAPE.md.

- FR-3.1 The system shall show twelve lanes: Ideas, Specced, Ready, Working, Needs you, In review, QA, Ready to merge, Merged, Shipped, Learned, Dropped.
- FR-3.2 The system shall move cards only in response to events, except capturing an idea and approving a spec, which humans do directly.
- FR-3.3 When an agent asks for input or permission, the system shall move its card to "Needs you" within 1 second, show the exact question, and sort the lane by wait time, longest first.
- FR-3.4 If a review verdict comes from the same model family as the card's author, then the system shall reject the event, keep the card in review and record the rejection.
- FR-3.5 If a merge is attempted without green CI and a human merge approval, then the system shall reject it and record the rejection.
- FR-3.6 When any gate, review or QA fails, the system shall return the card to Working and increment its failure count.
- FR-3.7 The system shall show on each card: title, project, agent and model, branch, workspace type, time in lane, last agent message, gate failures, PR link, cost so far and ETA.
- FR-3.8 While fewer than 5 completed visits exist for a lane and task size, the system shall show "not enough history" instead of an ETA.
- FR-3.9 When the user opens a card, the system shall show its live terminal, current diff, gate evidence and event timeline in the inspector.
- FR-3.10 The system shall let the user answer a "Needs you" card inline (approve, deny, reply) without leaving the board, and batch-approve selected cards of the same request type.
- FR-3.11 Where the Chief of Staff lane for a card is "auto", the system shall apply the factory's auto-approval policy to reversible requests and log each auto-approval.
- FR-3.12 The system shall show Blocked and CI failed as card flags, not lanes.

Gate: two agents on two cards; one asks permission, one finishes; the board shows the right lanes within 1 s; a same-family review is rejected; an unapproved merge is rejected.

### M4. Agent runtime, adapters and registry

Reuse: T4 provider layer (Claude Code, Codex, OpenCode, Cursor, ACP, Pi, Kiro), ACP Rust schema crate 1.22.0, OpenBot framework adapters (reference), Orchestrator.inc worker model.

- FR-4.1 The system shall run agents through adapters that implement one contract: start, send, interrupt, resume, stop, and a stream of normalised events (AGENT_RUNTIME in ARCHITECTURE_DECISIONS.md).
- FR-4.2 The system shall ship adapters for: any ACP agent, Claude Code, Codex CLI, OpenCode, Gemini CLI, Cursor CLI, and a generic CLI adapter driven by a manifest.
- FR-4.3 The system shall keep an agent registry where the user "hires" an agent: name, role, avatar, runtime, model and fallback, harness version, skills, MCP tools, workspace type, permissions, budget per task and per day.
- FR-4.4 When an agent emits a permission request, the system shall emit `agent_needs_input` with the request text and a typed request kind (file write outside workspace, command, network, secret).
- FR-4.5 The system shall record, on every run, the exact harness version, model id, adapter version and workspace snapshot id.
- FR-4.6 If an agent process exits unexpectedly, then the system shall emit `blocked` with the exit code and last 200 lines of output, and offer restart in the same workspace.
- FR-4.7 When an authorised agent delegates to another agent, the system shall create a child run linked by `parent_run_id` and show it on the canvas and board.

Gate: run Claude Code and Codex on two cards in parallel; both stream; one crash is detected and restarted.

### M5. Factory canvas (ComfyUI-style, live)

Reuse: ComfyUI interaction model (reference only, GPL), LoopForge LOOP semantics (Agent, Script, Human-gate nodes), software-factory 12-stage pipeline and seven-agent chain as starter templates, React Flow (`@xyflow/react`, MIT) as the canvas library.

This is the "every piece of the factory has a separate agent" view you asked for.

- FR-5.1 The system shall provide a node canvas with node types: Agent, Script, Gate, Human approval, Review (other family), QA, Merge, Condition, Loop, Parallel, Join, Subflow, Memory read, Memory write, Lesson capture.
- FR-5.2 The system shall let the user drag an agent from the registry onto the canvas, name it, and set its role prompt, model, skills and tools on the node.
- FR-5.3 While a workflow runs, the system shall show each node's live state (idle, running, waiting, passed, failed, skipped), elapsed time, tokens and cost, updated from events.
- FR-5.4 The system shall save every workflow as versioned JSON in the project repo (`.jarvis/workflows/*.json`) and load it back without loss.
- FR-5.5 The system shall ship templates: "Software factory 12-stage", "Seven-agent chain", "Bug fix loop", "Spec to PR (OpenSpec)", "Spec to PR (Spec Kit)".
- FR-5.6 If a workflow has a cycle without a Loop node or a Gate without a failure edge, then the system shall refuse to run it and point to the node.
- FR-5.7 When a node fails, the system shall let the user retry that node, rerun from it, or send work back to any earlier node.
- FR-5.8 The system shall offer a node library search (type to add), group nodes into subflows, and copy and paste between workflows.

Gate: run the 12-stage template on a real ticket; watch nodes light up; force a QA failure and see work return to the build node.

### M6. Control Room: terminals

Reuse: xterm.js (front), Rust `portable-pty` or a PTY crate in `jarvisd` (back), MXterm concepts (UX reference), Orca and Emdash SSH workspaces (reference), tmux-style persistence.

- FR-6.1 The system shall run every terminal through `jarvisd`, which owns the PTY so sessions survive closing the UI.
- FR-6.2 The system shall show any number of terminals in split panes and a "wall" grid, each labelled with project, card, agent and owner (human or agent).
- FR-6.3 When terminal output matches a waiting-for-input pattern (prompt, y/n question, password request) or produces no output for a configurable time while the process is alive, the system shall flag the terminal and emit `agent_needs_input` for agent-owned sessions.
- FR-6.4 The system shall track per session: PID tree, cwd, last command, exit codes, listening ports, CPU and memory.
- FR-6.5 The system shall connect to remote machines over SSH and to workspace VMs, and show them in the same wall.
- FR-6.6 The system shall keep searchable scrollback per session for 7 days by default.
- FR-6.7 If two sessions try to bind the same port, then the system shall show the conflict on both and suggest the next free port.
- FR-6.8 The system shall never give a remote or untrusted agent a shell on the host; agent terminals run inside the card's workspace.

Gate: 20 terminals live, UI closed and reopened, all sessions intact; a waiting prompt is flagged within 2 s.

### M7. Workspaces and virtual machines

Reuse: OpenBot supervisor contract (ensure, stop, reset, list) and gVisor option; Macro's Firecracker design (reference only); Firecracker (Apache-2.0); Apple Virtualization framework on macOS; Orca's "cloud VM per worktree" idea; Daytona or E2B as optional providers.

- FR-7.1 The system shall give each card one workspace from a provider chosen per project: git worktree (default, local), container (Docker, optional gVisor), Firecracker microVM (Linux host), Apple Virtualization Linux VM (local Mac), remote SSH host, or a third-party provider plugin.
- FR-7.2 When a card enters Working, the system shall provision its workspace, clone or attach the repo at the recorded base commit, create the branch `jarvis/<card-id>-<slug>`, and emit `agent_started` with the workspace id.
- FR-7.3 Where the provider supports snapshots, the system shall restore new microVMs from a golden snapshot per project so a workspace is ready in under 5 seconds (target, to be measured).
- FR-7.4 The system shall apply a network egress policy per workspace: allowlist by default, with model gateway, package registries and the git host allowed.
- FR-7.5 The system shall inject only the secrets a card's manifest names, scoped to that workspace, never the user's full environment.
- FR-7.6 When a card reaches Merged or Dropped, the system shall archive logs and artifacts and destroy the workspace after a retention period (default 24 h).
- FR-7.7 If a workspace exceeds its CPU, memory or time budget, then the system shall pause the agent, emit `blocked` with the budget that was hit, and wait for a human.
- FR-7.8 The user shall be able to open any workspace's terminal, files and running app preview from the card.

Gate: one card in a worktree, one in a container, one in a microVM on a Linux host; each has isolated files, network policy and secrets.

### M8. Git and merge intelligence

Reuse: Orchestrator.inc CI and review routing, Armada merge queue (reference), software-factory laws (`merge_ready_needs_two_families`, `merge_needs_fresh_vera`), CodeGraph for ownership.

- FR-8.1 When a card is about to start, the system shall predict file-level overlap with all open cards from the spec's touched-paths list and CodeGraph callers, and warn if overlap exceeds the project threshold.
- FR-8.2 The system shall let a card claim files or modules; a second card that needs a claimed path waits or is sequenced after the first.
- FR-8.3 The system shall run a merge queue per repository: rebase on the target, rerun required gates, merge in order.
- FR-8.4 When two or more cards depend on each other or span repositories, the system shall build an integration branch, run the combined test suite, and gate the group as one release bundle with a rollback plan.
- FR-8.5 When CI fails or a reviewer comments on a PR, the system shall route the failure or comment to the agent that owns the branch as a new turn.
- FR-8.6 If a rebase produces conflicts, then the system shall assign the conflict to the owning agent with both diffs and the base, and move the card back to Working.
- FR-8.7 The system shall record merge evidence: head SHA, gates passed, reviewer family, QA run, approver, time.

Gate: three agents change overlapping code; Jarvis sequences two, resolves a controlled conflict through the owner, merges all three through the queue.

### M9. QA factory

Reuse: `software-factory/gates.json` (format compatibility), Dagger for reproducible pipelines, Playwright for browser tests, fast-anything `check --max-slowdown` as a perf gate, factory security siege, Tracely for trace-based regression.

- FR-9.1 The system shall read a project's `gates.json` and run each gate as an isolated step with its own logs, exit code and evidence file.
- FR-9.2 The system shall support stages: lint, typecheck, unit, integration, API contract, migration, browser E2E, visual regression, accessibility, security, performance, independent review, smoke after deploy.
- FR-9.3 The system shall never record a gate as passed without a command exit code of 0 and a stored evidence artifact.
- FR-9.4 When a gate fails, the system shall classify the failure (product code, test, flaky, environment, infrastructure) and route it: product code and test to the owning agent, flaky to the flake tracker, environment and infrastructure to a human.
- FR-9.5 The system shall detect flaky tests by rerunning failures up to 2 times and marking tests that pass on rerun.
- FR-9.6 The system shall map each acceptance criterion (AC-n) to at least one test and show uncovered criteria on the card.

Gate: inject a known defect; the factory catches it, routes it to the right agent, verifies the fix and passes regression.

### M10. Memory and knowledge

Reuse: Hindsight (retain, recall, reflect; MCP), CodeGraph, Floorplan maps, software-factory lesson lifecycle and `learn.py`, TencentDB Agent Memory governance ideas (memory hub as a human control panel).

- FR-10.1 The system shall keep Hindsight memory banks per user, per project and per agent role, and give each agent read access only to the banks its registry entry names.
- FR-10.2 When a card reaches Learned, the system shall retain a summary of what was done, what failed and why, linked to the card's events.
- FR-10.3 The system shall store lessons with: id, source run, scope (project, repo, language, path), root cause, evidence, corrective action, status (candidate, active, encoded, retracted), confidence, version, date.
- FR-10.4 When an agent starts a card, the system shall retrieve at most N lessons (default 5) ranked by scope match and measured effectiveness, never all lessons.
- FR-10.5 The system shall measure each active lesson's effect (does the failure it warns about still happen when it is in the prompt) and retire lessons with no measurable effect after the configured window.
- FR-10.6 The system shall show a Memory hub where the user can read, edit, approve, retract and export any memory or lesson.
- FR-10.7 The system shall render a Floorplan-style architecture map from CodeGraph data, zoomable from system to file, highlighting what the current card touches.

Gate: a lesson from one card measurably prevents the same failure on a later card; a useless lesson is retired.

### M11. Harness Studio and evolution

Reuse: software-factory harness (67 modules), LoopForge RSI workbench (monitor, optimize with replay, gray rollout, publish or roll back), Tracely (failing trace becomes a frozen regression case).

- FR-11.1 The system shall version every harness (instructions, model routing, context policy, memory policy, skills, tools, permissions, loop budgets, stop conditions) as a file in a harness repo with semantic versions.
- FR-11.2 The system shall show a diff between any two harness versions.
- FR-11.3 When a run fails, the system shall offer to freeze it as a regression case: input, tool calls and model responses recorded so replay costs no model calls.
- FR-11.4 The system shall keep a frozen evaluation set per project that agents cannot edit.
- FR-11.5 When a candidate harness is proposed, the system shall replay it against the frozen set, compare pass rate, cost, tokens and duration with the current version, and show the result.
- FR-11.6 Where a candidate passes replay, the system shall allow a gray rollout to a chosen share of new cards (default 50%) and compare live metrics.
- FR-11.7 If any agent tries to change the production harness directly, then the system shall reject the change and record it.
- FR-11.8 The system shall promote or roll back a harness only with a human approval, recorded with the evidence.

Gate: a harness change improves the frozen suite without regressing mandatory cases, rolls out to 50%, and is promoted.

### M12. Skills, design systems and plugins

Reuse: Claude skill format (SKILL.md folders), your skills library, replica-skill pack, MCP servers, DESIGN.md pattern, OpenBot plugin docs (reference).

- FR-12.1 The system shall import skills from a folder, a git URL or a zip, in SKILL.md format, and show them in a skills library per user and per project.
- FR-12.2 The system shall import a design system from tokens (JSON, CSS variables, Tailwind config) or a DESIGN.md, and expose it to agents and the UI preview.
- FR-12.3 The system shall install MCP servers from a manifest with declared permissions, run a health check, and show logs.
- FR-12.4 Every plugin shall have a manifest: id, version, compatibility, permissions, config schema, secrets needed, health check, install and remove hooks.
- FR-12.5 If a plugin asks for a privileged capability (shell on host, network to any host, secrets), then the system shall require explicit admin approval before enabling it.
- FR-12.6 The system shall keep the marketplace (discovery) separate from the runtime registry (what is installed and approved).

Gate: install and remove an MCP server and a skill pack through the UI with no core code change.

### M13. Model gateway and privacy

Reuse: vllm-project/semantic-router, zds-privacy-router (yours), software-factory model tiers.

- FR-13.1 The system shall route every model call that Jarvis controls through the gateway, applying the tier policy (small for research, frontier for plan and escalation, mid for build).
- FR-13.2 Where the privacy router is enabled, the system shall replace PII, secrets and client identifiers with synthetic values before the prompt leaves the machine and restore them in the response.
- FR-13.3 The system shall track tokens and cost per call, card, agent, project and day, and show them live.
- FR-13.4 If a budget is reached, then the system shall stop new calls for that scope and move affected cards to Needs you with the budget named.
- FR-13.5 The system shall support subscription logins (Claude Code, Codex) for CLI agents and BYO API keys for direct calls, stored in the OS keychain.

Gate: a prompt containing a fake client name and API key leaves the machine scrubbed (verified at the gateway log) and the reply comes back restored.

### M14. Voice: the Jarvis presence

Reuse: jarvis2.0 look (clean-room), WhisperKit (local STT on Mac), Kokoro (local TTS), and cloud options verified on 2026-12-06: OpenAI `gpt-realtime-2` and `gpt-realtime-whisper`, Gemini 3.8 Live (Sep 2026), ElevenLabs ElevenAgents (WebSocket `wss://api.elevenlabs.io/v1/convai/conversation`). **Do not target `gemini-live-2.5-flash-native-audio`: Google lists its discontinuation for 2026-12-13.**

- FR-14.1 The system shall offer three voice pipelines, chosen in settings: Local (WhisperKit STT, Jarvis's text model, Kokoro TTS; no audio leaves the Mac), Cascade cloud (cloud STT, text model, ElevenLabs TTS), Speech-to-speech (gpt-realtime-2, Gemini 3.8 Live or ElevenAgents).
- FR-14.2 The system shall map spoken requests to the same commands as the palette, so voice can do anything the keyboard can.
- FR-14.3 When a card enters Needs you and voice notifications are on, the system shall say which card, which agent and what it is asking, in one sentence.
- FR-14.4 If a voice command maps to a one-way door (merge, deploy, delete), then the system shall read back the action and require an explicit spoken or clicked confirmation.
- FR-14.5 The system shall support barge-in: speaking while Jarvis talks stops playback within 300 ms.
- FR-14.6 The system shall show a live transcript of every voice exchange in the activity log.
- FR-14.7 While the Local pipeline is selected, the system shall make no network call for audio.

Gate: "Jarvis, what needs me?" lists Needs-you cards; "approve the docker request on PTY pool" approves after confirmation; Local mode makes no audio network calls (checked with a proxy log).

### M15. Observability and mission control

Reuse: OpenTelemetry, Tracely trace model (agent, turn, step as first-class columns), factory status pages and retro tokens.

- FR-15.1 The system shall emit every event in EVENT_CONTRACT.md and export traces and metrics over OTLP.
- FR-15.2 The system shall provide synchronised views: fleet overview, project command centre, agent timeline, workflow canvas, execution waterfall, terminal wall, branch graph, diff inspector, QA dashboard, harness experiments, resource view, deployments.
- FR-15.3 When the user clicks any item in any view, the system shall navigate to the underlying event, tool call, terminal line, diff, test result or artifact.
- FR-15.4 The system shall record observable actions and decision summaries, never hidden model reasoning.
- FR-15.5 The system shall replay any card's history from its events.

### M16. Linked workspace (Macro-inspired)

- FR-16.1 The system shall link objects bidirectionally: idea, spec, card, run, PR, commit, lesson, doc, chat thread, decision.
- FR-16.2 The system shall let the user @-mention any object in chat, specs and docs, and show backlinks on every object.
- FR-16.3 The system shall store project docs (Markdown) and decisions (ADR format) in the repo, editable in Jarvis.

### M17. Autopilot and autonomy levels

- FR-17.1 The system shall support four autonomy levels per project: Manual, Assisted, Supervised (default), Policy-autonomous.
- FR-17.2 While a project is Policy-autonomous, the system shall still stop at the factory's "tony" lane kinds (merge, deploy, release, data deletion) and words (billing, refund, force-push...).
- FR-17.3 The user shall be able to pause, inspect, cancel, resume or override any run at any time, and the action shall take effect within 2 seconds.

### M18. Security and enterprise

- FR-18.1 The system shall isolate organisations at the data layer (every row carries `org_id`; queries are scoped by policy).
- FR-18.2 The system shall enforce role-based access (owner, admin, member, viewer) and per-agent permissions; agents never inherit the human's full permissions.
- FR-18.3 The system shall keep an append-only audit log of every approval, merge, deploy, secret access, permission change and plugin install.
- FR-18.4 The system shall run the factory's guard policy on every agent tool call: block check-config edits, `--no-verify`, force-push, pushes to main, destructive commands outside the workspace.
- FR-18.5 If an organisation-B record is requested by an organisation-A user, then the system shall return 404.
- FR-18.6 The system shall scan dependencies and container images in the QA factory and block on critical findings by default.

### M20. Universe and Brain views

Reuse: AstroCortex's concept (notes as stars, folders as galaxies, fold to brain, G to replay growth), applied to code, agents and memory; three.js; CodeGraph edges; Hindsight banks; factory lessons. Full spec in DESIGN_SYSTEM.md.

- FR-20.1 The system shall render each project as a 3D universe where repositories are galaxies, folders are clusters and files are stars sized by lines and lit by recent churn.
- FR-20.2 When an agent reads or writes a file, the system shall move that agent's comet to the file's star within 500 ms of the event.
- FR-20.3 When two open cards are predicted to touch the same files, the system shall highlight the overlapping stars before either agent starts.
- FR-20.4 When the user presses G, the system shall replay the project's growth from git history and the event log.
- FR-20.5 When the user switches to Brain mode, the system shall regroup the stars by memory bank and link, showing lessons lit by their measured effect.
- FR-20.6 The system shall never animate a comet without an activity event behind it.
- FR-20.7 Where `prefers-reduced-motion` is set, the system shall show both views without animation and offer an equivalent list view.

Gate: 10,000 stars at 60 fps on an M-series Mac (benchmark in repo); agent comets match the event log during a live run.

### M19. Mobile companion (later stage)

- FR-19.1 The system shall offer a phone view of the board, Needs-you answers, approvals and voice, paired by QR to the user's daemon (pattern from Orchestrator.inc).

## 9. Non-functional requirements

Targets to verify with benchmarks in Stage 1; none of these numbers are measured yet.

| Area | Target |
|---|---|
| Desktop cold start to interactive | < 1.5 s on M-series |
| Keystroke to paint in editor | < 16 ms p95 |
| Event to board update | < 250 ms p95, local daemon |
| Needs-you detection | < 1 s from agent event, < 2 s from terminal heuristic |
| Concurrent agents | 20 on a 32 GB Mac with the UI staying within budgets |
| Terminal throughput | 50 MB/s output on one pane without UI freeze |
| Daemon memory | < 300 MB idle with 20 sessions (excluding agents) |
| Crash safety | Daemon restart loses no events; runs resume or show as blocked |
| Offline | Board, editor, terminals and Local voice work with no internet |
| Universe and Brain views | 60 fps at 10,000 stars on an M-series Mac |
| Accessibility | WCAG 2.2 AA for the web client |
| Privacy | Local mode: no prompt or audio leaves the machine unless a model call is made, and that call passes the privacy router |

## 10. Architecture summary

Details and alternatives in ARCHITECTURE_DECISIONS.md.

```mermaid
flowchart LR
  subgraph Clients
    D[Tauri 2 Mac app] --- W[Web client, React, from T4]
    M[Phone view]
  end
  W -->|WebSocket + HTTP| J
  M --> J
  subgraph jarvisd [jarvisd, Rust core]
    J[API gateway] --> EV[(Event log, SQLite local / Postgres team)]
    J --> PTY[PTY manager]
    J --> WS[Workspace manager]
    J --> BRD[Board projection]
    J --> GIT[Git + merge queue]
    J --> QA[Gate runner]
    J --> HAR[Harness registry]
  end
  J --> SF[Software factory sidecar, Python: chief, flow, apps, gates, laws, evolve]
  J --> SC[T4 provider sidecar, TypeScript]
  SC --> AG[Claude Code, Codex, OpenCode, Gemini CLI, ACP agents]
  WS --> P1[Worktree] & P2[Container, gVisor] & P3[Firecracker microVM] & P4[Apple VM] & P5[SSH host]
  J --> MG[Model gateway: privacy router then semantic router]
  J --> HS[Hindsight]
  J --> CG[CodeGraph]
  QA --> DG[Dagger, Playwright, fast-anything]
  J --> OT[OpenTelemetry]
```

## 11. Data model (summary)

Org, User, Project, Repository, RepoDependency, Card (idea, spec, task), Mission, Agent, AgentVersion, Harness, HarnessVersion, Workflow, WorkflowVersion, Run, Event, TerminalSession, Workspace, Branch, PullRequest, MergeOperation, Gate, GateRun, TestCase, Lesson, Memory link, Artifact, Plugin, SecretRef, EvalSet, Experiment, Deployment, AuditEntry. Every table carries `org_id`. The event log is append-only; everything else that shows state is a projection that can be rebuilt from it.

## 12. Success metrics

| Metric | How it is read | Target |
|---|---|---|
| Time to answer "what needs me?" | Usability test, 5 users | < 5 s |
| Median time in Needs you | Event log | -50% after 8 weeks |
| First-pass gate rate | Cards passing all gates with 0 failures / cards finished | Up every month |
| Escaped defects | Bugs found after Merged that QA should have caught | Down every month |
| Rejected events | Same-family reviews, unapproved merges caught by the board | Visible; trend down as agents learn |
| ETA calibration | Share of cards finishing before their p80 | 75% to 85% |
| Lesson effectiveness | Share of active lessons with measured effect | > 50%; others retired |
| Weekly active fleet | Agents run per week per user | Grows; it is the adoption signal |

## 13. Roadmap and stage gates

Effort ranges are rough planning numbers for a small team plus agents, not measurements.

| Stage | Delivers | Acceptance gate | Rough effort |
|---|---|---|---|
| 0. Audit | Repo audit, licenses, pain points, board contract (done) | This pack | Done |
| 1. Foundation slice | `jarvisd` with event log, PTY, worktrees, board API; T4 client with Board mode; Claude Code and Codex adapters | Two agents in two worktrees, real terminals, the board moves on real events, rejections shown | 4 to 6 weeks |
| 2. Factory | Canvas with live state, 12-stage template, gates.json runner, two-family review, merge approval, Needs-you actions | One ticket runs the full template end to end; a QA failure returns work to build | 6 to 8 weeks |
| 3. Git and integration | Conflict prediction, file claims, merge queue, CI and review routing, multi-repo bundles | Three overlapping agents merged safely through the queue | 4 to 6 weeks |
| 4. Workspaces and VMs | Container plus gVisor, Firecracker on Linux, Apple VM locally, egress and secrets | Same card runs in each provider with isolation proven by tests | 6 to 10 weeks |
| 5. Memory and harness evolution | Hindsight banks, lessons with effect measurement, frozen evals, replay, gray rollout | A harness change proven on frozen evals and promoted | 6 to 8 weeks |
| 6. Voice and Control Room polish | Three voice pipelines, terminal wall, mobile view | Voice gate in M14 passes | 4 to 6 weeks |
| 7. Enterprise | Multi-org, RBAC, audit, SSO, plugin approval, load tests | Production-like workload with tenant isolation tests green | 6 to 8 weeks |

## 14. User stories: Stage 1 foundation slice (build-ready)

Stories are in execution order. Quality gate for Rust stories: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`. For web stories: `pnpm typecheck && pnpm test` in the client package. Stage 2 onward are written as epics in section 15 and get detailed stories when Stage 1 passes its gate.

### US-001: Freeze the event contract
**As a** Jarvis developer **I want** one event schema shared by all subsystems **so that** every view is a projection of the same log.
**Acceptance Criteria:**
- [ ] `crates/jarvis-events` defines `Envelope`, `Correlation`, `EventKind` as in EVENT_CONTRACT.md (exists in scaffold)
- [ ] Given a JSONL file with one malformed line on line 2, When `parse_jsonl` runs, Then it returns an error starting with "line 2"
- [ ] A JSON Schema file is generated to `schema/events.schema.json` from the Rust types and committed
- [ ] Quality gate passes

### US-002: Enforce board lane rules
**As a** fleet operator **I want** cards to move only on valid events **so that** the board never shows unearned progress.
**Acceptance Criteria:**
- [ ] `crates/jarvis-board` implements the lane table in research/BOARD_LANDSCAPE.md (exists in scaffold)
- [ ] Given a review verdict from the author's model family, When applied, Then the result is `Rejection::SameFamilyReview` and the card stays In review
- [ ] Given a card in Ready to merge with no CI result, When `merge_approved` arrives, Then the result is `Rejection::CiNotGreen`
- [ ] Given fewer than 5 completed visits per lane, When ETA is requested, Then it returns `None`
- [ ] Given `factory/machines.json` exported from the factory, When `every_card_state_in_the_factory_has_a_lane` runs, Then all ROADMAP, EXECUTION, AUTOPILOT, SHIP and PROPOSAL states map to a lane (exists in scaffold)
- [ ] Quality gate passes

### US-003: Persist events in an append-only log
**As a** fleet operator **I want** events stored durably **so that** a daemon restart loses nothing.
**Acceptance Criteria:**
- [ ] New crate `jarvis-store` writes events to SQLite table `events(id TEXT PK, org_id, project_id, card_id, seq INTEGER, ts_ms INTEGER, kind TEXT, body JSON)` with a unique index on `(card_id, seq)`
- [ ] Given an event with an existing `(card_id, seq)`, When inserted, Then the insert fails with a duplicate error and the stored event is unchanged
- [ ] Given 10,000 events written then the process killed with SIGKILL, When reopened, Then all committed events read back in seq order
- [ ] There is no update or delete API on the events table
- [ ] Quality gate passes

### US-004: Start the daemon with health and version endpoints
**As a** client developer **I want** `jarvisd` reachable on localhost **so that** the UI has one backend.
**Acceptance Criteria:**
- [ ] New binary crate `jarvisd` (Tokio + Axum) binds `127.0.0.1:7341` by default; `--port` overrides
- [ ] Given the daemon is running, When `GET /v1/health` is called, Then it returns 200 with `{"status":"ok","version":"<crate version>"}`
- [ ] Given the port is taken, When the daemon starts, Then it exits with code 2 and prints `port 7341 in use`
- [ ] Quality gate passes

### US-005: Accept and stream events over the API
**As a** subsystem **I want** to post events and subscribe to them **so that** the board updates live.
**Acceptance Criteria:**
- [ ] `POST /v1/events` validates against the schema, stores via `jarvis-store`, applies to the board, returns 201 or 409 with the `Rejection`
- [ ] `GET /v1/events/stream` (WebSocket) pushes each stored event and each rejection to subscribers
- [ ] Given a subscriber connected, When an event is posted, Then the subscriber receives it within 250 ms (measured in an integration test, 100 events, p95)
- [ ] Given an event for `org_id` B posted with an org-A token, When processed, Then it returns 404
- [ ] Quality gate passes

### US-006: Serve the board projection
**As a** client **I want** the current board as JSON **so that** I can render lanes.
**Acceptance Criteria:**
- [ ] `GET /v1/projects/{id}/board` returns lanes in the order of FR-3.1 with cards and ETA fields
- [ ] Given the daemon restarts, When the board is requested, Then it equals the board before restart (rebuilt from the event log)
- [ ] Given the sample log `scaffold/examples/events.jsonl` imported, When the board is requested, Then `pty-pool` is in `needs_you` and one rejection `SameFamilyReview` is listed
- [ ] Quality gate passes

### US-007: Create a git worktree per card
**As a** fleet operator **I want** every card to get its own worktree and branch **so that** agents never overwrite each other.
**Acceptance Criteria:**
- [ ] New crate `jarvis-workspace` with trait `WorkspaceProvider { ensure, stop, reset, destroy, list }` (OpenBot supervisor shape) and a `WorktreeProvider` implementation
- [ ] Given card `c42` with slug `fix-login` on repo R at base commit B, When `ensure` runs, Then a worktree exists at `<data>/worktrees/R/c42` on branch `jarvis/c42-fix-login` whose parent commit is B
- [ ] Given `ensure` runs twice, Then the second call returns the same workspace without error
- [ ] Given the branch name already exists on the remote, When `ensure` runs, Then it appends `-2` and records the final name
- [ ] Quality gate passes

### US-008: Own PTY sessions in the daemon
**As a** fleet operator **I want** terminals to live in the daemon **so that** they survive closing the UI.
**Acceptance Criteria:**
- [ ] New crate `jarvis-pty` spawns a PTY in a given cwd with given env, exposes resize, write and an output stream; sessions keyed by id
- [ ] `GET /v1/terminals/{id}/attach` (WebSocket) streams output and accepts input
- [ ] Given a session running `yes | head -c 50000000`, When attached, Then all 50 MB arrive and the daemon stays under 300 MB RSS
- [ ] Given the client disconnects and reconnects, When reattached, Then the last 10,000 lines of scrollback are replayed
- [ ] Quality gate passes

### US-009: Detect a terminal waiting for input
**As a** fleet operator **I want** stalled prompts flagged **so that** I see them without watching terminals.
**Acceptance Criteria:**
- [ ] Given output ending with a line matching `(?i)(\[y/n\]|\(y/n\)|password:|continue\?|press enter)`, When 500 ms pass with no new output, Then the session emits `agent_needs_input` with that line as reason (agent-owned sessions only)
- [ ] Given a human-owned session, When the same output appears, Then only a UI flag is set and no board event is emitted
- [ ] Given new output after the flag, Then the flag clears and `agent_resumed` is emitted for agent-owned sessions
- [ ] Quality gate passes

### US-010: Run T4's provider layer as a sidecar
**As a** Jarvis developer **I want** T4's agent providers reachable from `jarvisd` **so that** Claude Code and Codex work on day one.
**Acceptance Criteria:**
- [ ] The T4 server runs as a child process of `jarvisd`, started and supervised by it, with its home in `<data>/t4`
- [ ] A bridge maps T4 session events to Jarvis events: start → `agent_started`, approval request → `agent_needs_input`, turn complete → `agent_finished`, process exit ≠ 0 → `blocked`
- [ ] Given the sidecar crashes, When `jarvisd` detects it, Then it restarts it within 5 s and emits `blocked` on affected cards
- [ ] Integration test with a fake provider script covers each mapping
- [ ] Quality gate passes

### US-011: Start Claude Code on a card
**As a** fleet operator **I want** to start Claude Code on a Ready card **so that** it works in that card's worktree.
**Acceptance Criteria:**
- [ ] `POST /v1/cards/{id}/start {agent_id}` ensures the worktree (US-007), opens a PTY (US-008) and starts Claude Code through the sidecar (US-010)
- [ ] Given a card not in Ready, When start is called, Then it returns 409 with the current lane
- [ ] Given Claude Code is not installed or not logged in, When start is called, Then it returns 424 with `claude code not available: <reason>` and the card stays Ready
- [ ] Manual check recorded in the PR: a real Claude Code session edits a file in the worktree
- [ ] Quality gate passes

### US-012: Start Codex on a card
**As a** fleet operator **I want** a second agent family **so that** two-family review is possible.
**Acceptance Criteria:**
- [ ] Same contract as US-011 for Codex CLI, with family `open_ai`
- [ ] Given both agents started on two cards, Then both stream output concurrently and the board shows both in Working
- [ ] Quality gate passes

### US-013: Board mode renders live lanes
**As a** fleet operator **I want** the board in the app **so that** I see the whole fleet.
**Acceptance Criteria:**
- [ ] New route `/board` in the web client renders 12 lanes from `/v1/projects/{id}/board` and updates from the event stream
- [ ] Card shows title, agent, model family, branch, time in lane, last message, gate failures, ETA or "not enough history"
- [ ] Given a posted `agent_needs_input`, When it arrives, Then the card moves to Needs you within 1 s and the lane is sorted longest wait first
- [ ] `pnpm typecheck && pnpm test` pass
- [ ] Verify in the browser: replay `examples/events.jsonl` and compare with `jarvisctl board` output line by line

### US-014: Answer a Needs-you card from the board
**As a** fleet operator **I want** to approve or reply inline **so that** I never hunt for the right terminal.
**Acceptance Criteria:**
- [ ] Needs-you cards show the request text and Approve, Deny, Reply buttons
- [ ] Given Approve, When clicked, Then the approval is sent to the agent through the sidecar and `agent_resumed` is emitted
- [ ] Given the agent already exited, When Approve is clicked, Then the UI shows `agent no longer running` and no event is emitted
- [ ] `pnpm typecheck && pnpm test` pass
- [ ] Verify in the browser: approve a real Claude Code permission prompt and see the card return to its previous lane

### US-015: Show rejected events
**As a** tech lead **I want** to see what the board refused **so that** rule breaks are visible.
**Acceptance Criteria:**
- [ ] An "Audit" drawer lists rejections with time, card, event type and reason
- [ ] Given a same-family review posted, Then it appears in the drawer within 1 s
- [ ] `pnpm typecheck && pnpm test` pass
- [ ] Verify in the browser: drawer shows the sample log's `SameFamilyReview`

### US-016: Card inspector with live terminal and diff
**As a** fleet operator **I want** one place for a card's details **so that** I can step in fast.
**Acceptance Criteria:**
- [ ] Clicking a card opens the inspector with tabs: Terminal (xterm.js attached to the card's PTY), Diff (worktree vs base commit), Timeline (events)
- [ ] Given a card with no workspace yet, Then Terminal and Diff tabs show "no workspace yet"
- [ ] `pnpm typecheck && pnpm test` pass
- [ ] Verify in the browser: type in the inspector terminal and see it echo; diff updates after the agent writes a file

### US-017: Capture ideas and approve specs
**As a** fleet operator **I want** to add ideas and turn them into specs **so that** the backlog lives on the same board.
**Acceptance Criteria:**
- [ ] "New idea" (N key) creates `idea_captured`; ideas can be edited and dropped
- [ ] "Approve spec" requires a spec file path under `openspec/changes/` or `specs/` (Spec Kit) and a size S, M or L; emits `spec_approved`
- [ ] Given a spec path that does not exist in the repo, When approving, Then the UI shows `spec file not found` and no event is emitted
- [ ] `pnpm typecheck && pnpm test` pass
- [ ] Verify in the browser: idea → spec → Ready → start Claude Code, all from the board

### US-018: Run gates from gates.json
**As a** tech lead **I want** the factory's gates run on finish **so that** "done" means checked.
**Acceptance Criteria:**
- [ ] When `agent_finished` is posted, `jarvisd` runs each `commands[]` entry from the repo's `gates.json` in the worktree and emits `gate_result` with exit status and an evidence path holding stdout and stderr
- [ ] Advisory gates (`"advisory": true`) emit results but never fail the card
- [ ] Given a gate command missing on the machine, Then `gate_result` is failed with evidence `command not found: <argv0>` and the gate's `install` hint
- [ ] Given a repo without `gates.json`, Then the card shows "no gates configured" and stays In review
- [ ] Quality gate passes

### US-019: Record a cross-family review
**As a** tech lead **I want** the second agent to review the first agent's head SHA **so that** the two-family law holds.
**Acceptance Criteria:**
- [ ] "Request review" on an In-review card starts a reviewer agent of a different family on a read-only checkout of the head SHA, with the factory's review prompt
- [ ] The reviewer's verdict posts `review_verdict` with its family and the SHA
- [ ] Given no agent of another family is registered, Then the button is disabled with tooltip `no reviewer from another model family`
- [ ] Quality gate passes; Verify in the browser: Codex reviews a Claude Code card and it moves to QA

### US-020: Approve and record a merge
**As a** fleet operator **I want** merges to need my click and green CI **so that** nothing ships unseen.
**Acceptance Criteria:**
- [ ] Ready-to-merge cards show "Approve merge" only when CI is green; clicking posts `merge_approved {by}`
- [ ] Merge executes via the GitHub API (squash by default) and posts `merged {sha}`
- [ ] Given branch protection rejects the merge, Then the card shows the GitHub error and stays in Ready to merge
- [ ] Quality gate passes; Verify in the browser: merge a real test PR on a sandbox repo

### US-021: Estimate ETA in the UI
**As a** fleet operator **I want** honest ETAs **so that** I can plan my day.
**Acceptance Criteria:**
- [ ] Cards in Working, In review and QA show p50 and p80 from `Estimator`, or "not enough history"
- [ ] Tooltip states the sample count and that waiting-on-you time is excluded
- [ ] `pnpm typecheck && pnpm test` pass; Verify in the browser with the sample log

### US-022: Desktop shell
**As a** fleet operator **I want** a Mac app **so that** Jarvis feels native.
**Acceptance Criteria:**
- [ ] Tauri 2 app bundles the web client and starts `jarvisd` if it is not running
- [ ] Given `jarvisd` is already running (started by another client), Then the app connects to it instead of starting a second one
- [ ] Cold start to interactive measured and recorded in the PR (target < 1.5 s)
- [ ] Rebranded: no T3 names or logos anywhere (grep check in CI)

### US-023: Stage 1 gate run
**As a** fleet operator **I want** proof the slice works **so that** Stage 2 starts on solid ground.
**Acceptance Criteria:**
- [ ] Recorded run (screen capture plus event log) of: create project, connect a repo, two ideas to specs, Claude Code on one card and Codex on the other in separate worktrees, a permission prompt answered from the board, gates run, cross-family review, merge approved
- [ ] Event log replays to the same final board through `jarvisctl board`
- [ ] KNOWN_ISSUES.md lists every failure seen during the run

### US-024: Pick the editor component by benchmark
**As a** Jarvis developer **I want** the editor chosen on numbers **so that** the choice is not taste.
**Acceptance Criteria:**
- [ ] Benchmark CodeMirror 6 and Monaco in the client: open a 50k-line file, type 1,000 characters, measure keystroke-to-paint p95 and memory
- [ ] Decision recorded as an ADR with the numbers
- [ ] Typecheck passes

### US-025: Read factory tickets as board cards
**As a** fleet operator **I want** my existing `RM-*.md` tickets on the board **so that** the factory and Jarvis show the same work.
**Acceptance Criteria:**
- [ ] A ticket adapter calls the factory's `apps.roadmap_items()` through the Python sidecar and emits `idea_captured` for each new ticket and one event per new log line, with the card id equal to the RM id
- [ ] Status changes made in Jarvis go through `apps.roadmap_update` with the ticket's version token; Jarvis never writes ticket files directly
- [ ] Given a stale version token, When Jarvis writes, Then the write is refused, the card shows "changed elsewhere, reload" and no event is emitted
- [ ] Given the factory checkout is missing, Then the board shows "factory not connected" and keeps Jarvis-native cards working
- [ ] Quality gate passes

## 15. Later stages as epics (stories written when the previous gate passes)

Detailed Stage-2 stories are not in `prd.json`. They wait until the Stage 1 gate passes and the owner approves the Stage 2 story list. The M9 QA factory scaffold (`docs/pack/stage-2-qa-factory.md`) is a module skeleton only. It does not mark any story `passes: true`.

- **E2 Factory canvas:** React Flow canvas, node types of FR-5.1, workflow JSON storage, templates, live node state from events, rerun from node.
- **E3 Merge intelligence:** touched-paths in specs, CodeGraph overlap prediction, file claims, merge queue, CI and review routing, integration branches.
- **E4 Workspaces:** container provider with gVisor, Firecracker provider (clean-room, Linux host agent with golden snapshots), Apple Virtualization provider, egress policy, scoped secrets.
- **E5 Memory and harness:** Hindsight integration, lesson store and effect measurement (port `learn.py`), frozen eval sets, replay recorder, gray rollout, promotion with approval.
- **E6 Voice:** voice provider trait, WhisperKit Swift sidecar, Kokoro ONNX in Rust, ElevenLabs, gpt-realtime-2, Gemini 3.8 Live, ElevenAgents; command grammar; barge-in; orb.
- **E7 Control Room:** terminal wall, SSH hosts, process inspector, port conflicts, searchable scrollback.
- **E8 Plugins and skills:** manifest, permission approval, marketplace vs runtime registry, skill import, design system import.
- **E9 Enterprise:** Postgres, multi-org policies, RBAC, SSO, audit export, load and failure tests.
- **E10 Mobile:** pairing, board, approvals, voice.
- **E11 Universe and Brain:** star layout worker, CodeGraph filaments, agent comets from activity events, G replay, Brain fold over Hindsight and lessons, list-view equivalents.

## 16. Risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Scope: 19 modules is a multi-quarter build | High | High | Stage gates; nothing in Stage N+1 starts before Stage N's gate passes |
| T3 upstream moves fast and breaks the sidecar bridge | Medium | Medium | Bridge has contract tests against the fake provider; pin T4 commit |
| Firecracker needs Linux and KVM; Macs cannot host it | Certain | Medium | Apple Virtualization locally, Firecracker on a Linux box or cloud |
| License contamination from AGPL or non-commercial code | Medium | High | LICENSE_AUDIT.md; CI check that no file is copied from Macro, Kandev, claude-squad, Dify or jarvis2.0 |
| Agent CLIs change their permission and event formats | High | Medium | Prefer ACP; adapter contract tests per CLI version |
| Voice model churn (Gemini 2.5 Live retires 2026-12-13) | High | Low | Provider trait; config, not code, picks the model |
| ETA looks precise but is wrong | Medium | Medium | No number under 5 samples; calibration metric tracked |

## 17. Open questions (non-blocking)

- Should Jarvis's Hindsight banks share with your second brain (TOTO OS) or stay separate?
- Is the factory's TrueNAS server the first Firecracker host?
- Do Amaris clients need on-prem only, or is a hosted option acceptable?
