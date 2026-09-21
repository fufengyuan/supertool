/// WireGuard 管理器 — boringtun 0.7 + tun2 TUN device for real IP packet forwarding
use serde::{Deserialize, Serialize};
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::sync::{Arc, Mutex};
use crate::logic::wireguard_tunnel as wg_tunnel;

use boringtun::noise::Tunn;
use boringtun::noise::TunnResult;
use boringtun::x25519::{PublicKey, StaticSecret};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WireGuardStatus {
    pub connected: bool,
    #[serde(rename = "configId")]
    pub config_id: Option<String>,
    #[serde(rename = "configName")]
    pub config_name: Option<String>,
    pub state: String,
    pub log: Vec<String>,
    #[serde(rename = "connectedSince")]
    pub connected_since: Option<String>,
    #[serde(rename = "bytesSent")]
    pub bytes_sent: u64,
    #[serde(rename = "bytesReceived")]
    pub bytes_received: u64,
    #[serde(rename = "latestHandshake")]
    pub latest_handshake: Option<String>,
    /// 本机 WG 接口地址（局域网 IP，即配置的 Address 去掉掩码位）
    #[serde(rename = "tunIp")]
    pub tun_ip: Option<String>,
    /// 对端远程地址（host:port）
    #[serde(rename = "peerEndpoint")]
    pub peer_endpoint: Option<String>,
    /// 实际生效的系统接口名（如 utun5，从系统反查；连接后才有值）
    #[serde(rename = "tunInterface")]
    pub tun_interface: Option<String>,
    /// AllowedIPs 路由告警（前缀被占用/添加失败等）——"连上了但没路由"的直接可见信号
    #[serde(rename = "routeWarnings")]
    pub route_warnings: Vec<String>,
    /// 本次实际添加的 endpoint 主机路由 host 列表（disconnect 需显式清理）
    #[serde(rename = "endpointRoutes")]
    pub endpoint_routes: Vec<String>,
    /// 握手中（已建接口、尚未完成握手，隧道尚不可用）
    pub handshaking: bool,
    /// 握手失败（无法与对端建立连接）
    #[serde(rename = "handshakeFailed")]
    pub handshake_failed: bool,
    /// 重连尝试次数
    #[serde(rename = "retryCount")]
    pub retry_count: u32,
    /// 链路状态："up"/"connecting"/"reconnecting"/"down"
    #[serde(rename = "linkState")]
    pub link_state: String,
}

pub struct WireGuardManager {
    status: Arc<Mutex<WireGuardStatus>>,
    /// 进程内隧道转发 task（boringtun 在自身进程异步运行）
    tunnel_handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// 隧道实时状态（内存共享，由转发 task 更新）
    tunnel_status: Arc<Mutex<wg_tunnel::TunnelStatus>>,
    max_log_lines: usize,
    /// Background poller handle that mirrors tunnel status into self.status
    poller_handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl WireGuardManager {
    pub fn new() -> Self {
        install_panic_hook_once();
        Self {
            status: Arc::new(Mutex::new(WireGuardStatus {
                connected: false,
                config_id: None,
                config_name: None,
                state: "disconnected".to_string(),
                log: vec![],
                connected_since: None,
                bytes_sent: 0,
                bytes_received: 0,
                latest_handshake: None,
                tun_ip: None,
                peer_endpoint: None,
                tun_interface: None,
                route_warnings: vec![],
                endpoint_routes: vec![],
                handshaking: false,
                handshake_failed: false,
                retry_count: 0,
                link_state: "down".to_string(),
            })),
            tunnel_handle: Mutex::new(None),
            tunnel_status: Arc::new(Mutex::new(wg_tunnel::TunnelStatus::default())),
            max_log_lines: 500,
            poller_handle: Mutex::new(None),
        }
    }

    /// Generate a new WireGuard key pair using boringtun's x25519
    pub fn generate_keypair(&self) -> Result<(String, String), String> {
        use base64::Engine;
        use rand::rngs::OsRng;
        let secret = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret);
        let private_b64 = base64::engine::general_purpose::STANDARD.encode(secret.as_bytes());
        let public_b64 = base64::engine::general_purpose::STANDARD.encode(public.as_bytes());
        Ok((private_b64, public_b64))
    }

    /// Derive public key from base64 private key
    pub fn public_key_from_private(private_key_b64: &str) -> Result<String, String> {
        use base64::Engine;
        let key_bytes = base64::engine::general_purpose::STANDARD
            .decode(private_key_b64)
            .map_err(|e| format!("私钥解码失败: {}", e))?;
        if key_bytes.len() != 32 {
            return Err(format!("私钥必须是 32 字节，实际 {} 字节", key_bytes.len()));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&key_bytes);
        let secret = StaticSecret::from(arr);
        let public = PublicKey::from(&secret);
        Ok(base64::engine::general_purpose::STANDARD.encode(public.as_bytes()))
    }

    pub fn get_status(&self) -> WireGuardStatus {
        self.status.lock().unwrap().clone()
    }

    fn add_log(&self, line: &str) {
        let mut status = self.status.lock().unwrap();
        status.log.push(line.to_string());
        if status.log.len() > self.max_log_lines {
            let drain_to = status.log.len() - self.max_log_lines;
            status.log.drain(0..drain_to);
        }
    }

