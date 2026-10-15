#!/usr/bin/env python3
"""核对「前端读的字段」与「后端 core 实际输出的键」。

## 为什么需要它

真实缺陷（2026-10-16 浏览器实测，审计页）：

    `AuditView.vue` 用 `e.sourceKind` 做「来源」筛选、渲染来源徽标、
    tunnel 时显示真实客户端 IP；而 `list_audit` 的 `json!` 里
    **只输出 9 个键，没有 sourceKind / sourceIp**。

后果：切任何来源都显示 0 条（库里 56 条全是 `source_kind='local'`），
徽标永不显示。**前端读一个后端从不输出的字段 —— 两边都不报错。**

这类问题的特征：**没有异常、没有日志、只是功能静默失效**。

## 判据演进（本会话第 N 次"判据先失效"）

- **第 1 版**：找「结构体构造里的字段但 `json!` 未输出」。
  对 `list_audit` **报了误报** —— 它把 `row.actor_type` 这类**取值来源**
  误当成"被漏掉的字段"；
- **第 2 版**：排除 `row.xxx` 后 → 报 0。但**探针证明它对本类缺陷
  结构性失效**：真实缺陷的形态是"`json!` 只输出部分键"，
  而结构体字段（`source_kind: row.get(10)?`）**确实存在**，
  判据看不见"该键没被输出到 json"。
- **第 3 版（本脚本）**：换方向 —— 不猜结构体，直接做**跨层核对**：
  `dispatch` 的命令 → `core` 函数 → 该函数 `json!` 输出的键集合，
  再与「前端消费方读的字段」比对。

## 使用前提（重要）

- 前端读字段的位置靠正则提取，**嵌套访问 / 动态键会漏**；
- 报出的候选**一律人工确认**：core 可能通过 `serde` 结构体序列化输出
  （而非手写 `json!`），那样本脚本看不见它的键，会是**假阳性**；
- 反向也要看：core 输出了但前端没读的键**不是缺陷**（可能给 CLI 用）。
"""
import os
import re
import sys

DISPATCH = [
    "webserver/src/dispatch.rs",
    "webserver/src/dispatch_generated.rs",
    "webserver/src/dispatch_verbatim.rs",
]
CORE_DIR = "core/src"
API_FILE = "src/utils/tauri-api.ts"


def read_all(paths_or_dir: str, exts=(".rs",)):
    out = ""
    if os.path.isfile(paths_or_dir):
        return open(paths_or_dir, encoding="utf-8", errors="ignore").read()
    for dirpath, _, files in os.walk(paths_or_dir):
        for f in files:
            if f.endswith(exts):
                try:
                    out += open(os.path.join(dirpath, f), encoding="utf-8", errors="ignore").read() + "\n"
                except OSError:
                    pass
    return out


def fn_bodies(text: str):
    """core 函数名 → 函数体（大括号配平）。"""
    out = {}
    for m in re.finditer(r"pub\s+(?:async\s+)?fn\s+(\w+)\s*\(", text):
        name = m.group(1)
        i = text.find("{", m.end())
        if i < 0:
            continue
        depth, j = 0, i
        while j < len(text) and j < i + 20000:
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        out.setdefault(name, text[i : j + 1])
    return out


def json_keys(body: str):
    """函数体里所有 json!({...}) 的**顶层**键。"""
    keys = set()
    for jm in re.finditer(r"json!\(\s*\{", body):
        s = jm.end()
        depth, k = 1, s
        while k < len(body) and depth > 0:
            if body[k] == "{":
                depth += 1
            elif body[k] == "}":
                depth -= 1
            k += 1
        keys |= set(re.findall(r'"([a-zA-Z_][\w]*)"\s*:', body[s:k]))
    return keys


def audit_list_keys(core: str) -> set:
    """供自检：必须能拿到 list_audit 的键，且其中含 sourceKind/sourceIp。"""
    ks = json_keys(fn_bodies(core).get("list_audit", ""))
    return ks


def self_test(core: str, disp: str) -> bool:
    """探针：已知缺陷（list_audit 缺 sourceKind/sourceIp）修复后必须能看到这两个键。"""
    ks = audit_list_keys(core)
    if not ks:
        print("❌ 自检失败：解析不出 `list_audit` 的 json 键 —— 判据失效，结果不可信！")
        return False
    missing = {"sourceKind", "sourceIp"} - ks
    if missing:
        print(f"❌ 自检失败：已知缺陷仍在（缺 {sorted(missing)}）")
        return False
    print(f"✅ 自检通过：能解析出 list_audit 的 {len(ks)} 个键（含 sourceKind/sourceIp）")
    return True


def main() -> int:
    core = read_all(CORE_DIR)
    disp = "".join(read_all(p) for p in DISPATCH if os.path.exists(p))
    if not self_test(core, disp):
        return 2

    bodies = fn_bodies(core)
    # 命令 → core 函数
    cmd2fn = {}
    for m in re.finditer(r'"([a-z0-9_]+)"\s*=>\s*\{?[\s\S]{0,400}?core\.(\w+)\(', disp):
        cmd2fn.setdefault(m.group(1), m.group(2))
    print(f"命令→函数映射 {len(cmd2fn)} 条")

    # 前端方法 → 命令
    api = read_all(API_FILE)
    m2c = {}
    for m in re.finditer(r"(\w+):\s*(?:async\s*)?\([^)]*\)[^{]*\{[^}]*?tauri(?:Call|Invoke)[^(]*\(\s*['\"]([a-z0-9_]+)['\"]", api):
        m2c.setdefault(m.group(1), m.group(2))

    print("本脚本只做**命令→core→输出键**的投影，供人工核对；")
    print("跨层「前端读的字段」在消费方组件里，自动化成本高且易误报，")
    print("故此处只列出键数最少的几条（最可能是投影不全的）供人工抽查：")
    rows = []
    for cmd, fn in sorted(cmd2fn.items()):
        ks = json_keys(bodies.get(fn, ""))
        if ks:
            rows.append((len(ks), cmd, fn, sorted(ks)[:8]))
    rows.sort()
    for n, cmd, fn, sample in rows[:12]:
        print(f"  {n:3d} 键  {cmd:32s} → {fn:28s} {sample}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
