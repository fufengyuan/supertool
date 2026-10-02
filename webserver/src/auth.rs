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
use std::sync::Arc;

use crate::{error::AppError, state::AppState};

/// 认证 Cookie 名（httpOnly，JS 读不到）。
///
/// **为什么把 JWT 从 localStorage 搬到 httpOnly Cookie**：localStorage 里的 token
/// 对任何 JS 都可见（一次 XSS 即长期失窃，且 CSP 因 vue-i18n 需要 `unsafe-eval`
/// 而无法完全封死注入）。httpOnly Cookie 由浏览器保管，脚本无法读取，配合
/// `SameSite=Strict` 还可挡掉大部分 CSRF。
pub const AUTH_COOKIE_NAME: &str = "supertool_auth";

/// Cookie 有效期（秒）：与 JWT 的 `exp` 对齐（7 天）。
const AUTH_COOKIE_MAX_AGE_SEC: i64 = 7 * 24 * 60 * 60;

/// 构造认证 Cookie 的 `Set-Cookie` 值。
///
/// - `HttpOnly`：JS 不可读（本方案的核心目的）
/// - `SameSite=Strict`：跨站请求不带该 Cookie，抵御 CSRF
/// - `Secure`：仅在 https 下加。本地 http（`127.0.0.1`）加了会导致浏览器**直接丢弃**
///   该 Cookie，桌面端 Web 模式将登录不上——故按请求是否 https 动态决定。
/// - `Path=/`：全站可用。
pub fn build_auth_cookie(token: &str, secure: bool) -> String {
    format!(
        "{}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        AUTH_COOKIE_NAME,
        token,
        AUTH_COOKIE_MAX_AGE_SEC,
        if secure { "; Secure" } else { "" }
    )
}

/// 构造清除认证 Cookie 的 `Set-Cookie` 值（Max-Age=0 立即失效）。
pub fn build_clear_auth_cookie(secure: bool) -> String {
    format!(
        "{}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{}",
        AUTH_COOKIE_NAME,
        if secure { "; Secure" } else { "" }
    )
}

/// 判断本次请求是否经由 https（含反代/隧道终止 TLS 的场景）。
///
/// Cloudflare 隧道在**本机**回连时用的是明文 http，但公网那一段是 https。
/// 若只看连接本身会把公网请求误判为「非 https」→ 不下发 `Secure` Cookie →
/// 公网用户登录后 Cookie 可被明文链路窃取。故必须读 `X-Forwarded-Proto`
/// 与 `CF-Visitor`（Cloudflare 专用）。
pub fn request_is_https(headers: &axum::http::HeaderMap) -> bool {
    fn header_eq(headers: &axum::http::HeaderMap, name: &str, expect: &str) -> bool {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case(expect))
    }
    if header_eq(headers, "x-forwarded-proto", "https") {
        return true;
    }
    // Cloudflare: `CF-Visitor: {"scheme":"https"}`
    if let Some(v) = headers.get("cf-visitor").and_then(|v| v.to_str().ok()) {
        if v.to_ascii_lowercase().contains("\"scheme\":\"https\"") {
            return true;
        }
    }
    // 部分反代会用标准 Forwarded 头
    if let Some(v) = headers.get("forwarded").and_then(|v| v.to_str().ok()) {
        if v.to_ascii_lowercase().contains("proto=https") {
            return true;
        }
    }
    false
}

// ─────────────────────────────────────────────────────────────────────────────
// 账号存储与认证原语：**唯一实现在 core**（`supertool_core::db::web_users`）。
// 本文件只 re-export + 保留 Web 层专属的 JWT / handler / 中间件。
// 建表由 core 的 `db::init_db` 自动完成，三个入口（GUI/CLI/Web）不再各自建表。
// ─────────────────────────────────────────────────────────────────────────────
pub use supertool_core::db::web_users::{
    all_users, bootstrap_admin, count_by_role, create_user_internal, delete_user,
    ensure_user_internal, find_user_by_id, find_user_by_name, generate_random_password,
    has_any_user, hash_password, init_users_table, list_users, update_password_hash,
    update_role, user_exists, user_names_map, verify_password, UserInfo, UserRole,
    DESKTOP_PASSWORD, DESKTOP_USERNAME, MIN_PASSWORD_LEN,
};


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

