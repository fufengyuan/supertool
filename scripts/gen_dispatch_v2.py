#!/usr/bin/env python3
"""从 tauri/src/commands/ 解析函数体，生成 webserver 的 dispatch_generated.rs。

只处理「纯直通」命令：函数体（去掉 log/emit 行后）恰好是单个 core 调用，
且所有实参都是简单标识符（p / &p / p.clone()）、形参类型都在基础映射表内。
复杂命令（json! 组参、db_pool、es_client、多语句）一律跳过，留给手写 dispatch.rs。

用法：python3 scripts/gen_dispatch_v2.py
产物：webserver/src/dispatch_generated.rs
"""

import os
import re

COMMANDS_DIR = 'tauri/src/commands'
OUTPUT = 'webserver/src/dispatch_generated.rs'
HANDWRITTEN = 'webserver/src/dispatch.rs'

# 完全无法在 Web 端工作的模块（依赖原生窗口/mDNS/WS 流）
SKIP_MODULES = {
    'floating_todo', 'cli_install', 'image', 'lan', 'terminal',
}

# 形参类型 → (提取器代码模板, 是否可直接传)
# 模板里 {p}=变量名 {k}=JSON key
TYPE_MAP = {
    'String': ('let {p} = arg_str(&args, "{k}")?;', 'String'),
    'Option<String>': ('let {p} = arg_str_opt(&args, "{k}");', 'Option<String>'),
    'i64': ('let {p} = arg_i64(&args, "{k}");', 'i64'),
    'Option<i64>': ('let {p} = args.get("{k}").and_then(|v| v.as_i64());', 'Option<i64>'),
    'u64': ('let {p} = args.get("{k}").and_then(|v| v.as_u64()).unwrap_or(0);', 'u64'),
    'Option<u64>': ('let {p} = args.get("{k}").and_then(|v| v.as_u64());', 'Option<u64>'),
    'u32': ('let {p} = args.get("{k}").and_then(|v| v.as_u64()).unwrap_or(0) as u32;', 'u32'),
    'usize': ('let {p} = args.get("{k}").and_then(|v| v.as_u64()).unwrap_or(0) as usize;', 'usize'),
    'Option<usize>': ('let {p} = args.get("{k}").and_then(|v| v.as_u64()).map(|v| v as usize);', 'Option<usize>'),
    'i32': ('let {p} = args.get("{k}").and_then(|v| v.as_i64()).unwrap_or(0) as i32;', 'i32'),
    'bool': ('let {p} = arg_bool(&args, "{k}");', 'bool'),
    'Option<bool>': ('let {p} = args.get("{k}").and_then(|v| v.as_bool());', 'Option<bool>'),
    'f64': ('let {p} = args.get("{k}").and_then(|v| v.as_f64()).unwrap_or(0.0);', 'f64'),
    'serde_json::Value': ('let {p} = arg_value(&args, "{k}");', 'Value'),
    'Option<serde_json::Value>': ('let {p} = args.get("{k}").cloned();', 'Option<Value>'),
    'Vec<String>': ('let {p}: Vec<String> = from_args_or_default(&args, "{k}");', 'Vec<String>'),
    'Vec<serde_json::Value>': ('let {p}: Vec<Value> = from_args_or_default(&args, "{k}");', 'Vec<Value>'),
    'Option<Vec<String>>': ('let {p}: Option<Vec<String>> = from_args_or_none(&args, "{k}");', 'Option<Vec<String>>'),
}

FN_RE = re.compile(
    r'#\[tauri::command[^\]]*\]\s*pub async fn (\w+)\s*\(([^)]*)\)\s*->\s*[^{]+\{',
    re.S)


def snake_to_camel(s: str) -> str:
    parts = s.split('_')
    return parts[0] + ''.join(p.capitalize() for p in parts[1:])


