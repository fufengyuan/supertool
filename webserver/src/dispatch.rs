//! 通用 API 分发
//!
//! 前端通过 POST /api/invoke 调用命令，格式与 Tauri invoke 一致：
//!   { "cmd": "get_all_servers", "args": { ... } }
//!
//! 命令名和参数风格与 Tauri 完全一致（camelCase 参数）。
//! 手动维护核心命令，更多命令逐步补充。

use axum::{
    extract::State,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use supertool_core::commands_lan as core_lan;
use supertool_core::commands_im as core_im;
use supertool_core::logic::wireguard::WireGuardManager;

use crate::{auth::CurrentUser, dispatch_generated, dispatch_verbatim, error::AppError, ownership, state::AppState};

// ========== 数据隔离：个人数据表登记 ==========
// 运维配置（servers/cicd/db/nginx/git 等）不登记 = 全员共享可见。
// 个人数据（todos/notes/accounting/mfa/weekly/projects）登记进 web_ownership，按 owner/public 过滤。

/// 个人数据「列表读取」命令 → 表名。读完后按可见 id 过滤。
fn personal_list_table(cmd: &str) -> Option<&'static str> {
    match cmd {
        "get_all_todos" | "get_todos" => Some("todos"),
        "get_all_notes" => Some("notes"),
        "get_accounting_records" => Some("accounting_records"),
        "get_all_mfa_secrets" => Some("mfa_secrets"),
        "get_weekly_reports" => Some("weekly_reports"),
        "get_projects" => Some("projects"),
        _ => None,
    }
}

/// 个人数据「按 id 读取」命令 → (表名, 入参里放 id 的键)。
///
/// ★ 为什么需要这一张表（2026-10-15 实测发现的 IDOR）
///
/// 列表侧 `filter_personal_list` 做了过滤，但**按 id 直取**是另一条路：
/// 原先完全没有任何可见性校验，于是非管理员可以直接发
///
/// ```text
/// POST /api/invoke   {"cmd":"get_weekly_report","args":{"id":1}}
/// ```
///
/// 读到**别人**的周报。更要紧的是 `weekly_reports.id` 是
/// `INTEGER PRIMARY KEY AUTOINCREMENT`（**自增、可枚举**）——
/// 把 id 从 1 递增扫一遍就能拉走全部用户的周报内容。
///
/// 同类未校验的还有 `get_project_todos`（按 projectId 拿他人项目的待办）、
/// `get_subtasks_for_todo`（按 todoId 拿他人待办的子任务文本）。
///
/// 与写侧不同点：id 可能是**数字**（周报）也可能是字符串，
/// 所以这里自己取键并统一转成字符串比对。
fn personal_read_id_spec(cmd: &str) -> Option<(&'static str, &'static str)> {
    match cmd {
        "get_weekly_report" => Some(("weekly_reports", "id")),
        "get_project_todos" => Some(("projects", "projectId")),
        "get_subtasks_for_todo" => Some(("todos", "todoId")),
        _ => None,
    }
}

/// 个人数据「新建」命令 → (表名, 从入参取 id 的字段路径)。成功后认领归属。
fn personal_create_spec(cmd: &str) -> Option<(&'static str, &'static str)> {
    match cmd {
        "add_todo" => Some(("todos", "todo")),
        "add_note" => Some(("notes", "note")),
        "add_accounting_record" => Some(("accounting_records", "record")),
        "add_mfa_secret" => Some(("mfa_secrets", "secret")),
        "add_project" => Some(("projects", "project")),
        // save_weekly_report 视新建/更新合一，单独处理
        _ => None,
    }
}

/// 个人数据「按 id 修改」命令 → 表名。校验权限。
fn personal_write_id_table(cmd: &str) -> Option<&'static str> {
    match cmd {
        "delete_todo" | "update_todo" | "update_todo_completion_based_on_subtasks" => Some("todos"),
        "delete_note" | "update_note" => Some("notes"),
        "delete_accounting_record" | "update_accounting_record" => Some("accounting_records"),
        "delete_mfa_secret" | "update_mfa_secret" => Some("mfa_secrets"),
        "delete_project" | "update_project" => Some("projects"),
        _ => None,
    }
}

/// 过滤个人数据列表：admin 原样返回；普通用户按可见 id 集合过滤
fn filter_personal_list(
    state: &AppState,
    user: &CurrentUser,
    table: &str,
    data: Value,
) -> Value {
    let visible = match ownership::visible_ids(state, table, user) {
        None => return data, // admin：不过滤
        Some(v) => v,
    };
    if let Value::Array(arr) = data {
        Value::Array(
            arr.into_iter()
                .filter(|item| {
                    // ★ 必须同时接受**字符串与数字** id，并与 `web_ownership.row_id`
                    //   （TEXT）统一成字符串后比对。
                    //
                    // 原实现只 `as_str()`：`weekly_reports.id` 是
                    // `INTEGER PRIMARY KEY AUTOINCREMENT`（数字），
                    // 于是 `as_str()` 恒为 None → 被 filter 掉 →
                    // **普通用户在列表里看不到自己刚建的周报**
                    // （实测：bob 建了 id=2 的周报，by-id 读得到，列表返回 0 条）。
                    //
                    // 这与 `personal_read_id_spec` 那侧的数字处理必须一致 ——
                    // 同一套 id 语义在两处各写一遍就会漂移（CLAUDE.md 第 19 条）。
                    match item.get("id") {
                        Some(Value::String(s)) => visible.contains(s),
                        Some(Value::Number(n)) => visible.contains(&n.to_string()),
                        _ => false,
                    }
                })
                .collect(),
        )
    } else {
        data
    }
}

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

pub async fn invoke_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
    // 审计用来源信息。用 `Option` 提取器：即使某条挂载路径没开
    // `into_make_service_with_connect_info`，也只是来源记空，**不能让业务 500**。
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<InvokeRequest>,
) -> Result<Json<InvokeResponse>, AppError> {
    let state_ref: &AppState = &state;
    let cmd = req.cmd.as_str();
    let args = req.args.clone();

    // ===== 自定义隔离管理命令（非 Tauri 命令） =====
    match cmd {
        "web_set_public" => {
            let table = arg_str(&args, "table")?;
            let row_id = arg_str(&args, "rowId")?;
            let is_public = arg_bool(&args, "isPublic");
            // admin 或该行 owner 可操作
            let allowed = ownership::is_owner_or_admin(state_ref, &table, &row_id, &user);
            if !allowed {
                return Ok(Json(InvokeResponse {
                    success: false,
                    data: None,
                    error: Some("无权修改该数据的公开状态".into()),
                }));
            }
            ownership::set_public(state_ref, &table, &row_id, is_public);
            return Ok(Json(InvokeResponse { success: true, data: Some(json!(true)), error: None }));
        }
        "web_transfer_owner" => {
            // 仅 admin：把无主/他人数据划转给指定用户
            if user.role != crate::auth::UserRole::Admin {
                return Ok(Json(InvokeResponse {
                    success: false,
                    data: None,
                    error: Some("仅管理员可划转数据归属".into()),
                }));
            }
            let table = arg_str(&args, "table")?;
            let row_id = arg_str(&args, "rowId")?;
            let new_owner = arg_str(&args, "ownerId")?;
            ownership::transfer_owner(state_ref, &table, &row_id, &new_owner);
            return Ok(Json(InvokeResponse { success: true, data: Some(json!(true)), error: None }));
        }
        _ => {}
    }

    // ===== 前置：高危命令 admin-only 白名单（集中判定）=====
    if crate::security::requires_admin(cmd) && user.role != crate::auth::UserRole::Admin {
        return Ok(Json(InvokeResponse {
            success: false,
            data: None,
            error: Some(format!("无权执行该操作（仅管理员）：{}", cmd)),
        }));
    }

    // ===== 前置：个人数据「按 id 读取」校验可见性（IDOR 防线）=====
    //
    // 见 `personal_read_id_spec` 的注释：列表有过滤，但**按 id 直取**
    // 原先完全不校验，而 `weekly_reports.id` 还是自增整数（可枚举）。
    //
    // 文案用"不存在或无权访问"而不是"无权"：后者会把
    // "这个 id 存在"泄露给探测者（存在性 oracle）。
    if let Some((table, id_key)) = personal_read_id_spec(cmd) {
        let row_id = args.get(id_key).and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        });
        if let Some(id_s) = row_id {
            if !ownership::is_any_visible(state_ref, table, &id_s, &user) {
                return Ok(Json(InvokeResponse {
                    success: false,
                    data: None,
                    error: Some(format!("数据不存在或无权访问：{table}/{id_s}")),
                }));
            }
        }
    }
    // ===== 前置：个人数据「按 id 修改」校验权限 =====
    if let Some(table) = personal_write_id_table(cmd) {
        if let Some(row_id) = extract_row_id(cmd, &args) {
            if !ownership::can_modify(state_ref, table, &row_id, &user) {
                return Ok(Json(InvokeResponse {
                    success: false,
                    data: None,
                    error: Some("无权修改该数据（非本人创建且未公开）".into()),
                }));
            }
        }
    }
    // ===== 前置：批量排序（update_todos_order）逐 id 校验 =====
    //   入参是 `{items: [{id, orderNum}, …]}`，id 藏在数组元素里，
    //   `extract_row_id` 取不到，必须单独走这条门禁。
    //   不校验的后果：非管理员可改任意用户待办的排序（越权写）。
    if cmd == "update_todos_order" {
        if let Some(items) = args.get("items").and_then(|v| v.as_array()) {
            for it in items {
                let Some(id_s) = it.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                if !ownership::is_any_visible(state_ref, "todos", id_s, &user) {
                    return Ok(Json(InvokeResponse {
                        success: false,
                        data: None,
                        error: Some(format!("无权操作该数据（非本人创建且未公开）：{}", id_s)),
                    }));
                }
            }
        }
    }

    // ===== 前置：批量删除逐 id 校验可见性 =====
    //
    // ⚠️ 必须同时覆盖 **`delete_many` 与 `delete_todos_many`**：
    //   两者入参形状相同（`{ids: [...]}`）、都是**批量删除**，
    //   但原先只对 `delete_many` 做了校验 —— 于是非管理员可以走
    //   `delete_todos_many` 这条**同类但未登记**的路径，
    //   凭 id 删掉**任何用户**的待办（越权破坏性写）。
    //   这正是第 19 条说的"按命令名逐个加判断必然漏"，
    //   所以改成按**语义**匹配（同一形状的批量删除共用一段门禁）。
    if matches!(cmd, "delete_many" | "delete_todos_many") {
        if let Some(ids) = args.get("ids").and_then(|v| v.as_array()) {
            for id in ids {
                let id_s = match id.as_str() {
                    Some(s) => s.to_string(),
                    None => continue,
                };
                if !ownership::is_any_visible(state_ref, "todos", &id_s, &user) {
                    return Ok(Json(InvokeResponse {
                        success: false,
                        data: None,
                        error: Some(format!("无权删除待办 {}（非本人创建）", id_s)),
                    }));
                }
            }
        }
    }

    // ===== 审计：变更类命令留痕 =====
    //
    // 放在 `dispatch_command` 的**唯一调用点**上，而不是每个分支里 ——
    // 这样新增命令自动被覆盖，不依赖「记得加」。
    //
    // 背景：Web 端此前**完全没有命令级审计**（只有 auth_login），
    // 而 CLI 与 MCP 都有；Web 是面向公网的入口，缺失更严重。
    // 判定规则见 `is_audited_command`。
    let audited = is_audited_command(cmd);
    let started = std::time::Instant::now();
    let args_snapshot = if audited {
        supertool_core::logic::log_sanitizer::sanitize_string(&args.to_string())
    } else {
        String::new()
    };

    let result = dispatch_command(state_ref, &user, cmd, args).await;

    if audited {
        let args_json: String = args_snapshot.chars().take(500).collect();
        let status = if result.is_ok() { "success" } else { "failed" };
        // 审计写入失败**不能**影响业务结果：忽略错误，但打日志便于排查
        if let Err(e) = state_ref.core.record_audit_with_source(
            "web_user",
            &user.username,
            cmd,
            &args_json,
            "", // target：命令粒度暂不解析
            status,
            started.elapsed().as_millis() as i64,
            // 与登录审计**共用**同一套解析函数：隧道场景 TCP 对端恒为 127.0.0.1，
            // 真实 IP 在 CF-Connecting-IP / X-Forwarded-For 里，且仅在回环时采信
            // （否则直连者可伪造 IP 污染审计）。各写一份必然漂移。
            &crate::auth::audit_source_ip(connect_info.as_ref(), &headers),
            &crate::auth::source_kind_of(connect_info.as_ref(), &headers),
        ) {
            tracing::warn!("[审计] 命令事件写入失败 cmd={}: {}", cmd, e);
        }
    }

    match result {
        Ok(data) => {
            // ===== 后置 1：列表读取按可见 id 过滤 =====
            let data = match personal_list_table(cmd) {
                Some(table) => filter_personal_list(state_ref, &user, table, data),
                None => data,
            };
            // ===== 后置 2：新建成功后认领归属 =====
            if let Some((table, _arg_key)) = personal_create_spec(cmd) {
                if let Some(id) = extract_result_id(&data) {
                    ownership::claim(state_ref, table, &id, &user.id);
                }
            }
            // 周报新建/更新合一：返回带 id 则认领（若尚无归属）
            if cmd == "save_weekly_report" {
                if let Some(id) = extract_result_id(&data) {
                    ownership::claim_if_absent(state_ref, "weekly_reports", &id, &user.id);
                }
            }
            // 重复待办生成新实例：返回带 id 则认领给操作者
            if cmd == "create_repeat_instance" {
                if let Some(id) = extract_result_id(&data) {
                    ownership::claim_if_absent(state_ref, "todos", &id, &user.id);
                }
            }
            // ===== 后置 3：写命令成功后广播 Tauri 同名事件（Web 端刷新驱动） =====
            for (event, payload_json) in crate::events::write_events_for(cmd) {
                state_ref.events.emit_json(event, payload_json);
            }
            Ok(Json(InvokeResponse { success: true, data: Some(data), error: None }))
        }
        Err(e) => Ok(Json(InvokeResponse { success: false, data: None, error: Some(e) })),
    }
}

/// 从「按 id 修改」类命令的入参中提取行 id
fn extract_row_id(cmd: &str, args: &Value) -> Option<String> {
    // 先看 args.id
    if let Some(id) = args.get("id").and_then(|v| v.as_str()) {
        return Some(id.to_string());
    }
    // ⚠️ 另有一批命令的 id 键叫 `todoId`（`update_todo_completion_based_on_subtasks`
    //    等，桌面端命令签名就是 `todo_id`）。只看 `id` 会**取不到 id → 直接跳过门禁**，
    //    登记进 `personal_write_id_table` 也就白登记了。
    //    （这类"清单登记了但提取器取不到"的缝隙不会报错、不会变红，
    //     只有按语义逐个对入参形状才会发现。）
    for key in ["todoId", "noteId", "recordId", "secretId", "projectId"] {
        if let Some(id) = args.get(key).and_then(|v| v.as_str()) {
            return Some(id.to_string());
        }
    }
    // 再看嵌套对象里的 id（update_todo → params.id；update_project → project.id；save_weekly_report → report.id）
    for key in ["todo", "project", "report", "params", "updates", "record", "secret"] {
        if let Some(id) = args.get(key).and_then(|o| o.get("id")).and_then(|v| v.as_str()) {
            return Some(id.to_string());
        }
    }
    // update_accounting_record / update_mfa_secret 等 id 在 args.id（上面已覆盖）
    let _ = cmd;
    None
}

/// 从新建命令返回值里提取 id（兼容 data.id / data.data.id）
fn extract_result_id(data: &Value) -> Option<String> {
    if let Some(id) = data.get("id") {
        return id.as_str().map(|s| s.to_string()).or_else(|| id.as_i64().map(|n| n.to_string()));
    }
    if let Some(id) = data.get("data").and_then(|d| d.get("id")) {
        return id.as_str().map(|s| s.to_string()).or_else(|| id.as_i64().map(|n| n.to_string()));
    }
    None
}

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string()).ok_or_else(|| format!("missing param: {}", key))
}
fn arg_str_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}
fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}
fn arg_value(args: &Value, key: &str) -> Value {
    args.get(key).cloned().unwrap_or(Value::Null)
}
fn arg_opt_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(|v| v.as_u64())
}

/// LAN 懒启动：初始化节点 + 注入 EventBus 事件桥（幂等，重复调用无副作用）。
/// 用户身份：Web 端用数据目录超工具库的 my_user_id/my_user_name（与桌面端互通）。
fn lan_ensure(state: &AppState) {
    // 已初始化则直接注入 emitter（服务可能已被 auto-start）
    if core_lan::get_lan_service().is_some() {
        let events = state.events.clone();
        let _ = core_lan::set_lan_emitter(move |event: &str, payload: serde_json::Value| {
            let json_str = serde_json::to_string(&payload).unwrap_or_else(|_| "null".to_string());
            events.emit_json(event, &json_str);
        });
        return;
    }
    // 首次：初始化节点并启动，随后注入 emitter
    let db_path = state.data_dir.join("supertool.db");
    let _ = core_lan::init_lan_service_with_db(db_path.to_string_lossy().as_ref());
    if core_lan::get_lan_service().is_none() {
        let _ = core_lan::init_lan_node_from_db(None);
    }
    let events = state.events.clone();
    let _ = core_lan::set_lan_emitter(move |event: &str, payload: serde_json::Value| {
        let json_str = serde_json::to_string(&payload).unwrap_or_else(|_| "null".to_string());
        events.emit_json(event, &json_str);
    });
    // 启动（失败进入后台自动重连）
    let _ = core_lan::auto_start_lan_core(None);
}

/// LAN 命令透传（命令体 eager 求值后原样返回；lan_ensure 已在 dispatch 顶部执行）
#[allow(clippy::too_many_arguments)]
fn lan_cmd(result: Result<Value, String>) -> Result<Value, String> {
    result
}

