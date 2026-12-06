# jarvisd sidecars

`scripts/package-mac.sh` copies a release `jarvisd` here on Darwin before
`tauri build`, under the name `jarvisd-<target-triple>`.

Apple triples:

- `jarvisd-aarch64-apple-darwin`
- `jarvisd-x86_64-apple-darwin`

Those files are build output. They are not committed. This directory is not
an application bundle and not a disk image.
