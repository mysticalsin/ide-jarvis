#!/usr/bin/env python3
"""Fail if the upstream editor's name or logo is present in the tree."""

import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
NEEDLES = (
    "T" + "3",
    "t" + "3code",
    "T" + "3code",
    "t" + "3-code",
    "t" + "3_code",
    "t" + "3.json",
    "t" + "3-logo",
    "t" + "3_logo",
    "t" + "3.svg",
    "t" + "3.png",
)
SKIP_DIRS = {".git", "target"}


def main() -> int:
    hits = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for name in filenames:
            path = os.path.join(dirpath, name)
            lower = name.lower()
            for needle in NEEDLES:
                if needle.lower() in lower:
                    hits.append(path)
            try:
                data = open(path, "rb").read()
            except OSError:
                continue
            if b"\0" in data:
                continue
            try:
                text = data.decode("utf-8")
            except UnicodeError:
                continue
            for lineno, line in enumerate(text.splitlines(), 1):
                for needle in NEEDLES:
                    if needle in line:
                        hits.append(f"{path}:{lineno}")
                        break
    if hits:
        print("upstream-editor names and logos are not allowed:")
        for hit in hits:
            print(hit)
        return 1
    print("branding check passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
