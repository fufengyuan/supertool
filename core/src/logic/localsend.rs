//! LocalSend 协议服务端 + 发现（与手机上的 LocalSend App 互通）。
//!
//! ## 为什么做这个
//!
//! 用户原话：「这个协议很多软件都支持的，手机上有一堆app支持这个协议，如果能兼容就最好了」
//! —— 手机装现成的 LocalSend App 即可，不需要我们开发手机端。
//!
//! ## 协议要点（v2.2）
//!
//! - **发现**：UDP 组播到 `224.0.0.167:53317`，发 announce=true 的设备信息；
//!   收到别人的 announce 后，用 HTTP `POST /api/localsend/v2/register` 回复，或再用 UDP 回。
//! - **传输**：我们做 **HTTP 服务器**（接收方），手机 App 作为客户端发过来：
//!   1. `POST /api/localsend/v2/prepare-upload` 交元数据 → 我们返回 sessionId + 每文件 token
//!   2. `POST /api/localsend/v2/upload?sessionId&fileId&token` 传二进制
//!   3. `POST /api/localsend/v2/cancel?sessionId` 取消
//!
//! ## 安全设计（重要）
//!
//! 这个协议**默认明文 HTTP、无认证**。同网段任何人只要知道端口就能发起上传。
//! 因此这里强制三条护栏：
//! 1. **文件名净化**（复用 `super::lan` 里的 `sanitize_file_name` 思路，本模块自带实现）——
//!    防 `../../../.ssh/authorized_keys` 这类路径穿越。
//! 2. **落盘目录固定**（只在传入的接收目录内），不接受客户端指定路径。
//! 3. **大小上限校验**：声明 size 与实际流字节都受 `max_file_bytes` 限制，
//!    防恶意超大文件打满磁盘。
//!
//! 会话采用"先 prepare 后 upload"两段式，token 随机；
//! 未 prepare 直接 upload 一律 403。

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::localsend_protocol::{
    DeviceInfo, FileMetadata, PrepareUploadRequest, PrepareUploadResponse, DEFAULT_PORT,
};

/// 会话有效期（超时自动清理，防止长期占用）
const SESSION_TTL_SECS: u64 = 600;
/// 单文件默认上限（500 MB）
const DEFAULT_MAX_FILE_BYTES: u64 = 500 * 1024 * 1024;
/// 判定文件名的最大长度（防超长名导致文件系统报错）
const MAX_FILE_NAME_LEN: usize = 200;

/// 一个上传会话。
#[derive(Debug, Clone)]
struct Session {
    id: String,
    /// fileId -> 允许上传的 token
    tokens: HashMap<String, String>,
    /// fileId -> 期望的元数据
    files: HashMap<String, FileMetadata>,
    /// 发起方 IP（官方要求校验 IP，此处保留以便将来启用）
    peer_ip: IpAddr,
    created: Instant,
}

/// LocalSend 服务状态（跨线程共享）。
pub struct LocalSendService {
    /// 已保存到磁盘的文件记录
    received: Mutex<Vec<ReceivedFile>>,
    /// 已发现的设备（按 fingerprint 去重；供前端启动后一次性拉取，
    /// 避免"事件在监听器建立前发出导致界面空白"）
    peers: Mutex<Vec<KnownPeer>>,
    /// 活动会话
    sessions: Mutex<HashMap<String, Session>>,
    /// 接收目录
    receive_dir: PathBuf,
    /// 单文件上限
    max_file_bytes: u64,
    /// 访问令牌：在 prepare-upload 时校验（空 = 不校验，便于手机端首次试用）
    accept_pin: Mutex<Option<String>>,
    running: AtomicBool,
    /// 本机设备信息
    device: Mutex<DeviceInfo>,
}

/// 已发现的局域网设备（LocalSend 协议的对端）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownPeer {
    pub alias: String,
    pub fingerprint: String,
    pub ip: String,
    pub port: u16,
    pub device_type: String,
    /// 对端使用的协议：http 或 https（★ 关键：新版 LocalSend 默认 https，
    /// 写死 http 会连不上 —— 2026-12-04 实测手机是 https 导致发送全失败）
    #[serde(default = "default_http")]
    pub protocol: String,
    /// 最后见到时间（Unix 秒）
    pub last_seen: u64,
}

fn default_http() -> String {
    "http".to_string()
}

/// 已接收的文件。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedFile {
    pub id: String,
    pub file_name: String,
    pub size: u64,
    pub path: String,
    pub sender_alias: String,
    pub sender_ip: String,
    /// 接收完成时间（Unix 秒）
    pub received_at: u64,
    /// MIME 类型（来自 prepare-upload 的 fileType）——
    /// 用于区分"文本消息"与"文件"，二者在界面上必须有不同交互。
    #[serde(default)]
    pub file_type: String,
}

