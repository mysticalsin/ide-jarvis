<div align="center">

<img src="docs/media/hero-banner.svg" alt="IDE Jarvis — Agentic IDE & Factory OS for Coding Agent Fleets" width="100%" />

<br />

[![CI](https://github.com/mysticalsin/ide-jarvis/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mysticalsin/ide-jarvis/actions/workflows/ci.yml)
[![Package Mac](https://github.com/mysticalsin/ide-jarvis/actions/workflows/package-mac.yml/badge.svg?branch=main)](https://github.com/mysticalsin/ide-jarvis/actions/workflows/package-mac.yml)
[![Rust 1.100.1](https://img.shields.io/badge/Rust-1.100.1-f97316?style=flat-square&logo=rust&logoColor=white)](rust-toolchain.toml)
[![React 19 + Vite 8](https://img.shields.io/badge/React_19-Vite_8-38bdf8?style=flat-square&logo=react&logoColor=white)](apps/web/package.json)
[![Tauri 2](https://img.shields.io/badge/Desktop-Tauri_2-8b5cf6?style=flat-square&logo=tauri&logoColor=white)](apps/desktop)
[![Web E2E](https://img.shields.io/badge/Playwright_E2E-46_Suites-10b981?style=flat-square&logo=playwright&logoColor=white)](apps/web/package.json)
[![Any LLM](https://img.shields.io/badge/LLMs-OpenAI%20%7C%20Claude%20%7C%20Gemini%20%7C%20Ollama-06b6d4?style=flat-square)](crates/jarvisd/src/llm.rs)

<p>
  <strong>One person commanding a fleet of coding agents from idea to merged PR.</strong><br />
  Event-sourced Rust daemon (<code>jarvisd</code>) · Per-Project Zero-Bloat VMs · Autonomous Streaming Tool Agent · 3-Pane Code IDE · Calm Thread Control Plane · Factory OS Fleet · Tauri 2 Desktop
</p>

<p>
  <a href="#-live-walkthrough"><strong>Live Demos</strong></a> ·
  <a href="#-interactive-feature-demos"><strong>Feature GIFs</strong></a> ·
  <a href="#-snapshot-gallery"><strong>Snapshot Gallery</strong></a> ·
  <a href="#-why-ide-jarvis"><strong>Capabilities</strong></a> ·
  <a href="#-architecture"><strong>Architecture</strong></a> ·
  <a href="#-quick-start"><strong>Quick Start</strong></a> ·
  <a href="#-testing--ci"><strong>Testing &amp; CI</strong></a>
</p>

</div>

---

## 🎬 Live Walkthrough

> Every GIF and snapshot below is captured directly from a live `jarvisd` daemon, real Git worktrees, real isolated Project VMs, real PTYs, and the React web IDE in headless Chromium — zero mockups.

<div align="center">
  <img src="docs/media/demo-tour.gif" alt="IDE Jarvis full interactive tour across Threads Control Plane, 3-Pane Code IDE, 12-Lane Board Dark & Light, Multi-Pane PTY Control Room, Factory OS Fleet & Blast Radius, 2D Workflow Canvas, Harness Studio, and Models Hub" width="100%" />
  <br />
  <sub>
    <strong>Full IDE Jarvis Tour</strong> — Thread Control Plane (Dark &amp; Light) · 3-Pane Code IDE · Per-Project VM Sandbox · 12-Lane Event Board · Multi-Pane PTY Control Room · Factory OS Fleet &amp; Blast Radius · 2D Workflow Canvas · Harness Studio · Universal Multi-LLM Hub
  </sub>
</div>

---

## ⚡ Why IDE Jarvis

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🖥️ Per-Project Computer (Zero-Bloat VM)</h3>
      Give every project its own isolated runtime with <strong>zero extra dependencies</strong> — auto-tiered across <strong>Apple native <code>container</code> microVMs</strong> (macOS Apple Silicon), <strong>Linux <code>bwrap</code> / kernel user namespaces</strong> (~10ms boot, zero daemon), <strong>Docker / Podman OCI</strong>, and macOS Seatbelt. Enforces <code>0 host secrets</code> in VM env, isolated <code>/home</code> tmpfs, host-side <strong>SSRF / cloud metadata blocking</strong>, instant filesystem <strong>Snapshots &amp; Restore</strong>, and 1-click <strong>Open Shell in VM</strong> PTYs.
    </td>
    <td width="50%" valign="top">
      <h3>⚡ Autonomous Streaming VM Agent Loop</h3>
      Toggle <strong>Agent (VM)</strong> in <code>/threads</code> or <code>/code</code> to run a bounded, harness-governed multi-step SSE agent loop (<code>search_code</code> → <code>read_file</code> → <code>edit_file</code> with time-travel checkpoints → <code>run_command</code> <strong>strictly inside the project VM</strong>) with automatic <code>@codebase</code> ranking, live tool-trace cards, and persisted audit replay.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>💬 Calm Thread-First Control Plane (<code>/threads</code>)</h3>
      Spin up focused coding-agent threads on your local checkout or an <strong>isolated Git worktree per thread</strong>. Pin or settle threads with a 5-second <strong>Undo toast (<code>Mod+Z</code>)</strong>, run <strong>multi-model parallel races</strong>, switch models mid-thread with automatic handoff context, time-travel <strong>revert with on-disk file restoration</strong>, and ship via 1-click <strong>Commit / Push / Open PR</strong>.
    </td>
    <td width="50%" valign="top">
      <h3>🧑‍💻 Cursor-on-Steroids 3-Pane Code IDE (<code>/code</code>)</h3>
      Switch seamlessly between <code>/threads</code> and a full split IDE with <strong>60fps multi-language syntax highlighting</strong>, inline <strong>Ghost-Text Tab AI completion (<code>Alt+]</code>)</strong>, <strong>sub-20ms ripgrep Search &amp; Replace (<code>Ctrl+Shift+F</code>)</strong>, <strong>Workspace Symbols (<code>Ctrl+Shift+O</code>)</strong>, <strong>Go-to-Definition (<code>F12</code>)</strong>, Hover docs, live syntax diagnostics, <strong>surgical per-hunk Git revert</strong>, <code>Alt+K</code> Inline AI Edit, and integrated VM/workspace PTYs.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🖥️ Multi-Pane PTY Control Room (<code>/control-room</code>)</h3>
      Command multiple live interactive agent and shell PTYs side by side with automatic <code>$PATH</code> CLI detection, <code>Shift+Ctrl+A</code> structured Chat View, <code>Ctrl+J</code> searchable <strong>Command Recipes</strong>, an <code>@mention</code> <strong>Agent Room Bus</strong>, a measured <strong>Token Meter</strong>, live Linux <strong>Host Telemetry HUD</strong>, and LAN/Tailscale remote pairing codes.
    </td>
    <td width="50%" valign="top">
      <h3>🌐 Factory OS Global Fleet &amp; Autopilot (<code>/fleet</code>)</h3>
      Monitor every project, active card, live terminal, and measured token burn from one screen. Clear cross-project <strong>Needs-You approvals in 1 click</strong>, decompose goals into harness-matched <strong>Autopilot missions</strong> dispatched directly onto the Board, and inspect real Cargo/NPM <strong>transitive blast-radius impact maps</strong>.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🧭 12-Lane Event-Sourced Board (<code>/board</code>)</h3>
      Every view is a projection of an append-only event log. Track tasks from <strong>Ideas → Specced → Ready → Working → Needs you → In review → QA → Ready to merge → Shipped</strong> with cross-family review enforcement, CI + owner merge gates, overlap conflict detection, and keyboard-first navigation.
    </td>
    <td width="50%" valign="top">
      <h3>🧬 Visual Harness Studio &amp; Auto-Routing (<code>/studio</code>)</h3>
      Visualize any harness as an interactive <strong>5-stage execution blueprint</strong>, compose custom harnesses with zero JSON, and let IDE Jarvis <strong>automatically route the right harness</strong> per task by keywords, file paths, and lane — with persistent manual overrides.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🔀 2D Drag-and-Drop Workflow Canvas (<code>/factory</code>)</h3>
      Build multi-agent execution graphs visually on a zoomable 2D canvas with live Bezier wires, node inspection, custom hired agents in the dock, reusable templates (<code>Seven-agent chain</code>, <code>Bug fix loop</code>, <code>Software factory 12-stage</code>), and persistent graph storage.
    </td>
    <td width="50%" valign="top">
      <h3>🔌 Connect Any Cloud or Local LLM (<code>/models</code>)</h3>
      Native wire support for <strong>OpenAI-compatible</strong>, <strong>Anthropic</strong>, <strong>Google Gemini</strong>, and <strong>Ollama</strong> across 12 one-click presets (OpenRouter, DeepSeek, Groq, xAI Grok, LM Studio, vLLM, LiteLLM, etc.) with OS keychain storage, outbound secret redaction, model discovery, and a Live Playground.
    </td>
  </tr>
</table>

---

## 🎥 Interactive Feature Demos

### 1. Calm Thread-First Control Plane — Worktrees, Mid-Thread Handoff, Checkpoints & 1-Click Ship

Launch an isolated Git worktree thread in `Auto-Edit` mode, inspect the live `This Turn` diff, pin & rename the thread, hand off mid-conversation from `gpt-5.4` to `claude-sonnet-4-6` in `Plan` mode, inspect files in CodeMirror 6 and live PTYs, and toggle AstroCortex Light mode in one click.

<div align="center">
  <img src="docs/media/demo-threads.gif" alt="IDE Jarvis Thread-First Control Plane creating an isolated Git worktree, auto-applying edits with live diff, handing off models mid-thread, and toggling Dark and Light mode" width="100%" />
</div>

### 2. Unified 3-Pane Code IDE — Agent Shimmer, `Alt+K` Inline AI Edit & Live Integrated PTY

Open files with live board-agent shimmer indicators, invoke `Alt+K` Inline AI Edit with auto-selected harness routing and red/green diff preview, accept edits atomically to disk, review live Git diffs, and run commands directly inside the integrated workspace PTY.

<div align="center">
  <img src="docs/media/demo-code-ide.gif" alt="IDE Jarvis 3-Pane Code IDE with live agent shimmer, Alt+K Inline AI Edit diff preview, live Git diff, and integrated PTY terminal" width="100%" />
</div>

### 3. Multi-Pane PTY Control Room & Factory OS Fleet + Blast-Radius Map

Spawn multiple live PTY panes with CLI detection, execute `Ctrl+J` Command Recipes, coordinate via the Agent Room Bus with measured token tracking, then jump to `/fleet` to dispatch Autopilot missions and inspect live Cargo/NPM transitive blast radius.

<div align="center">
  <img src="docs/media/demo-control-fleet.gif" alt="IDE Jarvis Multi-Pane PTY Control Room with recipes, room bus, token meter, and Factory OS Fleet with Autopilot mission dispatch and Architecture Blast-Radius Map" width="100%" />
</div>

### 4. Visual Harness Designer & Automatic Task Selection

Visualize harnesses as a live 5-stage loop (**Task Triggers → Brain & Policy → Skills & Tools → Guardrails & Budget → Stop Gates**), build custom harnesses with toggle pills and sliders, and test automatic task matching live with match-reason explanations.

<div align="center">
  <img src="docs/media/demo-harness-auto.gif" alt="Visual Harness Studio live auto-selector routing Bugfix, Security, UI, QA, and custom Postgres migration tasks" width="100%" />
</div>

### 5. Interactive 2D Drag-and-Drop Factory Workflow Canvas

Arrange multi-agent execution graphs directly on the 2D canvas, drag nodes smoothly with real-time Bezier wire routing, drop custom hired agents from the dock, inspect node settings, and zoom/fit large pipelines.

<div align="center">
  <img src="docs/media/demo-workflow-canvas.gif" alt="Interactive 2D Factory Workflow Canvas with smooth node dragging, live Bezier edges, inspector, and zoom controls" width="100%" />
</div>

### 6. Universal Multi-LLM Connector & Live Playground

Connect OpenAI, Anthropic Claude, Google Gemini, OpenRouter, Ollama, LM Studio, DeepSeek, Groq, xAI Grok, Mistral, Together AI, or any custom gateway in seconds — probe live endpoints for model discovery and test completions with automatic secret scrubbing.

<div align="center">
  <img src="docs/media/demo-llm-hub.gif" alt="Universal Models & LLMs Studio switching provider presets, probing endpoints, and sending a live privacy-scrubbed prompt" width="100%" />
</div>

---

## 📸 Snapshot Gallery

### Per-Project Computer (Zero-Bloat VM) & Autonomous VM Agent Loop

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-vm-modal.png" alt="IDE Jarvis Per-Project Computer VM Modal showing auto-tiered Linux bwrap/Docker/unshare runtimes, zero host secrets, isolated exec output, workspace snapshots, and blocked 169.254.169.254 SSRF check" width="100%" />
      <p align="center"><sub><strong>Project Computer (VM)</strong> — Auto-tiered microVM/namespace sandbox, <code>0 host secrets</code>, snapshots &amp; SSRF guard</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-threads-agent-vm.png" alt="IDE Jarvis Autonomous Streaming Agent Loop executing search_code, read_file, and isolated bwrap VM run_command inside /threads" width="100%" />
      <p align="center"><sub><strong>Autonomous Agent (VM)</strong> — Live SSE tool traces executing commands strictly inside the project's isolated VM</sub></p>
    </td>
  </tr>
</table>

### Thread-First Control Plane — AstroCortex Dark & Light

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-threads-dark.png" alt="IDE Jarvis Threads Control Plane in AstroCortex Dark Mode with isolated worktree, mid-thread model handoff, per-turn diff, and 1-click Git ship bar" width="100%" />
      <p align="center"><sub><strong>Threads · Dark</strong> — Isolated worktree, Auto-Edit checkpoint, mid-thread handoff &amp; 1-click Commit/Push/PR</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-threads-light.png" alt="IDE Jarvis Threads Control Plane in AstroCortex Light Mode" width="100%" />
      <p align="center"><sub><strong>Threads · Light</strong> — Full AstroCortex Light parity with identical contrast and hairline clarity</sub></p>
    </td>
  </tr>
</table>

### Cursor-on-Steroids 3-Pane Code IDE & Multi-Pane PTY Control Room

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-code-ide.png" alt="IDE Jarvis 3-Pane Code IDE with 60fps multi-language syntax highlighting, Search & Symbols tabs, Tab AI Ghost-Text, Def/Hover bar, live VM pill, and Agent (VM) Composer" width="100%" />
      <p align="center"><sub><strong>Code IDE (<code>/code</code>)</strong> — 60fps syntax highlighting, ripgrep Search, Symbols, Tab AI, Def/Hover &amp; live VM pill</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-control-room.png" alt="IDE Jarvis Multi-Pane PTY Control Room with live terminal tiles, Agent Room Bus, Process Inspector, and Host Telemetry HUD" width="100%" />
      <p align="center"><sub><strong>Control Room (<code>/control-room</code>)</strong> — Side-by-side live PTYs, Room Bus, Token Meter &amp; Host Telemetry HUD</sub></p>
    </td>
  </tr>
</table>

### Factory OS Global Fleet, Autopilot & Transitive Blast-Radius Map

<div align="center">
  <img src="docs/media/shot-fleet-autopilot.png" alt="Factory OS Global Fleet Dashboard showing cross-project telemetry, dispatched Autopilot cards, and real Cargo/NPM Change-Impact Blast Radius map" width="100%" />
  <sub><strong>Fleet &amp; Autopilot (<code>/fleet</code>)</strong> — Live cross-project telemetry, 1-click approvals, Autopilot dispatch &amp; exact transitive blast-radius regression commands</sub>
</div>

### 12-Lane Event-Sourced Command Board — Dark & Light

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-board-dark.png" alt="IDE Jarvis Board Command Center in AstroCortex Dark Mode" width="100%" />
      <p align="center"><sub><strong>Board · Dark</strong> — 12-lane event projection, fleet strip, Open in Code &amp; Auto-Selected Harness</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-board-light.png" alt="IDE Jarvis Board Command Center in AstroCortex Light Mode" width="100%" />
      <p align="center"><sub><strong>Board · Light</strong> — Same unified token system, one-click theme toggle</sub></p>
    </td>
  </tr>
</table>

### Core Studios & Builders

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-harness-studio.png" alt="Visual Harness Studio with 5-stage execution blueprint and live auto-selector" width="100%" />
      <p align="center"><sub><strong>Harness Studio</strong> — 5-stage execution blueprint, no-JSON builder &amp; Live Auto-Selector</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-workflow-canvas.png" alt="2D Factory Workflow Canvas with custom agents dock and interconnected agent chain" width="100%" />
      <p align="center"><sub><strong>Factory Workflow Studio</strong> — 2D drag-and-drop graph, custom agents dock &amp; templates</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-models-hub.png" alt="Universal Models & LLMs Studio with connected gateways and live playground reply" width="100%" />
      <p align="center"><sub><strong>Models &amp; LLMs Studio</strong> — 12 one-click presets, live model discovery &amp; privacy-scrubbed playground</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-agent-roster.png" alt="Agent Roster and Custom Agent Builder Studio" width="100%" />
      <p align="center"><sub><strong>Agent Roster &amp; Builder</strong> — Hire custom agents with models, harnesses, budgets &amp; permission boundaries</sub></p>
    </td>
  </tr>
</table>

---

## 🏛️ Architecture

Every screen in IDE Jarvis is a deterministic projection of append-only JSONL logs owned exclusively by `jarvisd`.

```mermaid
flowchart LR
    subgraph Clients["IDE Surfaces (TypeScript / React 19)"]
        WEB["Web IDE<br/>Threads · Code IDE · 12-Lane Board<br/>PTY Control Room · Fleet &amp; Autopilot<br/>Workflow Canvas · Harness Studio · Models"]
        TAURI["Tauri 2 Desktop<br/>apps/desktop"]
    end

    subgraph Daemon["jarvisd (Rust · Tokio · Axum · 127.0.0.1:7341)"]
        LOG[("Append-Only Logs<br/>events.jsonl · code-threads.jsonl<br/>harness.jsonl · llm-usage.jsonl")]
        THREADS["Threads &amp; Code Engine<br/>Worktrees · Checkpoints · Revert · Git Ship"]
        BOARD["Board &amp; Merge Engine<br/>Cross-Family Review + CI Gates"]
        FLEET["Factory OS Fleet &amp; Autopilot<br/>Blast-Radius Graph · Mission Dispatch"]
        HARNESS["Harness Studio &amp;<br/>Auto Task Router"]
        LLM["Multi-Protocol LLM Connector<br/>Keychain + Privacy Redaction"]
        PTY["PTY Control Room<br/>Recipes · Room Bus · Telemetry · Pairing"]
        SIDECAR["Python Factory Sidecar<br/>Roadmap Tickets"]
    end

    subgraph Providers["Any Cloud or Local LLM"]
        OAI["OpenAI-Compatible<br/>OpenAI · OpenRouter · DeepSeek · vLLM"]
        CLAUDE["Anthropic Messages API"]
        GEM["Google Gemini v1beta"]
        OLL["Ollama / LM Studio Local"]
    end

    WEB --> Daemon
    TAURI --> Daemon
    THREADS <--> LOG
    BOARD <--> LOG
    FLEET <--> LOG
    HARNESS <--> LOG
    PTY --> LOG
    SIDECAR --> BOARD
    LLM --> OAI
    LLM --> CLAUDE
    LLM --> GEM
    LLM --> OLL
```

---

## 🚀 Quick Start

Pinned toolchain (do not float): **Rust `1.100.1`** ([`rust-toolchain.toml`](rust-toolchain.toml)), **Node.js `22.23.5`**, **pnpm `10.33.4`** ([`apps/web/package.json`](apps/web/package.json)).

### One-command local launch

```sh
# 1. Linux only (installs GTK/WebKit libraries required by Tauri compilation)
bash scripts/linux-desktop-deps.sh

# 2. Start jarvisd (127.0.0.1:7341) + React Web IDE (127.0.0.1:4173)
bash scripts/dev.sh
```

Open **[http://127.0.0.1:4173/threads](http://127.0.0.1:4173/threads)** — or jump directly to `/code`, `/board`, `/control-room`, `/fleet`, `/factory`, `/studio`, `/models`, or `/roster`.

### Load the sample event log

```sh
curl -fsS -X POST --data-binary @examples/events.jsonl \
  http://127.0.0.1:7341/v1/projects/jarvis/import
```

Then open **[http://127.0.0.1:4173/board?project=jarvis](http://127.0.0.1:4173/board?project=jarvis)**.

- Health check: `GET http://127.0.0.1:7341/v1/health` · Readiness: `GET http://127.0.0.1:7341/healthz`
- Production runbook: [`docs/ops/HOW_TO_RUN.md`](docs/ops/HOW_TO_RUN.md) (`scripts/smoke-prod.sh` validates the production boot path; sample log at [`docs/evidence/prod/smoke-prod.txt`](docs/evidence/prod/smoke-prod.txt)).

<details>
<summary><strong>Manual startup &amp; daemon flags</strong></summary>

`scripts/dev.sh` builds `target/debug/jarvisd`, binds `127.0.0.1:7341` unless `JARVIS_PORT` is set, stores logs under `${XDG_DATA_HOME:-$HOME/.local/share}/ide-jarvis` unless `JARVIS_DATA_DIR` is set, and runs Vite on `127.0.0.1:4173` (`JARVIS_WEB_PORT` overrides). If port 7341 is taken, `jarvisd` exits 2 with `port 7341 in use`.

```sh
# Terminal 1: Rust daemon
cargo build -p jarvisd
./target/debug/jarvisd --data-dir "$HOME/.local/share/ide-jarvis"

# Terminal 2: Web IDE
cd apps/web
pnpm install --frozen-lockfile
pnpm dev
```

`POST /v1/events` returns `401` unless `JARVIS_ORG_TOKENS` is set (`token=org_id,...`) and the request includes `Authorization: Bearer <token>`. Environment variables are documented in [`docs/ENV.md`](docs/ENV.md).

</details>

---

## 🧪 Testing & CI

Every push and pull request into `main` runs the full Rust + Playwright + Packaging + Branding matrix in [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

```sh
# Branding & Rust gate
bash scripts/check-no-t3-branding.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

# Web TypeScript + 45 Playwright / browser suites
cd apps/web
pnpm install --frozen-lockfile
pnpm exec playwright install chromium
pnpm typecheck
pnpm build
pnpm test
```

---

## 🗂️ Repository Layout

| Path | Description |
| :--- | :--- |
| [`crates/jarvisd`](crates/jarvisd) | Localhost Tokio + Axum daemon (`127.0.0.1:7341`) owning event logs, Threads & Code IDE APIs, Fleet & Autopilot, Control Room extras, LLM relay, and PTYs |
| [`crates/jarvis-harness`](crates/jarvis-harness) | FR-11 semantic harness versioning, diff/replay/rollout engine, plus multi-harness catalog & automatic task selector |
| [`crates/jarvis-board`](crates/jarvis-board) | 12-lane projection engine enforcing cross-family review and CI + owner merge gates |
| [`crates/jarvis-gateway`](crates/jarvis-gateway) | OS keychain credential storage and outbound secret/PII redaction hooks |
| [`crates/jarvis-agents`](crates/jarvis-agents) | Agent registry, custom hired agent persistence, and run lifecycle tracking |
| [`crates/jarvis-control`](crates/jarvis-control) | Real PTY sessions, scrollback search, and workspace process inspection |
| [`apps/web`](apps/web) | React 19 + Vite 8 web IDE (`/threads`, `/code`, `/board`, `/control-room`, `/fleet`, `/factory`, `/studio`, `/models`, `/roster`, `/universe`) |
| [`apps/desktop`](apps/desktop) | Tauri 2 desktop shell bundling `apps/web/dist` and attaching to `jarvisd` |
| [`factory/machines.json`](factory/machines.json) | Factory state names only (the Python sidecar clones the private factory at runtime with the user's own token) |
| [`docs/factory-os/`](docs/factory-os/) | Phase Zero repository audit, competitive capability matrix, and Factory OS architecture decisions |
| [`docs/pack/`](docs/pack/) | PRD, ADRs, event contract, design system, and Stage 1 story list ([`prd.json`](docs/pack/prd.json)) |
| [`docs/media/`](docs/media/) | Live-captured GIFs, snapshots, and vector hero banner for this README |

---

## 📦 Desktop Packaging & Releases

<details>
<summary><strong>Linux <code>.deb</code> package, macOS <code>Jarvis.app</code>, desktop smoke build &amp; release checksums</strong></summary>

#### Desktop smoke build

```sh
bash scripts/desktop-smoke.sh
JARVISD_BIN="$PWD/target/debug/jarvisd" ./target/debug/jarvis-desktop
```

The shell loads `apps/web/dist` and attaches to `127.0.0.1:7341` (reusing a healthy daemon if already running).

#### Linux `.deb` package

```sh
bash scripts/package-desktop.sh
bash scripts/smoke-desktop.sh
```

`apps/desktop` `pnpm build` runs `tauri build --bundles deb` with `JARVIS_DESKTOP_BUNDLE=1` so Vite emits relative asset URLs. Use `bash scripts/package-desktop.sh --no-bundle` to stop after release binaries.

#### macOS app

`scripts/package-mac.sh` builds a Tauri 2 `Jarvis.app` bundling the web client and `jarvisd` on macOS with Xcode (exits 2 on non-macOS). See [`docs/desktop/PACKAGE_MAC.md`](docs/desktop/PACKAGE_MAC.md). CI validates via `scripts/check-package-mac.sh`.

#### Release & checksums

```sh
scripts/version.sh
scripts/bump-version.sh X.Y.Z
scripts/smoke-jarvisd.sh
scripts/package-release.sh
scripts/check-release-checksums.sh --write dist/release/<version>
scripts/check-release-checksums.sh dist/release/<version>
```

See [`docs/RELEASE.md`](docs/RELEASE.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md).

</details>

---

## 🧭 Architectural Invariants & Current Status

### Rules that do not move

- **Append-only event truth**: Every view is a projection of the event log; adapters never write events directly.
- **Cross-family review & merge gates**: The board rejects reviews from the author's model family and blocks merges without green CI plus owner approval.
- **Sidecar isolation**: The software factory runs as a Python sidecar; tickets are written only through `apps.roadmap_update` with the version token.
- **Honest surfaces**: Unconnected live stubs stay clearly labeled `MOCK` on screen; no upstream editor brand names appear anywhere outside `docs/pack/` (`scripts/check-no-t3-branding.sh` enforces this in CI).
- **Voice targets**: `gpt-realtime-2`, Gemini 3.8 Live, and ElevenLabs ElevenAgents (`gemini-live-2.5-flash-native-audio` is explicitly refused).
- **Clean repository**: No committed secrets, no vendored private software factory, and no code copied from restricted or non-commercial repos.

### What is still blocked in Stage 1

US-011, US-014, and US-023 remain `passes: false` with `BLOCKED` notes in [`docs/pack/prd.json`](docs/pack/prd.json) because live `claude` and `codex` CLI logins are not present on the build environment `PATH` (so a real external CLI login session and two-agent Stage 1 recording cannot run headless here). See [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md) and [`docs/evidence/stage-1/README.md`](docs/evidence/stage-1/README.md) for full details.

---

<div align="center">
  <sub>Canonical branch: <code>main</code> · Historical pre-consolidation state preserved under tag <code>archive/pre-consolidation</code></sub>
</div>
