# Architecture decisions

Each record states the decision, the alternatives, why, and what would make us revisit it.

## ADR-001: Rust core daemon, TypeScript client, Tauri shell

**Decision.** `jarvisd` (Rust, Tokio, Axum) owns everything that is long-lived or performance-sensitive: event log, PTYs, workspaces, git, gate runner, board projection, harness registry. The UI is a React web client derived from T4. The Mac app is Tauri 2 wrapping that client. The phone view uses the same API.

**Alternatives.** (a) All-Rust native UI with GPUI. GPU-fast, Apache-2.0, but pre-1.0 and cannot produce the web app you need. (b) Keep T3 as is (Electron plus TypeScript server). Works today, but Electron overhead is one of the complaints in the pain data, and nothing gets the Rust core. (c) SolidJS client like Macro. Fast, but forfeits T4 and Orca's React code.

**Why.** One backend for web, desktop and phone (your requirement). Rust where it pays: PTY throughput, process supervision, event fan-out, VM control. Tauri 2 is already proven in OpenBot and Macro's desktop builds.

**Revisit if** GPUI ships a stable 1.0 with a web target, or Tauri's webview fails the keystroke budget on large files.

**Confirmed by Tony on 2026-12-06:** keep the design, Rust wherever it pays. RUST_AND_SPEED.md lists each component, its language and the benchmark that must pass before a port replaces the old path.

## ADR-002: T4 provider layer as a sidecar first (strangler pattern)

**Decision.** In Stages 1 and 2, `jarvisd` supervises T4's TypeScript server as a child process and bridges its provider events into Jarvis events. Agent adapters move into Rust one at a time, ACP first, each proven with rust-anything replay before the TypeScript path is switched off.

**Why.** T4 already speaks to Claude Code, Codex, OpenCode, Cursor and ACP, and it tracks upstream T3 with your updater. Rewriting that first would delay the board by months.

**Revisit if** the sidecar is the measured cause of a budget miss, or T3 upstream stops being maintained.

## ADR-003: Event sourcing as the single source of truth

**Decision.** Every subsystem appends `Envelope`s (EVENT_CONTRACT.md) to an append-only log: SQLite locally, Postgres for teams. Board, timeline, canvas state, ETAs and metrics are projections rebuilt from the log.

**Why.** It is the only way to guarantee principle 1 (no state without an event), to replay any card, to recover after a crash and to compute honest ETAs. The board state machine is already written and tested against this contract (`scaffold/crates/jarvis-board`).

**Revisit if** projection rebuild time passes 5 s for a project; then add snapshots, not mutable state.

## ADR-004: The board enforces the factory's laws

**Decision.** Two-family review, CI-green-before-approval and human-approval-before-merge are checks in the board's state machine. Rejected events are stored and shown. The laws stay in `software-factory/laws/` as the source; the board mirrors the ones that are about lane movement.

**Why.** If the laws live only in the harness, a different client or a manual action can skip them. In the board, every path to Merged goes through them.

## ADR-005: Workspace providers behind one trait

**Decision.** `WorkspaceProvider { ensure, stop, reset, destroy, list }`, the same shape as OpenBot's supervisor API. Providers: worktree, container (Docker, optional gVisor `runsc`), Firecracker microVM (Linux host agent), Apple Virtualization (local Mac), SSH host, third-party plugin (Daytona, E2B).

**Why.** Different projects need different isolation. One trait keeps the board, terminals and gates the same whatever runs underneath.

**Firecracker note.** Macro's `firecracker_host_service` is the best design reference found (golden snapshots, hibernation records, crash points, cgroup delegation) but it is AGPL. The Jarvis host agent is written clean-room from FR-7.x by an agent that has not read Macro's source.

## ADR-006: Workflow canvas on React Flow, ComfyUI as a pattern

**Decision.** The factory canvas uses `@xyflow/react` (MIT) with ComfyUI's interaction patterns: node search to add, live per-node progress, queue, groups and subflows, JSON export. Execution is `jarvisd`'s own engine (LoopForge-style Agent, Script and Human-gate nodes), not ComfyUI's Python executor.

**Why.** ComfyUI is GPL-3.0 and built for media model graphs, not agent pipelines. Dify uses React Flow too but its license forbids multi-tenant use and claims its UI design. React Flow gives the same canvas quality with a clean license.

