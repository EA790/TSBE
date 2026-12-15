#!/usr/bin/env python3
"""Generate the desktop icon without an image library.

Tauri wants a square RGBA PNG. Rather than add Pillow to the build, this script
writes the PNG by hand: every pixel is computed at 4x and box-filtered down, so
the ring and the diamond have clean edges.

Run from the desktop directory:  python3 tools/make_icon.py
"""

import struct
import zlib
from pathlib import Path

SIZE = 512
SS = 4  # supersampling factor

NAVY = (10, 17, 40)
GOLD = (212, 175, 55)
GOLD_BRIGHT = (232, 199, 101)


def over(dst, src, alpha):
    """Composite src over dst with straight alpha in 0..1."""
    return tuple(round(d * (1 - alpha) + s * alpha) for d, s in zip(dst, src))


def shade(x, y):
    """Colour of one supersampled pixel, in 0..SIZE*SS space."""
    half = SIZE * SS / 2
    cx, cy = x + 0.5, y + 0.5
    dx, dy = cx - half, cy - half
    dist = (dx * dx + dy * dy) ** 0.5

    # Rounded-square plate: distance to the rounded boundary.
    radius = 40 * SS
    inset = 10 * SS
    edge = SIZE * SS - inset
    qx = max(inset + radius - cx, 0, cx - (edge - radius))
    qy = max(inset + radius - cy, 0, cy - (edge - radius))
    corner = (qx * qx + qy * qy) ** 0.5
    if corner > radius:
        return (0, 0, 0, 0)

    colour = NAVY
    # A soft radial lift toward the centre keeps the plate from reading flat.
    lift = max(0.0, 1.0 - dist / (half * 1.15)) ** 2
    colour = over(colour, (22, 34, 63), lift * 0.85)

    # Outer ring.
    ring_r = 150 * SS
    ring_w = 5 * SS
    if abs(dist - ring_r) <= ring_w:
        colour = over(colour, GOLD, 0.9)
    # Inner ring, dashed by angle so it reads as a compass rose.
    inner_r = 118 * SS
    if abs(dist - inner_r) <= 2 * SS:
        angle = (__import__("math").atan2(dy, dx) % (2 * 3.141592653589793)) / (2 * 3.141592653589793)
        if (angle * 16) % 1 < 0.55:
            colour = over(colour, GOLD, 0.55)

    # Diamond: |dx| + |dy| <= r, drawn bright.
    diamond = abs(dx) + abs(dy)
    if diamond <= 96 * SS:
        edge_t = abs(diamond - 96 * SS) / (6 * SS)
        colour = over(colour, GOLD_BRIGHT if diamond < 80 * SS else GOLD, min(1.0, edge_t + 0.35))

    # Cardinal ticks.
    if 168 * SS <= dist <= 190 * SS and (abs(dx) < 3 * SS or abs(dy) < 3 * SS):
        colour = over(colour, GOLD, 0.8)

    return (*colour, 255)


def render():
    big = SIZE * SS
    rows = []
    for y in range(big):
        row = []
        for x in range(big):
            row.append(shade(x, y))
        rows.append(row)

    # Box filter down to the final size.
    out = bytearray()
    for y in range(SIZE):
        out.append(0)  # filter type: none
        for x in range(SIZE):
            r = g = b = a = 0
            for sy in range(SS):
                for sx in range(SS):
                    pr, pg, pb, pa = rows[y * SS + sy][x * SS + sx]
                    r += pr * pa
                    g += pg * pa
                    b += pb * pa
                    a += pa
            if a == 0:
                out.extend((0, 0, 0, 0))
            else:
                out.extend((r // a, g // a, b // a, a // (SS * SS)))
    return bytes(out)


def chunk(kind, data):
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)


def main():
    raw = render()
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    target = Path(__file__).resolve().parent.parent / "icons" / "icon.png"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(png)
    print(f"wrote {target} ({len(png)} bytes, {SIZE}x{SIZE})")


if __name__ == "__main__":
    main()