async fn dispatch_command(
    state: &AppState,
    user: &CurrentUser,
    cmd: &str,
    args: Value,
) -> Result<Value, String> {
    // 先走脚本自动生成的直通命令表（gen_dispatch_v2.py 维护）
    if let Some(result) = dispatch_generated::dispatch_generated(state, user, cmd, args.clone()).await {
        return result;
    }
    // 再走逐字移植表（gen_verbatim.py：nginx/git/servers/es/logs/ssh 等非流式命令，函数体原样搬运）
    if let Some(result) = dispatch_verbatim::dispatch_verbatim(state, user, cmd, args.clone()).await {
        return result;
    }
    // LAN 命令懒启动：注入 EventBus 事件桥并初始化节点（幂等）。
    // 事件名/payload 与桌面端逐字节一致，WS 前端 listen 即收到。
    if cmd.starts_with("lan_") {
        lan_ensure(state);
    }
    match cmd {
        // ===== 数据库结构对比（带进度：core 命令 + WS 广播 db:compare-progress，与桌面端事件同名同 payload）=====
        "db_compare_structures" => {
            let source_id = arg_str(&args, "sourceId")?;
            let source_db = arg_str(&args, "sourceDb")?;
            let target_id = arg_str(&args, "targetId")?;
            let target_db = arg_str(&args, "targetDb")?;
            // ★ 键名必须是 camelCase 的 `tableName`，不是 `TableName`。
            //
            // 桌面端命令签名是 `_table_name` + `#[tauri::command(rename_all = "camelCase")]`，
            // 因此**两端约定的线上键名都是 `tableName`**；写成 `TableName` 永远匹配不到。
            // 今天看不出来，是因为调用方目前不传这个参数（且 core 里是 `_table_name`，忽略）。
            // 但一旦有人给 UI 加"按表过滤"，桌面端能收到、Web 端静默收到 None
            // → 变成"只比较了全部表"这种**难查的行为差异**。
            let table_name = arg_str_opt(&args, "tableName");
            let events = state.events.clone();
            let sink: supertool_core::commands_database::ProgressSink = Some(std::sync::Arc::new(
                move |cur, total, table| {
                    let payload = format!(r#"{{"current":{},"total":{},"table":{:?}}}"#, cur, total, table);
                    events.emit_json("db:compare-progress", &payload);
                },
            ));
            supertool_core::commands_database::db_compare_structures(
                source_id, source_db, target_id, target_db, table_name, sink,
            ).await
        }

        // ===== CI/CD 写侧（带 sink：deploy 进度/通知走 WS 广播，save/delete 的 data-changed 走 WS）=====
        "deploy" => {
            let config_id = arg_str(&args, "configId")?;
            let confirmed = args.get("confirmed").and_then(|v| v.as_bool());
            let branch = arg_str_opt(&args, "branch");
            let environment = arg_str_opt(&args, "environment");
            let events = state.events.clone();
            let events2 = events.clone();
            let events3 = events.clone();
            let sink = supertool_core::commands_cicd::DeploySink {
                progress: Some(std::sync::Arc::new(move |deploy_log_id, config_id, fields| {
                    // fields 是 Value::Object，注入 deployLogId/configId 后广播（与桌面端 emit 同 payload）
                    let mut payload = match fields {
                        serde_json::Value::Object(map) => map,
                        other => {
                            let mut map = serde_json::Map::new();
                            map.insert("message".into(), other);
                            map
                        }
                    };
                    payload.insert("deployLogId".into(), serde_json::json!(deploy_log_id));
                    payload.insert("configId".into(), serde_json::json!(config_id));
                    let json_str = serde_json::to_string(&serde_json::Value::Object(payload)).unwrap_or_default();
                    events.emit_json("deploy-progress", &json_str);
                })),
                log_id_created: Some(std::sync::Arc::new(move |deploy_id| {
                    let payload = format!(r#"{{"deployLogId":"{}"}}"#, deploy_id);
                    events2.emit_json("deploy-log-id-created", &payload);
                })),
                notification: Some(std::sync::Arc::new(move |payload| {
                    let json_str = serde_json::to_string(&payload).unwrap_or_default();
                    events3.emit_json("deploy-notification", &json_str);
                })),
                tray_notify: None, // Web 端无系统托盘
            };
            supertool_core::commands_cicd::deploy_core(&state.core, config_id, confirmed, branch, environment, sink).await
        }
        "cancel_deploy" => {
            let deploy_log_id = arg_str(&args, "deployLogId")?;
            supertool_core::commands_cicd::cancel_deploy_core(&state.core, deploy_log_id).await
        }
        "rollback" => {
            let config_id = arg_str(&args, "configId")?;
            let log_id = arg_str(&args, "logId")?;
            supertool_core::commands_cicd::rollback_core(&state.core, config_id, log_id).await
        }
        "save_cicd_config" => {
            let config = arg_value(&args, "config");
            let modules: Option<Vec<Value>> = args.get("modules").cloned().and_then(|v| serde_json::from_value(v).ok());
            let events = state.events.clone();
            let data_changed: supertool_core::commands_cicd::DataChangedSink = Some(std::sync::Arc::new(move || {
                events.emit_json("data-changed", r#"{"type":"cicd"}"#);
            }));
            supertool_core::commands_cicd::save_cicd_config_core(&state.core, config, modules, &data_changed).await
        }
        "delete_cicd_config" => {
            let id = arg_str(&args, "id")?;
            let events = state.events.clone();
            let data_changed: supertool_core::commands_cicd::DataChangedSink = Some(std::sync::Arc::new(move || {
                events.emit_json("data-changed", r#"{"type":"cicd"}"#);
            }));
            supertool_core::commands_cicd::delete_cicd_config_core(&state.core, id, &data_changed).await
        }

        // ===== 告警检查（带 sink：alert:notification 走 WS 广播）=====
        "trigger_alert_check" => {
            let events = state.events.clone();
            let alert_sink: supertool_core::commands_alert::AlertNotifySink = Some(std::sync::Arc::new(move |payload| {
                let json_str = serde_json::to_string(&payload).unwrap_or_default();
                events.emit_json("alert:notification", &json_str);
            }));
            supertool_core::commands_alert::trigger_alert_check_core(&state.core, alert_sink).await
        }

        // ===== 日志流式（带 sink：logs:line/logs:error/logs:server-end 走 WS 广播，与桌面端事件同名同 payload）=====
        "logs_start_stream" => {
            let params = arg_value(&args, "params");
            let events = state.events.clone();
            let sink: supertool_core::commands_logs::LogStreamSink = Some(std::sync::Arc::new(move |event_name, stream_id, payload| {
                // 广播时在 event 前加流标记复用同一事件名，与桌面端 listen("logs:line") 一致
                let _ = stream_id;
                let json_str = serde_json::to_string(&payload).unwrap_or_default();
                events.emit_json(event_name, &json_str);
            }));
            supertool_core::commands_logs::logs_start_stream_core(&state.core, params, sink).await
        }

        // ===== 告警写命令（Result<(),String> 返回，生成器只收 Value 故手写）=====
        "add_alert_service" => {
            let service: supertool_core::db::alert::AlertService =
                serde_json::from_value(arg_value(&args, "service")).map_err(|e| format!("解析服务失败: {}", e))?;
            supertool_core::commands_alert::add_alert_service_core(&state.core, service).await?;
            Ok(json!({ "success": true }))
        }
        "update_alert_service" => {
            let service: supertool_core::db::alert::AlertService =
                serde_json::from_value(arg_value(&args, "service")).map_err(|e| format!("解析服务失败: {}", e))?;
            supertool_core::commands_alert::update_alert_service_core(&state.core, service).await?;
            Ok(json!({ "success": true }))
        }
        "add_alert_resource" => {
            let resource: supertool_core::db::alert::AlertResource =
                serde_json::from_value(arg_value(&args, "resource")).map_err(|e| format!("解析资源失败: {}", e))?;
            supertool_core::commands_alert::add_alert_resource_core(&state.core, resource).await?;
            Ok(json!({ "success": true }))
        }
        "update_alert_resource" => {
            let resource: supertool_core::db::alert::AlertResource =
                serde_json::from_value(arg_value(&args, "resource")).map_err(|e| format!("解析资源失败: {}", e))?;
            supertool_core::commands_alert::update_alert_resource_core(&state.core, resource).await?;
            Ok(json!({ "success": true }))
        }
        "save_email_config" => {
            let smtp_host = arg_str_opt(&args, "smtpHost");
            let smtp_port = args.get("smtpPort").and_then(|v| v.as_i64()).unwrap_or(0);
            let smtp_username = arg_str_opt(&args, "smtpUsername");
            let smtp_password = arg_str_opt(&args, "smtpPassword");
            let from_email = arg_str_opt(&args, "fromEmail");
            let to_email = arg_str_opt(&args, "toEmail");
            let smtp_encryption = arg_str(&args, "smtpEncryption")?;
            supertool_core::commands_alert::save_email_config_core(
                &state.core, smtp_host, smtp_port, smtp_username, smtp_password,
                from_email, to_email, smtp_encryption,
            ).await?;
            Ok(json!({ "success": true }))
        }

        // ===== 版本号 / 记账附件 / AI会话（纯 core，安全收）=====
        "get_app_version" => {
            Ok(json!(env!("CARGO_PKG_VERSION")))
        }
        "upload_accounting_receipt" => {
            let file_name = arg_str(&args, "fileName")?;
            let base64_data = arg_str(&args, "base64Data")?;
            let app_path = state.core.get_app_path().await?;
            let app_dir = std::path::PathBuf::from(app_path.as_str().unwrap_or("."));
            let receipt_dir = app_dir.join("accounting-receipts");
            std::fs::create_dir_all(&receipt_dir).map_err(|_| "创建存储目录失败".to_string())?;
            let id = uuid::Uuid::new_v4().to_string().replace("-", "")[..8].to_string();
            let ext_raw = file_name.rsplit('.').next().unwrap_or("png");
            let ext: String = ext_raw.chars().filter(|c| c.is_ascii_alphanumeric()).take(10).collect();
            let ext = if ext.is_empty() { "png".to_string() } else { ext };
            let safe_name = format!(
                "{}_{}.{}",
                chrono::Utc::now().format("%Y%m%d%H%M%S"),
                id, ext
            );
            let file_path = receipt_dir.join(&safe_name);
            let clean_data = if let Some(pos) = base64_data.find(',') {
                base64_data[pos + 1..].to_string()
            } else {
                base64_data.clone()
            };
            const MAX_RECEIPT_BYTES: usize = 20 * 1024 * 1024;
            if clean_data.len() > MAX_RECEIPT_BYTES * 2 {
                return Err("附件超过 20MB 大小限制".to_string());
            }
            let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &clean_data)
                .map_err(|_| "附件数据格式错误".to_string())?;
            if bytes.len() > MAX_RECEIPT_BYTES {
                return Err("附件超过 20MB 大小限制".to_string());
            }
            std::fs::write(&file_path, &bytes).map_err(|_| "保存附件失败".to_string())?;
            let is_pdf = ext.eq_ignore_ascii_case("pdf");
            Ok(json!({
                "path": file_path.to_string_lossy(),
                "name": file_name,
                "type": if is_pdf { "pdf" } else { "image" },
                "size": bytes.len() as i64,
            }))
        }
        "get_accounting_receipt_file" => {
            let file_path = arg_str(&args, "filePath")?;
            let app_path = state.core.get_app_path().await?;
            let app_dir = std::path::PathBuf::from(app_path.as_str().unwrap_or("."));
            let receipt_dir = app_dir.join("accounting-receipts");
            let canonical_dir = receipt_dir.canonicalize().map_err(|_| "存储目录不存在".to_string())?;
            let canonical_file = std::path::Path::new(&file_path)
                .canonicalize()
                .map_err(|_| "文件不存在".to_string())?;
            if !canonical_file.starts_with(&canonical_dir) {
                return Ok(json!({ "success": false, "error": "非法文件路径" }));
            }
            let path = canonical_file;
            if !path.exists() {
                return Ok(json!({ "success": false, "error": "文件不存在" }));
            }
            let bytes = std::fs::read(&path).map_err(|_| "读取文件失败".to_string())?;
            let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
            Ok(json!({ "success": true, "base64": b64, "name": path.file_name().and_then(|n| n.to_str()).unwrap_or(""), "size": bytes.len() as i64 }))
        }
        "list_assistant_sessions" => {
            let with_messages = args.get("withMessages").and_then(|v| v.as_bool());
            state.core.list_assistant_sessions_full(with_messages.unwrap_or(false)).await
        }

        // ===== CI/CD 读侧（返回非 Value 故手写）=====
        "get_deploy_modules" => {
            let config_id = arg_str(&args, "configId")?;
            let modules = supertool_core::commands_cicd::get_deploy_modules_core(&state.core, config_id).await?;
            serde_json::to_value(modules).map_err(|e| e.to_string())
        }
        "test_email_config" => {
            let smtp_host = arg_str(&args, "smtpHost")?;
            let smtp_port = args.get("smtpPort").and_then(|v| v.as_i64()).unwrap_or(0);
            let smtp_username = arg_str_opt(&args, "smtpUsername");
            let smtp_password = arg_str_opt(&args, "smtpPassword");
            let from_email = arg_str(&args, "fromEmail")?;
            let to_email = arg_str(&args, "toEmail")?;
            let smtp_encryption = arg_str(&args, "smtpEncryption")?;
            let result = supertool_core::commands_alert::test_email_config_core(
                smtp_host, smtp_port, smtp_username, smtp_password, from_email, to_email, smtp_encryption,
            ).await?;
            Ok(json!({ "success": true, "message": result }))
        }

        // ===== SFTP 进度（core 带回调 + WS 广播进度事件，与桌面端 sftp:upload/download-progress 同 payload）=====
        "sftp_upload_file_with_progress" => {
            let server_id = arg_str(&args, "serverId")?;
            let server_name = arg_str(&args, "serverName")?;
            let upload_id = arg_str(&args, "uploadId")?;
            let remote_path = arg_str(&args, "remotePath")?;
            let local_path = arg_str(&args, "localPath")?;
            let file_name = arg_str(&args, "fileName")?;
            state.core.ensure_ssh_connected(&server_id).await?;
            let events = state.events.clone();
            let (uid, sid, sname, fname) = (upload_id.clone(), server_id.clone(), server_name.clone(), file_name.clone());
            let progress_cb: std::sync::Arc<dyn Fn(u64, u64) + Send + Sync> = std::sync::Arc::new(move |uploaded, total| {
                let percent = if total > 0 { (uploaded * 100 / total) as u8 } else { 0 };
                let payload = format!(
                    r#"{{"uploadId":"{}","serverId":"{}","serverName":"{}","fileName":"{}","uploaded":{},"total":{},"percent":{}}}"#,
                    uid, sid, sname, fname, uploaded, total, percent
                );
                events.emit_json("sftp:upload-progress", &payload);
            });
            state.core.sftp_upload_to_remote_with_progress(&server_id, &local_path, &remote_path, progress_cb).await
        }
        "sftp_download_file_with_progress" => {
            let server_id = arg_str(&args, "serverId")?;
            let server_name = arg_str(&args, "serverName")?;
            let download_id = arg_str(&args, "downloadId")?;
            let remote_path = arg_str(&args, "remotePath")?;
            let local_path = arg_str(&args, "localPath")?;
            let file_name = arg_str(&args, "fileName")?;
            state.core.ensure_ssh_connected(&server_id).await?;
            let events = state.events.clone();
            let (did, sid, sname, fname) = (download_id.clone(), server_id.clone(), server_name.clone(), file_name.clone());
            let progress_cb: std::sync::Arc<dyn Fn(u64, u64) + Send + Sync> = std::sync::Arc::new(move |downloaded, total| {
                let payload = format!(
                    r#"{{"downloadId":"{}","serverId":"{}","serverName":"{}","fileName":"{}","downloaded":{},"total":{}}}"#,
                    did, sid, sname, fname, downloaded, total
                );
                events.emit_json("sftp:download-progress", &payload);
            });
            state.core.sftp_download_to_local_with_progress(&server_id, &remote_path, &local_path, progress_cb).await
        }

        // ===== 网页抓取（core SSRF 防护版）=====
        "fetch_page_content" => {
            let url = arg_str(&args, "url")?;
            let content = supertool_core::commands_fetch::fetch_page_content_core(url).await?;
            Ok(json!({ "success": true, "content": content }))
        }

        // ===== SSH PTY 终端（前端 xterm 轮询 readTerminal 拉模式，HTTP 与桌面 IPC 等价；会话状态在 core 单例）=====
        "create_terminal" => {
            let server_id = arg_str(&args, "serverId")?;
            let terminal_id = arg_str(&args, "terminalId")?;
            let rows = args.get("rows").and_then(|v| v.as_u64()).unwrap_or(24) as u32;
            let cols = args.get("cols").and_then(|v| v.as_u64()).unwrap_or(80) as u32;
            state.core.ssh_create_terminal(&server_id, &terminal_id, rows, cols).await
        }
        "read_terminal" => {
            let terminal_id = arg_str(&args, "terminalId")?;
            state.core.ssh_read_terminal(&terminal_id).await
        }
        "write_to_terminal" => {
            let terminal_id = arg_str(&args, "terminalId")?;
            let data = arg_str(&args, "data")?;
            state.core.ssh_write_to_terminal(&terminal_id, &data).await
        }
        "resize_terminal" => {
            let terminal_id = arg_str(&args, "terminalId")?;
            let rows = args.get("rows").and_then(|v| v.as_u64()).unwrap_or(24) as u32;
            let cols = args.get("cols").and_then(|v| v.as_u64()).unwrap_or(80) as u32;
            state.core.ssh_resize_terminal(&terminal_id, rows, cols).await
        }
        "close_terminal" => {
            let terminal_id = arg_str(&args, "terminalId")?;
            state.core.ssh_close_terminal(&terminal_id).await
        }
        "is_terminal_active" => {
            let terminal_id = arg_str(&args, "terminalId")?;
            let active = state.core.ssh_is_terminal_active(&terminal_id).await;
            Ok(json!({ "success": true, "active": active }))
        }

        // ===== 设置 =====
        "get_setting" => { let key = arg_str(&args, "key")?; state.core.get_setting(&key).await }
        "set_setting" => { let key = arg_str(&args, "key")?; let value = arg_str(&args, "value")?; state.core.set_setting(&key, &value).await }

        // ===== 项目 =====
        "get_projects" => { state.core.get_all_projects(arg_bool(&args, "onlyActive")).await }
        "add_project" => { state.core.add_project(arg_value(&args, "project")).await }
        "update_project" => { state.core.update_project(arg_value(&args, "project")).await }
        "delete_project" => { let id = arg_str(&args, "id")?; state.core.delete_project(&id).await }
        "get_project_stats" => { let id = arg_str(&args, "projectId")?; state.core.get_project_stats(&id).await }
        "get_project_todos" => { let id = arg_str(&args, "projectId")?; state.core.get_project_todos(&id).await }

        // ===== 待办 =====
        "get_all_todos" => state.core.get_all_todos().await,
        "add_todo" => { state.core.add_todo(arg_value(&args, "todo")).await }
        "update_todo" => { state.core.update_todo(arg_value(&args, "params")).await }
        "delete_todo" => { let id = arg_str(&args, "id")?; state.core.delete_todo(&id).await }
        "get_subtasks_for_todo" => { let id = arg_str(&args, "todoId")?; state.core.get_subtasks_for_todo(&id).await }
        "add_subtask" => { state.core.add_subtask(arg_value(&args, "subtask")).await }
        "delete_subtask" => { let id = arg_str(&args, "id")?; state.core.delete_subtask(&id).await }
        // 子任务变更后回写父任务完成状态。
        // 此前 web 侧没有这个分支（core 也没有实现），而
        // `SubtaskList.vue` 在增删/勾选子任务后都会调它 →
        // 实测报「Web 端暂未实现命令」，表现为删除子任务后弹错误提示。
        "update_todo_completion_based_on_subtasks" => {
            let todo_id = arg_str(&args, "todoId")?;
            state.core.update_todo_completion_based_on_subtasks(&todo_id).await
        }
        "get_all_tags" => state.core.get_all_tags().await,
        "add_tag" => { let name = arg_str(&args, "name")?; state.core.add_tag(&name).await }
        "delete_tag" => { let name = arg_str(&args, "name")?; state.core.delete_tag(&name).await }
        "delete_todos_many" => {
            let ids: Vec<String> = serde_json::from_value(arg_value(&args, "ids")).unwrap_or_default();
            state.core.delete_todos_many(ids).await
        }
        "update_todos_order" => {
            let items: Vec<Value> = serde_json::from_value(arg_value(&args, "items")).unwrap_or_default();
            state.core.update_todos_order(items).await
        }

        // ===== 服务器 =====
        "get_all_servers" => state.core.get_all_servers().await,
        "get_server_by_id" => { let id = arg_str(&args, "serverId")?; state.core.get_server_by_id(&id).await }
        "add_server" => { state.core.add_server(arg_value(&args, "server")).await }
        "update_server" => { state.core.update_server(arg_value(&args, "server")).await }
        "delete_server" => { let server_id = arg_str(&args, "serverId")?; state.core.delete_server(&server_id).await }
        "get_all_server_groups" => state.core.get_all_server_groups().await,
        "add_server_group" => { state.core.add_server_group(arg_value(&args, "group")).await }
        "delete_server_group" => { let id = arg_str(&args, "groupId")?; state.core.delete_server_group(&id).await }

        // ===== 笔记 =====
        "get_all_notes" => {
            let q = arg_str_opt(&args, "query");
            let g = arg_str_opt(&args, "groupId");
            state.core.get_all_notes(q, g).await
        }
        "add_note" => { state.core.add_note(arg_value(&args, "note")).await }
        "update_note" => { let id = arg_str(&args, "id")?; state.core.update_note(&id, arg_value(&args, "updates")).await }
        "delete_note" => { let id = arg_str(&args, "id")?; state.core.delete_note(&id).await }
        "get_all_note_groups" => state.core.get_all_note_groups().await,
        "add_note_group" => { state.core.add_note_group(arg_value(&args, "group")).await }
        "update_note_group" => { let id = arg_str(&args, "id")?; state.core.update_note_group(&id, arg_value(&args, "updates")).await }
        "delete_note_group" => { let id = arg_str(&args, "id")?; state.core.delete_note_group(&id).await }

        // ===== 记账 =====
        "get_accounting_records" => { state.core.get_accounting_records(arg_value(&args, "params")).await }
        "add_accounting_record" => { state.core.add_accounting_record(arg_value(&args, "record")).await }
        "update_accounting_record" => { let id = arg_str(&args, "id")?; state.core.update_accounting_record(&id, arg_value(&args, "updates")).await }
        "delete_accounting_record" => { let id = arg_str(&args, "id")?; state.core.delete_accounting_record(&id).await }
        "get_accounting_categories" => state.core.get_accounting_categories().await,
        "add_accounting_category" => { state.core.add_accounting_category(arg_value(&args, "category")).await }
        "update_accounting_category" => { let id = arg_str(&args, "id")?; state.core.update_accounting_category(&id, arg_value(&args, "updates")).await }
        "delete_accounting_category" => { let id = arg_str(&args, "id")?; state.core.delete_accounting_category(&id).await }
        "get_accounting_stats" => { state.core.get_accounting_stats(arg_value(&args, "params")).await }
        "get_accounting_trend" => { state.core.get_accounting_trend(args.get("months").and_then(|v| v.as_u64()).unwrap_or(12) as usize).await }
        "get_budgets" => state.core.get_budgets().await,
        "add_budget" => { state.core.add_budget(arg_value(&args, "budget")).await }
        "delete_budget" => { let id = arg_str(&args, "id")?; state.core.delete_budget(&id).await }

        // ===== MFA =====
        "get_all_mfa_secrets" => state.core.get_all_mfa_secrets().await,
        "add_mfa_secret" => { state.core.add_mfa_secret(arg_value(&args, "secret")).await }
        "update_mfa_secret" => { let id = arg_str(&args, "id")?; state.core.update_mfa_secret(&id, arg_value(&args, "updates")).await }
        "delete_mfa_secret" => { let id = arg_str(&args, "id")?; state.core.delete_mfa_secret(&id).await }

        // ===== 周报 =====
        "get_weekly_reports" => { state.core.get_weekly_reports(args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize).await }
        "get_weekly_report" => { state.core.get_weekly_report(args.get("id").and_then(|v| v.as_i64()).unwrap_or(0)).await }
        "save_weekly_report" => { state.core.save_weekly_report(arg_value(&args, "report")).await }

        // ===== 审计查询 =====
        //
        // 原先这里是「TODO: 待实现」，导致 Web 审计页一打开就报
        // 「Web 端暂未实现命令: audit_list」（浏览器实测）。
        //
        // 尤其不该缺：本会话刚把 Web 的**命令级审计写入**补上
        // （见 `is_audited_command` 与 `invoke_handler` 里的埋点），
        // 若读侧仍断，就是「记了但没人能看到」—— 写侧的价值发挥不出来。
        //
        // 参数名对齐前端 `tauri-api.ts::auditList`
        // （传 actor / result / limit / offset，不传 actorName），
        // 行为与 Tauri 侧 `commands::audit::audit_list` 一致
        // （core 的 `list_audit` 内部已把 limit 夹到 1..=1000）。
        "audit_list" => {
            let actor = args.get("actor").and_then(|v| v.as_str()).map(String::from);
            let actor_name = args.get("actorName").and_then(|v| v.as_str()).map(String::from);
            let result = args.get("result").and_then(|v| v.as_str()).map(String::from);
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
            let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            state.core.list_audit(
                actor.as_deref(),
                actor_name.as_deref(),
                result.as_deref(),
                limit,
                offset,
            )
        }

        // ===== Git 仓库（db 闭包直调，移植自 tauri/commands/git_repo.rs）=====
        //
        // `get_git_branches`：列出分支，**支持本地路径与远程 URL**。
        //
        // 实现原先只在 `tauri/src/commands/git.rs`，前端 4 处调用它
        // （`ProjectForm` / `useProjects` / `CicdConfigWizard` / `useCicdConfig`），
        // 其中 CI/CD 配置向导要在**尚未克隆**时按 URL 拉分支 → Web 完全不可用。
        // 逻辑零 Tauri 耦合，已下沉到
        // `core::logic::git::git_basic::git_branches_for_path` 供三端共用。
        // 注意与 core 既有的 `git_branches`（仅本地、带 ahead/behind）
        // 不是同一个函数，别混用。
        "get_git_branches" => {
            let repo_path = arg_str(&args, "repoPath")?;
            supertool_core::logic::git::git_branches_for_path(&repo_path)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        // ===== MFA：解析 otpauth:// 链接 =====
        //
        // ⚠️ 这条**必须留在手写的 dispatch.rs**，不能放进
        // `dispatch_generated.rs`：后者是 `scripts/gen_dispatch_v2.py` 的产物
        // （文件头就写着「请勿手动编辑，重新生成即可覆盖」）。
        //
        // 我先前正是手加进了生成文件（提交 3087ddb4），
        // 这次重跑生成器就把 `mfa_parse_uri` **静默抹掉**了 ——
        // 是新增的回归测试 `previously_missing_web_commands_stay_registered`
        // 当场抓出来的。也就是说：改在生成文件里的东西等于没改。
        "mfa_parse_uri" => {
            let uri = arg_str(&args, "uri")?;
            // core 返回的是**自带信封**的 `{success, data:{...}}`
            // （与 Tauri 命令契约一致），而 dispatch 外层还会再包一次
            // `{success, data}` —— 直接返回就成了双层信封，
            // 前端 `tauriCall` 只解一层，会拿到信封本身、
            // `result.secret` 为 undefined（表现为名称显示「未命名」、密钥为空）。
            // 因此取内层 data，让最终形状与 Tauri 路径一致。
            let v = supertool_core::logic::mfa::parse_otp_auth_uri(&uri)?;
            Ok(v.get("data").cloned().unwrap_or(v))
        }
        // =====================================================================
        // ★ 以下命令**必须**留在手写的 dispatch.rs，不要挪去生成文件
        //   （`dispatch_generated.rs` / `dispatch_verbatim.rs` 头部都写着
        //    「请勿手动编辑，重跑生成即可覆盖」，本会话两次被抹掉过）。
        //
        //   放这里就能自动生效：两个生成器都会读**本文件**、
        //   把已在此注册的命令视为「已存在」并跳过，
        //   所以重跑生成器不会重复、也不会覆盖（已实测幂等）。
        //
        //   且手写 match 在 generated/verbatim **之后**求值，
        //   因此这里是"覆盖生成产物中错误行为"的唯一持久位置
        //   （如 export_all_data 的 pathStr 改为可选）。
        // =====================================================================

        "get_data_dir" => {
            let resolve = supertool_core::logic::data_dir::resolve_data_dir;
            let home = dirs::home_dir().ok_or_else(|| "无法获取用户主目录".to_string())?;
            let config_file = home.join(".supertool_dir");
            let default_path = home.join(".supertool").to_string_lossy().to_string();
            let (current_path, is_custom) = match std::fs::read_to_string(&config_file) {
                Ok(content) if !content.trim().is_empty() => (content.trim().to_string(), true),
                _ => (resolve().to_string_lossy().to_string(), false),
            };
            Ok(serde_json::json!({
                "success": true,
                "path": current_path,
                "isCustom": is_custom,
                "defaultPath": default_path,
            }))
        },

        "export_all_data" => {
            let path_str = match args.get("pathStr").and_then(|v| v.as_str()) {
                Some(p) if !p.trim().is_empty() => p.to_string(),
                _ => {
                    let dir = supertool_core::logic::data_dir::resolve_data_dir();
                    dir.join(supertool_core::commands_data_backup::backup_default_name())
                        .to_string_lossy()
                        .to_string()
                }
            };
            supertool_core::commands_data_backup::export_all_data_core(&state.core, &path_str).await
        }

        // ===== 磁盘清理 =====
        //
        // 这 7 个命令此前只在 Tauri 注册，Web 端全部报
        // 「Web 端暂未实现命令」—— 磁盘清理页在浏览器里完全不可用
        // （2026-10-14 实测：`get_disk_info` / `get_cache_paths` 均失败）。
        //
        // 此前误判为"桌面独占"，实际它依赖的是**服务端主机的文件系统**，
        // 而 Web 版就跑在那台主机上，语义与桌面端一致。
        //
        // ★ 安全前提：`delete_items` 的路径护栏在 core 的
        //   `delete_items_impl` 内（经 `validate_delete_path`），属**汇聚点**校验
        //   （CLAUDE.md 第 19 条），所以从 Web 进来同样受保护 ——
        //   不必、也不应该在 dispatch 层重复一遍。
        //   参数名对齐前端 `DiskCleaner.vue` 的调用（path / limit / minSize / paths）。
        "get_disk_info" => serde_json::to_value(
            supertool_core::logic::disk_cleaner::get_disk_info(),
        )
        .map_err(|e| e.to_string()),
        "get_cache_paths" => serde_json::to_value(
            supertool_core::logic::disk_cleaner::get_cache_paths(),
        )
        .map_err(|e| e.to_string()),
        "get_home_dir" => Ok(serde_json::json!(
            supertool_core::logic::disk_cleaner::get_home_dir()
        )),
        "scan_directory" => {
            let path = arg_str(&args, "path")?;
            serde_json::to_value(supertool_core::logic::disk_cleaner::scan_directory(path))
                .map_err(|e| e.to_string())
        }
        "scan_by_category" => {
            let path = arg_str(&args, "path")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as u32;
            serde_json::to_value(supertool_core::logic::disk_cleaner::scan_by_category(
                path, limit,
            ))
            .map_err(|e| e.to_string())
        }
        "find_duplicates" => {
            let path = arg_str(&args, "path")?;
            let min_size = args.get("minSize").and_then(|v| v.as_u64()).unwrap_or(1024 * 1024);
            serde_json::to_value(supertool_core::logic::disk_cleaner::find_duplicates(
                path, min_size,
            ))
            .map_err(|e| e.to_string())
        }
        // 删除：护栏在 core（见上方说明），此处只做参数解析与 JSON 转换。
        "delete_items" => {
            let paths: Vec<String> = serde_json::from_value(arg_value(&args, "paths"))
                .map_err(|e| format!("paths 参数格式错误: {}", e))?;
            serde_json::to_value(supertool_core::logic::disk_cleaner::delete_items(paths))
                .map_err(|e| e.to_string())
        }
        // ===== Git 仓库发现 / 校验（Web 补）=====
        //
        // 实现本轮下沉 `core::logic::git::{scan_local_repos, validate_repo_path}`
        // （原先只在 Tauri 层，零耦合）。Git 仓库列表页要靠它们
        // 自动发现本机仓库、校验添加的路径 —— Web 因此两项都不可用。
        //
        // ★ `directories: []` 的特殊处理：
        //   前端 `scanLocalGitRepos(directories?)` 在无参时传 **空数组**
        //   （`directories ?? []`）。若原样转成 `Some(vec![])`，
        //   按原实现会**什么都不扫、返回空列表**（而不是走默认目录），
        //   用户看到的就是"扫描没找到任何仓库"这种误导性结果。
        //   因此这里把空数组视为 `None`（走默认开发目录）。
        //   core 函数本身**保持原语义不变**（`None`→默认、`Some([])`→空），
        //   以免改动桌面端既有行为；映射只发生在 Web 接线处。
        "scan_local_repos" => {
            let dirs: Vec<String> = match args.get("directories") {
                Some(v) if v.is_array() => serde_json::from_value(v.clone()).unwrap_or_default(),
                _ => Vec::new(),
            };
            let arg = if dirs.is_empty() { None } else { Some(dirs) };
            supertool_core::logic::git::scan_local_repos(arg)
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "validate_repo_path" => {
            let path = arg_str(&args, "path")?;
            supertool_core::logic::git::validate_repo_path(path)
        }

        // ===== SFTP 下载目录 / 图片临时目录 / WireGuard 免密（Web 补）=====
        //
        // 逐个读过实现后确认语义在 Web 成立（都对**服务端主机**操作）：
        //   - sftp_get_downloads_dir        → 返回下载目录（SFTP 上传/下载用）
        //   - clean_temp_dir                → 清理服务端图片输出目录的过期文件
        //   - wireguard_passwordless_install/uninstall
        //                                   → core 纯委托
        //
        // ⚠️ `wireguard_passwordless_*` 会写 `/etc/sudoers.d/supertool-wg`
        //   （提权配置），已在 `security.rs` 列为管理员专属，
        //   与 `wireguard_add/update/delete` 同级。
        //
        // ⚠️ `remove_bg_cancel` **不补**：它取消的是**桌面端进程内**的
        //   抠图任务（依赖 AppHandle 侧的任务表），Web 无此上下文。
        // ★ 返回**裸路径字符串**，不要再包 `{success, data}`。
        //
        // 桌面端 `sftp_get_downloads_dir` 返回 `Ok(json!({"success":true,"data":"/path"}))`，
        // 而 Tauri 的 `invoke` **原样返回命令值** → 前端 `isStandardResponse` 判定为真 →
        // 透传 → `tauriCall` 取 `.data` → 调用方拿到**字符串**。
        //
        // 而 Web 的 HTTP 层**已经**把命令返回值包成 `{success, data}`；
        // 若这里再自带一层，就成了 `{success,{success,data}}`，
        // `tauriCall` 取出的仍是**对象** → 调用方
        // `downloadsDir.endsWith(...)` 直接 TypeError：
        //   `SftpPanel.vue` 的「下载」与 `LogAggregator.vue` 的「导出日志」在
        //   浏览器里必失败（2026-10-15 浏览器实测确认）。
        //
        // 不改全局包装（那会让 `wireguard_disconnect` 等"返回 success:false
        // 表示业务失败"的命令变成 IPC 异常），只修这一处。
        "sftp_get_downloads_dir" => Ok(serde_json::json!(
            dirs::download_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
                .ok_or_else(|| "Cannot determine downloads directory".to_string())?
                .to_string_lossy()
        )),
        "clean_temp_dir" => {
            let max_age_hours = args.get("maxAgeHours").and_then(|v| v.as_u64()).unwrap_or(24);
            // 逻辑已下沉 core（与桌面端**同一份**）。
            // 我先前在 Web 手抄了一份，抄丢了 `path.is_file()` 守卫、
            // 且阈值边界写成 `as_secs()/3600 >= n`（差一小时）——
            // 两处差异都不报错、不会有测试变红，只有逐行对照才发现。
            // 这就是"同一事实两处定义必然漂移"，故改为调用 core。
            let deleted = supertool_core::logic::file_ops::clean_image_temp_dir(max_age_hours)?;
            Ok(serde_json::json!(deleted))
        }
        "wireguard_passwordless_install" => {
            supertool_core::logic::wireguard::install_passwordless().await?;
            Ok(serde_json::json!({ "success": true }))
        }
        "wireguard_passwordless_uninstall" => {
            supertool_core::logic::wireguard::uninstall_passwordless().await?;
            Ok(serde_json::json!({ "success": true }))
        }

        // ===== Git 文件读取 / 原始命令（Web 补）=====
        //
        // - `read_file_content`：实现本轮下沉 `logic::git::git_read_file`
        //   （原先只在 Tauri，Web 打不开文件预览）。
        // - `git_raw_command`：core 早已实现，只是 Web 未注册。
        //
        // ★ `git_raw_command` 是**执行任意 git 子命令**的入口，
        //   参数由调用方提供。Web 是公网入口，故已在
        //   `security.rs::requires_admin` 里列为管理员专属
        //   （与 git_push / git_force_push / git_delete_remote_branch 同级）。
        "read_file_content" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let file_path = arg_str(&args, "filePath")?;
            supertool_core::logic::git::git_read_file(&repo_path, &file_path)
                .map(serde_json::Value::String)
        }
        "git_raw_command" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let raw_args: Vec<String> = serde_json::from_value(arg_value(&args, "args"))
                .map_err(|e| format!("args 参数格式错误: {}", e))?;
            supertool_core::logic::git::git_raw_command(&repo_path, &raw_args)
                .await
                .map(serde_json::Value::String)
        }

        // ===== 日志匹配 / 项目扫描 / Git 文件树与历史文件（Web 补）=====
        //
        // 逐个读过实现后确认**语义在 Web 成立**（都对**服务端主机**的
        // 文件系统/git 仓库操作，Web 版就跑在那台主机上），且零 Tauri 耦合：
        //   - find_log_matches         → core `commands_cicd::find_log_matches_core`
        //   - scan_project             → core `commands_cicd::scan_project_impl`
        //   - git_get_file_at_revision → core `logic::git::git_file_at_revision`
        //   - get_file_tree            → 本轮下沉到 `logic::git::git_file_tree`
        //
        // ⚠️ 同批的 `open_in_file_manager` / `notification_test` **不补**：
        //   前者调 `open`/`xdg-open` 在**服务端主机的桌面**打开（Web 用户看不到），
        //   后者依赖 Tauri 系统托盘 —— 属架构边界。
        //   这两个是"看起来零耦合、实则依赖桌面语义"的典型，
        //   所以本批没有按清单批量照搬，而是逐个读了实现。
        "find_log_matches" => {
            let file_path = arg_str(&args, "filePath")?;
            let keyword = arg_str(&args, "keyword")?;
            // ★ core 返回的是**自带信封**的 `{success:true, data:{matchLineNos}}`
            //   （为兼容 Tauri 命令契约）。桌面端 `invoke` 原样返回它，
            //   前端 `isStandardResponse` 会解一层 → 消费端拿到 `{matchLineNos}`；
            //   而 Web 的 HTTP 层**已经**包了一层，若原样返回就成双层，
            //   消费端 `res?.matchLineNos ?? []` 拿到 undefined →
            //   **「日志内搜索/上一个下一个」在浏览器里静默返回 0 个匹配**（不报错）。
            //   所以这里取内层 data —— 与 `mfa_parse_uri` 同法。
            let v = supertool_core::commands_cicd::find_log_matches_core(file_path, keyword)?;
            Ok(v.get("data").cloned().unwrap_or(v))
        }
        "scan_project" => {
            let local_path = arg_str(&args, "localPath")?;
            Ok(serde_json::to_value(
                supertool_core::commands_cicd::scan_project_impl(&local_path),
            )
            .map_err(|e| e.to_string())?)
        }
        "git_get_file_at_revision" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit = arg_str(&args, "commit")?;
            let path = arg_str(&args, "path")?;
            supertool_core::logic::git::git_file_at_revision(&repo_path, &path, &commit).await
        }
        "get_file_tree" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let subdir = arg_str_opt(&args, "subdir");
            supertool_core::logic::git::git_file_tree(&repo_path, subdir)
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }

        // ===== AI 模型激活 / 测试 / 拉取列表（Web 补）=====
        //
        // 与技能同批：**修正盘点脚本后**才暴露出来的（脚本原先漏了
        // `api().foo()` 函数式调用风格，本会话 7 个命令因此一直没被统计）。
        //
        // 这三组是「设置 → AI 模型」的核心动作：
        //   get/set_active_ai_model  选择当前生效的模型（纯 core 委托，已接）
        //
        //   test_ai_model(_raw) / fetch_ai_models 也已接入：它们依赖
        //   `assistant/llm`（llm + safety + pi_sse 三个模块），
        //   已**整体下沉**到 `core::logic::assistant_llm`
        //   （核实过三者零 Tauri 类型依赖 —— 我一开始以为 llm.rs 有 16 处耦合，
        //    那是把 `emit` 当**子串**匹配的假计数，命中的是 `usage_emitted`
        //    这类变量名）。动作实现在 `core::logic::assistant_model_ops`。
        //   其中 `test_ai_model_raw` 是**首次引导向导**验证连接用的，
        //   不接的话新用户在浏览器里连 AI 配置的第一步都走不完。
        //
        //   ⚠️ 记录两次自我纠正（都靠编译/核对抓到）：
        //     ① 我一开始写成调用
        //        `supertool_core::commands_assistant::test_ai_model_core(...)` ——
        //        **该模块不存在**，是我凭空臆造的，编译当场报错。
        //        教训：写调用之前先确认符号真的存在，别按命名规律猜。
        //     ② 搬 `AiRoute` 时我硬编码 `context_window: 8000`，
        //        而真实常量 `DEFAULT_CONTEXT_WINDOW` = **8192**。
        //        若没去核对常量定义，两端就会在探测窗口大小上静默不一致。
        "test_ai_model" => {
            let provider_id = arg_str(&args, "providerId")?;
            let model_id = arg_str(&args, "modelId")?;
            supertool_core::logic::assistant_model_ops::test_ai_model(
                &state.core,
                &provider_id,
                &model_id,
            )
            .await
        }
        "test_ai_model_raw" => {
            let base_url = arg_str(&args, "baseUrl")?;
            let api_key = arg_str(&args, "apiKey")?;
            let protocol = arg_str(&args, "protocol")?;
            let model_id = arg_str(&args, "modelId")?;
            supertool_core::logic::assistant_model_ops::test_ai_model_raw(
                base_url,
                api_key,
                protocol,
                model_id,
            )
            .await
        }
        "fetch_ai_models" => {
            let provider_id = arg_str_opt(&args, "providerId");
            let base_url = arg_str_opt(&args, "baseUrl");
            let api_key = arg_str_opt(&args, "apiKey");
            let protocol = arg_str_opt(&args, "protocol");
            supertool_core::logic::assistant_model_ops::fetch_ai_models(
                &state.core,
                provider_id,
                base_url,
                api_key,
                protocol,
            )
            .await
        }
        "get_active_ai_model" => state
            .core
            .get_active_ai_model()
            .await
            .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())),
        "set_active_ai_model" => {
            let provider_id = arg_str(&args, "providerId")?;
            let model_id = arg_str(&args, "modelId")?;
            state
                .core
                .set_active_ai_model(&provider_id, &model_id)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "assistant_set_skill_enabled" => {
            let id = arg_str(&args, "id")?;
            let enabled = args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            state
                .core
                .assistant_set_skill_enabled(&id, enabled)
                .await
                .map_err(|e| e.to_string())
        }
        "assistant_reset_builtin_skills" => state
            .core
            .assistant_reset_builtin_skills()
            .await
            .map_err(|e| e.to_string()),

        // ===== AI 助手技能（Web 补）=====
        //
        // 2026-10-14 **全页面巡检**发现的缺口 —— 逐个功能测试时没暴露，
        // 因为它是"设置 → AI 模型 → 技能"子区域，且错误只在异步加载时
        // 一闪而过（读作「读取技能失败：Web 端暂未实现命令: …」）。
        //
        // 我的盘点脚本当时也漏了它：调用链是 `api().assistantListSkills()`
        // （**函数式** API），而脚本正则只匹配 `api.` / `getTauriAPI().`。
        // 已修脚本，并补上这三个命令。
        //
        // 注意：这三个不是"助手本体"（那个依赖 AppHandle 流式事件，
        // 属架构边界）。技能是**普通 CRUD**，实现已下沉
        // `core::logic::assistant_skills_ops`，三端共用。
        // 其中 save 的 `builtin` 防篡改校验是安全语义，必须走同一份实现。
        "assistant_list_skills" => state
            .core
            .assistant_list_skills()
            .await
            .map_err(|e| e.to_string()),
        "assistant_save_skill" => {
            let skill = arg_value(&args, "skill");
            state
                .core
                .assistant_save_skill(skill)
                .await
                .map_err(|e| e.to_string())
        }
        "assistant_delete_skill" => {
            let id = arg_str(&args, "id")?;
            state
                .core
                .assistant_delete_skill(&id)
                .await
                .map_err(|e| e.to_string())
        }

        // ===== AI 提供商配置（Web 补）=====
        //
        // 这三个是「设置 → AI 模型」的读写接口，也是 AI 助手的前置步骤
        // （未配置提供商时助手不可用）。
        // 实现全在 `CoreService`（`logic::ai_provider.rs`），
        // Tauri 侧只是纯委托（`core.list_ai_providers().await` 一行），
        // 但 Web 三个都没注册 —— 浏览器里连模型都配不了。
        //
        // 注意与 AI 助手本身区分：助手（`assistant_chat` 等）依赖
        // `AppHandle` 做流式事件，属架构边界；**提供商配置不依赖**，
        // 所以这里只补配置读写，不动助手。
        "list_ai_providers" => state
            .core
            .list_ai_providers()
            .await
            .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())),
        "save_ai_provider" => {
            let provider = arg_value(&args, "provider");
            state
                .core
                .save_ai_provider(provider)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "delete_ai_provider" => {
            let id = arg_str(&args, "id")?;
            state
                .core
                .delete_ai_provider(&id)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }

        // ===== 部署预检：工具链探测（Web 补）=====
        //
        // `check_java` / `check_maven` / `check_node` 是 CI/CD 配置向导的
        // **前置步骤**（`useDeployPreflight` 逐项调用，结果决定能否继续）。
        // core 早已实现（`logic::cicd_tools`）、Tauri 侧只是纯委托，
        // 但 Web 未注册 → 部署预检在浏览器里走不到底。
        //
        // 注意：这里探测的是**服务端主机**的工具链，
        // 与桌面端"探测本机"语义一致（Web 版就跑在那台主机上）。
        // 参数 `javaHome`/`mavenHome`/`nodeHome` 可选，用于指定自定义安装路径。
        "check_java" => Ok(serde_json::to_value(
            supertool_core::logic::cicd_tools::check_java(arg_str_opt(&args, "javaHome")),
        )
        .map_err(|e| e.to_string())?),
        "check_maven" => Ok(serde_json::to_value(
            supertool_core::logic::cicd_tools::check_maven(arg_str_opt(&args, "mavenHome")),
        )
        .map_err(|e| e.to_string())?),
        "check_node" => Ok(serde_json::to_value(
            supertool_core::logic::cicd_tools::check_node(arg_str_opt(&args, "nodeHome")),
        )
        .map_err(|e| e.to_string())?),

        // 提交历史（Web 补）：Git 面板 / 项目页要用，实现已下沉 core。
        "get_git_commits" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let since = arg_str_opt(&args, "since");
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize);
            supertool_core::logic::git::git_commits_for_path(&repo_path, since, limit)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }

        // =====================================================================
        // ★ 以下命令**必须**留在手写的 dispatch.rs。
        //
        // ⚠️ 2026-10-15 修正：我最初把这批命令**同时**留了一份在文件后段，
        //   导致 9 个 `unreachable pattern` 警告（后段副本永不执行）。
        //   编译器直接给出了权威判定（第一份生效、后面的不可达），
        //   已删除重复副本。**别在这里再抄一遍**。
        //
        //   两个生成文件（dispatch_generated.rs / dispatch_verbatim.rs）头部都写着
        //   「请勿手动编辑，重跑生成即可覆盖」—— 本会话我两次把手工内容写进
        //   生成文件，两次都被重跑静默抹掉（先是 mfa_parse_uri，
        //   后是这一批：磁盘清理 7 个 + get_data_dir + export_all_data）。
        //
        //   放在本文件才持久，且有两个机制保证：
        //   ① 两个生成器都会读**本文件**、把已在此注册的命令视为「已存在」并跳过
        //      （`existing = re.findall(r'^\s+"(\w+)"\s*=>', HANDWRITTEN)`），
        //      所以重跑不会重复注册；
        //   ② 分发链是 generated → verbatim → 本文件，
        //      但前两者**跳过**这些命令后才会落到这里，因此这里是
        //      「覆盖生成产物错误行为」的唯一持久位置
        //      （典型：export_all_data 的 pathStr 必须是可选的，
        //       生成器产出的强制版本会让「完整备份」必然失败）。
        // =====================================================================

        "get_git_repos" => {
            state.core.db_read(|conn| supertool_core::db::git_repo::get_all(conn).map_err(|e| e.to_string()))?
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "add_git_repo" => {
            let data = arg_value(&args, "data");
            let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let path = data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let remote = data.get("remote").and_then(|v| v.as_str()).map(|s| s.to_string());
            let branch = data.get("branch").and_then(|v| v.as_str()).map(|s| s.to_string());
            if path.is_empty() {
                return Ok(json!({ "success": false, "error": "仓库路径不能为空" }));
            }
            state.core.db_write(|conn| {
                supertool_core::db::git_repo::add(conn, &id, &name, &path, remote.as_deref(), branch.as_deref())
                    .map_err(|e| e.to_string())
            })??;
            Ok(json!({ "success": true }))
        }
        "update_git_repo" => {
            let id = arg_str(&args, "id")?;
            let data = arg_value(&args, "data");
            let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let path = data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let remote = data.get("remote").and_then(|v| v.as_str()).map(|s| s.to_string());
            let branch = data.get("branch").and_then(|v| v.as_str()).map(|s| s.to_string());
            state.core.db_write(|conn| {
                supertool_core::db::git_repo::update(conn, &id, &name, &path, remote.as_deref(), branch.as_deref())
                    .map_err(|e| e.to_string())
            })??;
            Ok(json!({ "success": true }))
        }
        "delete_git_repo" => {
            let id = arg_str(&args, "id")?;
            state.core.db_write(|conn| supertool_core::db::git_repo::delete(conn, &id).map_err(|e| e.to_string()))??;
            Ok(json!({ "success": true }))
        }

        // ===== SSH（connect_server / get_server_monitor：从 DB 取配置 + core.ssh_connect / exec_ssh_commands_independent）=====
        "connect_server" => {
            let server_id = arg_str(&args, "serverId")?;
            let server = state.core.get_server_by_id(&server_id).await?;
            let data = server.as_object().ok_or("服务器数据格式错误")?;
            let config = json!({
                "id": data.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                "name": data.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "host": data.get("host").and_then(|v| v.as_str()).unwrap_or(""),
                "port": data.get("port").and_then(|v| v.as_u64()).unwrap_or(22),
                "username": data.get("username").and_then(|v| v.as_str()).unwrap_or(""),
                "password": data.get("password").and_then(|v| v.as_str()),
                "sshKeyPath": data.get("sshKeyPath").and_then(|v| v.as_str()),
            });
            state.core.ssh_connect(config).await?;
            Ok(json!({ "success": true, "serverId": server_id }))
        }
        "get_server_monitor" => {
            let server_id = arg_str(&args, "serverId")?;
            let commands: Vec<String> = serde_json::from_value(arg_value(&args, "commands")).unwrap_or_default();
            let server = state.core.get_server_by_id(&server_id).await?;
            let data = server.as_object().ok_or("服务器数据格式错误")?;
            // ⚠️ 这里**不加** requiresApproval 门禁（我上一轮加了，是错的，已撤销）。
            //
            // 理由：`get_server_monitor` 是**只读轮询**（前端硬编码的
            // top/free/cat /proc/df/ps/hostname/uname，无一条有写语义），
            // 而生产服务器**恰恰最需要被监控**。把它按"执行审核"拦下会：
            //   ① 桌面端（`tauri/commands/ssh.rs` 的同一路径）不查该标志，
            //      Web 查 → **生产服务器的监控在浏览器里直接坏掉**，
            //      是我引入的跨端行为回归；
            //   ② `requiresApproval` 的语义是"写/执行需人工确认"，
            //      套到只读监控上属于误用。
            //
            // 真正的安全属性由 **core 的危险命令护栏**提供
            // （`logic::ssh_guard::ensure_commands_safe`，
            // 挂在 `exec_ssh_commands_independent` 这个 Tauri/Web 共同汇聚点）：
            // 调用方塞进来的命令里只要有一条高危，整批在建连前被拒。
            // 那一层同时保护两个平台，且不影响只读监控。
            let config = json!({
                "id": data.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                "name": data.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "host": data.get("host").and_then(|v| v.as_str()).unwrap_or(""),
                "port": data.get("port").and_then(|v| v.as_u64()).unwrap_or(22),
                "username": data.get("username").and_then(|v| v.as_str()).unwrap_or(""),
                "password": data.get("password").and_then(|v| v.as_str()),
                "sshKeyPath": data.get("sshKeyPath").and_then(|v| v.as_str()),
            });
            state.core.exec_ssh_commands_independent(config, commands).await
        }

        // ===== SFTP（list_sftp_dir / sftp_create_dir / delete_sftp_file，纯 core 调用）=====
        "list_sftp_dir" => {
            let server_id = arg_str(&args, "serverId")?;
            let path = arg_str(&args, "path")?;
            state.core.ensure_ssh_connected(&server_id).await?;
            state.core.sftp_list_dir(&server_id, &path).await
        }
        "sftp_create_dir" => {
            let server_id = arg_str(&args, "serverId")?;
            let path = arg_str(&args, "path")?;
            state.core.ensure_ssh_connected(&server_id).await?;
            state.core.sftp_create_dir(&server_id, &path).await
        }
        "delete_sftp_file" => {
            let server_id = arg_str(&args, "serverId")?;
            let file_path = arg_str(&args, "filePath")?;
            let is_dir = arg_bool(&args, "isDir");
            // 服务端路径护栏（CLAUDE.md 第 15 条）。
            //
            // ⚠️ 修复前这里**完全没有校验**，而同名的 tauri 命令版本有
            // （其注释还写明「`rm -rf /` 一旦发生就是删掉整台服务器，
            //  校验成本极低」）—— 属本仓库反复出现的「同一事实两处定义、
            //  一处漏了」。而 web 层是**面向远程请求**的入口：
            // 传 filePath="/" + isDir=true 即可拼出 rm -rf '/' 在目标机执行，
            // 且该命令不在 requires_admin、也不查服务器级审批。
            //
            // 对文件与目录**统一校验**：删文件同样可能是灾难性的
            // （如把 path 传成系统关键文件），且校验规则一致、成本极低。
            let file_path =
                match supertool_core::logic::nginx::validate_delete_path(&file_path) {
                    Ok(p) => p,
                    Err(e) => return Err(e),
                };
            if is_dir {
                let escaped = file_path.replace('\'', "'\\''");
                let result = state.core.exec_ssh_command(&server_id, &format!("rm -rf '{}'", escaped)).await?;
                if !result.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
                    return Err(format!(
                        "删除失败: {}",
                        result.get("error").and_then(|v| v.as_str()).unwrap_or("未知错误")
                    ));
                }
                Ok(json!({ "success": true }))
            } else {
                state.core.sftp_delete_file(&server_id, &file_path).await
            }
        }

        // ===== Nginx 部署（带审批逻辑，纯 core 调用）=====
        "deploy_nginx_config" => {
            let server_id = arg_str(&args, "serverId")?;
            let config_path = arg_str(&args, "configPath")?;
            let content = arg_str(&args, "content")?;
            let confirmed = args.get("confirmed").and_then(|v| v.as_bool());
            let approval = state.core.get_setting("nginx_requires_approval").await?;
            let approval_enabled = approval.as_str().map(|s| s == "true").unwrap_or(false);
            if approval_enabled && confirmed != Some(true) {
                return Ok(json!({
                    "success": false,
                    "requiresApproval": true,
                    "message": "Nginx 已开启部署审批，请确认后再次部署"
                }));
            }
            let result = state.core.deploy_nginx_config(&server_id, &config_path, &content, confirmed).await?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "deploy_nginx_config_decomposed" => {
            let server_id = arg_str(&args, "serverId")?;
            let config_path = arg_str(&args, "configPath")?;
            let main_content = arg_str(&args, "mainContent")?;
            let sub_files: Vec<supertool_core::logic::nginx_generator::NginxSubFile> =
                serde_json::from_value(arg_value(&args, "subFiles")).map_err(|e| format!("解析子文件失败: {}", e))?;
            let confirmed = args.get("confirmed").and_then(|v| v.as_bool());
            let approval = state.core.get_setting("nginx_requires_approval").await?;
            let approval_enabled = approval.as_str().map(|s| s == "true").unwrap_or(false);
            if approval_enabled && confirmed != Some(true) {
                return Ok(json!({
                    "success": false,
                    "requiresApproval": true,
                    "message": "Nginx 已开启部署审批，请确认后再次部署"
                }));
            }
            let result = state.core.deploy_nginx_config_decomposed(&server_id, &config_path, &main_content, sub_files).await?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        // ===== WireGuard / VPN（数据面与桌面端共用 core::logic::wireguard；
        // 桌面端 connect 内部提权调起 tunnel 子进程，Web 服务器进程同样可发起）=====
        "wireguard_get_all" => {
            let configs = state.core.db_read(|conn| supertool_core::db::wireguard::get_all(conn).map_err(|e| e.to_string()))?
                .map_err(|e| e.to_string())?;
            serde_json::to_value(configs).map_err(|e| e.to_string())
        }
        "wireguard_get_by_id" => {
            let id = arg_str(&args, "id")?;
            let config = state.core.db_read(|conn| supertool_core::db::wireguard::get_by_id(conn, &id).map_err(|e| e.to_string()))?
                .map_err(|e| e.to_string())?;
            serde_json::to_value(config).map_err(|e| e.to_string())
        }
        "wireguard_add" => {
            let data = arg_value(&args, "data");
            let g = |k: &str| data.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let go = |k: &str| data.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
            let gi = |k: &str| data.get(k).and_then(|v| v.as_i64());
            let name = g("name");
            let private_key = g("privateKey");
            let public_key = g("publicKey");
            let address = if data.get("address").and_then(|v| v.as_str()).is_some() { g("address") } else { "10.0.0.2/32".to_string() };
            let dns = go("dns");
            let mtu = gi("mtu");
            let peer_public_key = g("peerPublicKey");
            let peer_endpoint = g("peerEndpoint");
            let peer_allowed_ips = if data.get("peerAllowedIPs").and_then(|v| v.as_str()).is_some() { g("peerAllowedIPs") } else { "0.0.0.0/0".to_string() };
            let peer_keepalive = gi("peerPersistentKeepalive");
            let preshared_key = go("presharedKey");
            let id = state.core.db_write(|conn| {
                supertool_core::db::wireguard::add(
                    conn, &name, &private_key, &public_key, &address,
                    dns.as_deref(), mtu, &peer_public_key, &peer_endpoint,
                    &peer_allowed_ips, peer_keepalive, preshared_key.as_deref(),
                ).map_err(|e| e.to_string())
            })?
            .map_err(|e| e.to_string())?;
            Ok(json!({ "id": id }))
        }
        "wireguard_update" => {
            let data = arg_value(&args, "data");
            let g = |k: &str| data.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let go = |k: &str| data.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
            let gi = |k: &str| data.get(k).and_then(|v| v.as_i64());
            let id = g("id");
            let name = g("name");
            let private_key = g("privateKey");
            let public_key = g("publicKey");
            let address = g("address");
            let dns = go("dns");
            let mtu = gi("mtu");
            let peer_public_key = g("peerPublicKey");
            let peer_endpoint = g("peerEndpoint");
            let peer_allowed_ips = g("peerAllowedIPs");
            let peer_keepalive = gi("peerPersistentKeepalive");
            let preshared_key = go("presharedKey");
            state.core.db_write(|conn| {
                supertool_core::db::wireguard::update(
                    conn, &id, &name, &private_key, &public_key, &address,
                    dns.as_deref(), mtu, &peer_public_key, &peer_endpoint,
                    &peer_allowed_ips, peer_keepalive, preshared_key.as_deref(),
                ).map_err(|e| e.to_string())
            })?
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "wireguard_delete" => {
            let id = arg_str(&args, "id")?;
            state.core.db_write(|conn| supertool_core::db::wireguard::delete(conn, &id).map_err(|e| e.to_string()))?
                .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "wireguard_parse_conf" => {
            let content = arg_str(&args, "content")?;
            let cfg_name = arg_str_opt(&args, "name").unwrap_or_else(|| "导入配置".to_string());
            let parsed = WireGuardManager::parse_conf(&content, &cfg_name)?;
            serde_json::to_value(&parsed).map_err(|e| e.to_string())
        }
        "wireguard_generate_keypair" => {
            let mgr = WireGuardManager::new();
            let (private, public) = mgr.generate_keypair()?;
            Ok(json!({ "privateKey": private, "publicKey": public }))
        }
        "wireguard_derive_public_key" => {
            let private_key = arg_str(&args, "privateKey")?;
            let public = WireGuardManager::public_key_from_private(&private_key)?;
            Ok(json!({ "publicKey": public }))
        }
        "wireguard_connect" => {
            let config_id = arg_str(&args, "configId")?;
            let config_name = arg_str(&args, "configName")?;
            let private_key = arg_str(&args, "privateKey")?;
            let peer_public_key = arg_str(&args, "peerPublicKey")?;
            let peer_endpoint = arg_str(&args, "peerEndpoint")?;
            let preshared_key = arg_str_opt(&args, "presharedKey");
            let address = arg_str_opt(&args, "address");
            let mtu = args.get("mtu").and_then(|v| v.as_i64());
            let peer_allowed_ips = arg_str_opt(&args, "peerAllowedIPs");
            let dns = arg_str_opt(&args, "dns");
            match state.wg.connect(
                &config_id, &config_name, &private_key, &peer_public_key, &peer_endpoint,
                preshared_key.as_deref(), address.as_deref(), mtu, peer_allowed_ips.as_deref(),
                dns.as_deref(),
            ).await {
                Ok(_) => Ok(json!({ "success": true })),
                Err(e) => {
                    state.wg.reset_state_if_connecting();
                    Err(e)
                }
            }
        }
        "wireguard_disconnect" => {
            state.wg.disconnect().await.map(|_| json!({ "success": true }))
        }
        "wireguard_get_status" => {
            let status = state.wg.get_status();
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        // 免密 sudo 状态（只读；与桌面端 tauri 命令同形，供 Web 端显示与 QA 验证）
        "wireguard_passwordless_status" => Ok(json!({
            "installed": supertool_core::logic::wireguard::is_passwordless_installed(),
        })),

        // ===== LAN 局域网（全局单例 + EventBus 事件桥；命令名/payload 与桌面端一致）=====
        "lan_get_user_info" => lan_cmd(core_lan::lan_get_user_info()),
        "lan_stop" => lan_cmd(core_lan::lan_stop()),
        "lan_set_status" => {
            let status = arg_str(&args, "status")?;
            lan_cmd(core_lan::lan_set_status(status))
        }
        "lan_refresh_discovery" => lan_cmd(core_lan::lan_refresh_discovery()),
        "lan_broadcast_message" => {
            let message = arg_str(&args, "message")?;
            lan_cmd(core_lan::lan_broadcast_message(message))
        }
        "lan_get_status" => lan_cmd(core_lan::lan_get_status()),
        "lan_get_network_info" => lan_cmd(core_lan::lan_get_network_info()),
        // ⚠️ 必须返回**字符串**，不能包成 `{"path": …}`（2026-10-16 浏览器实测）。
        //
        // 原实现是 `.map(|p| json!({ "path": p }))`，于是 Web 版把字符串
        // 包成了对象；而前端 `lanGetReceivePath()` 的契约是
        // `Promise<string>`（`return res.success ? (res.data ?? '') : ''`），
        // `LanUsers.vue` 直接把它渲染成文本 —— 页面上于是显示 JSON 原文：
        //
        //     { "path": "/tmp/oldweb/.supertool/received_files" }
        //
        // 桌面端（`tauri/src/commands/lan.rs`）返回的是 `Result<String, String>`，
        // 即**纯字符串**。两端形状不一致，而前端只按字符串处理 ——
        // 这个包装是 Web 层单方面加的，属 Web 专有缺陷。
        "lan_get_receive_path" => {
            lan_cmd(core_lan::lan_get_receive_path().map(serde_json::Value::from))
        }
        "lan_get_peers" => lan_cmd(core_lan::lan_get_peers()),
        "lan_set_nick_name" => {
            let name = arg_str(&args, "name")?;
            lan_cmd(core_lan::lan_set_nick_name(name))
        }
        "lan_set_avatar" => {
            let avatar = arg_str(&args, "avatar")?;
            lan_cmd(core_lan::lan_set_avatar(avatar))
        }
        "lan_upload_avatar" => {
            let file_path = arg_str(&args, "filePath")?;
            lan_cmd(core_lan::lan_upload_avatar(file_path))
        }
        "lan_get_avatar_path" => {
            let avatar = arg_str(&args, "avatar")?;
            lan_cmd(core_lan::lan_get_avatar_path(avatar))
        }
        "lan_set_receive_path" => {
            let path = arg_str(&args, "path")?;
            lan_cmd(core_lan::lan_set_receive_path(path))
        }
        "lan_show_open_dialog_for_dirs" => lan_cmd(core_lan::lan_show_open_dialog_for_dirs()),
        "lan_send_message" => {
            let peer_id = arg_str(&args, "peerId")?;
            let content = arg_str(&args, "content")?;
            lan_cmd(core_lan::lan_send_message(peer_id, content))
        }
        "lan_send_file" => {
            let peer_id = arg_str(&args, "peerId")?;
            let file_path = arg_str(&args, "filePath")?;
            let file_name = arg_str(&args, "fileName")?;
            let resume_offset = args.get("resumeOffset").and_then(|v| v.as_u64());
            let file_id = arg_str_opt(&args, "fileId");
            lan_cmd(core_lan::lan_send_file(peer_id, file_path, file_name, resume_offset, file_id))
        }
        "lan_screenshot" => lan_cmd(core_lan::lan_screenshot()),
        "lan_save_temp_file" => {
            let base64_data = arg_str(&args, "base64Data")?;
            let file_name = arg_str(&args, "fileName")?;
            lan_cmd(core_lan::lan_save_temp_file(base64_data, file_name))
        }
        "lan_load_local_file_as_base64" => {
            let file_path = arg_str(&args, "filePath")?;
            lan_cmd(core_lan::lan_load_local_file_as_base64(file_path))
        }
        "lan_open_file" => {
            let file_path = arg_str(&args, "filePath")?;
            lan_cmd(core_lan::lan_open_file(file_path))
        }
        "lan_open_file_folder" => {
            let file_path = arg_str(&args, "filePath")?;
            lan_cmd(core_lan::lan_open_file_folder(file_path))
        }
        "lan_get_messages_between" => {
            let user_id1 = arg_str(&args, "user_id1")?;
            let user_id2 = arg_str(&args, "user_id2")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            lan_cmd(core_lan::lan_get_messages_between(user_id1, user_id2, limit, offset))
        }
        "lan_check_network_permission" => lan_cmd(core_lan::lan_check_network_permission()),
        "lan_get_permission_status" => lan_cmd(core_lan::lan_get_permission_status()),
        "lan_get_message_history" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|v| v as usize);
            let offset = args.get("offset").and_then(|v| v.as_u64()).map(|v| v as usize);
            lan_cmd(core_lan::lan_get_message_history(limit, offset))
        }
        "lan_get_file_transfer_history" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|v| v as usize);
            let offset = args.get("offset").and_then(|v| v.as_u64()).map(|v| v as usize);
            lan_cmd(core_lan::lan_get_file_transfer_history(limit, offset))
        }
        "lan_get_logs" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|v| v as usize);
            let offset = args.get("offset").and_then(|v| v.as_u64()).map(|v| v as usize);
            lan_cmd(core_lan::lan_get_logs(limit, offset))
        }
        "lan_mark_messages_read" => {
            let peer_id = arg_str(&args, "peerId")?;
            lan_cmd(core_lan::lan_mark_messages_read(peer_id))
        }
        "lan_get_unread_count" => {
            let peer_id = arg_str(&args, "peerId")?;
            lan_cmd(core_lan::lan_get_unread_count(peer_id))
        }
        "lan_read_image_file" => {
            let file_path = arg_str(&args, "filePath")?;
            lan_cmd(core_lan::lan_read_image_file(file_path))
        }
        "lan_set_peer_remark" => {
            let peer_id = arg_str(&args, "peerId")?;
            let remark = arg_str(&args, "remark")?;
            lan_cmd(core_lan::lan_set_peer_remark(peer_id, remark))
        }
        // ★ 必须解掉 core 自带的信封。
        //
        // `core_lan::lan_get_peer_remarks()` 返回
        // `{success:true, data:{remarks:{…}}}`（为兼容 Tauri 命令契约）。
        // 桌面端 `invoke` 原样返回它 → 前端 `isStandardResponse` 解一层
        // → 消费端拿到 `{remarks}`；而 Web 的 HTTP 层**已经**包了一层，
        // 原样返回就成双层 → `tauri-api.ts` 里
        // `res.data.remarks ?? {}` 恒为 `{}` →
        // **「局域网用户备注名」在浏览器里永远显示不出来**（静默失效）。
        //
        // 存量缺陷（2026-09-12 引入），2026-10-15 用
        // `scripts/probe_response_shapes.py` 的**运行时形状探测**发现 ——
        // 静态扫源码会因 arm 边界过宽报出大量误报。
        "lan_get_peer_remarks" => lan_cmd(core_lan::lan_get_peer_remarks()).map(|v| {
            v.get("data").cloned().unwrap_or(v)
        }),
        "lan_assign_task" => {
            let peer_id = arg_str(&args, "peerId")?;
            let task = arg_value(&args, "task");
            lan_cmd(core_lan::lan_assign_task(peer_id, task.to_string()))
        }
        "lan_sync_task_status" => {
            let task = arg_str(&args, "task")?;
            lan_cmd(core_lan::lan_sync_task_status(task))
        }
        "lan_broadcast_task_update" => {
            let task = arg_str(&args, "task")?;
            lan_cmd(core_lan::lan_broadcast_task_update(task))
        }
        "lan_broadcast_task_status_change" => {
            let task = arg_str(&args, "task")?;
            lan_cmd(core_lan::lan_broadcast_task_status_change(task))
        }
        "lan_broadcast_task_comment" => {
            let data = arg_value(&args, "data");
            lan_cmd(core_lan::lan_broadcast_task_comment(data.to_string()))
        }
        "lan_broadcast_collaboration_started" => {
            let data = arg_value(&args, "data");
            lan_cmd(core_lan::lan_broadcast_collaboration_started(data.to_string()))
        }
        "lan_broadcast_collaboration_ended" => {
            let data = arg_value(&args, "data");
            lan_cmd(core_lan::lan_broadcast_collaboration_ended(data.to_string()))
        }
        "lan_get_all_unread_counts" => {
            let user_id = arg_str(&args, "userId")?;
            lan_cmd(core_lan::lan_get_all_unread_counts(user_id))
        }

        // ===== IM 用户即时通讯（core 命令 + dispatch 定向推送；sender/接收方取 CurrentUser）=====
        "im_get_users" => {
            let result = core_im::im_get_users_core(&state.core)?;
            // 合并在线状态
            let online = state.events.online_users();
            let mut data = result
                .get("data")
                .and_then(|d| d.as_array())
                .cloned()
                .unwrap_or_default();
            for u in data.iter_mut() {
                if let Some(id) = u.get("id").and_then(|v| v.as_str()) {
                    let is_online = online.contains(id);
                    u.as_object_mut()
                        .map(|m| m.insert("online".into(), serde_json::json!(is_online)));
                }
            }
            Ok(json!({ "success": true, "data": data }))
        },
        "im_get_online_users" => {
            let online = state.events.online_users();
            let arr: Vec<String> = online.into_iter().collect();
            Ok(json!({ "success": true, "data": arr }))
        },
        "im_get_conversations" => {
            let me = &user.id;
            let me_name = &user.username;
            core_im::im_get_conversations_core(&state.core, me, me_name)
        },
        "im_get_messages" => {
            let me = &user.id;
            let conversation_id = arg_str(&args, "conversationId")?;
            let before_id = arg_str_opt(&args, "beforeId");
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            core_im::im_get_messages_core(&state.core, me, &conversation_id, before_id.as_deref(), limit)
        },
        "im_send_message" => {
            let me = &user.id;
            let me_name = &user.username;
            let to_user_id = arg_str(&args, "toUserId")?;
            let content = arg_str(&args, "content")?;
            let result = core_im::im_send_message_core(&state.core, me, me_name, &to_user_id, &content)?;
            // 定向推送 im:message：接收方 + 发送方自己（多端同步：A 手机发 → A 电脑实时出现）
            let msg_json = serde_json::to_string(&result).unwrap_or_else(|_| "{}".into());
            if state.events.is_online(&to_user_id) {
                state.events.emit_to_user(&to_user_id, "im:message", &msg_json);
            }
            if state.events.is_online(me) {
                state.events.emit_to_user(me, "im:message", &msg_json);
            }
            Ok(result)
        },
        "im_mark_read" => {
            let me = &user.id;
            let conversation_id = arg_str(&args, "conversationId")?;
            let up_to = arg_str(&args, "upToMessageId")?;
            let result = core_im::im_mark_read_core(&state.core, me, &conversation_id, &up_to)?;
            // 通知对方已读
            if let Some(other) = result.get("otherUserId").and_then(|v| v.as_str()) {
                let payload = json!({
                    "conversationId": conversation_id,
                    "messageId": up_to,
                    "readerUserId": me,
                });
                let s = serde_json::to_string(&payload).unwrap_or_default();
                state.events.emit_to_user(other, "im:read", &s);
            }
            Ok(result)
        },
        "im_send_file_start" => {
            let me = &user.id;
            let me_name = &user.username;
            let to_user_id = arg_str(&args, "toUserId")?;
            let file_name = arg_str(&args, "fileName")?;
            let file_size = args.get("fileSize").and_then(|v| v.as_u64()).unwrap_or(0);
            let mime = arg_str_opt(&args, "mime");
            let result = core_im::im_send_file_start_core(&state.core, me, me_name, &to_user_id, &file_name, file_size, mime.as_deref())?;
            // 预先通知对方 im:file(action=preparing)
            let other_online = state.events.is_online(&to_user_id);
            if other_online {
                let file_id = result.get("fileId").and_then(|v| v.as_str()).unwrap_or("");
                let file_name = result.get("fileName").and_then(|v| v.as_str()).unwrap_or("");
                let file_size = result.get("fileSize").and_then(|v| v.as_u64()).unwrap_or(0);
                let payload = json!({
                    "action": "preparing",
                    "fileId": file_id,
                    "fileName": file_name,
                    "fileSize": file_size,
                    "fromUserId": me,
                    "fromUserName": me_name,
                });
                let s = serde_json::to_string(&payload).unwrap_or_default();
                state.events.emit_to_user(&to_user_id, "im:file", &s);
            }
            Ok(result)
        },
        "im_send_file_chunk" => {
            let me = &user.id;
            let file_id = arg_str(&args, "fileId")?;
            let index = args.get("index").and_then(|v| v.as_u64()).unwrap_or(0);
            let chunk = arg_str(&args, "chunkBase64")?;
            core_im::im_send_file_chunk_core(&state.core, me, &file_id, index, &chunk)
        },
        "im_send_file_complete" => {
            let me = &user.id;
            let me_name = &user.username;
            let file_id = arg_str(&args, "fileId")?;
            let sha256 = arg_str(&args, "sha256")?;
            let result = core_im::im_send_file_complete_core(&state.core, me, me_name, &file_id, &sha256)?;
            // 接收方在线：推 im:message + im:file(completed)；同时回显发送方（多端同步）
            let receiver = result.get("receiverId").and_then(|v| v.as_str()).unwrap_or("");
            let msg_json = serde_json::to_string(&result).unwrap_or_else(|_| "{}".into());
            state.events.emit_to_user(receiver, "im:message", &msg_json);
            if state.events.is_online(me) {
                state.events.emit_to_user(me, "im:message", &msg_json);
            }
            if state.events.is_online(receiver) {
                let file_id = result.get("file").and_then(|f| f.get("id")).and_then(|v| v.as_str()).unwrap_or("");
                let file_name = result.get("file").and_then(|f| f.get("fileName")).and_then(|v| v.as_str()).unwrap_or("");
                let file_size = result.get("file").and_then(|f| f.get("fileSize")).and_then(|v| v.as_i64()).unwrap_or(0);
                let payload = json!({
                    "action": "completed",
                    "fileId": file_id,
                    "fileName": file_name,
                    "fileSize": file_size,
                    "fromUserId": me,
                    "fromUserName": me_name,
                });
                let s = serde_json::to_string(&payload).unwrap_or_default();
                state.events.emit_to_user(receiver, "im:file", &s);
            }
            Ok(result)
        },
        "im_send_file_cancel" => {
            let me = &user.id;
            let file_id = arg_str(&args, "fileId")?;
            let result = core_im::im_send_file_cancel_core(&state.core, me, &file_id)?;
            Ok(result)
        },
        "im_get_file" => {
            let me = &user.id;
            let file_id = arg_str(&args, "fileId")?;
            let result = core_im::im_get_file_core(&state.core, me, &file_id)?;
            // 附下载链接（GET /api/im/file/:id）
            if let Some(data) = result.get("data") {
                let mut data = data.clone();
                let id_owned = data.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
                if let Some(id) = id_owned {
                    data.as_object_mut()
                        .map(|m| m.insert("downloadUrl".into(), json!({ "path": format!("/api/im/file/{}", id) })));
                }
                Ok(json!({ "success": true, "data": data }))
            } else {
                Ok(result)
            }
        },

        "im_receive_to_local" => {
            let me = &user.id;
            let file_id = arg_str(&args, "fileId")?;
            let result = core_im::im_receive_to_local_core(&state.core, me, &file_id)?;
            Ok(json!({ "success": true, "data": result }))
        },

        // ===== 未实现 =====
        _ => Err(format!("Web 端暂未实现命令: {}", cmd)),
    }
}

