#!/usr/bin/env python3
"""交叉校验 webserver dispatch 取参 key 与 tauri 命令签名一致性。

背景：前端复用同一套 tauri-api.ts，invoke 的 args key 等于 tauri 命令
签名参数名的 camelCase。dispatch 里 arg_xxx(&args, "key") / args.get("key")
用了签名中不存在的 key，会在 Web 模式下静默读成 Null（更新丢字段/查询退化）。

用法：python3 scripts/check_dispatch_args.py
退出码：0=全部一致，1=发现异常
"""

import os
import re
import sys

COMMANDS_DIR = 'tauri/src/commands'
DISPATCH_FILES = [
    'webserver/src/dispatch.rs',
    'webserver/src/dispatch_generated.rs',
    'webserver/src/dispatch_verbatim.rs',
]


def camel(s: str) -> str:
    return re.sub(r'_(\w)', lambda m: m.group(1).upper(), s)


def collect_tauri_signatures():
    sig = {}
    for fname in sorted(os.listdir(COMMANDS_DIR)):
        if not fname.endswith('.rs') or fname == 'mod.rs':
            continue
        content = open(os.path.join(COMMANDS_DIR, fname)).read()
        for m in re.finditer(
            r'#\[tauri::command[^\]]*\]\s*pub async fn (\w+)\s*\(([^)]*)\)', content, re.S
        ):
            fn = m.group(1)
            params = []
            for p in split_top(m.group(2)):
                p = p.strip()
                if not p or 'State<' in p or 'AppHandle' in p or 'Window' in p:
                    continue
                mm = re.match(r'(?:mut\s+)?(\w+)\s*:', p)
                if mm:
                    params.append(camel(mm.group(1)))
            sig[fn] = params
    return sig


def split_top(args_str):
    """按顶层逗号切分（<>{}/[] 计深度，字符串跳过），避免泛型 `State<'_, supertool_core::..>` 被切开。"""
    out, depth, buf, instr, esc = [], 0, "", False, False
    for ch in args_str:
        if instr:
            buf += ch
            if esc:
                esc = False
            elif ch == '\\':
                esc = True
            elif ch == '"':
                instr = False
            continue
        if ch == '"':
            instr = True
            buf += ch
            continue
        if ch in '([{<':
            depth += 1
        elif ch in ')]}>':
            depth -= 1
        if ch == ',' and depth == 0:
            out.append(buf.strip())
            buf = ''
        else:
            buf += ch
    if buf.strip():
        out.append(buf.strip())
    return out


def extract_arm_bodies(text: str):
    """从 dispatch 文本提取 (命令名, 该臂 body 文本)。用 `=> {` 定位起点，到下一个 `"xxx" =>` 前。"""
    arms = []
    matches = list(re.finditer(r'"(\w+)" =>', text))
    for i, m in enumerate(matches):
        start = m.end()
        end = matches[i + 1].start() if i + 1 < len(matches) else len(text)
        arms.append((m.group(1), text[start:end]))
    return arms


def collect_core_signatures():
    """从 core/src/commands_*.rs 收集已下沉命令的「Web 端契约」签名。
    Web 端调的是 core 函数而非 tauri 壳（tauri 壳可能带 AppHandle/对话框等 GUI 差异），
    所以对 core 直调命令以 core 签名为准。跳过 sink/core 引用参数。"""
    sig = {}
    for fname in sorted(os.listdir('core/src')):
        if not fname.startswith('commands_') or not fname.endswith('.rs'):
            continue
        content = open(os.path.join('core/src', fname)).read()
        for m in re.finditer(
            r'pub async fn (\w+)\s*\(([^)]*)\)', content, re.S
        ):
            fn = m.group(1)
            if fn.endswith('_core'):
                fn = fn[:-5]  # deploy_core → deploy
            params = []
            for p in split_top(m.group(2)):
                p = p.strip()
                if not p:
                    continue
                if 'CoreService' in p or 'Sink' in p:
                    continue
                mm = re.match(r'(?:mut\s+)?(\w+)\s*:', p)
                if mm:
                    params.append(camel(mm.group(1)))
            sig[fn] = params
    return sig


def main():
    sig = collect_tauri_signatures()
    core_sig = collect_core_signatures()
    problems = 0
    for path in DISPATCH_FILES:
        if not os.path.exists(path):
            continue
        text = open(path).read()
        for fn, body in extract_arm_bodies(text):
            keys = re.findall(r'arg_(?:str|str_opt|bool|i64|value)\(&args,\s*"(\w+)"', body)
            keys += re.findall(r'args\.get\("(\w+)"', body)
            keys += re.findall(r'from_args_or_(?:default|none)\(&args,\s*"(\w+)"', body)
            if fn not in sig and fn not in core_sig:
                continue  # 非 tauri 命令（web_set_public 等特判）
            # 优先 core 签名（Web 契约 = core），其次 tauri 壳签名
            expected = core_sig.get(fn, sig.get(fn, []))
            missing = sorted({k for k in keys if k not in expected})
            if missing:
                problems += 1
                print(f"⚠️ {fn}: dispatch 用了 key {missing}，但契约签名参数为 {expected}")
    if problems == 0:
        print("✓ 所有 dispatch 取参 key 与契约签名一致")
        return 0
    print(f"\n共 {problems} 处参数名不一致（Web 模式会静默丢参）")
    return 1


if __name__ == '__main__':
    sys.exit(main())
