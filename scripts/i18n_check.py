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

（2026-09-29 更新）Rust 侧开始迁移：`crate::tr!("…")` 的 msgid 必须在
`crates/app/src/i18n/en.rs` 的目录里有译文，否则报错；还没迁移的硬编码中文行数按基线只降不升。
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
RUST_CATALOG_PATH = ROOT / "crates/app/src/i18n/en.rs"

TR_STRING_RE = re.compile(r'@tr\("((?:[^"\\]|\\.)*)"')
PO_MSGID_RE = re.compile(r'^msgid "((?:[^"\\]|\\.)*)"$', re.MULTILINE)
RUST_TR_RE = re.compile(r'crate::tr!\(\s*"((?:[^"\\]|\\.)*)"')
RUST_ENTRY_RE = re.compile(r'\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*"')
CJK_RE = re.compile(r"[\u4e00-\u9fff]")
RUST_LITERAL_RE = re.compile(r'"((?:[^"\\]|\\.)*)"')
LOG_LINE_RE = re.compile(r"^\s*(tracing::)?(trace|debug|info|warn|error)!")
LOG_OPEN_RE = re.compile(r"tracing::(?:trace|debug|info|warn|error)!\(")


def log_depth(state: int | None, line: str) -> int | None:
    """跟踪跨行的 `tracing::xxx!(…)`：块里的中文字面量是**日志**，不算硬编码。"""
    code = re.sub(r'"(?:[^"\\]|\\.)*"', '""', line)
    if state is None:
        match = LOG_OPEN_RE.search(code)
        if not match:
            return None
        state = 1
        code = code[match.end() :]
    depth = state
    for char in code:
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth <= 0:
                return None
    return depth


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
        if path.name == "tests.rs" or "i18n" in path.parts:
            continue
        in_tests = False
        pending_tr = False
        in_log = None
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            stripped = line.strip()
            if re.match(r"^(#\[cfg\(test\)\]|mod tests)", stripped):
                in_tests = True
            if in_tests or stripped.startswith(("//", "#")):
                continue
            # 先认日志（`tracing::…!(` 可能跨多行）：块里的中文字面量是日志，不算用户可见文案
            in_log = log_depth(in_log, line)
            if in_log is not None:
                continue
            if LOG_LINE_RE.match(line):
                continue
            # 已经迁到 crate::tr!("…") 的不算硬编码（位置不重叠才算）
            translated = [match.span() for match in RUST_TR_RE.finditer(line)]
            if pending_tr and CJK_RE.search(line):
                # 上一条 `crate::tr!(` 的文案在下一行：也算已迁移
                pending_tr = False
                continue
            if "crate::tr!(" in line and '"' not in line:
                pending_tr = True
            literals = [
                match.group(1)
                for match in RUST_LITERAL_RE.finditer(line)
                if CJK_RE.search(match.group(1))
                and not any(start <= match.start() < end for start, end in translated)
            ]
            if literals:
                hits.append(f"{path.relative_to(ROOT)}:{number}: {literals[0]}")
    return hits


def rust_catalog_msgids() -> set[str]:
    text = RUST_CATALOG_PATH.read_text(encoding="utf-8")
    return set(RUST_ENTRY_RE.findall(text))


def rust_tr_msgids() -> set[str]:
    found: set[str] = set()
    for path in sorted((ROOT / "crates/app/src").rglob("*.rs")):
        if "i18n" in path.parts:
            continue
        found.update(RUST_TR_RE.findall(path.read_text(encoding="utf-8")))
    return found


def main() -> int:
    update = "--update" in sys.argv[1:]
    wrapped = slint_msgids()
    translated = po_msgids()
    missing = sorted(wrapped - translated)
    obsolete = sorted(translated - wrapped)
    rust_hits = rust_hardcoded_lines()
    rust_used = rust_tr_msgids()
    rust_catalog = rust_catalog_msgids()
    rust_missing = sorted(rust_used - rust_catalog)
    rust_unused = sorted(rust_catalog - rust_used)
    baseline = json.loads(BASELINE_PATH.read_text(encoding="utf-8"))

    print(f"`.slint` 文案 {len(wrapped)} 条；en 目录已翻译 {len(translated - {''})} 条")
    print(f"  未翻译（回退中文）：{len(missing)} 条（基线 {baseline['slint_missing']}）")
    if obsolete:
        print(f"  .po 里的过期条目：{len(obsolete)} 条（必须删掉）")
        for entry in obsolete:
            print(f"    - {entry}")
    print(f"Rust 侧硬编码中文：{len(rust_hits)} 行（基线 {baseline['rust_hardcoded']}）")
    print(f"Rust 侧 `tr!` 文案 {len(rust_used)} 条，目录 {len(rust_catalog)} 条")
    if rust_missing:
        print(f"  目录里缺译文：{len(rust_missing)} 条（必须补）")
    if rust_unused:
        print(f"  目录里用不到：{len(rust_unused)} 条（应删掉）")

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
    if rust_missing or rust_unused:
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
        for entry in rust_missing[:10]:
            print(f"    Rust 目录缺：{entry}")
        for entry in rust_unused[:10]:
            print(f"    Rust 目录多余：{entry}")
        return 1
    print("i18n 检查通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
