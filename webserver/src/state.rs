use std::sync::Arc;
use supertool_core::logic::wireguard::WireGuardManager;
use supertool_core::CoreService;

use crate::events::EventBus;

/// 全局应用状态，跨请求共享
pub struct AppState {
    pub core: CoreService,
    pub data_dir: std::path::PathBuf,
    pub jwt_secret: String,
    /// Web 端事件广播（镜像桌面端 Tauri emit）
    pub events: EventBus,
    /// VPN 管理器（与桌面端 tauri State 等价，wireguard_* connect/disconnect/status 用）
    pub wg: WireGuardManager,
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
        })
    }
}
