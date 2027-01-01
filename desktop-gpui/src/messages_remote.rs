//! RustDesk 远控引擎的 Lite 接入层（直接使用 `librustdesk::tauri_embed`，无 Tauri 运行时）。
//!
//! 与主工作区 `tauri/src/commands/rustdesk_bridge.rs` 同一套引擎：独立 app name
//! `SuperToolRD`、固定/可覆盖的直连端口 29116、BGRA 画面帧、入站点击确认与一次性密码。
//! Lite 用 `SUPERTOOL_LITE_RD_DIRECT_PORT` 允许同机两个实例各用不同端口互测，
//! `SUPERTOOL_LITE_RD_NO_SERVER=1` 可关闭被控端自动启动（默认与主工程一致：开机即启）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use librustdesk::tauri_embed::{
    self as embed, EmbedEventSink, FrameBuffer, IncomingRequest, MouseButton, MouseInput,
    SessionOptions,
};

use super::messages_common::{MsgSignal, SignalTx, now_ms};

const APP_NAME: &str = "SuperToolRD";

/* ───────────────────────────── 引擎初始化 / 入站确认 ───────────────────────────── */

static ENGINE_INIT: OnceLock<Result<(), String>> = OnceLock::new();
static INCOMING_TX: OnceLock<SignalTx> = OnceLock::new();
static INCOMING_HOOKS_INSTALLED: Mutex<bool> = Mutex::new(false);
static INCOMING_PENDING: Mutex<Vec<IncomingRequest>> = Mutex::new(Vec::new());

fn install_signal(tx: SignalTx) {
    let _ = INCOMING_TX.set(tx);
}

fn install_incoming_hooks_once() {
    let mut guard = match INCOMING_HOOKS_INSTALLED.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    if *guard {
        return;
    }
    *guard = true;
    embed::set_incoming_hooks(
        Arc::new(|req: IncomingRequest| {
            if let Ok(mut pending) = INCOMING_PENDING.lock() {
                pending.retain(|r| r.conn_id != req.conn_id);
                pending.push(req);
            }
            if let Some(tx) = INCOMING_TX.get() {
                let _ = tx.send(MsgSignal::RdIncoming);
            }
        }),
        Arc::new(|conn_id: i32| {
            if let Ok(mut pending) = INCOMING_PENDING.lock() {
                pending.retain(|r| r.conn_id != conn_id);
            }
            if let Some(tx) = INCOMING_TX.get() {
                let _ = tx.send(MsgSignal::RdIncoming);
            }
        }),
    );
}

