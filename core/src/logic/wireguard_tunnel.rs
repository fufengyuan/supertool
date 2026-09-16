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
        let private_bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.private_key)
            .map_err(|e| format!("私钥解码失败: {}", e))?;
        if private_bytes.len() != 32 {
            return Err("私钥必须是 32 字节".to_string());
        }
        let mut sk = [0u8; 32];
        sk.copy_from_slice(&private_bytes);
        let static_private = StaticSecret::from(sk);

        let peer_bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.peer_public_key)
            .map_err(|e| format!("对端公钥解码失败: {}", e))?;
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

        let socket = tokio::net::UdpSocket::bind("0.0.0.0:0")
            .await
            .map_err(|e| format!("绑定 UDP socket 失败: {}", e))?;
        socket
            .connect(&self.peer_endpoint)
            .await
            .map_err(|e| format!("连接对端失败: {}", e))?;

        let tunn = Tunn::new(static_private, peer_public, psk, Some(25), 1, None);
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
        .map_err(|e| format!("创建 TUN 设备失败: {}", e))?;

    let raw_fd = tun_device.as_raw_fd();

    // ── 按 peerAllowedIPs 添加路由（辅助进程有 root）──
    // 设备此时已 up，可从 fd 反查接口名（utunN）加路由。
    if let Ok(ifname) = tun_ifname_from_fd(raw_fd) {
        add_allowed_routes(&conf, &ifname);
    } else {
        eprintln!("[wg-tunnel] 警告: 无法解析 TUN 接口名，跳过 AllowedIPs 路由添加");
    }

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
/// macOS 上用 ioctl(SIOCGIFNAME)：fd 关联的接口名可直接查询，无需接口索引。
/// 失败返回 Err（调用方跳过路由添加，仅告警）。
fn tun_ifname_from_fd(fd: RawFd) -> Result<String, String> {
    // macOS <sys/sockio.h>：SIOCGIFNAME = _IOWR('i', 16, struct ifreq) = 0xc0206910。
    // libc crate 未导出该常量，按定义本地声明（注释给出处，避免魔数失去可读性）。
    const SIOCGIFNAME: libc::c_ulong = 0xc0206910;
    unsafe {
        let mut req: libc::ifreq = std::mem::zeroed();
        if libc::ioctl(fd, SIOCGIFNAME, &mut req) == 0 {
            let name = std::ffi::CStr::from_ptr(req.ifr_name.as_ptr())
                .to_string_lossy()
                .to_string();
            if !name.is_empty() {
                return Ok(name);
            }
        }
        Err(format!(
            "SIOCGIFNAME 查询接口名失败: {}",
            std::io::Error::last_os_error()
        ))
    }
}

/// 按 peerAllowedIPs 为接口添加路由。
/// - `0.0.0.0/0` → 拆成 `0.0.0.0/1` + `128.0.0.0/1` 两条半默认路由指向 TUN
///   （不直接替换 default，避免与现有 VPN/LAN 冲突整机断网；半路由更具体能抢流
///    量，且接口销毁时随接口消失，干净可回滚）。
/// - 其它 IPv4 CIDR → `route add -net <cidr> -interface <ifname>`。
/// - IPv6（含 `::/0`）→ `route add -inet6`；本工具当前主要面向 v4，v6 逐条尝试，
///   失败仅告警不阻塞（无 v6 需求时用户不会配）。
///
/// 生命周期：路由以 `-interface <utunN>` 添加（接口作用域）。接口由主进程隧道任务
/// 持有的 fd 保活；disconnect() abort 隧道任务 → fd 关闭 → 接口销毁 → 内核自动
/// 回收这些接口作用域路由，无需显式删除。此行为与现有 LAN（utun4 的 0/1+128/1
/// 半默认路由，同样不手动清理）一致，已被既有实践验证。
fn add_allowed_routes(conf: &TunnelConfig, ifname: &str) {
    let routes = conf.allowed_routes();
    if routes.is_empty() {
        eprintln!("[wg-tunnel] peerAllowedIPs 为空，未添加任何路由");
        return;
    }
    for cidr in routes {
        if is_ipv6_cidr(&cidr) {
            // IPv6：::/0 同样拆半（::/1 + 8000::/1）
            if cidr == "::/0" {
                for half in ["::/1", "8000::/1"] {
                    run_route_cmd(&["-n", "add", "-inet6", "-net", half, "-interface", ifname]);
                }
            } else {
                run_route_cmd(&["-n", "add", "-inet6", "-net", &cidr, "-interface", ifname]);
            }
        } else if cidr == "0.0.0.0/0" {
            // 半默认路由（更具体，抢流量；不覆盖 default）
            run_route_cmd(&["-n", "add", "-net", "0.0.0.0/1", "-interface", ifname]);
            run_route_cmd(&["-n", "add", "-net", "128.0.0.0/1", "-interface", ifname]);
        } else {
            run_route_cmd(&["-n", "add", "-net", &cidr, "-interface", ifname]);
        }
    }
}

