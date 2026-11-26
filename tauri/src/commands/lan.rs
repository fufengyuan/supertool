/// LAN 协作 Tauri Commands 薄壳 — 业务实现已全部下沉 `supertool_core::commands_lan` /
/// `supertool_core::lan`。本文件只负责 Tauri IPC 胶水（AppHandle 事件桥 emitter 注入）。
/// 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值 / 事件名 / 事件 payload）逐字节不变。
use std::process::Command;
use std::sync::Arc;
use supertool_core::commands_lan as core_lan;
use tauri::Emitter;

/// tauri AppHandle → LanEmitter 的转发闭包（事件名原样 emit，payload 与桌面端一致）
fn make_app_emitter(app: &tauri::AppHandle) -> impl Fn(&str, serde_json::Value) + Send + Sync + 'static {
    let app = app.clone();
    move |event: &str, payload: serde_json::Value| {
        let _ = app.emit(event, payload);
    }
}

#[allow(dead_code)]
pub fn init_lan_service(
    _db_conn: Arc<Mutex<rusqlite::Connection>>,
) -> Arc<Mutex<Option<supertool_core::lan::LanService>>> {
    core_lan::init_lan_service(_db_conn)
}

pub fn init_lan_service_with_db(db_path: &str) {
    let _ = core_lan::init_lan_service_with_db(db_path);
}

/// Auto-start LAN service on app launch — 先启动（初始化单例），再注入 emitter。
///
/// 顺序不能反：`init_lan_service_with_db` 只建了单例壳（内部仍是 None），
/// 此时 `set_lan_emitter` 会因「LAN 服务未启动」失败。历史实现正是先注入后启动，
/// 导致 emitter 从未注入 → 对端消息落库但不推前端（需重开对话框才可见）。
pub fn auto_start_lan(app: &tauri::AppHandle) {
    let _ = core_lan::auto_start_lan_core(None);
    attach_emitter(app);
}

/// Helper: 给 LAN 服务注入 emitter（在启动/复用服务后 attach）
fn attach_emitter(app: &tauri::AppHandle) {
    let _ = core_lan::set_lan_emitter(make_app_emitter(app));
}

