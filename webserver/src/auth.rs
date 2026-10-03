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
    /// 二次验证码（用户已启用 TOTP 时必填，否则登录返回 401 + `totpRequired`）。
    ///
    /// 命名用 camelCase 对齐前端；`serde(default)` 保证未启用 TOTP 的老客户端
    /// 不带该字段也能登录。
    #[serde(default, rename = "totpCode")]
    pub totp_code: Option<String>,
    /// 一次性恢复码（TOTP 设备丢失时使用，与 `totp_code` 二选一）。
    #[serde(default, rename = "recoveryCode")]
    pub recovery_code: Option<String>,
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

/// URL 百分号编码（otpauth 链接的 label/issuer 必须编码，
/// 否则用户名含 `:`、`@` 等字符会让二维码解析出错）。
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// 判定请求来源类别（审计用）。
///
/// 复用门控模块的判定（TCP 回环 **且** 不带 Cloudflare 注入头才算本机），
/// 避免"审计说本机、门控说公网"的不一致 —— 那会让审计日志失去可信度。
pub fn source_kind_of(
    connect_info: Option<&ConnectInfo<SocketAddr>>,
    headers: &axum::http::HeaderMap,
) -> String {
    let loopback = crate::remote::gate::is_loopback_addr(connect_info.map(|c| &c.0));
    if crate::remote::gate::is_tunneled_public(loopback, headers) {
        "tunnel".to_string()
    } else if loopback {
        "local".to_string()
    } else {
        "lan".to_string()
    }
}

/// 解析「用于审计的真实客户端 IP」。
///
/// **为什么不能直接用 `client_ip`**：隧道场景下 TCP 对端恒为 `127.0.0.1`
/// （cloudflared 同机回连），记下来等于全部公网用户在审计里都是本机 ——
/// 那审计就完全失去了「谁在什么时候从哪登录」的价值。
/// 真实 IP 在 `CF-Connecting-IP` / `X-Forwarded-For` 里。
///
/// **安全前提**：转发头**仅在 TCP 对端确为回环时采信**（与门控、限流同一原则），
/// 否则直连者可以伪造 IP 污染审计日志。
fn audit_source_ip(
    connect_info: Option<&ConnectInfo<SocketAddr>>,
    headers: &axum::http::HeaderMap,
) -> String {
    let loopback = crate::remote::gate::is_loopback_addr(connect_info.map(|c| &c.0));
    if loopback {
        for name in ["cf-connecting-ip", "x-forwarded-for"] {
            if let Some(v) = headers.get(name).and_then(|v| v.to_str().ok()) {
                let first = v.split(',').next().unwrap_or("").trim();
                if !first.is_empty() {
                    return first.to_string();
                }
            }
        }
    }
    client_ip(connect_info.map(|c| &c.0))
}

/// 写一条登录审计。
///
/// **永不阻塞登录**：审计写库失败只记日志。把审计当"必须成功"会让磁盘满/表锁
/// 时用户直接登不进来 —— 安全审计不该反过来变成可用性风险。
fn audit_login(
    state: &Arc<AppState>,
    ip: &str,
    source_kind: &str,
    username: &str,
    success: bool,
    reason: &str,
) {
    let result = if success {
        format!("success:{}", reason)
    } else {
        format!("failure:{}", reason)
    };
    if let Err(e) = state.core.record_audit_with_source(
        "web_user",
        username,
        "auth_login",
        // 不记录密码/验证码（哪怕脱敏后也不该留），只留判定结果
        "{}",
        "web",
        &result,
        0,
        ip,
        source_kind,
    ) {
        tracing::warn!("[审计] 登录事件写入失败: {}", e);
    }
}