**Revisit if** you want image or video generation nodes; then run ComfyUI unmodified as a sidecar service and call it from a node.

## ADR-007: Memory: Hindsight for memory, CodeGraph for code, one lesson store

**Decision.** Hindsight banks hold long-term memory (per user, project, agent role). CodeGraph holds code structure. Lessons live in Jarvis's own table with the factory's lifecycle and effect measurement. TencentDB Agent Memory is a design reference for the human control panel, not a second engine.

**Why.** Two memory engines would disagree. Lessons need measurement and approval that a generic memory store does not have.

## ADR-008: Model gateway: privacy router, then semantic router

**Decision.** Calls Jarvis controls go zds-privacy-router (scrub) → vllm semantic-router (route by tier policy) → provider. CLI agents on subscriptions are pointed at the same gateway where their CLI allows a base URL override (T4 already does this through `mergeProviderInstanceEnvironment`).

**Why.** Cost control, model choice per stage and client-data protection are three of the top pain themes and a strong enterprise story.

## ADR-009: Voice through a provider trait

**Decision.** `VoiceProvider` with three implementations: Local (WhisperKit Swift sidecar on macOS + Kokoro ONNX in Rust), Cascade (cloud STT + text model + ElevenLabs TTS), Speech-to-speech (OpenAI `gpt-realtime-2`, Gemini 3.8 Live, ElevenLabs ElevenAgents). Voice emits the same commands as the palette.

**Why.** Model names churn fast (Gemini 2.5 Flash native audio retires 2026-12-13). Config picks the model; code does not change.

## ADR-010: Agent runtime contract

Every adapter implements:

```rust
#[async_trait]
pub trait AgentAdapter {
    fn id(&self) -> &str;                 // "claude-code", "codex", "acp:<name>"
    fn family(&self) -> ModelFamily;
    async fn start(&self, spec: StartSpec) -> Result<RunHandle>;   // workspace, prompt, harness version, env
    async fn send(&self, run: &RunHandle, input: UserTurn) -> Result<()>;
    async fn answer(&self, run: &RunHandle, req: RequestId, answer: Answer) -> Result<()>; // permission or question
    async fn interrupt(&self, run: &RunHandle) -> Result<()>;
    async fn stop(&self, run: &RunHandle) -> Result<()>;
    fn events(&self, run: &RunHandle) -> BoxStream<'static, AdapterEvent>;  // mapped to EventKind by jarvisd
}
```

Adapters never write to the event log directly; `jarvisd` maps `AdapterEvent` to `EventKind`, so a buggy adapter cannot forge a review or a merge.

## ADR-012: The factory engine runs as Jarvis's brain, unchanged

**Decision.** The `software-factory` checkout runs as a Python sidecar supervised by `jarvisd`. Jarvis calls its functions (chief, flow, apps, pilot, gates, laws, ledger, lessons, evolve) and imports what it exports (`machines.json`, `gates.json`, `chief.json`, `POLICY`). Ticket writes go only through `apps.roadmap_update` and `sf approve`. Map in FACTORY_INTEGRATION.md.

**Why.** It holds 2,060 passing tests of rules. Rewriting them would fork the truth. The board's lane mapping already reads the factory's machine export, with a drift test.

**Revisit if** a factory call shows up as a measured bottleneck; then port that one function with fast-anything.

## ADR-014: Multi-org and RBAC stay behind a flag

**Decision.** `jarvis-rbac` holds the enterprise data-model stub (PRD section 11, FR-18.1, FR-18.2, FR-18.5). The first migration creates those tables and every one of them carries `org_id`. The event log stays in `jarvis-store`; this crate does not open a second log. Enforcement is off unless `JARVIS_ENTERPRISE_RBAC=1`. With the flag unset, the release is the single org `local`: a request for any other org is not found, and role checks are not applied. Agents cannot be granted a human's full permission set, and they cannot hold org, membership, grant, merge, deploy, secret, or plugin permissions. SSO, Postgres, audit export, and load tests remain in epic E9.

**Why.** PRD decision 4 puts multi-tenancy in the data model from the first migration and keeps the first release single-org. Stage 1 event routes keep their existing token check. The stub does not add an HTTP actor that the client can name.

