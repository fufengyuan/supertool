use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

// =================== LAN Tables ===================

pub fn init_lan_tables(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            ip TEXT NOT NULL,
            port INTEGER NOT NULL,
            lastSeen TEXT NOT NULL,
            isOnline INTEGER DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS lan_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS messages (
            id TEXT PRIMARY KEY,
            fromUserId TEXT NOT NULL,
            fromUserName TEXT NOT NULL,
            toUserId TEXT NOT NULL,
            toUserName TEXT NOT NULL,
            content TEXT NOT NULL,
            type TEXT DEFAULT 'text',
            createdAt TEXT NOT NULL,
            read INTEGER DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS chat_messages (
            id TEXT PRIMARY KEY,
            fromUserId TEXT NOT NULL,
            fromUserName TEXT NOT NULL,
            toUserId TEXT NOT NULL,
            toUserName TEXT NOT NULL,
            content TEXT,
            type TEXT DEFAULT 'text',
            fileName TEXT,
            fileSize INTEGER,
            filePath TEXT,
            status TEXT DEFAULT 'sent',
            progress REAL DEFAULT 0,
            createdAt TEXT NOT NULL,
            read INTEGER DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS file_transfers (
            id TEXT PRIMARY KEY,
            fromUserId TEXT NOT NULL,
            fromUserName TEXT NOT NULL,
            toUserId TEXT NOT NULL,
            toUserName TEXT NOT NULL,
            fileName TEXT NOT NULL,
            fileSize INTEGER NOT NULL,
            filePath TEXT,
            status TEXT DEFAULT 'pending',
            progress INTEGER DEFAULT 0,
            createdAt TEXT NOT NULL,
            completedAt TEXT,
            localUserId TEXT
        );
        "#,
    )
}

// =================== Types ===================

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LanUser {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: i64,
    #[serde(rename = "lastSeen")]
    pub last_seen: String,
    #[serde(rename = "isOnline")]
    pub is_online: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LanMessage {
    pub id: String,
    #[serde(rename = "fromUserId")]
    pub from_user_id: String,
    #[serde(rename = "fromUserName")]
    pub from_user_name: String,
    #[serde(rename = "toUserId")]
    pub to_user_id: String,
    #[serde(rename = "toUserName")]
    pub to_user_name: String,
    pub content: String,
    #[serde(rename = "type")]
    pub msg_type: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub read: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ChatMessage {
    pub id: String,
    #[serde(rename = "fromUserId")]
    pub from_user_id: String,
    #[serde(rename = "fromUserName")]
    pub from_user_name: String,
    #[serde(rename = "toUserId")]
    pub to_user_id: String,
    #[serde(rename = "toUserName")]
    pub to_user_name: String,
    pub content: Option<String>,
    #[serde(rename = "type")]
    pub msg_type: String,
    #[serde(rename = "fileName")]
    pub file_name: Option<String>,
    #[serde(rename = "fileSize")]
    pub file_size: Option<i64>,
    #[serde(rename = "filePath")]
    pub file_path: Option<String>,
    pub status: String,
    /// SQLite 亲和性为 REAL（见 db/mod.rs 的 DDL）。
    /// 用 f64 而不是 i64：rusqlite 的 `row.get::<_, i64>()` 遇到 Real 存储类会
    /// **直接报错**（Invalid column type Real），而不会自动转换 —— 这会让
    /// 「新装库」的整行消息读取全部失败、对话框空白（2026-11-26 实修）。
    pub progress: f64,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub read: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FileTransfer {
    pub id: String,
    #[serde(rename = "fromUserId")]
    pub from_user_id: String,
    #[serde(rename = "fromUserName")]
    pub from_user_name: String,
    #[serde(rename = "toUserId")]
    pub to_user_id: String,
    #[serde(rename = "toUserName")]
    pub to_user_name: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "fileSize")]
    pub file_size: i64,
    #[serde(rename = "filePath")]
    pub file_path: Option<String>,
    pub status: String,
    /// 同 ChatMessage::progress：列亲和性为 REAL，必须用 f64 读
    pub progress: f64,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "completedAt")]
    pub completed_at: Option<String>,
    #[serde(rename = "localUserId")]
    pub local_user_id: Option<String>,
}

