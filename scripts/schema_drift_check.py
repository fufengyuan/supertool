#!/usr/bin/env python3
"""比对「应用新建的库」与「真实数据目录的库」的 schema 差异。

## 为什么需要它

已有的 `sql_schema_check.py` 查的是**代码里的 SQL** 与 schema 是否对得上；
本脚本查的是**两个库之间**的差异，能抓到前者看不见的一类问题：
「老库缺列、且没有迁移」——因为代码里的 SQL 在**新库**上完全正常，
只有拿真实老库跑才炸（本会话就是这样抓到 `note_groups.updatedAt`
与 `subtasks.description` + `subtasks.updatedAt NOT NULL 无默认`）。

## ⚠️ 判读要点（我第一版差点被淹没）

两库的列**顺序**几乎必然不同 —— SQLite 的 `ALTER TABLE ADD COLUMN`
一律追加到末尾，所以历史列在前、后加的列在后。
**顺序差异不是缺陷**，必须只看**集合差异**：

    新建库独有: [说明代码需要的、老库没有]
    真库独有:   [说明历史遗留的、代码已不需要]

我第一次按「列表 != 列表」比对，报出 21 张"不一致"，
其中绝大多数只是顺序不同（如 `mfa_secrets` 的 `issuer/account` 位置）。
改成比集合后降到 8 张，且能一眼看出真正要看的那几行。

## 判读方法

对每张表的差异：
- **新建库独有** 的列 → 若代码真的读写它，**老库必须补迁移**
  （否则老库上该功能必失败）。本会话两个实例都属这类。
- **真库独有** 的列 → 历史遗留。若代码零引用，**不必删列**
  （SQLite 删列要重建表，风险大于收益）；删反而可能影响备份导入。

## 使用前提

需要两个库同时可读：真实库在 `~/.supertool/supertool.db`，
新建库临时造一个（`HOME=<tmpdir> stool todo list`）。
⚠️ **不要**把真实库复制到临时 HOME 里当"新库"用 ——
本会话我曾把副本放在 `<tmp>/supertool.db`，而应用实际读的是
`<tmp>/.supertool/supertool.db`，结果比对的是两个真实库的副本，
白跑一轮（判读时才发现两边一模一样）。
"""
import os
import sqlite3
import subprocess
import sys
import tempfile


def cols(conn, table):
    return {r[1] for r in conn.execute(f"PRAGMA table_info({table})")}


def tables(conn):
    return {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")}


def make_fresh(tmp: str) -> str:
    """让应用在一个隔离 HOME 里建全新库，返回其路径。"""
    env = dict(os.environ, HOME=tmp)
    # 任取一个会触发 init_db 的命令
    subprocess.run(
        ["stool", "todo", "list"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return os.path.join(tmp, ".supertool", "supertool.db")


def main() -> int:
    real_path = os.path.expanduser("~/.supertool/supertool.db")
    if not os.path.exists(real_path):
        print(f"找不到真实库：{real_path}")
        return 1

    with tempfile.TemporaryDirectory(prefix="schema_cmp_") as tmp:
        fresh_path = make_fresh(tmp)
        if not os.path.exists(fresh_path):
            print("未能造出新建库（检查 `stool` 是否在 PATH 上）")
            return 1

        fresh = sqlite3.connect(fresh_path)
        # ★ 必须以只读方式打开真实库：
        #   默认 connect() 是读写模式，即使只 SELECT 也会创建 -journal/-wal 并在
        #   异常退出时可能留下锁文件；审计脚本绝不该有写真实数据的可能
        #   （2026-11-26 审查发现）。用 URI + mode=ro 显式只读。
        real_uri = f"file:{real_path}?mode=ro"
        real = sqlite3.connect(real_uri, uri=True)
        ft, rt = tables(fresh), tables(real)

        print(f"新建库表数 {len(ft)}   真库表数 {len(rt)}")
        if rt - ft:
            print(f"  真库多出（历史遗留表，通常无需处理）: {sorted(rt - ft)}")
        if ft - rt:
            print(f"  ⚠️ 新建库多出（老库缺表，需确认是否要 CREATE）: {sorted(ft - rt)}")

        print("\n=== 列**集合**不一致的表（顺序差异已忽略）===")
        found = 0
        for t in sorted(ft & rt):
            a, b = cols(fresh, t), cols(real, t)
            if a == b:
                continue
            found += 1
            print(f"  {t}:")
            if a - b:
                print(f"    新建库独有 → 代码可能需要，**老库要补迁移**: {sorted(a - b)}")
            if b - a:
                print(f"    真库独有   → 历史遗留，代码零引用则可不删: {sorted(b - a)}")
        if not found:
            print("  （无）")
        print(f"\n合计 {found} 张表存在列集合差异 —— 逐条人工确认，不要当缺陷清单。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
