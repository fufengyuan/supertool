//! 自动生成的命令分发（纯直通命令）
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
        // ===== accounting :: check_budget_alerts =====
        "check_budget_alerts" => {
            serde_json::to_value(state.core.check_budget_alerts().await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: export_accounting_csv =====
        "export_accounting_csv" => {
            let params = arg_value(&args, "params");
            serde_json::to_value(state.core.export_accounting_csv(params).await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: get_templates =====
        "get_templates" => {
            serde_json::to_value(state.core.get_templates().await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: add_template =====
        "add_template" => {
            let template = arg_value(&args, "template");
            serde_json::to_value(state.core.add_template(template).await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: update_template =====
        "update_template" => {
            let id = arg_str(&args, "id")?;
            let updates = arg_value(&args, "updates");
            serde_json::to_value(state.core.update_template(&id, updates).await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: delete_template =====
        "delete_template" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_template(&id).await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: use_template =====
        "use_template" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.use_template(&id).await?).map_err(|e| e.to_string())
        },
        // ===== accounting :: update_budget =====
        "update_budget" => {
            let id = arg_str(&args, "id")?;
            let updates = arg_value(&args, "updates");
            serde_json::to_value(state.core.update_budget(&id, updates).await?).map_err(|e| e.to_string())
        },
        // ===== alert :: get_email_config =====
        "get_email_config" => {
            serde_json::to_value(state.core.get_email_config().await?).map_err(|e| e.to_string())
        },
        // ===== alert :: get_alert_services =====
        "get_alert_services" => {
            serde_json::to_value(state.core.get_alert_services().await?).map_err(|e| e.to_string())
        },
        // ===== alert :: delete_alert_service =====
        "delete_alert_service" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_alert_service(&id).await?).map_err(|e| e.to_string())
        },
        // ===== alert :: get_alert_resources =====
        "get_alert_resources" => {
            serde_json::to_value(state.core.get_alert_resources().await?).map_err(|e| e.to_string())
        },
        // ===== alert :: delete_alert_resource =====
        "delete_alert_resource" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_alert_resource(&id).await?).map_err(|e| e.to_string())
        },
        // ===== alert :: get_alert_history =====
        "get_alert_history" => {
            serde_json::to_value(state.core.get_alert_history().await?).map_err(|e| e.to_string())
        },
        // ===== assistant_sessions :: get_assistant_session =====
        "get_assistant_session" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.get_assistant_session(&id).await?).map_err(|e| e.to_string())
        },
        // ===== assistant_sessions :: save_assistant_session =====
        "save_assistant_session" => {
            let id = arg_str(&args, "id")?;
            let title = arg_str(&args, "title")?;
            let messages = arg_str(&args, "messages")?;
            serde_json::to_value(state.core.save_assistant_session(&id, &title, &messages).await?).map_err(|e| e.to_string())
        },
        // ===== assistant_sessions :: delete_assistant_session =====
        "delete_assistant_session" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_assistant_session(&id).await?).map_err(|e| e.to_string())
        },
        // ===== data_backup :: get_app_path =====
        "get_app_path" => {
            serde_json::to_value(state.core.get_app_path().await?).map_err(|e| e.to_string())
        },
        // ===== data_backup :: export_csv =====
        "export_csv" => {
            serde_json::to_value(state.core.export_todos_csv().await?).map_err(|e| e.to_string())
        },
        // ===== logs :: get_log_presets =====
        "get_log_presets" => {
            serde_json::to_value(state.core.get_log_presets().await?).map_err(|e| e.to_string())
        },
        // ===== logs :: add_log_preset =====
        "add_log_preset" => {
            let preset = arg_value(&args, "preset");
            serde_json::to_value(state.core.add_log_preset(preset).await?).map_err(|e| e.to_string())
        },
        // ===== logs :: update_log_preset =====
        "update_log_preset" => {
            let id = arg_str(&args, "id")?;
            let updates = arg_value(&args, "updates");
            serde_json::to_value(state.core.update_log_preset(&id, updates).await?).map_err(|e| e.to_string())
        },
        // ===== logs :: delete_log_preset =====
        "delete_log_preset" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_log_preset(&id).await?).map_err(|e| e.to_string())
        },
        // ===== logs :: log_tail =====
        "log_tail" => {
            let preset_id = arg_str(&args, "presetId")?;
            let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            serde_json::to_value(state.core.log_tail(&preset_id, lines).await?).map_err(|e| e.to_string())
        },
        // ===== mfa :: generate_totp =====
        "generate_totp" => {
            let secret = arg_str(&args, "secret")?;
            let digits = args.get("digits").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let period = args.get("period").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let algorithm = arg_str(&args, "algorithm")?;
            serde_json::to_value(state.core.generate_totp(&secret, digits, period, &algorithm).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_all_nginx_presets =====
        "get_all_nginx_presets" => {
            serde_json::to_value(state.core.get_all_nginx_presets().await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_preset =====
        "delete_nginx_preset" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_preset(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: fetch_nginx_config =====
        "fetch_nginx_config" => {
            let server_id = arg_str(&args, "serverId")?;
            let config_path = arg_str(&args, "configPath")?;
            serde_json::to_value(state.core.fetch_nginx_config(&server_id, &config_path).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: test_nginx_config =====
        "test_nginx_config" => {
            let server_id = arg_str(&args, "serverId")?;
            let config_path = arg_str(&args, "configPath")?;
            serde_json::to_value(state.core.test_nginx_config(&server_id, &config_path).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: test_nginx_config_content =====
        "test_nginx_config_content" => {
            let server_id = arg_str(&args, "serverId")?;
            let config_path = arg_str(&args, "configPath")?;
            let content = arg_str(&args, "content")?;
            serde_json::to_value(state.core.test_nginx_config_content(&server_id, &config_path, &content).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_nginx_config_versions =====
        "get_nginx_config_versions" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_nginx_config_versions(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: set_active_nginx_version =====
        "set_active_nginx_version" => {
            let preset_id = arg_str(&args, "presetId")?;
            let version_id = arg_str(&args, "versionId")?;
            serde_json::to_value(state.core.set_current_nginx_version(&preset_id, &version_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_servers_by_preset =====
        "get_servers_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_servers_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_server =====
        "delete_nginx_server" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_server(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_locations_by_server =====
        "get_locations_by_server" => {
            let server_id = arg_str(&args, "serverId")?;
            serde_json::to_value(state.core.get_locations_by_server(&server_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_location =====
        "delete_nginx_location" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_location(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_upstreams_by_preset =====
        "get_upstreams_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_upstreams_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_upstream =====
        "delete_nginx_upstream" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_upstream(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_upstream_servers =====
        "get_upstream_servers" => {
            let upstream_id = arg_str(&args, "upstreamId")?;
            serde_json::to_value(state.core.get_upstream_servers(&upstream_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_upstream_server =====
        "delete_nginx_upstream_server" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_upstream_server(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_http_params_by_preset =====
        "get_http_params_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_http_params_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_http_param =====
        "delete_nginx_http_param" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_http_param(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_streams_by_preset =====
        "get_streams_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_streams_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_stream =====
        "delete_nginx_stream" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_stream(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_certs_by_preset =====
        "get_certs_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_certs_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_cert =====
        "delete_nginx_cert" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_cert(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_templates_by_preset =====
        "get_templates_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_templates_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_template =====
        "delete_nginx_template" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_template(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: preview_nginx_server =====
        "preview_nginx_server" => {
            let preset_id = arg_str(&args, "presetId")?;
            let server = arg_value(&args, "server");
            let locations = arg_value(&args, "locations");
            serde_json::to_value(state.core.preview_nginx_server(&preset_id, server, locations).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_basic_settings =====
        "get_basic_settings" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_basic_settings(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_params_by_preset =====
        "get_params_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_params_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_param =====
        "delete_nginx_param" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_param(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_deny_allows_by_preset =====
        "get_deny_allows_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_deny_allows_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_deny_allow =====
        "delete_nginx_deny_allow" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_deny_allow(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_passwords_by_preset =====
        "get_passwords_by_preset" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_passwords_by_preset(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: delete_nginx_password =====
        "delete_nginx_password" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(state.core.delete_nginx_password(&id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: generate_nginx_config =====
        "generate_nginx_config" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.generate_nginx_config(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: generate_nginx_config_decomposed =====
        "generate_nginx_config_decomposed" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.generate_nginx_config_decomposed(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: get_nginx_preset_stats =====
        "get_nginx_preset_stats" => {
            let preset_id = arg_str(&args, "presetId")?;
            serde_json::to_value(state.core.get_nginx_preset_stats(&preset_id).await?).map_err(|e| e.to_string())
        },
        // ===== nginx :: import_nginx_config =====
        "import_nginx_config" => {
            let preset_id = arg_str(&args, "presetId")?;
            let config_text = arg_str(&args, "configText")?;
            serde_json::to_value(state.core.import_nginx_config(&preset_id, &config_text).await?).map_err(|e| e.to_string())
        },
        // ===== servers :: update_server_group =====
        "update_server_group" => {
            let group_id = arg_str(&args, "groupId")?;
            let name = arg_str(&args, "name")?;
            let description = arg_str(&args, "description")?;
            let parent_id = arg_str_opt(&args, "parentId");
            let color = arg_str(&args, "color")?;
            let params = serde_json::json!({
        "name": name,
        "description": description,
        "parentId": parent_id,
        "color": color,
    });
            serde_json::to_value(state.core.update_server_group(&group_id, params).await?).map_err(|e| e.to_string())
        },
        // ===== servers :: test_connection =====
        "test_connection" => {
            let host = arg_str(&args, "host")?;
            let port = arg_i64(&args, "port");
            let username = arg_str(&args, "username")?;
            let password = arg_str_opt(&args, "password");
            let ssh_key_path = arg_str_opt(&args, "sshKeyPath");
            let server_id = arg_str_opt(&args, "serverId");
            let auth_type = arg_str_opt(&args, "authType");
            let params = serde_json::json!({
        "id": server_id.unwrap_or_default(),
        "host": host,
        "port": port,
        "username": username,
        "password": password,
        "sshKeyPath": ssh_key_path,
        "authType": auth_type,
    });
            serde_json::to_value(state.core.ssh_test_connection(params).await?).map_err(|e| e.to_string())
        },
        // ===== settings :: get_db_connections =====
        "get_db_connections" => {
            serde_json::to_value(state.core.get_db_connections().await?).map_err(|e| e.to_string())
        },
        // ===== settings :: set_db_connections =====
        "set_db_connections" => {
            let connections = arg_value(&args, "connections");
            serde_json::to_value(state.core.set_db_connections(connections).await?).map_err(|e| e.to_string())
        },
        // ===== settings :: get_notification_settings =====
        "get_notification_settings" => {
            serde_json::to_value(state.core.get_notification_settings().await?).map_err(|e| e.to_string())
        },
        // ===== settings :: set_notification_settings =====
        "set_notification_settings" => {
            let settings = arg_value(&args, "settings");
            serde_json::to_value(state.core.set_notification_settings(settings).await?).map_err(|e| e.to_string())
        },
        // ===== ssh :: disconnect_server =====
        "disconnect_server" => {
            let server_id = arg_str(&args, "serverId")?;
            serde_json::to_value(state.core.ssh_disconnect(&server_id).await?).map_err(|e| e.to_string())
        },
        // ===== ssh :: is_server_connected =====
        "is_server_connected" => {
            let server_id = arg_str(&args, "serverId")?;
            serde_json::to_value(state.core.ssh_is_connected(&server_id).await?).map_err(|e| e.to_string())
        },
        // ===== todos :: get_todos =====
        "get_todos" => {
            serde_json::to_value(state.core.get_all_todos().await?).map_err(|e| e.to_string())
        },
        // ===== todos :: update_subtask =====
        "update_subtask" => {
            let params = arg_value(&args, "params");
            serde_json::to_value(state.core.update_subtask(params).await?).map_err(|e| e.to_string())
        },
        // ===== todos :: delete_many =====
        "delete_many" => {
            let ids: Vec<String> = from_args_or_default(&args, "ids");
            serde_json::to_value(state.core.delete_todos_many(ids).await?).map_err(|e| e.to_string())
        },
        // ===== todos :: update_order =====
        "update_order" => {
            let items: Vec<Value> = from_args_or_default(&args, "items");
            serde_json::to_value(state.core.update_todos_order(items).await?).map_err(|e| e.to_string())
        },
        // ===== todos :: create_repeat_instance =====
        "create_repeat_instance" => {
            let todo_id = arg_str(&args, "todoId")?;
            serde_json::to_value(state.core.create_repeat_instance(&todo_id).await?).map_err(|e| e.to_string())
        },
            _ => return Err(NOT_FOUND.into()),
        }
    }.await;
    match result {
        Err(e) if e == NOT_FOUND => None,
        other => Some(other),
    }
}
