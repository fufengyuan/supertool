#![allow(dead_code)]
/// Tray + Notification 管理
///
/// Notification: 任务到期提醒 + 部署通知
/// 使用 notify-rust 显示系统原生通知，使用 afplay/paplay 播放提示音
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Mutex;
use tauri::{Emitter, Manager};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NotificationRequest {
    pub title: String,
    pub body: String,
    #[serde(rename = "todoId")]
    pub todo_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NotificationTestResult {
    pub success: bool,
    pub message: String,
}

pub struct NotificationManager {
    notified_todo_ids: Mutex<HashSet<String>>,
}

impl NotificationManager {
    pub fn new() -> Self {
        Self {
            notified_todo_ids: Mutex::new(HashSet::new()),
        }
    }

    pub async fn check_task_notifications(
        &self,
        core: &crate::CoreService,
    ) -> Vec<NotificationRequest> {
        let mut notifications = vec![];
        let now = chrono::Utc::now();

        // Get reminder time from settings (default 15 minutes)
        let reminder_minutes = core
            .get_setting("reminder_time")
            .await
            .ok()
            .and_then(|v| v.as_str().map(|s: &str| s.to_string()))
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(15);

        // Get all todos
        if let Ok(todos_result) = core.get_all_todos().await {
            if let Some(todos) = todos_result.as_array() {
                for todo in todos {
                    let id = todo.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let completed = todo
                        .get("completed")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let due_date = todo.get("dueDate").and_then(|v| v.as_str());

                    if completed || due_date.is_none() {
                        continue;
                    }

                    let due_date = due_date.unwrap();
                    if let Ok(due) = chrono::DateTime::parse_from_rfc3339(due_date) {
                        let time_diff = due.signed_duration_since(now);
                        let minutes_left = time_diff.num_minutes();

                        if minutes_left > 0 && minutes_left <= reminder_minutes {
                            // Check if already notified
                            if self.notified_todo_ids.lock().unwrap().contains(id) {
                                continue;
                            }

                            let title = format!(
                                "任务提醒: {}",
                                todo.get("text").and_then(|v| v.as_str()).unwrap_or("")
                            );
                            let body = format!(
                                "任务将在{}分钟后到期\n优先级: {}\n标签: {}",
                                minutes_left,
                                todo.get("priority")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("medium"),
                                todo.get("tag").and_then(|v| v.as_str()).unwrap_or("未分类")
                            );

                            notifications.push(NotificationRequest {
                                title,
                                body,
                                todo_id: Some(id.to_string()),
                            });

                            self.notified_todo_ids
                                .lock()
                                .unwrap()
                                .insert(id.to_string());
                        }
                    }
                }
            }
        }

        notifications
    }

    /// 显示系统原生通知 + 播放提示音
    pub fn show_notification(&self, req: &NotificationRequest) {
        play_notification_sound();
        if let Err(e) = notify_rust::Notification::new()
            .summary(&req.title)
            .body(&req.body)
            .show()
        {
            log::warn!("[Notification] Failed to show system notification: {}", e);
            // 降级：尝试 Web Notification (前端已实现)
            log::info!("[Notification] {}: {}", req.title, req.body);
        }
    }

    pub fn dismiss_notification(&self, todo_id: Option<&str>) {
        let mut ids = self.notified_todo_ids.lock().unwrap();
        if let Some(id) = todo_id {
            ids.remove(id);
        } else {
            ids.clear();
        }
    }

    pub fn midnight_cleanup(&self) {
        self.notified_todo_ids.lock().unwrap().clear();
        log::info!("[Notification] Cleared notifiedTodoIds at midnight");
    }

    pub fn test_notification(&self) -> NotificationTestResult {
        play_notification_sound();
        match notify_rust::Notification::new()
            .summary("SuperTool 测试通知")
            .body("如果你看到这条消息，说明通知功能正常工作！")
            .show()
        {
            Ok(_) => NotificationTestResult {
                success: true,
                message: "测试通知已发送！".to_string(),
            },
            Err(e) => {
                log::warn!("[Notification] Test notification failed: {}", e);
                NotificationTestResult {
                    success: false,
                    message: format!("通知发送失败: {}", e),
                }
            }
        }
    }
}

/// 播放系统提示音（公开接口，供 IPC 命令调用）
#[tauri::command(rename_all = "camelCase")]
pub fn play_sound() -> Result<serde_json::Value, String> {
    play_notification_sound();
    Ok(serde_json::json!({ "success": true }))
}

/// 播放确认提示音（轻短提示，与完成音区分）
#[tauri::command(rename_all = "camelCase")]
pub fn play_confirm_sound() -> Result<serde_json::Value, String> {
    log::info!("[Notification] play_confirm_sound() called");
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("afplay")
            .arg("/System/Library/Sounds/Pop.aiff")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
    }
    #[cfg(target_os = "linux")]
    {
        if std::process::Command::new("paplay")
            .arg("/usr/share/sounds/freedesktop/stereo/dialog-information.oga")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_err()
        {
            std::process::Command::new("canberra-gtk-play")
                .arg("-i")
                .arg("dialog-information")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok();
        }
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("powershell")
            .args(["-c", "[console]::beep(1000,80)"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
    }
    Ok(serde_json::json!({ "success": true }))
}

/// Bind the notification identity to this app's own bundle identifier.
///
/// Without this, `notify-rust` falls through to `mac-notification-sys`, which asks LaunchServices
/// for the id of the literal app name `"use_default"` (see `ensure_application_set`). That is a
/// fuzzy AppleScript lookup, so it resolves to *whatever unrelated app happens to match* — on this
/// machine it returned 豆包's id. The banner then arrives under a different app's name, the user
/// never finds SuperTool in 设置 → 通知, and can neither allow nor silence it.
///
/// `LSCopyApplicationURLsForBundleIdentifier` only accepts a real, registered id, so we read our
/// own from the running bundle and hand it over once. Failure is non-fatal: notifications still
/// work, they just stay attributed to the wrong app.
pub fn init_notification_identity() {
    #[cfg(target_os = "macos")]
    {
        let id = current_bundle_identifier();
        match id {
            Some(id) => match notify_rust::set_application(&id) {
                Ok(()) => log::info!("[Notification] 通知身份已绑定到 {id}"),
                Err(e) => log::warn!("[Notification] 绑定通知身份失败（{id}）：{e}"),
            },
            None => log::warn!("[Notification] 读不到本 App 的 bundle id，通知会沿用系统默认身份"),
        }
    }
}

/// The running app's own `CFBundleIdentifier`.
///
/// Read from the bundle rather than hardcoded: the id lives in `Info.plist`, and a second copy of
/// this string in Rust would silently drift the day it changes.
#[cfg(target_os = "macos")]
fn current_bundle_identifier() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    // .../SuperTool.app/Contents/MacOS/supertool -> .../SuperTool.app
    let bundle = exe.parent()?.parent()?.parent()?;
    let plist = bundle.join("Contents/Info.plist");
    let out = std::process::Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleIdentifier"])
        .arg(&plist)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// 播放系统提示音
pub fn play_notification_sound() {
    log::info!("[Notification] play_notification_sound() called");
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("afplay")
            .arg("/System/Library/Sounds/Glass.aiff")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
    }
    #[cfg(target_os = "linux")]
    {
        log::info!("[Notification] Linux: attempting paplay");
        // Try paplay first, fallback to canberra-gtk-play
        if std::process::Command::new("paplay")
            .arg("/usr/share/sounds/freedesktop/stereo/bell.oga")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_err()
        {
            log::warn!("[Notification] paplay failed, trying canberra-gtk-play");
            std::process::Command::new("canberra-gtk-play")
                .arg("-i")
                .arg("message")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok();
        } else {
            log::info!("[Notification] paplay spawned successfully");
        }
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("powershell")
            .args(["-c", "[console]::beep(800,300)"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
    }
}

/// 显示部署结果的系统通知
pub fn show_deploy_notification(success: bool, project_name: &str, error: Option<&str>) {
    play_notification_sound();
    let (title, body) = if success {
        ("🚀 部署成功", format!("{} 已成功部署", project_name))
    } else {
        (
            "❌ 部署失败",
            format!("{} 部署失败: {}", project_name, error.unwrap_or("未知错误")),
        )
    };
    if let Err(e) = notify_rust::Notification::new()
        .summary(title)
        .body(&body)
        .show()
    {
        log::warn!("[Notification] Failed to show deploy notification: {}", e);
    }
}

/// 发送 LAN 消息系统通知
pub fn show_lan_message_notification(from_name: &str, content: &str) {
    play_notification_sound();
    let title = "💬 局域网消息";
    let body = format!("{}: {}", from_name, content);
    if let Err(e) = notify_rust::Notification::new()
        .summary(title)
        .body(&body)
        .show()
    {
        log::warn!(
            "[Notification] Failed to show LAN message notification: {}",
            e
        );
    }
}

/// 通知正文的预览文本。
///
/// 系统通知只显示一两行，所以先按**字符**截断再处理换行：按字节截断会把一个汉字切成
/// 半个码点（`&s[..120]` 遇到多字节边界直接 panic），而按字符截断永远落在边界上。
pub(crate) fn lan_message_preview(content: &str) -> String {
    // `chars().take(120)` 之后再 replace 是有意的：先截断再替换换行，
    // 替换出来的空格不会占掉本该留给正文的字符预算。
    content.chars().take(120).collect::<String>().replace(['\n', '\r'], " ")
}

/// 通知标题里的人名。空名字退回一个通用称呼，否则通知会以「: 正文」开头。
pub(crate) fn lan_message_sender(from_name: &str) -> &str {
    let trimmed = from_name.trim();
    if trimmed.is_empty() {
        "局域网联系人"
    } else {
        trimmed
    }
}

/// 局域网新消息通知（前端 IPC 入口）。
///
/// 与 CICD 部署成功通知走同一条路径（`play_notification_sound` + `notify_rust`），
/// 所以两者的表现、权限要求和失败降级完全一致——**包括一定会响铃**。
///
/// 这里刻意没有「前台就不响」的开关：要静音就静音那个会话，那是用户的明确意图；
/// 而「窗口在前台所以不响」是替他猜意图，代价是他可能根本没注意到有新消息。
/// 前台的弱提醒交给未读角标，声音只跟「这个会话要不要提醒我」走。
///
/// **节流放在前端**：一屏里连收 20 条消息时逐条弹系统通知会把通知中心刷爆，
/// 也听不清提示音。前端按会话合并并在 2 秒窗口内只发一次，这里保持无状态。
#[tauri::command(rename_all = "camelCase")]
pub fn notify_lan_message(
    from_name: String,
    content: String,
) -> Result<serde_json::Value, String> {
    let preview = lan_message_preview(&content);
    let name = lan_message_sender(&from_name);
    show_lan_message_notification(name, &preview);
    Ok(serde_json::json!({ "success": true }))
}

/// 启动后台通知检查定时器（每 5 分钟检查一次到期任务）
pub fn start_notification_timer(app_handle: tauri::AppHandle) {
    use std::sync::Arc;
    let manager = Arc::new(NotificationManager::new());

    // 启动时立即检查一次
    {
        let manager = manager.clone();
        let handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(core) = handle.try_state::<crate::CoreService>() {
                let notifications = manager.check_task_notifications(&core).await;
                for req in notifications {
                    manager.show_notification(&req);
                    // 同时通知前端
                    let _ = handle.emit(
                        "todo-notification",
                        serde_json::json!({
                            "todoId": req.todo_id,
                            "title": req.title,
                            "body": req.body,
                        }),
                    );
                }
            }
        });
    }

    // 每 5 分钟检查一次
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(5 * 60));
        loop {
            interval.tick().await;
            if let Some(core) = app_handle.try_state::<crate::CoreService>() {
                let notifications = manager.check_task_notifications(&core).await;
                for req in notifications {
                    manager.show_notification(&req);
                    let _ = app_handle.emit(
                        "todo-notification",
                        serde_json::json!({
                            "todoId": req.todo_id,
                            "title": req.title,
                            "body": req.body,
                        }),
                    );
                }
            }
        }
    });

    log::info!("[Notification] Background notification timer started (every 5 minutes)");
}

