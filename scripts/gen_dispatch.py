#!/usr/bin/env python3
"""【已废弃 —— 会被拒绝执行】从 tauri/src/commands/ 生成 webserver dispatch.rs

## 为什么必须拦

本脚本把 `webserver/src/dispatch.rs` **整体覆写**（`OUTPUT` 就是它）。
而 `dispatch.rs` 如今是**手写文件**，承载着生成器不会产出的内容：

  · 数据隔离：`personal_list_table` / `personal_create_spec` /
    `ownership::claim*`（个人数据按 owner/public 过滤）——
    被 v1 覆写后会**静默丢失**，Web 多用户下即越权可见；
  · 需要自定义参数解析/形状适配的手写分支（取内层 `data` 避免双层信封等）；
  · 约 260 个 `=>` 分支。

实测后果（2026-10-15）：跑一次本脚本 → `git diff --stat` 显示
`dispatch.rs` 删掉约 4600 行、`personal_list_table` 等全部消失。
**它不会编译报错**（生成的文件仍能编过），只有测试/数据隔离失效才会暴露。

## 该用什么

    python3 scripts/gen_dispatch_v2.py   # → dispatch_generated.rs
    python3 scripts/gen_verbatim.py      # → dispatch_verbatim.rs

两个新脚本**只读** dispatch.rs（把已手写注册的命令跳过），
产物分别是 `dispatch_generated.rs` / `dispatch_verbatim.rs`，
不会动到手写文件。分发顺序：
`dispatch_generated.rs` → `dispatch_verbatim.rs` → 手写 `dispatch.rs`（后者胜出）。

（历史：v1 "猜方法名"导致 366 个编译错，故已废弃 —— 见 .workbuddy/memory。
 废弃后它却仍留在 scripts/ 且写的是活动文件，等于埋了颗雷。）
"""

import json
import os
import sys

COMMANDS_DIR = 'tauri/src/commands'
OUTPUT = 'webserver/src/dispatch.rs'


def _refuse_unless_forced():
    """默认拒绝执行：这个脚本的产物会毁掉手写的 dispatch.rs。"""
    if '--force-legacy' in sys.argv:
        print(
            '⚠ 正在用**已废弃的 v1 生成器**覆写 webserver/src/dispatch.rs。\n'
            '  这会删除数据隔离逻辑与全部手写分支，且**不会报编译错**。\n'
            '  请确认你已用 git 提交当前内容。5 秒内 Ctrl+C 可取消…\n',
            file=sys.stderr,
        )
        import time
        time.sleep(5)
        return
    print(
        '✗ 已拒绝执行：本脚本（v1）会整体覆写**手写**的 webserver/src/dispatch.rs，\n'
        '  删掉数据隔离（personal_list_table / ownership）与约 260 个手写分支，\n'
        '  且生成结果仍能编译通过 —— 只有测试或越权事故才会暴露。\n'
        '\n'
        '  正确做法：\n'
        '    python3 scripts/gen_dispatch_v2.py   # 生成 dispatch_generated.rs\n'
        '    python3 scripts/gen_verbatim.py      # 生成 dispatch_verbatim.rs\n'
        '  两者只**读** dispatch.rs，不会覆写它。\n'
        '\n'
        '  确需运行 v1（不建议）：加 --force-legacy',
        file=sys.stderr,
    )
    raise SystemExit(2)


def parse_commands():
    import re
    commands = []
    for fname in sorted(os.listdir(COMMANDS_DIR)):
        if not fname.endswith('.rs') or fname == 'mod.rs':
            continue
        fpath = os.path.join(COMMANDS_DIR, fname)
        with open(fpath) as f:
            content = f.read()
        pattern = r'#\[tauri::command[^\]]*\]\s*pub async fn (\w+)\(([^)]*)\)'
        for m in re.finditer(pattern, content):
            fn_name = m.group(1)
            params_raw = m.group(2)
            params = []
            for param in params_raw.split(','):
                param = param.strip()
                if not param:
                    continue
                if any(skip in param for skip in [
                    'State<', 'AppHandle', 'Window', 'CurrentUser',
                    'tauri::State',
                ]):
                    continue
                parts = param.split(':')
                if len(parts) >= 2:
                    pname = parts[0].strip()
                    ptype = ':'.join(parts[1:]).strip()
                    params.append((pname, ptype))
            module = fname.replace('.rs', '')
            commands.append({
                'module': module,
                'fn_name': fn_name,
                'params': params,
            })
    return commands


def map_param_type(ptype):
    ptype = ptype.strip()
    if ptype.startswith('mut '):
        ptype = ptype[4:].strip()
    type_map = {
        'String': 'String',
        'Option<String>': 'Option<String>',
        'i64': 'i64',
        'Option<i64>': 'Option<i64>',
        'u64': 'u64',
        'Option<u64>': 'Option<u64>',
        'u32': 'u32',
        'usize': 'usize',
        'Option<usize>': 'Option<usize>',
        'bool': 'bool',
        'Option<bool>': 'Option<bool>',
        'serde_json::Value': 'Value',
        'Option<serde_json::Value>': 'Option<Value>',
        'Vec<String>': 'Vec<String>',
        'Vec<serde_json::Value>': 'Vec<Value>',
        'Option<Vec<String>>': 'Option<Vec<String>>',
        'Option<Vec<serde_json::Value>>': 'Option<Vec<Value>>',
    }
    for k, v in type_map.items():
        if ptype == k:
            return v, False
    # HashMap 开头的也当 Value 处理
    if ptype.startswith('HashMap<') or ptype.startswith('Vec<HashMap<'):
        return 'Value', False
    return ptype, True


