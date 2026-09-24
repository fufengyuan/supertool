//! 桌面端内置 Web 服务
//!
//! 启动桌面端时顺带起一个局域网 Web 服务（0.0.0.0，端口优先 14200），使：
//! 1. 桌面端 + Web 端共用同一份数据（同一 CoreService / 同一 SQLite）；
//! 2. 桌面端也能作为 Web 客户端接入多用户 IM（登录本机服务拿 JWT → 调 im_* → WS 定向推送）；
//! 3. 手机/其他电脑连 http://<本机IP>:14200 —— 与桌面端同一个 IM 网络（关键：一台机器
//!    只跑一个服务实例，避免"桌面库/部署库"两个 IM 宇宙分裂导致互不见在线）。

use std::net::{TcpListener, SocketAddr};
use std::sync::Arc;

use supertool_core::logic::CoreService;

/// 内置 Web 服务端口优先级：14200（与独立部署地址一致，手机端无需改习惯）→ 14999 → +1 探测
const PRIMARY_PORT: u16 = 14200;
const FALLBACK_PORT_START: u16 = 14999;
const MAX_PORT_PROBE: u16 = 8;

/// 候选绑定地址：0.0.0.0（局域网可访问，手机/其他电脑可连）
const BIND_HOST: &str = "0.0.0.0";

