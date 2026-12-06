# Desktop packaging smoke

Recorded 2026-12-06 on the cloud Linux agent while packaging `jarvis-desktop` from this branch.

This is a Linux packaging smoke. It does not edit `docs/pack/prd.json`. US-011, US-014, and US-023 stay `passes: false`. US-022's recorded cold-start file `docs/evidence/us-022/cold-start.json` is unchanged.

Composer (`composer-2.5`) read `9c29b3109b6718b278c999c27d33a1e6f0b5aeb4` and returned `VERDICT: PASS` for this packaging change. That verdict does not set `passes` on US-011, US-014, or US-023.

## Host

- `Linux 6.12.115+ x86_64`
- `DISPLAY=:1`
- `libwebkit2gtk-4.1-0 2.52.6-0ubuntu0.24.04.2`
- `libgtk-3-0t64 3.24.41-4ubuntu1.3` (queried on this machine; the deb control file names the dependency `libgtk-3-0`)
- Rust `1.100.1`, pnpm `10.33.4`, `@tauri-apps/cli` `2.13.0` (Apache-2.0 OR MIT, same pin as the `tauri` crate `2.13.0`)

## Commands

```sh
bash scripts/package-desktop.sh
bash scripts/smoke-desktop.sh
```

`scripts/package-desktop.sh` exited 0. It installed the web and desktop pnpm lockfiles, built `jarvisd` with `cargo build --locked --release`, copied that binary to the Tauri external-bin path, then ran `pnpm --dir apps/desktop build`. That script sets `JARVIS_DESKTOP_BUNDLE=1` and runs `tauri build --bundles deb`. The Tauri `beforeBuildCommand` then runs `pnpm build` in `apps/web`. Vite 8.4.1 reported `built in 621ms` on the rebuild that matches the asset names below.

`scripts/smoke-desktop.sh` exited 0.

`pnpm --dir apps/web test` exited 0 after the lane row was given a 16rem minimum height. At 1280×720 the fleet, merge, and factory strips had crushed that row to a few pixels, and the event projection covered Approve spec. The package above was built after that CSS change.

## Artifacts

| Artifact | Result |
| --- | --- |
| `apps/web/dist/index.html` | Title `Jarvis editor benchmark`. Assets are relative: `./assets/index-Byoh7D7n.js` and `./assets/index-By9FZLCW.css`. |
| `target/release/jarvis-desktop` | ELF, linked to `libwebkit2gtk-4.1.so.0` and `libgtk-3.so.0`. |
| `target/release/jarvisd` | Release daemon binary. The deb also ships it at `usr/bin/jarvisd`. |
| `target/release/bundle/deb/Jarvis_0.1.0_amd64.deb` | 10986540 bytes. Package `jarvis` `0.1.0` `amd64`. Depends: `libwebkit2gtk-4.1-0, libgtk-3-0`. Description: `Jarvis desktop shell`. |

Deb payload:

- `usr/bin/jarvis-desktop`
- `usr/bin/jarvisd`
- `usr/share/applications/Jarvis.desktop` (`Name=Jarvis`, `Exec=jarvis-desktop`)
- `usr/share/icons/hicolor/32x32/apps/jarvis-desktop.png`
- `usr/share/icons/hicolor/128x128/apps/jarvis-desktop.png`
- `usr/lib/Jarvis/gstreamer-1.0/libgsttauriasset.so` (downloaded by the Tauri bundler during `tauri build` from the tauri-apps gstreamer plugin release)

The deb was not installed with `dpkg -i`. It was extracted with `dpkg-deb -x` and the extracted binaries were executed.

## Checklist

