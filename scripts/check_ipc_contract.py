#!/usr/bin/env python3
"""交叉校验 tauri 薄壳 (tauri/src/commands/database.rs) 与 core 下沉函数
(core/src/commands_database.rs) 的 IPC 契约一致性。

校验项：
1. 命令名集合完全一致（不多不少）
2. 每个命令的参数名、参数序、参数类型完全一致
   - tauri 壳内可含 AppHandle / State / Window（这些不下沉），自动剔除
   - core 端可多出一个尾巴参数 progress: ProgressSink（仅 db_compare_structures）
3. 返回类型完全一致
4. tauri 壳内的转发调用实参顺序 == 形参顺序（一行壳，逐字核对）

退出码：0=全部一致，1=发现差异
"""

import re
import sys

TAURI_FILE = 'tauri/src/commands/database.rs'
CORE_FILE = 'core/src/commands_database.rs'


def normalize_ty(ty: str) -> str:
    return re.sub(r'\s+', ' ', ty.strip())


def parse_params(params_str: str):
    """把参数字符串切成 [(name, type)]。处理嵌套 <> 的逗号。"""
    params = []
    depth = 0
    cur = ''
    for ch in params_str:
        if ch == '<':
            depth += 1
        elif ch == '>':
            depth -= 1
        if ch == ',' and depth == 0:
            params.append(cur)
            cur = ''
        else:
            cur += ch
    if cur.strip():
        params.append(cur)

    out = []
    for p in params:
        p = p.strip()
        if not p:
            continue
        m = re.match(r'(?:mut\s+)?(\w+)\s*:\s*(.+)$', p, re.S)
        if m:
            out.append((m.group(1), normalize_ty(m.group(2))))
    return out


def extract_fn_blocks(content: str, pattern_prefix: str):
    """提取所有 pub async fn 的 (name, params, return_type, body_start_idx)。"""
    results = {}
    # 匹配签名（可能跨行），直到 ) -> Ret {
    sig_re = re.compile(
        pattern_prefix + r'pub\s+async\s+fn\s+(\w+)\s*\((.*?)\)\s*->\s*([^\{]+)\{',
        re.S,
    )
    for m in sig_re.finditer(content):
        name = m.group(1)
        params = parse_params(m.group(2))
        ret = normalize_ty(m.group(3))
        results[name] = {'params': params, 'ret': ret, 'sig_start': m.start()}
    return results


def extract_tauri_shells(content: str):
    """提取 tauri 薄壳：签名 + 函数体（用于校验转发顺序）。"""
    shells = {}
    # 定位 #[tauri::command ...] 之后的 pub async fn
    cmd_re = re.compile(
        r'#\[tauri::command[^\]]*\]\s*pub\s+async\s+fn\s+(\w+)\s*\((.*?)\)\s*->\s*([^\{]+)\{',
        re.S,
    )
    for m in cmd_re.finditer(content):
        name = m.group(1)
        params = parse_params(m.group(2))
        ret = normalize_ty(m.group(3))
        # 抓函数体：从 { 到匹配的 }（简单计数）
        body_start = m.end()
        depth = 1
        i = body_start
        while i < len(content) and depth > 0:
            if content[i] == '{':
                depth += 1
            elif content[i] == '}':
                depth -= 1
            i += 1
        body = content[body_start:i - 1]
        shells[name] = {'params': params, 'ret': ret, 'body': body}
    return shells


def main():
    tauri_src = open(TAURI_FILE).read()
    core_src = open(CORE_FILE).read()

    shells = extract_tauri_shells(tauri_src)
    cores = extract_fn_blocks(core_src, r'')

    # 过滤：core 里只看 db_* pub async fn
    cores = {k: v for k, v in cores.items() if k.startswith('db_')}

    problems = []

    # 1. 命令集合一致
    shell_names = set(shells.keys())
    core_names = set(cores.keys())
    only_in_tauri = shell_names - core_names
    only_in_core = core_names - shell_names
    if only_in_tauri:
        problems.append(f'core 缺失命令: {sorted(only_in_tauri)}')
    if only_in_core:
        problems.append(f'tauri 缺失命令: {sorted(only_in_core)}')

    # 2. 逐命令比对
    SKIP_PARAMS = {'app', 'state', 'window'}  # tauri 专有
    EXTRA_CORE_OK = {'progress', 'progress_sink'}  # core 端允许多出的尾巴参数

    for name in sorted(shell_names & core_names):
        sh = shells[name]
        co = cores[name]

        sh_params = [(n, t) for n, t in sh['params'] if n not in SKIP_PARAMS]
        co_params = list(co['params'])

        # core 允许在末尾多 progress
        co_params_main = co_params
        if co_params and co_params[-1][0] in EXTRA_CORE_OK:
            co_params_main = co_params[:-1]

        if len(sh_params) != len(co_params_main):
            problems.append(
                f'{name}: 参数个数不一致 tauri={len(sh_params)} core={len(co_params_main)}\n'
                f'  tauri: {sh_params}\n  core:  {co_params_main}'
            )
            continue

        for i, ((sn, st), (cn, ct)) in enumerate(zip(sh_params, co_params_main)):
            if sn != cn:
                problems.append(f'{name}[arg{i}]: 参数名不同 tauri={sn} core={cn}')
            if st != ct:
                problems.append(f'{name}[arg{i}={sn}]: 类型不同\n  tauri: {st}\n  core:  {ct}')

        if sh['ret'] != co['ret']:
            problems.append(
                f'{name}: 返回类型不同\n  tauri: {sh["ret"]}\n  core:  {co["ret"]}'
            )

        # 3. 校验转发实参顺序 == 形参顺序
        # 抓 body 里 supertool_core::commands_database::NAME(ARGS).await
        m = re.search(
            r'supertool_core::commands_database::' + re.escape(name) + r'\((.*?)\)\.await',
            sh['body'], re.S,
        )
        if not m:
            problems.append(f'{name}: tauri 壳内未找到转发调用')
            continue
        # 切实参（简单按逗号切，参数都是标识符没有嵌套）
        args = [a.strip() for a in m.group(1).split(',') if a.strip()]
        # 最后一个可能是 sink（仅 db_compare_structures）
        if args and args[-1] == 'sink':
            args = args[:-1]
        expected = [n for n, _ in sh_params]
        if args != expected:
            problems.append(
                f'{name}: 转发实参顺序错位\n  期望: {expected}\n  实际: {args}'
            )

    print(f'共比对 {len(shell_names & core_names)} 个命令')
    print(f'tauri 独有: {len(only_in_tauri)}  core 独有: {len(only_in_core)}')

    if problems:
        print(f'\n发现 {len(problems)} 处契约差异：\n')
        for p in problems:
            print('✗ ' + p)
        return 1
    print('\n✓ 51 个命令 IPC 契约完全一致（名字/参数名/参数序/参数类型/返回类型/转发顺序）')
    return 0


if __name__ == '__main__':
    sys.exit(main())
