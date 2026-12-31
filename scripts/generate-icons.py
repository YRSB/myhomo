#!/usr/bin/env python3
"""Rebuild all myhomo app and tray icon artifacts from SVG masters.

Usage:
    python scripts/generate-icons.py
    python scripts/generate-icons.py --check
"""

from __future__ import annotations

import argparse
import io
import os
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image


ROOT = Path(__file__).resolve().parent.parent
MASTER_DIR = ROOT / "assets" / "icons" / "master"
RES_ICONS_DIR = ROOT / "resources" / "icons"
TRAY_DIR = RES_ICONS_DIR / "tray"
ARCH_DIR = ROOT / "packaging" / "arch"
HICOLOR_DIR = ARCH_DIR / "hicolor"

ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
HICOLOR_SIZES = [16, 22, 24, 32, 48, 64, 128, 256, 512]
TRAY_SIZES = [16, 20, 24, 32, 48]


def _pick_app_svg(size: int) -> Path:
    if size <= 18:
        return MASTER_DIR / "myhomo-16.svg"
    if size <= 28:
        return MASTER_DIR / "myhomo-24.svg"
    if size <= 36:
        return MASTER_DIR / "myhomo-32.svg"
    return MASTER_DIR / "myhomo-1024.svg"


def _pick_tray_svg(state: str, size: int) -> Path:
    if size <= 18:
        return MASTER_DIR / f"tray-{state}-16.svg"
    if size <= 28:
        return MASTER_DIR / f"tray-{state}-24.svg"
    return MASTER_DIR / f"tray-{state}-32.svg"


class SvgRasterizer:
    def __init__(self) -> None:
        self.backend = self._detect_backend()
        self._qt_app = None

    def _detect_backend(self) -> str:
        if shutil.which("resvg"):
            return "resvg"
        try:
            import PyQt6.QtSvg  # noqa: F401
            return "qt"
        except ImportError:
            pass
        try:
            import cairosvg  # noqa: F401
            return "cairosvg"
        except ImportError:
            pass
        for tool in ("rsvg-convert", "inkscape", "magick"):
            if shutil.which(tool):
                return tool
        raise RuntimeError(
            "No SVG rasterizer found (tried resvg, PyQt6.QtSvg, cairosvg, rsvg-convert, inkscape, magick)"
        )

    def render(self, svg_path: Path, size: int) -> Image.Image:
        if self.backend == "qt":
            return self._render_qt(svg_path, size)
        if self.backend == "cairosvg":
            import cairosvg

            png_bytes = cairosvg.svg2png(
                url=str(svg_path), output_width=size, output_height=size
            )
            return Image.open(io.BytesIO(png_bytes)).convert("RGBA")
        with tempfile.TemporaryDirectory() as tmp:
            out_png = Path(tmp) / "out.png"
            if self.backend == "resvg":
                subprocess.run(
                    ["resvg", "-w", str(size), "-h", str(size), str(svg_path), str(out_png)],
                    check=True,
                )
            elif self.backend == "rsvg-convert":
                subprocess.run(
                    ["rsvg-convert", "-w", str(size), "-h", str(size), "-o", str(out_png), str(svg_path)],
                    check=True,
                )
            elif self.backend == "inkscape":
                subprocess.run(
                    ["inkscape", str(svg_path), "-w", str(size), "-h", str(size), "-o", str(out_png)],
                    check=True,
                )
            elif self.backend == "magick":
                subprocess.run(
                    ["magick", "-background", "none", str(svg_path), "-resize", f"{size}x{size}", str(out_png)],
                    check=True,
                )
            return Image.open(out_png).convert("RGBA")

    def _render_qt(self, svg_path: Path, size: int) -> Image.Image:
        from PyQt6.QtCore import QByteArray, Qt
        from PyQt6.QtGui import QGuiApplication, QImage, QPainter
        from PyQt6.QtSvg import QSvgRenderer

        if self._qt_app is None:
            os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
            self._qt_app = QGuiApplication.instance() or QGuiApplication(sys.argv[:1])
        svg_bytes = svg_path.read_bytes()
        renderer = QSvgRenderer(QByteArray(svg_bytes))
        if not renderer.isValid():
            raise ValueError(f"Invalid SVG: {svg_path}")
        img = QImage(size, size, QImage.Format.Format_RGBA8888)
        img.fill(Qt.GlobalColor.transparent)
        painter = QPainter(img)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing, True)
        painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform, True)
        renderer.render(painter)
        painter.end()
        ptr = img.bits()
        ptr.setsize(size * size * 4)
        return Image.frombytes("RGBA", (size, size), bytes(ptr)).copy()


