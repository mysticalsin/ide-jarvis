# Known issues

## US-011 manual Claude Code session

`POST /v1/cards/{id}/start` is implemented on `jarvis/US-011-start-claude` (`7d4f284`). It ensures a worktree, opens a PTY, and sends `session.start` through the provider sidecar. A card not in Ready returns 409 with the lane. A missing or logged-out Claude Code returns 424 with `claude code not available: <reason>` and leaves the card in Ready.

The story also requires a recorded manual check: a real Claude Code session edits a file in the worktree. `claude` is not on `PATH` here, and no Claude login is available. A Python stand-in covers the automated path and is not that session. Composer verified the commit and returned `VERDICT: FAIL` for that criterion. Further repair rounds cannot create the real session without a logged-in Claude Code CLI.

## Origin remote is not writable from this agent

`mantu-team/ide-jarvis` does not exist on Origin. Creating it failed.

- This VM's Origin session is rejected by `api.origin.cursor.com` (`ERROR_NOT_LOGGED_IN` / session invalid). `git push` to `https://origin.cursor.com/mantu-team/ide-jarvis.git` returns 403.
- A cloud session on `mantu-team/zeus-native` has a valid Origin token, but that token is scoped to `zeus-native` only. `origin repo create mantu-team/ide-jarvis` returns: "Your Origin token is not scoped for this operation on mantu-team." `origin ssh-key add` returns: "Attenuated sessions cannot manage SSH public keys." The account itself can create repositories (`viewerCanCreateRepositories: true` on `mantu-team`); this session cannot.

`main`, `jarvis/stage-1`, and story branches are committed locally. They will be pushed when an Origin credential that is allowed to create `mantu-team/ide-jarvis` is available. `https://github.com/mysticalsin/jarvis` is not used.
