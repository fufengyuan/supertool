//! RustDesk 远控引擎的命令桥接层。
//!
//! 引擎实现在 `librustdesk::tauri_embed`（独立 workspace crate，位于
//! `third_party/rustdesk`），本文件只做 Tauri IPC 胶水：参数 DTO 映射、帧通道、
//! 事件转发。**不含业务逻辑**，与 `lanchat_bridge.rs` 同一范式。
//!
//! # 帧数据格式（前端必须遵守）
//!
//! 帧走 `tauri::ipc::Channel<InvokeResponseBody>`，payload 是裸字节，不走 JSON：
//!
//! ```text
//! [display: u32 LE][width: u32 LE][height: u32 LE][rgba: width*height*4 bytes]
//! ```
//!
//! 两个必须知道的约定（来自 `examples/README.md` 的「已知断言」）：
//!
//! 1. **字节序是 BGRA，不是 RGBA**。引擎在 macOS 非 flutter 分支产出
//!    `ImageFormat::ARGB`，而 libyuv 的 `ARGB` 指内存里 B,G,R,A（fourcc 命名，
//!    见 `libs/scrap/src/common/convert.rs:73-74` 与 `libs/scrap/src/quartz/ffi.rs:111`）。
//!    前端按 RGBA 直接 `putImageData` 会红蓝互换，必须交换 R 与 B。
//! 2. **行是紧凑的（align == 1）**。`use_texture_render()` 在 macOS 要求
//!    `feature = "flutter"`，tauri-embed 下恒为 false，所以没有行尾 padding。
//!    将来若启用纹理渲染，这里必须改成按 `get_bytes_per_row` 逐行拷贝。
//!
//! 帧节流：引擎每解码一帧就回调一次（1080p 约 8.3MB），若每帧都投递会积压。
//! 这里用「最新帧覆盖 + 约 30fps 发送」的方式：`on_frame` 只更新一个 `Option`，
//! 独立的定时任务取走并发送，中间来不及发的帧直接丢弃。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use librustdesk::tauri_embed::{
    self as embed, EmbedConnType as ConnType, EmbedSessionID as SessionID, EmbedEventSink,
    FrameBuffer, MouseButton, MouseInput, SessionOptions,
};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter};

/// 局域网直连端口，由引擎侧固定（`tauri_embed::EMBED_DIRECT_PORT`）。
///
/// 不能沿用 RustDesk 默认的 21118：引擎的 `listen_any` 对 unix 开了 `SO_REUSEPORT`
/// （`libs/hbb_common/src/tcp.rs:280-292`），同一台机器上若装了正版 RustDesk，
/// 两个进程能同时 LISTEN 同一端口，内核按连接做负载均衡——远控连接会随机落到
/// 正版那边，表现为「偶发连不上」。
const DIRECT_PORT: i32 = embed::EMBED_DIRECT_PORT;

/// 帧头长度：display + width + height，各 4 字节 LE。
const FRAME_HEADER_LEN: usize = 12;

/// 帧发送目标间隔（约 30fps）。
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

// ---------------------------------------------------------------------------------------------
// 初始化
// ---------------------------------------------------------------------------------------------

/// 应用名，决定配置目录、IPC socket、日志目录。
///
/// 必须与已安装的 RustDesk（默认 `APP_NAME = "RustDesk"`）不同，否则会共用
/// `~/Library/Preferences/com.carriez.RustDesk/` 与 `/tmp/RustDesk-<uid>/ipc`。
const APP_NAME: &str = "SuperToolRD";

/// 只设置 app name，不做 `global_init`。
///
/// 供 `main()` 的 `--check-hwcodec-config` 探测子进程复用：那里要先设 name 再
/// `global_init`，但不想连带 `start_server`。与 [`init_engine`] 共用同一常量，
/// 避免两处 app name 漂移导致子进程写到别的配置目录。
pub fn init_engine_app_name() {
    embed::set_app_name(APP_NAME);
}

