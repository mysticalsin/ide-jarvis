# Factory OS — Phase Zero Repository & Product Audit

**Audit Date:** December 7, 2026  
**Scope:** Independent verification of external products and open-source repositories against `ide-jarvis` (`main`) before foundational architecture and integration decisions.  
**Policy:** Every repository is audited for existence, maintenance status, license compliance, architecture, and build-vs-integrate fit. Per repo rules, no code is copied from AGPL, GPL-3, non-commercial, or proprietary products; verified ideas are implemented clean-room.

---

## 1. Existing Codebase Baseline (`ide-jarvis`)

Before adding new dependencies or subsystems, we audited the existing `ide-jarvis` workspace (22 Rust crates + React/Vite web client + Tauri 2 desktop shell):

| Subsystem | Existing Implementation | Current Status |
|---|---|---|
| Event Log & Replay | `crates/jarvis-events`, `crates/jarvis-store` (SQLite append-only) | **Production-grade**, deterministic replay |
| 12-Lane Board & Governance Laws | `crates/jarvis-board`, `crates/jarvisd/src/board_route.rs` | **Production-grade** (enforces cross-family review & owner merge approval) |
| Unified 3-Pane Code IDE (`/code`) | `crates/jarvisd/src/workspace_code.rs`, `apps/web/src/code/*` | **Shipped** (CodeMirror 6, Orca worktrees, `Alt+K` inline AI edit, persistent Composer threads, live PTY) |
| Universal LLM Hub (`/models`) | `crates/jarvisd/src/llm.rs`, `apps/web/src/models/*` | **Shipped** (OpenAI-compatible, Anthropic, Gemini, Ollama, secret redaction, live discovery) |
| Harness Studio & Auto-Router (`/studio`) | `crates/jarvis-harness`, `crates/jarvisd/src/harness.rs` | **Shipped** (6 built-in harnesses, 5-stage blueprint, visual builder, task auto-selector) |
| Visual 2D Workflow Canvas (`/factory`) | `crates/jarvis-workflow`, `apps/web/src/factory/*` | **Shipped** (drag-drop agents, port wiring, zoom, save/reload, sidecar gates) |
| PTY Engine & Scrollback Archive | `crates/jarvis-pty`, `crates/jarvis-control` | **Shipped** (`portable-pty`, 7-day persisted scrollback, `/proc` inspector, port conflicts) |
| Agent Roster, Lessons, Universe, RBAC | `crates/jarvis-agents`, `jarvis-memory`, `jarvis-rbac`, `jarvis-qa` | **Shipped** (modular crates wired into `jarvisd`) |
| Mobile Pairing Store | `crates/jarvisd/src/mobile.rs` | **Partial** (SQLite pairing codes + read-only board; approvals stubbed) |
| Multi-Pane Control Room UX & Recipes | `apps/web/src/control/*` | **Upgrading Now** (MXterm-inspired panes, chat view, recipes, room bus, token meter, telemetry, remote sharing) |
| Global Fleet & Autopilot Mission Control | Missing prior to Factory OS | **Shipping Now** (`/fleet` multi-project dashboard, Cargo/NPM dependency blast-radius, autopilot missions) |

---

## 2. Priority A — Agentic Development Environments (ADEs) & Multi-Terminal Workspaces

| Project | URL | Verified License | Maintenance Status (Dec 2026) | Key Architecture & Strengths | Verdict for Factory OS |
|---|---|---|---|---|---|
| **MXterm Pro** | https://mxterm.net/ | Proprietary (Free + Paid commercial desktop app) | Active (macOS/Windows + iOS/Android mobile apps, Nov 2026 releases) | Native multi-pane PTY workspace for 28+ agent CLIs, Git worktree per agent, **Control Room** agent-to-agent discussion (`Probe`/`Execute`, `@mention`, Markdown export), **Terminal ↔ Chat View** (`Shift+Cmd+A`), **Command Recipes** (`Cmd+J` fixed local commands), **Token Meter**, **SSH/SFTP + server telemetry HUD**, **LAN/Tailscale 6-char Remote Pairing** with per-pane View/Control sharing. | **Study UX & Clean-Room Implement.** Closed-source so zero code reuse; every workflow pattern is a direct blueprint for upgrading `ide-jarvis`'s `/control-room` backed by our Rust `jarvis-pty` + `jarvisd`. |
| **Emdash Classic** | https://github.com/generalaction/emdash | Apache-2.0 | Very Active (releases Dec 2026, YC W26) | Desktop ADE running parallel coding CLIs in isolated Git worktrees locally or over SSH; integrated PR, diff, and CI check views; zero forced telemetry. | **Architectural Reference / Adapter-Compatible.** Clean Apache-2.0 patterns for worktree-per-session UX and SSH remote hosts; `ide-jarvis` already has native Rust worktree + board governance. |
| **Armada** | https://github.com/jchristn/Armada | MIT | Active (2026) | C#/.NET multi-agent orchestration with Captain/Crew roles, mission dispatch, branch/merge queue coordination, and multi-repo task pipelines. | **Inspire Mission & Merge Queue Design.** Different stack (C# vs our Rust core); adopt its Mission → Captain/Task decomposition model in `crates/jarvisd/src/fleet.rs`. |
| **Kandev** | https://github.com/kdlbs/kandev | **AGPL-3.0** | Active (Dec 2026, plugin ecosystem) | Go/Web AI Kanban + worktrees + TUI agent CLI passthrough in PTY + provider usage plugin. | **No Code Reuse (AGPL-3.0, barred by `AGENTS.md`).** Validates our TUI CLI passthrough in `jarvis-pty` and provider token meter approach. |
| **OpenHands Software Agent SDK** | https://github.com/OpenHands/software-agent-sdk | MIT | Very Active (v1.15+, 2026) | Modular Python/TypeScript/REST SDK for coding agents supporting local workspaces and ephemeral Docker/Kubernetes remote workspaces, clean tool registry and event stream. | **Integrate via External Runtime Adapter.** MIT-licensed; ideal optional adapter alongside ACP and local CLI agents for headless container/cloud execution. |
| **awesome-ade** | https://github.com/kyrolabs/awesome-ade | Community curated list | Active | Catalog of agentic development environments, CLI agents, and terminal orchestrators. | **Market Intelligence Reference.** Track emerging CLIs for our `/v1/control/cli-catalog` detector. |

