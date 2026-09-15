//! logs 命令层下沉：log_presets CRUD + log_search/log_tail/logs_load_more/log_context +
//! read_log_cache_file + 流式命令（logs_start_stream / logs_stop_stream）。
//!
//! 自 `tauri/src/commands/logs.rs` 整体下沉，业务逻辑逐字搬运。桌面端 IPC 契约
//! （命令名 / 参数名 / 参数序 / 返回值 / 事件名 / 事件 payload）逐字节不变。
//!
//! ## 事件下沉模式（LogStreamSink）
//! 流式命令的 `app.emit("logs:line"/"logs:error"/"logs:server-end", payload)` 替换为
//! `LogStreamSink` 回调：
//! - tauri 薄壳注入「app.emit 转发」闭包；
//! - webserver 注入「EventBus.emit_json 转发」闭包；
//! - CLI / 测试传 `None` 即静默。
//! 流式命令在 std::thread::spawn 线程里运行，回调需 `Send + Sync`。

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use crate::logic::CoreService;

/// 活跃日志流：streamId -> 各服务器的取消标志。
/// core 持有（与 tauri 原实现一致），logs_start_stream / logs_stop_stream 共用。
pub static ACTIVE_STREAMS: LazyLock<Mutex<HashMap<String, Vec<Arc<Mutex<bool>>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 日志流事件回调。参数 = (event_name, stream_id, payload)。
/// event_name ∈ {"logs:line", "logs:error", "logs:server-end"}；
/// payload 与桌面端 emit 的完全一致，前端监听代码零改动。
pub type LogStreamSink = Option<Arc<dyn Fn(&str, &str, serde_json::Value) + Send + Sync>>;

// =================== Log Presets CRUD（core 版读侧） ===================
// 注：web 端 generate（记 log_tail 亦为读侧，一并下沉）