/// 登录
pub async fn login_handler(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: axum::http::HeaderMap,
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

    // 同时下发 httpOnly Cookie（浏览器主路径）与响应体 token（CLI/IM 等
    // 非浏览器调用方仍需可编程获取）。
    let mut response = Json(json!({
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
    }))
    .into_response();
    let secure = request_is_https(&headers);
    if let Ok(v) = axum::http::HeaderValue::from_str(&build_auth_cookie(&token, secure)) {
        response.headers_mut().append(axum::http::header::SET_COOKIE, v);
    }
    Ok(response)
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
pub async fn logout_handler(headers: axum::http::HeaderMap) -> impl IntoResponse {
    // 清掉 httpOnly Cookie。注意 JWT 是**无状态**的，服务端无法"作废"某个 token ——
    // 浏览器侧清 Cookie 后本机不再持有凭据；但若 token 已泄露（如被抓包/日志），
    // 它在 exp 前仍可被别人使用。故前端登出必须同时 `clearToken()` 清理本地副本。
    let mut response = Json(json!({ "success": true })).into_response();
    let secure = request_is_https(&headers);
    if let Ok(v) = axum::http::HeaderValue::from_str(&build_clear_auth_cookie(secure)) {
        response.headers_mut().append(axum::http::header::SET_COOKIE, v);
    }
    response
}

/// 鉴权中间件：从 Authorization header 解析 JWT，注入 CurrentUser
pub async fn auth_middleware(
    State(state): State<Arc<AppState>>,
    mut req: axum::http::Request<axum::body::Body>,
    next: Next,
) -> Result<impl IntoResponse, AppError> {
    // 取值顺序：**Cookie 优先**（浏览器路径，httpOnly 防 XSS 窃取），
    // 回退 `Authorization: Bearer`（CLI / IM 桥 / 测试脚本等非浏览器调用方）。
    // 两条路径最终都走同一个 `verify_token`，安全强度一致。
    let token = extract_token(req.headers())
        .ok_or_else(|| AppError::Unauthorized("未登录".into()))?;

    let claims = verify_token(&token, &state.jwt_secret)?;

    let user = CurrentUser {
        id: claims.sub,
        username: claims.username,
        role: UserRole::from(claims.role),
    };

    req.extensions_mut().insert(user);

    Ok(next.run(req).await)
}

/// 从请求头提取 JWT：先 Cookie，再 `Authorization: Bearer`。
///
/// 抽成纯函数便于单测覆盖两种来源与优先级。
pub fn extract_token(headers: &axum::http::HeaderMap) -> Option<String> {
    if let Some(cookie) = headers.get("cookie").and_then(|v| v.to_str().ok()) {
        if let Some(tok) = crate::remote::gate::read_cookie(Some(cookie), AUTH_COOKIE_NAME) {
            if !tok.is_empty() {
                return Some(tok);
            }
        }
    }
    headers
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|s| s.to_string())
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

    // ── httpOnly Cookie（JWT 防 XSS 窃取） ──

    fn headers_with(pairs: &[(&str, &str)]) -> axum::http::HeaderMap {
        let mut h = axum::http::HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                axum::http::HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    #[test]
    fn auth_cookie_is_httponly_and_samesite_strict() {
        let c = build_auth_cookie("tok123", false);
        assert!(c.contains("HttpOnly"), "必须 HttpOnly（否则 JS 可读，失去防 XSS 意义）");
        assert!(c.contains("SameSite=Strict"), "必须 SameSite=Strict 抵御 CSRF");
        assert!(c.contains("supertool_auth=tok123"));
        assert!(c.contains("Max-Age=604800"), "7 天有效期");
    }

    #[test]
    fn secure_flag_follows_https_not_hardcoded() {
        // 本地 http 加 Secure 会让浏览器**直接丢弃** Cookie → 桌面端登录不上
        assert!(!build_auth_cookie("t", false).contains("Secure"));
        assert!(build_auth_cookie("t", true).contains("; Secure"));
    }

    #[test]
    fn clear_cookie_expires_immediately() {
        let c = build_clear_auth_cookie(true);
        assert!(c.contains("Max-Age=0"), "清除需立即失效");
        assert!(c.contains("HttpOnly"));
    }

    #[test]
    fn detects_https_behind_tunnel_and_proxy() {
        // 关键：Cloudflare 隧道在本机回连是明文 http，但公网段是 https。
        // 若判成非 https 就不下发 Secure Cookie → 公网 Cookie 可被明文窃取。
        assert!(request_is_https(&headers_with(&[("x-forwarded-proto", "https")])));
        assert!(request_is_https(&headers_with(&[("cf-visitor", "{\"scheme\":\"https\"}")])));
        assert!(request_is_https(&headers_with(&[("forwarded", "for=1.2.3.4;proto=https")])));
        // 明文请求不加 Secure
        assert!(!request_is_https(&headers_with(&[("x-forwarded-proto", "http")])));
        assert!(!request_is_https(&headers_with(&[])));
        // 大小写不敏感
        assert!(request_is_https(&headers_with(&[("X-Forwarded-Proto", "HTTPS")])));
    }

    #[test]
    fn extract_token_prefers_cookie_over_authorization() {
        // 浏览器走 Cookie；即便同时带了（可能陈旧的）Authorization，也以 Cookie 为准
        let h = headers_with(&[
            ("cookie", "supertool_auth=fromcookie; other=x"),
            ("authorization", "Bearer fromheader"),
        ]);
        assert_eq!(extract_token(&h), Some("fromcookie".into()));
    }

    #[test]
    fn extract_token_falls_back_to_bearer() {
        // CLI / IM 桥等非浏览器调用方仍走 Authorization
        let h = headers_with(&[("authorization", "Bearer clitoken")]);
        assert_eq!(extract_token(&h), Some("clitoken".into()));
    }

    #[test]
    fn extract_token_ignores_empty_cookie_and_bad_scheme() {
        // 空 Cookie 值不应挡住后面的 Authorization（否则登出后带空 Cookie 的请求全挂）
        let h = headers_with(&[
            ("cookie", "supertool_auth=; x=1"),
            ("authorization", "Bearer real"),
        ]);
        assert_eq!(extract_token(&h), Some("real".into()));
        // 非 Bearer 前缀不认
        assert_eq!(extract_token(&headers_with(&[("authorization", "Basic abc")])), None);
        assert_eq!(extract_token(&headers_with(&[])), None);
    }
}