/// 校验用户的 TOTP 动态码或恢复码。
///
/// 返回 `true` 表示通过。**密钥解密失败按不通过处理**：宁可让用户用恢复码，
/// 也不能因为解密异常而放行（那是安全漏洞）。
fn verify_user_totp(
    state: &Arc<AppState>,
    row: &supertool_core::db::user_totp::UserTotp,
    totp_code: Option<&str>,
    recovery_code: Option<&str>,
) -> bool {
    use supertool_core::logic::user_totp as totp;

    // 路径一：恢复码（TOTP 设备丢失时用）
    if let Some(code) = recovery_code.filter(|c| !c.trim().is_empty()) {
        return consume_recovery_code(state, row, code);
    }

    // 路径二：动态码
    let Some(code) = totp_code.filter(|c| !c.trim().is_empty()) else {
        return false;
    };
    let Ok(secret_plain) = crate::core_bridge::decrypt_secret(&state.core, &row.secret_encrypted)
    else {
        tracing::error!("[安全] TOTP 密钥解密失败，拒绝登录（user={}）", row.user_id);
        return false;
    };
    match totp::verify_code(
        &secret_plain,
        code,
        totp::DEFAULT_DIGITS,
        totp::DEFAULT_PERIOD,
        "SHA1",
        totp::DEFAULT_SKEW_STEPS,
    ) {
        Ok(true) => {
            // 记录使用时间（审计用；失败不影响登录结果）
            if let Ok(db) = state.core.db().lock() {
                let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                let _ = supertool_core::db::user_totp::touch_user_totp(db.conn(), &row.user_id, &now);
            }
            true
        }
        Ok(false) => false,
        Err(e) => {
            tracing::warn!("[安全] TOTP 校验异常（按不通过处理）: {}", e);
            false
        }
    }
}

/// 校验并**消耗**一个一次性恢复码。
///
/// 消耗语义很重要：恢复码是"一次性"的，用后必须从列表移除，否则被偷看一次
/// 就永远可用。
fn consume_recovery_code(
    state: &Arc<AppState>,
    row: &supertool_core::db::user_totp::UserTotp,
    input: &str,
) -> bool {
    use supertool_core::logic::user_totp as totp;

    let Some(encrypted) = row.recovery_codes_encrypted.as_deref() else {
        return false;
    };
    let Ok(json_plain) = crate::core_bridge::decrypt_secret(&state.core, encrypted) else {
        tracing::error!("[安全] 恢复码解密失败，拒绝登录（user={}）", row.user_id);
        return false;
    };
    let Ok(mut codes) = serde_json::from_str::<Vec<String>>(&json_plain) else {
        tracing::error!("[安全] 恢复码格式异常（user={}）", row.user_id);
        return false;
    };

    let target = totp::hash_recovery_code(input);
    let before = codes.len();
    codes.retain(|h| !totp::constant_time_eq(h, &target));
    if codes.len() == before {
        return false; // 没匹配上，不是有效恢复码
    }

    // 回写剩余恢复码（含登录时间）。失败只记日志：码本身已判定有效，
    // 不能因为回写失败就拒绝登录（否则用户会被卡住且无法自救）。
    if let Ok(db) = state.core.db().lock() {
        match serde_json::to_string(&codes) {
            Ok(remaining) => {
                match crate::core_bridge::encrypt_secret(&state.core, &remaining) {
                    Ok(enc) => {
                        let _ = supertool_core::db::user_totp::set_recovery_codes(
                            db.conn(),
                            &row.user_id,
                            Some(&enc),
                        );
                    }
                    Err(e) => tracing::error!("[安全] 恢复码回写加密失败: {}", e),
                }
            }
            Err(e) => tracing::error!("[安全] 恢复码序列化失败: {}", e),
        }
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let _ = supertool_core::db::user_totp::touch_user_totp(db.conn(), &row.user_id, &now);
    } else {
        tracing::error!("[安全] 数据库锁失败，恢复码未能消耗（user={}）", row.user_id);
    }
    true
}

/// 从 ConnectInfo 提取客户端 IP 字符串（拿不到则用占位符，仍可限流）
fn client_ip(addr: Option<&SocketAddr>) -> String {
    addr.map(|a| a.ip().to_string()).unwrap_or_else(|| "unknown".to_string())
}

