//! 用户认证：JWT + 多用户 + 数据隔离
//!
//! 数据隔离策略：
//! - 所有用户数据（todos/notes/accounting 等）按 owner_id 过滤
//! - 服务器、CICD 等系统级配置支持 public 标记，公开的所有用户可见
//! - 管理员可以看到所有数据

use axum::{
    extract::{ConnectInfo, State},
    middleware::Next,
    response::IntoResponse,
    Json,
};
use std::net::SocketAddr;
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use serde_json::json;
use base64::Engine;
use scrypt::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Scrypt,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use uuid::Uuid;

use crate::{error::AppError, state::AppState};

/// 用户角色
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    Admin,
    User,
}

impl From<String> for UserRole {
    fn from(s: String) -> Self {
        match s.to_lowercase().as_str() {
            "admin" => UserRole::Admin,
            _ => UserRole::User,
        }
    }
}

impl From<UserRole> for String {
    fn from(role: UserRole) -> String {
        match role {
            UserRole::Admin => "admin".to_string(),
            UserRole::User => "user".to_string(),
        }
    }
}

/// JWT Claims
#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String, // user id
    pub username: String,
    pub role: String,
    pub exp: usize,
    pub iat: usize,
}

/// 当前登录用户（从 JWT 解析，注入到 request extension）
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: String,
    pub username: String,
    pub role: UserRole,
}

/// 登录请求
#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// 注册请求
#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub password: String,
    pub invite_code: Option<String>, // 可选邀请码，关闭注册时需要
}

/// 登录响应
#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub success: bool,
    pub token: String,
    pub user: UserInfo,
}

#[derive(Debug, Serialize)]
pub struct UserInfo {
    pub id: String,
    pub username: String,
    pub role: String,
    pub created_at: String,
}

/// 初始化 users 表（webserver 启动时调用）
pub fn init_users_table(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS web_users (
            id TEXT PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'user',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_web_users_username ON web_users(username);
        "#,
    )?;
    Ok(())
}

/// 密码哈希（scrypt + 随机 salt）
fn hash_password(password: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    let hash = Scrypt
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| AppError::Internal(format!("密码哈希失败: {}", e)))?;
    Ok(hash.to_string())
}

fn verify_password(password: &str, hash: &str) -> bool {
    use scrypt::password_hash::{PasswordHash, PasswordVerifier};
    match PasswordHash::new(hash) {
        Ok(parsed_hash) => Scrypt.verify_password(password.as_bytes(), &parsed_hash).is_ok(),
        Err(_) => {
            // 兼容旧格式（SHA256）—— 首次迁移时可能存在旧哈希
            verify_password_sha256(password, hash)
        }
    }
}

/// 旧版 SHA256 哈希验证（兼容用，后续可删除）
fn verify_password_sha256(password: &str, hash: &str) -> bool {
    let salt = "supertool-salt-2026";
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(password.as_bytes());
    let result = hasher.finalize();
    let expected = format!(
        "sha256:{}",
        base64::engine::general_purpose::STANDARD.encode(result)
    );
    expected == hash
}

/// 生成 JWT token
fn generate_token(user_id: &str, username: &str, role: &str, secret: &str) -> Result<String, AppError> {
    let now = Utc::now();
    let exp = (now + Duration::days(7)).timestamp() as usize;
    let iat = now.timestamp() as usize;

    let claims = Claims {
        sub: user_id.to_string(),
        username: username.to_string(),
        role: role.to_string(),
        exp,
        iat,
    };

    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;

    Ok(token)
}

/// 校验 JWT token
pub fn verify_token(token: &str, secret: &str) -> Result<Claims, AppError> {
    let token_data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )?;
    Ok(token_data.claims)
}

/// 从 ConnectInfo 提取客户端 IP 字符串（拿不到则用占位符，仍可限流）
fn client_ip(addr: Option<&SocketAddr>) -> String {
    addr.map(|a| a.ip().to_string()).unwrap_or_else(|| "unknown".to_string())
}

/// 注册是否仅限本机：非回环来源一律禁止创建账号。
///
/// 与门控（`remote::gate`）同源：服务经隧道暴露到公网后，注册接口仍是公开路径
/// （登录链路必须在配对前可达），若不加来源校验，任何人都能在公网创建账号。
/// 这里**复用** `remote::gate::is_loopback_addr`，保证两处判定完全一致。
fn is_loopback_client(addr: Option<&SocketAddr>) -> bool {
    crate::remote::gate::is_loopback_addr(addr)
}

