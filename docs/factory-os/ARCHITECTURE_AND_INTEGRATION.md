# Factory OS — System Architecture, Integration Strategy & Security Model

## 1. Architectural Backbone

`ide-jarvis` Factory OS uses a **modular monolith Rust daemon (`jarvisd`, Tokio + Axum)** with 21 focused library crates, serving a single React 19 / TypeScript client (`apps/web`) and Tauri 2 desktop wrapper (`apps/desktop`). This avoids premature microservice sprawl while maintaining strict crate boundaries and independent testability.

```mermaid
flowchart TB
  subgraph Client["Unified Workstation (apps/web + Tauri 2)"]
    Code["/code · 3-Pane IDE\n(CodeMirror, Inline Edit, Composer)"]
    Board["/board · 12-Lane Governance Board"]
    Control["/control-room · MXterm Terminal Fleet\n(Multi-Pane PTY, Chat View, Recipes, Room Bus, Telemetry, Remote)"]
    Fleet["/fleet · Global Fleet & Autopilot\n(Projects, Approvals, Impact Graph, Missions)"]
    Studio["/studio · Visual Harness & /models · Universal LLM Hub"]
    Factory["/factory · 2D Workflow Canvas · /universe · /lessons"]
  end

  subgraph Daemon["jarvisd (Rust · Tokio + Axum)"]
    API["REST + WebSocket + SSE Gateway"]
    Events["jarvis-events + jarvis-store (Append-Only SQLite)"]
    BoardCore["jarvis-board (Cross-Family Review & Merge Laws)"]
    PtyCore["jarvis-pty + jarvis-control (Native PTY, 7-Day Archive, /proc)"]
    LlmCore["llm.rs + jarvis-gateway (4 Native Protocols + Secret Scrubbing + Usage Ledger)"]
    HarnessCore["jarvis-harness (Auto-Selector + Visual Catalog)"]
    FleetCore["fleet.rs (Cross-Project Aggregator, Cargo/NPM Graph, Autopilot)"]
    ControlMx["control_mx.rs (Recipes, Room Bus, Telemetry, CLI Probe, Remote Pairing)"]
  end

  Client --> API
  API --> Events & BoardCore & PtyCore & LlmCore & HarnessCore & FleetCore & ControlMx
```

---

## 2. Core Data Models & Persistence

All durable state is isolated per `--data-dir` with atomic write-and-rename or append-only JSONL / SQLite logs:

| Store | Path under `{data_dir}` | Format | Purpose |
|---|---|---|---|
| Event Log | `events.sqlite` | Append-only SQLite | Canonical card/agent/gate/review/merge events (`jarvis-store`) |
| PTY Scrollback Archive | `scrollback.sqlite` | 7-day retained SQLite | Searchable terminal history surviving daemon restarts (`jarvis-pty`) |
| LLM Provider Registry | `llm-providers.json` | JSON (non-secret metadata only) | Connected OpenAI/Anthropic/Gemini/Ollama providers; secrets stored in OS keychain/memory only |
| LLM Token Meter Ledger | `llm-usage.jsonl` | Append-only JSONL | Measured `ts_ms`, `provider_id`, `model`, `tokens_in`, `tokens_out`, `latency_ms`, `scrubbed_secrets` |
| Code Composer Threads | `code-threads/{project}.jsonl` | Append-only JSONL | Persistent multi-turn `/code` threads with `@file`/`@diff` context & proposed edits |
| Control Room Bus | `control/room.jsonl` | Append-only JSONL | Multi-agent & human room messages (`@target`, `probe` vs `execute`) |
| Command Recipes | `control/recipes.json` | JSON | User-defined local shell recipes merged with built-in auditable DevOps recipes |
| Remote Pairing & Shares | `control/remote.json` + `mobile.sqlite` | JSON / SQLite | 6-char pairing codes, TTL expiry, revocation, and per-pane `off|view|control` policies |
| Autopilot Missions | `fleet/missions.jsonl` | Append-only JSONL | Missions, autonomy level, subtasks, auto-assigned harnesses, board card links, pause/resume/cancel state |
| Custom Harnesses & Agents | `harnesses/*.json`, `agents.json` | JSON | Versioned task harnesses and hired custom agents |

