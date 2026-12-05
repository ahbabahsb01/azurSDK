"""Generate the azurSDK icon and logo (assets/icon.ico, assets/logo.png).

Draws a dark rounded square with a violet hexagon ring and a white spark mark
(the "flare"), then exports a multi-size .ico plus a README logo.

    python tools/make_icon.py
Requires: pillow
"""

import math
import os

from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "assets")
BG_TOP = (20, 16, 46)
BG_BOTTOM = (11, 8, 23)
VIOLET = (139, 92, 246)
VIOLET_LIGHT = (167, 139, 250)
WHITE = (244, 242, 255)


def hexagon(cx, cy, r, rot=math.pi / 6):
    return [(cx + r * math.cos(rot + i * math.pi / 3), cy + r * math.sin(rot + i * math.pi / 3)) for i in range(6)]


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def rounded_rect_mask(size, radius):
    m = Image.new("L", (size, size), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, size - 1, size - 1], radius=radius, fill=255)
    return m


def render(size=1024):
    ss = 4
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    # background: vertical gradient inside a rounded square
    bg = Image.new("RGBA", (S, S))
    d = ImageDraw.Draw(bg)
    for y in range(S):
        d.line([(0, y), (S, y)], fill=lerp(BG_TOP, BG_BOTTOM, y / S) + (255,))
    img.paste(bg, (0, 0), rounded_rect_mask(S, int(S * 0.22)))

    d = ImageDraw.Draw(img)
    cx = cy = S / 2
    ring = int(S * 0.36)
    stroke = int(S * 0.045)
    # hexagon ring, violet gradient approximated by two passes
    pts = hexagon(cx, cy, ring)
    d.polygon(pts, outline=None)
    d.line(pts + [pts[0]], fill=VIOLET, width=stroke, joint="curve")
    inner = hexagon(cx, cy, ring * 0.62)
    d.line(inner + [inner[0]], fill=VIOLET_LIGHT, width=int(stroke * 0.45), joint="curve")

    # spark: four-point star with concave sides
    def spark(cx, cy, r, waist, fill):
        p = []
        n = 4
        for i in range(n * 2):
            ang = -math.pi / 2 + i * math.pi / n
            rad = r if i % 2 == 0 else waist
            p.append((cx + rad * math.cos(ang), cy + rad * math.sin(ang)))
        d.polygon(p, fill=fill)

    spark(cx, cy, S * 0.19, S * 0.045, WHITE)
    spark(cx, cy, S * 0.10, S * 0.03, VIOLET_LIGHT)

    return img.resize((size, size), Image.LANCZOS)


def main():
    os.makedirs(ASSETS, exist_ok=True)
    master = render(1024)
    master.save(os.path.join(ASSETS, "logo.png"))
    sizes = [16, 24, 32, 48, 64, 128, 256]
    frames = [master.resize((s, s), Image.LANCZOS) for s in sizes]
    frames[-1].save(os.path.join(ASSETS, "icon.ico"), sizes=[(s, s) for s in sizes])
    print("wrote assets/logo.png and assets/icon.ico")


if __name__ == "__main__":
    main()
