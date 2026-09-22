/// WireGuard tunnel — 进程内异步转发。
///
/// 设计：macOS 上创建 TUN 设备需要 root，但隧道转发不需要。
/// 因此只用一个「瞬时提权辅助进程」创建 TUN 并通过 SCM_RIGHTS 把 fd 传回
/// 主进程；主进程在自身进程内（tokio task）异步运行 boringtun 转发循环，
/// 状态直接在内存共享。辅助进程创建 fd 后即退出，无常驻子进程。
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use serde::{Deserialize, Serialize};
use std::os::unix::io::{AsRawFd, RawFd};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tun2::Configuration;

/// Tunnel config passed from parent process via JSON file
#[derive(Debug, Deserialize)]
pub struct TunnelConfig {
    #[serde(rename = "configId")]
    pub config_id: String,
    #[serde(rename = "configName")]
    pub config_name: String,
    #[serde(rename = "privateKey")]
    pub private_key: String,
    #[serde(rename = "peerPublicKey")]
    pub peer_public_key: String,
    #[serde(rename = "peerEndpoint")]
    pub peer_endpoint: String,
    #[serde(rename = "presharedKey")]
    pub preshared_key: Option<String>,
    pub address: Option<String>,
    pub mtu: Option<i64>,
    /// 对端 AllowedIPs（逗号分隔的 CIDR，如 "0.0.0.0/0" 或 "10.0.0.0/24,192.168.1.0/24"）。
    /// 决定 TUN 上要添加哪些路由——缺了它「连上却访问不了对端」。
    #[serde(rename = "peerAllowedIPs", default)]
    pub peer_allowed_ips: Option<String>,
    /// 客户端配置的 DNS（逗号分隔）。全流量模式下作用于系统 DNS。
    #[serde(default)]
    pub dns: Option<String>,
}

impl TunnelConfig {
    pub fn load(conf_path: &str) -> Result<Self, String> {
        let conf_text = std::fs::read_to_string(conf_path)
            .map_err(|e| format!("读取配置文件失败: {}", e))?;
        serde_json::from_str(&conf_text).map_err(|e| format!("解析配置失败: {}", e))
    }

    /// 解析密钥并构造 boringtun Tunn + UDP socket
    pub async fn build_tunnel(&self) -> Result<(Tunn, tokio::net::UdpSocket), String> {
        use base64::Engine;
        // 逐行打点（stderr）：定位 panic 精确位置（本函数内任何一步 panic 都能指认）
        macro_rules! bt {
            ($($a:tt)*) => {{ eprintln!("[wg-build] {}", format!($($a)*)); }};
        }
        bt!("build_tunnel: 开始");
        let private_bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.private_key)
            .map_err(|e| format!("私钥解码失败: {}", e))?;
        bt!("私钥解码 {} 字节", private_bytes.len());
        if private_bytes.len() != 32 {
            return Err("私钥必须是 32 字节".to_string());
        }
        let mut sk = [0u8; 32];
        sk.copy_from_slice(&private_bytes);
        let static_private = StaticSecret::from(sk);

        let peer_bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.peer_public_key)
            .map_err(|e| format!("对端公钥解码失败: {}", e))?;
        bt!("公钥解码 {} 字节", peer_bytes.len());
        if peer_bytes.len() != 32 {
            return Err("对端公钥必须是 32 字节".to_string());
        }
        let mut pk = [0u8; 32];
        pk.copy_from_slice(&peer_bytes);
        let peer_public = PublicKey::from(pk);

        let psk: Option<[u8; 32]> = match self.preshared_key.as_deref() {
            Some(k) if !k.is_empty() => {
                let psk_bytes = base64::engine::general_purpose::STANDARD
                    .decode(k)
                    .map_err(|e| format!("PSK 解码失败: {}", e))?;
                if psk_bytes.len() != 32 {
                    return Err("PSK 必须是 32 字节".to_string());
                }
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&psk_bytes);
                Some(arr)
            }
            _ => None,
        };
        bt!("psk 处理完成: {:?}", psk.map(|_| "Some"));

        bt!("connect_udp 前（endpoint={}）", self.peer_endpoint);
        let socket = connect_udp(&self.peer_endpoint).await?;
        bt!("connect_udp 成功");

        bt!("Tunn::new 前");
        let tunn = Tunn::new(static_private, peer_public, psk, Some(25), 1, None);
        bt!("Tunn::new 成功");
        Ok((tunn, socket))
    }

    /// 返回 (tun_ip, netmask, mtu)。
    /// netmask 由 `address` 的 CIDR 前缀计算（不再硬编码 255.255.255.0）：
    /// `/32` → 255.255.255.255，`/24` → 255.255.255.0。point-to-point 场景
    /// 传点对点掩码可避免系统按掩码推算出错误的目的地址（实测出现过
    /// `--> 10.0.0.255` 这种错值）。
    pub fn tun_config(&self) -> (String, String, u16) {
        let tun_addr = self.address.as_deref().unwrap_or("10.0.0.2/32");
        let tun_ip = tun_addr.split('/').next().unwrap_or("10.0.0.2");
        let prefix: u8 = tun_addr
            .split('/')
            .nth(1)
            .and_then(|p| p.trim().parse::<u8>().ok())
            .unwrap_or(32)
            .min(32);
        let tun_mtu = self.mtu.unwrap_or(1420) as u16;
        (tun_ip.to_string(), prefix_to_netmask(prefix), tun_mtu)
    }

    /// 解析 peerAllowedIPs 为路由条目列表（CIDR 字符串）。
    /// 逗号 / 分号 / 空白分隔；剔除空项与显然非法的项。
    pub fn allowed_routes(&self) -> Vec<String> {
        self.peer_allowed_ips
            .as_deref()
            .unwrap_or("")
            .split([',', ';', ' ', '\n'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.contains('/'))
            .collect()
    }
}

/// 解析 endpoint（支持域名）为 SocketAddr。多地址取第一个。
/// 域名每次调用都重新解析 —— 重连/网络变化时不复用旧地址（P0-4）。
pub async fn resolve_endpoint(host: &str, port: u16) -> Result<std::net::SocketAddr, String> {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Ok(std::net::SocketAddr::new(ip, port));
    }
    let mut addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("DNS 解析失败 {}:{} - {}", host, port, e))?;
    addrs
        .next()
        .ok_or_else(|| format!("DNS 无结果: {}:{}", host, port))
}

/// 绑定并连接 UDP socket 到 endpoint（支持域名，DNS 变化时重解析）。
pub async fn connect_udp(peer_endpoint: &str) -> Result<tokio::net::UdpSocket, String> {
    let (host, port) = split_endpoint(peer_endpoint)
        .ok_or_else(|| format!("无法解析 endpoint: {}", peer_endpoint))?;
    let addr = resolve_endpoint(&host, port).await?;
    let socket = tokio::net::UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| format!("绑定 UDP socket 失败: {}", e))?;
    socket
        .connect(addr)
        .await
        .map_err(|e| format!("连接对端失败: {}", e))?;
    Ok(socket)
}

/// CIDR 前缀长度 → 点分十进制 netmask（IPv4）。
/// 非 0..=32 会被 clamp；纯 IPv6 前缀不走本函数（v4 掩码不适用）。
fn prefix_to_netmask(prefix: u8) -> String {
    let prefix = prefix.min(32);
    let mask: u32 = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    format!(
        "{}.{}.{}.{}",
        (mask >> 24) & 0xff,
        (mask >> 16) & 0xff,
        (mask >> 8) & 0xff,
        mask & 0xff
    )
}

/// 是否 IPv6 地址（含 '/' 前缀）
fn is_ipv6_cidr(cidr: &str) -> bool {
    cidr.split('/').next().map(|ip| ip.contains(':')).unwrap_or(false)
}

/// Live tunnel status — 主进程内存共享
#[derive(Debug, Clone, Serialize)]
pub struct TunnelStatus {
    pub connected: bool,
    #[serde(rename = "bytesSent")]
    pub bytes_sent: u64,
    #[serde(rename = "bytesReceived")]
    pub bytes_received: u64,
    #[serde(rename = "latestHandshake")]
    pub latest_handshake: Option<String>,
    #[serde(rename = "connectedSince")]
    pub connected_since: Option<String>,
    /// 实际生效的系统接口名（如 utun5），由隧道任务从 fd 反查
    #[serde(rename = "tunInterface")]
    pub tun_interface: Option<String>,
    /// AllowedIPs 路由添加告警（前缀被占用/失败等），供面板显示"连上了但没路由"
    #[serde(rename = "routeWarnings")]
    pub route_warnings: Vec<String>,
    /// 本次实际添加的 endpoint 主机路由 host 列表（走物理网关，不随接口销毁，
    /// disconnect 需显式删除）
    #[serde(rename = "endpointRoutes")]
    pub endpoint_routes: Vec<String>,
    /// 正在等待首次握手完成（连接建立中，尚不可用）——诚实状态
    pub handshaking: bool,
    /// 握手超时失败（无法与对端建立连接）
    #[serde(rename = "handshakeFailed")]
    pub handshake_failed: bool,
    /// 重连尝试次数（首次握手失败/链路中断后的累计重试）
    #[serde(rename = "retryCount")]
    pub retry_count: u32,
    /// 链路状态："up"（握手新鲜）/ "reconnecting"（断链重连中）/ "down"
    #[serde(rename = "linkState")]
    pub link_state: String,
    /// 关闭信号（disconnect 置 true；转发循环每轮检查，true 则正常 return）。
    /// 用协作式关闭替代 `JoinHandle::abort()`——abort 在 await 点 drop future 虽会
    /// 释放 fd，但若任务卡在某处 abort 可能不及时；显式信号让循环在下一次 select
    /// 迭代干净退出，保证 `_tun_fd_owner`/AsyncDevice drop → fd 关闭 → 接口销毁。
    #[serde(skip)]
    pub shutdown: bool,
    pub log: Vec<String>,
}

impl TunnelStatus {
    pub fn new() -> Self {
        Self {
            connected: false,
            bytes_sent: 0,
            bytes_received: 0,
            latest_handshake: None,
            connected_since: None,
            tun_interface: None,
            route_warnings: Vec::new(),
            endpoint_routes: Vec::new(),
            handshaking: false,
            handshake_failed: false,
            retry_count: 0,
            link_state: "down".to_string(),
            shutdown: false,
            log: Vec::new(),
        }
    }
}

impl Default for TunnelStatus {
    fn default() -> Self {
        Self::new()
    }
}

const TUN_MTU: usize = 1500;
const WG_BUF: usize = 1580;
const MAX_LOG_LINES: usize = 500;
/// 首次握手超时：超过此时长仍未完成握手则先报"握手失败"提示（诚实状态 + 排查提示），
/// 但**不退出**——转入后台指数退避重试（对齐官方客户端持续重连）。
const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

// ── 健壮性参数（对齐官方 WireGuard 客户端行为）──
/// 链路存活检测：每 3s 检查一次握手新鲜度与网络变化
const LIVENESS_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);
/// 会话重键阈值：距上次握手超过此时长即主动触发重握手（官方 REKEY_AFTER_TIME=120s）
const REKEY_AFTER: std::time::Duration = std::time::Duration::from_secs(120);
/// 会话超时：距上次握手超过此时长视为链路已断（官方 REJECT_AFTER_TIME=180s），
/// 状态转 connecting 并触发重连，避免"假活"（connected=true 但不通）
const SESSION_EXPIRED: std::time::Duration = std::time::Duration::from_secs(180);
/// 重连退避上限
const BACKOFF_MAX: std::time::Duration = std::time::Duration::from_secs(30);
/// 瞬时错误容忍上限：连续 N 次瞬时错误才判定致命退出
const TRANSIENT_ERR_LIMIT: u32 = 10;
/// 自动恢复上限：隧道循环异常退出（致命错误/瞬时超限）时，在进程内重建 socket+Tunn
/// 重试的次数上限——避免接口真死时无限重启风暴。
const MAX_RECOVERIES: u32 = 3;
/// TUN 写失败日志限流（避免刷屏，但保证"写不回 TUN"这类静默故障可见）
const FAIL_LOG_LIMIT: u32 = 8;

/// 指数退避：1s→2s→4s→8s→16s→30s（上限 BACKOFF_MAX）。attempt 从 0 开始。
fn backoff_delay(attempt: u32) -> std::time::Duration {
    let secs = 1u64 << attempt.min(6); // 1,2,4,8,16,32,64
    let d = std::time::Duration::from_secs(secs);
    if d > BACKOFF_MAX {
        BACKOFF_MAX
    } else {
        d
    }
}

/// 链路存活判定：距上次握手时长 vs 阈值。
/// `since` 为 None（从未握手）不算过期（由首次握手超时逻辑单独处理）。
fn is_session_expired(since: Option<std::time::Duration>, threshold: std::time::Duration) -> bool {
    matches!(since, Some(d) if d > threshold)
}

/// 是否应触发重握手（到期重键或会话过期）。None（从未握手）→ false。
fn needs_rehandshake(since: Option<std::time::Duration>) -> bool {
    is_session_expired(since, REKEY_AFTER)
}

/// IO 错误分类：决定容忍还是致命。
#[derive(Debug, PartialEq)]
enum ErrClass {
    /// 瞬时错误（EINTR/EAGAIN/EWOULDBLOCK/WouldBlock）→ 重试并计数
    Transient,
    /// 网络已断信号（ICMP 端口不可达/网络不可达/主机不可达）→ 触发重连
    NetworkDown,
    /// 致命（fd 失效/接口消失）→ 退出并由守护决定是否重启
    Fatal,
}

/// 分类 IO 错误（纯函数，便于单测）。默认按瞬时处理（保守：不轻易判死）。
fn classify_io_error(err: &std::io::Error) -> ErrClass {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut => ErrClass::Transient,
        ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted | ErrorKind::NotConnected => ErrClass::NetworkDown,
        ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => ErrClass::Fatal,
        _ => {
            // 依据 errno 文本兜底（macOS 上 TUN fd 失效多为 EBADF/ENXIO）
            let s = err.to_string();
            if s.contains("Bad file descriptor")
                || s.contains("os error 9")
                || s.contains("Device not configured")
                || s.contains("os error 6")
            {
                ErrClass::Fatal
            } else if s.contains("Network is down") || s.contains("No route to host") {
                ErrClass::NetworkDown
            } else {
                ErrClass::Transient
            }
        }
    }
}

/// macOS utun 的 4 字节协议族头长度（AF_INET/AF_INET6，大端 u32）。
const TUN_AF_HEADER_LEN: usize = 4;

