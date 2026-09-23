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
pub fn hash_password(password: &str) -> Result<String, AppError> {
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
pub fn generate_token(user_id: &str, username: &str, role: &str, secret: &str) -> Result<String, AppError> {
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

// ==================== 进程内账号创建（唯一建号入口，公网不可达） ====================
//
// 历史教训：注册端点曾靠「TCP 对端是否回环」判定来源，但 cloudflared 与 SuperTool
// 同机运行时隧道回连的对端物理上就是 127.0.0.1 —— 判定必然误判为本机，公网可自助开户。
// 结论：**彻底取消 HTTP 注册端点**，账号只在进程内部创建，来源判定不再是安全边界。

/// 内置桌面 IM 身份的用户名与密码（前端只做 login，不再传密码）。
pub const DESKTOP_USERNAME: &str = "desktop";
pub const DESKTOP_PASSWORD: &str = "desktop-embedded";

/// 密码最短长度（内部创建与管理员建号共用同一校验口径）。
pub const MIN_PASSWORD_LEN: usize = 6;

/// 判断是否已存在任何账号。
pub fn has_any_user(conn: &rusqlite::Connection) -> bool {
    /// 注意：这条 COUNT 必须带 `FROM web_users`。
    /// AGENTS.md 记载过批量替换把 `FROM` 吞掉导致聚合恒返回 1、首用户拿不到 admin 的事故。
    const SQL: &str = "SELECT COUNT(*) FROM web_users";
    conn.query_row(SQL, [], |row: &rusqlite::Row| row.get::<_, i64>(0))
        .map(|n| n > 0)
        .unwrap_or(false)
}

/// 统计指定角色的账号数量（用于「最后一个 admin」防呆）。
pub fn count_by_role(conn: &rusqlite::Connection, role: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM web_users WHERE role = ?1",
        rusqlite::params![role],
        |row: &rusqlite::Row| row.get::<_, i64>(0),
    )
    .unwrap_or(0)
}

/// 校验建号参数（用户名非空、密码长度）。
///
/// 返回**业务错误串**（供 `Result<_, String>` 的内部建号接口直接透出）。
fn validate_credentials(username: &str, password: &str) -> Result<(), String> {
    if username.trim().is_empty() || password.is_empty() {
        return Err("用户名和密码不能为空".to_string());
    }
    if password.len() < MIN_PASSWORD_LEN {
        return Err(format!("密码至少 {} 位", MIN_PASSWORD_LEN));
    }
    Ok(())
}

/// 进程内创建账号（**不走 HTTP**）。
///
/// 三个调用方共用这一份逻辑：
/// 1. 首启引导自动创建 `admin`（随机密码）
/// 2. 桌面端内置 Web 服务幂等创建 `desktop`（固定内置密码，IM 本地身份）
/// 3. 管理员在设置页「账号管理」添加账号
///
/// `role` 为 `None` 时沿用既有规则：**库中无任何账号 → 首个用户自动 admin**，否则普通用户。
pub fn create_user_internal(
    conn: &rusqlite::Connection,
    username: &str,
    password: &str,
    role: Option<UserRole>,
) -> Result<UserInfo, String> {
    let username = username.trim();
    validate_credentials(username, password)?;

    let role = role.unwrap_or_else(|| {
        if has_any_user(conn) {
            UserRole::User
        } else {
            UserRole::Admin
        }
    });

    let user_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let password_hash = hash_password(password).map_err(|e| e.message())?;
    let role_str: String = role.clone().into();

    conn.execute(
        "INSERT INTO web_users (id, username, password_hash, role, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![user_id, username, password_hash, role_str, now, now],
    )
    .map_err(|e: rusqlite::Error| {
        if e.to_string().contains("UNIQUE constraint failed") {
            "用户名已存在".to_string()
        } else {
            format!("创建账号失败: {}", e)
        }
    })?;

    Ok(UserInfo {
        id: user_id,
        username: username.to_string(),
        role: role_str,
        created_at: now,
    })
}

/// 幂等创建内置账号：已存在则原样返回（不改密码、不改角色）。
///
/// 供 `desktop` 身份使用——重命名过该账号的用户不会被每次启动重置。
pub fn ensure_user_internal(
    conn: &rusqlite::Connection,
    username: &str,
    password: &str,
    role: Option<UserRole>,
) -> Result<UserInfo, String> {
    if let Some(existing) = find_user_by_name(conn, username)? {
        return Ok(existing);
    }
    create_user_internal(conn, username, password, role)
}

/// 按用户名查账号（不含 password_hash）。
pub fn find_user_by_name(
    conn: &rusqlite::Connection,
    username: &str,
) -> Result<Option<UserInfo>, String> {
    conn.query_row(
        "SELECT id, username, role, created_at FROM web_users WHERE username = ?1",
        rusqlite::params![username],
        |row: &rusqlite::Row| {
            Ok(UserInfo {
                id: row.get(0)?,
                username: row.get(1)?,
                role: row.get(2)?,
                created_at: row.get(3)?,
            })
        },
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(other.to_string()),
    })
}

/// 生成随机密码（字母 + 数字，避免易混淆字符）。
pub fn generate_random_password(len: usize) -> String {
    use rand::Rng;
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
        .collect()
}

