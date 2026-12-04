#!/usr/bin/env python3
"""Compiles the vendored Tabler set into Tabler.bin, the icon resource TallyUI loads.

Run from anywhere after updating assets/icons/tabler:

    python3 apps/macos/TallyUI/Sources/TallyUI/Shared/Icons/make-tabler-blob.py

The layout matches crates/tally-app/build.rs so both front ends read the same
catalogue: u32 count, then per icon (in name order) three u16-length UTF-8
strings (name, category, newline-joined lowercased tags) and a u32-length SVG.
SVG whitespace runs are collapsed to one space. The whole blob is then raw
DEFLATE-compressed (Apple's COMPRESSION_ZLIB format, no header), which
Foundation's NSData.decompressed(using: .zlib) reads back in a few ms.
ShellIconTests fails when the blob and the assets disagree.
"""

import json
import pathlib
import re
import struct
import zlib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[6] / "assets" / "icons" / "tabler"
OUT = HERE / "Tabler.bin"


def text(value: str) -> bytes:
    data = value.encode("utf-8")
    if len(data) > 0xFFFF:
        raise SystemExit(f"metadata too long: {value[:40]}")
    return struct.pack("<H", len(data)) + data


def main() -> None:
    manifest = json.loads((ROOT / "icons.json").read_text(encoding="utf-8"))
    icons = []
    for name in sorted(manifest):
        path = ROOT / "svg" / f"{name}.svg"
        if not path.exists():
            continue
        entry = manifest[name]
        category = entry.get("category") or ""
        tags = "\n".join(str(tag).lower() for tag in entry.get("tags", []) if isinstance(tag, str))
        svg = re.sub(rb"\s+", b" ", path.read_bytes()).strip()
        icons.append((name, category, tags, svg))

    blob = bytearray(struct.pack("<I", len(icons)))
    for name, category, tags, svg in icons:
        blob += text(name) + text(category) + text(tags)
        blob += struct.pack("<I", len(svg)) + svg

    compressor = zlib.compressobj(9, zlib.DEFLATED, -15)
    packed = compressor.compress(bytes(blob)) + compressor.flush()
    OUT.write_bytes(packed)
    print(f"{len(icons)} icons, {len(blob)} bytes, {len(packed)} compressed -> {OUT}")


if __name__ == "__main__":
    main()
