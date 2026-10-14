#!/usr/bin/env python3
"""运行时探测：后端**要求的参数键**是否在前端**实际发送的键**里。

## 为什么需要

"前端发 `id`、后端收 `name`"这类键名不匹配是**跨层契约错误**：
编译通过、类型通过、单测通过，只有真正点那个功能时才失败 ——
而且失败信息（`missing param: name`）看不出是谁的错。

CLAUDE.md 早记过这一类（周报模块 `params`/`startDate` vs `limit`/`weekStart`），
但都是**踩到才发现**。本脚本把它变成可主动扫描的检查。

## 原理（不需要猜，直接问后端）

对每个命令**空参调用** `/api/invoke`：

    若返回 `missing param: X` → X 就是后端**确实要求**的键；
    再从前端源码抓该命令所有调用点实际发送的键集合 K；
    X ∉ K ⇒ 该功能在两端都调不通。

比静态扫源码可靠：判据来自**后端真实行为**。
2026-10-15 用这个方法扫 220 个命令，抓出 `delete_tag`
（前端发 `{id}`，三端都收 `name` → 删除标签在桌面与 Web 都必然失败）。

## 用法

    HOME=/tmp/ftX stool serve --host 127.0.0.1 --port 1491 &   # 隔离实例
    # 先登录拿 cookie
    python3 scripts/probe_param_keys.py --port 1491 --cookie /tmp/ck.txt

## 安全

默认只探 **读类前缀**；加 `--writes` 才探写类，且内置危险名单
（写 sudoers / 装二进制 / 起监听 / 真实推送 / 删远端等）一律跳过。
仍需配合隔离 HOME —— 空参"意外成功"的命令会在该库里真的写。
"""

import argparse
import json
import os
import re
import subprocess
import sys

READ_PREFIXES = (
    'get_', 'list_', 'read_', 'fetch_', 'query_', 'search_', 'check_', 'test_',
    'scan_', 'load_', 'detect_', 'resolve_', 'build_', 'compare_', 'validate_',
    'is_', 'has_',
)
WRITE_PREFIXES = (
    'add_', 'update_', 'delete_', 'set_', 'save_', 'create_', 'remove_', 'mark_',
    'assign_', 'send_', 'write_', 'upload_', 'execute_', 'start_', 'stop_',
    'enable_', 'disable_', 'reset_', 'clear_', 'import_', 'sync_', 'run_', 'apply_',
)
# 空参就可能真的执行副作用的命令（写宿主 / 起服务 / 动远端 / 删数据）
DANGEROUS = re.compile(
    r'(passwordless|install_cli|^cli_|lan_start|lan_stop|_push$|_deploy$|sync_nginx'
    r'|issue_nginx|renew_nginx|clean_nginx|delete_sftp|db_execute|db_delete'
    r'|es_delete|git_force|git_delete_remote|shutdown|reboot|^remove_|_cancel$'
    r'|rotate_encryption|import_all|export_all|backup_create|backup_delete'
    r'|delete_items|clean_temp|lan_screenshot|terminal)'
)


def frontend_keys(allsrc: str, cmd: str) -> set:
    """该命令所有调用点里发送的对象键（含 `{a, b}` 简写与 `a: x`）。"""
    keys = set()
    for m in re.finditer(r"['\"]" + re.escape(cmd) + r"['\"]\s*,\s*\{", allsrc):
        i = m.end() - 1
        depth = 0
        j = i
        while j < len(allsrc):
            if allsrc[j] == '{':
                depth += 1
            elif allsrc[j] == '}':
                depth -= 1
                if depth == 0:
                    break
            j += 1
        body = allsrc[i:j + 1]
        keys |= set(re.findall(r'[,{]\s*([A-Za-z_][A-Za-z0-9_]*)\s*(?::|,|\})', body))
        # `tauriCall(cmd, args)`：变量形式 → 回看形参类型声明里的键
        if re.search(r'[,{]\s*args\s*[,}]', body):
            head = allsrc[max(0, m.start() - 400):m.start()]
            keys |= set(re.findall(r'(\w+)\s*:', head))
    return keys


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--port', type=int, default=1491)
    ap.add_argument('--cookie', default='/tmp/ck.txt')
    ap.add_argument('--lock', default='webserver/web_commands.lock')
    ap.add_argument('--writes', action='store_true', help='也探写类（需隔离 HOME）')
    args = ap.parse_args()

    srcs = []
    for root, _, fs in os.walk('src'):
        if '__tests__' in root:
            continue
        for f in fs:
            if f.endswith(('.vue', '.ts')):
                srcs.append(open(os.path.join(root, f), encoding='utf-8', errors='ignore').read())
    allsrc = '\n'.join(srcs)

    cmds = [l.strip() for l in open(args.lock, encoding='utf-8')
            if l.strip() and not l.startswith('#')]
    prefixes = READ_PREFIXES + (WRITE_PREFIXES if args.writes else ())

    bad = []
    probed = asked = 0
    for cmd in cmds:
        if not cmd.startswith(prefixes) or DANGEROUS.search(cmd):
            continue
        probed += 1
        p = subprocess.run(
            ['curl', '-s', '-m', '20', '-b', args.cookie, '-X', 'POST',
             f'http://127.0.0.1:{args.port}/api/invoke',
             '-H', 'Content-Type: application/json',
             '-d', json.dumps({'cmd': cmd, 'args': {}})],
            capture_output=True, text=True)
        try:
            r = json.loads(p.stdout)
        except Exception:
            continue
        m = re.search(r'missing param: ([A-Za-z_][A-Za-z0-9_]*)', str(r.get('error') or ''))
        if not m:
            continue
        asked += 1
        key = m.group(1)
        sent = frontend_keys(allsrc, cmd)
        if sent and key not in sent:
            bad.append((cmd, key, sorted(sent)[:6]))

    print(f'  探测 {probed} 个命令，其中 {asked} 个要求必填参数')
    if not bad:
        print('  ✅ 所有被要求的键，前端都真的在发送')
        return 0
    print(f'\n  ❌ 发现 {len(bad)} 处「后端要求的键前端从不发送」——这些功能两端都调不通：')
    for c, k, s in bad:
        print(f'     {c:30s} 后端要求 {k!r}，前端发送 {s}')
    print('\n  修法：以 **core 的语义**为准对齐（不是随便改一边）。'
          '改完补一条源码断言锁住键名。')
    return 1


if __name__ == '__main__':
    sys.exit(main())
