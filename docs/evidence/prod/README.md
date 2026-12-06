# Production smoke

`smoke-prod.txt` is the combined stdout and stderr of `scripts/smoke-prod.sh` on this machine. Exit code was 0. The file has no tokens.

The script printed:

- `rustc 1.100.1 (20ddd0171 2026-11-25)`
- `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- `node v22.23.4`
- `pnpm 10.33.4`
- `GET /v1/health {"status":"ok","version":"0.1.0"}`
- `GET /v1/projects/jarvis/board lanes=12`
- `board open: project=jarvis heading=Board lanes=12`

Crates and `apps/web` dependencies were already on disk, so `cargo build -p jarvisd` was incremental (0.10s) and pnpm reported "Already up to date". An earlier cold `cargo build -p jarvisd` on this machine finished in 16.77s. Playwright Chromium was already installed, so `pnpm exec playwright install chromium` added no lines. The board step launched that browser.

A run with `PATH=/usr/bin:/bin` (no `cargo`) printed `FAIL: missing command: cargo (see docs/ops/HOW_TO_RUN.md)` and exited 1.
