use std::sync::Arc;
use supertool_core::CoreService;

/// 全局应用状态，跨请求共享
pub struct AppState {
    pub core: CoreService,
    pub data_dir: std::path::PathBuf,
    pub jwt_secret: String,
}

impl AppState {
    pub fn new(core: CoreService, data_dir: std::path::PathBuf, jwt_secret: String) -> Arc<Self> {
        Arc::new(Self {
            core,
            data_dir,
            jwt_secret,
        })
    }
}
