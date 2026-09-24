//! 账号管理命令层（桌面端 IPC 与 Web 端共用同一份业务实现）。
//!
//! ## 为什么在 core
//!
//! 桌面端「账号管理」原先经 HTTP 调本机 Web 服务（`/api/admin/users`），
//! 违反分层：桌面端不该用 HTTP 回环调用自己的服务，且桌面端主 token
//! （`supertool_token`）为空 → 必然 401。正确路径是 **Tauri IPC**：
//!
//! ```text
//! 桌面端前端 → invoke('account_list_users') → tauri 薄壳 → core（本模块） → DB
//! ```
//!
//! 逻辑落 core 后，Web 端不再需要 `/api/admin/*` 路由（已删除），
//! 「账号逻辑只有一份」由结构保证。
//!
//! ## 防呆（避免把自己永久锁在门外）
//!
//! 在 core 层保留（与入口无关，IPC/Web 都要遵守）：
//! - 不允许删除内置 `desktop` 账号（桌面 IM 的本地身份依赖它）
//! - 不允许删除 / 降级**最后一个 admin**（会导致无法再管理账号）
//! - 密码 ≥ [`MIN_PASSWORD_LEN`] 位、用户名非空、用户名不重复
//!
//! **刻意不做**「不能删除当前登录的自己」：IPC 场景没有「当前登录用户」概念
//! （桌面端本身就是本机高权限），core 层若校验它就得依赖 JWT/CurrentUser，
//! 反而破坏分层。该约束由前端 UI 以「禁用删除按钮」的形式提示（体验层，非安全边界）。
//!
//! ## DB 访问与事件
//!
//! 本模块同时供 **Tauri IPC**（无 HTTP 层）与 **HTTP dispatch**（web 端 `/api/invoke`）
//! 调用，因此不持有 `State<AppState>`，而是通过 [`AccountDb`] 抽象拿到连接：
//! - `CoreService` 实现该 trait（Tauri State / AppState.core 都是它）
//! - webserver 侧用 `AccountDbHandle`（包 `Arc<Mutex<&Database>>`）实现，避免
//!   与 `state.core` 争同一把锁导致死锁

use serde_json::{json, Value};

use crate::db::web_users::{self, UserInfo, UserRole, DESKTOP_USERNAME, MIN_PASSWORD_LEN};

/// 账号命令所需的数据库访问抽象（在锁保护下提供只读/可写连接）。
///
/// 用 trait 而非直接传 `&CoreService`，是为了让 HTTP 层能复用
/// `AppState` 已有的 `Arc<Mutex<Database>>` 而不二次加锁（见 webserver dispatch）。
pub trait AccountDb {
    /// 只读访问（实现方可加锁）。
    fn with_conn<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String>;
    /// 可写访问（实现方可加锁）。
    fn with_conn_mut<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String>;
}

// ============ 查询 ============

/// 列出全部账号（用户名/角色/创建时间，**绝不返回 password_hash**）。
pub async fn account_list_users(db: &impl AccountDb) -> Result<Value, String> {
    let users = db.with_conn(|conn| web_users::list_users(conn))??;
    Ok(json!({ "success": true, "data": { "users": users } }))
}

// ============ 新建 ============

/// 新建账号请求体。
#[derive(Debug, serde::Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    /// 可选：`admin` / `user`，缺省为普通用户。
    #[serde(default)]
    pub role: Option<String>,
}

/// 新建账号（`role` 缺省为普通用户）。
pub async fn account_create_user(
    db: &impl AccountDb,
    username: String,
    password: String,
    role: Option<String>,
) -> Result<Value, String> {
    let role = role.as_deref().map(|r| UserRole::from(r.to_string()));
    let created = db.with_conn_mut(|conn| {
        web_users::create_user_internal(conn, &username, &password, role)
    })??;
    Ok(json!({ "success": true, "data": { "user": created } }))
}

// ============ 修改 ============