// =================== CRUD ===================

// --- Users ---
pub fn get_all_users(conn: &Connection) -> Result<Vec<LanUser>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT * FROM users ORDER BY lastSeen DESC")?;
    let rows = stmt.query_map([], |row| {
        Ok(LanUser {
            id: row.get("id")?,
            name: row.get("name")?,
            ip: row.get("ip")?,
            port: row.get("port")?,
            last_seen: row.get("lastSeen")?,
            is_online: row.get::<_, i64>("isOnline")? == 1,
        })
    })?;
    rows.collect()
}

#[allow(dead_code)]
pub fn insert_user(conn: &Connection, user: &LanUser) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO users (id, name, ip, port, lastSeen, isOnline) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![user.id, user.name, user.ip, user.port, user.last_seen, if user.is_online { 1 } else { 0 }],
    )?;
    Ok(())
}

// --- Messages ---
pub fn get_all_messages(conn: &Connection) -> Result<Vec<LanMessage>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT * FROM messages ORDER BY createdAt DESC")?;
    let rows = stmt.query_map([], |row| {
        Ok(LanMessage {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            content: row.get("content")?,
            msg_type: row.get("type")?,
            created_at: row.get("createdAt")?,
            read: row.get::<_, i64>("read")? == 1,
        })
    })?;
    rows.collect()
}

#[allow(dead_code)]
pub fn insert_message(conn: &Connection, msg: &LanMessage) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO messages (id, fromUserId, fromUserName, toUserId, toUserName, content, type, createdAt, read) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![msg.id, msg.from_user_id, msg.from_user_name, msg.to_user_id, msg.to_user_name, msg.content, msg.msg_type, msg.created_at, if msg.read { 1 } else { 0 }],
    )?;
    Ok(())
}

// --- Chat Messages ---
pub fn get_all_chat_messages(conn: &Connection) -> Result<Vec<ChatMessage>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT * FROM chat_messages ORDER BY createdAt DESC, rowid DESC")?;
    let rows = stmt.query_map([], |row| {
        Ok(ChatMessage {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            content: row.get("content")?,
            msg_type: row.get("type")?,
            file_name: row.get("fileName")?,
            file_size: row.get("fileSize")?,
            file_path: row.get("filePath")?,
            status: row.get("status")?,
            progress: row.get("progress")?,
            created_at: row.get("createdAt")?,
            read: row.get::<_, i64>("read")? == 1,
        })
    })?;
    rows.collect()
}

pub fn insert_chat_message(conn: &Connection, msg: &ChatMessage) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO chat_messages (id, fromUserId, fromUserName, toUserId, toUserName, content, type, fileName, fileSize, filePath, status, progress, createdAt, read) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![msg.id, msg.from_user_id, msg.from_user_name, msg.to_user_id, msg.to_user_name, msg.content, msg.msg_type, msg.file_name, msg.file_size, msg.file_path, msg.status, msg.progress, msg.created_at, if msg.read { 1 } else { 0 }],
    )?;
    Ok(())
}

// --- File Transfers ---
pub fn get_all_file_transfers(conn: &Connection) -> Result<Vec<FileTransfer>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT * FROM file_transfers ORDER BY createdAt DESC")?;
    let rows = stmt.query_map([], |row| {
        Ok(FileTransfer {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            file_name: row.get("fileName")?,
            file_size: row.get("fileSize")?,
            file_path: row.get("filePath")?,
            status: row.get("status")?,
            progress: row.get("progress")?,
            created_at: row.get("createdAt")?,
            completed_at: row.get("completedAt")?,
            local_user_id: row.get("localUserId")?,
        })
    })?;
    rows.collect()
}

