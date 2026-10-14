#!/usr/bin/env python3
"""SQL 里引用的列名 vs 真实 schema —— 编译器不校验，只有运行到才炸。

## 为什么需要（CLAUDE.md 第 21 条）

`INSERT INTO t (a, b, c)` 写错列名、或给结构体加了字段却忘了 DDL，
`cargo check` **全部通过**，只有运行时执行到那条 SQL 才报
`no such column` —— 而且往往炸在**低频路径**上。

历史实例（都是"写错了但一直没人发现"）：

    file_transfers 的 INSERT 引用了表中不存在的 localUserId
        → 局域网文件传输记录**从来没能保存过**
    add_note_group 漏写 NOT NULL 的 updatedAt
        → 新建笔记分组**每次必失败**
    weekly_reports 缺 ALTER 迁移（老库无 weekStart）
        → 周报在老库上整体不可用

## 判据

建库走应用真实的 `Database::new`（**不要在脚本/测试里另写 CREATE**，
否则表与真表脱节、测了等于没测），
再用 `PRAGMA table_info` 读出每张表的真实列，
与 core/tauri/webserver 里所有 INSERT / UPDATE ... SET / SELECT 的列名取差集。

## 用法

    # 需要先有一个由应用建出的库
    HOME=/tmp/x stool todo add warm     # 触发建库
    python3 scripts/sql_schema_check.py --db /tmp/x/.supertool/supertool.db

## 注意

Rust 源码里 SQL 常用反斜杠续行 + 多行排版，**必须先把续行折成空格再切列名** ——
否则会得到 `'\n         deployPath'` 这类假列名（本脚本初版就这么误报过 3 处）。
"""

import argparse
import os
import re
import sqlite3
import sys

# SQL 关键字 / 函数名，不该被当成列
NOISE = {
    'select', 'from', 'where', 'case', 'when', 'then', 'else', 'end', 'as',
    'cast', 'count', 'sum', 'max', 'min', 'coalesce', 'ifnull', 'distinct',
    'rowid', 'oid', '_rowid_', 'null', 'true', 'false', 'and', 'or', 'not',
}


def flatten(s: str) -> str:
    """把 Rust 的续行反斜杠与换行折成空格。"""
    return re.sub(r'\s+', ' ', s.replace('\\', ' '))


def load_schema(db: str) -> dict:
    conn = sqlite3.connect(f'file:{db}?mode=ro', uri=True)
    return {
        t: {r[1] for r in conn.execute(f'PRAGMA table_info({t})')}
        for (t,) in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")
    }


def scan(root: str, schema: dict):
    inserts, updates, selects = [], [], []
    for dirpath, _, files in os.walk(root):
        for f in files:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(dirpath, f)
            src = open(p, encoding='utf-8', errors='ignore').read()

            for m in re.finditer(
                r'INSERT\s+(?:OR\s+\w+\s+)?INTO\s+(\w+)\s*\(([^)]*)\)', src, re.I
            ):
                t, cols = m.group(1), m.group(2)
                if t not in schema:
                    continue
                names = [x.strip().strip('`"') for x in flatten(cols).split(',')]
                names = [n for n in names if n and re.fullmatch(r'\w+', n)]
                miss = [n for n in names if n not in schema[t]]
                if miss:
                    inserts.append((p, src[:m.start()].count('\n') + 1, t, miss))

            for m in re.finditer(
                r'UPDATE\s+(\w+)\s+SET\s+([^;]*?)(?:WHERE|")', src, re.I | re.S
            ):
                t, body = m.group(1), m.group(2)
                if t not in schema:
                    continue
                cols = re.findall(r'(\w+)\s*=\s*[?$]', flatten(body))
                miss = [c for c in cols if c not in schema[t] and c.lower() not in NOISE]
                if miss:
                    updates.append((p, src[:m.start()].count('\n') + 1, t, sorted(set(miss))))

            for m in re.finditer(r'"\s*SELECT\s+([^"]*?)\s+FROM\s+(\w+)', src):
                sel, t = m.group(1), m.group(2)
                if t not in schema or sel.strip() == '*':
                    continue
                cands = re.findall(r'(?:^|,)\s*([a-zA-Z_]\w*)\s*(?:,|$)', flatten(sel))
                miss = [c for c in cands if c not in schema[t] and c.lower() not in NOISE]
                if miss:
                    selects.append((p, src[:m.start()].count('\n') + 1, t, miss))
    return inserts, updates, selects


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--db', default=os.path.expanduser('~/.supertool/supertool.db'))
    ap.add_argument('--roots', nargs='+', default=['core/src'])
    args = ap.parse_args()

    if not os.path.exists(args.db):
        print(f'  ✗ 库不存在：{args.db}（先跑一次应用让它建库）')
        return 1
    schema = load_schema(args.db)
    print(f'  库中 {len(schema)} 张表')

    ins, ups, sel = [], [], []
    for r in args.roots:
        i, u, s = scan(r, schema)
        ins += i
        ups += u
        sel += s

    for label, rows in (
        ('INSERT 列', ins),
        ('UPDATE SET 列', ups),
        ('SELECT 列', sel),
    ):
        if rows:
            print(f'\n  ⚠️ {label} 引用了表中不存在的列: {len(rows)}')
            for p, ln, t, miss in rows[:20]:
                print(f'     {p}:{ln}  表 {t}  缺 {miss}')
        else:
            print(f'  ✅ {label}：无问题')

    total = len(ins) + len(ups) + len(sel)
    print()
    if total == 0:
        print('  三类检查全部通过。')
        return 0
    print(f'  共 {total} 处可疑 —— 逐条核实（有的可能是 SQLite 内置列或解析噪声）。')
    print('  修法：补齐 DDL **并加 ALTER 迁移**（CLAUDE.md 第 5 条），')
    print('        因为 CREATE TABLE IF NOT EXISTS 不会给已存在的表补列。')
    return 0


if __name__ == '__main__':
    sys.exit(main())