pub async fn get_log_presets_core(core: &CoreService) -> Result<serde_json::Value, String> {
    let result = core.get_log_presets().await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

pub async fn add_log_preset_core(
    core: &CoreService,
    preset: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let result = core.add_log_preset(preset).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

pub async fn update_log_preset_core(
    core: &CoreService,
    id: String,
    updates: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let result = core.update_log_preset(&id, updates).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

pub async fn delete_log_preset_core(
    core: &CoreService,
    id: String,
) -> Result<serde_json::Value, String> {
    let result = core.delete_log_preset(&id).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

pub async fn log_search_core(
    core: &CoreService,
    preset_id: String,
    keyword: String,
    lines: usize,
    date: Option<String>,
    days: Option<u64>,
    regex: Option<bool>,
) -> Result<serde_json::Value, String> {
    let result = core
        .log_search(&preset_id, &keyword, lines, date.as_deref(), days, regex.unwrap_or(false))
        .await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

pub async fn log_tail_core(
    core: &CoreService,
    preset_id: String,
    lines: usize,
) -> Result<serde_json::Value, String> {
    let result = core.log_tail(&preset_id, lines).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

/// Load more historical log lines for an active stream.
/// Queries each server in the preset for older lines beyond `currentCount`
/// and returns them as a JSON result for the frontend to prepend.
pub async fn logs_load_more_core(
    core: &CoreService,
    stream_id: String,
    preset_id: String,
    current_count: usize,
    batch_size: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] logs_load_more() stream={}, preset={}, currentCount={}", stream_id, preset_id, current_count);
    let batch = batch_size.unwrap_or(500);
    let result = core.load_more_logs(&preset_id, current_count, batch).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

/// Load context lines around a specific line number from a specific server.
pub async fn log_context_core(
    core: &CoreService,
    preset_id: String,
    server_id: String,
    line_num: usize,
    context_lines: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] log_context() preset={}, server={}, line={}", preset_id, server_id, line_num);
    let ctx = context_lines.unwrap_or(100);
    let result = core.log_context(&preset_id, &server_id, line_num, ctx).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

// =================== Log Streaming ===================

/// 流式日志命令（core 版）。`sink` 在调用前由注入方构造好，move 进各服务器线程使用；
/// webserver 传 EventBus 转发闭包，tauri 传 app.emit 转发闭包，CLI 传 None。
pub async fn logs_start_stream_core(
    core: &CoreService,
    params: serde_json::Value,
    sink: LogStreamSink,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] logs_start_stream() called");

    let stream_id = params["streamId"].as_str().unwrap_or("").to_string();
    let server_ids: Vec<String> = params["serverIds"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let command = params["command"].as_str().unwrap_or("").to_string();

    if stream_id.is_empty() || server_ids.is_empty() || command.is_empty() {
        return Err("streamId, serverIds, command are required".to_string());
    }

    // Stop any existing stream with same ID
    stop_stream_by_id(&stream_id);

    let mut cancel_flags: Vec<Arc<Mutex<bool>>> = Vec::new();

    for server_id in &server_ids {
        let cancel_flag = Arc::new(Mutex::new(false));
        cancel_flags.push(cancel_flag.clone());

        let stream_id_clone = stream_id.clone();
        let server_id_clone = server_id.clone();
        let command_clone = command.clone();
        let core_clone = core.clone();
        let sink_clone = sink.clone();

        // Spawn a thread for each server to avoid blocking
        std::thread::spawn(move || {
            stream_server_logs(
                &core_clone,
                &stream_id_clone,
                &server_id_clone,
                &command_clone,
                cancel_flag,
                sink_clone,
            );
        });
    }

    // Register active stream
    ACTIVE_STREAMS
        .lock()
        .unwrap()
        .insert(stream_id.clone(), cancel_flags);

    Ok(serde_json::json!({ "success": true, "streamId": stream_id }))
}

pub async fn logs_stop_stream_core(stream_id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] logs_stop_stream() called: {}", stream_id);
    stop_stream_by_id(&stream_id);
    Ok(serde_json::json!({ "success": true }))
}

pub fn stop_stream_by_id(stream_id: &str) {
    if let Some(flags) = ACTIVE_STREAMS.lock().unwrap().remove(stream_id) {
        for flag in &flags {
            *flag.lock().unwrap() = true;
        }
    }
}

fn stream_server_logs(
    core: &CoreService,
    stream_id: &str,
    server_id: &str,
    command: &str,
    cancel_flag: Arc<Mutex<bool>>,
    sink: LogStreamSink,
) {
    // Get server info (with password decryption)
    let server = match core.db_read(|conn| {
        conn.query_row(
            "SELECT * FROM servers WHERE id = ?1",
            rusqlite::params![server_id],
            |row| {
                let raw_pw: Option<String> = row.get("password")?;
                let decrypted_pw =
                    raw_pw.map(|pw| crate::encryption::try_decrypt_password(&pw));
                Ok(serde_json::json!({
                    "id": row.get::<_, String>("id")?,
                    "name": row.get::<_, String>("name")?,
                    "host": row.get::<_, String>("host")?,
                    "port": row.get::<_, i64>("port")?,
                    "username": row.get::<_, String>("username")?,
                    "password": decrypted_pw,
                    "sshKeyPath": row.get::<_, Option<String>>("sshKeyPath")?,
                }))
            },
        )
        .map_err(|e| e.to_string())
    }) {
        Ok(Ok(s)) => s,
        Ok(Err(e)) | Err(e) => {
            if let Some(cb) = &sink {
                cb(
                    "logs:error",
                    stream_id,
                    serde_json::json!({
                        "streamId": stream_id, "serverId": server_id, "error": e
                    }),
                );
            }
            return;
        }
    };

    let host = server["host"].as_str().unwrap_or("");
    let port = server["port"].as_u64().unwrap_or(22) as u32;
    let username = server["username"].as_str().unwrap_or("");
    let password = server.get("password").and_then(|v| v.as_str());
    let ssh_key_path = server.get("sshKeyPath").and_then(|v| v.as_str());

    let config = crate::logic::ssh::SshServerConfig {
        id: server_id.to_string(),
        name: server["name"].as_str().unwrap_or("").to_string(),
        host: host.to_string(),
        port,
        username: username.to_string(),
        password: password.map(|s| s.to_string()),
        ssh_key_path: ssh_key_path.map(|s| s.to_string()),
    };
    let server_name = server["name"].as_str().unwrap_or("").to_string();

    // 独立 SSH 流式执行，统一走 core 的 SshService（连接/认证/通道/非阻塞读都在 core）。
    // 曾在这里手工 new ssh2::Session + userauth + channel.exec + 非阻塞读循环，
    // 与 core 重复实现 SSH 全链路且认证策略不一致；现改为逐行回调 + 事件推送。
    let ssh = core.ssh();
    let mut on_line = |line: &str| {
        if let Some(cb) = &sink {
            cb(
                "logs:line",
                stream_id,
                serde_json::json!({
                    "streamId": stream_id,
                    "serverId": server_id,
                    "serverName": server_name,
                    "line": line,
                }),
            );
        }
    };
    let should_cancel = || *cancel_flag.lock().unwrap();

    let result = ssh.stream_command_independent(&config, command, &mut on_line, &should_cancel);

    if let Err(e) = result {
        if let Some(cb) = &sink {
            cb(
                "logs:error",
                stream_id,
                serde_json::json!({
                    "streamId": stream_id, "serverId": server_id, "error": e
                }),
            );
        }
    }

    if let Some(cb) = &sink {
        cb(
            "logs:server-end",
            stream_id,
            serde_json::json!({
                "streamId": stream_id,
                "serverId": server_id,
            }),
        );
    }
}

// =================== System Log Cache（core 版） ===================

/// 读取已下载的离线日志本地文件（"复制全部"用，原样输出不做行号加工）。
/// 仅限 ~/.supertool 下载缓存目录下的文件，防止任意路径读取。
pub async fn read_log_cache_file_core(path: String) -> Result<String, String> {
    log::info!("[Tauri CMD] read_log_cache_file() called");
    let home = std::env::var("HOME").unwrap_or_default();
    let allowed = format!("{}/.supertool", home);
    let expanded = shellexpand::tilde(&path).to_string();
    // 路径穿越防护：canonicalize 解析 `..` 与符号链接后做「组件级」前缀比较。
    // 原实现对未解析路径做字符串 starts_with，两个绕过被 QA 实测 PoC 成立：
    // 1) `~/.supertool/../../x` —— 字符串前缀匹配但实际落在缓存目录外；
    // 2) `$HOME/.supertool_evil/x` —— 无尾分隔符的兄弟目录前缀照样通过。
    // Path::starts_with 按组件比较（".supertool_evil" ≠ ".supertool"）天然拒绝
    // 兄弟目录；canonicalize 把 `..` 归约成真实绝对路径后穿越段不再逃过比较。
    let canonical = tokio::fs::canonicalize(&expanded)
        .await
        .map_err(|_| "文件不存在".to_string())?;
    if !canonical.starts_with(std::path::Path::new(&allowed)) {
        return Err("仅允许读取 ~/.supertool 缓存目录下的日志文件".to_string());
    }
    let content = tokio::fs::read(&canonical)
        .await
        .map_err(|e| format!("读取日志文件失败: {}", e))?;
    if content.len() > 256 * 1024 * 1024 {
        return Err(format!(
            "日志文件过大（{}MB），请直接查看文件",
            content.len() / 1024 / 1024
        ));
    }
    Ok(String::from_utf8_lossy(&content).to_string())
}