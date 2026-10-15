#!/usr/bin/env python3
"""生成演示封面与内页素材（assets/demo-covers/）。

用途：截图回归夹具（crates/app/tests/screenshots.rs）与演示库生成器
（fixtures/demo/make-demo-library.py）共用。全部为**本项目原创的程序化插画**
——没有第三方素材，不含真实作品的角色 / logo，无版权与商标风险；
风格统一（复古丝网印刷漫画封面），可随时重新生成：

    python3 scripts/make-demo-covers.py

产出（PNG，2:3 竖版）：
    <slug>-cover.png   封面：主标题 + 英文副标 + 出版条
    <slug>-page-a.png  内页 A（700×900，混排双页截图用）
    <slug>-page-b.png  内页 B（800×1200）
    <slug>-wide.png    横向跨页（1200×750，横向页截图用）
其中 page/wide 目前只为「星际漂流」生成（截图夹具按需再扩）。
"""

import math
import random
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "demo-covers"

HEITI = "/System/Library/Fonts/Hiragino Sans GB.ttc"
HEITI_INDEX = 1
LATIN_BOLD = "/System/Library/Fonts/Supplemental/Arial Narrow Bold.ttf"
LATIN_BLACK = "/System/Library/Fonts/Supplemental/Arial Black.ttf"

# 与 fixtures/demo/make-demo-library.py 的 SERIES 对应（名字、配色保持同一套）
SERIES = [
    {
        "slug": "starfall-drift",
        "title": "星际漂流",
        "english": "STARFALL DRIFT",
        "bg": ["#0A1230", "#1E3A8A", "#6D3FD1"],
        "ink": "#0B1024",
        "accent": "#7FB2FF",
        "paper": "#E8EEFF",
    },
    {
        "slug": "deep-whisper",
        "title": "深海底语",
        "english": "DEEP WHISPER",
        "bg": ["#04252C", "#0E5B57", "#1B7F79"],
        "ink": "#02171B",
        "accent": "#6FD9C4",
        "paper": "#E2F5EF",
    },
    {
        "slug": "city-lights",
        "title": "城市之光",
        "english": "CITY LIGHTS",
        "bg": ["#0D1226", "#3A2440", "#C2451E"],
        "ink": "#090B16",
        "accent": "#FFC46B",
        "paper": "#FFF0DC",
    },
    {
        "slug": "clockwork-heart",
        "title": "机械之心",
        "english": "CLOCKWORK HEART",
        "bg": ["#232329", "#3C3C44", "#5C5C66"],
        "ink": "#17171B",
        "accent": "#D08A45",
        "paper": "#F0EBE2",
    },
    {
        "slug": "mountain-tales",
        "title": "山海拾遗",
        "english": "MOUNTAIN TALES",
        "bg": ["#EADFC4", "#DCCDA4", "#C9B583"],
        "ink": "#27423C",
        "accent": "#B23A2C",
        "paper": "#F6EFDD",
        "band_alpha": 168,
    },
    {
        "slug": "night-flight",
        "title": "夜航西飞",
        "english": "NIGHT FLIGHT",
        "bg": ["#160F33", "#5A3E9E", "#C0518F"],
        "ink": "#140B26",
        "accent": "#FFD9F2",
        "paper": "#F5E9FF",
    },
    {
        "slug": "paper-dynasty",
        "title": "纸上王朝",
        "english": "PAPER DYNASTY",
        "bg": ["#6E0F1E", "#A81E38", "#D94F8A"],
        "ink": "#2A050F",
        "accent": "#F5C45E",
        "paper": "#FDEBD9",
    },
    {
        "slug": "beyond-lightyear",
        "title": "光年之外",
        "english": "BEYOND LIGHTYEAR",
        "bg": ["#05121C", "#0F3E4C", "#2F6FEB"],
        "ink": "#04121B",
        "accent": "#8FE3FF",
        "paper": "#E6F4FF",
    },
]


def hex_color(value):
    value = value.lstrip("#")
    return tuple(int(value[i : i + 2], 16) for i in (0, 2, 4))


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def vertical_gradient(size, stops):
    """stops = [(位置 0..1, 颜色), …]，按位置插值画整幅底色。"""
    width, height = size
    image = Image.new("RGB", size)
    draw = ImageDraw.Draw(image)
    for y in range(height):
        t = y / (height - 1)
        for (p0, c0), (p1, c1) in zip(stops, stops[1:]):
            if p0 <= t <= p1:
                color = lerp(hex_color(c0), hex_color(c1), (t - p0) / max(1e-6, p1 - p0))
                break
        else:
            color = hex_color(stops[-1][1])
        draw.line([(0, y), (width, y)], fill=color)
    return image