/// 启动内置 Web 服务（阻塞直到服务退出；通常由 tauri async_runtime::spawn 包裹）
pub async fn start_embedded_web(core: CoreService, data_dir: std::path::PathBuf) -> Result<(), String> {
    use supertool_webserver::{auth, ownership, state::AppState, build_router};

    // 建表：users + ownership（IM 表在 CoreService::new 的 init_db 里已建）
    // 启动阶段日志：服务曾出现过「端口 LISTEN 但全路径挂起」的故障，分区打点可让下次
    // 一眼看出卡在哪一步（建表 / 构造 state / 绑定 / 转换 / 进入 accept）。
    log::info!("[EmbeddedWeb] 启动: 初始化 ownership 表（web_users 由 core::init_db 自动建）");
    {
        let db = core
            .db()
            .lock()
            .map_err(|e| format!("数据库锁失败: {}", e))?;
        // 注：`web_users` 表由 `core::db::init_db` 建（建表权已归位到 core），
        // 此处不再重复建表。
        ownership::init_ownership_table(&db.conn())
            .map_err(|e| format!("init ownership 表失败: {}", e))?;

        // 首启引导：库中无任何账号 → 建 admin，随机密码写日志。
        // **不走 HTTP 注册端点**（该端点已删除，公网无法自助开户）。
        match auth::bootstrap_admin(&db.conn()) {
            Ok(Some(password)) => {
                log::warn!(
                    "[EmbeddedWeb] 已自动创建管理员账号 admin，初始密码: {} （请登录后尽快在「设置 → 账号管理」修改）",
                    password
                );
            }
            Ok(None) => log::info!("[EmbeddedWeb] 已存在账号，跳过首启引导"),
            Err(e) => log::error!("[EmbeddedWeb] 首启创建 admin 失败: {}", e),
        }

        // 桌面端 IM 本地身份：幂等保证 desktop 账号存在（前端只 login，不再走 HTTP 注册）。
        if let Err(e) = auth::ensure_user_internal(
            &db.conn(),
            auth::DESKTOP_USERNAME,
            auth::DESKTOP_PASSWORD,
            None,
        ) {
            log::error!("[EmbeddedWeb] 保证 desktop 账号存在失败: {}", e);
        }
    }

    // JWT secret：优先环境变量，否则从数据目录 .web_secret 读/写固定值（保证桌面前端 token 校验一致）
    let secret = match std::env::var("SUPERTOOL_JWT_SECRET") {
        Ok(v) if !v.is_empty() => v,
        _ => {
            let secret_path = data_dir.join(".web_secret");
            if let Ok(s) = std::fs::read_to_string(&secret_path) {
                let s = s.trim().to_string();
                if !s.is_empty() {
                    s
                } else {
                    generate_secret(&secret_path)
                }
            } else {
                generate_secret(&secret_path)
            }
        }
    };

    let state = AppState::with_remote(core, data_dir, secret, true, 0);
    log::info!("[EmbeddedWeb] 启动: AppState 构造完成（含远程访问）");

    // 端口候选：14200 优先（与独立部署地址一致），失败退 14999..+8
    let mut ports = vec![PRIMARY_PORT];
    for i in 0..MAX_PORT_PROBE {
        ports.push(FALLBACK_PORT_START + i);
    }

    let mut last_err = String::new();
    for port in ports {
        let addr: SocketAddr = format!("{}:{}", BIND_HOST, port)
            .parse()
            .map_err(|e| format!("地址解析失败: {}", e))?;
        match TcpListener::bind(addr) {
            Ok(listener) => {
                log::info!("[EmbeddedWeb] 内置 Web 服务启动: http://{} （局域网可访问，手机连 http://<本机IP>:{}）", addr, port);
                // 关键：把**真实监听端口**回填进 state。
                // 构造 state 时端口未知（填 0），若不回填，隧道会去转发 `http://127.0.0.1:0`
                // 导致 cloudflared 起不来、`tunnel.state` 永远停在 `off`。
                // 必须就地写（&self + 原子量）：build_router 已克隆出 State，重建 Arc 无效。
                state.set_remote_port(port);
                // 远程访问：注入本端口（隧道转发目标）与局域网基址（二维码可用地址）
                if let Some(remote) = state.remote.clone() {
                    let lan = lan_bases_for_port(port);
                    if !lan.is_empty() {
                        log::info!("[EmbeddedWeb] 远程访问已启用：{} 个局域网地址可配对", lan.len());
                    }
                    remote.set_lan_bases(lan);
                }
                let app = build_router(Arc::clone(&state));
                // 关键：`std::net::TcpListener::bind` 产出的是**阻塞**套接字，必须先切
                // 非阻塞再交给 tokio，否则把阻塞套接字注册进 tokio I/O 驱动：
                //   - dev 下 `from_std` 的 debug_assert 直接 panic；
                //   - release 下 debug_assert 被编译掉，**不报错但静默失效** —— accept
                //     循环挂上了，accept 出的连接却永不被 poll，端口只 LISTEN 不响应，
                //     所有路径（含静态资源）全部挂起（tokio#7172）。
                // 二者都致命，故此处显式切非阻塞。
                listener
                    .set_nonblocking(true)
                    .map_err(|e| format!("TcpListener 设置非阻塞失败: {}", e))?;
                let listener = tokio::net::TcpListener::from_std(listener)
                    .map_err(|e| format!("TcpListener 转换失败: {}", e))?;
                log::info!("[EmbeddedWeb] 启动: 套接字已注册，进入 accept 循环");
                let serve_result = axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .await;
                log::info!("[EmbeddedWeb] axum::serve 已退出");
                // 服务结束（应用退出）：清理 cloudflared 子进程，防孤儿
                if let Some(remote) = state.remote.clone() {
                    remote.shutdown();
                }
                serve_result.map_err(|e| format!("Web 服务运行失败: {}", e))?;
                return Ok(());
            }
            Err(e) => {
                last_err = format!("端口 {} 绑定失败: {}", port, e);
                log::warn!("[EmbeddedWeb] {}", last_err);
            }
        }
    }
    Err(format!("内置 Web 服务端口全部被占用: {}", last_err))
}

/// 枚举可构造二维码的局域网基址（IP 字面量, base_url）。
///
/// 只做标准库 UDP connect 探测默认出口地址，**不修改任何网络配置**。
///
/// ⚠️ **必须过滤 VPN 隧道网段**：本探测拿的是「默认路由的出口 IP」，当 OpenVPN /
/// WireGuard 等 VPN 处于连接态时，默认路由走 VPN → 探测到的是**隧道内网地址**
/// （如 OpenVPN 的 `10.8.0.x`）。该地址只在 VPN 内部有意义：
/// - 手机若不在同一 VPN 内，**扫码后根本连不上**；
/// - 且它会**抢占二维码基址**（`lan_bases` 只有这一条时），把正确的局域网 IP 挤掉。
///
/// 因此这里排除三类地址：
/// 1. 回环（`127/8`、`::1`）
/// 2. **VPN 隧道常用网段**（OpenVPN `10.8.0.0/24`、WireGuard 常见 `10.0.0.0/8`
///    之外的私有段按接口名不可得，故以**已知 VPN 网段白名单式排除** + 链路本地）
/// 3. 链路本地（`169.254.0.0/16`、`fe80::/10`）—— 不可路由
///
/// 若过滤后为空，调用方应提示"需开启隧道"或检查网络，而不是铸造不可用二维码。
fn lan_bases_for_port(port: u16) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(local) = socket.local_addr() {
                let ip = local.ip();
                if is_pairing_reachable_ip(&ip) {
                    out.push((ip.to_string(), format!("http://{}:{}", ip, port)));
                }
            }
        }
    }
    out
}