---

## 3. Integration Strategy (Plug-and-Play Adapters)

1. **Agent Runtimes:** Native PTY TUI passthrough for any CLI detected on `$PATH` (`claude`, `codex`, `gemini`, `opencode`, `aider`, `hermes`) + structured ACP (Apache-2.0) adapter layer + optional OpenHands SDK (MIT) container worker.
2. **Model Providers:** Native Rust HTTP adapters for OpenAI-compatible, Anthropic Messages, Google Gemini, and local Ollama (`crates/jarvisd/src/llm.rs`), with every outbound prompt passing through `jarvis-gateway` secret redaction (`[[jv:secret:N]]`).
3. **Git & Workspace Providers:** Native Git worktree allocation (`crates/jarvis-workspace`, `workspace_code.rs`) + `gh` CLI adapter (`merge_pr.rs`); clean trait boundaries for GitLab/Bitbucket/Azure DevOps and Docker/SWE-ReX remote sandboxes.
4. **QA & Observability:** Deterministic Playwright suites + `jarvis-qa` gates today; Dagger (Apache-2.0) containerized pipelines and OpenTelemetry OTLP export for Stage 4/7 enterprise deployments.

---

## 4. Security Boundaries & Non-Negotiable Controls

- **Zero Plaintext API Keys on Disk:** Provider credentials never serialize to JSON or DOM; outbound requests pass keys via `curl -K -` stdin only.
- **Strict Workspace Confinement:** File read/write and agent shell placement canonicalize paths and return `403 Forbidden` on `..`, `.git/`, or symlink escapes outside registered project worktrees.
- **Autonomy & Human Approval Gates:** Autopilot missions enforce explicit autonomy levels (`manual`, `assisted`, `supervised`, `policy_autonomous`); merges always require green CI + owner approval in `jarvis-board`, and reviews from the author's model family are structurally rejected.
- **Command Recipes are Fixed & Auditable:** Built-in and user `Ctrl+J` recipes run deterministic, visible shell commands — never hidden AI-generated shell execution.
- **Scoped Remote Sharing:** Pane sharing is **Off by default**, requires an explicit 6-character time-limited pairing code, separates `View only` from `Control`, and supports instant 1-click revocation.
- **Honest Telemetry & Zero Fake Mocks:** Real OS `/proc` + `df` metrics, real `$PATH` binary probes, real PTYs, and real token measurements. Any stubbed surface (such as SSH live socket attach) is explicitly badged `MOCK` and returns `501 Not Implemented`.

---

## 5. Vertical Slice Roadmap Alignment

- **Stage 1 (Complete):** Board, Worktrees, PTY Wall, `/code` IDE, Universal LLM Hub, Visual Harness Studio, 2D Workflow Canvas, Lessons, Universe, RBAC.
- **Stage 2–3 (Shipping Now in Factory OS Upgrade):** MXterm-grade Multi-Pane Control Room (spawn/kill/resize, Chat View, `Ctrl+J` Command Recipes, `@mention` Control Room Bus, Real Token Meter, Host Telemetry HUD, Remote Pairing & Pane Sharing) + Global Fleet & Autopilot Mission Control (`/fleet`, cross-project approvals, real Cargo/NPM impact blast radius, Autopilot mission decomposition & dispatch).
- **Stage 4–7 (Next Enterprise Iterations):** Dagger containerized QA pipelines, Stagehand exploratory browser QA, frozen-eval Harness Evolution optimizer, PostgreSQL + Temporal durable multi-tenant workers, and live SSH/SFTP remote file transport.