/// Tray manager — Tauri 2.0 原生托盘 (TrayIconEvent)
pub struct TrayManager;

impl TrayManager {
    pub fn handle_event(&self, app: &tauri::AppHandle, event: tauri::tray::TrayIconEvent) {
        match event {
            // Left-click on tray icon: toggle window visibility
            tauri::tray::TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                ..
            } => {
                if let Some(window) = app.get_webview_window("main") {
                    if let Ok(visible) = window.is_visible() {
                        if visible {
                            let _ = window.minimize();
                        } else {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod lan_message_tests {
    //! Tests for the LAN-message notification surface.
    //!
    //! `notify_lan_message` cannot be asserted on its return value alone: it returns
    //! `{"success": true}` even when the OS silently drops the banner (macOS does that when
    //! the app is not allowed in System Settings, and there is no error). What *is* worth
    //! pinning is the part a refactor can break without anyone noticing — the preview that
    //! ends up in the notification body.

    use super::{lan_message_preview, lan_message_sender};

    #[test]
    fn preview_collapses_newlines() {
        // A multi-line message must not make the banner grow: `notify-rust` passes the body
        // straight through, and some shells render only the first line.
        assert_eq!(lan_message_preview("第一行\n第二行\r\n第三行"), "第一行 第二行  第三行");
    }

    #[test]
    fn preview_truncates_on_char_boundary() {
        // 120 Chinese chars are 360 bytes; slicing by bytes would panic mid-codepoint.
        let long: String = "微".repeat(400);
        let out = lan_message_preview(&long);
        assert_eq!(out.chars().count(), 120);
        // Proof it is valid UTF-8 by construction (it is a String) and did not panic.
        assert!(out.chars().all(|c| c == '微'));
    }

    #[test]
    fn preview_keeps_short_text_verbatim() {
        assert_eq!(lan_message_preview("在吗"), "在吗");
    }

    #[test]
    fn sender_falls_back_when_blank() {
        assert_eq!(lan_message_sender("   "), "局域网联系人");
        assert_eq!(lan_message_sender(""), "局域网联系人");
    }

    #[test]
    fn sender_is_trimmed() {
        assert_eq!(lan_message_sender("  张三 "), "张三");
    }
}
