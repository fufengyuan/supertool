//! 静态资源嵌入 + SPA fallback
//!
//! release 模式下用 rust_embed 把前端 dist/ 编译进二进制；
//! debug 模式下直接读磁盘文件，方便开发热更。

use axum::{
    body::Body,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use rust_embed::RustEmbed;
use std::sync::Arc;

use crate::state::AppState;

#[derive(RustEmbed)]
#[folder = "../dist/"]
struct StaticAssets;

/// 静态资源路由（带 AppState，方便 merge）
pub fn static_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(index_handler))
        .route("/assets/*path", get(asset_handler))
        .fallback(index_handler) // SPA fallback：所有未命中路由返回 index.html
}

/// 首页 / index.html
async fn index_handler() -> impl IntoResponse {
    match StaticAssets::get("index.html") {
        Some(content) => {
            let body = Body::from(content.data.to_vec());
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                .body(body)
                .unwrap()
        }
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from("index.html not found"))
            .unwrap(),
    }
}

/// assets 目录下的资源（JS、CSS、图片等）
async fn asset_handler(
    axum::extract::Path(path): axum::extract::Path<String>,
) -> impl IntoResponse {
    let asset_path = format!("assets/{}", path);
    match StaticAssets::get(&asset_path) {
        Some(content) => {
            let mime = mime_guess::from_path(&asset_path)
                .first_or_octet_stream()
                .to_string();
            let body = Body::from(content.data.to_vec());

            // 带哈希的资源长期缓存
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, mime.parse().unwrap());
            if path.contains('.') && !path.starts_with("index.") {
                headers.insert(
                    header::CACHE_CONTROL,
                    "public, max-age=31536000, immutable".parse().unwrap(),
                );
            }

            (StatusCode::OK, headers, body).into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}
