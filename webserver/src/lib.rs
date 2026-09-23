//! SuperTool Web Server
//!
//! HTTP/WebSocket 层，复用 supertool-core 的 CoreService。
//! 支持：通用 API 分发、认证、静态资源嵌入（单二进制部署）、WebSocket 实时会话。

pub mod admin;
pub mod auth;
pub mod config;
pub mod dispatch;
pub mod dispatch_generated;
pub mod dispatch_verbatim;
pub mod error;
pub mod im_download;
pub mod ownership;
pub mod ratelimit;
pub mod remote;
pub mod security;
pub mod state;
pub mod static_files;
pub mod events;
pub mod ws;

use axum::{
    routing::{get, patch, post},
    Router,
};
use state::AppState;
use std::sync::Arc;

/// 构建 Axum 应用路由
pub fn build_router(state: Arc<AppState>) -> Router {
    // API 路由（需要鉴权）
    // `/admin/*` 同样挂在此处 → 必须携带有效 JWT；管理员角色校验在 handler 内二次执行。
    let api_routes = Router::new()
        .route("/invoke", post(dispatch::invoke_handler))
        .route("/auth/me", get(auth::me_handler))
        .route("/auth/logout", post(auth::logout_handler))
        .route("/admin/users", get(admin::list_users).post(admin::create_user))
        .route(
            "/admin/users/:id",
            patch(admin::update_user).delete(admin::delete_user),
        )
        .route("/im/file/:fileId", get(im_download::im_download_handler))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::auth_middleware,
        ));

    // 公开路由（无需鉴权）
    // 注意：**没有注册端点**。账号一律由进程内部创建（首启引导 / desktop IM / 管理员添加），
    // 公网无法自助开户（曾因隧道回连对端恒为 127.0.0.1 导致来源判定形同虚设）。
    let public_routes = Router::new()
        .route("/api/auth/login", post(auth::login_handler))
        .route("/api/auth/has-users", get(auth::has_users_handler))
        .route("/api/health", get(health_handler))
        .route("/ws", get(ws::ws_handler));

    // 静态资源（嵌入编译期）
    let static_routes = static_files::static_router();

    // 远程访问：配对路由族 /pair/* + 管理 API /api/remote/*（管理面仅回环，见 gate.rs）
    let remote_routes = remote::routes::remote_router();

    // CORS：桌面端 Tauri webview 的 origin 是 `tauri://localhost`（桌面端 IM 通道从
    // webview fetch 本机服务 http://127.0.0.1:14200 属跨域 + JSON 触发预检），
    // 必须显式放行，否则桌面端所有 IM 认证/会话请求在 webview 内部被静默拦截。
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin([
            axum::http::HeaderValue::from_static("tauri://localhost"),
            axum::http::HeaderValue::from_static("http://localhost:1420"),
            axum::http::HeaderValue::from_static("http://127.0.0.1:1420"),
        ])
        .allow_methods([axum::http::Method::GET, axum::http::Method::POST, axum::http::Method::OPTIONS])
        .allow_headers([axum::http::header::CONTENT_TYPE, axum::http::header::AUTHORIZATION]);

    Router::new()
        .nest("/api", api_routes)
        .merge(public_routes)
        .merge(remote_routes)
        .merge(static_routes)
        // 远程访问门控：回环放行 / 配对链路放行 / 其余 /api 与 /ws 需设备会话。
        // 位置在安全头与 CORS 之下，业务路由由内层 auth_middleware 继续校验 JWT。
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            remote::gate::gate_middleware,
        ))
        // 全局安全响应头（含静态资源、健康检查，统一加，不影响可用性；不加 HSTS）
        .layer(axum::middleware::from_fn(
            security::security_headers_middleware,
        ))
        .layer(cors)
        .with_state(state)
}

/// 健康检查
async fn health_handler() -> &'static str {
    "ok"
}
