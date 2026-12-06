# Known issues

## US-023 Stage 1 gate run

Recorded under `docs/evidence/stage-1/` from `jarvis/US-023-stage-1-gate` at `ff61c81`. Composer (composer-2.5) returned `VERDICT: FAIL`. The record is not a pass. Replay through `jarvisctl board` matched the board, and this file lists the failures from that run.

- claude and codex are not installed and no login is available. The run used MOCK stand-in binaries. Terminals print MOCK. These are not Claude Code or Codex sessions.
- The board has no Approve, Deny, or Reply control. US-014 is not on jarvis/stage-1. Typing into the inspector terminal delivered y to the PTY. No agent_needs_input or agent_resumed event was stored, and the card stayed in Working.
- sidecars/t4/server emits session.started only. No agent_finished was stored, so gates.json in the worktree was not run. No gate_result event exists.
- Cross-family review was refused because the card is not In review.
- Merge approval was refused because the card is not Ready to merge. No pull request was opened.
- mysticalsin/software-factory is not readable from this session. Factory sync reports factory not connected. No factory ticket is on the board.
- The inspector shows "terminal attach failed" above a terminal that still contains the MOCK session. React StrictMode mounts the socket twice, and the first close leaves that error on screen.

There is no separate create-project or connect-repo route. The run uses project id `stage1-gate` and passes the local git checkout as `repo_path` when the card starts. The board shows `factory not connected` and the two native cards stay in Working.

## US-014 real Claude Code permission prompt

Needs-you cards on `jarvis/US-014-answer-needs-you` (`8ea67c3`) show the request and Approve, Deny, and Reply. Approve writes to the live terminal and sends `session.answer` through the sidecar, which emits `agent_resumed` and returns the card to its previous lane. An exited agent shows `agent no longer running` and stores no event.

The story also requires approving a real Claude Code permission prompt in the browser. `claude` is not on `PATH` and no login is available. The browser check uses a stand-in binary. Composer verified the commit and returned `VERDICT: FAIL` for that criterion.

## US-011 manual Claude Code session

`POST /v1/cards/{id}/start` is implemented on `jarvis/US-011-start-claude` (`7d4f284`). It ensures a worktree, opens a PTY, and sends `session.start` through the provider sidecar. A card not in Ready returns 409 with the lane. A missing or logged-out Claude Code returns 424 with `claude code not available: <reason>` and leaves the card in Ready.

The story also requires a recorded manual check: a real Claude Code session edits a file in the worktree. `claude` is not on `PATH` here, and no Claude login is available. A Python stand-in covers the automated path and is not that session. Composer verified the commit and returned `VERDICT: FAIL` for that criterion. Further repair rounds cannot create the real session without a logged-in Claude Code CLI.

## Origin remote is not writable from this agent

`mantu-team/ide-jarvis` does not exist on Origin. Creating it failed.

- This VM's Origin session is rejected by `api.origin.cursor.com` (`ERROR_NOT_LOGGED_IN` / session invalid). `git push` to `https://origin.cursor.com/mantu-team/ide-jarvis.git` returns 403.
- A cloud session on `mantu-team/zeus-native` has a valid Origin token, but that token is scoped to `zeus-native` only. `origin repo create mantu-team/ide-jarvis` returns: "Your Origin token is not scoped for this operation on mantu-team." `origin ssh-key add` returns: "Attenuated sessions cannot manage SSH public keys." The account itself can create repositories (`viewerCanCreateRepositories: true` on `mantu-team`); this session cannot.

`main`, `jarvis/stage-1`, and story branches are committed locally. They will be pushed when an Origin credential that is allowed to create `mantu-team/ide-jarvis` is available. `https://github.com/mysticalsin/jarvis` is not used.
