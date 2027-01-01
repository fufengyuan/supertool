//! 消息模块共享事件通道：LAN 聊天 / LocalSend / RustDesk 后台任务通过它通知 UI 刷新。

use tokio::sync::mpsc::UnboundedSender;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MsgSignal {
    /// 通用状态变化（设备/会话/文件列表等）
    Changed,
    /// 收到一条新的局域网聊天消息（携带会话 id，用于未读计数）
    Incoming(String),
    /// 新的 LocalSend 设备或文件
    LocalSend,
    /// RustDesk 入站确认请求变化
    RdIncoming,
    /// RustDesk 会话状态变化（连接/断开/消息/显示器）
    RdState,
    /// RustDesk 有新画面帧到达
    RdFrame,
}

pub type SignalTx = UnboundedSender<MsgSignal>;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
