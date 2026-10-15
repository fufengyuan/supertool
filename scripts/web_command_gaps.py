#!/usr/bin/env python3
"""盘点「前端会调用、但 Web 端未注册」的命令。

## 为什么需要这个脚本

2026-10-14 会话中发现：`webserver` 有两个**生成产物**
（`dispatch_generated.rs` / `dispatch_verbatim.rs`），
手工内容写进去会被重跑静默抹掉。而"哪些命令没注册"这件事
需要反复核对，所以固化成脚本。

## 判据（重要，别再用错的）

只看 **Web 能不能调**。不要用「不在 web 且不在 tauri」——
那会把**桌面有、Web 无**的整批漏掉（磁盘清理就是这样被误判成
"桌面独占"的）。

## 用法

    python3 scripts/web_command_gaps.py          # 汇总
    python3 scripts/web_command_gaps.py -v       # 逐条列出

## 已知会误报的类别

- `update_frequent_menu` 等被 `catch {}` 静默包裹的：无用户可见影响；
- `kanban_*`：整组后端三端皆无（待产品决策）；
- 依赖 `AppHandle`/隐藏 WebView/原生窗口的：架构上就不该在 Web 实现。
  这些的判断依据是**读实现**，不是靠名字猜。
"""

import os
import re
import sys
from collections import defaultdict

FRONT = {'.vue', '.ts'}
SKIP_PATH_PARTS = ('__tests__', 'tauri-api.ts')
DISPATCH_FILES = (
    'webserver/src/dispatch.rs',
    'webserver/src/dispatch_generated.rs',
    'webserver/src/dispatch_verbatim.rs',
)


def method_to_command(api_src: str) -> dict:
    """`tauri-api.ts` 里「方法名 → 命令名」的映射。

    前端有两种调用风格，都要覆盖：
      ① 直接 `tauriCall('cmd')`  —— 正则一抓即得；
      ② `getTauriAPI().someMethod()` —— 需先查这张表。
    只做①会漏掉一大半（本会话第一版就漏了 60+ 个）。
    """
    out = {}
    # 多行式：方法名 ... tauriCall(\n  'cmd'
    for m in re.finditer(
        r"([A-Za-z][A-Za-z0-9_]*)\s*:\s*(?:async\s*)?\([^)]*\)\s*(?::[^={]*)?=>\s*\{?"
        r"([\s\S]{0,400}?)\n\s{4}[A-Za-z][A-Za-z0-9_]*\s*:",
        api_src,
    ):
        cm = re.search(r"""(?:tauri|im)(?:Call|Invoke)\s*(?:<[^>]*>)?\s*\(\s*['"]([a-z0-9_]+)['"]""", m.group(2))
        if cm:
            out.setdefault(m.group(1), cm.group(1))
    # 单行式
    for m in re.finditer(
        r"([A-Za-z][A-Za-z0-9_]*)\s*:[^\n]*?tauri(?:Call|Invoke)\s*(?:<[^>]*>)?\s*\(\s*['\"]([a-z0-9_]+)['\"]",
        api_src,
    ):
        out.setdefault(m.group(1), m.group(2))
    return out


def registered_commands() -> set:
    """复用 `web_commands_lock.py` 的口径（**单一事实源**，CLAUDE.md 第 19 条）。

    ## 为什么必须复用而不是自己再写一份正则

    我原先在这里抄了两个更宽的正则，产生两类漂移：

    1. `| "..."` 没有要求后接 `=>` → 把
       `unwrap_or_else(|_| "null".to_string())` 的闭包误配成 match arm，
       "注册数"虚增 1（显示 474，锁是 472）；
    2. **不剥注释、不截断测试模块** —— 而锁脚本明确注释过
       "说明文字里会引用命令名作为反例"。宽口径会把注释里提到的命令
       也算"已注册"，于是**缺口被漏报**（这比虚增数字危险得多）。

    锁脚本还有第三重意义：它是**测试锁定的快照**基线，两边口径一旦
    分叉，"缺口数 42"和"注册数 472"就互相对不上号，谁也不敢信。
    """
    import importlib.util
    spec = importlib.util.spec_from_file_location(
        'web_commands_lock', os.path.join(os.path.dirname(__file__), 'web_commands_lock.py')
    )
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.registered()


def collect_gaps(verbose=False):
    api = open('src/utils/tauri-api.ts', encoding='utf-8').read()
    m2c = method_to_command(api)
    web = registered_commands()
    per_file = defaultdict(set)

    for root, _, files in os.walk('src'):
        for f in files:
            if not f.endswith(tuple(FRONT)):
                continue
            p = os.path.join(root, f)
            if any(s in p for s in SKIP_PATH_PARTS):
                continue
            t = open(p, encoding='utf-8', errors='ignore').read()
            # 风格②：API 方法名
            # ★ 三种调用风格都要覆盖（漏一种就会误判"没有缺口"）：
            #   getTauriAPI().foo() / api.foo() / tauriAPI.foo()
            #   api().foo()      ← **函数式** API：本会话实际漏过它，
            #                      导致 `assistant_list_skills` 没被发现，
            #                      直到全页面巡检才暴露「读取技能失败：暂未实现」
            for mm in re.finditer(
                r'(?:getTauriAPI\(\)|tauriAPI|api)(?:\(\))?(?:\s*as\s+any)?\s*\.\s*([A-Za-z][A-Za-z0-9_]*)\s*\(',
                t,
            ):
                c = m2c.get(mm.group(1))
                if c and c not in web:
                    per_file[p.replace('src/', '')].add(c)
            # 风格①：直接命令名
            for mm in re.finditer(
                r"""(?:tauri|im)(?:Call|Invoke)\s*(?:<[^>]*>)?\s*\(\s*['"]([a-z0-9_]+)['"]""", t
            ):
                if mm.group(1) not in web:
                    per_file[p.replace('src/', '')].add(mm.group(1))

    if verbose:
        for p, cs in sorted(per_file.items(), key=lambda x: -len(x[1])):
            print(f"  {p}  ({len(cs)})")
            for c in sorted(cs):
                print(f"      {c}")
    else:
        for p, cs in sorted(per_file.items(), key=lambda x: -len(x[1])):
            print(f"  {p}  ({len(cs)}): {', '.join(sorted(cs))}")
    # ★ 两个口径都要打印，别只给一个：
    #   「调用点数」按文件累加，同一命令被 3 个文件调用会算 3 次；
    #   「唯一命令数」才是"还差多少根线"。
    #   我一开始只打印前者，导致文档里写的数与实际唯一数差 1
    #   （`kanban_get_task_log` 与 KanbanBoard 的 15 个被分别计入）。
    sites = sum(len(v) for v in per_file.values())
    unique = {c for cs in per_file.values() for c in cs}
    print(f"\n  缺口唯一命令 {len(unique)} 个 / 调用点 {sites} 处 / 涉及 {len(per_file)} 个文件")
    print(f"  （Web 已注册命令 {len(web)} 个；方法名映射 {len(m2c)} 条）")
    return per_file


if __name__ == '__main__':
    collect_gaps(verbose='-v' in sys.argv)
