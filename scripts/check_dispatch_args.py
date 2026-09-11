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
            for p in m.group(2).split(','):
                p = p.strip()
                if not p or 'State<' in p or 'AppHandle' in p or 'Window' in p:
                    continue
                mm = re.match(r'(?:mut\s+)?(\w+)\s*:', p)
                if mm:
                    params.append(camel(mm.group(1)))
            sig[fn] = params
    return sig


def extract_arm_bodies(text: str):
    """从 dispatch 文本提取 (命令名, 该臂 body 文本)。用 `=> {` 定位起点，到下一个 `"xxx" =>` 前。"""
    arms = []
    matches = list(re.finditer(r'"(\w+)" =>', text))
    for i, m in enumerate(matches):
        start = m.end()
        end = matches[i + 1].start() if i + 1 < len(matches) else len(text)
        arms.append((m.group(1), text[start:end]))
    return arms


def main():
    sig = collect_tauri_signatures()
    problems = 0
    for path in DISPATCH_FILES:
        if not os.path.exists(path):
            continue
        text = open(path).read()
        for fn, body in extract_arm_bodies(text):
            keys = re.findall(r'arg_(?:str|str_opt|bool|i64|value)\(&args,\s*"(\w+)"', body)
            keys += re.findall(r'args\.get\("(\w+)"', body)
            keys += re.findall(r'from_args_or_(?:default|none)\(&args,\s*"(\w+)"', body)
            if fn not in sig:
                continue  # 非 tauri 命令（web_set_public 等特判）
            missing = sorted({k for k in keys if k not in sig[fn]})
            if missing:
                problems += 1
                print(f"⚠️ {fn}: dispatch 用了 key {missing}，但 tauri 签名参数为 {sig[fn]}")
    if problems == 0:
        print("✓ 所有 dispatch 取参 key 与 tauri 命令签名一致")
        return 0
    print(f"\n共 {problems} 处参数名不一致（Web 模式会静默丢参）")
    return 1


if __name__ == '__main__':
    sys.exit(main())