def generate_dispatch(commands):
    header = '''//! 通用 API 分发
//!
//! 前端通过 POST /api/invoke 调用命令，格式与 Tauri invoke 一致：
//!   { "cmd": "get_all_servers", "args": { ... } }
//!
//! 命令名和参数风格与 Tauri 完全一致（camelCase 参数）。
//! 由 scripts/gen_dispatch.py 从 tauri/src/commands/ 批量生成。
//! 请勿手动编辑，重新生成即可覆盖。

use axum::{
    extract::State,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::{auth::CurrentUser, error::AppError, state::AppState};

#[derive(Debug, Deserialize)]
pub struct InvokeRequest {
    pub cmd: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, Serialize)]
pub struct InvokeResponse {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 通用 invoke 处理器
pub async fn invoke_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
    Json(req): Json<InvokeRequest>,
) -> Result<Json<InvokeResponse>, AppError> {
    let result = dispatch_command(&state, &user, &req.cmd, req.args).await;

    match result {
        Ok(data) => Ok(Json(InvokeResponse {
            success: true,
            data: Some(data),
            error: None,
        })),
        Err(e) => Ok(Json(InvokeResponse {
            success: false,
            data: None,
            error: Some(e),
        })),
    }
}

// ========== 参数提取辅助函数 ==========

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("missing param: {}", key))
}

fn arg_str_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn arg_i64(args: &Value, key: &str, default: i64) -> i64 {
    args.get(key).and_then(|v| v.as_i64()).unwrap_or(default)
}

fn arg_value(args: &Value, key: &str) -> Value {
    args.get(key).cloned().unwrap_or(Value::Null)
}

// ========== 命令分发 ==========

async fn dispatch_command(
    state: &AppState,
    _user: &CurrentUser,
    cmd: &str,
    args: Value,
) -> Result<Value, String> {
    match cmd {
'''

    footer = '''
        // ======== 未实现的命令（特殊参数 / GUI 专用） ========
        _ => {
            Ok(json!({
                "success": false,
                "error": format!("Web 端暂未实现命令: {}", cmd),
                "code": "NOT_IMPLEMENTED"
            }))
        }
    }
}
'''

    match_arms = []
    skipped = []
    current_module = None

    for cmd in commands:
        module = cmd['module']
        fn_name = cmd['fn_name']
        params = cmd['params']

        if module in ['floating_todo', 'cli_install', 'image']:
            skipped.append(f"{module}.{fn_name} (GUI only)")
            continue

        has_special = False
        for pname, ptype in params:
            _, special = map_param_type(ptype)
            if special:
                has_special = True
                break
        has_core_param = any('supertool_core' in pt for _, pt in params)
        if has_core_param:
            has_special = True

        if has_special:
            skipped.append(f"{module}.{fn_name} (special params)")
            continue

        if module != current_module:
            match_arms.append('')
            match_arms.append(f'        // ===== {module} =====')
            current_module = module

        match_arms.append(f'        "{fn_name}" => {{')
        for pname, ptype in params:
            rust_type, _ = map_param_type(ptype)
            if rust_type == 'String':
                match_arms.append(f'            let {pname} = arg_str(&args, "{pname}")?;')
            elif rust_type == 'Option<String>':
                match_arms.append(f'            let {pname} = arg_str_opt(&args, "{pname}");')
            elif rust_type == 'i64':
                match_arms.append(f'            let {pname} = arg_i64(&args, "{pname}", 0);')
            elif rust_type == 'u64':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_u64()).unwrap_or(0);')
            elif rust_type == 'u32':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_u64()).unwrap_or(0) as u32;')
            elif rust_type == 'usize':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_u64()).unwrap_or(0) as usize;')
            elif rust_type == 'bool':
                match_arms.append(f'            let {pname} = arg_bool(&args, "{pname}");')
            elif rust_type == 'Option<bool>':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_bool());')
            elif rust_type == 'Option<i64>':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_i64());')
            elif rust_type == 'Option<u64>':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_u64());')
            elif rust_type == 'Option<usize>':
                match_arms.append(f'            let {pname} = args.get("{pname}").and_then(|v| v.as_u64()).map(|v| v as usize);')
            elif rust_type == 'Value':
                match_arms.append(f'            let {pname} = arg_value(&args, "{pname}");')
            elif rust_type == 'Option<Value>':
                match_arms.append(f'            let {pname} = args.get("{pname}").cloned();')
            elif rust_type == 'Vec<String>':
                match_arms.append(f'            let {pname}: Vec<String> = serde_json::from_value(args.get("{pname}").cloned().unwrap_or(Value::Null)).unwrap_or_default();')
            elif rust_type == 'Vec<Value>':
                match_arms.append(f'            let {pname}: Vec<Value> = serde_json::from_value(args.get("{pname}").cloned().unwrap_or(Value::Null)).unwrap_or_default();')
            else:
                match_arms.append(f'            let {pname} = arg_value(&args, "{pname}"); // {rust_type}')

        param_names = ', '.join(p[0] for p in params)
        match_arms.append(f'            state.core.{fn_name}({param_names}).await')
        match_arms.append(f'        }},')

    content = header + '\n'.join(match_arms) + footer
    return content, len(match_arms), skipped



_refuse_unless_forced()

def main():
    commands = parse_commands()
    content, arms_count, skipped = generate_dispatch(commands)

    with open(OUTPUT, 'w') as f:
        f.write(content)

    implemented = sum(1 for c in commands if not any('supertool_core' in pt for _, pt in c['params'])
                       and not any(map_param_type(pt)[1] for _, pt in c['params'])
                       and c['module'] not in ['floating_todo', 'cli_install', 'image'])

    print(f"Generated {arms_count} match arms")
    print(f"Implemented commands: {implemented}")
    print(f"Skipped commands: {len(skipped)}")
    for s in skipped:
        print(f"  - {s}")


if __name__ == '__main__':
    main()