def overlay(image):
    return Image.new("RGBA", image.size, (0, 0, 0, 0))


def blend(image, layer):
    return Image.alpha_composite(image.convert("RGBA"), layer)


def font(path, size, index=0):
    return ImageFont.truetype(path, size, index=index)


def draw_stars(draw, rng, count, area, color, max_radius=2.4):
    x0, y0, x1, y1 = area
    for _ in range(count):
        x = rng.uniform(x0, x1)
        y = rng.uniform(y0, y1)
        r = rng.uniform(0.6, max_radius)
        draw.ellipse([x - r, y - r, x + r, y + r], fill=color)


def draw_sparkles(draw, rng, count, area, color, size=7):
    x0, y0, x1, y1 = area
    for _ in range(count):
        x = rng.uniform(x0, x1)
        y = rng.uniform(y0, y1)
        s = rng.uniform(size * 0.6, size)
        draw.line([(x - s, y), (x + s, y)], fill=color, width=2)
        draw.line([(x, y - s), (x, y + s)], fill=color, width=2)


def halftone(image, rng, area, color, step=10, radius=(1.2, 3.6), axis="y"):
    """丝网点阵：区域内按行列铺圆点，半径随轴位置渐变。"""
    x0, y0, x1, y1 = area
    layer = overlay(image)
    draw = ImageDraw.Draw(layer)
    rows = int((y1 - y0) / step)
    cols = int((x1 - x0) / step)
    for row in range(rows):
        for col in range(cols):
            offset = step / 2 if row % 2 else 0
            x = x0 + col * step + offset + step / 2
            y = y0 + row * step + step / 2
            if x > x1 or y > y1:
                continue
            t = row / max(1, rows - 1) if axis == "y" else col / max(1, cols - 1)
            r = radius[0] + (radius[1] - radius[0]) * t
            jitter = rng.uniform(-0.25, 0.25)
            draw.ellipse([x - r + jitter, y - r, x + r + jitter, y + r], fill=color)
    return blend(image, layer)


def paper_grain(image, rng, strength=16, alpha=0.05):
    noise = Image.effect_noise(image.size, strength).convert("L")
    noise_rgb = Image.merge("RGBA", (noise, noise, noise, Image.new("L", image.size, int(255 * alpha))))
    return Image.alpha_composite(image.convert("RGBA"), noise_rgb)


def vignette(image, strength=70):
    width, height = image.size
    mask = Image.new("L", (width, height), 0)
    draw = ImageDraw.Draw(mask)
    inset = -min(width, height) * 0.28
    draw.ellipse([inset, inset, width - inset, height - inset], fill=255)
    mask = mask.filter(ImageFilter.GaussianBlur(min(width, height) * 0.12))
    dark = Image.new("RGBA", (width, height), (0, 0, 0, strength))
    dark.putalpha(Image.eval(mask, lambda v: int((255 - v) * strength / 255)))
    return Image.alpha_composite(image.convert("RGBA"), dark)


# ── 各系列的画面（只画插画，不带任何文字版式）─────────────────────────────


