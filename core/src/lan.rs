use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
// 仅在 macOS 分支用（SO_REUSEPORT）。放到无条件导入会让 Windows 编译失败
// （`std::os::unix` 不存在），这是 Windows 版一直编不过的原因之一。
#[cfg(target_os = "macos")]
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
/// LAN 协作服务 — UDP 广播发现 + UDP 消息 + TCP 可靠文件传输 + SQLite 持久化
///
/// - 发现: UDP 广播心跳 (端口 49152)
/// - 消息: std::net::UdpSocket (端口 49152)
/// - 文件传输: std::net::TcpListener (端口 49154)
/// - 消息/文件记录: SQLite (db/lan.rs)
use crate::db::lan::{self, ChatMessage, FileTransfer as DbFileTransfer};
use crate::lan_emitter::LanEmitter;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub address: String,
    #[serde(rename = "messagePort")]
    pub message_port: u16,
    pub version: Option<String>,
    #[serde(rename = "lastSeen")]
    pub last_seen: i64,
    pub online: bool,
    pub status: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LanMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub from: Option<String>,
    #[serde(rename = "fromName")]
    pub from_name: Option<String>,
    pub to: Option<String>,
    pub content: Option<String>,
    pub timestamp: Option<i64>,
    #[serde(rename = "messageId")]
    pub message_id: Option<String>,
    // File transfer fields
    #[serde(rename = "fileName")]
    pub file_name: Option<String>,
    #[serde(rename = "fileSize")]
    pub file_size: Option<u64>,
    #[serde(rename = "fileId")]
    pub file_id: Option<String>,
    #[serde(rename = "resumeOffset")]
    pub resume_offset: Option<u64>,
    #[serde(rename = "tcpPort")]
    pub tcp_port: Option<u16>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FileTransfer {
    pub id: String,
    #[serde(rename = "fromUserId")]
    pub from_user_id: String,
    #[serde(rename = "fromUserName")]
    pub from_user_name: String,
    #[serde(rename = "toUserId")]
    pub to_user_id: String,
    #[serde(rename = "toUserName")]
    pub to_user_name: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "fileSize")]
    pub file_size: u64,
    #[serde(rename = "filePath")]
    pub file_path: Option<String>,
    pub status: String,
    pub progress: i64,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "completedAt")]
    pub completed_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LanLogEntry {
    pub time: String,
    pub level: String,
    pub message: String,
}

const DISCOVERY_PORT: u16 = 49152;
const FILE_TRANSFER_PORT: u16 = 49154;
const HEARTBEAT_INTERVAL_SECS: u64 = 5;
const PEER_TIMEOUT_SECS: u64 = 30;
const MAX_LOG_ENTRIES: usize = 500;

pub struct LanService {
    user_id: String,
    user_name: String,
    nick_name: Mutex<String>,
    avatar: Mutex<String>,
    my_status: Mutex<String>,
    version: String,

    udp_socket: Arc<Mutex<Option<Arc<UdpSocket>>>>,
    /// TCP 监听器的句柄。
    ///
    /// 必须存下来：原实现把 `TcpListener` 定义在 accept 线程的闭包内部，
    /// `stop()` **没有任何办法关掉它** → 旧 listener 一直持有 49154 端口，
    /// 下一次 `start()` 的 `bind` 直接失败 `os error 48 (Address already in use)`，
    /// 于是 **第一次 停止→启动 之后文件接收就永久失效**，而界面仍显示"运行中"
    /// （2026-11-26 资源审计实测确认）。每次重启还会泄漏僵尸线程与 fd。
    tcp_listener: Arc<Mutex<Option<std::net::TcpListener>>>,
    tcp_port: Mutex<u16>,

    peers: Arc<Mutex<HashMap<String, Peer>>>,

    /// 待重发队列（断网/对端离线时把失败任务留在队列里持续重试）。
    ///
    /// 与之前「3 次重试、约 6 秒」的区别：那只能覆盖瞬时抖动；
    /// 队列能覆盖**分钟级**断网（对方合盖、切 Wi-Fi）。退避封顶 30s、最多 12 次。
    retry_queue: Arc<Mutex<crate::logic::lan_retry_queue::RetryQueue>>,
    /// 队列配置（单独存一份，避免每次调用都构造）
    retry_cfg: crate::logic::lan_retry_queue::QueueConfig,
    log_buffer: Arc<Mutex<Vec<LanLogEntry>>>,

    receive_path: Mutex<String>,
    file_transfers: Arc<Mutex<HashMap<String, FileTransfer>>>,
    message_history: Arc<Mutex<Vec<LanMessage>>>,

    is_running: AtomicBool,
    stop_flag: Arc<AtomicBool>,
    /// 生命周期代次计数器。
    ///
    /// **为什么需要它**：`stop_flag` 是个共享的布尔值。`stop()` 置 true，
    /// 但后台 worker 最长要 2 秒才轮询到；若用户在这 2 秒内重启，`start()`
    /// 又把 `stop_flag` 置回 false —— **旧 worker 永远退不出去**，
    /// 每次「停止→启动」泄漏一个线程，且新旧 worker 同时抢同一个队列
    /// （同一任务被两个线程重试）。
    ///
    /// generation 在每个 worker 启动时快照一次，之后每轮比对；
    /// `stop()` 递增它，于是**旧 worker 无论 stop_flag 怎么变都会退出**。
    lan_generation: Arc<AtomicU64>,

    /// 接收线程心跳：每完成一轮 recv 递增。
    /// 用途：`is_running` 是**独立**的 AtomicBool，不会因线程 panic/退出而复位，
    /// 于是 `start()` 与 `ensure_running()` 都会以为「还在运行」→ 永久静默离线
    /// （2026-11-26 真实故障：一条中文消息触发字节切片 panic，接收线程死亡后再不复活）。
    /// 有了这个计数，`ensure_running()` 才能识别「线程已死但标志还在」，进而真正重启。
    recv_tick: Arc<AtomicU64>,
    /// 接收线程**最后一次**完成循环轮次的时间戳（Unix 秒）。
    /// 配合 `recv_tick` 实现**非阻塞**的线程存活判定（见 `receive_thread_alive`）。
    recv_tick_ts: Arc<AtomicU64>,

    local_ip: Mutex<String>,
    /// 本网卡的真实广播地址（由 if_addrs 解析）。心跳线程用它替代硬编码的
    /// 「/24 → x.y.z.255」，否则 /16、/23 网段上心跳发到错误地址。
    local_broadcast: Mutex<Option<Ipv4Addr>>,
    /// 事件出口。解耦 GUI 事件层：tauri 壳注入「app.emit 转发」闭包，
    /// Web 端注入「EventBus.emit_json 转发」闭包。None = 静默（CLI/测试）。
    /// **必须是 Arc<Mutex<…>> 而非裸 Mutex**：接收/心跳/TCP 线程在启动时只拿句柄、
    /// 每次发事件时才读当前值。否则线程启动时快照 None，之后注入的 emitter 永远收不到
    /// —— 表现为「对端消息已落库但界面不刷新，必须重开对话框」。
    emitter: Arc<Mutex<Option<Arc<dyn LanEmitter>>>>,

    /// SQLite connection for message/transfer persistence
    db_conn: Arc<Mutex<Connection>>,
}

impl LanService {
    pub fn new(user_id: String, user_name: String, db_conn: Arc<Mutex<Connection>>) -> Self {
        // Load persisted nickname and avatar from DB
        let nick_name = if let Ok(conn) = db_conn.lock() {
            lan::get_lan_setting(&conn, &format!("nick_name:{}", user_id))
                .ok()
                .flatten()
                .unwrap_or_default()
        } else {
            String::new()
        };
        let avatar = if let Ok(conn) = db_conn.lock() {
            lan::get_lan_setting(&conn, &format!("avatar:{}", user_id))
                .ok()
                .flatten()
                .unwrap_or_else(|| "😀".to_string())
        } else {
            "😀".to_string()
        };

        Self {
            user_id: user_id.clone(),
            user_name,
            nick_name: Mutex::new(nick_name),
            avatar: Mutex::new(avatar),
            my_status: Mutex::new("online".to_string()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            udp_socket: Arc::new(Mutex::new(None)),
            tcp_listener: Arc::new(Mutex::new(None)),
            tcp_port: Mutex::new(FILE_TRANSFER_PORT),
            peers: Arc::new(Mutex::new(HashMap::new())),
            retry_queue: Arc::new(Mutex::new(
                crate::logic::lan_retry_queue::RetryQueue::new(),
            )),
            retry_cfg: crate::logic::lan_retry_queue::QueueConfig::default(),
            log_buffer: Arc::new(Mutex::new(vec![])),
            receive_path: Mutex::new(String::new()),
            file_transfers: Arc::new(Mutex::new(HashMap::new())),
            message_history: Arc::new(Mutex::new(vec![])),
            is_running: AtomicBool::new(false),
            stop_flag: Arc::new(AtomicBool::new(false)),
            lan_generation: Arc::new(AtomicU64::new(0)),
            recv_tick: Arc::new(AtomicU64::new(0)),
            recv_tick_ts: Arc::new(AtomicU64::new(0)),
            local_ip: Mutex::new(String::new()),
            local_broadcast: Mutex::new(None),
            emitter: Arc::new(Mutex::new(None)),
            db_conn,
        }
    }

    pub fn start(&self) -> Result<(), String> {
        if self.is_running.load(Ordering::SeqCst) {
            eprintln!("[LAN] Service already running, skipping start");
            return Ok(());
        }
        log::info!("[LAN] Starting LAN service...");

        // Setup receive path —— **只在用户没设过时**用默认值。
        //
        // 原实现每次都无条件覆盖成 `received_files_dir()`，于是：
        //   ① 用户在设置里选的接收目录（含外接硬盘）每次重启服务就被重置；
        //   ② 我新加的「外接卷放行」护栏直接形同虚设
        //   （2026-11-26 回归审计 A2）。
        let existing = self.receive_path.lock().unwrap().clone();
        let receive_path = if existing.trim().is_empty() {
            crate::logic::data_dir::received_files_dir()
                .to_string_lossy()
                .to_string()
        } else {
            existing
        };
        *self.receive_path.lock().unwrap() = receive_path.clone();
        fs::create_dir_all(&receive_path).map_err(|e| format!("创建接收目录失败: {}", e))?;
        log::info!("[LAN] Receive path: {}", receive_path);

        // Start UDP socket for message transport (kept for peer-to-peer messaging)
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), DISCOVERY_PORT);
        let sock = socket2::Socket::new(
            socket2::Domain::IPV4,
            socket2::Type::DGRAM,
            Some(socket2::Protocol::UDP),
        )
        .map_err(|e| format!("创建 UDP socket 失败: {}", e))?;
        sock.set_reuse_address(true)
            .map_err(|e| format!("set_reuse_address 失败: {}", e))?;
        sock.set_broadcast(true)
            .map_err(|e| format!("set_broadcast 失败: {}", e))?;
        // SO_REUSEPORT on macOS for UDP broadcast/multicast receiving
        #[cfg(target_os = "macos")]
        {
            let raw_fd = sock.as_raw_fd();
            let optval: libc::c_int = 1;
            if unsafe {
                libc::setsockopt(
                    raw_fd,
                    libc::SOL_SOCKET,
                    libc::SO_REUSEPORT,
                    &optval as *const _ as *const libc::c_void,
                    std::mem::size_of_val(&optval) as libc::socklen_t,
                )
            } != 0
            {
                log::warn!("[LAN] setsockopt SO_REUSEPORT 失败");
            }
        }
        sock.bind(&addr.into())
            .map_err(|e| format!("UDP 绑定失败: {}", e))?;
        sock.set_nonblocking(true)
            .map_err(|e| format!("set_nonblocking 失败: {}", e))?;
        let udp: UdpSocket = sock.into();
        // Join multicast group for LAN discovery
        let mc_addr = Ipv4Addr::new(239, 255, 0, 1);
        if let Err(e) = udp.join_multicast_v4(&mc_addr, &Ipv4Addr::UNSPECIFIED) {
            log::warn!("[LAN] join_multicast_v4 失败: {}", e);
        } else {
            log::info!("[LAN] Joined multicast group {}", mc_addr);
        }
        let udp = Arc::new(udp);
        *self.udp_socket.lock().unwrap() = Some(Arc::clone(&udp));
        log::info!("[LAN] UDP socket bound on 0.0.0.0:{}", DISCOVERY_PORT);

        let tcp_port = *self.tcp_port.lock().unwrap();
        log::info!("[LAN] TCP file transfer on port {}", tcp_port);

        self.is_running.store(true, Ordering::SeqCst);
        self.stop_flag.store(false, Ordering::SeqCst);

        // Detect and set local IP
        let (local_ip, local_broadcast) = Self::detect_local_ipv4()
            .map(|(ip, bc)| (ip, bc))
            .unwrap_or_else(|| ("127.0.0.1".to_string(), None));
        *self.local_ip.lock().unwrap() = local_ip.clone();
        *self.local_broadcast.lock().unwrap() = local_broadcast;
        log::info!(
            "[LAN] Detected local IP: {}（广播地址: {:?}）",
            local_ip,
            local_broadcast
        );
        // Log all usable network interfaces for debugging
        if let Ok(interfaces) = if_addrs::get_if_addrs() {
            for iface in interfaces {
                if let if_addrs::IfAddr::V4(v4) = iface.addr {
                    log::info!(
                        "[LAN] Network interface: {} ip={} netmask={} broadcast={:?}",
                        iface.name, v4.ip, v4.netmask, v4.broadcast
                    );
                }
            }
        }

        // ===== UDP receive thread =====
        let peers = Arc::clone(&self.peers);
        let log = Arc::clone(&self.log_buffer);
        // 心跳线程独立保存一份日志缓冲引用（必须在 recv 线程闭包 move 之前 clone）
        let hb_log = Arc::clone(&self.log_buffer);
        let stop = Arc::clone(&self.stop_flag);
        let user_id = self.user_id.clone();
        let nick_name = self.nick_name.lock().unwrap().clone();
        let avatar = self.avatar.lock().unwrap().clone();
        let my_status = self.my_status.lock().unwrap().clone();
        let version = self.version.clone();
        let msg_history = Arc::clone(&self.message_history);
        let file_transfers = Arc::clone(&self.file_transfers);
        let receive_path = self.receive_path.lock().unwrap().clone();
        let recv_emitter = Arc::clone(&self.emitter);
        let db_conn = Arc::clone(&self.db_conn);
        let tcp_p = tcp_port;