/// 剥离 macOS utun 的 4 字节 AF 头：返回 (协议族, 负载)。
/// 长度不足 4 或协议族非 AF_INET/AF_INET6 → None（视为非法包，调用方丢弃）。
/// 纯函数，便于单测。
fn strip_af_header(buf: &[u8]) -> Option<(u16, &[u8])> {
    if buf.len() < TUN_AF_HEADER_LEN {
        return None;
    }
    let af = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let af = if af <= u16::MAX as u32 { af as u16 } else { return None };
    // AF_INET(2) / AF_INET6(30) 之外视为非法
    if af != libc::AF_INET as u16 && af != libc::AF_INET6 as u16 {
        return None;
    }
    Some((af, &buf[TUN_AF_HEADER_LEN..]))
}

/// 为负载前置 macOS utun 所需的 4 字节 AF 头（AF_INET / AF_INET6，大端 u32）。
/// 依据 IP 版本的第一个 nibble 推断：4→AF_INET，6→AF_INET6，其它→AF_INET（保守）。
/// 纯函数，便于单测。
fn prepend_af_header(payload: &[u8]) -> Vec<u8> {
    let af: u32 = match payload.first().map(|b| b >> 4) {
        Some(6) => libc::AF_INET6 as u32,
        _ => libc::AF_INET as u32,
    };
    let mut out = Vec::with_capacity(TUN_AF_HEADER_LEN + payload.len());
    out.extend_from_slice(&af.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// 自实现的 macOS utun 设备，**绕开 tun2 `split.rs:124` 的越界 panic**
/// （utun 无数据时 tun2 执行 `&buf[4..0]` → panic）。
///
/// 设计对齐官方 boringtun 的「iface handler」：**独立读线程**（阻塞 `libc::read`）→
/// mpsc channel → 主循环。读线程独占一份 `dup()` 出的 fd 副本。
///
/// **关键教训（真机排查结论，供后人参考）**：
/// 1. tokio `AsyncFd` 对 macOS utun **语义不适用**：`readable()` 恒就绪，而 `read()`
///    恒返回 0（即使 O_NONBLOCK，macOS utun 无数据时返回 0 而非 EAGAIN），导致
///    读不到包 + 电平触发忙等（实测 100% CPU）。
/// 2. **跨线程 `poll()` 该 utun fd 会误报 `POLLNVAL`**（同一 fd 在主线程 poll 正常；
///    `fcntl(F_GETFD)` 仍有效）。故读线程**不用 poll**，直接阻塞 `read`；`read==0`
///    时短 sleep 让出（macOS utun 无数据返回 0 的行为）。
/// 3. 因此最终方案：独立 OS 线程 + 阻塞 read + channel，避免 poll/AsyncFd 两个坑。
///
/// 读到的前 4 字节是 AF 头，**剥离后**交给 boringtun；写出时**补回** AF 头。
/// 长度不足 4 / 协议族非法的读结果一律跳过（不 panic）。
pub struct TunDevice {
    /// 原始 fd（Arc 持有，保证接口存活）；写路径直接用。
    fd: std::sync::Arc<std::os::fd::OwnedFd>,
    /// 读线程投递的 IP 载荷（已剥离 AF 头）。用 tokio Mutex 以支持 `&self` 下的异步 recv。
    rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<Vec<u8>>>,
    /// 读线程句柄（drop 时置关闭标志并 detach；fd 由 Arc 计数保证关闭）
    reader_alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// 读路径诊断计数
    diag_reads: std::sync::Arc<std::sync::atomic::AtomicU64>,
    diag_errs: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl TunDevice {
    /// 用现有 fd 构造（接管所有权；drop 时关闭 fd → 接口销毁）。
    /// 启动独立读线程：`poll(fd, POLLIN, 200ms)` → `read` → 剥 AF 头 → channel。
    pub fn new(owned_fd: std::os::fd::OwnedFd) -> std::io::Result<Self> {
        // **dup 一份私有 fd**：读线程独占该副本，避免与进程内其它 fd 的
        // 生命周期/编号冲突（实测：直接复用 SCM_RIGHTS 收到的 fd 在**独立线程**内
        // `poll()` 会返回 `POLLNVAL`(0x10)，而同一 fd 在主线程 poll 正常；dup 后读线程
        // 拥有与主线程同一 file description 的新 fd，poll 行为正确）。
        let orig = std::os::fd::AsRawFd::as_raw_fd(&owned_fd);
        let dup_raw = unsafe { libc::dup(orig) };
        if dup_raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // dup 出的 fd：保持阻塞语义由 poll 控制；显式清 O_NONBLOCK 以防继承非阻塞。
        unsafe {
            let flags = libc::fcntl(dup_raw, libc::F_GETFL);
            if flags >= 0 && (flags & libc::O_NONBLOCK) != 0 {
                let _ = libc::fcntl(dup_raw, libc::F_SETFL, flags & !libc::O_NONBLOCK);
            }
        }
        let dup_owned = unsafe { <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(dup_raw) };
        let fd = std::sync::Arc::new(owned_fd); // 原始 fd 由 Arc 持有（保证接口存活）
        let read_fd = std::sync::Arc::new(dup_owned); // 读线程专用副本
        let (tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(256);
        let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let alive_reader = alive.clone();
        let diag_reads = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let diag_errs = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let dr = diag_reads.clone();
        let de = diag_errs.clone();

        // 独立 OS 线程：poll + read（不占用 tokio worker）
        std::thread::Builder::new()
            .name("wg-tun-reader".to_string())
            .spawn(move || {
                use std::sync::atomic::Ordering::Relaxed;
                let raw = std::os::fd::AsRawFd::as_raw_fd(&*read_fd);
                let _keep = read_fd; // 保持副本存活至线程结束（drop 时关闭 dup fd）
                let mut buf = vec![0u8; TUN_AF_HEADER_LEN + TUN_MTU];
                while alive_reader.load(Relaxed) {
                    // 直接**阻塞 read**（不用 poll：macOS 上跨线程 poll 该 utun fd 会
                    // 误报 POLLNVAL）。阻塞模式下 read 会等到数据；被关闭时返回错误。
                    let n = unsafe {
                        libc::read(raw, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                    };
                    dr.fetch_add(1, Relaxed);
                    if n <= 0 {
                        if n < 0 {
                            let e = std::io::Error::last_os_error();
                            if e.kind() == std::io::ErrorKind::Interrupted {
                                continue;
                            }
                            if e.kind() == std::io::ErrorKind::WouldBlock {
                                // 非阻塞瞬时无数据：短暂让出
                                std::thread::sleep(std::time::Duration::from_millis(2));
                                continue;
                            }
                            de.fetch_add(1, Relaxed);
                            eprintln!("[wg-tun-reader] read 失败: {} → 退出", e);
                            break;
                        }
                        // n==0：无有效包，短暂让出避免忙等
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        continue;
                    }
                    let n = n as usize;
                    if let Some((_af, payload)) = strip_af_header(&buf[..n]) {
                        if !payload.is_empty() {
                            // channel 满则丢弃（背压，避免读线程阻塞）
                            let _ = tx.try_send(payload.to_vec());
                        }
                    }
                }
            })
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

        Ok(Self { fd, rx: tokio::sync::Mutex::new(rx), reader_alive: alive, diag_reads, diag_errs })
    }

    /// 读路径诊断快照：(read 调用次数, 错误次数)。
    pub fn diag_snapshot(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.diag_reads.load(Relaxed), self.diag_errs.load(Relaxed))
    }

    /// 异步读取一个 IP 包（已剥离 AF 头，由读线程预先剥离）。
    /// channel 关闭（读线程退出）→ 返回 EOF 类错误，主循环据此重连/退出。
    pub async fn read(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        // 注意：用 &mut self 需要调用方持有可变引用；为兼容现调用方（&self），
        // 这里改用内部 Mutex 包裹 receiver。
        let mut rx = self.rx.lock().await;
        match rx.recv().await {
            Some(pkt) => {
                let len = pkt.len().min(buf.len());
                buf[..len].copy_from_slice(&pkt[..len]);
                Ok(len)
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "TUN 读线程已退出",
            )),
        }
    }

    /// 异步写出一个 IP 包（自动前置 4 字节 AF 头）。
    /// 写路径直接 `libc::write`（阻塞式，包小、utun 写入极少阻塞）；失败返回 Err。
    pub async fn write(&self, payload: &[u8]) -> std::io::Result<usize> {
        if payload.is_empty() {
            return Ok(0);
        }
        let framed = prepend_af_header(payload);
        let raw = std::os::fd::AsRawFd::as_raw_fd(&*self.fd);
        let n = unsafe {
            libc::write(raw, framed.as_ptr() as *const libc::c_void, framed.len())
        };
        if n < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((n as usize).saturating_sub(TUN_AF_HEADER_LEN))
    }
}

impl Drop for TunDevice {
    fn drop(&mut self) {
        // 通知读线程退出；fd 引用由 Arc 计数在最后一处 drop 时关闭 → 接口销毁
        self.reader_alive.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

/// 解析 endpoint 为 (host, port)，支持 `host:port`、`[v6]:port`、`host`（默认 51820）。
fn split_endpoint(endpoint: &str) -> Option<(String, u16)> {
    let ep = endpoint.trim();
    if ep.is_empty() {
        return None;
    }
    // [v6]:port
    if let Some(rest) = ep.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let host = rest[..end].to_string();
            let port = rest[end + 1..]
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(51820);
            return Some((host, port));
        }
    }
    // 纯 v6（多个冒号且无方括号）→ 无端口
    if ep.matches(':').count() > 1 {
        return Some((ep.to_string(), 51820));
    }
    // host:port（末尾数字才是端口）
    if let Some((h, p)) = ep.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return Some((h.to_string(), port));
        }
    }
    Some((ep.to_string(), 51820))
}

/// 网络变化指纹：默认路由的 (gateway, interface)。任一变即视为网络变化。
/// 用于 P0-3（无需 root，读 `route -n get default`）。
fn default_route_signature() -> Option<(String, String)> {
    let rv = default_route()?;
    Some((rv.gateway.unwrap_or_default(), rv.interface.unwrap_or_default()))
}

// ────────────────────────────────────────────────────────────────────────────
// SCM_RIGHTS：跨进程传递 TUN fd（辅助进程 root 创建 → 主进程）
// ────────────────────────────────────────────────────────────────────────────

/// 通过已连接的 unix socket 把 fd 传给对方（SCM_RIGHTS）
pub fn send_fd(sock: RawFd, fd_to_send: RawFd) -> Result<(), String> {
    unsafe {
        // macOS 上 sendmsg 必须携带至少 1 字节 payload 才会可靠传递 cmsg（SCM_RIGHTS）
        let mut data: u8 = 0;
        let mut iov = libc::iovec {
            iov_base: &mut data as *mut u8 as *mut libc::c_void,
            iov_len: 1,
        };
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;

        let cmsg_space = libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as usize;
        let mut cmsg_buf = vec![0u8; cmsg_space];
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = cmsg_space as _;

        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<libc::c_int>() as u32) as _;
        std::ptr::copy_nonoverlapping(
            &fd_to_send as *const libc::c_int as *const u8,
            libc::CMSG_DATA(cmsg),
            std::mem::size_of::<libc::c_int>(),
        );

        if libc::sendmsg(sock, &msg, 0) < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

/// 从已连接的 unix socket 接收一个 fd（SCM_RIGHTS）
pub fn recv_fd(sock: RawFd) -> Result<RawFd, String> {
    unsafe {
        let mut iov = libc::iovec {
            iov_base: std::ptr::null_mut(),
            iov_len: 0,
        };
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;

        let cmsg_space = libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as usize;
        let mut cmsg_buf = vec![0u8; cmsg_space];
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = cmsg_space as _;

        let n = libc::recvmsg(sock, &mut msg, 0);
        if n < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        if cmsg.is_null() || (*cmsg).cmsg_level != libc::SOL_SOCKET || (*cmsg).cmsg_type != libc::SCM_RIGHTS
        {
            return Err("未收到 fd（SCM_RIGHTS）".to_string());
        }
        let mut fd: libc::c_int = -1;
        std::ptr::copy_nonoverlapping(
            libc::CMSG_DATA(cmsg),
            &mut fd as *mut libc::c_int as *mut u8,
            std::mem::size_of::<libc::c_int>(),
        );
        Ok(fd)
    }
}

// ────────────────────────────────────────────────────────────────────────────
// 辅助进程入口：创建 TUN（root）→ 传 fd → 退出
// ────────────────────────────────────────────────────────────────────────────

/// `wg-tunnel` 辅助进程（由 sudo/osascript 提权启动，一次性）：
/// 读取配置 → 创建 TUN 设备（需要 root）→ 连接主进程的 unix socket →
/// 通过 SCM_RIGHTS 把 TUN fd 传给主进程 → 退出。
pub async fn run_tunnel(conf_path: &str, socket_path: &str) -> Result<(), String> {
    eprintln!("[wg-tunnel] 辅助进程: conf={} socket={}", conf_path, socket_path);

    let conf = TunnelConfig::load(conf_path)?;
    let (tun_ip, netmask, tun_mtu) = conf.tun_config();

    // 兜底：创建前快照现有 utun 名单，创建后取差集得新接口名
    let utun_before = snapshot_utun_interfaces();

    // ── 残留检测（本次真机暴露）：其它 utun 若已占用本配置的地址，create TUN 会失败 ──
    // 只检测并告警（不擅自删除他人接口——可能是用户的其它 VPN）。
    // 连接前主动清理残留：其它 utun 若已持有本配置地址（僵尸接口），会导致
    // ifname 解析失败 / 地址冲突。helper 有 root → 主动 down + destroy 掉它们。
    // 范围严格限定：只动**地址与本配置 address 相同**的 utun（不动 utun0-3 及其它 VPN）。
    for name in residual_utuns_with_ip(&tun_ip) {
        eprintln!("[wg-tunnel] 检测到残留接口 {name} 已持有地址 {tun_ip}，主动 down+destroy 清理");
        let _ = std::process::Command::new("ifconfig").args([&name, "down"]).output();
        let _ = std::process::Command::new("ifconfig").args([&name, "destroy"]).output();
        if residual_utuns_with_ip(&tun_ip).iter().any(|n| n == &name) {
            eprintln!(
                "[wg-tunnel] ⚠️ 残留接口 {name} 未能销毁（可能仍被某进程持有 fd）——\
                 若本次创建 TUN / ifname 解析异常，请断开可疑 VPN 或重启 App/网络后重试"
            );
        } else {
            eprintln!("[wg-tunnel] 残留接口 {name} 已清理");
        }
    }

    let mut tun_config = Configuration::default();
    // destination 必须显式设为 tun_ip：tun2 未设时默认 broadaddr=10.0.0.255，
    // 会让系统出现 `inet <ip> --> 10.0.0.255` 的错误目的地址（实测 bug）。
    // point-to-point 场景目的地址即自身。
    tun_config
        .address(&tun_ip)
        .destination(&tun_ip)
        .netmask(&netmask)
        .mtu(tun_mtu)
        .up();
    let tun_device = tun2::create_as_async(&tun_config)
        .map_err(|e| {
            eprintln!(
                "[wg-tunnel] 创建 TUN 设备失败: {e}（address={tun_ip} netmask={netmask} mtu={tun_mtu}）"
            );
            format!("创建 TUN 设备失败: {}", e)
        })?;

    let raw_fd = tun_device.as_raw_fd();

    // ── 解析接口名：优先 getsockopt(UTUN_OPT_IFNAME)，失败用创建前后差集兜底 ──
    // 全分支落日志（本 bug 曾因静默排查数小时）
    let ifname = match tun_ifname_from_fd(raw_fd) {
        Ok(name) => {
            eprintln!("[wg-tunnel] TUN 接口名解析成功（getsockopt）: {name}");
            Some(name)
        }
        Err(e) => {
            eprintln!("[wg-tunnel] getsockopt(UTUN_OPT_IFNAME) 失败（{e}），改用 utun 差集兜底");
            match diff_new_utun(&utun_before) {
                Some(name) => {
                    eprintln!("[wg-tunnel] 差集兜底得到接口名: {}", name);
                    Some(name)
                }
                None => {
                    eprintln!(
                        "[wg-tunnel] ⚠️ 警告: 两条路径均无法解析 TUN 接口名，跳过 AllowedIPs/endpoint 路由添加\
                         （before 快照={:?}，事后 ifconfig -l utun={:?}）",
                        utun_before,
                        snapshot_utun_interfaces()
                    );
                    None
                }
            }
        }
    };

    // ── 按 peerAllowedIPs 添加路由（辅助进程有 root），结果写 sidecar 供主进程使用 ──
    let sidecar_path = route_plan_path(conf_path);
    let mut plan = if let Some(ref name) = ifname {
        let result = add_allowed_routes(&conf, name);
        RoutePlan {
            route_warnings: result.warnings,
            endpoint_routes: result.endpoint_routes,
        }
    } else {
        RoutePlan {
            route_warnings: vec![
                "⚠️ 无法解析 TUN 接口名，AllowedIPs 路由未添加（流量不会进入隧道）".to_string(),
            ],
            endpoint_routes: Vec::new(),
        }
    };

    // ── DNS（P1-5）：如实标注，不静默忽略 ──
    // macOS 上为 utun 作用域设置系统 DNS 需创建/管理 Network Service（scutil/networksetup），
    // 属系统级改动且难以安全回滚（半途崩溃会残留错误 DNS 配置）。当前版本**不自动应用**，
    // 但明确告知用户——避免"配了却没生效"的静默困惑。全流量模式下用户如遇域名解析异常，
    // 应手动将 DNS 指向配置的服务器（此提示进面板日志 + route_warnings 供 UI 展示）。
    if let Some(dns) = conf.dns.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let full_tunnel = conf.allowed_routes().iter().any(|r| r == "0.0.0.0/0" || r == "::/0");
        let msg = if full_tunnel {
            format!(
                "ℹ️ 配置的 DNS（{}）暂未自动应用到系统（本版本限制）；如域名解析异常请手动设置 DNS",
                dns
            )
        } else {
            format!("ℹ️ 配置的 DNS（{}）暂未自动应用（非全流量模式不影响现有解析）", dns)
        };
        eprintln!("[wg-tunnel] {}", msg);
        plan.route_warnings.push(msg);
    }
    write_route_plan(&sidecar_path, &plan);

    // 用 ManuallyDrop 包裹：send_fd 传走 fd 后不 drop（避免关闭 fd），进程退出由 OS 回收
    let _fd_to_send = std::mem::ManuallyDrop::new(tun_device);

    // 连接主进程 socket
    let stream = tokio::net::UnixStream::connect(socket_path)
        .await
        .map_err(|e| format!("连接主进程 socket 失败: {}", e))?;
    send_fd(stream.as_raw_fd(), raw_fd).map_err(|e| format!("传递 TUN fd 失败: {}", e))?;

    eprintln!("[wg-tunnel] TUN fd 已传递，辅助进程退出");
    Ok(())
}

/// 从 TUN fd 反查接口名（utunN）。
///
/// macOS utun 标准 API：`getsockopt(fd, SYSPROTO_CONTROL, UTUN_OPT_IFNAME)`。
/// 常量出处：<sys/sys_domain.h> SYSPROTO_CONTROL=2；<net/if_utun.h>
/// UTUN_OPT_IFNAME=2（已在 Xcode SDK 头文件核对）。
/// 注意：**不能**用 ioctl(SIOCGIFNAME)——其语义是「按 ifr_index 反查名字」，
/// 拿 TUN fd 直调、ifreq 全零必然失败（实测已证）。
fn tun_ifname_from_fd(fd: RawFd) -> Result<String, String> {
    const SYSPROTO_CONTROL: libc::c_int = 2;
    const UTUN_OPT_IFNAME: libc::c_int = 2;
    let mut buf = [0u8; 64]; // IFNAMSIZ=16，留余量
    let mut len = buf.len() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            SYSPROTO_CONTROL,
            UTUN_OPT_IFNAME,
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut len,
        )
    };
    if rc == 0 {
        let name = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const libc::c_char) }
            .to_string_lossy()
            .to_string();
        if !name.is_empty() {
            return Ok(name);
        }
    }
    Err(format!(
        "getsockopt(UTUN_OPT_IFNAME) 失败: {}",
        std::io::Error::last_os_error()
    ))
}

