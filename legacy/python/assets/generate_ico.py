"""Generate .ico and .png from icon.svg using Qt's SVG renderer."""
import struct
import sys
from pathlib import Path

from PySide6.QtCore import QByteArray, QBuffer, QIODevice, QSize, Qt
from PySide6.QtGui import QImage, QPainter
from PySide6.QtSvg import QSvgRenderer
from PySide6.QtWidgets import QApplication

ASSETS = Path(__file__).resolve().parent
SVG_PATH = ASSETS / "icon.svg"
PNG_PATH = ASSETS / "icon.png"
ICO_PATH = ASSETS / "icon.ico"

# Target sizes for the .ico file (Windows standard)
ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]


def render_svg_to_png(svg_path: Path, size: int) -> bytes:
    """Render SVG to PNG bytes at the given square size."""
    renderer = QSvgRenderer(str(svg_path))
    img = QImage(QSize(size, size), QImage.Format.Format_ARGB32)
    img.fill(Qt.GlobalColor.transparent)
    painter = QPainter(img)
    renderer.render(painter)
    painter.end()

    buf = QBuffer()
    buf.open(QBuffer.OpenModeFlag.WriteOnly)
    img.save(buf, "PNG")
    return buf.data().data()


def write_ico(pngs: dict[int, bytes], ico_path: Path) -> None:
    """Write a .ico file from a dict of {size: png_bytes}."""
    # ICO header: reserved(2) + type(2, 1=ico) + count(2)
    # Each entry: w(1) h(1) palette(1) reserved(1) planes(2) bpp(2) size(4) offset(4)
    entries = []
    offset = 6 + 16 * len(pngs)  # header + entry table
    for size, data in sorted(pngs.items()):
        w = 0 if size == 256 else size  # 256 → store as 0 (means 256)
        h = 0 if size == 256 else size
        entries.append((w, h, data, offset))
        offset += len(data)

    with open(ico_path, "wb") as f:
        # Header
        f.write(struct.pack("<HHH", 0, 1, len(entries)))
        # Entry table
        for w, h, data, offs in entries:
            f.write(struct.pack(
                "<BBBBHHII",
                w, h, 0, 0, 1, 32, len(data), offs,
            ))
        # Image data
        for _, _, data, _ in entries:
            f.write(data)


def main() -> None:
    app = QApplication(sys.argv)  # Required for QPainter / font access
    app.setAttribute(Qt.ApplicationAttribute.AA_DisableHighDpiScaling)

    print(f"Rendering {SVG_PATH.name} ...")
    pngs = {}
    for size in ICO_SIZES:
        pngs[size] = render_svg_to_png(SVG_PATH, size)
        print(f"  {size}x{size} ✓")

    # Write .ico
    write_ico(pngs, ICO_PATH)
    print(f"Wrote {ICO_PATH.name} ({ICO_PATH.stat().st_size:,} bytes)")

    # Write 256x256 PNG for general use
    PNG_PATH.write_bytes(pngs[256])
    print(f"Wrote {PNG_PATH.name} ({PNG_PATH.stat().st_size:,} bytes)")

    print("Done.")


if __name__ == "__main__":
    main()
