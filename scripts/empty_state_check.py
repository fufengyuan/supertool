#!/usr/bin/env python3
"""找「空态文案的条件漏判数量」—— 即"列表有内容，却同时显示空态"。

## 为什么需要它

真实缺陷（2026-10-16 浏览器实测，Git 提交面板）：

    变更 2
    M 已修改 1   M index.js
    U 未跟踪 1   U newfile.txt
    没有文件变更              ← 同一屏，自相矛盾

根因是空态挂在 `previewDiff` 的 `v-else-if` 链上：

    <div v-if="previewDiff" …>…</div>
    <div v-else-if="!loading" class="empty-files">没有文件变更</div>

—— 只要"没有 diff 预览、且不在加载中"就成立，**完全无视列表里有没有内容**。
修法是补上 `totalChanges === 0`。

## 判据演进（我前两版都不准）

- **第 1 版**：找含"没有/暂无"的行 → 回溯最近 6 行的 `v-if`，
  条件里没有 `.length|count|total` 就报。
  结果报 8 个，其中 **3 个是我自己写的解释性注释**
  （注释里引用了"没有文件变更"这句），2 个是误匹配代码表达式
  （`{{ line.lineNo ?? '' }}` 里的 `''`）。
  **本会话已多次栽在"扫描器读到自己写的注释"上。**
- **第 2 版**（本脚本）：
  ① 先 `re.sub(r'<!--[\\s\\S]*?-->', '', tpl)` 整块剥 HTML 注释；
  ② 跳过含 `??` 的行（代码表达式，不是展示文案）；
  ③ 把 `v-else`（跟 `v-for` 的正常空态模式）视为合规；
  ④ 条件含 `noMore` 也放行 —— "没有更多消息了"是**后端到底标志**，
     不是列表长度，属正确用法。
  → 候选从 8 降到 **1**，且那 1 个已人工核实是正确用法
    （`GitRepoList` 的条件是 `scanResult !== null`，文案自带
     `scanResult === 0 ? '未找到仓库' : '找到 N 个仓库'` 的分支）。

**探针验证**：把修复前的 `GitCommitPanel` 片段喂进第 2 版判据，
能正确报出 `(3, '!loading')` —— 判据有效，不是空转。

## 使用前提

- 报出的候选**一律人工确认**：`v-else` 跟 `v-for`、后端"到底"标志、
  文案自带计数分支，都是**正确写法**，不是缺陷；
- 本脚本只扫 `.vue` 模板，不覆盖 JS 里手写的条件渲染。
"""
import os
import re
import sys

EMPTY_KW = ["没有", "暂无", "未找到", "无记录", "还没有", "未匹配", "无数据"]
COMMENT_RE = re.compile(r"<!--[\s\S]*?-->")
VIF_RE = re.compile(r'v-(?:else-)?if="([^"]+)"')
VELSE_RE = re.compile(r"v-else(?![-\w])")
# 条件里出现这些词 = 已判断数量或"到底"状态
COUNT_RE = re.compile(r"\.length|count|Count|total|Total|size|noMore")


def scan(root: str = "src"):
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
            if "</template>" not in t:
                continue
            tpl = COMMENT_RE.sub("", t[: t.find("</template>")])
            lines = tpl.split("\n")
            for idx, line in enumerate(lines):
                if not any(k in line for k in EMPTY_KW):
                    continue
                if "??" in line:  # 代码表达式，不是展示文案
                    continue
                cond = None
                for j in range(idx, max(-1, idx - 6), -1):
                    m = VIF_RE.search(lines[j])
                    if m:
                        cond = m.group(1)
                        break
                    if VELSE_RE.search(lines[j]):
                        cond = "v-else"
                        break
                if cond is None or cond == "v-else":
                    continue
                if COUNT_RE.search(cond):
                    continue
                hits.append((path.replace("src/", ""), idx + 1, line.strip()[:40], cond[:50]))
    print(f"候选 {len(hits)} 个（每条都要人工确认；v-else/到底标志/文案自带计数都是正确写法）")
    for h in hits:
        print(f"  {h[0]}:{h[1]}  条件={h[3]}  文案={h[2]}")
    return 0


def self_test() -> bool:
    """探针：修复前的 GitCommitPanel 片段必须被报出来，否则判据失效。"""
    probe = (
        '<div v-if="previewDiff" class="diff-preview-area">x</div>\n'
        '<div v-else-if="!loading" class="empty-files">\n'
        "  <p>没有文件变更</p>\n"
        "</div>"
    )
    tpl = COMMENT_RE.sub("", probe)
    lines = tpl.split("\n")
    for idx, line in enumerate(lines):
        if not any(k in line for k in EMPTY_KW):
            continue
        cond = None
        for j in range(idx, max(-1, idx - 6), -1):
            m = VIF_RE.search(lines[j])
            if m:
                cond = m.group(1)
                break
            if VELSE_RE.search(lines[j]):
                cond = "v-else"
                break
        if cond and cond != "v-else" and not COUNT_RE.search(cond):
            print(f"✅ 自检通过：能抓到已知案例（条件={cond}）")
            return True
    print("❌ 自检失败：抓不到已知案例 —— 结果不可信！")
    return False


if __name__ == "__main__":
    if not self_test():
        sys.exit(2)
    sys.exit(scan())
