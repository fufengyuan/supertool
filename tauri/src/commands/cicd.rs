//! cicd 命令的 tauri 薄壳：业务实现已全部下沉 `supertool_core::commands_cicd`，
//! 本文件只负责 Tauri IPC 胶水（AppHandle/State 提取、`app.emit` 事件桥、托盘通知）。
//! 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值 / 事件名 / 事件 payload）逐字节不变。
//!
//! 事件下沉口径：
//! - deploy-progress / deploy-log-id-created / deploy-notification / data-changed
//!   由 core 通过 sink 回调发出，此处构造的闭包内做 `app.emit`，payload 与原实现一致；
//! - 托盘系统通知（tray_notification::show_deploy_notification）经 sink.tray_notify 注入。

use std::collections::HashMap;
use std::sync::Arc;

use supertool_core::commands_cicd as core_cicd;
pub use supertool_core::commands_cicd::{ProjectScanResult, scan_project_impl};
use supertool_core::db::cicd::DeployModule;
use supertool_core::logic::CoreService;
// 从 core 复用类型和工具函数，避免重复定义
use supertool_core::logic::cicd_tools::{ToolDetectionResult, ToolPaths};
use tauri::{Emitter, State};

// =================== 事件 sink 构造（core 回调 → app.emit 桥） ===================

/// 构造 core deploy 所需的事件出口集合：所有回调闭包持有 AppHandle，
/// 在 core 的 tokio::spawn 后台任务里被调用，emit 与桌面端原实现逐字节一致。
fn make_deploy_sink(app: &tauri::AppHandle) -> core_cicd::DeploySink {
    // deploy-progress
    let app_progress = app.clone();
    let progress: core_cicd::DeployProgressSink =
        Some(Arc::new(move |_deploy_log_id, _config_id, payload| {
            let _ = app_progress.emit("deploy-progress", payload);
        }));
    // deploy-log-id-created
    let app_log_id = app.clone();
    let log_id_created: core_cicd::DeployLogIdSink = Some(Arc::new(move |deploy_id| {
        let _ = app_log_id.emit(
            "deploy-log-id-created",
            serde_json::json!({ "deployLogId": deploy_id }),
        );
    }));
    // deploy-notification
    let app_notify = app.clone();
    let notification: core_cicd::DeployNotificationSink = Some(Arc::new(move |payload| {
        let _ = app_notify.emit("deploy-notification", payload);
    }));
    // 托盘系统通知（仅桌面端；Web/CLI 端 core 传 None 即跳过）
    let tray_notify: core_cicd::TrayNotifyFn =
        Some(Arc::new(|success, config_name, error| {
            crate::tray_notification::show_deploy_notification(success, config_name, error);
        }));
    core_cicd::DeploySink {
        progress,
        log_id_created,
        notification,
        tray_notify,
    }
}

/// data-changed 事件 sink：save/delete_cicd_config 成功后广播 {"type":"cicd"}
fn make_data_changed_sink(app: &tauri::AppHandle) -> core_cicd::DataChangedSink {
    let app = app.clone();
    Some(Arc::new(move || {
        let _ = app.emit("data-changed", serde_json::json!({ "type": "cicd" }));
    }))
}

// =================== Tool Detection Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub fn detect_tool_paths() -> ToolPaths {
    log::info!("[Tauri CMD] detect_tool_paths() called");
    core_cicd::detect_tool_paths_impl()
}

#[tauri::command(rename_all = "camelCase")]
pub fn detect_build_tools() -> HashMap<String, ToolDetectionResult> {
    log::info!("[Tauri CMD] detect_build_tools() called");
    core_cicd::detect_tools_impl()
}

#[tauri::command(rename_all = "camelCase")]
pub fn scan_project(local_path: String) -> ProjectScanResult {
    log::info!("[Tauri CMD] scan_project() called");
    core_cicd::scan_project_impl(&local_path)
}

// =================== SDK Version Check Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub fn detect_sdk_versions() -> serde_json::Value {
    log::info!("[Tauri CMD] detect_sdk_versions() called");
    supertool_core::logic::cicd_tools::detect_sdk_versions_impl()
}

#[tauri::command(rename_all = "camelCase")]
pub fn check_java(java_home: Option<String>) -> ToolDetectionResult {
    log::info!("[Tauri CMD] check_java() called, javaHome={:?}", java_home);
    supertool_core::logic::cicd_tools::check_java(java_home)
}

#[tauri::command(rename_all = "camelCase")]
pub fn check_maven(maven_home: Option<String>) -> ToolDetectionResult {
    log::info!("[Tauri CMD] check_maven() called, mavenHome={:?}", maven_home);
    supertool_core::logic::cicd_tools::check_maven(maven_home)
}

