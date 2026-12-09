use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize)]
pub struct DebugLogEntry {
    pub ts: i64,
    pub level: String,
    pub scope: String,
    pub message: String,
    pub detail: Option<String>,
}

pub fn emit_debug_log(
    app: &AppHandle,
    level: impl Into<String>,
    scope: impl Into<String>,
    message: impl Into<String>,
    detail: Option<String>,
) {
    let level = level.into();
    let scope = scope.into();
    let message = message.into();
    let entry = DebugLogEntry {
        ts: chrono::Utc::now().timestamp_millis(),
        level: level.clone(),
        scope: scope.clone(),
        message: message.clone(),
        detail: detail.clone(),
    };
    // ⚠️ 2026-12-08：原来这里只 `app.emit` 到前端，**磁盘上不留任何痕迹**。
    // 前端没开调试面板时，「广播发送失败」「后台任务 panic」全部人间蒸发 ——
    // 我因此把「我方广播没发出去」误判成「对端不发广播」，白查了两小时。
    // 这里直接追加写文件，不依赖任何日志后端（lanchat 是本 workspace 的成员，
    // 不能假定宿主装配了 log/tracing 桥）。
    write_debug_line(&level, &scope, &message, detail.as_deref());
    app.emit("debug_log", entry).ok();
}

/// 把诊断行追加到宿主数据目录下的 `lanchat-debug.log`，供事后排查。
/// 写入失败时静默放弃 —— 诊断不能反过来弄坏主链路。
fn write_debug_line(level: &str, scope: &str, message: &str, detail: Option<&str>) {
    use std::io::Write;
    let Some(path) = debug_log_path() else { return };
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        return;
    };
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = match detail {
        Some(d) => format!("[{stamp}] [{level}] [{scope}] {message} :: {d}\n"),
        None => format!("[{stamp}] [{level}] [{scope}] {message}\n"),
    };
    let _ = file.write_all(line.as_bytes());
}

/// 诊断日志路径：沿用宿主传进来的数据目录（`~/.supertool/`）。
fn debug_log_path() -> Option<std::path::PathBuf> {
    static CACHED: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    CACHED
        .get_or_init(|| {
            let home = std::env::var_os("HOME")?;
            let dir = std::path::PathBuf::from(home).join(".supertool");
            if !dir.exists() {
                return None;
            }
            Some(dir.join("lanchat-debug.log"))
        })
        .clone()
}
