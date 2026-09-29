#!/usr/bin/env python3
"""生成一个演示漫画库（CBZ），用来直观检查 Slint 书库的显示效果。

    python3 demo/make-demo-library.py [输出目录]

每个 CBZ 内含若干页 PNG（第一页当封面）与（部分）ComicInfo.xml，
目录结构按系列分子目录，模拟真实库的样子。
"""

import io
import os
import random
import sys
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent / "comics")

SERIES = [
    ("星际漂流", "Starfall Drift", "#2F6FEB", "#8E5BD9"),
    ("城市之光", "City Lights", "#F3A712", "#E4572E"),
    ("深海底语", "Deep Whisper", "#1B7F79", "#2E9E5B"),
    ("机械之心", "Clockwork Heart", "#6B6B70", "#333335"),
    ("山海拾遗", "Mountain Tales", "#A8C256", "#2E9E5B"),
    ("夜航西飞", "Night Flight", "#8E5BD9", "#D94F8A"),
    ("纸上王朝", "Paper Dynasty", "#D94F8A", "#F3A712"),
    ("光年之外", "Beyond Lightyear", "#2F6FEB", "#1B7F79"),
]

AUTHORS = ["林望舒", "周野", "苏乐山", "陈默", "白石"]
PUBLISHERS = ["拾光漫画", "星海文化", "山海社"]
GENRES = ["科幻", "奇幻", "日常", "悬疑", "冒险"]


def font(size: int):
    for path in (
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Supplemental/Songti.ttc",
        "/System/Library/Fonts/Helvetica.ttc",
        "/Library/Fonts/Arial.ttf",
    ):
        if os.path.exists(path):
            try:
                return ImageFont.truetype(path, size)
            except OSError:
                continue
    return ImageFont.load_default()


def gradient(width: int, height: int, top: str, bottom: str) -> Image.Image:
    image = Image.new("RGB", (width, height), top)
    draw = ImageDraw.Draw(image)
    top_rgb = tuple(int(top[i : i + 2], 16) for i in (1, 3, 5))
    bottom_rgb = tuple(int(bottom[i : i + 2], 16) for i in (1, 3, 5))
    for y in range(height):
        ratio = y / max(1, height - 1)
        color = tuple(
            int(top_rgb[channel] + (bottom_rgb[channel] - top_rgb[channel]) * ratio)
            for channel in range(3)
        )
        draw.line([(0, y), (width, y)], fill=color)
    return image


def cover_page(title: str, subtitle: str, top: str, bottom: str, number: int) -> bytes:
    width, height = 800, 1200
    image = gradient(width, height, top, bottom)
    draw = ImageDraw.Draw(image)
    draw.rectangle([40, 40, width - 40, height - 40], outline="#ffffffcc", width=4)
    draw.text((70, 120), title, font=font(84), fill="#ffffff")
    draw.text((70, 240), subtitle, font=font(34), fill="#ffffffcc")
    draw.text((70, height - 260), f"第 {number} 期", font=font(48), fill="#ffffff")
    draw.text((70, height - 170), "KWComic 演示数据", font=font(28), fill="#ffffff99")
    buffer = io.BytesIO()
    image.save(buffer, format="PNG")
    return buffer.getvalue()


def inner_page(series: str, page: int, total: int, tint: str) -> bytes:
    width, height = 800, 1200
    image = Image.new("RGB", (width, height), "#f2f0eb")
    draw = ImageDraw.Draw(image)
    draw.rectangle([0, 0, width, 90], fill=tint)
    draw.text((30, 24), f"{series} · 第 {page} / {total} 页", font=font(32), fill="#ffffff")
    draw.rectangle([60, 160, width - 60, 520], outline="#c9c4ba", width=3)
    draw.rectangle([60, 580, width - 60, 940], outline="#c9c4ba", width=3)
    draw.text((90, 220), "（演示页：用来占位的面板）", font=font(28), fill="#8a857c")
    draw.text((90, 640), "真实漫画页会在这里显示", font=font(28), fill="#8a857c")
    buffer = io.BytesIO()
    image.save(buffer, format="PNG")
    return buffer.getvalue()


def comic_info(series: str, number: int, title: str, author: str, publisher: str, genre: str, year: int) -> str:
    return f"""<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>{title}</Title>
  <Series>{series}</Series>
  <Number>{number}</Number>
  <Writer>{author}</Writer>
  <Penciller>{author}</Penciller>
  <Publisher>{publisher}</Publisher>
  <Genre>{genre}</Genre>
  <Year>{year}</Year>
  <Summary>这是《{series}》第 {number} 期的演示简介，用于检查信息面板的排版与文本换行。</Summary>
</ComicInfo>
"""


def main() -> None:
    random.seed(20260928)
    ROOT.mkdir(parents=True, exist_ok=True)
    total = 0
    for index, (series, english, top, bottom) in enumerate(SERIES):
        directory = ROOT / series
        directory.mkdir(exist_ok=True)
        issues = 3 + (index % 2)
        author = AUTHORS[index % len(AUTHORS)]
        publisher = PUBLISHERS[index % len(PUBLISHERS)]
        genre = GENRES[index % len(GENRES)]
        year = 2019 + (index % 6)
        for number in range(1, issues + 1):
            title = f"{series} 第 {number:02d} 期"
            pages = 6 + (number % 3)
            path = directory / f"{series} {number:03d}.cbz"
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
                archive.writestr("001.png", cover_page(title, english, top, bottom, number))
                for page in range(2, pages + 1):
                    archive.writestr(
                        f"{page:03d}.png",
                        inner_page(series, page, pages, top),
                    )
                if number != 2:  # 留一部分没有 ComicInfo.xml，模拟真实库
                    archive.writestr(
                        "ComicInfo.xml",
                        comic_info(series, number, title, author, publisher, genre, year),
                    )
            total += 1
    print(f"已生成 {total} 部演示漫画 → {ROOT}")


if __name__ == "__main__":
    main()

