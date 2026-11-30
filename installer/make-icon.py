"""Draws installer/cloudform.ico (16 to 256 px) from the app icon in web/static/favicon.svg: a sun over
two hills at dusk on a navy rounded square. Stdlib only; run it again if the logo changes.
    python installer/make-icon.py [preview.png]"""
import os
import struct
import sys
import zlib

NAVY = (0x13, 0x30, 0x4F)
# favicon.svg's circles in its 64 x 64 box, back to front: (cx, cy, r, colour, opacity)
CIRCLES = [
    (40, 25, 10, (0xFF, 0xC2, 0x4B), 1.0),  # sun
    (19, 63, 26, (0x8C, 0xC2, 0xFF), 0.95),  # hill behind
    (50, 67, 26, (0x3B, 0x82, 0xD6), 0.95),  # hill in front
]
SIZES = [16, 24, 32, 48, 64, 128, 256]


def in_tile(x, y, rx=16.0):
    if not (0 <= x <= 64 and 0 <= y <= 64):
        return False
    cx, cy = min(max(x, rx), 64 - rx), min(max(y, rx), 64 - rx)
    return (x - cx) ** 2 + (y - cy) ** 2 <= rx * rx


def colour_at(x, y):
    c = NAVY
    for cx, cy, r, rgb, a in CIRCLES:
        if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
            c = tuple(round(c[i] * (1 - a) + rgb[i] * a) for i in range(3))
    return c


def render(size, ss=4):
    rows = []
    n = size * ss
    for py in range(size):
        acc = [[0, 0, 0, 0] for _ in range(size)]
        for sy in range(ss):
            y = (py * ss + sy + 0.5) * 64 / n
            for px in range(size):
                a = acc[px]
                for sx in range(ss):
                    x = (px * ss + sx + 0.5) * 64 / n
                    if not in_tile(x, y):
                        continue
                    c = colour_at(x, y)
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