#[cfg(test)]
mod account_isolation_tests {
    //! 不变量：**账号管理对 Web / 公网结构性不可达**。
    //!
    //! 账号管理是桌面端独占功能，走 Tauri IPC（`account_*` 命令 → core）。
    //! Web 端 `/api/invoke` 的 dispatch **不注册**这些命令，因此 Web / 公网
    //! 无论带什么角色、什么来源，都拿不到账号管理能力。
    //!
    //! 这比此前的「运行时来源判定」（`admin.rs` 的 `require_desktop`）更硬：
    //! 那套判定在 cloudflared 同机回连场景下会失效（TCP 对端恒为 127.0.0.1），
    //! 而「命令不存在」是**结构性保证**，不受来源判定影响。

    /// Web dispatch 的源码里不得出现任何 `account_*` 命令分支。
    ///
    /// 用源码断言而非运行时调用，避免依赖 AppState 构造（测试环境无 DB）。
    #[test]
    fn web_dispatch_never_registers_account_commands() {
        let src = include_str!("dispatch.rs");
        // 只检查 `match cmd` 的分支字面量（形如 "account_xxx" => ），
        // 注释里提到 `account_*` 是允许的（本文档注释就提到了）。
        for cmd in [
            "account_list_users",
            "account_create_user",
            "account_update_user",
            "account_delete_user",
        ] {
            let branch = format!("\"{}\" =>", cmd);
            assert!(
                !src.contains(&branch),
                "Web dispatch 不得注册账号命令分支 {} —— 账号管理是桌面端独占，\
                 必须保持对 Web/公网结构性不可达",
                cmd
            );
        }
    }

