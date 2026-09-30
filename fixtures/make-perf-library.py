#!/usr/bin/env python3
"""生成性能测试用的**真实**漫画文件（大型漫画库 / 大页漫画）。

为什么不用基准里的内存夹具：应用级性能要量「真实文件的扫描、封面、打开、翻页」，
所以这里写真实 CBZ（真实 JPEG 页 + ComicInfo.xml），目录结构与真实库一致（系列/卷/漫画）。
数据默认写到仓库外（`/tmp/comic-suite-perf/`），不进 git；重复运行会跳过已存在的同名文件；
生成按 `--jobs` 多进程并行（实测 2000 部 ≈ 25 s，单进程要一个多小时）。

用法：
    # 2000 部漫画、40 个系列 × 5 卷，每部 6 页 900×1350（实测 ≈ 364 MB）
    python3 fixtures/make-perf-library.py

    # 一部 80 页 2500×3600 的大页漫画（≈ 13.5 MB，量打开 / 翻页解码）
    python3 fixtures/make-perf-library.py --single /tmp/comic-suite-perf/large-80p.cbz \
        --single-pages 80 --single-width 2500 --single-height 3600

    # 一部 30 页 4000×6000 的 4K 漫画（≈ 11.2 MB，量冷翻页门槛）
    python3 fixtures/make-perf-library.py --single /tmp/comic-suite-perf/uhd-30p.cbz \
        --single-pages 30 --single-width 4000 --single-height 6000

量一遍（口径见 `crates/app/src/common/perf.rs` 与 `scripts/perf.sh`）：
    CS_PERF_LIBRARY=/tmp/comic-suite-perf/lib ./scripts/perf.sh 3
    CS_PERF_COMIC=/tmp/comic-suite-perf/uhd-30p.cbz CS_PERF_MODE=tile ./scripts/perf.sh 3
"""

from __future__ import annotations

import argparse
import io
import multiprocessing
import os
import sys
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw


def page_bytes(width: int, height: int, seed: int, quality: int) -> bytes:
    """一页：横向渐变 + 页码色块（保证每页不同、JPEG 熵接近真实扫描页）。"""
    xs = np.arange(width, dtype=np.int32)
    ys = np.arange(height, dtype=np.int32)[:, None]
    red = ((xs + seed) % 256).astype(np.uint8)
    green = ((ys * 255 // max(1, height - 1) + seed * 3) % 256).astype(np.uint8)
    blue = (((xs * 3 + ys) // 2 + seed * 7) % 256).astype(np.uint8)
    rgb = np.stack(
        [
            np.broadcast_to(red, (height, width)),
            np.broadcast_to(green, (height, width)),
            np.broadcast_to(blue, (height, width)),
        ],
        axis=-1,
    )
    image = Image.fromarray(rgb, "RGB")
    label = f"P{seed + 1:03d}"
    draw = ImageDraw.Draw(image)
    box = max(24, width // 12)
    draw.rectangle([0, 0, box * 3, box], fill=(255, 255, 255))
    draw.text((box // 2, box // 4), label, fill=(0, 0, 0))
    buffer = io.BytesIO()
    image.save(buffer, format="JPEG", quality=quality, optimize=False)
    return buffer.getvalue()


def write_comic(
    path: Path,
    pages: int,
    width: int,
    height: int,
    quality: int,
    seed: int,
    series: str,
    number: int,
) -> None:
    if path.is_file():
        return  # 复用已有夹具（性能测量要能重复跑）
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
        archive.writestr(
            "ComicInfo.xml",
            f"<ComicInfo><Series>{series}</Series><Number>{number}</Number></ComicInfo>",
        )
        for page in range(pages):
            archive.writestr(
                f"{page + 1:03d}.jpg",
                page_bytes(width, height, seed + page, quality),
            )


def comic_task(args: argparse.Namespace, path: Path, seed: int, series: str, number: int):
    """一个待生成的任务（供多进程池；参数是普通元组，能被 pickle）。"""
    return (str(path), args.pages, args.width, args.height, args.quality, seed, series, number)


def run_task(task) -> int:
    """在子进程里写一部漫画；返回 1 表示本次新写。"""
    path, pages, width, height, quality, seed, series, number = task
    path = Path(path)
    if path.is_file():
        return 0
    write_comic(path, pages, width, height, quality, seed, series, number)
    return 1


def build_library(args: argparse.Namespace) -> int:
    root = Path(args.out)
    root.mkdir(parents=True, exist_ok=True)
    tasks = []
    index = 0
    per_series = args.comics // args.series
    for series in range(args.series):
        series_name = f"系列{series:03d}"
        for slot in range(per_series):
            volume_name = f"卷{slot // max(1, per_series // args.volumes) + 1:02d}"
            index += 1
            path = root / series_name / volume_name / f"{series_name} {volume_name} {slot + 1:03d}.cbz"
            tasks.append(comic_task(args, path, index * 977, series_name, slot + 1))
    # 多进程生成：每页要做 numpy 合成 + JPEG 编码 + 写 zip，单进程时 2000 部要一个多小时
    workers = min(multiprocessing.cpu_count(), args.jobs)
    with multiprocessing.Pool(workers) as pool:
        written = sum(pool.imap_unordered(run_task, tasks, chunksize=1))
    print(f"库根：{root}（{index} 部漫画，本次新写 {written} 部）", file=sys.stderr)
    return 0


def build_single(args: argparse.Namespace) -> int:
    path = Path(args.single)
    if path.is_file():
        print(f"已存在，跳过：{path}", file=sys.stderr)
        return 0
    write_comic(
        path,
        args.single_pages,
        args.single_width,
        args.single_height,
        args.quality,
        seed=1,
        series="性能测试",
        number=1,
    )
    print(f"大页漫画：{path}（{args.single_pages} 页 {args.single_width}×{args.single_height}）", file=sys.stderr)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="生成真实文件的性能夹具")
    parser.add_argument("--out", default="/tmp/comic-suite-perf/lib", help="大型漫画库输出目录")
    parser.add_argument("--comics", type=int, default=2000)
    parser.add_argument("--series", type=int, default=40)
    parser.add_argument("--volumes", type=int, default=5)
    parser.add_argument("--pages", type=int, default=6, help="每部漫画页数")
    parser.add_argument("--width", type=int, default=900)
    parser.add_argument("--height", type=int, default=1350)
    parser.add_argument("--quality", type=int, default=78)
    parser.add_argument("--jobs", type=int, default=multiprocessing.cpu_count(), help="生成用的进程数")
    parser.add_argument("--single", help="改为生成一部大页漫画（给出输出路径）")
    parser.add_argument("--single-pages", type=int, default=80)
    parser.add_argument("--single-width", type=int, default=2500)
    parser.add_argument("--single-height", type=int, default=3600)
    args = parser.parse_args()

    if args.comics % (args.series * args.volumes) != 0:
        parser.error("--comics 必须能被 --series × --volumes 整除")
    if args.single:
        return build_single(args)
    return build_library(args)


if __name__ == "__main__":
    raise SystemExit(main())