// ==================== 用户登录二次验证（TOTP）管理 ====================

/// 首次绑定时的待确认密钥缓存：`user_id → (secret_base32, created_at)`。
///
/// **为什么不在生成时就落库**：绑定是两步（生成 → 用户扫码 → 输入一次动态码确认）。
/// 若第一步就写入 `user_totp` 并置 enabled，用户扫错码/没扫就直接进入"已启用但
/// 进不去"的死状态。故密钥先放内存，确认成功才落库。
static PENDING_TOTP: std::sync::Mutex<
    Option<std::collections::HashMap<String, (String, std::time::Instant)>>,
> = std::sync::Mutex::new(None);

/// 待确认状态的存活时长（超时自动作废，避免内存长期挂着未确认密钥）。
const PENDING_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

fn pending_map() -> std::sync::MutexGuard<'static, Option<std::collections::HashMap<String, (String, std::time::Instant)>>> {
    PENDING_TOTP.lock().unwrap_or_else(|e| e.into_inner())
}

/// `GET /api/auth/totp/status`：查询当前用户的二次验证状态。
pub async fn totp_status_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
) -> Result<impl IntoResponse, AppError> {
    let row = crate::core_bridge::user_totp_of(&state, &user.id);
    Ok(Json(json!({
        "success": true,
        "data": {
            "enabled": row.as_ref().is_some_and(|r| r.enabled),
            "createdAt": row.as_ref().map(|r| r.created_at.clone()),
            "lastUsedAt": row.as_ref().and_then(|r| r.last_used_at.clone()),
            "recoveryCodesLeft": recovery_codes_left(&state, row.as_ref()),
        }
    })))
}

/// 剩余可用恢复码数量（解密失败时返回 0 —— 宁可报少不可报多）。
fn recovery_codes_left(state: &Arc<AppState>, row: Option<&supertool_core::db::user_totp::UserTotp>) -> usize {
    let Some(enc) = row.and_then(|r| r.recovery_codes_encrypted.as_deref()) else {
        return 0;
    };
    crate::core_bridge::decrypt_secret(&state.core, enc)
        .ok()
        .and_then(|j| serde_json::from_str::<Vec<String>>(&j).ok())
        .map(|v| v.len())
        .unwrap_or(0)
}

/// `POST /api/auth/totp/setup`：生成待绑定的 TOTP 密钥与 otpauth 链接。
///
/// 返回 `otpauthUrl` 供前端渲染二维码 —— 手机扫码即可加入认证器 App。
/// **此时尚未启用**，需再调 `/totp/enable` 并带上一次动态码确认。
pub async fn totp_setup_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
) -> Result<impl IntoResponse, AppError> {
    use supertool_core::logic::user_totp as totp;

    // 已启用时不允许重复 setup（须先 disable）——否则用户可能被自己搞丢原密钥
    if let Some(row) = crate::core_bridge::user_totp_of(&state, &user.id) {
        if row.enabled {
            return Err(AppError::BadRequest(
                "已启用二次验证，如需重置请先关闭".into(),
            ));
        }
    }

    let secret = totp::generate_secret();
    // otpauth 链接：label 用用户名，issuer 用 SuperTool（认证器 App 里显示的名字）
    let label = urlencode(&format!("SuperTool:{}", user.username));
    let issuer = urlencode("SuperTool");
    let otpauth = format!(
        "otpauth://totp/{}?secret={}&issuer={}&algorithm=SHA1&digits={}&period={}",
        label,
        secret,
        issuer,
        totp::DEFAULT_DIGITS,
        totp::DEFAULT_PERIOD
    );

    {
        let mut guard = pending_map();
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        // 顺手清理过期项，避免内存里长期挂着无人确认的密钥
        map.retain(|_, (_, at)| at.elapsed() < PENDING_TTL);
        map.insert(user.id.clone(), (secret.clone(), std::time::Instant::now()));
    }

    Ok(Json(json!({
        "success": true,
        "data": {
            // 密钥明文只在 setup 时返回一次：用户需要它手动录入认证器 App。
            // 它不落库（落库的是加密后的密文），且 enable 后不再返回。
            "secret": secret,
            "otpauthUrl": otpauth,
        }
    })))
}