/// 在 `setup` 里调用一次：设置独立 app name、初始化引擎、按需启动被控端。
///
/// 顺序有硬要求：`set_app_name` 必须先于 `global_init`，因为 app name 决定配置目录
/// 与 IPC socket 路径，两者都在初始化时解析并缓存。
///
/// **不会阻塞**：`start_server` 内部把 `crate::start_server`（`#[tokio::main]`）放到
/// 独立线程跑。若宿主不想开机即启被控端，传 `false`，由前端调 `rd_start_server`
/// 触发即可。
///
/// 直连端口由引擎侧固定（`tauri_embed::EMBED_DIRECT_PORT = 29116`），这里不再重复设置。
pub fn init_engine(start_server_now: bool) -> Result<(), String> {
    embed::set_app_name(APP_NAME);
    if !embed::global_init() {
        return Err("RustDesk 引擎 global_init 失败".to_owned());
    }
    if start_server_now {
        embed::start_server().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 把入站确认请求接到 Tauri 事件上（`rd:incoming` / `rd:incoming-resolved`）。
///
/// 必须单独传 `AppHandle`：`init_engine` 在 `setup` 里拿不到它，而这个回调是 UI 管道，
/// 不是引擎配置。重复调用安全（最后一次覆盖），方便热重载。
///
/// **事件丢失的可能**：回调是进程全局的裸 `Fn`，Tauri 的 `emit` 在窗口还没创建时会被丢弃。
/// 前端因此还要在挂载时拉一次 `rd_get_host_policy` 的 `pendingIncoming` 做补偿，
/// 这是有意的双保险，不是重复实现。
pub fn attach_incoming_events(app: AppHandle) {
    let app_for_request = app.clone();
    let app_for_resolved = app.clone();
    embed::set_incoming_hooks(
        Arc::new(move |req| {
            let _ = app_for_request.emit("rd:incoming", req);
        }),
        Arc::new(move |conn_id| {
            let _ = app_for_resolved.emit(
                "rd:incoming-resolved",
                serde_json::json!({ "connId": conn_id }),
            );
        }),
    );
}

// ---------------------------------------------------------------------------------------------
// 诊断
// ---------------------------------------------------------------------------------------------

/// 远控引擎运行状态，供前端诊断（端口、IPC、密码、屏幕录制权限）。
///
/// 直接返回引擎的 `ServerInfo`：字段由引擎侧定义（`app_name` / `direct_port` /
/// `direct_server` / `ipc_ok` / `ipc_error` / `ipc_path` / `listening` / `pid`、
/// `temporary_password` / `permanent_password_set` / `verification_method` / `approve_mode`，
/// 以及 `screen_capture_authorized` / `screen_capture_supported`），
/// 桥接层不重复造一份，避免两者漂移。
///
/// **轻量**：只读一次系统授权记录，不建抓屏器、不弹窗。真正抓一次由
/// `rd_probe_screen_capture` 负责，那是用户点「重新检测」时才走的路径。
pub type ServerInfo = embed::ServerInfo;

#[tauri::command]
pub async fn rd_get_server_info() -> Result<ServerInfo, String> {
    // Still not inline: `get_server_info` reads the config file, resolves the IPC socket path and
    // does a 200 ms TCP connect probe, none of which belong on the main thread that wry calls
    // commands from (`webView:startURLSchemeTask:`). It no longer builds a capturer, so it is fast,
    // but "fast" is not the same as "free" and this costs nothing to move off the main thread.
    tokio::task::spawn_blocking(embed::get_server_info)
        .await
        .map_err(|err| format!("引擎状态探测失败：{err}"))
}

/// 触发 macOS 的屏幕录制授权弹窗。**不返回任何状态。**
///
/// 刻意返回 `()`：引擎的 `is_can_screen_recording(true)` 返回的是**请求之前**的快照
/// （`src/platform/macos.mm:28-38`：先 `res = CGPreflightScreenCaptureAccess()`，再
/// `CGRequestScreenCaptureAccess()`，最后 `return res`），所以首次调用必为 false，哪怕用户
/// 随后点了「允许」。把它当结果用会让界面永远停在「申请失败」。
///
/// 调用方约定：调用后状态未知，一律把界面推去「请去系统设置打开，然后回来重新检测」，
/// 由 `rd_probe_screen_capture` 出结论。
///
/// 走 `spawn_blocking`：同步命令由 wry 在主线程调用，而这里会弹系统对话框。
#[tauri::command]
pub async fn rd_request_screen_permission() -> Result<(), String> {
    tokio::task::spawn_blocking(embed::request_screen_capture_access)
        .await
        .map_err(|err| format!("请求屏幕录制授权失败：{err}"))
}

/// 打开系统设置的「屏幕录制」面板。
///
/// 用 `x-apple.systempreferences` scheme 并带上 Privacy_ScreenCapture 锚点，macOS 13+ 直接
/// 落到该面板。`open` 返回非零即视为失败（不能静默成功，否则用户点了没反应又不知道原因）。
/// 实测无效 scheme 时 `open` 退出码为 1，所以失败分支确实可达。
///
/// 走 `spawn_blocking`：`Command::output()` 会 fork 并等待 `open` 退出，同步命令在主线程上会卡住 UI。
#[tauri::command]
pub async fn rd_open_screen_permission_settings() -> Result<(), String> {
    tokio::task::spawn_blocking(open_screen_permission_settings)
        .await
        .map_err(|err| format!("打开设置面板失败：{err}"))?
}

fn open_screen_permission_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        const PANE: &str =
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
        let output = std::process::Command::new("open")
            .arg(PANE)
            .output()
            .map_err(|e| format!("无法启动 open 命令：{e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "打开屏幕录制设置失败（exit {:?}）：{}",
                output.status.code(),
                stderr.trim()
            ));
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("屏幕录制权限只有 macOS 需要".to_owned())
    }
}