use std::sync::Mutex;

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_user_info() -> Result<serde_json::Value, String> {
    core_lan::lan_get_user_info()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_start(
    app: tauri::AppHandle,
    user_id: String,
    user_name: String,
) -> Result<serde_json::Value, String> {
    // 先注入（服务已存在但未运行时立刻生效）；服务是本次刚创建时首次注入会失败，
    // 故启动后再补注入一次。配合 core 侧「线程运行时读取 emitter」，两条路径都不会丢事件。
    attach_emitter(&app);
    let result = core_lan::lan_start(user_id, user_name);
    attach_emitter(&app);
    result
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_stop() -> Result<serde_json::Value, String> {
    core_lan::lan_stop()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_set_status(status: String) -> Result<serde_json::Value, String> {
    core_lan::lan_set_status(status)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_assign_task(peer_id: String, task: String) -> Result<serde_json::Value, String> {
    core_lan::lan_assign_task(peer_id, task)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_sync_task_status(task_json: String) -> Result<serde_json::Value, String> {
    core_lan::lan_sync_task_status(task_json)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_refresh_discovery() -> Result<serde_json::Value, String> {
    core_lan::lan_refresh_discovery()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_start_if_stopped(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    attach_emitter(&app);
    core_lan::lan_start_if_stopped()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_broadcast_message(message: String) -> Result<serde_json::Value, String> {
    core_lan::lan_broadcast_message(message)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_broadcast_task_update(task: String) -> Result<serde_json::Value, String> {
    core_lan::lan_broadcast_task_update(task)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_broadcast_task_status_change(task: String) -> Result<serde_json::Value, String> {
    core_lan::lan_broadcast_task_status_change(task)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_broadcast_task_comment(data: String) -> Result<serde_json::Value, String> {
    core_lan::lan_broadcast_task_comment(data)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_broadcast_collaboration_started(data: String) -> Result<serde_json::Value, String> {
    core_lan::lan_broadcast_collaboration_started(data)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_broadcast_collaboration_ended(data: String) -> Result<serde_json::Value, String> {
    core_lan::lan_broadcast_collaboration_ended(data)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_all_unread_counts(user_id: String) -> Result<serde_json::Value, String> {
    core_lan::lan_get_all_unread_counts(user_id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_status() -> Result<serde_json::Value, String> {
    core_lan::lan_get_status()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_network_info() -> Result<serde_json::Value, String> {
    core_lan::lan_get_network_info()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_receive_path() -> Result<String, String> {
    core_lan::lan_get_receive_path()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_peers() -> Result<serde_json::Value, String> {
    core_lan::lan_get_peers()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_set_nick_name(name: String) -> Result<serde_json::Value, String> {
    core_lan::lan_set_nick_name(name)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_set_avatar(avatar: String) -> Result<serde_json::Value, String> {
    core_lan::lan_set_avatar(avatar)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_upload_avatar(file_path: String) -> Result<serde_json::Value, String> {
    core_lan::lan_upload_avatar(file_path)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_avatar_path(avatar: String) -> Result<serde_json::Value, String> {
    core_lan::lan_get_avatar_path(avatar)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_set_receive_path(path: String) -> Result<serde_json::Value, String> {
    core_lan::lan_set_receive_path(path)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_show_open_dialog_for_dirs() -> Result<serde_json::Value, String> {
    core_lan::lan_show_open_dialog_for_dirs()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_send_message(peer_id: String, content: String) -> Result<serde_json::Value, String> {
    core_lan::lan_send_message(peer_id, content)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_send_file(
    peer_id: String,
    file_path: String,
    file_name: String,
    resume_offset: Option<u64>,
    file_id: Option<String>,
) -> Result<serde_json::Value, String> {
    core_lan::lan_send_file(peer_id, file_path, file_name, resume_offset, file_id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_screenshot() -> Result<serde_json::Value, String> {
    core_lan::lan_screenshot()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_save_temp_file(
    base64_data: String,
    file_name: String,
) -> Result<serde_json::Value, String> {
    core_lan::lan_save_temp_file(base64_data, file_name)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_load_local_file_as_base64(file_path: String) -> Result<serde_json::Value, String> {
    core_lan::lan_load_local_file_as_base64(file_path)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_open_file(file_path: String) -> Result<serde_json::Value, String> {
    // 打开文件属 GUI 侧能力（调系统 open/xdg-open），core 与 tauri 均可；此处保留命令形态走 core 逻辑
    let result = if cfg!(target_os = "macos") {
        Command::new("open").arg(&file_path).spawn()
    } else {
        Command::new("xdg-open").arg(&file_path).spawn()
    };
    match result {
        Ok(_) => Ok(serde_json::json!({ "success": true })),
        Err(e) => Ok(serde_json::json!({ "success": false, "error": e.to_string() })),
    }
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_open_file_folder(file_path: String) -> Result<serde_json::Value, String> {
    let folder_path = std::path::Path::new(&file_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| file_path.clone());
    let result = if cfg!(target_os = "macos") {
        Command::new("open").arg(&folder_path).spawn()
    } else {
        Command::new("xdg-open").arg(&folder_path).spawn()
    };
    match result {
        Ok(_) => Ok(serde_json::json!({ "success": true })),
        Err(e) => Ok(serde_json::json!({ "success": false, "error": e.to_string() })),
    }
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_messages_between(
    user_id1: String,
    user_id2: String,
    limit: usize,
    offset: usize,
) -> Result<serde_json::Value, String> {
    core_lan::lan_get_messages_between(user_id1, user_id2, limit, offset)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_check_network_permission() -> Result<serde_json::Value, String> {
    core_lan::lan_check_network_permission()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_permission_status() -> Result<serde_json::Value, String> {
    core_lan::lan_get_permission_status()
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_message_history(
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<serde_json::Value, String> {
    core_lan::lan_get_message_history(limit, offset)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_file_transfer_history(
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<serde_json::Value, String> {
    core_lan::lan_get_file_transfer_history(limit, offset)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_logs(
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<serde_json::Value, String> {
    core_lan::lan_get_logs(limit, offset)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_mark_messages_read(peer_id: String) -> Result<serde_json::Value, String> {
    core_lan::lan_mark_messages_read(peer_id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_unread_count(peer_id: String) -> Result<serde_json::Value, String> {
    core_lan::lan_get_unread_count(peer_id)
}

#[tauri::command(rename_all = "camelCase")]
/// 读取图片文件并返回 base64 数据（用于前端预览）
pub fn lan_read_image_file(file_path: String) -> Result<serde_json::Value, String> {
    core_lan::lan_read_image_file(file_path)
}

/// 设置局域网用户的备注名（本地存储，不会同步到其他设备）
#[tauri::command(rename_all = "camelCase")]
pub fn lan_set_peer_remark(peer_id: String, remark: String) -> Result<serde_json::Value, String> {
    core_lan::lan_set_peer_remark(peer_id, remark)
}

/// 获取所有局域网用户的备注名（返回 { peerId: remark } 映射）
#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_peer_remarks() -> Result<serde_json::Value, String> {
    core_lan::lan_get_peer_remarks()
}
/// 查看局域网/IM 相关目录的占用（只统计，不删除）
#[tauri::command(rename_all = "camelCase")]
pub fn lan_get_storage_usage() -> Result<serde_json::Value, String> {
    core_lan::lan_get_storage_usage()
}

/// 清理 tmp 临时文件与未引用的旧头像（**不碰用户收到的文件**）
#[tauri::command(rename_all = "camelCase")]
pub fn lan_cleanup_storage(tmp_max_age_hours: u64) -> Result<serde_json::Value, String> {
    core_lan::lan_cleanup_storage(tmp_max_age_hours)
}
