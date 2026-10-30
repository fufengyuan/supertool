#!/usr/bin/env python3
"""页面过渡白屏回归防线。

背景（2026-10-21 实际事故）：
  MainLayout 的 router-view 曾包 `<transition name="page" mode="out-in">`。
  Vue 的 out-in 实现（runtime-core BaseTransition）在切页时置 `state.isLeaving = true`，
  仅由 leave 过渡的 `afterLeave` 回调复位。而 fragment 根组件（多个根节点）没有单一
  元素可承载 leave 过渡 —— Vue 只给出一条 warn：
      "Component inside <Transition> renders non-element root node that cannot be animated."
  `afterLeave` 永不触发 → `isLeaving` 永久 true → 此后每次渲染都返回空占位符。
  因 MainLayout 只有一个 Transition 实例，症状是：**打开过一次多根页面后，切到任何页面全白屏**。

历史：
  · 68d859dc 引入 transition + mode="out-in"（还加了 :key="$route.path"）
  · f6238c80 回退，AGENTS.md 写明「/git（GitRepoList.vue）等路由页是多根 fragment，
    实测切页会卡成空白」—— 注意当时归因的 GitRepoList 其实已被 Vue 优化成单根，
    真正致命的是 LogAggregator（9 根），所以那次回退治好了症状但归因错了。
  · 81d54e64 又把它加回来（复现同一 bug）

本脚本的判定：
  1. MainLayout 的 transition 不得带 mode="out-in"（fragment 根 + out-in = 死锁）；
  2. 所有路由页必须是单元素根（多根时即便去掉 out-in 也会失去动画并触发 Vue warn）。

用法：
  python3 scripts/page_transition_guard.py
退出码 0 = 通过，1 = 发现违规。
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LAYOUT = ROOT / "src" / "layouts" / "MainLayout.vue"
ROUTER = ROOT / "src" / "router" / "index.ts"

# 这些标签不算「元素根」（void / 纯文本）
VOID_TAGS = {"br", "hr", "img", "input", "meta", "link", "source", "area", "base", "col", "embed", "track", "wbr"}

TAG_RE = re.compile(r"<(/?)([A-Za-z][\w.:-]*)((?:\"[^\"]*\"|'[^']*'|[^>\"'])*?)(/?)>")


def template_body(path: Path):
    src = path.read_text(encoding="utf-8")
    m = re.search(r"^<template>(.*?)^</template>", src, re.S | re.M)
    if not m:
        return None
    body = re.sub(r"<!--.*?-->", "", m.group(1), flags=re.S)
    return body


def count_roots(path: Path):
    """返回 (真正的元素根数, 根标签列表, 是否有非空文本根)。

    重要判据（2026-10-21 实测校准）：
      · 顶层 `v-if` / `v-else-if` / `v-else` 链算 **单根** —— Vue 编译成同一位置的条件分支，
        切页不会白屏（实测 IfElsePage 正常渲染、无 Vue warn）。
      · 真正的兄弟多根（如 `<div>` + `<dialog>` 并列、`<div>` + `<div>` 并列）才是
        fragment 根，才会触发 out-in 死锁。
    故这里把「与上一个根构成 v-if/v-else 链」的节点合并计数。
    """
    body = template_body(path)
    if body is None:
        return None
    depth = 0
    roots = []          # [(tag, is_else_branch)]
    text_root = False
    pos = 0
    for m in TAG_RE.finditer(body):
        if depth == 0:
            gap = body[pos:m.start()]
            if gap.strip():
                text_root = True
        pos = m.end()
        closing, tag, attrs, selfclose = m.group(1), m.group(2), m.group(3), m.group(4)
        if tag.lower() in VOID_TAGS:
            if depth == 0:
                roots.append((tag, bool(re.search(r"\bv-else(?:-if)?\b", attrs))))
            continue
        if closing:
            depth = max(0, depth - 1)
        else:
            if depth == 0:
                is_else = bool(re.search(r"\bv-else(?:-if)?\b", attrs))
                roots.append((tag, is_else))
            if not selfclose:
                depth += 1
    if depth == 0 and body[pos:].strip():
        text_root = True

    # 合并 v-if/v-else 链：else 分支与紧邻的前一个根属于同一条链
    effective = 0
    prev_was_cond = False
    for tag, is_else in roots:
        if is_else and prev_was_cond:
            prev_was_cond = True
            continue
        effective += 1
        prev_was_cond = True
    return effective, [t for t, _ in roots], text_root


def route_pages():
    src = ROUTER.read_text(encoding="utf-8")
    seen = []
    for rel in re.findall(r"import\('(\.\./views/[^']+\.vue)'\)", src):
        p = (ROOT / "src" / "router" / rel).resolve()
        if p not in seen:
            seen.append(p)
    return seen


def main() -> int:
    problems = []

    # ---- 1. MainLayout transition 不得 out-in ----
    layout_src = LAYOUT.read_text(encoding="utf-8")
    for m in re.finditer(r"<transition\b([^>]*)>", layout_src):
        attrs = m.group(1)
        if re.search(r"\bmode\s*=\s*[\"']out-in[\"']", attrs):
            problems.append(
                "MainLayout.vue: router-view 的 <transition> 带了 mode=\"out-in\"。\n"
                "    fragment 根页面会让 state.isLeaving 永久为 true → 打开过该页后所有页面白屏。\n"
                "    修法：去掉 mode，或把该页面收敛为单元素根。"
            )

    # ---- 2. 所有路由页必须单根 ----
    multi = []
    for page in route_pages():
        if not page.exists():
            continue
        r = count_roots(page)
        if r is None:
            continue
        n, tags, text_root = r
        if n > 1 or (n >= 1 and text_root):
            multi.append((n, page, tags, text_root))
    for n, page, tags, text_root in multi:
        rel = page.relative_to(ROOT)
        problems.append(
            f"{rel}: 路由页有 {n} 个根节点 {tags}"
            + ("（另含非空文本根）" if text_root else "")
            + "。\n    多根 fragment 无法被 <transition> 动画，且与 mode=\"out-in\" 组合会导致白屏。"
        )

    if problems:
        print("✗ 页面过渡白屏防线：发现 %d 处违规\n" % len(problems))
        for p in problems:
            print("  • " + p + "\n")
        return 1

    print(f"✓ 页面过渡白屏防线通过：MainLayout 无 out-in，{len(route_pages())} 个路由页均为单根")
    return 0


if __name__ == "__main__":
    sys.exit(main())
