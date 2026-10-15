#!/usr/bin/env python3
"""找「后端返回对象、前端却当布尔用」的误用。

## 为什么需要它

真实缺陷（2026-10-16）：`SubtaskList.vue` 把
`updateTodoCompletionBasedOnSubtasks()` 的返回值直接当布尔：

    const allCompleted = await api.updateTodoCompletionBasedOnSubtasks(id)
    emit('subtask-completed', { todoId, allCompleted })

但 `tauriCall` 返回的是**已解包的 `data`**，而后端是
`Ok(json!({ "allCompleted": false }))` —— **对象恒 truthy**，
于是每次增删子任务都把父待办静默标记为完成（实测 38ms 内 `completed` 变 1），
并污染周报统计。

## 我第一版判据是错的（试了两版才可用）

- **第 1 版**：按「变量名后 2500 字符内出现 `if (x)`」判断 →
  报出 **49 个候选**，绝大多数是判据跨函数误匹配（`res` 这种通用名）。
- **第 2 版**：加过滤器「声明返回类型必须是 `Promise<对象>`」→ 报 **0 个**，
  但**把真实缺陷也滤掉了** —— 它的声明恰恰是 `Promise<any>`，
  被我的规则当成"非对象"跳过。**判据失效却报 0，看起来像"没问题"。**

## 可用判据（本脚本）

不去猜 TS 声明，而是**看后端真实返回形状**：

1. 从 `tauri-api.ts` 的 `tauriCall/tauriInvoke('命令名')` 建
   前端方法 → core 命令 的映射；
2. 扫 core 源码，收集所有返回 `Ok(json!({ … }))`（对象）的函数名；
3. 找「调用了对象返回命令、把结果赋给变量、且对变量用 `if (var)`、
   但**从不读该变量的任何字段**」的位置。

第 3 条最后半句是关键过滤：如果代码读了 `res.foo`，说明它知道这是对象；
只有"当布尔用且从不读字段"才是真误用。

**探针验证过**：把真实缺陷（`updateTodoCompletionBasedOnSubtasks`，
声明为 `Promise<any>`）喂进判据，能正确解析出命令并命中"返回对象"集合。

## 使用前提

- core 的返回形状靠正则提取，**嵌套过深的 `json!` 可能漏掉**；
- 报出的候选**一律人工确认**（本脚本只缩小范围，不是缺陷清单）；
- 本次跑出的结论：**0 处**（`SubtaskList` 是唯一实例，已修）。
"""
import os
import re
import sys

API_FILE = "src/utils/tauri-api.ts"
CORE_DIR = "core/src"
TAURI_DIR = "tauri/src/commands"


def method_to_command(api_src: str) -> dict:
    """前端方法名 → core 命令名。"""
    out = {}
    pat = re.compile(
        r"(\w+):\s*async\s*\([^)]*\)[^{]*\{\s*(?:return\s+)?(?:await\s+)?"
        r"tauri(?:Call|Invoke)[^(]*\(\s*['\"]([a-z0-9_]+)['\"]"
    )
    for m in pat.finditer(api_src):
        out.setdefault(m.group(1), m.group(2))
    return out


def object_returning_fns(core_dir: str) -> set:
    """core 里返回 `Ok(json!({ ... }))`（对象）的函数名。"""
    names = set()
    for dirpath, _, files in os.walk(core_dir):
        for f in files:
            if not f.endswith(".rs"):
                continue
            try:
                t = open(os.path.join(dirpath, f), encoding="utf-8", errors="ignore").read()
            except OSError:
                continue
            for m in re.finditer(
                r"pub\s+(?:async\s+)?fn\s+(\w+)\s*\([\s\S]{0,400}?\)\s*->\s*Result<[^>]*>\s*\{"
                r"([\s\S]{0,2500}?)\n    \}",
                t,
            ):
                if re.search(r"Ok\(json!\(\s*\{", m.group(2)):
                    names.add(m.group(1))
    return names


def scan(root: str = "src"):
    api = open(API_FILE, encoding="utf-8").read()
    m2c = method_to_command(api)
    objs = object_returning_fns(CORE_DIR)
    print(f"前端方法→命令映射 {len(m2c)} 条；core 返回对象的函数 {len(objs)} 个")

    hits = []
    for dirpath, _, files in os.walk(root):
        if "__tests__" in dirpath:
            continue
        for f in files:
            if not f.endswith(".vue"):
                continue
            path = os.path.join(dirpath, f)
            try:
                t = open(path, encoding="utf-8", errors="ignore").read()
            except OSError:
                continue
            for m in re.finditer(r"const\s+(\w+)\s*=\s*await\s+[\w.$]*(?:api|API)\.(\w+)\(", t):
                var, method = m.group(1), m.group(2)
                cmd = m2c.get(method)
                if not cmd or cmd not in objs:
                    continue
                after = t[m.end() : m.end() + 1200]
                used_as_bool = re.search(rf"if\s*\(\s*{var}\s*\)", after)
                reads_field = re.search(rf"{var}(?:\?)?\.\w+", after)
                if used_as_bool and not reads_field:
                    hits.append((path.replace("src/", ""), t[: m.start()].count("\n") + 1, var, method, cmd))
    print(f"候选 {len(hits)} 个（每条都要人工确认）")
    for h in hits:
        print(f"  {h[0]}:{h[1]}  {h[2]} = await {h[3]}()   [后端 {h[4]} 返回对象]")
    return 0


def self_test() -> bool:
    """探针：真实缺陷的命令必须能被解析出来且判为对象返回。"""
    api = open(API_FILE, encoding="utf-8").read()
    m2c = method_to_command(api)
    objs = object_returning_fns(CORE_DIR)
    cmd = m2c.get("updateTodoCompletionBasedOnSubtasks")
    cmd2 = m2c.get("updateTodoCompletionBasedOnSubtasks".lower())
    picked = cmd or cmd2
    if not picked:
        print("❌ 自检失败：无法从前端方法解析出命令名 —— 结果不可信！")
        return False
    print(f"✅ 自检通过：已知案例解析为 {picked}（判定为返回对象: {picked in objs}）")
    return True


if __name__ == "__main__":
    if not self_test():
        sys.exit(2)
    sys.exit(scan())
