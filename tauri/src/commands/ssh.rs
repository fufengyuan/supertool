use serde_json::{Value, json};
/// Tauri IPC Commands — SSH 连接 & 服务器监控
use supertool_core::logic::CoreService;
use tauri::State;

/// 通过服务器 ID 建立 SSH 连接（先查 DB 拿配置，再连接）
#[tauri::command(rename_all = "camelCase")]
pub async fn connect_server(
    core: State<'_, CoreService>,
    server_id: String,
) -> Result<Value, String> {
    log::info!("[Tauri CMD] connect_server({})", server_id);

    // 从 DB 查找服务器配置
    let server = core.get_server_by_id(&server_id).await?;
    let data = server.as_object().ok_or_else(|| format!("未找到服务器: {}（可用 stool server list 核对 id）", server_id))?;

    // 构建 SSH 配置
    let config = json!({
        "id": data.get("id").and_then(|v| v.as_str()).unwrap_or(""),
        "name": data.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        "host": data.get("host").and_then(|v| v.as_str()).unwrap_or(""),
        "port": data.get("port").and_then(|v| v.as_u64()).unwrap_or(22),
        "username": data.get("username").and_then(|v| v.as_str()).unwrap_or(""),
        "password": data.get("password").and_then(|v| v.as_str()),
        "sshKeyPath": data.get("sshKeyPath").and_then(|v| v.as_str()),
    });

    core.ssh_connect(config).await?;
    Ok(json!({ "success": true, "serverId": server_id }))
}

/// 断开 SSH 连接
#[tauri::command(rename_all = "camelCase")]
pub async fn disconnect_server(
    core: State<'_, CoreService>,
    server_id: String,
) -> Result<Value, String> {
    log::info!("[Tauri CMD] disconnect_server({})", server_id);
    core.ssh_disconnect(&server_id).await?;
    Ok(json!({ "success": true }))
}

/// 检查服务器是否已连接
#[tauri::command(rename_all = "camelCase")]
pub async fn is_server_connected(
    core: State<'_, CoreService>,
    server_id: String,
) -> Result<Value, String> {
    let connected = core.ssh_is_connected(&server_id).await?;
    Ok(connected)
}

/// 在服务器上批量执行命令（用于监控面板）
/// 接受 commands: Vec<String>，依次执行并返回 {命令: 输出} 的映射
#[tauri::command(rename_all = "camelCase")]
pub async fn get_server_monitor(
    core: State<'_, CoreService>,
    server_id: String,
    commands: Vec<String>,
) -> Result<Value, String> {
    log::info!(
        "[Tauri CMD] get_server_monitor({}), {} commands",
        server_id,
        commands.len()
    );

    // 从 DB 获取服务器配置（不共享连接池中的 session，避免影响终端 shell）
    let server = core.get_server_by_id(&server_id).await?;
    let data = server.as_object().ok_or_else(|| format!("未找到服务器: {}（可用 stool server list 核对 id）", server_id))?;
    let config = json!({
        "id": data.get("id").and_then(|v| v.as_str()).unwrap_or(""),
        "name": data.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        "host": data.get("host").and_then(|v| v.as_str()).unwrap_or(""),
        "port": data.get("port").and_then(|v| v.as_u64()).unwrap_or(22),
        "username": data.get("username").and_then(|v| v.as_str()).unwrap_or(""),
        "password": data.get("password").and_then(|v| v.as_str()),
        "sshKeyPath": data.get("sshKeyPath").and_then(|v| v.as_str()),
    });

    // 使用独立 SSH 连接执行命令（不共享连接池，不影响终端 shell 会话）
    core.exec_ssh_commands_independent(config, commands).await
}