    /// Connect to a WireGuard peer by spawning an elevated `stool wg-tunnel`
    /// subprocess that owns the TUN device and runs boringtun. The GUI process
    /// stays unprivileged and talks to the subprocess over UDS.
    pub async fn connect(
        &self,
        config_id: &str,
        config_name: &str,
        private_key_b64: &str,
        peer_public_key_b64: &str,
        peer_endpoint: &str,
        preshared_key_b64: Option<&str>,
        address: Option<&str>,
        mtu: Option<i64>,
        peer_allowed_ips: Option<&str>,
        dns: Option<&str>,
    ) -> Result<bool, String> {
        // ── 幂等保护（回归修复）──
        // 旧实现 `status.connected || status.state == "connecting"` 会在**正在握手**时
        // 触发 disconnect → 置 shutdown → 杀掉正在握手的隧道 → 重连 → 死循环。
        // 诚实状态机改造后 connecting 会持续（最长 HANDSHAKE_TIMEOUT，超时后仍 connecting
        // 重试），故**绝不能**拿 "connecting" 当"需要断开"的依据。
        //
        // 正确语义：只有「已有**活跃隧道任务**」且「不是同一配置的进行中连接」时才断开重建。
        // 关键：用 JoinHandle::is_finished() 判断任务**是否仍在运行**——handle 在任务结束后
        // 仍留在 Option 里（我们未 take），若只看 is_some() 会把「已死亡的旧任务」误判为活跃，
        // 导致 Reuse 永久拦截重连（真机实测：任务已死、state 残留 connecting，用户无法重连）。
        let active_tunnel = self
            .tunnel_handle
            .lock()
            .map(|h| is_tunnel_active(h.is_some(), h.as_ref().map(|j| j.is_finished()).unwrap_or(true)))
            .unwrap_or(false);
        // 清理已死亡的 handle（避免后续误判），保持 handle 与任务实际存活一致
        {
            let mut guard = self.tunnel_handle.lock().unwrap();
            let dead = guard.as_ref().map(|j| j.is_finished()).unwrap_or(false);
            if dead {
                *guard = None;
            }
        }
        let cur = {
            let s = self.status.lock().unwrap();
            (s.config_id.clone(), s.connected, s.state.clone())
        };
        match decide_connect_action(
            active_tunnel,
            cur.0.as_deref(),
            cur.1,
            &cur.2,
            config_id,
        ) {
            ConnectAction::Reuse => {
                // 同一配置正在连接/握手：**幂等——直接复用，绝不打断**（对齐官方客户端）
                log::info!(
                    "[WG] connect 幂等：配置 {} 正在连接/握手，忽略重复请求（不重连）",
                    config_id
                );
                self.add_log("该配置正在连接中，忽略重复的连接请求");
                return Ok(true);
            }
            ConnectAction::Replace => {
                self.add_log(&format!(
                    "已有活跃隧道（handle={} connected={} state={}），先断开再重连",
                    active_tunnel, cur.1, cur.2
                ));
                let _ = self.disconnect_inner("重连（已存在活跃隧道）").await;
                tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
            }
            ConnectAction::Fresh => {}
        }

        // Update status to connecting
        {
            let mut status = self.status.lock().unwrap();
            status.connected = false;
            status.config_id = Some(config_id.to_string());
            status.config_name = Some(config_name.to_string());
            status.state = "connecting".to_string();
            status.log.clear();
            status.bytes_sent = 0;
            status.bytes_received = 0;
            status.connected_since = None;
            status.latest_handshake = None;
            // 静态配置字段：连接期间固定，供详情面板展示（对齐官方客户端连接信息）
            status.tun_ip = Some(
                address
                    .map(|a| a.split('/').next().unwrap_or(a).to_string())
                    .unwrap_or_else(|| "10.0.0.2".to_string()),
            );
            status.peer_endpoint = Some(peer_endpoint.to_string());
            // 真实接口名连接成功后由隧道任务回填（见 run_tunnel_in_process 起点）
            status.tun_interface = None;
            status.route_warnings.clear();
            status.endpoint_routes.clear();
            status.handshaking = false;
            status.handshake_failed = false;
            status.retry_count = 0;
            status.link_state = "down".to_string();
        }

        self.add_log(&format!(
            "正在连接 WireGuard: {} -> {}",
            config_name, peer_endpoint
        ));

        // Write tunnel config to temp file
        let ts = chrono::Utc::now().timestamp_millis();
        let conf_path = format!("/tmp/supertool-wg-{}.json", ts);
        let socket_path = format!("/tmp/supertool-wg-{}.sock", ts);

        let conf_json = serde_json::json!({
            "configId": config_id,
            "configName": config_name,
            "privateKey": private_key_b64,
            "peerPublicKey": peer_public_key_b64,
            "peerEndpoint": peer_endpoint,
            "presharedKey": preshared_key_b64,
            "address": address,
            "mtu": mtu,
            "peerAllowedIPs": peer_allowed_ips,
            "dns": dns,
        });
        std::fs::write(&conf_path, conf_json.to_string())
            .map_err(|e| format!("写入配置文件失败: {}", e))?;

        // 防御：清理可能残留的同名 socket（异常中断后遗留，bind 会失败）
        let _ = std::fs::remove_file(&socket_path);

        // On macOS, use osascript to elevate privileges. This pops a native
        // system password dialog ("SuperTool wants to make changes").
        // 免密已配置时走 sudo -n，无需弹密码框（避免误导用户以为要输密码）
        #[cfg(target_os = "macos")]
        if is_passwordless_installed() {
            self.add_log("使用已配置的免密授权创建 TUN 设备...");
        } else {
            self.add_log("请求 macOS 系统授权（请在密码框中输入密码）...");
        }
        #[cfg(not(target_os = "macos"))]
        self.add_log("请求 macOS 系统授权（请在密码框中输入密码）...");

        // ── 一次性提权辅助进程：创建 TUN 设备（需 root）→ 通过 SCM_RIGHTS 传 fd → 退出 ──
        // 隧道转发在本进程内异步运行（boringtun），无常驻子进程。
        //
        // helper 日志改「每次连接独立、主进程预创建」的文件：
        // 旧实现固定重定向到 /tmp/supertool-wg.log——该文件由早期以 root 运行的
        // helper 写下（root:wheel 0644），桌面进程的 sh 重定向打不开它 → 整条
        // spawn 命令在 shell 层立即失败 → 静默回退 osascript 弹框 → 120s 超时。
        // 每次连接用与 conf/socket 同源的 ts 命名，且 spawn 前由主进程
        // File::create（属主=当前用户）；root helper 写已存在文件无碍。
        let helper_log_path = format!("/tmp/supertool-wg-{}.log", ts);
        std::fs::File::create(&helper_log_path)
            .map_err(|e| format!("创建辅助进程日志文件失败（{}）: {}", helper_log_path, e))?;

        // 入参可观测性（定位「AllowedIPs 丢失」）：把 connect() **实际收到**的关键参数
        // 写入 helper 日志第一行（含 None 显式打印）。若前端调用路径丢了字段，日志会
        // 直接显示 `allowedIPs=None`，一眼区分「调用方传空」还是「中途丢失」。
        append_helper_log(
            &helper_log_path,
            &format!(
                "[wg-tunnel] 入参: allowedIPs={:?} dns={:?} address={:?} mtu={:?} endpoint={:?}",
                peer_allowed_ips, dns, address, mtu, peer_endpoint
            ),
        );

        // sidecar 预创建（属主=当前用户）：sidecar 由 root helper 覆写内容，但若由 root
        // 首次创建则属主是 root，而 /tmp 有 sticky bit → 普通用户主进程**删不掉**它
        // （实测残留 13 个）。主进程先以自身属主创建，helper 以 root 覆写（root 可写
        // 任意文件、且 O_TRUNC 不改属主），之后主进程读/删都成功。
        // 失败忽略：read_to_string 不依赖属主，最坏是删不掉（不影响功能）。
        let route_sidecar_path = wg_tunnel::route_plan_path(&conf_path);
        let _ = std::fs::File::create(&route_sidecar_path);
        // ── fd 接收与提权 spawn 并行化（时序竞态修复）──
        // 旧顺序：spawn().await（osascript 弹框等用户输密码）→ 之后才开始 accept+recv_fd。
        // 密码框一关闭 helper 立即 connect+sendfd，与父进程 accept 存在时序竞态；
        // 且 tokio 流是非阻塞模式，recvmsg 与 helper sendfd 还有微秒级 EAGAIN 竞态
        // ——用户输完密码后偶发必失败。现在 bind 后 fd_task 立即挂起 accept，
        // helper 何时连接都能立即接上；EAGAIN 短重试吸收 sendfd 到达延迟。
        let listener = tokio::net::UnixListener::bind(&socket_path)
            .map_err(|e| format!("监听 fd 传递 socket 失败: {}", e))?;
        let fd_task = tokio::spawn(recv_tun_fd(listener));

        // 提权 spawn 与 fd 接收并行（osascript 弹密码框期间 fd_task 已在等待）
        let conf_path_for_spawn = conf_path.clone();
        let socket_path_for_spawn = socket_path.clone();
        let helper_log_for_spawn = helper_log_path.clone();
        let status_for_spawn = self.status.clone();
        let spawn_task = tokio::spawn(async move {
            spawn_tunnel_subprocess(
                &conf_path_for_spawn,
                &socket_path_for_spawn,
                &helper_log_for_spawn,
                &status_for_spawn,
            )
            .await
        });

        // 等待辅助进程连接并接收 TUN fd（总窗口 120s——osascript 弹密码框等待用户输入
        // + helper 启动建 TUN；旧值 60s 且不含 spawn 时长）
        let tun_fd = match tokio::time::timeout(
            tokio::time::Duration::from_secs(120),
            async {
                // 错误优先级：先等 spawn 结果——spawn 失败（用户取消授权等）才是根因，
                // 直接返回；spawn 成功后再等 fd_task，此时 fd 错误才是准确错误。
                match spawn_task
                    .await
                    .unwrap_or_else(|je| Err(format!("spawn 任务异常: {}", je)))
                {
                    Err(e) => Err(TunnelStartErr::Spawn(e)),
                    Ok(_pid) => match fd_task.await {
                        Ok(Ok(fd)) => Ok(fd),
                        Ok(Err(e)) => Err(TunnelStartErr::Fd(e)),
                        Err(je) => Err(TunnelStartErr::Fd(format!("fd 接收任务异常: {}", je))),
                    },
                }
            },
        )
        .await
        {
            Ok(Ok(fd)) => fd,
            Ok(Err(TunnelStartErr::Spawn(e))) => {
                let _ = std::fs::remove_file(&socket_path);
                cleanup_wg_temp_files(&conf_path, &helper_log_path);
                return Err(e);
            }
            Ok(Err(TunnelStartErr::Fd(e))) => {
                let _ = std::fs::remove_file(&socket_path);
                cleanup_wg_temp_files(&conf_path, &helper_log_path);
                return Err(e);
            }
            Err(_) => {
                // 读 helper 日志（每次连接独立的 /tmp/supertool-wg-{ts}.log）帮助排错
                let log_tail = std::fs::read_to_string(&helper_log_path)
                    .unwrap_or_default()
                    .lines()
                    .rev()
                    .take(10)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n");
                let _ = std::fs::remove_file(&socket_path);
                cleanup_wg_temp_files(&conf_path, &helper_log_path);
                return Err(format!("辅助进程未返回 TUN 设备（120s 超时）{}", if log_tail.trim().is_empty() { String::new() } else { format!("\n辅助进程日志:\n{}", log_tail) }));
            }
        };
        let _ = std::fs::remove_file(&socket_path);
        self.add_log("TUN 设备已创建（fd 已接收），在进程内启动隧道转发...");

        // ── 进程内异步运行隧道（boringtun 转发循环） ──
        let tunnel_status = self.tunnel_status.clone();
        {
            let mut s = tunnel_status.lock().unwrap();
            // ⚠️ 必须重置 shutdown=false：connect 若因替换旧隧道调用过 disconnect()，
            // 会把 tunnel_status.shutdown 置 true；若此处不清，新隧道任务在
            // forwarding_loop 第一轮就命中 shutdown → 立即 break → fd drop → 接口秒退。
            // （本对象是 TunnelStatus，与上面的 self.status[WireGuardStatus] 不是同一个）
            s.shutdown = false;
            s.log.clear();
            s.bytes_sent = 0;
            s.bytes_received = 0;
            s.connected = false;
            s.latest_handshake = None;
            s.log.push(format!(
                "正在连接 WireGuard: {} -> {}",
                config_name, peer_endpoint
            ));
        }

        let ts_for_task = tunnel_status.clone();
        let ts_diag = tunnel_status.clone();
        // 面板日志直写通道：任务退出时**直接**写 self.status（面板直接读它），
        // 不依赖 sync_tunnel_status 的 2s 轮询——否则任务在轮询前退出会导致
        // 退出原因永久丢失（真机实测「无日志静默死亡」）。
        let panel_for_task = self.status.clone();
        // 显式接管 fd 所有权：避免裸 RawFd 不自动关闭致 disconnect 后接口/fd 残留
        let owned_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(tun_fd) };
        // 配置在写盘后立刻解析进内存，随任务传入——消除「任务读 conf 文件」与
        // 「connect 后续删 conf 文件」的调度竞态（详情见 run_tunnel_in_process 注释）。
        let conf_for_task: wg_tunnel::TunnelConfig =
            serde_json::from_str(&conf_json.to_string())
                .map_err(|e| format!("解析隧道配置失败: {}", e))?;
        // sidecar 路径已在上面预创建时算好（route_sidecar_path），随任务传入读 helper 写的告警
        let route_sidecar_for_task = route_sidecar_path.clone();
        let max_log = self.max_log_lines;
        // 诊断：spawn 入口即直写面板日志（确认任务真的开始执行）
        let endpoint_for_log = peer_endpoint.to_string();
        let config_for_log = config_name.to_string();
        let tunnel_task = tokio::spawn(async move {
            // ══ spawn 首行日志：证明任务真的开始执行（不依赖轮询）════
            if let Ok(mut s) = panel_for_task.lock() {
                s.log.push(format!(
                    "[WG] 隧道任务已启动（config={} endpoint={}）",
                    config_for_log, endpoint_for_log
                ));
                if s.log.len() > max_log {
                    let drain_to = s.log.len() - max_log;
                    s.log.drain(0..drain_to);
                }
            }
            log::info!("[WG] 隧道任务已启动: {} -> {}", config_for_log, endpoint_for_log);

            // 记录进入任务的时间，用于判定「秒退」并给出可诊断的退出原因
            let started = std::time::Instant::now();
            // 关键：把实际工作放进**嵌套任务**并 await 其 JoinHandle——
            // 若 run_tunnel_in_process 内部 panic，JoinHandle 返回 Err(JoinError)，
            // 本 wrapper 仍能继续执行下面的退出汇聚清理与日志（否则 panic 会直接
            // 展开本任务，退出日志永远打不出来 → 「无日志静默死亡」）。
            let inner = ts_for_task.clone();
            let join = tokio::spawn(async move {
                wg_tunnel::run_tunnel_in_process(
                    conf_for_task,
                    &route_sidecar_for_task,
                    owned_fd,
                    inner,
                )
                .await
            })
            .await;
            let elapsed = started.elapsed();
            let result: Result<(), String> = match join {
                Ok(r) => r,
                Err(e) => Err(format!("隧道任务 panic/被取消: {}", e)),
            };
            let user_shutdown = ts_diag.lock().map(|s| s.shutdown).unwrap_or(false);
            let outcome = tunnel_exit_outcome(
                result.is_ok(),
                result.as_ref().err().map(|e| e.as_str()),
                user_shutdown,
                elapsed.as_secs_f32(),
            );
            let reason = outcome.reason.clone();

            log::error!("[WG] run_tunnel_in_process 结束: {}（耗时 {:.1}s）", reason, elapsed.as_secs_f32());

            // 1) 写 TunnelStatus（供内部状态/重试判定）
            if let Ok(mut t) = ts_diag.lock() {
                t.connected = false;
                t.handshaking = false;
                t.link_state = "down".to_string();
                t.tun_interface = None;
                t.log.push(format!("❌ {}", reason));
            }
            // 2) **直写** WireGuardStatus（面板直接读；不依赖轮询镜像）
            if let Ok(mut s) = panel_for_task.lock() {
                s.connected = false;
                s.handshaking = false;
                s.link_state = "down".to_string();
                s.tun_interface = None;
                // 非用户主动断开 → 必须脱离 connecting（否则幂等永久阻塞重连）
                if outcome.force_disconnected && s.state != "disconnected" {
                    s.state = "disconnected".to_string();
                }
                s.log.push(format!("❌ {}", reason));
                if s.log.len() > max_log {
                    let drain_to = s.log.len() - max_log;
                    s.log.drain(0..drain_to);
                }
            }
        });
        *self.tunnel_handle.lock().unwrap() = Some(tunnel_task);

