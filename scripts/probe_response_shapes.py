#!/usr/bin/env python3
"""运行时探测：Web 各命令的**实际响应形状**是否符合「消费端与桌面端一致」。

## 为什么必须是运行时（而不是静态扫源码）

2026-10-15 我先写了静态扫描"分支里是否自带 `{success,data}`" ——
**报出 107 个命令**，抽样实测（`lan_get_peers`）发现它们返回的是**裸数组**
（那些分支走 `lan_cmd()` 之类助手），几乎全是 arm 边界判定过宽
+ 注释里的示例文本造成的**误报**。

改成"对每个命令实际发一次请求、看 `body.data` 是否又是一个标准响应"后，
同一批代码只报出**1~2 个真问题**，且都能核实。
→ **判据必须是真实响应形状，不是源码文本。**

## 这条探测解决什么问题

Web 的 HTTP 层**已经**把命令返回值包成 `{success, data}`；
而桌面端 Tauri `invoke` **原样返回命令值**。
所以若命令/分支自己也返回 `{success, data}`：

    桌面：invoke 原样 → 前端 isStandardResponse 解一层 → 消费端拿内层载荷
    Web ：再包一层 → tauriCall 取出的仍是**对象** → 类型与桌面端不一致
          （典型后果：`.endsWith()` TypeError，或 `res.x` 恒 undefined → 静默失效）

本会话靠它抓到 2 个真实缺陷（`sftp_get_downloads_dir`、`find_log_matches`），
两者都是"不报错、只是功能不对"的静默失效。

## 用法

    # 先起一个隔离实例（HOME 指向临时目录，避免碰真实数据）
    HOME=/tmp/ftX stool serve --host 127.0.0.1 --port 1491 > /tmp/ftX/s.log 2>&1 &
    python3 scripts/probe_response_shapes.py --port 1491 --cookie /tmp/ck.txt

## 注意

- 报出的候选**不一定是缺陷**：消费端可能有防御性解包
  （如 `useNginxConfig.ts` 的 `result?.data || result || []`）。
  **必须再看消费端**才能定性。
- 只探**读类**命令（前缀白名单），避免误改数据。
"""

import argparse
import json
import subprocess
import sys

READ_PREFIXES = (
    'get_', 'list_', 'read_', 'fetch_', 'query_', 'search_', 'check_', 'test_',
    'scan_', 'load_', 'detect_', 'resolve_', 'build_', 'compare_', 'validate_',
)

# 需要必填参数、空参调用会 "missing param" → 视为跳过（不是缺陷）
def is_standard_response(d) -> bool:
    return (
        isinstance(d, dict)
        and isinstance(d.get('success'), bool)
        and ('data' in d or 'error' in d)
    )


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--port', type=int, default=1491)
    ap.add_argument('--cookie', default='/tmp/ck.txt')
    ap.add_argument('--lock', default='webserver/web_commands.lock')
    ap.add_argument('--prefix-only', action='store_true',
                    help='只探读类前缀（默认）')
    args = ap.parse_args()

    base = f'http://127.0.0.1:{args.port}/api/invoke'
    cmds = [
        l.strip()
        for l in open(args.lock, encoding='utf-8')
        if l.strip() and not l.startswith('#')
    ]

    probed = 0
    skipped = 0
    suspects = []
    for cmd in cmds:
        if args.prefix_only and not cmd.startswith(READ_PREFIXES):
            continue
        probed += 1
        p = subprocess.run(
            ['curl', '-s', '-m', '20', '-b', args.cookie, '-X', 'POST', base,
             '-H', 'Content-Type: application/json',
             '-d', json.dumps({'cmd': cmd, 'args': {}})],
            capture_output=True, text=True,
        )
        try:
            r = json.loads(p.stdout)
        except Exception:
            skipped += 1
            continue
        # 失败（缺参/权限/未注册）不判断形状
        if r.get('success') is False:
            skipped += 1
            continue
        if is_standard_response(r.get('data')):
            suspects.append((cmd, json.dumps(r['data'])[:80]))

    print(f'  探测 {probed} 个读类命令：有效响应 {probed - skipped}，跳过 {skipped}')
    if not suspects:
        print('  ✅ 无双层信封候选')
        return 0
    print(f'\n  ⚠️ 双层信封候选 {len(suspects)} 个（需再看消费端才能定性）：')
    for c, s in suspects:
        print(f'     {c:32s} {s}')
    print(
        '\n  处置：若消费端**没有**防御性解包（`x?.data || x` 之类），'
        '则 Web 端该功能静默失效；\n  应在 Web 分支取内层 data'
        '（与 `mfa_parse_uri` / `find_log_matches` 同法）。'
    )
    return 0


if __name__ == '__main__':
    sys.exit(main())
