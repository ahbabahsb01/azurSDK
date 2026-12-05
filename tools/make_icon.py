"""Generate matching project, Windows, and web logos from the geometric A mark.

Exports the project PNG/SVG and multi-resolution ICO, plus the web favicon.

    python tools/make_icon.py
Requires: pillow
"""

import os

from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "assets")
WEB_ASSETS = os.path.join(ROOT, "docs", "assets")
BG = (21, 22, 19, 255)
WHITE = (240, 240, 233, 255)
MARK_PATH = "M18 3 3 30h8L22 10Zm6 12-8 15h17Z"
MARK_POINTS = [((18, 3), (3, 30), (11, 30), (22, 10)), ((24, 15), (16, 30), (33, 30))]


def render(size=1024):
    ss = 4
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    d = ImageDraw.Draw(img)
    d.rounded_rectangle((0, 0, S - 1, S - 1), radius=S * 56 / 256, fill=BG)
    # The same two polygons as the web mark, optically centered on a 256px tile.
    for polygon in MARK_POINTS:
        points = [((20 + 6 * x) * S / 256, (29 + 6 * y) * S / 256) for x, y in polygon]
        d.polygon(points, fill=WHITE)

    return img.resize((size, size), Image.LANCZOS)


def main():
    os.makedirs(ASSETS, exist_ok=True)
    os.makedirs(WEB_ASSETS, exist_ok=True)
    master = render(1024)
    master.save(os.path.join(ASSETS, "logo.png"))
    master.resize((512, 512), Image.LANCZOS).save(os.path.join(WEB_ASSETS, "logo.png"))
    sizes = [16, 20, 24, 32, 48, 64, 128, 256]
    master.save(os.path.join(ASSETS, "icon.ico"), format="ICO", sizes=[(s, s) for s in sizes])
    svg = (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">\n'
        '  <rect width="256" height="256" rx="56" fill="#151613"/>\n'
        f'  <path d="{MARK_PATH}" transform="translate(20 29) scale(6)" fill="#f0f0e9"/>\n'
        '</svg>\n'
    )
    for folder in (ASSETS, WEB_ASSETS):
        with open(os.path.join(folder, "logo.svg"), "w", encoding="ascii", newline="\n") as file:
            file.write(svg)
    print("wrote project PNG/SVG, Windows ICO (8 sizes), and matching web PNG/SVG")


if __name__ == "__main__":
    main()
