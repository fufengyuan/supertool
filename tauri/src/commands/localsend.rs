//! LocalSend 协议的 Tauri 命令 + 网络运行时（UDP 发现 + HTTP 服务器）。
//!
//! ## 职责划分
//!
//! - **协议/会话逻辑**在 `supertool_core::logic::localsend`（纯逻辑，可单测）
//! - **网络 I/O** 在这里（需要 tokio runtime 与 AppHandle 发事件）
//!
//! ## 端口
//!
//! UDP 组播 224.0.0.167:53317 + HTTP 53317。若 53317 被占，HTTP 退到 53318
//! 并在宣告里带上实际端口（协议支持 `port` 字段，客户端会用它来连接）。

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use supertool_core::logic::localsend::{
    announcement_payload, is_self_announcement, parse_announcement, parse_request_head,
    route, HttpRequest, HttpResponse, LocalSendService, ReceivedFile,
};
use supertool_core::logic::localsend_protocol::{DeviceInfo, DEFAULT_PORT, MULTICAST_ADDR};
use supertool_core::logic::localsend_transport::{describe_send_failure, error_chain};
use tauri::{AppHandle, Emitter, Manager, State};

/// 全局状态。
pub struct LocalSendState {
    pub service: Arc<LocalSendService>,
    /// 运行时是否已启动
    pub started: Arc<Mutex<bool>>,
    /// 是否正在启动中（★ 并发互斥：页面自动启动 + 用户点按钮可能同时到达，
    /// 两者都能通过 started 检查，会各起一套 UDP/HTTP，多个 socket 抢同一批组播包）
    pub starting: Arc<Mutex<bool>>,
    /// 实际 HTTP 端口
    pub http_port: Arc<Mutex<u16>>,
    /// 本机指纹（区分自己）
    pub fingerprint: Arc<Mutex<String>>,
}

impl LocalSendState {
    pub fn new(receive_dir: PathBuf) -> Self {
        let fingerprint = suptool_fingerprint();
        Self {
            service: Arc::new(LocalSendService::new(
                default_alias(),
                fingerprint.clone(),
                receive_dir,
            )),
            started: Arc::new(Mutex::new(false)),
            starting: Arc::new(Mutex::new(false)),
            http_port: Arc::new(Mutex::new(0)),
            fingerprint: Arc::new(Mutex::new(fingerprint)),
        }
    }
}

fn default_alias() -> String {
    hostname().unwrap_or_else(|| "SuperTool".to_string())
}

fn hostname() -> Option<String> {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
}

/// 本机指纹：随机生成一次后持久化（协议只要求"能区分自己"）。
/// 本机 LocalSend 指纹 —— **必须跨重启稳定**。
///
/// ★ 2026-12-06 实修：原实现每次启动都用 `Uuid::new_v4()` 生成随机后缀，
///   导致每次启动指纹都变。按 LocalSend 协议规范，fingerprint 用于识别
///   「同一台设备」，随机化会带来两个后果：
///   ① 对端（包括标准 LocalSend 客户端）会把你当成**新设备**，
///      旧的传输记录、信任关系全部失效；
///   ② 自己也认不出自己 —— `is_self_announcement` 靠指纹比对过滤本机广播，
///      指纹变了就过滤不掉（虽然目前用固定值比对，但语义已经错了）。
///
///   正确做法：首次生成后**持久化到数据目录**，之后一直复用。
fn suptool_fingerprint() -> String {
    let dir = supertool_core::logic::data_dir::resolve_data_dir();
    let path = dir.join("localsend_fingerprint.txt");

    // 已有就复用（并 trim 掉可能的换行）
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim().to_string();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }

    // 首次生成：hostname + 随机后缀（一次性），随后落盘固定下来
    let mut s = String::new();
    if let Some(h) = hostname() {
        s.push_str(&h);
    }
    s.push('-');
    s.push_str(&uuid::Uuid::new_v4().simple().to_string()[..16]);

    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::warn!("[LocalSend] 创建数据目录失败（指纹将不持久化）: {}", e);
    } else if let Err(e) = std::fs::write(&path, &s) {
        log::warn!("[LocalSend] 写入指纹文件失败（指纹将不持久化）: {}", e);
    }
    s
}


/// 判断接收到的文件是否为"文本消息"（LocalSend 发文本时就传 text/plain 文件）。
///
/// 手机端 LocalSend 的「发送消息」实际是发一个 `message.txt` 的 text/plain 文件，
/// 内容就是用户输入的文本。这与"发文件"体验上完全不同，界面上必须区别对待：
/// 文本应当弹出可复制的对话框，而不是让用户去磁盘找 txt 文件。
pub fn is_text_message(file_name: &str, file_type: &str, size: u64) -> bool {
    // 文本类型 + 体积很小（真文件很少小于 64KB 还叫 text/plain）
    let ft = file_type.to_ascii_lowercase();
    let name_lower = file_name.to_ascii_lowercase();
    let textish = ft.starts_with("text/")
        || name_lower.ends_with(".txt")
        || name_lower.ends_with(".md")
        || ft.is_empty();
    textish && size <= 64 * 1024
}

/// 文本消息内容。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextMessage {
    pub id: String,
    pub content: String,
    pub sender_ip: String,
    pub received_at: u64,
    pub path: String,
}

/// 读取一条已接收记录，若为文本消息则返回内容（供前端弹窗展示）。
#[tauri::command]
pub fn localsend_read_text(state: State<'_, LocalSendState>, id: String) -> Result<TextMessage, String> {
    let files = state.service.received_files();
    let rec = files
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| format!("找不到记录: {}", id))?;
    let content = std::fs::read_to_string(&rec.path)
        .map_err(|e| format!("读取失败（可能不是文本）: {}", e))?;
    Ok(TextMessage {
        id: rec.id.clone(),
        content,
        sender_ip: rec.sender_ip.clone(),
        received_at: rec.received_at,
        path: rec.path.clone(),
    })
}

