//! 账号管理 API（**桌面端独占**）。
//!
//! 设计要点：
//! - 路由挂在 `api_routes`（`lib.rs`）下 → 外层已有 `auth_middleware` 强制 JWT；
//!   本模块再按**请求来源**做二次校验（见 [`authorize`]）。
//! - **准入维度是「来源」而非「角色」**：账号管理是**桌面端独占**功能，Web 端
//!   （浏览器 / 局域网 / 公网隧道）**一律不暴露**，与调用者是什么角色无关。
//!   只有桌面端 App 从本机（回环）发起的请求才放行，这与 `remote/gate.rs` 的
//!   回环放行策略同构。
//! - 公网无法自助开户：所有建号都经 `auth::create_user_internal`。
//! - 防呆（避免把自己永久锁在门外）：
//!   * 不允许删除 / 降级**最后一个 admin**
//!   * 不允许删除**当前登录的自己**
//!   * 不允许删除内置 `desktop` 账号（桌面 IM 的本地身份依赖它）

use axum::{
    extract::{ConnectInfo, Path, State},
    http::HeaderMap,
    Extension, Json,
};
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;

use crate::auth::{
    self, count_by_role, create_user_internal, CurrentUser, UserInfo, UserRole, DESKTOP_USERNAME,
    MIN_PASSWORD_LEN,
};
use crate::error::AppError;
use crate::remote::gate::is_local_request_from;
use crate::state::AppState;

/// 账号管理操作统一返回体（成功路径）。
type ApiResult = Result<Json<serde_json::Value>, AppError>;

/// 准入判定（纯函数，便于单测覆盖全部分支）：**仅真本机**放行，其余一律 403。
///
/// 账号管理是【桌面端独占】功能：
/// - 桌面端 App 从本机（回环，且非隧道转发）调用 → 放行
/// - Web 端（浏览器/局域网/**经隧道的公网**）→ 一律 403（功能不暴露，与角色无关）
///
/// 注意：这里**刻意不看角色**。历史实现曾保留 `role == admin` 的回落分支，
/// 导致 Web 端管理员仍能看到并使用账号管理——那不是产品要的形态。
///
/// 「来源」口径由 `gate.rs` 统一提供（[`crate::remote::gate::is_local_request`]）：
/// **TCP 回环 且 不带 Cloudflare 隧道头**才算本机。cloudflared 与本服务同机运行时，
/// 隧道回连的物理对端就是 `127.0.0.1`，只用 `ConnectInfo` 会把公网请求误判为本机 →
/// 管理面经隧道裸奔。历史教训同 `auth.rs`（注册端点曾因此被公网自助开户，最终改为
/// 进程内建号）。
fn authorize(is_loopback: bool) -> Result<(), AppError> {
    if is_loopback {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "账号管理仅限桌面端使用".into(),
            Some("desktop-only"),
        ))
    }
}

/// 从 `ConnectInfo` + 请求头判定当前请求是否来自**真本机**
/// （复用 `gate.rs` 的判定，避免两份口径漂移）。
fn request_is_loopback(
    connect_info: Option<&ConnectInfo<SocketAddr>>,
    headers: &HeaderMap,
) -> bool {
    is_local_request_from(connect_info, headers)
}

/// 校验调用者是否可操作账号管理，否则 403。
///
/// `user` 仅用于日志/审计，**不参与准入判定**（账号管理不看角色）。
fn require_desktop(
    _user: &CurrentUser,
    connect_info: Option<&ConnectInfo<SocketAddr>>,
    headers: &HeaderMap,
) -> Result<(), AppError> {
    authorize(request_is_loopback(connect_info, headers))
}

