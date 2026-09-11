#!/usr/bin/env python3
"""逐字移植生成器：把 tauri command 的函数体原样搬到 webserver dispatch。

策略（保证「与桌面端一致、不缩水」）：
- 不重新翻译逻辑，只把 `core.` 重写为 `state.core.`、绑定入参（同 tauri 形参名，
  从 camelCase args 取值），函数体其余语句逐字复制。
- 只收录「安全可逐字搬」的命令：
  * 返回类型必须是 Result<serde_json::Value,String> / Result<Value,...>（其它跳过，交手写/下沉）
  * 形参类型全在 TYPE_MAP（含 State/AppHandle/Window 之外的业务参数）
  * 函数体不含 tauri 私有符号：app / AppHandle / .emit( / Window / crate:: / 本地静态池
    （database/es 的 ES_POOL、logs 的 ACTIVE_STREAMS、cicd 的 DEPLOY_QUEUES 等 → 整命令跳过）
- 产物 dispatch_verbatim.rs，编译期若仍引用了漏判的私有符号会直接报错，据此再收紧。

用法：python3 scripts/gen_verbatim.py
产物：webserver/src/dispatch_verbatim.rs
"""

import os
import re

COMMANDS_DIR = "tauri/src/commands"
OUTPUT = "webserver/src/dispatch_verbatim.rs"
HANDWRITTEN = "webserver/src/dispatch.rs"

# 本轮逐字移植的模块：纯 core 直调、无 tauri 私有池/流式 emit。
# database/es（依赖 tauri 侧 ES_POOL/REDIS 池，需先搬池）、logs 流式（需 WS）后续单独处理。
PORT_MODULES = {
    "nginx", "git", "servers", "ssh",
}

# 业务参数被判定「不能逐字搬」的信号：引用了 tauri 私有符号 / 流式 emit / 本地池
BANNED_IN_BODY = [
    r"\bapp\b", r"AppHandle", r"\.emit\(", r"\bwindow\b", r"\bWindow\b",
    r"crate::", r"ES_POOL", r"ACTIVE_STREAMS", r"REDIS_CONFIGS",
    r"REDIS_DB_CONNS", r"CONNECTION_POOL", r"CANCELLED_DEPLOYS",
    r"DEPLOY_QUEUES", r"find_git", r"Command::new",
    r"\bget_es\b", r"stop_stream_by_id", r"\bconnect_es\b",
]

# 形参类型 → 提取器（{p}=Rust 变量名 {k}=JSON key）。与 v2 保持一致。
TYPE_MAP = {
    "String": 'let {p} = arg_str(&args, "{k}")?;',
    "Option<String>": 'let {p} = arg_str_opt(&args, "{k}");',
    "i64": 'let {p} = arg_i64(&args, "{k}");',
    "Option<i64>": 'let {p} = args.get("{k}").and_then(|v| v.as_i64());',
    "u64": 'let {p} = args.get("{k}").and_then(|v| v.as_u64()).unwrap_or(0);',
    "Option<u64>": 'let {p} = args.get("{k}").and_then(|v| v.as_u64());',
    "u32": 'let {p} = args.get("{k}").and_then(|v| v.as_u64()).unwrap_or(0) as u32;',
    "usize": 'let {p} = args.get("{k}").and_then(|v| v.as_u64()).unwrap_or(0) as usize;',
    "Option<usize>": 'let {p} = args.get("{k}").and_then(|v| v.as_u64()).map(|v| v as usize);',
    "i32": 'let {p} = args.get("{k}").and_then(|v| v.as_i64()).unwrap_or(0) as i32;',
    "bool": 'let {p} = arg_bool(&args, "{k}");',
    "Option<bool>": 'let {p} = args.get("{k}").and_then(|v| v.as_bool());',
    "f64": 'let {p} = args.get("{k}").and_then(|v| v.as_f64()).unwrap_or(0.0);',
    "serde_json::Value": 'let {p} = arg_value(&args, "{k}");',
    "Value": 'let {p} = arg_value(&args, "{k}");',
    "Option<serde_json::Value>": 'let {p} = args.get("{k}").cloned();',
    "Vec<String>": 'let {p}: Vec<String> = from_args_or_default(&args, "{k}");',
    "Vec<serde_json::Value>": 'let {p}: Vec<Value> = from_args_or_default(&args, "{k}");',
    "Option<Vec<String>>": 'let {p}: Option<Vec<String>> = from_args_or_none(&args, "{k}");',
}