pub fn insert_file_transfer(conn: &Connection, ft: &FileTransfer) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO file_transfers (id, fromUserId, fromUserName, toUserId, toUserName, fileName, fileSize, filePath, status, progress, createdAt, completedAt, localUserId) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![ft.id, ft.from_user_id, ft.from_user_name, ft.to_user_id, ft.to_user_name, ft.file_name, ft.file_size, ft.file_path, ft.status, ft.progress, ft.created_at, ft.completed_at, ft.local_user_id],
    )?;
    Ok(())
}

pub fn update_file_transfer(
    conn: &Connection,
    file_id: &str,
    status: &str,
    progress: i64,
    file_path: Option<&str>,
    completed_at: Option<&str>,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE file_transfers SET status = ?2, progress = ?3, filePath = ?4, completedAt = ?5 WHERE id = ?1",
        params![file_id, status, progress, file_path, completed_at],
    )?;
    Ok(())
}

// =================== Query Functions for Commands ===================

/// Get messages between two users (both directions), paginated
pub fn get_messages_between(
    conn: &Connection,
    user1: &str,
    user2: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<ChatMessage>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT * FROM chat_messages \
         WHERE (fromUserId = ?1 AND toUserId = ?2) OR (fromUserId = ?2 AND toUserId = ?1) \
         ORDER BY createdAt DESC, rowid DESC \
         LIMIT ?3 OFFSET ?4",
    )?;
    let rows = stmt.query_map(params![user1, user2, limit as i64, offset as i64], |row| {
        Ok(ChatMessage {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            content: row.get("content")?,
            msg_type: row.get("type")?,
            file_name: row.get("fileName")?,
            file_size: row.get("fileSize")?,
            file_path: row.get("filePath")?,
            status: row.get("status")?,
            progress: row.get("progress")?,
            created_at: row.get("createdAt")?,
            read: row.get::<_, i64>("read")? == 1,
        })
    })?;
    rows.collect()
}

/// Get messages between two users with LEFT JOIN to file_transfers for file details
#[allow(dead_code)]
pub fn get_messages_with_file_transfers(
    conn: &Connection,
    user1: &str,
    user2: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<ChatMessage>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT cm.* FROM chat_messages cm \
         LEFT JOIN file_transfers ft ON cm.fileName = ft.fileName AND cm.fromUserId = ft.fromUserId \
         WHERE (cm.fromUserId = ?1 AND cm.toUserId = ?2) OR (cm.fromUserId = ?2 AND cm.toUserId = ?1) \
         ORDER BY cm.createdAt DESC \
         LIMIT ?3 OFFSET ?4",
    )?;
    let rows = stmt.query_map(params![user1, user2, limit as i64, offset as i64], |row| {
        Ok(ChatMessage {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            content: row.get("content")?,
            msg_type: row.get("type")?,
            file_name: row.get("fileName")?,
            file_size: row.get("fileSize")?,
            file_path: row.get("filePath")?,
            status: row.get("status")?,
            progress: row.get("progress")?,
            created_at: row.get("createdAt")?,
            read: row.get::<_, i64>("read")? == 1,
        })
    })?;
    rows.collect()
}

/// Mark all messages from peerId to myUserId as read
pub fn mark_messages_read(
    conn: &Connection,
    my_user_id: &str,
    peer_id: &str,
) -> Result<usize, rusqlite::Error> {
    let changed = conn.execute(
        "UPDATE chat_messages SET read = 1 WHERE fromUserId = ?1 AND toUserId = ?2 AND read = 0",
        params![peer_id, my_user_id],
    )?;
    Ok(changed)
}

/// Get unread message count from a specific peer
pub fn get_unread_count(
    conn: &Connection,
    my_user_id: &str,
    peer_id: &str,
) -> Result<i64, rusqlite::Error> {
    conn.query_row(
        "SELECT COUNT(*) FROM chat_messages WHERE fromUserId = ?1 AND toUserId = ?2 AND read = 0",
        params![peer_id, my_user_id],
        |row| row.get(0),
    )
}