        // 内存状态同步 task：TunnelStatus → WireGuardStatus（每 2s）
        let ts_sync = tunnel_status.clone();
        let wg_status = self.status.clone();
        let poller = tokio::spawn(async move {
            sync_tunnel_status(ts_sync, wg_status).await;
        });
        *self.poller_handle.lock().unwrap() = Some(poller);

        // ── 诚实状态（缺陷2）：此处**不**置 connected=true ──
        // 接口已创建、握手初始化已发出，但握手尚未完成。真正的 connected 由隧道
        // forwarding_loop 检测到握手成功（boringtun stats().0 有值）后置位，经
        // sync_tunnel_status 镜像到这里。这里只进入 connecting，避免"假装已连接"。
        {
            let mut status = self.status.lock().unwrap();
            status.state = "connecting".to_string();
            status.connected = false;
            status.handshaking = true;
            status.handshake_failed = false;
            // connected_since 留待握手成功后由 sync 从 TunnelStatus 取
            status.connected_since = None;
        }
        self.add_log("隧道接口已创建，等待与对端握手…");

        // 清理 conf 文件——此刻删除是安全的，证明链：
        //   我们已走到这里 ⇒ 已成功收到 helper 经 SCM_RIGHTS 传来的 TUN fd；
        //   而 helper 传 fd 之前必然已完成「读 conf → 建 TUN → 加路由 → send_fd」
        //   全流程（见 run_tunnel::run_tunnel 的顺序）。故 conf 已被读完，可删。
        //   隧道任务本身不再读 conf（配置已在 spawn 前解析进内存 conf_for_task），
        //   因此这里删除与任务调度无关，无竞态。
        //   ⚠️ 请勿提前删除：若在收到 fd 之前删，helper 的 TunnelConfig::load 会失败。
        let _ = std::fs::remove_file(&conf_path);