FN_RE = re.compile(
    r'#\[tauri::command([^\]]*)\]\s*pub async fn (\w+)\s*\(([^)]*)\)\s*->\s*([^{;]+?)\s*\{',
    re.S,
)


def snake_to_camel(s):
    parts = s.split("_")
    return parts[0] + "".join(p.capitalize() for p in parts[1:])


def split_top(args_str):
    """按顶层逗号切分（尖括号/圆括号/花括号计深度，字符串字面量跳过）。"""
    out, depth, buf, instr, esc = [], 0, "", False, False
    for ch in args_str:
        if instr:
            buf += ch
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                instr = False
            continue
        if ch == '"':
            instr = True
            buf += ch
            continue
        if ch in "([{<":
            depth += 1
        elif ch in ")]}>":
            depth -= 1
        if ch == "," and depth == 0:
            out.append(buf.strip())
            buf = ""
        else:
            buf += ch
    if buf.strip():
        out.append(buf.strip())
    return out


def extract_body(content, brace_start):
    depth, i = 0, brace_start
    while i < len(content):
        if content[i] == "{":
            depth += 1
        elif content[i] == "}":
            depth -= 1
            if depth == 0:
                return content[brace_start : i + 1], i + 1
        i += 1
    return None, len(content)


def is_value_return(ret_type):
    rt = ret_type.replace(" ", "")
    return rt.startswith("Result<serde_json::Value,") or rt.startswith("Result<Value,")


def strip_log_stmts(body):
    """删除函数体内所有顶层 log::xxx!(...) ; 语句（纯日志，语义无关）。按括号配平切句。"""
    out, i, n = [], 0, len(body)
    scanner = re.compile(r"[ \t]*log::\w+!")
    while i < n:
        m = scanner.search(body, i)
        if not m:
            out.append(body[i:])
            break
        out.append(body[i:m.start()])
        j = m.end()
        while j < n and body[j] != "(":
            j += 1
        depth = 0
        while j < n:
            if body[j] == "(":
                depth += 1
            elif body[j] == ")":
                depth -= 1
                if depth == 0:
                    j += 1
                    break
            j += 1
        while j < n and body[j] in " ;\n\t\r":
            j += 1
        i = j
    return "".join(out)


def port_command(fn_name, params_raw, body):
    """返回 (match臂行列表) 或 None（跳过）。"""
    params = []  # (name, type) 业务参数
    for p in split_top(params_raw):
        if not p:
            continue
        m = re.match(r"^(?:mut\s+)?(\w+)\s*:\s*(.+)$", p, re.S)
        if not m:
            return None
        name, typ = m.group(1), m.group(2).strip()
        if "State<" in typ or "AppHandle" in typ or typ.startswith("Window") or "Window<" in typ:
            continue
        # 下划线前缀（_comment）也当业务参数，但要绑到它
        params.append((name, typ))

    # 每个业务参数类型都必须在 TYPE_MAP
    for name, typ in params:
        if typ not in TYPE_MAP:
            return None

    # 函数体不得引用 tauri 私有符号
    for pat in BANNED_IN_BODY:
        if re.search(pat, body):
            return None
    # 多行换行方法链（core\n    .method(...)）：core 后无点号，重写覆盖不到 → 跳过
    if re.search(r"\bcore\s*\n\s*\.", body):
        return None

    lines = [f'        "{fn_name}" => {{']
    for name, typ in params:
        key = snake_to_camel(name.lstrip("_"))
        lines.append("            " + TYPE_MAP[typ].format(p=name, k=key))
    # 函数体逐字复制（去掉最外层大括号），剥离 log 宏、core. → state.core.
    inner = strip_log_stmts(body).strip()
    if "json!" in inner and "serde_json::json!" not in inner:
        return None  # 宏作用域问题，保守跳过（占比小）
    if inner.startswith("{"):
        inner = inner[1:]
    if inner.endswith("}"):
        inner = inner[:-1]
    inner = re.sub(r"(?<!\w)core\.", "state.core.", inner)
    # 重新缩进：原 body 每行 4 空格基准，放到 match 臂内需 8 空格
    reindented = []
    for ln in inner.split("\n"):
        if ln.strip() == "":
            reindented.append("")
        else:
            reindented.append("    " + ln)
    lines.extend(reindented)
    lines.append("        },")
    return lines


