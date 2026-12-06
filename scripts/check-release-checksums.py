#!/usr/bin/env python3
"""Check a release directory against SHA256SUMS.

Usage:
  check-release-checksums.sh [--write] <release-dir>

--write rewrites SHA256SUMS from the regular files in the directory.
Without --write, exit 0 means every listed file matches its SHA-256 and
every regular file is listed. Exit 1 means the directory is not intact.
Exit 2 means the command line was wrong.

The manifest is GNU sha256sum text form: 64 lowercase hex digits, two
spaces, then a relative path. A space and an asterisk (binary mode) is
accepted on read. Symlinks, paths that leave the directory, and an empty
manifest are rejected.

This exit is the checksum check. It does not mark a story passed.
"""

from __future__ import annotations

import argparse
import hashlib
import hmac
import os
import stat
import sys
import tempfile
from pathlib import Path

MANIFEST = "SHA256SUMS"
CHUNK = 1024 * 1024
LINE = __import__("re").compile(r"^([0-9a-f]{64})(  | \*)(.+)$")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="check-release-checksums",
        description="Check a release directory against SHA256SUMS.",
    )
    parser.add_argument(
        "--write",
        action="store_true",
        help="write SHA256SUMS from the regular files in the directory",
    )
    parser.add_argument("release_dir", help="directory of release artifacts")
    args = parser.parse_args(argv)
    try:
        root = Path(args.release_dir).expanduser().resolve(strict=True)
    except FileNotFoundError:
        print(f"FAIL {args.release_dir}: not a directory", file=sys.stderr)
        return 2
    if not root.is_dir():
        print(f"FAIL {args.release_dir}: not a directory", file=sys.stderr)
        return 2
    if args.write:
        return write_manifest(root)
    return check_manifest(root)


def write_manifest(root: Path) -> int:
    files, problems = scan(root)
    if problems:
        emit([f"{rel}: {reason}" for rel, reason in problems])
        return 1
    if not files:
        print("FAIL release: no artifacts", file=sys.stderr)
        return 1
    lines: list[str] = []
    for rel, path in files:
        try:
            digest = sha256_file(path)
        except OSError as err:
            print(f"FAIL {rel}: unreadable: {err.strerror}", file=sys.stderr)
            return 1
        lines.append(f"{digest}  {rel}\n")
    data = "".join(lines).encode("utf-8")
    fd, tmp_name = tempfile.mkstemp(prefix=".SHA256SUMS.", dir=root)
    replaced = False
    try:
        os.write(fd, data)
        os.close(fd)
        fd = -1
        dest = root / MANIFEST
        os.replace(tmp_name, dest)
        replaced = True
        os.chmod(dest, 0o644)
    finally:
        if fd >= 0:
            os.close(fd)
        if not replaced:
            try:
                os.unlink(tmp_name)
            except OSError:
                pass
    print(f"wrote {MANIFEST}: {len(files)} files")
    return 0


def check_manifest(root: Path) -> int:
    manifest = root / MANIFEST
    try:
        mode = manifest.lstat().st_mode
    except FileNotFoundError:
        print("FAIL SHA256SUMS: missing", file=sys.stderr)
        print("checksums do not match: 1 failures", file=sys.stderr)
        return 1
    if stat.S_ISLNK(mode):
        print("FAIL SHA256SUMS: symlink not allowed", file=sys.stderr)
        print("checksums do not match: 1 failures", file=sys.stderr)
        return 1
    if not stat.S_ISREG(mode):
        print("FAIL SHA256SUMS: not a regular file", file=sys.stderr)
        print("checksums do not match: 1 failures", file=sys.stderr)
        return 1
    try:
        data = read_regular(manifest)
    except OSError as err:
        print(f"FAIL SHA256SUMS: unreadable: {err.strerror}", file=sys.stderr)
        print("checksums do not match: 1 failures", file=sys.stderr)
        return 1

    listed, line_errors = parse_manifest(data)
    files, problems = scan(root)
    problem_rels = {rel for rel, _reason in problems}
    failures = list(line_errors)
    failures.extend(f"{rel}: {reason}" for rel, reason in problems)
    present = {rel: path for rel, path in files}
    oks: list[str] = []
    for rel, digest in listed.items():
        if rel in problem_rels:
            continue
        path = present.get(rel)
        if path is None:
            failures.append(f"{rel}: missing")
            continue
        try:
            actual = sha256_file(path)
        except OSError as err:
            failures.append(f"{rel}: unreadable: {err.strerror}")
            continue
        if len(actual) != len(digest) or not hmac.compare_digest(actual, digest):
            failures.append(
                f"{rel}: checksum mismatch: expected {digest} actual {actual}"
            )
        else:
            oks.append(rel)
    for rel in present:
        if rel not in listed:
            failures.append(f"{rel}: not listed")
    if failures:
        emit(failures)
        print(
            f"checksums do not match: {len(failures)} failures",
            file=sys.stderr,
        )
        return 1
    for rel in oks:
        print(f"ok {rel}")
    print(f"checksums match: {len(oks)} files")
    return 0


