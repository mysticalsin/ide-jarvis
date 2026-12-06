# M9 QA factory (scaffold)

This is a module skeleton for Stage 2 module M9 in `docs/pack/PRD.md`.

Detailed Stage-2 stories are not written yet. They wait until the Stage 1 gate passes and the owner approves the Stage 2 story list. Nothing in `docs/pack/prd.json` is marked `passes: true` by this scaffold. There is no cross-family `VERDICT: PASS` for it.

## What works

- Event kinds `qa_started`, `qa_passed`, and `qa_return_to_build`.
- The board keeps a card in QA on `qa_started`, moves it to Ready to merge on `qa_passed` when evidence is non-empty, rejects a pass with empty evidence, and returns the card to Working on `qa_return_to_build`.
- `crates/jarvis-qa` reads `gates.json` into one step per command and names the FR-9.2 stages.
- A pass requires exit code 0 and a stored evidence path. Anything else is a return-to-build signal.
- Failure classes route to the owning agent, the flake tracker, or a human.
- A failure that passes on rerun 1 or 2 is marked flaky. A later pass is ignored.
- Acceptance criteria with no test are listed on the decision. The card UI does not show them yet.
- `QaAdapter::observe` returns observations. The crate does not depend on `jarvis-store`, `jarvis-events`, or `jarvisd`.
- `jarvisd::events_from_qa_observations` is the seam that maps those signals onto event kinds.

## What is not real

- No UI was added. There is no on-screen MOCK because there is no QA screen in this change.
- Gate commands are not executed here. US-018 already runs `gates.json`. This skeleton only plans and classifies reported observations.
- Playwright, Dagger, fast-anything, and the factory security siege are not wired.
- Uncovered criteria are not drawn on a card.
- A known defect was not injected into a running app.

## Not checked

- Browser.
- `pnpm` (no web client files changed).
- A live factory checkout.
- Cross-family verification. Do not treat this scaffold as a passed story.
