#!/usr/bin/env python3
"""生成 fixtures/sample-comic.pdf：3 页的最小 PDF，每页有页码与不同宽度的色条。

用途：手工验证 PDF 阅读（`./scripts/dev-app.sh reader fixtures/sample-comic.pdf`）与截图场景；
不依赖任何第三方库——PDF 结构（对象 / xref / 内容流）在这里直接拼出来。
"""

from pathlib import Path

PAGES = 3
WIDTH, HEIGHT = 420, 595  # A5 竖版，单位 point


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
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\n"
        f"startxref\n{xref_offset}\n%%EOF\n"
    )
    return buffer.encode("latin-1")


def main() -> None:
    out = Path(__file__).resolve().parent / "sample-comic.pdf"
    out.write_bytes(build_pdf())
    print(f"生成 {out}（{PAGES} 页）")


if __name__ == "__main__":
    main()
