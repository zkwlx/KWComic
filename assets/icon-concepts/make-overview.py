#!/usr/bin/env python3
"""生成 assets/icon-concepts/preview/overview.svg：四套方案的多尺寸对比图。

对比图是渲染产物，源文件是各套目录里的 SVG；改图标后重跑 render.sh 即可。
"""

from pathlib import Path

CONCEPT_DIR = Path(__file__).resolve().parent
SHEET_SIZE = 2060

# 顺序即展示顺序：编号 / 文件前缀 / 名称 / 设计说明 / 色板
ICON_SETS = [
    {
        "code": "01",
        "slug": "paper",
        "name": "纸墨书卷",
        "note": "暖纸底；书架与精装书。温和拟物，最接近现有奶油色图标。",
        "colors": ["#FDF9F1", "#2F6FEB", "#262930", "#E4A62F"],
    },
    {
        "code": "02",
        "slug": "panels",
        "name": "漫画分镜",
        "note": "墨黑底；2×2 分镜格与折角漫画页。漫画气质最强。",
        "colors": ["#191C23", "#2B3140", "#4C8BFF", "#F2EDE4"],
    },
    {
        "code": "03",
        "slug": "minimal",
        "name": "几何极简",
        "note": "白底；三本书与对开书页。形状最少，16px 最稳。",
        "colors": ["#FFFFFF", "#2F6FEB", "#A9C4F7", "#1B1D22"],
    },
    {
        "code": "03b",
        "slug": "minimal-ink",
        "name": "几何极简 · 墨底",
        "note": "03 的图形 + 02 的墨底；墨色层板与书签改成浅色。",
        "colors": ["#191C23", "#2B3140", "#4C8BFF", "#B7C4D8"],
    },
    {
        "code": "04",
        "slug": "bubbles",
        "name": "气泡层叠",
        "note": "蓝紫渐变；对话框里放封面与打开的书。个性最强。",
        "colors": ["#3D74F6", "#7B5CFF", "#FFFFFF", "#2F6FEB"],
    },
]

FONT = "-apple-system, 'PingFang SC', 'Helvetica Neue', Helvetica, Arial, sans-serif"


def icon_href(slug: str, kind: str) -> str:
    """返回图标的相对路径；kind 取 library / reader。"""
    folder = next(name for name in sorted(p.name for p in CONCEPT_DIR.iterdir()) if name.endswith(slug))
    return f"../{folder}/{slug}-{kind}.svg"


def image(href: str, x: float, y: float, size: float) -> str:
    return f'<image x="{x:g}" y="{y:g}" width="{size:g}" height="{size:g}" href="{href}"/>'


def text(
    x: float,
    y: float,
    content: str,
    size: float,
    fill: str,
    weight: int = 400,
    anchor: str = "start",
) -> str:
    """anchor 取 start / middle / end，用于左对齐、居中、右对齐。"""
    return (
        f'<text x="{x:g}" y="{y:g}" font-family="{FONT}" font-size="{size:g}" '
        f'font-weight="{weight}" text-anchor="{anchor}" fill="{fill}">{content}</text>'
    )