---

## 3. Priority B — Terminal Infrastructure

| Project | URL | Verified License | Maintenance Status | Evaluation | Verdict |
|---|---|---|---|---|---|
| **xterm.js (`@xterm/xterm`)** | https://github.com/xtermjs/xterm.js | MIT | Active (`6.0.0` pinned in `apps/web`) | Industry-standard browser terminal emulator with WebGL/DOM rendering and dynamic theme hooks. | **Already Integrated.** Keep as universal presentation layer across `/code`, `/board`, and `/control-room`. |
| **portable-pty (Rust)** | crates.io `portable-pty` | MIT | Active (pinned in `Cargo.lock`) | Native cross-platform Rust PTY spawning inside `crates/jarvis-pty` without Node native ABI rebuild pain (`node-pty`). | **Already Integrated & Preferred over `node-pty`.** Keeps daemon single-binary and memory-safe. |
| **node-pty** | https://github.com/microsoft/node-pty | MIT | Active | Node C++ addon for PTY spawning. Unnecessary because `jarvisd` already owns PTYs natively in Rust with 7-day SQLite scrollback. | **Not Needed.** Rust `jarvis-pty` avoids Electron/Node native addon fragility. |
| **tmux / Zellij** | https://github.com/tmux/tmux (ISC) · https://github.com/zellij-org/zellij (MIT) | ISC / MIT | Mature & Active | Battle-tested terminal multiplexers for surviving host disconnects and detached remote sessions. | **Optional Persistence Backend (Stage 2+).** Expose tmux/Zellij session attachment via our workspace provider interface for remote/SSH survival while keeping `jarvis-pty` as default local engine. |
| **SWE-ReX** | https://github.com/SWE-agent/SWE-ReX | MIT | Active | Sandboxed interactive shell execution runtime (local, Docker, Modal, AWS) with structured command-completion & exit-code extraction across 100+ parallel sessions. | **Integrate as Optional Remote/Docker Sandbox Adapter.** Clean MIT protocol for containerized agent runs. |

---

## 4. Priority C — Agent Runtime, Protocols & Frameworks

| Project | URL | Verified License | Maintenance Status | Evaluation | Verdict |
|---|---|---|---|---|---|
| **Agent Client Protocol (ACP)** | https://github.com/agentclientprotocol/agent-client-protocol | Apache-2.0 | Active (backed by Zed & major coding agents) | Standard JSON-RPC protocol connecting any editor/IDE to any coding agent (diffs, permissions, tool calls, streaming turns). | **Primary Structured Agent Protocol.** Align `crates/jarvis-agents` adapters with ACP while retaining raw PTY TUI passthrough for non-ACP CLIs. |
| **MCP Servers** | https://github.com/modelcontextprotocol/servers | MIT | Active | Standard Model Context Protocol tool/resource servers. | **Integrate via Permission-Gated Plugin Registry.** Never grant ambient host permissions; bind MCP capabilities per agent/harness. |
| **LangGraph** | https://github.com/langchain-ai/langgraph | MIT | Active | Stateful graph-based Python/TS agent orchestration with checkpointing. | **External Adapter Target.** Invoke as an external worker runtime; keep canonical execution state in `jarvisd`'s Rust event log. |
| **Mastra** | https://github.com/mastra-ai/mastra | Apache-2.0 (`ee/` proprietary) | Active (v1.78+, Oct 2026) | TypeScript agent/workflow/eval framework. Caution: avoid `ee/` directories. | **Optional TS Sidecar / Inspiration Only.** Do not embed in Rust core. |
| **CrewAI** | https://github.com/crewAIInc/crewAI | MIT | Active | Role-based multi-agent crews in Python. | **Optional External Worker Adapter.** Role taxonomy maps cleanly to our Agent Builder & Harness profiles. |
| **Hermes Agent** | https://github.com/NousResearch/hermes-agent | MIT | Very Active (Dec 2026) | Self-improving autonomous terminal/background agent that synthesizes skills from experience and searches past sessions. Security note: requires strict secret & network isolation. | **Supported CLI Adapter + Skill-Synthesis Inspiration.** Run only inside sandboxed worktrees with `jarvis-gateway` secret scrubbing. |