/// 兜底：快照当前系统 utun 接口名单（用于「创建后取差集」得到新接口名）。
/// 解析 `ifconfig -l` 输出（空格分隔的接口名列表）。
fn snapshot_utun_interfaces() -> Vec<String> {
    match std::process::Command::new("ifconfig").arg("-l").output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .filter(|s| s.starts_with("utun"))
            .map(|s| s.to_string())
            .collect(),
        _ => Vec::new(),
    }
}

/// 兜底：创建后取差集（新出现的 utun* 即本次创建的接口）。
/// 带短重试：接口 up 到出现在 ifconfig -l 之间可能有极短延迟。
fn diff_new_utun(before: &[String]) -> Option<String> {
    for _ in 0..5 {
        let after = snapshot_utun_interfaces();
        if let Some(name) = after.into_iter().find(|name| !before.contains(name)) {
            return Some(name);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    None
}

/// 找出已持有指定 IPv4 地址的 utun 接口（残留/被其它 VPN 占用）。
/// 只检测不删除（不擅自动他人接口）。用于创建 TUN 前的可观测告警。
fn residual_utuns_with_ip(ip: &str) -> Vec<String> {
    match std::process::Command::new("ifconfig").arg("-a").output() {
        Ok(o) => parse_utuns_with_ip(&String::from_utf8_lossy(&o.stdout), ip),
        Err(_) => Vec::new(),
    }
}

/// 解析 `ifconfig -a` 输出，找出持有指定 IPv4 地址的 utun 接口（纯函数，便于单测）。
/// 只匹配 utun* 接口；严格按「地址 == ip」判定（不误伤异地址接口）。
fn parse_utuns_with_ip(ifconfig_output: &str, ip: &str) -> Vec<String> {
    let mut hits = Vec::new();
    let mut current_if: Option<String> = None;
    for line in ifconfig_output.lines() {
        // 形如 "utun4: flags=..." 的接口头行（顶格）
        if !line.starts_with(' ') && !line.starts_with('\t') && line.contains(':') {
            let name = line.split(':').next().unwrap_or("").trim().to_string();
            current_if = if name.starts_with("utun") { Some(name) } else { None };
        } else if let Some(ref ifname) = current_if {
            // 形如 "        inet 172.0.0.2 --> 172.0.0.2 netmask ..."
            let t = line.trim();
            if t == format!("inet {}", ip) || t.starts_with(&format!("inet {} ", ip)) {
                hits.push(ifname.clone());
            }
        }
    }
    hits
}

/// 应用 AllowedIPs / endpoint 路由的结果。
struct RouteApplyResult {
    /// 人类可读告警（供面板显示）
    warnings: Vec<String>,
    /// 本次**实际添加**的 endpoint 主机路由 host 列表。这些路由走物理网关（非
    /// `-interface utunN`），**不随接口销毁而消失**，disconnect 必须显式删除。
    endpoint_routes: Vec<String>,
}

/// 路由视图：从 `route -n get <target>` 解析出的出口信息（纯数据，便于单测）。
///
/// `destination` 是判断「是否已存在显式主机路由」的关键：
/// - `route -n get <ip>` 若命中显式主机路由（/32）→ `destination: <ip>`
/// - 若只是经默认路由解析 → `destination: default`
/// 旧实现只看到 gateway/interface 就以为"已指向物理出口"，于是把「经默认路由解析」
/// 误判为已就绪 → Reuse → 随后添加的 0/1 半默认把 endpoint 吸进隧道 → 握手自毁。
#[derive(Debug, Clone, PartialEq)]
struct RouteView {
    gateway: Option<String>,
    interface: Option<String>,
    /// `route -n get` 输出里的 `destination:` 字段（"default" 表示经默认路由解析）
    destination: Option<String>,
}

impl RouteView {
    /// 是否为「该 IP 的显式主机路由」（destination == 目标 IP）
    fn is_explicit_host_for(&self, ip: &str) -> bool {
        self.destination.as_deref() == Some(ip)
    }
    /// 出口是否与另一视图（通常为默认路由 = 物理出口）一致
    fn egress_matches(&self, other: &RouteView) -> bool {
        let same_iface = matches!((&self.interface, &other.interface), (Some(a), Some(b)) if a == b);
        let same_gw = matches!((&self.gateway, &other.gateway), (Some(a), Some(b)) if a == b);
        same_iface || same_gw
    }
}

/// endpoint 主机路由的处置决策（纯数据，便于单测）。
#[derive(Debug, PartialEq)]
enum EndpointRouteAction {
    /// 已指向物理出口 → 复用，不重复添加
    Reuse,
    /// 不存在 → 添加
    Add { ip: String, gateway: String },
    /// 已存在但指向非物理出口（被其它 VPN 劫持）→ 覆盖（先删再加）
    Overwrite { ip: String, gateway: String },
    /// 无法解析对端 IP → 跳过
    SkipNoEndpoint,
    /// 无法解析默认路由（物理网关）→ 跳过
    SkipNoDefault,
}

/// 决策：如何处置 endpoint 主机路由（**纯函数**，不执行任何命令）。
///
/// 关键语义（本缺陷修复点）：endpoint 主机路由**无条件**处置——本函数**完全不看
/// AllowedIPs**。无论 AllowedIPs 是全流量还是具体网段，隧道自身的 UDP 包都必须能
/// 到达对端；若不加显式 host 路由，随后添加的 0/1、128/1 半默认会把去对端的包
/// 一并吸进隧道 → 握手响应回不来、20s 超时（真机实测确认）。
///
/// **必须区分「显式主机路由」与「经默认路由解析」**：
/// `route -n get <ip>` 在没有任何 host 路由时会经默认路由解析并**照样**打印
/// gateway/interface——若据此判为"已就绪"则漏加路由（本 bug）。因此只有
/// `destination == <ip>`（真正的 /32 host 路由）且出口为物理口时才算就绪（Reuse）。
fn plan_endpoint_route(
    conf: &TunnelConfig,
    default: Option<&RouteView>,
    current: Option<&RouteView>,
) -> EndpointRouteAction {
    let Some(ep_ip) = peer_endpoint_ip(&conf.peer_endpoint) else {
        return EndpointRouteAction::SkipNoEndpoint;
    };
    let Some(def) = default else {
        return EndpointRouteAction::SkipNoDefault;
    };
    let Some(gateway) = def.gateway.clone() else {
        // 默认路由无网关（异常）→ 无法指定物理出口
        return EndpointRouteAction::SkipNoDefault;
    };

    let explicit_host = current.map(|r| r.is_explicit_host_for(&ep_ip)).unwrap_or(false);
    if explicit_host {
        // 已有 /32 host 路由：出口匹配物理口 → 复用；否则被劫持 → 覆盖
        if current.map(|r| r.egress_matches(def)).unwrap_or(false) {
            return EndpointRouteAction::Reuse;
        }
        return EndpointRouteAction::Overwrite { ip: ep_ip, gateway };
    }

    // 无显式 host 路由（含"经默认路由解析"这种假就绪）→ **必须添加** host 路由钉住
    // 物理出口，否则随后的 0/1 等 CIDR 路由会把它吸进隧道。
    EndpointRouteAction::Add { ip: ep_ip, gateway }
}

/// 规划要执行的 route 动作（纯函数，便于单测）。endpoint 主机路由无条件纳入。
fn plan_route_actions(
    conf: &TunnelConfig,
    ifname: &str,
    default: Option<&RouteView>,
    endpoint_current: Option<&RouteView>,
) -> Vec<RouteAction> {
    let mut actions: Vec<RouteAction> = Vec::new();

    // ── endpoint 主机路由（无条件，见 plan_endpoint_route 说明）──
    match plan_endpoint_route(conf, default, endpoint_current) {
        EndpointRouteAction::Add { ip, gateway } => {
            actions.push(RouteAction::AddHost { ip, gateway });
        }
        EndpointRouteAction::Overwrite { ip, gateway } => {
            actions.push(RouteAction::DeleteHost { ip: ip.clone() });
            actions.push(RouteAction::AddHost { ip, gateway });
        }
        EndpointRouteAction::Reuse | EndpointRouteAction::SkipNoEndpoint
        | EndpointRouteAction::SkipNoDefault => {}
    }

    // ── 业务网段路由（按 AllowedIPs）──
    for cidr in conf.allowed_routes() {
        if is_ipv6_cidr(&cidr) {
            if cidr == "::/0" {
                for half in ["::/1", "8000::/1"] {
                    actions.push(RouteAction::AddNetV6 { cidr: half.to_string(), ifname: ifname.to_string() });
                }
            } else {
                actions.push(RouteAction::AddNetV6 { cidr, ifname: ifname.to_string() });
            }
        } else if cidr == "0.0.0.0/0" {
            // 半默认路由（更具体，抢流量；不覆盖 default）
            for half in ["0.0.0.0/1", "128.0.0.0/1"] {
                actions.push(RouteAction::AddNet { cidr: half.to_string(), ifname: ifname.to_string() });
            }
        } else {
            actions.push(RouteAction::AddNet { cidr, ifname: ifname.to_string() });
        }
    }
    actions
}

/// 待执行的 route 动作（纯数据）
#[derive(Debug, PartialEq)]
enum RouteAction {
    /// 先删除（覆盖被其它 VPN 劫持的 endpoint 主机路由）
    DeleteHost { ip: String },
    /// 添加 endpoint 主机路由走物理网关
    AddHost { ip: String, gateway: String },
    /// 添加 IPv4 业务网段路由指向 TUN 接口
    AddNet { cidr: String, ifname: String },
    /// 添加 IPv6 业务网段路由指向 TUN 接口
    AddNetV6 { cidr: String, ifname: String },
}

/// 按 peerAllowedIPs 为接口添加路由，返回告警与本次添加的 endpoint 主机路由。
///
/// - **endpoint 主机路由：无条件添加**（不止全流量隧道）——隧道自身 UDP 包必须到达
///   对端；默认路径被其它 VPN 劫持时必须显式指向物理网关（物理网关取自 `default`
///   路由，`0/1` 半默认是其它 VPN 的，不能取）。
/// - `0.0.0.0/0` → 拆成 `0.0.0.0/1` + `128.0.0.0/1` 两条半默认路由指向 TUN。
/// - 其它 IPv4 CIDR → `route add -net <cidr> -interface <ifname>`。
/// - IPv6（含 `::/0`）→ `route add -inet6`。
///
/// 前缀冲突（`File exists`，机器已装 OpenVPN/Tailscale 占用 0/1+128/1）：不静默、
/// 不抢删（删别人的路由会断别人的网），返回醒目告警让用户决策。
///
/// 生命周期：业务路由以 `-interface <utunN>` 添加（接口作用域），随接口销毁被内核
/// 回收；endpoint 主机路由走物理网关，不随接口消失，由 disconnect 依 endpoint_routes
/// 显式删除。
fn add_allowed_routes(conf: &TunnelConfig, ifname: &str) -> RouteApplyResult {
    let default = default_route();
    let endpoint_current = peer_endpoint_ip(&conf.peer_endpoint)
        .as_deref()
        .and_then(route_view);

    // ── 全分支可观测（本 bug 静默排查数小时，此处务必逐条落 helper 日志）──
    let decision = plan_endpoint_route(conf, default.as_ref(), endpoint_current.as_ref());
    eprintln!(
        "[wg-tunnel] endpoint 路由决策: {:?} | endpoint={} default={:?} current={:?}",
        decision, conf.peer_endpoint, default, endpoint_current
    );
    match &decision {
        EndpointRouteAction::Reuse => eprintln!(
            "[wg-tunnel] endpoint {} 已有指向物理出口的 /32 主机路由，复用",
            conf.peer_endpoint
        ),
        EndpointRouteAction::SkipNoEndpoint => eprintln!(
            "[wg-tunnel] 跳过 endpoint 路由：无法解析对端 IP（endpoint={}）",
            conf.peer_endpoint
        ),
        EndpointRouteAction::SkipNoDefault => eprintln!(
            "[wg-tunnel] 跳过 endpoint 路由：无法解析默认路由/物理网关（default={:?}）",
            default
        ),
        EndpointRouteAction::Add { .. } | EndpointRouteAction::Overwrite { .. } => {}
    }

    let actions = plan_route_actions(conf, ifname, default.as_ref(), endpoint_current.as_ref());
    eprintln!("[wg-tunnel] 路由动作计划({} 条): {:?}", actions.len(), actions);
    let mut result = apply_route_actions(&actions);

    // 规划阶段无法表达的"环境缺失"告警
    if let Some(ip) = peer_endpoint_ip(&conf.peer_endpoint) {
        if default.is_none() {
            result.warnings.push(format!(
                "⚠️ 未能解析默认路由，无法为对端 {ip} 指定物理网关；若默认路径被其它 VPN 占用，握手可能失败"
            ));
        }
    } else {
        result
            .warnings
            .push("⚠️ 无法解析对端 IP，未添加 endpoint 主机路由".to_string());
    }
    eprintln!(
        "[wg-tunnel] 路由结果: endpoint_routes={:?} warnings={:?}",
        result.endpoint_routes, result.warnings
    );
    result
}

/// 执行规划好的 route 动作，汇总告警与 endpoint 主机路由记录。
fn apply_route_actions(actions: &[RouteAction]) -> RouteApplyResult {
    let mut warnings: Vec<String> = Vec::new();
    let mut endpoint_routes: Vec<String> = Vec::new();
    let mut net_attempted = 0usize;
    let mut net_added = 0usize;

    for action in actions {
        match action {
            RouteAction::DeleteHost { ip } => {
                // 覆盖前删除被劫持路由；失败不阻塞（随后的 add 仍会尝试并给出结果）
                let _ = run_route_cmd(&["-n", "delete", "-host", ip]);
            }
            RouteAction::AddHost { ip, gateway } => {
                match run_route_cmd(&["-n", "add", "-host", ip, "-gateway", gateway]) {
                    RouteOutcome::Added => {
                        eprintln!("[wg-tunnel] endpoint 主机路由 {ip} → {gateway} ✓（物理出口）");
                        endpoint_routes.push(ip.clone());
                    }
                    RouteOutcome::Exists => {
                        eprintln!("[wg-tunnel] endpoint 主机路由 {ip} → {gateway} 已存在（复用）");
                        endpoint_routes.push(ip.clone());
                    }
                    RouteOutcome::OtherErr(e) => {
                        warnings.push(format!(
                            "⚠️ 无法为对端 {ip} 指定物理网关路由（{e}）；若默认路径被其它 VPN 占用，握手可能失败"
                        ));
                    }
                }
            }
            RouteAction::AddNet { cidr, ifname } => {
                net_attempted += 1;
                match run_route_cmd(&["-n", "add", "-net", cidr, "-interface", ifname]) {
                    RouteOutcome::Added => net_added += 1,
                    RouteOutcome::Exists => warnings.push(format!(
                        "⚠️ 路由 {cidr} 已被其它 VPN 占用（可能是 OpenVPN/Tailscale），本次未接管；\
                         如需 WG 全流量，请先断开其它 VPN，或把 AllowedIPs 改为对端具体网段"
                    )),
                    RouteOutcome::OtherErr(e) => {
                        warnings.push(format!("⚠️ 路由 {cidr} 添加失败: {e}"))
                    }
                }
            }
            RouteAction::AddNetV6 { cidr, ifname } => {
                net_attempted += 1;
                match run_route_cmd(&["-n", "add", "-inet6", "-net", cidr, "-interface", ifname]) {
                    RouteOutcome::Added => net_added += 1,
                    RouteOutcome::Exists => warnings.push(format!(
                        "⚠️ 路由 {cidr} 已被其它 VPN 占用（可能是 OpenVPN/Tailscale），本次未接管"
                    )),
                    RouteOutcome::OtherErr(e) => {
                        warnings.push(format!("⚠️ 路由 {cidr} 添加失败: {e}"))
                    }
                }
            }
        }
    }

    if net_attempted > 0 && net_added == 0 {
        warnings.push(
            "⚠️ 所有 AllowedIPs 路由均未生效——隧道虽已连接，但流量不会进入隧道".to_string(),
        );
    }
    RouteApplyResult { warnings, endpoint_routes }
}


/// 路由命令执行结果
enum RouteOutcome {
    Added,
    Exists,
    OtherErr(String),
}

/// 执行 route 命令。区分「成功 / 前缀已存在 / 其它失败」，供冲突告警使用。
///
/// 加固：**不能只看 exit code**。macOS `route add` 对已存在前缀的行为不完全一致——
/// 可能 exit 0 但 stderr 有 "File exists"，也可能非 0。故同时检查 stderr：
/// 含 "exists"（大小写不敏感）即判 Exists；stderr 非空且非预期内容也记 OtherErr
/// 并把原始 stderr 带进告警，便于定位（避免误判 Added 掩盖真实冲突）。
fn run_route_cmd(args: &[&str]) -> RouteOutcome {
    match std::process::Command::new("route").args(args).output() {
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stderr_trim = stderr.trim();
            let lower = stderr_trim.to_lowercase();
            let looks_exists = lower.contains("exists") || lower.contains("already in table");
            if looks_exists {
                eprintln!("[wg-tunnel] route {} 已存在（stderr: {}）", args.join(" "), stderr_trim);
                return RouteOutcome::Exists;
            }
            if out.status.success() && stderr_trim.is_empty() {
                eprintln!("[wg-tunnel] route {} ✓", args.join(" "));
                RouteOutcome::Added
            } else if out.status.success() {
                // exit 0 但 stderr 有非预期内容——保守记 OtherErr 便于排查
                eprintln!(
                    "[wg-tunnel] route {} exit 0 但 stderr 非空: {}",
                    args.join(" "),
                    stderr_trim
                );
                RouteOutcome::OtherErr(stderr_trim.to_string())
            } else {
                eprintln!("[wg-tunnel] route {} 失败: {}", args.join(" "), stderr_trim);
                RouteOutcome::OtherErr(if stderr_trim.is_empty() {
                    format!("exit status {}", out.status)
                } else {
                    stderr_trim.to_string()
                })
            }
        }
        Err(e) => {
            eprintln!("[wg-tunnel] route {} 执行失败: {}", args.join(" "), e);
            RouteOutcome::OtherErr(e.to_string())
        }
    }
}

/// 从 "host:port" / "[v6]:port" / "host" 解析出纯 IP 部分（忽略端口）。
fn peer_endpoint_ip(endpoint: &str) -> Option<String> {
    let ep = endpoint.trim();
    if ep.is_empty() {
        return None;
    }
    // [v6]:port
    if let Some(rest) = ep.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return Some(rest[..end].to_string());
        }
    }
    // 纯 v6（多个冒号且无方括号）→ 无端口
    if ep.matches(':').count() > 1 {
        return Some(ep.to_string());
    }
    // host:port → 取 host
    Some(ep.split(':').next().unwrap_or(ep).to_string())
}

