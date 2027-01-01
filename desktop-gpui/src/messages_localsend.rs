//! LocalSend 协议互传的 Lite 网络运行时（UDP 发现 + HTTP 服务端/客户端）。
//!
//! 协议/会话逻辑在 `supertool_core::logic::localsend`（与主工作区 Tauri 版共用），
//! 网络 I/O 在本模块：发现用 UDP 组播（224.0.0.167:53317），传输用 HTTP 53317/53318。
//! 接收目录固定在 `SUPERTOOL_LITE_DATA_DIR/localsend_received`，与生产 `~/.supertool` 隔离。

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use supertool_core::logic::localsend::{
    KnownPeer, LocalSendService, ReceivedFile, Routing, announcement_payload, is_self_announcement,
    parse_announcement, parse_request_head, route, HttpRequest, HttpResponse,
};
use supertool_core::logic::localsend_protocol::{DeviceInfo, DEFAULT_PORT, MULTICAST_ADDR};
use supertool_core::logic::localsend_transport::{describe_send_failure, error_chain};
use tokio::net::TcpListener;

use super::messages_common::{MsgSignal, SignalTx, now_ms, now_secs};

#[derive(Debug)]
pub enum StartError {
    PortTaken,
    Other(String),
}

impl StartError {
    pub fn message(&self) -> String {
        match self {
            StartError::PortTaken => {
                "端口被占用：53317 和 53318 都无法绑定。请关掉可能占用该端口的程序（如另一个 LocalSend 客户端），再点重试。"
                    .to_string()
            }
            StartError::Other(e) => e.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LsSendKind {
    File,
    Folder,
    Text,
    Clipboard,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub success: bool,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextMessage {
    pub id: String,
    pub content: String,
    pub sender_ip: String,
    pub received_at: u64,
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardContent {
    pub kind: String,
    pub text: String,
    pub path: String,
    pub size: u64,
    pub file_name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSendStatus {
    pub running: bool,
    pub http_port: u16,
    pub alias: String,
    pub receive_dir: String,
    pub received_count: usize,
    pub fingerprint: String,
}

pub struct LocalSendRuntime {
    pub service: Arc<LocalSendService>,
    started: AtomicBool,
    http_port: AtomicU16,
    fingerprint: String,
    receive_dir: PathBuf,
    change: SignalTx,
    runtime: tokio::runtime::Handle,
    start_lock: tokio::sync::Mutex<()>,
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

/// 本机 LocalSend 指纹：首次生成后持久化（跨重启稳定，对端才认得出同一设备）。
fn load_or_create_fingerprint(data_dir: &std::path::Path) -> String {
    let path = data_dir.join("localsend_fingerprint.txt");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim().to_string();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    let mut s = hostname().unwrap_or_else(|| "SuperTool".to_string());
    s.push('-');
    s.push_str(&uuid::Uuid::new_v4().simple().to_string()[..16]);
    if let Err(e) = std::fs::create_dir_all(data_dir) {
        eprintln!("[LocalSend] 创建数据目录失败（指纹将不持久化）: {e}");
    } else if let Err(e) = std::fs::write(&path, &s) {
        eprintln!("[LocalSend] 写入指纹文件失败（指纹将不持久化）: {e}");
    }
    s
}

fn load_alias(data_dir: &std::path::Path) -> String {
    let path = data_dir.join("localsend_alias.txt");
    if let Ok(s) = std::fs::read_to_string(&path) {
        let trimmed = s.trim().to_string();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    default_alias()
}

impl LocalSendRuntime {
    pub fn new(
        data_dir: &std::path::Path,
        change: SignalTx,
        runtime: tokio::runtime::Handle,
    ) -> Arc<Self> {
        let receive_dir = data_dir.join("localsend_received");
        let _ = std::fs::create_dir_all(&receive_dir);
        let fingerprint = load_or_create_fingerprint(data_dir);
        let alias = load_alias(data_dir);
        let service = Arc::new(LocalSendService::new(alias, fingerprint.clone(), receive_dir.clone()));
        Arc::new(Self {
            service,
            started: AtomicBool::new(false),
            http_port: AtomicU16::new(0),
            fingerprint,
            receive_dir,
            change,
            runtime,
            start_lock: tokio::sync::Mutex::new(()),
        })
    }

    fn notify(&self) {
        let _ = self.change.send(MsgSignal::LocalSend);
    }

    pub fn data_dir(&self) -> PathBuf {
        self.receive_dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.receive_dir.clone())
    }

    fn our_device(&self, actual_port: u16) -> DeviceInfo {
        let mut dev = self.service.device_info();
        dev.port = if actual_port > 0 { actual_port } else { DEFAULT_PORT };
        dev
    }

    /// 启动 UDP 发现 + HTTP 服务（幂等）。
    pub async fn start_service(self: &Arc<Self>) -> Result<u16, StartError> {
        let _guard = self.start_lock.lock().await;
        if self.started.load(Ordering::SeqCst) {
            let port = self.http_port.load(Ordering::SeqCst);
            if port > 0 {
                return Ok(port);
            }
        }
        let listener = match TcpListener::bind(("0.0.0.0", DEFAULT_PORT)).await {
            Ok(l) => l,
            Err(_) => {
                let alt = DEFAULT_PORT + 1;
                TcpListener::bind(("0.0.0.0", alt))
                    .await
                    .map_err(|e| StartError::Other(format!("53317 与 {} 均被占用: {}", alt, e)))?
            }
        };
        let port = listener
            .local_addr()
            .map_err(|e| StartError::Other(format!("读取端口失败: {e}")))?
            .port();
        self.http_port.store(port, Ordering::SeqCst);
        self.service.mark_running(true);
        self.started.store(true, Ordering::SeqCst);

        let this_http = self.clone();
        self.runtime.spawn(async move {
            this_http.run_http_server(listener).await;
        });
        let this_udp = self.clone();
        self.runtime.spawn(async move {
            if let Err(e) = this_udp.run_udp_discovery().await {
                eprintln!("[LocalSend] UDP 发现启动失败: {e}");
            }
        });
        self.notify();
        Ok(port)
    }

    async fn run_http_server(self: Arc<Self>, listener: TcpListener) {
        loop {
            let (mut stream, peer) = match listener.accept().await {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[LocalSend] accept 失败: {e}");
                    continue;
                }
            };
            let svc = self.service.clone();
            let this = self.clone();
            tokio::spawn(async move {
                if let Err(e) = handle_http_connection(&mut stream, svc, peer.ip(), this).await {
                    eprintln!("[LocalSend] 连接处理失败: {e}");
                }
            });
        }
    }

    async fn run_udp_discovery(self: Arc<Self>) -> Result<(), String> {
        use tokio::net::UdpSocket;
        let sock = {
            use socket2::{Domain, Protocol, Socket, Type};
            let raw = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
                .map_err(|e| format!("创建 UDP socket 失败: {e}"))?;
            raw.set_reuse_address(true).map_err(|e| format!("设置 SO_REUSEADDR 失败: {e}"))?;
            #[cfg(unix)]
            raw.set_reuse_port(true).map_err(|e| format!("设置 SO_REUSEPORT 失败: {e}"))?;
            raw.set_nonblocking(true).map_err(|e| format!("设置非阻塞失败: {e}"))?;
            raw.bind(&std::net::SocketAddr::from(([0u8, 0, 0, 0], DEFAULT_PORT)).into())
                .map_err(|e| format!("绑定 UDP {DEFAULT_PORT} 失败: {e}"))?;
            let std_sock: std::net::UdpSocket = raw.into();
            UdpSocket::from_std(std_sock).map_err(|e| format!("转换 UDP socket 失败: {e}"))?
        };
        let socket = Arc::new(sock);
        let _ = socket.set_multicast_loop_v4(true);
        let group_addr: std::net::Ipv4Addr = MULTICAST_ADDR
            .parse()
            .unwrap_or(std::net::Ipv4Addr::new(224, 0, 0, 167));
        if let Err(e) = socket.join_multicast_v4(group_addr, std::net::Ipv4Addr::UNSPECIFIED) {
            eprintln!("[LocalSend] 加入组播失败（部分网络不支持）: {e}");
        }

        // 宣告任务：每 5 秒组播一次
        let svc_announce = self.clone();
        let sock_send = socket.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            loop {
                interval.tick().await;
                let actual_port = svc_announce.http_port.load(Ordering::SeqCst);
                let dev = svc_announce.our_device(actual_port);
                if let Some(payload) = announcement_payload(&dev) {
                    let dst = format!("{}:{}", MULTICAST_ADDR, DEFAULT_PORT);
                    let _ = sock_send.send_to(&payload, &dst).await;
                }
            }
        });

        // 接收循环
        let this_recv = self.clone();
        let own_fp = self.fingerprint.clone();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match socket.recv_from(&mut buf).await {
                Ok((n, addr)) => {
                    if let Some(info) = parse_announcement(&buf[..n]) {
                        if is_self_announcement(&info, &own_fp) {
                            continue;
                        }
                        let peer = KnownPeer {
                            alias: info.alias.clone(),
                            fingerprint: info.fingerprint.clone(),
                            ip: addr.ip().to_string(),
                            port: info.port,
                            device_type: format!("{:?}", info.device_type).to_lowercase(),
                            protocol: match info.protocol {
                                supertool_core::logic::localsend_protocol::TransferProtocol::Https => "https".to_string(),
                                _ => "http".to_string(),
                            },
                            last_seen: now_secs(),
                        };
                        this_recv.service.upsert_peer(peer);
                        this_recv.notify();

                        // 按协议规范回复 register，让对端把我们加入它的设备列表
                        let actual_port = this_recv.http_port.load(Ordering::SeqCst);
                        let our_dev = this_recv.our_device(actual_port);
                        let peer_scheme = match info.protocol {
                            supertool_core::logic::localsend_protocol::TransferProtocol::Https => "https",
                            _ => "http",
                        };
                        let url = format!(
                            "{}://{}:{}/api/localsend/v2/register",
                            peer_scheme, addr.ip(), info.port
                        );
                        let body = serde_json::json!({
                            "alias": our_dev.alias,
                            "version": our_dev.version,
                            "deviceModel": null,
                            "deviceType": "desktop",
                            "fingerprint": our_dev.fingerprint,
                            "port": our_dev.port,
                            "protocol": "http",
                            "download": false,
                        });
                        tokio::spawn(async move {
                            if let Ok(client) = send_client_builder()
                                .timeout(Duration::from_secs(3))
                                .build()
                            {
                                let _ = client.post(&url).json(&body).send().await;
                            }
                        });
                    }
                }
                Err(e) => {
                    eprintln!("[LocalSend] UDP 接收失败: {e}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    pub fn status(&self) -> LocalSendStatus {
        let dev = self.service.device_info();
        LocalSendStatus {
            running: self.started.load(Ordering::SeqCst) || self.service.is_running(),
            http_port: self.http_port.load(Ordering::SeqCst),
            alias: dev.alias,
            receive_dir: self.service.receive_dir().to_string_lossy().to_string(),
            received_count: self.service.received_files().len(),
            fingerprint: self.fingerprint.clone(),
        }
    }

    pub fn received(&self) -> Vec<ReceivedFile> {
        self.service.received_files()
    }

    pub fn peers(&self) -> Vec<KnownPeer> {
        self.service.known_peers()
    }

    pub fn set_alias(&self, alias: &str) -> Result<(), String> {
        let alias = alias.trim();
        if alias.is_empty() {
            return Err("设备名称不能为空".to_string());
        }
        self.service.update_device_alias(alias.to_string());
        let path = self.data_dir().join("localsend_alias.txt");
        let _ = std::fs::write(path, alias);
        self.notify();
        Ok(())
    }

    pub fn set_pin(&self, pin: &str) {
        let trimmed = pin.trim();
        self.service.set_pin(if trimmed.is_empty() { None } else { Some(trimmed.to_string()) });
    }

    pub fn read_text(&self, id: &str) -> Result<TextMessage, String> {
        let files = self.service.received_files();
        let rec = files
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| format!("找不到记录: {id}"))?;
        let content = std::fs::read_to_string(&rec.path)
            .map_err(|e| format!("读取失败（可能不是文本）: {e}"))?;
        Ok(TextMessage {
            id: rec.id.clone(),
            content,
            sender_ip: rec.sender_ip.clone(),
            received_at: rec.received_at,
            path: rec.path.clone(),
        })
    }

    pub fn open_received_file(&self, path: &str) -> Result<(), String> {
        let canon_target = std::path::PathBuf::from(path)
            .canonicalize()
            .map_err(|e| format!("路径无效: {e}"))?;
        let canon_root = self
            .receive_dir
            .canonicalize()
            .map_err(|e| format!("接收目录无效: {e}"))?;
        if !canon_target.starts_with(&canon_root) {
            return Err("拒绝访问：只能打开接收目录内的文件".to_string());
        }
        let output = if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg(&canon_target).output()
        } else if cfg!(target_os = "windows") {
            std::process::Command::new("explorer").arg(&canon_target).output()
        } else {
            std::process::Command::new("xdg-open").arg(&canon_target).output()
        };
        match output {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(format!("打开失败: {}", String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => Err(format!("无法调用系统打开命令: {e}")),
        }
    }

    pub fn reveal_received_file(&self, path: &str) -> Result<(), String> {
        let canon_target = std::path::PathBuf::from(path)
            .canonicalize()
            .map_err(|_| "路径无效".to_string())?;
        let canon_root = self
            .receive_dir
            .canonicalize()
            .map_err(|_| "接收目录无效".to_string())?;
        if !canon_target.starts_with(&canon_root) {
            return Err("拒绝访问：只能定位接收目录内的文件".to_string());
        }
        let output = if cfg!(target_os = "macos") {
            std::process::Command::new("open").args(["-R"]).arg(&canon_target).output()
        } else if cfg!(target_os = "windows") {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", canon_target.display()))
                .output()
        } else {
            std::process::Command::new("xdg-open")
                .arg(canon_target.parent().unwrap_or(&canon_target))
                .output()
        };
        match output {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(format!("定位失败: {}", String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => Err(format!("无法调用系统命令: {e}")),
        }
    }
}

/* ───────────────────────────── HTTP 连接处理 ───────────────────────────── */

async fn handle_http_connection(
    stream: &mut tokio::net::TcpStream,
    service: Arc<LocalSendService>,
    peer_ip: IpAddr,
    runtime: Arc<LocalSendRuntime>,
) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).await.map_err(|e| format!("读失败: {e}"))?;
        if n == 0 {
            return Ok(());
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

    let mut req = HttpRequest { method, path, query, body: Vec::new() };
    let needs_body = req.path.ends_with("/prepare-upload")
        || req.path.ends_with("/send-request")
        || req.path.ends_with("/register");
    if needs_body && content_length > 0 {
        let mut body = Vec::with_capacity(content_length);
        if buf.len() > body_start {
            body.extend_from_slice(&buf[body_start..]);
        }
        while body.len() < content_length {
            let n = stream.read(&mut chunk).await.map_err(|e| format!("读 body 失败: {e}"))?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
        body.truncate(content_length);
        req.body = body;
    }

    let pin = req.query.get("pin").cloned();
    let session_id_cleanup = req.query.get("sessionId").cloned().unwrap_or_default();
    match route(&service, &req, peer_ip, pin.as_deref()) {
        Routing::Respond(resp) => {
            write_response(stream, &resp).await?;
        }
        Routing::Register { info, response, peer_ip: reg_ip } => {
            let peer = KnownPeer {
                alias: info.alias.clone(),
                fingerprint: info.fingerprint.clone(),
                ip: reg_ip.to_string(),
                port: info.port,
                device_type: format!("{:?}", info.device_type).to_lowercase(),
                protocol: match info.protocol {
                    supertool_core::logic::localsend_protocol::TransferProtocol::Https => "https".to_string(),
                    _ => "http".to_string(),
                },
                last_seen: now_secs(),
            };
            service.upsert_peer(peer);
            runtime.notify();
            write_response(stream, &response).await?;
        }
        Routing::ReceiveFile {
            path,
            expected_size,
            file_id,
            file_name,
            sender_ip,
            file_type,
            sender_alias: _,
        } => {
            let body_prefix = &buf[body_start.min(buf.len())..];
            let result =
                receive_file_body(stream, &path, expected_size, body_prefix).await;
            let complete = matches!(&result, Ok(w) if *w == expected_size);
            if complete {
                if let Ok(written) = result {
                    service.finish_upload(
                        &file_id,
                        file_name.clone(),
                        written,
                        path.clone(),
                        String::new(),
                        sender_ip,
                        file_type.clone(),
                    );
                    runtime.notify();
                    write_response(stream, &HttpResponse::empty(200)).await?;
                }
            } else {
                // 对端取消/断线：删掉半截临时文件并作废本次上传会话，避免残留
                let _ = tokio::fs::remove_file(&path).await;
                if !session_id_cleanup.is_empty() {
                    service.cancel_session(&session_id_cleanup);
                }
                let _ = write_response(stream, &HttpResponse::error(500, "文件未完整接收")).await;
            }
        }
    }
    let _ = AsyncWriteExt::flush(&mut *stream).await;
    Ok(())
}

async fn receive_file_body(
    stream: &mut tokio::net::TcpStream,
    path: &PathBuf,
    expected: u64,
    already: &[u8],
) -> Result<u64, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建目录失败: {e}"))?;
    }
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|e| format!("创建文件失败: {e}"))?;
    let take = already.len().min(expected as usize);
    file.write_all(&already[..take]).await.map_err(|e| format!("写文件失败: {e}"))?;
    let mut written = take as u64;
    let mut chunk = vec![0u8; 64 * 1024];
    while written < expected {
        let want = ((expected - written) as usize).min(chunk.len());
        let n = stream
            .read(&mut chunk[..want])
            .await
            .map_err(|e| format!("读流失败: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&chunk[..n]).await.map_err(|e| format!("写文件失败: {e}"))?;
        written += n as u64;
    }
    file.flush().await.map_err(|e| format!("flush 失败: {e}"))?;
    Ok(written)
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_response(stream: &mut tokio::net::TcpStream, resp: &HttpResponse) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp.status,
        status_text(resp.status),
        resp.content_type,
        resp.body.len()
    );
    stream.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
    if !resp.body.is_empty() {
        stream.write_all(&resp.body).await.map_err(|e| e.to_string())?;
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

/* ───────────────────────────── 发送客户端 ───────────────────────────── */

fn send_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .no_proxy()
        .use_rustls_tls()
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_secs(5))
}

fn send_client() -> Result<reqwest::Client, String> {
    send_client_builder()
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", error_chain(&e)))
}

enum ProbeOutcome {
    Ready,
    Unreachable(String),
    Unresponsive(String),
    Unknown(String),
}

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
            ip, port, scheme, true, true, &error_chain(&e),
        )),
        Err(e) => ProbeOutcome::Unknown(describe_send_failure(
            ip, port, scheme, true, false, &error_chain(&e),
        )),
    }
}


/// 发送进度 / 取消控制器：UI 展示真实已上传字节，取消会立刻中断进行中的 HTTP 请求。
pub struct SendControl {
    cancel: AtomicBool,
    sent: AtomicU64,
    total: AtomicU64,
    done: AtomicBool,
    success: AtomicBool,
    label: Mutex<String>,
    change: SignalTx,
    last_notify_ms: AtomicU64,
}

#[derive(Clone, Debug, Default)]
pub struct SendProgressSnapshot {
    pub label: String,
    pub sent_bytes: u64,
    pub total_bytes: u64,
    pub done: bool,
    pub success: bool,
    pub cancelled: bool,
}

impl SendControl {
    pub fn new(change: SignalTx) -> Arc<Self> {
        Arc::new(Self {
            cancel: AtomicBool::new(false),
            sent: AtomicU64::new(0),
            total: AtomicU64::new(0),
            done: AtomicBool::new(false),
            success: AtomicBool::new(false),
            label: Mutex::new(String::new()),
            change,
            last_notify_ms: AtomicU64::new(0),
        })
    }

    pub fn reset(&self, total_bytes: u64, label: String) {
        self.cancel.store(false, Ordering::SeqCst);
        self.sent.store(0, Ordering::SeqCst);
        self.total.store(total_bytes, Ordering::SeqCst);
        self.done.store(false, Ordering::SeqCst);
        self.success.store(false, Ordering::SeqCst);
        if let Ok(mut slot) = self.label.lock() {
            *slot = label;
        }
        self.last_notify_ms.store(0, Ordering::SeqCst);
        self.notify();
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.notify();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn set_label(&self, label: String) {
        if let Ok(mut slot) = self.label.lock() {
            *slot = label;
        }
    }

    fn add_sent(&self, bytes: u64) {
        self.sent.fetch_add(bytes, Ordering::SeqCst);
        let now = now_ms() as u64;
        let last = self.last_notify_ms.load(Ordering::SeqCst);
        if now.saturating_sub(last) >= 60 {
            self.last_notify_ms.store(now, Ordering::SeqCst);
            self.notify();
        }
    }

    pub fn finish(&self, success: bool, cancelled: bool) {
        if cancelled {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.success.store(success, Ordering::SeqCst);
        self.done.store(true, Ordering::SeqCst);
        self.notify();
    }

    pub fn snapshot(&self) -> SendProgressSnapshot {
        SendProgressSnapshot {
            label: self.label.lock().map(|s| s.clone()).unwrap_or_default(),
            sent_bytes: self.sent.load(Ordering::SeqCst),
            total_bytes: self.total.load(Ordering::SeqCst),
            done: self.done.load(Ordering::SeqCst),
            success: self.success.load(Ordering::SeqCst),
            cancelled: self.cancel.load(Ordering::SeqCst),
        }
    }

    fn notify(&self) {
        let _ = self.change.send(MsgSignal::LocalSend);
    }
}

async fn wait_cancel(ctrl: &SendControl) {
    while !ctrl.is_cancelled() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

const CANCELLED_MESSAGE: &str = "已取消发送";
const UPLOAD_CHUNK_BYTES: usize = 64 * 1024;

/// 流式上传体：按 64KB 分块产出，由 HTTP 客户端随发送消费实时推进进度（非假进度）。
fn streaming_upload_body(data: Vec<u8>, control: Option<Arc<SendControl>>) -> reqwest::Body {
    struct UploadState {
        data: Arc<Vec<u8>>,
        offset: usize,
        control: Option<Arc<SendControl>>,
    }
    let state = UploadState { data: Arc::new(data), offset: 0, control };
    let stream = futures_util::stream::unfold(state, |mut st| async move {
        if st.offset >= st.data.len() {
            return None;
        }
        if let Some(ctrl) = st.control.as_ref() {
            if ctrl.is_cancelled() {
                return Some((
                    Err::<Vec<u8>, std::io::Error>(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        "cancelled",
                    )),
                    st,
                ));
            }
        }
        let end = (st.offset + UPLOAD_CHUNK_BYTES).min(st.data.len());
        let chunk = st.data[st.offset..end].to_vec();
        st.offset = end;
        if let Some(ctrl) = st.control.as_ref() {
            ctrl.add_sent(chunk.len() as u64);
        }
        Some((Ok::<Vec<u8>, std::io::Error>(chunk), st))
    });
    reqwest::Body::wrap_stream(stream)
}

async fn cancel_remote_session(client: &reqwest::Client, base: &str, session_id: &str) {
    if session_id.is_empty() {
        return;
    }
    let _ = client
        .post(format!("{}/api/localsend/v2/cancel?sessionId={}", base, session_id))
        .timeout(Duration::from_secs(3))
        .send()
        .await;
}

/// 向指定设备发送文件（我们作为 HTTP 客户端，对方是服务器）。
pub async fn send_files(
    service: &Arc<LocalSendService>,
    ip: &str,
    port: u16,
    protocol: Option<&str>,
    paths: Vec<String>,
) -> Result<SendResult, String> {
    send_files_with_control(service, ip, port, protocol, paths, None).await
}

/// 带进度/取消的发送实现：按 64KB 分块流式上传，字节进度随实际发送推进，取消直接中断 HTTP 请求并通知对端。
pub async fn send_files_with_control(
    service: &Arc<LocalSendService>,
    ip: &str,
    port: u16,
    protocol: Option<&str>,
    paths: Vec<String>,
    control: Option<Arc<SendControl>>,
) -> Result<SendResult, String> {
    if paths.is_empty() {
        return Ok(SendResult { success: false, message: "没有选择文件".to_string() });
    }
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
    let dev = service.device_info();
    let body = serde_json::json!({
        "info": {
            "alias": dev.alias,
            "version": dev.version,
            "deviceModel": null,
            "deviceType": "desktop",
            "fingerprint": dev.fingerprint,
            "port": dev.port,
            "protocol": "http",
        },
        "files": files_json,
    });

    let total_bytes: u64 = local_files.iter().map(|(_, _, d)| d.len() as u64).sum();
    if let Some(ctrl) = control.as_ref() {
        ctrl.reset(total_bytes, format!("准备发送 {} 个文件", local_files.len()));
    }
    let scheme = match protocol {
        Some("https") => "https",
        _ => "http",
    };
    let base = format!("{}://{}:{}", scheme, ip, port);

    match probe_peer(ip, port, scheme).await {
        ProbeOutcome::Ready => {}
        ProbeOutcome::Unreachable(reason) | ProbeOutcome::Unresponsive(reason) => return Err(reason),
        ProbeOutcome::Unknown(reason) => {
            eprintln!("[LocalSend] /info 探测异常，继续尝试发送 {}:{}: {}", ip, port, reason);
        }
    }

    let client = send_client()?;
    let prep_fut = client
        .post(format!("{}/api/localsend/v2/prepare-upload", base))
        .timeout(Duration::from_secs(20))
        .json(&body)
        .send();
    let resp = match control.as_ref() {
        Some(ctrl) => tokio::select! {
            _ = wait_cancel(ctrl) => {
                ctrl.finish(false, true);
                return Ok(SendResult { success: false, message: CANCELLED_MESSAGE.to_string() });
            }
            res = prep_fut => res.map_err(|e| {
                describe_send_failure(ip, port, scheme, true, e.is_timeout(), &error_chain(&e))
            })?,
        },
        None => prep_fut.await.map_err(|e| {
            describe_send_failure(ip, port, scheme, true, e.is_timeout(), &error_chain(&e))
        })?,
    };

    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        return Ok(SendResult {
            success: false,
            message: "对方拒绝了这次传输（可能对方点了拒绝，或需要在手机上确认）".to_string(),
        });
    }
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
    let prep: serde_json::Value = resp.json().await.map_err(|e| format!("解析对方响应失败: {e}"))?;
    let session_id = prep["sessionId"].as_str().unwrap_or("").to_string();
    if session_id.is_empty() {
        return Ok(SendResult { success: false, message: "对方未返回 sessionId".to_string() });
    }
    let mut ok = 0usize;
    let mut failed: Vec<String> = Vec::new();
    let file_count = local_files.len();
    for (idx, (id, name, data)) in local_files.iter().enumerate() {
        if let Some(ctrl) = control.as_ref() {
            if ctrl.is_cancelled() {
                cancel_remote_session(&client, &base, &session_id).await;
                ctrl.finish(false, true);
                return Ok(SendResult { success: false, message: CANCELLED_MESSAGE.to_string() });
            }
            ctrl.set_label(format!("上传 {}/{}：{}", idx + 1, file_count, name));
            ctrl.notify();
        }
        let token = prep["files"][id].as_str().unwrap_or("");
        if token.is_empty() {
            failed.push(format!("{}（对方未授权）", name));
            continue;
        }
        let url = format!(
            "{}/api/localsend/v2/upload?sessionId={}&fileId={}&token={}",
            base, session_id, id, token
        );
        let upload_fut = client
            .post(&url)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", data.len().to_string())
            .timeout(Duration::from_secs(600))
            .body(streaming_upload_body(data.clone(), control.clone()))
            .send();
        let upload_res = match control.as_ref() {
            Some(ctrl) => tokio::select! {
                _ = wait_cancel(ctrl) => {
                    // 取消进行中的上传：丢弃请求、通知对端作废会话（对端也会清理半截文件）
                    cancel_remote_session(&client, &base, &session_id).await;
                    ctrl.finish(false, true);
                    return Ok(SendResult { success: false, message: CANCELLED_MESSAGE.to_string() });
                }
                res = upload_fut => res,
            },
            None => upload_fut.await,
        };
        match upload_res {
            Ok(r) if r.status().is_success() => {
                ok += 1;
            }
            Ok(r) => failed.push(format!("{}（HTTP {}）", name, r.status())),
            Err(e) => {
                if control.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
                    cancel_remote_session(&client, &base, &session_id).await;
                    if let Some(ctrl) = control.as_ref() {
                        ctrl.finish(false, true);
                    }
                    return Ok(SendResult { success: false, message: CANCELLED_MESSAGE.to_string() });
                }
                failed.push(format!("{}（{}）", name, error_chain(&e)));
            }
        }
    }
    let message = if failed.is_empty() {
        format!("已发送 {} 个文件", ok)
    } else {
        format!("成功 {} 个，失败 {} 个: {}", ok, failed.len(), failed.join("; "))
    };
    let all_ok = failed.is_empty();
    if let Some(ctrl) = control.as_ref() {
        ctrl.finish(all_ok, false);
    }
    Ok(SendResult { success: all_ok, message })
}

/// 按扩展名猜 MIME。
pub fn guess_mime(name: &str) -> &'static str {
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

/// 判断接收到的文件是否为"文本消息"。
pub fn is_text_message(file_name: &str, file_type: &str, size: u64) -> bool {
    let ft = file_type.to_ascii_lowercase();
    let name_lower = file_name.to_ascii_lowercase();
    let textish = ft.starts_with("text/")
        || name_lower.ends_with(".txt")
        || name_lower.ends_with(".md")
        || ft.is_empty();
    textish && size <= 64 * 1024
}

/// 发送单个文本消息（包成 message.txt text/plain 文件，与手机端一致）。
pub async fn send_text_message(
    service: &Arc<LocalSendService>,
    ip: &str,
    port: u16,
    protocol: Option<&str>,
    text: &str,
) -> Result<SendResult, String> {
    send_text_message_with_control(service, ip, port, protocol, text, None).await
}

pub async fn send_text_message_with_control(
    service: &Arc<LocalSendService>,
    ip: &str,
    port: u16,
    protocol: Option<&str>,
    text: &str,
    control: Option<Arc<SendControl>>,
) -> Result<SendResult, String> {
    if text.trim().is_empty() {
        return Ok(SendResult { success: false, message: "文本内容为空".to_string() });
    }
    let tmp_dir = std::env::temp_dir().join("supertool-lite-localsend-out");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let file_path = tmp_dir.join("message.txt");
    std::fs::write(&file_path, text.as_bytes()).map_err(|e| format!("写入临时文件失败: {e}"))?;
    send_files_with_control(
        service,
        ip,
        port,
        protocol,
        vec![file_path.to_string_lossy().to_string()],
        control,
    )
    .await
}

/// 发送文件夹：递归收集普通文件（跳过符号链接；500 文件 / 2GB 上限）。
pub async fn send_folder(
    service: &Arc<LocalSendService>,
    ip: &str,
    port: u16,
    protocol: Option<&str>,
    dir: &str,
) -> Result<SendResult, String> {
    send_folder_with_control(service, ip, port, protocol, dir, None).await
}

pub async fn send_folder_with_control(
    service: &Arc<LocalSendService>,
    ip: &str,
    port: u16,
    protocol: Option<&str>,
    dir: &str,
    control: Option<Arc<SendControl>>,
) -> Result<SendResult, String> {
    const MAX_FILES: usize = 500;
    const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
    let root = std::path::Path::new(dir);
    if !root.is_dir() {
        return Ok(SendResult { success: false, message: format!("不是目录: {dir}") });
    }
    let mut collected: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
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
        return Ok(SendResult { success: false, message: "文件夹里没有可发送的文件".to_string() });
    }
    send_files_with_control(service, ip, port, protocol, collected, control).await
}

/// 读取系统剪贴板，识别文本或图片（图片落盘到临时文件）。
pub async fn read_clipboard() -> Result<ClipboardContent, String> {
    let tmp_dir = std::env::temp_dir().join("supertool-lite-localsend-out");
    let _ = std::fs::create_dir_all(&tmp_dir);

    #[cfg(target_os = "macos")]
    {
        let check = std::process::Command::new("osascript")
            .args(["-e", "clipboard info"])
            .output();
        if let Ok(out) = check {
            let info = String::from_utf8_lossy(&out.stdout);
            if info.contains("PNG") || info.contains("TIFF") || info.contains("picture") {
                let base = now_secs();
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
        return Err("剪贴板是空的（或未安装 xclip，没有文本可读）".to_string());
    }
    Ok(ClipboardContent {
        kind: "text".to_string(),
        text,
        path: String::new(),
        size: 0,
        file_name: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_message_detection_and_mime_guess() {
        assert!(is_text_message("message.txt", "text/plain", 12));
        assert!(is_text_message("备注.md", "", 100));
        assert!(!is_text_message("photo.jpg", "image/jpeg", 100));
        assert!(!is_text_message("big.txt", "text/plain", 1024 * 1024));
        assert_eq!(guess_mime("a.PNG"), "image/png");
        assert_eq!(guess_mime("archive.unknown"), "application/octet-stream");
    }

    /// 两实例本机互传：接收端按 LocalSend v2 协议落盘，逐字节与发送源一致。
    #[test]
    fn localsend_two_instances_roundtrip_file_bytes() {
        let root = std::env::temp_dir().join(format!(
            "msg-ls-test-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir_a = root.join("a");
        let dir_b = root.join("b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let handle = rt.handle().clone();
        rt.block_on(async {
            let (tx_a, _rx_a) = tokio::sync::mpsc::unbounded_channel();
            let (tx_b, _rx_b) = tokio::sync::mpsc::unbounded_channel();
            let a = LocalSendRuntime::new(&dir_a, tx_a.clone(), handle.clone());
            let b = LocalSendRuntime::new(&dir_b, tx_b, handle.clone());
            let port_b = b
                .start_service()
                .await
                .map_err(|e| e.message())
                .expect("receiver LocalSend service should start");
            let payload: Vec<u8> = (0..65536u32).map(|i| ((i * 31 + 7) % 256) as u8).collect();
            let src = root.join("payload.bin");
            std::fs::write(&src, &payload).unwrap();
            let ctrl = SendControl::new(tx_a.clone());
            let res = send_files_with_control(
                &a.service,
                "127.0.0.1",
                port_b,
                Some("http"),
                vec![src.to_string_lossy().to_string()],
                Some(ctrl.clone()),
            )
            .await
            .expect("send_files_with_control should return");
            assert!(res.success, "send should succeed: {}", res.message);
            let snap = ctrl.snapshot();
            assert!(snap.done && snap.success, "progress should finish successfully: {:?}", snap);
            assert_eq!(snap.total_bytes, payload.len() as u64);
            assert_eq!(snap.sent_bytes, payload.len() as u64);
            let mut received = Vec::new();
            for _ in 0..100 {
                received = b.received();
                if !received.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(received.len(), 1, "receiver should persist exactly one file");
            let saved = std::fs::read(&received[0].path).expect("read saved file");
            assert_eq!(saved.len(), payload.len(), "saved size must match");
            assert_eq!(saved, payload, "saved bytes must be byte-for-byte identical");
            assert_eq!(received[0].file_name, "payload.bin");
            assert_eq!(received[0].size, payload.len() as u64);
            drop(a);
            drop(b);
        });
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 上传中途断线（取消）：接收端失败并删除半截文件、作废会话。
    #[test]
    fn interrupted_upload_cleans_partial_file() {
        let root = std::env::temp_dir().join(format!(
            "msg-ls-partial-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir_b = root.join("b");
        std::fs::create_dir_all(&dir_b).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let handle = rt.handle().clone();
        rt.block_on(async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (tx_b, _rx_b) = tokio::sync::mpsc::unbounded_channel();
            let b = LocalSendRuntime::new(&dir_b, tx_b, handle.clone());
            let port = b.start_service().await.map_err(|e| e.message()).expect("receiver start");
            let client = send_client().unwrap();
            let prep_body = serde_json::json!({
                "info": {
                    "alias": "probe", "version": "2.0", "deviceModel": null,
                    "deviceType": "desktop", "fingerprint": "probe-fp",
                    "port": port, "protocol": "http"
                },
                "files": {
                    "f0": {"id": "f0", "fileName": "partial.bin", "size": 1024, "fileType": "application/octet-stream"}
                }
            });
            let resp = client
                .post(format!("http://127.0.0.1:{}/api/localsend/v2/prepare-upload", port))
                .json(&prep_body)
                .send()
                .await
                .expect("prepare");
            let prep: serde_json::Value = resp.json().await.expect("prep json");
            let sid = prep["sessionId"].as_str().expect("sessionId").to_string();
            let token = prep["files"]["f0"].as_str().expect("token").to_string();
            let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let head = format!(
                "POST /api/localsend/v2/upload?sessionId={}&fileId=f0&token={} HTTP/1.1\r\nHost: x\r\nContent-Length: 1024\r\nContent-Type: application/octet-stream\r\n\r\n",
                sid, token
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            stream.write_all(&vec![7u8; 128]).await.unwrap();
            let _ = stream.shutdown().await;
            drop(stream);
            let recv_dir = dir_b.join("localsend_received");
            let mut remaining = 0usize;
            for _ in 0..60 {
                remaining = std::fs::read_dir(&recv_dir)
                    .map(|it| it.flatten().count())
                    .unwrap_or(0);
                if remaining == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(remaining, 0, "partial upload file must be removed on disconnect/cancel");
            assert!(b.received().is_empty(), "incomplete upload must not register as received");
            drop(b);
        });
        let _ = std::fs::remove_dir_all(&root);
    }
    async fn mock_reply(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
        use tokio::io::AsyncWriteExt;
        let resp = format!(
            "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            status,
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        let _ = stream.shutdown().await;
    }

    /// 单文件上传进度应在发送过程中推进（不是发完整包才从 0 跳到 100%）；取消应中断上传并通知对端 /cancel。
    #[test]
    fn streaming_upload_progress_and_cancel_are_real() {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let root = std::env::temp_dir().join(format!(
            "msg-ls-stream-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir_a = root.join("a");
        std::fs::create_dir_all(&dir_a).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let handle = rt.handle().clone();
        rt.block_on(async {
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let a = LocalSendRuntime::new(&dir_a, tx.clone(), handle.clone());
            let payload: Vec<u8> = (0..8 * 1024 * 1024usize).map(|i| (i % 251) as u8).collect();
            let src = root.join("big.bin");
            std::fs::write(&src, &payload).unwrap();
            let src_path = src.to_string_lossy().to_string();

            let cancel_seen = std::sync::Arc::new(AtomicBool::new(false));
            let uploaded = std::sync::Arc::new(AtomicU64::new(0));
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let cs = cancel_seen.clone();
            let up = uploaded.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else { break };
                    let cs = cs.clone();
                    let up = up.clone();
                    tokio::spawn(async move {
                        let mut buf: Vec<u8> = Vec::new();
                        let mut tmp = [0u8; 65536];
                        let header_end = loop {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break pos + 4;
                            }
                            match sock.read(&mut tmp).await {
                                Ok(0) => return,
                                Ok(n) => {
                                    buf.extend_from_slice(&tmp[..n]);
                                    if buf.len() > 65536 { return; }
                                }
                                Err(_) => return,
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                        let first = head.lines().next().unwrap_or("").to_string();
                        let cl = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        let body_len = buf.len().saturating_sub(header_end);
                        if first.starts_with("GET /api/localsend/v2/info") {
                            mock_reply(&mut sock, "200 OK", "{}").await;
                        } else if first.starts_with("POST /api/localsend/v2/prepare-upload") {
                            let mut rem = cl.saturating_sub(body_len);
                            while rem > 0 {
                                let n = sock.read(&mut tmp[..rem.min(65536)]).await.unwrap_or(0);
                                if n == 0 { break; }
                                rem -= n;
                            }
                            mock_reply(
                                &mut sock,
                                "200 OK",
                                r#"{"sessionId":"slow-session","files":{"f0":"tok0"}}"#,
                            )
                            .await;
                        } else if first.starts_with("POST /api/localsend/v2/upload") {
                            let mut got = body_len as u64;
                            up.fetch_add(got, Ordering::SeqCst);
                            let mut rem = cl.saturating_sub(body_len);
                            while rem > 0 {
                                let want = rem.min(65536);
                                let n = sock.read(&mut tmp[..want]).await.unwrap_or(0);
                                if n == 0 { break; }
                                rem -= n;
                                got += n as u64;
                                up.fetch_add(n as u64, Ordering::SeqCst);
                                tokio::time::sleep(Duration::from_millis(8)).await;
                            }
                            if got == cl as u64 {
                                // 读完也不立即回响应，留出窗口让取消链路在"上传中/等响应"阶段真实生效
                                tokio::time::sleep(Duration::from_millis(150)).await;
                                mock_reply(&mut sock, "200 OK", "{}").await;
                            }
                        } else if first.contains("/api/localsend/v2/cancel") {
                            cs.store(true, Ordering::SeqCst);
                            mock_reply(&mut sock, "204 No Content", "").await;
                        } else {
                            mock_reply(&mut sock, "404 Not Found", "{}").await;
                        }
                    });
                }
            });

            // A) 慢速接收端下，进度在传输途中真实推进
            let ctrl = SendControl::new(tx.clone());
            let done = std::sync::Arc::new(AtomicBool::new(false));
            let poll_ctrl = ctrl.clone();
            let poll_done = done.clone();
            let poller = tokio::spawn(async move {
                let mut saw_intermediate = false;
                let mut samples = Vec::new();
                while !poll_done.load(Ordering::SeqCst) {
                    let s = poll_ctrl.snapshot();
                    if samples.last().copied() != Some(s.sent_bytes) {
                        samples.push(s.sent_bytes);
                    }
                    if s.sent_bytes > 0 && s.sent_bytes < s.total_bytes {
                        saw_intermediate = true;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                (saw_intermediate, samples)
            });
            let res = send_files_with_control(
                &a.service,
                "127.0.0.1",
                port,
                Some("http"),
                vec![src_path.clone()],
                Some(ctrl.clone()),
            )
            .await
            .expect("send should return");
            done.store(true, Ordering::SeqCst);
            let (saw_intermediate, samples) = poller.await.unwrap();
            assert!(res.success, "slow send should succeed: {}", res.message);
            let snap = ctrl.snapshot();
            assert_eq!(snap.total_bytes, payload.len() as u64);
            assert_eq!(snap.sent_bytes, payload.len() as u64);
            assert!(snap.done && snap.success);
            assert!(
                saw_intermediate,
                "sent_bytes must advance during upload (not jump 0→100%): samples={:?}",
                samples
            );
            assert!(
                samples.len() > 2,
                "progress should have multiple intermediate updates: {:?}",
                samples
            );

            // B) 取消进行中的上传：立刻结束、标记 cancelled、并通知对端 /cancel
            let ctrl2 = SendControl::new(tx.clone());
            let ctrl2_send = ctrl2.clone();
            let path2 = src_path.clone();
            let svc = a.service.clone();
            let task = tokio::spawn(async move {
                send_files_with_control(
                    &svc,
                    "127.0.0.1",
                    port,
                    Some("http"),
                    vec![path2],
                    Some(ctrl2_send),
                )
                .await
            });
            for _ in 0..100 {
                if ctrl2.snapshot().sent_bytes > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
            ctrl2.cancel();
            let res2 = task
                .await
                .unwrap()
                .expect("cancelled send should return Ok(SendResult)");
            assert!(!res2.success, "cancelled send must not succeed: {}", res2.message);
            assert!(
                res2.message.contains("取消"),
                "cancelled message should mention 取消: {}",
                res2.message
            );
            let snap2 = ctrl2.snapshot();
            assert!(snap2.done && snap2.cancelled && !snap2.success);
            assert!(
                cancel_seen.load(Ordering::SeqCst),
                "client should call receiver /cancel when upload is cancelled"
            );
            drop(a);
        });
        let _ = std::fs::remove_dir_all(&root);
    }

}
