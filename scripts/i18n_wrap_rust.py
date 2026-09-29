#!/usr/bin/env python3
"""把指定 Rust 文件里**用户可见**的中文字面量包成 `crate::tr!(...)`（Rust 侧 i18n 迁移）。

用法：
    python3 scripts/i18n_wrap_rust.py --check crates/app/src/...   # 只报告
    python3 scripts/i18n_wrap_rust.py crates/app/src/...           # 就地改写

能自动处理两种形态（其余留给人工，脚本会列出来）：
- `format!("… {} …", a, b)`（占位符全是位置式的 `{}`，且实参个数对得上）→ `crate::tr!("…", a, b)`
- 单独出现的 `"中文"` → `crate::tr!("中文")`

跳过：注释、`tracing::*!` 日志、`#[cfg(test)] mod tests` 之后的代码、`assert!`/`panic!`、
已经包过的、以及含命名占位符（`{name}`）或格式说明符（`{:.1}`）的格式化字符串。
"""

from __future__ import annotations

import pathlib
import re
import sys

CJK_RE = re.compile(r"[\u4e00-\u9fff]")
LITERAL_RE = re.compile(r'"((?:[^"\\]|\\.)*)"')
LOG_LINE_RE = re.compile(r"^\s*(tracing::)?(trace|debug|info|warn|error)!")
TEST_MARK_RE = re.compile(r"^(#\[cfg\(test\)\]|mod tests)")
SKIP_CALL_RE = re.compile(r"\b(assert!|debug_assert!|panic!|unreachable!|assert_eq!|assert_ne!)")
FORMAT_CALL_RE = re.compile(r'format!\(\s*"((?:[^"\\]|\\.)*)"\s*(?:,\s*(.*))?\)\s*$')
NAMED_PLACEHOLDER_RE = re.compile(r"\{[A-Za-z_][A-Za-z0-9_]*|\{:|\{\.")


def split_args(text: str) -> list[str] | None:
    """按顶层逗号切实参；引号/括号/尖括号不配对时返回 None（交给人工）。"""
    args: list[str] = []
    depth = 0
    current = ""
    in_string = False
    escaped = False
    for char in text:
        if in_string:
            current += char
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            continue
        if char == '"':
            in_string = True
            current += char
        elif char in "([{":
            depth += 1
            current += char
        elif char in ")]}":
            depth -= 1
            current += char
        elif char == "," and depth == 0:
            args.append(current.strip())
            current = ""
        else:
            current += char
    if in_string or depth != 0:
        return None
    if current.strip() or args:
        args.append(current.strip())
    return args


def wrap_line(line: str) -> tuple[str, int, list[str]]:
    """返回（新行, 包装条数, 需要人工处理的说明）。"""
    stripped = line.lstrip()
    if (
        stripped.startswith(("//", "#"))
        or LOG_LINE_RE.match(line)
        or "crate::tr!(" in line
        or "@tr(" in line
    ):
        return line, 0, []
    literals = [v for v in LITERAL_RE.findall(line) if CJK_RE.search(v)]
    if not literals:
        return line, 0, []
    if SKIP_CALL_RE.search(line):
        return line, 0, []

    manual: list[str] = []
    wrapped = 0
    single = len(literals) == 1
    match = FORMAT_CALL_RE.search(line) if single else None
    if match:
        template = match.group(1)
        if NAMED_PLACEHOLDER_RE.search(template):
            manual.append(f"命名占位符：{template[:60]}")
            return line, 0, manual
        args = split_args(match.group(2) or "")
        if args is None:
            manual.append(f"实参拆不开：{template[:60]}")
            return line, 0, manual
        if template.count("{}") != len(args):
            manual.append(f"占位符/实参个数不一致：{template[:60]}")
            return line, 0, manual
        if args:
            replacement = f'crate::tr!("{template}", {", ".join(args)})'
        else:
            replacement = f'crate::tr!("{template}")'
        return line.replace(match.group(0), replacement), 1, manual

    if not single:
        manual.append(f"一行多个字面量：{line.strip()[:80]}")
        return line, 0, manual

    literal = literals[0]
    placeholder = f'"{literal}"'
    if placeholder not in line:
        manual.append(f"转义形式待人工：{literal[:60]}")
        return line, 0, manual
    return line.replace(placeholder, f'crate::tr!("{literal}")'), 1, manual