/// 执行 route 命令并记录结果（失败仅告警，不阻塞隧道建立——路由失败时隧道
/// 本身仍应连上，用户可在日志看到具体哪条失败）。
fn run_route_cmd(args: &[&str]) {
    match std::process::Command::new("route").args(args).output() {
        Ok(out) if out.status.success() => {
            eprintln!("[wg-tunnel] route {} ✓", args.join(" "));
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            eprintln!("[wg-tunnel] route {} 失败: {}", args.join(" "), stderr.trim());
        }
        Err(e) => {
            eprintln!("[wg-tunnel] route {} 执行失败: {}", args.join(" "), e);
        }
    }
}

// ────────────────────────────────────────────────────────────────────────────
// 主进程入口：在自身进程内异步运行隧道转发
// ────────────────────────────────────────────────────────────────────────────

/// 主进程内运行隧道：接收辅助进程创建的 TUN fd，构造 AsyncDevice，
/// 在 tokio task 中运行 boringtun 转发循环。状态通过内存 Arc 共享。
pub async fn run_tunnel_in_process(
    conf_path: &str,
    tun_fd: RawFd,
    status: Arc<Mutex<TunnelStatus>>,
) -> Result<(), String> {
    let conf = TunnelConfig::load(conf_path)?;
    let (tun_ip, netmask, tun_mtu) = conf.tun_config();
    let mut tun_config = Configuration::default();
    tun_config
        .address(&tun_ip)
        // 同 helper：显式目的地址=自身，避免 tun2 默认 10.0.0.255 的错误目的地址
        .destination(&tun_ip)
        .netmask(&netmask)
        .mtu(tun_mtu)
        .up();
    // 用辅助进程传回的 fd 构造设备（不重新打开 /dev/tun，无需 root）
    tun_config.raw_fd(tun_fd);

    let tun_device = tun2::create_as_async(&tun_config)
        .map_err(|e| format!("从 fd 构造 TUN 设备失败: {}", e))?;

    // 反查真实接口名（utunN）写入状态，供 UI 展示"实际生效地址以系统接口为准"
    let real_ifname = tun_ifname_from_fd(tun_fd).ok();

    let (mut tunn, socket) = conf.build_tunnel().await?;

    // 初始握手
    let mut hs_buf = [0u8; 148];
    if let TunnResult::WriteToNetwork(packet) = tunn.format_handshake_initiation(&mut hs_buf, false)
    {
        let _ = socket.send(packet).await;
    }

    {
        let mut s = status.lock().unwrap();
        s.connected = true;
        s.connected_since = Some(chrono::Utc::now().to_rfc3339());
        s.tun_interface = real_ifname;
        s.log.push(format!(
            "正在连接 WireGuard: {} -> {}",
            conf.config_name, conf.peer_endpoint
        ));
    }

    forwarding_loop(tunn, tun_device, socket, status).await;
    Ok(())
}

