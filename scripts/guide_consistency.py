#!/usr/bin/env python3
"""校验 `stool guide` 里写的命令/参数**真实存在**。

## 为什么重要

`stool guide` 是**给 AI Agent 看的用法文档**（Claude Code / Cursor 通过
`stool mcp serve` 或直接读 guide 来调用工具）。它写错一条命令或参数，
Agent 就会照着错的调、拿到 `unrecognized subcommand` / `unexpected argument`
——而 Agent 通常不会去翻 `--help` 纠正，只会失败或改猜。

本项目还有一类相关缺陷：**幻影参数**（CLI 暴露、无底层存储，见
`scripts/phantom_fields.py`）—— 但那一类是"参数存在却不生效"，
本脚本管的是"**文档写了但命令里根本没有**"，两者互补。

## 做法

1. 跑 `stool guide`，正则抽出所有 `stool <sub> [<subsub>]`；
2. 对每条跑 `<cmd> --help`，非 0 退出 → 命令不存在；
3. 抽出 guide 里该条目带的 `[-p]` / `[--path]` 类 flag，
   检查它们是否出现在对应 `--help` 文本里。

## 用法

    python3 scripts/guide_consistency.py

## ⚠️ 说明

- 用**隔离 HOME** 跑（避免动到真实库）：`HOME=/tmp/xxx`。
- 该脚本报出的**每一个都是确定的问题**（不像其他探测脚本需要人工分辨）：
  `--help` 的退出码是硬判据。因为它比对的是"文档 vs 程序自身"，
  没有推断成分。
"""

import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, 'target', 'release', 'stool')


def run(args, env):
    return subprocess.run([BIN] + args, capture_output=True, text=True, env=env)


def main():
    if not os.path.exists(BIN):
        print(f'  ✗ 找不到 {BIN}（先 cargo build --release -p stool）')
        return 1
    env = dict(os.environ)
    env.setdefault('HOME', '/tmp/stool_guide_check')

    g = run(['guide'], env)
    if g.returncode != 0:
        print('  ✗ `stool guide` 本身执行失败:')
        print('   ', g.stderr.strip()[:200])
        return 1
    guide = g.stdout

    missing_cmd, missing_flag = [], []
    checked = 0
    for line in guide.split('\n'):
        if 'stool ' not in line:
            continue
        # 一行里可能并排写了多条命令，按 `stool ` 切开逐条看
        for part in ('stool ' + line).split('stool ')[1:]:
            part = 'stool ' + part
            m = re.match(r'stool ((?:[a-z][a-z-]*\s+){1,2}[a-z][a-z-]*)', part)
            if not m:
                continue
            sub = m.group(1).strip()
            toks = sub.split()
            if toks[0] in ('guide', 'version', 'help'):
                continue
            h = run(toks + ['--help'], env)
            if h.returncode != 0:
                missing_cmd.append((sub, h.stderr.strip().split('\n')[0][:70]))
                continue
            checked += 1
            for flag in sorted(set(re.findall(r'\[(--?[a-zA-Z][\w-]*)', part))):
                if flag not in h.stdout:
                    missing_flag.append((sub, flag, part.strip()[:64]))

    print(f'  已核对 {checked} 个命令条目')
    if missing_cmd:
        print(f'\n  ❌ guide 指向不存在的命令: {len(missing_cmd)}')
        for s, e in missing_cmd:
            print(f'     {s:26s} {e}')
    else:
        print('  ✅ 所有命令都存在')

    if missing_flag:
        print(f'\n  ❌ guide 写了但 --help 里没有的参数: {len(missing_flag)}')
        seen = set()
        for s, f, p in missing_flag:
            if (s, f) in seen:
                continue
            seen.add((s, f))
            print(f'     {s:24s} {f:12s} 例: {p}')
    else:
        print('  ✅ 所有文档化参数都存在')

    if not missing_cmd and not missing_flag:
        print('\n  guide 与实际 CLI 一致。')
        return 0
    print('\n  修法：以 **程序自身** 为准改 guide（它是文档，不是契约）。')
    return 1


if __name__ == '__main__':
    sys.exit(main())
