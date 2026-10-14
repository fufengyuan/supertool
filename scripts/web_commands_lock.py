#!/usr/bin/env python3
"""生成 / 校验 Web 已注册命令清单快照（`webserver/web_commands.lock`）。

## 为什么需要它

2026-10-15 自查发现：本会话往 Web dispatch 注册了 61 个命令，
但 `web_command_gap_regression_tests` 里手工维护的"必须存在"清单**只有 16 个** ——
其余 45 个如果被删掉，**没有任何测试会报警**。

而这**不是假想风险**：本会话已经真实发生过两次
"手工内容被生成器重跑静默抹掉"（`mfa_parse_uri`、磁盘清理那批 7 个）。

手工清单的问题是**它自己会漂移**（写下时是全的，加新命令时没人回来补）。
所以改成：注册表快照 → 每次改动重跑本脚本 → 测试比对快照，
**任何命令凭空消失都会变红**。

## 用法

    python3 scripts/web_commands_lock.py            # 校验（CI 用；不一致则退出码 1）
    python3 scripts/web_commands_lock.py --write     # 重新生成快照（新增命令后）
"""

import argparse
import os
import re
import sys

DISPATCH_FILES = (
    'webserver/src/dispatch.rs',
    'webserver/src/dispatch_generated.rs',
    'webserver/src/dispatch_verbatim.rs',
)
LOCK = 'webserver/web_commands.lock'


def registered() -> set:
    """收集三个 dispatch 文件里所有 match 分支形态的命令名。"""
    out = set()
    for f in DISPATCH_FILES:
        if not os.path.exists(f):
            continue
        src = open(f, encoding='utf-8', errors='ignore').read()
        # 截断测试模块：`include_str!` 类的自匹配会让测试清单污染产物
        end = src.find('#[cfg(test)]')
        if end > 0:
            src = src[:end]
        # 剥掉注释行：说明文字里会引用命令名作为反例
        code = '\n'.join(
            l for l in src.split('\n') if not l.strip().startswith('//')
        )
        for m in re.finditer(r'^\s{4,}"([a-z0-9_]+)"\s*=>', code, re.M):
            out.add(m.group(1))
        for m in re.finditer(r'\|\s*"([a-z0-9_]+)"\s*(?:=>|\|\|)', code):
            out.add(m.group(1))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--write', action='store_true', help='重新生成快照')
    args = ap.parse_args()

    cur = registered()
    body = '# 由 scripts/web_commands_lock.py 生成，勿手改。\n' \
           '# Web dispatch 当前注册的命令清单（回归比对基线）。\n'
    body += '\n'.join(sorted(cur)) + '\n'

    if args.write:
        with open(LOCK, 'w', encoding='utf-8') as f:
            f.write(body)
        print(f'  已写入 {LOCK}：{len(cur)} 个命令')
        return 0

    if not os.path.exists(LOCK):
        print(f'  ❌ 快照不存在，请先跑 --write')
        return 1
    old = {
        l.strip()
        for l in open(LOCK, encoding='utf-8')
        if l.strip() and not l.startswith('#')
    }
    gone = sorted(old - cur)
    added = sorted(cur - old)
    if gone:
        print(f'  ❌ 有 {len(gone)} 个命令从 Web 注册表**消失**（回归）：')
        for c in gone[:40]:
            print(f'     - {c}')
        print('\n  常见原因：把分支写进了生成文件（dispatch_generated.rs /\n'
              '  dispatch_verbatim.rs），重跑生成器时被整体覆盖 —— 本会话发生过两次。\n'
              '  正确位置是手写的 dispatch.rs。')
        return 1
    if added:
        print(f'  ⚠️ 新增 {len(added)} 个命令（快照待更新）：')
        for c in added[:20]:
            print(f'     + {c}')
        print('  确认无误后跑：python3 scripts/web_commands_lock.py --write')
    print(f'  ✅ 无命令消失；当前注册 {len(cur)} 个')
    return 0


if __name__ == '__main__':
    sys.exit(main())
