"""Pictures for the macOS CI's sample library: colourful PNGs in a few shapes, made with only
the standard library so the runner needs nothing extra. Usage: fixtures.py OUT_DIR"""

import math
import struct
import sys
import zlib
from pathlib import Path


def png(path: Path, w: int, h: int, pixel) -> None:
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            rows.extend(pixel(x / w, y / h))
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    head = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b""))


def mix(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


PALETTES = [
    ((255, 94, 77), (255, 196, 61)),
    ((34, 40, 92), (88, 196, 220)),
    ((20, 20, 24), (232, 228, 218)),
    ((120, 60, 200), (255, 120, 170)),
    ((16, 110, 80), (210, 240, 160)),
    ((240, 236, 228), (210, 120, 70)),
]


def main() -> None:
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    shapes = [(640, 400), (400, 600), (500, 500), (800, 360), (360, 640), (600, 450)]
    n = 0
    for i, (a, b) in enumerate(PALETTES):
        for j, (w, h) in enumerate(shapes[:3] if i % 2 else shapes[3:]):
            k = (i + j) % 3
            def pixel(x, y, a=a, b=b, k=k):
                if k == 0:  # diagonal gradient with a soft circle
                    t = (x + y) / 2
                    c = mix(a, b, t)
                    d = math.hypot(x - 0.62, y - 0.42)
                    return mix(c, (255, 255, 255), max(0.0, 0.5 - d) * 1.2) if d < 0.5 else c
                if k == 1:  # stripes
                    return a if int(x * 12 + y * 4) % 2 else b
                return mix(a, b, 0.5 + 0.5 * math.sin(x * 9 + math.cos(y * 7) * 2))  # waves
            n += 1
            png(out / f"sample-{n:02}.png", w // 2, h // 2, pixel)
    print(f"{n} pictures in {out}")


if __name__ == "__main__":
    main()
