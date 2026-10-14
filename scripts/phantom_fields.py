#!/usr/bin/env python3
"""找出「三层声明了、但没有底层存储」的幻影字段。

## 什么是幻影字段

某一层（CLI 参数 / 前端类型）**声明**了它，用户能传、UI 会读，
但数据库表里**根本没有这一列** → 值被静默丢弃，界面靠 `||`/`??` 兜底，
**永远显示默认值**，没有任何报错。

2026-10-15 靠人肉排查发现 4 处（都属于"从未被支持的功能遗留"）：

    note --tags               notes 表无 tags 列       传了静默丢弃，仍报成功
    note add-group --color    note_groups 无 color 列   （同上）
    weekly 标题               weekly_reports 无 title 列 列表标题恒空白
    分组 icon                 note_groups 无 icon 列     GUI 恒显示默认 📁
                                                   （`{{ g.icon || '📁' }}` 掩盖）

## 判据

对每张表：`PRAGMA table_info` 取真实列 →
与「前端 `src/types.ts` 里该接口声明的字段」取差集。
差集里的字段**不一定是缺陷**（可能是纯前端派生字段），
所以本脚本只列**候选**，每条都要人工确认是否影响用户。

## 用法

    # 需要库文件存在（任一次运行 stool 即可生成）
    python3 scripts/phantom_fields.py --db ~/.supertool/supertool.db

## 处置（属产品决策，不要单方面定）

发现的幻影字段有两类修法，**必须由人选择**：

  A. 真正支持它 —— 加列（DDL + ALTER 迁移，见 CLAUDE.md 第 5 条）
     + core 读写 + CLI/前端接线；
  B. 移除声明 —— 删掉 CLI 参数 / 前端类型里的字段，避免误导用户。

脚本不替你选。
"""

import argparse
import os
import re
import sqlite3
import sys

# 前端类型 → 数据库表名（只有能一一对应的才检查）
TYPE_TO_TABLE = {
    'Note': 'notes',
    'NoteGroup': 'note_groups',
    'Project': 'projects',
    'Server': 'servers',
    'Todo': 'todos',
    'Subtask': 'subtasks',
}

# 纯前端派生字段 / 与表无关的字段，不算幻影
IGNORE_FIELDS = {
    'id', 'createdAt', 'updatedAt',          # 通用
    'children', 'expanded', 'selected',      # UI 状态
    'groupName', 'tagList', 'extra',         # 计算属性
    'stats', 'comments', 'tagsInput',        # 嵌套/聚合结果（不落库）
    'authType', 'privateKey', 'protocol',    # Server 的传输层派生字段
    'editedBy',                              # Todo 的编辑者展示字段
}


def parse_ts_interfaces(types_path: str) -> dict:
    """从 src/types.ts 抽 `export interface X { ... }` 的字段名。"""
    src = open(types_path, encoding='utf-8', errors='ignore').read()
    out = {}
    for m in re.finditer(r'export interface (\w+) \{([^}]*)\}', src):
        name, body = m.group(1), m.group(2)
        # ⚠️ 只取**顶层**字段（缩进 2 空格）。
        # 第一版用 `^\s*(\w+)` 会把嵌套对象的键也算进来 ——
        # `Project.stats: { total, completed, progress }` 因此被误报成
        # "项目表缺 4 列"，实际它们只是统计结果的子字段（不落库）。
        fields = set()
        depth = 0
        for line in body.split('\n'):
            stripped = line.strip()
            # 进入嵌套块 → 跳过其内容
            if depth > 0:
                depth += line.count('{') - line.count('}')
                continue
            m = re.match(r'^\s{2}(\w+)\??\s*:', line)
            if m:
                fields.add(m.group(1))
                if stripped.endswith('{'):
                    depth += 1
        # 兜底：若无任何 2 空格缩进的字段（格式不同），退回宽松匹配
        if not fields:
            fields = set(re.findall(r'^\s*(\w+)\??\s*:', body, re.M))
        out[name] = fields
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--db', default=os.path.expanduser('~/.supertool/supertool.db'))
    ap.add_argument('--types', default='src/types.ts')
    args = ap.parse_args()

    if not os.path.exists(args.db):
        print(f'  ✗ 库不存在：{args.db}（先跑一次 stool 让它建库）')
        return 1
    conn = sqlite3.connect(f'file:{args.db}?mode=ro', uri=True)

    interfaces = parse_ts_interfaces(args.types)
    print(f'  解析到前端接口 {len(interfaces)} 个')

    total = 0
    for iface, table in TYPE_TO_TABLE.items():
        if iface not in interfaces:
            continue
        try:
            cols = {r[1] for r in conn.execute(f'PRAGMA table_info({table})')}
        except sqlite3.Error:
            continue
        if not cols:
            continue
        declared = interfaces[iface]
        phantom = sorted(
            f for f in declared
            if f not in cols and f not in IGNORE_FIELDS
        )
        if phantom:
            total += len(phantom)
            print(f'\n  ⚠️  {iface} → 表 `{table}`')
            print(f'      表真实列: {sorted(cols)}')
            print(f'      声明但无存储: {phantom}')
            for f in phantom:
                print(f'        · {f}：用户能传/UI 会读，但值被静默丢弃、永远显示默认值')

    if total == 0:
        print('\n  ✅ 未发现幻影字段')
    else:
        print(f'\n  共 {total} 个候选 —— **每条都要人工确认**，')
        print('  修法属产品决策（补全链路 vs 移除声明），脚本不替你选。')
    return 0


if __name__ == '__main__':
    sys.exit(main())
