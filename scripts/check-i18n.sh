#!/usr/bin/env bash
# i18n 基线守卫（见 docs/07 第 7 节：禁止硬编码用户可见文本）。
#
# 现状：i18n 基础设施与错误文案已落地，界面文案仍在逐步迁移；
# 本脚本统计「每个源文件里含中日韩字符、且不在注释里的代码行」，
# 与 `scripts/i18n-baseline.json` 比对：**只降不升**（允许迁移后下降，
# 不允许新增硬编码）。迁移完一个文件后用 --update 下调基线并提交。
#
# 用法：
#   ./scripts/check-i18n.sh            # 校验
#   ./scripts/check-i18n.sh --update   # 重新生成基线（迁移后下调）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 - "$@" <<'PY'
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(".")
BASELINE = ROOT / "scripts" / "i18n-baseline.json"
SOURCE_GLOBS = [
    "web/packages/library-app/src",
    "web/packages/reader-app/src",
    "web/packages/ui/src",
    "web/packages/web-ui/src",
]
CJK = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff\u3040-\u30ff]")
COMMENT_PREFIXES = ("//", "/*", "*", "<!--", "{/*")


def count_hardcoded(path: pathlib.Path) -> int:
    """含中日韩字符、且不是注释行的行数（近似指标，基线只降不升）。"""
    count = 0
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith(COMMENT_PREFIXES):
            continue
        if not CJK.search(line):
            continue
        # 只含注释尾巴的行（`code(); // 中文说明`）不算硬编码文案
        if "//" in line and not CJK.search(line.split("//", 1)[0]):
            continue
        count += 1
    return count


def scan() -> dict[str, int]:
    result: dict[str, int] = {}
    for directory in SOURCE_GLOBS:
        for path in sorted((ROOT / directory).rglob("*")):
            if path.suffix not in (".ts", ".tsx") or not path.is_file():
                continue
            # 测试里的中文是断言字面量，不是用户可见硬编码
            if path.name.endswith((".test.ts", ".test.tsx")):
                continue
            count = count_hardcoded(path)
            if count > 0:
                result[str(path.relative_to(ROOT))] = count
    return result


current = scan()
update = "--update" in sys.argv

if update:
    BASELINE.write_text(
        json.dumps(current, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    total = sum(current.values())
    print(f"→ 已更新 {BASELINE}（{len(current)} 个文件 / {total} 行待迁移）")
    sys.exit(0)

baseline = json.loads(BASELINE.read_text(encoding="utf-8")) if BASELINE.exists() else {}

regressions: list[str] = []
improvements: list[str] = []
for path, count in sorted(current.items()):
    allowed = baseline.get(path, 0)
    if count > allowed:
        regressions.append(f"  {path}: {allowed} → {count}")
for path, allowed in sorted(baseline.items()):
    now = current.get(path, 0)
    if now < allowed:
        improvements.append(f"  {path}: {allowed} → {now}")

remaining = sum(current.values())
if regressions:
    print("✗ 出现了新的硬编码界面文案（i18n 基线只降不升）：")
    print("\n".join(regressions))
    print("  迁移到 locales 后跑 ./scripts/check-i18n.sh --update 下调基线。")
    sys.exit(1)

if improvements:
    print("✓ 没有新增硬编码；以下文件已经比基线更干净，可以下调基线：")
    print("\n".join(improvements))
else:
    print(f"✓ 没有新增硬编码界面文案（仍有 {len(current)} 个文件 / {remaining} 行待迁移）")
PY
