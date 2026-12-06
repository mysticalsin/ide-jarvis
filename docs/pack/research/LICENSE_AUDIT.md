# License audit

I am not a lawyer. This is an engineering read of the license files as cloned on 2026-12-06, written so a lawyer can check it quickly. Every row below should be confirmed by counsel before Jarvis is sold, hosted for customers or shipped outside Amaris.

## The decision this forces

**Is Jarvis proprietary (or permissively licensed), or is it AGPL?** That one answer decides what can be reused.

| If Jarvis is... | You can reuse code from | You can only study |
|---|---|---|
| Proprietary, MIT or Apache (recommended) | the upstream editor/T4, OpenBot, Orca, Orchestrator.inc, Hindsight, CodeGraph, TencentDB Agent Memory, OpenSpec, Spec Kit, rust-anything, fast-anything, semantic-router, zds-privacy-router, Tracely, LoopForge, Floorplan, claude-code-filetree, replica-skill, Armada, Emdash, ACP, WhisperKit, Kokoro | Macro, Kandev, claude-squad (AGPL); ComfyUI (GPL-3); Dify (modified Apache); jarvis2.0 (non-commercial) |
| AGPL-3.0 | All of the above plus Macro and Kandev code, provided the whole of Jarvis is offered under AGPL, including source access for network users | Dify, jarvis2.0 |

**Recommendation:** keep Jarvis proprietary or Apache-2.0. You lose direct reuse of Macro's Firecracker services, which is the biggest single cost, and you keep the option to sell Jarvis, run it as SaaS and embed it in Amaris client work. Write the VM layer on Firecracker (Apache-2.0) from Jarvis's own spec. Use a separate agent with no access to the Macro source to write that code, so the clean-room line is easy to prove.

**What would change this:** if Amaris decides Jarvis is an open-source community product with no closed tier, AGPL becomes attractive, and Macro's VM layer and design system become direct reuse.

## Per repository

| Repo | License | Commercial use | Main obligation or risk |
|---|---|---|---|
| the upstream editor / T4 | MIT + TRADEMARK.md | Yes | Remove every upstream-editor name, logo and brand asset in any distributed build |
| OpenBot | MIT | Yes | Keep the notice |
| Orca | MIT | Yes | Keep the notice |
| Orchestrator.inc agent-orchestrator | Apache-2.0 | Yes | NOTICE file, state changes |
| Hindsight | MIT | Yes | Keep the notice. "Hindsight" is a trademark of Hindsight AI: do not brand features with it |
| CodeGraph | MIT | Yes | Keep the notice |
| TencentDB Agent Memory | MIT | Yes | Keep the Tencent notice |
| OpenSpec, Spec Kit | MIT | Yes | Keep the notice |
| rust-anything | MIT (upstream), MIT or Apache (your fork) | Yes | Keep the notice |
| fast-anything | MIT or Apache (upstream since 1.6.0), MIT (your fork) | Yes | Keep the notice |
| semantic-router | Apache-2.0 | Yes | NOTICE |
| zds-privacy-router | Apache-2.0 | Yes | Yours. Check the GLiNER model weights' own license separately |
| Tracely | MIT | Yes | Keep the notice |
| LoopForge | MIT | Yes | Keep the notice |
| Floorplan, claude-code-filetree, replica-skill | MIT | Yes | Keep the notice |
| Armada | MIT | Yes | Keep the notice |
| Emdash | Apache-2.0 | Yes | NOTICE |
| ACP | Apache-2.0 | Yes | NOTICE |
| WhisperKit | MIT | Yes | Model weights may carry their own terms: check the specific model |
| Kokoro | Apache-2.0 (code) | Yes | Confirm the weights license on the model card before shipping |
| vibe-kanban | Apache-2.0 | Yes | Sunsetting; no support |
| **Macro** | **AGPL-3.0** | Only under AGPL | Any modified version offered over a network must offer its source to users. Do not copy code into a proprietary Jarvis |
| **Kandev** | **AGPL-3.0** | Only under AGPL | Same as Macro |
| **claude-squad** | **AGPL-3.0** | Only under AGPL | Same |
| **ComfyUI** | **GPL-3.0** | Yes, but derivatives must be GPL | Do not link or embed. Running it unmodified as a separate service you talk to over HTTP is the usual way around this; confirm with counsel |
| **Dify** | **Apache-2.0 with extra conditions** | Restricted | No multi-tenant use without written permission; frontend logo must stay; LICENSE claims an appearance patent on the interaction design. Do not copy its UI or run it as a tenant backend |
| **jarvis2.0** | **Custom non-commercial** (Ethan Rogers) | **No** | No paid product, no SaaS, no revenue, derivatives included. Rebuild clean-room or buy a license at ethanplus.ai |

## Names and trademarks

- **"JARVIS"** is the name of a Marvel character's AI ("Just A Rather Very Intelligent System"). Fine as an internal codename. Run a trademark search before you sell or publicly launch under that name.
- **the upstream editor** forbids use of its name and logos in a fork's branding.
- **Hindsight**, **Cursor** and **ComfyUI** are product names: say "works with", never use them as Jarvis feature names.
