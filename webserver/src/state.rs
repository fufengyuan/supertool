use std::sync::Arc;
use std::time::Duration;
use supertool_core::logic::wireguard::WireGuardManager;
use supertool_core::CoreService;

use crate::events::EventBus;
use crate::ratelimit::RateLimiter;

/// 全局应用状态，跨请求共享
pub struct AppState {
    pub core: CoreService,
    pub data_dir: std::path::PathBuf,
    pub jwt_secret: String,
    /// Web 端事件广播（镜像桌面端 Tauri emit）
    pub events: EventBus,
    /// VPN 管理器（与桌面端 tauri State 等价，wireguard_* connect/disconnect/status 用）
    pub wg: WireGuardManager,
    /// 登录失败限流（按 IP 与 IP+用户名 双 key，5 分钟窗口）
    pub login_limiter: RateLimiter,
    /// 注册限流（按 IP，5 分钟窗口）
    pub register_limiter: RateLimiter,
}

impl AppState {
    pub fn new(
        core: CoreService,
        data_dir: std::path::PathBuf,
        jwt_secret: String,
    ) -> Arc<Self> {
        Arc::new(Self {
            core,
            data_dir,
            jwt_secret,
            events: EventBus::new(),
            wg: WireGuardManager::new(),
            // 登录：同 IP 或 同 IP+用户名 5 分钟内最多 10 次失败
            login_limiter: RateLimiter::new(Duration::from_secs(300), 10),
            // 注册：同 IP 5 分钟内最多 5 次
            register_limiter: RateLimiter::new(Duration::from_secs(300), 5),
        })
    }
}