def into_multiline_format(state: int | None, line: str) -> int | None:
    """跟踪「是否正处在跨行的 `format!(…)` 里」——这种字面量交给人工，别自动包。

    返回当前的括号深度（`None` = 不在 `format!` 里）。字符串内容会被剥掉，够用就行。
    """
    code = re.sub(r'"(?:[^"\\]|\\.)*"', '""', line)
    if state is None:
        match = re.search(r"format!\(", code)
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


DAMAGED_RE = re.compile(r'format!\(\s*crate::tr!\("((?:[^"\\]|\\.)*)"\s*((?:,.*?)?)\)\s*\)')
TR_CALL_RE = re.compile(r'crate::tr!\("((?:[^"\\]|\\.)*)"(?:,\s*([^()]*))?\)')
NAMED_ONE_RE = re.compile(r"\{([A-Za-z_][A-Za-z0-9_]*)\}")


def rewrite_damaged_call(template: str, extra_args: str) -> str:
    """`format!(crate::tr!("…"))` → `crate::tr!("…", 变量…)`（命名占位符改成位置式）。"""
    names = NAMED_ONE_RE.findall(template)
    positional = NAMED_ONE_RE.sub("{}", template)
    all_args = [name for name in names]
    if extra_args:
        all_args.append(extra_args.lstrip(" ,"))
    if all_args:
        return f'crate::tr!("{positional}", {", ".join(all_args)})'
    return f'crate::tr!("{positional}")'


def fix_damaged(text: str) -> tuple[str, int]:
    """修 `format!(crate::tr!(…))`（早期版本脚本留下的错误形态）。"""
    fixed = 0

    def replace(match: re.Match[str]) -> str:
        nonlocal fixed
        fixed += 1
        return rewrite_damaged_call(match.group(1), match.group(2) or "")

    return DAMAGED_RE.sub(replace, text), fixed


def find_call_end(text: str, open_paren: int) -> int:
    """从 `(` 出发找配对的 `)`（跳过字符串与转义）；找不到返回 len(text)。"""
    depth = 0
    in_string = False
    escaped = False
    index = open_paren
    while index < len(text):
        char = text[index]
        if in_string:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
        elif char == '"':
            in_string = True
        elif char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return index
        index += 1
    return len(text)


