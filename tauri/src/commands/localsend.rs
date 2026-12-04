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
use tauri::{AppHandle, Emitter, Manager, State};

/// 全局状态。
pub struct LocalSendState {
    pub service: Arc<LocalSendService>,
    /// 运行时是否已启动
    pub started: Arc<Mutex<bool>>,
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
fn suptool_fingerprint() -> String {
    // 用设备+进程随机源拼一个稳定指纹；不落库也能工作（重启换个指纹只影响自我识别）
    let mut s = String::new();
    if let Some(h) = hostname() {
        s.push_str(&h);
    }
    s.push('-');
    s.push_str(&uuid::Uuid::new_v4().simple().to_string()[..16]);
    s
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSendStatus {
    pub running: bool,
    pub http_port: u16,
    pub alias: String,
    pub receive_dir: String,
    pub received_count: usize,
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
    }
}

/// 已接收文件列表。
#[tauri::command]
pub fn localsend_received(state: State<'_, LocalSendState>) -> Vec<ReceivedFile> {
    state.service.received_files()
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
#[tauri::command]
pub async fn localsend_start(
    app: AppHandle,
    state: State<'_, LocalSendState>,
) -> Result<LocalSendStatus, String> {
    {
        let mut started = state.started.lock().map_err(|_| "状态损坏".to_string())?;
        if *started {
            drop(started);
            return Ok(localsend_status(state));
        }
        *started = true;
    }

    let service = state.service.clone();
    let service_http = state.service.clone();
    let port_slot = state.http_port.clone();
    let port_slot_for_http = port_slot.clone();
    let fp = state.fingerprint.lock().map(|f| f.clone()).unwrap_or_default();

    // ① HTTP 服务器（接收方）
    let app_http = app.clone();
    tauri::async_runtime::spawn(async move {
        match start_http_server(service_http.clone(), port_slot_for_http, app_http).await {
            Ok(port) => {
                log::info!("[LocalSend] HTTP 服务已启动，端口 {}", port);
                if let Ok(mut p) = port_slot.lock() {
                    *p = port;
                }
            }
            Err(e) => log::error!("[LocalSend] HTTP 服务启动失败: {}", e),
        }
    });

    // ② UDP 组播发现
    let app_udp = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = start_udp_discovery(service, fp, app_udp).await {
            log::error!("[LocalSend] UDP 发现启动失败: {}", e);
        }
    });

    let final_port = state.http_port.lock().map(|p| *p).unwrap_or(0);
    Ok(LocalSendStatus {
        running: true,
        http_port: final_port,
        alias: state.service.device_info().alias,
        receive_dir: state.service.receive_dir().to_string_lossy().to_string(),
        received_count: 0,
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
        supertool_core::logic::localsend::Routing::ReceiveFile {
            path,
            expected_size,
            file_id,
            file_name,
            sender_ip,
            ..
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
                );
                let rec = ReceivedFile {
                    id: file_id,
                    file_name,
                    size: written,
                    path: path.to_string_lossy().to_string(),
                    sender_alias: String::new(),
                    sender_ip: peer_ip.to_string(),
                    received_at: supertool_core::logic::localsend::now_secs(),
                };
                let _ = app.emit("localsend-file-received", &rec);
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
    app: AppHandle,
) -> Result<(), String> {
    use tokio::net::UdpSocket;

    let socket = UdpSocket::bind(("0.0.0.0", DEFAULT_PORT))
        .await
        .map_err(|e| format!("绑定 UDP {} 失败: {}", DEFAULT_PORT, e))?;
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
                    let _ = app.emit("localsend-peer-found", &peer);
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
}

impl PeerLite {
    fn from_device(info: &DeviceInfo, ip: String) -> Self {
        Self {
            alias: info.alias.clone(),
            fingerprint: info.fingerprint.clone(),
            ip,
            port: info.port,
            device_type: format!("{:?}", info.device_type).to_lowercase(),
        }
    }
}
