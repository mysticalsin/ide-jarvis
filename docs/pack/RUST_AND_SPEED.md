# Rust where it pays, and how to get the big multipliers

Your direction: keep the T3 and Macro design, put Rust wherever it counts, aim for 100,000x.

**The honest frame.** Rewriting code in Rust typically buys 2x to 100x on CPU-bound hot paths, often less on I/O-bound ones. Nobody gets 100,000x from a language. The very large multipliers come from **not doing work**: incremental computation, caching, never re-sending context, avoiding a human wait. Jarvis stacks both. Every number below is an expected range to verify, not a measurement. Each row has a gate that must show the gain on recorded workloads before the old path is removed (rust-anything for whole components, fast-anything for single functions; both run the replay and refuse a slower or different port).

## The multiplier stack

| Layer | Technique | Where it lands | Expected gain (to verify) |
|---|---|---|---|
| 1. Human time | Needs-you lane, batched approvals, voice approvals, auto lane for reversible work | Board | The biggest one: agents waiting hours on a missed prompt drop to minutes |
| 2. Avoided model calls | Tracely-style recorded replay ($0 per eval run), factory `delegate.py` (bulk reads to a cheap worker), CodeGraph surgical context instead of whole files, semantic-router tiers | Harness, gateway | 10x to 100x fewer expensive tokens per task |
| 3. Avoided recomputation | Event-sourced projections updated incrementally; CodeGraph incremental index on file change; gate result cache keyed by tree hash (skip gates whose inputs did not change) | jarvisd | 10x to 1,000x on repeat runs |
| 4. Parallelism | Gates run concurrently (the factory already marks `serial` gates); one workspace per card; parallel agents | Gate runner, workspaces | Near-linear in cores and agents |
| 5. Rust hot paths | Table below | jarvisd | 2x to 100x per path |
| 6. GPU rendering | xterm.js WebGL renderer for terminals; WebGL or WebGPU for Universe and Brain views; virtualised lists for the board | Client | Smooth at thousands of nodes and 20+ terminals |
| 7. Startup | Golden-snapshot microVMs (Firecracker restore), warm worktree pool, Tauri instead of Electron | Workspaces, shell | Seconds instead of minutes per new workspace |

## What goes in Rust (and what does not)

| Component | Language | Why | Gate before switching |
|---|---|---|---|
| Event log, fan-out, board projection | **Rust** | Every UI update flows through it | Board update p95 < 250 ms at 20 agents (benchmark in repo) |
| PTY manager and terminal streams | **Rust** | Throughput and persistence; 20+ concurrent streams | 50 MB/s on one pane without UI freeze |
| File watching, diffs, search | **Rust** (`notify`, an imara-diff style differ, ripgrep's `grep` crates) | Large repos, constant change | Diff of a 10k-file worktree under budget |
| Workspace manager, Firecracker host agent | **Rust** | Process and VM control, cgroups, snapshots | Isolation tests + restore time measured |
| Gate runner and cache | **Rust** orchestrates; gates stay whatever language they are | Parallel scheduling, hashing | Same verdicts as the factory's `gates.py` on 100 recorded runs |
| Line checks (secrets, conflict markers, stubs) | **Port to Rust** from `linechecks.py` with fast-anything | Runs on every edit | fast-anything replay: identical findings, faster |
| Privacy router | **Rust** (already, `zds-privacy-router`) | Sits on every prompt | Existing |
| Local voice TTS | **Rust** with ONNX runtime (Kokoro) | Latency | First audio < 300 ms locally |
| Local voice STT | **Swift** (WhisperKit) | Apple Neural Engine access | Word error rate and latency logged |
| Web client UI | **TypeScript + React** | Keep T3's design and code; Rust in the browser gains nothing for UI chrome | Interaction budgets in PRD section 9 |
| Universe and Brain views | **TypeScript + WebGL** (three.js) now; Rust to WASM for the layout solver if profiling says so | Visual work lives on the GPU; the force layout is the CPU hot spot | 60 fps at 10k stars on an M-series Mac |
| Agent provider layer | **TypeScript** (T4 sidecar) until profiled | Works today, tracks T3 upstream | Port only if it causes a budget miss |
| Factory engine | **Python** (your repo) | 2,060 passing tests; it is the rule source | Port single functions only, with fast-anything, when profiled |
| Hindsight, CodeGraph | Their own stacks, as services | Not ours to rewrite | n/a |

## The rule

A component moves to Rust when a benchmark in the repo shows it is the bottleneck, and the port passes byte-identical replay plus the speed check. Everything else stays where it is. That rule is what makes a 100x claim believable to anyone you show it to.

## Checks in jarvisd

`crates/jarvis-speed` compares a submitted sample with the jarvisd rows in the table above. `jarvisd` serves that report at `GET /v1/speed/budgets`. A budget with no sample stays `not_measured`, and the suite stays uncleared until every row is `within_budget`. The diff row has no numeric ceiling in this note, so a recorded duration does not meet the budget. See `docs/pack/stage-2-rust-speed.md`.