def rewrite_multiline_formats(text: str) -> tuple[str, int, list[str]]:
    """把跨行的 `format!("T", args…)` 改写成 `crate::tr!("T", args…)`。

    只处理「模板是第一个参数、占位符只有 `{}` 与末尾的 `{name}`」的情况；
    其余（实参对不上、命名占位符在前面）留给人工。
    """
    output: list[str] = []
    manual: list[str] = []
    fixed = 0
    cursor = 0
    while True:
        match = re.compile(r"format!\(").search(text, cursor)
        if not match:
            output.append(text[cursor:])
            break
        open_paren = match.end() - 1
        close = find_call_end(text, open_paren)
        if close >= len(text):
            output.append(text[cursor:])
            break
        call = text[open_paren + 1 : close]
        literal = re.match(r'\s*"((?:[^"\\]|\\.)*)"\s*,?', call, re.S)
        if not literal:
            output.append(text[cursor : match.end()])
            cursor = match.end()
            continue
        template = literal.group(1)
        if not CJK_RE.search(template):
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        rest = call[literal.end() :].strip().lstrip(",").strip()
        args = split_args(rest) if rest else []
        if args is None:
            manual.append(f"实参拆不开：{template[:50]}")
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        named = NAMED_ONE_RE.findall(template)
        positional = template.count("{}")
        positional_template = NAMED_ONE_RE.sub("{}", template)
        # 命名占位符必须都在位置占位符后面，拼参数才不会错位
        first_named = min(
            [positional_template.find("{}") for _ in [0]] or [0]
        )
        named_positions = [
            index for index, char in enumerate(template) if char == "{" and template[index + 1 : index + 2].isalpha()
        ]
        braces_positions = [index for index in range(len(template)) if template.startswith("{}", index)]
        if named_positions and braces_positions and min(named_positions) < max(braces_positions):
            manual.append(f"命名占位符夹在位置占位符中间：{template[:50]}")
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        if positional != len(args):
            manual.append(f"占位符/实参个数不一致（{positional} vs {len(args)}）：{template[:50]}")
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        _ = first_named
        all_args = args + named
        line_start = text.rfind("\n", 0, match.start()) + 1
        indent = re.match(r"[ \t]*", text[line_start:]).group(0)
        if all_args:
            replacement = (
                "crate::tr!(\n"
                + f'{indent}    "{positional_template}",\n'
                + "".join(f"{indent}    {arg},\n" for arg in all_args)
                + f"{indent})"
            )
        else:
            replacement = f'crate::tr!("{positional_template}")'
        output.append(text[cursor : match.start()])
        output.append(replacement)
        cursor = close + 1
        fixed += 1
    return "".join(output), fixed, manual


def repair_bad_tr(text: str) -> tuple[str, int, list[str]]:
    """修四类坏形态：

    0. `crate::tr!(crate::tr!("T"), args…)` → `crate::tr!("T", args…)`（里层多包了一层）；
    1. `format!(crate::tr!("T"), args…)` → `crate::tr!("T", args…)`（含命名占位符转位置式）；
    2. `format!(crate::tr!("T"))` → `crate::tr!("T")`；
    3. 日志宏（`tracing::xxx!`）里的 `crate::tr!("T")` → 还原成字面量（日志宏要字面量）。
    """
    manual: list[str] = []
    fixed = 0

    # 0) 嵌套的 `crate::tr!(crate::tr!("T"), args)`
    output: list[str] = []
    cursor = 0
    inner_tr_re = re.compile(r"crate::tr!\(")
    while True:
        match = inner_tr_re.search(text, cursor)
        if not match:
            output.append(text[cursor:])
            break
        close = find_call_end(text, match.end() - 1)
        body = text[match.end() : close].strip()
        if not body.startswith("crate::tr!("):
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        inner_open = match.end() + text[match.end() : close].index("(")
        inner_close = find_call_end(text, inner_open)
        inner = text[inner_open + 1 : inner_close].strip()
        rest = text[inner_close + 1 : close].strip().lstrip(",").strip()
        replacement = f"crate::tr!({inner}" + (f", {rest})" if rest else ")")
        output.append(text[cursor : match.start()])
        output.append(replacement)
        cursor = close + 1
        fixed += 1
    text = "".join(output)

    # 3) 日志宏里的还原（先做，避免被 1/2 误判）
    cursor = 0
    pieces: list[str] = []
    log_re = re.compile(r"tracing::(?:trace|debug|info|warn|error)!\(")
    while True:
        match = log_re.search(text, cursor)
        if not match:
            pieces.append(text[cursor:])
            break
        close = find_call_end(text, match.end() - 1)
        body = text[match.end() : close]
        new_body, count = TR_CALL_RE.subn(lambda m: f'"{m.group(1)}"', body)
        pieces.append(text[cursor : match.start()])
        pieces.append(match.group(0)[:-1] + "(")
        pieces.append(new_body)
        pieces.append(")")
        fixed += count
        cursor = close + 1
    text = "".join(pieces)

    # 1/2) `format!(crate::tr!(…))`
    output: list[str] = []
    cursor = 0
    while True:
        match = re.compile(r"format!\(").search(text, cursor)
        if not match:
            output.append(text[cursor:])
            break
        open_paren = match.end() - 1
        close = find_call_end(text, open_paren)
        inner = text[open_paren + 1 : close].strip()
        if not inner.startswith("crate::tr!("):
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        tr_open = open_paren + 1 + text[open_paren + 1 : close].index("(")
        tr_close = find_call_end(text, tr_open)
        tr_inner = text[tr_open + 1 : tr_close]
        literal = re.match(r'\s*"((?:[^"\\]|\\.)*)"', tr_inner, re.S)
        if not literal:
            manual.append(f"tr! 里不是字面量：{tr_inner[:40]}")
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        template = literal.group(1)
        tr_args = tr_inner[literal.end() :].strip().lstrip(",").strip()
        rest = text[tr_close + 1 : close].strip().lstrip(",").strip()
        args: list[str] = []
        if tr_args:
            parsed = split_args(tr_args)
            if parsed is None:
                manual.append(f"tr! 实参拆不开：{tr_args[:40]}")
                output.append(text[cursor : close + 1])
                cursor = close + 1
                continue
            args.extend(parsed)
        if rest:
            parsed = split_args(rest)
            if parsed is None:
                manual.append(f"format! 实参拆不开：{rest[:40]}")
                output.append(text[cursor : close + 1])
                cursor = close + 1
                continue
            args.extend(parsed)
        names = NAMED_ONE_RE.findall(template)
        positional = NAMED_ONE_RE.sub("{}", template)
        args.extend(names)
        if positional.count("{}") != len(args):
            manual.append(f"占位符/实参对不上（{positional.count('{}')} vs {len(args)}）：{template[:40]}")
            output.append(text[cursor : close + 1])
            cursor = close + 1
            continue
        replacement = (
            f'crate::tr!("{positional}", {", ".join(args)})'
            if args
            else f'crate::tr!("{positional}")'
        )
        output.append(text[cursor : match.start()])
        output.append(replacement)
        cursor = close + 1
        fixed += 1
    return "".join(output), fixed, manual


