#!/usr/bin/env python3
"""检查前端「JSX 里在用、CSS 里没有」的类名，以及反向的死样式。

为什么需要这道门禁：类名是字符串，改名时没有任何编译器帮你。仓库里已经发生过一次
真实事故——某个面板的预检区类名被改成 `transfer-item*`，样式表里却仍是
`transfer-attempts*`，于是测试全绿而页面那一块完全没有样式。当时靠人眼看出来的。

本脚本做三件事，任何一件失败都退出 1：

1. **孤儿类**：JSX/TSX 里 `className` 用到的类名，在全部 CSS 里找不到任何规则。
   为了不误伤 BEM，块名 `foo` 被 `.foo__bar` 或 `.foo--mod` 覆盖也算"有样式"。
2. **死样式**：CSS 里定义了 `.<前缀>__*` / `.<前缀>--*` 的块，JSX 里连块名都不出现。
   只对"整块都没人用"报警，不逐个元素查——元素常常由容器动态拼接。
3. **已知漂移名**：写死几个历史漂移名，出现即失败，防止改回去。

跳过的东西（都是有意的）：
- 含 `${}` 的动态类名片段：静态求不出全名，只把其中的字面词根当作"可能用到"。
- `data-*` / `aria-*` 属性名会混进 `className` 的正则，直接排除。
- 测试文件里的类名同样计入"在用"——测试断言也得对着真类名写。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "apps" / "studio" / "src"

# 历史漂移名：出现过就说明有人改回去了。
KNOWN_DRIFT = ("transfer-item",)

# className 表达式的三种写法：模板串、单引号、双引号。
CLASSNAME_PATTERN = re.compile(
    r"className\s*=\s*\{?\s*(?:`([^`]*)`|'([^']*)'|\"([^\"]*)\")"
)
# 任意字符串字面量。用来判断"这个类名在整个前端里有没有被提到过"——很多类名不走
# className 字面量，而是 `cx('ds-panel', className)` 这类函数调用的实参。
ANY_STRING_PATTERN = re.compile(r"`([^`]*)`|'([^'\n]*)'|\"([^\"\n]*)\"")
# CSS 里的类选择器。允许转义（Tailwind 风格不用，但成本很低）。
CSS_CLASS_PATTERN = re.compile(r"\.(-?[A-Za-z_][A-Za-z0-9_\-]*)")
TOKEN_PATTERN = re.compile(r"[A-Za-z_][A-Za-z0-9_\-]*")

# 这些"类名"其实是数据属性被正则误抓，或纯结构性用途。
IGNORED_TOKENS = frozenset({"a", "b", "data", "aria"})


def read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def collect_css_classes() -> dict[str, set[str]]:
    """类名 -> 它出现在哪些 CSS 文件里。"""
    found: dict[str, set[str]] = {}
    for path in SRC.rglob("*.css"):
        for match in CSS_CLASS_PATTERN.finditer(read_text(path)):
            found.setdefault(match.group(1), set()).add(path.name)
    return found


def collect_jsx_usage() -> tuple[dict[str, dict[str, object]], set[str]]:
    """返回两份口径：

    - `classname_tokens`：出现在 `className` 位置的字面量 token。孤儿检查用这份——
      只有在 className 里出现却没样式，才是真的掉了样式。
    - `mentioned_tokens`：整个前端任意字符串字面量里出现过的 token。死样式检查用这份——
      类名也可能由 `cx('ds-panel', …)` 这类调用传入，或由容器拼给子组件。
    """
    classname_tokens: dict[str, dict[str, object]] = {}
    mentioned_tokens: set[str] = set()

    for path in list(SRC.rglob("*.tsx")) + list(SRC.rglob("*.ts")):
        text = read_text(path)
        for match in CLASSNAME_PATTERN.finditer(text):
            literal = next(group for group in match.groups() if group is not None)
            dynamic = "${" in literal
            for token in TOKEN_PATTERN.findall(literal):
                entry = classname_tokens.setdefault(token, {"files": set(), "dynamic": False})
                entry["files"].add(path.name)  # type: ignore[union-attr]
                if dynamic:
                    entry["dynamic"] = True
        for match in ANY_STRING_PATTERN.finditer(text):
            literal = next(group for group in match.groups() if group is not None)
            # 模板串里的 `${expr}` 会切碎外围词根，逐段再取 token 就够了。
            for token in TOKEN_PATTERN.findall(literal):
                mentioned_tokens.add(token)

    return classname_tokens, mentioned_tokens


def satisfied_by_css(cls: str, css_classes: set[str]) -> bool:
    """BEM 感知：块名被元素或修饰符覆盖也算有样式。"""
    if cls in css_classes:
        return True
    return any(
        candidate.startswith(f"{cls}__") or candidate.startswith(f"{cls}--")
        for candidate in css_classes
    )


def block_prefixes(css_classes: set[str]) -> set[str]:
    """`foo__bar` / `foo--mod` 归到块名 `foo`。"""
    blocks = set()
    for cls in css_classes:
        for separator in ("__", "--"):
            head, found, _ = cls.partition(separator)
            if found and head:
                blocks.add(head)
    return blocks


def main() -> int:
    if not SRC.is_dir():
        print(f"ui-class-check: FAIL no front-end sources at {SRC}")
        return 1

    css_by_class = collect_css_classes()
    css_classes = set(css_by_class)
    used, mentioned = collect_jsx_usage()

    failures: list[str] = []

    orphans = sorted(
        token
        for token, entry in used.items()
        if not entry["dynamic"]  # 动态片段求不出全名，静态孤儿不可判定
        and token not in IGNORED_TOKENS
        and not token.startswith(("data-", "aria-"))
        and not satisfied_by_css(token, css_classes)
    )
    for token in orphans:
        files = sorted(used[token]["files"])  # type: ignore[arg-type]
        failures.append(f"orphan class `{token}` used in {', '.join(files[:3])} has no CSS rule")

    dead_blocks = sorted(
        block
        for block in block_prefixes(css_classes)
        # 对称地比一遍块前缀：`nav__tab` 被用到，块 `nav` 就算活得很好。
        if block not in mentioned and block not in block_prefixes(mentioned)
    )
    for block in dead_blocks:
        defined_in = sorted(
            {
                name
                for cls, names in css_by_class.items()
                if cls == block or cls.startswith((f"{block}__", f"{block}--"))
                for name in names
            }
        )
        failures.append(
            f"dead style block `{block}` defined in {', '.join(defined_in[:3])} is used by no JSX"
        )

    for drift in KNOWN_DRIFT:
        if drift in css_classes:
            failures.append(f"known drift class `{drift}` is back in CSS")
        for token, entry in used.items():
            if token == drift:
                failures.append(
                    f"known drift class `{drift}` is back in {sorted(entry['files'])[:3]}"  # type: ignore[arg-type]
                )

    if failures:
        print(f"ui-class-check: FAIL ({len(failures)} problem(s))")
        for line in failures:
            print(f"  {line}")
        return 1

    print(
        "ui-class-check: OK "
        f"({len(css_classes)} css classes, {len(used)} jsx tokens, "
        f"0 orphans, 0 dead blocks)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