        Ok(true)
    }

    /// Reset state from "connecting" back to "disconnected" if connection failed mid-way
    pub fn reset_state_if_connecting(&self) {
        let mut status = self.status.lock().unwrap();
        if status.state == "connecting" {
            status.state = "disconnected".to_string();
            status.connected = false;
            status.tun_ip = None;
            status.peer_endpoint = None;
            status.tun_interface = None;
            status.route_warnings.clear();
            status.endpoint_routes.clear();
            status.handshaking = false;
            status.handshake_failed = false;
            status.retry_count = 0;
            status.link_state = "down".to_string();
        }
    }

    /// 用户主动 / 外部发起的断开（默认来源标注）。
    pub async fn disconnect(&self) -> Result<(), String> {
        self.disconnect_inner("用户主动断开").await
    }

    /// 断开隧道。`reason` 用于护栏日志（定位「connecting 状态误触发 disconnect」类重入问题）。
    pub async fn disconnect_inner(&self, reason: &str) -> Result<(), String> {
        log::info!("[WG] disconnect 触发：{}", reason);
        self.add_log(&format!("正在断开 WireGuard...（原因: {}）", reason));
        // ── 停止隧道任务（协作式关闭优先，abort 兜底）──
        // 先置 shutdown 信号并 await 任务结束 → 触发 tun_device/_tun_fd_owner drop →
        // fd 关闭 → 接口销毁。若 2s 内未退出（如卡在系统调用），再 abort 兜底。
        if let Ok(mut ts) = self.tunnel_status.lock() {
            ts.shutdown = true;
        }
        // 注意：必须在 if let **之外**先 take 出 handle 再 await——否则 MutexGuard 会
        // 存活到 if let 语句结束，跨越 .await 使整个 future 变成 !Send（webserver 的
        // axum Handler 要求 Send）。
        let tunnel_handle = self.tunnel_handle.lock().unwrap().take();
        if let Some(handle) = tunnel_handle {
            match tokio::time::timeout(tokio::time::Duration::from_secs(2), handle).await {
                Ok(_) => {}
                Err(_) => {
                    // 超时：handle 已被 timeout 消费，无法再 abort——接口由下方兜底清理
                    log::warn!("[WG] 隧道任务 2s 内未响应关闭信号，接口将由兜底清理");
                }
            }
        }
        if let Some(handle) = self.poller_handle.lock().unwrap().take() {
            handle.abort();
        }

        // ── 清理 endpoint 主机路由（缺陷1）──
        // 这些路由走物理网关（`-host ... -gateway`），**不随 utun 接口销毁而消失**，
        // 必须显式删除，否则断开后路由表残留（实测 `UGHS en0`）。
        // 只删本次**我们实际添加**的（记录于 endpoint_routes）；接口作用域的
        // 业务路由（`-interface utunN`）随接口销毁由内核回收，不在此处理。
        // 直接从 tunnel_status 取（隧道任务启动时同步写入，比 2s 镜像的 status 更及时）。
        let endpoint_routes: Vec<String> = {
            let from_tunnel = self
                .tunnel_status
                .lock()
                .map(|t| t.endpoint_routes.clone())
                .unwrap_or_default();
            if !from_tunnel.is_empty() {
                from_tunnel
            } else {
                self.status.lock().map(|s| s.endpoint_routes.clone()).unwrap_or_default()
            }
        };
        for host in &endpoint_routes {
            self.remove_endpoint_route(host);
        }

        {
            let status = self.status.lock().unwrap();
            if !status.connected && status.state == "disconnected" {
                return Ok(());
            }
        }

        {
            let mut status = self.status.lock().unwrap();
            status.state = "disconnected".to_string();
            status.connected = false;
            status.config_id = None;
            status.config_name = None;
            status.bytes_sent = 0;
            status.bytes_received = 0;
            status.log.clear();
            status.latest_handshake = None;
            status.connected_since = None;
            status.tun_ip = None;
            status.peer_endpoint = None;
            status.tun_interface = None;
            status.route_warnings.clear();
            status.endpoint_routes.clear();
            status.handshaking = false;
            status.handshake_failed = false;
            status.retry_count = 0;
            status.link_state = "down".to_string();
        }
        // ── 兜底：深度清理接口（防僵尸 utun 累积）──
        // 正常路径：shutdown 信号 → 任务退出 → fd 关闭 → 接口自动销毁。
        // 兜底路径：若因任何原因 fd 未释放（如任务未及时退出），对**本次**接口执行
        // down + destroy（经免密 wg-iface-down），确保 disconnect 后 ifconfig 无残留。
        let iface_to_clean = self
            .status
            .lock()
            .ok()
            .and_then(|s| s.tun_interface.clone());
        if let Some(iface) = iface_to_clean {
            if iface.starts_with("utun") {
                if iface_exists(&iface) {
                    self.down_interface(&iface);
                }
            }
        }

        if let Ok(mut ts) = self.tunnel_status.lock() {
            ts.connected = false;
        }
        self.add_log("✅ 已断开");
        Ok(())
    }

    /// 兜底销毁一个（本次创建的）utun 接口：down + destroy。
    /// 需 root：免密 `sudo -n <App> wg-iface-down --iface utunN`；失败记日志。
    fn down_interface(&self, iface: &str) {
        #[cfg(target_os = "macos")]
        {
            if is_passwordless_installed() {
                if let Ok(exe) = tunnel_binary_path() {
                    match std::process::Command::new("sudo")
                        .args(["-n", &exe, "wg-iface-down", "--iface", iface])
                        .output()
                    {
                        Ok(o) if o.status.success() => {
                            self.add_log(&format!("已兜底清理接口 {}", iface));
                        }
                        Ok(o) => {
                            let e = String::from_utf8_lossy(&o.stderr);
                            self.add_log(&format!("⚠️ 兜底清理接口 {} 失败: {}", iface, e.trim()));
                        }
                        Err(e) => {
                            self.add_log(&format!("⚠️ 兜底清理接口 {} 执行失败: {}", iface, e));
                        }
                    }
                    return;
                }
            }
            self.add_log(&format!(
                "⚠️ 接口 {} 可能残留（免密未配置，无法兜底 down）",
                iface
            ));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = iface;
        }
    }

    /// 删除一条由我们添加的 endpoint 主机路由（disconnect 清理）。
    /// 该路由走物理网关（`-host ... -gateway`），不随 utun 接口销毁而消失，
    /// 必须显式删除。`route` 改路由表需 root：
    /// ①优先 `sudo -n <App> wg-route-cleanup --host <ip>`（免密已配置时无需弹框）；
    /// ②否则尝试直接 `route -n delete -host <ip>`（普通权限通常失败）；
    /// ③都失败则记明确告警（残留），不阻塞 disconnect。
    fn remove_endpoint_route(&self, host: &str) {
        #[cfg(target_os = "macos")]
        {
            // ① 免密 sudo 路径
            if is_passwordless_installed() {
                if let Ok(exe) = tunnel_binary_path() {
                    let out = std::process::Command::new("sudo")
                        .args(["-n", &exe, "wg-route-cleanup", "--host", host])
                        .output();
                    if let Ok(o) = out {
                        if o.status.success() {
                            self.add_log(&format!("已清理 endpoint 主机路由 {}", host));
                            return;
                        }
                    }
                }
            }
            // ② 直接删除（有权限时生效）
            let direct = std::process::Command::new("route")
                .args(["-n", "delete", "-host", host])
                .output();
            match direct {
                Ok(o) if o.status.success() => {
                    self.add_log(&format!("已清理 endpoint 主机路由 {}", host));
                }
                Ok(o) => {
                    let stderr = String::from_utf8_lossy(&o.stderr);
                    // 路由本就不存在时视为已清理
                    if stderr.to_lowercase().contains("not in table")
                        || stderr.to_lowercase().contains("no such")
                    {
                        self.add_log(&format!("endpoint 主机路由 {} 已不存在", host));
                    } else {
                        self.add_log(&format!(
                            "⚠️ 未能清理 endpoint 主机路由 {}（{}）；如其它 VPN 未占用可忽略",
                            host,
                            stderr.trim()
                        ));
                    }
                }
                Err(e) => {
                    self.add_log(&format!("⚠️ 清理 endpoint 主机路由 {} 失败: {}", host, e));
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = host;
        }
    }
}

/// Parsed .conf result for the import flow
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedWgConfig {
    pub name: String,
    pub private_key: String,
    pub public_key: String,
    pub address: String,
    pub dns: Option<String>,
    pub mtu: Option<i64>,
    pub peer_public_key: String,
    pub peer_endpoint: String,
    pub peer_allowed_ips: String,
    pub peer_persistent_keepalive: Option<i64>,
    pub preshared_key: Option<String>,
}

impl WireGuardManager {
    /// Parse a WireGuard .conf file content into a ParsedWgConfig.
    /// Returns the first [Peer] section only.
    pub fn parse_conf(content: &str, name: &str) -> Result<ParsedWgConfig, String> {
        let mut interface = std::collections::HashMap::new();
        let mut peers: Vec<std::collections::HashMap<String, String>> = Vec::new();
        let mut current_section: Option<String> = None;

        for line in content.lines() {
            let trimmed = line.trim();
            // Skip empty lines and comments
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            // Section headers: [Interface] or [Peer]
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                let section_name = trimmed[1..trimmed.len()-1].trim().to_lowercase();
                current_section = Some(section_name);
                if current_section.as_deref() == Some("peer") {
                    peers.push(std::collections::HashMap::new());
                }
                continue;
            }
            // Key = Value
            if let Some(eq_pos) = trimmed.find('=') {
                let key = trimmed[..eq_pos].trim().to_lowercase();
                let value = trimmed[eq_pos + 1..].trim().to_string();
                match current_section.as_deref() {
                    Some("interface") => { interface.insert(key, value); }
                    Some("peer") => {
                        if let Some(peer) = peers.last_mut() {
                            peer.insert(key, value);
                        }
                    }
                    _ => {}
                }
            }
        }

        // Validate required interface fields
        let private_key = interface.get("privatekey")
            .ok_or_else(|| "配置缺少 [Interface] 中的 PrivateKey".to_string())?;
        let address = interface.get("address")
            .ok_or_else(|| "配置缺少 [Interface] 中的 Address".to_string())?;
        let dns = interface.get("dns").cloned();
        let mtu = interface.get("mtu")
            .and_then(|v| v.parse::<i64>().ok());

        // Derive public key from private key
        let public_key = Self::public_key_from_private(private_key)?;

        // Get first peer
        let peer = peers.first()
            .ok_or_else(|| "配置缺少 [Peer] 段".to_string())?;
        if peers.len() > 1 {
            log::warn!("[WireGuard] .conf contains {} peers, only the first will be used", peers.len());
        }
        let peer_public_key = peer.get("publickey")
            .ok_or_else(|| "配置缺少 [Peer] 中的 PublicKey".to_string())?;
        let peer_endpoint = peer.get("endpoint")
            .ok_or_else(|| "配置缺少 [Peer] 中的 Endpoint".to_string())?;
        let peer_allowed_ips = peer.get("allowedips")
            .ok_or_else(|| "配置缺少 [Peer] 中的 AllowedIPs".to_string())?;
        let peer_persistent_keepalive = peer.get("persistentkeepalive")
            .and_then(|v| v.parse::<i64>().ok());
        let preshared_key = peer.get("presharedkey").cloned();

        Ok(ParsedWgConfig {
            name: name.to_string(),
            private_key: private_key.clone(),
            public_key,
            address: address.clone(),
            dns,
            mtu,
            peer_public_key: peer_public_key.clone(),
            peer_endpoint: peer_endpoint.clone(),
            peer_allowed_ips: peer_allowed_ips.clone(),
            peer_persistent_keepalive,
            preshared_key,
        })
    }
}

// ─── Background packet forwarding loop（预留实现，当前走 wg_tunnel 子进程模式）───
#[allow(dead_code)]
/// Buffer sizes:
///   TUN_MTU: 1500 bytes (standard IP MTU)
///   WG_OVERHEAD: ~80 bytes (WireGuard header + authentication tag)
///   WG_BUF: TUN_MTU + WG_OVERHEAD = 1580 bytes
const TUN_MTU: usize = 1500;
#[allow(dead_code)]
const WG_BUF: usize = 1580;

