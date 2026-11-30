"""Draws installer/cloudform.ico (16 to 256 px) from the app icon in web/static/favicon.svg: a
light cloud on a dark rounded square. Stdlib only; run it again if the logo changes.
    python installer/make-icon.py [preview.png]"""
import math
import os
import struct
import sys
import zlib

BG, FG = (0x13, 0x30, 0x4F), (0x8C, 0xC2, 0xFF)  # favicon.svg's two fills
SIZES = [16, 24, 32, 48, 64, 128, 256]


def arc(p0, r, large, sweep, p1, n=64):
    """Points along an SVG circular arc from p0 to p1 (endpoint to centre, SVG spec F.6.5)."""
    (x0, y0), (x1, y1) = p0, p1
    hx, hy = (x0 - x1) / 2, (y0 - y1) / 2
    d2 = hx * hx + hy * hy
    r = max(r, math.sqrt(d2))  # too small a radius is scaled up, as SVG does
    k = math.sqrt(max(r * r - d2, 0) / d2) * (-1 if large == sweep else 1)
    cx, cy = (x0 + x1) / 2 + k * hy, (y0 + y1) / 2 - k * hx
    a0, a1 = math.atan2(y0 - cy, x0 - cx), math.atan2(y1 - cy, x1 - cx)
    da = a1 - a0
    if sweep and da < 0:
        da += 2 * math.pi
    if not sweep and da > 0:
        da -= 2 * math.pi
    return [(cx + r * math.cos(a0 + da * i / n), cy + r * math.sin(a0 + da * i / n)) for i in range(1, n + 1)]


# The cloud: M45 45 H24 a12 12 0 1 1 11.5-15.4 h2.2 A8 8 0 1 1 45 45 Z (in a 64 x 64 box)
CLOUD = [(45, 45), (24, 45)] + arc((24, 45), 12, 1, 1, (35.5, 29.6)) + [(37.7, 29.6)] + arc((37.7, 29.6), 8, 1, 1, (45, 45))
EDGES = list(zip(CLOUD, CLOUD[1:] + CLOUD[:1]))


def in_square(x, y, rx=16.0):
    if not (0 <= x <= 64 and 0 <= y <= 64):
        return False
    cx, cy = min(max(x, rx), 64 - rx), min(max(y, rx), 64 - rx)
    return (x - cx) ** 2 + (y - cy) ** 2 <= rx * rx


def cloud_spans(y):
    """x ranges inside the cloud on the line at height y (even-odd rule)."""
    xs = sorted(x0 + (y - y0) * (x1 - x0) / (y1 - y0) for (x0, y0), (x1, y1) in EDGES if (y0 <= y) != (y1 <= y))
    return list(zip(xs[::2], xs[1::2]))


def render(size, ss=4):
    rows = []
    n = size * ss
    for py in range(size):
        acc = [[0, 0, 0, 0] for _ in range(size)]
        for sy in range(ss):
            y = (py * ss + sy + 0.5) * 64 / n
            spans = cloud_spans(y)
            for px in range(size):
                for sx in range(ss):
                    x = (px * ss + sx + 0.5) * 64 / n
                    if not in_square(x, y):
                        continue
                    c = FG if any(a <= x <= b for a, b in spans) else BG
                    a = acc[px]
                    a[0] += c[0]
                    a[1] += c[1]
                    a[2] += c[2]
                    a[3] += 1
        row = bytearray()
        for r, g, b, k in acc:
            row += bytes((r // k, g // k, b // k, 255 * k // (ss * ss))) if k else bytes(4)
        rows.append(bytes(row))
    return rows


def png(size, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + r for r in rows)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def main():
    images = [(s, png(s, render(s))) for s in SIZES]
    out = bytearray(struct.pack("<HHH", 0, 1, len(images)))
    offset = 6 + 16 * len(images)
    for s, data in images:
        out += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    for _, data in images:
        out += data
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "cloudform.ico")
    open(path, "wb").write(out)
    print(f"wrote {path} ({len(out)} bytes)")
    if len(sys.argv) > 1:
        open(sys.argv[1], "wb").write(images[-1][1])


if __name__ == "__main__":
    main()