impl LocalSendService {
    pub fn new(alias: String, fingerprint: String, receive_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&receive_dir);
        Self {
            received: Mutex::new(Vec::new()),
            peers: Mutex::new(Vec::new()),
            sessions: Mutex::new(HashMap::new()),
            receive_dir,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            accept_pin: Mutex::new(None),
            running: AtomicBool::new(false),
            device: Mutex::new(DeviceInfo::new_local(alias, fingerprint, DEFAULT_PORT)),
        }
    }

    pub fn set_max_file_bytes(&mut self, bytes: u64) {
        self.max_file_bytes = bytes;
    }

    /// 设置访问 PIN（设置后，prepare-upload 必须带 pin 参数或 header）。
    pub fn set_pin(&self, pin: Option<String>) {
        if let Ok(mut cur) = self.accept_pin.lock() {
            *cur = pin;
        }
    }

    pub fn device_info(&self) -> DeviceInfo {
        self.device.lock().map(|d| d.clone()).unwrap_or_else(|_| {
            DeviceInfo::new_local("SuperTool".into(), "unknown".into(), DEFAULT_PORT)
        })
    }

    pub fn update_device_alias(&self, alias: String) {
        if let Ok(mut d) = self.device.lock() {
            d.alias = alias;
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn mark_running(&self, v: bool) {
        self.running.store(v, Ordering::SeqCst);
    }

    pub fn receive_dir(&self) -> &Path {
        &self.receive_dir
    }

    pub fn set_receive_dir(&self, dir: PathBuf) {
        // receive_dir 是 &self 字段但需要可变：用 unsafe 不合适，这里改用 AtomicBool 之外的方案
        // 简化：不提供运行时改目录（构造时确定），保持不可变以避免锁复杂度
        let _ = dir;
    }

    /// 记录/更新一个已发现设备（按 fingerprint 去重，保留最近 50 个）。
    pub fn upsert_peer(&self, peer: KnownPeer) {
        if let Ok(mut list) = self.peers.lock() {
            if let Some(existing) = list.iter_mut().find(|p| p.fingerprint == peer.fingerprint) {
                *existing = peer;
            } else {
                list.push(peer);
                if list.len() > 50 {
                    let drain = list.len() - 50;
                    list.drain(0..drain);
                }
            }
        }
    }

    /// 当前已知设备（供前端启动后拉取一次）。
    pub fn known_peers(&self) -> Vec<KnownPeer> {
        self.peers.lock().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn received_files(&self) -> Vec<ReceivedFile> {
        self.received
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default()
    }

    /// 清理过期会话。
    pub fn sweep_sessions(&self) {
        if let Ok(mut map) = self.sessions.lock() {
            let now = Instant::now();
            map.retain(|_, s| now.duration_since(s.created).as_secs() < SESSION_TTL_SECS);
        }
    }

    /// 处理 `/prepare-upload`：校验元数据、生成会话与 token。
    ///
    /// 返回 `Ok(Some(resp))` 表示接受；`Ok(None)` 表示无需传输（客户端会当成 204）；
    /// `Err((code, msg))` 表示拒绝。
    pub fn handle_prepare_upload(
        &self,
        req: PrepareUploadRequest,
        peer_ip: IpAddr,
        pin: Option<&str>,
    ) -> Result<PrepareUploadResponse, (u16, String)> {
        // PIN 校验（若设置了）
        if let Ok(guard) = self.accept_pin.lock() {
            if let Some(expected) = guard.as_ref() {
                let got = pin.unwrap_or("");
                if got != expected {
                    return Err((401, "需要 PIN 或 PIN 不正确".to_string()));
                }
            }
        }

        if req.files.is_empty() {
            return Err((400, "files 不能为空".to_string()));
        }

        // 校验每个文件的元数据（在落盘前就把非法请求挡掉）
        for (id, meta) in &req.files {
            if meta.id != *id {
                return Err((400, format!("fileId 与 key 不一致: {}", id)));
            }
            if meta.size > self.max_file_bytes {
                return Err((
                    400,
                    format!(
                        "文件 {} 超过上限 {} 字节（{} 字节）",
                        meta.file_name, self.max_file_bytes, meta.size
                    ),
                ));
            }
            let safe = sanitize_file_name(&meta.file_name)
                .ok_or_else(|| (400, format!("非法文件名: {}", meta.file_name)))?;
            let _ = safe; // 只为校验，实际落盘时再算一次
        }

        self.sweep_sessions();

        // 生成会话
        let session_id = random_token(16);
        let mut tokens = HashMap::new();
        let mut files = HashMap::new();
        for (id, meta) in &req.files {
            tokens.insert(id.clone(), random_token(24));
            files.insert(id.clone(), meta.clone());
        }

        if let Ok(mut map) = self.sessions.lock() {
            // 官方语义：同时只允许一个活动会话（旧会话会被顶掉）
            map.clear();
            map.insert(
                session_id.clone(),
                Session {
                    id: session_id.clone(),
                    tokens: tokens.clone(),
                    files,
                    peer_ip,
                    created: Instant::now(),
                },
            );
        }

        Ok(PrepareUploadResponse { session_id, files: tokens })
    }

    /// 校验一次 upload 请求的参数，返回该文件应写入的最终路径。
    ///
    /// 三重校验：sessionId 存在 / fileId 属于该会话 / token 匹配。
    pub fn authorize_upload(
        &self,
        session_id: &str,
        file_id: &str,
        token: &str,
    ) -> Result<(PathBuf, u64, String, String), (u16, String)> {
        let (meta, expected_token) = {
            let guard = self
                .sessions
                .lock()
                .map_err(|_| (500, "会话表已损坏".to_string()))?;
            let sess = guard
                .get(session_id)
                .ok_or_else(|| (403, "会话不存在或已过期".to_string()))?;
            let meta = sess
                .files
                .get(file_id)
                .ok_or_else(|| (400, format!("fileId {} 不属于该会话", file_id)))?;
            let tok = sess
                .tokens
                .get(file_id)
                .ok_or_else(|| (403, "该文件未获得上传许可".to_string()))?
                .clone();
            (meta.clone(), tok)
        };

        if token != expected_token {
            return Err((403, "token 无效".to_string()));
        }
        if meta.size > self.max_file_bytes {
            return Err((400, "文件超过大小上限".to_string()));
        }

        let safe_name = sanitize_file_name(&meta.file_name)
            .ok_or_else(|| (400, format!("非法文件名: {}", meta.file_name)))?;

        // 同名文件不覆盖：追加序号
        let final_path = unique_path(&self.receive_dir, &safe_name);
        Ok((final_path, meta.size, meta.file_name, meta.file_type))
    }

    /// 上传完成后登记。
    pub fn finish_upload(
        &self,
        file_id: &str,
        file_name: String,
        size: u64,
        path: PathBuf,
        sender_alias: String,
        sender_ip: String,
        file_type: String,
    ) {
        let mut rec = ReceivedFile {
            id: file_id.to_string(),
            file_name,
            size,
            path: path.to_string_lossy().to_string(),
            sender_alias,
            sender_ip,
            received_at: now_secs(),
            file_type,
        };
        if let Ok(mut v) = self.received.lock() {
            v.push(rec.clone());
            // 只保留最近 200 条记录，防止无界增长
            if v.len() > 200 {
                let drain = v.len() - 200;
                v.drain(0..drain);
            }
        }
        let _ = rec;
    }

    /// 取消会话。
    pub fn cancel_session(&self, session_id: &str) {
        if let Ok(mut map) = self.sessions.lock() {
            map.remove(session_id);
        }
    }
}

/// 文件名净化：拒绝路径穿越、控制字符、保留字符。
///
/// **为什么要自己实现一份**：本模块要能在 `core` 独立编译
/// （`super::lan` 即将被删除，不能依赖它）。规则与项目既有 `sanitize_file_name` 一致。
pub fn sanitize_file_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    if trimmed.len() > MAX_FILE_NAME_LEN {
        return None;
    }
    // 路径分隔符与盘符
    if trimmed.contains('/') || trimmed.contains('\\') {
        return None;
    }
    // Windows 保留字符 + 控制字符
    const ILLEGAL: &[char] = &['<', '>', ':', '"', '|', '?', '*'];
    if trimmed.chars().any(|c| c.is_control() || ILLEGAL.contains(&c)) {
        return None;
    }
    // 以点开头（隐藏文件/相对路径技巧）
    if trimmed.starts_with('.') {
        return None;
    }
    Some(trimmed.to_string())
}

/// 生成不冲突的落盘路径（同名追加 `_1`、`_2`…）。
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..10_000 {
        let c = dir.join(format!("{}_{}{}", stem, i, ext));
        if !c.exists() {
            return c;
        }
    }
    dir.join(format!("{}_{}{}", stem, now_secs(), ext))
}