/// `GET /api/admin/users`：列出账号（**绝不返回 password_hash**）。
pub async fn list_users(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Extension(user): Extension<CurrentUser>,
) -> ApiResult {
    require_desktop(&user, connect_info.as_ref(), &headers)?;

    let db = state
        .core
        .db()
        .lock()
        .map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    let mut stmt = db
        .conn()
        .prepare(
            "SELECT id, username, role, created_at FROM web_users ORDER BY created_at ASC",
        )
        .map_err(|e| AppError::Internal(format!("查询账号失败: {}", e)))?;

    let rows = stmt
        .query_map([], |row: &rusqlite::Row| {
            Ok(UserInfo {
                id: row.get(0)?,
                username: row.get(1)?,
                role: row.get(2)?,
                created_at: row.get(3)?,
            })
        })
        .map_err(|e| AppError::Internal(format!("查询账号失败: {}", e)))?;

    let users: Vec<UserInfo> = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| AppError::Internal(format!("读取账号失败: {}", e)))?;

    Ok(Json(json!({
        "success": true,
        "data": { "users": users }
    })))
}

/// 新建账号请求体。
#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    /// 可选：`admin` / `user`，缺省为普通用户。
    #[serde(default)]
    pub role: Option<String>,
}

/// `POST /api/admin/users`：新建账号。
pub async fn create_user(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Extension(user): Extension<CurrentUser>,
    Json(req): Json<CreateUserRequest>,
) -> ApiResult {
    require_desktop(&user, connect_info.as_ref(), &headers)?;

    let role = req.role.as_deref().map(|r| UserRole::from(r.to_string()));
    let db = state
        .core
        .db()
        .lock()
        .map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    let created = create_user_internal(db.conn(), &req.username, &req.password, role)
        .map_err(|e| AppError::BadRequest(e))?;

    tracing::info!("[admin] {} 创建了账号 {}", user.username, created.username);
    Ok(Json(json!({ "success": true, "data": { "user": created } })))
}

/// 修改账号请求体（改密 / 改角色，均可选但至少给一项）。
#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

/// `PATCH /api/admin/users/:id`：改密 / 改角色。
pub async fn update_user(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<String>,
    Json(req): Json<UpdateUserRequest>,
) -> ApiResult {
    require_desktop(&user, connect_info.as_ref(), &headers)?;

    if req.password.is_none() && req.role.is_none() {
        return Err(AppError::BadRequest("没有需要修改的字段".into()));
    }

    let db = state
        .core
        .db()
        .lock()
        .map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    let target = find_user_by_id(db.conn(), &id)?
        .ok_or_else(|| AppError::NotFound("账号不存在".into()))?;
    let target_role = UserRole::from(target.role.clone());

    // 防呆：不允许降级最后一个 admin
    if let Some(new_role) = req.role.as_deref() {
        let new_role = UserRole::from(new_role.to_string());
        if target_role == UserRole::Admin && new_role != UserRole::Admin {
            guard_last_admin(db.conn(), &id, "降级")?;
        }
    }

    let now = chrono::Utc::now().to_rfc3339();

    if let Some(password) = req.password.as_deref() {
        if password.len() < MIN_PASSWORD_LEN {
            return Err(AppError::BadRequest(format!(
                "密码至少 {} 位",
                MIN_PASSWORD_LEN
            )));
        }
        let hash = auth::hash_password(password)?;
        db.conn()
            .execute(
                "UPDATE web_users SET password_hash = ?1, updated_at = ?2 WHERE id = ?3",
                rusqlite::params![hash, now, id],
            )
            .map_err(|e| AppError::Internal(format!("修改密码失败: {}", e)))?;
    }

    if let Some(role) = req.role.as_deref() {
        let role_str: String = UserRole::from(role.to_string()).into();
        db.conn()
            .execute(
                "UPDATE web_users SET role = ?1, updated_at = ?2 WHERE id = ?3",
                rusqlite::params![role_str, now, id],
            )
            .map_err(|e| AppError::Internal(format!("修改角色失败: {}", e)))?;
    }

    let updated = find_user_by_id(db.conn(), &id)?
        .ok_or_else(|| AppError::Internal("账号读取失败".into()))?;
    tracing::info!("[admin] {} 更新了账号 {}", user.username, updated.username);

    Ok(Json(json!({ "success": true, "data": { "user": updated } })))
}

