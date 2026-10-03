//! 用户登录二次验证（TOTP）与登录审计的存储层。
//!
//! # 与 `mfa_secrets` 的区别（**不要混用**）
//!
//! 项目里已有一个 `mfa_secrets` 表，它存的是**第三方服务器的 TOTP 密钥**
//! （连服务器时自动填动态码）。本模块的 `user_totp` 存的是**本系统用户的登录
//! 二次验证密钥**，语义完全不同：
//! - 前者是"我替别人保管的凭据"，被攻破只影响那些服务器；
//! - 后者是"我自己的登录门锁"，被攻破等于账号失守。
//! 因此两者的密钥都必须加密存储，且**表分开**（混表会让权限与审计语义错乱）。
//!
//! # 密钥保护
//!
//! TOTP 密钥等同密码：拿到它就能无限生成有效动态码。故落库前经
//! `core::encryption` 加密（与应用内其他凭据同一套机制）。

use rusqlite::{params, Connection, OptionalExtension};

/// 用户 TOTP 绑定状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserTotp {
    /// 用户 id。
    pub user_id: String,
    /// 加密后的 TOTP 密钥（Base32 原文经加密）。
    pub secret_encrypted: String,
    /// 是否已启用（绑定流程走完才置 true）。
    pub enabled: bool,
    /// 绑定时间。
    pub created_at: String,
    /// 最近一次成功校验的时间（用于审计与"最近使用"展示）。
    pub last_used_at: Option<String>,
    /// 一次性恢复码（加密存储，JSON 数组；每个只能用一次）。
    pub recovery_codes_encrypted: Option<String>,
}

/// 初始化 TOTP 表（幂等，由 `db::init_db` 调用）。
pub fn init_user_totp_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS user_totp (
            user_id TEXT PRIMARY KEY,
            secret_encrypted TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            last_used_at TEXT,
            recovery_codes_encrypted TEXT
        );
        "#,
    )?;
    Ok(())
}

/// 读取用户的 TOTP 绑定（未绑定时返回 `None`）。
pub fn get_user_totp(conn: &Connection, user_id: &str) -> rusqlite::Result<Option<UserTotp>> {
    conn.query_row(
        "SELECT user_id, secret_encrypted, enabled, created_at, last_used_at, recovery_codes_encrypted
         FROM user_totp WHERE user_id = ?1",
        params![user_id],
        |row| {
            Ok(UserTotp {
                user_id: row.get(0)?,
                secret_encrypted: row.get(1)?,
                enabled: row.get::<_, i64>(2)? != 0,
                created_at: row.get(3)?,
                last_used_at: row.get(4)?,
                recovery_codes_encrypted: row.get(5)?,
            })
        },
    )
    .optional()
}

/// 写入/覆盖用户的 TOTP 绑定（`INSERT OR REPLACE`）。
pub fn upsert_user_totp(conn: &Connection, t: &UserTotp) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO user_totp
         (user_id, secret_encrypted, enabled, created_at, last_used_at, recovery_codes_encrypted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            t.user_id,
            t.secret_encrypted,
            if t.enabled { 1 } else { 0 },
            t.created_at,
            t.last_used_at,
            t.recovery_codes_encrypted,
        ],
    )?;
    Ok(())
}

/// 更新启用状态（绑定确认后置 true）。
pub fn set_user_totp_enabled(conn: &Connection, user_id: &str, enabled: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE user_totp SET enabled = ?2 WHERE user_id = ?1",
        params![user_id, if enabled { 1 } else { 0 }],
    )?;
    Ok(())
}

/// 记录一次成功校验（顺带把该次使用的恢复码从列表里移除由调用方处理）。
pub fn touch_user_totp(conn: &Connection, user_id: &str, used_at: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE user_totp SET last_used_at = ?2 WHERE user_id = ?1",
        params![user_id, used_at],
    )?;
    Ok(())
}