---

## 5. Priority D — Git, Worktrees & Sandboxed Workspaces

| Project | URL | Verified License | Maintenance Status | Evaluation | Verdict |
|---|---|---|---|---|---|
| **GitHub CLI (`gh`)** | https://github.com/cli/cli | MIT | Active | Official GitHub PR/CI/Actions/Release CLI; already integrated in VM & `crates/jarvisd/src/merge_pr.rs`. | **Already Integrated.** Primary GitHub adapter; keep provider trait clean for GitLab/Bitbucket/Azure DevOps. |
| **worktrunk** | https://github.com/worktrunk-ai/worktrunk | MIT/Apache-2.0 | Active | Ergonomic multi-worktree CLI workflow manager for parallel branch development. | **Inspire Worktree UX.** `crates/jarvis-workspace` & `crates/jarvisd/src/workspace_code.rs` implement native zero-dependency Git worktree discovery & isolation. |
| **Daytona** | https://github.com/daytonaio/daytona | **AGPL-3.0** (archived OSS) | **Public repo archived June 2026 (`v0.190.0`)**; core moved private for hosted Daytona 2.0 | Self-hosted Docker Compose explicitly marked unsuitable for production; AGPL-3.0 copyleft on archived stack. | **Reject Self-Hosted Dependency.** Use standard Docker/OCI + clean-room sandbox provider interface (or optional hosted API adapter if user brings credentials). |

---

## 6. Priority E — QA & Build Infrastructure

| Project | URL | Verified License | Maintenance Status | Evaluation | Verdict |
|---|---|---|---|---|---|
| **Playwright** | https://github.com/microsoft/playwright | Apache-2.0 | Active (`1.65.2` pinned in `apps/web`) | Deterministic cross-browser E2E testing and visual capture. | **Already Integrated** (44 deterministic E2E suites in `apps/web`). |
| **Dagger** | https://github.com/dagger/dagger | Apache-2.0 | Active | Programmable container-native build & test pipelines (replaces brittle YAML). | **Recommended Stage 4 QA Pipeline Engine.** Pair with `crates/jarvis-qa` for reproducible containerized test runs. |
| **Stagehand** | https://github.com/browserbase/stagehand | MIT | Active | Lightweight AI exploratory layer (`act`, `extract`, `observe`) compiling down to Playwright. | **Optional Exploratory QA Module.** Use strictly for exploratory bug discovery, never to bypass deterministic Playwright assertions. |
| **Browser Use** | https://github.com/browser-use/browser-use | MIT | Active | Autonomous LLM browser navigation agent. | **Optional Exploratory QA Adapter** behind explicit approval & domain allowlists. |
| **Promptfoo** | https://github.com/promptfoo/promptfoo | MIT | Active | Prompt/agent eval matrix and automated AI red-teaming/prompt-injection testing. | **Integrate for Harness Eval & Security Red-Teaming.** Ideal for frozen regression suites. |
| **Opik** | https://github.com/comet-ml/opik | Apache-2.0 | Active | Open-source LLM tracing and evaluation platform. | **Optional OpenTelemetry Export Sink.** Keep OTel standard so users can export to Opik, Langfuse, or Jaeger. |

---

## 7. Priority F — Harness Engineering & Continuous Improvement

| Project | URL | Verified License | Maintenance Status | Evaluation | Verdict |
|---|---|---|---|---|---|
| **Auto-Harness** | https://github.com/neosigmaai/auto-harness | Open-source | Active | Automated failure mining → candidate harness mutation → regression gating loop. | **Core Inspiration for Harness Evolution.** Aligns directly with `ide-jarvis`'s frozen-eval + measured-lesson promotion rules. |
| **DSPy** | https://github.com/stanfordnlp/dspy | MIT | Active | Programmatic prompt/pipeline optimization against explicit metrics. | **Optional Offline Optimizer Sidecar** feeding candidate harness diffs for human review & frozen-benchmark gating. |
| **Langfuse** | https://github.com/langfuse/langfuse | MIT (core) / EE | Active | Trace observability, prompt versioning, dataset evaluation. | **Optional OTel Trace Sink.** |
| **LlamaFactory / Unsloth** | https://github.com/hiyouga/LlamaFactory (Apache-2.0) · https://github.com/unslothai/unsloth (Apache-2.0 / LGPL parts) | Apache-2.0 | Active | Fine-tuning frameworks for custom local weights. | **Out of Core Scope (External Training Pipeline).** Fine-tuned models connect seamlessly via `ide-jarvis`'s `/models` Ollama / vLLM / OpenAI-compatible gateway. |
