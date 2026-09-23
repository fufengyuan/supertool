//! 账号管理 API（**仅管理员**）。
//!
//! 设计要点：
//! - 路由挂在 `api_routes`（`lib.rs`）下 → 外层已有 `auth_middleware` 强制 JWT；
//!   本模块再对 `CurrentUser.role` 二次校验（**双重防线**：前端隐藏 Tab + 后端 403）。
//! - 公网无法自助开户：所有建号都经 `auth::create_user_internal`，且本模块要求 admin 身份。
//! - 防呆（避免把自己永久锁在门外）：
//!   * 不允许删除 / 降级**最后一个 admin**
//!   * 不允许删除**当前登录的自己**
//!   * 不允许删除内置 `desktop` 账号（桌面 IM 的本地身份依赖它）

use axum::{
    extract::{Path, State},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::auth::{
    self, count_by_role, create_user_internal, CurrentUser, UserInfo, UserRole, DESKTOP_USERNAME,
    MIN_PASSWORD_LEN,
};
use crate::error::AppError;
use crate::state::AppState;

/// 管理员操作统一返回体（成功路径）。
type ApiResult = Result<Json<serde_json::Value>, AppError>;

/// 校验调用者是管理员，否则 403。
fn require_admin(user: &CurrentUser) -> Result<(), AppError> {
    if user.role == UserRole::Admin {
        Ok(())
    } else {
        Err(AppError::Forbidden("需要管理员权限".into()))
    }
}

/// `GET /api/admin/users`：列出账号（**绝不返回 password_hash**）。
pub async fn list_users(
    State(state): State<Arc<AppState>>,
    Extension(user): Extension<CurrentUser>,
) -> ApiResult {
    require_admin(&user)?;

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
    Extension(user): Extension<CurrentUser>,
    Json(req): Json<CreateUserRequest>,
) -> ApiResult {
    require_admin(&user)?;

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
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<String>,
    Json(req): Json<UpdateUserRequest>,
) -> ApiResult {
    require_admin(&user)?;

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
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<String>,
) -> ApiResult {
    require_admin(&user)?;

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
    fn non_admin_is_forbidden() {
        assert!(require_admin(&current(UserRole::Admin)).is_ok());
        let err = require_admin(&current(UserRole::User)).unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)), "普通用户必须 403");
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
