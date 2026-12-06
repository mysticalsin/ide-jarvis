#!/usr/bin/env python3
"""Read and bump the IDE Jarvis release version.

The release version is one X.Y.Z shared by:

- Cargo.toml ``[workspace.package]`` (jarvisd and the other workspace crates)
- apps/desktop/src-tauri/Cargo.toml ``[package]``
- apps/desktop/src-tauri/tauri.conf.json
- apps/web/package.json

``check`` prints that version and exits 1 when the four surfaces disagree.
``bump`` writes the same version into all four. It does not tag, publish,
or edit docs/pack/prd.json.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

SEMVER = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
CARGO_VERSION = re.compile(r'^version\s*=\s*"([^"]+)"\s*$')
JSON_VERSION = re.compile(r'("version"\s*:\s*")([^"]+)(")')

SURFACES = (
    ("workspace", Path("Cargo.toml"), "workspace.package"),
    ("desktop", Path("apps/desktop/src-tauri/Cargo.toml"), "package"),
    ("tauri", Path("apps/desktop/src-tauri/tauri.conf.json"), "json"),
    ("web", Path("apps/web/package.json"), "json"),
)


def main() -> int:
    parser = argparse.ArgumentParser(description="IDE Jarvis release version")
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="checkout root (default: repository root)",
    )
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("check", help="print the version or exit 1 on disagreement")
    bump = sub.add_parser("bump", help="write X.Y.Z into every release surface")
    bump.add_argument("version", help="new version, X.Y.Z with no leading v")
    args = parser.parse_args()
    root = args.root.resolve()
    try:
        if args.command == "check":
            version = check(root)
            print(version)
            return 0
        return bump_to(root, args.version)
    except ReleaseVersionError as err:
        print(f"release version: {err}", file=sys.stderr)
        return 1


class ReleaseVersionError(Exception):
    pass


def check(root: Path) -> str:
    found = read_all(root)
    versions = [value for _, value in found]
    if len(set(versions)) != 1:
        lines = ["release surfaces disagree:"]
        for name, value in found:
            lines.append(f"  {name}: {value}")
        raise ReleaseVersionError("\n".join(lines))
    if not SEMVER.fullmatch(versions[0]):
        raise ReleaseVersionError(f"workspace version is not X.Y.Z: {versions[0]}")
    return versions[0]


def bump_to(root: Path, version: str) -> int:
    if not SEMVER.fullmatch(version):
        raise ReleaseVersionError(f"version must be X.Y.Z, got {version!r}")
    found = read_all(root)
    current = found[0][1]
    for name, path, kind in SURFACES:
        file = root / path
        if kind == "json":
            write_json_version(file, version)
        else:
            write_cargo_version(file, kind, version)
    print(f"{current} -> {version}")
    return 0


def read_all(root: Path) -> list[tuple[str, str]]:
    found: list[tuple[str, str]] = []
    for name, path, kind in SURFACES:
        file = root / path
        if not file.is_file():
            raise ReleaseVersionError(f"missing {path}")
        if kind == "json":
            found.append((name, read_json_version(file)))
        else:
            found.append((name, read_cargo_version(file, kind)))
    return found


def read_cargo_version(path: Path, table: str) -> str:
    header = f"[{table}]"
    in_table = False
    for line in path.read_text().splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            if in_table:
                break
            in_table = stripped == header
            continue
        if not in_table:
            continue
        match = CARGO_VERSION.fullmatch(stripped)
        if match:
            return match.group(1)
    raise ReleaseVersionError(f"no version in {path} [{table}]")


def write_cargo_version(path: Path, table: str, version: str) -> None:
    header = f"[{table}]"
    lines = path.read_text().splitlines(keepends=True)
    in_table = False
    replaced = False
    out: list[str] = []
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            if in_table:
                in_table = False
            else:
                in_table = stripped == header
            out.append(line)
            continue
        if in_table and not replaced and CARGO_VERSION.fullmatch(stripped):
            newline = "\n" if line.endswith("\n") else ""
            indent = line[: len(line) - len(line.lstrip())]
            out.append(f'{indent}version = "{version}"{newline}')
            replaced = True
            continue
        out.append(line)
    if not replaced:
        raise ReleaseVersionError(f"no version in {path} [{table}]")
    path.write_text("".join(out))


def read_json_version(path: Path) -> str:
    matches = JSON_VERSION.findall(path.read_text())
    if len(matches) != 1:
        raise ReleaseVersionError(f"{path} must contain one version string, found {len(matches)}")
    return matches[0][1]


def write_json_version(path: Path, version: str) -> None:
    text = path.read_text()
    matches = JSON_VERSION.findall(text)
    if len(matches) != 1:
        raise ReleaseVersionError(f"{path} must contain one version string, found {len(matches)}")
    updated, count = JSON_VERSION.subn(rf"\g<1>{version}\3", text, count=1)
    if count != 1:
        raise ReleaseVersionError(f"could not update version in {path}")
    path.write_text(updated)


if __name__ == "__main__":
    sys.exit(main())