/// `POST /api/auth/totp/enable`：用一次动态码确认绑定，成功后启用并返回恢复码。
pub async fn totp_enable_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
    Json(req): Json<TotpEnableRequest>,
) -> Result<impl IntoResponse, AppError> {
    use supertool_core::logic::user_totp as totp;

    let secret = {
        let mut guard = pending_map();
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        map.retain(|_, (_, at)| at.elapsed() < PENDING_TTL);
        map.get(&user.id).map(|(s, _)| s.clone())
    };
    let Some(secret) = secret else {
        return Err(AppError::BadRequest(
            "绑定已超时或未开始，请重新生成二维码".into(),
        ));
    };

    // 必须验证一次动态码：证明用户确实成功把密钥加进了认证器。
    // 否则用户可能扫了个坏码，之后自己被锁在外面。
    let ok = totp::verify_code(
        &secret,
        &req.code,
        totp::DEFAULT_DIGITS,
        totp::DEFAULT_PERIOD,
        "SHA1",
        totp::DEFAULT_SKEW_STEPS,
    )
    .unwrap_or(false);
    if !ok {
        return Err(AppError::BadRequest("动态码不正确，请确认认证器时间准确".into()));
    }

    // 生成恢复码（明文只此一次返回），落库存哈希
    let plain_codes = totp::generate_recovery_codes(8);
    let hashed: Vec<String> = plain_codes.iter().map(|c| totp::hash_recovery_code(c)).collect();
    let hashed_json = serde_json::to_string(&hashed)
        .map_err(|e| AppError::Internal(format!("恢复码序列化失败: {}", e)))?;
    let enc_codes = crate::core_bridge::encrypt_secret(&state.core, &hashed_json)
        .map_err(|e| AppError::Internal(format!("恢复码加密失败: {}", e)))?;
    let enc_secret = crate::core_bridge::encrypt_secret(&state.core, &secret)
        .map_err(|e| AppError::Internal(format!("密钥加密失败: {}", e)))?;

    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    {
        let db = state
            .core
            .db()
            .lock()
            .map_err(|_| AppError::Internal("数据库锁失败".into()))?;
        supertool_core::db::user_totp::upsert_user_totp(
            db.conn(),
            &supertool_core::db::user_totp::UserTotp {
                user_id: user.id.clone(),
                secret_encrypted: enc_secret,
                enabled: true,
                created_at: now,
                last_used_at: None,
                recovery_codes_encrypted: Some(enc_codes),
            },
        )
        .map_err(|e| AppError::Internal(format!("保存失败: {}", e)))?;
    }

    // 已启用 → 清掉待确认缓存
    if let Some(map) = pending_map().as_mut() {
        map.remove(&user.id);
    }

    if let Err(e) = state.core.record_audit_with_source(
        "web_user",
        &user.username,
        "totp_enable",
        "{}",
        "web",
        "success",
        0,
        "",
        "self",
    ) {
        tracing::warn!("[审计] TOTP 启用写入失败: {}", e);
    }

    Ok(Json(json!({
        "success": true,
        "data": {
            "recoveryCodes": plain_codes,
            // 明确提示前端必须让用户抄下来 —— 这句是产品语义的一部分
            "notice": "恢复码仅显示这一次，请立即保存到安全处；忘记密码且丢失设备时用它登录"
        }
    })))
}

