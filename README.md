<div align="center">

<img src="docs/media/hero-banner.svg" alt="IDE Jarvis — Agentic IDE for Coding Agent Fleets" width="100%" />

<br />

[![CI](https://github.com/mysticalsin/ide-jarvis/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mysticalsin/ide-jarvis/actions/workflows/ci.yml)
[![Package Mac](https://github.com/mysticalsin/ide-jarvis/actions/workflows/package-mac.yml/badge.svg?branch=main)](https://github.com/mysticalsin/ide-jarvis/actions/workflows/package-mac.yml)
[![Rust 1.100.1](https://img.shields.io/badge/Rust-1.100.1-f97316?style=flat-square&logo=rust&logoColor=white)](rust-toolchain.toml)
[![React 19 + Vite 8](https://img.shields.io/badge/React_19-Vite_8-38bdf8?style=flat-square&logo=react&logoColor=white)](apps/web/package.json)
[![Tauri 2](https://img.shields.io/badge/Desktop-Tauri_2-8b5cf6?style=flat-square&logo=tauri&logoColor=white)](apps/desktop)
[![Web E2E](https://img.shields.io/badge/Playwright_E2E-42_Suites-10b981?style=flat-square&logo=playwright&logoColor=white)](apps/web/package.json)
[![Any LLM](https://img.shields.io/badge/LLMs-OpenAI%20%7C%20Claude%20%7C%20Gemini%20%7C%20Ollama-06b6d4?style=flat-square)](crates/jarvisd/src/llm.rs)

<p>
  <strong>One person commanding a fleet of coding agents from idea to merged PR.</strong><br />
  Event-sourced Rust daemon (<code>jarvisd</code>) · React web IDE · Tauri 2 desktop shell · Dark &amp; Light AstroCortex UI
</p>

<p>
  <a href="#-live-walkthrough"><strong>Live Demos</strong></a> ·
  <a href="#-snapshot-gallery"><strong>Snapshot Gallery</strong></a> ·
  <a href="#-why-ide-jarvis"><strong>Capabilities</strong></a> ·
  <a href="#-architecture"><strong>Architecture</strong></a> ·
  <a href="#-quick-start"><strong>Quick Start</strong></a> ·
  <a href="#-testing--ci"><strong>Testing &amp; CI</strong></a>
</p>

</div>

---

## 🎬 Live Walkthrough

> All GIFs and snapshots below are captured directly from a live `jarvisd` daemon and the React web client in Chromium — no mockups.

<div align="center">
  <img src="docs/media/demo-tour.gif" alt="IDE Jarvis full interactive walkthrough: 12-lane board, Card Inspector, Dark/Light theme, 2D Factory Canvas, Visual Harness Studio, and Models & LLMs Hub" width="100%" />
  <br />
  <sub>
    <strong>Full IDE Tour</strong> — 12-Lane Event Board · Card Inspector with Auto-Selected Harness · Instant Dark ↔ Light Theme · 2D Workflow Canvas · Visual Harness Studio · Models &amp; LLMs Hub
  </sub>
</div>

---

## ⚡ Why IDE Jarvis

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🧭 12-Lane Event-Sourced Board</h3>
      Every view is a projection of an append-only event log. Track tasks from <strong>Ideas → Specced → Ready → Working → Needs you → In review → QA → Ready to merge → Shipped</strong> with live overlap/conflict intelligence, left-rail thread priority, and keyboard-first navigation.
    </td>
    <td width="50%" valign="top">
      <h3>🧬 Visual Harness Studio &amp; Auto-Routing</h3>
      Visualize any agent harness as an interactive <strong>5-stage execution blueprint</strong>, build new harnesses with clickable palettes (zero JSON), and let IDE Jarvis <strong>automatically select the right harness</strong> for every task by type, keywords, file paths, and board lane — with persistent manual overrides.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🔀 2D Drag-and-Drop Workflow Canvas</h3>
      Compose multi-agent graphs visually on a zoomable 2D canvas with live Bezier wires, node inspection, custom hired agents in the dock, reusable templates (<code>Seven-agent chain</code>, <code>Bug fix loop</code>, <code>Software factory 12-stage</code>), and persistent graph storage.
    </td>
    <td width="50%" valign="top">
      <h3>🔌 Connect Any Cloud or Local LLM</h3>
      Native wire support for <strong>OpenAI-compatible</strong>, <strong>Anthropic</strong>, <strong>Google Gemini</strong>, and <strong>Ollama</strong> across 12 one-click presets (OpenRouter, DeepSeek, Groq, xAI Grok, LM Studio, vLLM, LiteLLM, etc.). Keys stay in OS keychain / env / session memory with outbound secret redaction and a Live Playground.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🛡️ Cross-Family Review &amp; Merge Gates</h3>
      The board engine (<code>crates/jarvis-board</code>) enforces structural engineering discipline: reviews from the author's own model family are rejected, and merges require green CI plus explicit owner approval.
    </td>
    <td width="50%" valign="top">
      <h3>🦀 Rust Speed + Tauri 2 Desktop</h3>
      Built around a localhost Rust + Tokio + Axum daemon (<code>jarvisd</code>), isolated Git worktrees per card, real PTY Control Room sessions, FR-11 versioned harness replay, and native Linux <code>.deb</code> / macOS Tauri 2 packaging.
    </td>
  </tr>
</table>

---

## 🎥 Interactive Feature Demos

### 1. Visual Harness Designer & Automatic Task Selection

Visualize harnesses as a live 5-stage loop (**Task Triggers → Brain & Policy → Skills & Tools → Guardrails & Budget → Stop Gates**), build custom harnesses with toggle pills and sliders, and test automatic task matching live with full match-reason explanations and a candidate scoreboard.

<div align="center">
  <img src="docs/media/demo-harness-auto.gif" alt="Visual Harness Studio live auto-selector routing Bugfix, Security, UI, QA, and custom Postgres migration tasks" width="100%" />
</div>

### 2. Interactive 2D Drag-and-Drop Factory Workflow Canvas

Arrange multi-agent execution graphs directly on the 2D canvas, drag nodes smoothly with real-time Bezier wire routing, drop custom hired agents from the dock, inspect node settings, and zoom/fit large pipelines.

<div align="center">
  <img src="docs/media/demo-workflow-canvas.gif" alt="Interactive 2D Factory Workflow Canvas with smooth node dragging, live Bezier edges, inspector, and zoom controls" width="100%" />
</div>

### 3. Universal Multi-LLM Connector & Live Playground

Connect OpenAI, Anthropic Claude, Google Gemini, OpenRouter, Ollama, LM Studio, DeepSeek, Groq, xAI Grok, Mistral, Together AI, or any custom gateway in seconds — probe live endpoints for model discovery and test completions with automatic secret scrubbing.

<div align="center">
  <img src="docs/media/demo-llm-hub.gif" alt="Universal Models & LLMs Studio switching provider presets, probing endpoints, and sending a live privacy-scrubbed prompt" width="100%" />
</div>

---

## 📸 Snapshot Gallery

### Dark & Light Mode — 12-Lane Command Board + Auto-Harness Inspector

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-board-dark.png" alt="IDE Jarvis Board Command Center in AstroCortex Dark Mode" width="100%" />
      <p align="center"><sub><strong>AstroCortex Dark</strong> — Fleet strip, live overlap risk, Needs-You approval &amp; Auto-Selected Harness</sub></p>
    </td>
    <td width="50%">
      <img src="docs/media/shot-board-light.png" alt="IDE Jarvis Board Command Center in AstroCortex Light Mode" width="100%" />
      <p align="center"><sub><strong>AstroCortex Light</strong> — Same unified token system, one-click theme toggle</sub></p>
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
        WEB["Web IDE<br/>12-Lane Board · Workflow Canvas<br/>Harness Studio · Models Hub · Roster"]
        TAURI["Tauri 2 Desktop<br/>apps/desktop"]
    end

    subgraph Daemon["jarvisd (Rust · Tokio · Axum · 127.0.0.1:7341)"]
        LOG[("Append-Only Logs<br/>events.jsonl · harness.jsonl<br/>profiles.jsonl")]
        BOARD["Board & Merge Engine<br/>Cross-Family Review + CI Gates"]
        HARNESS["Harness Studio &<br/>Auto Task Router"]
        LLM["Multi-Protocol LLM Connector<br/>Keychain + Privacy Redaction"]
        PTY["PTY Control Room &<br/>Git Worktrees"]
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
    BOARD <--> LOG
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

Open **[http://127.0.0.1:4173/](http://127.0.0.1:4173/)** (or `/board`, `/factory`, `/studio`, `/models`, `/roster`, `/control-room`).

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

# Web TypeScript + 42 Playwright / browser suites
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
| [`crates/jarvisd`](crates/jarvisd) | Localhost Tokio + Axum daemon (`127.0.0.1:7341`) owning all event writes, LLM relay, harness routes, and PTY sessions |
| [`crates/jarvis-harness`](crates/jarvis-harness) | FR-11 semantic harness versioning, diff/replay/rollout engine, plus multi-harness catalog & automatic task selector |
| [`crates/jarvis-board`](crates/jarvis-board) | 12-lane projection engine enforcing cross-family review and CI + owner merge gates |
| [`crates/jarvis-gateway`](crates/jarvis-gateway) | OS keychain credential storage and outbound secret/PII redaction hooks |
| [`crates/jarvis-agents`](crates/jarvis-agents) | Agent registry, custom hired agent persistence, and run lifecycle tracking |
| [`crates/jarvis-control`](crates/jarvis-control) | Real PTY sessions, scrollback search, and workspace process inspection |
| [`apps/web`](apps/web) | React 19 + Vite 8 web IDE (Board, 2D Workflow Canvas, Harness Studio, Models Hub, Roster, Control Room, Brain/Universe) |
| [`apps/desktop`](apps/desktop) | Tauri 2 desktop shell bundling `apps/web/dist` and attaching to `jarvisd` |
| [`factory/machines.json`](factory/machines.json) | Factory state names only (the Python sidecar clones the private factory at runtime with the user's own token) |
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
