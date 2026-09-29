#!/usr/bin/env python3
"""把 `crates/app/ui/*.slint` 里**显示用**的中文字面量包成 `@tr("…")`（i18n 第一步）。

用法：python3 scripts/i18n_wrap_slint.py [--check]

规则（故意保守，宁可不包也不误包）：
- 只处理 `text:` / `title:` / `placeholder-text:` / `tooltip:` / `accessible-label:` / `name:`
  这几种显示属性后面的字面量；
- 跳过注释行、`property` 默认值声明（那些是内部状态初值，由 Rust 写入）；
- 已经包了 `@tr(` 的跳过；
- `--check` 只报告还有多少处没包（CI 用），不写文件。

翻译本体在 `crates/app/ui/i18n/en/LC_MESSAGES/comic-suite-desktop.po`
（domain 默认取包名，see `slint-build` 的 `translation_domain`）。
"""

from __future__ import annotations

import pathlib
import re
import sys

UI_DIR = pathlib.Path(__file__).resolve().parent.parent / "crates/app/ui"
DISPLAY_PROPS = ("text", "title", "placeholder-text", "tooltip", "accessible-label", "name")
PROPERTY_RE = re.compile(r"^\s*(in|in-out|out|private|public)?\s*property\b")
LITERAL_RE = re.compile(r'"((?:[^"\\]|\\.)*)"')
CJK_RE = re.compile(r"[\u4e00-\u9fff]")


TR_SPAN_RE = re.compile(r'@tr\("(?:[^"\\]|\\.)*"[^)]*\)')


def wrap_line(line: str) -> tuple[str, int]:
    """返回（改写后的行, 包装次数）。

    整行里只要出现显示属性（`text:` 等）就把**该行所有**还没包的中文字面量包起来——
    文案常常是 `@tr("已选中 ") + n + " 部"` 这样的拼接，只包第一段会留下中文尾巴。
    """
    stripped = line.lstrip()
    if stripped.startswith("//") or PROPERTY_RE.match(line):
        return line, 0
    if not any(f"{prop}:" in line for prop in DISPLAY_PROPS):
        return line, 0
    protected = [match.span() for match in TR_SPAN_RE.finditer(line)]
    wrapped = 0

    def replace(match: re.Match[str]) -> str:
        nonlocal wrapped
        if not CJK_RE.search(match.group(1)):
            return match.group(0)
        start = match.start()
        if any(span[0] <= start < span[1] for span in protected):
            return match.group(0)
        wrapped += 1
        return f'@tr("{match.group(1)}")'

    return LITERAL_RE.sub(replace, line), wrapped


def main() -> int:
    check_only = "--check" in sys.argv[1:]
    total_wrapped = 0
    remaining = 0
    changed_files: list[str] = []
    for path in sorted(UI_DIR.glob("*.slint")):
        original = path.read_text(encoding="utf-8")
        lines = original.splitlines(keepends=True)
        output = []
        file_wrapped = 0
        for line in lines:
            new_line, count = wrap_line(line)
            output.append(new_line)
            file_wrapped += count
        if file_wrapped:
            total_wrapped += file_wrapped
            changed_files.append(f"{path.name} ({file_wrapped})")
            if not check_only:
                path.write_text("".join(output), encoding="utf-8")
        # 统计还没包的（对照原始行：已包的位置被 @tr(...) 覆盖）
        for line in output:
            if line.lstrip().startswith("//") or PROPERTY_RE.match(line):
                continue
            if not any(f"{prop}:" in line for prop in DISPLAY_PROPS):
                continue
            protected = [match.span() for match in TR_SPAN_RE.finditer(line)]
            for match in LITERAL_RE.finditer(line):
                if not CJK_RE.search(match.group(1)):
                    continue
                if any(span[0] <= match.start() < span[1] for span in protected):
                    continue
                remaining += 1

    action = "待包装" if check_only else "已包装"
    print(f"{action} {total_wrapped} 处：")
    for entry in changed_files:
        print(f"  {entry}")
    print(f"仍硬编码的显示文案：{remaining} 处" + ("（--check：未写文件）" if check_only else ""))
    return 1 if (check_only and total_wrapped) else 0


if __name__ == "__main__":
    raise SystemExit(main())
