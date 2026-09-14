//! IM（用户级即时通讯）表结构与查询。
//!
//! 与 LAN 设备级协作并存、互不替代：LAN 是局域网 P2P（lan.rs / lan.rs），
//! IM 是服务器中转、JWT 身份的用户级通道，跨网可用。所有表加 `im_` 前缀隔离。
//!
//! 会话归约：`user_a` 固定放较小 user_id，保证 (user_a, user_b) 唯一；消息靠
//! `conversation_id` 表达两人之间，翻页/归约简单。

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// =================== IM Tables ===================

pub fn init_im_tables(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS im_conversations (
            id         TEXT PRIMARY KEY,
            user_a     TEXT NOT NULL,
            user_b     TEXT NOT NULL,
            user_a_name TEXT NOT NULL DEFAULT '',
            user_b_name TEXT NOT NULL DEFAULT '',
            last_msg_at TEXT,
            created_at  TEXT NOT NULL,
            updated_at  TEXT NOT NULL,
            UNIQUE (user_a, user_b)
        );

        CREATE TABLE IF NOT EXISTS im_messages (
            id             TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            sender_id      TEXT NOT NULL,
            sender_name    TEXT NOT NULL,
            type           TEXT NOT NULL DEFAULT 'text',
            content        TEXT NOT NULL DEFAULT '',
            file_id        TEXT,
            status         TEXT NOT NULL DEFAULT 'sent',
            created_at     TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS im_files (
            id          TEXT PRIMARY KEY,
            uploader_id TEXT NOT NULL,
            file_name   TEXT NOT NULL,
            file_size   INTEGER NOT NULL,
            mime        TEXT NOT NULL DEFAULT '',
            storage_path TEXT NOT NULL,
            sha256      TEXT NOT NULL DEFAULT '',
            status      TEXT NOT NULL DEFAULT 'uploading',
            created_at  TEXT NOT NULL,
            updated_at  TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_im_messages_conv      ON im_messages(conversation_id, created_at);
        CREATE INDEX IF NOT EXISTS idx_im_messages_sender    ON im_messages(sender_id);
        CREATE INDEX IF NOT EXISTS idx_im_messages_file      ON im_messages(file_id);
        CREATE INDEX IF NOT EXISTS idx_im_conversations_user ON im_conversations(user_a);
        CREATE INDEX IF NOT EXISTS idx_im_conversations_user_b ON im_conversations(user_b);
        "#,
    )
}

// =================== Types ===================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImConversation {
    pub id: String,
    pub user_a: String,
    pub user_b: String,
    pub user_a_name: String,
    pub user_b_name: String,
    pub last_msg_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImMessage {
    pub id: String,
    pub conversation_id: String,
    pub sender_id: String,
    pub sender_name: String,
    #[serde(rename = "type")]
    pub msg_type: String,
    pub content: String,
    pub file_id: Option<String>,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImFile {
    pub id: String,
    pub uploader_id: String,
    pub file_name: String,
    pub file_size: i64,
    pub mime: String,
    pub storage_path: String,
    pub sha256: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

// =================== Conversation helpers ===================

/// 规范化配对：较小 id 固定放 a。返回 (min, max)
pub fn normalize_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

/// 从会话 id（im_conv_<min>_<max>）还原两位参与者 id
pub fn conversation_participants(conversation_id: &str) -> Result<(String, String), String> {
    let rest = conversation_id
        .strip_prefix("im_conv_")
        .ok_or_else(|| "会话 id 格式非法".to_string())?;
    let (a, b) = rest
        .split_once('_')
        .ok_or_else(|| "会话 id 格式非法".to_string())?;
    Ok((a.to_string(), b.to_string()))
}

pub fn conversation_id(a: &str, b: &str) -> String {
    // 会话 id 由 (a,b) 稳定派生，便于幂等 upsert。
    // 必须归一化（较小 id 固定在前），与 upsert_conversation/get_conversation 的
    // normalize_pair 一致，否则发送方 UUID > 接收方时消息落错会话（QA Bug #1）。
    let (min, max) = normalize_pair(a, b);
    format!("im_conv_{}_{}", min, max)
}

// =================== Conversation queries ===================

pub fn get_conversation(
    conn: &Connection,
    user_id: &str,
    other_id: &str,
) -> Result<Option<ImConversation>, String> {
    let (a, b) = normalize_pair(user_id, other_id);
    conn.query_row(
        "SELECT id, user_a, user_b, user_a_name, user_b_name, last_msg_at, created_at, updated_at
         FROM im_conversations WHERE user_a = ?1 AND user_b = ?2",
        params![a, b],
        |row| {
            Ok(ImConversation {
                id: row.get(0)?,
                user_a: row.get(1)?,
                user_b: row.get(2)?,
                user_a_name: row.get(3)?,
                user_b_name: row.get(4)?,
                last_msg_at: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn get_conversation_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<ImConversation>, String> {
    conn.query_row(
        "SELECT id, user_a, user_b, user_a_name, user_b_name, last_msg_at, created_at, updated_at
         FROM im_conversations WHERE id = ?1",
        params![id],
        |row| {
            Ok(ImConversation {
                id: row.get(0)?,
                user_a: row.get(1)?,
                user_b: row.get(2)?,
                user_a_name: row.get(3)?,
                user_b_name: row.get(4)?,
                last_msg_at: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// 取当前用户参与的所有会话（按最近消息时间倒序）。
pub fn get_conversations_for(
    conn: &Connection,
    user_id: &str,
) -> Result<Vec<ImConversation>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, user_a, user_b, user_a_name, user_b_name, last_msg_at, created_at, updated_at
             FROM im_conversations
             WHERE user_a = ?1 OR user_b = ?1
             ORDER BY COALESCE(last_msg_at, created_at) DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![user_id], |row| {
            Ok(ImConversation {
                id: row.get(0)?,
                user_a: row.get(1)?,
                user_b: row.get(2)?,
                user_a_name: row.get(3)?,
                user_b_name: row.get(4)?,
                last_msg_at: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut list = Vec::new();
    for r in rows {
        list.push(r.map_err(|e| e.to_string())?);
    }
    Ok(list)
}

/// 返回会话中"对方是谁"（供会话列表展示 / 校验成员）
pub fn counterpart(conv: &ImConversation, me: &str) -> Option<(String, String)> {
    if conv.user_a == me {
        Some((conv.user_b.clone(), conv.user_b_name.clone()))
    } else if conv.user_b == me {
        Some((conv.user_a.clone(), conv.user_a_name.clone()))
    } else {
        None
    }
}

/// upsert 会话：存在则补 last_msg_at/names，不存在则创建。
pub fn upsert_conversation(
    conn: &Connection,
    user_a: &str,
    user_a_name: &str,
    user_b: &str,
    user_b_name: &str,
    now: &str,
) -> Result<ImConversation, String> {
    let (a, b) = normalize_pair(user_a, user_b);
    let (a_name, b_name) = if a == user_a {
        (user_a_name.to_string(), user_b_name.to_string())
    } else {
        (user_b_name.to_string(), user_a_name.to_string())
    };
    // 先尝试更新；不存在则插入
    let updated = conn
        .execute(
            "INSERT INTO im_conversations (id, user_a, user_b, user_a_name, user_b_name, last_msg_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(user_a, user_b) DO UPDATE SET
                user_a_name = ?4,
                user_b_name = ?5,
                last_msg_at = ?6,
                updated_at = ?7",
            params![
                conversation_id(&a, &b),
                a,
                b,
                a_name,
                b_name,
                now,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
    if updated == 0 {
        return Err("upsert 会话失败".to_string());
    }
    get_conversation(conn, &a, &b)?
        .ok_or_else(|| "会话创建后查询失败".to_string())
}

// =================== Message queries ===================

pub fn insert_message(
    conn: &Connection,
    msg: &ImMessage,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO im_messages (id, conversation_id, sender_id, sender_name, type, content, file_id, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            msg.id,
            msg.conversation_id,
            msg.sender_id,
            msg.sender_name,
            msg.msg_type,
            msg.content,
            msg.file_id,
            msg.status,
            msg.created_at
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 分页取会话消息（beforeId 为游标：只取早于该消息的；倒序翻页）。
/// before_id 为空时取最新 limit 条。
///
/// 翻页用 SQLite 隐式 `rowid` 做单调游标（插入序=真实时间序，且无秒级并列歧义）：
/// UUID id 不按时间排序、created_at 秒级可并列，故不能用它们做游标。
/// `before_id` 是前端回传的一条消息 id：先解析它的 rowid，再取 rowid 更小的。
pub fn get_messages(
    conn: &Connection,
    conversation_id: &str,
    before_id: Option<&str>,
    limit: usize,
) -> Result<Vec<ImMessage>, String> {
    let lim = limit.min(200).max(1);

    // 解析游标 rowid（before_id 对应的那条消息）
    let cursor_rowid: Option<i64> = match before_id {
        Some(bid) if !bid.is_empty() => conn
            .query_row(
                "SELECT rowid FROM im_messages WHERE id = ?1",
                params![bid],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?,
        _ => None,
    };

    let mut list = Vec::new();
    if let Some(cursor) = cursor_rowid {
        let mut stmt = conn
            .prepare(
                "SELECT id, conversation_id, sender_id, sender_name, type, content, file_id, status, created_at
                 FROM im_messages
                 WHERE conversation_id = ?1 AND rowid < ?2
                 ORDER BY rowid DESC
                 LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![conversation_id, cursor, lim as i64], |row| {
                Ok(row_to_message(row)?)
            })
            .map_err(|e| e.to_string())?;
        while let Some(r) = rows.next() {
            list.push(r.map_err(|e| e.to_string())?);
        }
    } else {
        // 无游标：取最新 limit 条
        let mut stmt = conn
            .prepare(
                "SELECT id, conversation_id, sender_id, sender_name, type, content, file_id, status, created_at
                 FROM im_messages
                 WHERE conversation_id = ?1
                 ORDER BY rowid DESC
                 LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![conversation_id, lim as i64], |row| {
                Ok(row_to_message(row)?)
            })
            .map_err(|e| e.to_string())?;
        while let Some(r) = rows.next() {
            list.push(r.map_err(|e| e.to_string())?);
        }
    }
    Ok(list)
}

/// 从结果行构造 ImMessage（两类查询共用列序）
fn row_to_message(row: &rusqlite::Row) -> rusqlite::Result<ImMessage> {
    Ok(ImMessage {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        sender_id: row.get(2)?,
        sender_name: row.get(3)?,
        msg_type: row.get(4)?,
        content: row.get(5)?,
        file_id: row.get(6)?,
        status: row.get(7)?,
        created_at: row.get(8)?,
    })
}

/// 取最新一条消息摘要（会话列表 last_msg）
pub fn last_message(conn: &Connection, conversation_id: &str) -> Result<Option<ImMessage>, String> {
    conn.query_row(
        "SELECT id, conversation_id, sender_id, sender_name, type, content, file_id, status, created_at
         FROM im_messages WHERE conversation_id = ?1
         ORDER BY rowid DESC LIMIT 1",
        params![conversation_id],
        |row| {
            Ok(ImMessage {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                sender_id: row.get(2)?,
                sender_name: row.get(3)?,
                msg_type: row.get(4)?,
                content: row.get(5)?,
                file_id: row.get(6)?,
                status: row.get(7)?,
                created_at: row.get(8)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// 标记会话中已送达时间 ≤ up_to_message_id 的消息为已读。
pub fn mark_read(conn: &Connection, conversation_id: &str, up_to_message_id: &str) -> Result<usize, String> {
    // 找到该消息的 created_at 作为游标，标记 <= 的为已读
    let created_at: Option<String> = conn
        .query_row(
            "SELECT created_at FROM im_messages WHERE id = ?1",
            params![up_to_message_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(ts) = created_at else {
        return Ok(0);
    };
    let count = conn
        .execute(
            "UPDATE im_messages SET status = 'read'
             WHERE conversation_id = ?1 AND type != 'system' AND status != 'read' AND created_at <= ?2",
            params![conversation_id, ts],
        )
        .map_err(|e| e.to_string())?;
    Ok(count)
}

/// 统计会话未读数（发给对方、非自己发出、未读）
pub fn unread_count(conn: &Connection, conversation_id: &str, me: &str) -> Result<i64, String> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM im_messages
             WHERE conversation_id = ?1 AND sender_id != ?2 AND status != 'read'",
            params![conversation_id, me],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(count)
}

// =================== File queries ===================

pub fn insert_file(conn: &Connection, f: &ImFile) -> Result<(), String> {
    conn.execute(
        "INSERT INTO im_files (id, uploader_id, file_name, file_size, mime, storage_path, sha256, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            f.id,
            f.uploader_id,
            f.file_name,
            f.file_size,
            f.mime,
            f.storage_path,
            f.sha256,
            f.status,
            f.created_at,
            f.updated_at
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn get_file(conn: &Connection, id: &str) -> Result<Option<ImFile>, String> {
    conn.query_row(
        "SELECT id, uploader_id, file_name, file_size, mime, storage_path, sha256, status, created_at, updated_at
         FROM im_files WHERE id = ?1",
        params![id],
        |row| {
            Ok(ImFile {
                id: row.get(0)?,
                uploader_id: row.get(1)?,
                file_name: row.get(2)?,
                file_size: row.get(3)?,
                mime: row.get(4)?,
                storage_path: row.get(5)?,
                sha256: row.get(6)?,
                status: row.get(7)?,
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn update_file_status(
    conn: &Connection,
    id: &str,
    status: &str,
    sha256: &str,
    updated_at: &str,
) -> Result<(), String> {
    conn.execute(
        "UPDATE im_files SET status = ?2, sha256 = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, status, sha256, updated_at],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// =================== Read web_users（无外键，弱耦合） ===================

/// 全量用户（id/username）。供 im_get_users / 发送校验存在性。
/// web_users 表由 webserver/auth.rs 建；core 这里只做 SELECT，避免跨层耦合。
pub fn all_users(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    // 表可能不存在（core 先于 webserver 建库），容错返回空
    let mut stmt = match conn.prepare("SELECT id, username FROM web_users") {
        Ok(s) => s,
        Err(_) => return Ok(Vec::new()),
    };
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut users = Vec::new();
    for r in rows {
        users.push(r.map_err(|e| e.to_string())?);
    }
    Ok(users)
}

pub fn user_exists(conn: &Connection, user_id: &str) -> bool {
    conn.query_row("SELECT 1 FROM web_users WHERE id = ?1", params![user_id], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some()
}

/// 用户 id → 用户名 的映射（供会话冗余名）
pub fn user_names_map(conn: &Connection) -> HashMap<String, String> {
    all_users(conn)
        .unwrap_or_default()
        .into_iter()
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        init_im_tables(&conn).unwrap();
        // 建 web_users（弱耦合：core 只 SELECT）
        conn.execute_batch(
            "CREATE TABLE web_users (id TEXT PRIMARY KEY, username TEXT NOT NULL, role TEXT NOT NULL);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn tables_and_indexes_exist() {
        let conn = test_conn();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'im_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert!(tables.contains(&"im_conversations".to_string()));
        assert!(tables.contains(&"im_messages".to_string()));
        assert!(tables.contains(&"im_files".to_string()));
        let idx: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='index' AND name LIKE 'idx_im_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(idx.len(), 5, "im_ 索引应建 5 个: {:?}", idx);
    }

    #[test]
    fn conversation_upsert_is_unique_per_pair() {
        // Bug #1：conversation_id 必须归一化（乱序对派生出同一 id）
        assert_eq!(conversation_id("b", "a"), conversation_id("a", "b"));

        let conn = test_conn();
        let now = "2026-01-01T00:00:00Z";
        let c1 = upsert_conversation(&conn, "user_a", "A", "user_b", "B", now).unwrap();
        // 反向再 upsert：应命中同一 (a,b) 行
        let c2 = upsert_conversation(&conn, "user_b", "B", "user_a", "A", now).unwrap();
        assert_eq!(c1.id, c2.id);
        assert_eq!(c1.user_a, "user_a"); // 较小固定放 a
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM im_conversations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn message_insert_and_pagination() {
        let conn = test_conn();
        let now = "2026-01-01T00:00:00Z";
        upsert_conversation(&conn, "user_a", "A", "user_b", "B", now).unwrap();
        let cid = conversation_id("user_a", "user_b");
        for i in 0..5 {
            let msg = ImMessage {
                id: format!("im_msg_{}", i),
                conversation_id: cid.clone(),
                sender_id: "user_a".into(),
                sender_name: "A".into(),
                msg_type: "text".into(),
                content: format!("hello {}", i),
                file_id: None,
                status: "sent".into(),
                created_at: format!("2026-01-01T00:00:{:02}Z", i),
            };
            insert_message(&conn, &msg).unwrap();
        }
        let msgs = get_messages(&conn, &cid, None, 50).unwrap();
        assert_eq!(msgs.len(), 5);
        // 最新在前
        assert_eq!(msgs[0].content, "hello 4");
        // 游标翻页：before hello 4 → 剩 4 条
        let page2 = get_messages(&conn, &cid, Some("im_msg_4"), 50).unwrap();
        assert_eq!(page2.len(), 4);
        assert_eq!(page2[0].content, "hello 3");
        // unread：user_b 视角有 5 条未读
        let unread = unread_count(&conn, &cid, "user_b").unwrap();
        assert_eq!(unread, 5);
        // mark read up to im_msg_2 → user_b 未读 3 条
        mark_read(&conn, &cid, "im_msg_2").unwrap();
        let unread2 = unread_count(&conn, &cid, "user_b").unwrap();
        assert_eq!(unread2, 2);
    }

    #[test]
    fn pagination_stable_with_same_timestamp() {
        // QA 翻页次级问题：created_at 秒级并列 + UUID id 乱序 → 游标跳错。
        // 修复后翻页用 rowid（插入序），同秒插入的多条也应稳定分页。
        let conn = test_conn();
        let now = "2026-01-01T00:00:00Z";
        upsert_conversation(&conn, "user_a", "A", "user_b", "B", now).unwrap();
        let cid = conversation_id("user_a", "user_b");
        // 全部同一 created_at；id 故意乱序（UUID 不按时间）
        let ids = ["m_c", "m_a", "m_e", "m_b", "m_d"];
        for (i, id) in ids.iter().enumerate() {
            let msg = ImMessage {
                id: id.to_string(),
                conversation_id: cid.clone(),
                sender_id: "user_a".into(),
                sender_name: "A".into(),
                msg_type: "text".into(),
                content: format!("msg {}", i),
                file_id: None,
                status: "sent".into(),
                created_at: now.to_string(),
            };
            insert_message(&conn, &msg).unwrap();
        }
        // 最新在前（按插入序倒序：m_d, m_b, m_e, m_a, m_c）
        let page1 = get_messages(&conn, &cid, None, 3).unwrap();
        assert_eq!(page1.len(), 3);
        assert_eq!(page1[0].id, "m_d");
        assert_eq!(page1[2].id, "m_e");
        // 第二页：before 第一页最旧的一条 (m_e) → 剩下 2 条，不重不漏
        let page2 = get_messages(&conn, &cid, Some("m_e"), 3).unwrap();
        assert_eq!(page2.len(), 2);
        assert_eq!(page2[0].id, "m_a");
        assert_eq!(page2[1].id, "m_c");
        // 第三页空
        let page3 = get_messages(&conn, &cid, Some("m_c"), 3).unwrap();
        assert!(page3.is_empty());
    }
}
