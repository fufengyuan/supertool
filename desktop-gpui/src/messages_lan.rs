//! 局域网聊天后端（Lite 原生实现，不依赖 Tauri 运行时）。
//!
//! 与当前主工作区 `third_party/lanchat` 共用线协议（`WireFrame` JSON 行协议：
//! `{"type":"Hello","payload":{...}}`、UDP 18146 广播在线状态、TCP 握手单聊/群聊），
//! 存储独立落在 `SUPERTOOL_LITE_DATA_DIR/lanchat.sqlite3`，与生产 `~/.supertool` 隔离。
//! 设计目标：发现设备、单聊/局域网频道、消息历史 + 未读、手动 IP:端口 连接、改昵称。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;

use super::messages_common::{MsgSignal, SignalTx, now_ms};

pub const DEFAULT_GROUP_ID: &str = "lan-room";
pub const GROUP_TITLE: &str = "局域网频道";
const PROTOCOL_VERSION: u16 = 1;
const UDP_PRESENCE_PORT: u16 = 18146;
pub const DEFAULT_LISTEN_PORT: u16 = 18145;
const STATUS_BROADCAST_SECS: u64 = 5;
const PEER_OFFLINE_TIMEOUT_MS: i64 = 20_000;
const OFFLINE_SWEEP_SECS: u64 = 5;
const MAX_MESSAGE_CHARS: usize = 4000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub device_id: String,
    pub nickname: String,
    pub listen_port: u16,
    pub avatar: Option<String>,
    pub nickname_locked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Peer {
    pub device_id: String,
    pub nickname: String,
    pub avatar: Option<String>,
    pub address: String,
    pub port: u16,
    pub online: bool,
    pub last_seen_at: i64,
    pub client_kind: String,
    pub supports_chat: bool,
    pub nickname_locked: bool,
    pub build_version: String,
    pub build_timestamp: i64,
    pub platform_os: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    Direct,
    Group,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub kind: ConversationKind,
    pub peer_device_id: Option<String>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    pub sender_device_id: String,
    pub content: String,
    pub message_type: String,
    pub file_name: Option<String>,
    pub file_size: Option<i64>,
    pub file_url: Option<String>,
    pub file_mime_type: Option<String>,
    pub status: String,
    pub created_at: i64,
}

/* ───────────────────────────── 线协议（与 lanchat 对齐） ───────────────────────────── */

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct HelloFrame {
    device_id: String,
    nickname: String,
    avatar: Option<String>,
    #[serde(default)]
    nickname_locked: bool,
    protocol_version: u16,
    listen_port: u16,
    #[serde(default = "default_client_kind")]
    client_kind: String,
    #[serde(default = "default_true")]
    supports_chat: bool,
    #[serde(default)]
    build_version: String,
    #[serde(default)]
    build_timestamp: i64,
    #[serde(default)]
    platform_os: String,
    public_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct PeerStatusFrame {
    device_id: String,
    nickname: String,
    avatar: Option<String>,
    #[serde(default)]
    includes_avatar: bool,
    #[serde(default)]
    nickname_locked: bool,
    address: Option<String>,
    protocol_version: u16,
    listen_port: u16,
    #[serde(default = "default_client_kind")]
    client_kind: String,
    #[serde(default = "default_true")]
    supports_chat: bool,
    #[serde(default)]
    build_version: String,
    #[serde(default)]
    build_timestamp: i64,
    #[serde(default)]
    platform_os: String,
    updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ChatMessageFrame {
    message_id: String,
    conversation_id: String,
    sender_device_id: String,
    content: String,
    message_type: String,
    file_meta: Option<serde_json::Value>,
    #[serde(default)]
    encrypted: bool,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    key_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    simulation: Option<serde_json::Value>,
    created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AckFrame {
    message_id: String,
}

fn default_client_kind() -> String {
    "full".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Debug)]
enum WireFrame {
    Hello(HelloFrame),
    PeerStatus(PeerStatusFrame),
    ChatMessage(ChatMessageFrame),
    Ack(AckFrame),
    Pong,
}

#[derive(Clone, Debug, PartialEq)]
enum InboundFrame {
    Hello(HelloFrame),
    PeerStatus(PeerStatusFrame),
    ChatMessage(ChatMessageFrame),
    Ack(AckFrame),
    Ping,
    Pong,
    Other(String),
}

fn encode_wire(frame: &WireFrame) -> Result<String, String> {
    let value = match frame {
        WireFrame::Hello(p) => serde_json::json!({"type": "Hello", "payload": p}),
        WireFrame::PeerStatus(p) => serde_json::json!({"type": "PeerStatus", "payload": p}),
        WireFrame::ChatMessage(p) => serde_json::json!({"type": "ChatMessage", "payload": p}),
        WireFrame::Ack(p) => serde_json::json!({"type": "Ack", "payload": p}),
        WireFrame::Pong => serde_json::json!({"type": "Pong"}),
    };
    let mut line = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    line.push('\n');
    Ok(line)
}

fn decode_wire(line: &str) -> Option<InboundFrame> {
    let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let kind = value.get("type")?.as_str()?;
    let payload = value.get("payload").cloned().unwrap_or(serde_json::Value::Null);
    match kind {
        "Hello" => serde_json::from_value(payload).ok().map(InboundFrame::Hello),
        "PeerStatus" => serde_json::from_value(payload).ok().map(InboundFrame::PeerStatus),
        "ChatMessage" => serde_json::from_value(payload).ok().map(InboundFrame::ChatMessage),
        "Ack" => serde_json::from_value(payload).ok().map(InboundFrame::Ack),
        "Ping" => Some(InboundFrame::Ping),
        "Pong" => Some(InboundFrame::Pong),
        other => Some(InboundFrame::Other(other.to_string())),
    }
}

/// 对端直聊帧的会话归约（与 lanchat `inbound_conversation_id` 一致）：
/// 群聊帧归群；对端把我的 device_id 当 conversation_id 的帧归到对端单聊会话。
pub fn inbound_conversation_id(frame: &ChatMessageFrame, local_device_id: &str) -> String {
    let local = normalize_device_id(local_device_id);
    let sender = normalize_device_id(&frame.sender_device_id);
    if frame.conversation_id == DEFAULT_GROUP_ID {
        DEFAULT_GROUP_ID.to_string()
    } else if normalize_device_id(&frame.conversation_id) == local {
        sender
    } else {
        normalize_device_id(&frame.conversation_id)
    }
}

/* ───────────────────────────── 设备身份 / 昵称 ───────────────────────────── */

pub fn normalize_device_id(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

/// 解析本机稳定设备 ID（MAC 风格 12 位十六进制）。
///
/// 默认种子包含 machine-id（或主机名）+ Lite 数据目录：同一安装重启不变；同一台机器
/// 上用不同隔离数据目录启动两个 Lite 实例时会得到不同 ID，能互相发现（QA 两实例互测）。
/// `SUPERTOOL_LITE_LANCHAT_DEVICE_ID` 可显式覆盖。
pub fn resolve_lite_device_id(data_dir: &Path) -> String {
    if let Ok(v) = std::env::var("SUPERTOOL_LITE_LANCHAT_DEVICE_ID") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return format_mac_style(trimmed);
        }
    }
    let machine = std::fs::read_to_string("/etc/machine-id")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "supertool-lite".to_string());
    let dir = data_dir.to_string_lossy();
    format_mac_style(&format!("{}|{}", machine, dir))
}