/// 随机 token（十六进制）。
pub fn random_token(bytes: usize) -> String {
    // 用 uuid v4 拼接，避免额外依赖
    let mut out = String::new();
    while out.len() < bytes * 2 {
        out.push_str(&uuid::Uuid::new_v4().simple().to_string());
    }
    out.truncate(bytes * 2);
    out
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 组播宣告报文（发到 224.0.0.167:53317）。
pub fn announcement_payload(device: &DeviceInfo) -> Option<Vec<u8>> {
    serde_json::to_vec(device).ok()
}

/// 解析收到的组播报文；非法或非 announce 返回 None。
pub fn parse_announcement(data: &[u8]) -> Option<DeviceInfo> {
    let info: DeviceInfo = serde_json::from_slice(data).ok()?;
    // 只回应"请求型"宣告，避免无限互相回复
    if info.is_announcement() {
        Some(info)
    } else {
        None
    }
}

/// 判断是否为"自己发的"（按 fingerprint 排除）。
pub fn is_self_announcement(info: &DeviceInfo, own_fingerprint: &str) -> bool {
    info.fingerprint == own_fingerprint
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> (LocalSendService, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let s = LocalSendService::new("TestPC".into(), "fp-own".into(), dir.path().to_path_buf());
        (s, dir)
    }

    fn meta(id: &str, name: &str, size: u64) -> FileMetadata {
        FileMetadata {
            id: id.into(),
            file_name: name.into(),
            size,
            file_type: "image/jpeg".into(),
            sha256: None,
            preview: None,
        }
    }

    /// ★ 安全底线：路径穿越必须被拒（否则可写 ~/.ssh/authorized_keys）。
    #[test]
    fn sanitize_rejects_path_traversal() {
        assert!(sanitize_file_name("../../../.ssh/authorized_keys").is_none());
        assert!(sanitize_file_name("..").is_none());
        assert!(sanitize_file_name(".").is_none());
        assert!(sanitize_file_name("/etc/passwd").is_none());
        assert!(sanitize_file_name("a/b.txt").is_none());
        assert!(sanitize_file_name("a\\b.txt").is_none());
        assert!(sanitize_file_name("C:evil.txt").is_none());
        assert!(sanitize_file_name(".hidden").is_none());
        assert!(sanitize_file_name("").is_none());
        // 正常文件名必须通过
        assert_eq!(sanitize_file_name("photo.jpg").as_deref(), Some("photo.jpg"));
        assert_eq!(
            sanitize_file_name("会议记录 2026.pdf").as_deref(),
            Some("会议记录 2026.pdf")
        );
    }

    /// prepare-upload 正常路径：返回 sessionId + 每文件 token。
    #[test]
    fn prepare_upload_returns_session_and_tokens() {
        let (s, _d) = svc();
        let mut files = HashMap::new();
        files.insert("f1".to_string(), meta("f1", "a.jpg", 100));
        let req = PrepareUploadRequest {
            info: DeviceInfo::new_local("Phone".into(), "fp-phone".into(), DEFAULT_PORT),
            files,
        };
        let resp = s
            .handle_prepare_upload(req, "192.168.1.50".parse().unwrap(), None)
            .expect("应接受");
        assert!(!resp.session_id.is_empty());
        assert!(resp.files.contains_key("f1"));
    }

    /// 超过上限的文件必须拒（防打满磁盘）。
    #[test]
    fn prepare_upload_rejects_oversized_file() {
        let (mut s, _d) = svc();
        s.set_max_file_bytes(10);
        let mut files = HashMap::new();
        files.insert("big".to_string(), meta("big", "huge.bin", 11));
        let req = PrepareUploadRequest {
            info: DeviceInfo::new_local("P".into(), "f".into(), DEFAULT_PORT),
            files,
        };
        let err = s
            .handle_prepare_upload(req, "127.0.0.1".parse().unwrap(), None)
            .unwrap_err();
        assert_eq!(err.0, 400);
        assert!(err.1.contains("超过上限"), "错误应说明是超限: {}", err.1);
    }

    /// 非法文件名在 prepare 阶段就被拒（不等到写盘）。
    #[test]
    fn prepare_upload_rejects_bad_filename() {
        let (s, _d) = svc();
        let mut files = HashMap::new();
        files.insert("x".to_string(), meta("x", "../../evil", 10));
        let req = PrepareUploadRequest {
            info: DeviceInfo::new_local("P".into(), "f".into(), DEFAULT_PORT),
            files,
        };
        let err = s
            .handle_prepare_upload(req, "127.0.0.1".parse().unwrap(), None)
            .unwrap_err();
        assert_eq!(err.0, 400);
        assert!(err.1.contains("非法文件名"));
    }

    /// ★ token 不对必须 403（否则任何人凭 sessionId 就能上传）。
    #[test]
    fn upload_requires_valid_token() {
        let (s, _d) = svc();
        let mut files = HashMap::new();
        files.insert("f1".to_string(), meta("f1", "a.jpg", 100));
        let req = PrepareUploadRequest {
            info: DeviceInfo::new_local("P".into(), "f".into(), DEFAULT_PORT),
            files,
        };
        let resp = s
            .handle_prepare_upload(req, "127.0.0.1".parse().unwrap(), None)
            .expect("prepare 应成功");

        // 正确 token → 允许
        let good = resp.files["f1"].clone();
        assert!(s.authorize_upload(&resp.session_id, "f1", &good).is_ok());

        // 错误 token → 403
        let err = s
            .authorize_upload(&resp.session_id, "f1", "wrong-token")
            .unwrap_err();
        assert_eq!(err.0, 403);

        // 不存在的 session → 403
        let err = s.authorize_upload("no-such-session", "f1", &good).unwrap_err();
        assert_eq!(err.0, 403);

        // 不属于该会话的 fileId → 400
        let err = s
            .authorize_upload(&resp.session_id, "other", &good)
            .unwrap_err();
        assert_eq!(err.0, 400);
    }

    /// 会话互斥：新 prepare 会顶掉旧会话（官方语义）。
    #[test]
    fn new_session_supersedes_old_one() {
        let (s, _d) = svc();
        let mk = || {
            let mut f = HashMap::new();
            f.insert("f1".to_string(), meta("f1", "a.jpg", 10));
            PrepareUploadRequest {
                info: DeviceInfo::new_local("P".into(), "f".into(), DEFAULT_PORT),
                files: f,
            }
        };
        let r1 = s.handle_prepare_upload(mk(), "127.0.0.1".parse().unwrap(), None).unwrap();
        let r2 = s.handle_prepare_upload(mk(), "127.0.0.1".parse().unwrap(), None).unwrap();
        assert_ne!(r1.session_id, r2.session_id);
        // 旧会话已失效
        let err = s
            .authorize_upload(&r1.session_id, "f1", &r1.files["f1"])
            .unwrap_err();
        assert_eq!(err.0, 403, "旧会话必须失效");
        // 新会话可用
        assert!(s
            .authorize_upload(&r2.session_id, "f1", &r2.files["f1"])
            .is_ok());
    }

    /// PIN 设置后必须校验。
    #[test]
    fn pin_is_enforced_when_set() {
        let (s, _d) = svc();
        s.set_pin(Some("1234".to_string()));
        let mut files = HashMap::new();
        files.insert("f1".to_string(), meta("f1", "a.jpg", 10));
        let mk = || PrepareUploadRequest {
            info: DeviceInfo::new_local("P".into(), "f".into(), DEFAULT_PORT),
            files: {
                let mut m = HashMap::new();
                m.insert("f1".to_string(), meta("f1", "a.jpg", 10));
                m
            },
        };
        // 无 pin → 401
        let err = s
            .handle_prepare_upload(mk(), "127.0.0.1".parse().unwrap(), None)
            .unwrap_err();
        assert_eq!(err.0, 401);
        // 错 pin → 401
        let err = s
            .handle_prepare_upload(mk(), "127.0.0.1".parse().unwrap(), Some("9999"))
            .unwrap_err();
        assert_eq!(err.0, 401);
        // 正确 pin → 通过
        assert!(s
            .handle_prepare_upload(mk(), "127.0.0.1".parse().unwrap(), Some("1234"))
            .is_ok());
    }

    /// 同名文件不覆盖，追加序号。
    #[test]
    fn duplicate_names_do_not_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let first = unique_path(dir.path(), "a.jpg");
        std::fs::write(&first, b"x").unwrap();
        let second = unique_path(dir.path(), "a.jpg");
        assert_ne!(first, second, "同名必须换新路径");
        assert!(second.to_string_lossy().contains("a_1.jpg"));
    }

    /// 宣告报文往返 + 自我过滤。
    #[test]
    fn announcement_round_trip_and_self_filter() {
        let dev = DeviceInfo::new_local("PC".into(), "fp-own".into(), DEFAULT_PORT);
        let bytes = announcement_payload(&dev).expect("序列化");
        let parsed = parse_announcement(&bytes).expect("应被识别为宣告");
        assert_eq!(parsed.alias, "PC");
        assert!(is_self_announcement(&parsed, "fp-own"), "自己的宣告必须能识别");
        assert!(!is_self_announcement(&parsed, "other"), "别人的不该被误判");
    }

    /// 非 announce（回应型）不应触发回复，防无限循环。
    #[test]
    fn response_announcement_is_ignored() {
        let mut dev = DeviceInfo::new_local("PC".into(), "fp".into(), DEFAULT_PORT);
        dev.announce = Some(false);
        let bytes = serde_json::to_vec(&dev).unwrap();
        assert!(parse_announcement(&bytes).is_none(), "回应型不该被当成宣告");
    }

    /// 记录列表有上限，不能无界增长。
    #[test]
    fn received_records_are_bounded() {
        let (s, _d) = svc();
        for i in 0..250 {
            s.finish_upload(
                &format!("id{}", i),
                format!("f{}.jpg", i),
                10,
                PathBuf::from(format!("/tmp/f{}.jpg", i)),
                "Phone".into(),
                "127.0.0.1".into(),
                "image/jpeg".into(),
            );
        }
        let list = s.received_files();
        assert!(list.len() <= 200, "记录必须有上限，实际 {}", list.len());
    }
}