def build_sheet() -> str:
    parts: list[str] = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{SHEET_SIZE}" height="{SHEET_SIZE}" '
        f'viewBox="0 0 {SHEET_SIZE} {SHEET_SIZE}">',
        '<rect width="100%" height="100%" fill="#FFFFFF"/>',
        text(80, 108, "KWComic 应用图标 · 方案对比", 46, "#16181D", 700),
        text(80, 152, "每套含「书库」与「阅读器」；03b = 03 的图形 + 02 的墨底；源文件 1024×1024 SVG",
             24, "#6B7280"),
        text(1720, 108, "2026-10-03", 24, "#9AA1AC", anchor="end"),
        text(1720, 152, "第 2 轮概念稿", 24, "#9AA1AC", anchor="end"),
        '<line x1="80" y1="184" x2="1720" y2="184" stroke="#E4E7EC" stroke-width="2"/>',
    ]

    row_height = 316
    row_top = 208
    for index, icon_set in enumerate(ICON_SETS):
        slug = icon_set["slug"]
        top = row_top + index * row_height
        library = icon_href(slug, "library")
        reader = icon_href(slug, "reader")

        parts.append(text(80, top + 60, icon_set["code"], 36, "#2F6FEB", 700))
        parts.append(text(172, top + 58, icon_set["name"], 34, "#16181D", 600))
        parts.append(f'<foreignObject x="80" y="{top + 84}" width="330" height="140">'
                     f'<div xmlns="http://www.w3.org/1999/xhtml" style="font-family:{FONT};'
                     f'font-size:21px;line-height:1.5;color:#6B7280">{icon_set["note"]}</div>'
                     f'</foreignObject>')
        for dot_index, color in enumerate(icon_set["colors"]):
            cx = 92 + dot_index * 40
            parts.append(f'<circle cx="{cx}" cy="{top + 250}" r="13" fill="{color}" '
                         f'stroke="#00000018" stroke-width="2"/>')

        # 200px 主视图
        parts.append(image(library, 470, top + 14, 200))
        parts.append(image(reader, 700, top + 14, 200))
        parts.append(text(570, top + 254, "书库", 24, "#3F4757", 600))
        parts.append(text(800, top + 254, "阅读器", 24, "#3F4757", 600))

        # 深色桌面检查
        parts.append(f'<rect x="950" y="{top + 26}" width="230" height="230" rx="42" fill="#1C1F27"/>')
        parts.append(image(library, 968, top + 44, 92))
        parts.append(image(reader, 1072, top + 44, 92))
        parts.append(text(1065, top + 214, "深色底检查", 19, "#8C93A1"))

        # 尺寸阶梯：64 / 32 / 16
        parts.append(text(1240, top + 60, "64 px", 20, "#9AA1AC"))
        parts.append(image(library, 1240, top + 76, 64))
        parts.append(image(reader, 1320, top + 76, 64))
        parts.append(text(1440, top + 84, "32 px", 20, "#9AA1AC"))
        parts.append(image(library, 1440, top + 100, 32))
        parts.append(image(reader, 1490, top + 100, 32))
        parts.append(text(1560, top + 102, "16 px", 20, "#9AA1AC"))
        parts.append(image(library, 1560, top + 118, 16))
        parts.append(image(reader, 1592, top + 118, 16))

        if index < len(ICON_SETS) - 1:
            parts.append(f'<line x1="80" y1="{top + 292}" x2="1720" y2="{top + 292}" '
                         f'stroke="#EDEFF3" stroke-width="2"/>')

    dock_top = 1820
    parts.append(f'<rect x="80" y="{dock_top}" width="1640" height="194" rx="46" fill="#22252E"/>')
    parts.append(text(120, dock_top - 22, "并排检查：同一尺寸下能否一眼区分书库 / 阅读器", 22, "#6B7280"))
    for index, icon_set in enumerate(ICON_SETS):
        base_x = 110 + index * 316
        parts.append(image(icon_href(icon_set["slug"], "library"), base_x, dock_top + 30, 96))
        parts.append(image(icon_href(icon_set["slug"], "reader"), base_x + 104, dock_top + 30, 96))
        parts.append(text(base_x + 100, dock_top + 176, f"{icon_set['code']} {icon_set['name']}",
                          19, "#C6CBD6", weight=600, anchor="middle"))

    parts.append("</svg>")
    return "\n".join(parts)


def build_pair(icon_set: dict) -> str:
    """每套一张 1024×1024 的「书库 + 阅读器」并排图，便于逐个方案细看。"""
    slug = icon_set["slug"]
    return "\n".join(
        [
            '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" '
            'viewBox="0 0 1024 1024">',
            '<rect width="1024" height="1024" fill="#F5F6F8"/>',
            text(512, 128, f"{icon_set['code']} {icon_set['name']}", 44,
                 "#16181D", 700, anchor="middle"),
            text(512, 176, icon_set["note"], 24, "#6B7280", anchor="middle"),
            image(icon_href(slug, "library"), 112, 264, 400),
            image(icon_href(slug, "reader"), 512, 264, 400),
            text(312, 748, "书库", 32, "#3F4757", 600, anchor="middle"),
            text(712, 748, "阅读器", 32, "#3F4757", 600, anchor="middle"),
            "</svg>",
        ]
    )


def main() -> None:
    preview_dir = CONCEPT_DIR / "preview"
    preview_dir.mkdir(parents=True, exist_ok=True)
    (preview_dir / "overview.svg").write_text(build_sheet(), encoding="utf-8")
    print(f"wrote {preview_dir / 'overview.svg'}")
    for icon_set in ICON_SETS:
        pair_path = preview_dir / f"pair-{icon_set['slug']}.svg"
        pair_path.write_text(build_pair(icon_set), encoding="utf-8")
        print(f"wrote {pair_path}")


if __name__ == "__main__":
    main()