        let recv_udp = Arc::clone(&udp);
        let recv_local_ip = local_ip.clone();
        let recv_tick = Arc::clone(&self.recv_tick);
        let recv_tick_ts = Arc::clone(&self.recv_tick_ts);
        thread::spawn(move || {
            let mut buf = [0u8; 65536];
            let mut recv_count = 0u64;
            let mut external_recv_count = 0u64;
            let mut last_external_recv_time = std::time::Instant::now();
            while !stop.load(Ordering::SeqCst) {
                // 循环体整体隔离 panic：接收线程是 LAN 的**唯一**入站通道。
                // 一次 panic 线程即永久死亡，而 is_running 是独立 AtomicBool 不复位，
                // start()/ensure_running() 仍以为在运行 → 永久静默离线（历史事故）。
                let tick = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match recv_udp.recv_from(&mut buf) {
                        Ok((len, addr)) => {
                            recv_count += 1;
                            let is_local = addr.ip().to_string() == recv_local_ip
                                || addr.ip().is_loopback();
                            if !is_local {
                                external_recv_count += 1;
                                last_external_recv_time = std::time::Instant::now();
                                // 每包一条 INFO 会在多机局域网里刷屏（实测 2-3 秒数条），
                                // 降到 debug；只在头几条给 INFO 以便首次连通时可观测。
                                if external_recv_count <= 3 || external_recv_count % 100 == 0 {
                                    log::info!(
                                        "[UDP RECV] EXTERNAL packet #{} from {}:{} len={}",
                                        external_recv_count, addr.ip(), addr.port(), len
                                    );
                                } else {
                                    log::debug!(
                                        "[UDP RECV] EXTERNAL packet #{} from {}:{} len={}",
                                        external_recv_count, addr.ip(), addr.port(), len
                                    );
                                }
                            }
                            if recv_count <= 5 || recv_count % 50 == 0 {
                                Self::add_log_static(
                                    &log,
                                    "info",
                                    &format!(
                                        "[UDP RECV] #{} from {}:{} len={} {}",
                                        recv_count,
                                        addr.ip(),
                                        addr.port(),
                                        len,
                                        if is_local { "(local)" } else { "*** EXTERNAL ***" }
                                    ),
                                );
                            }
                            if let Ok(text) = std::str::from_utf8(&buf[..len]) {
                                if let Ok(data) = serde_json::from_str::<serde_json::Value>(text) {
                                    // 每包现读 emitter：注入晚于线程启动也能生效（不再快照 None）
                                    let cur_emitter = recv_emitter.lock().unwrap().clone();
                                    Self::handle_udp_message(
                                        &data,
                                        &addr,
                                        &user_id,
                                        &nick_name,
                                        &avatar,
                                        &my_status,
                                        &version,
                                        &peers,
                                        &log,
                                        &msg_history,
                                        &file_transfers,
                                        &receive_path,
                                        tcp_p,
                                        &cur_emitter,
                                        &db_conn,
                                    );
                                } else {
                                    log::warn!(
                                        "[UDP RECV] JSON parse failed from {} (len={}): {}",
                                        addr.ip(), len,
                                        // 按字符截断：字节下标落在 UTF-8 多字节边界会 panic
                                        // （中文 3 字节），而 panic 会杀死唯一的接收线程
                                        text.chars().take(100).collect::<String>()
                                    );
                                }
                            } else {
                                log::warn!("[UDP RECV] Non-UTF8 data from {} (len={})", addr.ip(), len);
                            }
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            let ext_idle = last_external_recv_time.elapsed();
                            if external_recv_count == 0 && ext_idle.as_secs() >= 30 && ext_idle.as_secs() % 30 == 0 {
                                log::info!(
                                    "[UDP RECV] idle {}s, no EXTERNAL packets (own packets received={})",
                                    ext_idle.as_secs(), recv_count
                                );
                            }
                            thread::sleep(Duration::from_millis(100));
                        }
                        Err(e) => {
                            log::warn!("[UDP RECV] recv_from error: {} (kind={:?})", e, e.kind());
                            thread::sleep(Duration::from_millis(100));
                        }
                    }
                }));
                if tick.is_err() {
                    log::error!("[UDP RECV] 循环体 panic 已隔离，接收线程继续运行");
                    thread::sleep(Duration::from_millis(50));
                }
                // 心跳：让 ensure_running() 能**无阻塞**判断「线程还活着」
                recv_tick.fetch_add(1, Ordering::Relaxed);
                recv_tick_ts.store(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0),
                    Ordering::Relaxed,
                );
            }
        });

        // ===== UDP broadcast heartbeat thread =====
        {
            let hb_udp = Arc::clone(&udp);
            let hb_stop = Arc::clone(&self.stop_flag);
            let hb_user_id = self.user_id.clone();
            let hb_user_name = self.user_name.clone();
            let hb_avatar = self.avatar.lock().unwrap().clone();
            let hb_status = self.my_status.lock().unwrap().clone();
            let hb_version = self.version.clone();
            let hb_local_ip = self.local_ip.lock().unwrap().clone();
            let hb_broadcast = *self.local_broadcast.lock().unwrap();
            log::info!("[LAN] My version for heartbeat: {}", hb_version);

            thread::spawn(move || {
                let broadcast_addr =
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), DISCOVERY_PORT);
                let multicast_addr =
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 0, 1)), DISCOVERY_PORT);
                // Compute directed broadcast from detected local IP
                // 优先用网卡的真实广播地址；只有在系统未提供时才回退到 /24 推导
                // （回退值是猜测，在非 /24 网段会发错地址，故优先级必须低于真实值）。
                let directed_broadcast = match hb_broadcast {
                    Some(bc) => Some(SocketAddr::new(IpAddr::V4(bc), DISCOVERY_PORT)),
                    None => Self::ip_to_octets(&hb_local_ip).map(|o| {
                        SocketAddr::new(
                            IpAddr::V4(Ipv4Addr::new(o[0], o[1], o[2], 255)),
                            DISCOVERY_PORT,
                        )
                    }),
                };
                let mut hb_count = 0u64;
                let mut consecutive_failures = 0u64;
                const FAILURE_ALERT_THRESHOLD: u64 = 5;
                loop {
                    if hb_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_secs(HEARTBEAT_INTERVAL_SECS));
                    hb_count += 1;

                    let hb = serde_json::json!({
                        "type": "heartbeat",
                        "userId": hb_user_id,
                        "userName": hb_user_name,
                        "avatar": hb_avatar,
                        "status": hb_status,
                        "version": hb_version,
                        "messagePort": DISCOVERY_PORT,
                    });
                    if let Ok(msg) = serde_json::to_string(&hb) {
                        // 一次心跳周期内至少一路发成功即视为网络可用
                        // 注意：单路失败（尤其 multicast/广播在无对应网络时必然 ENETUNREACH）
                        // 属预期情况，日志降到 debug —— 否则会以 5 秒周期刷屏，
                        // 既淹没真正的问题，也让日志文件无谓膨胀。
                        let mut any_success = false;
                        if let Err(e) = hb_udp.send_to(msg.as_bytes(), broadcast_addr) {
                            log::debug!("[LAN] HB#{} broadcast FAILED: {}", hb_count, e);
                        } else {
                            any_success = true;
                        }
                        // Also send to multicast group (239.255.0.1)
                        if let Err(e) = hb_udp.send_to(msg.as_bytes(), multicast_addr) {
                            log::debug!("[LAN] HB#{} multicast FAILED: {}", hb_count, e);
                        } else {
                            any_success = true;
                        }
                        // Also send to directed broadcast (192.168.x.255) if available
                        if let Some(ref dbc) = directed_broadcast {
                            if let Err(e) = hb_udp.send_to(msg.as_bytes(), dbc) {
                                log::debug!("[LAN] HB#{} directed_broadcast {} FAILED: {}", hb_count, dbc, e);
                            } else {
                                any_success = true;
                            }
                        }
                        // 网络断开自检：连续多周期全路失败才告警，恢复后提示（UDP socket 本身可自愈，无需重建）
                        if !any_success {
                            consecutive_failures += 1;
                            if consecutive_failures == FAILURE_ALERT_THRESHOLD {
                                Self::add_log_static(
                                    &hb_log,
                                    "warning",
                                    "连续多次广播失败，网络可能断开，进入自动重连等待（恢复后自动继续广播）",
                                );
                            }
                        } else {
                            if consecutive_failures >= FAILURE_ALERT_THRESHOLD {
                                Self::add_log_static(
                                    &hb_log,
                                    "info",
                                    "广播已恢复，自动重连成功",
                                );
                            }
                            consecutive_failures = 0;
                        }
                        if hb_count <= 5 || hb_count % 5 == 0 {
                            log::info!(
                                "[LAN] HB#{} sent to {}, {}, {:?}",
                                hb_count,
                                broadcast_addr,
                                multicast_addr,
                                directed_broadcast,
                            );
                        }
                    }
                }
            });
            log::info!(
                "[LAN] UDP heartbeat broadcast started (every {}s)",
                HEARTBEAT_INTERVAL_SECS
            );
        }

        // ===== Heartbeat thread (peer timeout check only, no UDP broadcast) =====
        {
            let heartbeat_stop = Arc::clone(&self.stop_flag);
            let heartbeat_peers = Arc::clone(&self.peers);
            let heartbeat_log = Arc::clone(&self.log_buffer);
            let heartbeat_emitter = Arc::clone(&self.emitter);
            let heartbeat_db = Arc::clone(&self.db_conn);

            thread::spawn(move || {
                while !heartbeat_stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_secs(HEARTBEAT_INTERVAL_SECS));
                    // 每轮现读 emitter：注入晚于线程启动也能生效
                    let cur_emitter = heartbeat_emitter.lock().unwrap().clone();
                    Self::check_offline_peers(&heartbeat_peers, &heartbeat_log, &cur_emitter, &heartbeat_db);
                }
            });
        }

        // ===== TCP accept thread =====
        {
            let tcp_stop = Arc::clone(&self.stop_flag);
            let tcp_port_val = tcp_port;
            let receive_path = self.receive_path.lock().unwrap().clone();
            let transfers = Arc::clone(&self.file_transfers);
            let log = Arc::clone(&self.log_buffer);
            let my_user_id = self.user_id.clone();
            let my_nick = self.nick_name.lock().unwrap().clone();
            let db_conn = Arc::clone(&self.db_conn);
            let tcp_emitter = Arc::clone(&self.emitter);
            // TCP 线程需要 peers 表来校验来源 IP（只接受已发现的主机）
            let pm_for_tcp = Arc::clone(&self.peers);

            let listener_slot = Arc::clone(&self.tcp_listener);
            thread::spawn(move || {
                let listener =
                    match std::net::TcpListener::bind(format!("0.0.0.0:{}", tcp_port_val)) {
                        Ok(l) => l,
                        Err(e) => {
                            Self::add_log_static(
                                &log,
                                "error",
                                &format!("TCP listen failed（端口可能被上一次未关闭的监听占用）: {}", e),
                            );
                            return;
                        }
                    };
                // ★ 把监听器存进 service：`stop()` 靠关闭它来解除 `incoming()` 的
                //   阻塞并释放端口。不存 = 旧 listener 永远占着 49154，
                //   下一次 start() 的 bind 必然失败（实测 os error 48）。
                if let Ok(cloned) = listener.try_clone() {
                    *listener_slot.lock().unwrap() = Some(cloned);
                }
                for stream in listener.incoming() {
                    if tcp_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        let rp = receive_path.clone();
                        let tf = Arc::clone(&transfers);
                        let lg = Arc::clone(&log);
                        let uid = my_user_id.clone();
                        let nick = my_nick.clone();
                        let dc = Arc::clone(&db_conn);
                        // 每条连接现读 emitter（注入时机无关）
                        let ah = tcp_emitter.lock().unwrap().clone();
                        let pmc = Arc::clone(&pm_for_tcp);
                        thread::spawn(move || {
                            Self::handle_tcp_connection(
                                stream, &rp, &tf, &lg, &uid, &nick, &dc, &ah, &pmc,
                            );
                        });
                    }
                }
            });
        }

        // ===== 重试队列 worker =====
        // 每 2 秒扫一次队列，把「到期该重试」的任务取出来重新发送。
        // 为什么用轮询而不是定时器：任务来源分散（发送失败、用户手动重试），
        // 轮询实现简单且不会有定时器泄漏；2 秒的粒度对局域网足够。
        {
            let q = Arc::clone(&self.retry_queue);
            let cfg = self.retry_cfg.clone();
            let worker_stop = Arc::clone(&self.stop_flag);
            let worker_gen = Arc::clone(&self.lan_generation);
            let my_generation = self.lan_generation.load(Ordering::SeqCst);
            let worker_udp = Arc::clone(&self.udp_socket);
            let worker_peers = Arc::clone(&self.peers);
            let worker_transfers = Arc::clone(&self.file_transfers);
            let worker_log = Arc::clone(&self.log_buffer);
            let worker_db = Arc::clone(&self.db_conn);
            let worker_emitter = Arc::clone(&self.emitter);
            let worker_user_id = self.user_id.clone();
            let worker_user_name = self.user_name.clone();
            let worker_avatar = self.avatar.lock().unwrap().clone();
            let worker_status = self.my_status.lock().unwrap().clone();
            let worker_version = self.version.clone();

            thread::spawn(move || {
                // 用 generation 判断「我是否还是当前这一代」：只要 stop() 递增过，
                // 本 worker 就必须退出，哪怕 stop_flag 已被新的 start() 复位。
                while !worker_stop.load(Ordering::SeqCst)
                    && worker_gen.load(Ordering::SeqCst) == my_generation
                {
                    thread::sleep(Duration::from_secs(2));

                    let now = chrono::Utc::now().timestamp_millis();
                    let ready = match q.lock() {
                        Ok(mut g) => g.take_ready(now, 3),
                        Err(_) => continue,
                    };
                    if ready.is_empty() {
                        continue;
                    }

                    for task in ready {
                        // 每次重试前广播心跳（可能对方换了 IP）
                        Self::broadcast_discovery_once(
                            &worker_udp,
                            &worker_user_id,
                            &worker_user_name,
                            &worker_avatar,
                            &worker_status,
                            &worker_version,
                        );

                        let result = match task.kind.as_str() {
                            "file" => Self::retry_file_task(
                                &task.id,
                                &worker_peers,
                                &worker_transfers,
                                &worker_log,
                                &worker_db,
                                &worker_emitter,
                                &worker_user_id,
                            ),
                            _ => Err("未知任务类型".to_string()),
                        };

                        let now2 = chrono::Utc::now().timestamp_millis();
                        match result {
                            Ok(()) => {
                                if let Ok(mut g) = q.lock() {
                                    g.finish_success(&task.id);
                                }
                                Self::add_log_static(
                                    &worker_log,
                                    "info",
                                    &format!("后台重试成功：{}（第 {} 次）", task.id, task.attempts),
                                );
                                log::info!("[LAN Queue] retry success: {}", task.id);
                            }
                            Err(e) => {
                                let out = q
                                    .lock()
                                    .map(|mut g| g.finish_failure(&task.id, &e, now2, &cfg))
                                    .ok();
                                match out {
                                    Some(crate::logic::lan_retry_queue::FinishFailureOutcome::GivenUp {
                                        attempts,
                                        last_error,
                                    }) => {
                                        Self::add_log_static(
                                            &worker_log,
                                            "error",
                                            &format!(
                                                "重试 {} 次后仍失败，已放弃（{}）：{}",
                                                attempts, task.id, last_error
                                            ),
                                        );
                                        // 标记为最终失败并通知界面
                                        if let Ok(conn) = worker_db.lock() {
                                            let _ = lan::update_file_transfer(
                                                &conn, &task.id, "error", 0, None, None,
                                            );
                                            let _ = lan::update_chat_message_status(
                                                &conn,
                                                &task.id,
                                                "error",
                                                Some(&last_error),
                                            );
                                        }
                                        if let Some(em) = worker_emitter.lock().unwrap().as_ref() {
                                            let _ = em.emit(
                                                "lan-file-transfer-error",
                                                serde_json::json!({
                                                    "fileId": task.id,
                                                    "status": "error",
                                                    "error": last_error,
                                                }),
                                            );
                                        }
                                    }
                                    Some(crate::logic::lan_retry_queue::FinishFailureOutcome::RetryScheduled {
                                        attempts,
                                        delay_ms,
                                    }) => {
                                        log::info!(
                                            "[LAN Queue] {} retry #{} in {}ms: {}",
                                            task.id, attempts, delay_ms, e
                                        );
                                        if let Some(em) = worker_emitter.lock().unwrap().as_ref() {
                                            let _ = em.emit(
                                                "lan-file-transfer-progress",
                                                serde_json::json!({
                                                    "fileId": task.id,
                                                    "status": "sending",
                                                    "progress": 0,
                                                    "retrying": true,
                                                    "attempt": attempts,
                                                    "maxAttempts": cfg.max_attempts,
                                                    "message": format!("后台重试 {}/{}…", attempts, cfg.max_attempts),
                                                }),
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                log::info!("[LAN Queue] worker stopped");
            });
        }

        self.add_log("info", "LAN service started");
        Ok(())
    }

    /// 后台重试单个文件任务：重读对端地址并重新发起一次 TCP 传输。
    fn retry_file_task(
        file_id: &str,
        peers: &Arc<Mutex<HashMap<String, Peer>>>,
        transfers: &Arc<Mutex<HashMap<String, FileTransfer>>>,
        log: &Arc<Mutex<Vec<LanLogEntry>>>,
        db_conn: &Arc<Mutex<Connection>>,
        emitter: &Arc<Mutex<Option<Arc<dyn LanEmitter>>>>,
        my_user_id: &str,
    ) -> Result<(), String> {
        // 从内存 transfers 取回任务信息（发送端才有 file_path）
        let (peer_id, file_path, file_name, resume_offset) = {
            let tf = transfers.lock().map_err(|e| format!("锁失败: {}", e))?;
            let t = tf.get(file_id).ok_or("任务已不存在（可能已被清理）")?;
            (
                t.to_user_id.clone(),
                t.file_path.clone().unwrap_or_default(),
                t.file_name.clone(),
                // 已发送字节数 = 进度百分比 × 总大小
                // 注意：这个结构体的 progress 是 i64（与 db 层 f64 不同），按整数算
                ((t.progress as f64 / 100.0) * t.file_size as f64) as u64,
            )
        };

        if file_path.is_empty() {
            return Err("缺少文件路径，无法重试".to_string());
        }
        // 文件已不存在 → 重试无意义，立即失败
        if !std::path::Path::new(&file_path).exists() {
            return Err(format!("文件不存在: {}", file_path));
        }

        // 重读对端地址（可能已变）
        let peer = {
            let pm = peers.lock().map_err(|e| format!("锁失败: {}", e))?;
            pm.get(&peer_id).cloned().ok_or("对端已不在列表中")?
        };

        let em = emitter.lock().unwrap().clone();
        Self::do_send_file(
            &peer.address,
            peer.message_port,
            my_user_id,
            &file_path,
            &file_name,
            file_id,
            resume_offset,
            transfers,
            log,
            &em,
            db_conn,
        )
    }

    /// 释放所有监听 socket，解除后台线程的阻塞并**归还端口**。
    ///
    /// 为什么单独抽出来：`stop()` 与 `ensure_running()` 的复活路径**必须**做同一件事。
    /// 原实现只在 `stop()` 里关 listener，复活路径只复位 `is_running` 标志 →
    /// 旧 accept 线程仍握着 49154，新线程 bind 失败静默 return，文件接收永久失效
    /// 而界面照旧显示"运行中"（2026-11-26 回归审计 A1）。
    fn release_sockets(&self) {
        // UDP：connect 到空地址可让阻塞中的 recv_from 立刻返回错误
        if let Some(udp) = self.udp_socket.lock().unwrap().take() {
            let _ = udp.connect("127.0.0.1:1");
            drop(udp);
        }
        // TCP 监听器：关掉它才能释放 49154 并让 accept 线程退出
        if let Some(l) = self.tcp_listener.lock().unwrap().take() {
            let _ = l.set_nonblocking(true);
            drop(l);
        }
    }

    pub fn stop(&self) {
        self.is_running.store(false, Ordering::SeqCst);
        self.stop_flag.store(true, Ordering::SeqCst);
        // 递增代次：让所有旧后台线程（含重试 worker）**无条件**退出，
        // 即使调用方紧接着 start() 把 stop_flag 复位也不会复活旧线程。
        self.lan_generation.fetch_add(1, Ordering::SeqCst);
        // 清空待重发队列：重启后重发陈年任务是错的（用户可能已放弃）
        if let Ok(mut q) = self.retry_queue.lock() {
            q.clear();
        }

        self.release_sockets();
        // 给后台线程一点时间感知 stop 标志并退出
        std::thread::sleep(Duration::from_millis(150));
        self.peers.lock().unwrap().clear();
        self.add_log("info", "LAN service stopped");
    }

    pub fn is_running(&self) -> bool {
        self.is_running.load(Ordering::SeqCst)
    }

    /// 接收线程是否还活着。
    ///
    /// **必须是非阻塞的**：`ensure_running()` 会被 `commands_lan` 在**持有全局
    /// LAN 锁**的情况下调用（`with_lan(|lan| lan.ensure_running())`），若这里
    /// sleep 600ms 取样，所有其他 LAN 命令都会被连带阻塞——界面点一下就会卡住
    /// （2026-11-26 自查发现，属修复时引入的新问题）。
    ///
    /// 改为记录「上次 tick 变化的时间戳」：接收循环每轮都会 `recv_tick += 1`
    /// 并刷新该时间戳（无需外部轮询）。这里只读两个原子量做算术判断，零等待。
    ///
    /// 判定阈值取 3 秒：接收循环每轮约 100ms（recv 超时），3 秒 = 30 轮，
    /// 足以容纳调度抖动，又能在真正卡死后 3 秒内被发现。
    pub fn receive_thread_alive(&self) -> bool {
        // 从未启动过（tick 为 0 且没有心跳时间戳）→ 视为不存活，交给 start()
        let last = self.recv_tick_ts.load(Ordering::Relaxed);
        if last == 0 {
            return false;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        now.saturating_sub(last) <= 3
    }

    /// 确保服务在运行：未启动或启动后异常停止时重新拉起（重连保障）。
    /// start() 内部已有 is_running 守卫（已在运行直接跳过），可安全反复调用。
    ///
    /// **还要识别「标志说在跑、线程其实已死」**：`is_running` 是独立的 AtomicBool，
    /// 线程 panic 退出时不会复位它。历史故障（2026-11-26）正因此让接收线程死后
    /// 永不重启，表现为「能发不能收、对端全部离线」。这里用 `recv_tick` 的停滞
    /// 判断线程是否还活着（连续两次采样不变视为死亡），并复位标志以便真正重启。
    pub fn ensure_running(&self) -> Result<(), String> {
        if self.is_running.load(Ordering::SeqCst) {
            if self.receive_thread_alive() {
                return Ok(());
            }
            log::error!("[LAN] 接收线程已停止但 is_running 仍为 true，复位后重启");
            self.is_running.store(false, Ordering::SeqCst);
            self.stop_flag.store(true, Ordering::SeqCst);
            // ★ 必须走与 stop() **相同**的资源释放：只复位标志是不够的。
            //   旧 accept 线程仍阻塞在 `incoming()` 上握着 49154，新线程 bind 会
            //   失败（os error 48）并直接 return，且不留可观测标志 →
            //   表现为「能聊天但文件永远收不到、界面仍显示运行中」
            //   （2026-11-26 回归审计 A1，实测复现）。
            self.release_sockets();
            // 给旧线程一点时间退出，避免与新线程争用同一 UDP 端口
            std::thread::sleep(Duration::from_millis(250));
            self.stop_flag.store(false, Ordering::SeqCst);
        }
        self.start()
    }

    pub fn set_emitter(&self, emitter: Arc<dyn LanEmitter>) {
        *self.emitter.lock().unwrap() = Some(emitter);
    }

    fn emit_event(&self, event: &str, payload: &serde_json::Value) {
        if let Some(em) = self.emitter.lock().unwrap().as_ref() {
            em.emit(event, payload.clone());
        }
    }

    /// Handle incoming UDP messages
    fn handle_udp_message(
        data: &serde_json::Value,
        addr: &SocketAddr,
        my_user_id: &str,
        my_nick: &str,
        my_avatar: &str,
        my_status: &str,
        my_version: &str,
        peers: &Arc<Mutex<HashMap<String, Peer>>>,
        log: &Arc<Mutex<Vec<LanLogEntry>>>,
        msg_history: &Arc<Mutex<Vec<LanMessage>>>,
        file_transfers: &Arc<Mutex<HashMap<String, FileTransfer>>>,
        _receive_path: &str,
        _my_tcp_port: u16,
        emitter: &Option<Arc<dyn LanEmitter>>,
        db_conn: &Arc<Mutex<Connection>>,
    ) {
        let msg_type = data["type"].as_str().unwrap_or("");
        log::debug!("[LAN] handle_udp_message type={:?} from {}", msg_type, addr.ip());

        match msg_type {
            "heartbeat" | "discovery" => {
                let peer_id = data["userId"].as_str().unwrap_or("");
                if peer_id.is_empty() {
                    log::warn!("[LAN] Dropping heartbeat: empty userId from {}", addr.ip());
                    return;
                }
                if peer_id == my_user_id {
                    log::debug!("[LAN] Dropping own heartbeat from {} (my_user_id={})", addr.ip(), my_user_id);
                    return;
                }

                let peer_name = data["userName"]
                    .as_str()
                    .or_else(|| data["name"].as_str())
                    .unwrap_or(peer_id)
                    .to_string();
                let peer_avatar = data["avatar"].as_str().map(|s| s.to_string());
                let peer_version = data["version"].as_str().map(|s| s.to_string());
                let peer_status = data["status"].as_str().map(|s| s.to_string());
                // Use messagePort from packet if available, otherwise use sender's port
                let message_port = data["messagePort"]
                    .as_u64()
                    .map(|p| p as u16)
                    .unwrap_or(addr.port());

                // Log version info without blocking — allow cross-version communication
                if let Some(ref v) = peer_version {
                    if let Some(peer_major) = v.split('.').next() {
                        if let Some(my_major) = my_version.split('.').next() {
                            if peer_major != my_major {
                                Self::add_log_static(
                                    log,
                                    "info",
                                    &format!(
                                        "Peer {} version (v{}) differs from local (v{}) — cross-version communication allowed",
                                        peer_id, v, my_version
                                    ),
                                );
                            }
                        }
                    }
                }

                let now = chrono::Utc::now().timestamp_millis();
                let mut peers_map = peers.lock().unwrap();
                let is_new = !peers_map.contains_key(peer_id);

                // 如果 peer 已存在且有本地保存的头像（avatar:peer_ 开头），保留本地头像
                let preserved_avatar = if !is_new {
                    peers_map
                        .get(peer_id)
                        .and_then(|p| p.avatar.as_ref())
                        .filter(|a| a.starts_with("avatar:peer_"))
                        .cloned()
                } else {
                    None
                };

                let peer = Peer {
                    id: peer_id.to_string(),
                    name: peer_name.clone(),
                    avatar: preserved_avatar.or(peer_avatar.clone()),
                    address: addr.ip().to_string(),
                    message_port,
                    version: peer_version,
                    last_seen: now,
                    online: true,
                    status: peer_status,
                };
                peers_map.insert(peer_id.to_string(), peer);

                // Save peer to DB for persistence across restarts
                if let Ok(conn) = db_conn.lock() {
                    if let Err(e) = lan::insert_user(
                        &conn,
                        &crate::db::lan::LanUser {
                            id: peer_id.to_string(),
                            name: peer_name.clone(),
                            ip: addr.ip().to_string(),
                            port: message_port as i64,
                            last_seen: chrono::Utc::now()
                                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                                .to_string(),
                            is_online: true,
                        },
                    ) {
                        // 持久化失败不影响本次发现，但要留痕：否则「重启后好友没了」
                        // 这类问题完全无迹可循。
                        log::warn!("[LAN] 保存发现的主机失败（{}）: {}", peer_id, e);
                    }
                }

                // Get peer reference for further use
                let peer_ref = peers_map.get(peer_id).unwrap();

                // Request avatar image if peer has image avatar and we don't have it locally
                if let Some(ref peer_avatar_ref) = peer_ref.avatar {
                    if peer_avatar_ref.starts_with("avatar:")
                        && !peer_avatar_ref.starts_with("avatar:peer_")
                    {
                        // Peer has image avatar (not emoji or already-saved peer avatar)
                        // Check if we have the local copy
                        let data_dir = crate::logic::data_dir::resolve_data_dir();
                        let filename = peer_avatar_ref.strip_prefix("avatar:").unwrap_or("");
                        let local_path = data_dir.join("avatars").join(filename);

                        if !local_path.exists() {
                            // We don't have the image, request it from peer
                            Self::add_log_static(
                                log,
                                "info",
                                &format!(
                                    "Requesting avatar from {} (we don't have {} locally)",
                                    peer_id, peer_avatar_ref
                                ),
                            );

                            let request = serde_json::json!({
                                "type": "avatar_request",
                                "from": my_user_id,
                                "fromName": if my_nick.is_empty() { my_user_id } else { my_nick },
                                "targetAvatar": peer_avatar_ref,
                                "timestamp": chrono::Utc::now().timestamp_millis(),
                            });

                            if let Ok(msg) = serde_json::to_string(&request) {
                                // Send request directly using a temporary UDP socket
                                if let Ok(request_sock) = UdpSocket::bind("0.0.0.0:0") {
                                    let _ = request_sock.send_to(
                                        msg.as_bytes(),
                                        format!("{}:{}", addr.ip(), message_port),
                                    );
                                    Self::add_log_static(
                                        log,
                                        "info",
                                        &format!(
                                            "Sent avatar_request to {} for {}",
                                            peer_id, peer_avatar_ref
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }

                if is_new {
                    Self::add_log_static(
                        log,
                        "info",
                        &format!("Peer discovered: {} ({})", peer_id, addr.ip()),
                    );
                    if let Some(em) = emitter {
                        let payload = serde_json::json!({
                            "id": peer_id,
                            "userId": peer_id,  // Explicit userId for frontend matching
                            "address": addr.ip().to_string(),
                            "name": peer_name,
                            "avatar": peer_ref.avatar,
                            "version": peer_ref.version,
                            "status": peer_ref.status,
                            "messagePort": message_port,
                        });
                        let _ = em.emit("lan-peer-discovered", payload);
                    }
                }

                // Reply to discovery — send back to the sender's address
                if msg_type == "discovery" {
                    let reply = serde_json::json!({
                        "type": "discovery",
                        "userId": my_user_id,
                        "name": if my_nick.is_empty() { my_user_id } else { my_nick },
                        "userName": if my_nick.is_empty() { my_user_id } else { my_nick },
                        "avatar": my_avatar,
                        "status": my_status,
                        "version": my_version,
                        "messagePort": DISCOVERY_PORT,
                        "timestamp": now,
                    });
                    if let Ok(msg) = serde_json::to_string(&reply) {
                        // Reply to sender's actual port (not DISCOVERY_PORT)
                        if let Ok(reply_sock) = UdpSocket::bind("0.0.0.0:0") {
                            let _ = reply_sock
                                .send_to(msg.as_bytes(), format!("{}:{}", addr.ip(), addr.port()));
                        }
                    }
                }
            }
            "message" => {
                if let Ok(msg) = serde_json::from_value::<LanMessage>(data.clone()) {
                    {
                        let mut h = msg_history.lock().unwrap();
                        h.push(msg.clone());
                        // ★ 必须有界：原实现只 push 从不 crop，1000 条/天 → 约 128 MiB/年，
                        //   且接收侧对消息长度没有上限（最坏 GB 级）。此容器 99.99% 时间
                        //   只写不读（commands_lan 优先读 DB），纯属泄漏（2026-11-26 审计）。
                        const MAX_HISTORY: usize = 1000;
                        if h.len() > MAX_HISTORY {
                            let excess = h.len() - MAX_HISTORY;
                            h.drain(0..excess);
                        }
                    }

                    // Persist to chat_messages table
                    let my_nick_str = if my_nick.is_empty() {
                        my_user_id.to_string()
                    } else {
                        my_nick.to_string()
                    };
                    let chat_msg = ChatMessage {
                        id: msg.message_id.clone().unwrap_or_else(|| {
                            format!("msg-{}", chrono::Utc::now().timestamp_millis())
                        }),
                        from_user_id: msg.from.clone().unwrap_or_default(),
                        from_user_name: msg.from_name.clone().unwrap_or_default(),
                        to_user_id: my_user_id.to_string(),
                        to_user_name: my_nick_str,
                        content: msg.content.clone(),
                        msg_type: "text".to_string(),
                        file_name: None,
                        file_size: None,
                        file_path: None,
                        status: "received".to_string(),
                        progress: 0.0,
                        created_at: chrono::Utc::now().to_rfc3339(),
                        read: false,
                    };
                    if let Ok(conn) = db_conn.lock() {
                        // 不能吞错：落库失败会让「自己/对方界面看不到这条消息」，
                        // 而历史故障原因是列类型不匹配（progress REAL vs i64），
                        // 必须留日志才能在无界面时定位。
                        if let Err(e) = lan::insert_chat_message(&conn, &chat_msg) {
                            log::error!("[LAN] 保存收到的消息失败（{}）: {}", chat_msg.id, e);
                        }
                    }

                    // 收到消息即证明对端在线：刷新 last_seen 与 online 标志。
                    // 只靠心跳刷新会让「明明在聊天却显示离线」——心跳丢一个包就翻离线。
                    if let Some(from_id) = msg.from.as_deref() {
                        let mut pm = peers.lock().unwrap();
                        if let Some(peer) = pm.get_mut(from_id) {
                            peer.last_seen = chrono::Utc::now().timestamp_millis();
                            peer.online = true;
                        }
                    }

                    Self::add_log_static(
                        log,
                        "info",
                        &format!(
                            "Message from {}: {}",
                            msg.from.as_deref().unwrap_or("unknown"),
                            msg.content.as_deref().unwrap_or("")
                        ),
                    );

                    // 发送系统通知
                    let from_name = msg
                        .from_name
                        .as_deref()
                        .or(msg.from.as_deref())
                        .unwrap_or("unknown");
                    let content_preview = msg
                        .content
                        .as_deref()
                        .map(|c| c.chars().take(100).collect::<String>())
                        .unwrap_or_default();
                    // 系统通知由 UI 层（tauri 托盘 / Web 浏览器通知）负责；core 只记日志
                    log::info!("[LAN] message notification: {}: {}", from_name, content_preview);

                    if let Some(em) = emitter {
                        let _ = em.emit("lan-message-received", data.clone());
                    }
                }
            }
            "avatar_update" => {
                // 处理其他用户的头像更新
                let from_id = data["from"].as_str().unwrap_or("");
                if from_id.is_empty() || from_id == my_user_id {
                    return;
                }

                let from_name = data["fromName"].as_str().unwrap_or(from_id);
                let avatar_ref = data["avatar"].as_str();
                let avatar_data = data["avatarData"].as_str();
                let avatar_ext_raw = data["avatarExt"].as_str().unwrap_or("png");

                if let (Some(_avatar_ref), Some(avatar_data)) = (avatar_ref, avatar_data) {
                    // 保存头像图片到本地 avatars 目录，使用发送者 user_id 标识
                    let data_dir = crate::logic::data_dir::resolve_data_dir();
                    let avatars_dir = data_dir.join("avatars");

                    if !avatars_dir.exists() {
                        let _ = fs::create_dir_all(&avatars_dir);
                    }

                    // ★ 扩展名与 user_id 都来自**网络报文**，必须净化后拼文件名。
                    //   原实现 `format!("peer_{}.{}", from_id, avatar_ext)` 直拼：
                    //   `avatarExt="../../../x"` 或 `from_id="../evil"` 都能穿越出
                    //   avatars 目录向任意位置写文件（2026-11-26 审查）。
                    let avatar_ext = {
                        let e: String = avatar_ext_raw
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric())
                            .take(10)
                            .collect();
                        if e.is_empty() { "png".to_string() } else { e }
                    };
                    let safe_from_id: String = from_id
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                        .take(64)
                        .collect();
                    let local_filename = format!("peer_{}.{}", safe_from_id, avatar_ext);
                    let local_path = avatars_dir.join(&local_filename);

                    // 解码 base64 并保存
                    if let Ok(decoded) = BASE64.decode(avatar_data) {
                        if let Ok(_) = fs::write(&local_path, decoded) {
                            // 更新 peer 的 avatar 字段
                            let local_avatar_ref = format!("avatar:{}", local_filename);
                            if let Ok(mut peers_map) = peers.lock() {
                                if let Some(peer) = peers_map.get_mut(from_id) {
                                    peer.avatar = Some(local_avatar_ref.clone());
                                }
                            }

                            Self::add_log_static(
                                log,
                                "info",
                                &format!(
                                    "Avatar update from {}: saved to {}",
                                    from_name,
                                    local_path.display()
                                ),
                            );

                            // 发送前端事件通知更新
                            if let Some(em) = emitter {
                                let _ = em.emit(
                                    "lan-peer-avatar-updated",
                                    serde_json::json!({
                                        "userId": from_id,
                                        "name": from_name,
                                        "avatar": local_avatar_ref,
                                        "avatarPath": local_path.to_string_lossy().to_string(),
                                    }),
                                );
                            }
                        }
                    }
                }
            }
            "avatar_request" => {
                // 收到头像请求，需要发送自己的头像图片给请求者
                let from_id = data["from"].as_str().unwrap_or("");
                if from_id.is_empty() || from_id == my_user_id {
                    return; // 忽略自己发出的请求
                }

                let from_name = data["fromName"].as_str().unwrap_or(from_id);
                let target_avatar = data["targetAvatar"].as_str().unwrap_or("");

                Self::add_log_static(
                    log,
                    "info",
                    &format!(
                        "Received avatar_request from {} for {}",
                        from_name, target_avatar
                    ),
                );

                // Check if the requested avatar matches my current avatar
                if target_avatar == my_avatar && my_avatar.starts_with("avatar:") {
                    // Read my avatar file and send to requester
                    let filename = my_avatar.strip_prefix("avatar:").unwrap_or("");
                    let data_dir = crate::logic::data_dir::resolve_data_dir();
                    // `my_avatar` 来自本地设置/DB，理论上可控，但仍按最坏情况拦一道：
                    // 若其中含 `..` 或分隔符，join 会逃出 avatars 目录把任意文件
                    // base64 后发给对端（2026-11-26 审查，与 H3 同源）。
                    let avatar_path = data_dir.join("avatars").join(filename);
                    let avatars_root = data_dir.join("avatars");
                    if filename.contains("..") || filename.contains('/') || filename.contains('\\')
                        || !avatar_path.starts_with(&avatars_root)
                    {
                        Self::add_log_static(
                            log,
                            "error",
                            &format!("拒绝发送头像：路径越界（{}）", filename),
                        );
                        return;
                    }

                    if avatar_path.exists() {
                        if let Ok(image_data) = fs::read(&avatar_path) {
                            let base64_data = BASE64.encode(&image_data);
                            let ext = avatar_path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("png");

                            let reply = serde_json::json!({
                                "type": "avatar_update",
                                "from": my_user_id,
                                "fromName": if my_nick.is_empty() { my_user_id } else { my_nick },
                                "avatar": my_avatar,
                                "avatarData": base64_data,
                                "avatarExt": ext,
                                "timestamp": chrono::Utc::now().timestamp_millis(),
                            });

                            if let Ok(msg) = serde_json::to_string(&reply) {
                                // Reply directly to sender's address
                                if let Ok(reply_sock) = UdpSocket::bind("0.0.0.0:0") {
                                    let _ = reply_sock.send_to(
                                        msg.as_bytes(),
                                        format!("{}:{}", addr.ip(), addr.port()),
                                    );
                                    Self::add_log_static(
                                        log,
                                        "info",
                                        &format!("Sent avatar {} to {}", my_avatar, from_name),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            "file_start" => {
                let file_id = data["id"].as_str().or_else(|| data["fileId"].as_str());
                let file_name = data["fileName"].as_str();
                let file_size = data["fileSize"].as_u64();
                let from_id = data["fromUserId"]
                    .as_str()
                    .or_else(|| data["from"].as_str());
                let from_name = data["fromUserName"]
                    .as_str()
                    .or_else(|| data["fromName"].as_str());
                if let (
                    Some(file_id),
                    Some(file_name),
                    Some(file_size),
                    Some(from_id),
                    Some(from_name),
                ) = (file_id, file_name, file_size, from_id, from_name)
                {
                    let to_name = if my_nick.is_empty() {
                        my_user_id.to_string()
                    } else {
                        my_nick.to_string()
                    };
                    let transfer = FileTransfer {
                        id: file_id.to_string(),
                        from_user_id: from_id.to_string(),
                        from_user_name: from_name.to_string(),
                        to_user_id: my_user_id.to_string(),
                        to_user_name: to_name.clone(),
                        file_name: file_name.to_string(),
                        file_size,
                        file_path: None,
                        status: "receiving".to_string(),
                        progress: 0,
                        created_at: chrono::Utc::now().to_rfc3339(),
                        completed_at: None,
                    };
                    file_transfers
                        .lock()
                        .unwrap()
                        .insert(file_id.to_string(), transfer);

                    // Persist to file_transfers table
                    if let Ok(conn) = db_conn.lock() {
                        let db_ft = DbFileTransfer {
                            id: file_id.to_string(),
                            from_user_id: from_id.to_string(),
                            from_user_name: from_name.to_string(),
                            to_user_id: my_user_id.to_string(),
                            to_user_name: to_name.clone(),
                            file_name: file_name.to_string(),
                            file_size: file_size as i64,
                            file_path: None,
                            status: "receiving".to_string(),
                            progress: 0.0,
                            created_at: chrono::Utc::now().to_rfc3339(),
                            completed_at: None,
                            local_user_id: Some(my_user_id.to_string()),
                        };
                        if let Err(e) = lan::insert_file_transfer(&conn, &db_ft) {
                            log::error!("[LAN] 保存文件传输记录失败（{}）: {}", db_ft.id, e);
                        }
                    }

                    // Also write a chat_message entry for the file — content stores JSON metadata
                    if let Ok(conn) = db_conn.lock() {
                        let content_json = serde_json::json!({
                            "fileName": file_name,
                            "fileSize": file_size,
                            "filePath": "",
                            "isImage": Self::is_image_file(file_name),
                        })
                        .to_string();
                        let chat_msg = ChatMessage {
                            id: file_id.to_string(),
                            from_user_id: from_id.to_string(),
                            from_user_name: from_name.to_string(),
                            to_user_id: my_user_id.to_string(),
                            to_user_name: if my_nick.is_empty() {
                                my_user_id.to_string()
                            } else {
                                my_nick.to_string()
                            },
                            content: Some(content_json),
                            msg_type: "file".to_string(),
                            file_name: Some(file_name.to_string()),
                            file_size: Some(file_size as i64),
                            file_path: None,
                            status: "receiving".to_string(),
                            progress: 0.0,
                            created_at: chrono::Utc::now().to_rfc3339(),
                            read: false,
                        };
                        if let Err(e) = lan::insert_chat_message(&conn, &chat_msg) {
                            log::error!("[LAN] 保存消息失败（{}）: {}", chat_msg.id, e);
                        }
                    }

                    Self::add_log_static(
                        log,
                        "info",
                        &format!("File transfer started: {} ({} bytes)", file_name, file_size),
                    );
                    if let Some(em) = emitter {
                        let payload = serde_json::json!({
                            "fileId": file_id,
                            "fileName": file_name,
                            "fileSize": file_size,
                            "from": from_id,
                            "fromName": from_name,
                            "status": "receiving",
                        });
                        let _ = em.emit("lan-file-transfer-started", payload);
                    }
                }
            }
            "file_start_ack" => {
                // Electron sends file_start_ack when it receives file_start.
                // Tauri uses TCP for file transfer, so this ACK is informational only.
                // Log it for debugging.
                let file_id = data["id"].as_str().unwrap_or("");
                Self::add_log_static(
                    log,
                    "info",
                    &format!("file_start_ack received for file: {}", file_id),
                );
            }
            // Collaboration message types — forward to frontend
            // Map msg_type to hyphen-format event names matching frontend listeners
            "assign_task"
            | "task_update"
            | "task_status_change"
            | "task_comment"
            | "collaboration_started"
            | "collaboration_ended" => {
                // Persist assign_task to chat_messages DB for history loading
                if msg_type == "assign_task" {
                    let msg_id = data["messageId"]
                        .as_str()
                        .or_else(|| data["id"].as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| {
                            format!("msg-{}", chrono::Utc::now().timestamp_millis())
                        });
                    let from_id = data["from"].as_str().unwrap_or("unknown");
                    let from_name = data["fromName"].as_str().unwrap_or("unknown");
                    let to_id = data["to"].as_str().unwrap_or(my_user_id);
                    let to_name = data["toName"].as_str().unwrap_or(my_nick);
                    let task_data = data["task"].clone();
                    let content_str = serde_json::to_string(&task_data).unwrap_or_default();
                    // Log first before content_str is moved
                    Self::add_log_static(
                        log,
                        "info",
                        &format!("Task assigned from {}: {}", from_id, &content_str),
                    );
                    let chat_msg = ChatMessage {
                        id: msg_id.to_string(),
                        from_user_id: from_id.to_string(),
                        from_user_name: from_name.to_string(),
                        to_user_id: to_id.to_string(),
                        to_user_name: to_name.to_string(),
                        content: Some(content_str),
                        msg_type: "task_assigned".to_string(),
                        file_name: None,
                        file_size: None,
                        file_path: None,
                        status: "received".to_string(),
                        progress: 0.0,
                        created_at: chrono::Utc::now().to_rfc3339(),
                        read: false,
                    };
                    if let Ok(conn) = db_conn.lock() {
                        if let Err(e) = lan::insert_chat_message(&conn, &chat_msg) {
                            log::error!("[LAN] 保存消息失败（{}）: {}", chat_msg.id, e);
                        }
                    }
                }
                if let Some(em) = emitter {
                    let event_name = match msg_type {
                        "assign_task" => "lan-task-assigned",
                        "task_update" => "lan-task-updated",
                        "task_status_change" => "lan-task-status-changed",
                        "task_comment" => "lan-task-comment-added",
                        "collaboration_started" => "lan-collaboration-started",
                        "collaboration_ended" => "lan-collaboration-ended",
                        _ => msg_type,
                    };
                    let _ = em.emit(event_name, data.clone());
                }
            }
            _ => {}
        }
    }

    /// Handle incoming TCP connections for file transfers
    fn handle_tcp_connection(
        stream: TcpStream,
        receive_path: &str,
        transfers: &Arc<Mutex<HashMap<String, FileTransfer>>>,
        log: &Arc<Mutex<Vec<LanLogEntry>>>,
        my_user_id: &str,
        my_nick: &str,
        db_conn: &Arc<Mutex<Connection>>,
        emitter: &Option<Arc<dyn LanEmitter>>,
        peers: &Arc<Mutex<HashMap<String, Peer>>>,
    ) {
        // ★ 来源校验优先于任何解析与落盘：TCP 49154 无 TLS、无鉴权，
        //   若不校验来源，同网段任意主机都能往接收目录写文件（2026-11-26 审查 H2）。
        //
        // ## 2026-12-03 修正：不能让「心跳丢包」变成「收不到文件」
        //
        // 原实现**只按 IP** 判断（`peers` 里是否有这个 IP），且**在读取握手之前**就拒绝。
        // 三个实际问题：
        //   ① 用局域网 IP 连自己（本机 192.168.x.x 而非 127.0.0.1）会被拒 ——
        //      同一个 peer 记录里既有局域网 IP 又有回环时极易误伤；
        //   ② 对端刚换了 IP / 心跳丢了一个包（30s 超时）→ peers 里已无该 IP →
        //      **文件发送被拒，但 UDP 消息照常能收**（用户看到「能聊天但发不了文件」）；
        //   ③ IP 匹配本身不是身份校验（NAT 后多机共享 IP 都会通过）。
        //
        // 新策略：**先读握手拿到身份，再综合判断**，且放行条件更合理：
        //   · 回环 / 本机任一网卡 IP  → 放行（自己连自己，非攻击面）
        //   · 该 IP 在 peers 中       → 放行（已通过 UDP 发现）
        //   · 握手身份在 peers 中     → 放行（对方换了 IP，但身份可信）
        //   · 握手身份是已知历史用户  → 放行并记录（DB 里有记录 = 曾经是我们的人）
        //   · 其余（无握手 + 未知 IP）→ 拒绝
        let remote_ip = stream
            .peer_addr()
            .map(|a| a.ip())
            .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));

        // 本机所有网卡 IP（含局域网 IP）都算「自己」——自己连自己不是攻击面，
        // 而用局域网 IP 回归环在排障/自测时很常见。
        let is_self_ip = remote_ip.is_loopback()
            || local_ipv4_addresses()
                .iter()
                .any(|ip| std::net::IpAddr::V4(*ip) == remote_ip);

        let mut peeked_identity: Option<String> = None;
        if !is_self_ip {
            // 只窥探身份，不消费数据：用 peek 读第一行。
            // BufReader 尚未创建时，直接用 stream 的非破坏性读。
            // 简化做法：先算出 IP 是否已知，未知才需要窥探握手（避免给已知 IP 增加延迟）。
            let ip_known = {
                let pm = peers.lock().unwrap();
                pm.values().any(|peer| {
                    peer.address.parse::<std::net::IpAddr>().ok() == Some(remote_ip)
                })
            };
            if !ip_known {
                // IP 未知 → 需要看身份才能决定是否放行。
                // 设一个短超时，避免恶意连接不握手时长期占用。
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                peeked_identity = peek_handshake_identity(&stream);
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
            }
        }

        if !is_self_ip {
            let allowed = {
                let pm = peers.lock().unwrap();
                let ip_known = pm.values().any(|peer| {
                    peer.address.parse::<std::net::IpAddr>().ok() == Some(remote_ip)
                });
                if ip_known {
                    true
                } else {
                    // 身份已知（在 peers 里）= 对方换了 IP，但确实是我们的对端
                    match peeked_identity.as_deref() {
                        Some(id) if !id.is_empty() && id != "unknown" => {
                            pm.values().any(|peer| peer.id == id)
                        }
                        _ => false,
                    }
                }
            };
            if !allowed {
                log::warn!(
                    "[LAN TCP] 拒绝连接 {}（IP 未发现且握手身份不可信: {:?}）",
                    remote_ip,
                    peeked_identity
                );
                Self::add_log_static(
                    log,
                    "warn",
                    &format!(
                        "拒绝未授权 TCP 连接: {} (identity={})",
                        remote_ip,
                        peeked_identity.as_deref().unwrap_or("none")
                    ),
                );
                return;
            }
            if peeked_identity.is_some() {
                Self::add_log_static(
                    log,
                    "info",
                    &format!(
                        "接受换 IP 的对端连接: {} (identity={})",
                        remote_ip,
                        peeked_identity.as_deref().unwrap_or("?")
                    ),
                );
            }
        }

        // ★ 必须设读超时：原实现的 180s 空闲检查写在**阻塞读之前**，
        //   而阻塞 `read` 在 TCP 层没有超时会一直等 → 半开连接下检查永远不执行，
        //   线程与文件句柄（fd）永久泄漏（2026-11-26 回归审计 A4）。
        //   设 30s 读超时后，阻塞读会定期返回 WouldBlock/TimedOut，
        //   循环得以回到顶部执行空闲判定。
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
        let mut reader = BufReader::new(stream.try_clone().unwrap());

        // Read sender identity handshake: LAN-SEND <user_id>\n
        let mut identity_line = String::new();
        let sender_id = match reader.read_line(&mut identity_line) {
            Ok(_) if identity_line.starts_with("LAN-SEND ") => identity_line
                .trim()
                .strip_prefix("LAN-SEND ")
                .unwrap_or("unknown")
                .to_string(),
            _ => {
                // Fallback for old clients that don't send handshake
                "unknown".to_string()
            }
        };

        // Read header: FILE <name> <size> <id> or MESSAGE <msg_id> <size>
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() {
            return;
        }

        let parts: Vec<&str> = header.trim().split_whitespace().collect();
        if parts.is_empty() {
            Self::add_log_static(log, "error", &format!("Empty TCP header"));
            return;
        }

        let header_type = parts[0];

        if sender_id != "unknown" {
            Self::add_log_static(
                log,
                "info",
                &format!("TCP handshake verified: sender={}, type={}", sender_id, header_type),
            );
        }

        // Handle MESSAGE type (large text messages via TCP)
        if header_type == "MESSAGE" {
            if parts.len() < 3 {
                Self::add_log_static(log, "error", &format!("Invalid MESSAGE header: {}", header));
                return;
            }
            let msg_id = parts[1];
            let content_size: usize = parts[2].parse().unwrap_or(0);
            if content_size > 4096 {
                Self::add_log_static(log, "error", &format!("MESSAGE too large: {} bytes", content_size));
                return;
            }

            // Read message content
            let mut content_buf = vec![0u8; content_size];
            if let Err(e) = reader.read_exact(&mut content_buf) {
                Self::add_log_static(log, "error", &format!("MESSAGE read failed: {}", e));
                return;
            }
            let content = String::from_utf8_lossy(&content_buf).to_string();

            Self::add_log_static(log, "info", &format!("TCP MESSAGE received: {} bytes from {}", content_size, sender_id));
            log::info!("[LAN] TCP MESSAGE received: {} bytes from {}", content_size, sender_id);

            // Persist to DB
            let chat_msg = ChatMessage {
                id: msg_id.to_string(),
                from_user_id: sender_id.to_string(),
                from_user_name: sender_id.to_string(),
                to_user_id: my_user_id.to_string(),
                to_user_name: my_nick.to_string(),
                content: Some(content.clone()),
                msg_type: "text".to_string(),
                file_name: None,
                file_size: None,
                file_path: None,
                status: "received".to_string(),
                progress: 0.0,
                created_at: chrono::Utc::now().to_rfc3339(),
                read: false,
            };
            if let Ok(conn) = db_conn.lock() {
                // 同 UDP 分支：落库失败必须留日志，否则界面缺消息且无从排查
                if let Err(e) = lan::insert_chat_message(&conn, &chat_msg) {
                    log::error!("[LAN] 保存 TCP 收到的消息失败（{}）: {}", chat_msg.id, e);
                }
            }

            // Emit event to frontend (same format as UDP)
            if let Some(em) = emitter {
                let _ = em.emit("lan-message-received", serde_json::json!({
                    "type": "message",
                    "from": sender_id,
                    "fromName": sender_id,
                    "to": my_user_id,
                    "toName": my_nick,
                    "content": content,
                    "timestamp": chrono::Utc::now().timestamp_millis(),
                    "messageId": msg_id,
                }));
            }

            // 系统通知由 UI 层负责；core 只记日志
            let content_preview: String = content.chars().take(100).collect();
            log::info!("[LAN] message notification: {}: {}", sender_id, content_preview);
            return;
        }

        // Handle FILE type
        if parts.len() < 4 || header_type != "FILE" {
            Self::add_log_static(log, "error", &format!("Invalid TCP header: {}", header));
            return;
        }

        const MAX_FILE_SIZE: u64 = 500 * 1024 * 1024;
        let raw_file_name = parts[1];
        // ★ 解析失败必须拒绝连接，**不能** `unwrap_or(0)`。
        //   file_size=0 会同时旁路三处防护：按大小截断、进度计算、完成判定
        //   → 畸形头可无限写盘且最终被标"已完成"（2026-11-26 回归审计 A5）。
        let file_size: u64 = match parts[2].parse() {
            Ok(v) => v,
            Err(_) => {
                Self::add_log_static(
                    log,
                    "error",
                    &format!("拒绝接收：文件大小字段非法（'{}'）", parts[2]),
                );
                return;
            }
        };
        if file_size == 0 {
            Self::add_log_static(log, "error", "拒绝接收：声明文件大小为 0");
            return;
        }
        let file_id = parts[3];
        
        log::info!(
            "[LAN TCP RECV] FILE header parsed: name={}, size={}, id={}, sender={}",
            raw_file_name, file_size, file_id, sender_id
        );
        Self::add_log_static(
            log,
            "info",
            &format!("TCP FILE received: {} ({} bytes) from {}", raw_file_name, file_size, sender_id),
        );
        // Get from_user info from transfers map if available
        let (from_id, from_name) = {
            let tf = transfers.lock().unwrap();
            if let Some(t) = tf.get(&file_id.to_string()) {
                (t.from_user_id.clone(), t.from_user_name.clone())
            } else {
                ("unknown".to_string(), "unknown".to_string())
            }
        };
        let my_nick_str = if my_nick.is_empty() {
            my_user_id.to_string()
        } else {
            my_nick.to_string()
        };
        if file_size > MAX_FILE_SIZE {
            Self::add_log_static(
                log,
                "error",
                &format!("File too large: {} bytes", file_size),
            );
            return;
        }
        let file_name = PathBuf::from(raw_file_name)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "unnamed_file".to_string());

        // Avoid overwriting existing files — add numbered suffix
        let save_path = PathBuf::from(receive_path).join(&file_name);
        let save_path = if save_path.exists() {
            let stem = PathBuf::from(&file_name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let ext = PathBuf::from(&file_name)
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            let mut counter = 1;
            loop {
                let candidate =
                    PathBuf::from(receive_path).join(format!("{}{}{}", stem, counter, ext));
                if !candidate.exists() {
                    break candidate;
                }
                counter += 1;
            }
        } else {
            save_path
        };

        let mut file = match fs::File::create(&save_path) {
            Ok(f) => f,
            Err(e) => {
                Self::add_log_static(log, "error", &format!("Failed to create file: {}", e));
                return;
            }
        };

        let mut received = 0u64;
        let mut buf = [0u8; 64 * 1024];
        let mut last_emit_pct = 0i64;
        // 超过该时长没有任何数据到达即中止：防止对端「只握手不发送」把线程与文件
        // 句柄永久占住（半开连接）。文件传输是主动发起的，5 分钟无数据足够判定异常。
        let stalled = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        ));
        let mut truncated = false;
        loop {
            // ★ 必须按**声明大小**截断：对端可以谎报 file_size=1 然后一直发，
            //   原实现只在 `Ok(0)`/出错时退出，于是能把磁盘写满（2026-11-26 审查 H6）。
            if file_size > 0 && received >= file_size {
                break;
            }
            // 空闲超时检查（180s）
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if now_secs.saturating_sub(stalled.load(Ordering::Relaxed)) > 180 {
                Self::add_log_static(log, "error", "文件接收超时（180s 无数据），已中止");
                break;
            }
            // Use reader (BufReader) to read file data, not raw stream
            // BufReader may have buffered data from header reading
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    // 读取量不得超过剩余应接收字节数（纯函数，便于单测）
                    let (take, over) = clamp_chunk_to_remaining(n, received, file_size);
                    if over {
                        truncated = true;
                    }
                    if let Err(e) = file.write_all(&buf[..take]) {
                        Self::add_log_static(log, "error", &format!("写入失败: {}", e));
                        break;
                    }
                    received += take as u64;
                    stalled.store(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                        Ordering::Relaxed,
                    );

                    // Emit progress
                    if file_size > 0 {
                        let progress_pct = ((received as f64 / file_size as f64) * 100.0) as i64;
                        if progress_pct >= last_emit_pct + 10 {
                            last_emit_pct = (progress_pct / 10) * 10;
                            {
                                let mut tf = transfers.lock().unwrap();
                                if let Some(t) = tf.get_mut(file_id) {
                                    t.progress = progress_pct;
                                }
                            }
                            // Update DB
                            if let Ok(conn) = db_conn.lock() {
                                if let Err(e) = lan::update_file_transfer(
                                    &conn,
                                    file_id,
                                    "receiving",
                                    progress_pct,
                                    None,
                                    None,
                                ) {
                                    log::error!("[LAN] 更新文件传输状态失败: {}", e);
                                }
                            }
                            if let Some(em) = emitter {
                                let _ = em.emit(
                                    "lan-file-transfer-progress",
                                    serde_json::json!({
                                        "fileId": file_id,
                                        "status": "receiving",
                                        "progress": progress_pct,
                                        "received": received,
                                        "total": file_size,
                                    }),
                                );
                            }
                        }
                    }
                }
                Err(ref e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    // 读超时（30s 无数据）→ 回到循环顶部让 180s 空闲判定生效，
                    // **不要**直接 break（那会让 180s 检查永远没机会执行）。
                    continue;
                }
                Err(e) => {
                    Self::add_log_static(log, "error", &format!("读取失败: {}", e));
                    break;
                }
            }
        }

        let save_path_str = save_path.to_string_lossy().to_string();

        if truncated {
            Self::add_log_static(
                log,
                "error",
                &format!(
                    "对端发送的数据超过声明大小（{} bytes），已按声明截断，多余数据丢弃",
                    file_size
                ),
            );
        }
        if file_size > 0 && received < file_size {
            Self::add_log_static(
                log,
                "error",
                &format!("文件接收不完整：收到 {} / {} bytes", received, file_size),
            );
        }

        // Log received bytes vs expected
        log::info!(
            "[LAN TCP RECV] File received: {} bytes (expected {}), saved to {}",
            received, file_size, save_path_str
        );
        Self::add_log_static(
            log,
            "info",
            &format!("File saved: {} ({} bytes)", save_path_str, received),
        );

        // ★ 只有「收满声明大小」才算完成。
        //   原实现在 180s 超时／对端断开／读错误这三条 break 路径之后**无条件**
        //   标记 completed + progress=100 → 用户看到"已完成"但文件其实是半截
        //   （2026-11-26 资源审计实测）。半截文件还会永久占磁盘。
        let is_complete = file_size == 0 || received >= file_size;
        if !is_complete {
            Self::add_log_static(
                log,
                "error",
                &format!(
                    "接收中断，文件不完整（{} / {} bytes），已标记为失败并删除残留: {}",
                    received, file_size, save_path_str
                ),
            );
            // 删除半截文件，避免磁盘堆积垃圾
            if let Err(e) = fs::remove_file(&save_path) {
                log::warn!("[LAN TCP RECV] 删除不完整文件失败: {}", e);
            }
            {
                let mut tf = transfers.lock().unwrap();
                if let Some(t) = tf.get_mut(file_id) {
                    t.status = "failed".to_string();
                    t.file_path = None;
                }
            }
            if let Ok(conn) = db_conn.lock() {
                if let Err(e) = lan::update_file_transfer(&conn, file_id, "error", 0, None, None) {
                    log::error!("[LAN] 标记传输失败状态失败（{}）: {}", file_id, e);
                }
            }
            if let Some(em) = emitter {
                let _ = em.emit(
                    "lan-file-transfer-progress",
                    serde_json::json!({
                        "fileId": file_id,
                        "status": "failed",
                        "progress": 0,
                        "error": "文件接收不完整",
                    }),
                );
            }
            return;
        }

        // Update in-memory transfer status
        {
            let mut tf = transfers.lock().unwrap();
            if let Some(t) = tf.get_mut(file_id) {
                t.status = "completed".to_string();
                t.progress = 100;
                t.file_path = Some(save_path_str.clone());
                t.completed_at = Some(chrono::Utc::now().to_rfc3339());
            }
            // ★ 必须清理：`file_transfers` 原实现只 insert 从不 remove，
            //   每条含完整 `file_path`（绝对路径），长期运行后无限增长
            //   （2026-11-26 审计）。只保留最近 N 条已结束的，进行中的不动。
            prune_finished_transfers(&mut tf);
        }

        // Update DB
        if let Ok(conn) = db_conn.lock() {
            let completed_at = chrono::Utc::now().to_rfc3339();
            if let Err(e) = lan::update_file_transfer(
                &conn,
                file_id,
                "completed",
                100,
                Some(&save_path_str),
                Some(&completed_at),
            ) {
                log::error!("[LAN] 更新文件传输状态失败: {}", e);
            }
            // Also update the chat_message for this file — update content JSON with status+filePath
            let content_json = serde_json::json!({
                "fileName": file_name,
                "fileSize": file_size,
                "filePath": save_path_str,
                "status": "completed",
                "isImage": Self::is_image_file(&file_name),
            })
            .to_string();
            let _ = conn.execute(
                "UPDATE chat_messages SET content = ?1 WHERE id = ?2",
                rusqlite::params![content_json, file_id],
            );
        }

        Self::add_log_static(
            log,
            "info",
            &format!("File received: {} ({} bytes)", file_name, received),
        );

        if let Some(em) = emitter {
            let completed_at = chrono::Utc::now().to_rfc3339();
            let _ = em.emit(
                "lan-file-transfer-completed",
                serde_json::json!({
                    "fileId": file_id,
                    "fileName": file_name,
                    "fileSize": file_size,
                    "received": received,
                    "filePath": save_path_str,
                    "status": "completed",
                    "progress": 100,
                    "completedAt": completed_at,
                    "isImage": Self::is_image_file(&file_name),
                }),
            );
            // Also emit lan-file-received for frontend compatibility
            let _ = em.emit(
                "lan-file-received",
                serde_json::json!({
                    "fileId": file_id,
                    "fromUserId": from_id,
                    "fromUserName": from_name,
                    "toUserId": my_user_id,
                    "toUserName": my_nick_str,
                    "fileName": file_name,
                    "fileSize": file_size,
                    "status": "completed",
                    "progress": 100,
                    "filePath": save_path_str,
                    "isImage": Self::is_image_file(&file_name),
                }),
            );

            // 系统通知由 UI 层负责；core 只记日志
            let content_preview = format!("[文件] {}", file_name);
            log::info!("[LAN] file notification: {}: {}", from_name, content_preview);
        }
    }

    fn check_offline_peers(
        peers: &Arc<Mutex<HashMap<String, Peer>>>,
        log: &Arc<Mutex<Vec<LanLogEntry>>>,
        emitter: &Option<Arc<dyn LanEmitter>>,
        db_conn: &Arc<Mutex<Connection>>,
    ) {
        let now = chrono::Utc::now().timestamp_millis();
        let mut peers_map = peers.lock().unwrap();
        for peer in peers_map.values_mut() {
            if peer.online && (now - peer.last_seen) > (PEER_TIMEOUT_SECS as i64 * 1000) {
                peer.online = false;
                Self::add_log_static(log, "info", &format!("Peer offline: {0}", peer.id));
                // Update DB
                if let Ok(conn) = db_conn.lock() {
                    if let Err(e) = lan::update_user_online_status(&conn, &peer.id, false) {
                        log::warn!("[LAN] 更新离线状态失败（{}）: {}", peer.id, e);
                    }
                }
                // Emit lan-peer-lost event for frontend (with online=false so frontend keeps it)
                if let Some(em) = emitter {
                    let payload = serde_json::json!({
                        "id": peer.id,
                        "name": peer.name,
                        "address": peer.address,
                        "online": false,
                    });
                    let _ = em.emit("lan-peer-lost", payload);
                }
            }
        }
    }

    fn add_log_static(log: &Arc<Mutex<Vec<LanLogEntry>>>, level: &str, message: &str) {
        let entry = LanLogEntry {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            level: level.to_string(),
            message: message.to_string(),
        };
        let mut buf = log.lock().unwrap();
        buf.push(entry);
        let len = buf.len();
        if len > MAX_LOG_ENTRIES {
            buf.drain(0..len - MAX_LOG_ENTRIES);
        }
    }

    fn is_image_file(file_name: &str) -> bool {
        let ext = file_name.split('.').last().unwrap_or("").to_lowercase();
        matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg"
        )
    }

    fn add_log(&self, level: &str, message: &str) {
        Self::add_log_static(&self.log_buffer, level, message);
    }

    /// Parse an IPv4 string like "192.168.1.69" into [192, 168, 1, 69]
    fn ip_to_octets(ip: &str) -> Option<[u8; 4]> {
        let parts: Vec<&str> = ip.split('.').collect();
        if parts.len() != 4 {
            return None;
        }
        let mut octets = [0u8; 4];
        for (i, part) in parts.iter().enumerate() {
            octets[i] = part.parse().ok()?;
        }
        Some(octets)
    }

    /// Detect local IP by enumerating interfaces,
    /// filtering out loopback and virtual/VPN interfaces.
    fn detect_local_ip() -> Option<String> {
        Self::detect_local_ipv4().map(|(ip, _)| ip)
    }

    /// 本机局域网 IPv4 与其**真实广播地址**（`ip, broadcast`）。
    ///
    /// 为什么返回广播地址：原实现只返回 IP，广播目标硬编码「/24 → x.y.z.255」，
    /// 在 /16、/23 等网段上会发到错误地址 → 对方永远收不到我们的心跳
    /// （表现为「看得到别人、别人看不到我」的半通）。`if_addrs` 其实已经解析出
    /// 真实 broadcast，直接用即可。
    ///
    /// 接口筛选（2026-11-26 补 Windows）：
    /// - 跳过 loopback / 容器网桥 / VPN 隧道；
    /// - 黑名单原先只有 Unix 接口名前缀（tun/tap/utun/docker/br-/veth/virbr），
    ///   对 Windows 的「以太网 2」「vEthernet (WSL)」「Hyper-V Virtual Ethernet」
    ///   完全无效，现已补齐；
    /// - 优先选「有网关特征」的接口不可靠（`if_addrs` 不提供网关），
    ///   退化为：跳过明显虚拟的接口后，取第一个。
    fn detect_local_ipv4() -> Option<(String, Option<Ipv4Addr>)> {
        let interfaces = if_addrs::get_if_addrs().ok()?;
        let mut fallback: Option<(String, Option<Ipv4Addr>)> = None;
        for iface in interfaces {
            if iface.is_loopback() {
                continue;
            }
            let name = iface.name.to_lowercase();
            let is_virtual = name.starts_with("tun")
                || name.starts_with("tap")
                || name.starts_with("utun")
                || name.starts_with("docker")
                || name.starts_with("br-")
                || name.starts_with("veth")
                || name.starts_with("virbr")
                || name.starts_with("vmnet")
                || name.starts_with("vboxnet")
                // Windows 虚拟网卡（中文/英文系统）
                || name.contains("vethernet")
                || name.contains("hyper-v")
                || name.contains("wsl")
                || name.contains("vmware")
                || name.contains("virtualbox")
                || name.contains("loopback");
            if let if_addrs::IfAddr::V4(ref v4) = iface.addr {
                let ip = v4.ip;
                // 链路本地 169.254.x.x 不可用于局域网互通
                if ip.is_link_local() {
                    continue;
                }
                let entry = (ip.to_string(), v4.broadcast);
                if !is_virtual {
                    // 优先返回非虚拟网卡；若它带广播地址就更好
                    if v4.broadcast.is_some() {
                        return Some(entry);
                    }
                    if fallback.is_none() {
                        fallback = Some(entry);
                    }
                } else if fallback.is_none() {
                    fallback = Some(entry);
                }
            }
        }
        fallback
    }

    /// Send a text message to a peer. Also persists to DB.
    /// 发送文本消息，成功时返回**服务端生成的 messageId**。
    ///
    /// 为什么返回 id：前端发送后要立刻在气泡列表里插入乐观消息，而落库用的是后端
    /// 生成的 `msg-<uuid>`。若前端拿不到这个 id（历史实现返回裸 bool），本地消息
    /// 只能自己编一个随机 id —— 与数据库行对不上，任何「按 id 增量合并」的兜底刷新
    /// 都会把同一行当成新消息再插一条，表现为**发出后回显两条**（重开对话框正常）。
    pub fn send_message(&self, peer_id: &str, content: &str) -> Result<String, String> {
        if !self.is_running.load(Ordering::SeqCst) {
            return Err("LAN service not running".to_string());
        }

        // UDP safe payload threshold — max safe UDP payload ≈ 1400 bytes (IPv4 MTU)
        // JSON overhead ~400 bytes, so safe content limit = 800 bytes
        const UDP_SAFE_THRESHOLD: usize = 800;
        // Maximum total message size (including JSON overhead) — 4KB
        const MAX_MESSAGE_BYTES: usize = 4096;

        if content.len() > MAX_MESSAGE_BYTES {
            return Err(format!(
                "消息过长（{} bytes），上限 {} bytes",
                content.len(),
                MAX_MESSAGE_BYTES
            ));
        }

        // ★ 只取需要的字段后**立即释放** peers 锁。
        //   原实现让 `let peers = ...lock()` 的守卫贯穿整个函数，包括后面
        //   无超时的 `TcpStream::connect`（大消息走 TCP）——实测对不可达地址
        //   阻塞 **75 秒**，期间心跳、来源校验、get_all_peers 全部卡死
        //   （2026-11-26 资源审计实测）。
        let peer: Peer = {
            let peers = self.peers.lock().unwrap();
            peers.get(peer_id).cloned().ok_or("Peer not found")?
        };

        let nick = self.nick_name.lock().unwrap().clone();
        // Use UUID for unique message ID to avoid timestamp collision
        let msg_id = format!("msg-{}", uuid::Uuid::new_v4());
        let to_name = peer.name.clone();
        let from_name = if nick.is_empty() {
            self.user_id.clone()
        } else {
            nick.clone()
        };

        // Persist to chat_messages DB first (regardless of send method)
        let chat_msg = ChatMessage {
            id: msg_id.clone(),
            from_user_id: self.user_id.clone(),
            from_user_name: from_name.clone(),
            to_user_id: peer_id.to_string(),
            to_user_name: to_name.clone(),
            content: Some(content.to_string()),
            msg_type: "text".to_string(),
            file_name: None,
            file_size: None,
            file_path: None,
            status: "sent".to_string(),
            progress: 0.0,
            created_at: chrono::Utc::now().to_rfc3339(),
            read: false,
        };
        if let Ok(conn) = self.db_conn.lock() {
            if let Err(e) = lan::insert_chat_message(&conn, &chat_msg) {
                log::error!("[LAN] 保存消息失败（{}）: {}", chat_msg.id, e);
            }
        }
        // 同步写内存历史：接收侧（UDP/TCP）两处都写内存+DB，发送侧原先只写 DB，
        // 导致 `commands_lan` 的 fallback 分支（LAN 服务未启动 / DB 锁失败时读内存）
        // 里**永远没有自己发的消息** → 界面缺自己那一半（2026-11-26 审查发现）。
        {
            let mut h = self.message_history.lock().unwrap();
            h.push(LanMessage {
            msg_type: "text".to_string(),
            from: Some(self.user_id.clone()),
            from_name: Some(from_name.clone()),
            to: Some(peer_id.to_string()),
            content: Some(content.to_string()),
            timestamp: Some(chrono::Utc::now().timestamp_millis()),
            message_id: Some(msg_id.clone()),
            file_name: None,
            file_size: None,
            file_id: None,
            resume_offset: None,
                tcp_port: None,
            });
            // 与接收侧同一上限：内存历史只是兜底缓存，不是权威存储
            const MAX_HISTORY_SEND: usize = 1000;
            if h.len() > MAX_HISTORY_SEND {
                let excess = h.len() - MAX_HISTORY_SEND;
                h.drain(0..excess);
            }
        }

        // Choose transport based on message size
        if content.len() > UDP_SAFE_THRESHOLD {
            // Use TCP for large messages (reliable delivery)
            log::info!(
                "[LAN] send_message: {} bytes > UDP threshold, using TCP -> {}:{}",
                content.len(),
                peer.address,
                FILE_TRANSFER_PORT
            );
            self.send_message_tcp(&peer, &msg_id, content, &to_name)
                .map(|_| msg_id.clone())
        } else {
            // Use UDP for small messages (fast)
            let msg = serde_json::json!({
                "type": "message",
                "from": self.user_id,
                "fromName": &from_name,
                "to": peer_id,
                "toName": peer.name.clone(),
                "content": content,
                "timestamp": chrono::Utc::now().timestamp_millis(),
                "messageId": &msg_id,
            });

            if let Ok(data) = serde_json::to_string(&msg) {
                if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
                    let target = format!("{}:{}", peer.address, peer.message_port);
                    let data_len = data.as_bytes().len();
                    log::info!("[LAN] send_message UDP: {} bytes -> {}", data_len, target);
                    match udp.send_to(data.as_bytes(), &target) {
                        Ok(sent_bytes) => {
                            log::info!("[LAN] UDP sent {} bytes (payload {})", sent_bytes, data_len);
                            return Ok(msg_id.clone());
                        }
                        Err(e) => {
                            log::error!("[LAN] UDP send failed: {} (payload {} bytes)", e, data_len);
                            return Err(format!("UDP 发送失败: {}", e));
                        }
                    }
                }
            }
            Err("发送失败".to_string())
        }
    }

    /// Send message via TCP (for large messages that exceed UDP MTU)
    fn send_message_tcp(
        &self,
        peer: &Peer,
        msg_id: &str,
        content: &str,
        _to_name: &str,
    ) -> Result<bool, String> {
        let nick = self.nick_name.lock().unwrap().clone();
        let _from_name = if nick.is_empty() { &self.user_id } else { &nick };

        let addr = format!("{}:{}", peer.address, FILE_TRANSFER_PORT);
        // ★ 必须用 connect_timeout：无超时的 `TcpStream::connect` 在对方不可达时
        //   会阻塞到系统默认超时（实测可达 **75 秒**），期间持有调用线程，
        //   界面表现为「消息发出去了但界面卡住」。文件传输早已改超时，这条漏了。
        let mut stream = match TcpStream::connect_timeout(
            &addr.parse().map_err(|e| format!("解析地址失败: {}", e))?,
            Duration::from_secs(8),
        ) {
            Ok(s) => s,
            Err(e) => {
                log::error!("[LAN] TCP connect failed: {}", e);
                return Err(format!("TCP 连接失败: {}", e));
            }
        };
        // 读写也要有超时，否则对端半开连接时会一直等
        let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

        // Handshake: LAN-SEND <user_id>\n
        let handshake = format!("LAN-SEND {}\n", self.user_id);
        if let Err(e) = stream.write_all(handshake.as_bytes()) {
            log::error!("[LAN] TCP handshake failed: {}", e);
            return Err(format!("TCP 握手失败: {}", e));
        }

        // Send as MESSAGE type: MESSAGE <msg_id> <size>\n<content>
        let header = format!("MESSAGE {} {}\n", msg_id, content.len());
        if let Err(e) = stream.write_all(header.as_bytes()) {
            log::error!("[LAN] TCP header failed: {}", e);
            return Err(format!("TCP 发送失败: {}", e));
        }

        if let Err(e) = stream.write_all(content.as_bytes()) {
            log::error!("[LAN] TCP content failed: {}", e);
            return Err(format!("TCP 发送失败: {}", e));
        }

        log::info!("[LAN] TCP message sent: {} bytes to {}", content.len(), addr);
        Ok(true)
    }

    pub fn get_all_peers(&self) -> Vec<Peer> {
        let mut result: Vec<Peer> = self.peers
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect();

        // Include peers from DB that aren't in the in-memory HashMap
        if let Ok(conn) = self.db_conn.lock() {
            if let Ok(db_users) = lan::get_all_users(&conn) {
                let in_memory_ids: std::collections::HashSet<String> =
                    result.iter().map(|p| p.id.clone()).collect();
                for user in db_users {
                    if in_memory_ids.contains(&user.id) {
                        continue;
                    }
                    // ★ 过滤「陈旧的历史主机」。
                    //   原实现把 DB 里**所有**曾发现过的用户都塞进返回列表，且
                    //   `last_seen: 0` 恒为离线 —— 长期使用后列表会堆满几十台早已
                    //   不存在的机器（实测 40 台：换过 IP、重装过系统、临时来过的
                    //   同事设备），既难用，也导致界面永远显示「自动重连中」。
                    //   规则：超过 STALE_PEER_DAYS 天没出现过的，不再展示（DB 记录保留）。
                    if Self::is_stale_user(&user) {
                        continue;
                    }
                    result.push(Peer {
                        id: user.id,
                        name: user.name,
                        avatar: None,
                        address: user.ip,
                        message_port: user.port as u16,
                        version: None,
                        last_seen: 0,
                        online: false,
                        status: None,
                    });
                }
            }
        }

        result
    }

    /// 历史用户是否已「陈旧」到不值得继续展示。
    ///
    /// `last_seen` 由 `insert_user` 写成 `%Y-%m-%dT%H:%M:%S%.3fZ`（UTC）。
    /// 解析失败时**保守地保留**（宁可多显示一台，也不要误删正在用的主机）。
    fn is_stale_user(user: &crate::db::lan::LanUser) -> bool {
        /// 超过这么多天没出现过的历史主机就不再展示。
        /// 30 天：既能清掉换 IP / 重装 / 临时设备的残留，又不会误伤长期休假同事的机器。
        const STALE_PEER_DAYS: i64 = 30;

        let parsed = chrono::NaiveDateTime::parse_from_str(
            user.last_seen.trim_end_matches('Z'),
            "%Y-%m-%dT%H:%M:%S%.3f",
        )
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(
                user.last_seen.trim_end_matches('Z'),
                "%Y-%m-%dT%H:%M:%S",
            )
        });
        match parsed {
            Ok(ts) => {
                let seen = chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(ts, chrono::Utc);
                let age_days = (chrono::Utc::now() - seen).num_days();
                age_days > STALE_PEER_DAYS
            }
            // 解析不了就保留：宁可多显示，不要误藏正在用的机器
            Err(_) => false,
        }
    }

    pub fn get_logs(&self, limit: usize) -> Vec<LanLogEntry> {
        let buf = self.log_buffer.lock().unwrap();
        buf.iter().rev().take(limit).cloned().collect()
    }

    pub fn get_local_ip(&self) -> String {
        self.local_ip.lock().unwrap().clone()
    }

    pub fn get_user_id(&self) -> String {
        self.user_id.clone()
    }

    pub fn get_db_conn(&self) -> &Arc<Mutex<Connection>> {
        &self.db_conn
    }

    pub fn get_user_info(&self) -> serde_json::Value {
        let nick = self.nick_name.lock().unwrap().clone();
        let avatar = self.avatar.lock().unwrap().clone();
        serde_json::json!({
            "id": self.user_id,
            "name": if nick.is_empty() { &self.user_name } else { &nick },
            "userName": if nick.is_empty() { &self.user_name } else { &nick },
            "avatar": avatar,
        })
    }

    pub fn set_nickname(&self, name: String) {
        *self.nick_name.lock().unwrap() = name.clone();
        if let Ok(conn) = self.db_conn.lock() {
            if let Err(e) = lan::save_lan_setting(&conn, &format!("nick_name:{}", self.user_id), &name) {
                log::warn!("[LAN] 保存昵称失败: {}", e);
            }
        }
    }

    pub fn set_avatar(&self, avatar: String) {
        *self.avatar.lock().unwrap() = avatar.clone();
        if let Ok(conn) = self.db_conn.lock() {
            if let Err(e) = lan::save_lan_setting(&conn, &format!("avatar:{}", self.user_id), &avatar) {
                log::warn!("[LAN] 保存头像设置失败: {}", e);
            }
        }

        // 如果是图片头像，广播给其他用户
        if avatar.starts_with("avatar:") {
            if let Err(e) = self.broadcast_avatar_update(&avatar) {
                log::warn!("[LAN] Failed to broadcast avatar update: {}", e);
            }
        }
    }

    /// 广播头像更新到所有在线 peer（包含 base64 图片数据）
    pub fn broadcast_avatar_update(&self, avatar_ref: &str) -> Result<usize, String> {
        if !self.is_running.load(Ordering::SeqCst) {
            return Err("LAN service not running".to_string());
        }

        // 解析 avatar:filename 格式，读取图片文件
        let filename = avatar_ref
            .strip_prefix("avatar:")
            .ok_or("Invalid avatar format")?;
        let data_dir = crate::logic::data_dir::resolve_data_dir();
        let avatar_path = data_dir.join("avatars").join(filename);

        // 读取图片文件并转为 base64
        let image_data = fs::read(&avatar_path).map_err(|e| format!("读取头像图片失败: {}", e))?;
        let base64_data = BASE64.encode(&image_data);

        // 获取图片扩展名用于接收方保存
        let ext = avatar_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png");

        let nick = self.nick_name.lock().unwrap().clone();
        let msg = serde_json::json!({
            "type": "avatar_update",
            "from": self.user_id,
            "fromName": if nick.is_empty() { &self.user_id } else { &nick },
            "avatar": avatar_ref,
            "avatarData": base64_data,
            "avatarExt": ext,
            "timestamp": chrono::Utc::now().timestamp_millis(),
        });

        let data_str = serde_json::to_string(&msg).map_err(|e| format!("序列化失败: {}", e))?;

        // 广播给所有在线 peer
        let peers = self.peers.lock().unwrap();
        let mut sent_count = 0;
        if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
            for peer in peers.values() {
                if peer.online {
                    let _ = udp.send_to(
                        data_str.as_bytes(),
                        format!("{}:{}", peer.address, peer.message_port),
                    );
                    sent_count += 1;
                }
            }
        }

        log::info!("[LAN] Broadcasted avatar update to {} peers", sent_count);
        Ok(sent_count)
    }

    pub fn set_status(&self, status: String) {
        *self.my_status.lock().unwrap() = status;
    }

    /// 当前待重发队列的概况（供界面展示「还有 N 个在后台重试」）。
    ///
    /// 用户需要知道「系统还在替我努力」，否则会以为消息丢了而重复发送。
    pub fn get_retry_queue_summary(&self) -> serde_json::Value {
        match self.retry_queue.lock() {
            Ok(q) => serde_json::json!({
                "pending": q.len(),
                "dropped": q.dropped,
                "givenUp": q.given_up,
                "tasks": q.snapshot().iter().map(|t| serde_json::json!({
                    "id": t.id,
                    "kind": t.kind,
                    "attempts": t.attempts,
                    "lastError": t.last_error,
                })).collect::<Vec<_>>(),
            }),
            Err(_) => serde_json::json!({ "pending": 0, "dropped": 0, "givenUp": 0, "tasks": [] }),
        }
    }

    pub fn get_status(&self) -> String {
        self.my_status.lock().unwrap().clone()
    }

    /// 一次性广播心跳（供发送重试时唤醒对端使用）。
    ///
    /// 为什么单独抽一个静态方法：文件发送在**后台线程**里，只能拿到
    /// `Arc<Mutex<Option<Arc<UdpSocket>>>>` 这类句柄，拿不到 `&self`。
    /// 逻辑与 `refresh_discovery` 的心跳包保持一致（同一份 schema，
    /// 对端按 `type=heartbeat` 处理并用自身新 IP 回包）。
    #[allow(clippy::too_many_arguments)]
    fn broadcast_discovery_once(
        udp_slot: &Arc<Mutex<Option<Arc<UdpSocket>>>>,
        user_id: &str,
        user_name: &str,
        avatar: &str,
        status: &str,
        version: &str,
    ) {
        let Ok(guard) = udp_slot.lock() else {
            return;
        };
        let Some(udp) = guard.as_ref() else {
            return;
        };
        let hb = serde_json::json!({
            "type": "heartbeat",
            "userId": user_id,
            "userName": user_name,
            "avatar": avatar,
            "status": status,
            "version": version,
            "messagePort": DISCOVERY_PORT,
        });
        let Ok(msg) = serde_json::to_string(&hb) else {
            return;
        };
        let broadcast_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), DISCOVERY_PORT);
        let mc_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 0, 1)), DISCOVERY_PORT);
        let _ = udp.send_to(msg.as_bytes(), broadcast_addr);
        // 组播也发一次：部分交换机/AP 会过滤广播但放行组播
        let _ = udp.send_to(msg.as_bytes(), mc_addr);
    }

    pub fn refresh_discovery(&self) {
        if !self.is_running.load(Ordering::SeqCst) {
            return;
        }
        self.add_log("info", "Refreshing LAN discovery...");

        // Clear offline peers and send a broadcast to re-discover
        if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
            let hb = serde_json::json!({
                "type": "heartbeat",
                "userId": self.user_id,
                "userName": self.user_name,
                "avatar": self.avatar.lock().unwrap().clone(),
                "status": self.my_status.lock().unwrap().clone(),
                "version": self.version,
                "messagePort": DISCOVERY_PORT,
            });
            if let Ok(msg) = serde_json::to_string(&hb) {
                let broadcast_addr =
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), DISCOVERY_PORT);
                let mc_addr =
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 0, 1)), DISCOVERY_PORT);
                match udp.send_to(msg.as_bytes(), broadcast_addr) {
                    Ok(n) => log::info!("[LAN] refresh_discovery sent {} bytes -> {}", n, broadcast_addr),
                    Err(e) => log::warn!("[LAN] refresh_discovery broadcast FAILED: {}", e),
                }
                let _ = udp.send_to(msg.as_bytes(), mc_addr);
            }
        }
    }

    pub fn get_receive_path(&self) -> String {
        self.receive_path.lock().unwrap().clone()
    }

    /// 设置文件接收目录。
    ///
    /// 必须校验：该值可经 Web dispatch 的 `lan_set_receive_path` 由**远程请求**修改，
    /// 不校验就等于允许把「收到的文件」写进任意目录（如 `~/.ssh`、启动项）。
    /// 规则与 `validate_local_file_path` 同源：绝对路径、无 `..`、必须在
    /// 主目录 / 数据目录 / 临时目录之内。
    pub fn set_receive_path(&self, path: String) -> Result<(), String> {
        let dir = validate_local_dir_path(&path)?;
        fs::create_dir_all(&dir).map_err(|e| format!("创建接收目录失败: {}", e))?;
        *self.receive_path.lock().unwrap() = dir.to_string_lossy().to_string();
        Ok(())
    }

    /// Send a file to a peer via TCP.
    /// 1. Notify peer via UDP (file_start)
    /// 2. Connect to peer's TCP port and send file data
    /// 3. Persist to DB
    pub fn send_file(
        &self,
        peer_id: &str,
        file_path: &str,
        file_name: &str,
        resume_offset: u64,
        file_id: Option<String>,
    ) -> Result<String, String> {
        if !self.is_running.load(Ordering::SeqCst) {
            return Err("LAN service not running".to_string());
        }

        // 同上：clone 后立即释放锁，避免持锁做文件 I/O 与 TCP 连接
        let peer: Peer = {
            let peers = self.peers.lock().unwrap();
            peers.get(peer_id).cloned().ok_or("Peer not found")?
        };

        // ★ 若对端看起来不在线（离线标记，或 last_seen 超过 10 秒），
        //   **立即广播一次心跳**促使对方回包刷新地址 —— 但**不阻塞等待**。
        //
        //   为什么不等：本函数跑在 Tauri 命令线程，sleep 会让用户点「发送」后
        //   卡住。真正需要等待的是后台发送线程：它第一次失败后会自动广播 +
        //   等待 + 用新地址重试（见下方重试循环）。
        //   这里这一枪只是「顺手叫醒」，成功的话第一次连就能通，省掉 0.8s 重试。
        let stale = !peer.online
            || (chrono::Utc::now().timestamp_millis() - peer.last_seen) > 10_000;
        if stale {
            self.add_log("info", "对端可能不在线，发送前广播一次心跳唤醒（不阻塞）");
            self.refresh_discovery();
        }

        let file_size = fs::metadata(file_path)
            .map(|m| m.len())
            .map_err(|e| format!("读取文件失败: {}", e))?;

        // Use UUID for unique file_id to avoid timestamp collision
        let file_id =
            file_id.unwrap_or_else(|| format!("file-{}", uuid::Uuid::new_v4().to_string()));

        let nick = self.nick_name.lock().unwrap().clone();
        let transfer = FileTransfer {
            id: file_id.clone(),
            from_user_id: self.user_id.clone(),
            from_user_name: nick.clone(),
            to_user_id: peer_id.to_string(),
            to_user_name: peer.name.clone(),
            file_name: file_name.to_string(),
            file_size,
            file_path: Some(file_path.to_string()),
            status: "sending".to_string(),
            progress: 0,
            created_at: chrono::Utc::now().to_rfc3339(),
            completed_at: None,
        };
        self.file_transfers
            .lock()
            .unwrap()
            .insert(file_id.clone(), transfer);

        // Persist to file_transfers DB
        let db_ft = DbFileTransfer {
            id: file_id.clone(),
            from_user_id: self.user_id.clone(),
            from_user_name: nick.clone(),
            to_user_id: peer_id.to_string(),
            to_user_name: peer.name.clone(),
            file_name: file_name.to_string(),
            file_size: file_size as i64,
            file_path: Some(file_path.to_string()),
            status: "sending".to_string(),
            progress: 0.0,
            created_at: chrono::Utc::now().to_rfc3339(),
            completed_at: None,
            local_user_id: Some(self.user_id.clone()),
        };
        if let Ok(conn) = self.db_conn.lock() {
            if let Err(e) = lan::insert_file_transfer(&conn, &db_ft) {
                            log::error!("[LAN] 保存文件传输记录失败（{}）: {}", db_ft.id, e);
                        }
        }

        // Also write a chat_message for this file — content stores JSON metadata like Electron
        let content_json = serde_json::json!({
            "fileName": file_name,
            "fileSize": file_size,
            "filePath": file_path,
            "isImage": Self::is_image_file(file_name),
        })
        .to_string();
        let chat_msg = ChatMessage {
            id: file_id.clone(), // Must match file_transfers.id for LEFT JOIN
            from_user_id: self.user_id.clone(),
            from_user_name: nick.clone(),
            to_user_id: peer_id.to_string(),
            to_user_name: peer.name.clone(),
            content: Some(content_json),
            msg_type: "file".to_string(),
            file_name: Some(file_name.to_string()),
            file_size: Some(file_size as i64),
            file_path: Some(file_path.to_string()),
            status: "sending".to_string(),
            progress: 0.0,
            created_at: chrono::Utc::now().to_rfc3339(),
            read: false,
        };
        if let Ok(conn) = self.db_conn.lock() {
            if let Err(e) = lan::insert_chat_message(&conn, &chat_msg) {
                log::error!("[LAN] 保存消息失败（{}）: {}", chat_msg.id, e);
            }
        }

        // Emit file transfer start event
        self.emit_event(
            "lan-file-transfer-started",
            &serde_json::json!({
                "fileId": file_id,
                "fileName": file_name,
                "fileSize": file_size,
                "fromUserId": self.user_id,
                "fromUserName": nick,
                "toUserId": peer_id,
                "toUserName": peer.name,
                "status": "sending",
                "progress": 0,
            }),
        );

        // Notify peer via UDP about incoming file
        let file_start = serde_json::json!({
            "type": "file_start",
            "id": file_id,
            "fromUserId": self.user_id,
            "fromUserName": nick,
            "fileId": file_id,
            "from": self.user_id,
            "fromName": nick,
            "fileName": file_name,
            "fileSize": file_size,
            "isImage": Self::is_image_file(file_name),
            "status": "sending",
            "progress": 0,
            "udxPort": *self.tcp_port.lock().unwrap(),
            "udxStreamId": 0,
            "tcpPort": *self.tcp_port.lock().unwrap(),
        });

        if let Ok(msg) = serde_json::to_string(&file_start) {
            if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
                let _ = udp.send_to(
                    msg.as_bytes(),
                    format!("{}:{}", peer.address, peer.message_port),
                );
            }
        }

        // Start TCP file transfer in background thread
        let peer_addr = peer.address.clone();
        let peer_tcp_port = peer.message_port;
        let my_id = self.user_id.clone();
        let fp = file_path.to_string();
        let fn_ = file_name.to_string();
        let fid = file_id.clone();
        let ro = resume_offset;
        let transfers = Arc::clone(&self.file_transfers);
        let log = Arc::clone(&self.log_buffer);
        let send_emitter = self.emitter.lock().unwrap().clone();
        let db_conn = Arc::clone(&self.db_conn);

        // 重试所需的额外上下文（对端可能换 IP，需要重新发现）
        let retry_peers = Arc::clone(&self.peers);
        let retry_peer_id = peer_id.to_string();
        let retry_udp = Arc::clone(&self.udp_socket);
        let retry_my_user = self.user_id.clone();
        let retry_my_name = self.user_name.clone();
        let retry_my_avatar = self.avatar.lock().unwrap().clone();
        let retry_my_status = self.my_status.lock().unwrap().clone();
        let retry_version = self.version.clone();
        let queue_for_retry = Arc::clone(&self.retry_queue);
        let queue_cfg = self.retry_cfg.clone();

        thread::spawn(move || {
            log::info!("[LAN TCP] TCP send thread started: {} -> {}:{}", fn_, peer_addr, FILE_TRANSFER_PORT);

            // ★ 带重试的发送。
            //
            // 为什么必须重试（2026-12-03 用户实测）：`No route to host` 在局域网里
            // 通常是**临时**的——对方休眠唤醒、切换 Wi-Fi、DHCP 换了 IP。原实现
            // 一次失败就直接报错给用户看，而实际上 1~2 秒后往往就能通了。
            //
            // 每次重试前做两件事：
            //   ① 广播一次心跳**唤醒对端的发现响应**，让它用自己的新 IP 回包；
            //   ② 从 peers 表重读对方地址 —— 若 IP 变了，用新地址连（原实现一直
            //      握着开头的旧地址，对方换 IP 后永远连不上）。
            //
            // 退避：0.8s → 1.6s → 3.2s（最多 3 次重试，总耗时约 6 秒），
            // 再长用户就会觉得卡死；且真正断网时这 3 次也救不回来。
            const MAX_ATTEMPTS: u32 = 3;
            let mut attempt: u32 = 0;
            let mut current_addr = peer_addr.clone();
            let result: Result<(), String> = loop {
                match Self::do_send_file(
                    &current_addr,
                    peer_tcp_port,
                    &my_id,
                    &fp,
                    &fn_,
                    &fid,
                    ro,
                    &transfers,
                    &log,
                    &send_emitter,
                    &db_conn,
                ) {
                    Ok(()) => break Ok(()),
                    Err(e) => {
                        if attempt >= MAX_ATTEMPTS {
                            break Err(e);
                        }
                        // 只在「连接层」错误上重试；文件读不到、被拒绝等重试也没用
                        if !is_retryable_send_error(&e) {
                            break Err(e);
                        }
                        attempt += 1;
                        let wait_ms = 800u64 * (1u64 << (attempt - 1)); // 800/1600/3200
                        Self::add_log_static(
                            &log,
                            "warn",
                            &format!(
                                "发送失败（{}），第 {}/{} 次重试将在 {}ms 后进行…",
                                e, attempt, MAX_ATTEMPTS, wait_ms
                            ),
                        );
                        // 通知界面：正在自动重试（用 status=sending + 提示文案，
                        // 避免界面停在「发送失败」让用户以为要手动点重试）
                        if let Some(em) = &send_emitter {
                            let _ = em.emit(
                                "lan-file-transfer-progress",
                                serde_json::json!({
                                    "fileId": fid,
                                    "status": "sending",
                                    "progress": 0,
                                    "retrying": true,
                                    "attempt": attempt,
                                    "maxAttempts": MAX_ATTEMPTS,
                                    "message": format!("连接中断，正在重试 {}/{}…", attempt, MAX_ATTEMPTS),
                                }),
                            );
                        }
                        log::warn!("[LAN TCP] send failed ({}), retry {}/{} in {}ms", e, attempt, MAX_ATTEMPTS, wait_ms);
                        std::thread::sleep(Duration::from_millis(wait_ms));

                        // ① 广播心跳，促使对端用新 IP 回包
                        Self::broadcast_discovery_once(
                            &retry_udp,
                            &retry_my_user,
                            &retry_my_name,
                            &retry_my_avatar,
                            &retry_my_status,
                            &retry_version,
                        );
                        // ② 等一小会儿让对方回包，再从 peers 重读地址
                        std::thread::sleep(Duration::from_millis(400));
                        let fresh: Option<Peer> = retry_peers
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&retry_peer_id).cloned());
                        if let Some(p) = fresh {
                            if p.address != current_addr {
                                Self::add_log_static(
                                    &log,
                                    "info",
                                    &format!("对端地址已更新：{} → {}，用新地址重试", current_addr, p.address),
                                );
                                log::info!("[LAN TCP] peer address changed {} -> {}", current_addr, p.address);
                                current_addr = p.address;
                            }
                        }
                    }
                }
            };

            if let Err(e) = result {
                log::error!("[LAN TCP] File send failed: {}", e);
                Self::add_log_static(&log, "error", &format!("File send failed: {}", e));

                // ★ 前台 3 次重试都失败后，**转入后台队列继续重试**（不再直接判死）。
                //   前台重试总时长约 6 秒，覆盖不了「对方合盖吃个饭」这种分钟级中断；
                //   队列按 1s→30s 退避持续尝试最多 12 次，能跨过这类中断。
                //   只有「不可能恢复」的错误（文件被删、对端不在列表）才真正放弃。
                let lifetime_retryable = is_retryable_send_error(&e)
                    || e.contains("对端已不在列表")
                    || e.contains("锁失败");
                if lifetime_retryable {
                    if let Ok(mut q) = queue_for_retry.lock() {
                        let now_ms = chrono::Utc::now().timestamp_millis();
                        let outcome = q.enqueue(&fid, "file", &e, now_ms, &queue_cfg);
                        if matches!(
                            outcome,
                            crate::logic::lan_retry_queue::EnqueueOutcome::Added
                        ) {
                            Self::add_log_static(
                                &log,
                                "warn",
                                &format!("已加入后台重试队列（{}），将持续尝试", fid),
                            );
                            log::warn!("[LAN Queue] {} enqueued for background retry: {}", fid, e);
                        }
                    }
                }
                {
                    let mut tf = transfers.lock().unwrap();
                    if let Some(t) = tf.get_mut(&fid) {
                        t.status = "error".to_string();
                    }
                }
                if let Ok(conn) = db_conn.lock() {
                    if let Err(err) = lan::update_file_transfer(&conn, &fid, "error", 0, None, None) {
                        log::error!("[LAN] 标记传输失败状态失败（{}）: {}", fid, err);
                    }
                    // ★ 同步更新 chat_messages —— 对话框读的是这张表。
                    //   不更新的话失败消息重开对话框仍显示「发送中」，且看不到原因。
                    if let Err(err) =
                        lan::update_chat_message_status(&conn, &fid, "error", Some(&e))
                    {
                        log::error!("[LAN] 标记消息传输失败状态失败（{}）: {}", fid, err);
                    }
                }
                if let Some(em) = send_emitter {
                    let _ = em.emit(
                        "lan-file-transfer-error",
                        serde_json::json!({
                            "fileId": fid,
                            "error": e,
                        }),
                    );
                }
            }
        });

        Ok(file_id)
    }

    /// Actually send a file over TCP to the peer
    fn do_send_file(
        peer_addr: &str,
        _peer_tcp_port: u16,
        sender_id: &str,
        file_path: &str,
        file_name: &str,
        file_id: &str,
        resume_offset: u64,
        transfers: &Arc<Mutex<HashMap<String, FileTransfer>>>,
        log: &Arc<Mutex<Vec<LanLogEntry>>>,
        emitter: &Option<Arc<dyn LanEmitter>>,
        db_conn: &Arc<Mutex<Connection>>,
    ) -> Result<(), String> {
        let file_size = fs::metadata(file_path)
            .map(|m| m.len())
            .map_err(|e| format!("获取文件大小失败: {}", e))?;

        // Wait briefly for the peer to receive the file_start notification
        thread::sleep(Duration::from_millis(300));

        // Connect to peer's TCP file transfer port with 10-second timeout
        log::info!(
            "[LAN TCP] Connecting to {}:{} for file transfer (file_size={})",
            peer_addr, FILE_TRANSFER_PORT, file_size
        );
        let mut stream = TcpStream::connect_timeout(
            &format!("{}:{}", peer_addr, FILE_TRANSFER_PORT)
                .parse()
                .map_err(|e| format!("解析地址失败: {}", e))?,
            Duration::from_secs(10),
        )
        .map_err(|e| {
            // ★ 按**真实错误类型**给出可操作提示。
            //   原实现一律写「TCP 连接超时」，而实测常见的是
            //   `No route to host (os error 65)`（对方离线/防火墙）或
            //   `Connection refused`（对方 LAN 服务没起）——都不是超时。
            //   错误措辞不对会直接把排查引向错误方向（2026-12-03 实测）。
            let kind = e.kind();
            let hint = match kind {
                std::io::ErrorKind::ConnectionRefused => {
                    "对方未监听该端口：请确认对方的 SuperTool 已启动且局域网功能已开启"
                }
                std::io::ErrorKind::TimedOut => {
                    "连接超时：可能对方防火墙拦截了 TCP 49154，或网络不稳定"
                }
                std::io::ErrorKind::NetworkUnreachable | std::io::ErrorKind::HostUnreachable => {
                    "网络不可达：对方可能已离线/换网，或不在同一网段"
                }
                std::io::ErrorKind::PermissionDenied => {
                    "被拒绝：可能被本机或对方防火墙拦截"
                }
                _ => "连接失败",
            };
            // `No route to host`（macOS os error 65）会映射成 Uncategorized，
            // 用原始错误文本再兜一层判断，避免提示与实际不符。
            let raw = e.to_string();
            let hint = if raw.contains("No route to host") {
                "网络不可达（No route to host）：对方可能已离线、切换了网络，或不在同一网段"
            } else {
                hint
            };
            format!("{}（{}）", hint, raw)
        })?;

        // Send sender identity handshake: LAN-SEND <user_id>\n
        stream
            .write_all(format!("LAN-SEND {}\n", sender_id).as_bytes())
            .map_err(|e| format!("发送身份握手失败: {}", e))?;

        // Send header: FILE <name> <size> <id>\n
        let header = format!("FILE {} {} {}\n", file_name, file_size, file_id);
        stream
            .write_all(header.as_bytes())
            .map_err(|e| format!("发送文件头失败: {}", e))?;

        // Open file and seek to resume_offset for resume support
        let mut file = fs::File::open(file_path).map_err(|e| format!("打开文件失败: {}", e))?;
        if resume_offset > 0 {
            use std::io::Seek;
            file.seek(std::io::SeekFrom::Start(resume_offset))
                .map_err(|e| format!("seek 失败: {}", e))?;
        }

        let mut buf = [0u8; 64 * 1024];
        let mut sent = resume_offset;
        let mut last_emit_pct = 0i64;
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("读取失败: {}", e))?;
            if n == 0 {
                break;
            }
            stream
                .write_all(&buf[..n])
                .map_err(|e| format!("写入TCP失败: {}", e))?;
            sent += n as u64;

            let progress_pct = if file_size > 0 {
                ((sent as f64 / file_size as f64) * 100.0) as i64
            } else {
                100
            };
            if progress_pct >= last_emit_pct + 10 {
                last_emit_pct = (progress_pct / 10) * 10;
                {
                    let mut tf = transfers.lock().unwrap();
                    if let Some(t) = tf.get_mut(file_id) {
                        t.progress = progress_pct;
                    }
                }
                if let Ok(conn) = db_conn.lock() {
                    if let Err(e) = lan::update_file_transfer(
                        &conn,
                        file_id,
                        "sending",
                        progress_pct,
                        None,
                        None,
                    ) {
                        log::error!("[LAN] 更新文件传输状态失败: {}", e);
                    }
                }
                if let Some(em) = emitter {
                    let _ = em.emit(
                        "lan-file-transfer-progress",
                        serde_json::json!({
                            "fileId": file_id,
                            "status": "sending",
                            "progress": progress_pct,
                            "sent": sent,
                            "total": file_size,
                        }),
                    );
                }
            }
        }

        // Flush and shutdown write side
        stream.flush().ok();
        stream.shutdown(std::net::Shutdown::Write).ok();

        if let Some(t) = transfers.lock().unwrap().get_mut(file_id) {
            t.status = "completed".to_string();
            t.progress = 100;
            t.completed_at = Some(chrono::Utc::now().to_rfc3339());
        }

        if let Ok(conn) = db_conn.lock() {
            let completed_at = chrono::Utc::now().to_rfc3339();
            if let Err(e) = lan::update_file_transfer(
                &conn,
                file_id,
                "completed",
                100,
                Some(file_path),
                Some(&completed_at),
            ) {
                log::error!("[LAN] 更新文件传输状态失败: {}", e);
            }
            // Update chat_message for this file — update content JSON with status
            let content_json = serde_json::json!({
                "fileName": file_name,
                "fileSize": file_size,
                "filePath": file_path,
                "status": "completed",
                "isImage": Self::is_image_file(file_name),
            })
            .to_string();
            let _ = conn.execute(
                "UPDATE chat_messages SET content = ?1, status = 'completed', progress = 100 WHERE id = ?2",
                rusqlite::params![content_json, file_id],
            );
        }

        Self::add_log_static(
            log,
            "info",
            &format!("File sent: {} ({} bytes)", file_name, sent),
        );
        log::info!("[LAN TCP] File sent successfully: {} ({} bytes)", file_name, sent);

        // Get from/to user info from transfers map
        let (from_user_id, from_user_name, to_user_id, to_user_name) = {
            let tf = transfers.lock().unwrap();
            if let Some(t) = tf.get(file_id) {
                (
                    t.from_user_id.clone(),
                    t.from_user_name.clone(),
                    t.to_user_id.clone(),
                    t.to_user_name.clone(),
                )
            } else {
                (
                    "unknown".to_string(),
                    "unknown".to_string(),
                    "unknown".to_string(),
                    "unknown".to_string(),
                )
            }
        };

        if let Some(em) = emitter {
            log::info!(
                "[LAN TCP] Emitting lan-file-transfer-completed: fileId={}, status={}",
                file_id, "completed"
            );
            let _ = em.emit(
                "lan-file-transfer-completed",
                serde_json::json!({
                    "fileId": file_id,
                    "fromUserId": from_user_id,
                    "fromUserName": from_user_name,
                    "toUserId": to_user_id,
                    "toUserName": to_user_name,
                    "fileName": file_name,
                    "fileSize": file_size,
                    "filePath": file_path,
                    "status": "completed",
                    "progress": 100,
                    "sent": sent,
                    "completedAt": chrono::Utc::now().to_rfc3339(),
                    "isImage": Self::is_image_file(file_name),
                }),
            );
        }

        Ok(())
    }

    pub fn get_file_transfer_history(&self, limit: usize, _offset: usize) -> Vec<FileTransfer> {
        let transfers = self.file_transfers.lock().unwrap();
        let mut list: Vec<_> = transfers.values().cloned().collect();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list.into_iter().take(limit).collect()
    }

    pub fn get_message_history(&self, limit: usize) -> Vec<LanMessage> {
        let history = self.message_history.lock().unwrap();
        history.iter().rev().take(limit).cloned().collect()
    }

    /// Screenshot — macOS: screencapture, Linux: scrot or gnome-screenshot
    pub fn screenshot(&self) -> Result<String, String> {
        let screenshot_path = "/tmp/lan_screenshot.png";
        // Try different commands
        let cmds: &[(&str, &[&str])] = &[
            ("screencapture", &["-x", screenshot_path]),    // macOS
            ("gnome-screenshot", &["-f", screenshot_path]), // GNOME
            ("scrot", &[screenshot_path]),                  // scrot
            ("import", &["-window", "root", screenshot_path]), // ImageMagick
        ];

        for (cmd, args) in cmds {
            match std::process::Command::new(cmd).args(*args).output() {
                Ok(out) if out.status.success() => {
                    if std::path::Path::new(screenshot_path).exists() {
                        return Ok(screenshot_path.to_string());
                    }
                }
                _ => continue,
            }
        }

        Err("截图失败：未找到可用的截图工具".to_string())
    }

    /// Decode base64 data and write to ~/.supertool/lan_temp/
    pub fn save_temp_file(&self, base64_data: &str, file_name: &str) -> Result<String, String> {
        let temp_dir = crate::logic::data_dir::lan_temp_dir();
        fs::create_dir_all(&temp_dir).map_err(|e| format!("创建临时目录失败: {}", e))?;

        // ★ 文件名必须净化：`temp_dir.join(file_name)` 对 `../../../.ssh/authorized_keys`
        //   完全不做防护（`Path::join` 遇到绝对路径还会**整个替换**前缀），
        //   于是该命令可向任意路径写任意内容（2026-11-26 审查 H1，可覆盖 authorized_keys → RCE）。
        //   该命令注册在 Web dispatch 且不在 requires_admin 名单里。
        let safe_name = sanitize_file_name(file_name)?;
        let file_path = temp_dir.join(&safe_name);
        // 双保险：净化后仍确认最终路径确实在临时目录内
        let canonical_dir = temp_dir
            .canonicalize()
            .map_err(|e| format!("解析临时目录失败: {}", e))?;
        if !file_path.starts_with(&temp_dir) {
            return Err("拒绝写入：目标路径越过临时目录".to_string());
        }
        let _ = canonical_dir;

        let decoded = BASE64
            .decode(base64_data)
            .map_err(|e| format!("Base64 解码失败: {}", e))?;
        fs::write(&file_path, decoded).map_err(|e| format!("写入文件失败: {}", e))?;

        Ok(file_path.to_string_lossy().to_string())
    }

    /// Read file and encode as base64
    pub fn load_file_as_base64(&self, file_path: &str) -> Result<String, String> {
        let path = validate_local_file_path(file_path)?;
        let data = fs::read(&path).map_err(|e| format!("读取文件失败: {}", e))?;
        Ok(BASE64.encode(&data))
    }

    // ========== Collaboration broadcast methods ==========

    /// Send task assignment to a specific peer
    pub fn assign_task(
        &self,
        peer_id: &str,
        task_data: &serde_json::Value,
    ) -> Result<bool, String> {
        self.send_collab_message(peer_id, "assign_task", task_data)
    }

    /// Broadcast task update to all online peers
    pub fn broadcast_task_update(&self, task_data: &serde_json::Value) -> Result<usize, String> {
        self.broadcast_collab_message("task_update", task_data)
    }

    /// Broadcast task status change to all online peers
    pub fn broadcast_task_status_change(
        &self,
        task_data: &serde_json::Value,
    ) -> Result<usize, String> {
        self.broadcast_collab_message("task_status_change", task_data)
    }

    /// Send task comment to a specific peer
    pub fn broadcast_task_comment(
        &self,
        peer_id: &str,
        comment_data: &serde_json::Value,
    ) -> Result<bool, String> {
        self.send_collab_message(peer_id, "task_comment", comment_data)
    }

    /// Broadcast collaboration started to all online peers
    pub fn broadcast_collaboration_started(
        &self,
        collab_data: &serde_json::Value,
    ) -> Result<usize, String> {
        self.broadcast_collab_message("collaboration_started", collab_data)
    }

    /// Broadcast collaboration ended to all online peers
    pub fn broadcast_collaboration_ended(
        &self,
        collab_data: &serde_json::Value,
    ) -> Result<usize, String> {
        self.broadcast_collab_message("collaboration_ended", collab_data)
    }

    /// Send collaboration message to a specific peer
    fn send_collab_message(
        &self,
        peer_id: &str,
        msg_type: &str,
        data: &serde_json::Value,
    ) -> Result<bool, String> {
        if !self.is_running.load(Ordering::SeqCst) {
            return Err("LAN service not running".to_string());
        }
        // 同上：clone 后立即释放锁
        let peer: Peer = {
            let peers = self.peers.lock().unwrap();
            peers.get(peer_id).cloned().ok_or("Peer not found")?
        };

        // Generate unique message ID
        let msg_id = format!("msg-{}", uuid::Uuid::new_v4());
        let nick = self.nick_name.lock().unwrap().clone();

        // Payload structure matches frontend expectation:
        // { messageId, from, to, fromName, toName, task (for assign_task), timestamp }
        let msg = if msg_type == "assign_task" {
            serde_json::json!({
                "type": msg_type,
                "messageId": msg_id,
                "id": msg_id,
                "from": self.user_id,
                "to": peer_id,
                "fromName": nick,
                "toName": peer.name.clone(),
                "task": data,
                "timestamp": chrono::Utc::now().timestamp_millis(),
            })
        } else {
            serde_json::json!({
                "type": msg_type,
                "messageId": msg_id,
                "id": msg_id,
                "from": self.user_id,
                "to": peer_id,
                "fromName": nick,
                "toName": peer.name.clone(),
                "data": data,
                "timestamp": chrono::Utc::now().timestamp_millis(),
            })
        };

        if let Ok(data_str) = serde_json::to_string(&msg) {
            if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
                let _ = udp.send_to(
                    data_str.as_bytes(),
                    format!("{}:{}", peer.address, peer.message_port),
                );
                return Ok(true);
            }
        }
        Err("发送失败".to_string())
    }

    /// Broadcast collaboration message to all online peers, returns sent count
    fn broadcast_collab_message(
        &self,
        msg_type: &str,
        data: &serde_json::Value,
    ) -> Result<usize, String> {
        if !self.is_running.load(Ordering::SeqCst) {
            return Err("LAN service not running".to_string());
        }

        let msg = serde_json::json!({
            "type": msg_type,
            "from": self.user_id,
            "fromName": self.nick_name.lock().unwrap().clone(),
            "data": data,
            "timestamp": chrono::Utc::now().timestamp_millis(),
        });

        let data_str = serde_json::to_string(&msg).map_err(|e| format!("序列化失败: {}", e))?;

        let peers = self.peers.lock().unwrap();
        let mut sent_count = 0;
        if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
            for peer in peers.values() {
                if peer.online {
                    let _ = udp.send_to(
                        data_str.as_bytes(),
                        format!("{}:{}", peer.address, peer.message_port),
                    );
                    sent_count += 1;
                }
            }
        }
        Ok(sent_count)
    }

    /// Broadcast a text message to all online peers
    pub fn broadcast_message(&self, content: &str) -> Result<usize, String> {
        if !self.is_running.load(Ordering::SeqCst) {
            return Err("LAN service not running".to_string());
        }

        let nick = self.nick_name.lock().unwrap().clone();
        let msg = serde_json::json!({
            "type": "message",
            "from": self.user_id,
            "fromName": if nick.is_empty() { &self.user_id } else { &nick },
            "content": content,
            "timestamp": chrono::Utc::now().timestamp_millis(),
        });

        let data_str = serde_json::to_string(&msg).map_err(|e| format!("序列化失败: {}", e))?;

        let peers = self.peers.lock().unwrap();
        let mut sent_count = 0;
        if let Some(udp) = self.udp_socket.lock().unwrap().as_ref() {
            for peer in peers.values() {
                if peer.online {
                    let _ = udp.send_to(
                        data_str.as_bytes(),
                        format!("{}:{}", peer.address, peer.message_port),
                    );
                    sent_count += 1;
                }
            }
        }
        Ok(sent_count)
    }
}

