#!/usr/bin/env python3
"""生成 fixtures/sample-comic.pdf：3 页的最小 PDF，每页有页码与不同宽度的色条。

用途：手工验证 PDF 阅读（`./scripts/dev-app.sh reader fixtures/sample-comic.pdf`）与截图场景；
Info 字典（标题 / 作者 / 主题 / 关键词 / 创建日期）供书库「PDF 元数据入库」用例断言
（`docs/03` 第 4 节）；
不依赖任何第三方库——PDF 结构（对象 / xref / 内容流）在这里直接拼出来。
"""

from pathlib import Path

PAGES = 3
WIDTH, HEIGHT = 420, 595  # A5 竖版，单位 point

# Info 字典（元数据入库用例断言这些值；标题 / 主题用非 ASCII 顺带验证 UTF-16BE 读取）
INFO_TITLE = "星落纪年 第7话"
INFO_AUTHOR = "KWComic Demo"
INFO_SUBJECT = "PDF 样例：3 页色条"
INFO_KEYWORDS = "demo, sample, pdf"
INFO_CREATION_DATE = "D:20231005120000+08'00'"


def pdf_text(value: str) -> str:
    """PDF 字符串：ASCII 写字面量，非 ASCII 写 UTF-16BE hex（Info 字典的标准两种写法）。"""
    if value.isascii():
        escaped = value.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
        return f"({escaped})"
    return f"<FEFF{value.encode('utf-16-be').hex().upper()}>"


def content_stream(page_number: int) -> str:
    bar_width = 60 + page_number * 90  # 每页色条不同宽度，翻页时一眼能看出换了页
    return (
        "0.10 0.12 0.16 rg\n"
        f"24 24 {WIDTH - 48} {HEIGHT - 48} re S\n"
        "1 0 0 rg\n"
        f"60 {HEIGHT - 180} {bar_width} 40 re f\n"
        "0.18 0.44 0.93 rg\n"
        f"60 {HEIGHT - 240} {WIDTH - 120} 16 re f\n"
        "0 0 0 rg\n"
        f"BT /F1 120 Tf {WIDTH - 180} 120 Td ({page_number}) Tj ET\n"
    )


def build_pdf() -> bytes:
    objects: list[str] = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "",  # 2：Pages（占位，下面按页数填）
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    kids: list[str] = []
    for page in range(1, PAGES + 1):
        page_id = len(objects) + 1
        content_id = page_id + 1
        kids.append(f"{page_id} 0 R")
        objects.append(
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {WIDTH} {HEIGHT}] "
            f"/Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
        )
        stream = content_stream(page)
        objects.append(f"<< /Length {len(stream)} >>\nstream\n{stream}endstream")
    objects[1] = f"<< /Type /Pages /Kids [{' '.join(kids)}] /Count {PAGES} >>"

    info_id = len(objects) + 1
    objects.append(
        f"<< /Title {pdf_text(INFO_TITLE)} /Author {pdf_text(INFO_AUTHOR)}"
        f" /Subject {pdf_text(INFO_SUBJECT)} /Keywords {pdf_text(INFO_KEYWORDS)}"
        f" /CreationDate ({INFO_CREATION_DATE}) >>"
    )

    buffer = "%PDF-1.4\n"
    offsets: list[int] = []
    for index, body in enumerate(objects, start=1):
        offsets.append(len(buffer))
        buffer += f"{index} 0 obj\n{body}\nendobj\n"
    xref_offset = len(buffer)
    buffer += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n"
    for offset in offsets:
        buffer += f"{offset:010d} 00000 n \n"
    buffer += (
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R /Info {info_id} 0 R >>\n"
        f"startxref\n{xref_offset}\n%%EOF\n"
    )
    return buffer.encode("latin-1")


def main() -> None:
    out = Path(__file__).resolve().parent / "sample-comic.pdf"
    out.write_bytes(build_pdf())
    print(f"生成 {out}（{PAGES} 页）")


if __name__ == "__main__":
    main()