// ============================================================================
// HTTP 路由（纯函数，可单测；网络循环在 tauri 层）
// ============================================================================

/// HTTP 请求（已解析）。
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: String,
    /// 路径（不含 query）
    pub path: String,
    /// query 参数
    pub query: HashMap<String, String>,
    /// 请求体
    pub body: Vec<u8>,
}

/// HTTP 响应。
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8".to_string(),
            body: serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec()),
        }
    }

    pub fn empty(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain".to_string(),
            body: Vec::new(),
        }
    }

    pub fn error(code: u16, msg: &str) -> Self {
        Self::json(
            code,
            &serde_json::json!({ "message": msg }),
        )
    }
}

/// 解析 HTTP 请求的起始行与 query。
///
/// 只做我们需要的部分（LocalSend 客户端只发简单请求），不实现完整 HTTP 栈——
/// 引入 axum/hyper 会带来额外依赖与配置复杂度，而这些接口只有 5 个。
pub fn parse_request_head(head: &str) -> Option<(String, String, HashMap<String, String>)> {
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();

    // 拆分 path 与 query
    let (path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };

    let mut query = HashMap::new();
    for pair in query_str.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        query.insert(percent_decode(k), percent_decode(v));
    }
    Some((method, path, query))
}

/// 极简 percent-decoding（query 里的中文/空格需要）。
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &s[i + 1..i + 3];
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 路由处理结果。
pub enum Routing {
    /// 别的设备来登记（/register）：已有设备信息，调用方应推给前端；
    /// 同时按 LocalSend 规范回复本机设备信息。
    Register {
        info: DeviceInfo,
        peer_ip: IpAddr,
        response: HttpResponse,
    },
    /// 立即返回响应
    Respond(HttpResponse),
    /// 需要接收文件流（附带落盘路径与期望大小）
    ReceiveFile {
        path: PathBuf,
        expected_size: u64,
        file_id: String,
        file_name: String,
        sender_alias: String,
        sender_ip: String,
        /// MIME 类型（用于区分文本消息）
        file_type: String,
    },
}