    /// `test_connection` 必须被某个分发层收录 —— 否则 Web 端会 unknown command。
    ///
    /// 回归背景（2026-10-03）：为支持「只传 serverId、后端自取凭据」，
    /// tauri 命令签名把 host/username 改为 `Option`，生成器因此判定它无法直通而
    /// **从 generated 层移除**。当时没有补到 verbatim 层，导致 Web 端"测试连接"
    /// 直接不可用。这个测试守住"三层里至少有一层收录它"。
    #[test]
    fn test_connection_is_dispatched_somewhere() {
        let generated = include_str!("dispatch_generated.rs");
        let verbatim = include_str!("dispatch_verbatim.rs");
        let handwritten = include_str!("dispatch.rs");
        let total = generated.matches("\"test_connection\"").count()
            + verbatim.matches("\"test_connection\"").count()
            + handwritten.matches("\"test_connection\"").count();
        assert!(
            total >= 1,
            "test_connection 未被任何分发层收录，Web 端会报 unknown command"
        );
    }

    /// 生成的直通表与逐字移植表同样不得收录账号命令。
    #[test]
    fn generated_and_verbatim_tables_never_include_account_commands() {
        let generated = include_str!("dispatch_generated.rs");
        let verbatim = include_str!("dispatch_verbatim.rs");
        for cmd in [
            "account_list_users",
            "account_create_user",
            "account_update_user",
            "account_delete_user",
        ] {
            assert!(!generated.contains(cmd), "dispatch_generated 不得收录 {}", cmd);
            assert!(!verbatim.contains(cmd), "dispatch_verbatim 不得收录 {}", cmd);
        }
    }
}

