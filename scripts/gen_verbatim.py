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
    "str": 'let {p} = arg_str(&args, "{k}")?;',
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
    "Option<serde_json::Value>": 'let {p}: Option<Value> = args.get("{k}").cloned();',
    "Option<Value>": 'let {p}: Option<Value> = args.get("{k}").cloned();',
    "Vec<String>": 'let {p}: Vec<String> = from_args_or_default(&args, "{k}");',
    "Vec<serde_json::Value>": 'let {p}: Vec<Value> = from_args_or_default(&args, "{k}");',
    "Option<Vec<String>>": 'let {p}: Option<Vec<String>> = from_args_or_none(&args, "{k}");',
    "HashMap<String, String>": 'let {p}: std::collections::HashMap<String, String> = from_args_or_default(&args, "{k}");',
    "DbConnectionConfig": 'let {p}: supertool_core::db_pool::DbConnectionConfig = serde_json::from_value(arg_value(&args, "{k}")).map_err(|e| format!("解析连接配置失败: {{}}", e))?;',
    "supertool_core::db_pool::DbConnectionConfig": 'let {p}: supertool_core::db_pool::DbConnectionConfig = serde_json::from_value(arg_value(&args, "{k}")).map_err(|e| format!("解析连接配置失败: {{}}", e))?;',
}

FN_RE = re.compile(
    r'#\[tauri::command([^\]]*)\]\s*pub async fn (\w+)\s*\(([^)]*)\)\s*->\s*([^{;]+?)\s*\{',
    re.S,
)


def snake_to_camel(s):
    # tauri rename_all="camelCase" 对 `_id`/`_table_name` 这类下划线前缀参数，
    # 产出 `Id`/`TableName`（前缀下划线被吞、首段大写）。复刻该行为。
    had_underscore = s.startswith("_")
    s2 = s.lstrip("_")
    parts = s2.split("_")
    out = parts[0] + "".join(p.capitalize() for p in parts[1:])
    if had_underscore and out:
        out = out[0].upper() + out[1:]
    return out


def emit_binding(param_name, param_type):
    """为形参生成分支里的绑定语句。

    ★ 规则：Rust 形参以 `_` 开头表示**故意不使用**该参数
    （Tauri 命令里常见于"接口要求但实现不读"的历史参数，如
    `sync_nginx_preset_to_servers` 的 `_comment`）。

    原先按类型套模板，对 `String` 会生成
    `let _comment = arg_str(&args, "Comment")?;` ——
    带 `?` 的强制读取。而 `rename_all="camelCase"` 下
    Tauri 实际期望的线上键是 `Comment`（吞掉前导下划线并首段大写），
    可前端 `tauri-api.ts` 发的是 `comment`：

        tauriCall('sync_nginx_preset_to_servers', { presetId, content, comment, confirmed })

    于是 Web 侧**必然**报 `missing param: Comment`，
    整条 nginx 一键同步在浏览器里走不通（2026-10-14 实测）。

    既然这个值实现里根本不用，正确做法就是**不强制要求它**：
    一律用可选读取，同时避免了对大小写约定的猜测。
    （真正的修复不该是"猜对键名"——键名对不上时功能同样静默坏着。）
    """
    if param_name.startswith("_"):
        return 'let {p} = arg_str_opt(&args, "{k}");'.format(
            p=param_name, k=snake_to_camel(param_name)
        )
    tmpl = TYPE_MAP.get(param_type)
    if not tmpl:
        return None
    return tmpl.format(p=param_name, k=snake_to_camel(param_name))


# ====== core 模块直调模式（database 等已下沉 core 的命令）======
# 源文件在 core/src/，函数无 #[tauri::command] 属性、参数无 State/AppHandle。
# 生成 `supertool_core::commands_database::fn_name(args...).await`，不逐字搬函数体。
CORE_MODES = {
    # 模块名（core 文件名去 .rs） -> (core 源路径, core 调用前缀)
    "database": ("core/src/commands_database.rs", "supertool_core::commands_database"),
    "es": ("core/src/commands_es.rs", "supertool_core::commands_es"),
    "cicd": ("core/src/commands_cicd.rs", "supertool_core::commands_cicd"),
    "alert": ("core/src/commands_alert.rs", "supertool_core::commands_alert"),
    "git_sync": ("core/src/commands_git_sync.rs", "supertool_core::commands_git_sync"),
    "data_backup": ("core/src/commands_data_backup.rs", "supertool_core::commands_data_backup"),
    "logs": ("core/src/commands_logs.rs", "supertool_core::commands_logs"),
}

CORE_FN_RE = re.compile(
    r"pub async fn (\w+)\s*\(([^)]*)\)\s*->\s*Result<\s*(.+?),\s*String\s*>\s*\{",
    re.S,
)


def ret_serializable(rt: str) -> bool:
    """判断 core 返回类型能否 serde_json::to_value 序列化。

    采取「非序列化类型黑名单」而非白名单：core 模型（AlertService 等）均
    derive Serialize，逐个枚举不现实；若漏判，serde_json::to_value 的
    `T: Serialize` 约束会在 cargo check 编译期报错兜底，不会带病上线。
    黑名单：EsClient（内含 reqwest::Client，非 Serialize）。
    """
    t = re.sub(r"\s+", "", rt)
    if t in NON_SERIALIZABLE_TYPES:
        return False
    m = re.match(r"^(?:Option|Vec)<(.+)>$", t, re.S)
    if m:
        return ret_serializable(m.group(1))
    return True


# 已知含非 Serialize 字段、不能 to_value 的返回类型
NON_SERIALIZABLE_TYPES = {"EsClient"}