/// 按路径分发（**不含文件流处理**，那部分由调用方在拿到流后完成）。
pub fn route(
    service: &LocalSendService,
    req: &HttpRequest,
    peer_ip: IpAddr,
    pin: Option<&str>,
) -> Routing {
    let p = req.path.as_str();

    // GET /api/localsend/v2/info —— 查询本机信息（部分客户端用于探测）
    if p == "/api/localsend/v2/info" || p == "/api/localsend/v1/info" {
        let dev = service.device_info();
        return Routing::Respond(HttpResponse::json(
            200,
            &serde_json::to_value(&dev).unwrap_or_else(|_| serde_json::json!({})),
        ));
    }

    // POST /api/localsend/v2/register —— 别的设备来登记（发现流程）
    //
    // ★ 2026-12-04 修：原实现只写日志、没有把设备信息推给前端，
    //   导致手机上明明已经在广播（日志能刷出「设备登记」），
    //   但界面「局域网发现的设备」永远为空 —— 用户看到的就是这个现象。
    if p.ends_with("/register") {
        let dev = service.device_info();
        let response = HttpResponse::json(
            200,
            &serde_json::to_value(&dev).unwrap_or_else(|_| serde_json::json!({})),
        );
        return match serde_json::from_slice::<DeviceInfo>(&req.body) {
            Ok(info) => Routing::Register {
                info,
                peer_ip,
                response,
            },
            // 报文不合法仍要回本机信息（否则对方认为我们离线），只是没有对端可上报
            Err(_) => Routing::Respond(response),
        };
    }

    // POST /api/localsend/v2/prepare-upload
    if p.ends_with("/prepare-upload") || p.ends_with("/send-request") {
        let parsed: Result<PrepareUploadRequest, _> = serde_json::from_slice(&req.body);
        let Ok(parsed) = parsed else {
            return Routing::Respond(HttpResponse::error(400, "请求体不是合法 JSON"));
        };
        return match service.handle_prepare_upload(parsed, peer_ip, pin) {
            Ok(resp) => {
                let value = serde_json::to_value(&resp).unwrap_or_else(|_| serde_json::json!({}));
                Routing::Respond(HttpResponse::json(200, &value))
            }
            Err((code, msg)) => Routing::Respond(HttpResponse::error(code, &msg)),
        };
    }

    // POST /api/localsend/v2/upload?sessionId&fileId&token
    if p.ends_with("/upload") || p.ends_with("/send") {
        let session_id = req.query.get("sessionId").cloned().unwrap_or_default();
        let file_id = req.query.get("fileId").cloned().unwrap_or_default();
        let token = req.query.get("token").cloned().unwrap_or_default();
        if session_id.is_empty() || file_id.is_empty() {
            return Routing::Respond(HttpResponse::error(400, "缺少 sessionId 或 fileId"));
        }
        return match service.authorize_upload(&session_id, &file_id, &token) {
            Ok((path, expected_size, file_name, file_type)) => Routing::ReceiveFile {
                path,
                expected_size,
                file_id,
                file_name,
                sender_alias: String::new(),
                sender_ip: peer_ip.to_string(),
                file_type,
            },
            Err((code, msg)) => Routing::Respond(HttpResponse::error(code, &msg)),
        };
    }

    // POST /api/localsend/v2/cancel?sessionId
    if p.ends_with("/cancel") {
        if let Some(sid) = req.query.get("sessionId") {
            service.cancel_session(sid);
        }
        return Routing::Respond(HttpResponse::empty(200));
    }

    Routing::Respond(HttpResponse::error(404, "未知路径"))
}