def main() -> int:
    args = sys.argv[1:]
    check_only = "--check" in args
    fix_only = "--fix-format" in args
    paths = [pathlib.Path(arg) for arg in args if not arg.startswith("--")]
    if not paths:
        raise SystemExit(__doc__)
    total = 0
    manual_total: list[str] = []
    for path in paths:
        if fix_only:
            text, fixed = fix_damaged(path.read_text(encoding="utf-8"))
            if fixed and not check_only:
                path.write_text(text, encoding="utf-8")
            if fixed:
                total += fixed
                print(f"{'待修' if check_only else '已修'} {fixed} 处：{path}")
            continue
        in_tests = False
        format_depth: int | None = None
        output = []
        touched = 0
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(keepends=True), 1):
            if TEST_MARK_RE.match(line.strip()):
                in_tests = True
            if in_tests:
                output.append(line)
                continue
            entering = format_depth is not None
            format_depth = into_multiline_format(format_depth, line)
            if entering and format_depth is not None:
                output.append(line)
                if any(CJK_RE.search(value) for value in LITERAL_RE.findall(line)):
                    manual_total.append(
                        f"{path}:{number}: 跨行 format!（请人工改成 crate::tr!(…, 参数…)）"
                    )
                continue
            new_line, count, manual = wrap_line(line)
            for note in manual:
                manual_total.append(f"{path}:{number}: {note}")
            if count:
                touched += count
            output.append(new_line)
        if touched:
            total += touched
            print(f"{'待包装' if check_only else '已包装'} {touched} 处：{path}")
            if not check_only:
                path.write_text("".join(output), encoding="utf-8")
    if manual_total:
        print(f"\n需要人工处理 {len(manual_total)} 处：")
        for note in manual_total[:40]:
            print(f"  {note}")
    print(f"\n合计 {'待包装' if check_only else '已包装'} {total} 处")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