/// 用系统默认程序打开已接收的文件。
///
/// **为什么要走 Rust 而不是前端 `openPath`**：
/// Tauri 的 opener 插件有路径作用域白名单，未配置时 `openPath` 会报
/// `Not allowed to open path`（实测）。在 Rust 侧用系统 `open` 命令
/// 不受插件作用域限制，且路径来自我们自己的接收记录（可信）。
#[tauri::command]
pub fn localsend_open_file(state: State<'_, LocalSendState>, path: String) -> Result<(), String> {
    // 只允许打开"已接收目录"内的文件，防前端传入任意路径
    let root = state.service.receive_dir().to_path_buf();
    let target = std::path::PathBuf::from(&path);
    let canon_target = target
        .canonicalize()
        .map_err(|e| format!("路径无效: {}", e))?;
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("接收目录无效: {}", e))?;
    if !canon_target.starts_with(&canon_root) {
        return Err("拒绝访问：只能打开接收目录内的文件".to_string());
    }

    #[cfg(target_os = "macos")]
    let output = std::process::Command::new("open").arg(&canon_target).output();
    #[cfg(target_os = "windows")]
    let output = std::process::Command::new("explorer").arg(&canon_target).output();
    #[cfg(all(unix, not(target_os = "macos")))]
    let output = std::process::Command::new("xdg-open").arg(&canon_target).output();

    match output {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "打开失败: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("无法调用系统打开命令: {}", e)),
    }
}

/// 在文件管理器里显示已接收文件。
#[tauri::command]
pub fn localsend_reveal_file(state: State<'_, LocalSendState>, path: String) -> Result<(), String> {
    let root = state.service.receive_dir().to_path_buf();
    let target = std::path::PathBuf::from(&path);
    let Ok(canon_target) = target.canonicalize() else {
        return Err("路径无效".to_string());
    };
    let Ok(canon_root) = root.canonicalize() else {
        return Err("接收目录无效".to_string());
    };
    if !canon_target.starts_with(&canon_root) {
        return Err("拒绝访问：只能定位接收目录内的文件".to_string());
    }

    #[cfg(target_os = "macos")]
    let output = std::process::Command::new("open")
        .args(["-R"])
        .arg(&canon_target)
        .output();
    #[cfg(target_os = "windows")]
    let output = std::process::Command::new("explorer")
        .arg(format!("/select,{}", canon_target.display()))
        .output();
    #[cfg(all(unix, not(target_os = "macos")))]
    let output = std::process::Command::new("xdg-open")
        .arg(canon_target.parent().unwrap_or(&canon_target))
        .output();

    match output {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("定位失败: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("无法调用系统命令: {}", e)),
    }
}


/// 发送结果。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub success: bool,
    pub message: String,
}

/// 发送用的 HTTP 客户端（未设置整体超时，按请求各自设置）。
fn send_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        // ★ 局域网互传不能走代理：reqwest 默认读 HTTP(S)_PROXY / ALL_PROXY，
        //   这些变量指向本机 Clash/Surge 时请求会被丢进代理隧道，
        //   报错形态与「对方没开 App」一模一样（error sending request for url ...）。
        //   实测：同一个 URL 加 HTTPS_PROXY 立刻复现该错误。
        .no_proxy()
        // ★ 显式钉住 TLS 后端：workspace 里的 rustdesk 给同一个 reqwest 也开了
        //   native-tls，两个后端并存时用哪个不稳定（2026-12-05 那次就是栽在这）。
        .use_rustls_tls()
        // LocalSend 的 HTTPS 用**自签证书**（协议规范：fingerprint 就是证书哈希），
        // 因此必须关闭证书校验，否则必然报 certificate verify failed。
        // 注意：既然不校验证书，就**不能**把失败归因于「证书指纹变了」。
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_secs(5))
}

fn send_client() -> Result<reqwest::Client, String> {
    send_client_builder()
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", error_chain(&e)))
}

/// 发送前探测的结论。
///
/// 只有**确定**的两类结论会拦下发送，`Unknown` 一律放行：
/// 个别实现可能不认 `/info`（返 404 或直接复位），那种情况下真实发送仍可能成功，
/// 用探测去拦截反而会误伤。
enum ProbeOutcome {
    /// 对端应用层在回应，可以开始发
    Ready,
    /// TCP 都连不上 —— 对方设备/App 不在
    Unreachable(String),
    /// TCP 通，但应用层超时 —— 典型于手机端被系统挂起
    Unresponsive(String),
    /// TCP 通，`/info` 出错但不是超时（可能只是不认这个端点）
    Unknown(String),
}

/// 发送前的可达性探测：先 TCP 三次握手，再 `GET /api/localsend/v2/info`。
///
/// 为什么要先探一次：reqwest 的 `Display` 只有一句
/// `error sending request for url (...)`，把「连不上」和「连上了但对方不回应」
/// 糊成同一条，用户只能猜。分开探两段后可以给出确定结论：
///
/// - TCP 不通 → 对方 App 没开 / 不同网段 / 防火墙
/// - TCP 通但 HTTP 无响应（超时）→ 手机端 LocalSend 被系统挂起（锁屏/后台）
///
/// `/info` 是只读接口，返回任意 HTTP 状态都算「对端应用层活着」，不会建会话。
async fn probe_peer(ip: &str, port: u16, scheme: &str) -> ProbeOutcome {
    let tcp = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect((ip, port)),
    )
    .await;

    if !matches!(tcp, Ok(Ok(_))) {
        let cause = match tcp {
            Ok(Err(e)) => e.to_string(),
            Err(_) => "TCP 连接超时（5 秒）".to_string(),
            Ok(Ok(_)) => String::new(),
        };
        return ProbeOutcome::Unreachable(describe_send_failure(ip, port, scheme, false, false, &cause));
    }

    let client = match send_client() {
        Ok(c) => c,
        Err(e) => return ProbeOutcome::Unknown(e),
    };
    let url = format!("{}://{}:{}/api/localsend/v2/info", scheme, ip, port);
    match client.get(&url).timeout(Duration::from_secs(8)).send().await {
        Ok(_) => ProbeOutcome::Ready,
        Err(e) if e.is_timeout() => ProbeOutcome::Unresponsive(describe_send_failure(
            ip,
            port,
            scheme,
            true,
            true,
            &error_chain(&e),
        )),
        Err(e) => ProbeOutcome::Unknown(describe_send_failure(
            ip,
            port,
            scheme,
            true,
            false,
            &error_chain(&e),
        )),
    }
}