#[tauri::command(rename_all = "camelCase")]
pub fn check_node(node_home: Option<String>) -> ToolDetectionResult {
    log::info!("[Tauri CMD] check_node() called, nodeHome={:?}", node_home);
    supertool_core::logic::cicd_tools::check_node(node_home)
}

// =================== CICD Config CRUD Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn get_cicd_configs(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_cicd_configs() called");
    core_cicd::get_cicd_configs_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_cicd_config_by_id(
    core: State<'_, CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_cicd_config_by_id() called");
    core_cicd::get_cicd_config_by_id_core(&core, id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_cicd_groups(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_cicd_groups() called");
    core_cicd::get_cicd_groups_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn save_cicd_config(
    app: tauri::AppHandle,
    core: State<'_, CoreService>,
    config: serde_json::Value,
    modules: Option<Vec<serde_json::Value>>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] save_cicd_config() called");
    core_cicd::save_cicd_config_core(&core, config, modules, &make_data_changed_sink(&app)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_cicd_config(
    app: tauri::AppHandle,
    core: State<'_, CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_cicd_config() called");
    core_cicd::delete_cicd_config_core(&core, id, &make_data_changed_sink(&app)).await
}

// =================== Deploy Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn deploy(
    app: tauri::AppHandle,
    core: State<'_, CoreService>,
    config_id: String,
    confirmed: Option<bool>,
    branch: Option<String>,
    environment: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] deploy() called");
    // interactive=true：GUI 是人在操作，服务器级审批（拦自动化）不适用；
    // 配置级审批仍由 confirmed 决定（GUI 会弹确认后带 confirmed=true 重试）。
    core_cicd::deploy_core_ex(
        &core,
        config_id,
        confirmed,
        branch,
        environment,
        make_deploy_sink(&app),
        true,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cancel_deploy(
    core: State<'_, CoreService>,
    deploy_log_id: String,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] cancel_deploy() called, deploy_log_id={}",
        deploy_log_id
    );
    core_cicd::cancel_deploy_core(&core, deploy_log_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn rollback(
    core: State<'_, CoreService>,
    config_id: String,
    log_id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] rollback() called");
    core_cicd::rollback_core(&core, config_id, log_id).await
}

// =================== Log Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn get_deploy_logs(
    core: State<'_, CoreService>,
    config_id: String,
    limit: Option<i64>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_deploy_logs() called");
    core_cicd::get_deploy_logs_core(&core, config_id, limit).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_all_deploy_logs(
    core: State<'_, CoreService>,
    limit: Option<i64>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_all_deploy_logs() called");
    core_cicd::get_all_deploy_logs_core(&core, limit).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn read_log_file(file_path: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] read_log_file() called");
    core_cicd::read_log_file_core(file_path).await
}

/// 分页读取日志文件：实现已下沉 core（read_log_file_lines_core）
#[tauri::command(rename_all = "camelCase")]
pub fn read_log_file_lines(
    file_path: String,
    start: usize,
    count: usize,
    keyword: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] read_log_file_lines() path={} start={} count={} keyword={:?}",
        file_path,
        start,
        count,
        keyword
    );
    core_cicd::read_log_file_lines_core(file_path, start, count, keyword)
}

/// 查找日志文件中所有匹配关键字的行号（0-based）：实现已下沉 core
#[tauri::command(rename_all = "camelCase")]
pub fn find_log_matches(file_path: String, keyword: String) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] find_log_matches() path={} keyword={:?}",
        file_path,
        keyword
    );
    core_cicd::find_log_matches_core(file_path, keyword)
}

/// 解压本地 .gz 文件到同目录下的 .decompressed 文件：实现已下沉 core
#[tauri::command(rename_all = "camelCase")]
pub fn gunzip_local_file(gz_path: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] gunzip_local_file() path={}", gz_path);
    core_cicd::gunzip_local_file_core(gz_path)
}

// =================== Module CRUD Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn save_deploy_module(
    core: State<'_, CoreService>,
    module: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] save_deploy_module() called");
    core_cicd::save_deploy_module_core(&core, module).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_deploy_module(
    core: State<'_, CoreService>,
    module: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] update_deploy_module() called");
    core_cicd::update_deploy_module_core(&core, module).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_deploy_module(
    core: State<'_, CoreService>,
    module_id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_deploy_module() called");
    core_cicd::delete_deploy_module_core(&core, module_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn scan_project_modules(project_path: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] scan_project_modules() called");
    core_cicd::scan_project_modules_core(project_path).await
}

// =================== Missing Tauri Commands ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn get_deploy_modules(
    core: State<'_, CoreService>,
    config_id: String,
) -> Result<Vec<DeployModule>, String> {
    log::info!("[Tauri CMD] get_deploy_modules() called");
    core_cicd::get_deploy_modules_core(&core, config_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_deploy_step_logs(
    core: State<'_, CoreService>,
    deploy_log_id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_deploy_step_logs() called");
    core_cicd::get_deploy_step_logs_core(&core, deploy_log_id).await
}