/// 目标路径是否落在允许的根目录之内。
///
/// **所有比较都在 canonicalize 之后进行**：macOS 上 `/tmp` 是指向 `/private/tmp`
/// 的符号链接，若一边用原始路径、一边用规范化路径，`starts_with` 会假失败
/// （2026-11-26 实测：`/tmp/received` 被误拒，用户无法用临时目录）。
///
/// 允许的根：
/// - 用户主目录
/// - SuperTool 数据目录
/// - 系统临时目录
/// - **外接卷**（`/Volumes/*`，macOS）与 `/media`、`/mnt`（Linux）：
///   用户把接收目录设到外接硬盘是完全合理的使用方式，护栏不该拦正常功能。
///   注意这些卷本身仍在用户控制下，不构成越权面扩大。
fn is_under_allowed_root(target: &std::path::Path, _for_dir: bool) -> bool {
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(home);
    }
    roots.push(crate::logic::data_dir::resolve_data_dir());
    roots.push(crate::logic::data_dir::received_files_dir());
    roots.push(std::env::temp_dir());
    // macOS 的 `std::env::temp_dir()` 返回 /var/folders/.../T/，**不是** /tmp；
    // 而 /tmp 是最常用的临时目录，必须显式加入（否则用户设 /tmp/xxx 会被误拒）。
    for extra in ["/tmp", "/private/tmp"] {
        let b = std::path::Path::new(extra);
        if b.exists() {
            roots.push(b.to_path_buf());
        }
    }

    // 先按「规范化后前缀」比对（处理 /tmp → /private/tmp 这类符号链接）
    let hit = roots.iter().any(|root| {
        root.canonicalize()
            .map(|r| target.starts_with(&r))
            .unwrap_or(false)
    });
    if hit {
        return true;
    }

    // 再按**原始路径前缀**放行外接卷。
    //   为什么不能只靠上面的 canonicalize：macOS 上 `/Volumes/Macintosh HD` 是
    //   启动卷，canonicalize 会解析成 `/`（等于放行全盘，太宽）；而其他卷解析后
    //   前缀又不再含 `/Volumes`。所以这里对**未规范化的目标路径**直接判前缀。
    let raw = target.to_string_lossy();
    raw.starts_with("/Volumes/") || raw.starts_with("/media/") || raw.starts_with("/mnt/")
}

