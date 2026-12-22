#!/usr/bin/env python3
"""Genera el icono .icns de macOS a partir del SVG de Flux.

Sin dependencias externas: reproduce la geometría de
`packaging/com.flux.Terminal.svg` (rect redondeado + chevron + subrayado) con
dibujo por supersampling y deja un `.iconset` listo para `iconutil`.

Uso: python3 scripts/make-macos-icon.py OUT.icns
"""

import os
import struct
import subprocess
import sys
import tempfile
import zlib

# Geometría y colores tomados del SVG canónico (viewBox 1024).
SIZE = 1024
BG = (0x20, 0x1E, 0x2C)
STROKE = (0xA9, 0x9B, 0xDB)
CHEVRON = (0xC6, 0xBA, 0xFF)
UNDERLINE = (0xA9, 0x95, 0xFA)

SS = 4  # supersampling

ICONSET_SIZES = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]


def write_png(path, width, height, rgba_rows):
    """PNG RGBA de 8 bits sin filtros (suficiente y sin dependencias)."""
    raw = b"".join(b"\x00" + bytes(row) for row in rgba_rows)

    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    try:
        with open(path, "wb") as handle:
            handle.write(b"\x89PNG\r\n\x1a\n")
            handle.write(chunk(b"IHDR", header))
            handle.write(chunk(b"IDAT", zlib.compress(raw, 9)))
            handle.write(chunk(b"IEND", b""))
    except OSError as err:
        sys.exit(f"no se pudo escribir {path}: {err}")


def rounded_rect_contains(x, y, x0, y0, x1, y1, radius):
    if not (x0 <= x <= x1 and y0 <= y <= y1):
        return False
    cx = min(max(x, x0 + radius), x1 - radius)
    cy = min(max(y, y0 + radius), y1 - radius)
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius**2


def distance_to_segment(px, py, ax, ay, bx, by):
    dx, dy = bx - ax, by - ay
    length2 = dx * dx + dy * dy
    if length2 == 0:
        return ((px - ax) ** 2 + (py - ay) ** 2) ** 0.5
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / length2))
    cx, cy = ax + t * dx, ay + t * dy
    return ((px - cx) ** 2 + (py - cy) ** 2) ** 0.5


def render():
    """Renderiza 1024x1024 con supersampling y devuelve filas RGBA."""
    big = SIZE * SS
    scale = big / 1024.0
    half_stroke = 43 * scale / 2
    border = 7 * scale / 2

    # Canales por separado para componer con alpha al final.
    rows = []
    for y in range(SIZE):
        row = bytearray()
        for x in range(SIZE):
            acc_bg = acc_stroke = acc_chev = acc_line = 0
            for sy in range(SS):
                for sx in range(SS):
                    px = (x * SS + sx + 0.5)
                    py = (y * SS + sy + 0.5)
                    # Fondo: rect redondeado con borde.
                    if rounded_rect_contains(px, py, 34 * scale, 34 * scale,
                                             990 * scale, 990 * scale, 140 * scale):
                        acc_bg += 1
                        outer = rounded_rect_contains(
                            px, py,
                            34 * scale + border, 34 * scale + border,
                            990 * scale - border, 990 * scale - border,
                            140 * scale - border,
                        )
                        if not outer:
                            acc_stroke += 1
                    # Chevron: dos segmentos con extremos redondeados.
                    d1 = distance_to_segment(px, py, 306 * scale, 394 * scale,
                                             494 * scale, 628 * scale)
                    d2 = distance_to_segment(px, py, 494 * scale, 394 * scale,
                                             306 * scale, 628 * scale)
                    if min(d1, d2) <= half_stroke:
                        acc_chev += 1
                    # Subrayado.
                    d3 = distance_to_segment(px, py, 570 * scale, 623 * scale,
                                             720 * scale, 623 * scale)
                    if d3 <= half_stroke:
                        acc_line += 1
            total = SS * SS
            r, g, b, a = 0.0, 0.0, 0.0, 0.0
            for color, hits in (
                (BG, acc_bg),
                (STROKE, acc_stroke),
                (CHEVRON, acc_chev),
                (UNDERLINE, acc_line),
            ):
                if not hits:
                    continue
                cr, cg, cb = color
                alpha = hits / total
                r = cr * alpha + r * (1 - alpha)
                g = cg * alpha + g * (1 - alpha)
                b = cb * alpha + b * (1 - alpha)
                a = alpha + a * (1 - alpha)
            row.extend((int(r + 0.5), int(g + 0.5), int(b + 0.5), int(a * 255 + 0.5)))
        rows.append(bytes(row))
    return rows


def main():
    if len(sys.argv) != 2:
        sys.exit("uso: make-macos-icon.py OUT.icns")
    out = sys.argv[1]
    rows = render()
    with tempfile.TemporaryDirectory() as tmp:
        iconset = os.path.join(tmp, "AppIcon.iconset")
        try:
            os.makedirs(iconset)
        except OSError as err:
            sys.exit(f"no se pudo crear el iconset: {err}")
        master = os.path.join(tmp, "master.png")
        write_png(master, SIZE, SIZE, rows)
        for name, size in ICONSET_SIZES:
            subprocess.run(
                ["sips", "-z", str(size), str(size), master, "--out",
                 os.path.join(iconset, name)],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", out], check=True)
    print(f"icono: {out}")


if __name__ == "__main__":
    main()