fn format_mac_style(seed: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(6).map(|b| format!("{:02x}", b)).collect();
    hex.as_bytes()
        .chunks(2)
        .map(|c| String::from_utf8_lossy(c).to_string())
        .collect::<Vec<_>>()
        .join(":")
}

fn default_nickname() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "局域网用户".to_string())
}

/* ───────────────────────────── SQLite 存储 ───────────────────────────── */

pub struct LanStore {
    conn: Mutex<Connection>,
}

impl LanStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建 lanchat 数据目录失败: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("打开 lanchat 数据库失败: {e}"))?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS profile (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                device_id TEXT NOT NULL,
                nickname TEXT NOT NULL,
                listen_port INTEGER NOT NULL,
                avatar TEXT,
                nickname_locked INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS peers (
                device_id TEXT PRIMARY KEY,
                nickname TEXT NOT NULL,
                avatar TEXT,
                address TEXT NOT NULL DEFAULT '',
                port INTEGER NOT NULL DEFAULT 0,
                online INTEGER NOT NULL DEFAULT 0,
                last_seen_at INTEGER NOT NULL DEFAULT 0,
                client_kind TEXT NOT NULL DEFAULT 'full',
                supports_chat INTEGER NOT NULL DEFAULT 1,
                nickname_locked INTEGER NOT NULL DEFAULT 0,
                build_version TEXT NOT NULL DEFAULT '',
                build_timestamp INTEGER NOT NULL DEFAULT 0,
                platform_os TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS conversations (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                peer_device_id TEXT,
                updated_at INTEGER NOT NULL DEFAULT 0,
                unread_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                sender_device_id TEXT NOT NULL,
                content TEXT NOT NULL,
                message_type TEXT NOT NULL DEFAULT 'text',
                file_name TEXT,
                file_size INTEGER,
                file_url TEXT,
                file_mime_type TEXT,
                status TEXT NOT NULL DEFAULT 'sent',
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_conv ON messages(conversation_id, created_at);
            "#,
        )
        .map_err(|e| format!("初始化 lanchat 表失败: {e}"))?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn get_or_create_profile(&self, data_dir: &Path) -> Result<Profile, String> {
        if let Some(profile) = self.get_profile()? {
            return Ok(profile);
        }
        let profile = Profile {
            device_id: resolve_lite_device_id(data_dir),
            nickname: default_nickname(),
            listen_port: DEFAULT_LISTEN_PORT,
            avatar: None,
            nickname_locked: false,
        };
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute(
            "INSERT INTO profile (id, device_id, nickname, listen_port, avatar, nickname_locked) VALUES (1, ?1, ?2, ?3, ?4, ?5)",
            params![profile.device_id, profile.nickname, profile.listen_port, profile.avatar, if profile.nickname_locked { 1 } else { 0 }],
        )
        .map_err(|e| format!("保存本机身份失败: {e}"))?;
        drop(conn);
        self.ensure_default_group()?;
        Ok(profile)
    }

    pub fn get_profile(&self) -> Result<Option<Profile>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.query_row(
            "SELECT device_id, nickname, listen_port, avatar, nickname_locked FROM profile WHERE id = 1",
            [],
            |row| {
                Ok(Profile {
                    device_id: row.get(0)?,
                    nickname: row.get(1)?,
                    listen_port: row.get::<_, i64>(2)? as u16,
                    avatar: row.get(3)?,
                    nickname_locked: row.get::<_, i64>(4)? == 1,
                })
            },
        )
        .optional()
        .map_err(|e| format!("读取本机身份失败: {e}"))
    }

    pub fn update_nickname(&self, nickname: &str) -> Result<Profile, String> {
        let nickname = nickname.trim();
        if nickname.is_empty() {
            return Err("昵称不能为空".to_string());
        }
        let mut profile = self.get_profile()?.ok_or_else(|| "本机身份不存在".to_string())?;
        if profile.nickname_locked && nickname != profile.nickname {
            return Err("管理员已禁止本机修改昵称".to_string());
        }
        profile.nickname = nickname.to_string();
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute("UPDATE profile SET nickname = ?1 WHERE id = 1", params![profile.nickname])
            .map_err(|e| format!("保存昵称失败: {e}"))?;
        Ok(profile)
    }

    pub fn update_listen_port(&self, port: u16) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute("UPDATE profile SET listen_port = ?1 WHERE id = 1", params![port])
            .map_err(|e| format!("保存监听端口失败: {e}"))?;
        Ok(())
    }

    fn ensure_default_group(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute(
            "INSERT INTO conversations (id, title, kind, peer_device_id, updated_at, unread_count)
             VALUES (?1, ?2, 'group', NULL, 0, 0)
             ON CONFLICT(id) DO NOTHING",
            params![DEFAULT_GROUP_ID, GROUP_TITLE],
        )
        .map_err(|e| format!("初始化局域网频道失败: {e}"))?;
        Ok(())
    }

    fn ensure_direct_conversation(&self, peer: &Peer) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute(
            "INSERT INTO conversations (id, title, kind, peer_device_id, updated_at, unread_count)
             VALUES (?1, ?2, 'direct', ?1, ?3, 0)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title",
            params![peer.device_id, peer.nickname, peer.last_seen_at],
        )
        .map_err(|e| format!("保存单聊会话失败: {e}"))?;
        Ok(())
    }

    pub fn upsert_peer(&self, peer: &Peer) -> Result<Peer, String> {
        let normalized = Peer {
            device_id: normalize_device_id(&peer.device_id),
            nickname: peer.nickname.trim().to_string(),
            avatar: peer.avatar.clone(),
            address: peer.address.trim().to_string(),
            port: peer.port,
            online: peer.online,
            last_seen_at: peer.last_seen_at,
            client_kind: if peer.client_kind.trim().is_empty() { "full".into() } else { peer.client_kind.clone() },
            supports_chat: peer.supports_chat,
            nickname_locked: peer.nickname_locked,
            build_version: peer.build_version.trim().to_string(),
            build_timestamp: peer.build_timestamp,
            platform_os: peer.platform_os.trim().to_ascii_lowercase(),
        };
        {
            let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
            conn.execute(
                "INSERT INTO peers (device_id, nickname, avatar, address, port, online, last_seen_at, client_kind, supports_chat, nickname_locked, build_version, build_timestamp, platform_os)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
                 ON CONFLICT(device_id) DO UPDATE SET
                    nickname=excluded.nickname,
                    avatar=COALESCE(excluded.avatar, peers.avatar),
                    address=CASE WHEN excluded.address <> '' THEN excluded.address ELSE peers.address END,
                    port=CASE WHEN excluded.port > 0 THEN excluded.port ELSE peers.port END,
                    online=excluded.online,
                    last_seen_at=excluded.last_seen_at,
                    client_kind=excluded.client_kind,
                    supports_chat=excluded.supports_chat,
                    nickname_locked=excluded.nickname_locked,
                    build_version=excluded.build_version,
                    build_timestamp=excluded.build_timestamp,
                    platform_os=excluded.platform_os",
                params![
                    normalized.device_id, normalized.nickname, normalized.avatar,
                    normalized.address, normalized.port, if normalized.online { 1 } else { 0 },
                    normalized.last_seen_at, normalized.client_kind, if normalized.supports_chat { 1 } else { 0 },
                    if normalized.nickname_locked { 1 } else { 0 }, normalized.build_version,
                    normalized.build_timestamp, normalized.platform_os
                ],
            )
            .map_err(|e| format!("保存局域网设备失败: {e}"))?;
        }
        if normalized.supports_chat {
            self.ensure_direct_conversation(&normalized)?;
        }
        self.get_peer(&normalized.device_id)?
            .ok_or_else(|| "读取更新后的设备资料失败".to_string())
    }

    pub fn get_peer(&self, device_id: &str) -> Result<Option<Peer>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.query_row(
            "SELECT device_id, nickname, avatar, address, port, online, last_seen_at, client_kind, supports_chat, nickname_locked, build_version, build_timestamp, platform_os
             FROM peers WHERE device_id = ?1",
            params![normalize_device_id(device_id)],
            row_to_peer,
        )
        .optional()
        .map_err(|e| format!("读取局域网设备失败: {e}"))
    }

    pub fn list_peers(&self) -> Result<Vec<Peer>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT device_id, nickname, avatar, address, port, online, last_seen_at, client_kind, supports_chat, nickname_locked, build_version, build_timestamp, platform_os
                 FROM peers ORDER BY online DESC, lower(nickname), device_id",
            )
            .map_err(|e| format!("读取局域网设备失败: {e}"))?;
        let rows = stmt
            .query_map([], row_to_peer)
            .map_err(|e| format!("读取局域网设备失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析局域网设备失败: {e}"))
    }

    /// 超时未见的设备标记离线，返回本次变为离线的设备 id。
    pub fn mark_stale_peers_offline(&self, cutoff_ms: i64) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let mut stmt = conn
            .prepare("SELECT device_id FROM peers WHERE online = 1 AND last_seen_at < ?1")
            .map_err(|e| e.to_string())?;
        let ids = stmt
            .query_map(params![cutoff_ms], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for id in &ids {
            conn.execute("UPDATE peers SET online = 0 WHERE device_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }
        Ok(ids)
    }

    pub fn delete_peer(&self, device_id: &str) -> Result<(), String> {
        let id = normalize_device_id(device_id);
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute("DELETE FROM peers WHERE device_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_conversations(&self) -> Result<Vec<Conversation>, String> {
        self.ensure_default_group()?;
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, kind, peer_device_id, updated_at FROM conversations
                 ORDER BY updated_at DESC, title ASC",
            )
            .map_err(|e| format!("读取会话失败: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let kind: String = row.get(2)?;
                Ok(Conversation {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    kind: if kind == "group" { ConversationKind::Group } else { ConversationKind::Direct },
                    peer_device_id: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            })
            .map_err(|e| format!("读取会话失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析会话失败: {e}"))
    }

    pub fn delete_direct_conversation(&self, conversation_id: &str) -> Result<bool, String> {
        let conversation_id = conversation_id.trim();
        if conversation_id.is_empty() {
            return Err("会话标识不能为空".to_string());
        }
        let mut conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let kind: Option<String> = tx
            .query_row(
                "SELECT kind FROM conversations WHERE id = ?1",
                params![conversation_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some(kind) = kind else { return Ok(false) };
        if kind != "direct" {
            return Err("只能删除单聊会话".to_string());
        }
        tx.execute("DELETE FROM messages WHERE conversation_id = ?1", params![conversation_id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM conversations WHERE id = ?1", params![conversation_id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// 发送侧写入（同 id 更新状态）。
    pub fn upsert_message(&self, message: &Message) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute(
            "INSERT INTO messages (id, conversation_id, sender_device_id, content, message_type, file_name, file_size, file_url, file_mime_type, status, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status",
            params![
                message.id, message.conversation_id, message.sender_device_id, message.content,
                message.message_type, message.file_name, message.file_size, message.file_url,
                message.file_mime_type, message.status, message.created_at
            ],
        )
        .map_err(|e| format!("保存消息失败: {e}"))?;
        conn.execute(
            "UPDATE conversations SET updated_at = MAX(updated_at, ?1) WHERE id = ?2",
            params![message.created_at, message.conversation_id],
        )
        .ok();
        Ok(())
    }

    /// 接收侧写入：已存在同 id 消息时不覆盖（返回 false）。
    pub fn insert_message_if_absent(&self, message: &Message) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let changed = conn
            .execute(
                "INSERT OR IGNORE INTO messages (id, conversation_id, sender_device_id, content, message_type, file_name, file_size, file_url, file_mime_type, status, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    message.id, message.conversation_id, message.sender_device_id, message.content,
                    message.message_type, message.file_name, message.file_size, message.file_url,
                    message.file_mime_type, message.status, message.created_at
                ],
            )
            .map_err(|e| format!("保存消息失败: {e}"))?;
        if changed > 0 {
            conn.execute(
                "UPDATE conversations SET updated_at = MAX(updated_at, ?1) WHERE id = ?2",
                params![message.created_at, message.conversation_id],
            )
            .ok();
        }
        Ok(changed > 0)
    }

    pub fn update_message_status(&self, message_id: &str, status: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        conn.execute(
            "UPDATE messages SET status = ?1 WHERE id = ?2",
            params![status, message_id],
        )
        .map_err(|e| format!("更新消息状态失败: {e}"))?;
        Ok(())
    }

    /// 取某会话最近一页消息（按时间升序）。
    pub fn list_messages_page(
        &self,
        conversation_id: &str,
        before_created_at: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Message>, String> {
        let limit = limit.clamp(1, 500);
        let conn = self.conn.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, conversation_id, sender_device_id, content, message_type, file_name, file_size, file_url, file_mime_type, status, created_at
                 FROM (
                    SELECT id, conversation_id, sender_device_id, content, message_type, file_name, file_size, file_url, file_mime_type, status, created_at
                    FROM messages WHERE conversation_id = ?1 AND (?2 IS NULL OR created_at < ?2)
                    ORDER BY created_at DESC LIMIT ?3
                 )
                 ORDER BY created_at ASC",
            )
            .map_err(|e| format!("读取消息失败: {e}"))?;
        let rows = stmt
            .query_map(params![conversation_id, before_created_at, limit], |row| {
                Ok(Message {
                    id: row.get(0)?,
                    conversation_id: row.get(1)?,
                    sender_device_id: row.get(2)?,
                    content: row.get(3)?,
                    message_type: row.get(4)?,
                    file_name: row.get(5)?,
                    file_size: row.get(6)?,
                    file_url: row.get(7)?,
                    file_mime_type: row.get(8)?,
                    status: row.get(9)?,
                    created_at: row.get(10)?,
                })
            })
            .map_err(|e| format!("读取消息失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析消息失败: {e}"))
    }
}

fn row_to_peer(row: &rusqlite::Row<'_>) -> rusqlite::Result<Peer> {
    Ok(Peer {
        device_id: row.get(0)?,
        nickname: row.get(1)?,
        avatar: row.get(2)?,
        address: row.get(3)?,
        port: row.get::<_, i64>(4)? as u16,
        online: row.get::<_, i64>(5)? == 1,
        last_seen_at: row.get(6)?,
        client_kind: row.get(7)?,
        supports_chat: row.get::<_, i64>(8)? == 1,
        nickname_locked: row.get::<_, i64>(9)? == 1,
        build_version: row.get(10)?,
        build_timestamp: row.get(11)?,
        platform_os: row.get(12)?,
    })
}

/* ───────────────────────────── 网络服务 ───────────────────────────── */

struct SenderEntry {
    conn_id: String,
    tx: mpsc::Sender<WireFrame>,
}

pub struct LanService {
    store: Arc<LanStore>,
    profile: Mutex<Profile>,
    change: SignalTx,
    runtime: tokio::runtime::Handle,
    senders: Mutex<HashMap<String, SenderEntry>>,
    last_error: Mutex<String>,
    announce_tx: Mutex<Option<mpsc::Sender<()>>>,
}

impl LanService {
    pub fn new(data_dir: &Path, change: SignalTx, runtime: tokio::runtime::Handle) -> Arc<Self> {
        let store = LanStore::open(data_dir.join("lanchat.sqlite3"))
            .expect("打开 Lite lanchat.sqlite3 失败");
        let profile = store
            .get_or_create_profile(data_dir)
            .expect("初始化 Lite lanchat 本机身份失败");
        Arc::new(Self {
            store: Arc::new(store),
            profile: Mutex::new(profile),
            change,
            runtime,
            senders: Mutex::new(HashMap::new()),
            last_error: Mutex::new(String::new()),
            announce_tx: Mutex::new(None),
        })
    }

    fn notify(&self, signal: MsgSignal) {
        let _ = self.change.send(signal);
    }

    fn profile_snapshot(&self) -> Profile {
        self.profile.lock().map(|p| p.clone()).unwrap_or(Profile {
            device_id: String::new(),
            nickname: "局域网用户".into(),
            listen_port: DEFAULT_LISTEN_PORT,
            avatar: None,
            nickname_locked: false,
        })
    }

    pub fn profile(&self) -> Profile {
        self.profile_snapshot()
    }

    pub fn store(&self) -> &Arc<LanStore> {
        &self.store
    }

    pub fn last_error(&self) -> String {
        self.last_error.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// 启动 TCP 监听 + UDP 发现 + 广播 + 离线巡检（幂等由调用方保证只调一次）。
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        // 1) 绑定 TCP 监听端口（默认 18145，被占则递增，保证同机多实例可并存）
        let mut listener = None;
        let mut chosen_port = 0u16;
        let start_port = self.profile_snapshot().listen_port.max(1024);
        for offset in 0..32u16 {
            let port = start_port.saturating_add(offset);
            match std::net::TcpListener::bind(("0.0.0.0", port)) {
                Ok(l) => {
                    let _ = l.set_nonblocking(true);
                    listener = Some(l);
                    chosen_port = port;
                    break;
                }
                Err(_) => continue,
            }
        }
        let std_listener = listener.ok_or_else(|| "无法绑定局域网聊天 TCP 端口（18145+）".to_string())?;
        if chosen_port != self.profile_snapshot().listen_port {
            self.store.update_listen_port(chosen_port)?;
            if let Ok(mut p) = self.profile.lock() {
                p.listen_port = chosen_port;
            }
        }
        let tokio_listener = {
            let _guard = self.runtime.enter();
            TcpListener::from_std(std_listener).map_err(|e| format!("监听套接字初始化失败: {e}"))?
        };

        // 2) TCP accept loop
        let this = self.clone();
        self.runtime.spawn(async move {
            loop {
                match tokio_listener.accept().await {
                    Ok((stream, addr)) => {
                        let this2 = this.clone();
                        this.runtime.spawn(async move {
                            let hint = Some((addr.ip().to_string(), addr.port()));
                            if let Err(e) = this2.attach_stream(stream, hint).await {
                                eprintln!("[messages-lan] 入站连接失败: {e}");
                            }
                        });
                    }
                    Err(e) => {
                        eprintln!("[messages-lan] accept 失败: {e}");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            }
        });

        // 3) UDP 发现套接字（SO_REUSEADDR + SO_REUSEPORT：同机多实例都能收到广播）
        let sock = {
            use socket2::{Domain, Protocol, Socket, Type};
            let raw = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
                .map_err(|e| format!("创建 UDP socket 失败: {e}"))?;
            raw.set_reuse_address(true).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            raw.set_reuse_port(true).map_err(|e| e.to_string())?;
            raw.set_broadcast(true).map_err(|e| e.to_string())?;
            raw.set_nonblocking(true).map_err(|e| e.to_string())?;
            raw.bind(&std::net::SocketAddr::from(([0u8, 0, 0, 0], UDP_PRESENCE_PORT)).into())
                .map_err(|e| format!("绑定 UDP {UDP_PRESENCE_PORT} 失败: {e}"))?;
            raw
        };
        let std_sock: std::net::UdpSocket = sock.into();
        let udp_sock = {
            let _guard = self.runtime.enter();
            UdpSocket::from_std(std_sock).map_err(|e| format!("UDP socket 初始化失败: {e}"))?
        };
        let udp_sock = Arc::new(udp_sock);

        // 4) UDP 接收 loop
        let this_udp = self.clone();
        let recv_sock = udp_sock.clone();
        self.runtime.spawn(async move {
            let mut buf = vec![0u8; 8192];
            loop {
                match recv_sock.recv_from(&mut buf).await {
                    Ok((n, addr)) => {
                        let Ok(text) = std::str::from_utf8(&buf[..n]) else { continue };
                        let Some(InboundFrame::PeerStatus(frame)) = decode_wire(text) else { continue };
                        this_udp.handle_peer_status(frame, addr.ip().to_string(), Some(addr.port())).await;
                    }
                    Err(e) => {
                        eprintln!("[messages-lan] UDP 接收失败: {e}");
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                }
            }
        });

        // 5) 广播 loop + 即时刷新信号
        let (announce_tx, mut announce_rx) = mpsc::channel::<()>(8);
        if let Ok(mut slot) = self.announce_tx.lock() {
            *slot = Some(announce_tx);
        }
        let this_bc = self.clone();
        let send_sock = udp_sock.clone();
        self.runtime.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(STATUS_BROADCAST_SECS));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = interval.tick() => {}
                    _ = announce_rx.recv() => {}
                }
                let profile = this_bc.profile_snapshot();
                let frame = WireFrame::PeerStatus(this_bc.status_frame(&profile, false));
                if let Ok(line) = encode_wire(&frame) {
                    let _ = send_sock
                        .send_to(line.as_bytes(), ("255.255.255.255", UDP_PRESENCE_PORT))
                        .await;
                }
                // 顺带通过 TCP 推送在线状态（与 lanchat 一致的保活语义）
                let tcp_frame = WireFrame::PeerStatus(this_bc.status_frame(&profile, true));
                let targets: Vec<mpsc::Sender<WireFrame>> = this_bc
                    .senders
                    .lock()
                    .map(|m| m.values().map(|e| e.tx.clone()).collect())
                    .unwrap_or_default();
                for tx in targets {
                    let _ = tx.try_send(tcp_frame.clone());
                }
            }
        });

        // 6) 离线巡检
        let this_sweep = self.clone();
        self.runtime.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(OFFLINE_SWEEP_SECS));
            loop {
                interval.tick().await;
                let cutoff = now_ms() - PEER_OFFLINE_TIMEOUT_MS;
                if let Ok(ids) = this_sweep.store.mark_stale_peers_offline(cutoff) {
                    if !ids.is_empty() {
                        if let Ok(mut map) = this_sweep.senders.lock() {
                            for id in &ids {
                                map.remove(id);
                            }
                        }
                        this_sweep.notify(MsgSignal::Changed);
                    }
                }
            }
        });

        Ok(())
    }

    fn hello_frame(&self, profile: &Profile) -> HelloFrame {
        HelloFrame {
            device_id: profile.device_id.clone(),
            nickname: profile.nickname.clone(),
            avatar: profile.avatar.clone(),
            nickname_locked: profile.nickname_locked,
            protocol_version: PROTOCOL_VERSION,
            listen_port: profile.listen_port,
            client_kind: "full".to_string(),
            supports_chat: true,
            build_version: "supertool-lite".to_string(),
            build_timestamp: 0,
            platform_os: std::env::consts::OS.to_string(),
            public_key: None,
        }
    }

    fn status_frame(&self, profile: &Profile, includes_avatar: bool) -> PeerStatusFrame {
        PeerStatusFrame {
            device_id: profile.device_id.clone(),
            nickname: profile.nickname.clone(),
            avatar: if includes_avatar { profile.avatar.clone() } else { None },
            includes_avatar,
            nickname_locked: profile.nickname_locked,
            address: None,
            protocol_version: PROTOCOL_VERSION,
            listen_port: profile.listen_port,
            client_kind: "full".to_string(),
            supports_chat: true,
            build_version: "supertool-lite".to_string(),
            build_timestamp: 0,
            platform_os: std::env::consts::OS.to_string(),
            updated_at: now_ms(),
        }
    }

    fn status_frame_without_avatar(&self, profile: &Profile) -> PeerStatusFrame {
        self.status_frame(profile, false)
    }

    fn sender_for(&self, device_id: &str) -> Option<mpsc::Sender<WireFrame>> {
        self.senders
            .lock()
            .ok()
            .and_then(|m| m.get(&normalize_device_id(device_id)).map(|e| e.tx.clone()))
    }

    pub fn announce_now(&self) {
        if let Ok(slot) = self.announce_tx.lock() {
            if let Some(tx) = slot.as_ref() {
                let _ = tx.try_send(());
            }
        }
    }

    pub fn update_nickname(&self, nickname: &str) -> Result<(), String> {
        let profile = self.store.update_nickname(nickname)?;
        if let Ok(mut slot) = self.profile.lock() {
            *slot = profile.clone();
        }
        let frame = WireFrame::PeerStatus(self.status_frame(&profile, true));
        let targets: Vec<mpsc::Sender<WireFrame>> = self
            .senders
            .lock()
            .map(|m| m.values().map(|e| e.tx.clone()).collect())
            .unwrap_or_default();
        for tx in targets {
            let _ = tx.try_send(frame.clone());
        }
        self.announce_now();
        self.notify(MsgSignal::Changed);
        Ok(())
    }

    pub fn connect_manual(self: &Arc<Self>, address: &str, port: u16) -> Result<(), String> {
        let address = address.trim().to_string();
        if address.is_empty() {
            return Err("请输入设备 IP 地址".to_string());
        }
        if port == 0 {
            return Err("端口必须在 1-65535 之间".to_string());
        }
        let this = self.clone();
        self.runtime.spawn(async move {
            if let Err(e) = this.connect_peer(address.clone(), port).await {
                if let Ok(mut slot) = this.last_error.lock() {
                    *slot = format!("连接 {}:{} 失败: {}", address, port, e);
                }
                this.notify(MsgSignal::Changed);
            }
        });
        Ok(())
    }

    /// 连接对端（类型擦除的 Future，避免 `attach_stream` → spawn → `handle_peer_status` →
    /// spawn → `connect_peer` 的 opaque 递归类型环）。
    fn connect_peer(
        self: &Arc<Self>,
        address: String,
        port: u16,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Peer, String>> + Send + 'static>> {
        let this = self.clone();
        Box::pin(async move { this.connect_peer_inner(address, port).await })
    }

    async fn connect_peer_inner(self: &Arc<Self>, address: String, port: u16) -> Result<Peer, String> {
        let stream = tokio::time::timeout(
            Duration::from_secs(5),
            TcpStream::connect((address.as_str(), port)),
        )
        .await
        .map_err(|_| "连接超时（5 秒）".to_string())?
        .map_err(|e| format!("连接失败: {e}"))?;
        self.attach_stream(stream, Some((address, port))).await
    }

    async fn attach_stream(
        self: &Arc<Self>,
        stream: TcpStream,
        remote_hint: Option<(String, u16)>,
    ) -> Result<Peer, String> {
        let profile = self.profile_snapshot();
        let (reader, mut writer) = stream.into_split();
        let hello_line = encode_wire(&WireFrame::Hello(self.hello_frame(&profile)))?;
        writer
            .write_all(hello_line.as_bytes())
            .await
            .map_err(|e| format!("发送握手失败: {e}"))?;
        let mut lines = BufReader::new(reader).lines();
        let first = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .map_err(|_| "等待对方握手超时".to_string())?
            .map_err(|e| format!("读取握手失败: {e}"))?
            .ok_or_else(|| "对方未发送握手".to_string())?;
        let remote_hello = match decode_wire(&first) {
            Some(InboundFrame::Hello(h)) => h,
            _ => return Err("对方握手格式不正确".to_string()),
        };
        let remote_id = normalize_device_id(&remote_hello.device_id);
        if remote_id.is_empty() || remote_id == normalize_device_id(&profile.device_id) {
            return Err("不能连接本机设备".to_string());
        }
        let (address, fallback_port) =
            remote_hint.unwrap_or_else(|| ("0.0.0.0".to_string(), remote_hello.listen_port));
        let port = if remote_hello.listen_port > 0 {
            remote_hello.listen_port
        } else {
            fallback_port
        };
        let peer = Peer {
            device_id: remote_id.clone(),
            nickname: if remote_hello.nickname.trim().is_empty() { "局域网用户".into() } else { remote_hello.nickname.clone() },
            avatar: remote_hello.avatar.clone(),
            address: if address.trim().is_empty() { "0.0.0.0".into() } else { address },
            port,
            online: true,
            last_seen_at: now_ms(),
            client_kind: remote_hello.client_kind.clone(),
            supports_chat: remote_hello.supports_chat,
            nickname_locked: remote_hello.nickname_locked,
            build_version: remote_hello.build_version.clone(),
            build_timestamp: remote_hello.build_timestamp,
            platform_os: remote_hello.platform_os.clone(),
        };
        let peer = self.store.upsert_peer(&peer)?;
        self.notify(MsgSignal::Changed);

        let (tx, mut rx) = mpsc::channel::<WireFrame>(256);
        let conn_id = uuid::Uuid::new_v4().to_string();
        if let Ok(mut map) = self.senders.lock() {
            map.insert(
                peer.device_id.clone(),
                SenderEntry { conn_id: conn_id.clone(), tx: tx.clone() },
            );
        }
        let _ = tx.try_send(WireFrame::PeerStatus(self.status_frame(&profile, false)));

        // 写任务
        let this_w = self.clone();
        let writer_peer_id = peer.device_id.clone();
        let writer_conn_id = conn_id.clone();
        self.runtime.spawn(async move {
            while let Some(frame) = rx.recv().await {
                let Ok(line) = encode_wire(&frame) else { break };
                if writer.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
            if let Ok(mut map) = this_w.senders.lock() {
                let should_remove = map
                    .get(&writer_peer_id)
                    .map(|e| e.conn_id == writer_conn_id)
                    .unwrap_or(false);
                if should_remove {
                    map.remove(&writer_peer_id);
                }
            }
            this_w.notify(MsgSignal::Changed);
        });

        // 读任务
        let this_r = self.clone();
        let ack_tx = tx.clone();
        let local_device_id = profile.device_id.clone();
        let peer_address = peer.address.clone();
        let peer_listen_port = peer.port;
        self.runtime.spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                let Some(frame) = decode_wire(&line) else { continue };
                match frame {
                    InboundFrame::ChatMessage(frame) => {
                        if !this_r.profile_snapshot().nickname.is_empty() {
                            let conversation_id = inbound_conversation_id(&frame, &local_device_id);
                            if frame.encrypted {
                                continue;
                            }
                            let message = Message {
                                id: frame.message_id.clone(),
                                conversation_id: conversation_id.clone(),
                                sender_device_id: normalize_device_id(&frame.sender_device_id),
                                content: frame.content.clone(),
                                message_type: frame.message_type.clone(),
                                file_name: frame
                                    .file_meta
                                    .as_ref()
                                    .and_then(|m| m.get("name").and_then(|v| v.as_str()).map(|s| s.to_string())),
                                file_size: frame
                                    .file_meta
                                    .as_ref()
                                    .and_then(|m| m.get("size").and_then(|v| v.as_i64())),
                                file_url: frame
                                    .file_meta
                                    .as_ref()
                                    .and_then(|m| m.get("url").and_then(|v| v.as_str()).map(|s| s.to_string())),
                                file_mime_type: None,
                                status: "delivered".to_string(),
                                created_at: frame.created_at,
                            };
                            match this_r.store.insert_message_if_absent(&message) {
                                Ok(true) => {
                                    this_r.notify(MsgSignal::Incoming(conversation_id));
                                }
                                Ok(false) => {}
                                Err(e) => eprintln!("[messages-lan] 保存消息失败: {e}"),
                            }
                            let _ = ack_tx.try_send(WireFrame::Ack(AckFrame { message_id: frame.message_id }));
                        }
                    }
                    InboundFrame::PeerStatus(frame) => {
                        let incoming_id = normalize_device_id(&frame.device_id);
                        if incoming_id == normalize_device_id(&local_device_id) {
                            continue;
                        }
                        this_r
                            .handle_peer_status(frame, peer_address.clone(), Some(peer_listen_port))
                            .await;
                    }
                    InboundFrame::Ack(frame) => {
                        let _ = this_r.store.update_message_status(&frame.message_id, "delivered");
                        this_r.notify(MsgSignal::Changed);
                    }
                    InboundFrame::Ping => {
                        let _ = ack_tx.try_send(WireFrame::Pong);
                    }
                    InboundFrame::Hello(_) | InboundFrame::Pong | InboundFrame::Other(_) => {}
                }
            }
            this_r.notify(MsgSignal::Changed);
        });

        Ok(peer)
    }

    async fn handle_peer_status(
        self: &Arc<Self>,
        frame: PeerStatusFrame,
        source_address: String,
        source_port: Option<u16>,
    ) {
        let profile = self.profile_snapshot();
        let device_id = normalize_device_id(&frame.device_id);
        if device_id.is_empty() || device_id == normalize_device_id(&profile.device_id) {
            return;
        }
        let existing = self.store.get_peer(&device_id).ok().flatten();
        // UDP 发送方端口是临时端口；TCP 来源是连接端口，都不能当对端监听端口。
        // 监听端口以帧里的 listen_port 为准，其次保留库中已有值。
        let listen_port = if frame.listen_port > 0 {
            frame.listen_port
        } else if let Some(p) = &existing {
            p.port
        } else {
            source_port.unwrap_or(DEFAULT_LISTEN_PORT)
        };
        let peer = Peer {
            device_id: device_id.clone(),
            nickname: if frame.nickname.trim().is_empty() { "局域网用户".into() } else { frame.nickname.clone() },
            avatar: if frame.includes_avatar { frame.avatar.clone() } else { existing.as_ref().and_then(|p| p.avatar.clone()) },
            address: if source_address.trim().is_empty() || source_address == "0.0.0.0" {
                existing.as_ref().map(|p| p.address.clone()).unwrap_or_else(|| "127.0.0.1".into())
            } else {
                source_address.clone()
            },
            port: listen_port,
            online: true,
            last_seen_at: now_ms(),
            client_kind: frame.client_kind.clone(),
            supports_chat: frame.supports_chat,
            nickname_locked: frame.nickname_locked,
            build_version: frame.build_version.clone(),
            build_timestamp: frame.build_timestamp,
            platform_os: frame.platform_os.clone(),
        };
        if let Err(e) = self.store.upsert_peer(&peer) {
            eprintln!("[messages-lan] 保存设备失败: {e}");
            return;
        }
        self.notify(MsgSignal::Changed);

        // 发现后自动建立 TCP 连接（已有连接则跳过）
        let needs_connect = self
            .senders
            .lock()
            .map(|m| !m.contains_key(&device_id))
            .unwrap_or(false);
        if needs_connect && !peer.address.is_empty() && peer.port > 0 && peer.supports_chat {
            let this = self.clone();
            let address = peer.address.clone();
            let port = peer.port;
            self.runtime.spawn(async move {
                if let Err(e) = this.connect_peer(address, port).await {
                    eprintln!("[messages-lan] 自动连接失败: {e}");
                }
            });
        }
    }

    /// 发送文本消息（群聊广播 / 单聊直发）。同步落库，异步投递并更新状态。
    pub fn send_text(self: &Arc<Self>, conversation_id: &str, content: &str) -> Result<(), String> {
        let content = content.trim();
        if content.is_empty() {
            return Err("消息内容不能为空".to_string());
        }
        if content.chars().count() > MAX_MESSAGE_CHARS {
            return Err(format!("消息过长（最多 {MAX_MESSAGE_CHARS} 字）"));
        }
        let conversation_id = conversation_id.trim();
        if conversation_id.is_empty() {
            return Err("未选择会话".to_string());
        }
        let profile = self.profile_snapshot();
        let message = Message {
            id: uuid::Uuid::new_v4().to_string(),
            conversation_id: conversation_id.to_string(),
            sender_device_id: profile.device_id.clone(),
            content: content.to_string(),
            message_type: "text".to_string(),
            file_name: None,
            file_size: None,
            file_url: None,
            file_mime_type: None,
            status: "sending".to_string(),
            created_at: now_ms(),
        };
        self.store.upsert_message(&message)?;
        self.notify(MsgSignal::Changed);

        let frame = ChatMessageFrame {
            message_id: message.id.clone(),
            conversation_id: conversation_id.to_string(),
            sender_device_id: profile.device_id.clone(),
            content: content.to_string(),
            message_type: "text".to_string(),
            file_meta: None,
            encrypted: false,
            nonce: None,
            key_version: None,
            simulation: None,
            created_at: message.created_at,
        };
        let this = self.clone();
        let conv = conversation_id.to_string();
        let msg_id = message.id.clone();
        let wire = WireFrame::ChatMessage(frame);
        self.runtime.spawn(async move {
            let mut delivered = false;
            if conv == DEFAULT_GROUP_ID {
                let targets: Vec<mpsc::Sender<WireFrame>> = this
                    .senders
                    .lock()
                    .map(|m| m.values().map(|e| e.tx.clone()).collect())
                    .unwrap_or_default();
                for tx in targets {
                    if tx.try_send(wire.clone()).is_ok() {
                        delivered = true;
                    }
                }
            } else {
                if let Some(tx) = this.sender_for(&conv) {
                    delivered = tx.try_send(wire.clone()).is_ok();
                }
                if !delivered {
                    if let Ok(Some(peer)) = this.store.get_peer(&conv) {
                        if this.connect_peer(peer.address.clone(), peer.port).await.is_ok() {
                            if let Some(tx) = this.sender_for(&conv) {
                                delivered = tx.try_send(wire.clone()).is_ok();
                            }
                        }
                    }
                }
            }
            let status = if delivered { "sent" } else { "failed" };
            let _ = this.store.update_message_status(&msg_id, status);
            this.notify(MsgSignal::Changed);
        });
        Ok(())
    }

    pub fn delete_conversation(&self, conversation_id: &str) -> Result<bool, String> {
        let removed = self.store.delete_direct_conversation(conversation_id)?;
        if removed {
            self.notify(MsgSignal::Changed);
        }
        Ok(removed)
    }

    pub fn messages(&self, conversation_id: &str, before: Option<i64>) -> Vec<Message> {
        self.store
            .list_messages_page(conversation_id, before, 200)
            .unwrap_or_default()
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        self.store.list_conversations().unwrap_or_default()
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.store.list_peers().unwrap_or_default()
    }

    pub fn get_peer(&self, device_id: &str) -> Option<Peer> {
        self.store.get_peer(device_id).ok().flatten()
    }
}