def art_starfall(image, rng, variant=0):
    width, height = image.size
    draw = ImageDraw.Draw(image)
    art = image.convert("RGBA")
    stars = overlay(image)
    sdraw = ImageDraw.Draw(stars)
    draw_stars(sdraw, rng, 150, (0, 0, width, height), "#DCE9FF", 2.2)
    draw_sparkles(sdraw, rng, 6, (40, 240, width - 40, height * 0.75), "#FFFFFF", 8)
    art = blend(art, stars)

    ring = overlay(image)
    rdraw = ImageDraw.Draw(ring)
    cx, cy, r = width * 0.67, height * 0.36 + variant * 10, width * 0.23
    rdraw.ellipse([cx - r, cy - r, cx + r, cy + r], fill="#E5B25A")
    rdraw.ellipse([cx - r * 0.62, cy - r, cx + r * 0.35, cy + r], fill="#B8863B")
    rdraw.ellipse([cx - r * 0.30, cy - r * 0.55, cx + r * 0.75, cy + r * 0.45], fill="#F2CE86")
    for angle in range(0, 360, 4):
        a = math.radians(angle)
        x0 = cx + math.cos(a) * r * 1.35
        y0 = cy + math.sin(a) * r * 0.42
        x1 = cx + math.cos(a) * r * 1.62
        y1 = cy + math.sin(a) * r * 0.42
        rdraw.line([(x0, y0), (x1, y1)], fill="#E8D9B0", width=5)
    art = blend(art, ring)

    ship = overlay(image)
    hdraw = ImageDraw.Draw(ship)
    sx, sy = width * (0.27 + 0.05 * variant), height * (0.66 + 0.02 * variant)
    hdraw.polygon([(sx, sy - 94), (sx + 36, sy - 26), (sx + 36, sy + 44), (sx - 36, sy + 44), (sx - 36, sy - 26)], fill="#F5F7FF")
    hdraw.polygon([(sx - 36, sy + 10), (sx - 78, sy + 60), (sx - 36, sy + 50)], fill="#C34B4B")
    hdraw.polygon([(sx + 36, sy + 10), (sx + 78, sy + 60), (sx + 36, sy + 50)], fill="#C34B4B")
    hdraw.polygon([(sx - 15, sy + 44), (sx, sy + 88), (sx + 15, sy + 44)], fill="#F2A03D")
    hdraw.polygon([(sx - 7, sy + 44), (sx, sy + 68), (sx + 7, sy + 44)], fill="#FFE28A")
    hdraw.ellipse([sx - 17, sy - 24, sx + 17, sy + 10], fill="#7FB2FF")
    for offset in (120, 190, 260):
        hdraw.line([(sx + offset, sy - 160), (sx + offset - 60, sy - 100)], fill="#9FC4FF66", width=3)
    art = blend(art, ship)

    if variant == 0:
        art = halftone(art, rng, (0, height * 0.72, width, height * 0.94), "#5C8BFF99", 11, (1.0, 3.8))
    return art


