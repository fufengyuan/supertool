//! IM 文件下载（受保护路由 GET /api/im/file/:fileId）
//!
//! 鉴权走全局 auth_middleware（注入 CurrentUser）；文件权限复用 core 的
//! `im_get_file_core`（uploader 或会话成员可读），校验通过后流式吐字节。
//! 文件名用 `Content-Disposition: attachment` 让前端下载保存。

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
};
use std::sync::Arc;

use crate::auth::CurrentUser;
use crate::state::AppState;

pub async fn im_download_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
    Path(file_id): Path<String>,
) -> Response {
    // 复用 core 权限校验：uploader 或会话成员
    let meta = match supertool_core::commands_im::im_get_file_core(&state.core, &user.id, &file_id) {
        Ok(v) => v,
        Err(e) => {
            return Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(Body::from(format!("无权下载该文件: {}", e)))
                .unwrap()
        }
    };

    let file_name = meta
        .get("data")
        .and_then(|d| d.get("fileName"))
        .and_then(|v| v.as_str())
        .unwrap_or("download")
        .to_string();
    let storage_path = meta
        .get("data")
        .and_then(|d| d.get("storagePath"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let bytes = match std::fs::read(&storage_path) {
        Ok(b) => b,
        Err(e) => {
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Body::from(format!("文件不存在: {}", e)))
                .unwrap()
        }
    };

    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream");
    // 文件名编码（RFC 5987），中文安全
    let encoded_name = percent_encode_name(&file_name);
    if let Ok(v) = HeaderValue::from_str(&format!(
        "attachment; filename*=UTF-8''{}",
        encoded_name
    )) {
        builder = builder.header(header::CONTENT_DISPOSITION, v);
    }
    builder.body(Body::from(bytes)).unwrap()
}

/// 文件名百分号编码（供 Content-Disposition）
fn percent_encode_name(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b' ' | b'(' | b')') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}