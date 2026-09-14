//! IM（用户级即时通讯）命令层。
//!
//! 多用户 IM：服务器中转、JWT 身份、跨网可用。与 LAN 设备级协作并存。
//! 本模块只做纯库操作（读/写 SQLite + 文件分片落盘），**不感知 webserver 的
//! 定向推送**——推送由 webserver dispatch 层在命令成功后调 `EventBus.emit_to_user`
//! 完成。core 命令均返回可序列化的 `serde_json::Value`。

use crate::db::im::{self, ImConversation, ImFile, ImMessage};
use crate::logic::CoreService;
use crate::logic::data_dir;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

/// 分片大小：1MB（base64 后 ~1.37MB/帧，WS 帧安全）
pub const IM_CHUNK_SIZE: usize = 1024 * 1024;
/// 单文件上限 100MB
pub const IM_MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;
/// 单 chunk base64 解码后 ≤ 2MB
pub const IM_MAX_CHUNK_BYTES: usize = 2 * 1024 * 1024;

/// 上传进度：fileId → 已收到的 chunk index 集合（进程内幂等去重，断点续传用）
static UPLOAD_CHUNKS: LazyLock<Mutex<HashMap<String, HashSet<u64>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// 上传接收方：fileId → receiver_id（start 时记录，complete/cancel 用）
static UPLOAD_RECEIVERS: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn new_id(prefix: &str) -> String {
    format!("{}_{}", prefix, uuid::Uuid::new_v4().simple())
}

/// 取会话对方的 user_id（用于校验成员 / 推送目标）
fn other_id(conv: &ImConversation, me: &str) -> Option<String> {
    if conv.user_a == me {
        Some(conv.user_b.clone())
    } else if conv.user_b == me {
        Some(conv.user_a.clone())
    } else {
        None
    }
}

/// 校验当前用户是会话成员，返回会话
fn require_member(
    core: &CoreService,
    me: &str,
    conversation_id: &str,
) -> Result<ImConversation, String> {
    let conv = core
        .db_read(|conn| im::get_conversation_by_id(conn, conversation_id))??
        .ok_or("会话不存在")?;
    if conv.user_a != me && conv.user_b != me {
        return Err("无权访问该会话".to_string());
    }
    Ok(conv)
}

// =================== Users ===================

/// 全量用户列表（不含当前自己？包含，前端过滤）。core 返回 id/username，
/// online 由 dispatch 层合并（EventBus.online_users）。
pub fn im_get_users_core(core: &CoreService) -> Result<serde_json::Value, String> {
    let users = core.db_read(|conn| im::all_users(conn))??;
    let arr: Vec<serde_json::Value> = users
        .into_iter()
        .map(|(id, username)| {
            serde_json::json!({
                "id": id,
                "username": username,
            })
        })
        .collect();
    Ok(serde_json::json!({ "success": true, "data": arr }))
}

// =================== Conversations ===================

pub fn im_get_conversations_core(
    core: &CoreService,
    me: &str,
    me_name: &str,
) -> Result<serde_json::Value, String> {
    let convs = core.db_read(|conn| im::get_conversations_for(conn, me))??;
    let mut list = Vec::new();
    for conv in convs {
        let (other_id, other_name) = im::counterpart(&conv, me)
            .unwrap_or_else(|| (String::new(), String::new()));
        let unread: i64 = core
            .db_read(|conn| im::unread_count(conn, &conv.id, me))
            .unwrap_or(Ok(0))
            .unwrap_or(0);
        let last_msg: Option<ImMessage> = core
            .db_read(|conn| im::last_message(conn, &conv.id))
            .ok()
            .and_then(|r| r.ok())
            .flatten();
        list.push(serde_json::json!({
            "id": conv.id,
            "otherUserId": other_id,
            "otherUserName": other_name,
            "meName": me_name,
            "lastMsgAt": conv.last_msg_at,
            "lastMessage": last_msg.map(|m| serde_json::json!({
                "id": m.id,
                "senderId": m.sender_id,
                "senderName": m.sender_name,
                "type": m.msg_type,
                "content": m.content,
                "fileId": m.file_id,
                "createdAt": m.created_at,
            })),
            "unreadCount": unread,
        }));
    }
    Ok(serde_json::json!({ "success": true, "data": list }))
}

// =================== Messages ===================