/// 真跑一次抓屏探测：建一次抓屏器，`ok=true` 表示流能启动。
///
/// 前端 `probeScreenCapturePermission()` 用的就是这个命令，是「重新检测」的入口。之所以
/// 独立于 `rd_get_server_info`：探测会真建 capturer、失败时要跑满 1.5 s 超时，不能挂在
/// 「进页面」这种每个用户都会做的动作上（否则健康机器也会先闪一条红）。
///
/// 纯转发引擎的 [`embed::probe_screen_capture`]，不含自己的逻辑。
#[tauri::command]
pub async fn rd_probe_screen_capture() -> Result<ScreenCaptureStatus, String> {
    tokio::task::spawn_blocking(embed::probe_screen_capture)
        .await
        .map_err(|err| format!("抓屏探测失败：{err}"))
}

/// 抓屏探测结果，字段由引擎定义（`authorized` / `ok` / `detail`，camelCase 序列化）。
pub type ScreenCaptureStatus = embed::ScreenCaptureStatus;

/// 手动启动被控端（`init_engine(false)` 时用，或 IPC 失败后重试）。
#[tauri::command]
pub fn rd_start_server() -> Result<(), String> {
    embed::start_server().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------------------------

fn parse_session_id(s: &str) -> Result<SessionID, String> {
    s.parse::<SessionID>()
        .map_err(|e| format!("sessionId 无效（应为 uuid）: {e}"))
}

/// 把局域网设备地址补上直连端口。
///
/// lanchat 的 `peer.address` 是裸 IP。引擎在 `src/client.rs:440-443` 判定裸 IP 后
/// 走 `check_port(peer, RELAY_PORT+1)`，即拼成 `ip:21118`——那会连到本机正版
/// RustDesk。显式带上端口即可：`is_ipv4_str` 的正则尾部是 `(:\d+)?`
/// （`libs/hbb_common/src/lib.rs:387-395`），`check_port` 见 host 含 `:` 就原样返回
/// （`socket_client.rs:16-28`）。
fn qualify_peer_id(peer: &str) -> String {
    let peer = peer.trim();
    if peer.is_empty() {
        return peer.to_owned();
    }
    // 已经带端口（IPv4:port 或 [v6]:port）就原样用。
    if peer.rsplit(']').next().map_or(false, |rest| rest.starts_with(':')) {
        return peer.to_owned();
    }
    if peer.matches(':').count() == 1 {
        return peer.to_owned();
    }
    format!("{peer}:{DIRECT_PORT}")
}

/// 帧发送端：只在有新帧时投递，且控制频率。
///
/// `latest` 由引擎线程写、发送任务读，`Option` 的「覆盖」语义天然实现丢旧保新。
struct FramePump {
    latest: Arc<Mutex<Option<FrameBuffer>>>,
    stop: Arc<AtomicBool>,
}

impl FramePump {
    fn new(channel: Channel<InvokeResponseBody>) -> Self {
        let latest: Arc<Mutex<Option<FrameBuffer>>> = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let pump = Self {
            latest: latest.clone(),
            stop: stop.clone(),
        };
        // 发送循环。
        //
        // 节拍用「睡到下一个截止时刻」而不是「睡固定 33ms」：
        // 原写法是 `sleep(33ms)` → 取帧 → 发送，于是**每一帧都额外多出最多 33ms 延迟**
        // （帧在 sleep 期间到达也要等这一觉睡完）。实测这是「鼠标动一下要等半拍」的来源。
        // 改成睡到 `next_tick` 之后，帧一到的最坏等待仍是一帧间隔，但不会累积漂移；
        // 同时 `on_frame` 是「覆盖」语义，睡过头的帧直接丢，不会排队补发。
        std::thread::spawn(move || {
            let mut next_tick = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                next_tick += FRAME_INTERVAL;
                let now = Instant::now();
                if next_tick > now {
                    std::thread::sleep(next_tick - now);
                } else {
                    // 落后了（宿主机被挂起、或被别的线程饿过）：不要连续 burst 补发，
                    // 直接对齐到当前时刻，避免「一次发十几帧」把前端和编码器一起压住。
                    next_tick = now;
                }
                let frame = { latest.lock().ok().and_then(|mut slot| slot.take()) };
                let Some(frame) = frame else { continue };
                let expected = frame.width * frame.height * 4;
                if frame.rgba.len() < expected {
                    log::error!(
                        "[RustDesk] 帧数据长度不足: {} < {} ({}x{})",
                        frame.rgba.len(),
                        expected,
                        frame.width,
                        frame.height
                    );
                    continue;
                }
                let mut buf = Vec::with_capacity(FRAME_HEADER_LEN + expected);
                buf.extend_from_slice(&(frame.display as u32).to_le_bytes());
                buf.extend_from_slice(&(frame.width as u32).to_le_bytes());
                buf.extend_from_slice(&(frame.height as u32).to_le_bytes());
                buf.extend_from_slice(&frame.rgba[..expected]);
                if let Err(e) = channel.send(InvokeResponseBody::Raw(buf)) {
                    // 前端关掉监听后发送会失败，是正常收尾路径，只记一次。
                    log::warn!("[RustDesk] 帧通道已关闭，停止发送: {e}");
                    break;
                }
            }
        });
        pump
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 桥接层的 sink：帧进 pump，元数据走 `app.emit`。
struct RdSink {
    /// 引擎在 `start_session` 返回前就会推 `on_displays`，那时 session id 还没拿到。
    /// 用共享单元格，标签为空也能把事件送到前端（前端按 sessionId 过滤，空标签的事件
    /// 只会在连接建立前出现）。
    session_id: Arc<Mutex<Option<SessionID>>>,
    app: AppHandle,
    frames: Arc<Mutex<Option<FrameBuffer>>>,
}

impl RdSink {
    fn label(&self) -> String {
        self.session_id
            .lock()
            .ok()
            .and_then(|slot| slot.map(|id| id.to_string()))
            .unwrap_or_default()
    }
}

impl EmbedEventSink for RdSink {
    fn on_frame(&self, frame: FrameBuffer) {
        // 首帧记一条：这是分辨「对端没出帧」和「帧到了但没送到前端」的唯一分界点。
        // 没有这条，用户看到「已连接，等待画面」时只能靠猜——实测就是这么卡的。
        static FIRST_FRAME_LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !FIRST_FRAME_LOGGED.swap(true, Ordering::Relaxed) {
            log::info!(
                "[RustDesk] 收到首帧 {}x{} ({} 字节)，链路已出图",
                frame.width,
                frame.height,
                frame.rgba.len()
            );
        }
        if let Ok(mut slot) = self.frames.lock() {
            *slot = Some(frame);
        }
    }

    fn on_connected(&self, conn_type: ConnType) {
        let _ = self.app.emit(
            "rd:connected",
            serde_json::json!({
                "sessionId": self.label(),
                "connType": conn_type as i32,
            }),
        );
    }

    fn on_closed(&self, session_id: SessionID) {
        let _ = self.app.emit(
            "rd:closed",
            serde_json::json!({ "sessionId": session_id.to_string() }),
        );
    }

    fn on_message(&self, level: &str, text: &str) {
        let _ = self.app.emit(
            "rd:message",
            serde_json::json!({
                "sessionId": self.label(),
                "level": level,
                "text": text,
            }),
        );
    }

    fn on_displays(&self, displays: Vec<(i32, i32, i32, i32, i32)>) {
        let list: Vec<_> = displays
            .iter()
            .map(|(id, x, y, w, h)| {
                serde_json::json!({ "id": id, "x": x, "y": y, "width": w, "height": h })
            })
            .collect();
        let _ = self.app.emit(
            "rd:displays",
            serde_json::json!({
                "sessionId": self.label(),
                "displays": list,
            }),
        );
    }

    fn on_privacy_mode_changed(&self) {
        let _ = self.app.emit(
            "rd:privacy-mode",
            serde_json::json!({ "sessionId": self.label() }),
        );
    }
}

/// 打开一个远控会话，帧从 `on_frame` 通道推给前端。
///
/// 返回 sessionId（uuid 字符串）。前端关闭窗口时必须调 `rd_close_session`。
#[tauri::command]
pub fn rd_start_session(
    app: AppHandle,
    peer_id: String,
    password: Option<String>,
    is_shared_password: Option<bool>,
    force_relay: Option<bool>,
    conn_type: Option<i32>,
    on_frame: Channel<InvokeResponseBody>,
) -> Result<String, String> {
    let qualified = qualify_peer_id(&peer_id);
    let pump = FramePump::new(on_frame.clone());

    // 引擎自己生成 session id，但 sink 的事件标签需要它。用会话句柄共享一个单元格：
    // start_session 返回后写入，之前的事件只会是 on_displays（连接前），标签留空即可。
    let label: Arc<Mutex<Option<SessionID>>> = Arc::new(Mutex::new(None));
    let sink = Arc::new(RdSink {
        session_id: label.clone(),
        app: app.clone(),
        frames: pump.latest.clone(),
    });

    let options = SessionOptions {
        peer_id: qualified.clone(),
        password: password.unwrap_or_default(),
        is_shared_password: is_shared_password.unwrap_or(false),
        force_relay: force_relay.unwrap_or(false),
        ..Default::default()
    };

    // ConnType 描述的是「什么用途的连接」（远程桌面 / 文件传输 / 终端…），不是
    // 「直连还是中转」。中转与否由 SessionOptions::force_relay 决定。远程控制固定
    // 用 DEFAULT_CONN。见 libs/hbb_common/protos/rendezvous.proto:20-27。
    let ct = match conn_type.unwrap_or(0) {
        0 => ConnType::DEFAULT_CONN,
        other => return Err(format!("connType 无效: {other}（远程控制固定为 0）")),
    };

    match embed::start_session(options, sink, ct) {
        Ok(session_id) => {
            if let Ok(mut slot) = label.lock() {
                *slot = Some(session_id);
            }
            log::info!("[RustDesk] 会话已建立 {session_id} → {qualified}");
            if let Ok(mut pumps) = PUMPS.lock() {
                pumps.push((session_id, pump));
            }
            Ok(session_id.to_string())
        }
        Err(e) => {
            pump.stop();
            Err(e.to_string())
        }
    }
}

/// 活跃的帧发送循环。键是引擎返回的 `SessionID`。
static PUMPS: Mutex<Vec<(SessionID, FramePump)>> = Mutex::new(Vec::new());

#[tauri::command]
pub fn rd_close_session(session_id: String) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::close_session(id);
    if let Ok(mut pumps) = PUMPS.lock() {
        if let Some(pos) = pumps.iter().position(|(sid, _)| *sid == id) {
            let (_, pump) = pumps.remove(pos);
            pump.stop();
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// 输入
// ---------------------------------------------------------------------------------------------

#[tauri::command]
pub fn rd_send_key(
    session_id: String,
    name: String,
    down: bool,
    press: bool,
    alt: Option<bool>,
    ctrl: Option<bool>,
    shift: Option<bool>,
    command: Option<bool>,
) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::send_key(
        id,
        &name,
        down,
        press,
        alt.unwrap_or(false),
        ctrl.unwrap_or(false),
        shift.unwrap_or(false),
        command.unwrap_or(false),
    );
    Ok(())
}

#[tauri::command]
pub fn rd_send_text(session_id: String, value: String) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::send_text(id, &value);
    Ok(())
}

#[tauri::command]
pub fn rd_send_mouse(
    session_id: String,
    action: String,
    x: i32,
    y: i32,
    button: Option<String>,
) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    let input = match action.as_str() {
        "move" => MouseInput::moved_to(x, y),
        "down" => MouseInput::button(parse_button(button.as_deref())?, true),
        "up" => MouseInput::button(parse_button(button.as_deref())?, false),
        "wheel" => MouseInput::scrolled(x, y),
        other => return Err(format!("action 无效: {other}（可用 move/down/up/wheel）")),
    };
    // 按键事件也要带当前指针位置，否则对端会把指针挪到 (0,0)。
    let input = match action.as_str() {
        "move" | "wheel" => input,
        _ => MouseInput { x, y, ..input },
    };
    embed::send_mouse(id, input);
    Ok(())
}

fn parse_button(b: Option<&str>) -> Result<MouseButton, String> {
    match b.unwrap_or("left") {
        "left" => Ok(MouseButton::Left),
        "right" => Ok(MouseButton::Right),
        "wheel" | "middle" => Ok(MouseButton::Wheel),
        other => Err(format!("button 无效: {other}（可用 left/right/wheel）")),
    }
}

#[tauri::command]
pub fn rd_switch_display(session_id: String, display: i32) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::switch_display(id, display);
    Ok(())
}