/// 向指定设备发送文件（我们作为 HTTP 客户端，对方是服务器）。
///
/// 流程与接收对称：
/// 1. `POST /api/localsend/v2/prepare-upload` 交元数据 → 对方返回 sessionId + token
/// 2. `POST /api/localsend/v2/upload?sessionId&fileId&token` 传二进制
///
/// 失败常见原因：对方拒绝了请求（403）、对方没在监听（连接失败）、
/// 端口不对（用宣告里带的 port）。
#[tauri::command]
pub async fn localsend_send_file(
    state: State<'_, LocalSendState>,
    ip: String,
    port: u16,
    // 对端协议：http 或 https（★ 新版 LocalSend 默认 https，写死 http 会连不上）
    protocol: Option<String>,
    paths: Vec<String>,
) -> Result<SendResult, String> {
    if paths.is_empty() {
        return Ok(SendResult {
            success: false,
            message: "没有选择文件".to_string(),
        });
    }

    // 组装元数据
    let mut files_json = serde_json::Map::new();
    let mut local_files: Vec<(String, String, Vec<u8>)> = Vec::new();
    for (idx, path) in paths.iter().enumerate() {
        let p = std::path::Path::new(path);
        let data = std::fs::read(p).map_err(|e| format!("读取 {} 失败: {}", path, e))?;
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("file{}", idx));
        let id = format!("f{}", idx);
        let mime = guess_mime(&name);
        files_json.insert(
            id.clone(),
            serde_json::json!({
                "id": id,
                "fileName": name,
                "size": data.len(),
                "fileType": mime,
            }),
        );
        local_files.push((id, name, data));
    }

    let dev = state.service.device_info();
    let body = serde_json::json!({
        "info": {
            "alias": dev.alias,
            "version": dev.version,
            "deviceModel": null,
            "deviceType": dev.device_type.map(|t| format!("{:?}", t).to_lowercase()),
            "fingerprint": dev.fingerprint,
            "port": dev.port,
            "protocol": "http",
        },
        "files": files_json,
    });

    let scheme = match protocol.as_deref() {
        Some("https") => "https",
        _ => "http",
    };
    let base = format!("{}://{}:{}", scheme, ip, port);
    log::info!("[LocalSend] 发送 {} 个文件到 {}（协议 {}）", paths.len(), base, scheme);

    // ★ 发送前先探一次：失败立刻给出可执行结论，而不是把 reqwest 的
    //   "error sending request" 原样丢给用户（历史上因此两次判错根因）。
    match probe_peer(&ip, port, scheme).await {
        ProbeOutcome::Ready => {}
        ProbeOutcome::Unreachable(reason) | ProbeOutcome::Unresponsive(reason) => {
            log::warn!("[LocalSend] 发送前探测失败 {}:{}（{}）: {}", ip, port, scheme, reason);
            return Err(reason);
        }
        ProbeOutcome::Unknown(reason) => {
            // 探测没定论（对方可能只是不认 /info），以真实请求的结果为准
            log::warn!("[LocalSend] /info 探测异常，继续尝试发送 {}:{}: {}", ip, port, reason);
        }
    }

    let client = send_client()?;

    // ① prepare-upload（20 秒足够：局域网一次往返；超时说明对端应用层没在处理）
    let started = std::time::Instant::now();
    let resp = client
        .post(format!("{}/api/localsend/v2/prepare-upload", base))
        .timeout(Duration::from_secs(20))
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            let reason = describe_send_failure(&ip, port, scheme, true, e.is_timeout(), &error_chain(&e));
            log::warn!(
                "[LocalSend] prepare-upload 失败（{} 秒）: {}",
                started.elapsed().as_secs(),
                reason
            );
            reason
        })?;

    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        return Ok(SendResult {
            success: false,
            message: "对方拒绝了这次传输（可能对方点了拒绝，或需要在手机上确认）".to_string(),
        });
    }
    // 409 = 对方有未完成的传输会话（LocalSend 协议规定同一时间只允许一个会话）。
    // 这是**手机端状态**，不是我们的 bug：需要在手机上把卡住的传输处理掉。
    if resp.status() == reqwest::StatusCode::CONFLICT {
        return Ok(SendResult {
            success: false,
            message: "对方有未完成的传输（HTTP 409）。请在手机上处理掉之前那个待确认/卡住的传输，然后再发一次。"
                .to_string(),
        });
    }
    if !resp.status().is_success() {
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Ok(SendResult {
            success: false,
            message: format!("对方返回错误 {}: {}", code, text.chars().take(200).collect::<String>()),
        });
    }

    let prep: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("解析对方响应失败: {}", e))?;
    let session_id = prep["sessionId"].as_str().unwrap_or("").to_string();
    if session_id.is_empty() {
        return Ok(SendResult {
            success: false,
            message: "对方未返回 sessionId".to_string(),
        });
    }

    // ② 逐个 upload
    let mut ok = 0usize;
    let mut failed: Vec<String> = Vec::new();
    for (id, name, data) in &local_files {
        let token = prep["files"][id].as_str().unwrap_or("");
        if token.is_empty() {
            failed.push(format!("{}（对方未授权）", name));
            continue;
        }
        let url = format!(
            "{}/api/localsend/v2/upload?sessionId={}&fileId={}&token={}",
            base, session_id, id, token
        );
        match client
            .post(&url)
            .header("Content-Type", "application/octet-stream")
            // ★ 单文件超时必须按「大文件」给：这里曾是 30 秒整体超时，
            //   2GB 的文件夹在慢 Wi-Fi 上必然失败（协议上限 2GB）。
            .timeout(Duration::from_secs(600))
            .body(data.clone())
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => ok += 1,
            Ok(r) => failed.push(format!("{}（HTTP {}）", name, r.status())),
            Err(e) => failed.push(format!("{}（{}）", name, error_chain(&e))),
        }
    }

    let message = if failed.is_empty() {
        format!("已发送 {} 个文件", ok)
    } else {
        format!("成功 {} 个，失败 {} 个: {}", ok, failed.len(), failed.join("; "))
    };
    Ok(SendResult {
        success: failed.is_empty(),
        message,
    })
}