/* ───────────────────────────── 纯逻辑测试工具 ───────────────────────────── */

/// 把消息列表格式化为界面展示用时间（HH:MM）；跨天显示 MM-DD HH:MM。
pub fn format_message_time(created_at_ms: i64, now_ms: i64) -> String {
    let dt = chrono::DateTime::from_timestamp_millis(created_at_ms);
    let Some(dt) = dt else { return String::new() };
    let local = dt.with_timezone(&chrono::Local);
    let now_local = chrono::DateTime::from_timestamp_millis(now_ms)
        .map(|d| d.with_timezone(&chrono::Local));
    let same_day = now_local
        .map(|n| n.format("%Y-%m-%d").to_string() == local.format("%Y-%m-%d").to_string())
        .unwrap_or(false);
    if same_day {
        local.format("%H:%M").to_string()
    } else {
        local.format("%m-%d %H:%M").to_string()
    }
}

/// 会话标题：群聊固定用库内标题，单聊优先设备昵称。
pub fn conversation_title(conv: &Conversation, peers: &[Peer], profile: &Profile) -> String {
    match conv.kind {
        ConversationKind::Group => {
            if conv.title.trim().is_empty() { GROUP_TITLE.to_string() } else { conv.title.clone() }
        }
        ConversationKind::Direct => {
            let pid = conv.peer_device_id.as_deref().unwrap_or(&conv.id);
            peers
                .iter()
                .find(|p| normalize_device_id(&p.device_id) == normalize_device_id(pid))
                .map(|p| p.nickname.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if !conv.title.trim().is_empty() {
                        conv.title.clone()
                    } else if normalize_device_id(pid) == normalize_device_id(&profile.device_id) {
                        "我自己".into()
                    } else {
                        pid.to_string()
                    }
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "supertool-lite-msg-{}-{}-{}",
            tag,
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn wire_frames_match_lanchat_json_shape() {
        let hello = WireFrame::Hello(HelloFrame {
            device_id: "aa:bb:cc:dd:ee:ff".into(),
            nickname: "测试机".into(),
            avatar: None,
            nickname_locked: false,
            protocol_version: 1,
            listen_port: 18145,
            client_kind: "full".into(),
            supports_chat: true,
            build_version: "supertool-lite".into(),
            build_timestamp: 0,
            platform_os: "linux".into(),
            public_key: None,
        });
        let line = encode_wire(&hello).unwrap();
        assert!(line.ends_with('\n'));
        let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["type"], "Hello");
        assert_eq!(v["payload"]["device_id"], "aa:bb:cc:dd:ee:ff");
        assert_eq!(v["payload"]["listen_port"], 18145);
        match decode_wire(&line) {
            Some(InboundFrame::Hello(h)) => {
                assert_eq!(h.nickname, "测试机");
                assert_eq!(h.protocol_version, 1);
            }
            other => panic!("unexpected decode: {:?}", other),
        }

        let chat = WireFrame::ChatMessage(ChatMessageFrame {
            message_id: "m1".into(),
            conversation_id: "peer-id".into(),
            sender_device_id: "me".into(),
            content: "你好".into(),
            message_type: "text".into(),
            file_meta: None,
            encrypted: false,
            nonce: None,
            key_version: None,
            simulation: None,
            created_at: 1234,
        });
        let line = encode_wire(&chat).unwrap();
        let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["type"], "ChatMessage");
        assert_eq!(v["payload"]["content"], "你好");
        assert!(v["payload"].get("simulation").is_none());
        match decode_wire(&line) {
            Some(InboundFrame::ChatMessage(c)) => {
                assert_eq!(c.content, "你好");
                assert_eq!(c.created_at, 1234);
            }
            other => panic!("unexpected decode: {:?}", other),
        }
    }

    #[test]
    fn unknown_and_ping_frames_decode_gracefully() {
        assert_eq!(decode_wire(r#"{"type":"Ping"}"#), Some(InboundFrame::Ping));
        assert_eq!(decode_wire(r#"{"type":"Pong"}"#), Some(InboundFrame::Pong));
        match decode_wire(r#"{"type":"Game","payload":{"game":"gomoku"}}"#) {
            Some(InboundFrame::Other(t)) => assert_eq!(t, "Game"),
            other => panic!("unexpected: {:?}", other),
        }
        assert!(decode_wire("not json").is_none());
    }

    #[test]
    fn inbound_conversation_mapping() {
        let frame = ChatMessageFrame {
            message_id: "m".into(),
            conversation_id: "lan-room".into(),
            sender_device_id: "peer-1".into(),
            content: "x".into(),
            message_type: "text".into(),
            file_meta: None,
            encrypted: false,
            nonce: None,
            key_version: None,
            simulation: None,
            created_at: 1,
        };
        assert_eq!(inbound_conversation_id(&frame, "me"), DEFAULT_GROUP_ID);
        let mut direct = frame.clone();
        direct.conversation_id = "ME".into();
        direct.sender_device_id = "Peer-2".into();
        assert_eq!(inbound_conversation_id(&direct, "me"), "peer-2");
    }

    #[test]
    fn device_id_stable_and_distinct_per_data_dir() {
        let a = tmp_dir("dev-a");
        let b = tmp_dir("dev-b");
        let ida1 = resolve_lite_device_id(&a);
        let ida2 = resolve_lite_device_id(&a);
        let idb = resolve_lite_device_id(&b);
        assert_eq!(ida1, ida2);
        assert_ne!(ida1, idb);
        assert_eq!(ida1.matches(':').count(), 5);
    }

    #[test]
    fn store_roundtrip_peer_conversation_message_history_and_offline() {
        let dir = tmp_dir("store");
        let store = LanStore::open(dir.join("lanchat.sqlite3")).unwrap();
        let profile = store.get_or_create_profile(&dir).unwrap();
        assert!(!profile.device_id.is_empty());
        assert_eq!(profile.listen_port, DEFAULT_LISTEN_PORT);

        let convs = store.list_conversations().unwrap();
        assert!(convs.iter().any(|c| c.id == DEFAULT_GROUP_ID && c.title == GROUP_TITLE));

        let peer = Peer {
            device_id: "AA:BB:CC:DD:EE:01".into(),
            nickname: "对方设备".into(),
            avatar: None,
            address: "192.0.2.10".into(),
            port: 18146,
            online: true,
            last_seen_at: now_ms(),
            client_kind: "full".into(),
            supports_chat: true,
            nickname_locked: false,
            build_version: String::new(),
            build_timestamp: 0,
            platform_os: "linux".into(),
        };
        let stored = store.upsert_peer(&peer).unwrap();
        assert_eq!(stored.device_id, "aa:bb:cc:dd:ee:01");
        let convs = store.list_conversations().unwrap();
        let direct = convs.iter().find(|c| c.id == "aa:bb:cc:dd:ee:01").expect("direct conversation created");
        assert_eq!(direct.title, "对方设备");

        // 接收消息只写一次
        let incoming = Message {
            id: "msg-in".into(),
            conversation_id: "aa:bb:cc:dd:ee:01".into(),
            sender_device_id: "aa:bb:cc:dd:ee:01".into(),
            content: "第一条来自对方的真实消息".into(),
            message_type: "text".into(),
            file_name: None,
            file_size: None,
            file_url: None,
            file_mime_type: None,
            status: "delivered".into(),
            created_at: 1000,
        };
        assert!(store.insert_message_if_absent(&incoming).unwrap());
        assert!(!store.insert_message_if_absent(&incoming).unwrap());

        // 发送消息状态更新
        let outgoing = Message {
            id: "msg-out".into(),
            conversation_id: DEFAULT_GROUP_ID.into(),
            sender_device_id: profile.device_id.clone(),
            content: "局域网频道消息".into(),
            message_type: "text".into(),
            status: "sending".into(),
            created_at: 2000,
            file_name: None,
            file_size: None,
            file_url: None,
            file_mime_type: None,
        };
        store.upsert_message(&outgoing).unwrap();
        store.update_message_status(&outgoing.id, "delivered").unwrap();

        let list = store.list_messages_page(DEFAULT_GROUP_ID, None, 50).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].content, "局域网频道消息");
        assert_eq!(list[0].status, "delivered");

        let list2 = store.list_messages_page("aa:bb:cc:dd:ee:01", None, 50).unwrap();
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].content, "第一条来自对方的真实消息");

        let offline = store.mark_stale_peers_offline(now_ms() + 10_000).unwrap();
        assert_eq!(offline, vec!["aa:bb:cc:dd:ee:01".to_string()]);
        assert!(!store.get_peer("aa:bb:cc:dd:ee:01").unwrap().unwrap().online);

        // 删除单聊：删掉会话与消息，不删群聊
        store.delete_direct_conversation("aa:bb:cc:dd:ee:01").unwrap();
        assert!(store.list_conversations().unwrap().iter().all(|c| c.id != "aa:bb:cc:dd:ee:01"));
        assert!(store.list_messages_page("aa:bb:cc:dd:ee:01", None, 50).unwrap().is_empty());
        assert_eq!(store.delete_direct_conversation(DEFAULT_GROUP_ID).unwrap_err(), "只能删除单聊会话");
    }

    /// 两个 LanService 通过真实 TCP 线协议互发消息，验证握手、群发、Ack 与落盘。
    #[test]
    fn two_services_exchange_group_message_over_tcp_protocol() {
        let dir_a = tmp_dir("tcp-a");
        let dir_b = tmp_dir("tcp-b");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (tx_a, mut rx_a) = mpsc::unbounded_channel();
        let (tx_b, mut rx_b) = mpsc::unbounded_channel();
        let svc_a = LanService::new(&dir_a, tx_a, rt.handle().clone());
        let svc_b = LanService::new(&dir_b, tx_b, rt.handle().clone());
        // ensure distinct device ids (per data dir seed) & set listen ports
        assert_ne!(svc_a.profile().device_id, svc_b.profile().device_id);

        let (port_a, port_b) = rt.block_on(async {
            let la = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let lb = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let pa = la.local_addr().unwrap().port();
            let pb = lb.local_addr().unwrap().port();
            la.set_nonblocking(true).unwrap();
            lb.set_nonblocking(true).unwrap();
            svc_a.store().update_listen_port(pa).unwrap();
            svc_b.store().update_listen_port(pb).unwrap();
            *svc_a.profile.lock().unwrap() = svc_a.store().get_profile().unwrap().unwrap();
            *svc_b.profile.lock().unwrap() = svc_b.store().get_profile().unwrap().unwrap();

            let ta = TcpListener::from_std(la).unwrap();
            let tb = TcpListener::from_std(lb).unwrap();
            let sa = svc_a.clone();
            let sb = svc_b.clone();
            rt.spawn(async move {
                loop {
                    if let Ok((stream, _)) = ta.accept().await {
                        let s = sa.clone();
                        let s_task = s.clone();
                        s.runtime.spawn(async move {
                            let _ = s_task.attach_stream(stream, None).await;
                        });
                    }
                }
            });
            rt.spawn(async move {
                loop {
                    if let Ok((stream, _)) = tb.accept().await {
                        let s = sb.clone();
                        let s_task = s.clone();
                        s.runtime.spawn(async move {
                            let _ = s_task.attach_stream(stream, None).await;
                        });
                    }
                }
            });
            (pa, pb)
        });

        // A 主动连 B
        let svc_a2 = svc_a.clone();
        let svc_b2 = svc_b.clone();
        let _ = port_b;
        let _ = port_a;
        let sent = rt.block_on(async move {
            let peer_b = svc_b2.profile();
            let pb = peer_b.listen_port;
            svc_a2.connect_peer("127.0.0.1".into(), pb).await.ok();
            for _ in 0..100 {
                if svc_a2.sender_for(&peer_b.device_id).is_some()
                    && svc_b2.sender_for(&svc_a2.profile().device_id).is_some()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(svc_a2.sender_for(&peer_b.device_id).is_some(), "A should hold sender to B");
            svc_a2.send_text(DEFAULT_GROUP_ID, "跨实例群聊消息").unwrap();
            for _ in 0..150 {
                let msgs = svc_b2.messages(DEFAULT_GROUP_ID, None);
                if msgs.iter().any(|m| m.content == "跨实例群聊消息") {
                    for _ in 0..50 {
                        if let Some(m) = svc_a2.messages(DEFAULT_GROUP_ID, None).first() {
                            if m.status == "delivered" {
                                break;
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            false
        });
        assert!(sent, "B should persist the message from A over TCP");
        let b_msgs = svc_b.messages(DEFAULT_GROUP_ID, None);
        let m = b_msgs.iter().find(|m| m.content == "跨实例群聊消息").expect("message on B");
        assert_eq!(m.sender_device_id, svc_a.profile().device_id);
        assert_eq!(m.status, "delivered");
        let a_msgs = svc_a.messages(DEFAULT_GROUP_ID, None);
        let am = a_msgs.iter().find(|m| m.content == "跨实例群聊消息").expect("message on A");
        assert_eq!(am.status, "delivered");
        // drain channels so senders don't accumulate
        while rx_a.try_recv().is_ok() {}
        while rx_b.try_recv().is_ok() {}
    }
}
