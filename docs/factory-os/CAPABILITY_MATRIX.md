# Factory OS — Capability Matrix & Differentiation

**Legend:** `Shipped` = working, verified by automated tests in `ide-jarvis` `main` · `Shipping Now` = implemented in this Factory OS release · `Partial` = foundation exists, deeper enterprise stage planned · `External` = seen in external product/repo · `No` = absent.

| Capability | MXterm Pro | Emdash | Armada | OpenHands SDK | **`ide-jarvis` (Factory OS)** |
|---|---|---|---|---|---|
| Unified 3-Pane Code IDE (`CodeMirror 6`, `Alt+K` Inline Edit, Persistent Composer) | File viewer/editor | Diff viewer | No | No | **Shipped** (`/code`, 1-click Apply, auto-harness) |
| Multi-Pane Live PTY Terminal Fleet + Split/Focus Layouts | **External** | Worktree shells | Logs | Sandboxed shell | **Shipping Now** (`/control-room` multi-pane + `jarvis-pty`) |
| Terminal ↔ Structured Chat View (`Shift+Ctrl+A`) | **External** | Chat UI | No | Event UI | **Shipping Now** (`/control-room` per-pane toggle) |
| Fixed Auditable Command Recipes (`Ctrl+J` → Insert & Run) | **External** | No | No | No | **Shipping Now** (`/control-room` built-in + custom recipes) |
| Agent Control Room Bus (`@mention`, `Probe`/`Execute`, Export `.md`) | **External** | No | Captain chat | No | **Shipping Now** (`/control-room` append-only room bus) |
| Live Token & Provider Usage Meter (Measured) | **External** | No | No | Per-run | **Shipping Now** (real `llm-usage.jsonl` telemetry) |
| Live Host Telemetry HUD (CPU Load, RAM, Disk, Listening Ports) | **External** (SSH) | No | No | No | **Shipping Now** (real `/proc` & `df` telemetry) |
| Remote Pairing & Per-Pane View/Control Sharing | **External** | SSH remote | No | Cloud | **Shipping Now** (6-char codes, LAN/Tailscale, per-pane TTL) |
| 12-Lane Event-Sourced Governance Board (Cross-Family Review & Owner Merge Laws) | No | No | Partial | No | **Shipped** (`/board`, enforced in `crates/jarvis-board`) |
| Universal Multi-Protocol LLM Hub (OpenAI, Anthropic, Gemini, Ollama + Redaction) | API balances | Per-CLI | Per-agent | LiteLLM | **Shipped** (`/models` + `jarvis-gateway` redactor) |
| Visual Harness Studio + Automatic Task-Based Harness Router | No | No | No | No | **Shipped** (`/studio`, 5-stage blueprint, no-JSON builder) |
| 2D Visual Workflow Canvas (Drag-Drop Agents, Port Wiring, Gates) | No | No | Pipeline | No | **Shipped** (`/factory`) |
| Global Multi-Project Fleet Dashboard + 1-Click Approval Queue | Workspace list | Workspace list | **External** | No | **Shipping Now** (`/fleet`) |
| Real Workspace Dependency & Change-Impact Blast Radius | No | No | No | No | **Shipping Now** (`/fleet` live Cargo + NPM graph) |
| Factory Autopilot Missions (Manual / Assisted / Supervised / Policy-Autonomous) | No | No | **External** | Single-task | **Shipping Now** (`/fleet` decompose → auto-harness → dispatch to Board) |
| Measured Institutional Lessons & Brain Fold Memory | No | No | No | No | **Shipped** (`/lessons`, `/universe`, `/brain`) |
| Reproducible Containerized QA Pipelines (Dagger + Stagehand) | No | No | No | Docker eval | **Partial** (44 Playwright suites + `jarvis-qa` + sidecar; Dagger stage next) |
| Multi-Tenant Production PostgreSQL + Temporal Workers | No | No | No | Enterprise | **Planned Stage 7** (SQLite + RBAC + enterprise org hooks shipped) |

---

## Genuine Differentiation of `ide-jarvis` Factory OS

1. **One Event-Sourced Truth Across Every Surface:** Code editor, 12-lane governance board, multi-pane terminal fleet, agent control room, visual workflow canvas, harness studio, and global fleet autopilot all project from the same Rust daemon (`jarvisd`) and append-only stores — zero split-brain tools.
2. **Governance Laws Enforced by Code, Not Prompts:** Cross-family review rejection, owner-only merge approval, workspace path confinement, and outbound secret scrubbing (`[[jv:secret:N]]`) are enforced in compiled Rust (`jarvis-board`, `jarvis-gateway`, `workspace_code.rs`).
3. **MXterm Terminal Velocity + Cursor Code Velocity + Armada Fleet Coordination:** Developers never leave the environment whether they are editing a single line (`Alt+K`), orchestrating 6 live PTYs with fixed `Ctrl+J` command recipes, coordinating agents in a Control Room (`Probe`/`Execute`), or dispatching an Autopilot mission across projects with real dependency blast-radius calculation.
4. **Honest Telemetry Only:** Every CPU load, RAM percentage, listening port, token count, CLI availability check, and test result is directly measured from the host OS and runtime — never fabricated.
