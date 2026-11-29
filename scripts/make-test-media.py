"""Makes a small fake camera roll for testing: JPEGs with EXIF dates, JPEGs dated only by
file name, and MP4s with creation times. Needs ffmpeg on PATH.

    python scripts/make-test-media.py <out-dir> [count]
"""
import os
import struct
import subprocess
import sys
import tempfile


def exif_app1(date: str) -> bytes:
    """Minimal EXIF block with DateTimeOriginal (and OffsetTimeOriginal +00:00)."""
    dt = date.encode() + b"\x00"  # 'YYYY:MM:DD HH:MM:SS\0' = 20 bytes
    off = b"+00:00\x00\x00"  # 7 bytes + pad
    # TIFF header (8) | IFD0: count(2) + 1 entry(12) + next(4) = 18 -> exif IFD at 26
    # Exif IFD: count(2) + 2 entries(24) + next(4) = 30 -> data at 56
    tiff = b"II*\x00" + struct.pack("<I", 8)
    ifd0 = struct.pack("<H", 1) + struct.pack("<HHII", 0x8769, 4, 1, 26) + struct.pack("<I", 0)
    data_at = 26 + 30
    exif = (
        struct.pack("<H", 2)
        + struct.pack("<HHII", 0x9003, 2, 20, data_at)
        + struct.pack("<HHII", 0x9011, 2, 7, data_at + 20)
        + struct.pack("<I", 0)
    )
    body = b"Exif\x00\x00" + tiff + ifd0 + exif + dt + off
    return b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body


def jpeg(path: str, label: str, exif_date: str | None, color: str) -> None:
    with tempfile.TemporaryDirectory() as td:
        tmp = os.path.join(td, "x.jpg")
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
             f"color=c={color}:s=1600x1200,drawtext=text='{label}':fontsize=96:fontcolor=white:x=40:y=40",
             "-frames:v", "1", "-q:v", "4", tmp],
            check=True,
        )
        data = open(tmp, "rb").read()
    if exif_date:
        data = data[:2] + exif_app1(exif_date) + data[2:]
    with open(path, "wb") as f:
        f.write(data)


def video(path: str, created: str) -> None:
    subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=3:size=1280x720:rate=30",
         "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "ultrafast", "-metadata", f"creation_time={created}",
         "-movflags", "+faststart", path],
        check=True,
    )


def main() -> None:
    out = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 12
    cam = os.path.join(out, "DCIM", "Camera")
    shots = os.path.join(out, "Pictures", "Screenshots")
    os.makedirs(cam, exist_ok=True)
    os.makedirs(shots, exist_ok=True)
    colors = ["navy", "teal", "maroon", "olive", "purple", "darkgreen", "sienna", "slateblue"]
    years = [2024, 2025, 2026]
    for i in range(count):
        y = years[i % 3]
        m = 1 + (i * 5) % 12
        d = 1 + (i * 7) % 27
        stamp = f"{y}{m:02d}{d:02d}_{10 + i % 12:02d}{i % 60:02d}00"
        if i % 2 == 0:
            # EXIF date deliberately one year before the name, to prove EXIF wins.
            jpeg(os.path.join(cam, f"IMG_{stamp}.jpg"), f"EXIF {y - 1}-{m:02d}", f"{y - 1}:{m:02d}:{d:02d} 12:00:00", colors[i % len(colors)])
        else:
            jpeg(os.path.join(cam, f"IMG_{stamp}.jpg"), f"NAME {y}-{m:02d}", None, colors[i % len(colors)])
    jpeg(os.path.join(shots, "Screenshot_20261231-235900.png.jpg"), "NYE", "2026:12:31 23:59:00", "black")
    video(os.path.join(cam, "VID_20250704_201500.mp4"), "2025-07-04T20:15:00Z")
    video(os.path.join(cam, "VID_20260214_090000.mp4"), "2026-02-14T09:00:00Z")
    print(f"made {count + 3} files in {out}")


if __name__ == "__main__":
    main()