def strip_comments_and_logs(body: str) -> str:
    """移除 log 宏调用、emit 调用、注释行，返回剩余语句列表。"""
    # 移除 log::xxx!(...); 与 let _ = app.emit(...) 行（可能多行，简单按顶层语句切）
    lines = []
    depth = 0
    buf = ''
    for ch in body:
        buf += ch
        if ch in '({[':
            depth += 1
        elif ch in ')}]':
            depth -= 1
        elif ch == ';' and depth == 0:
            lines.append(buf)
            buf = ''
    if buf.strip():
        lines.append(buf)
    kept = []
    for stmt in lines:
        s = stmt.strip()
        if not s or s == '}':
            continue
        s_no_comment = re.sub(r'//[^\n]*', '', s).strip()
        if not s_no_comment:
            continue
        if s_no_comment.startswith('log::'):
            continue
        if s_no_comment.startswith('let _ = app.emit'):
            continue
        if s_no_comment.startswith('let _ = window.emit'):
            continue
        if s_no_comment.startswith('#['):
            continue
        kept.append(s_no_comment)
    # 去掉最后的收尾 }
    return kept


CORE_CALL_RE = re.compile(r'^(?:&mut )?core\s*\.\s*(\w+)\s*\((.*)\)(\?)?$', re.S)
# rustfmt 换行风格：core 与 .method 之间、) 与 .await 之间可能隔着换行缩进，匹配前先归一化
DOT_WS_RE = re.compile(r'\s*\.\s*')


def split_args(arg_str: str):
    """按顶层逗号切分实参/形参（<> 泛型尖括号也计入深度）。"""
    args, depth, buf = [], 0, ''
    prev = ''
    for ch in arg_str:
        if ch in '([{<':
            # `<` 只在泛型语境计数：前面是标识符字符或 > （嵌套闭合）
            if ch == '<':
                if not (prev.isalnum() or prev in '_>'):
                    buf += ch
                    prev = ch
                    continue
            depth += 1
        elif ch in ')]}>':
            depth -= 1
        if ch == ',' and depth == 0:
            args.append(buf.strip())
            buf = ''
        else:
            buf += ch
        prev = ch
    if buf.strip():
        args.append(buf.strip())
    return args


JSON_LET_HEAD_RE = re.compile(r'^let\s+(\w+)\s*=\s*(?:serde_json::)?json!\s*\(\s*\{(.*)\}\s*\)\s*$', re.S)
JSON_LET_BRACE_RE = re.compile(r'^let\s+(\w+)\s*=\s*(?:serde_json::)?json!\s*\{(.*)\}\s*$', re.S)


def parse_json_let(s2: str):
    """匹配 `let var = json!({...});` 或 `let var = json!{...};`，返回 (var, obj_body) 或 None。允许尾逗号。"""
    m = JSON_LET_HEAD_RE.match(s2) or JSON_LET_BRACE_RE.match(s2)
    if not m:
        return None
    var, obj_body = m.group(1), m.group(2)
    obj_body = obj_body.rstrip().rstrip(',').rstrip()
    return var, obj_body
# json! 值表达式白名单：标识符 / 标识符方法链 / 字面量
VALUE_EXPR_RE = re.compile(r'''^(?:"[^"]*"|-?\d+(?:\.\d+)?|true|false|null|Value::Null|'''
                           r'''\w+(?:\.(?:unwrap_or_default|unwrap_or|clone|to_string|as_str|unwrap)\b[^,]*)?)$''', re.S)
IDENT_RE = re.compile(r'\b(\w+)\b')


def collect_refs(expr: str, known_params: set):
    """返回表达式中引用的标识符集合；出现可疑标识符（非方法名、非已知参数/关键字）返回 None。"""
    # 去掉方法链后缀里紧跟 '.' 的词（方法名）和字符串字面量
    stripped = re.sub(r'\.\w+', '', expr)          # 方法名（.unwrap_or_default 等）
    stripped = re.sub(r'"[^"]*"', '', stripped)     # 字符串
    refs = set()
    for tok in IDENT_RE.findall(stripped):
        if tok in ('Some', 'None', 'Ok', 'Err', 'serde_json', 'json', 'Value', 'to_value'):
            continue
        if tok in known_params:
            refs.add(tok)
        else:
            return None  # 引用了未知标识符，保守跳过
    return refs


