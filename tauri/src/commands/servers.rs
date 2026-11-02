use supertool_core::logic::CoreService;
use tauri::{Emitter, State};

#[tauri::command(rename_all = "camelCase")]
pub async fn get_all_servers(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_all_servers() called");
    core.get_all_servers().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_server_by_id(
    core: State<'_, CoreService>,
    server_id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_server_by_id() called");
    core.get_server_by_id(&server_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_server(
    core: State<'_, CoreService>,
    server: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] add_server() called");
    core.add_server(server).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_server(
    core: State<'_, CoreService>,
    server: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] update_server() called");
    core.update_server(server).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_server(
    core: State<'_, CoreService>,
    server_id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_server() called");
    core.delete_server(&server_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_all_server_groups(
    core: State<'_, CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_all_server_groups() called");
    core.get_all_server_groups().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_server_group(
    core: State<'_, CoreService>,
    group: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] add_server_group() called");
    core.add_server_group(group).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_server_group(
    core: State<'_, CoreService>,
    group_id: String,
    name: String,
    description: String,
    parent_id: Option<String>,
    color: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] update_server_group() called");
    let params = serde_json::json!({
        "name": name,
        "description": description,
        "parentId": parent_id,
        "color": color,
    });
    core.update_server_group(&group_id, params).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_server_group(
    core: State<'_, CoreService>,
    group_id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_server_group() called");
    core.delete_server_group(&group_id).await
}

/// 测试 SSH 连通性。
///
/// # 两种调用方式（2026-10-03 起支持）
///
/// 1. **只传 `serverId`**（推荐）：后端按 id 从库里取凭据，
///    **明文密码不经过前端** —— 生产服务器 root 密码不会出现在浏览器内存里。
/// 2. 传显式字段（`host`/`username`/`password`/`sshKeyPath`）：用于**尚未保存**
///    的表单（新建服务器时"测试连接"按钮要能用）。
///
/// 因此 `host`/`username` 是 `Option`：只传 serverId 时它们缺省，
/// 由 core 从库里补齐。**不要改回必填 String** —— 那样"只传 id"会在
/// 参数校验阶段就被拒（报 `missing param: host`），前端被迫回退到传明文密码。
#[tauri::command(rename_all = "camelCase")]
pub async fn test_connection(
    core: State<'_, CoreService>,
    host: Option<String>,
    port: Option<i64>,
    username: Option<String>,
    password: Option<String>,
    ssh_key_path: Option<String>,
    server_id: Option<String>,
    auth_type: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] test_connection() called");
    let params = serde_json::json!({
        // 同时给 serverId 与 id 两个键：core 侧兼容读取（历史上只读 id，
        // 而 Web 层传的是 serverId，导致按 id 取凭据的路径从未生效）
        "serverId": server_id.clone().unwrap_or_default(),
        "id": server_id.unwrap_or_default(),
        "host": host.unwrap_or_default(),
        "port": port.unwrap_or(22),
        "username": username.unwrap_or_default(),
        "password": password,
        "sshKeyPath": ssh_key_path,
        "authType": auth_type,
    });
    core.ssh_test_connection(params).await
}

// =================== SFTP Commands (all via async wrappers, never blocking async runtime) ===================

#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_upload_file(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    remote_path: String,
    local_path: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] sftp_upload_file() called");
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_upload_to_remote(&server_id, &local_path, &remote_path)
        .await
}

/// 带进度事件的 SFTP 上传：通过 `sftp:upload-progress` 事件上报进度
/// 事件 payload: { uploadId, serverId, serverName, fileName, uploaded, total, speedFormatted }
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_upload_file_with_progress(
    core: State<'_, CoreService>,
    app_handle: tauri::AppHandle,
    upload_id: String,
    server_id: String,
    server_name: String,
    remote_path: String,
    local_path: String,
    file_name: String,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] sftp_upload_file_with_progress() uploadId={} server={}",
        upload_id,
        server_name
    );
    core.ensure_ssh_connected(&server_id).await?;

    let app_handle_clone = app_handle.clone();
    let upload_id_cb = upload_id.clone();
    let server_id_cb = server_id.clone();
    let server_name_cb = server_name.clone();
    let file_name_cb = file_name.clone();

    let progress_cb = std::sync::Arc::new(move |uploaded: u64, total: u64| {
        let percent = if total > 0 { (uploaded * 100 / total) as u8 } else { 0 };
        let _ = app_handle_clone.emit(
            "sftp:upload-progress",
            serde_json::json!({
                "uploadId": upload_id_cb,
                "serverId": server_id_cb,
                "serverName": server_name_cb,
                "fileName": file_name_cb,
                "uploaded": uploaded,
                "total": total,
                "percent": percent,
            }),
        );
    });

    core.sftp_upload_to_remote_with_progress(
        &server_id,
        &local_path,
        &remote_path,
        progress_cb,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_download_file(
    core: State<'_, CoreService>,
    server_id: String,
    remote_path: String,
    local_path: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] sftp_download_file() called");
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_download_to_local(&server_id, &remote_path, &local_path)
        .await
}

/// 带进度事件的 SFTP 下载：通过 `sftp:download-progress` 事件上报进度
/// 事件 payload: { downloadId, serverId, serverName, downloaded, total, fileName }
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_download_file_with_progress(
    core: State<'_, CoreService>,
    app_handle: tauri::AppHandle,
    download_id: String,
    server_id: String,
    server_name: String,
    remote_path: String,
    local_path: String,
    file_name: String,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] sftp_download_file_with_progress() downloadId={} server={}",
        download_id,
        server_name
    );
    core.ensure_ssh_connected(&server_id).await?;

    let app_handle_clone = app_handle.clone();
    let download_id_cb = download_id.clone();
    let server_id_cb = server_id.clone();
    let server_name_cb = server_name.clone();
    let file_name_cb = file_name.clone();

    let progress_cb = std::sync::Arc::new(move |downloaded: u64, total: u64| {
        let _ = app_handle_clone.emit(
            "sftp:download-progress",
            serde_json::json!({
                "downloadId": download_id_cb,
                "serverId": server_id_cb,
                "serverName": server_name_cb,
                "fileName": file_name_cb,
                "downloaded": downloaded,
                "total": total,
            }),
        );
    });

    core.sftp_download_to_local_with_progress(
        &server_id,
        &remote_path,
        &local_path,
        progress_cb,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_upload_folder(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    remote_path: String,
    local_path: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] sftp_upload_folder() called");
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_upload_dir_recursive(&server_id, &local_path, &remote_path)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_upload_folder_zip(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    local_dir: String,
    remote_dir: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] sftp_upload_folder_zip() called");
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_upload_dir_as_zip(&server_id, &local_dir, &remote_dir)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn sftp_get_downloads_dir() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] sftp_get_downloads_dir() called");
    let download_dir = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .ok_or_else(|| "Cannot determine downloads directory".to_string())?;
    Ok(serde_json::json!({
        "success": true,
        "data": download_dir.to_string_lossy().to_string()
    }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn list_sftp_dir(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    path: String,
) -> Result<serde_json::Value, String> {
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_list_dir(&server_id, &path).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn open_sftp_file_editor(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    file_path: String,
) -> Result<serde_json::Value, String> {
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_download_file(&server_id, &file_path).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn write_sftp_file(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    file_path: String,
    content: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] write_sftp_file() called");
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_write_text_file(&server_id, &file_path, &content)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn extract_sftp_archive(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    file_path: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] extract_sftp_archive() called");
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_extract_archive(&server_id, &file_path).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_sftp_file(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    file_path: String,
    is_dir: bool,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_sftp_file() called");
    if is_dir {
        // 服务端护栏：拒绝删除根目录/空/过浅/穿越路径。
        // 路径虽来自文件列表，但服务端不能假设调用方总是正确——
        // `rm -rf '/'` 之类一旦发生就是删掉整台服务器，校验成本极低。
        let safe_path = match supertool_core::logic::nginx::validate_delete_path(&file_path) {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        // Fallback to shell rm -rf for reliable directory deletion
        let escaped = safe_path.replace('\'', "'\\''");
        let result = core
            .exec_ssh_command(&server_id, &format!("rm -rf '{}'", escaped))
            .await?;
        if !result
            .get("success")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return Err(format!(
                "删除失败: {}",
                result
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("未知错误")
            ));
        }
        Ok(serde_json::json!({ "success": true }))
    } else {
        core.sftp_delete_file(&server_id, &file_path).await
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_create_dir(
    core: State<'_, supertool_core::logic::CoreService>,
    server_id: String,
    path: String,
) -> Result<serde_json::Value, String> {
    core.ensure_ssh_connected(&server_id).await?;
    core.sftp_create_dir(&server_id, &path).await
}