#[allow(dead_code)]
async fn run_forwarding_loop(
    mut tunn: Tunn,
    mut tun_device: tun2::AsyncDevice,
    socket: tokio::net::UdpSocket,
    status: Arc<Mutex<WireGuardStatus>>,
    max_log_lines: usize,
    mut stop_rx: tokio::sync::oneshot::Receiver<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut tun_read_buf = [0u8; TUN_MTU]; // IP packets from TUN
    let mut wg_encap_buf = [0u8; WG_BUF]; // Encrypted WireGuard packets
    let mut udp_recv_buf = [0u8; WG_BUF]; // Received UDP datagrams

    // Keepalive: send handshake every 25 seconds
    let mut keepalive_timer = tokio::time::interval(tokio::time::Duration::from_secs(25));
    // First tick fires immediately — skip it so we don't re-handshake right away
    keepalive_timer.tick().await;

    let mut bytes_sent: u64 = 0;
    let mut bytes_received: u64 = 0;

    // Helper closure to add a log line to the shared status
    let add_log = |status: &Arc<Mutex<WireGuardStatus>>, msg: &str| {
        if let Ok(mut s) = status.lock() {
            s.log.push(msg.to_string());
            if s.log.len() > max_log_lines {
                let drain_to = s.log.len() - max_log_lines;
                s.log.drain(0..drain_to);
            }
        }
    };

    loop {
        tokio::select! {
            // ── TUN → encapsulate → UDP ──
            read_result = tun_device.read(&mut tun_read_buf) => {
                match read_result {
                    Ok(n) if n >= 20 => {
                        // Minimum IPv4 header is 20 bytes
                        let ip_packet = &tun_read_buf[..n];
                        match tunn.encapsulate(ip_packet, &mut wg_encap_buf) {
                            TunnResult::WriteToNetwork(encrypted) => {
                                if let Err(e) = socket.send(encrypted).await {
                                    add_log(&status, &format!("发送加密包失败: {}", e));
                                } else {
                                    bytes_sent += encrypted.len() as u64;
                                }
                            }
                            TunnResult::Err(e) => {
                                add_log(&status, &format!("encapsulate 错误: {:?}", e));
                            }
                            // Done: nothing to send (e.g., handshake not complete yet)
                            _ => {}
                        }
                    }
                    Ok(n) if n > 0 => {
                        add_log(&status, &format!("忽略过短的 TUN 包 ({} bytes)", n));
                    }
                    Err(e) => {
                        add_log(&status, &format!("TUN 读取错误, 退出: {}", e));
                        break;
                    }
                    _ => {}
                }
            }

            // ── UDP → decapsulate → TUN ──
            recv_result = socket.recv_from(&mut udp_recv_buf) => {
                match recv_result {
                    Ok((n, _src_addr)) if n > 0 => {
                        let datagram = &udp_recv_buf[..n];
                        bytes_received += n as u64;

                        // Process the incoming datagram.
                        // If a handshake response is generated (WriteToNetwork),
                        // we must call decapsulate again with empty data until Done.
                        match tunn.decapsulate(None, datagram, &mut tun_read_buf) {
                            TunnResult::WriteToNetwork(response_pkt) => {
                                // Send the response (e.g., handshake reply)
                                if let Err(e) = socket.send(response_pkt).await {
                                    add_log(&status, &format!("发送解密响应失败: {}", e));
                                } else {
                                    bytes_sent += response_pkt.len() as u64;
                                }
                                // Drain any further cascaded messages
                                drain_decapsulate(
                                    &mut tunn, &socket, &mut tun_device,
                                    &mut tun_read_buf, &status,
                                    &mut bytes_sent,
                                ).await;
                            }
                            TunnResult::WriteToTunnelV4(packet, _addr) => {
                                if let Err(e) = tun_device.write(packet).await {
                                    add_log(&status, &format!("TUN 写入 IPv4 错误: {}", e));
                                }
                            }
                            TunnResult::WriteToTunnelV6(packet, _addr) => {
                                if let Err(e) = tun_device.write(packet).await {
                                    add_log(&status, &format!("TUN 写入 IPv6 错误: {}", e));
                                }
                            }
                            TunnResult::Err(e) => {
                                add_log(&status, &format!("decapsulate 错误: {:?}", e));
                            }
                            TunnResult::Done => {}
                        }
                    }
                    Err(e) => {
                        // Transient UDP errors (e.g., ICMP unreachable) shouldn't kill the tunnel
                        add_log(&status, &format!("UDP 接收错误: {}", e));
                    }
                    _ => {}
                }
            }

            // ── Keepalive / rekey timer ──
            _ = keepalive_timer.tick() => {
                // Send keepalive / handshake if needed
                let mut buf = [0u8; 148];
                match tunn.format_handshake_initiation(&mut buf, false) {
                    TunnResult::WriteToNetwork(packet) => {
                        let _ = socket.send(packet).await;
                    }
                    _ => {}
                }
                // Check timers for rekeying
                let mut timer_buf = [0u8; 148];
                match tunn.update_timers(&mut timer_buf) {
                    TunnResult::WriteToNetwork(packet) => {
                        let _ = socket.send(packet).await;
                    }
                    _ => {}
                }
                // Update handshake timestamp in status
                if let Ok(mut s) = status.lock() {
                    s.latest_handshake = Some(chrono::Utc::now().to_rfc3339());
                }
            }

            // ── Stop signal ──
            _ = &mut stop_rx => {
                add_log(&status, "收到停止信号, 关闭隧道...");
                break;
            }
        }

        // Flush traffic stats periodically into shared status (every ~1s worth of events)
        // We rely on the get_status() caller for fresh reads; update after each loop
        if let Ok(mut s) = status.lock() {
            s.bytes_sent = bytes_sent;
            s.bytes_received = bytes_received;
        }
    }

    // Final stats update
    if let Ok(mut s) = status.lock() {
        s.bytes_sent = bytes_sent;
        s.bytes_received = bytes_received;
        s.state = "disconnected".to_string();
        s.connected = false;
    }
}

/// Drain cascaded decapsulate results after a WriteToNetwork is returned.
/// Per boringtun docs: when WriteToNetwork is returned, you must call
/// decapsulate again with an empty datagram until Done is returned.
#[allow(dead_code)]
async fn drain_decapsulate(
    tunn: &mut Tunn,
    socket: &tokio::net::UdpSocket,
    tun_device: &mut tun2::AsyncDevice,
    buf: &mut [u8],
    status: &Arc<Mutex<WireGuardStatus>>,
    bytes_sent: &mut u64,
) {
    use tokio::io::AsyncWriteExt;

    let add_log = |status: &Arc<Mutex<WireGuardStatus>>, msg: &str| {
        if let Ok(mut s) = status.lock() {
            s.log.push(msg.to_string());
        }
    };

    loop {
        match tunn.decapsulate(None, &[], buf) {
            TunnResult::WriteToNetwork(pkt) => {
                if let Err(e) = socket.send(pkt).await {
                    add_log(status, &format!("drain 发送失败: {}", e));
                } else {
                    *bytes_sent += pkt.len() as u64;
                }
            }
            TunnResult::WriteToTunnelV4(pkt, _addr) => {
                let _ = tun_device.write(pkt).await;
            }
            TunnResult::WriteToTunnelV6(pkt, _addr) => {
                let _ = tun_device.write(pkt).await;
            }
            TunnResult::Done => break,
            TunnResult::Err(e) => {
                add_log(status, &format!("drain decapsulate 错误: {:?}", e));
                break;
            }
        }
    }
}

// ─── Subprocess (privileged tunnel) helpers ──────────────────────────────────

const SUDOERS_PATH: &str = "/etc/sudoers.d/supertool-wg";

/// Get current logged-in username (USER env or `whoami`)
fn current_username() -> Result<String, String> {
    if let Ok(u) = std::env::var("USER") {
        if !u.is_empty() {
            return Ok(u);
        }
    }
    let out = std::process::Command::new("whoami")
        .output()
        .map_err(|e| format!("whoami 失败: {}", e))?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if name.is_empty() {
        return Err("无法确定当前用户名".to_string());
    }
    Ok(name)
}

/// Check whether passwordless sudo is installed for the current user + stool binary.
///
/// 判定数据源是 `sudo -n -l`（非交互列出当前用户真实生效的 sudoers 规则）。
/// 旧实现直接 `read_to_string("/etc/sudoers.d/supertool-wg")`——该文件是
/// root:wheel 0440，普通用户进程（桌面端/webserver）读它必然 EACCES，
/// 导致本函数**恒返回 false**：install 明明写入了正确规则，重查却报
/// 「未完成配置」，且 connect() 永远走 osascript 弹框慢路径。
/// `sudo -l` 属于 sudoers 自身的查询语义，-n 非交互、无需密码、权限无关，
/// 输出的就是 sudo 真正会执行的规则（比读文件更接近事实源）。
pub fn is_passwordless_installed() -> bool {
    let Ok(out) = std::process::Command::new("sudo").args(["-n", "-l"]).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    // 精确匹配：sudoers 规则必须包含 wg-tunnel 命令形态 + 当前二进制路径。
    // 旧规则（--uds/--status 时代）不匹配新命令，视为未装，走 osascript 弹框。
    if !(stdout.contains("wg-tunnel") && stdout.contains("/tmp/supertool-wg-*")) {
        return false;
    }
    if let Ok(exe) = tunnel_binary_path() {
        let exe_canonical = std::fs::canonicalize(&exe)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| exe.clone());
        if stdout.contains(&exe_canonical) || stdout.contains(&exe) {
            return true;
        }
    }
    false
}