#[tauri::command]
pub fn rd_login(session_id: String, password: String, remember: Option<bool>) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::login(id, &password, remember.unwrap_or(false));
    Ok(())
}

#[tauri::command]
pub fn rd_send_2fa(
    session_id: String,
    code: String,
    trust_this_device: Option<bool>,
) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::send_2fa(id, &code, trust_this_device.unwrap_or(false));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// 画质
// ---------------------------------------------------------------------------------------------

/// 切换画面画质档位，立即生效（不需要重连）。
///
/// `tier` 取值：`best` / `balanced` / `low` / `custom:<0..4095>`。
///
/// 为什么需要这个命令：引擎的 `PeerConfig::image_quality` 默认是 `balanced`，
/// 对应码率系数 `BR_BALANCED = 0.67`（`libs/scrap/src/common/codec.rs`）。1920×1080 下
/// 这个码率喂不满编码器，画面就是块的、糊的，而用户会误以为是分辨率被压了——实际抓屏
/// 一直是全分辨率（帧头写的就是 1920×1080）。
///
/// 返回切换后实际生效的档位字符串，供前端回填下拉框（避免前端自己猜引擎接受了什么）。
#[tauri::command]
pub fn rd_set_image_quality(session_id: String, tier: String) -> Result<String, String> {
    let id = parse_session_id(&session_id)?;
    let parsed = embed::ImageQualityTier::parse(&tier)
        .ok_or_else(|| format!("画质档位无效：{tier}（可用 best/balanced/low/custom:<n>）"))?;
    let applied = embed::set_image_quality(id, parsed).map_err(|e| e.to_string())?;
    log::info!("[RustDesk] 画质切换 {session_id} -> {}", applied.as_str());
    Ok(applied.as_str())
}