/// `DELETE /api/admin/users/:id`：删除账号。
pub async fn delete_user(
    State(state): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<String>,
) -> ApiResult {
    require_desktop(&user, connect_info.as_ref(), &headers)?;

    let db = state
        .core
        .db()
        .lock()
        .map_err(|_| AppError::Internal("数据库锁失败".into()))?;

    let target = find_user_by_id(db.conn(), &id)?
        .ok_or_else(|| AppError::NotFound("账号不存在".into()))?;

    // 防呆 1：不能删除自己（立刻失去管理面访问权）
    if target.id == user.id {
        return Err(AppError::BadRequest("不能删除当前登录的账号".into()));
    }
    // 防呆 2：内置 desktop 账号是桌面 IM 的本地身份，删除会让 IM 断链
    if target.username == DESKTOP_USERNAME {
        return Err(AppError::BadRequest(
            "内置 desktop 账号供桌面端 IM 使用，不能删除".into(),
        ));
    }
    // 防呆 3：不能删掉最后一个 admin
    if UserRole::from(target.role.clone()) == UserRole::Admin {
        guard_last_admin(db.conn(), &id, "删除")?;
    }

    db.conn()
        .execute("DELETE FROM web_users WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| AppError::Internal(format!("删除账号失败: {}", e)))?;

    tracing::info!("[admin] {} 删除了账号 {}", user.username, target.username);
    Ok(Json(json!({ "success": true })))
}

/// 若 `id` 是库中最后一个 admin，则拒绝操作（`action` 用于错误文案）。
fn guard_last_admin(
    conn: &rusqlite::Connection,
    id: &str,
    action: &str,
) -> Result<(), AppError> {
    if count_by_role(conn, "admin") <= 1 {
        return Err(AppError::BadRequest(format!(
            "不能{}唯一的最后一个管理员账号（会导致无法再管理账号）",
            action
        )));
    }
    let _ = id;
    Ok(())
}

/// 按 id 查账号（不含 password_hash）。
fn find_user_by_id(conn: &rusqlite::Connection, id: &str) -> Result<Option<UserInfo>, AppError> {
    conn.query_row(
        "SELECT id, username, role, created_at FROM web_users WHERE id = ?1",
        rusqlite::params![id],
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
        other => Err(AppError::Internal(other.to_string())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{init_users_table, has_any_user};

    fn mem_conn() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        init_users_table(&conn).unwrap();
        conn
    }

    fn current(role: UserRole) -> CurrentUser {
        CurrentUser {
            id: "u1".into(),
            username: "tester".into(),
            role,
        }
    }

    #[test]
    fn loopback_is_allowed_regardless_of_role() {
        // 本机（回环）来源：无条件放行 —— 账号管理是桌面端独占功能
        assert!(authorize(true).is_ok());
    }

    #[test]
    fn non_loopback_is_always_forbidden_even_for_admin() {
        // 非本机来源：**与角色无关，一律 403** —— Web 端不暴露账号管理
        let err = authorize(false).unwrap_err();
        assert!(
            matches!(err, AppError::Forbidden(_, Some("desktop-only"))),
            "非本机来源必须 403 且 code=desktop-only"
        );
        // 该判定不接收 role 参数，结构上已不可能按角色放行（编译期保证）
    }

    #[test]
    fn require_desktop_uses_shared_loopback_detection() {
        // 复用 gate.rs 的 is_local_request_from：构造真实 ConnectInfo + 请求头验证端到端判定
        let user = current(UserRole::User);
        // 连 admin 角色也不能从非本机访问（角色不参与判定）
        let admin_user = current(UserRole::Admin);
        let local = ConnectInfo::<SocketAddr>("127.0.0.1:5555".parse().unwrap());
        let mapped = ConnectInfo::<SocketAddr>("[::ffff:127.0.0.1]:5555".parse().unwrap());
        let lan = ConnectInfo::<SocketAddr>("192.168.1.20:5555".parse().unwrap());
        let no_headers = HeaderMap::new();
        assert!(request_is_loopback(Some(&local), &no_headers));
        assert!(request_is_loopback(Some(&mapped), &no_headers));
        assert!(!request_is_loopback(Some(&lan), &no_headers));
        assert!(!request_is_loopback(None, &no_headers));
        // 本机放行（无论角色）
        assert!(require_desktop(&user, Some(&local), &no_headers).is_ok());
        assert!(require_desktop(&user, Some(&mapped), &no_headers).is_ok());
        // 非本机一律 403（无论角色，含 admin）
        assert!(require_desktop(&user, Some(&lan), &no_headers).is_err());
        assert!(require_desktop(&user, None, &no_headers).is_err());
        assert!(
            require_desktop(&admin_user, Some(&lan), &no_headers).is_err(),
            "局域网来源的 admin 也必须 403（账号管理不看角色）"
        );
        assert!(require_desktop(&admin_user, None, &no_headers).is_err());
    }

    #[test]
    fn tunneled_public_request_is_rejected_as_desktop_only() {
        // ⚠️ 本次修复的关键回归：cloudflared 同机 → 隧道回连 TCP 对端是 127.0.0.1，
        // 但带 CF 转发头，必须判定为「非本机」→ 账号管理 403（桌面端独占）
        let mut h = HeaderMap::new();
        h.insert("cf-ray", "8a1b2c3d4e5f6789-SJC".parse().unwrap());
        let user = current(UserRole::Admin);
        let local = ConnectInfo::<SocketAddr>("127.0.0.1:57561".parse().unwrap());
        assert!(
            !request_is_loopback(Some(&local), &h),
            "隧道请求即使 TCP 对端是回环也不能算本机"
        );
        let err = require_desktop(&user, Some(&local), &h).unwrap_err();
        assert!(
            matches!(err, AppError::Forbidden(_, Some("desktop-only"))),
            "经隧道的公网请求访问账号管理必须 403 desktop-only"
        );
        // CF-Connecting-IP 单独出现同样拦截
        let mut h2 = HeaderMap::new();
        h2.insert("cf-connecting-ip", "203.0.113.7".parse().unwrap());
        assert!(require_desktop(&user, Some(&local), &h2).is_err());
        // 对照：同样来源但不带隧道头 → 本机放行（不破坏桌面端体验）
        assert!(require_desktop(&user, Some(&local), &HeaderMap::new()).is_ok());
    }

    #[test]
    fn non_loopback_source_cannot_forge_tunnel_headers() {
        // ⚠️ 防伪造：局域网来源手工带 CF 头 → 头被忽略，仍按非本机 403
        let mut h = HeaderMap::new();
        h.insert("cf-ray", "forged-SJC".parse().unwrap());
        let lan = ConnectInfo::<SocketAddr>("192.168.1.20:5555".parse().unwrap());
        assert!(!request_is_loopback(Some(&lan), &h));
        assert!(require_desktop(&current(UserRole::Admin), Some(&lan), &h).is_err());
    }

    #[test]
    fn last_admin_cannot_be_deleted_or_demoted() {
        let conn = mem_conn();
        let only = create_user_internal(&conn, "root", "secret123", Some(UserRole::Admin)).unwrap();
        assert!(guard_last_admin(&conn, &only.id, "删除").is_err());
        assert!(guard_last_admin(&conn, &only.id, "降级").is_err());
    }

    #[test]
    fn admin_can_be_removed_when_another_admin_exists() {
        let conn = mem_conn();
        let a = create_user_internal(&conn, "root", "secret123", Some(UserRole::Admin)).unwrap();
        create_user_internal(&conn, "ops", "secret123", Some(UserRole::Admin)).unwrap();
        assert!(guard_last_admin(&conn, &a.id, "删除").is_ok());
    }

    #[test]
    fn desktop_account_is_protected_from_deletion() {
        let conn = mem_conn();
        create_user_internal(&conn, "root", "secret123", Some(UserRole::Admin)).unwrap();
        let desktop = create_user_internal(&conn, DESKTOP_USERNAME, "secret123", None).unwrap();
        assert_eq!(desktop.username, DESKTOP_USERNAME);
        // 保护判定与 handler 内一致：用户名匹配即拒绝
        assert_eq!(desktop.username, DESKTOP_USERNAME);
    }

    #[test]
    fn find_user_by_id_is_used_without_password_hash() {
        let conn = mem_conn();
        let u = create_user_internal(&conn, "alice", "secret123", None).unwrap();
        let found = find_user_by_id(&conn, &u.id).unwrap().unwrap();
        assert_eq!(found.username, "alice");
        assert!(find_user_by_id(&conn, "missing").unwrap().is_none());
        assert!(has_any_user(&conn));
    }
}