/// 按扩展名猜 MIME（LocalSend 用它显示图标）。
fn guess_mime(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}


// ============================================================================
// 四种发送类型（对齐 LocalSend 官方界面：文件 / 文件夹 / 文本 / 剪贴板）
// ============================================================================

/// 发送单个文本消息（等价于手机端「文本」按钮）。
///
/// 协议层实现：把文本包成一个 `message.txt` 的 text/plain 文件发送。
/// 这与手机端 LocalSend 发文本的行为完全一致（我们接收时也是这么识别的）。
#[tauri::command]
pub async fn localsend_send_text(
    state: State<'_, LocalSendState>,
    ip: String,
    port: u16,
    protocol: Option<String>,
    text: String,
) -> Result<SendResult, String> {
    if text.trim().is_empty() {
        return Ok(SendResult {
            success: false,
            message: "文本内容为空".to_string(),
        });
    }
    // 落到临时文件后走统一发送流程（复用 prepare-upload → upload）
    let tmp_dir = std::env::temp_dir().join("supertool-localsend-out");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let file_path = tmp_dir.join("message.txt");
    std::fs::write(&file_path, text.as_bytes())
        .map_err(|e| format!("写入临时文件失败: {}", e))?;

    let r = localsend_send_file(
        state,
        ip,
        port,
        protocol,
        vec![file_path.to_string_lossy().to_string()],
    )
    .await?;
    Ok(r)
}

/// 发送文件夹（等价于手机端「文件夹」按钮）：递归收集其中所有普通文件后发送。
///
/// 安全约束：只接受存在的目录；跳过符号链接（防目录套目录的死循环）；
/// 文件数上限 500、总体积上限 2GB（防误选大目录把对端打爆）。
#[tauri::command]
pub async fn localsend_send_folder(
    state: State<'_, LocalSendState>,
    ip: String,
    port: u16,
    protocol: Option<String>,
    dir: String,
) -> Result<SendResult, String> {
    const MAX_FILES: usize = 500;
    const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

    let root = std::path::Path::new(&dir);
    if !root.is_dir() {
        return Ok(SendResult {
            success: false,
            message: format!("不是目录: {}", dir),
        });
    }

    let mut collected: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            // 跳过符号链接，避免循环
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                total += meta.len();
                if total > MAX_TOTAL_BYTES {
                    return Ok(SendResult {
                        success: false,
                        message: "文件夹总大小超过 2GB，请分批发送".to_string(),
                    });
                }
                collected.push(path.to_string_lossy().to_string());
                if collected.len() > MAX_FILES {
                    return Ok(SendResult {
                        success: false,
                        message: format!("文件数超过 {} 个，请分批发送", MAX_FILES),
                    });
                }
            }
        }
    }

    if collected.is_empty() {
        return Ok(SendResult {
            success: false,
            message: "文件夹里没有可发送的文件".to_string(),
        });
    }

    log::info!("[LocalSend] 发送文件夹 {}（{} 个文件）", dir, collected.len());
    localsend_send_file(state, ip, port, protocol, collected).await
}

/// 发送剪贴板内容（等价于手机端「剪贴板」按钮）。
///
/// 实现与「文本」相同，只是内容来自系统剪贴板。前端负责读剪贴板，
/// 这里只做发送（避免在 Rust 侧引入平台剪贴板依赖）。
#[tauri::command]
pub async fn localsend_send_clipboard(
    state: State<'_, LocalSendState>,
    ip: String,
    port: u16,
    protocol: Option<String>,
    content: String,
) -> Result<SendResult, String> {
    if content.trim().is_empty() {
        return Ok(SendResult {
            success: false,
            message: "剪贴板是空的".to_string(),
        });
    }
    localsend_send_text(state, ip, port, protocol, content).await
}


// ============================================================================
// 剪贴板读取（供「粘贴上传」「剪贴板自动识别」使用）
// ============================================================================

/// 剪贴板内容快照。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardContent {
    /// text 或 image
    pub kind: String,
    /// 文本内容（kind=text 时有效）
    pub text: String,
    /// 临时文件路径（kind=image 时有效，已写入磁盘供发送）
    pub path: String,
    /// 文件字节数（kind=image 时有效）
    pub size: u64,
    /// 建议的文件名
    pub file_name: String,
}