/// 本机所有 IPv4 地址（含局域网 IP，不含回环之外的虚拟网卡干扰项）。
///
/// 用于判断「这个 TCP 连接的来源是不是我自己」——自己连自己不是攻击面，
/// 而用局域网 IP（如 192.168.x.x）而不是 127.0.0.1 回连在排障/自测中很常见，
/// 原实现会把它当"未发现主机"拒绝（2026-12-03 实测）。
fn local_ipv4_addresses() -> Vec<std::net::Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                out.push(v4.ip);
            }
        }
    }
    out
}

/// 窥探（不消费）TCP 流开头的 `LAN-SEND <user_id>\n` 握手。
///
/// 用 `peek` 而不是 `read`：校验可能在读取后拒绝，若先消费了数据，
/// 后续正常流程就读不到握手了。
fn peek_handshake_identity(stream: &std::net::TcpStream) -> Option<String> {
    // 握手行最长约 60 字节（"LAN-SEND " + 40 位 id + 换行符），多给一些余量
    let mut buf = [0u8; 128];
    match stream.peek(&mut buf) {
        Ok(n) if n > 0 => {
            let text = String::from_utf8_lossy(&buf[..n]);
            let first = text.lines().next().unwrap_or("");
            first
                .strip_prefix("LAN-SEND ")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        }
        _ => None,
    }
}