/// Get unread counts from all peers (returns Vec of (peer_id, peer_name, count))
pub fn get_all_unread_counts(
    conn: &Connection,
    my_user_id: &str,
) -> Result<Vec<(String, String, i64)>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT fromUserId, fromUserName, COUNT(*) as cnt \
         FROM chat_messages \
         WHERE toUserId = ?1 AND read = 0 \
         GROUP BY fromUserId \
         ORDER BY cnt DESC",
    )?;
    let rows = stmt.query_map(params![my_user_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    rows.collect()
}

/// Get all chat messages for a user (sent or received), paginated
#[allow(dead_code)]
pub fn get_chat_messages_for_user(
    conn: &Connection,
    user_id: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<ChatMessage>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT * FROM chat_messages \
         WHERE fromUserId = ?1 OR toUserId = ?1 \
         ORDER BY createdAt DESC \
         LIMIT ?2 OFFSET ?3",
    )?;
    let rows = stmt.query_map(params![user_id, limit as i64, offset as i64], |row| {
        Ok(ChatMessage {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            content: row.get("content")?,
            msg_type: row.get("type")?,
            file_name: row.get("fileName")?,
            file_size: row.get("fileSize")?,
            file_path: row.get("filePath")?,
            status: row.get("status")?,
            progress: row.get("progress")?,
            created_at: row.get("createdAt")?,
            read: row.get::<_, i64>("read")? == 1,
        })
    })?;
    rows.collect()
}

/// Get file transfers for a local user
#[allow(dead_code)]
pub fn get_file_transfers_for_user(
    conn: &Connection,
    local_user_id: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<FileTransfer>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT * FROM file_transfers \
         WHERE localUserId = ?1 \
         ORDER BY createdAt DESC \
         LIMIT ?2 OFFSET ?3",
    )?;
    let rows = stmt.query_map(params![local_user_id, limit as i64, offset as i64], |row| {
        Ok(FileTransfer {
            id: row.get("id")?,
            from_user_id: row.get("fromUserId")?,
            from_user_name: row.get("fromUserName")?,
            to_user_id: row.get("toUserId")?,
            to_user_name: row.get("toUserName")?,
            file_name: row.get("fileName")?,
            file_size: row.get("fileSize")?,
            file_path: row.get("filePath")?,
            status: row.get("status")?,
            progress: row.get("progress")?,
            created_at: row.get("createdAt")?,
            completed_at: row.get("completedAt")?,
            local_user_id: row.get("localUserId")?,
        })
    })?;
    rows.collect()
}

pub fn update_user_online_status(
    conn: &Connection,
    user_id: &str,
    is_online: bool,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE users SET isOnline = ?1 WHERE id = ?2",
        params![if is_online { 1 } else { 0 }, user_id],
    )?;
    Ok(())
}

// =================== LAN Settings (persist nickname/avatar) ===================

