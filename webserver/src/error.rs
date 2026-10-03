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
    /// 401 + `code: "totp-required"`：密码正确但缺少二次验证码。
    ///
    /// 单独一个变体而不是复用 `Unauthorized`：前端需要**区分**「密码错了」与
    /// 「要输验证码」才能给出正确的交互（前者提示重试，后者弹出验证码输入框）。
    TotpRequired(String),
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
            | AppError::Internal(m)
            | AppError::TotpRequired(m) => m.clone(),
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
            AppError::TotpRequired(msg) => (StatusCode::UNAUTHORIZED, msg, Some("totp-required")),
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