/// 判定某 IP 是否可作为**配对二维码基址**（手机需能从局域网直达）。
///
/// 排除：回环、链路本地、VPN 隧道常用网段（详见 `lan_bases_for_port` 注释）。
fn is_pairing_reachable_ip(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            // 回环 127/8
            if v4.is_loopback() {
                return false;
            }
            // 链路本地 169.254/16（不可路由）
            if v4.is_link_local() {
                return false;
            }
            // VPN 隧道常用网段：OpenVPN 默认 10.8.0.0/24
            // （OpenVPN 的 server/client 默认拓扑就是 10.8.0.0/24，实测本机出口即为
            //  10.8.0.19，会被 UDP 探测误判为「局域网 IP」）
            if o[0] == 10 && o[1] == 8 && o[2] == 0 {
                return false;
            }
            // WG 常用 10.0.0.0/24 / 10.6.0.0/24 / 172.16.0.0/24 等
            // 这里保守排除「10.0.0.x」与「172.16.0.x」（本项目的 WG 默认段）
            if o[0] == 10 && o[1] == 0 && o[2] == 0 {
                return false;
            }
            if o[0] == 172 && o[1] == 16 && o[2] == 0 {
                return false;
            }
            true
        }
        std::net::IpAddr::V6(v6) => {
            // 回环 / 链路本地 / 唯一本地地址（ULA, fc00::/7）均不作为配对基址
            !v6.is_loopback() && !v6.is_unicast_link_local()
        }
    }
}

/// 生成并持久化一个随机 JWT secret（32 字节 hex）
fn generate_secret(path: &std::path::Path) -> String {
    use rand::RngCore;
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    let secret = buf.iter().map(|b| format!("{:02x}", b)).collect::<String>();
    let _ = std::fs::write(path, &secret);
    secret
}

#[cfg(test)]
mod pairing_ip_tests {
    //! 配对基址 IP 过滤：VPN 隧道地址绝不能被当成「局域网地址」写进二维码。
    //!
    //! 背景：`lan_bases_for_port` 用 UDP connect 探测**默认路由的出口 IP**，
    //! VPN 连接态下拿到的是隧道内网地址（实测 OpenVPN 为 `10.8.0.19`）。
    //! 该地址手机连不上，且会抢占二维码基址 —— 老板实测踩过。

    use super::is_pairing_reachable_ip;
    use std::net::IpAddr;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn vpn_tunnel_addresses_are_excluded() {
        // OpenVPN 默认段（实测踩坑地址）
        assert!(!is_pairing_reachable_ip(&ip("10.8.0.19")), "OpenVPN 隧道地址必须排除");
        assert!(!is_pairing_reachable_ip(&ip("10.8.0.1")));
        // 本项目 WG 默认段
        assert!(!is_pairing_reachable_ip(&ip("10.0.0.1")));
        assert!(!is_pairing_reachable_ip(&ip("172.16.0.1")));
    }

    #[test]
    fn loopback_and_link_local_are_excluded() {
        assert!(!is_pairing_reachable_ip(&ip("127.0.0.1")));
        assert!(!is_pairing_reachable_ip(&ip("127.0.0.53")));
        assert!(!is_pairing_reachable_ip(&ip("169.254.1.1")), "链路本地不可路由");
        assert!(!is_pairing_reachable_ip(&ip("::1")));
        assert!(!is_pairing_reachable_ip(&ip("fe80::1")), "IPv6 链路本地不可路由");
    }

    #[test]
    fn real_lan_addresses_pass() {
        // 真实家庭/办公局域网地址（老板本机就是 192.168.1.69）
        assert!(is_pairing_reachable_ip(&ip("192.168.1.69")));
        assert!(is_pairing_reachable_ip(&ip("192.168.0.100")));
        assert!(is_pairing_reachable_ip(&ip("10.1.2.3")), "非 VPN 段的 10.x 应放行");
        assert!(is_pairing_reachable_ip(&ip("172.20.1.5")), "非 VPN 段的 172.x 应放行");
    }
}