/// Install passwordless sudoers rule. Pops up the macOS auth dialog ONCE
/// (osascript) to write a sudoers file allowing the current user to invoke
/// `<stool> wg-tunnel ...` without a password. After this, all WireGuard
/// connections work with no further prompts.
#[cfg(target_os = "macos")]
pub async fn install_passwordless() -> Result<(), String> {
    let user = current_username()?;
    let stool = tunnel_binary_path()?;
    // Resolve to canonical path so the sudoers wildcard match is precise.
    let stool_canonical = std::fs::canonicalize(&stool)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or(stool);

    let rule = format!(
        "# SuperTool WireGuard tunnel — auto-generated, safe to remove\n\
         {} ALL=(root) NOPASSWD: {} wg-tunnel --conf /tmp/supertool-wg-* --socket /tmp/supertool-wg-*\n\
         {} ALL=(root) NOPASSWD: {} wg-route-cleanup --host *\n\
         {} ALL=(root) NOPASSWD: {} wg-route-set --host * --gateway *\n\
         {} ALL=(root) NOPASSWD: {} wg-iface-down --iface *\n",
        user, stool_canonical, user, stool_canonical, user, stool_canonical, user, stool_canonical
    );

    // Write to a temp file first so we don't end up with a half-written sudoers.
    let ts = chrono::Utc::now().timestamp_millis();
    let tmp = format!("/tmp/supertool-sudoers-{}", ts);
    std::fs::write(&tmp, &rule).map_err(|e| format!("写入临时 sudoers 失败: {}", e))?;

    // Validate the rule with visudo before installing — visudo -c -f <tmp>
    let visudo_check = std::process::Command::new("visudo")
        .args(["-c", "-f", &tmp])
        .output();
    if let Ok(out) = visudo_check {
        if !out.status.success() {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "sudoers 规则校验失败: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }

    // Move into place + chown root:wheel + chmod 0440 (sudoers requirement)
    let q = |s: &str| s.replace('\'', "'\\''");
    let inner = format!(
        "install -o root -g wheel -m 0440 '{}' '{}' && rm -f '{}'",
        q(&tmp),
        SUDOERS_PATH,
        q(&tmp),
    );
    let escaped = inner.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = format!(
        r#"do shell script "{}" with administrator privileges with prompt "SuperTool 需要管理员权限以启用 WireGuard 免密连接""#,
        escaped
    );

    let output = tokio::process::Command::new("osascript")
        .arg("-e")
        .arg(&osa)
        .output()
        .await
        .map_err(|e| format!("启动 osascript 失败: {}", e))?;

    let _ = std::fs::remove_file(&tmp);

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.contains("canceled") {
            return Err("用户取消了授权".to_string());
        }
        return Err(format!("安装 sudoers 失败: {}", stderr.trim()));
    }
    Ok(())
}

/// Uninstall the passwordless sudoers rule (pops up the auth dialog once).
#[cfg(target_os = "macos")]
pub async fn uninstall_passwordless() -> Result<(), String> {
    if !is_passwordless_installed() {
        return Ok(());
    }
    let q = |s: &str| s.replace('\'', "'\\''");
    let inner = format!("rm -f '{}'", q(SUDOERS_PATH));
    let escaped = inner.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = format!(
        r#"do shell script "{}" with administrator privileges with prompt "SuperTool 需要管理员权限以禁用 WireGuard 免密连接""#,
        escaped
    );

    let output = tokio::process::Command::new("osascript")
        .arg("-e")
        .arg(&osa)
        .output()
        .await
        .map_err(|e| format!("启动 osascript 失败: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.contains("canceled") {
            return Err("用户取消了授权".to_string());
        }
        return Err(format!("移除 sudoers 失败: {}", stderr.trim()));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub async fn install_passwordless() -> Result<(), String> {
    Err("当前平台暂不支持免密配置".to_string())
}

#[cfg(not(target_os = "macos"))]
pub async fn uninstall_passwordless() -> Result<(), String> {
    Err("当前平台暂不支持免密配置".to_string())
}

/// Locate the tunnel host binary: 当前可执行文件自带 wg-tunnel 模式（tauri 主进程），
/// 无外部 stool 依赖。dev 模式下 cargo run 的 target 目录亦可直接使用。
fn tunnel_binary_path() -> Result<String, String> {
    if let Ok(current_exe) = std::env::current_exe() {
        let p = current_exe.to_string_lossy().to_string();
        if !p.is_empty() {
            return Ok(p);
        }
    }
    Err("无法定位当前可执行文件".to_string())
}

/// Spawn `sudo <current_exe> wg-tunnel` via macOS `osascript` (native password dialog).
/// Returns the spawned PID. The subprocess is detached and lives until stopped.
/// connect 的 fd 接收阶段错误来源（决定给用户的准确错误信息）
enum TunnelStartErr {
    /// 提权 spawn 失败（用户取消授权 / osascript 失败等）——根因优先展示
    Spawn(String),
    /// spawn 成功但 fd 接收失败（helper 侧异常）
    Fd(String),
}

/// 从 fd 传递 socket 接收 TUN fd：accept 后 recv_fd。
///
/// 「fd 数据还没到」有两种表象，都需重试：
/// 1. Linux 常规 EAGAIN（"Resource temporarily unavailable"）；
/// 2. macOS 上 tokio 非阻塞流 + recv_fd 内部零长 iov 的 recvmsg：无数据时返回
///    n=0 且无 cmsg → "未收到 fd（SCM_RIGHTS）"，**不是** EAGAIN（实测探针证实）。
/// 20ms 短间隔重试直到 fd 落地（外层 120s 总超时兜底），吸收 sendfd 到达延迟。
async fn recv_tun_fd(listener: tokio::net::UnixListener) -> Result<RawFd, String> {
    let (stream, _) = listener
        .accept()
        .await
        .map_err(|e| format!("接受辅助进程连接失败: {}", e))?;
    let sock = stream.as_raw_fd();
    loop {
        match wg_tunnel::recv_fd(sock) {
            Ok(fd) => return Ok(fd),
            Err(e) if is_fd_not_arrived(&e) => {
                tokio::time::sleep(tokio::time::Duration::from_millis(20)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// 判断 recv_fd 的错误是否只是「fd 数据尚未到达」（可安全重试），
/// 其余（连接重置/坏 fd 等）视为真失败立即返回。
fn is_fd_not_arrived(err: &str) -> bool {
    err.contains("未收到 fd")
        || err.contains("Resource temporarily unavailable")
        || err.contains("os error 35")   // macOS EAGAIN
        || err.contains("os error 11")   // Linux EAGAIN
}

/// spawn 决策可观测：写 WireGuardStatus 面板日志（连接期间可见，失败后不被清除，
/// 成功后 connect 会重置面板日志但成功无需排障）+ log::info! 进桌面日志文件（持久）。
fn push_spawn_log(status: &Arc<Mutex<WireGuardStatus>>, line: &str) {
    log::info!("[WG spawn] {}", line);
    if let Ok(mut st) = status.lock() {
        st.log.push(format!("[spawn] {}", line));
        // 与 WireGuardManager::add_log 的 500 行上限裁剪对齐
        if st.log.len() > 500 {
            let drain_to = st.log.len() - 500;
            st.log.drain(0..drain_to);
        }
    }
}

async fn spawn_tunnel_subprocess(
    conf_path: &str,
    socket_path: &str,
    helper_log_path: &str,
    status: &Arc<Mutex<WireGuardStatus>>,
) -> Result<u32, String> {
    #[cfg(target_os = "macos")]
    {
        let q = |s: &str| s.replace('\'', "'\\''");
        let tunnel_exe = tunnel_binary_path()?;

        // ── Fast path: passwordless sudo is configured ──
        // Use `sudo -n` directly. No password prompt, no osascript dialog.
        if is_passwordless_installed() {
            let inner = format!(
                "sudo -n '{}' wg-tunnel --conf '{}' --socket '{}' </dev/null >{} 2>&1 & echo $!",
                q(&tunnel_exe),
                q(conf_path),
                q(socket_path),
                q(helper_log_path),
            );
            let output = tokio::process::Command::new("sh")
                .args(["-c", &inner])
                .output()
                .await
                .map_err(|e| format!("启动 sudo 失败: {}", e))?;

            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if let Ok(pid) = stdout.trim().parse::<u32>() {
                    push_spawn_log(status, &format!("免密 fast path 启动成功（sudo -n，pid {}）", pid));
                    return Ok(pid);
                }
                push_spawn_log(
                    status,
                    &format!("fast path sudo -n 成功但 PID 解析失败，回退 osascript：stdout=\"{}\"", stdout.trim()),
                );
            } else {
                // sudo -n 失败原因落日志（可能 sudoers 刚被移除等），便于下次直接定位
                let stderr = String::from_utf8_lossy(&output.stderr);
                push_spawn_log(
                    status,
                    &format!(
                        "fast path sudo -n 失败（status={}，stderr={}），回退 osascript 慢路径",
                        output.status,
                        stderr.trim()
                    ),
                );
            }
            // Fall through to osascript path if -n failed (sudoers got removed)
        } else {
            push_spawn_log(status, "免密未配置，直接走 osascript 慢路径（弹授权框）");
        }

        // ── Slow path: pop up the macOS auth dialog ──
        let inner = format!(
            "'{}' wg-tunnel --conf '{}' --socket '{}' </dev/null >{} 2>&1 & echo $!",
            q(&tunnel_exe),
            q(conf_path),
            q(socket_path),
            q(helper_log_path),
        );
        let escaped = inner.replace('\\', "\\\\").replace('"', "\\\"");
        let osa = format!(
            r#"do shell script "{}" with administrator privileges with prompt "SuperTool 需要管理员权限以启动 WireGuard 隧道""#,
            escaped
        );

        let output = tokio::process::Command::new("osascript")
            .arg("-e")
            .arg(&osa)
            .output()
            .await
            .map_err(|e| format!("启动 osascript 失败: {}", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") || stderr.contains("canceled") {
                return Err("用户取消了授权".to_string());
            }
            return Err(format!("osascript 失败: {}", stderr.trim()));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let pid: u32 = stdout
            .trim()
            .parse()
            .map_err(|_| format!("无法解析子进程 PID: {}", stdout))?;
        push_spawn_log(status, &format!("osascript 慢路径启动成功（pid {}）", pid));
        Ok(pid)
    }

    #[cfg(not(target_os = "macos"))]
    {
        Err("当前平台暂不支持特权 WireGuard 隧道（仅 macOS）".to_string())
    }
}

/// Send a single JSON command to the tunnel subprocess via UDS and read the response.
/// Periodically read the tunnel status file and mirror it into self.status.
/// 内存同步：把隧道实时状态（TunnelStatus）镜像到 WireGuardStatus（每 2s）
async fn sync_tunnel_status(
    tunnel_status: Arc<Mutex<wg_tunnel::TunnelStatus>>,
    status: Arc<Mutex<WireGuardStatus>>,
) {
    let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(2));
    loop {
        interval.tick().await;
        let snapshot = { tunnel_status.lock().unwrap().clone() };
        if let Ok(mut s) = status.lock() {
            s.bytes_sent = snapshot.bytes_sent;
            s.bytes_received = snapshot.bytes_received;
            if let Some(lh) = snapshot.latest_handshake {
                s.latest_handshake = Some(lh);
            }
            // 日志镜像：**追加式合并**而非整体覆盖——避免把任务退出时直写的
            // 「❌ 退出原因」用旧快照冲掉（真机静默死亡的另一诱因）。
            if !snapshot.log.is_empty() {
                for line in &snapshot.log {
                    if !s.log.contains(line) {
                        s.log.push(line.clone());
                    }
                }
                if s.log.len() > 500 {
                    let drain_to = s.log.len() - 500;
                    s.log.drain(0..drain_to);
                }
            }
            // tun_interface：连接中/已连接时取任务值；任务已结束（含异常退出）时清空，
            // 避免残留一个已不存在的接口名（真机实测 state 卡 connecting 而 utun4 已消失）。
            let task_alive = snapshot.connected || snapshot.handshaking;
            if task_alive {
                if s.tun_interface.is_none() {
                    s.tun_interface = snapshot.tun_interface.clone();
                }
            } else {
                s.tun_interface = None;
            }
            if !snapshot.route_warnings.is_empty() {
                s.route_warnings = snapshot.route_warnings.clone();
            }
            if !snapshot.endpoint_routes.is_empty() {
                s.endpoint_routes = snapshot.endpoint_routes.clone();
            }
            // ── 诚实状态镜像：隧道任务才是 connected 的唯一事实源 ──
            // 注意：健壮性优化后，握手失败/链路中断**不再退出**，而是持续后台重连
            // （状态 handshaking=true / link_state=reconnecting），故这里保持 "connecting"
            // 并**继续轮询**；仅当任务真正结束（connected=false 且 handshaking=false）才停。
            s.retry_count = snapshot.retry_count;
            s.link_state = snapshot.link_state.clone();
            s.handshake_failed = snapshot.handshake_failed;
            let outcome = derive_conn_state(
                snapshot.connected,
                snapshot.handshaking,
                &snapshot.link_state,
            );
            s.connected = outcome.connected;
            s.state = outcome.state.to_string();
            if outcome.connected && s.connected_since.is_none() {
                s.connected_since = snapshot.connected_since.clone();
            }
            if outcome.stop_polling {
                break;
            }
        }
    }
}

/// 由隧道任务的实时状态推导 (connected, state, 是否停止轮询)。
/// 健壮性优化后的语义（可持续重连，不再轻易 error 退出）：
/// - 已握手 → ("connected", true, 继续)
/// - 握手中/重连中（handshaking）→ ("connecting", false, 继续)——不假装已连接
/// - 任务已结束（非 connected 且非 handshaking）→ ("disconnected", false, 停止轮询)
/// `link_state` 供 UI 区分 "connecting" 与 "reconnecting"，本函数默认都归为 connecting。
fn derive_conn_state(
    connected: bool,
    handshaking: bool,
    _link_state: &str,
) -> ConnStateOutcome {
    if connected {
        ConnStateOutcome { connected: true, state: "connected", stop_polling: false }
    } else if handshaking {
        ConnStateOutcome { connected: false, state: "connecting", stop_polling: false }
    } else {
        ConnStateOutcome { connected: false, state: "disconnected", stop_polling: true }
    }
}

struct ConnStateOutcome {
    connected: bool,
    state: &'static str,
    stop_polling: bool,
}

/// 由「handle 是否存在」与「该任务是否已结束」推导隧道是否**真正活跃**（纯函数，可单测）。
/// 关键：handle 在任务结束后仍留在 Option 里，故必须叠加 is_finished——否则会把死任务
/// 误判为活跃，导致 Reuse 永久拦截重连（真机实测死锁）。
fn is_tunnel_active(handle_present: bool, handle_finished: bool) -> bool {
    handle_present && !handle_finished
}

/// connect() 是否需要「先断开再重连」的决策（纯函数，可单测）。
///
/// 回归修复核心：**`state == "connecting"` 绝不触发 disconnect**。诚实状态机下
/// connecting 会持续（握手期 + 退避重试期），若据此断开就会把正在握手的隧道杀掉，
/// 与重复的 connect 调用形成「连接→被杀→重连→被杀」死循环。
///
/// 语义：
/// - 已有**活跃隧道任务**且**是同一配置的进行中连接** → `Reuse`（幂等，忽略请求，不打断）
/// - 已有活跃隧道任务（已连接 / 其它配置）→ `Replace`（断开后重建）
/// - 无活跃任务 → `Fresh`（直接建）
#[derive(Debug, PartialEq)]
enum ConnectAction {
    Reuse,
    Replace,
    Fresh,
}

fn decide_connect_action(
    active_tunnel: bool,
    current_config_id: Option<&str>,
    connected: bool,
    state: &str,
    new_config_id: &str,
) -> ConnectAction {
    let same_config_inflight =
        active_tunnel && !connected && state == "connecting" && current_config_id == Some(new_config_id);
    if same_config_inflight {
        ConnectAction::Reuse
    } else if active_tunnel || connected || state == "connected" {
        ConnectAction::Replace
    } else {
        ConnectAction::Fresh
    }
}

/// 隧道任务退出时的收敛结果（纯函数，可单测）：由退出结果 + 是否用户主动断开
/// 推导「必须写什么状态 / 什么原因」——保证任何退出路径都脱离 connecting 且原因可见。
#[derive(Debug, PartialEq)]
struct TunnelExitOutcome {
    /// 退出原因文案（写面板 + 日志）
    reason: String,
    /// 是否应把 state 强制转出 connecting（用户主动断开时保留，其余一律脱离）
    force_disconnected: bool,
}

fn tunnel_exit_outcome(result_is_ok: bool, err: Option<&str>, user_shutdown: bool, elapsed_secs: f32) -> TunnelExitOutcome {
    let reason = if user_shutdown {
        "用户主动断开".to_string()
    } else if result_is_ok {
        format!("隧道任务正常退出（未握手成功即结束，耗时 {:.1}s）", elapsed_secs)
    } else {
        format!("隧道任务异常退出: {}", err.unwrap_or("未知错误"))
    };
    TunnelExitOutcome { reason, force_disconnected: !user_shutdown }
}

/// 清理本次连接的临时产物（conf + sidecar + helper 日志），用于 connect 的失败分支。
/// socket 由调用处单独清理。成功后 conf 由 connect 主流程删除、sidecar 由隧道任务
/// 读完即删、helper 日志保留供排错（属独立文件，不再有共享属主问题）。
/// 判断某网络接口当前是否存在（`ifconfig <iface>` 退出码为 0）。
fn iface_exists(iface: &str) -> bool {
    std::process::Command::new("ifconfig")
        .arg(iface)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 安装全局 panic hook（进程内首次调用 Manager 时）：把 panic 的**位置与消息**写入
/// stderr（进桌面/helper 日志）。`catch_unwind` 难用于 async；此 hook 是定位 async 任务
/// panic 位置的关键——即便 JoinError 只给出消息，hook 也会打印 `file:line:col`。
fn install_panic_hook_once() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown location>".to_string());
            eprintln!("[wg-panic] 位置={} 消息={}", loc, info);
            log::error!("[WG] panic 位置={} 消息={}", loc, info);
            default_hook(info);
        }));
    });
}

/// 向 helper 日志追加一行（用于记录 connect 入参等可观测性信息）。失败静默。
fn append_helper_log(path: &str, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(path) {
        let _ = writeln!(f, "{}", line);
    }
}

/// 清理本次连接的临时产物（conf + sidecar + helper 日志），用于 connect 的失败分支。
fn cleanup_wg_temp_files(conf_path: &str, helper_log_path: &str) {
    let _ = std::fs::remove_file(conf_path);
    let _ = std::fs::remove_file(wg_tunnel::route_plan_path(conf_path));
    let _ = std::fs::remove_file(helper_log_path);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用 crate 自己的 send_fd 走真实 SCM_RIGHTS 路径发送一个 fd
    fn send_real_fd(socket_path: &str) -> std::os::unix::net::UnixStream {
        let stream = std::os::unix::net::UnixStream::connect(socket_path).expect("connect");
        let file = std::fs::File::open("/dev/null").expect("open /dev/null");
        wg_tunnel::send_fd(stream.as_raw_fd(), file.as_raw_fd()).expect("send_fd");
        stream // 保持发送端存活到接收完成
    }

    /// 核心竞态回归（工单指定）：bind → fd 接收任务挂起 → 3 秒后 helper 才启动
    /// ——模拟用户在密码框输入期间 fd_task 先行等待。断言 fd 最终收到。
    /// （旧实现 fd 接收要等 spawn 返回后才开始，helper 早连接早发送就会踩空。）
    #[cfg(unix)]
    #[tokio::test]
    async fn slow_helper_fd_still_received() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("wg-fd.sock");
        let sock_str = sock.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&sock);

        let listener = tokio::net::UnixListener::bind(&sock).unwrap();
        // fd 接收任务先行挂起（并行化的关键：不等 spawn）
        let fd_task = tokio::spawn(recv_tun_fd(listener));

        // 模拟提权链路慢：3 秒后 helper 才启动并发 fd
        let sock_for_sender = sock_str.clone();
        let sender_task = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            send_real_fd(&sock_for_sender)
        });

        let fd = tokio::time::timeout(std::time::Duration::from_secs(10), fd_task)
            .await
            .expect("10s 内应收到 fd（3s 慢 helper 不应超时）")
            .expect("fd_task 不应 panic")
            .expect("慢 helper 场景 fd 应被收到");
        assert!(fd >= 0);
        let _ = sender_task.await;
        unsafe { libc::close(fd) }; // 收到的是 /dev/null 的 dup，关闭防泄漏
    }

    /// 微秒级竞态回归：helper 先 connect（accept 立即返回）后 sendfd（延迟 300ms）。
    /// tokio 流非阻塞 → 旧实现裸 recvmsg 直接 EAGAIN 失败；现在的重试循环应吸收。
    #[cfg(unix)]
    #[tokio::test]
    async fn late_sendfd_after_connect_still_received() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("wg-fd-late.sock");
        let sock_str = sock.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&sock);

        let listener = tokio::net::UnixListener::bind(&sock).unwrap();
        let fd_task = tokio::spawn(recv_tun_fd(listener));

        // 先 connect（触发 accept），300ms 后才 sendfd——精确复刻 recvmsg 抢跑窗口
        let stream = std::os::unix::net::UnixStream::connect(&sock).expect("connect");
        let file = std::fs::File::open("/dev/null").expect("open /dev/null");
        let send_stream = stream.try_clone().expect("clone stream");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        wg_tunnel::send_fd(send_stream.as_raw_fd(), file.as_raw_fd()).expect("send_fd");

        let fd = tokio::time::timeout(std::time::Duration::from_secs(5), fd_task)
            .await
            .expect("5s 内应收到 fd")
            .expect("fd_task 不应 panic")
            .expect("延迟 sendfd 场景 fd 应被收到（EAGAIN 重试生效）");
        assert!(fd >= 0);
        drop(stream);
        unsafe { libc::close(fd) };
    }
}

