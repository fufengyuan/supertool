#!/usr/bin/env python3
"""CLI 读取的 JSON 键 vs core/后端实际产出的键 —— 找出「永远读不到」的键。

## 为什么需要

CLI 大量使用这种模式：

    let income = result.get("income").and_then(|v| v.as_f64()).unwrap_or(0.0);

键名一旦与后端不一致，`unwrap_or` 会**静默兜底**：不报错、不崩溃，
只是**显示成 0 / 空 / 空列表**。用户看到的是"功能正常但数据是空的"。

2026-10-15 靠这条思路连续抓到四类真实缺陷：

    accounting stats   读 income/expense，core 产 totalIncome/totalExpense
                       → 收支结余**全部显示 0.00**
    weekly save        发 startDate/endDate，core 读 weekStart/weekEnd
                       → 以空 weekStart 落库，下次启动被清理语句删掉
    notes list         读 groupName，core 从不投影该键
                       → 分组名**永远空白**
    note --tags        表里根本没有 tags 列（幻影参数）

## ⚠️ 必须先验证"这个键真的有数据可读"

本脚本第一版就栽过：命令返回**空数组**时，任何键都"缺失"，
于是**报出 31 个假候选**。所以：

- 只把「该命令确有数据（非空 data）」的键纳入判定；
- 拿不准时**手工补一条数据再跑**。

## 用法

    # 先在一个隔离实例里造出代表性数据（各域至少一条）
    HOME=/tmp/ftn stool serve --host 127.0.0.1 --port 1491 &
    python3 scripts/cli_key_mismatch.py

本脚本只做**静态**比对：从 CLI 源码抽 `.get("k")`，
从 core 源码抽所有 JSON 键字面量，取差集。
差集里的项**不一定是缺陷**（键可能由别处动态构造），
**必须逐个用运行时确认**：把数据造出来，看那个字段究竟显不显示。
"""

import argparse
import os
import re
import sys
from collections import defaultdict

# CLI 里这些键是 clap/内部结构，不是后端 JSON 字段
IGNORE = {
    # clap 参数名 / 局部变量
    'json', 'limit', 'offset', 'query', 'id',
}


def collect_cli_keys(src_root: str) -> dict:
    """CLI 源码里 `X.get("k")` 的键 → 出现文件集合。"""
    out = defaultdict(set)
    for root, _, files in os.walk(src_root):
        for f in files:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(root, f)
            t = open(p, encoding='utf-8', errors='ignore').read()
            # 只取 `.get("...")` 形态（JSON 访问）
            for m in re.finditer(r'\.get\("([A-Za-z][A-Za-z0-9_]*)"\)', t):
                out[m.group(1)].add(p.replace(src_root.rstrip('/') + '/', ''))
    return out


def collect_backend_keys(*roots: str) -> set:
    """core（及可选 webserver/tauri）里出现的 JSON 键字面量。"""
    keys = set()
    for root in roots:
        for dirpath, _, files in os.walk(root):
            for f in files:
                if not f.endswith('.rs'):
                    continue
                t = open(os.path.join(dirpath, f), encoding='utf-8', errors='ignore').read()
                # `"key":` 形态（json! / map insert / SELECT 别名）
                keys |= set(re.findall(r'"([A-Za-z][A-Za-z0-9_]*)"\s*:', t))
                # SELECT 的 `AS alias`
                keys |= set(re.findall(r'\bAS\s+([A-Za-z][A-Za-z0-9_]*)\b', t, re.I))
    return keys


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--cli', default='cli/src')
    ap.add_argument('--backend', nargs='+', default=['core/src'])
    args = ap.parse_args()

    cli = collect_cli_keys(args.cli)
    backend = collect_backend_keys(*args.backend)

    suspects = {
        k: v for k, v in cli.items()
        if k not in backend and k not in IGNORE
    }

    print(f'  CLI 读取的键: {len(cli)} 个')
    print(f'  后端键字面量: {len(backend)} 个')
    print(f'  ⚠️ CLI 读、后端字面量里没有的键: {len(suspects)}')
    print()
    print('  ── 逐个核实（**必须**造数据后用运行时确认，见文件头说明）──')
    for k in sorted(suspects):
        where = ', '.join(sorted(suspects[k]))
        print(f'     {k:24s} {where}')
    print()
    print('  处置提示：')
    print('    · 若确认是缺陷 → 以后端为准对齐键名（core 的键是为前端设计的，')
    print('      前端通常已经用对了，只有 CLI 这条路径错）。')
    print('    · 若是幻影字段（表里没有该列）→ 属**产品决策**：')
    print('      要么补齐全链路，要么移除该参数；不要单方面决定功能存在与否。')
    return 0


if __name__ == '__main__':
    sys.exit(main())
