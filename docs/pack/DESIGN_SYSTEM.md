# Jarvis design system

Four sources, one look:

| Source | What Jarvis takes | What it does not take |
|---|---|---|
| **the upstream editor / T4** | The structure: left rail of projects and threads, centre work area, right inspector, chat-first agent UX, quiet chrome, keyboard first | upstream editor name, logo and brand assets (trademark policy) |
| **Macro** | Density and speed: keyboard-driven everything, linked objects with backlinks, @-mentions, fast list views | Any code or assets (AGPL). Ideas only |
| **jarvis2.0** | The presence: near-black canvas, sky-blue particle orb that breathes with speech and changes colour with state | Its code (non-commercial license). The orb is rebuilt from this spec |
| **AstroCortex** | The Universe and Brain views: a 3D universe where notes become stars and folders become galaxies, which folds into a brain view, plus a "Watch it grow" replay on the G key | Its screenshots, icon or rendering code. Jarvis renders its own data its own way |
| **Software factory `surface.py`** | Semantic status colours (pass, fail, wait), radius 2 px, prose at 65ch, "no motion without a cause" | Its light page palette for the app chrome |

## Identity

Every real agent has an avatar. The board, any lane, and any card show who is working that card. Identity is the name, the avatar, and the model family, and it comes only from events in the log. Do not invent agents or activity. A placeholder face is labeled MOCK on screen. Do not add decoration that fights these tokens.

## Tokens

Dark is the default (Jarvis lives under the stars); light mode keeps the same semantics.

| Token | Dark | Light | Use |
|---|---|---|---|
| `--bg` | `#050508` | `#f4f6f8` | App background (jarvis2.0 canvas; factory light bg) |
| `--panel` | `#0b0d12` | `#fbfcfd` | Panes |
| `--panel-2` | `#11141b` | `#eef2f5` | Raised: inspector, popovers |
| `--line` | `#1c222c` | `#d5dde3` | Hairlines |
| `--ink` | `#e6ebf0` | `#16202b` | Text (factory ink) |
| `--muted` | `#9aa6b2` | `#4e5b68` | Secondary text |
| `--accent` | `#4ca8e8` | `#1f5fa8` | Jarvis blue: focus, selection, the orb at rest |
| `--accent-hot` | `#6ec4ff` | `#2f7fd0` | Orb thinking, live agent |
| `--pass` | `#6dcea0` | `#1d7a4c` | Gate passed, merged (factory) |
| `--fail` | `#ffb4ab` | `#9d221c` | Gate failed, blocked (factory) |
| `--wait` | `#e6c07a` | `#8a5a00` | Needs you, waiting (factory) |
| `--star` | `#ffffff` | n/a | Universe view highlight |
| `--radius` | 2 px panes, 6 px controls | same | Factory frame radius for panes |
| `--sans` | system-ui, -apple-system (SF Pro on Mac) | same | UI |
| `--mono` | ui-monospace, SF Mono, Menlo | same | Code, terminals, ids |

Card colour follows the factory's `chief.colour()`: green border = one-key decision ready, yellow = needs judgment, red = blocked or failing.

## Motion rules

1. Motion only when something happened: an event arrived, a card moved, an agent spoke. No idle decoration except the orb's slow breathing.
2. Card moves animate 180 ms along the lane path, so the eye can follow work moving.
3. Respect `prefers-reduced-motion`: the Universe holds still, the orb pulses opacity only.

## The orb (presence)

Clean-room spec from the jarvis2.0 look: a hollow sphere of a few hundred particles, joined by faint lines when two drift close, a bright rim on the lower edge. States and colours: idle `--accent`, listening grows 8%, thinking shifts to `--accent-hot`, speaking swells with the audio envelope, attention (a card entered Needs you) pulses `--wait` three times. Size in the title bar: 22 px; full-screen in voice mode. Rendered with WebGL; a static SVG fallback.

## Universe mode (Cmd+7): the fleet as a sky

Taken from AstroCortex's idea, applied to code and agents instead of notes.

| Thing | Rendered as | Data source |
|---|---|---|
| Project | A galaxy cluster | Project registry |
| Repository | A galaxy | Repo registry |
| Folder | A spiral arm or a cluster within the galaxy | File tree |
| File | A star; size = lines, brightness = recent churn | Git + file watcher |
| Import or call | A faint filament between stars | CodeGraph edges |
| Agent | A comet with a short trail, moving to the files it reads (blue) and writes (white) | Agent activity events (claude-code-filetree idea) |
| Card in Needs you | Its comet pulses `--wait` and stops | Board |
| Gate failure | The touched stars flash `--fail` once | Gate events |
| Two agents heading to the same files | The overlap glows before they collide | Conflict prediction (M8) |

Interactions: scroll to zoom from galaxy to star; click a star to open the file; click a comet to open its card; type to search (stars matching light up, the rest dim); press **G** for "Watch it grow", a replay of the project's history from the event log and git, stars appearing as files were created and comets tracing each card's path.

## Brain mode (Cmd+8): memory folded

The Universe folds into a brain, as in AstroCortex: the same stars regroup by meaning instead of by folder.

| Thing | Rendered as | Data source |
|---|---|---|
| Hindsight memory bank | A lobe (user, project, agent role) | Hindsight banks |
| Memory or decision | A neuron | Hindsight retain records, ADRs |
| Lesson | A bright neuron; brightness = measured effect; dim lessons are about to be retired | Factory lessons register, `learn.py` |
| Recall during a run | A spark along the path from the agent to the memories it pulled | Recall events |
| Link | A synapse | Backlinks (M16), factory `graph.py` lineage |

The fold animates 900 ms, once, on mode switch; reduced motion swaps without animation.

**Bonus:** AstroCortex works on Obsidian vaults, and your tickets and second brain live in TOTO OS, which is an Obsidian vault. Brain mode can show the vault's notes next to code memory, so a decision in your vault links to the card and the commit it produced.

## Implementation notes

- Rendering: three.js with instanced points for stars and line segments for filaments; target 60 fps at 10,000 stars on an M-series Mac (to benchmark). The force layout runs in a Web Worker; if profiling shows it is the hot spot, port it to Rust compiled to WASM (RUST_AND_SPEED.md).
- Every view is a projection of the event log, like the board. The Universe never invents motion: a comet moves only on an activity event.
- Accessibility: every Universe and Brain interaction has a list-view equivalent; WCAG 2.2 AA for all chrome.
