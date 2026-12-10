//! 局域网消息的后台通知监听（宿主侧常驻）。
//!
//! 为什么必须放在 Rust 而不是前端：局域网聊天页（`/messages`）是路由懒加载组件，
//! 只有用户真的点进那个页面时才挂载、才 `listen("message_received")`。
//! 也就是说「不在聊天页就永远收不到通知」——而通知的全部意义恰恰是在**不**看那个
//! 页面的时候提醒你。窗口最小化时 WebView 还可能被系统节流，前端回调更不可靠。
//!
//! 监听放在宿主：`message_received` 由 lanchat 的网络线程 emit，宿主在这里收到后
//! 直接调系统通知 + 提示音，完全不依赖任何前端组件是否挂载。
//!
//! 前端只负责告诉宿主「我现在正在看哪个会话」（`lc_set_active_conversation`），
//! 免得对着正在读的对话弹通知。其余判断全在这里做。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Listener, Manager};

/// 同一会话的提醒间隔。文件传输会连发多条消息事件，逐条弹会刷爆通知中心。
const THROTTLE_MS: u64 = 2000;

/// 前端当前正在看的会话 id。空串表示不在任何聊天界面。
///
/// 用进程级静态量而不是 Tauri state：读写都在事件回调里，频率高（每条消息一次），
/// 走 state 要查表，静态量更直接。
static ACTIVE_CONVERSATION: OnceLock<Mutex<String>> = OnceLock::new();

fn active_conversation_cell() -> &'static Mutex<String> {
    ACTIVE_CONVERSATION.get_or_init(|| Mutex::new(String::new()))
}

/// 前端声明「用户正在看这个会话」。传空串表示离开聊天界面。
pub fn set_active_conversation(conversation_id: String) {
    if let Ok(mut cell) = active_conversation_cell().lock() {
        *cell = conversation_id;
    }
}

fn active_conversation() -> String {
    active_conversation_cell()
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default()
}

/// 一条消息最终该不该弹、弹什么。把判断和副作用分开，前者才能被单测覆盖。
#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// 不弹，附带原因（只用于日志与测试断言）。
    Skip(&'static str),
    /// 要弹。
    Notify {
        conversation_id: String,
        sender_id: String,
        /// 正文：文件/语音这类没有可读正文，用固定文案。
        body: String,
    },
}

/// 从一条 `message_received` 负载判断要不要提醒。
///
/// `own_device_id` 由调用方查好传进来，`active_conversation_id` 同理——把这些
/// 外部状态作为参数而不是在里面查，函数就可以被单测直接驱动。
///
/// 解析刻意宽松：这段跑在事件循环上，每条消息都会走一次，遇到任何意外结构都不能
/// panic 或阻塞。认不出来的负载直接丢弃——少一条提醒，好过监听器死掉。
fn decide(
    payload: &str,
    own_device_id: &str,
    active_conversation_id: &str,
) -> Decision {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) else {
        return Decision::Skip("负载无法解析");
    };

    // Rust 侧 MessageType 序列化成小写串：text / file / voice / system ...
    let kind = v.get("message_type").and_then(|x| x.as_str()).unwrap_or("");
    if kind == "system" {
        return Decision::Skip("系统消息");
    }

    let conversation_id = v
        .get("conversation_id")
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let sender_id = v
        .get("sender_device_id")
        .and_then(|x| x.as_str())
        .unwrap_or("");

    // 自己发的消息也会被回写并 emit，提醒自己没有意义。
    if !sender_id.is_empty() && !own_device_id.is_empty() && sender_id == own_device_id {
        return Decision::Skip("自己发的");
    }

    // 用户正在看这个会话——眼前已经看到了。
    if !conversation_id.is_empty() && conversation_id == active_conversation_id {
        return Decision::Skip("正在看该会话");
    }

    let content = v.get("content").and_then(|x| x.as_str()).unwrap_or("");
    let body = match kind {
        "file" => "发来了一个文件".to_owned(),
        "voice" => "发来一条语音".to_owned(),
        _ => super::tray_notification::lan_message_preview(content),
    };

    Decision::Notify {
        conversation_id: conversation_id.to_owned(),
        sender_id: sender_id.to_owned(),
        body,
    }
}

/// 启动后台监听。立即返回，回调在事件循环里跑。
pub fn start_lan_message_listener(app: &tauri::AppHandle) {
    let last_seen: &'static Mutex<HashMap<String, Instant>> =
        Box::leak(Box::new(Mutex::new(HashMap::new())));
    let handle = app.clone();
    app.listen_any("message_received", move |event| {
        handle_message_event(&handle, event.payload(), last_seen);
    });
    log::info!("[Notification] 局域网消息后台监听已启动");
}

