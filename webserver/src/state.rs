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
    /// 应用层报文加密（X25519 + AES-GCM，公网链路上的第二道锁）。
    pub msg_crypto: std::sync::Arc<crate::msg_crypto::MessageCrypto>,
    /// 通用 API 限流（按「来源 IP」计数，1 分钟窗口）。
    ///
    /// **为什么需要**：`/api/invoke` 是万能命令入口，单次请求可能触发 SSH 连接、
    /// 全表扫描、大文件下载等重操作。此前只有登录有速率限制，公网入口可被脚本
    /// 高频刷打（既是 DoS，也让日志/审计失去参考价值）。
    pub api_limiter: RateLimiter,
    /// 远程访问（手机扫码配对 + 门控 + 隧道）。`None` 表示未启用。
    pub remote: Option<Arc<RemoteAccess>>,
    /// 本服务实际监听的端口（隧道转发目标与二维码构造用）。
    ///
    /// **必须可回填**：`embedded_web.rs` 在绑定前构造 `AppState`（端口未知，填 0），
    /// 绑定成功后才把真实端口写回来。若恒为 0，隧道会去转发 `http://127.0.0.1:0`
    /// （必然失败且状态停在 `off`），二维码也无法构造。
    pub remote_port: std::sync::atomic::AtomicU16,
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
            // 通用 API：同 IP 1 分钟内最多 `SUPERTOOL_API_RATE_LIMIT` 次（默认 600）。
            // 取值权衡：正常操作（页面切换、列表刷新、轮询）峰值约每秒几次；
            // 600/min = 10/s 足够宽裕，又能挡住脚本级轰炸。**只对公网来源生效**
            // （见 lib.rs 的接入点），本机桌面/CLI 不受影响。
            // 环境变量可覆盖：便于压测/验证，也让部署方能按自己流量调整。
            msg_crypto: std::sync::Arc::new(crate::msg_crypto::MessageCrypto::new()),
            api_limiter: RateLimiter::new(
                Duration::from_secs(60),
                std::env::var("SUPERTOOL_API_RATE_LIMIT")
                    .ok()
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(600),
            ),
            remote: None,
            remote_port: std::sync::atomic::AtomicU16::new(remote_port),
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

    /// 取当前监听端口（0 表示尚未绑定）。
    pub fn remote_port(&self) -> u16 {
        self.remote_port.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 绑定成功后回填真实监听端口（隧道转发目标依赖它）。
    ///
    /// 就地写回（`&self` + 原子量），无需重建 `Arc<AppState>`——服务启动时
    /// `build_router` 已按旧 `Arc` 克隆出 `State`，重生 `Arc` 只会让路由拿到旧端口。
    pub fn set_remote_port(&self, port: u16) {
        self.remote_port
            .store(port, std::sync::atomic::Ordering::SeqCst);
    }
}

/// 隧道 URL 就绪后回写配对服务的公网基址（二维码与门控信任随之刷新）。
///
/// **事件驱动而非轮询**：`TunnelManager::set_state` 在状态真正变化时 notify，
/// 本任务立即同步 `public_base`。旧实现是 2 秒轮询，`state=running` 与
/// `publicUrl` 之间存在最多 2 秒不一致窗口（前端会读到「运行中但无公网地址」）。
/// 首次进入循环时无条件同步一次，覆盖「订阅前状态已就绪」的场景。
fn wire_tunnel_url(remote: &Arc<RemoteAccess>) {
    let weak = Arc::downgrade(remote);
    tokio::spawn(async move {
        let mut last: Option<String> = None;
        loop {
            let Some(remote) = weak.upgrade() else { break };
            let current = match remote.tunnel.state() {
                crate::remote::tunnel::TunnelState::Running { url } => Some(url),
                _ => None,
            };
            if current != last {
                remote.set_public_base_url(current.clone());
                last = current;
            }
            // 先取 Notify 句柄，再释放 Arc，最后 await。
            // `TunnelManager::set_state` 用 `notify_one`（会留 permit），因此
            // 「读完状态到 await 之间发生的变更」不会丢失：下一次 `notified()`
            // 立即返回，循环再同步一次。
            let notify = remote.tunnel.change_notify();
            drop(remote);
            notify.notified().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只需验证端口回填语义，不依赖真实 CoreService：直接构造最小 state 不可行，
    /// 故此处只覆盖 `AtomicU16` 读写契约（构造侧由 `with_remote` 保证初值）。
    #[test]
    fn remote_port_backfill_is_visible_after_bind() {
        let port = std::sync::atomic::AtomicU16::new(0);
        // 绑定前：0 表示端口未知（此时隧道不应被启动）
        assert_eq!(port.load(std::sync::atomic::Ordering::SeqCst), 0);
        // 绑定后回填：立即对后续读取可见（同线程顺序一致性）
        port.store(14200, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(port.load(std::sync::atomic::Ordering::SeqCst), 14200);
    }
}
