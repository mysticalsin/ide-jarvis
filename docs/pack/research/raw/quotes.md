## review_bottleneck
- 2026-09-11 | I can see how the situation is annoying there; I've had a similar frustration when doing manual code review for someone's obviously AI-slop PR only to have their bot auto-respond to my comments. | https://news.ycombinator.com/item?id=49659979
- 2026-05-22 | I'll happily respond to AI slop PRs with AI slop code reviews / comments. | https://news.ycombinator.com/item?id=48239894
- 2026-03-15 | I'd love to hear how other teams are handling the review bottleneck as AI accelerates code generation, or any critiques on the workflow. | https://news.ycombinator.com/item?id=47390397
## parallel_chaos
- 2026-12-05 | I just need them to all be warmed up to every (often short lived in this era) worktree so I can jump in when things are ready, then leave to something else. | https://news.ycombinator.com/item?id=50769018
- 2026-12-04 | I'm working across like 3 to 5 worktrees at a time, so VSC makes it easier to see what's going on across each. | https://news.ycombinator.com/item?id=50754706
- 2026-12-03 | It's my first foray into a multiplexor with a GUI client (been using screen and tmux for a very long time). | https://news.ycombinator.com/item?id=50752111
- 2026-12-03 | I had a cheap model (DeepSeek through OpenCode) audit the code in parallel: four agents, each in its own git worktree and branch, each given a list of suspected bugs and told to confirm every one with a test before fixing it. | https://news.ycombinator.com/item?id=50745435
- 2026-12-02 | You can split tabs and panes by git worktrees, and we provide hotkey to access the agents. | https://news.ycombinator.com/item?id=50727910
- 2026-11-28 | I've been running multiple Claude code sessions in parallel and found the bigger bottleneck eventually becomes coordination rather than compute or use limits. | https://news.ycombinator.com/item?id=50676519
## merge_conflicts
- 2026-11-08 | I switched to pi the first time Claude decided to get itself stuck in a loop with a bunch of work trees, sub agents and unresolvable merge conflicts. | https://news.ycombinator.com/item?id=50415388
- 2026-09-21 | Also working with parallel sandboxes is a must: I use a manger session that read/write the issues from Notion and dispatch them to workers, it handles similar work to the same box to minimize merge conflicts. | https://news.ycombinator.com/item?id=49784990
- 2026-09-01 | If I want to run multiple sessions in parallel in claude code and codex, I use multiple worktrees, and I select tasks for each tree that are unlikely to have merge conflicts. | https://news.ycombinator.com/item?id=49516365
- 2026-06-13 | I can't even manually resolve the merge conflicts alone that happen between my code and that of everyone else submitting code at agent speed in my team's repo. | https://news.ycombinator.com/item?id=48513360
- 2026-05-22 | Also - one issue I've seen with other tools doing worktree stuff is they don't deal with merge conflicts automatically. | https://news.ycombinator.com/item?id=48238822
- 2026-04-21 | I've found agents like Claude are absolute ass at fixing any halfway complex merge conflict. | https://news.ycombinator.com/item?id=47844045
## babysitting
- 2026-12-01 | Of course it depends on the exact circumstances, like if it's a wider feature and I'm not babysitting the agent too much I let it cook. | https://news.ycombinator.com/item?id=50712264
- 2026-12-01 | How I work: no hand-holding, VERY fast learner, one-man team Available immediately: open to full-time, contract-to-hire, or paid trial engagements. | https://news.ycombinator.com/item?id=50716764
- 2026-12-01 | But I just don't find myself babysitting agent code to the extent that this kind of thing is justified. | https://news.ycombinator.com/item?id=50719258
- 2026-11-28 | The Antigravity harness is much worse than Claude Code, I couldn't even find a way to stop annoying permission prompts for files outside the workspace folder. | https://news.ycombinator.com/item?id=50676256
- 2026-11-25 | On an aside I still don't think we are actually where these AI companies are claiming we are writing good software without developers, it feels like these things need a lot of babysitting. | https://news.ycombinator.com/item?id=50636665
- 2026-11-20 | Might as well leave the profession altogether is that babysitting crap is the last thing we do before replaced by AI supervisors of those same agents. | https://news.ycombinator.com/item?id=50569274
## context_loss
- 2026-11-06 | If (when) the VM will get compromised, I just wipe it off, and restart from scratch. | https://news.ycombinator.com/item?id=50391245
- 2026-11-02 | I kept forgetting which agent was working on which branch/worktree, which sessions were waiting for me, and which changes I still needed to review among the many chats I have open. | https://news.ycombinator.com/item?id=50343932
- 2026-10-16 | (also I'm not sure about common approaches to compaction, they make context window management tricky and cost more generated tokens) | https://news.ycombinator.com/item?id=50125999
- 2026-09-25 | In my case, the previous plan mode was too ephemeral, and I like having one source of “truth” that sits across context windows without loss/compaction. | https://news.ycombinator.com/item?id=49851148
- 2026-09-20 | I find that if I leave an instruction in AGENTS.md to "do not do X", there's a good chance the agent will forget it. | https://news.ycombinator.com/item?id=49775194
- 2026-09-06 | "With Astra, we’re introducing a new way for Codex to preserve and retrieve context when the context window fills. | https://news.ycombinator.com/item?id=49582882
## rules_ignored
- 2026-12-06 | I added this to my system wide CLAUDE.md (the only other thing there is instructions on how to reach our PII filtering DB proxy) and it seems to work well. | https://news.ycombinator.com/item?id=50780039
- 2026-08-26 | I churned off of Cursor for about a year to use Claude Code from spring 2025 to spring 2026 and I noticed it’d regularly ignore CLAUDE.md & Claude rules. | https://news.ycombinator.com/item?id=49444672
- 2026-06-21 | I don’t find a lot of benefit in explaining the project overall to Claude — I’ve deleted a lot of that explanation from my Claude.md because it didn’t seem to impact much. | https://news.ycombinator.com/item?id=48623577
- 2026-01-11 | What those files actually are: The files you noticed (AGENTS.md, GEMINI.md, CLAUDE.md, etc.) are auto-generated scaffolding from Task Master AI, a task management tool I use. | https://news.ycombinator.com/item?id=46581848
## fake_done
- 2026-03-31 | Couple that with an AI hallucinating an answer to the engineer who shipped this change, I'm not sure why people are so quick to discount this as a potential source of the issue. | https://news.ycombinator.com/item?id=47583224
- 2026-03-16 | The problem we kept seeing: memory-only solutions (Mem0, Zep) store context but hallucinate on retrieval. | https://news.ycombinator.com/item?id=47395179
- 2026-03-04 | I maintain open-source projects and got tired of reviewing "Agentic Slop"—PRs that contain hallucinated dependencies, unsafe memory pointers, and structural clones generated by AI tools. | https://news.ycombinator.com/item?id=47242860
## cost
- 2026-12-05 | So to me, you either make software that someone can easily make themselves, or you make hobbyist software like a custom expensive wooden table you are proud of and want to keep around. | https://news.ycombinator.com/item?id=50769104
- 2026-11-25 | Yes they make my eyes go squiffy, Once I understand what it means it it does what I want it to quite well and been impressed with the what it can do for the price (been the best value). | https://news.ycombinator.com/item?id=50636665
- 2026-11-07 | Claude code and codex are my go to ones, but I think github copilot has the best integration with VS Code, and until they switched to usage based pricing and became too expensive, github copilot was my favorite. | https://news.ycombinator.com/item?id=50407937
- 2026-11-05 | The catch is the data is probably sold, but given that it has saved me $300 this past month for non-sensitive work (game decompilation), the tradeoff is worth it. | https://news.ycombinator.com/item?id=50375312
- 2026-11-05 | Recently both of these providers started giving $200/mo in API credits, and OpenAI already gives free tokens, so I don't usually pay for this usage. | https://news.ycombinator.com/item?id=50373740
- 2026-11-05 | I was only using Opus 5.5 before as I wanted the highest quality, but using smaller models you can get much faster work, and the difference in price is dramatic. | https://news.ycombinator.com/item?id=50376352
## performance
- 2026-12-03 | I noticed Qwen3.8 in the Pi Agent Harness often used grep to find things, and it was extremely slow. | https://news.ycombinator.com/item?id=50742965
- 2026-12-02 | I wrote KSCrash (4.5k stars), the crash-reporting core that most independent iOS crash vendors were built on, and Sentry's first iOS SDK on top of it. | https://news.ycombinator.com/item?id=50735960
- 2026-11-10 | Just like I can have a fully passing unit test suite while my entire project crashes and burns, the benchmarks are only good to the degree they accurately represent real usage. | https://news.ycombinator.com/item?id=50443456
- 2026-10-02 | Like if I have a web-app running on the runner and the agent is navigating the web UI and then the runner (or the agent) crashes. | https://news.ycombinator.com/item?id=49932039
- 2026-09-22 | 99% of my work happens in the terminal now and JetBrains has been very slow to adapt. | https://news.ycombinator.com/item?id=49799699
- 2026-09-07 | They live in my `cli-ai-setup` repo alongside agent settings, git worktree tooling, iTerm workspace restoration (important, machines have to restart and crash sometimes), code review scripts, and machine setup guides. | https://news.ycombinator.com/item?id=49599741
## sandbox_safety
- 2026-12-03 | I just can't, just like the math problems being wiped out in the news, I've solved more tech problems in the last few months than in decades of programming. | https://news.ycombinator.com/item?id=50738839
- 2026-12-02 | I build agent systems — not wrappers around LLMs, but the runtime, policy engine, sandboxing, evals, and context management that decide whether an agent actually works in production. | https://news.ycombinator.com/item?id=50730520
- 2026-12-02 | I also wrote yoloAI ( https://github.com/kstenerud/yoloai ), a sandbox for coding agents in which credentials never enter the box and changes come back as a d | https://news.ycombinator.com/item?id=50735960
- 2026-11-22 | Disclosure: I am working an open-source KVM-based VMM for agent sandboxes, https://github.com/instavm/tarit | https://news.ycombinator.com/item?id=50597850
- 2026-11-19 | We have something like muse/instinct/dots equivalent built for our customers(GTM domain), so each of them gets an agent with a VM (sandbox - currently using daytona). | https://news.ycombinator.com/item?id=50556621
- 2026-11-17 | Personally, I would never ever let an agent run arbitrary unvetted commands on a host holding valuable data (that's what disposable sandbox VMs are for). | https://news.ycombinator.com/item?id=50531373
## visibility
- 2026-12-03 | Our clients are increasingly leaning on agents to do most of that work, which means we spend a lot of our time on evals, agent harnesses, with every output fully traceable answer though our BI pipeline. | https://news.ycombinator.com/item?id=50744801
- 2026-11-15 | I built Canban ( https://canban.dev ) so I could manage human context on a Kanban board. | https://news.ycombinator.com/item?id=50508607
- 2026-11-08 | It took me like 500k tokens to vibe a similar kanban board for OpenCode desktop (I took orca and herdr as references). | https://news.ycombinator.com/item?id=50415125
- 2026-11-05 | That gave me a much better appreciation of how models perform, how fast and how costly, thanks to Requesty’s super awesome dashboard which is a pleasure to use. | https://news.ycombinator.com/item?id=50376352
- 2026-11-05 | 3) I use my own custom kanban agent management tool named Kotkit, which I have been developing since March. | https://news.ycombinator.com/item?id=50373432
- 2026-10-18 | I've been looking for a basic harness that uses a kanban board for durable agent handoff. | https://news.ycombinator.com/item?id=50137381
## vendor_lockin
- 2026-12-05 | I went with Nix so I can declaratively manage the entire devbox, from LUKS and remote initrd unlocking to bubblewrapping agent harnesses, which is outside mise's scope. | https://news.ycombinator.com/item?id=50776512
- 2026-09-22 | I can handle IDEA being dumb when it comes to worktrees, I can’t handle it locking up after I’ve told it to ignore them. | https://news.ycombinator.com/item?id=49800839
- 2026-07-14 | For 10 months I built 2 agentic factories, getting to a modest 1k MRR (BYOK, not selling tokens), with enough heavy power users to help figure out and fix a ton of edge cases that come with such builds. | https://news.ycombinator.com/item?id=48907563
- 2026-05-10 | I went with surgical string replacement (old_str → new_str) for file edits inside containers because it's model-agnostic. | https://news.ycombinator.com/item?id=48085907
- 2026-04-01 | I run multiple Claude Code agents in parallel on a remote VM and the first thing I learned was that anything blocking in the agent's critical path kills throughput. | https://news.ycombinator.com/item?id=47604127
- 2026-03-17 | This was also when Claude Opus 4.5 really started unlocking the agentic abilities of Claude Code, and so I started experimenting with leveraging Claude | https://news.ycombinator.com/item?id=47414747
## quality_drift
- 2026-12-02 | I’ve led teams, hired engineers, defined architecture, and stayed hands-on in the code. | https://news.ycombinator.com/item?id=50737089
- 2026-11-20 | Interestingly, we had a project get out of hand with AI slop and I did an AI write moratorium. | https://news.ycombinator.com/item?id=50578492
- 2026-11-20 | > because you chose to be the guy putting out slop Have you taken a look at my projects? | https://news.ycombinator.com/item?id=50576500
- 2026-11-18 | Given that, it seems ridiculous to me that so many people are shoveling raw AI slop to their code review team the moment it meets whatever absolute minimum standard is needed to submit for review (if that). | https://news.ycombinator.com/item?id=50546397
- 2026-11-16 | Also, I don't think it's that "AI code is inferior" but rather devs got sloppy and no longer review code. | https://news.ycombinator.com/item?id=50523205
- 2026-11-13 | In my experience this generally leads to a meteoric rise in slop, because the tools increasingly resort to writing more code to solve a problem instead of updating existing code or writing the correct code. | https://news.ycombinator.com/item?id=50491075