def main():
    existing = set()
    if os.path.exists(HANDWRITTEN):
        existing = set(
            re.findall(r'^\s+"(\w+)"\s*=>', open(HANDWRITTEN).read(), re.M)
        )
    # 也不与 dispatch_generated 冲突
    gen = "webserver/src/dispatch_generated.rs"
    if os.path.exists(gen):
        existing |= set(re.findall(r'"(\w+)"\s*=>', open(gen).read()))

    arms = []
    stats = {"ported": 0, "skip_dup": 0, "skip_banned": 0, "skip_type": 0, "skip_ret": 0}
    seen = set()
    skip_detail = {}

    for fname in sorted(os.listdir(COMMANDS_DIR)):
        if not fname.endswith(".rs") or fname == "mod.rs":
            continue
        module = fname[:-3]
        if module not in PORT_MODULES:
            continue
        content = open(os.path.join(COMMANDS_DIR, fname)).read()
        for m in FN_RE.finditer(content):
            fn_name = m.group(2)
            params_raw = m.group(3)
            ret_type = m.group(4)
            body, _ = extract_body(content, m.end() - 1)
            if body is None:
                continue
            if fn_name in existing or fn_name in seen:
                stats["skip_dup"] += 1
                continue
            if not is_value_return(ret_type):
                stats["skip_ret"] += 1
                skip_detail.setdefault(module, []).append(f"{fn_name}(返回非Value)")
                continue
            result = port_command(fn_name, params_raw, body)
            if result is None:
                # 区分是 banned 还是 type 原因（粗略）
                if any(re.search(p, body) for p in BANNED_IN_BODY):
                    stats["skip_banned"] += 1
                    skip_detail.setdefault(module, []).append(f"{fn_name}(私有符号)")
                else:
                    stats["skip_type"] += 1
                    skip_detail.setdefault(module, []).append(f"{fn_name}(参数类型)")
                continue
            seen.add(fn_name)
            stats["ported"] += 1
            arms.append(f"        // ===== {module} :: {fn_name} =====")
            arms.extend(result)

    header = '''//! 自动生成的逐字移植命令分发
//!
//! 由 scripts/gen_verbatim.py 从 tauri/src/commands/ 生成：函数体逐字复制、
//! 仅把 `core.` 重写为 `state.core.`、业务参数从 args 绑定。语义与桌面端一致。
//! 只收录「返回值是 Value、参数类型已知、函数体不引用 tauri 私有符号」的命令。
//! 请勿手动编辑本文件，重跑生成即可覆盖。

use serde_json::Value;

use crate::{auth::CurrentUser, state::AppState};

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
        .ok_or_else(|| format!("missing param: {}", key))
}
fn arg_str_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}
fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}
fn arg_i64(args: &Value, key: &str) -> i64 {
    args.get(key).and_then(|v| v.as_i64()).unwrap_or(0)
}
fn arg_value(args: &Value, key: &str) -> Value {
    args.get(key).cloned().unwrap_or(Value::Null)
}
fn from_args_or_default<T: serde::de::DeserializeOwned + Default>(args: &Value, key: &str) -> T {
    args.get(key).cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}
fn from_args_or_none<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Option<T> {
    args.get(key).cloned().and_then(|v| serde_json::from_value(v).ok())
}

/// 逐字移植命令分发；未命中返回 None（回落到 generated / 手写表）
pub async fn dispatch_verbatim(
    state: &AppState,
    _user: &CurrentUser,
    cmd: &str,
    args: Value,
) -> Option<Result<Value, String>> {
    const NOT_FOUND: &str = "__gen_verbatim_not_found__";
    let result: Result<Value, String> = async {
        match cmd {
'''
    footer = '''
            _ => return Err(NOT_FOUND.into()),
        }
    }
    .await;
    match result {
        Err(e) if e == NOT_FOUND => None,
        other => Some(other),
    }
}
'''
    with open(OUTPUT, "w") as f:
        f.write(header + "\n".join(arms) + footer)

    print("逐字移植命令:", stats["ported"])
    print("跳过(与已有重复):", stats["skip_dup"])
    print("跳过(返回非Value):", stats["skip_ret"])
    print("跳过(引用私有符号):", stats["skip_banned"])
    print("跳过(参数类型未知):", stats["skip_type"])
    print()
    for mod, items in sorted(skip_detail.items()):
        print(f"  {mod} ({len(items)}): {', '.join(items)}")


if __name__ == "__main__":
    main()