/// 发送失败是否值得重试。
///
/// 只有**连接层**的临时故障能通过重试解决：
/// - `No route to host`：对方休眠/切网/换 IP
/// - `Connection refused`：对方 LAN 服务刚重启、端口还没监听
/// - 连接超时 / 网络不可达
///
/// 不该重试的（重试只是浪费 6 秒）：
/// - 文件读不到（路径失效、权限）
/// - 对端明确拒绝
/// - 消息被判定过大/非法
///
/// 抽成纯函数是为了能直接单测分类边界——这段逻辑决定了"用户等 6 秒能不能救回来"。
pub fn is_retryable_send_error(err: &str) -> bool {
    const RETRYABLE: [&str; 6] = [
        "No route to host",
        "Connection refused",
        "连接超时",
        "网络不可达",
        "未监听",
        "Connection reset",
    ];
    if RETRYABLE.iter().any(|k| err.contains(k)) {
        return true;
    }
    // 明确不可重试的优先判定（避免"文件不存在"里恰好含上面某个词）
    const FATAL: [&str; 5] = [
        "读取文件失败",
        "文件不存在",
        "Permission denied",
        "消息过长",
        "Peer not found",
    ];
    !FATAL.iter().any(|k| err.contains(k))
}

/// 净化用户提供的文件名，只保留最后一段普通文件名。
///
/// 拒绝：空、`.`、`..`、绝对路径、含任何路径分隔符（`/` 与 `\\`）、
/// Windows 保留字符与控制字符。返回净化的文件名（不含目录）。
///
/// 为什么不能只靠 `Path::file_name()`：`Path::new("/etc/passwd").file_name()`
/// 会返回 `passwd`，看起来"安全"，但原实现在**取 file_name 之前**就 `join` 了，
/// 且 `PathBuf::join` 遇到绝对路径会整个替换前缀。所以必须在入口就拒绝路径形态，
/// 而不是"从中取最后一段"——后者会把攻击者的写入位置从 `/etc/passwd` 静默降级成
/// `temp/passwd`，看似安全，但掩盖了调用方已存在越权意图这一事实。
pub fn sanitize_file_name(name: &str) -> Result<String, String> {
    let raw = name.trim();
    if raw.is_empty() {
        return Err("拒绝写入：文件名不能为空".to_string());
    }
    if raw == "." || raw == ".." {
        return Err("拒绝写入：文件名非法".to_string());
    }
    if raw.contains('/') || raw.contains('\\') {
        return Err("拒绝写入：文件名不能包含路径分隔符".to_string());
    }
    // Windows 盘符形态（C:xxx）
    if raw.len() >= 2 && raw.as_bytes()[1] == b':' {
        return Err("拒绝写入：文件名不能包含盘符".to_string());
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err("拒绝写入：文件名不能包含控制字符".to_string());
    }
    // Windows 保留字符（跨平台统一收紧，避免同一份代码在 Windows 上语义不同）
    const RESERVED: [char; 9] = ['<', '>', ':', '"', '|', '?', '*', '\0', '\u{7f}'];
    if raw.chars().any(|c| RESERVED.contains(&c)) {
        return Err("拒绝写入：文件名包含非法字符".to_string());
    }
    if raw.len() > 200 {
        return Err("拒绝写入：文件名过长".to_string());
    }
    Ok(raw.to_string())
}