def analyze_fn(fn_name, params_raw, body):
    """返回生成的 match 臂行列表，或 None（跳过）。"""
    # 1. 解析形参
    params = {}  # name -> type
    for p in split_args(params_raw):
        p = p.strip()
        if not p:
            continue
        m = re.match(r'^(?:mut\s+)?(\w+)\s*:\s*(.+)$', p, re.S)
        if not p or not m:
            return None
        pname, ptype = m.group(1), m.group(2).strip()
        if 'State<' in ptype or 'AppHandle' in ptype or ptype.startswith('Window') or 'Window<' in ptype:
            continue
        params[pname] = ptype

    # 2. 语句序列分类：至多一条 json! 组参 + 恰好一条 core 调用
    stmts = strip_comments_and_logs(body)
    core_stmts = []
    json_lets = []   # (var, verbatim_stmt, refs)
    for s in stmts:
        s2 = s.rstrip(';').strip()
        if s2.startswith('Ok('):
            continue
        # rustfmt 换行风格（core\n .method(...)\n .await）归一化后再匹配 core 调用
        s2n = DOT_WS_RE.sub('.', s2)
        m = re.match(r'^(?:let (?:mut )?\w+ = )?((?:&mut )?core\s*\.\s*\w+\(.*\)(?:\.await)?(?:\?)?)$', s2n, re.S)
        if m:
            core_stmts.append(m.group(1))
            continue
        jl = parse_json_let(s2)
        if jl:
            var, obj_body = jl
            # 校验每个键值对
            refs = set()
            ok = True
            for kv in split_args(obj_body):
                if ':' not in kv:
                    if kv.strip():
                        ok = False
                        break
                    continue
                key_part, _, val_expr = kv.partition(':')
                if not re.match(r'^\s*"[^"]+"\s*$', key_part):
                    ok = False
                    break
                val_expr = val_expr.strip()
                if not VALUE_EXPR_RE.match(val_expr):
                    ok = False
                    break
                r = collect_refs(val_expr, set(params.keys()))
                if r is None:
                    ok = False
                    break
                refs |= r
            if not ok:
                return None
            json_lets.append((var, s2, refs))
            continue
        return None  # 其它任何语句 → 跳过
    if len(core_stmts) != 1:
        return None
    call = core_stmts[0]
    call = re.sub(r'\?$', '', call).strip()
    call = re.sub(r'\.await$', '', call).strip()
    m = CORE_CALL_RE.match(call)
    if not m:
        return None
    core_fn, raw_args = m.group(1), m.group(2)
    call_args = split_args(raw_args)

    json_vars = {v for v, _, _ in json_lets}
    json_refs = set().union(*[r for _, _, r in json_lets]) if json_lets else set()

    # 3. core 实参：标识符（可选 &/.clone()），须在 参数 ∪ json_vars 中
    resolved_refs = set()
    for a in call_args:
        a = a.strip()
        if a.startswith('&'):
            a = a[1:].strip()
        if a.endswith('.clone()'):
            a = a[:-len('.clone()')].strip()
        if not re.match(r'^\w+$', a):
            return None
        if a in json_vars:
            continue
        if a in params:
            resolved_refs.add(a)
        else:
            return None

    referenced = resolved_refs | json_refs
    # 4. 被引用的形参类型必须在 TYPE_MAP
    for pname in referenced:
        if params[pname] not in TYPE_MAP:
            return None
    # 未被引用的形参不提取（避免 unused 警告）

    # 5. 生成 match 臂
    lines = [f'        "{fn_name}" => {{']
    for pname, ptype in params.items():
        if pname not in referenced:
            continue
        tpl, _ = TYPE_MAP[ptype]
        key = snake_to_camel(pname)
        lines.append('            ' + tpl.format(p=pname, k=key))
    for var, stmt, _refs in json_lets:
        # 组参语句原样复制（语义与桌面端一致）
        lines.append('            ' + stmt + ';')
    # core 调用原样参数文本，仅替换前缀
    args_text = ', '.join(call_args)
    lines.append(f'            serde_json::to_value(state.core.{core_fn}({args_text}).await?).map_err(|e| e.to_string())')
    lines.append('        },')
    return lines