/// `POST /api/auth/totp/disable`：关闭二次验证。
///
/// **要求同时提供密码与一次动态码/恢复码**：仅凭已登录会话就能关掉二次验证，
/// 会让"会话被劫持"直接升级为"永久失去二次保护"。
pub async fn totp_disable_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
    Json(req): Json<TotpDisableRequest>,
) -> Result<impl IntoResponse, AppError> {
    // 校验密码
    let password_hash = {
        let db = state
            .core
            .db()
            .lock()
            .map_err(|_| AppError::Internal("数据库锁失败".into()))?;
        db.conn()
            .query_row(
                "SELECT password_hash FROM web_users WHERE id = ?1",
                rusqlite::params![user.id],
                |row| row.get::<_, String>(0),
            )
            .map_err(|_| AppError::Unauthorized("账号不存在".into()))?
    };
    if !verify_password(&req.password, &password_hash) {
        return Err(AppError::Unauthorized("密码错误".into()));
    }

    // 校验动态码或恢复码（二者之一）
    let row = crate::core_bridge::user_totp_of(&state, &user.id);
    let Some(row) = row else {
        return Err(AppError::BadRequest("尚未启用二次验证".into()));
    };
    if !verify_user_totp(&state, &row, req.code.as_deref(), req.recovery_code.as_deref()) {
        return Err(AppError::BadRequest("验证码或恢复码不正确".into()));
    }

    {
        let db = state
            .core
            .db()
            .lock()
            .map_err(|_| AppError::Internal("数据库锁失败".into()))?;
        supertool_core::db::user_totp::delete_user_totp(db.conn(), &user.id)
            .map_err(|e| AppError::Internal(format!("关闭失败: {}", e)))?;
    }

    if let Err(e) = state.core.record_audit_with_source(
        "web_user",
        &user.username,
        "totp_disable",
        "{}",
        "web",
        "success",
        0,
        "",
        "self",
    ) {
        tracing::warn!("[审计] TOTP 关闭写入失败: {}", e);
    }

    Ok(Json(json!({ "success": true })))
}

/// 请求体：确认绑定。
#[derive(Debug, Deserialize)]
pub struct TotpEnableRequest {
    pub code: String,
}

/// 请求体：关闭二次验证（需密码 + 验证码/恢复码）。
#[derive(Debug, Deserialize)]
pub struct TotpDisableRequest {
    pub password: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, rename = "recoveryCode")]
    pub recovery_code: Option<String>,
}