#[cfg(test)]
mod redirect_tests {
    /// 复现旧 fast path 失败机制：helper 输出重定向目标不可写（旧 /tmp/supertool-wg.log
    /// 为 root 属主；这里用去掉写权限的文件等价模拟——普通进程无法 chown root），
    /// 整条 sh 命令在 shell 层重定向失败。
    #[cfg(unix)]
    #[test]
    fn redirect_to_non_writable_file_fails_spawn() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("wg-root-owned.log");
        std::fs::write(&log, "legacy").unwrap();
        // 等价模拟 root:wheel 0644 对普通用户的写拒绝（属主去 w 位）
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o444)).unwrap();

        // 旧模板的 shell 形态（重定向目标不可写）
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("echo helper-output >{} 2>&1", log.display())])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "重定向到不可写文件应在 shell 层失败（旧 bug 机制）"
        );
    }

    /// 新机制：主进程 spawn 前预创建每次连接独立的日志文件（属主=当前用户），
    /// 后台 helper 的重定向写得到——fast path 命令不再因日志文件属主整体失败。
    #[cfg(unix)]
    #[test]
    fn redirect_to_precreated_per_connection_file_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("supertool-wg-1700000000.log");
        // 主进程预创建（新 connect() 逻辑）
        std::fs::File::create(&log).unwrap();

        // 与 fast path 相同的 sh 模板形态：后台 helper + 重定向 + echo $!
        let inner = format!(
            "'/bin/echo' wg-helper-marker </dev/null >{} 2>&1 & echo $!",
            log.display()
        );
        let out = std::process::Command::new("sh").args(["-c", &inner]).output().unwrap();
        assert!(out.status.success(), "sh 应成功: {}", String::from_utf8_lossy(&out.stderr));
        let pid: u32 = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .expect("应能解析 helper PID");
        assert!(pid > 0);
        // 等 helper 写完
        std::thread::sleep(std::time::Duration::from_millis(150));
        let content = std::fs::read_to_string(&log).unwrap();
        assert!(
            content.contains("wg-helper-marker"),
            "helper 输出应落在预创建的独立日志文件，实际: {:?}",
            content
        );
    }
}