/// 系统默认路由的出口（物理网关 + 接口）。
/// 注意：取的是 `default`（如 `192.168.1.1 en0`），**不是** `0/1` 半默认——
/// 后者在装了 OpenVPN/Tailscale 的机器上指向 VPN 隧道，用它会把 endpoint 包
/// 送进错误的出口。
fn default_route() -> Option<RouteView> {
    route_view("default")
}

/// 查询到达某目标（host IP 或 "default"）的当前路由出口。
/// 解析 `route -n get <target>` 的 `gateway:` 与 `interface:` 字段。
fn route_view(target: &str) -> Option<RouteView> {
    let out = std::process::Command::new("route")
        .args(["-n", "get", target])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut gateway = None;
    let mut interface = None;
    let mut destination = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("gateway:") {
            let v = rest.trim();
            if !v.is_empty() {
                gateway = Some(v.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("interface:") {
            let v = rest.trim();
            if !v.is_empty() {
                interface = Some(v.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("destination:") {
            let v = rest.trim();
            if !v.is_empty() {
                destination = Some(v.to_string());
            }
        }
    }
    if gateway.is_none() && interface.is_none() && destination.is_none() {
        return None;
    }
    Some(RouteView { gateway, interface, destination })
}

/// 路由计划 sidecar：helper 把路由结果写入 `{conf}.routes.json`，主进程读取后
/// 面板显示告警、并据此在 disconnect 时清理 endpoint 主机路由。
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct RoutePlan {
    #[serde(rename = "routeWarnings", default)]
    pub route_warnings: Vec<String>,
    /// 本次实际添加的 endpoint 主机路由 host 列表（走物理网关，不随接口销毁，
    /// disconnect 需显式删除）。见 add_allowed_routes / RouteApplyResult。
    #[serde(rename = "endpointRoutes", default)]
    pub endpoint_routes: Vec<String>,
}

/// sidecar 路径：唯一负责从 conf 路径派生 sidecar 全路径的地方。
/// 调用方一律用它的返回值作为 `read_route_plan` / `write_route_plan` 的入参。
pub fn route_plan_path(conf_path: &str) -> String {
    format!("{}.routes.json", conf_path)
}

/// 写 sidecar 路由结果。
/// **入参是 sidecar 全路径**（由 `route_plan_path` 生成），本函数直接写入、不拼接后缀。
/// 与 `read_route_plan` 语义严格一致：两者都接收 sidecar 全路径。
/// （helper 调用：`write_route_plan(&route_plan_path(conf_path), &plan)`）
pub fn write_route_plan(sidecar_path: &str, plan: &RoutePlan) {
    if let Ok(text) = serde_json::to_string(plan) {
        let _ = std::fs::write(sidecar_path, text);
    }
}

/// 读 sidecar 路由告警（不存在/损坏时返回空）。
/// **入参是 sidecar 全路径**（由 `route_plan_path` 生成），本函数直接读取、**不再拼接后缀**。
/// 历史 bug：旧实现内部又调了一次 `route_plan_path`，于是实际读
/// `xxx.json.routes.json.routes.json` → 永远读不到 → routeWarnings 恒为空。
/// 语义契约：read/write 都接收 sidecar 全路径，派生只发生在 `route_plan_path`。
pub fn read_route_plan(sidecar_path: &str) -> RoutePlan {
    std::fs::read_to_string(sidecar_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

// ────────────────────────────────────────────────────────────────────────────
// 主进程入口：在自身进程内异步运行隧道转发
// ────────────────────────────────────────────────────────────────────────────

/// 主进程内运行隧道：接收辅助进程创建的 TUN fd，构造 AsyncDevice，
/// 在 tokio task 中运行 boringtun 转发循环。状态通过内存 Arc 共享。
///
/// 配置以**已解析的 `TunnelConfig` 传入**（不再是 conf_path）——消除「主进程
/// 删 conf 文件」与「任务读 conf」之间的调度竞态（旧实现任务体首行
/// `TunnelConfig::load` 才读文件，而 connect() 在 spawn 后的同步段无 await 就让出，
/// 多线程 runtime 下删除常先于读取 → 必现 `读取配置文件失败: No such file`）。
/// `route_sidecar_path` 同样在删除前算好传入，读 helper 写的路由告警。
///
/// fd 所有权：入参用 `OwnedFd` 显式持有所有权（而非裸 `RawFd`）。
/// tun2 以 `raw_fd` 接管时关闭 `close_fd_on_drop`，改由本函数的 `_tun_fd_owner`
/// 负责在函数返回/任务被 abort（future drop）时关闭 fd——确保 disconnect()
/// 的 abort 能真正释放 fd → 接口销毁 → 路由随之回收。
pub async fn run_tunnel_in_process(
    conf: TunnelConfig,
    route_sidecar_path: &str,
    tun_fd: std::os::fd::OwnedFd,
    status: Arc<Mutex<TunnelStatus>>,
) -> Result<(), String> {
    // 节点诊断：写 stderr（进 helper/桌面日志）+ TunnelStatus.log（镜像面板）。
    // 逐个关键节点打点，用于定位「卡在哪一步」。任何 `?` 提前返回也会因此带上上下文。
    macro_rules! node {
        ($($arg:tt)*) => {{
            let m = format!("[wg-task] {}", format!($($arg)*));
            eprintln!("{}", m);
            if let Ok(mut s) = status.lock() {
                s.log.push(m);
                if s.log.len() > MAX_LOG_LINES {
                    let n = s.log.len() - MAX_LOG_LINES;
                    s.log.drain(0..n);
                }
            }
        }};
    }    node!("进入 run_tunnel_in_process（fd={}, endpoint={}）", tun_fd.as_raw_fd(), conf.peer_endpoint);

    let raw_fd = tun_fd.as_raw_fd();
    let (tun_ip, _netmask, tun_mtu) = conf.tun_config();
    let _ = tun_mtu;

    // ── 自实现 TUN 设备（绕开 tun2 split.rs:124 越界 panic）──
    // 不再用 tun2::create_as_async（其读路径 utun 无数据时 read 返回 0 → &buf[4..0] panic）。
    // TunDevice 用 AsyncFd<OwnedFd> 直接异步读写 + 显式处理 macOS utun 的 4 字节 AF 头，
    // 并**接管 fd 所有权**：drop 时关闭 fd → 接口销毁（等价原 _tun_fd_owner 语义）。
    node!("TunDevice::new 前（addr={} mtu={}）", tun_ip, tun_mtu);
    let tun_device = TunDevice::new(tun_fd)
        .map_err(|e| format!("从 fd 构造 TUN 设备失败: {}", e))?;
    node!("TunDevice::new 成功（独立读线程 libc::read + channel，绕开 tun2 split.rs）");

    // 反查真实接口名（utunN）写入状态，供 UI 展示"实际生效地址以系统接口为准"
    let real_ifname = tun_ifname_from_fd(raw_fd).ok();
    node!("接口名解析: {:?}", real_ifname);

    // 读取 helper 写入的路由告警 sidecar；读完即删（临时产物，避免 /tmp 累积）
    let route_plan = read_route_plan(route_sidecar_path);
    let _ = std::fs::remove_file(route_sidecar_path);

    node!("build_tunnel 前（解析密钥 + 连 UDP）");
    let (mut tunn, socket) = conf.build_tunnel().await?;
    node!("build_tunnel 成功");

    // 初始握手
    let mut hs_buf = [0u8; 148];
    if let TunnResult::WriteToNetwork(packet) = tunn.format_handshake_initiation(&mut hs_buf, false)
    {
        let _ = socket.send(packet).await;
        node!("已发送握手初始化包（{} 字节）", packet.len());
    } else {
        node!("format_handshake_initiation 未产出数据包（异常）");
    }

    {
        let mut s = status.lock().unwrap();
        // ── 诚实状态（缺陷2修复）：握手完成前**不置 connected=true** ──
        // 旧实现在这里立即 connected=true，但此刻只发出握手初始化包、握手尚未完成
        // （latestHandshake=null、bytesSent=0），随后对端无响应会 CONNECTION_EXPIRED
        // 自杀——用户看到"已连接"却什么都访问不了，无从排查（本次事故核心教训）。
        // 改为 handshaking=true，真正的 connected 由 forwarding_loop 检测到握手成功后置位。
        s.connected = false;
        s.handshaking = true;
        s.handshake_failed = false;
        s.retry_count = 0;
        s.link_state = "connecting".to_string();
        s.tun_interface = real_ifname;
        s.route_warnings = route_plan.route_warnings.clone();
        s.endpoint_routes = route_plan.endpoint_routes.clone();
        s.log.push(format!(
            "正在连接 WireGuard: {} -> {}",
            conf.config_name, conf.peer_endpoint
        ));
        s.log.push(format!(
            "已创建隧道接口并发出握手初始化，等待与 {} 握手…",
            conf.peer_endpoint
        ));
        // 路由告警同步进面板日志 + 桌面日志
        for w in &route_plan.route_warnings {
            s.log.push(w.clone());
            log::warn!("[WG] {}", w);
        }
    }

    // 移交 conf 给转发循环（重连时需重新解析 endpoint / 重建 socket）
    node!("进入 forwarding_loop（转发主循环起点）");
    let status_for_loop = status.clone();
    forwarding_loop(tunn, tun_device, socket, status_for_loop, conf).await;
    node!("forwarding_loop 已返回");
    // 循环退出/任务结束：TunDevice drop → 关闭 fd → 接口销毁 → 路由由内核回收
    Ok(())
}

/// 刷新 endpoint 主机路由（网络变化致网关变更后，旧 host 路由失效）。
/// 需 root：走免密 `sudo -n <本程序> wg-route-set`（先删后加）。best-effort，失败仅记日志。
fn refresh_endpoint_route(host: &str, gateway: &str, status: &Arc<Mutex<TunnelStatus>>) {
    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().to_string(),
        Err(e) => {
            if let Ok(mut s) = status.lock() {
                s.log.push(format!("⚠️ 无法定位程序路径以刷新 endpoint 路由: {}", e));
            }
            return;
        }
    };
    match std::process::Command::new("sudo")
        .args(["-n", &exe, "wg-route-set", "--host", host, "--gateway", gateway])
        .output()
    {
        Ok(o) if o.status.success() => {
            if let Ok(mut s) = status.lock() {
                s.log
                    .push(format!("已按新网关刷新 endpoint 主机路由 {} → {}", host, gateway));
            }
        }
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            if let Ok(mut s) = status.lock() {
                s.log.push(format!(
                    "⚠️ 刷新 endpoint 主机路由失败（{}）；网络变化后握手可能受影响",
                    stderr.trim()
                ));
            }
        }
        Err(e) => {
            if let Ok(mut s) = status.lock() {
                s.log.push(format!("⚠️ 刷新 endpoint 主机路由执行失败: {}", e));
            }
        }
    }
}

/// 隧道转发主循环（健壮性核心）：
/// - **断线不退出**：握手超时/失败转入指数退避持续重试（P0-1），仅用户 disconnect 终止
/// - **链路存活自愈**：握手成功后持续监控 `stats().0`；超 REKEY_AFTER 主动重键，
///   超 SESSION_EXPIRED 判链路断→转 reconnecting 并重连（P0-2，杜绝"假活"）
/// - **网络变化响应**：每 LIVENESS_INTERVAL 比对默认路由指纹；变化则重建 socket +
///   重新解析 endpoint + 刷新 endpoint 主机路由（P0-3/P0-4）
/// - **瞬时错误容忍**：TUN/UDP 读写错误分类，瞬时重试计数，仅致命才退出（P1-6）
async fn forwarding_loop(
    mut tunn: Tunn,
    mut tun_device: TunDevice,
    mut socket: tokio::net::UdpSocket,
    status: Arc<Mutex<TunnelStatus>>,
    conf: TunnelConfig,
) {
    // ── 缓冲区（对照官方 boringtun src_buf/dst_buf 分离设计）──
    // 官方事件循环为每个线程分配 `src_buf`（读源：TUN 或 UDP）与 `dst_buf`（输出：
    // encapsulate/decapsulate 的目标），二者**严格分离**、互不重叠。
    // 旧实现让 decapsulate 的输出复用 TUN 读缓冲 `tun_read_buf`（src==dst 别名），
    // 是「握手成功但数据面不通」的根因之一：WriteToTunnelV4/V6 的 pkt 指向该缓冲，
    // 与 select! 另一分支的 TUN 读互相覆盖。现分离为独立缓冲。
    let mut tun_read_buf = [0u8; TUN_MTU];   // src：TUN 读入的明文 IP 包
    let mut tun_write_buf = [0u8; TUN_MTU];  // dst：decapsulate 解出的明文（待写回 TUN）
    let mut wg_encap_buf = [0u8; WG_BUF];    // dst：encapsulate 加密输出（待发 UDP）
    let mut udp_recv_buf = [0u8; WG_BUF];    // src：UDP 收到的密文

    let mut keepalive_timer = tokio::time::interval(tokio::time::Duration::from_secs(25));
    keepalive_timer.tick().await; // skip immediate first tick
    let mut liveness_timer = tokio::time::interval(LIVENESS_INTERVAL);
    liveness_timer.tick().await; // skip immediate first tick

    // ── 状态机局部变量 ──
    let mut bytes_sent: u64 = 0;
    let mut bytes_received: u64 = 0;
    let mut handshake_done = false;
    let mut first_deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
    let mut retry_count: u32 = 0;
    let mut next_retry_at: Option<tokio::time::Instant> = None;
    let mut transient_tun_errs: u32 = 0;
    let mut transient_udp_errs: u32 = 0;
    let mut net_sig = default_route_signature();
    let mut tun_write_fails: u32 = 0;
    let mut recoveries: u32 = 0;

    macro_rules! add_log {
        ($msg:expr) => {{
            if let Ok(mut s) = status.lock() {
                s.log.push($msg);
                if s.log.len() > MAX_LOG_LINES {
                    let drain_to = s.log.len() - MAX_LOG_LINES;
                    s.log.drain(0..drain_to);
                }
            }
        }};
    }

    // 发送一次握手初始化
    macro_rules! do_handshake {
        () => {{
            let mut buf = [0u8; 148];
            if let TunnResult::WriteToNetwork(packet) =
                tunn.format_handshake_initiation(&mut buf, false)
            {
                if let Err(e) = socket.send(packet).await {
                    add_log!(format!("握手包发送失败: {}", e));
                }
            }
        }};
    }

    // TUN 写失败不可静默（缺陷：旧代码 `let _ =` 吞掉 → "包进隧道却写不回 TUN"无日志）。
    // 限流：每类错误最多记 FAIL_LOG_LIMIT 条，避免刷屏。
    macro_rules! write_tun_logged {
        ($expr:expr) => {{
            match $expr {
                Ok(_) => {}
                Err(e) => {
                    if tun_write_fails < FAIL_LOG_LIMIT {
                        tun_write_fails += 1;
                        add_log!(format!(
                            "⚠️ 写 TUN 失败（{}/{}）: {}",
                            tun_write_fails, FAIL_LOG_LIMIT, e
                        ));
                    }
                }
            }
        }};
    }

    // 进入"重连中"：置状态 + 立即安排一次握手重试（保留接口与 fd）。
    // 注意：不在此重置 retry_count——重连风暴时退避应单调增长，仅握手成功才归零。
    macro_rules! enter_reconnecting {
        ($reason:expr) => {{
            if let Ok(mut s) = status.lock() {
                s.connected = false;
                s.handshaking = true;
                s.link_state = "reconnecting".to_string();
            }
            add_log!(format!("🔄 {}，正在重连…", $reason));
            handshake_done = false;
            first_deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
            next_retry_at = Some(tokio::time::Instant::now());
        }};
    }

    // 重建 UDP socket（重新解析 endpoint）
    macro_rules! rebuild_socket {
        () => {{
            match connect_udp(&conf.peer_endpoint).await {
                Ok(ns) => {
                    socket = ns;
                    true
                }
                Err(e) => {
                    add_log!(format!("重建 UDP socket 失败: {}", e));
                    false
                }
            }
        }};
    }

    // 自动恢复（P1-6 守护）：致命错误/瞬时超限时，在进程内重建 socket + Tunn 重试，
    // 上限 MAX_RECOVERIES，避免无限重启风暴。接口真死（TUN fd 失效）时重建无效，
    // 会迅速达到上限并退出。
    macro_rules! fatal_exit {
        ($why:expr) => {{
            recoveries += 1;
            if recoveries > MAX_RECOVERIES {
                add_log!(format!(
                    "{}；已达自动恢复上限（{} 次），停止隧道任务",
                    $why, MAX_RECOVERIES
                ));
                break;
            }
            add_log!(format!(
                "{}；自动恢复（{}/{}）…",
                $why, recoveries, MAX_RECOVERIES
            ));
            match conf.build_tunnel().await {
                Ok((t, s)) => {
                    tunn = t;
                    socket = s;
                }
                Err(e) => add_log!(format!("自动恢复重建失败: {}", e)),
            }
            enter_reconnecting!("自动恢复");
        }};
    }

    loop {
        // 协作式关闭：disconnect 置 shutdown=true → 本迭代干净退出，
        // 使 tun_device/tunn/socket/_tun_fd_owner 依次 drop（fd 关闭 → 接口销毁）。
        if status.lock().map(|s| s.shutdown).unwrap_or(false) {
            add_log!("收到断开信号，隧道任务退出".to_string());
            break;
        }
        tokio::select! {
            read_result = tun_device.read(&mut tun_read_buf) => {
                match read_result {
                    Ok(n) if n >= 20 => {
                        transient_tun_errs = 0;
                        let ip_packet = &tun_read_buf[..n];
                        match tunn.encapsulate(ip_packet, &mut wg_encap_buf) {
                            TunnResult::WriteToNetwork(encrypted) => {
                                if let Err(e) = socket.send(encrypted).await {
                                    add_log!(format!("发送加密包失败: {}", e));
                                    if classify_io_error(&e) == ErrClass::NetworkDown {
                                        enter_reconnecting!("网络不可达");
                                    }
                                } else {
                                    bytes_sent += encrypted.len() as u64;
                                }
                            }
                            TunnResult::Err(e) => add_log!(format!("encapsulate 错误: {:?}", e)),
                            _ => {}
                        }
                    }
                    Ok(_) => { transient_tun_errs = 0; }
                    Err(e) => {
                        match classify_io_error(&e) {
                            ErrClass::Transient => {
                                transient_tun_errs += 1;
                                add_log!(format!("TUN 读取瞬时错误（{}/{}）: {}", transient_tun_errs, TRANSIENT_ERR_LIMIT, e));
                                if transient_tun_errs >= TRANSIENT_ERR_LIMIT {
                                    fatal_exit!("TUN 读取连续瞬时错误超限");
                                }
                            }
                            ErrClass::NetworkDown => enter_reconnecting!("TUN 网络不可达"),
                            ErrClass::Fatal => {
                                fatal_exit!(format!("TUN 读取致命错误: {}", e));
                            }
                        }
                    }
                }
            }

            recv_result = socket.recv_from(&mut udp_recv_buf) => {
                match recv_result {
                    Ok((n, _)) if n > 0 => {
                        transient_udp_errs = 0;
                        let datagram = &udp_recv_buf[..n];
                        bytes_received += n as u64;
                        // dst 用独立的 tun_write_buf（不与 tun_read_buf 别名）
                        match tunn.decapsulate(None, datagram, &mut tun_write_buf) {
                            TunnResult::WriteToNetwork(response_pkt) => {
                                if let Err(e) = socket.send(response_pkt).await {
                                    add_log!(format!("发送解密响应失败: {}", e));
                                    if classify_io_error(&e) == ErrClass::NetworkDown {
                                        enter_reconnecting!("对端不可达（发送解密响应失败）");
                                    }
                                } else {
                                    bytes_sent += response_pkt.len() as u64;
                                }
                                drain_decapsulate(&mut tunn, &socket, &mut tun_device, &mut tun_write_buf, &status, &mut bytes_sent).await;
                            }
                            TunnResult::WriteToTunnelV4(pkt, _) => {
                                write_tun_logged!(tun_device.write(pkt).await);
                            }
                            TunnResult::WriteToTunnelV6(pkt, _) => {
                                write_tun_logged!(tun_device.write(pkt).await);
                            }
                            TunnResult::Err(e) => add_log!(format!("decapsulate 错误: {:?}", e)),
                            TunnResult::Done => {}
                        }
                    }
                    Ok(_) => { transient_udp_errs = 0; }
                    Err(e) => {
                        match classify_io_error(&e) {
                            ErrClass::NetworkDown => {
                                // ICMP 端口不可达等 → 触发重连（而非仅记日志）
                                enter_reconnecting!("对端不可达");
                            }
                            ErrClass::Transient => {
                                transient_udp_errs += 1;
                                add_log!(format!("UDP 接收瞬时错误（{}/{}）: {}", transient_udp_errs, TRANSIENT_ERR_LIMIT, e));
                                if transient_udp_errs >= TRANSIENT_ERR_LIMIT {
                                    fatal_exit!("UDP 接收连续瞬时错误超限");
                                }
                            }
                            ErrClass::Fatal => {
                                fatal_exit!(format!("UDP 接收致命错误: {}", e));
                            }
                        }
                    }
                }
            }

            _ = keepalive_timer.tick() => {
                // 已在握手中/重连中才主动发握手；已连接时交由 update_timers 自动
                // 保活/重键（避免每 25s 无谓重握手造成抖动）
                if !handshake_done {
                    do_handshake!();
                }
                let mut timer_buf = [0u8; 148];
                if let TunnResult::WriteToNetwork(packet) = tunn.update_timers(&mut timer_buf) {
                    if let Err(e) = socket.send(packet).await {
                        add_log!(format!("keepalive/定时包发送失败: {}", e));
                        if classify_io_error(&e) == ErrClass::NetworkDown {
                            enter_reconnecting!("网络不可达（keepalive 失败）");
                        }
                    }
                }
            }

            _ = liveness_timer.tick() => {
                // TUN 读路径诊断（每 3s 一次）：确认 read 是否被调用 / 返回值分布
                {
                    let (reads, errs) = tun_device.diag_snapshot();
                    add_log!(format!(
                        "[diag] TUN read(线程): 调用={} err={} | rx={} tx={}",
                        reads, errs, bytes_received, bytes_sent
                    ));
                }
                // ── (a) 网络变化检测（默认路由指纹）──
                let sig = default_route_signature();
                if sig != net_sig {
                    let old = net_sig.clone();
                    net_sig = sig.clone();
                    add_log!(format!(
                        "检测到网络变化（默认路由 {:?} → {:?}），重建连接",
                        old, sig
                    ));
                    if rebuild_socket!() {
                        if let Some((gw, _iface)) = sig.as_ref() {
                            if let Some(host) = peer_endpoint_ip(&conf.peer_endpoint) {
                                refresh_endpoint_route(&host, gw, &status);
                            }
                        }
                    }
                    enter_reconnecting!("网络变化");
                }

                // ── (b) 链路存活 / 重键 / 首次握手超时 ──
                let since = tunn.stats().0;
                if handshake_done {
                    if is_session_expired(since, SESSION_EXPIRED) {
                        enter_reconnecting!("链路中断（会话超时）");
                    } else if needs_rehandshake(since) {
                        do_handshake!(); // 主动重键（官方 REKEY_AFTER_TIME）
                    }
                } else if next_retry_at.is_none()
                    && tokio::time::Instant::now() >= first_deadline
                {
                    // 首次握手超时：报提示（保留可执行排查），但**不退出**，转入重试
                    if let Ok(mut s) = status.lock() {
                        s.connected = false;
                        s.handshaking = true;
                        s.handshake_failed = true;
                        s.log.push(handshake_failure_hint(&conf.peer_endpoint));
                    }
                    log::warn!("[WG] 首次握手超时，转入后台重试: {}", conf.peer_endpoint);
                    next_retry_at = Some(tokio::time::Instant::now());
                    retry_count = 0;
                }

                // ── (c) 退避重试调度 ──
                if let Some(at) = next_retry_at {
                    if tokio::time::Instant::now() >= at {
                        do_handshake!();
                        retry_count += 1;
                        let delay = backoff_delay(retry_count);
                        next_retry_at = Some(tokio::time::Instant::now() + delay);
                        if let Ok(mut s) = status.lock() {
                            s.connected = false;
                            s.handshaking = true;
                            s.retry_count = retry_count;
                            s.link_state = "reconnecting".to_string();
                        }
                        add_log!(format!(
                            "第 {} 次握手重试，{}s 后重试…",
                            retry_count,
                            delay.as_secs()
                        ));
                    }
                }

                // ── (d) 握手成功检测 ──
                if !handshake_done && since.is_some() {
                    handshake_done = true;
                    retry_count = 0;
                    recoveries = 0;
                    next_retry_at = None;
                    if let Ok(mut s) = status.lock() {
                        s.connected = true;
                        s.handshaking = false;
                        s.handshake_failed = false;
                        s.retry_count = 0;
                        s.link_state = "up".to_string();
                        s.connected_since = Some(chrono::Utc::now().to_rfc3339());
                        s.latest_handshake = Some(chrono::Utc::now().to_rfc3339());
                        s.log.push(format!("✅ 已与对端 {} 握手成功，隧道可用", conf.peer_endpoint));
                    }
                    log::info!("[WG] 握手成功: {}", conf.peer_endpoint);
                }
                // 已握手：刷新"最近握手"时间戳（UI 用）
                if handshake_done && since.map(|d| d.as_secs() < 5).unwrap_or(false) {
                    if let Ok(mut s) = status.lock() {
                        s.latest_handshake = Some(chrono::Utc::now().to_rfc3339());
                    }
                }
            }
        }

        if let Ok(mut s) = status.lock() {
            s.bytes_sent = bytes_sent;
            s.bytes_received = bytes_received;
        }
    }

    if let Ok(mut s) = status.lock() {
        s.bytes_sent = bytes_sent;
        s.bytes_received = bytes_received;
        s.connected = false;
        s.handshaking = false;
        s.link_state = "down".to_string();
        // 转发循环退出原因（本层兜底；上层 spawn wrapper 还会再写一条汇聚日志）：
        // shutdown 信号 = 用户主动断开；否则 = 循环自行退出（致命错误/恢复超限等）。
        let why = if s.shutdown { "收到断开信号" } else { "转发循环结束（非断开信号）" };
        s.log.push(format!("隧道转发循环退出：{}", why));
    }
}

async fn drain_decapsulate(
    tunn: &mut Tunn,
    socket: &tokio::net::UdpSocket,
    tun_device: &TunDevice,
    buf: &mut [u8],
    status: &Arc<Mutex<TunnelStatus>>,
    bytes_sent: &mut u64,
) {
    loop {
        match tunn.decapsulate(None, &[], buf) {
            TunnResult::WriteToNetwork(pkt) => {
                if let Err(e) = socket.send(pkt).await {
                    if let Ok(mut s) = status.lock() {
                        s.log.push(format!("drain 发送失败: {}", e));
                    }
                } else {
                    *bytes_sent += pkt.len() as u64;
                }
            }
            TunnResult::WriteToTunnelV4(pkt, _) => {
                if let Err(e) = tun_device.write(pkt).await {
                    if let Ok(mut s) = status.lock() {
                        s.log.push(format!("⚠️ drain 写 TUN 失败: {}", e));
                    }
                }
            }
            TunnResult::WriteToTunnelV6(pkt, _) => {
                if let Err(e) = tun_device.write(pkt).await {
                    if let Ok(mut s) = status.lock() {
                        s.log.push(format!("⚠️ drain 写 TUN 失败: {}", e));
                    }
                }
            }
            TunnResult::Done => break,
            _ => break,
        }
    }
}

/// 首次握手超时时的可执行排查提示（缺陷2：用户看到"已连接"却无从下手）。
/// 提取为纯函数便于单测（文案是本次事故的核心交付之一，必须稳定可测）。
fn handshake_failure_hint(peer_endpoint: &str) -> String {
    let port = peer_endpoint.rsplit(':').next().unwrap_or("端口");
    format!(
        "❌ 握手失败：无法与 {} 建立连接。请检查：\
         ①VPS 云安全组是否放行 UDP {}（WireGuard 用 UDP，极常见漏配）\
         ②VPS 上 WG 服务是否运行 \
         ③客户端 peerPublicKey 与 VPS 上的配置是否匹配",
        peer_endpoint, port
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with(address: Option<&str>, allowed: Option<&str>) -> TunnelConfig {
        TunnelConfig {
            config_id: "c1".into(),
            config_name: "t".into(),
            private_key: "x".into(),
            peer_public_key: "y".into(),
            peer_endpoint: "1.2.3.4:51820".into(),
            preshared_key: None,
            address: address.map(|s| s.to_string()),
            mtu: Some(1420),
            peer_allowed_ips: allowed.map(|s| s.to_string()),
            dns: None,
        }
    }

    /// netmask 由 CIDR 前缀计算（旧实现硬编码 255.255.255.0 是 bug 根因之一）
    #[test]
    fn netmask_derived_from_cidr_prefix() {
        assert_eq!(cfg_with(Some("172.0.0.2/32"), None).tun_config().1, "255.255.255.255");
        assert_eq!(cfg_with(Some("10.0.0.2/24"), None).tun_config().1, "255.255.255.0");
        assert_eq!(cfg_with(Some("10.0.0.2/30"), None).tun_config().1, "255.255.255.252");
        assert_eq!(cfg_with(Some("10.0.0.2/16"), None).tun_config().1, "255.255.0.0");
        assert_eq!(cfg_with(Some("10.0.0.2/8"), None).tun_config().1, "255.0.0.0");
        // 无前缀 → 默认 /32（point-to-point 单地址）
        assert_eq!(cfg_with(Some("172.0.0.2"), None).tun_config().1, "255.255.255.255");
    }

    #[test]
    fn tun_ip_is_address_without_prefix() {
        assert_eq!(cfg_with(Some("172.0.0.2/32"), None).tun_config().0, "172.0.0.2");
        assert_eq!(cfg_with(None, None).tun_config().0, "10.0.0.2");
    }

    /// allowed_routes 解析：逗号/分号/空白分隔，剔除空项与不带前缀的项
    #[test]
    fn allowed_routes_parsing() {
        let c = cfg_with(Some("172.0.0.2/32"), Some("0.0.0.0/0"));
        assert_eq!(c.allowed_routes(), vec!["0.0.0.0/0"]);
        let c = cfg_with(None, Some("10.0.0.0/24, 192.168.1.0/24;172.16.0.0/12"));
        assert_eq!(c.allowed_routes(), vec!["10.0.0.0/24", "192.168.1.0/24", "172.16.0.0/12"]);
        // 空 / None / 无前缀项被剔除
        assert!(cfg_with(None, None).allowed_routes().is_empty());
        assert!(cfg_with(None, Some("")).allowed_routes().is_empty());
        assert!(cfg_with(None, Some("not-a-cidr, , ")).allowed_routes().is_empty());
    }

    #[test]
    fn ipv6_detection() {
        assert!(is_ipv6_cidr("::/0"));
        assert!(is_ipv6_cidr("2001:db8::/32"));
        assert!(!is_ipv6_cidr("0.0.0.0/0"));
        assert!(!is_ipv6_cidr("10.0.0.0/24"));
    }

    #[test]
    fn peer_endpoint_ip_parsing() {
        assert_eq!(peer_endpoint_ip("203.56.169.105:51820").as_deref(), Some("203.56.169.105"));
        assert_eq!(peer_endpoint_ip("203.56.169.105").as_deref(), Some("203.56.169.105"));
        assert_eq!(peer_endpoint_ip("[2001:db8::1]:51820").as_deref(), Some("2001:db8::1"));
        assert_eq!(peer_endpoint_ip("2001:db8::1").as_deref(), Some("2001:db8::1"));
        assert_eq!(peer_endpoint_ip("").as_deref(), None);
        assert_eq!(peer_endpoint_ip("  ").as_deref(), None);
    }

    /// route sidecar：写→读往返（**用 sidecar 全路径**，与生产语义一致）；
    /// 文件不存在时返回空（不 panic）
    #[test]
    fn route_plan_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("x.json");
        let conf_s = conf.to_string_lossy().to_string();
        let sidecar = route_plan_path(&conf_s);
        // 不存在 → 空
        assert!(read_route_plan(&sidecar).route_warnings.is_empty());
        let plan_in = RoutePlan {
            route_warnings: vec!["⚠️ 前缀被占用".to_string(), "w2".to_string()],
            endpoint_routes: vec!["203.56.169.105".to_string()],
        };
        write_route_plan(&sidecar, &plan_in);
        let plan = read_route_plan(&sidecar);
        assert_eq!(plan.route_warnings.len(), 2);
        assert!(plan.route_warnings[0].contains("被占用"));
        assert_eq!(plan.endpoint_routes, vec!["203.56.169.105"]);
    }

    /// 回归（本 bug 形态）：helper 用 `write_route_plan(&route_plan_path(conf))` 写、
    /// 主进程用 `read_route_plan(&route_plan_path(conf))` 读，必须读到内容。
    /// 旧实现 read_route_plan 内部二次拼接 → 读 `x.json.routes.json.routes.json` → 空。
    #[test]
    fn read_route_plan_full_sidecar_path_regression() {
        let dir = tempfile::tempdir().unwrap();
        let conf_s = dir.path().join("supertool-wg-9.json").to_string_lossy().to_string();
        // helper 侧写入（与 run_tunnel 一致：先派生 sidecar 全路径）
        let sidecar = route_plan_path(&conf_s);
        write_route_plan(
            &sidecar,
            &RoutePlan {
                route_warnings: vec![
                    "⚠️ 路由 0.0.0.0/1 已被其它 VPN 占用".to_string(),
                    "⚠️ 路由 128.0.0.0/1 已被其它 VPN 占用".to_string(),
                    "⚠️ 所有 AllowedIPs 路由均未生效——隧道虽已连接，但流量不会进入隧道".to_string(),
                ],
                endpoint_routes: vec!["203.56.169.105".to_string()],
            },
        );
        // 主进程侧读取（与 run_tunnel_in_process 一致：传 sidecar 全路径）
        let plan = read_route_plan(&sidecar);
        assert_eq!(
            plan.route_warnings.len(),
            3,
            "传入 sidecar 全路径必须能读到 helper 写入的告警（本 bug 的判定点）"
        );
        assert!(plan.route_warnings[0].contains("被其它 VPN 占用"));
        // 反向确认：传 conf 路径（错误用法）读不到——写死这个语义边界，防回归
        assert!(
            read_route_plan(&conf_s).route_warnings.is_empty(),
            "read_route_plan 接收的是 sidecar 全路径，传 conf 路径应为空"
        );
    }

    /// 反序列化：conf JSON 用 camelCase peerAllowedIPs；缺失时不报错（default）
    #[test]
    fn deserialize_peer_allowed_ips_camelcase() {
        let json = r#"{"configId":"c","configName":"n","privateKey":"p","peerPublicKey":"k","peerEndpoint":"e:1","address":"172.0.0.2/32","mtu":1420,"peerAllowedIPs":"0.0.0.0/0"}"#;
        let c: TunnelConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.peer_allowed_ips.as_deref(), Some("0.0.0.0/0"));
        assert_eq!(c.tun_config().1, "255.255.255.255");
        // 旧 conf（无该字段）也能解析
        let json2 = r#"{"configId":"c","configName":"n","privateKey":"p","peerPublicKey":"k","peerEndpoint":"e:1"}"#;
        let c2: TunnelConfig = serde_json::from_str(json2).unwrap();
        assert_eq!(c2.peer_allowed_ips, None);
    }

    /// 竞态修复契约：connect() 用同一 conf_json 字符串在后端解析出 TunnelConfig（内存传入
    /// 任务），与 helper 从文件读到的配置等价——任务不再依赖 conf 文件存活。
    #[test]
    fn config_from_json_matches_file_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("race.json");
        let conf_json = serde_json::json!({
            "configId": "id1", "configName": "nm", "privateKey": "p", "peerPublicKey": "k",
            "peerEndpoint": "203.56.169.105:51820", "presharedKey": null,
            "address": "172.0.0.2/32", "mtu": 1420, "peerAllowedIPs": "0.0.0.0/0",
        });
        let text = conf_json.to_string();
        std::fs::write(&conf, &text).unwrap();
        // helper 侧：从文件读
        let from_file = TunnelConfig::load(&conf.to_string_lossy()).unwrap();
        // connect 侧：从同一字符串解析（删除文件后依然可用）
        std::fs::remove_file(&conf).unwrap();
        let from_mem: TunnelConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(from_mem.peer_endpoint, from_file.peer_endpoint);
        assert_eq!(from_mem.allowed_routes(), from_file.allowed_routes());
        assert_eq!(from_mem.peer_allowed_ips, from_file.peer_allowed_ips);
        assert_eq!(
            from_mem.tun_config().1,
            from_file.tun_config().1,
            "内存配置与文件配置的 netmask 应一致"
        );
    }

    /// 缺陷2：握手失败提示必须含三项可执行排查（UDP/端口、VPS 服务、公钥匹配），
    /// 且正确抽取端口号。
    #[test]
    fn handshake_failure_hint_contains_actionable_checks() {
        let h = handshake_failure_hint("203.56.169.105:51820");
        assert!(h.contains("203.56.169.105:51820"));
        assert!(h.contains("UDP 51820"), "应含 UDP 端口: {}", h);
        assert!(h.contains("安全组"), "应提示安全组: {}", h);
        assert!(h.contains("WG 服务"), "应提示服务运行: {}", h);
        assert!(h.contains("peerPublicKey"), "应提示公钥匹配: {}", h);
        // 无端口时降级不 panic
        let h2 = handshake_failure_hint("10.0.0.1");
        assert!(h2.contains("10.0.0.1"));
    }

    fn cfg_endpoint(endpoint: &str, allowed: &str) -> TunnelConfig {
        let mut c = cfg_with(Some("172.0.0.2/32"), Some(allowed));
        c.peer_endpoint = endpoint.to_string();
        c
    }

    /// 通用视图（destination 未知）
    fn view(gw: &str, iface: &str) -> RouteView {
        RouteView { gateway: Some(gw.to_string()), interface: Some(iface.to_string()), destination: None }
    }
    /// 显式 /32 主机路由视图（destination == 目标 IP）
    fn host_view(gw: &str, iface: &str, ip: &str) -> RouteView {
        RouteView {
            gateway: Some(gw.to_string()),
            interface: Some(iface.to_string()),
            destination: Some(ip.to_string()),
        }
    }
    /// 「经默认路由解析」视图（route get <ip> 无 host 路由时的形态：destination=default）
    fn resolved_via_default(gw: &str, iface: &str) -> RouteView {
        RouteView {
            gateway: Some(gw.to_string()),
            interface: Some(iface.to_string()),
            destination: Some("default".to_string()),
        }
    }
    /// 「经某 CIDR 路由解析」视图（如被其它 VPN 的 0/1 覆盖：destination=0.0.0.0/1）
    fn resolved_via_cidr(gw: &str, iface: &str, cidr: &str) -> RouteView {
        RouteView {
            gateway: Some(gw.to_string()),
            interface: Some(iface.to_string()),
            destination: Some(cidr.to_string()),
        }
    }

    /// 本缺陷核心回归：endpoint 主机路由**与 AllowedIPs 无关**，必须无条件规划。
    /// 旧实现仅在 AllowedIPs 含 0.0.0.0/0 时添加 → AllowedIPs=具体网段时漏加 →
    /// 出口被其它 VPN 劫持 → 握手失败。这里断言具体网段场景也必须规划 Add。
    #[test]
    fn endpoint_route_added_regardless_of_allowed_ips() {
        let def = view("192.168.1.1", "en0");

        // 非全流量（用户现在的配置）
        let c_specific = cfg_endpoint("203.56.169.105:51820", "172.0.0.0/24");
        let act = plan_endpoint_route(&c_specific, Some(&def), None);
        assert_eq!(
            act,
            EndpointRouteAction::Add { ip: "203.56.169.105".into(), gateway: "192.168.1.1".into() },
            "具体网段 AllowedIPs 也必须规划 endpoint 主机路由"
        );

        // 全流量——结果应与具体网段一致（证明不依赖 AllowedIPs）
        let c_full = cfg_endpoint("203.56.169.105:51820", "0.0.0.0/0");
        let act_full = plan_endpoint_route(&c_full, Some(&def), None);
        assert_eq!(act, act_full, "endpoint 路由处置不应随 AllowedIPs 变化");

        // plan_route_actions 整体计划里也必须含 AddHost（不管 AllowedIPs）
        let actions = plan_route_actions(&c_specific, "utun5", Some(&def), None);
        assert!(
            actions.iter().any(|a| matches!(a, RouteAction::AddHost { ip, .. } if ip == "203.56.169.105")),
            "计划必须包含 endpoint 主机路由: {:?}", actions
        );
    }

    /// ★本 bug 真身★：全流量 + 无显式 host 路由（仅经默认路由解析）→ 必须 AddHost。
    /// 旧实现看到 gateway/interface 就判"已就绪"→Reuse→漏加→随后的 0/1 把 endpoint
    /// 吸进隧道→握手失败。此测试构造 current.destination == "default"（真机形态）。
    #[test]
    fn endpoint_route_added_for_full_tunnel_with_no_current_route() {
        let def = view("192.168.1.1", "en0");
        let c = cfg_endpoint("203.56.169.105:51820", "0.0.0.0/0");

        // current=None（无任何路由信息）→ Add
        assert_eq!(
            plan_endpoint_route(&c, Some(&def), None),
            EndpointRouteAction::Add { ip: "203.56.169.105".into(), gateway: "192.168.1.1".into() }
        );

        // current=经默认路由解析（route get 输出 destination=default）→ 仍必须 Add
        let via_default = resolved_via_default("192.168.1.1", "en0");
        assert_eq!(
            plan_endpoint_route(&c, Some(&def), Some(&via_default)),
            EndpointRouteAction::Add { ip: "203.56.169.105".into(), gateway: "192.168.1.1".into() },
            "经默认路由解析≠已就绪，必须显式钉住 host 路由"
        );

        // 计划里 AddHost 必须排在 allowed（0.0.0.0/1、128.0.0.0/1）之前
        let actions = plan_route_actions(&c, "utun5", Some(&def), Some(&via_default));
        let host_idx = actions.iter().position(|a| matches!(a, RouteAction::AddHost { .. })).expect("应有 AddHost");
        let net_idx = actions.iter().position(|a| matches!(a, RouteAction::AddNet { .. })).expect("应有 AddNet");
        assert!(host_idx < net_idx, "endpoint host 路由必须先于 allowed 网段路由: {:?}", actions);
    }

    /// 被其它 VPN 的 CIDR 覆盖（如 0/1 → utun4）→ 无显式 host 路由 → Add（钉住物理出口）
    #[test]
    fn endpoint_route_added_when_covered_by_foreign_cidr() {
        let def = view("192.168.1.1", "en0");
        let covered = resolved_via_cidr("10.8.0.1", "utun4", "0.0.0.0/1");
        let c = cfg_endpoint("203.56.169.105:51820", "0.0.0.0/0");
        assert_eq!(
            plan_endpoint_route(&c, Some(&def), Some(&covered)),
            EndpointRouteAction::Add { ip: "203.56.169.105".into(), gateway: "192.168.1.1".into() }
        );
    }

    /// 已存在显式 /32 host 路由但指向非物理出口（被劫持）→ 覆盖（先删再加）
    #[test]
    fn endpoint_route_overwrites_hijacked_route() {
        let def = view("192.168.1.1", "en0");
        let hijacked = host_view("10.8.0.1", "utun4", "203.56.169.105");
        let c = cfg_endpoint("203.56.169.105:51820", "172.0.0.0/24");
        let act = plan_endpoint_route(&c, Some(&def), Some(&hijacked));
        assert_eq!(
            act,
            EndpointRouteAction::Overwrite { ip: "203.56.169.105".into(), gateway: "192.168.1.1".into() }
        );
        // 覆盖在动作序列里体现为 delete 后 add
        let actions = plan_route_actions(&c, "utun5", Some(&def), Some(&hijacked));
        assert!(matches!(actions[0], RouteAction::DeleteHost { .. }), "应先删: {:?}", actions);
        assert!(matches!(actions[1], RouteAction::AddHost { .. }), "后加: {:?}", actions);
    }

    /// 已存在显式 /32 host 路由且指向物理出口 → 复用，不重复添加、不 delete
    #[test]
    fn endpoint_route_reuses_when_already_physical() {
        let def = view("192.168.1.1", "en0");
        let already = host_view("192.168.1.1", "en0", "203.56.169.105");
        let c = cfg_endpoint("203.56.169.105:51820", "0.0.0.0/0");
        assert_eq!(plan_endpoint_route(&c, Some(&def), Some(&already)), EndpointRouteAction::Reuse);
        let actions = plan_route_actions(&c, "utun5", Some(&def), Some(&already));
        assert!(
            !actions.iter().any(|a| matches!(a, RouteAction::AddHost { .. } | RouteAction::DeleteHost { .. })),
            "复用场景不应有 host 增删: {:?}", actions
        );
    }

    /// 无法解析默认路由 → 跳过（不 panic），并返回 SkipNoDefault
    #[test]
    fn endpoint_route_skips_without_default() {
        let c = cfg_endpoint("203.56.169.105:51820", "0.0.0.0/0");
        assert_eq!(plan_endpoint_route(&c, None, None), EndpointRouteAction::SkipNoDefault);
    }

    /// P0-1：指数退避序列 1→2→4→8→16→30（上限 30s）
    #[test]
    fn backoff_sequence_with_cap() {
        use std::time::Duration;
        assert_eq!(backoff_delay(0), Duration::from_secs(1));
        assert_eq!(backoff_delay(1), Duration::from_secs(2));
        assert_eq!(backoff_delay(2), Duration::from_secs(4));
        assert_eq!(backoff_delay(3), Duration::from_secs(8));
        assert_eq!(backoff_delay(4), Duration::from_secs(16));
        // 上限 30s（2^5=32 被 clamp 到 30）
        assert_eq!(backoff_delay(5), Duration::from_secs(30));
        assert_eq!(backoff_delay(6), Duration::from_secs(30));
        assert_eq!(backoff_delay(20), Duration::from_secs(30), "任意大 attempt 均应 clamp");
        assert_eq!(backoff_delay(0), Duration::from_secs(1));
    }

    /// P0-2：链路存活判定——超阈值触发重键，未超不动；None（从未握手）不判过期
    #[test]
    fn liveness_thresholds() {
        use std::time::Duration;
        // 未超 REKEY_AFTER → 不需重键
        assert!(!needs_rehandshake(Some(Duration::from_secs(30))));
        // 超 REKEY_AFTER(120s) → 需重键
        assert!(needs_rehandshake(Some(Duration::from_secs(121))));
        // 从未握手 → 不触发（由首次握手超时逻辑单独处理）
        assert!(!needs_rehandshake(None));

        // 会话过期（SESSION_EXPIRED=180s）
        assert!(!is_session_expired(Some(Duration::from_secs(179)), SESSION_EXPIRED));
        assert!(is_session_expired(Some(Duration::from_secs(181)), SESSION_EXPIRED));
        assert!(!is_session_expired(None, SESSION_EXPIRED), "从未握手不算过期");
    }

    /// fd 释放：TunDevice drop 必须关闭 fd（否则 disconnect 后 utun 残留）。
    #[test]
    fn tun_device_drop_closes_fd() {
        use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
        let mut fds = [0i32; 2];
        let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) };
        assert_eq!(rc, 0);
        let owned = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let raw = owned.as_raw_fd();
        // AsyncFd 需要 tokio runtime
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        {
            let _guard = rt.enter();
            let dev = TunDevice::new(owned).unwrap();
            // fd 仍有效：fcntl(F_GETFD) 不返回 -1
            let ok = unsafe { libc::fcntl(raw, libc::F_GETFD) };
            assert!(ok >= 0, "构造后 fd 应有效");
            drop(dev);
        }
        // drop 后 fd 应已关闭：fcntl(F_GETFD) 返回 -1 且 errno=EBADF
        let after = unsafe { libc::fcntl(raw, libc::F_GETFD) };
        assert_eq!(after, -1, "TunDevice drop 后 fd 必须已关闭（否则接口残留）");
        let _ = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    }

    /// 关键回归：读线程 + channel 路径——无数据时挂起等待（不返回/不 panic），
    /// 合法包正确剥离 AF 头并投递，短包忽略。用 socketpair 模拟 utun fd。
    #[test]
    fn async_read_no_data_returns_zero_not_panic() {
        use std::os::fd::{FromRawFd, OwnedFd};
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            // 建一对 unix socket，把 A 端交给 TunDevice，B 端用于投喂数据
            let mut fds = [0i32; 2];
            let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) };
            assert_eq!(rc, 0, "socketpair 失败");
            let dev_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
            let peer_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
            let dev = TunDevice::new(dev_fd).unwrap();

            // (1) 无数据：channel 为空 → read 挂起；用 timeout 验证「不 panic 且挂起等待」
            let no_data = tokio::time::timeout(std::time::Duration::from_millis(50), dev.read(&mut [0u8; 1600])).await;
            assert!(no_data.is_err(), "无数据时应挂起等待（而非返回/panic）");

            // (2) 投喂「合法 AF 头 + IPv4 负载」→ 应剥离头并返回 4 字节负载
            let mut framed = vec![0u8, 0, 0, 2];      // AF_INET
            framed.extend_from_slice(&[0x45, 0x00, 0x00, 0x14]);
            let n = unsafe { libc::write(fds[1], framed.as_ptr() as *const _, framed.len()) };
            assert_eq!(n as usize, framed.len());
            let mut buf = [0u8; 1600];
            let got = tokio::time::timeout(std::time::Duration::from_millis(200), dev.read(&mut buf))
                .await.expect("有数据时应就绪").expect("read 不应 Err");
            assert_eq!(got, 4);
            assert_eq!(&buf[..4], &[0x45, 0x00, 0x00, 0x14]);

            // (3) 投喂「不足 4 字节」→ 新语义：跳过该无效包、继续等待（不返回、不 panic）。
            // 与 tun2 的 [4..0] panic 形成对比：这里安全地忽略。
            let _ = unsafe { libc::write(fds[1], [1u8, 2].as_ptr() as *const _, 2) };
            let short = tokio::time::timeout(std::time::Duration::from_millis(80), dev.read(&mut buf)).await;
            assert!(short.is_err(), "不足 4 字节应被忽略并继续等待，绝不 panic");

            // (4) 再投喂合法包 → 仍能正常读出（证明无效包未破坏状态）
            let mut framed2 = vec![0u8, 0, 0, 2];
            framed2.extend_from_slice(&[0x45, 1, 2, 3]);
            let _ = unsafe { libc::write(fds[1], framed2.as_ptr() as *const _, framed2.len()) };
            let got3 = tokio::time::timeout(std::time::Duration::from_millis(200), dev.read(&mut buf))
                .await.expect("有数据时应就绪").expect("read 不应 Err");
            assert_eq!(got3, 4);
            assert_eq!(&buf[..4], &[0x45, 1, 2, 3]);

            drop(peer_fd);
        });
    }

    /// 对照官方 boringtun 测试（noise/mod.rs::one_ip_packet / create_two_tuns_and_handshake）：
    /// 两端 Tunn 本地握手 + 数据往返，验证 encapsulate/decapsulate + **src/dst 缓冲分离**。
    #[test]
    fn local_two_peer_handshake_and_data_path() {
        use boringtun::noise::{Tunn, TunnResult};
        use boringtun::x25519::{PublicKey, StaticSecret};

        let a_sk = [7u8; 32];
        let b_sk = [9u8; 32];
        let a_pub = PublicKey::from(&StaticSecret::from(a_sk)).to_bytes();
        let b_pub = PublicKey::from(&StaticSecret::from(b_sk)).to_bytes();
        let mut my_tun = Tunn::new(StaticSecret::from(a_sk), PublicKey::from(b_pub), None, None, 1, None);
        let mut their_tun = Tunn::new(StaticSecret::from(b_sk), PublicKey::from(a_pub), None, None, 2, None);

        let mut my_dst = [0u8; 2048];
        let mut their_dst = [0u8; 2048];

        // 官方 create_two_tuns_and_handshake 序列：
        // init → their:resp → my:keepalive → their:Done
        let init = match my_tun.format_handshake_initiation(&mut my_dst, false) {
            TunnResult::WriteToNetwork(p) => p.to_vec(),
            r => panic!("init: {:?}", r),
        };
        let resp = match their_tun.decapsulate(None, &init, &mut their_dst) {
            TunnResult::WriteToNetwork(p) => p.to_vec(),
            r => panic!("resp: {:?}", r),
        };
        let keepalive = match my_tun.decapsulate(None, &resp, &mut my_dst) {
            TunnResult::WriteToNetwork(p) => p.to_vec(),
            r => panic!("keepalive: {:?}", r),
        };
        match their_tun.decapsulate(None, &keepalive, &mut their_dst) {
            TunnResult::Done => {}
            TunnResult::WriteToNetwork(_) => {}
            r => panic!("parse_keepalive 期望 Done, got {:?}", r),
        }

        // 数据：构造**合法** IPv4+UDP 包（boringtun validate_decapsulated_packet 会按
        // IPv4 头里的 total_length 字段截断，故必须给出正确的长度，否则解出空包）。
        let mut ip = vec![0u8; 28]; // 20(IP) + 8(UDP)
        ip[0] = 0x45; // version 4, IHL 5
        ip[2] = 0x00; ip[3] = 28; // total length = 28
        ip[8] = 64;   // TTL
        ip[9] = 17;   // protocol = UDP
        ip[12..16].copy_from_slice(&[192, 168, 1, 2]); // src
        ip[16..20].copy_from_slice(&[172, 0, 0, 1]);   // dst
        let enc = match my_tun.encapsulate(&ip, &mut my_dst) {
            TunnResult::WriteToNetwork(p) => p.to_vec(),
            r => panic!("encapsulate: {:?}", r),
        };
        match their_tun.decapsulate(None, &enc, &mut their_dst) {
            TunnResult::WriteToTunnelV4(pkt, _) => {
                assert_eq!(pkt, &ip[..], "解出的明文应与原始 IP 包一致（缓冲分离无覆盖）");
            }
            r => panic!("期望 WriteToTunnelV4, got {:?}", r),
        }
    }

    /// tun2 split.rs panic 绕开核心：macOS utun 4 字节 AF 头的剥离/前置。
    #[test]
    fn af_header_strip_and_prepend() {
        // ── strip：IPv4 头 [0,0,0,2] + payload ──
        let mut v4 = vec![0u8, 0, 0, 2];
        v4.extend_from_slice(&[0x45, 0x00, 0x00, 0x14]); // 一个 IPv4 头起始
        let (af, payload) = strip_af_header(&v4).expect("应解析 IPv4 AF 头");
        assert_eq!(af, libc::AF_INET as u16);
        assert_eq!(payload, &[0x45, 0x00, 0x00, 0x14]);

        // IPv6 头 [0,0,0,30(AF_INET6)]
        let mut v6 = vec![0u8, 0, 0, 30];
        v6.extend_from_slice(&[0x60, 0x00]);
        let (af, payload) = strip_af_header(&v6).expect("应解析 IPv6 AF 头");
        assert_eq!(af, libc::AF_INET6 as u16);
        assert_eq!(payload, &[0x60, 0x00]);

        // 空 payload（仅 4 字节头）→ 合法头 + 空负载
        let (af, payload) = strip_af_header(&[0u8, 0, 0, 2]).expect("仅头也应可解析");
        assert_eq!(af, libc::AF_INET as u16);
        assert!(payload.is_empty());

        // ── 长度不足 4 → None（正是触发 tun2 [4..0] panic 的场景，这里安全返回 None）──
        assert!(strip_af_header(&[]).is_none());
        assert!(strip_af_header(&[0u8, 0, 0]).is_none());

        // ── 非法协议族 → None ──
        assert!(strip_af_header(&[0u8, 0, 0, 99, 1, 2]).is_none());

        // ── prepend：IPv4 负载 → AF_INET 头；IPv6 负载 → AF_INET6 头 ──
        let out4 = prepend_af_header(&[0x45, 0x00, 0x00, 0x14]);
        assert_eq!(&out4[..4], &[0, 0, 0, 2]);
        assert_eq!(&out4[4..], &[0x45, 0x00, 0x00, 0x14]);

        let out6 = prepend_af_header(&[0x60, 0x00, 0x00, 0x00]);
        assert_eq!(&out6[..4], &[0, 0, 0, 30]);

        // 往返：prepend 后再 strip 应还原负载
        let round = prepend_af_header(&[0x45, 1, 2, 3, 4]);
        let (_af, back) = strip_af_header(&round).unwrap();
        assert_eq!(back, &[0x45, 1, 2, 3, 4]);
    }

    /// P0-4：endpoint 解析支持 host:port 与各种形态
    #[test]
    fn split_endpoint_formats() {
        assert_eq!(split_endpoint("203.56.169.105:51820"), Some(("203.56.169.105".into(), 51820)));
        assert_eq!(split_endpoint("vpn.example.com:51820"), Some(("vpn.example.com".into(), 51820)));
        assert_eq!(split_endpoint("vpn.example.com"), Some(("vpn.example.com".into(), 51820)));
        assert_eq!(split_endpoint("[2001:db8::1]:51820"), Some(("2001:db8::1".into(), 51820)));
        assert_eq!(split_endpoint("2001:db8::1"), Some(("2001:db8::1".into(), 51820)));
        assert_eq!(split_endpoint(""), None);
    }

    /// P1-6：IO 错误分类（瞬时容忍 / 网络断重连 / 致命退出）
    #[test]
    fn io_error_classification() {
        use std::io::{Error, ErrorKind};
        assert_eq!(classify_io_error(&Error::new(ErrorKind::WouldBlock, "")), ErrClass::Transient);
        assert_eq!(classify_io_error(&Error::new(ErrorKind::Interrupted, "")), ErrClass::Transient);
        assert_eq!(classify_io_error(&Error::new(ErrorKind::ConnectionRefused, "")), ErrClass::NetworkDown);
        assert_eq!(classify_io_error(&Error::new(ErrorKind::BrokenPipe, "")), ErrClass::Fatal);
        // 依据文本兜底：EBADF（TUN fd 失效）→ 致命
        assert_eq!(
            classify_io_error(&Error::new(ErrorKind::Other, "Bad file descriptor (os error 9)")),
            ErrClass::Fatal
        );
    }

    /// Bug B：残留接口筛选——**只选中同地址的 utun**，异地址/非 utun 不选。
    #[test]
    fn residual_interface_selection_only_same_ip_utun() {
        let sample = "lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST>\n\
\tinet 127.0.0.1 netmask 0xff000000\n\
en0: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST>\n\
\tinet 192.168.1.20 netmask 0xffffff00 broadcast 192.168.1.255\n\
utun4: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST>\n\
\tinet 172.0.0.2 --> 172.0.0.2 netmask 0xffffffff\n\
utun5: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST>\n\
\tinet 172.0.0.2 --> 172.0.0.2 netmask 0xffffffff\n\
utun6: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST>\n\
\tinet 10.8.0.20 --> 10.8.0.20 netmask 0xffffffff\n";
        // 与配置地址一致的两个残留 utun 都应被选中
        assert_eq!(parse_utuns_with_ip(sample, "172.0.0.2"), vec!["utun4", "utun5"]);
        // 异地址（OpenVPN 的 utun6 / 物理 en0 / lo0）不选
        assert!(parse_utuns_with_ip(sample, "10.8.0.20") == vec!["utun6"]);
        assert_eq!(parse_utuns_with_ip(sample, "192.168.1.20"), Vec::<String>::new()); // en0 非 utun
        assert_eq!(parse_utuns_with_ip(sample, "127.0.0.1"), Vec::<String>::new());     // lo0 非 utun
        assert_eq!(parse_utuns_with_ip(sample, "172.0.0.99"), Vec::<String>::new());    // 无匹配
    }

    /// Bug A：入参日志格式化——None/Some 都必须显式打印（可观测性）
    #[test]
    fn connect_param_log_formats_none_and_some() {
        // 模拟 connect() 里 format! 的产物（含 None 显式化），确保空值可见
        let logged_none = format!(
            "[wg-tunnel] 入参: allowedIPs={:?} dns={:?} address={:?} mtu={:?} endpoint={:?}",
            Option::<String>::None, Option::<String>::None,
            Option::<String>::None, Option::<i64>::None, "203.56.169.105:51820"
        );
        assert!(logged_none.contains("allowedIPs=None"), "空值必须显式打印: {}", logged_none);
        assert!(logged_none.contains("dns=None"));

        let logged_some = format!(
            "[wg-tunnel] 入参: allowedIPs={:?} dns={:?} address={:?} mtu={:?} endpoint={:?}",
            Some("0.0.0.0/0"), Some("1.1.1.1"), Some("172.0.0.2/32"), Some(1420i64),
            "203.56.169.105:51820"
        );
        assert!(logged_some.contains("allowedIPs=Some(\"0.0.0.0/0\")"));
        assert!(logged_some.contains("dns=Some(\"1.1.1.1\")"));
    }

    /// route_plan_path 派生稳定（sidecar 路径在删 conf 前算好，与 conf 同源）
    #[test]
    fn route_plan_path_derivation() {
        assert_eq!(route_plan_path("/tmp/supertool-wg-123.json"), "/tmp/supertool-wg-123.json.routes.json");
    }
}



