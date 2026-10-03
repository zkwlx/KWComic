#!/usr/bin/env python3
"""生成 03b「几何极简 · 墨底」的前景图形放大档位，并输出对比图。

源文件只有 05-minimal-ink/ 里那一份；这里按档位把前景组整体缩放，
写到 preview/scale-<档位>/ 下，再拼一张 preview/scale-compare.svg 供挑选。
定稿时把选中的比例写回源文件，这些产物不必入库（preview/ 已忽略）。

注意：源文件里已经写死的定稿比例（当前 124%）会先归一化回 100% 基准，
所以档位始终相对“原始基准图形”而言，重复运行不会叠加放大。
"""

import re
from pathlib import Path

CONCEPT_DIR = Path(__file__).resolve().parent
PREVIEW_DIR = CONCEPT_DIR / "preview"

SHEET_SIZE = 1900
FONT = "-apple-system, 'PingFang SC', 'Helvetica Neue', Helvetica, Arial, sans-serif"

# 图形放大档位（同一档位对两个图标一视同仁）
SCALE_STEPS = [1.0, 1.12, 1.24, 1.36]

# 每类图标：源文件、缩放锚点（图形视觉中心）、图形外接框 (x0, y0, x1, y1)
GLYPHS = {
    "library": {
        "source": CONCEPT_DIR / "05-minimal-ink" / "minimal-ink-library.svg",
        "anchor": (512, 516),
        "bbox": (276, 330, 748, 710),
    },
    "reader": {
        "source": CONCEPT_DIR / "05-minimal-ink" / "minimal-ink-reader.svg",
        "anchor": (512, 520),
        "bbox": (332, 368, 692, 730),
    },
}
GLYPH_GROUP = '<g filter="url(#ds)">'
# 源文件里可能已写入定稿比例：<g filter="url(#ds)" transform="...">，缩放前先去掉
GLYPH_GROUP_PATTERN = re.compile(r'<g filter="url\(#ds\)"(?: transform="[^"]*")?>')


def text(
    x: float,
    y: float,
    content: str,
    size: float,
    fill: str,
    weight: int = 400,
    anchor: str = "start",
) -> str:
    """anchor 取 start / middle / end。"""
    return (
        f'<text x="{x:g}" y="{y:g}" font-family="{FONT}" font-size="{size:g}" '
        f'font-weight="{weight}" text-anchor="{anchor}" fill="{fill}">{content}</text>'
    )


def scale_step_dir(step: float) -> str:
    return f"scale-{round(step * 100)}"


def scaled_svg(text_content: str, step: float, anchor: tuple[int, int]) -> str:
    """把唯一的前景组归一到基准后，再包一层围绕锚点的缩放；step=1 输出基准。"""
    if len(GLYPH_GROUP_PATTERN.findall(text_content)) != 1:
        raise SystemExit("前景组 <g filter=\"url(#ds)\"> 不唯一，无法安全缩放")
    base_content = GLYPH_GROUP_PATTERN.sub(GLYPH_GROUP, text_content)
    if step == 1.0:
        return base_content
    ax, ay = anchor
    transform = f'transform="translate({ax} {ay}) scale({step}) translate({-ax} {-ay})"'
    return base_content.replace(GLYPH_GROUP, f'<g filter="url(#ds)" {transform}>')


def coverage(bbox: tuple[int, int, int, int], step: float) -> int:
    """图形最大边占圆角方块边长（824）的百分比，四舍五入。"""
    x0, y0, x1, y1 = bbox
    longest_edge = max(x1 - x0, y1 - y0) * step
    return round(longest_edge / 824 * 100)


def write_variants() -> None:
    for step in SCALE_STEPS:
        step_dir = PREVIEW_DIR / scale_step_dir(step)
        step_dir.mkdir(parents=True, exist_ok=True)
        for kind, glyph in GLYPHS.items():
            source_text = glyph["source"].read_text(encoding="utf-8")
            out_path = step_dir / f"minimal-ink-{kind}.svg"
            out_path.write_text(scaled_svg(source_text, step, glyph["anchor"]), encoding="utf-8")
            print(f"wrote {out_path.relative_to(CONCEPT_DIR)}")