pub fn save_lan_setting(conn: &Connection, key: &str, value: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO lan_settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_lan_setting(conn: &Connection, key: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(
        "SELECT value FROM lan_settings WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
}

/// 更新 `chat_messages` 的传输状态（含失败原因）。
///
/// 为什么必须有它（2026-12-03 实测）：`send_file` 只在**开始**时写一条
/// `status='sending'` 的 chat_messages，之后无论成功还是失败都**再没更新过它**
/// （只更新了 `file_transfers` 表）。而对话框读的是 `chat_messages` ——
/// 于是：
///   · 发送失败的消息重开对话框后仍显示「发送中」（永远转圈）；
///   · 用户也看不到失败原因（数据库里根本没有这个信息）。
///
/// `error_msg` 写进 content 的 JSON（同时保留原有元数据），这样读回时能显示。
pub fn update_chat_message_status(
    conn: &Connection,
    id: &str,
    status: &str,
    error_msg: Option<&str>,
) -> Result<(), rusqlite::Error> {
    // 先取出现有 content，合并 errorMessage，避免覆盖掉 fileName/fileSize 等元数据
    let existing: Option<String> = conn
        .query_row(
            "SELECT content FROM chat_messages WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;

    if let Some(old) = existing {
        let mut meta: serde_json::Value = serde_json::from_str(&old)
            .unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = meta.as_object_mut() {
            obj.insert("status".to_string(), serde_json::json!(status));
            match error_msg {
                Some(e) => {
                    obj.insert("errorMessage".to_string(), serde_json::json!(e));
                }
                None => {
                    obj.remove("errorMessage");
                }
            }
        }
        conn.execute(
            "UPDATE chat_messages SET status = ?2, content = ?3 WHERE id = ?1",
            params![id, status, meta.to_string()],
        )?;
    } else {
        conn.execute(
            "UPDATE chat_messages SET status = ?2 WHERE id = ?1",
            params![id, status],
        )?;
    }
    Ok(())
}

/// 读取所有以 `prefix` 开头的设置值。
///
/// 用途：清理旧头像前需要知道「当前还在引用哪些头像文件」——
/// 头像引用存在 `avatar:<userId>`，必须全部读出来当白名单，
/// 否则会把正在用的头像删掉。
pub fn get_lan_settings_with_prefix(
    conn: &Connection,
    prefix: &str,
) -> Result<Vec<String>, rusqlite::Error> {
    // 用 LIKE 做前缀匹配。注意转义 LIKE 的通配符（% _），否则 key 里含这些字符会误匹配。
    let escaped = prefix
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("{}%", escaped);
    let mut stmt = conn.prepare(
        "SELECT value FROM lan_settings WHERE key LIKE ?1 ESCAPE '\\'",
    )?;
    let rows = stmt.query_map(params![pattern], |r| r.get::<_, String>(0))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

#[cfg(test)]
mod file_transfer_schema_tests {
    //! `file_transfers` 的 **schema 与 INSERT 必须一致**。
    //!
    //! 回归背景（2026-10-14 扫描发现）：`FileTransfer` 结构体有 `local_user_id`、
    //! `insert_file_transfer` 的 INSERT 也写了 `localUserId` 列，
    //! 但建表语句里**没有这一列** → 每次插入都报
    //!   `table file_transfers has no column named localUserId`
    //! 即**局域网文件传输记录完全无法保存**。
    //!
    //! 编译期发现不了（SQL 是字符串），只有真正执行才炸。
    //! 本模块用**临时库跑真实 schema**来验证，而不是比对硬编码清单。

    use super::*;
    use rusqlite::Connection;

    /// 用**应用真实的建表语句**建库（走 `Database::new`），
    /// 而不是在测试里另写一份 CREATE —— 后者会与真表脱节，测了等于没测。
    ///
    /// 返回 `(Database, Connection)`：`Database` 必须**保活**，
    /// 否则它的连接先被关闭、独立 `Connection` 又指向同一路径时
    /// 会出现 SQLITE_BUSY（我第一版 drop 掉再 reopen 就踩到了）。
    fn fresh_db() -> (crate::db::Database, Connection) {
        // 目录带测试名 + 进程号，避免并发用例互相串库
        let dir = std::env::temp_dir().join(format!(
            "lan_ft_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        let conn = Connection::open(dir.join("t.db")).unwrap();
        (db, conn)
    }

    #[test]
    fn local_user_id_column_exists() {
        let (_keep, conn) = fresh_db();
        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(file_transfers)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert!(
            cols.contains(&"localUserId".to_string()),
            "INSERT 语句引用了 localUserId，表里必须有该列。实际列: {:?}",
            cols
        );
    }

    /// 真正的端到端：插入一条带 localUserId 的记录，必须成功且能读回。
    #[test]
    fn insert_file_transfer_succeeds_and_round_trips() {
        let (_keep, conn) = fresh_db();
        let ft = FileTransfer {
            id: "ft-1".into(),
            from_user_id: "u1".into(),
            from_user_name: "Alice".into(),
            to_user_id: "u2".into(),
            to_user_name: "Bob".into(),
            file_name: "a.bin".into(),
            file_size: 10,
            file_path: Some("/tmp/a.bin".into()),
            status: "pending".into(),
            progress: 0.0,
            created_at: "2026-01-01".into(),
            completed_at: None,
            local_user_id: Some("u1".into()),
        };
        // 修复前这里直接 Err(no column named localUserId)
        insert_file_transfer(&conn, &ft).expect("insert_file_transfer 不应因缺列而失败");

        let got: Option<String> = conn
            .query_row(
                "SELECT localUserId FROM file_transfers WHERE id = ?1",
                rusqlite::params!["ft-1"],
                |r| r.get(0),
            )
            .ok();
        assert_eq!(got.as_deref(), Some("u1"), "写入的 localUserId 应能读回");
    }

    /// ★ 回归：新装库的 `progress` 列亲和性是 REAL（由 db/mod.rs 的 DDL 决定），
    /// Rust 侧若按 i64 读取，rusqlite 会直接报 `Invalid column type Real`，
    /// 导致整行消息解码失败 → 前端 `get_messages_between` 拿到 Err →
    /// 对话框**永久空白**（2026-11-26 真实故障，仅新装机器复现）。
    ///
    /// 为什么这个缺陷能潜伏很久：原测试只做 `SELECT localUserId`（单列），
    /// 绕过了整行解码。所以本测试**必须走完整的 `get_messages_between`**，
    /// 不能用单列查询代替。
    #[test]
    fn fresh_db_message_round_trip_uses_full_row_decode() {
        let (_keep, conn) = fresh_db();

        // 前提断言：新装库的列确实是 REAL（否则本测试失去意义）
        let affinity: String = conn
            .query_row(
                "SELECT type FROM pragma_table_info('chat_messages') WHERE name = 'progress'",
                [],
                |r| r.get(0),
            )
            .expect("chat_messages.progress 列必须存在");
        assert_eq!(
            affinity.to_uppercase(),
            "REAL",
            "前提：新装库 progress 应为 REAL（若改为 INTEGER 需同步调整本测试与结构体类型）"
        );

        // 写入一条「自己发出的」消息
        conn.execute(
            "INSERT INTO chat_messages \
             (id, fromUserId, fromUserName, toUserId, toUserName, content, type, createdAt, read) \
             VALUES ('m-self','u1','我','u2','对方','你好','text','2026-01-01T00:00:00Z',0)",
            [],
        )
        .expect("插入自己发送的消息");

        // 走前端真实路径的完整解码（双向）
        let msgs = get_messages_between(&conn, "u1", "u2", 50, 0)
            .expect("整行解码不得失败：progress 是 REAL，结构体必须用 f64 读");
        assert_eq!(msgs.len(), 1, "必须能读回自己发的消息（否则对话空白）");
        assert_eq!(msgs[0].id, "m-self");
        assert_eq!(msgs[0].progress, 0.0);

        // 反向也要能读到（对端视角）
        let back = get_messages_between(&conn, "u2", "u1", 50, 0).expect("对端视角整行解码");
        assert_eq!(back.len(), 1);
    }

    /// file_transfers 与 chat_messages 同型（都是 REAL），必须一起守住。
    #[test]
    fn fresh_db_file_transfer_full_row_decode() {
        let (_keep, conn) = fresh_db();
        let affinity: String = conn
            .query_row(
                "SELECT type FROM pragma_table_info('file_transfers') WHERE name = 'progress'",
                [],
                |r| r.get(0),
            )
            .expect("file_transfers.progress 列必须存在");
        assert_eq!(affinity.to_uppercase(), "REAL");

        conn.execute(
            "INSERT INTO file_transfers \
             (id, fromUserId, fromUserName, toUserId, toUserName, fileName, fileSize, status, createdAt) \
             VALUES ('ft-2','u1','我','u2','对方','a.bin',10,'pending','2026-01-01')",
            [],
        )
        .expect("插入文件传输记录");

        let all = get_all_file_transfers(&conn)
            .expect("整行解码不得失败：file_transfers.progress 也是 REAL");
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].progress, 0.0);
    }
}

#[cfg(test)]
mod chat_message_status_tests {
    //! 文件传输失败必须能落库（2026-12-03 实测回归）。
    //!
    //! 背景：`send_file` 只在开始时写 `status='sending'` 的 chat_messages，
    //! 失败时**只更新了 file_transfers**、从没更新 chat_messages。
    //! 而对话框读的是 chat_messages —— 于是失败的消息重开对话框后永远显示
    //! 「发送中」，也看不到失败原因。
    use super::*;

    /// 注意：**不要**在 `Database::new` 之后再 `Connection::open` 同一个文件。
    ///
    /// 那是两个独立连接，并发跑测试时会互相触发 `SQLITE_BUSY`（本用例曾因此
    /// 偶发失败：单独跑过、一起跑挂）。`Database::conn()` 复用同一个连接，
    /// 既避免锁竞争，也保证读到的就是刚写的数据。
    fn fresh() -> (crate::db::Database, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "chatstat_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        (db, dir)
    }

    fn insert_file_msg(conn: &Connection, id: &str) {
        conn.execute(
            "INSERT INTO chat_messages (id,fromUserId,fromUserName,toUserId,toUserName,content,type,fileName,fileSize,status,createdAt,read) \
             VALUES (?1,'u1','我','u2','对方',?2,'file','a.png',100,'sending','2026-01-01T00:00:00Z',0)",
            params![id, serde_json::json!({"fileName":"a.png","fileSize":100}).to_string()],
        ).unwrap();
    }

    #[test]
    fn failure_status_is_persisted_with_reason() {
        let (db, dir) = fresh();
        let conn = db.conn();
        insert_file_msg(conn, "f1");

        update_chat_message_status(conn, "f1", "error", Some("网络不可达（No route to host）")).unwrap();

        let (status, content): (String, String) = conn
            .query_row("SELECT status, content FROM chat_messages WHERE id='f1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            }).unwrap();
        assert_eq!(status, "error", "失败状态必须落库（否则界面永远显示发送中）");

        let meta: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(meta["errorMessage"], "网络不可达（No route to host）", "失败原因必须能读回");
        // 元数据不能被覆盖掉
        assert_eq!(meta["fileName"], "a.png");
        assert_eq!(meta["fileSize"], 100);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn success_clears_previous_error() {
        let (db, dir) = fresh();
        let conn = db.conn();
        insert_file_msg(conn, "f2");
        // 先 fail 再成功 → 旧错误必须消失
        update_chat_message_status(conn, "f2", "error", Some("旧错误")).unwrap();
        update_chat_message_status(conn, "f2", "completed", None).unwrap();

        let (status, content): (String, String) = conn
            .query_row("SELECT status, content FROM chat_messages WHERE id='f2'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            }).unwrap();
        assert_eq!(status, "completed");
        let meta: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert!(meta.get("errorMessage").is_none(), "成功后必须清掉旧的失败原因");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// content 不是合法 JSON 时也不能炸（历史数据可能被别处改过）。
    #[test]
    fn tolerates_non_json_content() {
        let (db, dir) = fresh();
        let conn = db.conn();
        conn.execute(
            "INSERT INTO chat_messages (id,fromUserId,fromUserName,toUserId,toUserName,content,type,status,createdAt,read) \
             VALUES ('f3','u1','a','u2','b','not-json','file','sending','2026-01-01',0)",
            [],
        ).unwrap();
        update_chat_message_status(conn, "f3", "error", Some("e")).expect("不应因非法 JSON 报错");
        let status: String = conn.query_row("SELECT status FROM chat_messages WHERE id='f3'", [], |r| r.get(0)).unwrap();
        assert_eq!(status, "error");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
