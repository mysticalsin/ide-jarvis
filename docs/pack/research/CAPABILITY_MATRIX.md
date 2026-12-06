# Capability matrix

**Y** = seen in source or README during this audit. **P** = partial. **N** = not found. **?** = not checked. Commercial IDEs (Cursor, Windsurf, Kiro, Claude Code desktop) are left out on purpose: their features change monthly and I could not verify them from source. Check their changelogs before claiming any gap against them in public.

| Capability | T4 / the upstream editor | Orca | Orchestrator.inc | Kandev | OpenBot | LoopForge | Macro | Armada | SW Factory | Tracely | **Jarvis target** |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Many agent CLIs behind one UI | Y | Y | Y | Y | Y (frameworks) | Y (10 CLIs) | P | Y | P | N | **Y** (ACP + CLI adapters) |
| Worktree per task | Y | Y | Y | Y | N | P | ? | Y | Y | N | **Y** |
| Container sandbox per task | N | ? | ? | ? | Y (gVisor option) | Y (Docker) | Y (Incus) | N | P (cloud) | N | **Y** |
| Firecracker microVM per task | N | N | N | N | N | N | **Y** (golden snapshots, hibernation) | N | N | N | **Y** (clean-room) |
| Agent status board | N | P (4 buckets) | Y (PR, CI, review lanes) | Y (kanban + pipeline) | N | P (loop nodes) | N | P (dashboard) | P (Swarm page, no lanes) | N | **Y** (12 lanes) |
| Idea backlog and spec lanes on the same board | N | N | N | P | N | P (requirements) | N | N | Y (states, no UI) | N | **Y** |
| Reviewer must be another model family | N | N | P (reviewer agent) | ? | N | P (separate roles) | N | ? | **Y** (law) | N | **Y** (board rejects) |
| CI failure routed back to branch owner | N | ? | **Y** | ? | N | P | N | ? | Y | N | **Y** |
| Merge queue across repos | N | ? | P | Y | N | N | N | **Y** | P | N | **Y** + conflict prediction |
| Human approval gates | P | P | Y | Y | **Y** | **Y** (human-gate nodes) | P | Y | **Y** (Chief lanes) | N | **Y** |
| Long-term memory | N | N | N | N | P | P (knowledge) | Y (team memory) | P | P (progress, lessons) | N | **Y** (Hindsight) |
| Lessons measured for effect, removed when useless | N | N | N | N | N | P (RSI metrics) | N | ? | **Y** (`learn.py`) | N | **Y** |
| Harness versions, replay, gradual rollout | N | N | N | N | N | **Y** (RSI: replay, 50% gray) | P | N | P | P | **Y** |
| Failing production trace becomes a regression test | N | N | N | N | N | N | N | N | P | **Y** | **Y** |
| Live visual workflow canvas | N | N | N | P | N | **Y** | N | N | N | N | **Y** |
| Voice control | N | N | N | N | P (mic support) | N | P (calls) | N | P (cockpit) | N | **Y** |
| PII and secret scrubbing before prompts leave | **Y (T4)** | N | N | N | P | N | Y (DLP service) | N | N | N | **Y** |
| Policy-based model routing | P | N | P (per task) | P | Y | P | Y | Y | **Y** (tiers) | N | **Y** (semantic router) |
| Semantic code graph | N | N | N | N | N | N | P | N | P (symbol graph) | N | **Y** (CodeGraph) |
| Plain-English architecture map | N | N | N | N | N | N | N | N | Y (architecture.html) | N | **Y** (Floorplan-style) |
| ETA from own history | N | N | N | N | N | N | N | N | N | N | **Y** |
| Same backend for web, desktop and phone | Y | Y | Y | Y | Y | Web | Y | Y | N | Web | **Y** |
| Rust core | N (TS/Effect) | N (TS) | N (Go) | N (Go) | P | N (Go) | **Y** | N (C#) | N (Py) | N (Py) | **Y** |

## Where Jarvis is genuinely new (as far as this audit can tell)

1. One board from idea to learned, where cards move only on evidence and the factory's laws are enforced by the board itself.
2. ETA from the project's own history, with an honest "not enough history".
3. Lesson effectiveness measured in production (from your factory) combined with LoopForge-style replay and gray rollout for harness changes.
4. Conflict prediction before an agent starts, from CodeGraph ownership plus open branches, so two agents are never sent into the same files.
5. Privacy pre-router on every outbound prompt, in an IDE.
6. Voice as a first-class control surface for the fleet ("what needs me?", "approve the auth merge").

Each of these exists in pieces somewhere. None of the audited tools combines them.