/// 清理 `file_transfers` 里**已结束**的旧条目，防止无限增长。
///
/// 保留：
/// - 所有 `receiving` / `sending`（进行中的必须留着给前端显示进度）
/// - 最近 `MAX_FINISHED` 条已结束的（completed / failed / error）
///
/// 为什么需要它：该 map 原实现只 insert 从不 remove，每条含完整绝对路径
/// （2026-11-26 资源审计）。
fn prune_finished_transfers(map: &mut std::collections::HashMap<String, FileTransfer>) {
    const MAX_FINISHED: usize = 200;

    let mut finished: Vec<(String, String)> = map
        .iter()
        .filter(|(_, t)| {
            !matches!(t.status.as_str(), "receiving" | "sending" | "pending")
        })
        .map(|(k, t)| (k.clone(), t.created_at.clone()))
        .collect();

    if finished.len() <= MAX_FINISHED {
        return;
    }
    // 按 createdAt 升序，最旧的先删（ISO 时间字符串可直接字典序比较）
    finished.sort_by(|a, b| a.1.cmp(&b.1));
    let remove_count = finished.len() - MAX_FINISHED;
    for (id, _) in finished.into_iter().take(remove_count) {
        map.remove(&id);
    }
}

/// 把「本次读到的字节数」限制在「声明的剩余字节数」之内。
///
/// 返回 `(实际应写入的字节数, 是否发生越界截断)`。
///
/// 为什么需要它（2026-11-26 审查 H6）：接收循环原先只在 `read` 返回 0 或出错时退出，
/// 对端可以谎报 `file_size=1` 然后持续发送数据，把接收目录所在的磁盘写满。
/// 抽成纯函数是为了能直接单测边界（见 `chunk_clamp_tests`）。
pub fn clamp_chunk_to_remaining(n: usize, received: u64, file_size: u64) -> (usize, bool) {
    // file_size 未知（0）时不做限制——保留「大小未知的长消息」这条历史路径
    if file_size == 0 {
        return (n, false);
    }
    let remain = file_size.saturating_sub(received);
    if (n as u64) > remain {
        (remain as usize, true)
    } else {
        (n, false)
    }
}

