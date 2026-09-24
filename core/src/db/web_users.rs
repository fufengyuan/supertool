//! `web_users` 表：账号存储与认证原语的**唯一实现**（从 `webserver/src/auth.rs` 下沉）。
//!
//! ## 为什么下沉到 core
//!
//! 账号逻辑原先只在 webserver，导致三个入口各自持有一份调用姿势：
//! - `tauri/src/embedded_web.rs`（桌面端内置 Web 服务：建表 + 首启建 admin + 幂等建 desktop）
//! - `cli/src/main.rs`（`stool serve`：同样建表 + 首启引导）
//! - `webserver/src/auth.rs`（登录校验 / 登录页 has-users）
//!
//! 桌面端「账号管理」改走 Tauri IPC 后，账号 CRUD 也必须能在**不起 Web 服务**的路径下
//! 工作，因此实现必须落在 core；webserver 只保留一个 `pub use` 转发，逻辑**有且仅有一份**。
//!
//! ## 分层口径
//!
//! 本模块**零 axum / 零 AppError 依赖**，统一返回 `Result<_, String>`（core 口径）。
//! JWT（`Claims`/`generate_token`/`verify_token`）、`CurrentUser`、`auth_middleware`
//! 属于 Web 层关注点，**留在 webserver**，不下沉。
//!
//! ## 建表权归位
//!
//! `init_users_table` 由 `db::init_db` 调用 → 任何构造 `Database` 的入口（GUI / CLI / Web）
//! 都自动建好 `web_users`。此前该表由 webserver 建，导致 `core/src/db/im.rs` 只能对
//! `web_users` 做「弱耦合 SELECT」并注明「表由 webserver 建」—— 建表权归位后该倒挂消除。

use base64::Engine;
use chrono::Utc;
use rusqlite::Connection;
use scrypt::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Scrypt,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// 内置桌面 IM 身份的用户名与密码（前端只做 login，不再传密码）。
pub const DESKTOP_USERNAME: &str = "desktop";
pub const DESKTOP_PASSWORD: &str = "desktop-embedded";

/// 密码最短长度（内部创建与管理员建号共用同一校验口径）。
pub const MIN_PASSWORD_LEN: usize = 6;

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

/// 账号信息（**绝不包含 password_hash**）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UserInfo {
    pub id: String,
    pub username: String,
    pub role: String,
    pub created_at: String,
}

/// 初始化 `web_users` 表（由 `db::init_db` 调用，幂等）。
pub fn init_users_table(conn: &Connection) -> rusqlite::Result<()> {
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

/// 密码哈希（scrypt + 随机 salt）。
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Scrypt
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("密码哈希失败: {}", e))
}