**Revisit if** Stage 7 is opened, or a second org has to be served before that flag is on.

## ADR-015: The secrets vault is a MOCK stub behind a flag

**Decision.** `jarvis-secrets` is the vault provider stub for FR-7.5 and the OS-keychain target in FR-13.5. It stays off unless `JARVIS_SECRETS_VAULT=1`. With the flag unset, put and lookup refuse and no vault file is created. With the flag set, the only backend that opens is labeled `MOCK`. It stores a secret for one org and one workspace, resolves only the names a card manifest lists, and does not read the process environment. The OS keychain backend is not linked and refuses every call. Access notes record the name and the action, never the value. Those notes are not board events and they are not the FR-18.3 audit log. `GET /v1/secrets` reports the flag and the MOCK label. It does not return values.

**Why.** Scoped secrets need a provider before a real keychain exists. The flag keeps a release from pretending keys are stored. The MOCK label matches the container and Apple Virtualization stubs.

**Revisit if** a measured OS-keychain integration replaces the MOCK backend.

## ADR-013: Universe and Brain views on WebGL

**Decision.** three.js with instanced rendering in the web client; force layout in a Web Worker; Rust-to-WASM only for the layout solver and only if profiling demands it. Views are projections of the event log.

**Why.** It runs in the browser and in Tauri, which keeps one client. The GPU does the visual work; the CPU hot spot (layout) is isolated so it can be ported alone.

## ADR-015: jarvisd answers with rate-limit headers

**Decision.** Every `jarvisd` HTTP response except the CORS `OPTIONS` preflight carries a fixed-window quota: `RateLimit-Policy`, `RateLimit`, `X-RateLimit-Limit`, `X-RateLimit-Remaining`, and `X-RateLimit-Reset`. A request past the quota is `429` with `Retry-After` and a JSON body. The window is per `Authorization` value. A missing credential shares one `anonymous` window. The default is 600 requests per 10 seconds. `JARVIS_RATE_LIMIT` and `JARVIS_RATE_LIMIT_WINDOW_SECS` override it, and each must be an integer greater than or equal to 1. A refused request does not append an event. `OPTIONS` is answered by the CORS layer and does not spend quota.

**Alternatives.** (a) One window for every caller. A script that sends its own token would spend the budget the board uses. (b) A new event kind for each refusal. Transport noise would show up on the board projection.

**Why.** The daemon listens on localhost and the web client polls. The headers tell that client, and any other caller, the quota and when to retry. The event log stays a record of board facts.

**Revisit if** a measured poll rate in this repo exceeds the default, or one limit has to be shared across processes.

## ADR-011: Repository layout

```
jarvis/
  crates/            jarvis-events, jarvis-log, jarvis-board, jarvis-store, jarvis-pty, jarvis-workspace,
                     jarvis-git, jarvis-gates, jarvis-agents, jarvis-rbac, jarvis-secrets,
                     jarvis-voice, jarvisd, jarvisctl
  apps/web/          React client (from T4), Board, Factory, Control Room modes
  apps/desktop/      Tauri 2 shell
  sidecars/t4/       pinned T4 server
  sidecars/whisperkit/  Swift STT helper (macOS)
  schema/            generated JSON Schemas
  .jarvis/           per-project workflows, harness pins
```

## ADR-016: Operational logs are JSON lines, redacted before write

**Decision.** `jarvis-log` writes one JSON object per line (`ts_ms`, `level`, `target`, `message`, `fields`) to the process log. Secret-shaped fields and secret-shaped text are replaced with `[REDACTED]` before the line reaches the sink. Provider stderr is read by the supervisor and written through the same redactor. This stream is not the event log. Adapters still do not write events. `jarvisd` maps provider stdout to events, and these lines are only the daemon's own operational record.

**Alternatives.** (a) Plain `eprintln` text. Easy to read, and easy to leak a token that arrived inside an error string. (b) OpenTelemetry export now. FR-15.1 still wants OTLP traces of the event contract; that is a later export path, not a reason to log secrets while waiting for it.

**Why.** A fleet log is useless if operators cannot ship it. Redaction has to happen in the writer so a later sink cannot undo it.

**Revisit if** a measured trace pipeline replaces these lines, and that pipeline redacts at least the same shapes.
