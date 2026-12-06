#!/usr/bin/env python3
"""Draw the Jarvis desktop mark and write the Tauri icon set.

The mark is a near-black field and a sky-blue ring, from the design-system
tokens. It is drawn here. It is not an upstream editor logo.
"""

from __future__ import annotations

import struct
import zlib
from pathlib import Path

BG = (5, 5, 8, 255)
PANEL = (11, 13, 18, 255)
ACCENT = (76, 168, 232, 255)

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / "apps" / "desktop" / "src-tauri" / "icons"


def pixel(x: int, y: int, size: int) -> tuple[int, int, int, int]:
    cx = (size - 1) / 2
    cy = (size - 1) / 2
    dx = x - cx
    dy = y - cy
    radius = (dx * dx + dy * dy) ** 0.5
    outer = size * 0.34
    inner = size * 0.22
    if inner <= radius <= outer:
        return ACCENT
    if radius < inner:
        return PANEL
    return BG


def png(size: int) -> bytes:
    raw = bytearray()
    for y in range(size):
        raw.append(0)
        for x in range(size):
            raw.extend(pixel(x, y, size))
    compressed = zlib.compress(bytes(raw), 9)

    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", compressed) + chunk(b"IEND", b"")


def icns(images: list[tuple[bytes, bytes]]) -> bytes:
    body = b""
    for kind, data in images:
        body += kind + struct.pack(">I", len(data) + 8) + data
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def ico(images: list[tuple[int, bytes]]) -> bytes:
    count = len(images)
    header = struct.pack("<HHH", 0, 1, count)
    entries = b""
    blobs = b""
    offset = 6 + 16 * count
    for size, data in images:
        dimension = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dimension, dimension, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    return header + entries + blobs


def main() -> None:
    ICONS.mkdir(parents=True, exist_ok=True)
    rendered = {size: png(size) for size in (16, 32, 64, 128, 256, 512, 1024)}
    (ICONS / "32x32.png").write_bytes(rendered[32])
    (ICONS / "128x128.png").write_bytes(rendered[128])
    (ICONS / "128x128@2x.png").write_bytes(rendered[256])
    (ICONS / "icon.png").write_bytes(rendered[512])
    (ICONS / "icon.icns").write_bytes(
        icns(
            [
                (b"icp4", rendered[16]),
                (b"icp5", rendered[32]),
                (b"icp6", rendered[64]),
                (b"ic07", rendered[128]),
                (b"ic08", rendered[256]),
                (b"ic09", rendered[512]),
                (b"ic10", rendered[1024]),
                (b"ic11", rendered[32]),
                (b"ic12", rendered[64]),
                (b"ic13", rendered[128]),
                (b"ic14", rendered[256]),
            ]
        )
    )
    (ICONS / "icon.ico").write_bytes(
        ico([(16, rendered[16]), (32, rendered[32]), (48, png(48)), (256, rendered[256])])
    )


if __name__ == "__main__":
    main()