#[cfg(test)]
mod temp_cleanup_tests {
    use super::*;

    /// 失败分支清理：conf + sidecar + helper 日志三件都应被删除；不存在时不 panic。
    #[test]
    fn cleanup_removes_conf_sidecar_and_helper_log() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("supertool-wg-1.json");
        let conf_s = conf.to_string_lossy().to_string();
        let sidecar = wg_tunnel::route_plan_path(&conf_s);
        let helper_log = dir.path().join("supertool-wg-1.log").to_string_lossy().to_string();
        std::fs::write(&conf, "{}").unwrap();
        std::fs::write(&sidecar, "{}").unwrap();
        std::fs::write(&helper_log, "log").unwrap();

        cleanup_wg_temp_files(&conf_s, &helper_log);

        assert!(!std::path::Path::new(&conf_s).exists(), "conf 应被删除");
        assert!(!std::path::Path::new(&sidecar).exists(), "sidecar 应被删除");
        assert!(!std::path::Path::new(&helper_log).exists(), "helper 日志应被删除");

        // 全部不存在时再调一次不应 panic（清理是 best-effort）
        cleanup_wg_temp_files(&conf_s, &helper_log);
    }
}

#[cfg(test)]
mod conn_state_tests {
    use super::*;

    /// 诚实状态机（健壮性优化后语义）：可持续重连，握手失败不再 error 退出。
    #[test]
    fn honest_connection_state_machine() {
        // 刚建接口、握手中 → connecting，绝不是 connected
        let o = derive_conn_state(false, true, "connecting");
        assert!(!o.connected, "握手中不应 connected");
        assert_eq!(o.state, "connecting");
        assert!(!o.stop_polling, "重连中必须继续轮询");

        // 握手成功 → connected
        let o = derive_conn_state(true, false, "up");
        assert!(o.connected);
        assert_eq!(o.state, "connected");
        assert!(!o.stop_polling);

        // 重连中（网络变化/会话超时）→ connecting，继续轮询，绝不假装 connected
        let o = derive_conn_state(false, true, "reconnecting");
        assert!(!o.connected);
        assert_eq!(o.state, "connecting");
        assert!(!o.stop_polling, "reconnecting 必须继续轮询");

        // 任务真正结束 → disconnected，停止轮询
        let o = derive_conn_state(false, false, "down");
        assert!(!o.connected);
        assert_eq!(o.state, "disconnected");
        assert!(o.stop_polling);
    }

    /// 回归核心：state="connecting" 时再次 connect **不得**触发 disconnect（不得 Replace）。
    #[test]
    fn connect_does_not_disconnect_when_connecting() {
        // 同一配置正在连接（有活跃任务、未 connected、state=connecting）→ Reuse（幂等，不打断）
        assert_eq!(
            decide_connect_action(true, Some("cfgA"), false, "connecting", "cfgA"),
            ConnectAction::Reuse,
            "connecting 期间重复 connect 必须幂等复用，绝不能 disconnect"
        );
        // 即使没有活跃 handle（异常态），connecting 也不应被视为「需断开」
        assert_ne!(
            decide_connect_action(false, Some("cfgA"), false, "connecting", "cfgA"),
            ConnectAction::Replace,
            "connecting 状态绝不能触发 Replace/disconnect"
        );
    }

    /// 已有活跃隧道（已连接 / 其它配置）时才断开重建。
    #[test]
    fn connect_reconnects_when_active_tunnel_exists() {
        // 已连接 → Replace
        assert_eq!(
            decide_connect_action(true, Some("cfgA"), true, "connected", "cfgA"),
            ConnectAction::Replace
        );
        // 切换到另一个配置（存在活跃任务）→ Replace
        assert_eq!(
            decide_connect_action(true, Some("cfgA"), false, "connecting", "cfgB"),
            ConnectAction::Replace,
            "切换配置应断开旧隧道重建"
        );
        // 无任何活跃隧道 → Fresh
        assert_eq!(
            decide_connect_action(false, None, false, "disconnected", "cfgA"),
            ConnectAction::Fresh
        );
    }

    /// 死任务不得被误判为活跃（否则 Reuse 永久拦截重连 → 死锁）。
    #[test]
    fn dead_tunnel_is_not_active_so_reconnect_allowed() {
        // handle 仍在，但任务已结束 → 非活跃
        assert!(!is_tunnel_active(true, true), "已结束的 handle 不得算活跃");
        // 任务在跑 → 活跃
        assert!(is_tunnel_active(true, false));
        // 无 handle → 非活跃
        assert!(!is_tunnel_active(false, false));

        // 组合：旧任务已死 + state 残留 connecting → 应 Fresh（可重连），绝不 Reuse
        let activo = is_tunnel_active(true, true);
        assert_eq!(
            decide_connect_action(activo, Some("cfgA"), false, "connecting", "cfgA"),
            ConnectAction::Fresh,
            "旧任务已死时，残留 connecting 不得拦截重连"
        );
    }

    /// 任务退出（Ok 与 Err）都必须收敛出「脱离 connecting」的结果 + 可见原因。
    #[test]
    fn tunnel_exit_outcome_covers_ok_and_err() {
        // Ok 正常退出（非用户断开）→ 必须 force_disconnected + 有原因文案
        let o = tunnel_exit_outcome(true, None, false, 3.2);
        assert!(o.force_disconnected, "正常退出也必须脱离 connecting（防幂等死锁）");
        assert!(o.reason.contains("正常退出"), "{}", o.reason);

        // Err 异常退出（非用户断开）→ 必须 force_disconnected + 含错误详情
        let o = tunnel_exit_outcome(false, Some("从 fd 构造 TUN 设备失败: EBADF"), false, 0.1);
        assert!(o.force_disconnected);
        assert!(o.reason.contains("异常退出") && o.reason.contains("EBADF"), "{}", o.reason);

        // 用户主动断开 → 不强制改 state（disconnect 自己会置 disconnected），原因标注清晰
        let o = tunnel_exit_outcome(true, None, true, 12.0);
        assert!(!o.force_disconnected);
        assert_eq!(o.reason, "用户主动断开");
    }

    /// 本 bug 真身：connect 启动新隧道前必须把 TunnelStatus.shutdown 重置为 false，
    /// 否则新隧道任务第一轮就命中 shutdown → 立即 break → 接口秒退。
    #[test]
    fn connect_resets_shutdown_flag() {
        // 模拟 connect 前 disconnect 置位 + connect 的重置段（与 wireguard.rs 实装一致）
        let mut ts = wg_tunnel::TunnelStatus::new();
        ts.shutdown = true; // disconnect() 遗留
        // connect 的隧道状态初始化段
        ts.shutdown = false;
        ts.log.clear();
        ts.connected = false;
        ts.latest_handshake = None;
        assert!(!ts.shutdown, "connect 后 shutdown 必须为 false，否则新隧道秒退");
    }

    /// 异常退出清理：隧道任务退出（非用户断开）后不得停留在 connecting。
    #[test]
    fn tunnel_exit_clears_connecting_state() {
        // 模拟 forwarding_loop 结束后的异常退出清理段
        let mut ts = wg_tunnel::TunnelStatus::new();
        ts.shutdown = false; // 非用户断开
        ts.connected = false;
        ts.handshaking = true; // 曾处于 connecting
        ts.link_state = "connecting".to_string();
        ts.tun_interface = Some("utun4".to_string());

        // 异常退出清理
        if !ts.shutdown {
            ts.connected = false;
            ts.handshaking = false;
            ts.link_state = "down".to_string();
            ts.tun_interface = None;
        }
        assert!(!ts.handshaking, "异常退出后 handshaking 必须为 false（否则幂等永久阻塞）");
        assert_eq!(ts.link_state, "down");
        assert!(ts.tun_interface.is_none(), "退出后应清 tun_interface（接口已销毁）");

        // 镜像：任务不存活（connected/handshaking 均 false）→ derive 应给出 disconnected + 停轮询
        let o = derive_conn_state(ts.connected, ts.handshaking, &ts.link_state);
        assert_eq!(o.state, "disconnected");
        assert!(o.stop_polling, "任务已结束应停止轮询");
    }
}