def encode_ico(images_by_size: dict[int, Image.Image]) -> bytes:
    """Encode multi-resolution Windows ICO (32bpp BMP-DIB for <=128, PNG for 256)."""
    sizes = sorted(images_by_size.keys())
    entries = []
    payloads = []
    offset = 6 + 16 * len(sizes)

    for sz in sizes:
        im = images_by_size[sz].convert("RGBA")
        if sz >= 256:
            buf = io.BytesIO()
            im.save(buf, format="PNG", optimize=True)
            data = buf.getvalue()
        else:
            raw = im.tobytes()
            # Convert top-down RGBA -> bottom-up BGRA for Win32 BITMAPINFOHEADER
            row_stride = sz * 4
            bgra_rows = []
            for y in range(sz - 1, -1, -1):
                row = bytearray(row_stride)
                src_off = y * row_stride
                for x in range(sz):
                    r, g, b, a = raw[src_off + x * 4 : src_off + x * 4 + 4]
                    dst_off = x * 4
                    row[dst_off] = b
                    row[dst_off + 1] = g
                    row[dst_off + 2] = r
                    row[dst_off + 3] = a
                bgra_rows.append(bytes(row))
            pixel_bytes = b"".join(bgra_rows)
            and_stride = ((sz + 31) // 32) * 4
            and_mask = b"\x00" * (and_stride * sz)
            bih = struct.pack(
                "<IIIHHIIIIII",
                40,
                sz,
                sz * 2,
                1,
                32,
                0,
                len(pixel_bytes),
                0,
                0,
                0,
                0,
            )
            data = bih + pixel_bytes + and_mask

        w_byte = 0 if sz >= 256 else sz
        h_byte = 0 if sz >= 256 else sz
        entry = struct.pack("<BBBBHHII", w_byte, h_byte, 0, 0, 1, 32, len(data), offset)
        entries.append(entry)
        payloads.append(data)
        offset += len(data)

    header = struct.pack("<HHH", 0, 1, len(sizes))
    return header + b"".join(entries) + b"".join(payloads)


def encode_png(im: Image.Image) -> bytes:
    buf = io.BytesIO()
    im.convert("RGBA").save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def build_outputs(rasterizer: SvgRasterizer) -> dict[Path, bytes]:
    outputs: dict[Path, bytes] = {}

    # 1. Windows multi-size ICO
    ico_frames = {sz: rasterizer.render(_pick_app_svg(sz), sz) for sz in ICO_SIZES}
    outputs[RES_ICONS_DIR / "myhomo.ico"] = encode_ico(ico_frames)

    # 2. Freedesktop scalable SVG (derived directly from 1024 master)
    outputs[ARCH_DIR / "myhomo.svg"] = (MASTER_DIR / "myhomo-1024.svg").read_bytes()

    # 3. Freedesktop hicolor PNG set
    for sz in HICOLOR_SIZES:
        im = rasterizer.render(_pick_app_svg(sz), sz)
        outputs[HICOLOR_DIR / f"{sz}x{sz}" / "apps" / "myhomo.png"] = encode_png(im)

    # 4. Tray RGBA frames for Windows (16/20/24/32) & Linux ksni (16/20/24/32/48)
    for state in ("running", "stopped"):
        for sz in TRAY_SIZES:
            im = rasterizer.render(_pick_tray_svg(state, sz), sz).convert("RGBA")
            outputs[TRAY_DIR / f"{state}-{sz}.rgba"] = im.tobytes()

    return outputs


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate myhomo icon assets from SVG masters.")
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify all generated icon files exist and match the SVG masters.",
    )
    args = parser.parse_args()

    rasterizer = SvgRasterizer()
    expected = build_outputs(rasterizer)

    if args.check:
        mismatches = []
        for path, content in expected.items():
            if not path.exists():
                mismatches.append(f"MISSING: {path.relative_to(ROOT)}")
            elif path.read_bytes() != content:
                mismatches.append(f"STALE:   {path.relative_to(ROOT)}")
        if mismatches:
            print("Icon artifacts are out of date:", file=sys.stderr)
            for item in mismatches:
                print(" ", item, file=sys.stderr)
            return 1
        print(f"OK: all {len(expected)} icon artifacts match SVG masters (backend={rasterizer.backend}).")
        return 0

    for path, content in expected.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    print(f"Generated {len(expected)} icon artifacts (backend={rasterizer.backend}).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
