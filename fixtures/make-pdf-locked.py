#!/usr/bin/env python3
"""生成 fixtures/sample-comic-locked.pdf：带用户密码的 PDF（密码：kwcomic）。

用途：验证「加密 PDF → 要密码 → 解锁后正常阅读」（`docs/16` P0 T3）与手工排查；
依赖 pypdf（`pip install pypdf`）——这是唯一一个需要第三方库的 fixtures 脚本。
"""

from pathlib import Path

from pypdf import PdfReader, PdfWriter

USER_PASSWORD = "kwcomic"


def main() -> None:
    here = Path(__file__).resolve().parent
    reader = PdfReader(here / "sample-comic.pdf")
    writer = PdfWriter()
    for page in reader.pages:
        writer.add_page(page)
    writer.encrypt(user_password=USER_PASSWORD, algorithm="AES-128")
    out = here / "sample-comic-locked.pdf"
    with out.open("wb") as handle:
        writer.write(handle)
    print(f"生成 {out}（用户密码 {USER_PASSWORD}）")


if __name__ == "__main__":
    main()
