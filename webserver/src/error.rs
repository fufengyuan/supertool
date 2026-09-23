use axum::{
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde_json::json;

/// 统一错误类型
#[derive(Debug)]
pub enum AppError {
    Unauthorized(String),
    BadRequest(String),
    NotFound(String),
    /// 403。第二项为可选机器可读 `code`（如 `desktop-only`），供前端区分拦截原因。
    Forbidden(String, Option<&'static str>),
    TooManyRequests(String),
    Internal(String),
}

impl AppError {
    /// 取出错误消息（进程内调用方需要把业务错误转成 `String` 时使用）。
    pub fn message(&self) -> String {
        match self {
            AppError::Unauthorized(m)
            | AppError::BadRequest(m)
            | AppError::NotFound(m)
            | AppError::Forbidden(m, _)
            | AppError::TooManyRequests(m)
            | AppError::Internal(m) => m.clone(),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        let (status, message, code) = match self {
            AppError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg, None),
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg, None),
            AppError::NotFound(msg) => (StatusCode::NOT_FOUND, msg, None),
            AppError::Forbidden(msg, code) => (StatusCode::FORBIDDEN, msg, code),
            AppError::TooManyRequests(msg) => (StatusCode::TOO_MANY_REQUESTS, msg, None),
            AppError::Internal(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg, None),
        };

        let mut body = json!({
            "success": false,
            "error": message,
        });
        if let Some(code) = code {
            body["code"] = json!(code);
        }
        (status, Json(body)).into_response()
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        AppError::Internal(e.to_string())
    }
}

impl From<String> for AppError {
    fn from(e: String) -> Self {
        AppError::BadRequest(e)
    }
}

impl From<jsonwebtoken::errors::Error> for AppError {
    fn from(e: jsonwebtoken::errors::Error) -> Self {
        AppError::Unauthorized(format!("token 无效: {}", e))
    }
}