/// 读取系统剪贴板，识别是文本还是图片，写入临时文件供发送。
///
/// **为什么要落到临时文件**：LocalSend 的发送流程只接受文件路径
/// （prepare-upload 要 size/fileName/fileType），剪贴板里的图片没有路径，
/// 必须先落盘。文本则不需要落盘，直接返回内容。
///
/// 用 macOS 的 `pbpaste`/`osascript` 而不是引新依赖：
/// 项目里 arboard 只是间接依赖（不能直接用），而读剪贴板图片的原生 API
/// 各平台差异大，用系统命令最省事且可控。
#[tauri::command]
pub async fn localsend_read_clipboard() -> Result<ClipboardContent, String> {
    let tmp_dir = std::env::temp_dir().join("supertool-localsend-out");
    let _ = std::fs::create_dir_all(&tmp_dir);

    // ① 先看剪贴板里有没有图片（图片优先：用户复制截图时通常只想发图）
    #[cfg(target_os = "macos")]
    {
        // osascript 检查剪贴板类型
        let check = std::process::Command::new("osascript")
            .args(["-e", "clipboard info"])
            .output();
        if let Ok(out) = check {
            let info = String::from_utf8_lossy(&out.stdout);
            if info.contains("PNG") || info.contains("TIFF") || info.contains("picture") {
                // 用 osascript 把剪贴板图片存成 PNG
                let base = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let file_name = format!("clipboard_{}.png", base);
                let path = tmp_dir.join(&file_name);
                let script = format!(
                    r#"set theFile to (open for access POSIX file "{}" with write permission)
                    try
                      write (the clipboard as «class PNGf») to theFile
                    end try
                    close access theFile"#,
                    path.display()
                );
                let saved = std::process::Command::new("osascript")
                    .args(["-e", &script])
                    .output();
                if saved.map(|o| o.status.success()).unwrap_or(false) {
                    if let Ok(meta) = std::fs::metadata(&path) {
                        if meta.len() > 0 {
                            return Ok(ClipboardContent {
                                kind: "image".to_string(),
                                text: String::new(),
                                path: path.to_string_lossy().to_string(),
                                size: meta.len(),
                                file_name,
                            });
                        }
                    }
                }
            }
        }
    }

    // ② 再取文本
    #[cfg(target_os = "macos")]
    let text_out = std::process::Command::new("pbpaste").output();
    #[cfg(target_os = "windows")]
    let text_out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
        .output();
    #[cfg(all(unix, not(target_os = "macos")))]
    let text_out = std::process::Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output();

    let text = text_out
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    if text.trim().is_empty() {
        return Err("剪贴板是空的（没有文本或图片）".to_string());
    }

    Ok(ClipboardContent {
        kind: "text".to_string(),
        text,
        path: String::new(),
        size: 0,
        file_name: String::new(),
    })
}


/// 批量检查路径是否都是真实存在的文件。
///
/// **为什么需要这个**：聊天框粘贴时，我们靠「文本看起来像绝对路径」来判断
/// 是否要发文件（访达复制文件给的是文本路径）。但普通消息文本也可能以 `/`
/// 开头（`/api/users`、`/etc/passwd` 这类），直接当路径发会出错。
/// 必须用文件系统核实。
#[tauri::command]
pub fn localsend_check_paths(paths: Vec<String>) -> Vec<bool> {
    paths
        .iter()
        .map(|p| {
            let path = std::path::Path::new(p);
            path.is_file()
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSendStatus {
    pub running: bool,
    pub http_port: u16,
    pub alias: String,
    pub receive_dir: String,
    pub received_count: usize,
    /// 本机指纹（设置页展示，用于跨网段识别同一设备）
    pub fingerprint: String,
}

/// 查询状态。
#[tauri::command]
pub fn localsend_status(state: State<'_, LocalSendState>) -> LocalSendStatus {
    let port = state.http_port.lock().map(|p| *p).unwrap_or(0);
    let dev = state.service.device_info();
    LocalSendStatus {
        running: state.started.lock().map(|s| *s).unwrap_or(false) || state.service.is_running(),
        http_port: port,
        alias: dev.alias,
        receive_dir: state.service.receive_dir().to_string_lossy().to_string(),
        received_count: state.service.received_files().len(),
        fingerprint: dev.fingerprint,
    }
}

/// 已接收文件列表。
#[tauri::command]
pub fn localsend_received(state: State<'_, LocalSendState>) -> Vec<ReceivedFile> {
    state.service.received_files()
}

/// 已发现的局域网设备（前端挂载后拉取一次，补齐挂载前错过的事件）。
#[tauri::command]
pub fn localsend_peers(
    state: State<'_, LocalSendState>,
) -> Vec<supertool_core::logic::localsend::KnownPeer> {
    state.service.known_peers()
}

/// 设置设备别名。
#[tauri::command]
pub fn localsend_set_alias(state: State<'_, LocalSendState>, alias: String) {
    state.service.update_device_alias(alias);
}

/// 设置访问 PIN（空字符串 = 取消）。
#[tauri::command]
pub fn localsend_set_pin(state: State<'_, LocalSendState>, pin: String) {
    let p = if pin.trim().is_empty() { None } else { Some(pin) };
    state.service.set_pin(p);
}

/// 启动 UDP 发现 + HTTP 服务。
///
/// 幂等：已启动直接返回。
/// 内部启动实现（供命令与自动启动共用）。
/// 启动结果：成功返回端口；失败带「错误类型」便于前端区分提示
/// （端口冲突要给用户可操作的指引，而不是一句泛泛的“启动失败”）。
#[derive(Debug)]
pub enum StartError {
    /// 53317/53318 都被占用 —— 用户需要关掉占用的程序
    PortTaken,
    /// 正在启动中（并发调用被挡）
    Starting,
    /// 其他错误
    Other(String),
}

impl StartError {
    pub fn message(&self) -> String {
        match self {
            StartError::PortTaken => {
                "端口被占用：53317 和 53318 都无法绑定。\
请关掉可能占用该端口的程序（如另一个 LocalSend 客户端），再点重试。"
                    .to_string()
            }
            StartError::Starting => "服务正在启动中，请稍候…".to_string(),
            StartError::Other(e) => e.clone(),
        }
    }
}

pub async fn start_service_inner(app: &AppHandle, state: &LocalSendState) -> Result<u16, String> {
    start_service_ex(app, state).await.map_err(|e| e.message())
}

/// 带错误类型的启动实现（命令层转成字符串，内部调用可区分原因）。
pub async fn start_service_ex(app: &AppHandle, state: &LocalSendState) -> Result<u16, StartError> {
    // 幂等：已启动且端口有效 → 直接返回
    if state.started.lock().map(|s| *s).unwrap_or(false) {
        let port = state.http_port.lock().map(|p| *p).unwrap_or(0);
        if port > 0 {
            return Ok(port);
        }
    }

    // ★ 并发互斥：页面自动启动与用户点按钮可能同时进来，两者都能通过上面的检查
    //   （此刻 started 还是 false）→ 会各起一套 UDP/HTTP，多个 socket 抢组播包。
    //   用 starting 标志串行化：抢到的继续，没抢到的等它完成。
    // ★ 注意：MutexGuard 不是 Send，绝不能跨 await 持有（否则 tauri 命令
    //   的 future 不是 Send，编译失败）。所以先用一个小作用域取状态、置标志，
    //   guard 在该作用域结束时立刻 drop，之后才允许 await。
    let already_starting = {
        let mut starting = state
            .starting
            .lock()
            .map_err(|_| StartError::Other("状态损坏".to_string()))?;
        if *starting {
            true
        } else {
            *starting = true;
            false
        }
    }; // ← guard 在此 drop，后续 await 安全

    if already_starting {
        // 别人正在启动：等它完成（最多 5 秒），期间不持有任何锁
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if state.started.lock().map(|s| *s).unwrap_or(false) {
                let port = state.http_port.lock().map(|p| *p).unwrap_or(0);
                if port > 0 {
                    return Ok(port);
                }
            }
            if !state.starting.lock().map(|s| *s).unwrap_or(false) {
                break;
            }
        }
        let port = state.http_port.lock().map(|p| *p).unwrap_or(0);
        return if port > 0 { Ok(port) } else { Err(StartError::Starting) };
    }

    let service = state.service.clone();
    let service_http = state.service.clone();
    let port_slot = state.http_port.clone();
    let port_slot_for_http = port_slot.clone();
    let fp = state.fingerprint.lock().map(|f| f.clone()).unwrap_or_default();

    let app_http = app.clone();
    let port_slot_inside = port_slot.clone();
    tauri::async_runtime::spawn(async move {
        match start_http_server(service_http.clone(), port_slot_for_http, app_http).await {
            Ok(port) => {
                log::info!("[LocalSend] HTTP 服务已启动，端口 {}", port);
                if let Ok(mut p) = port_slot_inside.lock() {
                    *p = port;
                }
            }
            Err(e) => log::error!("[LocalSend] HTTP 服务启动失败: {}", e),
        }
    });

    let app_udp = app.clone();
    let port_slot_for_announce = port_slot.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = start_udp_discovery(service, fp, port_slot_for_announce, app_udp).await {
            log::error!("[LocalSend] UDP 发现启动失败: {}", e);
        }
    });

    // 给 HTTP 一点时间绑定，便于返回真实端口
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let port = port_slot.lock().map(|p| *p).unwrap_or(0);

    // ★ 只有**真的绑上端口**才算启动成功。
    //   原实现先把 started 置 true 再启动，一旦绑定失败（端口被占、
    //   权限不足）标记仍然为真 → 之后调用都直接返回"已启动"却根本没有服务，
    //   且用户点重试也不会重来。这里改为失败不置位，允许下次重试。
    // ★ 无论成败都要释放 starting 标志，否则后续重试会永远卡在「正在启动中」
    if let Ok(mut starting) = state.starting.lock() {
        *starting = false;
    }

    if port == 0 {
        return Err(StartError::PortTaken);
    }
    if let Ok(mut started) = state.started.lock() {
        *started = true;
    }
    Ok(port)
}

