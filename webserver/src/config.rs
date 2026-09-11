//! 配置项（端口、JWT 密钥等）

use std::path::PathBuf;

pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub data_dir: PathBuf,
    pub jwt_secret: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "0.0.0.0".to_string(),
            port: 1420,
            data_dir: supertool_core::logic::data_dir::resolve_data_dir(),
            jwt_secret: default_jwt_secret(),
        }
    }
}

/// 默认 JWT 密钥：优先从环境变量读取，否则用固定值（仅开发用，生产必须覆盖）
fn default_jwt_secret() -> String {
    std::env::var("SUPERTOOL_JWT_SECRET")
        .unwrap_or_else(|_| "supertool-dev-secret-change-me-please".to_string())
}