/// LAN 本机文件读/打开的路径护栏。
///
/// 为什么必须有：`lan_load_local_file_as_base64` / `lan_read_image_file` /
/// `lan_open_file` 都被注册进 Web dispatch（`webserver/src/dispatch.rs`），
/// 而 `requires_admin` 名单里没有任何 `lan_*` —— 等于**任一已登录用户**
/// 都能让宿主读取任意文件（`~/.supertool/supertool.db`、`~/.ssh/id_rsa`）
/// 或在宿主上 `open` 任意路径（2026-11-26 审查发现的高危缺陷）。
///
/// 规则（保守）：
/// - 必须是绝对路径、存在、是普通文件；
/// - 不允许 `..`；
/// - 只允许位于「用户主目录」「数据目录」「接收目录」「临时目录」之内。
///
/// 注意：这不是权限边界（本机用户本来就能读自己的文件），而是**把远程
/// 请求限制在合理范围内**，避免 Web 入口把整台机器的文件系统暴露出去。
pub fn validate_local_file_path(path: &str) -> Result<std::path::PathBuf, String> {
    let raw = path.trim();
    if raw.is_empty() {
        return Err("拒绝访问：路径不能为空".to_string());
    }
    let p = std::path::PathBuf::from(raw);
    if !p.is_absolute() {
        return Err(format!("拒绝访问：必须是绝对路径（收到 '{}'）", raw));
    }
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("拒绝访问：路径不能包含 '..'".to_string());
    }
    // 规范化后再做前缀比较，避免 `~/a/../.ssh` 这类绕过
    let canonical = match p.canonicalize() {
        Ok(c) => c,
        Err(e) => return Err(format!("拒绝访问：路径不可解析（{}）", e)),
    };
    if !is_under_allowed_root(&canonical, false) {
        return Err(format!(
            "拒绝访问：'{}' 不在允许的目录内（仅限主目录 / 数据目录 / 接收目录 / 临时目录 / 外接卷）",
            canonical.display()
        ));
    }
    Ok(canonical)
}

#[cfg(test)]
mod local_file_guard_tests {
    //! LAN 本机文件读/打开命令的路径护栏。
    //!
    //! 这些命令被注册进 Web dispatch 且不在 `requires_admin` 名单里，
    //! 无护栏时任一登录用户可读宿主任意文件（含 DB、SSH 私钥）。
    use super::validate_local_file_path;

    /// 系统敏感路径必须被拒绝，且**拒绝理由来自护栏**（不是"文件不存在"）。
    #[test]
    fn rejects_system_paths_with_guard_reason() {
        for p in ["/etc/passwd", "/etc/hosts", "/usr/bin/ssh"] {
            match validate_local_file_path(p) {
                Ok(_) => panic!("{} 不应通过护栏", p),
                Err(e) => assert!(
                    e.contains("拒绝访问"),
                    "拒绝理由必须出自护栏（否则无法区分是护栏拦的还是环境问题）: {}",
                    e
                ),
            }
        }
    }

    #[test]
    fn rejects_relative_and_parent_dir() {
        for p in ["", "relative/path", "../../etc/passwd"] {
            let err = validate_local_file_path(p).expect_err("应被拒绝");
            assert!(err.contains("拒绝访问"), "理由应来自护栏: {}", err);
        }
    }

    /// 主目录内的文件必须放行 —— 证明护栏不是"一律拒绝"。
    #[test]
    fn allows_file_under_home() {
        let home = dirs::home_dir().expect("home");
        let probe = home.join(format!(".supertool_guard_probe_{}", std::process::id()));
        std::fs::write(&probe, b"x").expect("write probe");
        let got = validate_local_file_path(&probe.to_string_lossy());
        let _ = std::fs::remove_file(&probe);
        assert!(got.is_ok(), "主目录内文件应放行: {:?}", got.err());
    }

    /// 临时目录（数据目录的常见位置）也要放行。
    #[test]
    fn allows_file_under_temp() {
        let probe = std::env::temp_dir().join(format!("guard_probe_{}", std::process::id()));
        std::fs::write(&probe, b"x").expect("write probe");
        let got = validate_local_file_path(&probe.to_string_lossy());
        let _ = std::fs::remove_file(&probe);
        assert!(got.is_ok(), "临时目录内文件应放行: {:?}", got.err());
    }
}

/// 目录版路径护栏：允许「尚不存在但将要创建」的目录。
///
/// 与 `validate_local_file_path` 的区别：不要求已存在（接收目录首次使用时才建），
/// 因此用「父目录 canonicalize + 末段拼接」的方式做前缀校验。
pub fn validate_local_dir_path(path: &str) -> Result<std::path::PathBuf, String> {
    let raw = path.trim();
    if raw.is_empty() {
        return Err("拒绝访问：目录不能为空".to_string());
    }
    let p = std::path::PathBuf::from(raw);
    if !p.is_absolute() {
        return Err(format!("拒绝访问：必须是绝对路径（收到 '{}'）", raw));
    }
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("拒绝访问：路径不能包含 '..'".to_string());
    }
    // 逐级向上找到第一个存在的祖先，canonicalize 后与允许根比较
    let mut probe = p.clone();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    while !probe.exists() {
        match (probe.file_name().map(|n| n.to_os_string()), probe.parent()) {
            (Some(name), Some(parent)) => {
                suffix.push(name);
                probe = parent.to_path_buf();
            }
            _ => return Err(format!("拒绝访问：无法解析目录 '{}'", raw)),
        }
    }
    let mut resolved = probe
        .canonicalize()
        .map_err(|e| format!("拒绝访问：路径不可解析（{}）", e))?;
    for seg in suffix.into_iter().rev() {
        resolved.push(seg);
    }

    if !is_under_allowed_root(&resolved, true) {
        return Err(format!(
            "拒绝访问：'{}' 不在允许的目录内（仅限主目录 / 数据目录 / 临时目录 / 外接卷）",
            resolved.display()
        ));
    }
    Ok(resolved)
}

#[cfg(test)]
mod receive_guard_tests {
    //! 接收侧两类护栏：目录路径校验（H2 配套）与「按声明大小截断」（H6）。
    use super::validate_local_dir_path;

    /// `lan_set_receive_path` 可被远程请求修改，必须限制在允许目录内。
    #[test]
    fn rejects_sensitive_receive_dirs() {
        for p in ["/etc", "/usr/bin", "/System", "/var/root"] {
            match validate_local_dir_path(p) {
                Ok(_) => panic!("{} 不应被允许作为接收目录", p),
                Err(e) => assert!(
                    e.contains("拒绝访问"),
                    "拒绝理由必须出自护栏: {}",
                    e
                ),
            }
        }
    }

    #[test]
    fn rejects_relative_and_traversal() {
        for p in ["", "relative/dir", "../../etc"] {
            let err = validate_local_dir_path(p).expect_err("应被拒绝");
            assert!(err.contains("拒绝访问"), "理由应来自护栏: {}", err);
        }
    }