def main():
    # 已有手写命令，避免重复
    existing = set()
    if os.path.exists(HANDWRITTEN):
        with open(HANDWRITTEN) as f:
            existing = set(re.findall(r'^\s+"(\w+)"\s*(?:=>|=\>)', f.read(), re.M))

    arms = []
    stats = {'generated': 0, 'skipped_dup': 0, 'skipped_complex': 0, 'skipped_module': 0}
    skipped_detail = {}
    seen_names = set()

    for fname in sorted(os.listdir(COMMANDS_DIR)):
        if not fname.endswith('.rs') or fname == 'mod.rs':
            continue
        module = fname[:-3]
        with open(os.path.join(COMMANDS_DIR, fname)) as f:
            content = f.read()
        for m in FN_RE.finditer(content):
            fn_name = m.group(1)
            params_raw = m.group(2)
            # 函数体大括号匹配
            start = m.end() - 1
            depth, i = 0, start
            while i < len(content):
                if content[i] == '{':
                    depth += 1
                elif content[i] == '}':
                    depth -= 1
                    if depth == 0:
                        break
                i += 1
            body = content[start + 1:i]

            if fn_name in existing or fn_name in seen_names:
                stats['skipped_dup'] += 1
                continue
            if module in SKIP_MODULES:
                stats['skipped_module'] += 1
                continue
            result = analyze_fn(fn_name, params_raw, body)
            if result is None:
                stats['skipped_complex'] += 1
                skipped_detail.setdefault(module, []).append(fn_name)
                continue
            seen_names.add(fn_name)
            stats['generated'] += 1
            arms.append(f'        // ===== {module} :: {fn_name} =====')
            arms.extend(result)

    header = '''//! 自动生成的命令分发（纯直通命令）
//!
//! 由 scripts/gen_dispatch_v2.py 从 tauri/src/commands/ 解析生成。
//! 只收录「函数体恰好是单个 core 方法调用」的直通命令；
//! 复杂命令（组参/多步/依赖 AppHandle 事件）留在手写 dispatch.rs 或标记未实现。
//! 请勿手动编辑本文件，重新生成即可覆盖。

use serde_json::{json, Value};

use crate::{auth::CurrentUser, state::AppState};

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string()).ok_or_else(|| format!("missing param: {}", key))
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

/// 尝试分发已生成的直通命令；未命中返回 None（由手写 dispatch 继续处理）
pub async fn dispatch_generated(
    state: &AppState,
    _user: &CurrentUser,
    cmd: &str,
    args: Value,
) -> Option<Result<Value, String>> {
    // 哨兵错误：未命中该表（业务错误不会恰好等于此串）
    const NOT_FOUND: &str = "__gen_dispatch_not_found__";
    let result: Result<Value, String> = async {
        match cmd {
'''
    footer = '''
            _ => return Err(NOT_FOUND.into()),
        }
    }.await;
    match result {
        Err(e) if e == NOT_FOUND => None,
        other => Some(other),
    }
}
'''
    with open(OUTPUT, 'w') as f:
        f.write(header + '\n'.join(arms) + footer)

    print(f"生成直通命令: {stats['generated']}")
    print(f"跳过（与手写重复）: {stats['skipped_dup']}")
    print(f"跳过（GUI 专用模块）: {stats['skipped_module']}")
    print(f"跳过（复杂逻辑）: {stats['skipped_complex']}")
    print()
    print("复杂命令清单（按模块）:")
    for mod, fns in sorted(skipped_detail.items()):
        print(f"  {mod} ({len(fns)}): {', '.join(fns)}")


if __name__ == '__main__':
    main()
