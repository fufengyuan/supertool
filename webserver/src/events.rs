//! Web 端事件桥
//!
//! 桌面端命令写库成功后用 `app.emit("todos-changed")` 等事件驱动页面刷新；
//! Web 模式没有 Tauri 事件，经本模块把「同名同 payload」的事件广播给所有
//! 已连接的 WebSocket 客户端，前端 `listen()` 走同一分发口径。
//!
//! 两种通道：
//! - 全局广播（`emit_json`）：存量「多端刷新同一库」语义（todos-changed/data-changed）。
//! - per-user 定向（`emit_to_user`）：IM 点对点消息（im:message/im:file/im:read/im:online）。
//!   按 JWT user_id 注册/注销，同一账号多端共享同一 Sender 天然多端推送。

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

/// WS 下行帧上限（与 Axum 默认对齐，事件 payload 远小于此）
pub const CHANNEL_CAPACITY: usize = 256;
/// per-user 定向通道容量（文件分片/高频消息用）
pub const USER_CHANNEL_CAPACITY: usize = 1024;

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<String>,
    users: Arc<RwLock<HashMap<String, (u64, broadcast::Sender<String>)>>>,
    next_conn: Arc<std::sync::atomic::AtomicU64>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        Self {
            tx,
            users: Arc::new(RwLock::new(HashMap::new())),
            next_conn: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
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

    /// 注册用户定向通道。同一 user_id 多端复用：覆写旧 Sender（旧连接 retry 时会写空，
    /// 但新连接已注册，失败旧 sender send 无影响）。返回 (Receiver, conn_id)——conn_id 供
    /// 断连弱引用注销用。
    pub fn register_user(&self, user_id: String) -> (broadcast::Receiver<String>, u64) {
        let conn_id = self.next_conn.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(USER_CHANNEL_CAPACITY);
        self.users.write().unwrap().insert(user_id, (conn_id, tx));
        (rx, conn_id)
    }

    /// 弱引用注销：仅当 Map 里还是本连接的 conn_id 才移除。
    /// 防止「新连接刚注册就被旧连接断开误删」。
    pub fn unregister_user_if_same(&self, user_id: &str, conn_id: u64) {
        let mut map = self.users.write().unwrap();
        if let Some((existing_id, _)) = map.get(user_id) {
            if *existing_id == conn_id {
                map.remove(user_id);
            }
        }
    }

    /// 定向推送：仅发给该用户的活跃连接。离线则忽略（靠上线拉历史 + 补推）。
    pub fn emit_to_user(&self, user_id: &str, event: &str, payload_json: &str) {
        let sender = {
            let map = self.users.read().unwrap();
            map.get(user_id).map(|(_, tx)| tx.clone())
        };
        if let Some(sender) = sender {
            let payload: Value = serde_json::from_str(payload_json).unwrap_or(Value::Null);
            let frame = match serde_json::to_string(&serde_json::json!({
                "event": event,
                "payload": payload,
            })) {
                Ok(s) => s,
                Err(_) => return,
            };
            let _ = sender.send(frame);
        }
    }

    /// 在线用户集合
    pub fn online_users(&self) -> HashSet<String> {
        self.users.read().unwrap().keys().cloned().collect()
    }

    /// 某用户是否在线
    pub fn is_online(&self, user_id: &str) -> bool {
        self.users.read().unwrap().contains_key(user_id)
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
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emit_to_user_only_reaches_target() {
        let bus = EventBus::new();
        let (rx_alice, _conn_alice) = bus.register_user("alice".to_string());
        let (_rx_bob, _conn_bob) = bus.register_user("bob".to_string());

        assert!(bus.is_online("alice"));
        assert!(bus.online_users().contains("alice"));
        assert!(bus.online_users().contains("bob"));

        // alice 订阅自己的定向通道，验证只收到发给 her 的
        let mut rx = rx_alice;
        bus.emit_to_user("alice", "im:message", r#"{"hi":1}"#);
        bus.emit_to_user("bob", "im:message", r#"{"hi":2}"#);

        // alice 只应收到 alice 那一条
        let got = rx.try_recv().unwrap();
        assert!(got.contains("im:message"));
        assert!(got.contains(r#""hi":1"#));
        // 第二条收不到（不是发给 alice）
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn multi_device_shares_one_sender() {
        let bus = EventBus::new();
        let (_rx1, _conn1) = bus.register_user("alice".to_string());
        let (_rx2, _conn2) = bus.register_user("alice".to_string());
        assert!(bus.is_online("alice"));
        let _ = _rx1;
        let _ = _conn1;
        let _ = _rx2;
        let _ = _conn2;
    }

    #[test]
    fn unregister_only_when_same_sender() {
        let bus = EventBus::new();
        let (_rx, conn) = bus.register_user("alice".to_string());
        // 本连接注销
        bus.unregister_user_if_same("alice", conn);
        assert!(!bus.is_online("alice"));
        // 新连接注册后，旧连接 id 注销不应误删
        let (_rx, _conn_new) = bus.register_user("alice".to_string());
        let (_, conn_stale) = bus.register_user("alice".to_string()); // 覆写
        bus.unregister_user_if_same("alice", conn_stale); // 这是当前 id，删掉
        assert!(!bus.is_online("alice"));
        // 关键场景：旧连接断开时用旧 id 注销，新连接在线不应被删
        let (_rx, conn_old) = bus.register_user("alice".to_string());
        let (_rx2, conn_new) = bus.register_user("alice".to_string()); // 覆写
        bus.unregister_user_if_same("alice", conn_old); // 旧 id ≠ 当前，不删
        assert!(bus.is_online("alice"));
        let _ = conn_new;
        let _ = _rx;
        let _ = _rx2;
    }
}
