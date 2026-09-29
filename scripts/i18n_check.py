#!/usr/bin/env python3
"""i18n 门禁（docs/07 §7 / docs/12 GAP-P2-4）。

用法：
    python3 scripts/i18n_check.py             # 检查（CI / 提交前跑）
    python3 scripts/i18n_check.py --update    # 把当前计数写回基线（只降不升才该用）

看三件事：
1. `.slint` 里的 `@tr("…")` 文案是不是都在 `en` 的 .po 里（缺失数 ≤ 基线 `slint_missing`）；
2. .po 里有没有 `.slint` 已经不要的旧条目（有就直接失败，防止文案改了忘删）；
3. Rust 侧还没迁移的硬编码中文（行数 ≤ 基线 `rust_hardcoded`，只降不升）。

Rust 侧这一轮不翻译（只有 .slint 走 Slint 的 gettext），基线的作用是**锁住现状**：
新写的硬编码中文会让检查失败。
"""

from __future__ import annotations

import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI_DIR = ROOT / "crates/app/ui"
PO_PATH = UI_DIR / "i18n/en/LC_MESSAGES/comic-suite-desktop.po"
BASELINE_PATH = ROOT / "scripts/i18n-baseline.json"

TR_STRING_RE = re.compile(r'@tr\("((?:[^"\\]|\\.)*)"')
PO_MSGID_RE = re.compile(r'^msgid "((?:[^"\\]|\\.)*)"$', re.MULTILINE)
CJK_RE = re.compile(r"[\u4e00-\u9fff]")
RUST_LITERAL_RE = re.compile(r'"((?:[^"\\]|\\.)*)"')
LOG_LINE_RE = re.compile(r"^\s*(tracing::)?(trace|debug|info|warn|error)!")


def slint_msgids() -> set[str]:
    found: set[str] = set()
    for path in sorted(UI_DIR.glob("*.slint")):
        found.update(TR_STRING_RE.findall(path.read_text(encoding="utf-8")))
    return found


def po_msgids() -> set[str]:
    text = PO_PATH.read_text(encoding="utf-8")
    return {match for match in PO_MSGID_RE.findall(text) if match}


def rust_hardcoded_lines() -> list[str]:
    hits: list[str] = []
    for path in sorted((ROOT / "crates/app/src").rglob("*.rs")):
        in_tests = False
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            stripped = line.strip()
            if re.match(r"^(#\[cfg\(test\)\]|mod tests)", stripped):
                in_tests = True
            if in_tests or stripped.startswith(("//", "#")) or LOG_LINE_RE.match(line):
                continue
            literals = [value for value in RUST_LITERAL_RE.findall(line) if CJK_RE.search(value)]
            if literals:
                hits.append(f"{path.relative_to(ROOT)}:{number}: {literals[0]}")
    return hits


def main() -> int:
    update = "--update" in sys.argv[1:]
    wrapped = slint_msgids()
    translated = po_msgids()
    missing = sorted(wrapped - translated)
    obsolete = sorted(translated - wrapped)
    rust_hits = rust_hardcoded_lines()
    baseline = json.loads(BASELINE_PATH.read_text(encoding="utf-8"))

    print(f"`.slint` 文案 {len(wrapped)} 条；en 目录已翻译 {len(translated - {''})} 条")
    print(f"  未翻译（回退中文）：{len(missing)} 条（基线 {baseline['slint_missing']}）")
    if obsolete:
        print(f"  .po 里的过期条目：{len(obsolete)} 条（必须删掉）")
        for entry in obsolete:
            print(f"    - {entry}")
    print(f"Rust 侧硬编码中文：{len(rust_hits)} 行（基线 {baseline['rust_hardcoded']}）")

    if update:
        BASELINE_PATH.write_text(
            json.dumps(
                {"slint_missing": len(missing), "rust_hardcoded": len(rust_hits)},
                ensure_ascii=False,
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        print(f"基线已更新：{BASELINE_PATH.relative_to(ROOT)}")
        return 0

    failed = False
    if obsolete:
        failed = True
    if len(missing) > baseline["slint_missing"]:
        print("失败：未翻译的 .slint 文案比基线多了（新增文案请同步 en 的 .po）")
        failed = True
    if len(rust_hits) > baseline["rust_hardcoded"]:
        print("失败：Rust 侧新增了硬编码中文（用户可见文案请走 i18n，日志除外）")
        failed = True
    if failed:
        for entry in missing[:10]:
            print(f"    未翻译：{entry}")
        return 1
    print("i18n 检查通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
