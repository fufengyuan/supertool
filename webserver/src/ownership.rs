//! 数据隔离（非侵入式）
//!
//! 不动 core 层的查询方法，用独立的 `web_ownership` 表登记每一行的归属：
//!   (table_name, row_id) -> owner_id, is_public
//!
//! 规则：
//! - admin：可见 / 可改全部（含桌面端存量无主数据）
//! - 普通用户：仅可见 owner=self 或 is_public=1 的行；无 ownership 记录视为 admin 独占
//! - 运维配置（servers/cicd/db/nginx/git/alerts/wireguard）不进此表，默认全员共享可见

use std::collections::HashSet;

use rusqlite::OptionalExtension;

use crate::auth::{CurrentUser, UserRole};
use crate::state::AppState;

/// 建表（webserver 启动时调用）
pub fn init_ownership_table(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS web_ownership (
            table_name TEXT NOT NULL,
            row_id     TEXT NOT NULL,
            owner_id   TEXT NOT NULL,
            is_public  INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            PRIMARY KEY (table_name, row_id)
        );
        CREATE INDEX IF NOT EXISTS idx_web_own_owner ON web_ownership(table_name, owner_id);
        "#,
    )?;
    Ok(())
}

/// 是否为管理员
fn is_admin(user: &CurrentUser) -> bool {
    user.role == UserRole::Admin
}

/// 认领一行（新建数据后调用）
pub fn claim(state: &AppState, table: &str, row_id: &str, owner_id: &str) {
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return,
    };
    let now = chrono::Utc::now().to_rfc3339();
    let _ = db.conn().execute(
        "INSERT OR IGNORE INTO web_ownership (table_name, row_id, owner_id, is_public, created_at) VALUES (?1,?2,?3,0,?4)",
        rusqlite::params![table, row_id, owner_id, now],
    );
}

/// 仅当该行尚无归属记录时认领（周报 save 这种「新建/更新合一」场景）
pub fn claim_if_absent(state: &AppState, table: &str, row_id: &str, owner_id: &str) {
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return,
    };
    let exists: bool = db
        .conn()
        .query_row(
            "SELECT 1 FROM web_ownership WHERE table_name=?1 AND row_id=?2",
            rusqlite::params![table, row_id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if !exists {
        let now = chrono::Utc::now().to_rfc3339();
        let _ = db.conn().execute(
            "INSERT INTO web_ownership (table_name, row_id, owner_id, is_public, created_at) VALUES (?1,?2,?3,0,?4)",
            rusqlite::params![table, row_id, owner_id, now],
        );
    }
}

/// 设置某行的公开标记（owner 或 admin）
pub fn set_public(state: &AppState, table: &str, row_id: &str, is_public: bool) {
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return,
    };
    let _ = db.conn().execute(
        "UPDATE web_ownership SET is_public=?3 WHERE table_name=?1 AND row_id=?2",
        rusqlite::params![table, row_id, is_public as i64],
    );
}

/// 划转归属（admin 专用：桌面端无主数据分配给用户）
pub fn transfer_owner(state: &AppState, table: &str, row_id: &str, new_owner_id: &str) {
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return,
    };
    let now = chrono::Utc::now().to_rfc3339();
    let updated = db
        .conn()
        .execute(
            "UPDATE web_ownership SET owner_id=?3 WHERE table_name=?1 AND row_id=?2",
            rusqlite::params![table, row_id, new_owner_id],
        )
        .unwrap_or(0);
    if updated == 0 {
        let _ = db.conn().execute(
            "INSERT OR IGNORE INTO web_ownership (table_name, row_id, owner_id, is_public, created_at) VALUES (?1,?2,?3,0,?4)",
            rusqlite::params![table, row_id, new_owner_id, now],
        );
    }
}

/// owner 或 admin 才允许操作该行的隔离标记
pub fn is_owner_or_admin(state: &AppState, table: &str, row_id: &str, user: &CurrentUser) -> bool {
    if is_admin(user) {
        return true;
    }
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return false,
    };
    db.conn()
        .query_row(
            "SELECT owner_id FROM web_ownership WHERE table_name=?1 AND row_id=?2",
            rusqlite::params![table, row_id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .map(|owner| owner == user.id)
        .unwrap_or(false)
}

/// 校验用户是否有权修改该行（admin 恒 true；无记录仅 admin；有记录 owner 可改）
pub fn can_modify(state: &AppState, table: &str, row_id: &str, user: &CurrentUser) -> bool {
    if is_admin(user) {
        return true;
    }
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return false,
    };
    db.conn()
        .query_row(
            "SELECT owner_id FROM web_ownership WHERE table_name=?1 AND row_id=?2",
            rusqlite::params![table, row_id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .map(|owner| owner == user.id)
        .unwrap_or(false)
}

/// 读列表过滤：返回该用户在该表可见的 row_id 集合；admin 返回 None（不过滤）
pub fn visible_ids(state: &AppState, table: &str, user: &CurrentUser) -> Option<HashSet<String>> {
    if is_admin(user) {
        return None;
    }
    let db = match state.core.db().lock() {
        Ok(d) => d,
        Err(_) => return Some(HashSet::new()),
    };
    let mut stmt = match db.conn().prepare(
        "SELECT row_id FROM web_ownership WHERE table_name=?1 AND (owner_id=?2 OR is_public=1)",
    ) {
        Ok(s) => s,
        Err(_) => return Some(HashSet::new()),
    };
    let rows = stmt
        .query_map(rusqlite::params![table, user.id], |r| r.get::<_, String>(0))
        .ok()?
        .filter_map(|x| x.ok())
        .collect::<HashSet<String>>();
    Some(rows)
}

/// 某行对当前用户是否可见（owner 本人 / 公开 / admin / 无主记录不视为可见——
/// 与列表过滤口径一致：无 ownership 记录的数据只有 admin 能操作）。
pub fn is_any_visible(state: &AppState, table: &str, row_id: &str, user: &CurrentUser) -> bool {
    if is_admin(user) {
        return true;
    }
    match visible_ids(state, table, user) {
        Some(set) => set.contains(row_id),
        None => true,
    }
}