/// 拒绝注册的响应体（403 + 稳定错误码，便于前端识别）。
fn register_loopback_only_response() -> axum::response::Response {
    (
        axum::http::StatusCode::FORBIDDEN,
        Json(json!({
            "success": false,
            "error": "账户只能在桌面端本机创建",
            "code": "register-loopback-only",
        })),
    )
        .into_response()
}

/// 登录
pub async fn login_handler(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    Json(req): Json<LoginRequest>,
) -> Result<impl IntoResponse, AppError> {
    let ip = client_ip(connect_info.as_ref().map(|c| &c.0));
    // 双 key 限流：同 IP、同 IP+用户名 任一超限即拒
    let ip_key = format!("login:ip:{ip}");
    let user_key = format!("login:user:{ip}:{}", req.username);
    if state.login_limiter.is_limited(&ip_key) || state.login_limiter.is_limited(&user_key) {
        return Err(AppError::TooManyRequests(
            "尝试过于频繁，请稍后再试".into(),
        ));
    }

    let db = state.core.db().lock().map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    let user = db
        .conn()
        .query_row(
            "SELECT id, username, password_hash, role, created_at FROM web_users WHERE username = ?1",
            rusqlite::params![req.username],
            |row: &rusqlite::Row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .map_err(|_| {
            // 用户名不存在也算一次失败尝试（防用户名枚举 + 计入限流）
            state.login_limiter.check_and_record(&ip_key);
            state.login_limiter.check_and_record(&user_key);
            AppError::Unauthorized("用户名或密码错误".into())
        })?;

    let (user_id, username, password_hash, role, created_at) = user;

    if !verify_password(&req.password, &password_hash) {
        // 密码错误 → 计入失败限流
        state.login_limiter.check_and_record(&ip_key);
        state.login_limiter.check_and_record(&user_key);
        return Err(AppError::Unauthorized("用户名或密码错误".into()));
    }

    // 登录成功 → 清空该用户名的失败计数（不影响 IP 计数，防单账号爆破）
    state.login_limiter.reset(&user_key);

    let token = generate_token(&user_id, &username, &role, &state.jwt_secret)?;

    Ok(Json(json!({
        "success": true,
        "data": {
            "token": token,
            "user": {
                "id": user_id,
                "username": username,
                "role": role,
                "createdAt": created_at,
            }
        }
    })))
}

/// 注册（首次注册自动成为管理员）
///
/// **仅限本机回环来源**：公网/局域网访问时返回 403（`register-loopback-only`）。
/// 校验置于限流之前——非回环直接拒绝，既不消耗配额，也不给公网探测者额外信息。
pub async fn register_handler(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    Json(req): Json<RegisterRequest>,
) -> Result<axum::response::Response, AppError> {
    if !is_loopback_client(connect_info.as_ref().map(|c| &c.0)) {
        return Ok(register_loopback_only_response());
    }

    let ip = client_ip(connect_info.as_ref().map(|c| &c.0));
    let ip_key = format!("register:ip:{ip}");
    // 记录本次尝试并判断是否超限（注册是敏感动作，每次尝试都计数）
    if !state.register_limiter.check_and_record(&ip_key) {
        return Err(AppError::TooManyRequests(
            "尝试过于频繁，请稍后再试".into(),
        ));
    }

    if req.username.is_empty() || req.password.is_empty() {
        return Err(AppError::BadRequest("用户名和密码不能为空".into()));
    }
    if req.password.len() < 6 {
        return Err(AppError::BadRequest("密码至少 6 位".into()));
    }

    let mut db = state
        .core
        .db()
        .lock()
        .map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    // 检查用户是否已存在
    let count: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM web_users", [], |row: &rusqlite::Row| row.get::<_, i64>(0))
        .unwrap_or(0);

    // 第一个用户自动成为管理员
    let role = if count == 0 {
        UserRole::Admin
    } else {
        UserRole::User
    };

    let user_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let password_hash = hash_password(&req.password)?;
    let role_str: String = role.into();

    db.conn()
        .execute(
            "INSERT INTO web_users (id, username, password_hash, role, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![user_id, req.username, password_hash, role_str, now, now],
        )
        .map_err(|e: rusqlite::Error| {
            if e.to_string().contains("UNIQUE constraint failed") {
                AppError::BadRequest("用户名已存在".into())
            } else {
                AppError::Internal(format!("注册失败: {}", e))
            }
        })?;

    let token = generate_token(&user_id, &req.username, &role_str, &state.jwt_secret)?;

    Ok(Json(json!({
        "success": true,
        "data": {
            "token": token,
            "user": {
                "id": user_id,
                "username": req.username,
                "role": role_str,
                "createdAt": now,
            }
        }
    }))
    .into_response())
}

/// 检查是否已有用户注册
///
/// 同时返回 `registerAllowed`：**由后端基于真实来源 IP 判定**注册是否可用
/// （前端 `location.hostname` 可能被 Host 头伪装，后端判定才是权威）。
pub async fn has_users_handler(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
) -> Result<impl IntoResponse, AppError> {
    let register_allowed = is_loopback_client(connect_info.as_ref().map(|c| &c.0));
    let db = state
        .core
        .db()
        .lock()
        .map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    let count: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM web_users", [], |row: &rusqlite::Row| row.get::<_, i64>(0))
        .unwrap_or(0);

    Ok(Json(json!({
        "success": true,
        "data": {
            "hasUsers": count > 0,
            "registerAllowed": register_allowed,
        }
    })))
}

/// 获取当前用户信息
pub async fn me_handler(
    State(_state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
) -> Result<impl IntoResponse, AppError> {
    Ok(Json(json!({
        "success": true,
        "data": {
            "id": user.id,
            "username": user.username,
            "role": match user.role {
                UserRole::Admin => "admin",
                UserRole::User => "user",
            },
        }
    })))
}

/// 登出（前端清 token 即可，后端无状态）
pub async fn logout_handler() -> impl IntoResponse {
    Json(json!({ "success": true }))
}

/// 鉴权中间件：从 Authorization header 解析 JWT，注入 CurrentUser
pub async fn auth_middleware(
    State(state): State<Arc<AppState>>,
    mut req: axum::http::Request<axum::body::Body>,
    next: Next,
) -> Result<impl IntoResponse, AppError> {
    let auth_header = req
        .headers()
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::Unauthorized("未登录".into()))?;

    let token = auth_header
        .strip_prefix("Bearer ")
        .ok_or_else(|| AppError::Unauthorized("token 格式错误".into()))?;

    let claims = verify_token(token, &state.jwt_secret)?;

    let user = CurrentUser {
        id: claims.sub,
        username: claims.username,
        role: UserRole::from(claims.role),
    };

    req.extensions_mut().insert(user);

    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::StatusCode;

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn register_allows_all_loopback_forms() {
        // IPv4 回环、::1、IPv4-mapped 回环（127/8 全段）→ 放行
        assert!(is_loopback_client(Some(&addr("127.0.0.1:5000"))));
        assert!(is_loopback_client(Some(&addr("127.9.9.9:5000"))));
        assert!(is_loopback_client(Some(&addr("[::1]:5000"))));
        assert!(is_loopback_client(Some(&addr("[::ffff:127.0.0.1]:5000"))));
    }

    #[test]
    fn register_rejects_non_loopback_sources() {
        // 局域网 / 公网来源（含 IPv4-mapped 非回环）→ 拒绝
        assert!(!is_loopback_client(Some(&addr("192.168.1.69:5000"))));
        assert!(!is_loopback_client(Some(&addr("10.0.0.3:5000"))));
        assert!(!is_loopback_client(Some(&addr("203.0.113.7:5000"))));
        assert!(!is_loopback_client(Some(&addr("[::ffff:192.168.1.69]:5000"))));
    }

    #[test]
    fn register_rejects_when_connect_info_missing() {
        // 拿不到对端地址时安全优先：拒绝
        assert!(!is_loopback_client(None));
    }

    #[tokio::test]
    async fn loopback_only_response_is_403_with_stable_code() {
        let res = register_loopback_only_response();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["success"], serde_json::json!(false));
        assert_eq!(body["code"], serde_json::json!("register-loopback-only"));
        assert_eq!(body["error"], serde_json::json!("账户只能在桌面端本机创建"));
    }
}
