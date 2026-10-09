#!/usr/bin/env python3
"""生成加密 ZIP 夹具（测试用）：ZipCrypto 加密的 CBZ。

用法：python3 fixtures/make-encrypted-cbz.py
依赖系统 `zip`（Info-ZIP；macOS 自带）。密码固定为 `kwcomic`——这是测试夹具口令，
不是密钥；不要把真实密码写进夹具。

输出：fixtures/sample-comic-locked.cbz（两页纯色 PNG + ComicInfo.xml，
供 `crates/archive/src/zip.rs` 与 `crates/app/tests/reader_flow.rs` 的密码流程用例使用）。
"""

from __future__ import annotations

import pathlib
import struct
import subprocess
import tempfile
import zlib

ROOT = pathlib.Path(__file__).resolve().parent
PASSWORD = "kwcomic"


def png(width: int, height: int, rgb: tuple[int, int, int]) -> bytes:
    """最小 PNG（每行无滤波）：足够当图片页，内容固定可复现。"""

    def chunk(tag: bytes, data: bytes) -> bytes:
        payload = tag + data
        return struct.pack(">I", len(data)) + payload + struct.pack(">I", zlib.crc32(payload) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def main() -> None:
    out = ROOT / "sample-comic-locked.cbz"
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "001.png").write_bytes(png(60, 84, (200, 60, 60)))
        (work / "002.png").write_bytes(png(60, 84, (60, 120, 200)))
        (work / "ComicInfo.xml").write_text(
            "<ComicInfo><Series>Locked Sample</Series></ComicInfo>", encoding="utf-8"
        )
        out.unlink(missing_ok=True)
        subprocess.run(
            ["zip", "-q", "-P", PASSWORD, str(out), "001.png", "002.png", "ComicInfo.xml"],
            cwd=work,
            check=True,
        )
    print(f"已生成 {out}（ZipCrypto，口令 {PASSWORD}）")


if __name__ == "__main__":
    main()
