# Release

Scripts for a local build of `jarvisd`, the web client, and the desktop shell. They live on `jarvis/stage-1` and do not publish anywhere.

These scripts do not edit `docs/pack/prd.json`. US-011, US-014, and US-023 stay `passes: false`. The Stage 1 gate is not passed. A green smoke check is `GET /v1/health` only.

## Version

One `X.Y.Z` is shared by:

- `Cargo.toml` `[workspace.package]` (`jarvisd` uses the workspace version)
- `apps/desktop/src-tauri/Cargo.toml` `[package]`
- `apps/desktop/src-tauri/tauri.conf.json`
- `apps/web/package.json`

```sh
scripts/version.sh
scripts/bump-version.sh 0.2.0
```

`version.sh` prints the version and exits 1 if those four disagree. `bump-version.sh` writes the new version into all four. It accepts only `X.Y.Z` (no `v` prefix, no prerelease). It does not create a git tag, and it does not refresh `Cargo.lock`. The next `cargo build` updates the lockfile; commit that lockfile with the bump.

The web package was `0.0.0` while the workspace and the desktop shell were `0.1.0`. It is aligned to `0.1.0`. That alignment is not a release.

`scripts/check-release.sh` runs the version, bump, and smoke checks below, including a temp tree so the checkout you are in is not bumped.

## Smoke

```sh
scripts/smoke-jarvisd.sh
```

The script starts a process, requests `GET /v1/health`, and exits 0 only when the response is HTTP 200 and the JSON is `{"status":"ok","version":"<release version>"}`. It exits non-zero when the binary cannot be started, the process exits first, the body is not that JSON, or the deadline passes. It kills the process it started.

| Variable | Default | Meaning |
|---|---|---|
| `JARVISD_BIN` | build `target/debug/jarvisd` | Binary to start. When set, nothing is compiled. |
| `JARVIS_SMOKE_PROFILE` | `debug` | `debug` or `release`, used only when `JARVISD_BIN` is unset. |
| `JARVIS_SMOKE_PORT` | a free localhost port | Port passed as `--port`. |
| `JARVIS_SMOKE_TIMEOUT` | `20` | Seconds to wait for health. |

The process is started with `--data-dir` and `JARVIS_DATA_DIR` set to the same temporary directory. See `docs/ENV.md` for why both exist.

Health does not prove that Claude Code, Codex, the factory checkout, or GitHub are available.

## Package

```sh
scripts/package-release.sh
```

The script refuses to start when `scripts/version.sh` would fail.

It then:

1. `cargo build --release -p jarvisd --bin jarvisd`
2. `pnpm --dir apps/web install --frozen-lockfile` when `node_modules` is missing, then `pnpm build` with `VITE_JARVIS_UNIVERSE` unset
3. `cargo build --release -p jarvis-desktop`, after checking `pkg-config` for `webkit2gtk-4.1` and `gtk+-3.0`
4. Copies the binaries, `sidecars/t4/server`, `sidecars/factory/server`, and `apps/web/dist` into `dist/release/<version>/`
5. Runs `scripts/smoke-jarvisd.sh` against the release `jarvisd`

`dist/` is gitignored. The output includes `RELEASE.txt` and `SHA256SUMS`. `RELEASE.txt` repeats that the Stage 1 gate is not passed.

`--skip-web` and `--skip-desktop` skip those steps. Skipping the web build also skips copying `web/` and, unless `apps/web/dist/index.html` is already present, blocks the desktop build. The desktop shell's `frontendDist` is `apps/web/dist`.

On Debian or Ubuntu the desktop compile needs:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev build-essential libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev patchelf
```

`bundle.active` in `tauri.conf.json` is false. This script does not produce a `.deb`, `.dmg`, or `.app`. The desktop binary is the Tauri shell from `cargo build`.

`run-jarvisd.sh` in the output directory sets `JARVIS_T4_COMMAND` to the copied provider sidecar and passes `--data-dir`. The factory sidecar path is compiled into `jarvisd` from the crate directory. A copy of `dist/release/<version>/` that leaves this checkout does not carry a working factory sidecar until that path is changed in code.

`run-desktop.sh` sets `JARVISD_BIN` to the packaged daemon. The shell starts `jarvisd` with `--port` only, so the board log is the daemon's temp directory. `JARVIS_DATA_DIR` still selects the events-router database.

The static web files do not proxy `/v1`. Open them from the desktop shell, which sets `window.__JARVIS_DAEMON__`, or open a page with `?daemon=http://127.0.0.1:<port>`. `JARVIS_API` applies to `pnpm dev` and `pnpm preview` only.

## What this is not

- Not a Stage 1 gate run. No screen recording, no two-agent event log, no owner-approved merge.
- Not a pass for US-011, US-014, or US-023.
- Not a live factory sync. That still needs `JARVIS_FACTORY_ROOT`.
- Not a Mac cold-start measurement. US-022's stored numbers are Linux webkit.
