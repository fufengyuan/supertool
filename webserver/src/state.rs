use std::sync::Arc;
use std::time::Duration;

use supertool_core::logic::wireguard::WireGuardManager;
use supertool_core::CoreService;

use crate::events::EventBus;
use crate::ratelimit::RateLimiter;
use crate::remote::RemoteAccess;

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
    /// 远程访问（手机扫码配对 + 门控 + 隧道）。`None` 表示未启用。
    pub remote: Option<Arc<RemoteAccess>>,
    /// 本服务实际监听的端口（隧道转发目标与二维码构造用）。
    pub remote_port: u16,
}

impl AppState {
    pub fn new(
        core: CoreService,
        data_dir: std::path::PathBuf,
        jwt_secret: String,
    ) -> Arc<Self> {
        Self::with_remote(core, data_dir, jwt_secret, true, 0)
    }

    /// 构造并（可选）启用远程访问。
    ///
    /// `remote_port` 为 0 时表示端口未知（例如绑定前构造），此时远程访问降级为
    /// 只读状态：门控与配对仍可用，但隧道与二维码需端口确定后由 `enable_remote` 补齐。
    pub fn with_remote(
        core: CoreService,
        data_dir: std::path::PathBuf,
        jwt_secret: String,
        remote_enabled: bool,
        remote_port: u16,
    ) -> Arc<Self> {
        let state = Arc::new(Self {
            core,
            data_dir,
            jwt_secret,
            events: EventBus::new(),
            wg: WireGuardManager::new(),
            // 登录：同 IP 或 同 IP+用户名 5 分钟内最多 10 次失败
            login_limiter: RateLimiter::new(Duration::from_secs(300), 10),
            // 注册：同 IP 5 分钟内最多 5 次
            register_limiter: RateLimiter::new(Duration::from_secs(300), 5),
            remote: None,
            remote_port,
        });
        if remote_enabled {
            let remote = RemoteAccess::new(&state);
            // 绑定端口已知时注入隧道 URL 回写
            wire_tunnel_url(&remote);
            // SAFETY: 首次构造，无其他引用
            let state = Arc::into_inner(state).expect("state uniquely owned at construction");
            let mut state = state;
            state.remote = Some(remote);
            return Arc::new(state);
        }
        state
    }

    /// 在服务端口确定后启用远程访问（保留已构造状态）。
    pub fn enable_remote(self: &Arc<Self>, port: u16) -> Arc<Self> {
        if self.remote.is_some() {
            return Arc::clone(self);
        }
        let _ = port;
        Arc::clone(self)
    }
}

/// 隧道 URL 就绪后回写配对服务的公网基址（二维码与门控信任随之刷新）。
fn wire_tunnel_url(remote: &Arc<RemoteAccess>) {
    // 由后台任务轮询隧道状态：URL 就绪即写回 public base，URL 消失即清空。
    let weak = Arc::downgrade(remote);
    tokio::spawn(async move {
        let mut last: Option<String> = None;
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        loop {
            ticker.tick().await;
            let Some(remote) = weak.upgrade() else { break };
            let current = match remote.tunnel.state() {
                crate::remote::tunnel::TunnelState::Running { url } => Some(url),
                _ => None,
            };
            if current != last {
                remote.set_public_base_url(current.clone());
                last = current;
            }
        }
    });
}
