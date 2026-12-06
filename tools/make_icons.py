"""Draws icons/icon.png and icons/icon.ico: a sunset sun with horizon stripes
in a turquoise ring, like ui/logo.svg. Pillow is required; run from the repository root:

    python tools/make_icons.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 1024  # draw large and downscale: the edges become smoother
OUT = Path(__file__).resolve().parent.parent / "icons"


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def sun_color(t):
    top, mid, bottom = (255, 211, 110), (255, 122, 89), (255, 47, 146)
    return lerp(top, mid, t / .45) if t < .45 else lerp(mid, bottom, (t - .45) / .55)


def draw():
    s = SIZE / 120  # coordinates match the logo's viewBox 0 0 120 120
    img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.ellipse([2 * s, 2 * s, 118 * s, 118 * s], fill=(14, 11, 43, 255))
    sun = Image.new("RGBA", (SIZE, SIZE))
    sd = ImageDraw.Draw(sun)
    for y in range(SIZE):
        t = min(max((y / s - 16) / 88, 0), 1)
        sd.line([(0, y), (SIZE, y)], fill=sun_color(t) + (255,))
    for y, h in ((66, 3), (75, 4), (85, 5), (96, 7)):
        sd.rectangle([0, y * s, SIZE, (y + h) * s], fill=(18, 12, 51, 255))
    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).ellipse([16 * s, 16 * s, 104 * s, 104 * s], fill=255)
    img.paste(sun, (0, 0), mask)
    d.ellipse([10 * s, 10 * s, 110 * s, 110 * s], outline=(46, 240, 225, 255), width=round(5 * s))
    return img


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    big = draw()
    big.resize((512, 512), Image.LANCZOS).save(OUT / "icon.png")
    big.resize((256, 256), Image.LANCZOS).save(
        OUT / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (256, 256)])  # 128 is scaled from 256: the icon must stay small, see refresh-player-ui.ps1
    print("icons/icon.png, icons/icon.ico")