#[cfg(test)]
mod http_tests {
    use super::*;

    fn mk_service() -> (LocalSendService, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let s = LocalSendService::new("PC".into(), "fp".into(), dir.path().to_path_buf());
        (s, dir)
    }

    fn req(method: &str, path: &str, body: Vec<u8>) -> HttpRequest {
        HttpRequest {
            method: method.into(),
            path: path.into(),
            query: HashMap::new(),
            body,
        }
    }

    /// 解析请求行 + query（含中文与百分号编码）。
    #[test]
    fn parses_request_line_and_query() {
        let (m, p, q) = parse_request_head(
            "POST /api/localsend/v2/upload?sessionId=abc&fileId=f1&token=t%2B1 HTTP/1.1\r\nHost: x\r\n",
        )
        .unwrap();
        assert_eq!(m, "POST");
        assert_eq!(p, "/api/localsend/v2/upload");
        assert_eq!(q["sessionId"], "abc");
        assert_eq!(q["fileId"], "f1");
        assert_eq!(q["token"], "t+1", "%2B 应解码为 +");
    }

    /// ★ 中文文件名经 percent-encoding 后必须正确还原。
    #[test]
    fn decodes_chinese_query_values() {
        // "会议.jpg" 的 UTF-8 percent 编码
        let encoded = "%E4%BC%9A%E8%AE%AE.jpg";
        assert_eq!(percent_decode(encoded), "会议.jpg");
    }

