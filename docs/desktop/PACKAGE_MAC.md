# Package the Jarvis Mac app

`scripts/package-mac.sh` builds a Tauri 2 application bundle named `Jarvis.app`. The bundle is the desktop shell in `apps/desktop`, the React client in `apps/web`, and the `jarvisd` daemon beside the shell binary.

The script runs on macOS only. On Linux, Windows, or CI runners that are not macOS it exits 2 and does not produce a binary. A green Linux check means that refusal worked. It is not a built Mac app.

## What the bundle contains

| Path | Role |
|---|---|
| `Jarvis.app/Contents/MacOS/jarvis-desktop` | Tauri 2 shell |
| `Jarvis.app/Contents/MacOS/jarvisd` | Daemon sidecar. The shell starts it when nothing is already listening. |
| Web client files under `Contents/` | `pnpm build` output from `apps/web/dist` |

The shell sets `window.__JARVIS_DAEMON__` to `http://127.0.0.1:<port>` before the page loads, so the bundled client talks to that daemon. The port is `JARVIS_PORT` or 7341. If a daemon is already up, the shell attaches and does not start a second one. `JARVISD_BIN` overrides the daemon path.

Product name: `Jarvis`. Bundle identifier: `computer.jarvis.desktop`. `minimumSystemVersion` in `apps/desktop/src-tauri/tauri.conf.json` is 12.0. The bundle category is `DeveloperTool`. Icons are the PNGs in `apps/desktop/src-tauri/icons/`. Tauri builds the `.icns` from those PNGs. There is no upstream editor name or logo on this surface.

## Toolchain

Checked 2026-12-06.

| Requirement | Notes |
|---|---|
| macOS 12 or newer | Matches `minimumSystemVersion`. Apple silicon (`aarch64-apple-darwin`) is the primary target. Intel (`x86_64-apple-darwin`) works when that is the machine you build on. |
| Xcode Command Line Tools | Required. `xcode-select --install`, then `xcode-select -p` and `xcrun --show-sdk-path` must succeed. This provides clang and the macOS SDK the shell links against. |
| Xcode 15 or newer | Required only when you sign and notarize a copy you ship. A local unsigned `.app` does not need the full Xcode IDE. |
| Rust | `rust-toolchain.toml` pins 1.100.1. `tauri-cli` 2.13.0 needs Rust 1.92 or newer. The host target must be `aarch64-apple-darwin` or `x86_64-apple-darwin`. This script does not cross-compile. |
| Node.js | 22. Node 20 or newer is accepted by the script. |
| pnpm | `apps/web` pins `pnpm@10.33.4`. Any pnpm 10 is accepted. `corepack enable && corepack prepare pnpm@10.33.4 --activate` |
| tauri-cli | **2.13.0** exactly, so it matches the `tauri` 2.13.0 crate. License Apache-2.0 OR MIT. Published on crates.io 2026-11-28. `cargo install tauri-cli --version 2.13.0 --locked` |

`tauri` 2.13.0 and `tauri-build` 2.8.0 are already pinned in `apps/desktop/src-tauri/Cargo.toml` (Apache-2.0 OR MIT). `tauri-cli` is not a Cargo dependency. Linux CI does not install it and does not download a Mac SDK.

## Build

From the repo root, on macOS, with the toolchain above:

```sh
scripts/package-mac.sh
```

The script:

1. Runs `scripts/build-web-client.sh` (`pnpm install --frozen-lockfile` and `pnpm build` in `apps/web`).
2. Runs `cargo build -p jarvisd --release`.
3. Copies that binary to `apps/desktop/src-tauri/binaries/jarvisd-<host-triple>` (gitignored). Tauri places it at `Contents/MacOS/jarvisd` before the bundle is sealed.
4. Runs `cargo tauri build --bundles app --no-sign --ci` from `apps/desktop/src-tauri`.

Outputs:

- `target/release/bundle/macos/Jarvis.app`
- `dist/macos/Jarvis.app` (gitignored)

The default build is unsigned. Gatekeeper may ask you to open it from Finder the first time (right-click, Open).

To sign with your own Apple Developer identity, set the variables Tauri already reads (`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, and the signing identity) in your environment, outside this repo, and run:

```sh
JARVIS_MAC_SIGN=1 scripts/package-mac.sh
```

Do not commit certificates, passwords, or `.p12` files.

Other entry points:

```sh
scripts/package-mac.sh --check     # toolchain report, no bundle written
scripts/package-mac.sh --help
cargo tauri build --bundles app --no-sign --ci   # from apps/desktop/src-tauri, after the toolchain is installed
```

The committed `beforeBuildCommand` runs `scripts/build-desktop-frontend.sh` for the Linux deb path and returns immediately unless `JARVIS_DESKTOP_BUNDLE=1`. `scripts/package-mac.sh` builds the web client itself and clears that hook for its own `tauri build` so the client is not built twice. `apps/desktop/src-tauri/before-build.sh` remains the macOS hook that calls `scripts/build-web-client.sh`. For day-to-day UI work, run `pnpm --dir apps/web dev` and point a browser at `http://127.0.0.1:4173`. The desktop dev shell uses that URL (`devUrl` in `tauri.conf.json`).

## Missing tools on macOS

If Xcode, the macOS SDK, Rust, Node, pnpm 10, or tauri-cli 2.13.0 is missing, `scripts/package-mac.sh` writes `dist/macos/MOCK-Jarvis.app` and exits 3.

That directory is a stub. The only file is `Contents/MOCK`. The first line of that file is `MOCK`. It is not a Jarvis application and it contains no Mach-O binary. `--check` lists the same gaps and writes nothing.

## Not macOS

```text
package-mac: refusing to package a Mac .app on Linux.
package-mac: this script runs only on macOS with Xcode. It does not produce a binary on other systems.
package-mac: see docs/desktop/PACKAGE_MAC.md
```

Exit code 2. The same refusal is used for `--check` and for `JARVIS_MAC_SIGN=1`. No `Jarvis.app`, no MOCK stub, and no change to the worktree. CI must not paper over this with a fake binary.

`scripts/check-package-mac.sh` is the check that stays green on Linux: it asserts the exit code, the refusal text, the doc, and a clean worktree. `.github/workflows/package-mac.yml` runs it on Ubuntu.

`--help` and `--self-test` work on any OS. `--self-test` writes a MOCK stub in a temp directory, checks that it is labeled MOCK and is not a Mach-O file, then deletes it. That is not a packaged app.
