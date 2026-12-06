# What people hate about today's agentic IDEs

Method: the `replica-entrepreneur` skill (Jakeschincariol/replica-skill), run on real comments. I pulled 1,089 Hacker News comments from 2026-01-01 to 2026-12-06 through the official HN Algolia API, using 30 queries about Cursor, Claude Code, Codex, Windsurf, worktrees, parallel agents, review, sandboxes and harnesses. The skill's `reviews.py` sorted them into 13 IDE-specific themes (`raw/themes-ide.json`). Raw data: `raw/reviews.csv`, ranked report: `raw/feedback.md`, quote pull: `raw/quotes.md`.

## Read this before using the numbers

- **One source.** Reddit returned HTTP 403 from the build environment, and App Store, G2 and Trustpilot were not collected. The skill marks every theme "thin" for that reason, and that label is correct.
- **The queries bias the shares.** I searched for "worktree" and "parallel agents", so those themes come out big. Use the ranking to set direction. It does not measure the market.
- HN skews toward senior, terminal-first developers. Non-developer builders (Floorplan's audience) are under-represented.

**Next step to make this decision-grade:** add Reddit (official API), the Cursor and Claude Code GitHub issue trackers, and G2 reviews, aiming for 300+ items across 3+ sources, and rerun `reviews.py`.

## Ranked themes (1,089 comments)

| Rank | Theme | Comments | Share | Jarvis answer |
|---|---|---|---|---|
| 1 | Running many agents in parallel is chaos: terminals, tabs, worktrees | 261 | 24% | Board + terminal fleet + automatic worktree or microVM per card |
| 2 | No visibility into what agents are doing or did (request) | 140 | 13% | Event-sourced board, timeline, waterfall, replay |
| 3 | Context loss and amnesia between sessions | 136 | 12% | Hindsight banks per project, agent and user; scoped lesson retrieval |
| 4 | Code quality drift and AI slop | 128 | 12% | Factory gates, laws, two-family review, ratchet |
| 5 | Cost, usage limits, unpredictable pricing | 119 | 11% | Semantic router tiers, live cost per card, budgets per mission |
| 6 | Agents doing destructive things on the host | 114 | 10% | Workspace per card (worktree, gVisor container or Firecracker microVM), egress policy, guard hook |
| 7 | Babysitting: agents stall on permission prompts and questions | 83 | 8% | "Needs you" lane sorted by wait time, batched approvals, voice approvals, policy auto-approve for reversible work |
| 8 | Editor slowness, Electron bloat, crashes | 62 | 6% | Rust core daemon, Tauri shell, budgets in the NFRs |
| 9 | Agents collide: merge conflicts and overlapping edits | 54 | 5% | File ownership claims, conflict prediction before work starts, merge coordinator |
| 10 | Lock-in to one model or vendor | 27 | 2% | ACP plus every major CLI, BYO keys, router |
| 11 | Rules files ignored | 18 | 2% | Laws become checks; lessons that do not change behaviour get removed |
| 12 | Fake success: claims done, tests faked | 12 | 1% | "Done" only from gate evidence; the agent's own claim moves nothing |
| 13 | Reviewing agent output is the bottleneck | 7 | 1% | Review queue with risk ranking, evidence packets, other-family pre-review |

## In their words (verbatim, linked)

**Coordination, not compute, is the limit**
- "I've been running multiple Claude code sessions in parallel and found the bigger bottleneck eventually becomes coordination rather than compute or use limits." ([2026-11-28](https://news.ycombinator.com/item?id=50676519))
- "I kept forgetting which agent was working on which branch/worktree, which sessions were waiting for me, and which changes I still needed to review among the many chats I have open." ([2026-11-02](https://news.ycombinator.com/item?id=50343932))

**Merge conflicts are left to the human**
- "one issue I've seen with other tools doing worktree stuff is they don't deal with merge conflicts automatically." ([2026-05-22](https://news.ycombinator.com/item?id=48238822))
- "I select tasks for each tree that are unlikely to have merge conflicts." ([2026-09-01](https://news.ycombinator.com/item?id=49516365))
- "I switched to pi the first time Claude decided to get itself stuck in a loop with a bunch of work trees, sub agents and unresolvable merge conflicts." ([2026-11-08](https://news.ycombinator.com/item?id=50415388))

**Babysitting**
- "I couldn't even find a way to stop annoying permission prompts for files outside the workspace folder." ([2026-11-28](https://news.ycombinator.com/item?id=50676256))
- "I spend most of my time babysitting agents." ([2026-01-27](https://news.ycombinator.com/item?id=46778468))

**Memory and rules**
- "I find that if I leave an instruction in AGENTS.md to "do not do X", there's a good chance the agent will forget it." ([2026-09-20](https://news.ycombinator.com/item?id=49775194))
- "I noticed it’d regularly ignore CLAUDE.md & Claude rules." ([2026-08-26](https://news.ycombinator.com/item?id=49444672))

**Sandboxes**
- "I would never ever let an agent run arbitrary unvetted commands on a host holding valuable data (that's what disposable sandbox VMs are for)." ([2026-11-17](https://news.ycombinator.com/item?id=50531373))

**Boards people are hand-building**
- "I've been looking for a basic harness that uses a kanban board for durable agent handoff." ([2026-10-18](https://news.ycombinator.com/item?id=50137381))
- "It took me like 500k tokens to vibe a similar kanban board for OpenCode desktop (I took orca and herdr as references)." ([2026-11-08](https://news.ycombinator.com/item?id=50415125))

## Unsolved jobs (positioning)

1. **Running a fleet, not a chat.** Every tool is still built around one conversation. People run 3 to 10 agents and lose track.
2. **Getting from "agent says done" to "safely merged".** Review, QA, CI, conflicts and approval live in five different places.
3. **An IDE that gets better at your codebase every week.** Lessons are text files agents ignore; nothing measures whether a lesson works.

Suggested angle: *For developers running more than two coding agents who lose track of what is working, what is waiting on them and what is safe to merge, Jarvis is the one board where every agent's work moves from idea to merged on evidence, in an IDE that learns from every run.*