pub fn im_get_messages_core(
    core: &CoreService,
    me: &str,
    conversation_id: &str,
    before_id: Option<&str>,
    limit: usize,
) -> Result<serde_json::Value, String> {
    let _conv = require_member(core, me, conversation_id)?;
    let lim = if limit == 0 { 50 } else { limit };
    let msgs = core.db_read(|conn| im::get_messages(conn, conversation_id, before_id, lim))??;
    let arr: Vec<serde_json::Value> = msgs
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "conversationId": m.conversation_id,
                "senderId": m.sender_id,
                "senderName": m.sender_name,
                "type": m.msg_type,
                "content": m.content,
                "fileId": m.file_id,
                "status": m.status,
                "createdAt": m.created_at,
            })
        })
        .collect();
    Ok(serde_json::json!({
        "success": true,
        "data": arr,
        "hasMore": arr.len() as usize == lim,
    }))
}

/// 发送文本消息。返回 (message, conversation, receiver_id, receiver_name)。
pub fn im_send_message_core(
    core: &CoreService,
    me_id: &str,
    me_name: &str,
    to_user_id: &str,
    content: &str,
) -> Result<serde_json::Value, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("消息内容不能为空".to_string());
    }
    if to_user_id == me_id {
        return Err("不能给自己发消息".to_string());
    }
    // 校验目标用户存在
    let exists = core.db_read(|conn| im::user_exists(conn, to_user_id))?;
    if !exists {
        return Err("目标用户不存在".to_string());
    }
    let now = now_rfc3339();
    let msg = ImMessage {
        id: new_id("im_msg"),
        conversation_id: im::conversation_id(me_id, to_user_id),
        sender_id: me_id.to_string(),
        sender_name: me_name.to_string(),
        msg_type: "text".to_string(),
        content: content.to_string(),
        file_id: None,
        status: "sent".to_string(),
        created_at: now.clone(),
    };
    core.db_write(|conn| -> Result<(), String> {
        im::upsert_conversation(conn, me_id, me_name, to_user_id, "", &now)?;
        im::insert_message(conn, &msg)?;
        Ok(())
    })??;
    // 刷新 last_msg_at
    let _ = core.db_write(|conn| {
        conn.execute(
            "UPDATE im_conversations SET last_msg_at = ?2 WHERE id = ?1",
            rusqlite::params![msg.conversation_id, now],
        )
    });

    let receiver_name = core
        .db_read(|conn| {
            im::all_users(conn)
                .ok()
                .and_then(|users| {
                    users
                        .into_iter()
                        .find(|(id, _)| id == to_user_id)
                        .map(|(_, name)| name)
                })
        })?
        .unwrap_or_default();

    Ok(serde_json::json!({
        "success": true,
        "message": {
            "id": msg.id,
            "conversationId": msg.conversation_id,
            "senderId": msg.sender_id,
            "senderName": msg.sender_name,
            "type": msg.msg_type,
            "content": msg.content,
            "fileId": msg.file_id,
            "status": msg.status,
            "createdAt": msg.created_at,
        },
        "conversationId": msg.conversation_id,
        "receiverId": to_user_id,
        "receiverName": receiver_name,
    }))
}

pub fn im_mark_read_core(
    core: &CoreService,
    me: &str,
    conversation_id: &str,
    up_to_message_id: &str,
) -> Result<serde_json::Value, String> {
    let conv = require_member(core, me, conversation_id)?;
    let count = core.db_write(|conn| im::mark_read(conn, conversation_id, up_to_message_id))??;
    let other = other_id(&conv, me);
    Ok(serde_json::json!({
        "success": true,
        "marked": count,
        "conversationId": conversation_id,
        "otherUserId": other,
    }))
}

// =================== Files ===================

fn im_storage_dir() -> std::path::PathBuf {
    crate::logic::data_dir::im_dir()
}

fn storage_path_for(file_id: &str, ext: &str) -> std::path::PathBuf {
    im_storage_dir().join(format!("{}.{}", file_id, ext))
}

fn safe_ext(file_name: &str) -> String {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("bin");
    // 只保留字母数字，防路径穿越
    let cleaned: String = ext
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if cleaned.is_empty() {
        "bin".to_string()
    } else {
        cleaned
    }
}

