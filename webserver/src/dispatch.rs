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
        "delete_todo" | "update_todo" => Some("todos"),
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
                .filter(|item| match item.get("id").and_then(|i| i.as_str()) {
                    Some(id) => visible.contains(id),
                    None => false,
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
    // ===== 前置：批量删除（delete_many）逐 id 校验可见性 =====
    if cmd == "delete_many" {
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

    let result = dispatch_command(state_ref, &user, cmd, args).await;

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
    match cmd {
        // ===== 数据库结构对比（带进度：core 命令 + WS 广播 db:compare-progress，与桌面端事件同名同 payload）=====
        "db_compare_structures" => {
            let source_id = arg_str(&args, "sourceId")?;
            let source_db = arg_str(&args, "sourceDb")?;
            let target_id = arg_str(&args, "targetId")?;
            let target_db = arg_str(&args, "targetDb")?;
            let table_name = arg_str_opt(&args, "TableName");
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

        // ===== 审计（TODO: 待实现） =====

        // ===== Git 仓库（db 闭包直调，移植自 tauri/commands/git_repo.rs）=====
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

        // ===== CI/CD 配置（db 闭包直调，移植自 tauri/commands/cicd.rs；deploy 等需事件流的命令暂不开放）=====
        "get_cicd_configs" => {
            let configs = state.core.db_read(|conn| supertool_core::db::cicd::get_all_cicd_configs(conn).map_err(|e| e.to_string()))??;
            serde_json::to_value(&configs).map_err(|e| e.to_string())
        }
        "get_cicd_config_by_id" => {
            let id = arg_str(&args, "id")?;
            let config = state.core.db_read(|conn| supertool_core::db::cicd::get_cicd_config_by_config_id(conn, &id).map_err(|e| e.to_string()))??;
            match config {
                Some(c) => serde_json::to_value(&c).map_err(|e| e.to_string()),
                None => Ok(Value::Null),
            }
        }
        "get_cicd_groups" => {
            let groups = state.core.db_read(|conn| supertool_core::db::cicd::get_cicd_groups(conn).map_err(|e| e.to_string()))??;
            serde_json::to_value(&groups).map_err(|e| e.to_string())
        }
        "save_cicd_config" => {
            // 与桌面端同构：sanitize 兜底 + upsert；modules 数组处理桌面端未用，此处同样忽略
            let config = arg_value(&args, "config");
            let now = chrono::Utc::now().to_rfc3339();
            let mut cicd_config: supertool_core::db::cicd::CicdConfig =
                serde_json::from_value(config).map_err(|e| format!("解析配置失败: {}", e))?;
            supertool_core::db::cicd::sanitize_cicd_config_conditional(&mut cicd_config);
            let result = state.core.db_write(|conn| {
                let existing = match supertool_core::db::cicd::get_cicd_config_by_config_id(conn, &cicd_config.id) {
                    Ok(v) => v,
                    Err(e) => return Err(e.to_string()),
                };
                if existing.is_some() {
                    cicd_config.updated_at = now.clone();
                    if let Err(e) = supertool_core::db::cicd::update_cicd_config(conn, &cicd_config) {
                        return Err(e.to_string());
                    }
                } else {
                    cicd_config.created_at = now.clone();
                    cicd_config.updated_at = now.clone();
                    if let Err(e) = supertool_core::db::cicd::add_cicd_config(conn, &cicd_config) {
                        return Err(e.to_string());
                    }
                }
                match supertool_core::db::cicd::get_cicd_config_by_config_id(conn, &cicd_config.id) {
                    Ok(v) => Ok(v),
                    Err(e) => Err(e.to_string()),
                }
            });
            match result {
                Ok(Ok(Some(c))) => serde_json::to_value(&c).map_err(|e| e.to_string()),
                Ok(Ok(None)) => Err("保存配置失败".to_string()),
                Ok(Err(e)) | Err(e) => Err(e),
            }
        }
        "delete_cicd_config" => {
            let id = arg_str(&args, "id")?;
            let result = state.core.db_write(|conn| -> Result<Value, String> {
                conn.execute("DELETE FROM deploy_modules WHERE configId = ?", [&id])
                    .map_err(|e| e.to_string())?;
                supertool_core::db::cicd::delete_cicd_config(conn, &id).map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            });
            match result {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(e)) | Err(e) => Err(e),
            }
        }

        // ===== CI/CD 读侧：部署历史 / 模块 / 步骤日志（移植自 tauri/commands/cicd.rs；
        // 真实 deploy/cancel/rollback 因依赖流式 deploy-progress 事件与 SSH 构建环境暂不开放，
        // read_log_file 因 Web 多用户下任意路径读取属安全风险，故意不移植——前端读日志走 get_deploy_step_logs 结构化数据）=====
        "get_deploy_logs" => {
            let config_id = arg_str(&args, "configId")?;
            let lim = arg_opt_u64(&args, "limit").unwrap_or(50);
            state.core.db_read(|conn| {
                let mut stmt = conn
                    .prepare("SELECT * FROM deploy_logs WHERE configId = ? ORDER BY createdAt DESC LIMIT ?")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(rusqlite::params![config_id, lim], supertool_core::db::cicd::row_to_deploy_log)
                    .map_err(|e| e.to_string())?;
                let logs: Vec<_> = rows.filter_map(|r| r.ok()).collect();
                serde_json::to_value(&logs).map_err(|e| e.to_string())
            })?
        }
        "get_all_deploy_logs" => {
            let lim = arg_opt_u64(&args, "limit").unwrap_or(50);
            state.core.db_read(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT l.id, l.configId, c.name as configName, l.status, l.createdAt \
                         FROM deploy_logs l LEFT JOIN cicd_configs c ON l.configId = c.id \
                         ORDER BY l.createdAt DESC LIMIT ?",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(rusqlite::params![lim], |row| {
                        Ok(json!({
                            "id": row.get::<_, String>("id")?,
                            "configId": row.get::<_, String>("configId")?,
                            "configName": row.get::<_, Option<String>>("configName")?,
                            "status": row.get::<_, String>("status")?,
                            "createdAt": row.get::<_, String>("createdAt")?,
                        }))
                    })
                    .map_err(|e| e.to_string())?;
                let items: Vec<Value> = rows.filter_map(|r| r.ok()).collect();
                serde_json::to_value(&items).map_err(|e| e.to_string())
            })?
        }
        "get_deploy_modules" => {
            let config_id = arg_str(&args, "configId")?;
            state.core.db_read(|conn| supertool_core::db::cicd::get_deploy_modules(conn, &config_id).map_err(|e| e.to_string()))?
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "get_deploy_step_logs" => {
            let deploy_log_id = arg_str(&args, "deployLogId")?;
            let logs = state.core.db_read(|conn| supertool_core::db::cicd::get_deploy_step_logs(conn, &deploy_log_id).map_err(|e| e.to_string()))??;
            serde_json::to_value(&logs).map_err(|e| e.to_string())
        }
        "save_deploy_module" => {
            let module = arg_value(&args, "module");
            let now = chrono::Utc::now().to_rfc3339();
            let mut dm: supertool_core::db::cicd::DeployModule =
                serde_json::from_value(module).map_err(|e| format!("解析模块失败: {}", e))?;
            dm.created_at = now.clone();
            dm.updated_at = now.clone();
            let result = state.core.db_write(|conn| {
                supertool_core::db::cicd::add_deploy_module(conn, &dm).map_err(|e| e.to_string())
            })??;
            serde_json::to_value(&result).map_err(|e| e.to_string())
        }
        "update_deploy_module" => {
            let module = arg_value(&args, "module");
            let now = chrono::Utc::now().to_rfc3339();
            let mut dm: supertool_core::db::cicd::DeployModule =
                serde_json::from_value(module).map_err(|e| format!("解析模块失败: {}", e))?;
            dm.updated_at = now.clone();
            let result = state.core.db_write(|conn| {
                supertool_core::db::cicd::update_deploy_module(conn, &dm).map_err(|e| e.to_string())
            })??;
            serde_json::to_value(&result).map_err(|e| e.to_string())
        }
        "delete_deploy_module" => {
            let module_id = arg_str(&args, "moduleId")?;
            state.core.db_write(|conn| {
                supertool_core::db::cicd::delete_deploy_module(conn, &module_id).map_err(|e| e.to_string())
            })??;
            Ok(json!({ "success": true }))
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
            match state.wg.connect(
                &config_id, &config_name, &private_key, &peer_public_key, &peer_endpoint,
                preshared_key.as_deref(), address.as_deref(), mtu,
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

        // ===== 未实现 =====
        _ => Err(format!("Web 端暂未实现命令: {}", cmd)),
    }
}