fn init_engine_inner(start_server_now: bool) -> Result<(), String> {
    // 默认与主工程一致 SuperToolRD；隔离双实例自测可用 env 覆盖 app name，从而错开配置目录/ IPC 地址。
    let app_name = std::env::var("SUPERTOOL_LITE_RD_APP_NAME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| APP_NAME.to_string());
    embed::set_app_name(&app_name);
    if let Ok(raw) = std::env::var("SUPERTOOL_LITE_RD_DIRECT_PORT") {
        if let Ok(port) = raw.trim().parse::<i32>() {
            embed::set_direct_port(port);
        }
    }
    if !embed::global_init() {
        return Err("RustDesk 引擎 global_init 失败".to_owned());
    }
    install_incoming_hooks_once();
    if start_server_now {
        embed::start_server().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 初始化远控引擎（只生效一次）并注册入站确认事件通道。
/// 默认与主工程一致启动被控端；`SUPERTOOL_LITE_RD_NO_SERVER=1` 可跳过自动启动。
pub fn ensure_engine(tx: SignalTx) -> Result<(), String> {
    install_signal(tx);
    ENGINE_INIT
        .get_or_init(|| {
            let auto_start = !matches!(
                std::env::var("SUPERTOOL_LITE_RD_NO_SERVER").as_deref(),
                Ok("1") | Ok("true") | Ok("yes")
            );
            init_engine_inner(auto_start)
        })
        .clone()
}

/// 手动启动被控端（自动启动被禁用或 IPC 失败后重试）。
pub fn start_host_server() -> Result<(), String> {
    if let Err(e) = ensure_engine_disabled_ok() {
        return Err(e);
    }
    embed::start_server().map_err(|e| e.to_string())
}

fn ensure_engine_disabled_ok() -> Result<(), String> {
    if let Some(res) = ENGINE_INIT.get() {
        return res.clone();
    }
    Ok(())
}

pub fn direct_port() -> i32 {
    embed::direct_port()
}

pub fn server_info() -> embed::ServerInfo {
    embed::get_server_info()
}

/// 等待确认的入站连接（实时 hook + 引擎 pending 补偿）。
pub fn pending_incoming_requests() -> Vec<IncomingRequest> {
    // 仅密码模式下不存在「点击确认」请求；引擎在错误密码/空密码重试时也会建立 CM 通道并上报
    // authorized=false，但那不是等待本机确认的远控请求，不能显示成可点击「接受」的入站卡片。
    if embed::approve_mode_raw().eq_ignore_ascii_case("password") {
        if let Ok(mut guard) = INCOMING_PENDING.lock() {
            guard.clear();
        }
        return Vec::new();
    }
    let ids = embed::pending_incoming();
    let mut guard = match INCOMING_PENDING.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    guard.retain(|r| ids.contains(&r.conn_id));
    for id in ids {
        if !guard.iter().any(|r| r.conn_id == id) {
            guard.push(IncomingRequest {
                conn_id: id,
                peer_id: String::new(),
                name: String::new(),
                is_file_transfer: false,
                authorized: false,
            });
        }
    }
    guard.clone()
}

pub fn answer_incoming(conn_id: i32, accept: bool) -> bool {
    let ok = embed::answer_incoming(conn_id, accept);
    if ok {
        if let Ok(mut guard) = INCOMING_PENDING.lock() {
            guard.retain(|r| r.conn_id != conn_id);
        }
    }
    if let Some(tx) = INCOMING_TX.get() {
        let _ = tx.send(MsgSignal::RdIncoming);
    }
    ok
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPolicy {
    pub permanent_password_set: bool,
    pub verification_method: String,
    pub approve_mode: String,
    pub temporary_enabled: bool,
    pub click_accept_ready: bool,
    pub pending_incoming: Vec<i32>,
}

pub fn host_policy() -> HostPolicy {
    HostPolicy {
        permanent_password_set: embed::has_permanent_password(),
        verification_method: embed::verification_method_raw(),
        approve_mode: embed::approve_mode_raw(),
        temporary_enabled: embed::temporary_password_enabled(),
        click_accept_ready: embed::click_accept_ready(),
        pending_incoming: embed::pending_incoming(),
    }
}

pub fn set_permanent_password(password: &str) -> bool {
    embed::set_permanent_password(password)
}

pub fn set_verification_method(method: &str) -> Result<String, String> {
    let parsed = embed::VerificationMethod::parse(method)
        .ok_or_else(|| format!("验证方式无效：{method}"))?;
    Ok(embed::set_verification_method(parsed).as_option_value().to_owned())
}

pub fn set_approve_mode(mode: &str) -> Result<String, String> {
    let parsed = embed::ApproveMode::parse(mode)
        .ok_or_else(|| format!("允许方式无效：{mode}"))?;
    Ok(embed::set_approve_mode(parsed).as_option_value().to_owned())
}

/// 把局域网设备地址补上直连端口（与主工程 `qualify_peer_id` 同一逻辑，端口参数化以便同机互测）。
pub fn qualify_peer_id_with_port(peer: &str, port: i32) -> String {
    let peer = peer.trim();
    if peer.is_empty() {
        return String::new();
    }
    // 已经带端口（IPv4:port 或 [v6]:port）原样用
    if peer.rsplit(']').next().map_or(false, |rest| rest.starts_with(':')) {
        return peer.to_owned();
    }
    if peer.matches(':').count() == 1 {
        return peer.to_owned();
    }
    format!("{peer}:{port}")
}

pub fn qualify_peer_id(peer: &str) -> String {
    qualify_peer_id_with_port(peer, direct_port())
}

/* ───────────────────────────── 会话状态 ───────────────────────────── */

pub struct RdShared {
    session_id: Mutex<Option<embed::EmbedSessionID>>,
    connected: AtomicBool,
    closed: AtomicBool,
    frame_seq: AtomicU64,
    last_frame_signal_ms: AtomicU64,
    latest_frame: Mutex<Option<FrameBuffer>>,
    displays: Mutex<Vec<(i32, i32, i32, i32, i32)>>,
    last_message: Mutex<String>,
    needs_password: AtomicBool,
    needs_2fa: AtomicBool,
    waiting_accept: AtomicBool,
    change: SignalTx,
}

impl RdShared {
    fn new(change: SignalTx) -> Self {
        Self {
            session_id: Mutex::new(None),
            connected: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            frame_seq: AtomicU64::new(0),
            last_frame_signal_ms: AtomicU64::new(0),
            latest_frame: Mutex::new(None),
            displays: Mutex::new(Vec::new()),
            last_message: Mutex::new(String::new()),
            needs_password: AtomicBool::new(false),
            needs_2fa: AtomicBool::new(false),
            waiting_accept: AtomicBool::new(false),
            change,
        }
    }

    pub fn session_id_string(&self) -> String {
        self.session_id
            .lock()
            .ok()
            .and_then(|s| s.map(|id| id.to_string()))
            .unwrap_or_default()
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn frame_seq(&self) -> u64 {
        self.frame_seq.load(Ordering::SeqCst)
    }

    pub fn displays(&self) -> Vec<(i32, i32, i32, i32, i32)> {
        self.displays.lock().map(|d| d.clone()).unwrap_or_default()
    }

    pub fn last_message(&self) -> String {
        self.last_message.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn take_needs_password(&self) -> bool {
        self.needs_password.swap(false, Ordering::SeqCst)
    }

    pub fn take_needs_2fa(&self) -> bool {
        self.needs_2fa.swap(false, Ordering::SeqCst)
    }

    pub fn waiting_accept(&self) -> bool {
        self.waiting_accept.load(Ordering::SeqCst)
    }

    /// 有新画面时取出最新一帧（相同序号只取一次）。
    pub fn take_frame_if_new(&self, last_seq: u64) -> Option<(u64, FrameBuffer)> {
        let seq = self.frame_seq.load(Ordering::SeqCst);
        if seq == last_seq || seq == 0 {
            return None;
        }
        let frame = self.latest_frame.lock().ok().and_then(|slot| slot.clone());
        frame.map(|f| (seq, f))
    }

    fn notify(&self, signal: MsgSignal) {
        let _ = self.change.send(signal);
    }
}

struct RdSink {
    shared: Arc<RdShared>,
}

impl EmbedEventSink for RdSink {
    fn on_frame(&self, frame: FrameBuffer) {
        if let Ok(mut slot) = self.shared.latest_frame.lock() {
            *slot = Some(frame);
            self.shared.frame_seq.fetch_add(1, Ordering::SeqCst);
        }
        // 帧信号 30ms 节流：最新帧始终覆盖存储，UI 取最新一帧；避免引擎 60fps 风暴塞满通道
        let now = now_ms() as u64;
        let last = self.shared.last_frame_signal_ms.load(Ordering::SeqCst);
        if now.saturating_sub(last) >= 30 {
            self.shared.last_frame_signal_ms.store(now, Ordering::SeqCst);
            self.shared.notify(MsgSignal::RdFrame);
        }
    }

    fn on_connected(&self, _conn_type: embed::EmbedConnType) {
        self.shared.connected.store(true, Ordering::SeqCst);
        self.shared.closed.store(false, Ordering::SeqCst);
        self.shared.notify(MsgSignal::RdState);
    }

    fn on_closed(&self, session_id: embed::EmbedSessionID) {
        let matches = self
            .shared
            .session_id
            .lock()
            .ok()
            .and_then(|s| *s)
            .map(|cur| cur == session_id)
            .unwrap_or(true);
        if matches {
            self.shared.connected.store(false, Ordering::SeqCst);
            self.shared.closed.store(true, Ordering::SeqCst);
        }
        self.shared.notify(MsgSignal::RdState);
    }

    fn on_message(&self, level: &str, text: &str) {
        if level == "event" {
            return;
        }
        if let Ok(mut slot) = self.shared.last_message.lock() {
            *slot = text.to_string();
        }
        let lower = text.to_lowercase();
        if lower.contains("wait") && lower.contains("accept")
            || text.contains("等待接受")
            || lower.contains("accept your session")
        {
            self.shared.waiting_accept.store(true, Ordering::SeqCst);
        }
        if lower.contains("password") {
            self.shared.needs_password.store(true, Ordering::SeqCst);
        }
        if lower.contains("2fa") || lower.contains("two-factor") || lower.contains("verification code") {
            self.shared.needs_2fa.store(true, Ordering::SeqCst);
        }
        self.shared.notify(MsgSignal::RdState);
    }

    fn on_displays(&self, displays: Vec<(i32, i32, i32, i32, i32)>) {
        if let Ok(mut slot) = self.shared.displays.lock() {
            *slot = displays;
        }
        self.shared.notify(MsgSignal::RdState);
    }
}

/// 发起一次远控会话（client）。
pub fn start_session(
    change: SignalTx,
    peer_address: &str,
    password: &str,
) -> Result<Arc<RdShared>, String> {
    let qualified = qualify_peer_id(peer_address);
    if qualified.is_empty() {
        return Err("对端地址为空".to_string());
    }
    let shared = Arc::new(RdShared::new(change));
    let sink = Arc::new(RdSink { shared: shared.clone() });
    let options = SessionOptions {
        peer_id: qualified.clone(),
        password: password.to_string(),
        ..Default::default()
    };
    match embed::start_session(options, sink, embed::EmbedConnType::DEFAULT_CONN) {
        Ok(session_id) => {
            if let Ok(mut slot) = shared.session_id.lock() {
                *slot = Some(session_id);
            }
            // 默认最高画质（与主工程一致：balanced 在 1080p 下偏糊）
            let _ = embed::set_image_quality(session_id, embed::ImageQualityTier::Best);
            Ok(shared)
        }
        Err(e) => Err(e.to_string()),
    }
}

pub fn close_session(shared: &RdShared) {
    if let Ok(mut slot) = shared.session_id.lock() {
        if let Some(id) = slot.take() {
            embed::close_session(id);
        }
    }
    shared.connected.store(false, Ordering::SeqCst);
    shared.closed.store(true, Ordering::SeqCst);
    shared.notify(MsgSignal::RdState);
}

pub fn login(shared: &RdShared, password: &str) {
    let id = shared.session_id.lock().ok().and_then(|s| *s);
    if let Some(id) = id {
        embed::login(id, password, false);
        shared.needs_password.store(false, Ordering::SeqCst);
        shared.notify(MsgSignal::RdState);
    }
}

pub fn send_2fa(shared: &RdShared, code: &str) {
    let id = shared.session_id.lock().ok().and_then(|s| *s);
    if let Some(id) = id {
        embed::send_2fa(id, code, false);
        shared.needs_2fa.store(false, Ordering::SeqCst);
        shared.notify(MsgSignal::RdState);
    }
}

pub fn switch_display(shared: &RdShared, display: i32) {
    let id = shared.session_id.lock().ok().and_then(|s| *s);
    if let Some(id) = id {
        embed::switch_display(id, display);
    }
}

pub fn set_image_quality(shared: &RdShared, tier: &str) -> Result<String, String> {
    let id = shared.session_id.lock().ok().and_then(|s| *s).ok_or_else(|| "会话不存在".to_string())?;
    let parsed = embed::ImageQualityTier::parse(tier)
        .ok_or_else(|| format!("画质档位无效：{tier}"))?;
    let applied = embed::set_image_quality(id, parsed).map_err(|e| e.to_string())?;
    Ok(applied.as_str())
}

pub fn send_key(
    shared: &RdShared,
    name: &str,
    down: bool,
    press: bool,
    alt: bool,
    ctrl: bool,
    shift: bool,
    command: bool,
) {
    let id = shared.session_id.lock().ok().and_then(|s| *s);
    if let Some(id) = id {
        embed::send_key(id, name, down, press, alt, ctrl, shift, command);
    }
}

pub fn send_text(shared: &RdShared, value: &str) {
    let id = shared.session_id.lock().ok().and_then(|s| *s);
    if let Some(id) = id {
        embed::send_text(id, value);
    }
}

pub fn send_mouse(shared: &RdShared, input: MouseInput) {
    let id = shared.session_id.lock().ok().and_then(|s| *s);
    if let Some(id) = id {
        embed::send_mouse(id, input);
    }
}

pub fn mouse_move(shared: &RdShared, x: i32, y: i32) {
    send_mouse(shared, MouseInput::moved_to(x, y));
}

pub fn mouse_button(shared: &RdShared, button: MouseButton, down: bool, x: i32, y: i32) {
    send_mouse(shared, MouseInput { x, y, ..MouseInput::button(button, down) });
}

pub fn mouse_wheel(shared: &RdShared, dx: i32, dy: i32) {
    send_mouse(shared, MouseInput::scrolled(dx, dy));
}

/* ───────────────────────────── 键盘映射（GPUI keystroke → RustDesk VK_*） ───────────────────────────── */

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// 直接走文本通道（可打印字符，中文/大小写/布局可靠）
    Text(String),
    /// 走物理键名 + 修饰位（控制键 / 组合键）
    Key(String),
}

/// 将 GPUI 的 key 名映射为引擎认识的 `VK_*` 键名或需发送的文本。
///
/// 引擎键名表是 Windows 风格 `VK_A` / `VK_RETURN` / `VK_UP`（不是浏览器 `KeyA`）；
/// 无 Ctrl/Alt/Cmd 时可打印字符走 `send_text`，有修饰键时字母/数字/标点发键名。
pub fn map_gpui_key(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    shift: bool,
    alt: bool,
    platform: bool,
) -> Option<KeyAction> {
    let lower = key.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "shift" | "control" | "ctrl" | "alt" | "option" | "cmd" | "command" | "super" | "win" | "fn" | "capslock" | "meta"
    ) {
        return None;
    }
    let control = match lower.as_str() {
        "enter" | "return" => Some("VK_RETURN"),
        "escape" | "esc" => Some("VK_ESCAPE"),
        "tab" => Some("VK_TAB"),
        "backspace" => Some("VK_BACK"),
        "delete" | "del" => Some("VK_DELETE"),
        "home" => Some("VK_HOME"),
        "end" => Some("VK_END"),
        "pageup" => Some("VK_PRIOR"),
        "pagedown" => Some("VK_NEXT"),
        "up" | "arrowup" => Some("VK_UP"),
        "down" | "arrowdown" => Some("VK_DOWN"),
        "left" | "arrowleft" => Some("VK_LEFT"),
        "right" | "arrowright" => Some("VK_RIGHT"),
        "insert" => Some("VK_INSERT"),
        "f1" => Some("VK_F1"),
        "f2" => Some("VK_F2"),
        "f3" => Some("VK_F3"),
        "f4" => Some("VK_F4"),
        "f5" => Some("VK_F5"),
        "f6" => Some("VK_F6"),
        "f7" => Some("VK_F7"),
        "f8" => Some("VK_F8"),
        "f9" => Some("VK_F9"),
        "f10" => Some("VK_F10"),
        "f11" => Some("VK_F11"),
        "f12" => Some("VK_F12"),
        _ => None,
    };
    if let Some(name) = control {
        return Some(KeyAction::Key(name.to_string()));
    }

    let has_modifier = ctrl || alt || platform;
    if !has_modifier {
        if let Some(ch) = key_char {
            if !ch.is_empty() && !ch.chars().any(|c| c == '\n' || c == '\r' || c == '\t') {
                return Some(KeyAction::Text(ch.to_string()));
            }
        }
        if lower.chars().count() == 1 {
            return Some(KeyAction::Text(lower));
        }
        return None;
    }

    // 有修饰键：字母/数字/标点必须发键名（组合键对端认物理键 + 修饰位）
    if lower.len() == 1 {
        let ch = lower.chars().next().unwrap();
        if ch.is_ascii_alphabetic() {
            return Some(KeyAction::Key(format!("VK_{}", ch.to_ascii_uppercase())));
        }
        if ch.is_ascii_digit() {
            return Some(KeyAction::Key(format!("VK_{ch}")));
        }
        let punct = match ch {
            '-' => Some("VK_MINUS"),
            '=' => Some("VK_PLUS"),
            ',' => Some("VK_COMMA"),
            '/' => Some("VK_SLASH"),
            ';' => Some("VK_SEMICOLON"),
            '\'' => Some("VK_QUOTE"),
            '[' => Some("VK_LBRACKET"),
            ']' => Some("VK_RBRACKET"),
            '\\' => Some("VK_BACKSLASH"),
            ' ' => Some("VK_SPACE"),
            _ => None,
        };
        if let Some(name) = punct {
            return Some(KeyAction::Key(name.to_string()));
        }
    }
    if lower == "space" {
        return Some(KeyAction::Key("VK_SPACE".to_string()));
    }
    let _ = shift;
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualify_peer_id_appends_direct_port_only_when_missing() {
        assert_eq!(qualify_peer_id_with_port("192.168.1.5", 29116), "192.168.1.5:29116");
        assert_eq!(qualify_peer_id_with_port(" 10.0.0.2 ", 29120), "10.0.0.2:29120");
        assert_eq!(qualify_peer_id_with_port("192.168.1.5:21118", 29116), "192.168.1.5:21118");
        assert_eq!(qualify_peer_id_with_port("[fe80::1]:29116", 29116), "[fe80::1]:29116");
        assert_eq!(qualify_peer_id_with_port("", 29116), "");
    }

    #[test]
    fn gpui_key_mapping_matches_rustdesk_vk_names() {
        assert_eq!(
            map_gpui_key("enter", None, false, false, false, false),
            Some(KeyAction::Key("VK_RETURN".into()))
        );
        assert_eq!(
            map_gpui_key("up", None, false, false, false, false),
            Some(KeyAction::Key("VK_UP".into()))
        );
        assert_eq!(
            map_gpui_key("f5", None, false, false, false, false),
            Some(KeyAction::Key("VK_F5".into()))
        );
        // 无修饰键可打印字符走文本通道
        assert_eq!(
            map_gpui_key("a", Some("a"), false, false, false, false),
            Some(KeyAction::Text("a".into()))
        );
        // Ctrl+C 走键名
        assert_eq!(
            map_gpui_key("c", None, true, false, false, false),
            Some(KeyAction::Key("VK_C".into()))
        );
        // Ctrl+5 走键名
        assert_eq!(
            map_gpui_key("5", None, true, false, false, false),
            Some(KeyAction::Key("VK_5".into()))
        );
        // 修饰键本身不发
        assert_eq!(map_gpui_key("shift", None, false, true, false, false), None);
    }

    #[test]
    fn frame_take_is_one_shot_per_sequence() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let shared = RdShared::new(tx);
        assert!(shared.take_frame_if_new(0).is_none());
        if let Ok(mut slot) = shared.latest_frame.lock() {
            *slot = Some(FrameBuffer { display: 0, width: 2, height: 2, rgba: vec![0; 16] });
        }
        shared.frame_seq.fetch_add(1, Ordering::SeqCst);
        let (seq, frame) = shared.take_frame_if_new(0).expect("new frame");
        assert_eq!(seq, 1);
        assert_eq!((frame.width, frame.height), (2, 2));
        // 同序号不会再返回，避免 UI 重复拷贝 8MB 帧
        assert!(shared.take_frame_if_new(seq).is_none());
    }

    /// 本机真实出帧验证：启动被控端 → 本机直连 → 等帧。
    ///
    /// 因会绑定固定端口并依赖 DISPLAY，默认 ignored；手动运行：
    /// `env -u WAYLAND_DISPLAY DISPLAY=:0 XDG_CONFIG_HOME=/tmp/msg-rd-xdg/config \
    ///   XDG_DATA_HOME=/tmp/msg-rd-xdg/data XDG_CACHE_HOME=/tmp/msg-rd-xdg/cache \
    ///   SUPERTOOL_LITE_RD_DIRECT_PORT=29316 cargo test -p desktop-gpui --offline \
    ///   rustdesk_local_session_emits_real_frame -- --ignored --nocapture`
    #[test]
    #[ignore = "需要 DISPLAY 与固定直连端口（29316）"]
    fn rustdesk_local_session_emits_real_frame() {
        // SAFETY: 仅在本测试开头、任何引擎线程启动前设置进程环境变量。
        unsafe {
            std::env::set_var("SUPERTOOL_LITE_RD_NO_SERVER", "1");
            if std::env::var("SUPERTOOL_LITE_RD_DIRECT_PORT").is_err() {
                std::env::set_var("SUPERTOOL_LITE_RD_DIRECT_PORT", "29316");
            }
        }
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        ensure_engine(tx.clone()).expect("engine init");
        start_host_server().expect("start host server");
        let mut info = server_info();
        for _ in 0..100 {
            info = server_info();
            if info.listening {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!(
            "server listening={} port={} ipc_ok={} ipc_error={:?} temp_pw_len={} verification={:?} approve={:?}",
            info.listening,
            info.direct_port,
            info.ipc_ok,
            info.ipc_error,
            info.temporary_password.len(),
            info.verification_method,
            info.approve_mode
        );
        assert!(info.listening, "direct listener should come up on port {}", direct_port());
        assert!(!info.temporary_password.is_empty(), "temporary password should be available");
        let (sig_tx, _sig_rx) = tokio::sync::mpsc::unbounded_channel();
        let peer = format!("127.0.0.1:{}", info.direct_port);
        let shared = start_session(sig_tx.clone(), &peer, &info.temporary_password)
            .unwrap_or_else(|e| panic!("start_session failed: {e}"));
        let mut got: Option<FrameBuffer> = None;
        let mut answered = Vec::new();
        for attempt in 0..300 {
            for req in pending_incoming_requests() {
                if !answered.contains(&req.conn_id) {
                    answered.push(req.conn_id);
                    let ok = answer_incoming(req.conn_id, true);
                    println!("incoming conn_id={} peer={} name={} answered={}", req.conn_id, req.peer_id, req.name, ok);
                }
            }
            if let Some((seq, frame)) = shared.take_frame_if_new(0) {
                println!(
                    "FRAME seq={} display={} {}x{} bytes={} first8={:?}",
                    seq,
                    frame.display,
                    frame.width,
                    frame.height,
                    frame.rgba.len(),
                    &frame.rgba[..frame.rgba.len().min(8)]
                );
                got = Some(frame);
                break;
            }
            if attempt % 20 == 0 {
                println!(
                    "waiting attempt={} connected={} closed={} displays={:?} last_msg={:?}",
                    attempt,
                    shared.is_connected(),
                    shared.is_closed(),
                    shared.displays(),
                    shared.last_message()
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        drop(sig_tx);
        let frame = got.unwrap_or_else(|| {
            panic!(
                "no frame within 30s: connected={} closed={} displays={:?} last_msg={:?}",
                shared.is_connected(),
                shared.is_closed(),
                shared.displays(),
                shared.last_message()
            )
        });
        assert!(frame.width > 0 && frame.height > 0, "frame dimensions should be positive");
        assert_eq!(
            frame.rgba.len(),
            frame.width * frame.height * 4,
            "BGRA payload should be tightly packed"
        );
        let nonzero = frame.rgba.iter().filter(|b| **b != 0).count();
        let colored_pixels = frame
            .rgba
            .chunks_exact(4)
            .filter(|px| px[0] != 0 || px[1] != 0 || px[2] != 0)
            .count();
        println!(
            "frame nonzero_bytes={nonzero} colored_pixels={colored_pixels}/{} sample_bgra={:?}",
            frame.width * frame.height,
            &frame.rgba[..4.min(frame.rgba.len())]
        );
        assert!(nonzero > 0, "captured screen frame should not be all-zero");
        assert!(
            colored_pixels > 1_000,
            "captured screen frame should contain real desktop pixels (e.g. visible window), not an all-black image"
        );
        // close_session 可能等待远端收尾而阻塞，放后台线程避免测试被挂住
        std::thread::spawn(move || close_session(&shared));
    }

    /// 被控端「仅点击确认」模式下，接受 / 拒绝两条入站链路真实生效（需 DISPLAY + 独立端口）。
    #[test]
    #[ignore = "需要 DISPLAY 与固定直连端口（29416）"]
    fn rustdesk_click_accept_and_reject_flow() {
        // SAFETY: 仅在本测试开头、任何引擎线程启动前设置进程环境变量。
        unsafe {
            std::env::set_var("SUPERTOOL_LITE_RD_NO_SERVER", "1");
            if std::env::var("SUPERTOOL_LITE_RD_DIRECT_PORT").is_err() {
                std::env::set_var("SUPERTOOL_LITE_RD_DIRECT_PORT", "29416");
            }
        }
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        ensure_engine(tx.clone()).expect("engine init");
        let mode = set_approve_mode("click").expect("set approve mode click");
        assert_eq!(mode, "click");
        start_host_server().expect("start host server");
        let mut info = server_info();
        for _ in 0..100 {
            info = server_info();
            if info.listening {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(info.listening, "direct listener should come up on port {}", direct_port());
        let policy = host_policy();
        println!(
            "click mode info: approve={:?} policy_approve={:?} click_accept_ready={}",
            info.approve_mode, policy.approve_mode, policy.click_accept_ready
        );
        assert_eq!(policy.approve_mode, "click");
        assert!(policy.click_accept_ready, "click confirm channel must be ready (connection manager)");
        let peer = format!("127.0.0.1:{}", info.direct_port);

        // 1) 拒绝链路：客户端无密码连入 → 出现待确认 → 拒绝 → 不应连接
        let (tx1, _rx1) = tokio::sync::mpsc::unbounded_channel();
        let shared1 = start_session(tx1, &peer, "").unwrap_or_else(|e| panic!("session1 start failed: {e}"));
        let mut req_id_1 = None;
        for _ in 0..100 {
            for req in pending_incoming_requests() {
                if !req.authorized {
                    req_id_1 = Some(req.conn_id);
                    break;
                }
            }
            if req_id_1.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let req_id_1 = req_id_1.expect("click mode should queue an incoming request (reject case)");
        println!("reject case pending conn_id={req_id_1}");
        assert!(answer_incoming(req_id_1, false), "reject answer should be delivered");
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(!shared1.is_connected(), "rejected session must not connect");
        println!("reject case closed={} last_msg={:?}", shared1.is_closed(), shared1.last_message());
        std::thread::spawn(move || close_session(&shared1));

        // 2) 接受链路：客户端无密码连入 → 出现待确认 → 接受 → 连接成功
        let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
        let shared2 = start_session(tx2, &peer, "").unwrap_or_else(|e| panic!("session2 start failed: {e}"));
        let mut req_id_2 = None;
        for _ in 0..100 {
            for req in pending_incoming_requests() {
                if !req.authorized {
                    req_id_2 = Some(req.conn_id);
                    break;
                }
            }
            if req_id_2.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let req_id_2 = req_id_2.expect("click mode should queue an incoming request (accept case)");
        println!("accept case pending conn_id={req_id_2}");
        assert!(answer_incoming(req_id_2, true), "accept answer should be delivered");
        let mut connected = false;
        for _ in 0..150 {
            if shared2.is_connected() {
                connected = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!(
            "accept case connected={} closed={} last_msg={:?}",
            connected, shared2.is_closed(), shared2.last_message()
        );
        assert!(connected, "accepted session should connect: last_msg={:?}", shared2.last_message());
        std::thread::spawn(move || close_session(&shared2));
    }
    /// 密码错误后，重建新会话再输入正确密码应能连上（UI 提交会调用 start_session 重建，不再复用旧会话）。
    #[test]
    #[ignore = "需要 DISPLAY 与固定直连端口（29417）"]
    fn rustdesk_wrong_password_then_fresh_session_succeeds() {
        unsafe {
            std::env::set_var("SUPERTOOL_LITE_RD_NO_SERVER", "1");
            if std::env::var("SUPERTOOL_LITE_RD_DIRECT_PORT").is_err() {
                std::env::set_var("SUPERTOOL_LITE_RD_DIRECT_PORT", "29417");
            }
        }
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        ensure_engine(tx.clone()).expect("engine init");
        assert!(set_permanent_password("retry-ok-1234"), "set permanent password");
        set_approve_mode("password").expect("set approve mode password");
        let _ = set_verification_method("use-both-passwords");
        start_host_server().expect("start host server");
        let mut info = server_info();
        for _ in 0..100 {
            info = server_info();
            if info.listening { break; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(info.listening, "listener should be up on {}", direct_port());
        let peer = format!("127.0.0.1:{}", info.direct_port);

        // 错误密码：应被拒绝（不应 connected）
        let (tx1, _rx1) = tokio::sync::mpsc::unbounded_channel();
        let shared1 = start_session(tx1, &peer, "wrong-password-xyz")
            .unwrap_or_else(|e| panic!("wrong-password session start failed: {e}"));
        let mut rejected = false;
        let mut seen_msg = String::new();
        for _ in 0..80 {
            let msg = shared1.last_message();
            let lower = msg.to_ascii_lowercase();
            if lower.contains("wrong password")
                || lower.contains("password incorrect")
                || lower.contains("reset by the peer")
                || lower.contains("invalid password")
            {
                rejected = true;
                seen_msg = msg;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!shared1.is_connected(), "wrong password must not connect");
        println!(
            "wrong-password session rejected={} closed={} last_msg={:?}",
            rejected,
            shared1.is_closed(),
            shared1.last_message()
        );
        // 即使判据没精确命中，也要求未连接；UI 通过 last_message/needs_password 重弹密码框
        assert!(
            rejected || !shared1.last_message().is_empty(),
            "wrong password should surface an auth failure message"
        );
        std::thread::spawn(move || close_session(&shared1));
        std::thread::sleep(std::time::Duration::from_millis(200));

        // 重建新会话 + 正确密码：应连接成功
        let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
        let shared2 = start_session(tx2, &peer, "retry-ok-1234")
            .unwrap_or_else(|e| panic!("retry session start failed: {e}"));
        let mut connected = false;
        for _ in 0..150 {
            if shared2.is_connected() {
                connected = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!(
            "retry fresh session connected={} closed={} last_msg={:?}",
            connected,
            shared2.is_closed(),
            shared2.last_message()
        );
        assert!(
            connected,
            "fresh session with correct password should connect; last_msg={:?} seen={:?}",
            shared2.last_message(),
            seen_msg
        );
        // 仅密码模式：错误密码重试产生的 CM 通道不能被当成「待确认的入站」请求展示
        let policy = host_policy();
        let pending = pending_incoming_requests();
        println!(
            "password mode approve={:?} pending_count={}",
            policy.approve_mode,
            pending.len()
        );
        assert_eq!(policy.approve_mode, "password");
        assert!(
            pending.is_empty(),
            "password mode must expose zero click-confirm requests, got {:?}",
            pending.iter().map(|r| r.conn_id).collect::<Vec<_>>()
        );
        std::thread::spawn(move || close_session(&shared2));
    }

}