/// 读当前画质档位。
#[tauri::command]
pub fn rd_get_image_quality(session_id: String) -> Result<String, String> {
    let id = parse_session_id(&session_id)?;
    embed::get_image_quality(id).ok_or_else(|| format!("会话不存在：{session_id}"))
}

/// 查询被控端隐私模式（本地黑屏）能力、授权与当前状态。
#[tauri::command]
pub fn rd_get_privacy_mode(session_id: String) -> Result<PrivacyModeInfo, String> {
    let id = parse_session_id(&session_id)?;
    embed::get_privacy_mode_status(id).map_err(|e| e.to_string())
}

/// 开关被控端隐私模式。连接断开时引擎会自动关闭并恢复显示。
#[tauri::command]
pub fn rd_set_privacy_mode(session_id: String, on: bool) -> Result<(), String> {
    let id = parse_session_id(&session_id)?;
    embed::set_privacy_mode(id, on).map_err(|e| e.to_string())?;
    log::info!("[RustDesk] 隐私模式请求 {session_id} -> {on}");
    Ok(())
}

pub type PrivacyModeInfo = embed::PrivacyModeStatus;

// ---------------------------------------------------------------------------------------------
// 被控端设置：永久密码 / 验证方式 / 允许方式
// ---------------------------------------------------------------------------------------------