    /// 允许「尚不存在」的新目录（接收目录首次使用时才创建）。
    #[test]
    fn allows_nonexistent_dir_under_home() {
        let home = dirs::home_dir().expect("home");
        let target = home.join(format!("supertool_recv_probe_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&target);
        let got = validate_local_dir_path(&target.to_string_lossy());
        assert!(got.is_ok(), "主目录下新目录应放行: {:?}", got.err());
        let _ = std::fs::remove_dir_all(&target);
    }

    #[test]
    fn allows_existing_dir_under_temp() {
        let target = std::env::temp_dir().join(format!("recv_probe_{}", std::process::id()));
        std::fs::create_dir_all(&target).unwrap();
        let got = validate_local_dir_path(&target.to_string_lossy());
        let _ = std::fs::remove_dir_all(&target);
        assert!(got.is_ok(), "临时目录应放行: {:?}", got.err());
    }
}

#[cfg(test)]
mod chunk_clamp_tests {
    //! 接收文件时的「按声明大小截断」边界（H6 回归）。
    use super::clamp_chunk_to_remaining;

    #[test]
    fn passes_through_when_within_declared_size() {
        assert_eq!(clamp_chunk_to_remaining(100, 0, 1000), (100, false));
        assert_eq!(clamp_chunk_to_remaining(100, 900, 1000), (100, false));
    }

    #[test]
    fn clamps_when_exceeding_remaining() {
        // 只剩 50 字节，却读到 100 → 只写 50，并标记越界
        assert_eq!(clamp_chunk_to_remaining(100, 950, 1000), (50, true));
        // 已收满：任何后续数据都截断为 0
        assert_eq!(clamp_chunk_to_remaining(100, 1000, 1000), (0, true));
        // 已超出（异常路径）：saturating 保证为 0 而不是下溢 panic
        assert_eq!(clamp_chunk_to_remaining(10, 2000, 1000), (0, true));
    }

    #[test]
    fn unknown_size_is_not_limited() {
        // file_size = 0 表示「大小未知」，保留原行为不做限制
        assert_eq!(clamp_chunk_to_remaining(65536, 0, 0), (65536, false));
    }
}

#[cfg(test)]
mod filename_sanitize_tests {
    //! `lan_save_temp_file` 的文件名净化（H1 回归）。
    //!
    //! 该命令注册在 Web dispatch 且不在 `requires_admin` 名单里。
    //! 原实现直接 `temp_dir.join(file_name)`：
    //!   - `PathBuf::join` 遇到**绝对路径会整个替换前缀**；
    //!   - `../` 也不会被拒绝。
    //! 于是任一登录用户可向任意路径写任意内容（覆盖 `~/.ssh/authorized_keys` 即 RCE）。
    use super::sanitize_file_name;

    #[test]
    fn rejects_path_traversal() {
        for bad in [
            "../../../.ssh/authorized_keys",
            "../evil.sh",
            "a/b",
            "/etc/passwd",
            "..",
            ".",
            "",
            "   ",
            "C:\\windows\\system32\\x",
            "a/b/../../../c",
        ] {
            let got = sanitize_file_name(bad);
            assert!(
                got.is_err(),
                "必须拒绝路径形态的文件名 '{}'，实际返回 {:?}",
                bad,
                got
            );
            let err = got.unwrap_err();
            assert!(
                err.contains("拒绝写入"),
                "拒绝理由必须出自护栏（否则无法区分是护栏拦的还是环境问题）: {}",
                err
            );
        }
    }

    #[test]
    fn rejects_reserved_chars_and_control_chars() {
        for bad in ["a<b", "a>b", "a:b", "a\"b", "a|b", "a?b", "a*b", "a\u{0}b", "a\u{7f}b"] {
            assert!(sanitize_file_name(bad).is_err(), "应拒绝保留字符: {:?}", bad);
        }
    }

    /// 正常文件名必须放行 —— 证明护栏不是"一律拒绝"。
    #[test]
    fn allows_normal_names() {
        for ok in [
            "report.pdf",
            "a.b.c.txt",
            "图片.png",
            "file with spaces.doc",
            "archive.tar.gz",
            "-leading-dash.bin",
        ] {
            assert!(
                sanitize_file_name(ok).is_ok(),
                "正常文件名应放行: {:?}",
                ok
            );
        }
    }

    /// 净化后返回值必须是**裸文件名**，不含任何目录成分。
    #[test]
    fn result_contains_no_path_separator() {
        let name = sanitize_file_name("正常文件.txt").unwrap();
        assert!(!name.contains('/'));
        assert!(!name.contains('\\'));
    }
}

#[cfg(test)]
mod network_path_safety_tests {
    //! 来自**网络报文**的字段被拼进文件路径时的净化（2026-11-26 审查）。
    //!
    //! 原实现：
    //!   `format!("peer_{}.{}", from_id, avatar_ext)`  —— 两者都直接来自 UDP 报文
    //! `avatarExt="../../../x"` 即可穿越出 avatars 目录向任意位置写文件。
    //! 修复后分别做白名单净化。这里把净化规则本身固化成测试。

    /// 复刻接收端对 avatarExt 的净化规则。
    fn sanitize_ext(raw: &str) -> String {
        let e: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(10)
            .collect();
        if e.is_empty() { "png".to_string() } else { e }
    }

    /// 复刻接收端对 from_id 的净化规则。
    fn sanitize_user_id(raw: &str) -> String {
        raw.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .take(64)
            .collect()
    }

    #[test]
    fn extension_cannot_traverse() {
        // 攻击载荷：所有路径字符被过滤，结果只是纯字母，不可能穿越
        assert_eq!(sanitize_ext("../../../etc/passwd"), "etcpasswd");
        // 百分号编码里的 `2F` 是字母数字，会被保留 —— 但已不含任何路径字符，
        // 所以仍是安全的。这里断言的是**安全性**（无分隔符/无点），不是某个具体串。
        let encoded = sanitize_ext("..%2F..");
        assert!(!encoded.contains('/') && !encoded.contains('.') && !encoded.contains('%'));
        assert_eq!(sanitize_ext("png"), "png");
        // 空 → 回退默认，绝不返回空扩展名
        assert_eq!(sanitize_ext(""), "png");
        assert_eq!(sanitize_ext("///"), "png");
    }

    #[test]
    fn user_id_cannot_traverse() {
        assert_eq!(sanitize_user_id("../evil"), "___evil");
        assert_eq!(sanitize_user_id("a/b"), "a_b");
        assert_eq!(sanitize_user_id("abc-123_x"), "abc-123_x");
        // 结果中绝不能出现路径分隔符
        for raw in ["../x", "a/b", "..\\..\\x", "/abs"] {
            let got = sanitize_user_id(raw);
            assert!(!got.contains('/'), "user_id 净化后不得含 /: {} -> {}", raw, got);
            assert!(!got.contains('\\'), "user_id 净化后不得含 \\: {} -> {}", raw, got);
        }
    }

    /// 组合后的最终文件名必须是「裸文件名」，落在目标目录内。
    #[test]
    fn combined_filename_stays_inside_dir() {
        use std::path::PathBuf;
        let dir = PathBuf::from("/tmp/avatars");
        for (id, ext) in [
            ("../evil", "../../../x"),
            ("/abs", "//"),
            ("..", ".."),
        ] {
            let name = format!("peer_{}.{}", sanitize_user_id(id), sanitize_ext(ext));
            let full = dir.join(&name);
            assert!(
                full.starts_with(&dir),
                "组合文件名越界: id={:?} ext={:?} -> {:?}",
                id, ext, full
            );
            assert!(!name.contains('/') && !name.contains('\\'));
        }
    }
}

#[cfg(test)]
mod save_temp_file_e2e_tests {
    //! `save_temp_file` 的端到端拒绝验证（H1）。
    //!
    //! 与 `filename_sanitize_tests` 的区别：那些只测净化函数本身，
    //! 这里走真实入口，确认护栏**确实被调用**（否则函数写好了却没人用，
    //! 测试仍然全绿 —— CLAUDE.md 第 18/19 条的教训）。
    use super::LanService;

    fn service() -> (LanService, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "save_temp_e2e_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = rusqlite::Connection::open(dir.join("t.db")).unwrap();
        crate::db::lan::init_lan_tables(&db).unwrap();
        let svc = LanService::new(
            "u1".to_string(),
            "测试".to_string(),
            std::sync::Arc::new(std::sync::Mutex::new(db)),
        );
        (svc, dir)
    }

    /// 穿越型文件名必须被真实入口拒绝（不是只被净化函数拒绝）。
    #[test]
    fn save_temp_file_rejects_traversal_end_to_end() {
        let (svc, dir) = service();
        for bad in ["../../../evil.txt", "/etc/passwd", "a/b.txt", "..", ""] {
            let got = svc.save_temp_file("aGVsbG8=", bad);
            assert!(
                got.is_err(),
                "save_temp_file 必须拒绝 '{}'（走了净化才安全）",
                bad
            );
            let err = got.unwrap_err();
            assert!(
                err.contains("拒绝写入"),
                "拒绝理由应出自护栏而非 IO 失败: {}",
                err
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 正常文件名必须成功，且落盘位置在 lan_temp_dir 内。
    #[test]
    fn save_temp_file_allows_normal_name() {
        let (svc, dir) = service();
        let name = format!("probe_{}.txt", std::process::id());
        let path = svc.save_temp_file("aGVsbG8=", &name).expect("正常文件名应成功");
        assert!(path.ends_with(&name), "返回路径应指向该文件名: {}", path);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod liveness_nonblocking_tests {
    //! `receive_thread_alive()` **必须是非阻塞**的（2026-11-26 自查回归）。
    //!
    //! 它被 `ensure_running()` 调用，而后者在 `commands_lan::with_lan` 里是
    //! **持有全局 LAN 锁**执行的。原实现内部 `sleep(600ms)` 取样 → 任何一次
    //! ensure_running 都会把所有其他 LAN 命令一起阻塞 600ms（界面卡顿）。
    //! 现在改为读两个原子量，零等待。

    fn service() -> (super::LanService, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "lv_probe_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = rusqlite::Connection::open(dir.join("t.db")).unwrap();
        crate::db::lan::init_lan_tables(&db).unwrap();
        let svc = super::LanService::new(
            "u1".into(),
            "测试".into(),
            std::sync::Arc::new(std::sync::Mutex::new(db)),
        );
        (svc, dir)
    }

    /// 核心断言：整个判定必须在极短时间内完成（远小于原来的 600ms）。
    #[test]
    fn liveness_check_does_not_block() {
        let (svc, dir) = service();
        let start = std::time::Instant::now();
        let _ = svc.receive_thread_alive();
        let elapsed = start.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(50),
            "receive_thread_alive 必须非阻塞，实测耗时 {:?}（>50ms 说明又 sleep 了）",
            elapsed
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 未启动过（从未有 tick 心跳）时必须返回 false，让 ensure_running 去 start()。
    #[test]
    fn not_alive_before_start() {
        let (svc, dir) = service();
        assert!(!svc.receive_thread_alive(), "从未启动时应判定为不存活");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod stale_peer_tests {
    //! 「陈旧历史主机」过滤的边界（2026-11-26）。
    //!
    //! 原实现把 DB 里所有曾发现过的用户都返回，长期使用后列表堆满几十台早已
    //! 不存在的机器（实测 40 台），并让界面永远误显「自动重连中」。
    use super::LanService;
    use crate::db::lan::LanUser;

    fn user_with(last_seen: &str) -> LanUser {
        LanUser {
            id: "u1".into(),
            name: "某人".into(),
            ip: "192.0.2.10".into(),
            port: 49154,
            last_seen: last_seen.into(),
            is_online: false,
        }
    }

    fn days_ago(days: i64) -> String {
        let t = chrono::Utc::now() - chrono::Duration::days(days);
        t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
    }

    /// 近期的机器必须保留（不能误藏正在用的人）。
    #[test]
    fn keeps_recent_user() {
        for d in [0, 1, 7, 29] {
            assert!(
                !LanService::is_stale_user(&user_with(&days_ago(d))),
                "{} 天前出现过的主机不应被判为陈旧",
                d
            );
        }
    }

    /// 超过 30 天没出现的机器应被过滤。
    #[test]
    fn filters_stale_user() {
        for d in [31, 60, 365] {
            assert!(
                LanService::is_stale_user(&user_with(&days_ago(d))),
                "{} 天前的主机应被判为陈旧",
                d
            );
        }
    }

    /// 时间格式解析失败时必须**保守保留**（宁可多显示，不要误藏）。
    #[test]
    fn keeps_unparseable_timestamp() {
        for bad in ["", "not-a-date", "2026/11/26", "abc"] {
            assert!(
                !LanService::is_stale_user(&user_with(bad)),
                "无法解析的时间戳 '{}' 应保守保留",
                bad
            );
        }
    }

    /// 两种时间格式都要能解析（带毫秒 / 不带毫秒）。
    #[test]
    fn parses_both_timestamp_formats() {
        let t = chrono::Utc::now() - chrono::Duration::days(100);
        let with_ms = t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
        let no_ms = t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        assert!(LanService::is_stale_user(&user_with(&with_ms)), "带毫秒格式应能解析");
        assert!(LanService::is_stale_user(&user_with(&no_ms)), "无毫秒格式应能解析");
    }
}

#[cfg(test)]
mod guard_root_coverage_tests {
    //! 路径护栏的「放行面」回归（2026-11-26 自查）。
    //!
    //! 护栏只测「拒绝系统路径」是不够的 —— 那会让护栏越来越严、最后把正常
    //! 用法也拒掉。这里锁住**必须放行**的合理位置：
    //! /tmp（macOS 的 temp_dir 不是它！）、主目录、外接卷。
    use super::validate_local_dir_path;

    #[test]
    fn allows_tmp_dir() {
        // macOS `std::env::temp_dir()` 返回 /var/folders/.../T/，
        // 不含 /tmp —— 曾因此把用户设的 /tmp/xxx 误拒。
        let got = validate_local_dir_path("/tmp/supertool_recv_probe");
        assert!(got.is_ok(), "/tmp 下的目录必须放行: {:?}", got.err());
    }

    #[test]
    fn allows_home_subdir() {
        let home = dirs::home_dir().expect("home");
        let p = home.join("supertool_recv_probe");
        let got = validate_local_dir_path(&p.to_string_lossy());
        assert!(got.is_ok(), "主目录下必须放行: {:?}", got.err());
    }

    /// 外接硬盘是合理用法（用户常把接收目录放到移动硬盘）。
    /// 用 `/Volumes` 前缀判定而非 canonicalize —— 启动卷会解析成 `/` 导致全盘放行。
    #[test]
    fn allows_external_volumes() {
        for p in ["/Volumes/SomeExternalDisk/received", "/media/usb/received", "/mnt/disk/received"] {
            let got = validate_local_dir_path(p);
            // 该卷可能不存在 → 拒绝理由是「无法解析」而非「不在允许目录内」，
            // 这仍算放行语义（逻辑上允许，只是物理上不存在）
            match got {
                Ok(_) => {}
                Err(e) => assert!(
                    !e.contains("不在允许的目录内"),
                    "{} 应被允许（外接卷），实际拒绝理由: {}",
                    p, e
                ),
            }
        }
    }

    /// 系统目录必须仍然被拒绝（放行面扩大不能破掉拒绝面）。
    #[test]
    fn still_rejects_system_dirs() {
        for p in ["/etc", "/usr/bin", "/System/Library", "/bin"] {
            let err = validate_local_dir_path(p).expect_err("系统目录必须拒绝");
            assert!(err.contains("拒绝访问"), "理由应出自护栏: {}", err);
        }
    }
}

#[cfg(test)]
mod unbounded_growth_tests {
    //! 内存集合必须有界（2026-11-26 资源审计回归）。
    //!
    //! 两个集合原本只增不减：`message_history`（1000 条/天 → ~128 MiB/年）
    //! 与 `file_transfers`（每条含绝对路径）。桌面应用会连续开好几天，
    //! 无界增长最终必然影响体验。
    use super::{prune_finished_transfers, FileTransfer};

    fn transfer(id: &str, status: &str, created: &str) -> (String, FileTransfer) {
        (
            id.to_string(),
            FileTransfer {
                id: id.to_string(),
                from_user_id: "u1".into(),
                from_user_name: "A".into(),
                to_user_id: "u2".into(),
                to_user_name: "B".into(),
                file_name: "f.bin".into(),
                file_size: 1,
                file_path: Some("/tmp/f.bin".into()),
                status: status.to_string(),
                progress: 0,
                created_at: created.to_string(),
                completed_at: None,
            },
        )
    }

    /// 超过上限时只删最旧的已结束条目。
    #[test]
    fn prunes_oldest_finished_entries() {
        let mut map = std::collections::HashMap::new();
        // 250 条已结束（时间递增）
        for i in 0..250 {
            let (k, v) = transfer(&format!("f{:03}", i), "completed", &format!("2026-01-01T00:00:{:02}Z", i % 60));
            map.insert(k, v);
        }
        // 补一个稍晚的基准，确保排序稳定
        let (k, v) = transfer("f999", "completed", "2026-01-02T00:00:00Z");
        map.insert(k, v);
        let before = map.len();

        prune_finished_transfers(&mut map);

        assert!(map.len() < before, "超过上限必须裁剪");
        assert_eq!(map.len(), 200, "应保留 200 条已结束");
        // 最新的那条必须在
        assert!(map.contains_key("f999"), "最新条目不得被删");
    }

    /// 进行中的传输**绝不能**被裁掉（前端要显示进度）。
    #[test]
    fn never_prunes_active_transfers() {
        let mut map = std::collections::HashMap::new();
        for i in 0..300 {
            let (k, v) = transfer(&format!("done{}", i), "completed", &format!("2026-01-01T00:00:{:02}Z", i % 60));
            map.insert(k, v);
        }
        // 进行中的（无论多旧）
        let (k, v) = transfer("active1", "receiving", "2020-01-01T00:00:00Z");
        map.insert(k, v);
        let (k, v) = transfer("active2", "sending", "2020-01-01T00:00:00Z");
        map.insert(k, v);

        prune_finished_transfers(&mut map);

        assert!(map.contains_key("active1"), "receiving 不得被删");
        assert!(map.contains_key("active2"), "sending 不得被删");
    }

    /// 未超上限时不删任何东西（避免不必要的抖动）。
    #[test]
    fn keeps_all_when_under_limit() {
        let mut map = std::collections::HashMap::new();
        for i in 0..50 {
            let (k, v) = transfer(&format!("f{}", i), "completed", "2026-01-01T00:00:00Z");
            map.insert(k, v);
        }
        prune_finished_transfers(&mut map);
        assert_eq!(map.len(), 50, "未超上限不应删除");
    }
}

#[cfg(test)]
mod send_retry_tests {
    //! 「哪些发送失败值得自动重试」的分类（2026-12-03 用户反馈后实做）。
    //!
    //! 这个分类直接决定用户体验：分对了，对方休眠/切网时 1~2 秒自动恢复；
    //! 分错了，要么白等 6 秒（重试注定失败的情况），要么根本不重试。
    use super::is_retryable_send_error;

    /// 连接层的临时故障 → 必须重试。
    #[test]
    fn retries_transient_network_errors() {
        for err in [
            "网络不可达（No route to host）：对方可能已离线（No route to host (os error 65)）",
            "对方未监听该端口（Connection refused (os error 61)）",
            "连接超时：可能对方防火墙拦截了 TCP 49154",
            "网络不可达：对方可能已离线/换网",
            "Connection reset by peer",
        ] {
            assert!(
                is_retryable_send_error(err),
                "临时网络故障应重试: {}",
                err
            );
        }
    }

    /// 不可恢复的错误 → 不要重试（白等 6 秒只会让用户更烦）。
    #[test]
    fn does_not_retry_fatal_errors() {
        for err in [
            "读取文件失败: No such file or directory (os error 2)",
            "文件不存在",
            "Permission denied (os error 13)",
            "消息过长（5000 bytes），上限 4096 bytes",
            "Peer not found",
        ] {
            assert!(
                !is_retryable_send_error(err),
                "不可恢复错误不应重试: {}",
                err
            );
        }
    }

    /// 真实报障里那条错误必须被判成可重试（这是本次修复的起因）。
    #[test]
    fn real_world_case_from_user_report() {
        // 2026-12-03 11:19:46 日志里的原始错误
        let real = "TCP 连接超时: No route to host (os error 65)";
        assert!(is_retryable_send_error(real), "用户实测的那条错误必须可重试");
    }
}

#[cfg(test)]
mod worker_generation_tests {
    //! 后台 worker 的**代次守卫**（防止「停止→立刻启动」泄漏线程）。
    //!
    //! 失效场景（真实存在）：
    //!   1. 用户点「停止」→ `stop_flag = true`，`generation += 1`
    //!   2. worker 还在 `sleep(2s)` 里，尚未看到标志
    //!   3. 用户在 2 秒内点「启动」→ `start()` 把 `stop_flag` 置回 false
    //!   4. **旧 worker 醒来发现 stop_flag == false → 继续活着**
    //!   结果：每次停止→启动泄漏一个线程，且新旧 worker 抢同一个队列
    //!   （同一任务被两个线程同时重试 → 重复发送文件）。
    //!
    //! 修复方式：worker 启动时快照 generation，之后每轮比对；
    //! `stop()` 递增 generation，旧 worker 无论 stop_flag 怎么变都会退出。
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;

    /// 模拟 worker 的单轮判断条件（与 `start()` 中 while 条件完全一致）。
    fn should_continue(stop: &AtomicBool, generation: &AtomicU64, my_gen: u64) -> bool {
        !stop.load(Ordering::SeqCst) && generation.load(Ordering::SeqCst) == my_gen
    }

    #[test]
    fn old_worker_exits_even_if_stop_flag_is_reset() {
        let stop = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));

        // worker A 在 generation 0 启动
        let my_gen = generation.load(Ordering::SeqCst);
        assert!(should_continue(&stop, &generation, my_gen), "初始应在运行");

        // stop()：置标志 + 递增代次
        stop.store(true, Ordering::SeqCst);
        generation.fetch_add(1, Ordering::SeqCst);

        // start()：复位 stop_flag（这是关键——只看 stop_flag 会误判为可继续）
        stop.store(false, Ordering::SeqCst);

        // A 醒来后必须退出：stop_flag 是 false，但代次不匹配
        assert!(
            !should_continue(&stop, &generation, my_gen),
            "stop_flag 被复位后，旧 worker 仍必须退出（否则线程泄漏）"
        );
    }

    /// 反向验证：如果**只看** stop_flag，这个测试必须失败 —— 证明守卫是有效的。
    #[test]
    fn stop_flag_alone_is_insufficient() {
        let stop = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let my_gen = generation.load(Ordering::SeqCst);

        stop.store(true, Ordering::SeqCst);
        generation.fetch_add(1, Ordering::SeqCst);
        stop.store(false, Ordering::SeqCst);

        // 只依赖 stop_flag 的旧实现会认为"还能继续"
        let naive = !stop.load(Ordering::SeqCst);
        assert!(naive, "证明仅靠 stop_flag 会误判为可继续（这就是 bug）");
        // 而带代次的判断是正确的
        assert!(!should_continue(&stop, &generation, my_gen));
    }

    /// 新一代 worker 必须能正常工作。
    #[test]
    fn new_worker_runs_after_restart() {
        let stop = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));

        generation.fetch_add(1, Ordering::SeqCst); // 第一次 stop
        let new_gen = generation.load(Ordering::SeqCst); // 新 worker 快照

        assert!(should_continue(&stop, &generation, new_gen), "新一代 worker 应正常运行");

        // 再次 stop → 新一代也要退出
        generation.fetch_add(1, Ordering::SeqCst);
        assert!(!should_continue(&stop, &generation, new_gen));
    }
}

#[cfg(test)]
mod tcp_source_validation_tests {
    //! TCP 49154 来源校验（2026-12-03 用户报障后重写）。
    //!
    //! 原实现只按 IP 匹配 peers，且**在读取握手之前**就拒绝，导致：
    //!   · 用局域网 IP 连自己会被当"未发现主机"拒绝；
    //!   · 对端换个 IP（或心跳丢一个包、30s 超时后 peers 里没了）→
    //!     **文件发不过来，但 UDP 消息照常能收** ← 用户实际遇到的现象。

    /// 本机 IP 列表必须包含真实的局域网地址（否则自连会被误拒）。
    #[test]
    fn local_ips_include_lan_address() {
        let ips = super::local_ipv4_addresses();
        assert!(!ips.is_empty(), "至少要能枚举出一个本机 IPv4（否则自连判定失效）");
        // 必须包含回环（en0 之外的 lo0）
        assert!(
            ips.iter().any(|ip| ip.is_loopback()),
            "本机 IP 列表应含回环地址，实际: {:?}",
            ips
        );
    }

    /// 握手窥探必须在没有数据时安全返回 None（不能 panic / 不能卡住）。
    #[test]
    fn peek_handshake_returns_none_on_empty() {
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let _client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        // 客户端没发任何数据 → peek 应立即返回 Ok(0) → None
        server.set_read_timeout(Some(std::time::Duration::from_millis(200))).ok();
        assert_eq!(
            super::peek_handshake_identity(&server),
            None,
            "无数据时握手窥探必须返回 None"
        );
    }

    /// 正确解析 `LAN-SEND <id>\n` 格式。
    #[test]
    fn peek_handshake_parses_identity() {
        use std::io::Write;
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();

        let uid = "user_e429048b8dcf4fabb82aa604994475ee";
        client.write_all(format!("LAN-SEND {}\n", uid).as_bytes()).unwrap();
        client.flush().unwrap();
        // 给内核一点时间把数据送达
        std::thread::sleep(std::time::Duration::from_millis(50));
        server.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok();

        assert_eq!(
            super::peek_handshake_identity(&server),
            Some(uid.to_string()),
            "必须正确解出握手身份"
        );
    }

    /// 非 LAN-SEND 前缀不得被误认为身份（防伪造/畸形包被当有效握手）。
    #[test]
    fn peek_handshake_rejects_foreign_prefix() {
        use std::io::Write;
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();

        client.write_all(b"EVIL something\n").unwrap();
        client.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        server.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok();

        assert_eq!(
            super::peek_handshake_identity(&server),
            None,
            "非 LAN-SEND 前缀必须返回 None（不能当身份放行）"
        );
    }
}
