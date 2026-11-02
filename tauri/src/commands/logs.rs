//! logs 命令的 tauri 薄壳：业务实现已下沉 `supertool_core::commands_logs`。
//! 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值 / 事件名 / 事件 payload）逐字节不变。
//!
//! 事件下沉口径：流式命令（logs:line / logs:error / logs:server-end）由 core 通过
//! LogStreamSink 回调发出，此处构造的闭包内做 `app.emit`，payload 与原实现一致。
//! 流式命令在 core 的 std::thread::spawn 线程里运行，闭包 move 进线程。

use std::sync::Arc;

use supertool_core::commands_logs as core_logs;
use supertool_core::logic::CoreService;
use tauri::{AppHandle, Emitter, State};

/// 构造日志流事件 sink（core 回调 → app.emit 桥）
fn make_log_stream_sink(app: &AppHandle) -> core_logs::LogStreamSink {
    let app = app.clone();
    Some(Arc::new(move |event_name, _stream_id, payload| {
        let _ = app.emit(event_name, payload);
    }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_log_presets(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_log_presets() called");
    core_logs::get_log_presets_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_log_preset(
    core: State<'_, CoreService>,
    preset: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] add_log_preset() called");
    core_logs::add_log_preset_core(&core, preset).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_log_preset(
    core: State<'_, CoreService>,
    id: String,
    updates: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] update_log_preset() called");
    core_logs::update_log_preset_core(&core, id, updates).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_log_preset(
    core: State<'_, CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_log_preset() called");
    core_logs::delete_log_preset_core(&core, id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn log_search(
    core: State<'_, CoreService>,
    preset_id: String,
    keyword: String,
    lines: usize,
    date: Option<String>,
    days: Option<u64>,
    regex: Option<bool>,
    summary: Option<bool>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] log_search() called");
    core_logs::log_search_core(&core, preset_id, keyword, lines, date, days, regex, summary).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn log_tail(
    core: State<'_, CoreService>,
    preset_id: String,
    lines: usize,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] log_tail() called");
    core_logs::log_tail_core(&core, preset_id, lines).await
}

/// Load more historical log lines for an active stream.
#[tauri::command(rename_all = "camelCase")]
pub async fn logs_load_more(
    core: State<'_, CoreService>,
    stream_id: String,
    preset_id: String,
    current_count: usize,
    batch_size: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] logs_load_more() called");
    core_logs::logs_load_more_core(&core, stream_id, preset_id, current_count, batch_size).await
}

/// Load context lines around a specific line number from a specific server.
#[tauri::command(rename_all = "camelCase")]
pub async fn log_context(
    core: State<'_, CoreService>,
    preset_id: String,
    server_id: String,
    line_num: usize,
    context_lines: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] log_context() called");
    core_logs::log_context_core(&core, preset_id, server_id, line_num, context_lines).await
}

// =================== Log Streaming ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn logs_start_stream(
    app: AppHandle,
    core: State<'_, CoreService>,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] logs_start_stream() called");
    core_logs::logs_start_stream_core(&core, params, make_log_stream_sink(&app)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn logs_stop_stream(stream_id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] logs_stop_stream() called: {}", stream_id);
    core_logs::logs_stop_stream_core(stream_id).await
}

// =================== System Logger (frontend → file) ===================

/// 前端拦截 console.log 后调用，将日志写入文件。
/// GUI 专用（依赖 crate::system_logger），保留在薄壳。
#[tauri::command(rename_all = "camelCase")]
pub fn write_system_log(level: String, prefix: String, message: String) {
    crate::system_logger::SystemLogger::write_frontend_log(&level, &prefix, &message);
}

/// 读取已下载的离线日志本地文件：实现已下沉 core
#[tauri::command(rename_all = "camelCase")]
pub async fn read_log_cache_file(path: String) -> Result<String, String> {
    core_logs::read_log_cache_file_core(path).await
}