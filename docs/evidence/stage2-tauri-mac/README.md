# Tauri 2 Mac packaging

Recorded on 2026-12-06 on Linux x86_64. This note does not set any story to `passes: true`.

## What was configured

`apps/desktop/src-tauri/tauri.conf.json` turns the Tauri 2 bundle on and targets `app` and `dmg`. The product name is Jarvis, the identifier is `computer.jarvis.desktop`, the category is DeveloperTool, and the minimum macOS version is 12.0. `Info.plist` sets the display name, the developer-tool category, and high-resolution mode. `entitlements.plist` allows the web view and localhost networking. It does not enable the app sandbox, because the shell starts `jarvisd`.

`signingIdentity` and `providerShortName` are null. The config does not claim an Apple signature or notarization. Updater artifacts are off.

`beforeBuildCommand` keeps `scripts/build-desktop-frontend.sh`. `apps/desktop/src-tauri/build-web.sh` still builds `apps/web`. The disk-image layout places the app at (180, 170) and the Applications folder at (480, 170).

The window is 1280×800, minimum 960×640, with background `#050508`. On macOS the title bar is an overlay and the traffic lights sit in the rail. The web client adds that inset and a drag region only when the shell sets `data-shell="desktop"` or the page is opened with `?shell=desktop`.

`scripts/package-mac.sh` on this branch is the script already on `jarvis/stage-1`. On macOS it builds `Jarvis.app`. This replay does not replace it. The Tauri config still targets `app` and `dmg`, and `signingIdentity` stays null. `tauri-cli` 2.13.0 is Apache-2.0 OR MIT, checked on crates.io on 2026-12-06, and matches the pinned `tauri` 2.13.0 crate. It is not a new workspace dependency.

The icon set is the Jarvis mark from `scripts/render-jarvis-icon.py`: a near-black field and a sky-blue ring.

## What was not produced

`scripts/package-mac.sh` on this host printed:

```
package-mac: refusing to package a Mac .app on Linux.
package-mac: this script runs only on macOS with Xcode. It does not produce a binary on other systems.
package-mac: see docs/desktop/PACKAGE_MAC.md
```

The exit code was 2. No `.app` and no `.dmg` were built. Nothing was signed or notarized. Cold start to interactive was not measured on a Mac. The content security policy is still unset.

US-011, US-014, and US-023 were not edited. Their `passes` values stay false.

## Gates on this host

`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` exited 0.

`pnpm --dir apps/web typecheck` exited 0.

`bash scripts/check-no-t3-branding.sh` exited 0.

`bash scripts/check-mac-bundle.sh` exited 0.

`pnpm --dir apps/web exec node scripts/check-desktop-shell.mjs` exited 0. The browser shell does not claim the Mac frame. With `?shell=desktop` the rail brand is 48px tall, padded 78px on the left, and carries the drag region. The rail stays 256px. The shell text is not labelled MOCK and does not claim a disk image.

`pnpm --dir apps/web test` exited 0 on this replay. An earlier run, before the board click fix on `jarvis/stage-1`, stopped in `scripts/check-ideas.mjs` because the ideas lane intercepted Approve spec. That interception was not reproduced here. It does not change any `passes` flag.