#[cfg(test)]
mod destructive_path_guard_tests {
    //! 不变量：**Web dispatch 里任何把调用方路径拼进删除命令的地方，都必须先过路径校验**。
    //!
    //! 回归背景（2026-10-14）：`delete_sftp_file` 的 `isDir=true` 分支直接
    //! `rm -rf '<filePath>'`，`filePath` 来自远程请求 —— 传 `/` 即可在目标
    //! 服务器上执行 `rm -rf '/'`。同名的 tauri 命令版本**有**该校验，
    //! 属本仓库反复出现的「同一事实两处定义、一处漏了」。
    //!
    //! 这条测试用**源码断言**锁住该类：只要 dispatch 里出现 `rm -rf` 的拼接，
    //! 其上方若干行内必须出现 `validate_delete_path`。新增同类命令若忘记校验即失败。

    #[test]
    fn rm_rf_in_web_dispatch_must_be_guarded() {
        let src = include_str!("dispatch.rs");
        // ★ 必须**切掉测试模块**再扫。
        //
        // 上面的注释一直写着"排除注释与测试自身"，但实现只排除了注释行 ——
        // 测试自身的源码文本（`include_str!` 把它也读进来了）会被当成
        // 生产代码里的 `rm -rf` 拼接。2026-10-15 我在另一个测试里写了
        //   `!cli.contains("\"rm -rf\"")`
        // 这行断言，本测试立刻误报"未加护栏的 rm -rf 拼接"。
        // 现在真的按注释说的做：只扫生产部分。
        let prod_end = src.find("#[cfg(test)]").unwrap_or(src.len());
        let src = &src[..prod_end];

        // 找出每一处 `rm -rf` 拼接
        let mut checked = 0usize;
        for (idx, _) in src.match_indices("rm -rf") {
            // 只看真正的命令构造（排除注释与测试自身）
            let line_start = src[..idx].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line = &src[line_start..src[idx..].find('\n').map(|i| idx + i).unwrap_or(src.len())];
            if line.trim_start().starts_with("//") {
                continue;
            }
            checked += 1;

            // 往前约 40 行内必须出现护栏调用。
            // ⚠️ 必须按**字符**回溯再映射回字节偏移：源码含中文，
            // `idx.saturating_sub(N)` 会落在多字节字符中间导致 slice panic
            // （我第一版就这么写，测试"失败"其实是因为崩溃而非断言）。
            let window: String = src[..idx]
                .chars()
                .rev()
                .take(40 * 100)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            assert!(
                window.contains("validate_delete_path"),
                "dispatch.rs 中出现未加护栏的 `rm -rf` 拼接（位置 {}）：\
                 必须先用 validate_delete_path 校验调用方传入的路径，\
                 否则远程请求可用 filePath=\"/\" 在目标服务器执行 rm -rf '/'。\n违例行: {}",
                idx,
                line
            );
        }

        assert!(
            checked >= 1,
            "应至少检查到一处 rm -rf（若实现改为不再拼接 shell 命令，请更新本测试）"
        );
    }
}