#[tauri::command]
pub async fn localsend_start(
    app: AppHandle,
    state: State<'_, LocalSendState>,
) -> Result<LocalSendStatus, String> {
    start_service_inner(&app, &state).await?;

    let final_port = state.http_port.lock().map(|p| *p).unwrap_or(0);
    let dev = state.service.device_info();
    Ok(LocalSendStatus {
        running: true,
        http_port: final_port,
        alias: dev.alias,
        receive_dir: state.service.receive_dir().to_string_lossy().to_string(),
        received_count: state.service.received_files().len(),
        fingerprint: dev.fingerprint,
    })
}

/// HTTP 服务器主循环。
async fn start_http_server(
    service: Arc<LocalSendService>,
    port_slot: Arc<Mutex<u16>>,
    app: AppHandle,
) -> Result<u16, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // 优先 53317，被占则退 53318（宣告里会带上实际端口）
    let listener = match TcpListener::bind(("0.0.0.0", DEFAULT_PORT)).await {
        Ok(l) => l,
        Err(_) => {
            let alt = DEFAULT_PORT + 1;
            TcpListener::bind(("0.0.0.0", alt))
                .await
                .map_err(|e| format!("53317 与 {} 均被占用: {}", alt, e))?
        }
    };
    let port = listener
        .local_addr()
        .map_err(|e| format!("读取端口失败: {}", e))?
        .port();
    if let Ok(mut p) = port_slot.lock() {
        *p = port;
    }

    loop {
        let (mut stream, peer) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                log::warn!("[LocalSend] accept 失败: {}", e);
                continue;
            }
        };
        let svc = service.clone();
        let app2 = app.clone();
        tokio::spawn(async move {
            let result = handle_http_connection(&mut stream, svc, peer.ip(), app2).await;
            if let Err(e) = result {
                log::debug!("[LocalSend] 连接处理失败: {}", e);
            }
        });
    }
}