/// 设置永久密码。传空字符串即清除。
///
/// 为什么这里是直接调 `Config` 而不是走 IPC：引擎的 server 跑在本进程内（见 `start_server`），
/// `Config::set_permanent_password` 写的是本进程的全局配置，下一次入站连接就会读到。
/// 引擎自带的 `ipc::set_permanent_password_with_ack` 是给「GUI 与独立守护进程分离」的场景用的，
/// 在嵌入宿主里没有那个守护进程，走它必然超时失败。
#[tauri::command]
pub async fn rd_set_permanent_password(password: String) -> Result<bool, String> {
    // `Config::set_permanent_password` 要算哈希并落盘，不能占着 wry 的主线程。
    tokio::task::spawn_blocking(move || embed::set_permanent_password(&password))
        .await
        .map_err(|err| format!("设置永久密码失败：{err}"))
}

/// 当前被控端凭据与授权策略，一次性给前端，避免多次往返。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPolicy {
    /// 已设置（可用）的永久密码。
    pub permanent_password_set: bool,
    /// `use-temporary-password` / `use-permanent-password` / `use-both-passwords`。
    pub verification_method: String,
    /// `password` / `click` / `both`。
    pub approve_mode: String,
    /// 一次性密码当前是否会被接受（仅用永久密码时为 false）。
    pub temporary_enabled: bool,
    /// 内建连接管理器是否就绪。`false` 时「仅点击确认」会让对端一直挂着。
    pub click_accept_ready: bool,
    /// 正在等待用户点确认的连接 id。
    pub pending_incoming: Vec<i32>,
}