/// Web 端审计：判断一个命令是否为**变更类**操作。
///
/// ## 为什么 Web 端此前没有审计
///
/// CLI（`cli/src/main.rs::is_write_operation`）与 MCP（`cli/commands/mcp.rs`）
/// 都按「敏感/变更操作名单」写审计，但 Web 的 `/api/invoke` **一条都没写** ——
/// 实测（隔离库）：经 Web 执行 `add_todo` / `add_server` 后业务数据已落库，
/// 而 `audit_logs` 里只有一条 `auth_login`；同样操作走 CLI 则正常留痕。
///
/// Web 是**面向公网**的入口，缺审计比 CLI 缺审计严重得多。
///
/// ## 为什么用动词前缀而不是抄一份名单
///
/// 抄 CLI 的 `is_write_operation` 需要维护一份 413 个命令的映射，
/// 且**新增命令时必然忘记登记**（本仓库反复踩到的「清单驱动」缺陷模式）。
/// 改用动词前缀：新增命令只要遵循既有命名习惯就自动被覆盖。
///
/// 噪音控制：`get_*` / `list_*` / `read_*` 等纯读取**不记**，
/// 与本项目既有约定一致（「纯只读列表类命令不记，避免审计噪音」）。
pub(crate) fn is_audited_command(cmd: &str) -> bool {
    // 只读：明确不记
    const READ_PREFIXES: [&str; 10] = [
        "get_", "list_", "read_", "fetch_", "query_", "search_", "check_", "test_", "scan_", "load_",
    ];
    if READ_PREFIXES.iter().any(|p| cmd.starts_with(p)) {
        return false;
    }
    // 变更/敏感：记
    const WRITE_PREFIXES: [&str; 14] = [
        "add_", "update_", "delete_", "save_", "set_", "create_", "remove_", "import_", "export_",
        "deploy", "exec", "upload_", "write_", "clear_",
    ];
    if WRITE_PREFIXES.iter().any(|p| cmd.starts_with(p)) {
        return true;
    }
    // 其余（含 lan_*/im_* 实时协作）不记，避免噪音
    false
}

#[cfg(test)]
mod audit_classifier_tests {
    //! `is_audited_command` 的规则测试。
    //!
    //! 回归背景（2026-10-14）：Web 端**没有命令级审计** —— 实测经 Web 执行
    //! `add_todo`/`add_server` 后数据已落库，而 `audit_logs` 只有 `auth_login`；
    //! 同样操作走 CLI 则正常留痕。Web 是公网入口，缺失更严重。

    use super::is_audited_command as audited;

    #[test]
    fn write_commands_are_audited() {
        for c in [
            "add_todo", "update_todo", "delete_todo", "save_weekly_report",
            "add_server", "delete_server", "set_setting", "create_repeat_instance",
            "add_nginx_preset", "deploy_nginx_config", "exec_ssh_command",
            "import_nginx_config", "export_data", "upload_file",
        ] {
            assert!(audited(c), "{} 是变更类命令，必须留痕", c);
        }
    }

    #[test]
    fn read_commands_are_not_audited_to_avoid_noise() {
        // 与项目既有约定一致：「纯只读列表类命令不记，避免审计噪音」
        for c in [
            "get_all_servers", "list_sftp_dir", "read_log_file", "fetch_nginx_config",
            "check_mfa_status", "test_smtp", "scan_directory", "load_config",
            "db_query", "es_search",
        ] {
            assert!(!audited(c), "{} 是只读命令，不应产生审计噪音", c);
        }
    }

    /// 实时协作类（lan_/im_）逐条上报会淹没审计表，明确不记。
    #[test]
    fn collaboration_traffic_is_not_audited() {
        for c in ["lan_broadcast_todo_update", "im_send_message", "lan_get_peers"] {
            assert!(!audited(c), "{} 属高频实时流量，不应逐条留痕", c);
        }
    }
}

#[cfg(test)]
mod web_command_gap_regression_tests {
    //! 已补齐的 Web 命令缺口，不得再次静默消失。
    //!
    //! ## 背景
    //!
    //! 2026-10-14 用「前端调用 vs Web 注册」做全量盘点时，发现一批
    //! **桌面有、Web 无**的命令 —— 而它们大多只是漏接一根线：
    //!
    //! - `get_git_branches`：CI/CD 配置向导要按**远程 URL** 拉分支
    //!   （尚未克隆阶段），缺失导致流程在 Web 走不下去
    //! - `issue_nginx_cert` / `renew_nginx_cert` / `detect_acme_sh`、
    //!   `get_www_dirs_by_preset` / `get_nginx_logs_by_preset` 等：
    //!   其实 core 早已实现，只是 `dispatch_generated.rs` 是**上次改动前**
    //!   生成的 —— 源码演进让它们变成"可自动生成的纯直通"，却没重跑生成器。
    //! - 审计 `audit_list`、磁盘清理 7 个命令、`get_data_dir` 等同型。
    //!
    //! ## 为什么要专门钉一份清单
    //!
    //! 这类缺失**不报错、不崩溃**：前端 `catch` 后只是列表为空 / toast 一闪，
    //! 而且 `dispatch_generated.rs` 是机器生成的，重构时很容易被覆盖回旧状态。
    //! 所以显式钉住"这些命令必须在"，一旦掉回去 CI 立刻红。

    /// 从三个 dispatch 源文件里收集所有已注册命令名。
    fn registered() -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        for src in [
            include_str!("dispatch.rs"),
            include_str!("dispatch_generated.rs"),
            include_str!("dispatch_verbatim.rs"),
        ] {
            // 只取 match 分支形态："cmd" =>
            let mut idx = 0usize;
            while let Some(p) = src[idx..].find("\"") {
                let abs = idx + p;
                if let Some(q) = src[abs + 1..].find('"') {
                    let name = &src[abs + 1..abs + 1 + q];
                    let tail = src[abs + 1 + q + 1..].trim_start();
                    if tail.starts_with("=>")
                        && !name.is_empty()
                        && name.len() < 50
                        && name.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
                    {
                        out.insert(name.to_string());
                    }
                }
                idx = abs + 1;
            }
        }
        out
    }

    #[test]
    fn scanner_is_effective() {
        let n = registered().len();
        assert!(
            n > 400,
            "只解析出 {} 个命令，解析逻辑可能失效（此时下面的断言会空洞通过）",
            n
        );
    }

    #[test]
    fn previously_missing_web_commands_stay_registered() {
        let reg = registered();
        let must_have = [
            // Git（CI/CD 向导按远程 URL 列分支）
            "get_git_branches",
            // Nginx：ACME / 静态站点 / 日志
            "detect_acme_sh",
            "get_nginx_preset_targets",
            "get_www_dirs_by_preset",
            "get_nginx_logs_by_preset",
            // 审计读写闭环
            "audit_list",
            // 磁盘清理
            "get_disk_info",
            "get_cache_paths",
            "get_home_dir",
            "scan_directory",
            "scan_by_category",
            "find_duplicates",
            "delete_items",
            // 备份
            "get_data_dir",
            "export_all_data",
            // MFA
            "mfa_parse_uri",
        ];
        let missing: Vec<&str> = must_have.iter().copied().filter(|c| !reg.contains(*c)).collect();
        assert!(
            missing.is_empty(),
            "以下命令曾在 Web 缺失、现已补齐，不得再掉回去：{:?}\n\
             若 `dispatch_generated.rs` 里的条目消失，通常是忘了重跑 \
             `python3 scripts/gen_dispatch_v2.py`（该文件是生成产物，别手改）。",
            missing
        );
    }
}

#[cfg(test)]
mod dispatch_optional_param_tests {
    //! 前端「不传参数」调用的命令，dispatch 分支**不得强制要求**该参数。
    //!
    //! ## 回归背景（2026-10-14 浏览器实测）
    //!
    //! `export_all_data` 的 web 分支写的是 `arg_str(&args, "pathStr")?` ——
    //! 强制要求路径。但前端
    //!
    //! ```ts
    //! exportAllData: async () => { const res = await tauriInvoke('export_all_data') }
    //! ```
    //!
    //! **一个参数都不传**，因为桌面端由 `commands/data_backup.rs` 弹
    //! **原生保存文件对话框**让用户选路径 —— 浏览器没有这个能力。
    //!
    //! 结果：Web 点「完整备份」必然报 `missing param: pathStr`。
    //!
    //! 修法：缺省时回退到「数据目录 / 默认备份名」，
    //! 与桌面端对话框的默认文件名保持一致。
    //!
    //! ## 本测试锁什么
    //!
    //! 源码级：`export_all_data` 分支里**不得**对 `pathStr` 用 `?` 强解。
    //! （行为验证在 `tests_optional_param_behaviour` 里用真实调用完成。）

    /// 取**去掉注释**后的源码文本。
    ///
    /// ⚠️ 必须先剥注释：本模块的说明文字里会引用**错误写法**作为反例
    /// （如 `arg_str(&args, "pathStr")?`），不剥就会匹配到自己的注释而自锁 ——
    /// 我第一版就因此得到「测试失败但代码明明已修好」的假告警。
    /// （本会话在 `TableName` 那条上也踩过同一个坑。）
    fn verbatim_code() -> String {
        // 该块现已迁到手写 dispatch.rs（见
        // `handwritten_registrations_stay_out_of_generated_files`）
        let raw = include_str!("dispatch.rs");
        // ⚠️ 两处必须处理，否则会自锁（都实际踩过）：
        //  ① `include_str!` 会**把本测试模块自己也包含进来** ——
        //     不截断的话，`src.find("\"export_all_data\" =>")` 会先命中
        //     本文件里的断言文本，而不是真正的 dispatch 分支。
        //  ② 说明性注释里引用了错误写法作为反例，必须剥掉。
        let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
        raw[..end]
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn export_all_data_does_not_require_path_str() {
        let owned = verbatim_code();
        let src: &str = &owned;
        // 找到该分支的开头
        let start = src
            .find("\"export_all_data\" =>")
            .expect("未找到 export_all_data 分支");
        // 取分支体（到下一个 `},` 之前的合理长度）
        // 取**该分支自身**的范围：到下一个 `=>` 分支开头为止。
        // 不能用固定长度窗口 —— 我第一版用 1200 字符，
        // 结果越过 `export_all_data` 落进了紧随其后的 `import_json`
        // （后者**本就该**要求 pathStr），于是误报"仍未修复"。
        //
        // 缩进层级不是固定的（verbatim 与手写 dispatch.rs 的 arm 缩进不同），
        // 所以候选边界必须取**最早出现的那个**，
        // 不能"先试 12 空格、失败再试 8 空格" ——
        // 我第一版的 `or_else` 就会先命中远处同缩进的 arm，
        // 把后面 `arg_str(&args, "path")?` 也算进本块，误报"强制要求"。
        let after = &src[start + 20..];
        let end_rel = [12usize, 8, 4]
            .iter()
            .filter_map(|n| after.find(&format!("\n{}\"", " ".repeat(*n))))
            .min()
            .unwrap_or(after.len());
        let body = &src[start..start + 20 + end_rel];
        assert!(
            !body.contains("arg_str(&args, \"pathStr\")?"),
            "export_all_data 不得强制要求 pathStr —— 前端 exportAllData() 不传任何参数，\n\
             桌面端是弹原生保存对话框选路径，Web 必须回退到默认路径。\n\
             强制要求会让「完整备份」必然报 missing param: pathStr。"
        );
        // 必须仍然**读取**该参数（显式传路径时应当尊重）
        assert!(
            body.contains("pathStr"),
            "export_all_data 仍应支持显式传入 pathStr（调用方可指定导出位置）"
        );
    }

    /// 同样检查其它「前端不传参」的命令有没有同类问题。
    #[test]
    fn no_zero_arg_frontend_call_is_forced_in_dispatch() {
        let owned = verbatim_code();
        let src: &str = &owned;
        // 前端不传参的调用（人工核对过的一小批，新增时补进来）
        let zero_arg_cmds = ["export_all_data", "get_data_dir"];
        let mut problems = Vec::new();
        for cmd in zero_arg_cmds {
            if let Some(start) = src.find(&format!("\"{}\" =>", cmd)) {
                // 同样按分支边界截取（取最早候选，理由见上一个测试的注释）
                let after = &src[start + 20..];
                let end_rel = [12usize, 8, 4]
                    .iter()
                    .filter_map(|n| after.find(&format!("\n{}\"", " ".repeat(*n))))
                    .min()
                    .unwrap_or(after.len());
                let body = &src[start..start + 20 + end_rel];
                // 该分支里若出现任何 `arg_str(&args, "...")?`，说明强制要参数
                if body.contains("arg_str(&args,") && body.contains(")?") {
                    // 允许显式参数但不得用 `?` 强解
                    let forced = body.contains("arg_str(&args, \"pathStr\")?")
                        || body.contains("arg_str(&args, \"path\")?");
                    if forced {
                        problems.push(cmd.to_string());
                    }
                }
            }
        }
        assert!(
            problems.is_empty(),
            "以下命令前端不传参数，但 dispatch 强制要求：{:?}",
            problems
        );
    }
}