def build_compare_sheet() -> str:
    parts: list[str] = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{SHEET_SIZE}" height="{SHEET_SIZE}" '
        f'viewBox="0 0 {SHEET_SIZE} {SHEET_SIZE}">',
        '<rect width="100%" height="100%" fill="#FFFFFF"/>',
        text(80, 108, "03b 几何极简 · 墨底 —— 前景图形大小对比", 46, "#16181D", 700),
        text(80, 152, "只放大前景图形，底色与图形本身不变；占比 = 图形最大边 ÷ 圆角方块边长（824）",
             24, "#6B7280"),
        text(1820, 108, "2026-10-03", 24, "#9AA1AC", anchor="end"),
        text(1820, 152, "第 3 轮 · 尺寸档位", 24, "#9AA1AC", anchor="end"),
        '<line x1="80" y1="184" x2="1820" y2="184" stroke="#E4E7EC" stroke-width="2"/>',
    ]

    row_top = 200
    row_height = 400
    for index, step in enumerate(SCALE_STEPS):
        top = row_top + index * row_height
        step_dir = scale_step_dir(step)
        library = f"./{step_dir}/minimal-ink-library.svg"
        reader = f"./{step_dir}/minimal-ink-reader.svg"
        tag = f"{round(step * 100)}%"
        if round(step * 100) == 124:
            tag += "（已选定）"
        elif index == 0:
            tag += "（基准）"

        parts.append(text(80, top + 96, tag, 44, "#2F6FEB", 700))
        parts.append(text(80, top + 142, f"图形最大边：书库 {coverage(GLYPHS['library']['bbox'], step)}%"
                                          f" · 阅读器 {coverage(GLYPHS['reader']['bbox'], step)}%",
                          22, "#6B7280"))

        # 320px 主视图
        parts.append(f'<image x="600" y="{top + 20}" width="320" height="320" href="{library}"/>')
        parts.append(f'<image x="960" y="{top + 20}" width="320" height="320" href="{reader}"/>')
        parts.append(text(760, top + 372, "书库", 22, "#3F4757", 600, anchor="middle"))
        parts.append(text(1120, top + 372, "阅读器", 22, "#3F4757", 600, anchor="middle"))

        # 小尺寸阶梯：128 / 64 / 32
        strip = [
            ("128 px", 128, 20, 94),
            ("64 px", 64, 150, 192),
            ("32 px", 32, 240, 266),
        ]
        for label, size, icon_offset, label_offset in strip:
            parts.append(text(1420, top + label_offset, label, 20, "#9AA1AC", anchor="end"))
            parts.append(f'<image x="1440" y="{top + icon_offset}" width="{size}" height="{size}" '
                         f'href="{library}"/>')
            parts.append(f'<image x="{1440 + size + 12}" y="{top + icon_offset}" width="{size}" '
                         f'height="{size}" href="{reader}"/>')

        if index < len(SCALE_STEPS) - 1:
            parts.append(f'<line x1="80" y1="{top + 384}" x2="1820" y2="{top + 384}" '
                         f'stroke="#EDEFF3" stroke-width="2"/>')

    parts.append(text(80, 1836, "对照：100% 时前景只占方块约一半，四周留白偏多；档位越高越饱满，"
                               "但图形与方块边缘的距离也越紧。", 22, "#6B7280"))
    parts.append(text(80, 1872, "已选定 124% 并写回 05-minimal-ink/ 源文件；"
                               "这张图保留作档位留档，后续如需调档可直接改源文件的比例。", 22, "#9AA1AC"))
    parts.append("</svg>")
    return "\n".join(parts)


def main() -> None:
    PREVIEW_DIR.mkdir(parents=True, exist_ok=True)
    write_variants()
    sheet_path = PREVIEW_DIR / "scale-compare.svg"
    sheet_path.write_text(build_compare_sheet(), encoding="utf-8")
    print(f"wrote {sheet_path.relative_to(CONCEPT_DIR)}")


if __name__ == "__main__":
    main()
