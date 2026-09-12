//! 桌面端内置 Web 服务
//!
//! 启动桌面端时顺带起一个本机 Web 服务（127.0.0.1:14999），使：
//! 1. 桌面端 + Web 端共用同一份数据（同一 CoreService / 同一 SQLite）；
//! 2. 桌面端也能作为 Web 客户端接入多用户 IM（登录本机服务拿 JWT → 调 im_* → WS 定向推送）。
//! 端口仅绑 127.0.0.1（本机），不对外暴露，安全。

use std::net::{TcpListener, SocketAddr};

use supertool_core::logic::CoreService;

/// 内置 Web 服务起始端口（被占用时自动 +1 探测，最多试 8 个）
const EMBEDDED_PORT_START: u16 = 14999;
const MAX_PORT_PROBE: u16 = 8;

/// 启动内置 Web 服务（阻塞直到服务退出；通常由 tauri async_runtime::spawn 包裹）
pub async fn start_embedded_web(core: CoreService, data_dir: std::path::PathBuf) -> Result<(), String> {
    use supertool_webserver::{auth, ownership, state::AppState, build_router};

    // 建表：users + ownership（IM 表在 CoreService::new 的 init_db 里已建）
    {
        let db = core
            .db()
            .lock()
            .map_err(|e| format!("数据库锁失败: {}", e))?;
        auth::init_users_table(&db.conn()).map_err(|e| format!("init users 表失败: {}", e))?;
        ownership::init_ownership_table(&db.conn())
            .map_err(|e| format!("init ownership 表失败: {}", e))?;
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

    let state = AppState::new(core, data_dir, secret);

    // 探测空端口并绑定（127.0.0.1 仅本机）
    let mut last_err = String::new();
    for port in EMBEDDED_PORT_START..(EMBEDDED_PORT_START + MAX_PORT_PROBE) {
        let addr: SocketAddr = format!("127.0.0.1:{}", port)
            .parse()
            .map_err(|e| format!("地址解析失败: {}", e))?;
        match TcpListener::bind(addr) {
            Ok(listener) => {
                log::info!("[EmbeddedWeb] 内置 Web 服务启动: http://{}", addr);
                let app = build_router(state);
                let listener = tokio::net::TcpListener::from_std(listener)
                    .map_err(|e| format!("TcpListener 转换失败: {}", e))?;
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .await
                .map_err(|e| format!("Web 服务运行失败: {}", e))?;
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

/// 生成并持久化一个随机 JWT secret（32 字节 hex）
fn generate_secret(path: &std::path::Path) -> String {
    use rand::RngCore;
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    let secret = buf.iter().map(|b| format!("{:02x}", b)).collect::<String>();
    let _ = std::fs::write(path, &secret);
    secret
}