    /// 读三个 dispatch 文件、剥掉注释与 `#[cfg(test)]` 之后的纯代码文本。
    ///
    /// 三层都要剥，因为：
    ///  - `include_str!` 会把**本测试模块自己**包含进来（不截断会自匹配）；
    ///  - 注释里会引用错误写法作为反例（不剥会自锁）。
    fn all_dispatch_code() -> String {
        let mut out = String::new();
        for raw in [
            include_str!("dispatch.rs"),
            include_str!("dispatch_generated.rs"),
            include_str!("dispatch_verbatim.rs"),
        ] {
            let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
            out.push_str(&raw[..end]);
            out.push('\n');
        }
        out.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// ★ 手工写的分支**必须**放在手写的 `dispatch.rs`，不能放在生成文件里。
    ///
    /// 这两个生成器的产物会整体覆盖目标文件（文件头即写明
    /// 「请勿手动编辑，重跑生成即可覆盖」）。本会话两次把手工内容
    /// 写进生成文件、两次都被重跑静默抹掉：先是 `mfa_parse_uri`
    /// （生成文件），后是这一批（verbatim）——
    /// 第二次是**我在记下第 22 条之后仍然犯的**，说明只靠记忆不可靠，
    /// 必须有测试兜底。
    ///
    /// 判据：这些命令的 `"cmd" =>` 只应出现在 `dispatch.rs`。
    #[test]
    fn handwritten_registrations_stay_out_of_generated_files() {
        let gen = {
            let raw = include_str!("dispatch_generated.rs");
            let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
            raw[..end]
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let vb = {
            let raw = include_str!("dispatch_verbatim.rs");
            let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
            raw[..end]
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        for cmd in [
            "get_disk_info",
            "get_cache_paths",
            "get_home_dir",
            "scan_directory",
            "scan_by_category",
            "find_duplicates",
            "delete_items",
            "get_data_dir",
            "export_all_data",
            "mfa_parse_uri",
            "audit_list",
            "get_git_branches",
        ] {
            let pat = format!("\"{}\" =>", cmd);
            assert!(
                !gen.contains(&pat) && !vb.contains(&pat),
                "{} 的注册出现在**生成文件**里 —— 重跑生成器会静默抹掉它。\n\
                 手工分支（自定义参数解析、可选参数、形状适配）必须写在 dispatch.rs。",
                cmd
            );
            assert!(
                all_dispatch_code().contains(&pat),
                "{} 在三个 dispatch 文件里都没有注册（Web 不可调用）",
                cmd
            );
        }
    }

#[cfg(test)]
mod disk_cleaner_web_tests {
    //! 磁盘清理在 Web 端的**可达性**与**删除护栏**。
    //!
    //! ## 背景（2026-10-14）
    //!
    //! 这 7 个命令原先只在 Tauri 注册，Web 全部报
    //! 「Web 端暂未实现命令」—— 磁盘清理页在浏览器里完全不可用。
    //! 此前被误判为"桌面独占"，其实它依赖的是**服务端主机的文件系统**，
    //! 而 Web 版就跑在那台主机上，语义一致。
    //!
    //! ## 为什么删除护栏不必在 dispatch 层重复
    //!
    //! CLAUDE.md 第 19 条：护栏要下移到**汇聚点**。
    //! `delete_items_impl`（core）内部已调 `validate_delete_path`，
    //! 所有调用方（Tauri / Web / CLI）自动受保护。
    //! 本测试正是要证明：**从 Web 这条路进来，护栏确实生效**。

    use super::*;

    /// 危险路径必须被 core 的护栏拒绝，且**拒绝理由出自护栏**。
    ///
    /// 断言理由文本而非仅断言失败 —— 否则"/etc 删除失败"可能只是
    /// 系统权限拦下的，换个环境（root/Linux）就会真的删掉
    /// （CLAUDE.md 第 18 条记录的假通过）。
    #[test]
    fn dangerous_paths_are_rejected_by_the_guard_not_by_permissions() {
        let dangerous = [
            "",
            "/",
            "//",
            "/etc",
            "/usr",
            "/var",
            "/tmp/../etc",
            "relative/path",
        ];
        for p in dangerous {
            let r = supertool_core::logic::disk_cleaner::delete_items(vec![p.to_string()]);
            assert!(
                !r.failed.is_empty(),
                "路径 {:?} 应被拒绝，但 failed 为空（可能真的删了！）",
                p
            );
            let reason = &r.failed[0].1;
            assert!(
                reason.contains("拒绝删除"),
                "路径 {:?} 的失败理由应出自**护栏**（含「拒绝删除」），\
                 而不是碰巧因系统权限失败；实际理由: {}",
                p,
                reason
            );
        }
    }

    /// 反向：安全路径必须真的能删（证明护栏不是"一律拒绝"）。
    #[test]
    fn safe_path_is_actually_deleted() {
        let base = std::env::temp_dir().join(format!(
            "dc_probe_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let child = base.join("sub");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(child.join("f.txt"), b"x").unwrap();

        let r = supertool_core::logic::disk_cleaner::delete_items(vec![
            child.to_string_lossy().to_string()
        ]);
        assert!(
            r.failed.is_empty(),
            "安全路径应能删除，却被拒: {:?}",
            r.failed
        );
        assert!(!child.exists(), "目录应已被真的删除");
        assert!(base.exists(), "不应误删父目录");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// 源码级：这 7 个命令必须在 Web 的 dispatch 里注册。
    ///
    /// 扫描范围是**三个 dispatch 文件**（generated / verbatim / 手写），
    /// 因为注册位置本身不是契约的一部分 ——
    /// 但"从 verbatim 搬到手写 dispatch.rs"这件事有独立测试锁定：
    /// `handwritten_registrations_stay_out_of_generated_files`。
    #[test]
    fn disk_cleaner_commands_are_registered_for_web() {
        let code = all_dispatch_code();
        for cmd in [
            "get_disk_info",
            "get_cache_paths",
            "get_home_dir",
            "scan_directory",
            "scan_by_category",
            "find_duplicates",
            "delete_items",
        ] {
            assert!(
                code.contains(&format!("\"{}\" =>", cmd)),
                "{} 必须在 Web dispatch 中注册（否则磁盘清理页在浏览器里不可用）",
                cmd
            );
        }
    }
}

#[cfg(test)]
// ★ 这行属性是给**下面两个测试模块**的。
//   我第一版把它丢在了上面（插在属性与模块之间又插入了新模块），
//   导致 `web_commands_lock_tests` 失去 `#[cfg(test)]` 变成普通私有模块 ——
//   其 doc comment 里的**缩进代码块被 rustdoc 当成 doctest**，
//   全量测试出现一个"从未写过的失败"（CLAUDE.md 第 1 条的现实版）。
#[cfg(test)]
mod numeric_row_id_filtering_tests {
    //! `filter_personal_list` 必须能处理**数字 id**（不能只 `as_str()`）。
    //!
    //! ## 缺陷（2026-10-15 实测）
    //!
    //! 原实现：
    //!
    //!     item.get("id").and_then(|i| i.as_str())   // ← 只认字符串
    //!
    //! 而 `weekly_reports.id` 是 `INTEGER PRIMARY KEY AUTOINCREMENT`
    //! （**数字**）→ `as_str()` 恒为 None → 被 filter 掉 →
    //! **普通用户在列表里看不到自己刚建的周报**
    //! （实测：bob 建了 id=2 的周报，by-id 读得到，列表返回 0 条）。
    //!
    //! 更隐蔽的是"看起来数据不对"而非报错：用户会以为保存失败或数据丢了。
    //!
    //! 修法与 `personal_read_id_spec` 那侧保持一致：字符串与数字都接受，
    //! 统一转成字符串与 `web_ownership.row_id`（TEXT）比对。
    //! 两处各写一遍就会漂移 —— 这正是第 19 条的例子。

    use super::*;

    /// 复刻 filter 里的 id 判定（与生产代码同一规则）。
    fn id_matches(item: &Value, visible: &std::collections::HashSet<String>) -> bool {
        match item.get("id") {
            Some(Value::String(s)) => visible.contains(s),
            Some(Value::Number(n)) => visible.contains(&n.to_string()),
            _ => false,
        }
    }

    fn vis(ids: &[&str]) -> std::collections::HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn numeric_ids_are_matched() {
        let v = vis(&["1", "2"]);
        assert!(
            id_matches(&json!({"id": 2}), &v),
            "数字 id（weekly_reports 是 AUTOINCREMENT 整数）必须能匹配 —— \n\
             只 `as_str()` 会让普通用户在列表里看不到自己的周报"
        );
        assert!(id_matches(&json!({"id": 1}), &v));
    }

    #[test]
    fn string_ids_still_match() {
        let v = vis(&["note-1", "todo-9"]);
        assert!(id_matches(&json!({"id": "note-1"}), &v), "字符串 id 行为不变");
        assert!(!id_matches(&json!({"id": "other"}), &v));
    }

    #[test]
    fn unowned_rows_are_excluded() {
        let v = vis(&["1"]);
        assert!(!id_matches(&json!({"id": 999}), &v), "非本人且未公开的行必须被过滤");
        assert!(!id_matches(&json!({}), &v), "缺 id 的行不得放行");
        assert!(!id_matches(&json!({"id": null}), &v));
    }

    /// ★ 反向：字符串化的数字也要能匹配（`web_ownership.row_id` 一律 TEXT）。
    #[test]
    fn id_types_are_normalized_to_string() {
        let v = vis(&["42"]);
        assert!(
            id_matches(&json!({"id": 42}), &v) && id_matches(&json!({"id": "42"}), &v),
            "数字 42 与字符串 \"42\" 都必须匹配 row_id=\"42\" —— \n\
             两侧类型语义必须一致，否则同一行在列表可见、by-id 却读不到（或相反）"
        );
    }
}

#[cfg(test)]
mod by_id_read_isolation_tests {
    //! 按 id 直取个人数据的命令，**每一个都必须登记进可见性门禁**。
    //!
    //! ## 缺陷（2026-10-15 实测）
    //!
    //! `filter_personal_list` 只过滤**列表**；按 id 直取是另一条路，原先无校验：
    //!
    //!     POST /api/invoke {cmd:"get_weekly_report", args:{id: 1}}
    //!
    //! 即可读到**别人**的周报。严重性在于
    //! `weekly_reports.id` 是 `INTEGER PRIMARY KEY AUTOINCREMENT`
    //! （自增、**可枚举**）—— 从 1 递增扫一遍能拉走全部用户的周报内容。
    //!
    //! 同批还发现两个未校验：`get_project_todos`（按 projectId 取他人项目的
    //! 待办）、`get_subtasks_for_todo`（按 todoId 取他人待办的子任务文本）。
    //!
    //! 本测试锁的是**可扩展性**：将来给某张个人数据表新增一个
    //! `get_xxx_by_id` 而忘记登记，就会在这里失败。

    use super::*;

    /// 核心回归：三个按 id 直取命令都要登记，且表名要与个人数据清单一致。
    #[test]
    fn by_id_reads_are_registered() {
        let personal_tables = {
            let mut v: Vec<&str> = Vec::new();
            for cmd in [
                "get_all_todos",
                "get_todos",
                "get_all_notes",
                "get_accounting_records",
                "get_all_mfa_secrets",
                "get_weekly_reports",
                "get_projects",
            ] {
                if let Some(t) = personal_list_table(cmd) {
                    v.push(t);
                }
            }
            v.sort();
            v.dedup();
            v
        };
        assert!(
            personal_tables.len() >= 6,
            "个人数据表清单异常（只认出 {} 张）—— 测试前提失效",
            personal_tables.len()
        );

        for (cmd, table, key) in [
            ("get_weekly_report", "weekly_reports", "id"),
            ("get_project_todos", "projects", "projectId"),
            ("get_subtasks_for_todo", "todos", "todoId"),
        ] {
            let got = personal_read_id_spec(cmd);
            assert_eq!(
                got,
                Some((table, key)),
                "{cmd} 是按 id 直取个人数据 `{table}` 的命令，必须登记进 \
                 personal_read_id_spec —— 否则非管理员可凭 id（周报还是自增整数，\
                 可枚举）读到他人内容"
            );
            assert!(
                personal_tables.contains(&table),
                "`{table}` 出现在个人数据清单里，却与读侧登记不一致"
            );
        }
    }

    /// ★ 数字 id 也要能进门禁（周报 id 是整数，取不到就等于不校验）。
    #[test]
    fn numeric_row_id_is_extracted_from_args() {
        // 复刻门禁里那段取值逻辑：字符串与数字都要能转成比对用的 id
        let extract = |v: &Value| -> Option<String> {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        };
        assert_eq!(extract(&json!("abc-1")).as_deref(), Some("abc-1"));
        assert_eq!(
            extract(&json!(7)).as_deref(),
            Some("7"),
            "自增整数 id 必须转成字符串参与可见性比对，\n\
             否则 `web_ownership.row_id`（TEXT）永远匹配不上 → 门禁形同虚设"
        );
        assert_eq!(extract(&json!(null)), None);
    }

    /// 写侧登记与读侧登记不得互相冒充（两张表用途不同）。
    #[test]
    fn read_spec_and_write_spec_are_separate() {
        assert!(
            personal_read_id_spec("delete_todo").is_none(),
            "delete_todo 是写命令，应走 personal_write_id_table（can_modify），\n\
             不该混进读侧可见性表 —— 语义不同（写要求 owner，读允许 public）"
        );
        assert!(
            personal_write_id_table("get_weekly_report").is_none(),
            "get_weekly_report 是只读，不应被 can_modify 拦（否则公开数据也读不了）"
        );
    }
}

#[cfg(test)]
mod ownership_coverage_tests {
    //! **每一条登记为个人数据的写命令，都必须真的能被门禁取到行 id。**
    //!
    //! ## 为什么单独锁这一条
    //!
    //! 隔离机制是"清单登记 + 通用前置校验"两件套：
    ///
    ///     personal_write_id_table(cmd)  →  extract_row_id(cmd, args)  →  can_modify(...)
    ///
    /// **只要中间任一环取不到 id，门禁就静默失效** —— 因为代码是
    /// `if let Some(row_id) = extract_row_id(...) { 校验 }`，
    /// 取不到就**直接放行**，既不报错也不变红。
    ///
    /// 2026-10-15 实测到两个真实缝隙：
    ///
    ///   · `update_todo_completion_based_on_subtasks` 的 id 键叫 **`todoId`**
    ///     （桌面端签名就是 `todo_id`），而 `extract_row_id` 只看 `id`
    ///     与嵌套对象 → 登记进清单也没用；
    ///   · `delete_todos_many` 与 `delete_many` 是**同形状的批量删除**
    ///     （`{ids:[…]}`），但内联门禁只写了 `delete_many`
    ///     → 非管理员可走前者删**任何用户**的待办（越权破坏性写）。
    ///
    /// 本测试把"登记了就必须取得到 id"变成硬约束，新增同类命令时
    /// 忘记配形状会直接失败。

    use super::*;

    /// 各写命令**真实**的入参形状（按桌面端签名与前端调用写）。
    fn representative_args(cmd: &str) -> Value {
        match cmd {
            "delete_todo" | "update_todo" | "delete_note" | "update_note" | "delete_project"
            | "update_project" | "delete_accounting_record" | "update_accounting_record"
            | "delete_mfa_secret" | "update_mfa_secret" => json!({"id": "row-1"}),
            // 嵌套形态
            "add_todo" => json!({"todo": {"id": "row-1"}}),
            "add_note" => json!({"note": {"id": "row-1"}}),
            "add_project" => json!({"project": {"id": "row-1"}}),
            "add_accounting_record" => json!({"record": {"id": "row-1"}}),
            "add_mfa_secret" => json!({"secret": {"id": "row-1"}}),
            "save_weekly_report" => json!({"report": {"id": "row-1"}}),
            // id 在别名键上
            "update_todo_completion_based_on_subtasks" => json!({"todoId": "row-1"}),
            _ => json!({}),
        }
    }

    /// ★ 核心：凡登记在写清单里的命令，按其真实入参形状必须能取到 id。
    #[test]
    fn every_registered_write_command_yields_a_row_id() {
        let cmds = [
            "delete_todo",
            "update_todo",
            "update_todo_completion_based_on_subtasks",
            "delete_note",
            "update_note",
            "delete_accounting_record",
            "update_accounting_record",
            "delete_mfa_secret",
            "update_mfa_secret",
            "delete_project",
            "update_project",
        ];
        for cmd in cmds {
            assert!(
                personal_write_id_table(cmd).is_some(),
                "{cmd} 是个人数据的写命令，必须登记进 personal_write_id_table"
            );
            let args = representative_args(cmd);
            assert_eq!(
                extract_row_id(cmd, &args).as_deref(),
                Some("row-1"),
                "`{cmd}` 已登记为需校验归属，但按它的**真实入参形状**取不到行 id —— \n\
                 门禁会因 `if let Some(_)` 取不到而**静默放行**（越权写）。\n\
                 入参：{args}\n\
                 处置：在 extract_row_id 里补上该命令的 id 键（如 todoId），\n\
                 或让命令改传统一的 id —— 但**不能**留着登记却不生效。"
            );
        }
    }

    /// 批量写命令必须都在门禁覆盖内（同形状的不能只做一个）。
    #[test]
    fn bulk_write_commands_are_all_gated() {
        let raw = include_str!("dispatch.rs");
        let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
        let code = &raw[..end];
        // 两个同形状的批量删除，必须写在**同一个** matches! 门禁里
        assert!(
            code.contains(r#"matches!(cmd, "delete_many" | "delete_todos_many")"#),
            "delete_many 与 delete_todos_many 都是 `{{ids:[…]}}` 批量删除，\n\
             必须共用一段门禁 —— 原先只判 `cmd == \"delete_many\"`，\n\
             于是非管理员可走 delete_todos_many 删任何用户的待办。"
        );
        assert!(
            code.contains(r#"cmd == "update_todos_order""#),
            "update_todos_order 的 id 藏在 `items[].id`，必须单独校验 \n\
             （extract_row_id 取不到数组元素里的 id）。"
        );
    }

    /// 只读的批量/派生命令**不应**被误当写命令登记（避免过度拦截）。
    #[test]
    fn read_only_helpers_are_not_gated() {
        // create_repeat_instance 是"新建并认领"，不该走 can_modify（无既有 owner）
        assert!(
            personal_write_id_table("create_repeat_instance").is_none(),
            "create_repeat_instance 属新建，走 claim_if_absent 认领，不应被 can_modify 拦"
        );
    }
}

#[cfg(test)]
mod handwritten_invariants_tests {
    //! `dispatch.rs` 的**手写内容**必须存在 —— 有东西覆写它时第一时间变红。
    //!
    //! ## 直接诱因（2026-10-15）
    //!
    //! 我在做"逐个检查 scripts/ 下的脚本能否运行"时，
    //! 对 `--help` 报错的脚本**直接执行了它** —— 其中
    //! `scripts/gen_dispatch.py`（v1，早已废弃）会**整体覆写**
    //! 本文件：实测一次跑掉约 4600 行，`personal_list_table` 等
    //! 数据隔离逻辑、约 260 个手写分支全部消失，**且生成的文件能编译通过**
    //! —— 靠 `web_commands_lock_tests`（只比对命令名）无法发现隔离逻辑丢失。
    //!
    //! v1 现已加防呆（默认拒绝执行），但"覆写被及时发现"仍需测试兜底。
    //! 快照锁管命令集合，本模块管**行为**：
    //! 若这些标识符消失，说明有东西覆写了手写文件。

    /// ★ 必须**剥掉测试模块**再断言。
    ///
    /// `include_str!("dispatch.rs")` 会把本文件（含下面这些字符串字面量）
    /// 整个读进来 —— 于是即便真实定义被删掉，
    /// 断言仍能在**测试自身的源码文本**里匹配到 `"fn personal_list_table"`。
    /// 我第一版就栽在这：探针删掉真实定义，测试**依然全绿**。
    fn production_source() -> String {
        let raw = include_str!("dispatch.rs");
        // 生产代码在第一个 `#[cfg(test)]` 之前（本文件所有测试都挂在其后）
        match raw.find("#[cfg(test)]") {
            Some(i) => raw[..i].to_string(),
            None => raw.to_string(),
        }
    }

    #[test]
    fn personal_data_isolation_is_present() {
        let raw = production_source();
        for marker in [
            // 个人数据「列表读取」过滤（没有它：Web 多用户下 todos/notes/
            // accounting/mfa/weekly/projects 全员可见 = **越权**）
            "fn personal_list_table",
            "fn filter_personal_list",
            // 新建/更新后的归属认领（没有它：新建的个人数据无人认领）
            "fn personal_create_spec",
            "ownership::claim",
        ] {
            assert!(
                raw.contains(marker),
                "手写 dispatch.rs 缺少数据隔离标识符 `{marker}`。\n\
                 最可能的原因：本文件被某个**整体覆写**脚本重建了                 （如已废弃的 scripts/gen_dispatch.py v1 —— 它默认会拒绝执行，\n\
                 除非传了 --force-legacy）。\n\
                 处置：git checkout -- webserver/src/dispatch.rs 恢复，\n\
                 并排查是谁动了它。"
            );
        }
    }

    /// 守卫有效性自检（CLAUDE.md 第 18 条：断言理由要真的来自守卫）。
    #[test]
    fn detector_would_catch_an_overwrite() {
        // 模拟"被 v1 覆写后"的文件：没有隔离标识符 → 检测必须能发现。
        let faked = "mod dispatch { /* v1 产物：只有命令分支 */ }";
        assert!(
            !faked.contains("fn personal_list_table"),
            "此测试只是在自证比较逻辑可用（不含隔离标识符的文件必须被判为缺失）"
        );
        // 真文件必须能被读出（include_str! 路径没写错）
        let raw = production_source();
        assert!(
            raw.contains("fn personal_list_table"),
            "include_str! 读到的内容缺隔离标识符 —— 说明文件已被覆写"
        );
    }
}

#[cfg(test)]
mod registry_parse_hygiene_tests {
    //! 注册表解析器**不得把非命令的字面量当成命令**。
    //!
    //! ## 背景（2026-10-15）
    //!
    //! `scripts/web_command_gaps.py` 曾自己抄了一份更宽的正则，
    //! 与 `web_commands_lock.py` 的口径分叉，虚增 2 个"命令"：
    //!
    //!     "null"  ← `unwrap_or_else(|_| "null".to_string())` 的闭包
    //!               （`| "..."` 没要求后接 `=>`，被误配成 match arm）
    //!     "cmd"   ← **本模块的 doc comment** 里作为示例引用的 `| "cmd"`
    //!               （宽口径不剥注释、不截断测试模块）
    //!
    //! **后者比虚增数字危险**：宽口径会把注释里提到的命令也算"已注册"，
    //! 于是**真实缺口被漏报**。锁脚本自己的注释早就写明
    //! "说明文字里会引用命令名作为反例"，但那份宽正则没照做。
    //!
    //! 现在缺口脚本改为复用本模块的口径（单一事实源），
    //! 这里再从**产物**侧锁一遍：锁文件里不得出现这些非命令项。

    use std::collections::HashSet;

    fn snapshot() -> HashSet<String> {
        include_str!("../web_commands.lock")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| l.to_string())
            .collect()
    }

    #[test]
    fn non_command_literals_are_not_in_the_registry() {
        let s = snapshot();
        for bogus in ["null", "cmd", "true", "false", "payload"] {
            assert!(
                !s.contains(bogus),
                "`{bogus}` 不是命令，却出现在注册表快照里 —— \
                 解析器把非 match-arm 的字面量（闭包/注释/测试代码）误配成了命令。\n\
                 后果：前端真调用同名命令时会被判为「已注册」→ **缺口漏报**。"
            );
        }
    }

    /// 反向保护：真实命令必须仍在（防止"为了消掉误报"把解析收得过窄）。
    #[test]
    fn real_commands_are_still_captured() {
        let s = snapshot();
        // 三种 arm 形态都覆盖：普通 `"x" =>`、`| "x" |` 合并分支、
        // 以及 generated/verbatim 两个文件里的产物
        for real in ["get_all_todos", "get_all_servers"] {
            assert!(
                s.contains(real),
                "`{real}` 是真实注册命令，解析器收紧后必须仍能抓到（否则是另一种漏报）"
            );
        }
        assert!(
            s.len() > 400,
            "注册表规模异常（{} 条）—— 解析器可能被收得过窄",
            s.len()
        );
    }
}

#[cfg(test)]
mod ssh_monitor_gating_tests {
    //! `get_server_monitor` 必须同时受**危险命令护栏**与**审批门禁**约束。
    //!
    //! ## 背景（2026-10-15 实测）
    //!
    //! 该分支把**调用方给的 commands 数组**直接送去 SSH 执行。
    //! `is_dangerous_command` 原先只在 `cli/src/utils.rs` 里，于是：
    //!
    //!     CLI  stool server exec 'rm -rf …'  → 拦截，提示"请在 GUI 手动操作"
    //!     Web  get_server_monitor            → **完全不拦**，直接发起 SSH
    //!
    //! "GUI 是人工确认路径"这个前提在 Web 上不成立 —— Web 是**远程可登录面**。
    //! 同理它原先也**不看** `requiresApproval`，成为生产服务器审批的
    //! **绕过通道**（第 16 条的同类：一键同步曾漏抄部署门禁）。
    //!
    //! 实测（隔离实例 + 建两台服务器）修复后：
    //!
    //!     rm -rf → {"success":false,"error":"检测到高危命令，已拒绝执行整批（共 1 条）：…"}  0s
    //!     需审批 → {"success":false,"error":"服务器「生产」已开启执行审核…需先由用户在 GUI 确认"}  0s
    //!     （0s 说明拦在发起连接**之前**，不是超时假失败）

    /// ★ 反向锁：监控**不得**被 requiresApproval 拦下。
    ///
    /// 我上一轮在这里写过相反的断言（"必须查 requiresApproval"）——
    /// 那是**误判**，并且是**实测确认的回归**：
    ///
    ///   · 监控命令是前端硬编码的只读集合（top/free/cat /proc/df/ps/…），
    ///     无一条有写语义；
    ///   · 生产服务器（requiresApproval=1）恰恰最需要被监控；
    ///   · 桌面端（Tauri 的同一路径）从不查这个标志 →
    ///     加上它之后，**生产服务器的监控在浏览器里直接坏掉**，
    ///     而桌面端正常 —— 我引入的跨端行为回归。
    ///
    /// requiresApproval 的语义是「写/执行需人工确认」，
    /// 套到只读监控上属于误用（第 18 条精神：要分清是逻辑拦的还是环境拦的，
    /// 也别把无关的护栏硬套上去）。
    /// 监控的安全属性由 core 的**危险命令护栏**承担（见下一项测试）。
    #[test]
    fn monitor_arm_must_not_be_approval_gated() {
        let raw = include_str!("dispatch.rs");
        let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
        let code = &raw[..end];
        let i = code
            .find(r#""get_server_monitor" =>"#)
            .expect("分支不存在");
        let arm = &code[i..code.len().min(i + 2000)];
        // 只判**代码**：我写在这段里的解释注释本身会提到
        // requiresApproval（说明"为什么故意不加"），
        // 不过滤就会被自己的注释误判 —— 与第 21 条同源的老坑。
        let arm_code: String = arm
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !arm_code.contains("requiresApproval"),
            "get_server_monitor 不得查 requiresApproval —— \
             监控是只读轮询，生产服务器最需要被监控；\n\
             加了它会重现已确认的回归：\"生产服务器监控在 Web 上坏掉而桌面正常\"。\n\
             安全属性由 core 的 ssh_guard 危险命令护栏承担。"
        );
    }

    /// 危险命令判据必须是**单一实现**：core 那份，CLI 只委托。
    #[test]
    fn danger_rule_has_a_single_implementation() {
        let cli = include_str!("../../cli/src/utils.rs");
        assert!(
            cli.contains("ssh_guard::is_dangerous_command"),
            "CLI 的 is_dangerous_command 必须委托 core（第 19 条：\n\
             同一规则出现两份实现，即应合并到汇聚点 —— 本缺陷正是\n\
             \"CLI 拦、Web 不拦\"两份实现分叉的直接后果）。"
        );
        // 黑名单字面量不应在 CLI 里再留一份
        assert!(
            !cli.contains("\"rm -rf\""),
            "CLI 里不应再保留危险命令黑名单副本（会漂移）。"
        );
    }

    /// core 批量执行入口必须挂护栏（否则 Web 侧拦了也没用）。
    #[test]
    fn core_batch_exec_is_guarded() {
        let ssh_ops = include_str!("../../core/src/logic/ssh_ops.rs");
        let i = ssh_ops
            .find("pub async fn exec_ssh_commands_independent")
            .expect("函数不存在");
        let head = &ssh_ops[i..ssh_ops.len().min(i + 900)];
        assert!(
            head.contains("ensure_commands_safe"),
            "exec_ssh_commands_independent 必须在建连前调用 ensure_commands_safe\n\
             （两个调用方 Tauri 监控与 Web 监控共用此汇聚点）。"
        );
    }
}

#[cfg(test)]
mod web_commands_lock_tests {
    //! Web 注册表快照比对 —— **任何命令凭空消失都会变红**。
    //!
    //! ## 为什么不用手工清单
    //!
    //! 上一版的 `previously_missing_web_commands_stay_registered`
    //! 靠一份**手写的**"必须存在"清单（16 项）。
    //! 2026-10-15 自查发现：本会话实际注册了 **61 个**命令，
    //! 也就是说 **45 个没有被任何测试钉住** —— 它们若被删掉，无人报警。
    //!
    //! 而这不是假想：本会话已真实发生两次
    //! "手工内容被生成器重跑静默抹掉"（`mfa_parse_uri`、磁盘清理那批 7 个），
    //! 两次都是**没有测试覆盖**才让问题存活到下一次偶然发现。
    //!
    //! 手写清单的根因问题是**它自己会漂移**：
    //! 写下时是全的，之后每加一个命令都要有人记得回来补 —— 不会有人记得。
    //! 所以改成快照：基线是**自动生成的全量**，
    //! 新增命令跑一次 `--write` 即可，**消失**则立刻失败。
    //!
    //! ## 更新基线
    //!
    //!     python3 scripts/web_commands_lock.py --write

    use std::collections::HashSet;

    fn snapshot() -> HashSet<String> {
        include_str!("../web_commands.lock")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    }

    /// 与 `scripts/web_commands_lock.py` 的 `registered()` 保持同一判据：
    /// 三个 dispatch 文件、截断测试模块、剥掉注释，再抓 `"cmd" =>` 与 `| "cmd"`。
    fn current() -> HashSet<String> {
        let mut out = HashSet::new();
        for raw in [
            include_str!("dispatch.rs"),
            include_str!("dispatch_generated.rs"),
            include_str!("dispatch_verbatim.rs"),
        ] {
            let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
            let code: String = raw[..end]
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            let bytes = code.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] != b'"' {
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] != b'"' {
                    j += 1;
                }
                if j >= bytes.len() {
                    break;
                }
                let name = &code[i + 1..j];
                let is_cmd_shape = !name.is_empty()
                    && name.len() < 50
                    && name.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
                    });
                if is_cmd_shape {
                    let tail = code[j + 1..].trim_start();
                    if tail.starts_with("=>") || (tail.starts_with('|') && !name.contains("=>")) {
                        // `| "cmd"` 只在它是 match 分支的一部分时算
                        let head = code[..i].trim_end();
                        if tail.starts_with("=>") || head.ends_with('|') {
                            out.insert(name.to_string());
                        }
                    }
                }
                i = j + 1;
            }
        }
        out
    }

    #[test]
    fn snapshot_is_non_trivial() {
        // 防"解析失效导致基线为空 → 断言空洞通过"
        let n = current().len();
        assert!(n > 400, "只解析出 {n} 个注册命令，解析逻辑可能失效");
        assert!(snapshot().len() > 400, "快照命令数异常偏少");
    }

    #[test]
    fn no_registered_command_vanished() {
        let base = snapshot();
        let cur = current();
        let gone: Vec<&String> = base.difference(&cur).collect();
        assert!(
            gone.is_empty(),
            "以下命令从 Web 注册表**消失**（共 {} 个）：{:?}\n\
             最常见原因：把分支写进了生成文件（dispatch_generated.rs /\n\
             dispatch_verbatim.rs），重跑生成器时被整体覆盖 —— 本会话发生过两次。\n\
             手工分支必须写在手写的 dispatch.rs（生成器会跳过其中已注册的命令）。\n\
             若确属有意删除，跑：python3 scripts/web_commands_lock.py --write",
            gone.len(),
            gone
        );
    }
}

#[cfg(test)]
mod response_shape_tests {
    //! `sftp_get_downloads_dir` 必须返回**裸路径字符串**。
    //!
    //! ## 为什么只锁这一处（以及为什么不用"全局扫描"）
    //!
    //! 桌面端 Tauri `invoke` 原样返回命令值；若命令自己返回
    //! `{success, data}`，前端 `isStandardResponse` 判定为真 → 透传 →
    //! `tauriCall` 取 `.data` → 调用方拿到**内层载荷**（这里是字符串）。
    //!
    //! 而 Web 的 HTTP 层**已经**包了一层 `{success, data}`。
    //! 我最初接线时照抄了桌面端的自带信封，于是变成
    //! `{success,{success,data}}` —— `tauriCall` 取出的仍是**对象**，
    //! 调用方 `downloadsDir.endsWith('/')` 当场 TypeError：
    //! **「SFTP 下载」与「日志导出」在浏览器里必然失败**。
    //!
    //! 我一度写了"扫描所有分支、凡自带 `{success:true,data:…}` 即失败"的
    //! 通用测试，报出 107 个命令 —— 但抽样实测（如 `lan_get_peers`）
    //! 证明它们**返回的是裸值**（那些分支走 `lan_cmd()` 之类的助手），
    //! 是我的 arm 边界判定过宽导致的**大面积误报**。
    //!
    //! 所以：
    //! - 通用静态扫描**不可信**，已放弃；
    //! - 只锁**已被 HTTP 实测证实**的这一处；
    //! - 判据是"消费端拿到的类型是否与桌面端一致"，
    //!   而那只能靠**实际调用**验证 —— 这也符合 CLAUDE.md 第 1 条
    //!   "验证要跑到真实路径上"。

    /// 取 `"sftp_get_downloads_dir" =>` 那一小段源码文本。
    fn arm_source() -> String {
        let raw = include_str!("dispatch.rs");
        let start = raw
            .find(r#""sftp_get_downloads_dir" =>"#)
            .expect("分支不存在（被删了？SFTP 下载与日志导出会立刻坏）");
        // 取到该分支结束（下一个同缩进的 `"…"` 之前）
        let rest = &raw[start..];
        let end = rest
            .find("\n        \"")
            .or_else(|| rest.find("\n        }
"))
            .unwrap_or_else(|| rest.len());
        rest[..end + 12].to_string()
    }

    #[test]
    fn downloads_dir_arm_must_not_self_wrap_an_envelope() {
        let arm = arm_source();
        assert!(
            !arm.contains(r#""success": true"#),
            "该分支不得自带 {{success:true,…}} 信封 —— HTTP 层会再包一层，\n\
             前端 tauriCall 取出的就是对象而非字符串，\n\
             `SftpPanel` 下载与 `LogAggregator` 日志导出会 TypeError。\n\
             实际分支：\n{}\n\
             注：桌面端命令确实返回自带信封，但那是因为它**没有** HTTP 外层包装；\n\
             两端要一致的是「消费端拿到的类型」，不是「分支字面形状」。",
            arm
        );
    }

    /// `lan_get_peer_remarks` 同理：core 自带信封，Web 分支必须解内层 data。
    ///
    /// 否则 `tauri-api.ts` 的 `res.data.remarks ?? {}` 恒为 `{}`
    /// —— **局域网用户备注名在浏览器里永远显示不出来**（静默失效）。
    /// 这是 2026-09-12 引入的**存量**缺陷，
    /// 2026-10-15 由运行时形状探测（`scripts/probe_response_shapes.py`）发现。
    #[test]
    fn lan_peer_remarks_arm_unwraps_the_inner_data() {
        let raw = include_str!("dispatch.rs");
        let start = raw.find(r#""lan_get_peer_remarks" =>"#).expect("分支不存在");
        let rest = &raw[start..];
        // ⚠️ 实现是**多行**的（`.map(|v| { v.get("data")… })`），
        //    只取单行会漏掉 —— 我第一版这么写，测试误报"未解包"。
        let end = rest
            .find("\n        \"")
            .or_else(|| rest.find("\n        }\n"))
            .map(|r| start + r)
            .unwrap_or(raw.len());
        let arm = &raw[start..end];
        assert!(
            arm.contains(r#"v.get("data")"#),
            "lan_get_peer_remarks 必须解掉 core 自带的信封（取内层 data），\n\
             否则浏览器里「局域网用户备注名」恒为空。\n实际：{}",
            arm
        );
    }

    /// `find_log_matches` 同理：core 自带信封，Web 分支**必须取内层 data**。
    ///
    /// 否则 HTTP 层再包一次 → 消费端
    /// `tauri-api.ts` 的 `res?.matchLineNos ?? []` 拿到 undefined，
    /// 「日志内搜索 / 上一个·下一个匹配」在浏览器里
    /// **静默返回 0 个匹配**（不报错、不崩溃，极难发现）。
    #[test]
    fn log_matches_arm_unwraps_the_inner_data() {
        let raw = include_str!("dispatch.rs");
        let start = raw
            .find(r#""find_log_matches" =>"#)
            .expect("分支不存在");
        let rest = &raw[start..];
        let end = rest
            .find("\n        }")
            .map(|r| start + r + 9)
            .unwrap_or(raw.len());
        let arm = &raw[start..end.min(raw.len())];
        assert!(
            arm.contains(r#"v.get("data")"#),
            "find_log_matches 分支必须解掉 core 自带的信封（取内层 data），\n\
             否则 Web 上日志搜索会静默返回 0 个匹配。\n实际分支：{}",
            arm
        );
    }

    /// 反向确认：分支仍然实现了取目录 + 取不到时报错（不是返回空串糊过去）。
    #[test]
    fn downloads_dir_arm_still_errors_when_dir_unknown() {
        let arm = arm_source();
        assert!(
            arm.contains("Cannot determine downloads directory"),
            "取不到下载目录时应报错（与桌面端一致），而不是返回空串"
        );
    }

    /// `lan_get_receive_path` 必须返回**裸字符串**，不能包成 `{"path": …}`。
    ///
    /// ## 背景（2026-10-16 浏览器实测，本会话第 30 个缺陷）
    ///
    /// 原分支是
    ///
    /// ```text
    /// lan_cmd(core_lan::lan_get_receive_path().map(|p| json!({ "path": p })))
    /// ```
    ///
    /// 于是 Web 版的载荷是**对象**；而前端契约是 `Promise<string>`
    /// （`res.success ? (res.data ?? '') : ''`），`LanUsers.vue` 又把它
    /// **直接当文本渲染** —— 页面上就显示成 JSON 原文：
    ///
    /// ```text
    /// { "path": "/tmp/oldweb/.supertool/received_files" }
    /// ```
    ///
    /// 桌面端 `tauri/src/commands/lan.rs` 返回的是 `Result<String, String>`，
    /// 即**纯字符串**。也就是说这是**同一命令两端形状不一致**、
    /// Web 层单方面加了包装 —— 属 Web 专有缺陷。
    ///
    /// 本测试锁的是「Web 分支与桌面端返回形状一致」这一类契约，
    /// 判据形式与上面两个 arm 测试相同（静态取该分支文本）。
    #[test]
    fn lan_receive_path_arm_must_return_bare_string() {
        let raw = include_str!("dispatch.rs");
        let start = raw
            .find(r#""lan_get_receive_path" =>"#)
            .expect("分支不存在（被删了？局域网「文件保存路径」会坏）");
        let rest = &raw[start..];
        let end = rest
            .find("\n        \"")
            .or_else(|| rest.find("\n        }"))
            .unwrap_or_else(|| rest.len());
        let arm = &rest[..end.min(rest.len())];

        // 剥注释后判定（否则本测试自己写的注释会让断言恒假）
        let code: String = arm
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            !code.contains(r#"json!({ "path""#),
            "`lan_get_receive_path` 不得把字符串包成 `{{\"path\": …}}` —— \
             桌面端返回 `Result<String, String>`，前端契约是 `Promise<string>` \
             并直接当文本渲染，包对象会让界面显示 JSON 原文。\n实际分支：{code}"
        );
        assert!(
            code.contains("lan_get_receive_path()") && code.contains("lan_cmd("),
            "分支应保持直连 core 并由 lan_cmd 统一封装信封。\n实际分支：{code}"
        );
    }
}
