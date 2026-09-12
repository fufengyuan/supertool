//! alert 命令的 tauri 薄壳：业务实现已全部下沉 `supertool_core::commands_alert`，
//! 本文件只负责 Tauri IPC 胶水（State 提取、`app.emit` 事件桥）。
//! 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值 / 事件名 / 事件 payload）逐字节不变。
//!
//! 事件下沉口径：alert:notification 由 core 通过 AlertNotifySink 回调发出，
//! 此处构造的闭包内做 `app.emit`，payload 与原实现一致。

use std::sync::Arc;

use supertool_core::commands_alert as core_alert;
use supertool_core::db::alert::{AlertEmailConfig, AlertHistory, AlertResource, AlertService};
use supertool_core::logic::CoreService;
use tauri::{Emitter, Manager, State};

/// 构造 alert:notification 事件 sink（core 回调 → app.emit 桥）
fn make_alert_notify_sink(app: &tauri::AppHandle) -> core_alert::AlertNotifySink {
    let app = app.clone();
    Some(Arc::new(move |payload| {
        let _ = app.emit("alert:notification", payload);
    }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_email_config(
    core: State<'_, CoreService>,
) -> Result<Option<AlertEmailConfig>, String> {
    log::info!("[Tauri CMD] get_email_config() called");
    core_alert::get_email_config_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn test_email_config(
    smtp_host: String,
    smtp_port: i64,
    smtp_username: Option<String>,
    smtp_password: Option<String>,
    from_email: String,
    to_email: String,
    smtp_encryption: String,
) -> Result<String, String> {
    log::info!("[Tauri CMD] test_email_config() called");
    core_alert::test_email_config_core(
        smtp_host,
        smtp_port,
        smtp_username,
        smtp_password,
        from_email,
        to_email,
        smtp_encryption,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn save_email_config(
    core: State<'_, CoreService>,
    smtp_host: Option<String>,
    smtp_port: i64,
    smtp_username: Option<String>,
    smtp_password: Option<String>,
    from_email: Option<String>,
    to_email: Option<String>,
    smtp_encryption: String,
) -> Result<(), String> {
    log::info!("[Tauri CMD] save_email_config() called");
    core_alert::save_email_config_core(
        &core,
        smtp_host,
        smtp_port,
        smtp_username,
        smtp_password,
        from_email,
        to_email,
        smtp_encryption,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_alert_services(core: State<'_, CoreService>) -> Result<Vec<AlertService>, String> {
    log::info!("[Tauri CMD] get_alert_services() called");
    core_alert::get_alert_services_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_alert_service(
    core: State<'_, CoreService>,
    service: AlertService,
) -> Result<(), String> {
    log::info!("[Tauri CMD] add_alert_service() called");
    core_alert::add_alert_service_core(&core, service).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_alert_service(
    core: State<'_, CoreService>,
    service: AlertService,
) -> Result<(), String> {
    log::info!("[Tauri CMD] update_alert_service() called");
    core_alert::update_alert_service_core(&core, service).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_alert_service(core: State<'_, CoreService>, id: String) -> Result<(), String> {
    log::info!("[Tauri CMD] delete_alert_service() called");
    core_alert::delete_alert_service_core(&core, id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_alert_resources(
    core: State<'_, CoreService>,
) -> Result<Vec<AlertResource>, String> {
    log::info!("[Tauri CMD] get_alert_resources() called");
    core_alert::get_alert_resources_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_alert_resource(
    core: State<'_, CoreService>,
    resource: AlertResource,
) -> Result<(), String> {
    log::info!("[Tauri CMD] add_alert_resource() called");
    core_alert::add_alert_resource_core(&core, resource).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_alert_resource(
    core: State<'_, CoreService>,
    resource: AlertResource,
) -> Result<(), String> {
    log::info!("[Tauri CMD] update_alert_resource() called");
    core_alert::update_alert_resource_core(&core, resource).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_alert_resource(core: State<'_, CoreService>, id: String) -> Result<(), String> {
    log::info!("[Tauri CMD] delete_alert_resource() called");
    core_alert::delete_alert_resource_core(&core, id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_alert_history(core: State<'_, CoreService>) -> Result<Vec<AlertHistory>, String> {
    log::info!("[Tauri CMD] get_alert_history() called");
    core_alert::get_alert_history_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn trigger_alert_check(
    app: tauri::AppHandle,
    core: State<'_, CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] trigger_alert_check() called");
    core_alert::trigger_alert_check_core(&core, make_alert_notify_sink(&app)).await
}

// ==================== Background Scheduler ====================
// 调度器保留在 tauri 侧（依赖 tauri::async_runtime::spawn + AppHandle.try_state +
// app.emit）；检查循环本体 run_alert_check 已下沉 core。

/// Start the alert background scheduler.
/// Checks every 1 minute for service port issues and resource expiry.
pub fn start_alert_scheduler(app_handle: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));

        // Initial check on startup
        {
            if let Some(core) = app_handle.try_state::<CoreService>() {
                let results = core_alert::run_alert_check(&core).await;
                if !results.is_empty() {
                    log::info!(
                        "[Alert] Initial check completed with {} alert(s)",
                        results.len()
                    );
                    let _ = app_handle.emit(
                        "alert:notification",
                        serde_json::json!({
                            "count": results.len(),
                            "results": results,
                        }),
                    );
                }
            }
        }

        // Periodic check
        loop {
            interval.tick().await;

            if let Some(core) = app_handle.try_state::<CoreService>() {
                let results = core_alert::run_alert_check(&core).await;
                if !results.is_empty() {
                    log::info!(
                        "[Alert] Periodic check completed with {} alert(s)",
                        results.len()
                    );
                    let _ = app_handle.emit(
                        "alert:notification",
                        serde_json::json!({
                            "count": results.len(),
                            "results": results,
                        }),
                    );
                }
            }
        }
    });

    log::info!("[Alert] Background alert scheduler started (every 60 seconds)");
}