/// 更新恢复码（校验消耗一个后需回写剩余列表）。
pub fn set_recovery_codes(
    conn: &Connection,
    user_id: &str,
    encrypted: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE user_totp SET recovery_codes_encrypted = ?2 WHERE user_id = ?1",
        params![user_id, encrypted],
    )?;
    Ok(())
}

/// 解绑（删除记录）。用户主动关闭二次验证时调用。
pub fn delete_user_totp(conn: &Connection, user_id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM user_totp WHERE user_id = ?1", params![user_id])?;
    Ok(())
}

/// 统计已启用 TOTP 的用户数（诊断/审计用）。
pub fn count_enabled(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM user_totp WHERE enabled = 1",
        [],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        init_user_totp_table(&c).unwrap();
        c
    }

    fn sample(user: &str, enabled: bool) -> UserTotp {
        UserTotp {
            user_id: user.into(),
            secret_encrypted: "ENC:abc".into(),
            enabled,
            created_at: "2026-10-03 10:00:00".into(),
            last_used_at: None,
            recovery_codes_encrypted: None,
        }
    }

    #[test]
    fn init_is_idempotent() {
        let c = conn();
        init_user_totp_table(&c).unwrap();
        init_user_totp_table(&c).unwrap();
    }

    #[test]
    fn upsert_then_get_roundtrip() {
        let c = conn();
        upsert_user_totp(&c, &sample("u1", false)).unwrap();
        let got = get_user_totp(&c, "u1").unwrap().unwrap();
        assert_eq!(got.secret_encrypted, "ENC:abc");
        assert!(!got.enabled);
    }

    #[test]
    fn upsert_overwrites_same_user() {
        let c = conn();
        upsert_user_totp(&c, &sample("u1", false)).unwrap();
        let mut second = sample("u1", true);
        second.secret_encrypted = "ENC:new".into();
        upsert_user_totp(&c, &second).unwrap();
        let got = get_user_totp(&c, "u1").unwrap().unwrap();
        assert_eq!(got.secret_encrypted, "ENC:new", "同用户应覆盖而非插入两条");
        assert!(got.enabled);
    }

    #[test]
    fn missing_user_returns_none() {
        let c = conn();
        assert!(get_user_totp(&c, "nobody").unwrap().is_none());
    }

    #[test]
    fn enable_and_touch_and_delete() {
        let c = conn();
        upsert_user_totp(&c, &sample("u1", false)).unwrap();
        set_user_totp_enabled(&c, "u1", true).unwrap();
        assert!(get_user_totp(&c, "u1").unwrap().unwrap().enabled);

        touch_user_totp(&c, "u1", "2026-10-03 11:00:00").unwrap();
        assert_eq!(
            get_user_totp(&c, "u1").unwrap().unwrap().last_used_at.as_deref(),
            Some("2026-10-03 11:00:00")
        );

        delete_user_totp(&c, "u1").unwrap();
        assert!(get_user_totp(&c, "u1").unwrap().is_none());
    }

    #[test]
    fn recovery_codes_can_be_replaced_and_cleared() {
        let c = conn();
        upsert_user_totp(&c, &sample("u1", true)).unwrap();
        set_recovery_codes(&c, "u1", Some("ENC:[\"a\",\"b\"]")).unwrap();
        assert_eq!(
            get_user_totp(&c, "u1").unwrap().unwrap().recovery_codes_encrypted.as_deref(),
            Some("ENC:[\"a\",\"b\"]")
        );
        set_recovery_codes(&c, "u1", None).unwrap();
        assert!(get_user_totp(&c, "u1").unwrap().unwrap().recovery_codes_encrypted.is_none());
    }

    #[test]
    fn count_enabled_only_counts_enabled() {
        let c = conn();
        upsert_user_totp(&c, &sample("u1", true)).unwrap();
        upsert_user_totp(&c, &sample("u2", false)).unwrap();
        upsert_user_totp(&c, &sample("u3", true)).unwrap();
        assert_eq!(count_enabled(&c).unwrap(), 2);
    }
}