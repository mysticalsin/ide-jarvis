# Release scripts

Recorded 2026-12-06 from the worktree that adds `scripts/version.sh`, `scripts/bump-version.sh`, `scripts/smoke-jarvisd.sh`, and `scripts/package-release.sh`. Parent of that work was `jarvis/stage-1` at `94c3a6317778bb0004c5cb47262ffa83d0dc80f2`. `git rev-parse HEAD` during the package run was still that commit, because this note is part of the release commit. `dist/` is gitignored.

`docs/pack/prd.json` was not edited. US-011, US-014, and US-023 stay `passes: false`. The Stage 1 gate is not passed. Claude Code and Codex were not installed. The desktop binary was not launched.

## Checks

`scripts/check-no-t3-branding.sh` exited 0. It printed `No upstream editor branding in distributed surfaces.`

`scripts/check-release.sh` exited 0:

- version helper prints the workspace version when the release surfaces agree (`0.1.0`)
- version helper exits non-zero when a release surface disagrees
- bump helper writes `X.Y.Z` into every release surface (temp tree only; the checkout stayed `0.1.0`)
- bump helper exits non-zero when the version is not `X.Y.Z`
- smoke script exits non-zero when jarvisd cannot be started
- smoke script exits non-zero when `GET /v1/health` is not ok
- smoke script exits 0 when `GET /v1/health` returns status ok at the release version
- smoke script starts the `jarvisd` binary and matches its health version `{"status":"ok","version":"0.1.0"}`

`scripts/package-release.sh` exited 0. The second run, after checksum verification was added, printed:

```
Finished `release` profile [optimized] target(s) in 0.17s
jarvis-web@0.1.0 build
✓ 767 modules transformed.
✓ built in 596ms
Finished `release` profile [optimized] target(s) in 0.18s
{"status":"ok","version":"0.1.0"}
```

The first release compile on this machine was 35.62s for `jarvisd` and 58.87s for the desktop shell. Those are the cold release compiles. The 0.17s and 0.18s figures are the warm rerun.

`sha256sum -c SHA256SUMS` inside `dist/release/0.1.0` exited 0. The file has 16 lines. The release `jarvisd` line is `b203ac1a0de1b10b293f81c6005042c86f2ab5489b6bd7161047fa901407ca20  ./bin/jarvisd`. Both binaries are ELF x86-64. This is not an installer. `bundle.active` is false. No Mac cold start was measured.

## Version alignment

`apps/web/package.json` was `0.0.0`. The workspace, the desktop crate, and `tauri.conf.json` were already `0.1.0`. `scripts/bump-version.sh 0.1.0` wrote `0.1.0` into the web package. That is alignment to the existing workspace version, not a new release.

## What was not run

- `cargo test`, `cargo clippy`, and `pnpm test`
- a browser session of the web client or the desktop shell
- a Stage 1 gate recording
- a live factory sync (`JARVIS_FACTORY_ROOT` was not set for this package)
