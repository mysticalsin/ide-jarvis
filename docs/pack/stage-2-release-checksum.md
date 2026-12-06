# Release checksum integrity check

This is a Stage 2 gap fill: a script that checks a directory of release files against a SHA-256 manifest. Detailed Stage 2 stories are not written yet. They wait until the Stage 1 gate passes and the owner approves the Stage 2 story list. Nothing in `docs/pack/prd.json` is marked `passes: true` by this change. There is no cross-family `VERDICT: PASS` for it.

US-011, US-014, and US-023 are not modified.

## What the script does

`scripts/check-release-checksums.sh` is the entry point. It runs `scripts/check-release-checksums.py`.

```sh
scripts/check-release-checksums.sh --write <release-dir>
scripts/check-release-checksums.sh <release-dir>
```

`--write` rewrites `<release-dir>/SHA256SUMS` from the regular files in that directory. The file is GNU `sha256sum` text form: 64 lowercase hex digits, two spaces, then a relative path. A later check accepts that form and the binary-mode form (a space, an asterisk, then the path).

Without `--write`, exit 0 means every listed file's SHA-256 matches and every regular file in the directory is listed. Exit 1 means the directory is not intact. Exit 2 means the command line was wrong (missing directory, or the path is not a directory).

The check rejects:

- a changed byte (`checksum mismatch`, with the expected and actual hashes)
- a listed file that is absent
- a regular file that is not listed
- a missing, empty, or malformed manifest, including a hash that is not lowercase hex, a single-space separator, a missing trailing newline, and a duplicate path
- a path that is absolute or contains `.` or `..`
- a symlink file or symlink directory (the check does not follow it)
- a newline in a file name
- a fifo or other non-regular file
- a manifest with no file entries

`--write` on an empty directory, or on a directory that contains a symlink, a fifo, or a newline in a name, exits 1 and does not create or replace `SHA256SUMS`.

The manifest lists paths in code-point order. A second `--write` of an unchanged directory is byte-identical. A check does not modify the directory. The top-level `SHA256SUMS` is the manifest. A file named `SHA256SUMS` in a subdirectory is an artifact and is hashed.

Hashes are computed in 1 MiB reads and compared with `sha256sum` in `scripts/check-release-checksums.test.sh`. That test names each criterion. `crates/jarvisd/tests/release_checksum.rs` runs it. Exit 0 of the test means those criteria held.

## What this is not

- Not a release build. It does not compile `jarvisd`, pack a desktop app, or publish artifacts.
- Not a signature check. There is no signing key.
- Not FR-8.4's integration branch, combined suite, or rollback plan. Those are not implemented here.
- Not a UI. Nothing on screen, so there is no `MOCK` label to add.
- Not a story pass. `docs/pack/prd.json` is unchanged.

## Not checked

- A cross-family review.
- `pnpm` (no web client files changed).
- A live factory checkout.
- macOS `shasum` (the acceptance script can use it when `sha256sum` is absent; this run used Linux `sha256sum`).
