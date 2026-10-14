#!/usr/bin/env python3
"""按**路由**聚合「这个页面在 Web 上会踩到哪些未注册命令」。

## 为什么需要它（而不是在浏览器里逐页看）

2026-10-14 我先试过两种"页面巡检"：

1. **逐页导航 + 读 body 文本** —— 可靠但慢（一页一次往返），
   而且只在"用户恰好点到那个子区域"时才看到错误，
   `设置 → AI 模型 → 技能` 那次就是靠它才发现的。
2. **用 iframe 批量加载** —— 结果读到的 `innerText` 是**空的**
   （SPA 在 iframe 里没启动 / 时序问题），
   于是"全部无错误"是**空洞通过**。差点据此下结论。

所以改成**静态按路由算**：不依赖浏览器运行时，
把「路由 → 视图文件 → 它（含 1 跳导入）会调用的命令 → 哪些未注册」
一次算清。这是可重复、可 diff 的。

## 用法

    python3 scripts/web_page_gaps.py            # 只看有缺口的路由
    python3 scripts/web_page_gaps.py -v         # 全部路由
    python3 scripts/web_page_gaps.py --route nginx

## 注意

"未注册"不等于"该补"。判据要回到 `web_command_gaps.py` 的分类：
架构边界（依赖 AppHandle/WebView/组播）与三端全无的，
补不了或需要产品决策。
"""

import argparse
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from web_command_gaps import method_to_command, registered_commands  # noqa: E402

CALL_PATTERNS = [
    # 直接命令名
    re.compile(r"""tauri(?:Call|Invoke)\s*(?:<[^>]*>)?\s*\(\s*['"]([a-z0-9_]+)['"]"""),
    # 三种 API 风格（含函数式 api()，本会话实际漏过一次）
    re.compile(
        r'(?:getTauriAPI\(\)|tauriAPI|api)(?:\(\))?(?:\s*as\s+any)?\s*\.\s*([A-Za-z][A-Za-z0-9_]*)\s*\('
    ),
]


def commands_in(path: str, m2c: dict, depth_guard=None) -> set:
    """抽取该文件调用的命令名，并跟进 1 跳相对导入。"""
    if depth_guard is None:
        depth_guard = set()
    real = os.path.realpath(path)
    if real in depth_guard:
        return set()
    depth_guard.add(real)
    try:
        text = open(path, encoding='utf-8', errors='ignore').read()
    except OSError:
        return set()
    out = set()
    for pat in CALL_PATTERNS:
        for m in pat.finditer(text):
            name = m.group(1)
            # 方法名 → 命令名；若本身就是命令名则直接用
            if re.fullmatch(r'[a-z0-9_]+', name):
                out.add(name)
            else:
                if name in m2c:
                    out.add(m2c[name])
    # 1 跳：相对导入的组件/组合式函数
    base = os.path.dirname(path)
    for m in re.finditer(r"""from\s+['"](\.{1,2}/[^'"]+)['"]""", text):
        rel = m.group(1)
        cand = os.path.normpath(os.path.join(base, rel))
        for suffix in ('', '.vue', '.ts', '/index.ts', '/index.vue'):
            p2 = cand + suffix
            if os.path.isfile(p2):
                out |= commands_in(p2, m2c, depth_guard)
                break
    return out


def load_routes():
    rt = open('src/router/index.ts', encoding='utf-8', errors='ignore').read()
    pairs = re.findall(
        r"path:\s*'([^']+)'\s*,\s*(?:name:[^,]+,\s*)?component:\s*(?:async\s*)?\(\)\s*=>\s*import\('([^']+)'\)",
        rt,
    )
    out = []
    for p, comp in pairs:
        path = os.path.normpath(os.path.join('src/router', comp))
        out.append((p if p.startswith('/') else '/' + p, path))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('-v', action='store_true')
    ap.add_argument('--route')
    args = ap.parse_args()

    api = open('src/utils/tauri-api.ts', encoding='utf-8').read()
    m2c = method_to_command(api)
    web = registered_commands()
    routes = load_routes()

    total_missing = set()
    for route, path in routes:
        if args.route and route != args.route:
            continue
        if not os.path.isfile(path):
            print(f"  {route:20s} ⚠️ 视图文件不存在: {path}")
            continue
        cmds = commands_in(path, m2c)
        missing = sorted(c for c in cmds if c not in web)
        total_missing |= set(missing)
        if missing or args.v:
            mark = '⚠️' if missing else '✅'
            print(f"  {mark} {route:20s} 调用 {len(cmds):3d} 个命令，未注册 {len(missing):2d}")
            for c in missing:
                print(f"        {c}")
    print(f"\n  合计：{len(routes)} 个路由，涉及未注册命令 {len(total_missing)} 个（去重）")


if __name__ == '__main__':
    main()