/// 首启引导：库中无任何账号时自动创建 `admin`，返回随机明文密码（**仅此一次可拿到**）。
///
/// 返回 `Some(密码)` 表示本次真正创建了 admin；`None` 表示已有账号（幂等，不重复建）。
pub fn bootstrap_admin(conn: &rusqlite::Connection) -> Result<Option<String>, String> {
    if has_any_user(conn) {
        return Ok(None);
    }
    let password = generate_random_password(16);
    create_user_internal(
        conn,
        "admin",
        &password,
        Some(UserRole::Admin),
    )?;
    Ok(Some(password))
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

/// 检查是否已有账号（前端登录页据此决定是否提示"尚无账号"）。
///
/// 已无注册概念，因此不再返回 `registerAllowed`。
pub async fn has_users_handler(
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, AppError> {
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

    /// 建一个内存库，仅含 web_users 表。
    fn mem_conn() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        init_users_table(&conn).unwrap();
        conn
    }

    #[test]
    fn first_user_becomes_admin() {
        let conn = mem_conn();
        // 库为空 → 首个账号自动 admin（显式传 None 也走该规则）
        let u = create_user_internal(&conn, "alice", "secret123", None).unwrap();
        assert_eq!(u.role, "admin");
        assert_eq!(count_by_role(&conn, "admin"), 1);
    }

    #[test]
    fn second_user_defaults_to_plain_user() {
        let conn = mem_conn();
        create_user_internal(&conn, "alice", "secret123", None).unwrap();
        let u = create_user_internal(&conn, "bob", "secret123", None).unwrap();
        assert_eq!(u.role, "user", "已有账号时不再自动提升为 admin");
        assert_eq!(count_by_role(&conn, "admin"), 1);
    }

    #[test]
    fn explicit_role_wins_over_first_user_rule() {
        let conn = mem_conn();
        // 管理员显式建 admin（首个账号但显式指定角色）
        let u = create_user_internal(&conn, "root", "secret123", Some(UserRole::Admin)).unwrap();
        assert_eq!(u.role, "admin");
    }

    #[test]
    fn duplicate_username_is_rejected() {
        let conn = mem_conn();
        create_user_internal(&conn, "alice", "secret123", None).unwrap();
        let err = create_user_internal(&conn, "alice", "another123", None).unwrap_err();
        assert!(err.contains("用户名已存在"), "实际: {}", err);
        assert_eq!(count_by_role(&conn, "admin"), 1, "失败不应写入");
    }

    #[test]
    fn weak_or_empty_credentials_are_rejected() {
        let conn = mem_conn();
        assert!(create_user_internal(&conn, "alice", "12345", None).is_err(), "5 位密码过短");
        assert!(create_user_internal(&conn, "", "secret123", None).is_err(), "空用户名");
        assert!(create_user_internal(&conn, "   ", "secret123", None).is_err(), "纯空白用户名");
        assert!(create_user_internal(&conn, "alice", "", None).is_err(), "空密码");
        assert!(!has_any_user(&conn), "校验失败不应留下任何账号");
    }

    #[test]
    fn has_any_user_reflects_real_row_count() {
        let conn = mem_conn();
        // 回归防线：COUNT 必须带 FROM web_users（不带 FROM 的聚合恒为 1）
        assert!(!has_any_user(&conn));
        create_user_internal(&conn, "alice", "secret123", None).unwrap();
        assert!(has_any_user(&conn));
    }

    #[test]
    fn ensure_user_is_idempotent_and_keeps_existing_record() {
        let conn = mem_conn();
        let first = ensure_user_internal(&conn, DESKTOP_USERNAME, DESKTOP_PASSWORD, None).unwrap();
        // 第二次调用不应重建，也不应重置角色/密码
        let second = ensure_user_internal(&conn, DESKTOP_USERNAME, DESKTOP_PASSWORD, None).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(count_by_role(&conn, "admin"), 1, "desktop 是首个账号 → admin");
    }

    #[test]
    fn bootstrap_admin_creates_once_then_is_idempotent() {
        let conn = mem_conn();
        let pwd = bootstrap_admin(&conn).unwrap().expect("首启应生成密码");
        assert_eq!(pwd.len(), 16);
        assert_eq!(count_by_role(&conn, "admin"), 1);
        // 已有账号 → 不再生成（密码不会随重启变化）
        assert!(bootstrap_admin(&conn).unwrap().is_none());
        assert_eq!(count_by_role(&conn, "admin"), 1);
    }

    #[test]
    fn generated_password_is_unambiguous_and_verifiable() {
        let conn = mem_conn();
        let pwd = bootstrap_admin(&conn).unwrap().unwrap();
        // 不含易混淆字符 0/O/1/l/I
        assert!(!pwd.contains(['0', 'O', '1', 'l', 'I']), "实际: {}", pwd);
        // 生成的随机密码必须能通过登录校验链路
        let row_hash: String = conn
            .query_row(
                "SELECT password_hash FROM web_users WHERE username = 'admin'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(verify_password(&pwd, &row_hash), "首启密码必须可登录");
    }

    #[test]
    fn random_passwords_differ_between_generations() {
        let a = generate_random_password(16);
        let b = generate_random_password(16);
        assert_ne!(a, b);
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn find_user_by_name_reports_role_and_never_needs_hash() {
        let conn = mem_conn();
        create_user_internal(&conn, "alice", "secret123", Some(UserRole::Admin)).unwrap();
        let found = find_user_by_name(&conn, "alice").unwrap().unwrap();
        assert_eq!(found.username, "alice");
        assert_eq!(found.role, "admin");
        assert!(find_user_by_name(&conn, "nobody").unwrap().is_none());
    }
}
