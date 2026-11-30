#!/usr/bin/env python3
"""Draws original artwork for the mock catalogue (crates/silo-api/src/mock.rs): posters, backdrops and episode stills.

Nothing is downloaded: every picture is generated, so the website's screenshots show no real film's artwork.
usage: python scripts/gen-mock-art.py <out-dir>   (needs Pillow and NumPy; run the app with GRANARY_MOCK_ART=<out-dir>)
"""
import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

OUT = Path(sys.argv[1])
OUT.mkdir(parents=True, exist_ok=True)
FONTS = Path("C:/Windows/Fonts")


def rgb(h):
    return tuple(int(h[i : i + 2], 16) for i in (0, 2, 4))


def sky(w, h, stops):
    """Vertical gradient through evenly spaced colours."""
    y = np.linspace(0, len(stops) - 1, h)
    cols = np.array([rgb(s) for s in stops], float)
    i = np.clip(y.astype(int), 0, len(stops) - 2)
    t = (y - i)[:, None]
    g = cols[i] * (1 - t) + cols[i + 1] * t
    return Image.fromarray(np.repeat(g[:, None], w, 1).astype("uint8"))


def ridge(rng, w, base, amp, rough):
    x = np.arange(w)
    y = np.zeros(w)
    f, a = rough, amp
    for _ in range(7):
        y += a * np.sin(x / w * f * math.tau + rng.uniform(0, math.tau))
        f, a = f * 2.1, a * 0.5
    return base + y


def land(im, rng, base, amp, rough, col):
    w, h = im.size
    ys = ridge(rng, w, base * h, amp * h, rough)
    ImageDraw.Draw(im).polygon([(0, h), *[(int(x), float(ys[x])) for x in range(w)], (w, h)], fill=rgb(col))


def glow(im, x, y, r, col, strength=1.0, core=True):
    w, h = im.size
    yy, xx = np.mgrid[0:h, 0:w]
    d = np.hypot(xx - x * w, yy - y * h) / (r * h)
    halo = (np.exp(-((d / 2.2) ** 2)) * 0.55 * strength)[..., None]
    a = np.asarray(im, float)
    c = np.array(rgb(col), float)
    a = a + (255 - a) * np.clip(halo, 0, 1) * (c / 255)
    if core:
        m = np.clip((1 - d) * r * h / 2, 0, 1)[..., None]
        a = a * (1 - m) + c * m
    im.paste(Image.fromarray(np.clip(a, 0, 255).astype("uint8")))


def stars(im, rng, n, top=0.65):
    w, h = im.size
    d = ImageDraw.Draw(im)
    for _ in range(n):
        x, y, r = rng.uniform(0, w), rng.uniform(0, h * top), rng.choice([0.6, 0.8, 1.3])
        v = int(rng.uniform(120, 255))
        d.ellipse([x - r, y - r, x + r, y + r], fill=(v, v, v))


def aurora(im, rng, cols):
    w, h = im.size
    a = np.asarray(im, float)
    yy = np.arange(h)[:, None] / h
    x = np.arange(w) / w
    for c in cols:
        crest = ridge(rng, w, 0.46, 0.06, 1.2)[None, :]
        band = np.where(yy < crest, np.exp(-(crest - yy) / 0.16), np.exp(-(((yy - crest) / 0.02) ** 2)))
        folds = 0.55 + 0.45 * np.sin(x * 70 + 5 * np.sin(x * 9 + rng.uniform(0, 6)))
        a = a + (255 - a) * (band * folds * 0.6)[..., None] * (np.array(rgb(c)) / 255)
    im.paste(Image.fromarray(np.clip(a, 0, 255).astype("uint8")).filter(ImageFilter.GaussianBlur(w / 400)))


def water(im, horizon, tint):
    """Mirror the sky below the horizon with ripples."""
    h = im.size[1]
    top = int(horizon * h)
    a = np.asarray(im)
    out = a.copy()
    for y in range(top, h):
        k = (y - top) / (h - top)
        src = max(0, int(top - (y - top) * 0.9 + math.sin(y * 0.9) * 6 * (0.3 + k)))
        row = np.roll(a[src], int(math.sin(y * 0.55) * (2 + 22 * k)), axis=0)
        out[y] = row * (0.75 - 0.35 * k) + np.array(rgb(tint)) * 0.25
    im.paste(Image.fromarray(out))