    /// GET /info 返回设备信息（实证客户端会用它探测）。
    #[test]
    fn info_endpoint_returns_device() {
        let (s, _d) = mk_service();
        let r = route(&s, &req("GET", "/api/localsend/v2/info", vec![]), "1.2.3.4".parse().unwrap(), None);
        match r {
            Routing::Respond(resp) => {
                assert_eq!(resp.status, 200);
                let v: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
                assert_eq!(v["alias"], "PC");
            }
            _ => panic!("应为 Respond"),
        }
    }

    /// prepare-upload 接受后返回 sessionId。
    #[test]
    fn prepare_upload_endpoint_accepts() {
        let (s, _d) = mk_service();
        let body = serde_json::json!({
            "info": {"alias":"Phone","version":"2.0","fingerprint":"fp-phone","port":53317,"protocol":"http"},
            "files": {"f1": {"id":"f1","fileName":"a.jpg","size":100,"fileType":"image/jpeg"}}
        });
        let r = route(
            &s,
            &req("POST", "/api/localsend/v2/prepare-upload", serde_json::to_vec(&body).unwrap()),
            "192.168.1.9".parse().unwrap(),
            None,
        );
        match r {
            Routing::Respond(resp) => {
                assert_eq!(resp.status, 200);
                let v: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
                assert!(v["sessionId"].is_string(), "必须返回 sessionId");
            }
            _ => panic!("应为 Respond"),
        }
    }