/// 开始上传：校验 + 建 im_files 记录（status=uploading）。
pub fn im_send_file_start_core(
    core: &CoreService,
    me_id: &str,
    me_name: &str,
    to_user_id: &str,
    file_name: &str,
    file_size: u64,
    mime: Option<&str>,
) -> Result<serde_json::Value, String> {
    if to_user_id == me_id {
        return Err("不能给自己发文件".to_string());
    }
    let exists = core.db_read(|conn| im::user_exists(conn, to_user_id))?;
    if !exists {
        return Err("目标用户不存在".to_string());
    }
    if file_size == 0 {
        return Err("文件大小不能为 0".to_string());
    }
    if file_size > IM_MAX_FILE_SIZE {
        return Err(format!("文件超过 100MB 上限（{} bytes）", file_size));
    }
    // 文件名 sanitize：只保留文件名（去目录）
    let file_name = std::path::Path::new(file_name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "unnamed".to_string());
    if file_name.is_empty() {
        return Err("文件名不能为空".to_string());
    }

    let now = now_rfc3339();
    let file_id = new_id("im_file");
    let ext = safe_ext(&file_name);
    let storage_path = storage_path_for(&file_id, &ext);
    // 预创建目录
    if let Err(e) = std::fs::create_dir_all(im_storage_dir()) {
        return Err(format!("创建 IM 存储目录失败: {}", e));
    }

    let rec = ImFile {
        id: file_id.clone(),
        uploader_id: me_id.to_string(),
        file_name: file_name.clone(),
        file_size: file_size as i64,
        mime: mime.unwrap_or("").to_string(),
        storage_path: storage_path.to_string_lossy().to_string(),
        sha256: String::new(),
        status: "uploading".to_string(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    core.db_write(|conn| im::insert_file(conn, &rec))??;
    // 初始化 chunk 集合 + 记录接收方
    UPLOAD_CHUNKS.lock().unwrap().insert(file_id.clone(), HashSet::new());
    UPLOAD_RECEIVERS.lock().unwrap().insert(file_id.clone(), to_user_id.to_string());

    Ok(serde_json::json!({
        "success": true,
        "fileId": file_id,
        "chunkSize": IM_CHUNK_SIZE,
        "fileName": file_name,
        "fileSize": file_size,
        "receiverId": to_user_id,
        "receiverName": "",
        "senderName": me_name,
    }))
}

/// 上传分片：按 (fileId, index) 幂等。返回已收 chunk index 集合（断点续传）。
pub fn im_send_file_chunk_core(
    core: &CoreService,
    me_id: &str,
    file_id: &str,
    index: u64,
    chunk_base64: &str,
) -> Result<serde_json::Value, String> {
    let rec = core
        .db_read(|conn| im::get_file(conn, file_id))??
        .ok_or("文件记录不存在")?;
    if rec.uploader_id != me_id {
        return Err("无权上传该文件".to_string());
    }
    if rec.status != "uploading" {
        return Err(format!("文件状态为 {}，不能继续上传", rec.status));
    }

    // 解码 base64（≤2MB）
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let bytes = STANDARD
        .decode(chunk_base64)
        .map_err(|e| format!("base64 解码失败: {}", e))?;
    if bytes.len() > IM_MAX_CHUNK_BYTES {
        return Err(format!("分片超过 2MB 上限（{} bytes）", bytes.len()));
    }

    let mut map = UPLOAD_CHUNKS.lock().unwrap();
    let set = map.entry(file_id.to_string()).or_default();
    if set.contains(&index) {
        // 幂等：重发已收分片直接返回
        let mut idxs: Vec<u64> = set.iter().copied().collect();
        idxs.sort_unstable();
        return Ok(serde_json::json!({ "success": true, "receivedIndexes": idxs, "duplicate": true }));
    }

    // 追加写磁盘
    let storage_path = std::path::Path::new(&rec.storage_path);
    if let Err(e) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(storage_path)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(&bytes)
        })
    {
        return Err(format!("写入分片失败: {}", e));
    }
    set.insert(index);

    let mut idxs: Vec<u64> = set.iter().copied().collect();
    idxs.sort_unstable();
    Ok(serde_json::json!({ "success": true, "receivedIndexes": idxs }))
}