async fn forwarding_loop(
    mut tunn: Tunn,
    mut tun_device: tun2::AsyncDevice,
    socket: tokio::net::UdpSocket,
    status: Arc<Mutex<TunnelStatus>>,
) {
    let mut tun_read_buf = [0u8; TUN_MTU];
    let mut wg_encap_buf = [0u8; WG_BUF];
    let mut udp_recv_buf = [0u8; WG_BUF];

    let mut keepalive_timer = tokio::time::interval(tokio::time::Duration::from_secs(25));
    keepalive_timer.tick().await; // skip immediate first tick

    let mut bytes_sent: u64 = 0;
    let mut bytes_received: u64 = 0;

    let add_log = |status: &Arc<Mutex<TunnelStatus>>, msg: String| {
        if let Ok(mut s) = status.lock() {
            s.log.push(msg);
            if s.log.len() > MAX_LOG_LINES {
                let drain_to = s.log.len() - MAX_LOG_LINES;
                s.log.drain(0..drain_to);
            }
        }
    };

    loop {
        tokio::select! {
            read_result = tun_device.read(&mut tun_read_buf) => {
                match read_result {
                    Ok(n) if n >= 20 => {
                        let ip_packet = &tun_read_buf[..n];
                        match tunn.encapsulate(ip_packet, &mut wg_encap_buf) {
                            TunnResult::WriteToNetwork(encrypted) => {
                                if let Err(e) = socket.send(encrypted).await {
                                    add_log(&status, format!("发送加密包失败: {}", e));
                                } else {
                                    bytes_sent += encrypted.len() as u64;
                                }
                            }
                            TunnResult::Err(e) => add_log(&status, format!("encapsulate 错误: {:?}", e)),
                            _ => {}
                        }
                    }
                    Err(e) => {
                        add_log(&status, format!("TUN 读取错误, 退出: {}", e));
                        break;
                    }
                    _ => {}
                }
            }

            recv_result = socket.recv_from(&mut udp_recv_buf) => {
                match recv_result {
                    Ok((n, _)) if n > 0 => {
                        let datagram = &udp_recv_buf[..n];
                        bytes_received += n as u64;
                        match tunn.decapsulate(None, datagram, &mut tun_read_buf) {
                            TunnResult::WriteToNetwork(response_pkt) => {
                                if let Err(e) = socket.send(response_pkt).await {
                                    add_log(&status, format!("发送解密响应失败: {}", e));
                                } else {
                                    bytes_sent += response_pkt.len() as u64;
                                }
                                drain_decapsulate(&mut tunn, &socket, &mut tun_device, &mut tun_read_buf, &status, &mut bytes_sent).await;
                            }
                            TunnResult::WriteToTunnelV4(pkt, _) => {
                                let _ = tun_device.write(pkt).await;
                            }
                            TunnResult::WriteToTunnelV6(pkt, _) => {
                                let _ = tun_device.write(pkt).await;
                            }
                            TunnResult::Err(e) => add_log(&status, format!("decapsulate 错误: {:?}", e)),
                            TunnResult::Done => {}
                        }
                    }
                    Err(e) => add_log(&status, format!("UDP 接收错误: {}", e)),
                    _ => {}
                }
            }

            _ = keepalive_timer.tick() => {
                let mut buf = [0u8; 148];
                if let TunnResult::WriteToNetwork(packet) = tunn.format_handshake_initiation(&mut buf, false) {
                    let _ = socket.send(packet).await;
                }
                let mut timer_buf = [0u8; 148];
                if let TunnResult::WriteToNetwork(packet) = tunn.update_timers(&mut timer_buf) {
                    let _ = socket.send(packet).await;
                }
                if let Ok(mut s) = status.lock() {
                    s.latest_handshake = Some(chrono::Utc::now().to_rfc3339());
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
    }
}

async fn drain_decapsulate(
    tunn: &mut Tunn,
    socket: &tokio::net::UdpSocket,
    tun_device: &mut tun2::AsyncDevice,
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
                let _ = tun_device.write(pkt).await;
            }
            TunnResult::WriteToTunnelV6(pkt, _) => {
                let _ = tun_device.write(pkt).await;
            }
            TunnResult::Done => break,
            _ => break,
        }
    }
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

    /// 反序列化：conf JSON 用 camelCase peerAllowedIPs；缺失时不报错（default）
    #[test]
    fn deserialize_peer_allowed_ips_camelcase() {
        let json = r#"{"configId":"c","configName":"n","privateKey":"p","peerPublicKey":"k","peerEndpoint":"e:1","address":"172.0.0.2/32","mtu":1420,"peerAllowedIPs":"0.0.0.0/0"}"#;
        let c: TunnelConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.peer_allowed_ips.as_deref(), Some("0.0.0.0/0"));
        // 旧 conf（无该字段）也能解析
        let json2 = r#"{"configId":"c","configName":"n","privateKey":"p","peerPublicKey":"k","peerEndpoint":"e:1"}"#;
        let c2: TunnelConfig = serde_json::from_str(json2).unwrap();
        assert_eq!(c2.peer_allowed_ips, None);
    }
}