/// 校验密码（scrypt；兼容历史 SHA256 格式）。
pub fn verify_password(password: &str, hash: &str) -> bool {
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

/// 判断是否已存在任何账号。
pub fn has_any_user(conn: &Connection) -> bool {
    /// 注意：这条 COUNT 必须带 `FROM web_users`。
    /// AGENTS.md 记载过批量替换把 `FROM` 吞掉导致聚合恒返回 1、首用户拿不到 admin 的事故。
    const SQL: &str = "SELECT COUNT(*) FROM web_users";
    conn.query_row(SQL, [], |row: &rusqlite::Row| row.get::<_, i64>(0))
        .map(|n| n > 0)
        .unwrap_or(false)
}

/// 统计指定角色的账号数量（用于「最后一个 admin」防呆）。
pub fn count_by_role(conn: &Connection, role: &str) -> i64 {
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
pub fn validate_credentials(username: &str, password: &str) -> Result<(), String> {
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
    conn: &Connection,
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
    let password_hash = hash_password(password)?;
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
    conn: &Connection,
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
pub fn find_user_by_name(conn: &Connection, username: &str) -> Result<Option<UserInfo>, String> {
    conn.query_row(
        "SELECT id, username, role, created_at FROM web_users WHERE username = ?1",
        rusqlite::params![username],
        map_user_row,
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(other.to_string()),
    })
}

/// 按 id 查账号（不含 password_hash）。
pub fn find_user_by_id(conn: &Connection, id: &str) -> Result<Option<UserInfo>, String> {
    conn.query_row(
        "SELECT id, username, role, created_at FROM web_users WHERE id = ?1",
        rusqlite::params![id],
        map_user_row,
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(other.to_string()),
    })
}

/// 列出全部账号（按创建时间升序，**绝不返回 password_hash**）。
pub fn list_users(conn: &Connection) -> Result<Vec<UserInfo>, String> {
    let mut stmt = conn
        .prepare("SELECT id, username, role, created_at FROM web_users ORDER BY created_at ASC")
        .map_err(|e| format!("查询账号失败: {}", e))?;
    let rows = stmt
        .query_map([], map_user_row)
        .map_err(|e| format!("查询账号失败: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取账号失败: {}", e))
}

fn map_user_row(row: &rusqlite::Row) -> rusqlite::Result<UserInfo> {
    Ok(UserInfo {
        id: row.get(0)?,
        username: row.get(1)?,
        role: row.get(2)?,
        created_at: row.get(3)?,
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
pub fn bootstrap_admin(conn: &Connection) -> Result<Option<String>, String> {
    if has_any_user(conn) {
        return Ok(None);
    }
    let password = generate_random_password(16);
    create_user_internal(conn, "admin", &password, Some(UserRole::Admin))?;
    Ok(Some(password))
}

// =================== Read web_users（供 IM 等模块，无外键，弱耦合） ===================

/// 全量用户（id/username）。供 im_get_users / 发送校验存在性。
pub fn all_users(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    // 表可能不存在（极端：库尚未过 init_db），容错返回空
    let mut stmt = match conn.prepare("SELECT id, username FROM web_users") {
        Ok(s) => s,
        Err(_) => return Ok(Vec::new()),
    };
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut users = Vec::new();
    for r in rows {
        users.push(r.map_err(|e| e.to_string())?);
    }
    Ok(users)
}

/// 用户是否存在。
pub fn user_exists(conn: &Connection, user_id: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM web_users WHERE id = ?1",
        rusqlite::params![user_id],
        |_| Ok(()),
    )
    .is_ok()
}

/// 用户 id → 用户名 的映射（供会话冗余名）
pub fn user_names_map(conn: &Connection) -> std::collections::HashMap<String, String> {
    all_users(conn).unwrap_or_default().into_iter().collect()
}

/// 写入新密码哈希（供改密用）。
pub fn update_password_hash(conn: &Connection, id: &str, password: &str) -> Result<(), String> {
    let hash = hash_password(password)?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE web_users SET password_hash = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![hash, now, id],
    )
    .map_err(|e| format!("修改密码失败: {}", e))?;
    Ok(())
}

/// 更新角色（供改角色用）。
pub fn update_role(conn: &Connection, id: &str, role: &str) -> Result<(), String> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE web_users SET role = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![role, now, id],
    )
    .map_err(|e| format!("修改角色失败: {}", e))?;
    Ok(())
}

/// 删除账号。
pub fn delete_user(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM web_users WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| format!("删除账号失败: {}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 建一个内存库，仅含 web_users 表。
    fn mem_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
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
        assert!(
            create_user_internal(&conn, "alice", "12345", None).is_err(),
            "5 位密码过短"
        );
        assert!(
            create_user_internal(&conn, "", "secret123", None).is_err(),
            "空用户名"
        );
        assert!(
            create_user_internal(&conn, "   ", "secret123", None).is_err(),
            "纯空白用户名"
        );
        assert!(
            create_user_internal(&conn, "alice", "", None).is_err(),
            "空密码"
        );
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
        let second =
            ensure_user_internal(&conn, DESKTOP_USERNAME, DESKTOP_PASSWORD, None).unwrap();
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

    #[test]
    fn list_users_returns_creation_order_and_never_hash() {
        let conn = mem_conn();
        create_user_internal(&conn, "alice", "secret123", Some(UserRole::Admin)).unwrap();
        create_user_internal(&conn, "bob", "secret123", None).unwrap();
        let users = list_users(&conn).unwrap();
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].username, "alice");
        assert_eq!(users[1].username, "bob");
        // UserInfo 结构体里根本没有 password_hash 字段（编译期保证）
        assert_eq!(users[1].role, "user");
    }

    #[test]
    fn find_user_by_id_matches_by_name_lookup() {
        let conn = mem_conn();
        let u = create_user_internal(&conn, "alice", "secret123", None).unwrap();
        let by_id = find_user_by_id(&conn, &u.id).unwrap().unwrap();
        assert_eq!(by_id.username, "alice");
        assert!(find_user_by_id(&conn, "missing").unwrap().is_none());
    }

    #[test]
    fn all_users_and_exists_and_name_map() {
        let conn = mem_conn();
        let u = create_user_internal(&conn, "alice", "secret123", None).unwrap();
        assert!(user_exists(&conn, &u.id));
        assert!(!user_exists(&conn, "nobody"));
        assert_eq!(all_users(&conn).unwrap().len(), 1);
        assert_eq!(user_names_map(&conn).get(&u.id).unwrap(), "alice");
    }
}