/// sha256 文件
fn sha256_file(path: &std::path::Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| format!("打开文件失败: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("读取文件失败: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 完成上传：校验 size + sha256，写 type=file 消息，更新会话。
/// 接收方从 start 阶段的 UPLOAD_RECEIVERS 取（内存），发送方恒有。
pub fn im_send_file_complete_core(
    core: &CoreService,
    me_id: &str,
    me_name: &str,
    file_id: &str,
    sha256: &str,
) -> Result<serde_json::Value, String> {
    let rec = core
        .db_read(|conn| im::get_file(conn, file_id))??
        .ok_or("文件记录不存在")?;
    if rec.uploader_id != me_id {
        return Err("无权操作该文件".to_string());
    }
    if rec.status != "uploading" {
        return Err(format!("文件状态为 {}，不能完成", rec.status));
    }

    // 校验磁盘 size
    let meta = std::fs::metadata(&rec.storage_path)
        .map_err(|e| format!("读取文件元数据失败: {}", e))?;
    if meta.len() != rec.file_size as u64 {
        return Err(format!(
            "文件大小不符：预期 {}，实际 {}",
            rec.file_size, meta.len()
        ));
    }

    // 校验 sha256
    let actual_sha = sha256_file(std::path::Path::new(&rec.storage_path))?;
    if sha256.to_lowercase() != actual_sha {
        return Err(format!("SHA256 校验失败：预期 {}，实际 {}", sha256, actual_sha));
    }

    // 接收方从内存取；若缺失（服务器重启导致内存清空），拒绝完成
    let to_user_id = UPLOAD_RECEIVERS
        .lock()
        .unwrap()
        .get(file_id)
        .cloned()
        .ok_or_else(|| "无法确定接收方，上传会话已失效，请重新开始上传".to_string())?;

    let now = now_rfc3339();
    core.db_write(|conn| im::update_file_status(conn, file_id, "completed", &actual_sha, &now))??;

    // 写 type=file 消息
    let conversation_id = im::conversation_id(me_id, &to_user_id);
    let msg = ImMessage {
        id: new_id("im_msg"),
        conversation_id: conversation_id.clone(),
        sender_id: me_id.to_string(),
        sender_name: me_name.to_string(),
        msg_type: "file".to_string(),
        content: format!("[文件] {} ({} bytes)", rec.file_name, rec.file_size),
        file_id: Some(file_id.to_string()),
        status: "sent".to_string(),
        created_at: now.clone(),
    };
    core.db_write(|conn| -> Result<(), String> {
        im::upsert_conversation(conn, me_id, me_name, &to_user_id, "", &now)?;
        im::insert_message(conn, &msg)?;
        Ok(())
    })??;
    let _ = core.db_write(|conn| {
        conn.execute(
            "UPDATE im_conversations SET last_msg_at = ?2 WHERE id = ?1",
            rusqlite::params![conversation_id, now],
        )
    });

    // 清理内存
    UPLOAD_CHUNKS.lock().unwrap().remove(file_id);
    UPLOAD_RECEIVERS.lock().unwrap().remove(file_id);

    let receiver_name = core
        .db_read(|conn| {
            im::all_users(conn)
                .ok()
                .and_then(|users| {
                    users
                        .into_iter()
                        .find(|(id, _)| id == &to_user_id)
                        .map(|(_, name)| name)
                })
        })?
        .unwrap_or_default();

    Ok(serde_json::json!({
        "success": true,
        "file": {
            "id": rec.id,
            "fileName": rec.file_name,
            "fileSize": rec.file_size,
            "mime": rec.mime,
            "status": "completed",
            "sha256": actual_sha,
        },
        "message": {
            "id": msg.id,
            "conversationId": conversation_id,
            "senderId": msg.sender_id,
            "senderName": msg.sender_name,
            "type": "file",
            "content": msg.content,
            "fileId": file_id,
            "status": "sent",
            "createdAt": msg.created_at,
        },
        "conversationId": conversation_id,
        "receiverId": to_user_id,
        "receiverName": receiver_name,
    }))
}

/// 取消上传：删磁盘半成品 + 更新状态 + 清内存。
pub fn im_send_file_cancel_core(
    core: &CoreService,
    me_id: &str,
    file_id: &str,
) -> Result<serde_json::Value, String> {
    let rec = core
        .db_read(|conn| im::get_file(conn, file_id))??
        .ok_or("文件记录不存在")?;
    if rec.uploader_id != me_id {
        return Err("无权操作该文件".to_string());
    }
    // 删磁盘
    let _ = std::fs::remove_file(&rec.storage_path);
    let now = now_rfc3339();
    core.db_write(|conn| im::update_file_status(conn, file_id, "cancelled", "", &now))??;
    UPLOAD_CHUNKS.lock().unwrap().remove(file_id);
    UPLOAD_RECEIVERS.lock().unwrap().remove(file_id);
    Ok(serde_json::json!({
        "success": true,
        "fileId": file_id,
        "status": "cancelled",
    }))
}

/// 取文件元信息（下载方式由 dispatch 层决定：GET 路由或 base64 兜底）。
/// 权限：uploader 或会话成员可读。
pub fn im_get_file_core(
    core: &CoreService,
    me: &str,
    file_id: &str,
) -> Result<serde_json::Value, String> {
    let rec = core
        .db_read(|conn| im::get_file(conn, file_id))??
        .ok_or("文件不存在")?;

    // 权限：uploader 本人 或 文件所在会话的另一方。
    let is_uploader = rec.uploader_id == me;
    let is_member = if !is_uploader {
        // 找包含该文件消息的会话并校验成员
        let conv_id: Option<String> = core
            .db_read(|conn| {
                conn.query_row(
                    "SELECT conversation_id FROM im_messages WHERE file_id = ?1 LIMIT 1",
                    rusqlite::params![file_id],
                    |row| row.get(0),
                )
                .ok()
            })?;
        match conv_id {
            Some(cid) => {
                // db_read 双重包裹：外 Err → 非成员；内 Ok(Some) → 校验成员
                let ok = core
                    .db_read(|conn| im::get_conversation_by_id(conn, &cid))
                    .ok()
                    .and_then(|r| r.ok())
                    .flatten()
                    .map(|conv| conv.user_a == me || conv.user_b == me)
                    .unwrap_or(false);
                ok
            }
            None => false,
        }
    } else {
        true
    };
    if !is_uploader && !is_member {
        return Err("无权下载该文件".to_string());
    }

    Ok(serde_json::json!({
        "success": true,
        "data": {
            "id": rec.id,
            "fileName": rec.file_name,
            "fileSize": rec.file_size,
            "mime": rec.mime,
            "status": rec.status,
            "sha256": rec.sha256,
            "uploaderId": rec.uploader_id,
            "storagePath": rec.storage_path,
        }
    }))
}
/// 接收方：把服务器上的 IM 文件「接收」到本地 im_received 目录（恢复原文件名，重名自动加序号）。
/// 桌面端与服务器同机，文件本就在 data_dir/im/ 下——复制一份语义化的"已接收"副本，
/// 与 LAN 收文件的体验对齐（自动落盘 → 打开/打开文件夹）。
pub fn im_receive_to_local_core(
    core: &CoreService,
    me: &str,
    file_id: &str,
) -> Result<serde_json::Value, String> {
    let rec = core
        .db_read(|conn| im::get_file(conn, file_id))??
        .ok_or("文件不存在")?;

    // 权限：uploader 本人 或 会话另一方（与 im_get_file_core 一致）
    let is_uploader = rec.uploader_id == me;
    if !is_uploader {
        let conv_id: Option<String> = core
            .db_read(|conn| {
                conn.query_row(
                    "SELECT conversation_id FROM im_messages WHERE file_id = ?1 LIMIT 1",
                    rusqlite::params![file_id],
                    |row| row.get(0),
                )
                .ok()
            })?;
        let cid = conv_id.ok_or("无权接收该文件")?;
        let (ua, ub) = crate::db::im::conversation_participants(&cid)?;
        if me != ua && me != ub {
            return Err("无权接收该文件".to_string());
        }
    }

    if rec.status != "completed" {
        return Err("文件尚未传输完成".to_string());
    }

    let src = std::path::PathBuf::from(&rec.storage_path);
    if !src.exists() {
        return Err("服务器文件已不存在".to_string());
    }

    // 接收目录：data_dir/im_received/
    let recv_dir = data_dir::im_received_dir();
    std::fs::create_dir_all(&recv_dir).map_err(|e| format!("创建接收目录失败: {}", e))?;

    // 目标文件名：原文件名（防路径穿越，取 file_name），重名自动 -2/-3…
    let safe_name: String = std::path::Path::new(&rec.file_name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}.bin", file_id));
    let ext = std::path::Path::new(&safe_name)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let stem = safe_name
        .strip_suffix(&ext)
        .unwrap_or(&safe_name)
        .to_string();

    let mut dest = recv_dir.join(&safe_name);
    let mut n = 2;
    while dest.exists() {
        dest = recv_dir.join(format!("{} ({}).{}", stem, n, ext.trim_start_matches('.')));
        n += 1;
    }

    std::fs::copy(&src, &dest).map_err(|e| format!("复制文件失败: {}", e))?;
    let path_str = dest.to_string_lossy().to_string();

    Ok(serde_json::json!({
        "success": true,
        "path": path_str,
        "fileName": rec.file_name,
    }))
}
