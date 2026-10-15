#!/usr/bin/env python3
"""找「导出了但从未被调用」的函数（前端死代码）。

## 为什么需要它

真实缺陷（2026-10-16 浏览器实测，侧栏折叠刷新即丢）：

`appStore` 里有一套 `restoreState` / `saveState`，看起来完整、有注释、
有导出、`tsc`/lint 都不报错 —— 但**全项目没有任何调用点**。
于是那套持久化是死代码，`sidebarCollapsed` 永远是默认值，
用户「折叠侧栏 → 刷新」每次都弹回展开。

死代码最危险的形态不是"占地方"，而是**看起来可用**：
它有名字、有类型、有导出、有测试，评审也容易放过。

## 判据演进（前 3 版都不准，第 4 版才可用）

- **第 1 版**：`export function X` 且「本文件之外无提及」→ 报 84 个。
  **误报**：`useTodosAPI` 之类的工厂函数在**同文件内**被使用
  （`tauri-api.ts` 底部自己调），我排除了本文件引用。
- **第 2 版**：「全项目出现次数 − 1 ≤ 0」→ 报 20 个。
  **仍误**：函数在**导出面**里还会出现一次（`return { X, … }`），
  扣 1 次抵不掉，于是 `initTheme` 这种真死代码被漏掉。
- **第 3 版**：只数「调用形态」`X(` → 报 29 个。
  **探针失败**：`restoreState`（明明有 `appStore.restoreState()`）
  也被判成死代码 —— 因为负向后视写成了 `(?<![\\w.$])`，
  **把带对象前缀的调用 `.X(` 一并排除了**。
- **第 4 版（本脚本）**：后视只排除标识符字符 `(?<![\\w])`，
  允许 `.`，并跳过声明/import 位置。

三版单向探针双跑（已知死代码必须被抓、已知活代码必须不被抓）后才可用。

## 使用前提（重要）

报出的候选**一律人工确认**，以下都是**合理**的导出，不是缺陷：

  · 库式 API 面（`utils/*` 里给外部/未来用的工具函数）；
  · 框架约定的入口（`defineStore` 返回的 action 可能只被模板用）；
  · 只在 `.vue` 模板里通过字符串/动态方式引用的；
  · 有测试直接引用的（本脚本**不把测试算作调用方**，
    若某函数只有测试在用 → 它仍是死代码，但删之前要看测试是否在守护行为）。
"""
import os
import re
import sys

SRC = "src"


def read(path: str) -> str:
    try:
        return open(path, encoding="utf-8", errors="ignore").read()
    except OSError:
        return ""


def collect():
    srcs = {}
    for dirpath, _, files in os.walk(SRC):
        if "__tests__" in dirpath:
            continue
        for f in files:
            if f.endswith((".vue", ".ts")) and not f.endswith(".d.ts"):
                p = os.path.join(dirpath, f)
                srcs[p] = read(p)
    return srcs


def strip_comments(code: str) -> str:
    code = re.sub(r"/\*[\s\S]*?\*/", "", code)
    return "\n".join(l for l in code.split("\n") if not l.strip().startswith("//"))


def is_dead(name: str, texts: dict, decl_file: str) -> bool:
    """是否存在**真正的调用点**（排除声明与 import 位置）。"""
    pat = re.compile(r"(?<![\w])" + re.escape(name) + r"\s*\(")
    for _p, v in texts.items():
        code = strip_comments(v)
        for m in pat.finditer(code):
            pre = code[max(0, m.start() - 40): m.start()]
            if re.search(r"(function|const|let|var)\s+$", pre):
                continue                      # 声明
            if re.search(r"\bimport\s*\{[^}]*$", pre):
                continue                      # import 语句
            return False
    return True


def self_test() -> bool:
    """双向探针：已知死代码必须被抓，已知活代码必须不被抓。"""
    ok = True
    if not is_dead("initTheme", {"a.ts": "export function initTheme() {}", "b.ts": "x()"}, "a.ts"):
        print("❌ 自检失败：抓不到已知死代码（initTheme）")
        ok = False
    for name, texts in [
        ("restoreState", {"a.ts": "export function restoreState() {}", "b.ts": "appStore.restoreState()"}),
        ("bareCall", {"a.ts": "export function bareCall() {}", "b.ts": "bareCall()"}),
    ]:
        if is_dead(name, texts, "a.ts"):
            print(f"❌ 自检失败：把已知活代码误判为死（{name}）")
            ok = False
    if ok:
        print("✅ 自检通过：已知死代码被抓、已知活代码（含 `obj.x()` 形式）未被误判")
    return ok


def main() -> int:
    if not self_test():
        return 2
    srcs = collect()
    dead = []
    for p, t in srcs.items():
        if not p.endswith(".ts"):
            continue
        names = set(re.findall(r"export\s+(?:async\s+)?function\s+(\w+)", t))
        names |= set(re.findall(r"export\s+const\s+(\w+)\s*=\s*(?:async\s*)?\(", t))
        for n in sorted(names):
            if is_dead(n, srcs, p):
                dead.append((p.replace("src/", ""), n))
    print(f"候选 {len(dead)} 个（每条都要人工确认；API 面/框架入口/模板引用都是合理的）")
    for p, n in dead:
        print(f"  {p}  →  {n}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
