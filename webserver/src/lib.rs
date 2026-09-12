//! SuperTool Web Server
//!
//! HTTP/WebSocket 层，复用 supertool-core 的 CoreService。
//! 支持：通用 API 分发、认证、静态资源嵌入（单二进制部署）、WebSocket 实时会话。

pub mod auth;
pub mod config;
pub mod dispatch;
pub mod dispatch_generated;
pub mod dispatch_verbatim;
pub mod error;
pub mod im_download;
pub mod ownership;
pub mod ratelimit;
pub mod security;
pub mod state;
pub mod static_files;
pub mod events;
pub mod ws;

use axum::{
    routing::{get, post},
    Router,
};
use state::AppState;
use std::sync::Arc;

/// 构建 Axum 应用路由
pub fn build_router(state: Arc<AppState>) -> Router {
    // API 路由（需要鉴权）
    let api_routes = Router::new()
        .route("/invoke", post(dispatch::invoke_handler))
        .route("/auth/me", get(auth::me_handler))
        .route("/auth/logout", post(auth::logout_handler))
        .route("/im/file/:fileId", get(im_download::im_download_handler))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::auth_middleware,
        ));

    // 公开路由（无需鉴权）
    let public_routes = Router::new()
        .route("/api/auth/login", post(auth::login_handler))
        .route("/api/auth/register", post(auth::register_handler))
        .route("/api/auth/has-users", get(auth::has_users_handler))
        .route("/api/health", get(health_handler))
        .route("/ws", get(ws::ws_handler));

    // 静态资源（嵌入编译期）
    let static_routes = static_files::static_router();

    Router::new()
        .nest("/api", api_routes)
        .merge(public_routes)
        .merge(static_routes)
        // 全局安全响应头（含静态资源、健康检查，统一加，不影响可用性；不加 HSTS）
        .layer(axum::middleware::from_fn(
            security::security_headers_middleware,
        ))
        .with_state(state)
}

/// 健康检查
async fn health_handler() -> &'static str {
    "ok"
}