def parse_manifest(data: bytes) -> tuple[dict[str, str], list[str]]:
    if data == b"":
        return {}, ["SHA256SUMS: empty"]
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return {}, ["SHA256SUMS: not utf-8"]
    if "\r" in text or "\x00" in text or not text.endswith("\n"):
        return {}, ["SHA256SUMS: malformed line"]
    rows = text[:-1].split("\n")
    if rows == [""]:
        return {}, ["SHA256SUMS: empty"]
    found: dict[str, str] = {}
    errors: list[str] = []
    for number, line in enumerate(rows, 1):
        match = LINE.fullmatch(line)
        if not match:
            errors.append(f"SHA256SUMS:{number}: malformed line")
            continue
        digest, rel = match.group(1), match.group(3)
        if rel == MANIFEST or not allowed_rel(rel):
            errors.append(f"SHA256SUMS:{number}: path not allowed: {rel}")
            continue
        if rel in found:
            errors.append(f"SHA256SUMS:{number}: duplicate path: {rel}")
            continue
        found[rel] = digest
    return found, errors


def scan(root: Path) -> tuple[list[tuple[str, Path]], list[tuple[str, str]]]:
    files: list[tuple[str, Path]] = []
    problems: list[tuple[str, str]] = []
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        kept: list[str] = []
        for name in sorted(dirnames):
            path = Path(dirpath) / name
            rel = path.relative_to(root).as_posix()
            if path.is_symlink():
                problems.append((rel, "symlink not allowed"))
            elif not allowed_rel(rel):
                problems.append((rel, "path not allowed"))
            else:
                kept.append(name)
        dirnames[:] = kept
        for name in sorted(filenames):
            path = Path(dirpath) / name
            rel = path.relative_to(root).as_posix()
            if rel == MANIFEST:
                if path.is_symlink():
                    problems.append((rel, "symlink not allowed"))
                continue
            if not allowed_rel(rel):
                problems.append((rel, "path not allowed"))
                continue
            try:
                mode = path.lstat().st_mode
            except OSError as err:
                problems.append((rel, f"unreadable: {err.strerror}"))
                continue
            if stat.S_ISLNK(mode):
                problems.append((rel, "symlink not allowed"))
            elif stat.S_ISREG(mode):
                files.append((rel, path))
            else:
                problems.append((rel, "not a regular file"))
    files.sort(key=lambda item: item[0])
    return files, problems


def allowed_rel(rel: str) -> bool:
    if rel == "" or rel.startswith("/") or rel.endswith("/"):
        return False
    if "\\" in rel or "\n" in rel or "\x00" in rel:
        return False
    parts = rel.split("/")
    return all(part not in ("", ".", "..") for part in parts)


def sha256_file(path: Path) -> str:
    flags = os.O_RDONLY
    if hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    fd = os.open(path, flags)
    try:
        digest = hashlib.sha256()
        while True:
            chunk = os.read(fd, CHUNK)
            if not chunk:
                break
            digest.update(chunk)
        return digest.hexdigest()
    finally:
        os.close(fd)


def read_regular(path: Path) -> bytes:
    flags = os.O_RDONLY
    if hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    fd = os.open(path, flags)
    try:
        chunks: list[bytes] = []
        while True:
            chunk = os.read(fd, CHUNK)
            if not chunk:
                break
            chunks.append(chunk)
        return b"".join(chunks)
    finally:
        os.close(fd)


def emit(lines: list[str]) -> None:
    for line in lines:
        print(f"FAIL {line}", file=sys.stderr)


if __name__ == "__main__":
    sys.exit(main())