fn handle_message_event(
    app: &tauri::AppHandle,
    payload: &str,
    last_seen: &'static Mutex<HashMap<String, Instant>>,
) {
    let own_id = lanchat_lib::outer::get_profile_outer(app.clone())
        .map(|p| p.device_id)
        .unwrap_or_default();

    let decision = decide(payload, &own_id, &active_conversation());
    let Decision::Notify {
        conversation_id,
        sender_id,
        body,
    } = decision
    else {
        if let Decision::Skip(reason) = decision {
            // 每 2 秒一次的节流跳过是常态，不写日志；其余原因值得记一笔。
            if reason != "正在看该会话" && reason != "自己发的" {
                log::debug!("[Notification] 跳过提醒：{reason}");
            }
        }
        return;
    };

    // 节流：同一会话 2 秒内只提醒一次。
    if let Ok(mut map) = last_seen.lock() {
        let now = Instant::now();
        if let Some(prev) = map.get(&conversation_id) {
            if now.duration_since(*prev) < Duration::from_millis(THROTTLE_MS) {
                return;
            }
        }
        map.insert(conversation_id, now);
    }

    let name = lookup_nickname(app, &sender_id);
    super::tray_notification::show_lan_message_notification(&name, &body);
}

/// 查发送者的昵称。查不到就用「局域网联系人」兜底。
fn lookup_nickname(app: &tauri::AppHandle, sender_id: &str) -> String {
    let nickname = lanchat_lib::outer::list_peers_outer(app.clone())
        .ok()
        .and_then(|peers| {
            peers
                .into_iter()
                .find(|p| p.device_id == sender_id)
                .map(|p| p.nickname)
        })
        .unwrap_or_default();
    super::tray_notification::lan_message_sender(&nickname).to_owned()
}

#[cfg(test)]
mod tests {
    //! 这里验证的是**决策**：一条负载在什么条件下会被跳过、什么条件下会弹出。
    //!
    //! 「通知真的弹出来 + 响铃」依赖系统与 App 运行态，单测里断言不到，
    //! 必须在打包后的 App 里用真实消息验证。

    use super::*;

    fn payload(kind: &str, sender: &str, conversation: &str, content: &str) -> String {
        format!(
            r#"{{"id":"m1","conversation_id":"{conversation}","sender_device_id":"{sender}","content":"{content}","message_type":"{kind}"}}"#
        )
    }

    #[test]
    fn text_message_from_peer_notifies() {
        let d = decide(&payload("text", "peer-1", "c1", "在吗"), "me", "");
        assert_eq!(
            d,
            Decision::Notify {
                conversation_id: "c1".to_owned(),
                sender_id: "peer-1".to_owned(),
                body: "在吗".to_owned(),
            }
        );
    }

    #[test]
    fn system_message_is_skipped() {
        // 系统消息不是人写的，弹出来没有信息量。
        assert_eq!(
            decide(&payload("system", "peer-1", "c1", "加入了群聊"), "me", ""),
            Decision::Skip("系统消息")
        );
    }

    #[test]
    fn own_message_is_skipped() {
        // 自己发出的消息会被回写并 emit，提醒自己毫无意义。
        assert_eq!(
            decide(&payload("text", "me", "c1", "我说的"), "me", ""),
            Decision::Skip("自己发的")
        );
    }

    #[test]
    fn message_in_active_conversation_is_skipped() {
        // 用户正盯着这个会话，再弹一次是噪音。
        assert_eq!(
            decide(&payload("text", "peer-1", "c1", "你看到了"), "me", "c1"),
            Decision::Skip("正在看该会话")
        );
        // 换一个会话就该弹。
        assert!(matches!(
            decide(&payload("text", "peer-1", "c2", "另一个"), "me", "c1"),
            Decision::Notify { .. }
        ));
    }

    #[test]
    fn file_and_voice_get_fixed_body() {
        // 文件名/语音内容不该出现在通知里：它们又长又不具可读性。
        let file = decide(&payload("file", "peer-1", "c1", "report.pdf"), "me", "");
        assert!(matches!(file, Decision::Notify { body, .. } if body == "发来了一个文件"));
        let voice = decide(&payload("voice", "peer-1", "c1", "aaa"), "me", "");
        assert!(matches!(voice, Decision::Notify { body, .. } if body == "发来一条语音"));
    }

    #[test]
    fn malformed_payload_is_skipped_not_panicked() {
        // 负载坏掉时只能放弃，不能让事件循环 panic。
        assert_eq!(decide("not json", "me", ""), Decision::Skip("负载无法解析"));
        assert_eq!(decide("", "me", ""), Decision::Skip("负载无法解析"));
    }

    #[test]
    fn long_content_is_truncated_by_char_not_byte() {
        // 中文按字节切会 panic（切在 codepoint 中间），必须按字符截断。
        let long = "远".repeat(500);
        let Decision::Notify { body, .. } = decide(&payload("text", "peer-1", "c1", &long), "me", "")
        else {
            panic!("应当通知");
        };
        // 截断到 120 字符以内，且不能把多字节字符切坏（能算出字符数就说明没切坏）。
        assert_eq!(body.chars().count(), 120);
    }
}