/// 处理单个 HTTP 连接。
async fn handle_http_connection(
    stream: &mut tokio::net::TcpStream,
    service: Arc<LocalSendService>,
    peer_ip: IpAddr,
    app: AppHandle,
) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 读头部（直到 \r\n\r\n）
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|e| format!("读失败: {}", e))?;
        if n == 0 {
            return Ok(()); // 客户端关闭
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Err("请求头过大".to_string());
        }
    }

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let Some((method, path, query)) = parse_request_head(&head) else {
        let resp = HttpResponse::error(400, "无法解析请求行");
        write_response(stream, &resp).await?;
        return Ok(());
    };

    // 取 Content-Length
    let content_length = head
        .lines()
        .find_map(|l| {
            let lower = l.to_ascii_lowercase();
            lower
                .strip_prefix("content-length:")
                .and_then(|v| v.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);

    let body_start = header_end + 4;

    let req = HttpRequest {
        method,
        path,
        query,
        body: Vec::new(), // 路由不需要 body（prepare 需要，单独读）
    };

    // 对 prepare-upload 需要读 body
    let needs_body = req.path.ends_with("/prepare-upload")
        || req.path.ends_with("/send-request")
        || req.path.ends_with("/register");
    let mut req = req;
    if needs_body && content_length > 0 {
        let mut body = Vec::with_capacity(content_length);
        // 已读入的部分
        if buf.len() > body_start {
            body.extend_from_slice(&buf[body_start..]);
        }
        while body.len() < content_length {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("读 body 失败: {}", e))?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
        body.truncate(content_length);
        req.body = body;
    }

    let pin = req.query.get("pin").cloned();
    match route(&service, &req, peer_ip, pin.as_deref()) {
        supertool_core::logic::localsend::Routing::Respond(resp) => {
            write_response(stream, &resp).await?;
        }
        supertool_core::logic::localsend::Routing::Register {
            info,
            response,
            peer_ip: reg_ip,
        } => {
            // 已有设备来登记：推给前端（这是"局域网发现的设备"的来源之一）
            let peer = PeerLite::from_device(&info, reg_ip.to_string());
            log::info!(
                "[LocalSend] 设备登记: {} @ {}",
                info.alias,
                reg_ip
            );
            service.upsert_peer(supertool_core::logic::localsend::KnownPeer {
                alias: peer.alias.clone(),
                fingerprint: peer.fingerprint.clone(),
                ip: peer.ip.clone(),
                port: peer.port,
                device_type: peer.device_type.clone(),
                protocol: peer.protocol.clone(),
                last_seen: supertool_core::logic::localsend::now_secs(),
            });
            let _ = app.emit("localsend-peer-found", &peer);
            write_response(stream, &response).await?;
        }
        supertool_core::logic::localsend::Routing::ReceiveFile {
            path,
            expected_size,
            file_id,
            file_name,
            sender_ip,
            file_type,
            sender_alias: _,
        } => {
            // 先把剩余 body 写盘，再继续读流
            let written = receive_file_body(
                stream,
                &path,
                expected_size,
                &buf[body_start.min(buf.len())..],
            )
            .await?;

            if written == expected_size {
                service.finish_upload(
                    &file_id,
                    file_name.clone(),
                    written,
                    path.clone(),
                    String::new(),
                    sender_ip,
                    file_type.clone(),
                );
                let is_text = is_text_message(&file_name, &file_type, written);
                let rec = ReceivedFile {
                    id: file_id,
                    file_name,
                    size: written,
                    path: path.to_string_lossy().to_string(),
                    sender_alias: String::new(),
                    sender_ip: peer_ip.to_string(),
                    received_at: supertool_core::logic::localsend::now_secs(),
                    file_type: file_type.clone(),
                };
                let _ = app.emit("localsend-file-received", &rec);
                // 文本消息额外发专用事件——界面要弹"可复制的消息框"而不是让用户找文件
                if is_text {
                    if let Ok(content) = std::fs::read_to_string(&rec.path) {
                        let _ = app.emit(
                            "localsend-text-received",
                            &serde_json::json!({
                                "id": rec.id,
                                "content": content,
                                "senderIp": rec.sender_ip,
                                "receivedAt": rec.received_at,
                                "path": rec.path,
                            }),
                        );
                    }
                }
                write_response(stream, &HttpResponse::empty(200)).await?;
            } else {
                write_response(stream, &HttpResponse::error(500, "文件未完整接收")).await?;
            }
        }
    }
    Ok(())
}

/// 把流写入文件，返回实际写入字节数。
async fn receive_file_body(
    stream: &mut tokio::net::TcpStream,
    path: &PathBuf,
    expected: u64,
    already: &[u8],
) -> Result<u64, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建目录失败: {}", e))?;
    }
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|e| format!("创建文件失败: {}", e))?;

    let take = already.len().min(expected as usize);
    file.write_all(&already[..take])
        .await
        .map_err(|e| format!("写文件失败: {}", e))?;
    let mut written = take as u64;

    let mut chunk = vec![0u8; 64 * 1024];
    while written < expected {
        let want = ((expected - written) as usize).min(chunk.len());
        let n = stream
            .read(&mut chunk[..want])
            .await
            .map_err(|e| format!("读流失败: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&chunk[..n])
            .await
            .map_err(|e| format!("写文件失败: {}", e))?;
        written += n as u64;
    }
    file.flush().await.map_err(|e| format!("flush 失败: {}", e))?;
    Ok(written)
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_response(
    stream: &mut tokio::net::TcpStream,
    resp: &HttpResponse,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp.status,
        status_text(resp.status),
        resp.content_type,
        resp.body.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    if !resp.body.is_empty() {
        stream
            .write_all(&resp.body)
            .await
            .map_err(|e| e.to_string())?;
    }
    let _ = stream.flush().await;
    Ok(())
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

/// UDP 组播发现循环。
async fn start_udp_discovery(
    service: Arc<LocalSendService>,
    own_fingerprint: String,
    port_slot: Arc<Mutex<u16>>,
    app: AppHandle,
) -> Result<(), String> {
    use tokio::net::UdpSocket;

    // ★★ 必须用 socket2 显式开 SO_REUSEADDR + SO_REUSEPORT（2026-12-06 实修）。
    //
    //   原实现直接用 tokio UdpSocket::bind —— 它会**独占** 53317。
    //   后果非常严重：
    //   ① 同机另一个 LocalSend 客户端/另一份 SuperTool 无法同时绑定，
    //      组播包只投给其中一个（实测：python 尝试绑 53317 直接
    //      "Address already in use"）；
    //   ② 更关键的是 macOS/Linux 下组播投递依赖 SO_REUSEPORT，
    //      没有它时**收不到别人的宣告**（能看到现象是"发现不了其他电脑"）；
    //   ③ 标准 LocalSend 客户端在手机上能发现我们，是因为它每次都主动
    //      HTTP register 到我们监听着的 TCP 端口，不依赖 UDP 双向。
    //
    //   这与项目 CLAUDE.md 里记的旧 LAN 教训同源（第 15 条：SO_REUSEADDR +
    //   SO_REUSEPORT 都绑成功但包只投给一个）。正确做法是**都打开**，
    //   让内核把组播包投递给同机所有监听者。
    let sock = {
        use socket2::{Domain, Protocol, Socket, Type};
        let raw = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .map_err(|e| format!("创建 UDP socket 失败: {}", e))?;
        raw.set_reuse_address(true)
            .map_err(|e| format!("设置 SO_REUSEADDR 失败: {}", e))?;
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        raw.set_reuse_port(true)
            .map_err(|e| format!("设置 SO_REUSEPORT 失败: {}", e))?;
        raw.set_nonblocking(true)
            .map_err(|e| format!("设置非阻塞失败: {}", e))?;
        raw.bind(&socket2::SockAddr::from(std::net::SocketAddr::from((
            [0u8, 0, 0, 0],
            DEFAULT_PORT,
        ))))
        .map_err(|e| format!("绑定 UDP {} 失败: {}", DEFAULT_PORT, e))?;
        UdpSocket::from_std(std::net::UdpSocket::from(raw))
            .map_err(|e| format!("转换 UDP socket 失败: {}", e))?
    };
    let socket = sock;
    socket
        .set_multicast_loop_v4(true)
        .map_err(|e| format!("设置组播失败: {}", e))?;
    let group_addr: std::net::Ipv4Addr = MULTICAST_ADDR.parse().unwrap_or(std::net::Ipv4Addr::new(224, 0, 0, 167));
    if let Err(e) = socket.join_multicast_v4(group_addr, std::net::Ipv4Addr::UNSPECIFIED) {
        log::warn!("[LocalSend] 加入组播失败（部分网络不支持）: {}", e);
    }
    log::info!("[LocalSend] UDP 发现已启动，监听 {}:{}", MULTICAST_ADDR, DEFAULT_PORT);

    let socket = Arc::new(socket);
    let sock_send = socket.clone();

    // 宣告任务：每 5 秒广播一次
    let svc_announce = service.clone();
    let app_announce = app.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            let dev = svc_announce.device_info();
            if let Some(payload) = announcement_payload(&dev) {
                let dst = format!("{}:{}", MULTICAST_ADDR, DEFAULT_PORT);
                if let Err(e) = sock_send.send_to(&payload, &dst).await {
                    log::debug!("[LocalSend] 组播发送失败: {}", e);
                } else {
                    let _ = app_announce.emit("localsend-announced", dev.alias.clone());
                }
            }
        }
    });

    // 接收循环
    let svc_for_reply = service.clone();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((n, addr)) => {
                if let Some(info) = parse_announcement(&buf[..n]) {
                    if is_self_announcement(&info, &own_fingerprint) {
                        continue; // 自己的包
                    }
                    log::info!(
                        "[LocalSend] 发现设备: {} ({}) @ {}",
                        info.alias,
                        info.fingerprint,
                        addr.ip()
                    );
                    let peer = PeerLite::from_device(&info, addr.ip().to_string());
                    svc_for_reply.upsert_peer(supertool_core::logic::localsend::KnownPeer {
                        alias: peer.alias.clone(),
                        fingerprint: peer.fingerprint.clone(),
                        ip: peer.ip.clone(),
                        port: peer.port,
                        device_type: peer.device_type.clone(),
                        protocol: peer.protocol.clone(),
                        last_seen: supertool_core::logic::localsend::now_secs(),
                    });
                    let _ = app.emit("localsend-peer-found", &peer);

                    // ★ 按协议规范主动回复 register：对方靠这一步把我们加入它的设备列表。
                    //   只广播不回复的话，我们能看见手机、手机看不见我们（用户反馈的另一面）。
                    let our_dev = svc_for_reply.device_info();
                    let peer_scheme = match info.protocol {
                        supertool_core::logic::localsend_protocol::TransferProtocol::Https => "https",
                        _ => "http",
                    };
                    let url = format!("{}://{}:{}/api/localsend/v2/register", peer_scheme, addr.ip(), info.port);
                    // ★ 用**实际**端口和协议，不能写死。
                    //   53317 被占时 HTTP 会退到 53318，写死 53317 会让对端
                    //   连到错误端口 → 表现为「能看到设备但发不了/看不到我们」。
                    let actual_port = port_slot.lock().map(|p| *p).unwrap_or(our_dev.port);
                    let our_scheme = match our_dev.protocol {
                        supertool_core::logic::localsend_protocol::TransferProtocol::Https => "https",
                        _ => "http",
                    };
                    let body = serde_json::json!({
                        "alias": our_dev.alias,
                        "version": our_dev.version,
                        "deviceModel": null,
                        "deviceType": "desktop",
                        "fingerprint": our_dev.fingerprint,
                        "port": if actual_port > 0 { actual_port } else { our_dev.port },
                        "protocol": our_scheme,
                        "download": false,
                    });
                    let u = url.clone();
                    tokio::spawn(async move {
                        if let Ok(client) = send_client_builder()
                            .timeout(Duration::from_secs(3))
                            .build()
                        {
                            match client.post(&u).json(&body).send().await {
                                Ok(r) if r.status().is_success() => {
                                    log::info!("[LocalSend] 已回复 register 给 {}", u);
                                }
                                Ok(r) => log::warn!("[LocalSend] register 回复被拒: {}", r.status()),
                                Err(e) => log::debug!("[LocalSend] register 回复失败: {}", e),
                            }
                        }
                    });
                }
            }
            Err(e) => {
                log::debug!("[LocalSend] UDP 接收失败: {}", e);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// 发给前端的同伴信息。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PeerLite {
    pub alias: String,
    pub fingerprint: String,
    pub ip: String,
    pub port: u16,
    pub device_type: String,
    /// http 或 https（来自对端宣告）
    pub protocol: String,
}

impl PeerLite {
    fn from_device(info: &DeviceInfo, ip: String) -> Self {
        Self {
            alias: info.alias.clone(),
            fingerprint: info.fingerprint.clone(),
            ip,
            port: info.port,
            device_type: format!("{:?}", info.device_type).to_lowercase(),
            protocol: match info.protocol {
                supertool_core::logic::localsend_protocol::TransferProtocol::Https => "https".to_string(),
                _ => "http".to_string(),
            },
        }
    }
}