/// `POST /api/auth/totp/recovery-codes`：重新生成恢复码（需密码 + 验证码）。
pub async fn totp_regen_recovery_handler(
    State(state): State<Arc<AppState>>,
    axum::Extension(user): axum::Extension<CurrentUser>,
    Json(req): Json<TotpDisableRequest>,
) -> Result<impl IntoResponse, AppError> {
    use supertool_core::logic::user_totp as totp;

    let password_hash = {
        let db = state
            .core
            .db()
            .lock()
            .map_err(|_| AppError::Internal("数据库锁失败".into()))?;
        db.conn()
            .query_row(
                "SELECT password_hash FROM web_users WHERE id = ?1",
                rusqlite::params![user.id],
                |row| row.get::<_, String>(0),
            )
            .map_err(|_| AppError::Unauthorized("账号不存在".into()))?
    };
    if !verify_password(&req.password, &password_hash) {
        return Err(AppError::Unauthorized("密码错误".into()));
    }

    let row = crate::core_bridge::user_totp_of(&state, &user.id);
    let Some(row) = row.filter(|r| r.enabled) else {
        return Err(AppError::BadRequest("尚未启用二次验证".into()));
    };
    if !verify_user_totp(&state, &row, req.code.as_deref(), None) {
        return Err(AppError::BadRequest("动态码不正确".into()));
    }

    let plain_codes = totp::generate_recovery_codes(8);
    let hashed: Vec<String> = plain_codes.iter().map(|c| totp::hash_recovery_code(c)).collect();
    let hashed_json = serde_json::to_string(&hashed)
        .map_err(|e| AppError::Internal(format!("序列化失败: {}", e)))?;
    let enc = crate::core_bridge::encrypt_secret(&state.core, &hashed_json)
        .map_err(|e| AppError::Internal(format!("加密失败: {}", e)))?;

    {
        let db = state
            .core
            .db()
            .lock()
            .map_err(|_| AppError::Internal("数据库锁失败".into()))?;
        supertool_core::db::user_totp::set_recovery_codes(db.conn(), &user.id, Some(&enc))
            .map_err(|e| AppError::Internal(format!("保存失败: {}", e)))?;
    }

    Ok(Json(json!({
        "success": true,
        "data": { "recoveryCodes": plain_codes }
    })))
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
        // 限流拦截**必须审计**：这是暴力破解最典型的信号，
        // 不记下来运维就看不到「有人在爆破我的公网入口」。
        audit_login(
            &state,
            &audit_source_ip(connect_info.as_ref(), &headers),
            &source_kind_of(connect_info.as_ref(), &headers),
            &req.username,
            false,
            "rate_limited",
        );
        return Err(AppError::TooManyRequests(
            "尝试过于频繁，请稍后再试".into(),
        ));
    }

    // ⚠️ 查询用户后**必须立刻释放数据库锁**（用块作用域）。
    //
    // 原因：后续的 TOTP 校验（`verify_user_totp` / `consume_recovery_code`）
    // 也会去 lock 同一把 `std::sync::Mutex`，而它**不可重入** —— 持有锁再取
    // 会永久死锁（实测表现：进程活着但 HTTP 请求全部超时）。
    let (user_id, username, password_hash, role, created_at) = {
        let db = state
            .core
            .db()
            .lock()
            .map_err(|_| AppError::Internal("数据库锁失败".into()))?;
        db.conn()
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
                audit_login(&state, &audit_source_ip(connect_info.as_ref(), &headers), &source_kind_of(connect_info.as_ref(), &headers), &req.username, false, "unknown_user");
                AppError::Unauthorized("用户名或密码错误".into())
            })?
    }; // ← 锁在此释放

    if !verify_password(&req.password, &password_hash) {
        // 密码错误 → 计入失败限流
        state.login_limiter.check_and_record(&ip_key);
        state.login_limiter.check_and_record(&user_key);
        audit_login(&state, &audit_source_ip(connect_info.as_ref(), &headers), &source_kind_of(connect_info.as_ref(), &headers), &username, false, "bad_password");
        return Err(AppError::Unauthorized("用户名或密码错误".into()));
    }

    // ── 二次验证（TOTP）──
    // 密码正确后再校验动态码：顺序很重要 —— 若先要动态码，攻击者可用它做
    // 「这个用户有没有启用 TOTP」的探测（错误信息不同）；且密码错误的请求
    // 不该消耗用户的 TOTP 尝试。
    let totp_row = crate::core_bridge::user_totp_of(&state, &user_id);
    let totp_enabled = totp_row.as_ref().is_some_and(|t| t.enabled);
    if totp_enabled {
        let Some(row) = totp_row.as_ref() else {
            return Err(AppError::Internal("二次验证状态异常".into()));
        };
        let ok = verify_user_totp(&state, row, req.totp_code.as_deref(), req.recovery_code.as_deref());
        if !ok {
            // 计入限流：防止暴力猜 6 位码（100 万种，不限速约 1 小时可穷举）
            state.login_limiter.check_and_record(&ip_key);
            state.login_limiter.check_and_record(&user_key);
            audit_login(&state, &audit_source_ip(connect_info.as_ref(), &headers), &source_kind_of(connect_info.as_ref(), &headers), &username, false, "totp_failed");
            // 区分「缺码」与「码错」：前者前端要弹输入框，后者要提示重试。
            // 注意这不构成用户枚举 —— 能走到这里说明密码已经对了。
            if req.totp_code.is_none() && req.recovery_code.is_none() {
                return Err(AppError::TotpRequired("请输入二次验证码".into()));
            }
            return Err(AppError::Unauthorized("二次验证码错误".into()));
        }
    }

    // 登录成功 → 清空该用户名的失败计数（不影响 IP 计数，防单账号爆破）
    state.login_limiter.reset(&user_key);
    audit_login(&state, &audit_source_ip(connect_info.as_ref(), &headers), &source_kind_of(connect_info.as_ref(), &headers), &username, true, "ok");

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
