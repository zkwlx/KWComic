#!/usr/bin/env python3
"""生成 fixtures/sample-comic-toc.pdf：3 页 + 三级书签树（验证 PDF 目录 / READ-27）。

依赖 pypdf（与 make-pdf-locked.py 相同）。
"""
from pathlib import Path

from pypdf import PdfReader, PdfWriter


def main() -> None:
    here = Path(__file__).resolve().parent
    reader = PdfReader(here / "sample-comic.pdf")
    writer = PdfWriter()
    for page in reader.pages:
        writer.add_page(page)
    first = writer.add_outline_item("第一话 启程", 0)
    writer.add_outline_item("场景 A", 0, parent=first)
    writer.add_outline_item("场景 B", 1, parent=first)
    writer.add_outline_item("第二话 迷雾", 1)
    writer.add_outline_item("第三话 归途", 2)
    out = here / "sample-comic-toc.pdf"
    with out.open("wb") as handle:
        writer.write(handle)
    print(f"生成 {out}")


if __name__ == "__main__":
    main()
