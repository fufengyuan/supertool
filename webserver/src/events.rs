//! Web 端事件桥
//!
//! 桌面端命令写库成功后用 `app.emit("todos-changed")` 等事件驱动页面刷新；
//! Web 模式没有 Tauri 事件，经本模块把「同名同 payload」的事件广播给所有
//! 已连接的 WebSocket 客户端，前端 `listen()` 走同一分发口径。

use serde_json::Value;
use tokio::sync::broadcast;

/// WS 下行帧上限（与 Axum 默认对齐，事件 payload 远小于此）
pub const CHANNEL_CAPACITY: usize = 256;

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<String>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        Self { tx }
    }

    /// 广播事件（JSON 文本帧：`{"event": "...", "payload": ...}`）。
    /// payload_json 为合法 JSON 文本（"null" 或对象）。无订阅者时忽略。
    pub fn emit_json(&self, event: &str, payload_json: &str) {
        let payload: Value = serde_json::from_str(payload_json).unwrap_or(Value::Null);
        let frame = match serde_json::to_string(&serde_json::json!({
            "event": event,
            "payload": payload,
        })) {
            Ok(s) => s,
            Err(_) => return,
        };
        let _ = self.tx.send(frame);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.tx.subscribe()
    }
}

/// Web 端需要广播的「写命令 → Tauri 同名事件」映射。
/// (事件名, payload JSON)；payload 与桌面端 emit 的完全一致，前端监听代码零改动。
pub fn write_events_for(cmd: &str) -> &'static [(&'static str, &'static str)] {
    const NONE: &[(&str, &str)] = &[];
    const TODOS: &[(&str, &str)] = &[("todos-changed", "null")];
    const TAGS: &[(&str, &str)] = &[("tags-changed", "null")];
    const CICD: &[(&str, &str)] = &[("data-changed", r#"{"type":"cicd"}"#)];
    match cmd {
        // 待办
        "add_todo" | "update_todo" | "delete_todo" | "add_subtask" | "update_subtask"
        | "delete_subtask" | "delete_many" | "delete_todos_many" | "update_order"
        | "update_todos_order" | "create_repeat_instance" | "update_todo_completion_based_on_subtasks" => {
            TODOS
        }
        "add_tag" | "delete_tag" => TAGS,
        // CICD 配置变更（ServerManager/LogAggregator/WeeklyReport/DeployPanel 依赖）
        "save_cicd_config" | "delete_cicd_config" => CICD,
        // 进度类事件（deploy-progress/sftp 进度等）属会话级推送，待 WS 终端/部署流实现
        _ => NONE,
    }
}