#[tauri::command]
pub fn rd_get_host_policy() -> HostPolicy {
    HostPolicy {
        permanent_password_set: embed::has_permanent_password(),
        verification_method: embed::verification_method_raw(),
        approve_mode: embed::approve_mode_raw(),
        temporary_enabled: embed::temporary_password_enabled(),
        click_accept_ready: embed::click_accept_ready(),
        pending_incoming: embed::pending_incoming(),
    }
}

/// 设置"对端能用什么凭据"。返回生效值。
#[tauri::command]
pub fn rd_set_verification_method(method: String) -> Result<String, String> {
    let parsed = embed::VerificationMethod::parse(&method)
        .ok_or_else(|| format!("验证方式无效：{method}"))?;
    let applied = embed::set_verification_method(parsed);
    Ok(applied.as_option_value().to_owned())
}

/// 设置"入站连接怎么被接受"。返回生效值。
///
/// 选 `click` 前必须确认 `click_accept_ready` 为 true，否则对端会一直等到登录超时。
/// 前端应在这条命令返回后重新拉一次 `rd_get_host_policy` 显示当前状态。
#[tauri::command]
pub fn rd_set_approve_mode(mode: String) -> Result<String, String> {
    let parsed =
        embed::ApproveMode::parse(&mode).ok_or_else(|| format!("允许方式无效：{mode}"))?;
    let applied = embed::set_approve_mode(parsed);
    log::info!("[RustDesk] 允许方式 -> {}", applied.as_option_value());
    Ok(applied.as_option_value().to_owned())
}

/// 回答一个等待确认的入站连接。
///
/// 返回 false 表示该 id 已失效（对端放弃或已处理），前端应把那张卡片撤掉。
#[tauri::command]
pub fn rd_answer_incoming(conn_id: i32, accept: bool) -> bool {
    embed::answer_incoming(conn_id, accept)
}

// ---------------------------------------------------------------------------------------------
// 单元测试
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_ipv4_gets_the_embed_port() {
        assert_eq!(qualify_peer_id("192.168.1.5"), "192.168.1.5:29116");
        assert_eq!(qualify_peer_id(" 10.0.0.2 "), "10.0.0.2:29116");
    }

    #[test]
    fn explicit_port_is_kept() {
        // 正版 RustDesk 的 21118 不能被改写，否则测试和调试会连错机器。
        assert_eq!(qualify_peer_id("192.168.1.5:21118"), "192.168.1.5:21118");
        assert_eq!(qualify_peer_id("192.168.1.5:29116"), "192.168.1.5:29116");
    }

    #[test]
    fn ipv6_bracket_is_not_double_suffixed() {
        assert_eq!(qualify_peer_id("[fe80::1]:29116"), "[fe80::1]:29116");
    }

    #[test]
    fn empty_peer_stays_empty() {
        assert_eq!(qualify_peer_id(""), "");
    }
}