| Check | Result | Evidence |
| --- | --- | --- |
| `pnpm build` of `apps/web` under `JARVIS_DESKTOP_BUNDLE=1` | PASS | Vite log in the package run. `dist/index.html` uses `./assets/...`. |
| Tauri 2 `tauri build --bundles deb` | PASS | `Jarvis_0.1.0_amd64.deb`, package script exit 0. |
| Release binary links WebKitGTK 4.1 | PASS | `ldd` shows `libwebkit2gtk-4.1.so.0`. |
| `scripts/smoke-desktop.sh` static checks | PASS | Script printed `static smoke ok` and exited 0. |
| GUI page-load of `target/release/jarvis-desktop` | PASS | `DISPLAY=:1`, `JARVIS_DESKTOP_MEASURE=1`, stdout `interactive_ms 882`, exit 0. stderr included `libEGL warning: DRI3 error: Could not get DRI3 device`. |
| GUI page-load of the extracted deb binaries | PASS | `JARVISD_BIN` set to the extracted `usr/bin/jarvisd`. stdout `interactive_ms 783`, exit 0. Same DRI3 warning. |
| macOS `.app` / `.dmg` | NOT RUN | This host is Linux. `tauri.conf.json` bundle targets are `deb` only. No `.icns` is in the tree. |
| Windows installer | NOT RUN | This host is Linux. |
| `dpkg -i` onto the machine | NOT RUN | The archive was extracted and the binaries were executed. The package was not installed into `/usr`. |
| Click from the shell to Board inside the webview | NOT RUN | The shell's init script rewrites `/board` to `index.html#/board`. `strings` on the packaged binary contains `window.location.assign("index.html#" + href)`. No webview click was automated. |
| Claude Code session (US-011) | NOT RUN | `passes` stays false. |
| Board permission prompt (US-014) | NOT RUN | `passes` stays false. |
| Stage 1 gate recording (US-023) | NOT RUN | `passes` stays false. |
| Codex CLI session | NOT RUN | This smoke did not start `codex`. |

## MOCK

This smoke did not create a mock agent, mock terminal, or mock event log. The Universe prep screen still renders its existing on-screen `MOCK` banner. This run did not open that screen.

Content-Security-Policy in `tauri.conf.json` is `null`. This package does not lock the webview CSP.

## Verifier

Builder: Grok 4.7. Verifier: Composer (`composer-2.5`), a different model family, on commit `9c29b3109b6718b278c999c27d33a1e6f0b5aeb4`.

The verifier reran `scripts/check-no-t3-branding.sh`, `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `pnpm --dir apps/web typecheck`, and `pnpm --dir apps/web test`. Each exited 0. `scripts/smoke-desktop.sh --no-gui` exited 0. The verifier did not rerun the GUI page-load, so the `interactive_ms` lines above remain the builder's measurements.

`VERDICT: PASS` covers this packaging change only. `docs/pack/prd.json` stays unchanged. US-011, US-014, and US-023 stay `passes: false`.

GitHub Actions on `c167159` completed one check, `no-upstream-editor-brand`, with success. `desktop-package` did not run: its push filter was `jarvis/stage-1` only, and no `pull_request` run was recorded. The workflow now uses the same `push` and `pull_request` triggers as the branding workflow.

The first `linux-deb` run, on `ea035d0`, failed before any step: `dtolnay/rust-toolchain@1.100.1` is not an action version. The job now uses `dtolnay/rust-toolchain@v1` with toolchain `1.100.1`, on `ubuntu-24.04`, which is the release whose package names are listed in `scripts/desktop-linux-deps.txt`.

On `cdf39b6`, both Actions checks succeeded. `no-upstream-editor-brand` succeeded. `linux-deb` (run [47669247707](https://github.com/mysticalsin/ide-jarvis/actions/runs/47669247707), `ubuntu-24.04`) packaged `Jarvis_0.1.0_amd64.deb` (Tauri printed 10.57 MiB) and the smoke step exited 0. Under `xvfb-run` the log shows `DISPLAY=:99`, an AT-SPI bus warning, the same DRI3/libEGL warning, and `interactive_ms 32703`. That page load finished. It is a cold GitHub runner with no DRI3 device, and it is not a measurement under the 1.5 s desktop target.

After the branch was rebased, `apps/web` `pnpm build` became `scripts/build-prod.mjs`, which launches Chromium. `linux-deb` on `71c10e6` ([run 47679867333](https://github.com/mysticalsin/ide-jarvis/actions/runs/47679867333)) failed because that browser was not installed. The desktop frontend build now runs `playwright install --with-deps chromium` before `pnpm build`.

`linux-deb` on `a2e60f7` ([run 47681268310](https://github.com/mysticalsin/ide-jarvis/actions/runs/47681268310)) installed Chromium, then the production probe timed out. With jarvisd down, the board renders `[data-empty=board]`, and the probe was still waiting for a `.banner`. The probe now accepts that empty state.

`linux-deb` on `5609f7d` ([run 47682834668](https://github.com/mysticalsin/ide-jarvis/actions/runs/47682834668)) built the deb (Tauri printed 11.65 MiB) and failed the smoke because `apps/web/index.html` is titled `Jarvis`, while the check still required `Jarvis editor benchmark`. The check now requires `<title>Jarvis</title>`.