def city(im, rng, base, col, lit):
    w, h = im.size
    d = ImageDraw.Draw(im)
    s = max(4, h // 90)
    x = 0
    while x < w:
        bw = int(rng.uniform(0.03, 0.075) * h)
        top = int((base - rng.uniform(0.03, 0.24)) * h)
        d.rectangle([x, top, x + bw, h * base], fill=rgb(col))
        for wy in range(top + s, int(h * base) - s, s * 2):
            for wx in range(x + s, x + bw - s, s * 2):
                if rng.random() < 0.3:
                    d.rectangle([wx, wy, wx + s * 0.6, wy + s * 0.8], fill=rgb(lit))
        x += bw + int(rng.uniform(0, 0.012) * h)


def trees(im, rng, base, col, size, n):
    w, h = im.size
    d = ImageDraw.Draw(im)
    for x in sorted(rng.uniform(0, w, n)):
        s = size * h * rng.uniform(0.5, 1.2)
        y = base * h + rng.uniform(-0.01, 0.02) * h
        for k in range(4):
            t, ww = y - s + s * k * 0.2, s * (0.1 + 0.07 * k)
            d.polygon([(x, t), (x - ww, t + s * 0.36), (x + ww, t + s * 0.36)], fill=rgb(col))


def rain(im, rng, n, col):
    layer = Image.new("RGBA", im.size)
    d = ImageDraw.Draw(layer)
    w, h = im.size
    for _ in range(n):
        x, y, ln = rng.uniform(0, w), rng.uniform(-50, h), rng.uniform(0.02, 0.07) * h
        d.line([x, y, x - ln * 0.18, y + ln], fill=(*rgb(col), int(rng.uniform(25, 90))), width=max(1, h // 700))
    im.paste(layer, (0, 0), layer)


def arches(im, col, n, base):
    w, h = im.size
    d = ImageDraw.Draw(im)
    t = max(2, h // 220)
    cx = w * 0.62
    for k in range(n):
        rw, rh = w * 0.42 * (1 - k / n), h * 0.62 * (1 - k * 0.35 / n)
        d.arc([cx - rw, base * h - rh, cx + rw, base * h + rh], 180, 360, fill=rgb(col), width=t)
    for k in range(9):
        a = math.pi * k / 8
        d.line([cx, base * h, cx + math.cos(a) * w * 0.42, base * h - math.sin(a) * h * 0.62], fill=rgb(col), width=t)


def planet(im, x, y, r, light, dark):
    w, h = im.size
    yy, xx = np.mgrid[0:h, 0:w]
    dx, dy = (xx - x * w) / (r * h), (yy - y * h) / (r * h)
    lum = np.clip(-dx * 0.7 - dy * 0.6 + 0.25 + 0.06 * np.sin(dy * 26 + 2 * np.sin(dx * 3)), 0, 1)[..., None]
    body = np.array(rgb(dark)) * (1 - lum) + np.array(rgb(light)) * lum
    m = np.clip((1 - np.hypot(dx, dy)) * r * h / 2, 0, 1)[..., None]
    im.paste(Image.fromarray((np.asarray(im, float) * (1 - m) + body * m).astype("uint8")))


def finish(im, rng):
    """Vignette and film grain."""
    w, h = im.size
    yy, xx = np.mgrid[0:h, 0:w]
    v = 1 - 0.28 * np.clip(np.hypot((xx - w / 2) / w, (yy - h / 2) / h) * 1.5, 0, 1) ** 2
    a = np.asarray(im, float) * v[..., None] + rng.normal(0, 3.2, (h, w, 1))
    return Image.fromarray(np.clip(a, 0, 255).astype("uint8"))


def lights(size, rng):
    im = sky(*size, ["050a1c", "0b2338", "15475a", "1d5a62"])
    stars(im, rng, 260)
    aurora(im, rng, ["3dffb0", "39d0ff", "8f6bff"])
    land(im, rng, 0.72, 0.05, 1.5, "0b1f2e")
    land(im, rng, 0.82, 0.03, 2.3, "07131f")
    trees(im, rng, 0.93, "040a12", 0.13, 70)
    land(im, rng, 0.94, 0.008, 2, "040a12")
    return im


def harbor(size, rng):
    im = sky(*size, ["10122e", "3a2350", "8f3f5c", "e0805a"])
    glow(im, 0.68, 0.56, 0.05, "ffd9a0", 0.8)
    city(im, rng, 0.64, "160f24", "ffc46b")
    water(im, 0.64, "120b20")
    return im


def garden(size, rng):
    im = sky(*size, ["0f3a36", "2c7a5e", "a7c97a", "f0e2a0"])
    glow(im, 0.62, 0.5, 0.11, "fff3c4")
    arches(im, "e9f5d8", 5, 0.86)
    land(im, rng, 0.84, 0.02, 3, "123f2c")
    trees(im, rng, 0.95, "0a2a1e", 0.1, 26)
    land(im, rng, 0.94, 0.012, 2, "0a2a1e")
    return im


def satellites(size, rng):
    im = sky(*size, ["070b22", "152055", "3b3f8f", "a66a9a"])
    w, h = size
    stars(im, rng, 420, 0.8)
    glow(im, 0.3, 0.3, 0.07, "f3ecff", 0.7)
    d = ImageDraw.Draw(im)
    for x, y, s in ((0.66, 0.34, 0.12), (0.8, 0.5, 0.06), (0.5, 0.2, 0.05)):
        x, y, s = x * w, y * h, s * h
        d.polygon([(x - s, y), (x + s, y - s * 0.7), (x + s * 0.1, y + s * 0.6)], fill=rgb("f4f1ff"))
        d.polygon([(x - s, y), (x + s, y - s * 0.7), (x - s * 0.2, y + s * 0.15)], fill=rgb("b9b4e6"))
    land(im, rng, 0.85, 0.04, 1.6, "141334")
    land(im, rng, 0.93, 0.02, 2.2, "0b0a20")
    return im


def clock(size, rng):
    im = sky(*size, ["0d2730", "1f5962", "6fa99b", "f2cf96"])
    w, h = size
    glow(im, 0.6, 0.4, 0.17, "ffe9bd", 0.7)
    d = ImageDraw.Draw(im)
    cx, cy, r = 0.6 * w, 0.4 * h, 0.17 * h

    def hand(a, near, far, width):
        c, s = math.cos(a) * r, math.sin(a) * r
        d.line([cx + c * near, cy + s * near, cx + c * far, cy + s * far], fill=rgb("6a4a2c"), width=width)

    for k in range(12):
        hand(k * math.tau / 12, 0.8, 0.93, max(2, h // 250))
    hand(-1.2, 0, 0.5, max(3, h // 150))
    hand(0.5, 0, 0.72, max(3, h // 150))
    land(im, rng, 0.62, 0.02, 1.2, "20494e")
    water(im, 0.64, "0b2329")
    return im


def ember(size, rng):
    im = sky(*size, ["2b0f1e", "7a2230", "d9552c", "ffb347"])
    glow(im, 0.64, 0.6, 0.12, "fff0b8")
    land(im, rng, 0.66, 0.05, 1.2, "8a2f2b")
    land(im, rng, 0.76, 0.05, 1.7, "551d25")
    trees(im, rng, 0.94, "220b14", 0.16, 60)
    land(im, rng, 0.94, 0.01, 2, "220b14")
    return im


def orbit(size, rng):
    im = sky(*size, ["02030a", "060b1c", "0a1430", "0d1a3d"])
    w, h = size
    stars(im, rng, 700, 1.0)
    glow(im, 0.6, 0.95, 0.5, "2d6cff", 0.5, False)
    planet(im, 0.66, 0.92, 0.55, "7fb4ff", "061026")
    d = ImageDraw.Draw(im)
    x, y, s = 0.5 * w, 0.28 * h, 0.06 * h
    d.rectangle([x - s * 2.4, y - s * 0.08, x + s * 2.4, y + s * 0.08], fill=rgb("cfd8ea"))
    d.ellipse([x - s, y - s * 0.42, x + s, y + s * 0.42], outline=rgb("e7edf8"), width=max(2, h // 180))
    for sx in (-2.4, 1.5):
        d.rectangle([x + sx * s, y - s * 0.5, x + (sx + 0.9) * s, y + s * 0.5], fill=rgb("4a6fb5"))
    return im


def winter(size, rng):
    im = sky(*size, ["1a2430", "40566b", "8ba3b5", "d6dee2"])
    w, h = size
    land(im, rng, 0.6, 0.05, 1.3, "8fa5b4")
    land(im, rng, 0.72, 0.04, 1.8, "b9c8d1")
    trees(im, rng, 0.8, "2d3f4d", 0.13, 40)
    land(im, rng, 0.82, 0.02, 1.4, "e6edf0")
    stars(im, rng, 500, 1.0)
    ImageDraw.Draw(im).line([0.64 * w, 0.84 * h, 0.64 * w, 0.22 * h], fill=rgb("22303b"), width=max(2, h // 200))
    glow(im, 0.64, 0.22, 0.008, "ff4d4d", 1.6)
    return im


def rainy(size, rng):
    im = sky(*size, ["1b2b3a", "33566b", "5f8a93", "9fb9a8"])
    for base, amp, rough, col in ((0.52, 0.06, 1.1, "4c7480"), (0.64, 0.06, 1.5, "35596a"), (0.78, 0.05, 1.9, "20404e")):
        land(im, rng, base, amp, rough, col)
    land(im, rng, 0.9, 0.03, 2.4, "11262f")
    rain(im, rng, 900, "e8f4f6")
    return im


def velvet(size, rng):
    im = sky(*size, ["12061c", "3a0f3d", "7d1b4f", "d1495b"])
    for x, y, r, c in (
        (0.3, 0.3, 0.05, "ffcf5c"),
        (0.72, 0.22, 0.08, "ff6fa8"),
        (0.55, 0.42, 0.035, "ffd9a0"),
        (0.86, 0.48, 0.06, "b06bff"),
    ):
        glow(im, x, y, r, c, 0.8, False)
    city(im, rng, 1.02, "16081f", "ffce73")
    rain(im, rng, 200, "ffd0e6")
    return im


def ferry(size, rng):
    im = sky(*size, ["1d2a4d", "5a6b9a", "e6a88c", "ffd9a8"])
    w, h = size
    glow(im, 0.3, 0.5, 0.06, "fff2cf")
    land(im, rng, 0.57, 0.02, 1.1, "5b5f8a")
    water(im, 0.6, "1b2a4a")
    d = ImageDraw.Draw(im)
    x, y, s = 0.64 * w, 0.64 * h, 0.1 * min(h, w)
    d.polygon([(x - s * 1.8, y), (x + s * 1.8, y), (x + s * 1.4, y + s * 0.5), (x - s * 1.5, y + s * 0.5)], fill=rgb("1a1c33"))
    d.rectangle([x - s, y - s * 0.45, x + s, y], fill=rgb("f6efe2"))
    d.rectangle([x - s * 0.5, y - s * 0.8, x + s * 0.5, y - s * 0.45], fill=rgb("e2d6c2"))
    d.rectangle([x - s * 0.1, y - s * 1.15, x + s * 0.2, y - s * 0.8], fill=rgb("c84b3c"))
    return im


def copper(size, rng):
    im = sky(*size, ["3b1a14", "8a3b1e", "d9803a", "f6c57a"])
    planet(im, 0.7, 0.3, 0.15, "f6d9b0", "8a4526")
    planet(im, 0.45, 0.2, 0.035, "f0e0c8", "7a4a34")
    land(im, rng, 0.7, 0.02, 0.7, "b0582a")
    land(im, rng, 0.8, 0.03, 0.6, "7a361b")
    land(im, rng, 0.91, 0.03, 0.8, "431a10")
    return im


def field(stops, wet=False):
    def draw(size, rng):
        im = sky(*size, stops)
        w, h = size
        glow(im, 0.7, 0.45, 0.07, "fff6d8", 0.9)
        land(im, rng, 0.6, 0.02, 0.9, "7f8a5a")
        d = ImageDraw.Draw(im)
        d.rectangle([0, h * 0.62, w, h], fill=rgb("a88532"))
        for i in range(90):
            x = rng.uniform(-0.2, 1.2) * w
            d.polygon([(w * 0.62, h * 0.6), (x, h), (x + w * 0.02, h)], fill=rgb(["c9a545", "a88532", "8a6a28"][i % 3]))
        x, y, s = 0.3 * w, 0.62 * h, 0.09 * min(h, w)
        d.rectangle([x - s, y - s, x + s, y + s * 0.1], fill=rgb("7a2f28"))
        d.polygon([(x - s * 1.2, y - s), (x, y - s * 1.8), (x + s * 1.2, y - s)], fill=rgb("3a1f1c"))
        if wet:
            rain(im, rng, 900, "dfe8ee")
        return im

    return draw


def orchard(size, rng):
    im = sky(*size, ["f2e3c2", "e8c98a", "c98f4f"])
    glow(im, 0.5, 0.4, 0.2, "fff6df", 0.9)
    land(im, rng, 0.75, 0.03, 1, "6b7a3a")
    trees(im, rng, 0.9, "33421f", 0.14, 12)
    land(im, rng, 0.88, 0.02, 1.4, "33421f")
    return im


def grafts(size, rng):
    im = sky(*size, ["16263f", "41618a", "b7c9d9"])
    stars(im, rng, 160, 1)
    glow(im, 0.5, 0.46, 0.13, "f4f8ff", 0.7)
    land(im, rng, 0.74, 0.03, 1, "dfe9f0")
    trees(im, rng, 0.86, "24384e", 0.16, 10)
    land(im, rng, 0.88, 0.02, 1.2, "8fa6ba")
    return im


def salt(size, rng):
    im = sky(*size, ["7a3f46", "d48f6a", "e9d8c0"])
    glow(im, 0.5, 0.46, 0.13, "fff0da", 0.9)
    land(im, rng, 0.66, 0.02, 0.8, "f4ebe0")
    land(im, rng, 0.8, 0.03, 0.7, "d9c3ae")
    land(im, rng, 0.9, 0.02, 0.9, "8a5a50")
    return im


# key: (title, author of a book, scene)
WORKS = {
    "m1": ("Northern Lights", None, lights),
    "m2": ("Harbor Nights", None, harbor),
    "m3": ("Glass Garden", None, garden),
    "m4": ("Paper Satellites", None, satellites),
    "m5": ("The Tide Clock", None, clock),
    "m6": ("Ember Season", None, ember),
    "m7": ("Low Orbit", None, orbit),
    "m8": ("Winter Static", None, winter),
    "m9": ("A Map of Rain", None, rainy),
    "m10": ("Velvet Hour", None, velvet),
    "m11": ("The Last Ferry", None, ferry),
    "m12": ("Copper Sky", None, copper),
    "s1": ("The Long Field", None, field(["3f6f9c", "a8c3c4", "ffe2a0"])),
    "b1": ("The Quiet Orchard", "Ada Fenwick", orchard),
    "b2": ("Winter Grafts", "Ada Fenwick", grafts),
    "b3": ("The Salt Road", "Noor Calder", salt),
}
STILLS = {
    "e1": field(["5a6f8a", "a9b8c4", "e9d9b8"]),
    "e2": field(["6a9ac4", "c9dcd0", "f4e7ae"]),
    "e3": field(["2a3646", "5a6876", "9a9a86"], wet=True),
}
FACES = ["georgiab.ttf", "seguibl.ttf", "constanb.ttf", "framd.ttf"]


def lettering(im, title, author, face):
    """The title over the lower part of a poster, or the upper part of a book cover."""
    w, h = im.size
    shade = Image.new("L", (1, h))
    for y in range(h):
        k = (1 - y / h * 2.2) if author else (y / h - 0.5) * 1.7
        shade.putpixel((0, y), int(max(0, min(1, k)) * 170))
    im.paste((0, 0, 0), (0, 0), shade.resize((w, h)))
    d = ImageDraw.Draw(im)
    words = title.upper().split(" ")
    lines = [" ".join(words[:-1]), words[-1]]
    path = str(FONTS / face)
    size = 10
    while size < h * 0.1 and max(d.textlength(x, ImageFont.truetype(path, size + 2)) for x in lines) < w * 0.82:
        size += 2
    y = h * 0.07 if author else h * 0.92 - size * 1.08 * len(lines)
    for x in lines:
        d.text((w / 2, y), x, font=ImageFont.truetype(path, size), fill=(255, 252, 244), anchor="ma")
        y += size * 1.08
    if author:
        small = ImageFont.truetype(str(FONTS / "georgia.ttf"), int(h * 0.05))
        d.text((w / 2, h * 0.9), author, font=small, fill=(255, 252, 244), anchor="ma")


def picture(draw, size, seed):
    rng = np.random.default_rng(seed)
    return finish(draw(size, rng), rng)


for n, (key, (title, author, draw)) in enumerate(WORKS.items()):
    poster = picture(draw, (800, 800) if author else (640, 960), n)
    lettering(poster, title, author, FACES[n % len(FACES)])
    poster.save(OUT / f"poster-{key}.png")
    if not author:
        picture(draw, (1920, 1080), n + 100).save(OUT / f"backdrop-{key}.png")
for n, (key, draw) in enumerate(STILLS.items()):
    picture(draw, (1280, 720), n + 200).save(OUT / f"still-{key}.png")
print(f"{len(list(OUT.glob('*.png')))} pictures in {OUT}")