def art_deep_whisper(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    shafts = overlay(image)
    sdraw = ImageDraw.Draw(shafts)
    for x, w in ((width * 0.18, 120), (width * 0.46, 90), (width * 0.72, 150)):
        sdraw.polygon([(x, 0), (x + w, 0), (x + w * 2.2, height), (x - w * 0.4, height)], fill="#8FE0CE2E")
    art = blend(art, shafts)

    whale = overlay(image)
    wdraw = ImageDraw.Draw(whale)
    wx, wy = width * (0.52 - 0.06 * variant), height * (0.56 + 0.05 * variant)
    wdraw.ellipse([wx - 190, wy - 78, wx + 130, wy + 78], fill="#032A30")
    wdraw.polygon([(wx + 108, wy - 10), (wx + 216, wy - 84), (wx + 196, wy + 6), (wx + 226, wy + 66), (wx + 108, wy + 24)], fill="#032A30")
    wdraw.polygon([(wx - 70, wy - 62), (wx - 36, wy - 118), (wx + 6, wy - 66)], fill="#032A30")
    wdraw.ellipse([wx - 178, wy - 30, wx - 158, wy - 10], fill="#BCEFE2")
    art = blend(art, whale)

    bubbles = overlay(image)
    bdraw = ImageDraw.Draw(bubbles)
    for _ in range(26):
        x = rng.uniform(width * 0.06, width * 0.95)
        y = rng.uniform(height * 0.1, height * 0.9)
        r = rng.uniform(3, 11)
        bdraw.ellipse([x - r, y - r, x + r, y + r], outline="#B9F0E4AA", width=2)
    art = blend(art, bubbles)

    if variant == 0:
        art = halftone(art, rng, (width * 0.55, 0, width, height * 0.35), "#7FE3D066", 12, (1.0, 3.4), axis="x")
    return art


def art_city_lights(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    moon = overlay(image)
    mdraw = ImageDraw.Draw(moon)
    mx, my, mr = width * (0.24 + 0.03 * variant), height * 0.38, width * 0.14
    mdraw.ellipse([mx - mr * 1.5, my - mr * 1.5, mx + mr * 1.5, my + mr * 1.5], fill="#FFE9B81A")
    mdraw.ellipse([mx - mr, my - mr, mx + mr, my + mr], fill="#F7DFA8")
    art = blend(art, moon)

    stars = overlay(image)
    sdraw = ImageDraw.Draw(stars)
    draw_stars(sdraw, rng, 70, (0, 0, width, height * 0.5), "#F4E9C8", 1.8)
    art = blend(art, stars)

    back = overlay(image)
    bdraw = ImageDraw.Draw(back)
    x = -10
    while x < width + 10:
        w = rng.uniform(50, 110)
        top = height * rng.uniform(0.42, 0.55)
        bdraw.rectangle([x, top, x + w, height], fill="#2A1B3F")
        x += w + rng.uniform(6, 20)
    art = blend(art, back)

    front = overlay(image)
    fdraw = ImageDraw.Draw(front)
    x = -20
    while x < width + 20:
        w = rng.uniform(70, 130)
        top = height * rng.uniform(0.55, 0.72)
        fdraw.rectangle([x, top, x + w, height], fill="#120B22")
        for wy in range(int(top) + 18, height - 30, 34):
            for wx in range(int(x) + 14, int(x + w) - 20, 30):
                if rng.random() < 0.55:
                    fdraw.rectangle([wx, wy, wx + 12, wy + 16], fill="#FFC46B")
        x += w + rng.uniform(8, 24)
    art = blend(art, front)
    return art


def art_clockwork_heart(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    grid = overlay(image)
    gdraw = ImageDraw.Draw(grid)
    for x in range(0, width + 1, 40):
        gdraw.line([(x, 0), (x, height)], fill="#8FD0FF14", width=1)
    for y in range(0, height + 1, 40):
        gdraw.line([(0, y), (width, y)], fill="#8FD0FF14", width=1)
    art = blend(art, grid)

    def gear(cx, cy, r, teeth, color, teeth_color):
        layer = overlay(image)
        draw = ImageDraw.Draw(layer)
        for i in range(teeth):
            a = math.radians(i * 360 / teeth + variant * 3)
            x0 = cx + math.cos(a) * (r - 6)
            y0 = cy + math.sin(a) * (r - 6)
            x1 = cx + math.cos(a) * (r + 16)
            y1 = cy + math.sin(a) * (r + 16)
            draw.line([(x0, y0), (x1, y1)], fill=teeth_color, width=18)
        draw.ellipse([cx - r, cy - r, cx + r, cy + r], fill=color)
        draw.ellipse([cx - r * 0.42, cy - r * 0.42, cx + r * 0.42, cy + r * 0.42], fill="#232329")
        draw.ellipse([cx - r * 0.16, cy - r * 0.16, cx + r * 0.16, cy + r * 0.16], fill=teeth_color)
        return layer

    art = blend(art, gear(width * 0.28, height * 0.40, width * 0.24, 10, "#4A4A52", "#C77B3A"))
    art = blend(art, gear(width * 0.78, height * 0.68, width * 0.16, 9, "#3E3E46", "#9C9CA6"))

    heart = overlay(image)
    hdraw = ImageDraw.Draw(heart)
    hx, hy, scale = width * 0.56, height * 0.46, width * 0.017
    points = []
    for i in range(170):
        t = i * 2 * math.pi / 170
        px = 16 * math.sin(t) ** 3
        py = -(13 * math.cos(t) - 5 * math.cos(2 * t) - 2 * math.cos(3 * t) - math.cos(4 * t))
        points.append((hx + px * scale, hy + py * scale))
    hdraw.polygon(points, fill="#C77B3A")
    for i in range(170):
        t = i * 2 * math.pi / 170
        px = 16 * math.sin(t) ** 3
        py = -(13 * math.cos(t) - 5 * math.cos(2 * t) - 2 * math.cos(3 * t) - math.cos(4 * t))
        for step in (0.55, 0.32):
            x = hx + px * scale * step
            y = hy + py * scale * step
            hdraw.ellipse([x - 3, y - 3, x + 3, y + 3], fill="#8A4E1F77")
    hdraw.line(points + [points[0]], fill="#F0B476", width=6)
    art = blend(art, heart)
    return art


def art_mountain_tales(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    sun = overlay(image)
    sdraw = ImageDraw.Draw(sun)
    sx, sy, sr = width * (0.68 - 0.05 * variant), height * 0.32, width * 0.14
    sdraw.ellipse([sx - sr, sy - sr, sx + sr, sy + sr], fill="#B23A2C")
    art = blend(art, sun)

    clouds = overlay(image)
    cdraw = ImageDraw.Draw(clouds)
    for _ in range(7):
        x = rng.uniform(20, width - 140)
        y = rng.uniform(height * 0.08, height * 0.34)
        w = rng.uniform(70, 150)
        cdraw.rounded_rectangle([x, y, x + w, y + 18], radius=9, fill="#F6EFDDCC")
        cdraw.rounded_rectangle([x + w * 0.2, y - 10, x + w * 0.7, y + 12], radius=8, fill="#F6EFDDCC")
    art = blend(art, clouds)

    ridges = [
        (0.46, "#4E756B", 66),
        (0.56, "#3A5C52", 92),
        (0.68, "#29443C", 120),
    ]
    for base, color, amp in ridges:
        layer = overlay(image)
        draw = ImageDraw.Draw(layer)
        points = [(0, height)]
        x = 0
        y0 = height * base
        while x <= width:
            y = y0 - rng.uniform(0, amp) + math.sin(x / 130 + variant) * amp * 0.25
            points.append((x, y))
            x += rng.uniform(40, 80)
        points.extend([(width, height), (0, height)])
        draw.polygon(points, fill=color)
        art = blend(art, layer)

    birds = overlay(image)
    bdraw = ImageDraw.Draw(birds)
    for _ in range(6):
        x = rng.uniform(width * 0.1, width * 0.9)
        y = rng.uniform(height * 0.1, height * 0.4)
        s = rng.uniform(7, 12)
        bdraw.line([(x - s, y), (x, y - s * 0.7)], fill="#29443C", width=3)
        bdraw.line([(x, y - s * 0.7), (x + s, y)], fill="#29443C", width=3)
    art = blend(art, birds)

    trees = overlay(image)
    tdraw = ImageDraw.Draw(trees)
    for _ in range(12):
        x = rng.uniform(width * 0.04, width * 0.96)
        base = height * rng.uniform(0.70, 0.80)
        s = rng.uniform(22, 40)
        tdraw.polygon([(x, base - s), (x - s * 0.42, base), (x + s * 0.42, base)], fill="#1E352E")
        tdraw.polygon([(x, base - s * 1.45), (x - s * 0.34, base - s * 0.5), (x + s * 0.34, base - s * 0.5)], fill="#1E352E")
        tdraw.rectangle([x - 3, base, x + 3, base + 12], fill="#1E352E")
    art = blend(art, trees)
    if variant == 0:
        art = halftone(art, rng, (0, height * 0.06, width * 0.4, height * 0.3), "#C9B58388", 12, (1.0, 3.0), axis="x")
    return art


def art_night_flight(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    stars = overlay(image)
    sdraw = ImageDraw.Draw(stars)
    draw_stars(sdraw, rng, 90, (0, 0, width, height * 0.6), "#FFE9F7", 2.0)
    art = blend(art, stars)

    moon = overlay(image)
    mdraw = ImageDraw.Draw(moon)
    mx, my, mr = width * 0.78, height * 0.16, width * 0.09
    mdraw.ellipse([mx - mr, my - mr, mx + mr, my + mr], fill="#FFE9F7")
    mdraw.ellipse([mx - mr * 0.55, my - mr * 1.1, mx + mr * 1.45, my + mr * 0.9], fill="#2A1B52")
    art = blend(art, moon)

    trail = overlay(image)
    tdraw = ImageDraw.Draw(trail)
    points = []
    for i in range(60):
        t = i / 59
        x = width * (0.96 - 0.84 * t)
        y = height * (0.38 + 0.42 * t)
        points.append((x, y))
    for i in range(0, len(points) - 1):
        if i % 2 == 0:
            a, b = points[i], points[i + 1]
            tdraw.line([a, b], fill="#F3E4FF77", width=4)
    art = blend(art, trail)

    plane = overlay(image)
    pdraw = ImageDraw.Draw(plane)
    px, py = width * (0.44 - 0.04 * variant), height * (0.66 + 0.03 * variant)
    pdraw.polygon([(px - 132, py + 12), (px + 132, py - 12), (px + 108, py + 22), (px - 114, py + 38)], fill="#140B26")
    pdraw.polygon([(px - 27, py - 3), (px + 52, py - 72), (px + 70, py - 62), (px + 14, py + 6)], fill="#140B26")
    pdraw.polygon([(px - 27, py + 18), (px - 80, py + 80), (px - 98, py + 70), (px - 46, py + 15)], fill="#140B26")
    pdraw.polygon([(px - 132, py + 12), (px - 158, py - 28), (px - 118, py + 3)], fill="#140B26")
    pdraw.ellipse([px + 100, py - 14, px + 130, py + 2], fill="#FFD9F2")
    art = blend(art, plane)

    lights = overlay(image)
    ldraw = ImageDraw.Draw(lights)
    for i in range(9):
        t = i / 8
        y = height * (0.72 + 0.26 * t)
        half = width * (0.10 + 0.30 * t)
        ldraw.ellipse(
            [width * 0.5 - half - 4, y - 4, width * 0.5 - half + 4, y + 4],
            fill="#FFD9A0",
        )
        ldraw.ellipse(
            [width * 0.5 + half - 4, y - 4, width * 0.5 + half + 4, y + 4],
            fill="#FFD9A0",
        )
    art = blend(art, lights)
    if variant == 0:
        art = halftone(art, rng, (width * 0.55, height * 0.06, width, height * 0.3), "#D98FC166", 12, (1.0, 3.2), axis="x")
    return art


def art_paper_dynasty(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    sun = overlay(image)
    sdraw = ImageDraw.Draw(sun)
    sx, sy, sr = width * 0.30, height * 0.20, width * 0.15
    sdraw.ellipse([sx - sr, sy - sr, sx + sr, sy + sr], fill="#F5C45E")
    art = blend(art, sun)

    def roof(cx, top, w, h, color):
        layer = overlay(image)
        draw = ImageDraw.Draw(layer)
        draw.polygon(
            [
                (cx - w, top + h * 0.42),
                (cx - w * 0.55, top + h * 0.06),
                (cx + w * 0.55, top + h * 0.06),
                (cx + w, top + h * 0.42),
                (cx + w * 0.84, top + h * 0.54),
                (cx - w * 0.84, top + h * 0.54),
            ],
            fill=color,
        )
        draw.rectangle([cx - w * 0.7, top + h * 0.54, cx + w * 0.7, top + h * 1.35], fill=color)
        draw.rectangle([cx - w * 0.12, top + h * 0.02, cx + w * 0.12, top + h * 0.16], fill=color)
        return layer

    art = blend(art, roof(width * 0.5, height * 0.30 + variant * 8, width * 0.46, 150, "#4A0A18"))
    art = blend(art, roof(width * 0.5, height * 0.44 + variant * 8, width * 0.36, 140, "#2A050F"))
    art = blend(art, roof(width * 0.5, height * 0.58 + variant * 8, width * 0.26, 130, "#16030A"))

    lanterns = overlay(image)
    ldraw = ImageDraw.Draw(lanterns)
    for i, offset in enumerate((-0.19, -0.06, 0.11, 0.22)):
        x = width * (0.5 + offset)
        y = height * (0.80 + 0.02 * (i % 2))
        ldraw.line([(x, y - 60), (x, y - 16)], fill="#F5C45E55", width=3)
        ldraw.ellipse([x - 15, y - 16, x + 15, y + 18], fill="#F5C45E")
    art = blend(art, lanterns)
    if variant == 0:
        art = halftone(art, rng, (width * 0.6, height * 0.05, width, height * 0.3), "#F5C45E55", 12, (1.0, 3.0), axis="x")
    return art


def art_beyond_lightyear(image, rng, variant=0):
    width, height = image.size
    art = image.convert("RGBA")
    nebula = overlay(image)
    ndraw = ImageDraw.Draw(nebula)
    for _ in range(22):
        x = rng.uniform(0, width)
        y = rng.uniform(0, height * 0.8)
        r = rng.uniform(60, 150)
        tone = rng.choice(["#2F6FEB66", "#6D3FD166", "#1B7F7966"])
        ndraw.ellipse([x - r, y - r * 0.6, x + r, y + r * 0.6], fill=tone)
    nebula = nebula.filter(ImageFilter.GaussianBlur(46))
    art = blend(art, nebula)

    stars = overlay(image)
    sdraw = ImageDraw.Draw(stars)
    draw_stars(sdraw, rng, 130, (0, 0, width, height), "#DDEFFF", 2.2)
    draw_sparkles(sdraw, rng, 5, (30, 30, width - 30, height * 0.6), "#FFFFFF", 9)
    art = blend(art, stars)

    comet = overlay(image)
    cdraw = ImageDraw.Draw(comet)
    cx, cy = width * (0.68 - 0.06 * variant), height * (0.34 + 0.04 * variant)
    cdraw.polygon([(cx - 14, cy), (cx - 320, cy + 90), (cx - 300, cy + 128), (cx - 6, cy + 16)], fill="#8FE3FF55")
    cdraw.ellipse([cx - 16, cy - 16, cx + 16, cy + 16], fill="#DFF6FF")
    cdraw.ellipse([cx - 26, cy - 26, cx + 26, cy + 26], outline="#8FE3FF88", width=3)
    art = blend(art, comet)

    planet = overlay(image)
    pdraw = ImageDraw.Draw(planet)
    px, py, pr = width * 0.26, height * 0.68, width * 0.11
    pdraw.ellipse([px - pr, py - pr, px + pr, py + pr], fill="#1B7F79")
    pdraw.ellipse([px - pr * 0.7, py - pr, px + pr * 0.9, py + pr * 0.5], fill="#2F6FEB")
    pdraw.ellipse([px - pr * 1.6, py - pr * 0.42, px + pr * 1.6, py + pr * 0.42], outline="#8FE3FFAA", width=6)
    art = blend(art, planet)

    astronaut = overlay(image)
    adraw = ImageDraw.Draw(astronaut)
    ax, ay, s = width * (0.58 + 0.05 * variant), height * 0.72, 1.45
    adraw.ellipse([ax - 15 * s, ay - 44 * s, ax + 15 * s, ay - 14 * s], fill="#E8F4FF")
    adraw.ellipse([ax - 10 * s, ay - 39 * s, ax + 10 * s, ay - 19 * s], fill="#2F6FEB")
    adraw.rounded_rectangle([ax - 19 * s, ay - 14 * s, ax + 19 * s, ay + 34 * s], radius=14, fill="#E8F4FF")
    adraw.rounded_rectangle([ax - 40 * s, ay - 8 * s, ax - 16 * s, ay + 8 * s], radius=8, fill="#E8F4FF")
    adraw.rounded_rectangle([ax + 16 * s, ay - 8 * s, ax + 40 * s, ay + 8 * s], radius=8, fill="#E8F4FF")
    adraw.rounded_rectangle([ax - 18 * s, ay + 32 * s, ax - 2 * s, ay + 66 * s], radius=8, fill="#E8F4FF")
    adraw.rounded_rectangle([ax + 2 * s, ay + 32 * s, ax + 18 * s, ay + 66 * s], radius=8, fill="#E8F4FF")
    adraw.line([(ax, ay + 66 * s), (ax - 16 * s, ay + 120 * s)], fill="#8FE3FFAA", width=3)
    art = blend(art, astronaut)
    return art


MOTIFS = {
    "starfall-drift": art_starfall,
    "deep-whisper": art_deep_whisper,
    "city-lights": art_city_lights,
    "clockwork-heart": art_clockwork_heart,
    "mountain-tales": art_mountain_tales,
    "night-flight": art_night_flight,
    "paper-dynasty": art_paper_dynasty,
    "beyond-lightyear": art_beyond_lightyear,
}


# ── 版式：主标题 / 出版条（封面专用）──────────────────────────────────────


def draw_title_text(image, text, y, size, fill, stroke, stroke_width):
    draw = ImageDraw.Draw(image)
    f = font(HEITI, size, HEITI_INDEX)
    bbox = draw.textbbox((0, 0), text, font=f, stroke_width=stroke_width)
    x = (image.width - (bbox[2] - bbox[0])) / 2 - bbox[0]
    draw.text((x, y), text, font=f, fill=fill, stroke_width=stroke_width, stroke_fill=stroke)


def draw_tracked_text(image, text, y, size, fill, tracking):
    draw = ImageDraw.Draw(image)
    f = font(LATIN_BOLD, size)
    widths = [draw.textlength(ch, font=f) for ch in text]
    total = sum(widths) + tracking * (len(text) - 1)
    x = (image.width - total) / 2
    for ch, w in zip(text, widths):
        draw.text((x, y), ch, font=f, fill=fill)
        x += w + tracking


def draw_masthead(image, series):
    # 顶部压一层由深到透的暗带：保证大标题在任何插画上都读得清
    peak = series.get("band_alpha", 205)
    band = overlay(image)
    bdraw = ImageDraw.Draw(band)
    top_color = hex_color(series["ink"])
    for y in range(300):
        alpha = int(peak * max(0.0, 1 - y / 300) ** 1.4)
        bdraw.line([(0, y), (image.width, y)], fill=(top_color[0], top_color[1], top_color[2], alpha))
    image.alpha_composite(band)
    draw = ImageDraw.Draw(image)
    title = series["title"]
    size = 108 if image.width >= 800 else 96
    draw_title_text(image, title, 58, size, series["paper"], "#10060C", 9)
    draw_tracked_text(image, series["english"], 196, 34, series["paper"], 8)
    draw.line([(image.width * 0.18, 252), (image.width * 0.82, 252)], fill=series["paper"], width=3)


def draw_publisher_strip(image, series):
    band = overlay(image)
    bdraw = ImageDraw.Draw(band)
    top = image.height - 74
    bdraw.rectangle([0, top, image.width, image.height], fill="#0B0B0ECC")
    bdraw.line([(0, top), (image.width, top)], fill=series["accent"], width=3)
    image.alpha_composite(band)
    draw = ImageDraw.Draw(image)
    f = font(HEITI, 30, HEITI_INDEX)
    draw.text((28, top + 20), "拾光漫画", font=f, fill=series["paper"])
    latin = font(LATIN_BOLD, 26)
    draw.text((image.width - 300, top + 22), "QUAN CAI 40P", font=latin, fill=series["paper"])
    draw.text((image.width - 92, top + 22), "¥ 12", font=latin, fill=series["accent"])


def compose_cover(series, size=(800, 1200), variant=0):
    rng = random.Random(f"cover-{series['slug']}-{variant}")
    stops = [(0.0, series["bg"][0]), (0.55, series["bg"][1]), (1.0, series["bg"][2])]
    image = vertical_gradient(size, stops)
    image = MOTIFS[series["slug"]](image, rng, variant=variant)
    image = paper_grain(image, rng)
    image = vignette(image)
    draw_masthead(image, series)
    draw_publisher_strip(image, series)
    return image.convert("RGB")


def compose_page(series, variant=0, size=(800, 1200)):
    rng = random.Random(f"page-{series['slug']}-{variant}")
    stops = [(0.0, series["bg"][0]), (0.55, series["bg"][1]), (1.0, series["bg"][2])]
    image = vertical_gradient(size, stops)
    image = MOTIFS[series["slug"]](image, rng, variant=variant + 1)
    image = paper_grain(image, rng)
    image = vignette(image, 54)
    draw = ImageDraw.Draw(image)
    draw.rectangle([10, 10, size[0] - 10, size[1] - 10], outline="#F5F1E8AA", width=4)
    f = font(HEITI, 26, HEITI_INDEX)
    label = f"{series['title']} · 内页样张"
    width = draw.textlength(label, font=f)
    draw.text((size[0] - width - 34, size[1] - 52), label, font=f, fill="#F5F1E8CC")
    return image.convert("RGB")


def quantized_png(image):
    return image.quantize(colors=160, method=Image.MEDIANCUT, dither=Image.FLOYDSTEINBERG)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    written = 0
    for series in SERIES:
        cover = compose_cover(series)
        path = OUT / f"{series['slug']}-cover.png"
        quantized_png(cover).save(path, optimize=True)
        written += 1

    # 「山海拾遗」第二期的变体封面（系列详情 / 搜索截图里的两份同系列样书）
    mountain = SERIES[4]
    variant_b = compose_cover(mountain, variant=1)
    quantized_png(variant_b).save(OUT / "mountain-tales-cover-b.png", optimize=True)
    written += 1

    # 「夜航西飞」第二期的变体封面（系列/卷二的两份样书）
    night_flight = SERIES[5]
    night_b = compose_cover(night_flight, variant=1)
    quantized_png(night_b).save(OUT / "night-flight-cover-b.png", optimize=True)
    written += 1

    starfall = SERIES[0]
    page_a = compose_page(starfall, variant=0, size=(700, 900))
    page_b = compose_page(starfall, variant=1, size=(800, 1200))
    wide = compose_page(starfall, variant=2, size=(1200, 750))
    quantized_png(page_a).save(OUT / "starfall-drift-page-a.png", optimize=True)
    quantized_png(page_b).save(OUT / "starfall-drift-page-b.png", optimize=True)
    quantized_png(wide).save(OUT / "starfall-drift-wide.png", optimize=True)
    written += 3
    print(f"已生成 {written} 张素材 → {OUT}")


if __name__ == "__main__":
    main()