#[cfg(test)]
mod repro2 {
    use super::*;
    #[test]
    fn repro_from_json_in_spawn() {
        // 完全复刻 connect() 写出的 conf JSON（presharedKey = ""）
        let json = r#"{"configId":"c","configName":"fufy",
            "privateKey":"eBSu/JLlrDJr2Iw/hmmqQBOBDdPWhbxdZDb/hu/a+k4=",
            "peerPublicKey":"dbhuALtqL1e9j7jJy3pOBOXDcQdSwc6S1P9nbkZ7qEA=",
            "peerEndpoint":"203.56.169.105:51820",
            "presharedKey":"",
            "address":"172.0.0.2/32","mtu":1420,
            "peerAllowedIps":"0.0.0.0/0"}"#;
        let conf: TunnelConfig = serde_json::from_str(json).unwrap();
        eprintln!("CONF: psk={:?} allowed={:?} ep={}", conf.preshared_key, conf.peer_allowed_ips, conf.peer_endpoint);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rt.block_on(async {
                let h = tokio::spawn(async move { conf.build_tunnel().await });
                h.await
            })
        }));
        match res {
            Ok(Ok(r)) => eprintln!("REPRO2: spawn result = {:?}", r.map(|_| "Ok").map_err(|e| e)),
            Ok(Err(e)) => eprintln!("REPRO2: join err {:?}", e),
            Err(_) => eprintln!("REPRO2: PANICKED"),
        }
    }
}