def gen_core_direct(module, src_path, call_prefix, existing, seen):
    """对 core 源文件里的 pub async fn ... -> Result<Value,String> 生成直调臂。

    支持两种 core 函数形态：
    1. 业务参数直达（es/database 多数）：`fn xxx(id: String, ...)` → 绑参直调
    2. 带 core 引用首参（cicd 下沉）：`fn xxx_core(core: &CoreService, id: String, ...)`
       → 臂里调 `{prefix}::{fn_name}(&state.core, args...)`
    带 sink/AppHandle 等进程内回调参数的跳过（webserver 另走 WS 手写）。
    """
    content = open(src_path).read()
    arms = []
    ported, skipped = 0, []
    for m in CORE_FN_RE.finditer(content):
        fn_name = m.group(1)
        params_raw = m.group(2)
        # 命令名：core 函数若带 _core 后缀，命令名去掉后缀（deploy_core → deploy）。
        # 去重按命令名（而非函数名）：手写/generated 表存的都是命令名。
        cmd_name = fn_name[:-5] if fn_name.endswith("_core") else fn_name
        if cmd_name in existing or cmd_name in seen:
            continue
        # 解析参数
        params = []
        ok = True
        needs_core_ref = False
        for p in split_top(params_raw):
            if not p:
                continue
            pm = re.match(r"^(?:mut\s+)?(\w+)\s*:\s*(.+)$", p, re.S)
            if not pm:
                ok = False
                break
            name, typ = pm.group(1), pm.group(2).strip()
            # core 引用首参：不绑 args，调用时传 &state.core
            if "CoreService" in typ and name == "core":
                needs_core_ref = True
                continue
            # sink 等进程内回调参数：webserver 端走 WS/广播另接，跳过该命令（手写）
            if "Sink" in typ or "AppHandle" in typ:
                ok = False
                break
            params.append((name, typ))
        if not ok:
            skipped.append(f"{fn_name}(sink/特殊参)")
            continue
        # 参数类型都必须在 TYPE_MAP（&str 等引用类型映射到 String 绑定，调用时传 &）
        for _, typ in params:
            base = typ.lstrip("&").strip()
            if base not in TYPE_MAP and typ not in TYPE_MAP:
                skipped.append(f"{fn_name}(参数类型)")
                ok = False
                break
        if not ok:
            continue
        # 返回类型处理：Value 直返；其它可序列化类型 serde 包一层；否则跳过
        ret_inner = m.group(3).strip()
        args_passed = ", ".join(n for n, _ in params)
        # 引用类型参数传 &（&str → &p；但 &CoreService 已在 needs_core_ref 处理）
        ref_params = [n for n, t in params if t.startswith("&")]
        if ref_params:
            args_passed = ", ".join(
                f"&{n}" if n in ref_params else n for n, _ in params
            )
        if needs_core_ref:
            args_passed = f"&state.core, {args_passed}" if args_passed else "&state.core"
        call_expr = f"{call_prefix}::{fn_name}({args_passed}).await"
        if ret_inner in ("Value", "serde_json::Value"):
            body_line = f"            {call_expr}"
        elif ret_serializable(ret_inner):
            body_line = f"            serde_json::to_value({call_expr}?).map_err(|e| e.to_string())"
        else:
            skipped.append(f"{fn_name}(返回类型 {ret_inner})")
            continue
        lines = [f'        "{cmd_name}" => {{']
        for name, typ in params:
            key = snake_to_camel(name)
            base = typ.lstrip("&").strip()
            # `_` 前缀形参（故意不使用）一律可选读取，见 emit_binding 的说明
            _b = emit_binding(name, base)
            if _b is None:
                skipped.append(f"{fn_name}(参数类型 {base} 未知)")
                break
            lines.append("            " + _b)
        lines.append(body_line)
        lines.append("        },")
        arms.append(f"        // ===== core::{module} :: {fn_name} =====")
        arms.extend(lines)
        seen.add(fn_name)
        ported += 1
    return arms, ported, skipped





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
        key = snake_to_camel(name)
        # `_` 前缀形参（故意不使用）一律可选读取，见 emit_binding 的说明
        _b = emit_binding(name, typ)
        if _b is None:
            skipped.append(f"{cmd_name}(参数类型 {typ} 未知)")
            continue
        lines.append("            " + _b)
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

    # ===== core 模块直调（database 等已下沉 core 的命令）=====
    core_ported_total = 0
    for mod, (src_path, call_prefix) in CORE_MODES.items():
        if not os.path.exists(src_path):
            skip_detail.setdefault(mod, []).append("(core 源文件不存在)")
            continue
        carm, cported, cskipped = gen_core_direct(mod, src_path, call_prefix, existing, seen)
        arms.extend(carm)
        core_ported_total += cported
        for s in cskipped:
            skip_detail.setdefault(mod, []).append(s)

    header = '''//! 自动生成的逐字移植命令分发
//!
//! 由 scripts/gen_verbatim.py 生成，两类来源：
//! 1. tauri/src/commands/ 纯直通命令——函数体逐字复制、仅 `core.`→`state.core.`、按类型绑参。
//! 2. core/src/commands_*.rs 已下沉命令——直接调 `supertool_core::commands_xxx::fn()`。
//! 语义与桌面端一致。请勿手动编辑本文件，重跑生成即可覆盖。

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

    print("逐字移植命令(tauri源):", stats["ported"])
    print("core 直调命令:", core_ported_total)
    print("跳过(与已有重复):", stats["skip_dup"])
    print("跳过(返回非Value):", stats["skip_ret"])
    print("跳过(引用私有符号):", stats["skip_banned"])
    print("跳过(参数类型未知):", stats["skip_type"])
    print()
    for mod, items in sorted(skip_detail.items()):
        print(f"  {mod} ({len(items)}): {', '.join(items)}")


if __name__ == "__main__":
    main()
