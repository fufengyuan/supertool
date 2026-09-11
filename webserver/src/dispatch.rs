//! 通用 API 分发
//!
//! 前端通过 POST /api/invoke 调用命令，格式与 Tauri invoke 一致：
//!   { "cmd": "get_all_servers", "args": { ... } }
//!
//! 命令名和参数风格与 Tauri 完全一致（camelCase 参数）。
//! 逐步填充，覆盖所有 179+ Tauri 命令。
//!
//! TODO: 用脚本从 tauri/src/commands/ 批量生成完整 dispatch 表，
//!       现在先实现核心命令验证链路。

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

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("缺少参数: {}", key))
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

/// 命令分发 — 先实现核心命令验证链路
async fn dispatch_command(
    state: &AppState,
    _user: &CurrentUser,
    cmd: &str,
    args: Value,
) -> Result<Value, String> {
    match cmd {
        // ======== 项目 ========
        "get_projects" => {
            let only_active = arg_bool(&args, "onlyActive");
            state.core.get_all_projects(only_active).await
        }
        "add_project" => {
            let project = arg_value(&args, "project");
            state.core.add_project(project).await
        }
        "update_project" => {
            let project = arg_value(&args, "project");
            state.core.update_project(project).await
        }
        "delete_project" => {
            let id = arg_str(&args, "id")?;
            state.core.delete_project(&id).await
        }
        "get_project_stats" => {
            let id = arg_str(&args, "projectId")?;
            state.core.get_project_stats(&id).await
        }
        "get_project_todos" => {
            let id = arg_str(&args, "projectId")?;
            state.core.get_project_todos(&id).await
        }

        // ======== 待办 ========
        "get_all_todos" => state.core.get_all_todos().await,
        "add_todo" => {
            let todo = arg_value(&args, "todo");
            state.core.add_todo(todo).await
        }
        "update_todo" => {
            let todo = arg_value(&args, "todo");
            state.core.update_todo(todo).await
        }
        "delete_todo" => {
            let id = arg_str(&args, "id")?;
            state.core.delete_todo(&id).await
        }
        "get_subtasks_for_todo" => {
            let todo_id = arg_str(&args, "todoId")?;
            state.core.get_subtasks_for_todo(&todo_id).await
        }
        "add_subtask" => {
            let subtask = arg_value(&args, "subtask");
            state.core.add_subtask(subtask).await
        }
        "delete_subtask" => {
            let id = arg_str(&args, "id")?;
            state.core.delete_subtask(&id).await
        }
        "get_all_tags" => state.core.get_all_tags().await,

        // ======== 服务器 ========
        "get_all_servers" => state.core.get_all_servers().await,
        "get_server_by_id" => {
            let id = arg_str(&args, "serverId")?;
            state.core.get_server_by_id(&id).await
        }
        "add_server" => {
            let server = arg_value(&args, "server");
            state.core.add_server(server).await
        }
        "update_server" => {
            let server = arg_value(&args, "server");
            state.core.update_server(server).await
        }
        "delete_server" => {
            let id = arg_str(&args, "id")?;
            state.core.delete_server(&id).await
        }

        // ======== 设置 ========
        "get_setting" => {
            let key = arg_str(&args, "key")?;
            state.core.get_setting(&key).await
        }
        "set_setting" => {
            let key = arg_str(&args, "key")?;
            let value = arg_str(&args, "value")?;
            state.core.set_setting(&key, &value).await
        }

        // ======== 其他：未实现 ========
        _ => {
            Ok(json!({
                "success": false,
                "error": format!("Web 端暂未实现命令: {}", cmd),
                "code": "NOT_IMPLEMENTED"
            }))
        }
    }
}