    /// 非法 JSON → 400（不能 panic 断开连接）。
    #[test]
    fn bad_json_returns_400() {
        let (s, _d) = mk_service();
        let r = route(
            &s,
            &req("POST", "/api/localsend/v2/prepare-upload", b"not json".to_vec()),
            "1.2.3.4".parse().unwrap(),
            None,
        );
        match r {
            Routing::Respond(resp) => assert_eq!(resp.status, 400),
            _ => panic!("应为 Respond"),
        }
    }

    /// upload 缺参数 → 400；token 错 → 403。
    #[test]
    fn upload_validates_params_and_token() {
        let (s, _d) = mk_service();
        // 缺参数
        let r = route(&s, &req("POST", "/api/localsend/v2/upload", vec![]), "1.2.3.4".parse().unwrap(), None);
        match r {
            Routing::Respond(resp) => assert_eq!(resp.status, 400),
            _ => panic!("缺参数应 400"),
        }
        // 有参数但会话不存在
        let mut rq = req("POST", "/api/localsend/v2/upload", vec![]);
        rq.query.insert("sessionId".into(), "nope".into());
        rq.query.insert("fileId".into(), "f1".into());
        rq.query.insert("token".into(), "t".into());
        let r = route(&s, &rq, "1.2.3.4".parse().unwrap(), None);
        match r {
            Routing::Respond(resp) => assert_eq!(resp.status, 403),
            _ => panic!("无效会话应 403"),
        }
    }

    /// ★ 回归防护（2026-12-04 用户实测缺陷）：
    /// `/register` 必须把对端设备信息**返回给调用方**去推前端，
    /// 而不是只写日志。原实现只 `log::info!`，导致手机上明明在广播
    /// （日志能刷出「设备登记」），界面「局域网发现的设备」却永远为空。
    #[test]
    fn register_returns_peer_info_for_ui() {
        let (s, _d) = mk_service();
        let body = serde_json::json!({
            "alias": "符风圆的 macmini",
            "version": "2.0",
            "deviceModel": "Mac mini",
            "deviceType": "desktop",
            "fingerprint": "abc123",
            "port": 53317,
            "protocol": "http"
        });
        let r = route(
            &s,
            &req("POST", "/api/localsend/v2/register", serde_json::to_vec(&body).unwrap()),
            "192.168.1.35".parse().unwrap(),
            None,
        );
        match r {
            Routing::Register { info, peer_ip, response } => {
                assert_eq!(info.alias, "符风圆的 macmini", "必须带回对端名字供界面显示");
                assert_eq!(peer_ip.to_string(), "192.168.1.35", "必须带回对端 IP");
                assert_eq!(response.status, 200, "同时要回 200 + 本机信息给对端");
            }
            _ => panic!("/register 必须返回 Register 变体（否则前端收不到设备）"),
        }
    }

    /// 未知路径 → 404。
    #[test]
    fn unknown_path_returns_404() {
        let (s, _d) = mk_service();
        let r = route(&s, &req("GET", "/nothing", vec![]), "1.2.3.4".parse().unwrap(), None);
        match r {
            Routing::Respond(resp) => assert_eq!(resp.status, 404),
            _ => panic!("应 404"),
        }
    }

    /// 完整流程：prepare → upload 授权 → 得到落盘路径。
    #[test]
    fn full_flow_prepare_then_upload_authorizes() {
        let (s, dir) = mk_service();
        let body = serde_json::json!({
            "info": {"alias":"Phone","version":"2.0","fingerprint":"fp2","port":53317,"protocol":"http"},
            "files": {"f1": {"id":"f1","fileName":"photo.jpg","size":42,"fileType":"image/jpeg"}}
        });
        let r = route(
            &s,
            &req("POST", "/api/localsend/v2/prepare-upload", serde_json::to_vec(&body).unwrap()),
            "192.168.1.9".parse().unwrap(),
            None,
        );
        let session = match r {
            Routing::Respond(resp) => {
                let v: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
                (v["sessionId"].as_str().unwrap().to_string(),
                 v["files"]["f1"].as_str().unwrap().to_string())
            }
            _ => panic!("prepare 应成功"),
        };

        let mut rq = req("POST", "/api/localsend/v2/upload", vec![]);
        rq.query.insert("sessionId".into(), session.0);
        rq.query.insert("fileId".into(), "f1".into());
        rq.query.insert("token".into(), session.1);
        match route(&s, &rq, "192.168.1.9".parse().unwrap(), None) {
            Routing::ReceiveFile { path, expected_size, file_name, .. } => {
                assert_eq!(expected_size, 42);
                assert_eq!(file_name, "photo.jpg");
                // 落盘路径必须在接收目录内（防穿越）
                assert!(
                    path.starts_with(dir.path()),
                    "落盘路径必须在接收目录内: {:?}",
                    path
                );
            }
            _ => panic!("应进入文件接收"),
        }
    }
}