/// 修改账号请求体（改密 / 改角色，均可选但至少给一项）。
#[derive(Debug, serde::Deserialize)]
pub struct UpdateUserRequest {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

/// 改密 / 改角色（至少给一项）。
pub async fn account_update_user(
    db: &impl AccountDb,
    id: String,
    password: Option<String>,
    role: Option<String>,
) -> Result<Value, String> {
    if password.is_none() && role.is_none() {
        return Err("没有需要修改的字段".into());
    }

    // 密码长度先校验（避免先写库再报错）
    if let Some(pwd) = password.as_deref() {
        if pwd.len() < MIN_PASSWORD_LEN {
            return Err(format!("密码至少 {} 位", MIN_PASSWORD_LEN));
        }
    }

    let updated = db.with_conn_mut(|conn| -> Result<UserInfo, String> {
        let target =
            web_users::find_user_by_id(conn, &id)?.ok_or_else(|| "账号不存在".to_string())?;
        let target_role = UserRole::from(target.role.clone());

        // 防呆：不允许降级最后一个 admin
        if let Some(new_role) = role.as_deref() {
            let new_role = UserRole::from(new_role.to_string());
            if target_role == UserRole::Admin && new_role != UserRole::Admin {
                guard_last_admin(conn, "降级")?;
            }
        }

        if let Some(pwd) = password.as_deref() {
            web_users::update_password_hash(conn, &id, pwd)?;
        }
        if let Some(new_role) = role.as_deref() {
            let role_str: String = UserRole::from(new_role.to_string()).into();
            web_users::update_role(conn, &id, &role_str)?;
        }

        web_users::find_user_by_id(conn, &id)?
            .ok_or_else(|| "账号读取失败".to_string())
    })??;

    Ok(json!({ "success": true, "data": { "user": updated } }))
}

// ============ 删除 ============

/// 删除账号（防呆：desktop 内置账号 / 最后一个 admin 拒绝）。
pub async fn account_delete_user(db: &impl AccountDb, id: String) -> Result<Value, String> {
    db.with_conn_mut(|conn| -> Result<(), String> {
        let target =
            web_users::find_user_by_id(conn, &id)?.ok_or_else(|| "账号不存在".to_string())?;

        // 防呆：内置 desktop 账号是桌面 IM 的本地身份，删除会让 IM 断链
        if target.username == DESKTOP_USERNAME {
            return Err("内置 desktop 账号供桌面端 IM 使用，不能删除".into());
        }
        // 防呆：不能删掉最后一个 admin
        if UserRole::from(target.role.clone()) == UserRole::Admin {
            guard_last_admin(conn, "删除")?;
        }

        web_users::delete_user(conn, &id)
    })??;

    Ok(json!({ "success": true }))
}

/// 若库中已是最后一个 admin，则拒绝操作（`action` 用于错误文案）。
fn guard_last_admin(conn: &rusqlite::Connection, action: &str) -> Result<(), String> {
    if web_users::count_by_role(conn, "admin") <= 1 {
        return Err(format!(
            "不能{}唯一的最后一个管理员账号（会导致无法再管理账号）",
            action
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::web_users::{init_users_table, DESKTOP_USERNAME};
    use std::sync::{Arc, Mutex};

    /// 内存库 + AccountDb 适配（单测用，直连连接）。
    struct TestDb(Arc<Mutex<rusqlite::Connection>>);

    impl AccountDb for TestDb {
        fn with_conn<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String> {
            let conn = self.0.lock().map_err(|e| e.to_string())?;
            Ok(f(&conn))
        }
        fn with_conn_mut<T>(
            &self,
            f: impl FnOnce(&rusqlite::Connection) -> T,
        ) -> Result<T, String> {
            let conn = self.0.lock().map_err(|e| e.to_string())?;
            Ok(f(&conn))
        }
    }

    fn test_db() -> TestDb {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        init_users_table(&conn).unwrap();
        TestDb(Arc::new(Mutex::new(conn)))
    }

    fn users_of(v: &Value) -> Vec<Value> {
        v["data"]["users"].as_array().cloned().unwrap_or_default()
    }

    fn user_of(v: &Value) -> Value {
        v["data"]["user"].clone()
    }

    // ============ CRUD 全流程 ============

    #[tokio::test]
    async fn list_is_empty_initially_then_shows_created() {
        let db = test_db();
        let res = account_list_users(&db).await.unwrap();
        assert_eq!(res["success"], true);
        assert!(users_of(&res).is_empty());

        account_create_user(&db, "alice".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();

        let res = account_list_users(&db).await.unwrap();
        let users = users_of(&res);
        assert_eq!(users.len(), 1);
        assert_eq!(users[0]["username"], "alice");
        assert_eq!(users[0]["role"], "admin");
        // 绝不泄漏 password_hash
        assert!(users[0].get("password_hash").is_none());
    }

    #[tokio::test]
    async fn create_returns_user_and_defaults_role_to_user() {
        let db = test_db();
        // 首个账号（role=None）→ 自动 admin
        let res = account_create_user(&db, "first".into(), "secret123".into(), None)
            .await
            .unwrap();
        assert_eq!(user_of(&res)["role"], "admin");

        // 第二个账号（role=None）→ 普通用户
        let res = account_create_user(&db, "second".into(), "secret123".into(), None)
            .await
            .unwrap();
        assert_eq!(user_of(&res)["role"], "user");
    }

    #[tokio::test]
    async fn update_changes_password_and_role() {
        let db = test_db();
        account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let b = account_create_user(&db, "bob".into(), "secret123".into(), None)
            .await
            .unwrap();
        let bob_id = user_of(&b)["id"].as_str().unwrap().to_string();

        // 升角色
        let res = account_update_user(&db, bob_id.clone(), None, Some("admin".into()))
            .await
            .unwrap();
        assert_eq!(user_of(&res)["role"], "admin");

        // 改密码
        account_update_user(&db, bob_id.clone(), Some("newsecret".into()), None)
            .await
            .unwrap();

        // 改密后新密码可校验、旧密码失效（直接查库比对哈希）
        let hash: String = db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT password_hash FROM web_users WHERE id = ?1",
                    rusqlite::params![bob_id],
                    |r| r.get(0),
                )
                .unwrap()
            })
            .unwrap();
        assert!(web_users::verify_password("newsecret", &hash));
        assert!(!web_users::verify_password("secret123", &hash));
    }

    #[tokio::test]
    async fn update_with_no_fields_is_rejected() {
        let db = test_db();
        let a = account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let id = user_of(&a)["id"].as_str().unwrap().to_string();
        let err = account_update_user(&db, id, None, None).await.unwrap_err();
        assert!(err.contains("没有需要修改的字段"), "实际: {}", err);
    }

    #[tokio::test]
    async fn update_missing_user_is_not_found() {
        let db = test_db();
        let err = account_update_user(&db, "nope".into(), None, Some("admin".into()))
            .await
            .unwrap_err();
        assert!(err.contains("账号不存在"), "实际: {}", err);
    }

    #[tokio::test]
    async fn delete_removes_user() {
        let db = test_db();
        account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let b = account_create_user(&db, "bob".into(), "secret123".into(), None)
            .await
            .unwrap();
        let bob_id = user_of(&b)["id"].as_str().unwrap().to_string();

        let res = account_delete_user(&db, bob_id).await.unwrap();
        assert_eq!(res["success"], true);
        assert_eq!(users_of(&account_list_users(&db).await.unwrap()).len(), 1);
    }

    #[tokio::test]
    async fn delete_missing_user_is_not_found() {
        let db = test_db();
        let err = account_delete_user(&db, "nope".into()).await.unwrap_err();
        assert!(err.contains("账号不存在"), "实际: {}", err);
    }

    // ============ 防呆 1：不能删 desktop 内置账号 ============

    #[tokio::test]
    async fn desktop_account_cannot_be_deleted() {
        let db = test_db();
        // 先有 admin，再建 desktop（避免 desktop 抢到首个 admin 规则）
        account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let d = account_create_user(&db, DESKTOP_USERNAME.into(), "secret123".into(), None)
            .await
            .unwrap();
        let desktop_id = user_of(&d)["id"].as_str().unwrap().to_string();

        let err = account_delete_user(&db, desktop_id).await.unwrap_err();
        assert!(err.contains("desktop"), "实际: {}", err);
        assert!(err.contains("不能删除"), "实际: {}", err);
        // 仍在
        assert_eq!(users_of(&account_list_users(&db).await.unwrap()).len(), 2);
    }

    // ============ 防呆 2：不能删/降级最后一个 admin ============

    #[tokio::test]
    async fn last_admin_cannot_be_deleted() {
        let db = test_db();
        let a = account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let id = user_of(&a)["id"].as_str().unwrap().to_string();

        let err = account_delete_user(&db, id).await.unwrap_err();
        assert!(err.contains("最后一个管理员"), "实际: {}", err);
        assert_eq!(users_of(&account_list_users(&db).await.unwrap()).len(), 1);
    }

    #[tokio::test]
    async fn last_admin_cannot_be_demoted() {
        let db = test_db();
        let a = account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let id = user_of(&a)["id"].as_str().unwrap().to_string();

        let err = account_update_user(&db, id.clone(), None, Some("user".into()))
            .await
            .unwrap_err();
        assert!(err.contains("最后一个管理员"), "实际: {}", err);
        // 角色未被改动
        let users = users_of(&account_list_users(&db).await.unwrap());
        assert_eq!(users[0]["role"], "admin");
    }

    #[tokio::test]
    async fn admin_can_be_deleted_or_demoted_when_another_admin_exists() {
        let db = test_db();
        let a = account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let a_id = user_of(&a)["id"].as_str().unwrap().to_string();
        let b = account_create_user(&db, "ops".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let b_id = user_of(&b)["id"].as_str().unwrap().to_string();

        // 两个 admin 时：b 可降级
        account_update_user(&db, b_id.clone(), None, Some("user".into()))
            .await
            .unwrap();
        // 此时 b 是 user、a 是唯一 admin → a 仍受保护
        assert!(account_delete_user(&db, a_id.clone()).await.is_err());

        // 再补一个 admin，a 就可以删了
        account_create_user(&db, "ops2".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        assert!(account_delete_user(&db, a_id).await.is_ok());
    }

    // ============ 防呆 3：密码 ≥6 位 ============

    #[tokio::test]
    async fn weak_password_rejected_on_create() {
        let db = test_db();
        let err = account_create_user(&db, "alice".into(), "12345".into(), None)
            .await
            .unwrap_err();
        assert!(err.contains("密码至少"), "实际: {}", err);
        assert!(users_of(&account_list_users(&db).await.unwrap()).is_empty());
    }

    #[tokio::test]
    async fn weak_password_rejected_on_update_without_touching_db() {
        let db = test_db();
        let a = account_create_user(&db, "root".into(), "secret123".into(), Some("admin".into()))
            .await
            .unwrap();
        let id = user_of(&a)["id"].as_str().unwrap().to_string();

        let err = account_update_user(&db, id.clone(), Some("123".into()), None)
            .await
            .unwrap_err();
        assert!(err.contains("密码至少"), "实际: {}", err);
        // 原密码仍然有效（未被 3 位密码覆盖）
        let hash: String = db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT password_hash FROM web_users WHERE id = ?1",
                    rusqlite::params![id],
                    |r| r.get(0),
                )
                .unwrap()
            })
            .unwrap();
        assert!(web_users::verify_password("secret123", &hash));
    }

    // ============ 防呆 4：用户名重复 / 非空 ============

    #[tokio::test]
    async fn duplicate_username_rejected() {
        let db = test_db();
        account_create_user(&db, "alice".into(), "secret123".into(), None)
            .await
            .unwrap();
        let err = account_create_user(&db, "alice".into(), "another123".into(), None)
            .await
            .unwrap_err();
        assert!(err.contains("用户名已存在"), "实际: {}", err);
        assert_eq!(users_of(&account_list_users(&db).await.unwrap()).len(), 1);
    }

    #[tokio::test]
    async fn empty_username_rejected() {
        let db = test_db();
        let err = account_create_user(&db, "   ".into(), "secret123".into(), None)
            .await
            .unwrap_err();
        assert!(err.contains("不能为空"), "实际: {}", err);
        assert!(users_of(&account_list_users(&db).await.unwrap()).is_empty());
    }
}
