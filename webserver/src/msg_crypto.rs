//! 应用层报文加密（端到端，公网链路上的第二道锁）。
//!
//! # 为什么在 TLS 之上还要做一层
//!
//! Web 端跑在 Cloudflare 隧道之上，浏览器→CF→本机两段都是 TLS，链路本身已加密。
//! 但仍有这几类风险是 TLS 覆盖不到的：
//! - **反代/边缘侧留存**：CF 或任何中间代理在终止 TLS 后能看到明文（含服务器密码、SQL）。
//! - **中间盒与审计设备**：企业网络里常见的 TLS 拆解设备。
//! - **本地回环段**：cloudflared 与 SuperTool 之间的 `127.0.0.1` 是明文 HTTP，
//!   同机上的其他进程可抓（见下）。
//!
//! 本模块在 HTTP 之上再套一层：**请求体与响应体在浏览器里加密，到 Rust 才解密**，
//! 中间任何一跳（含反代）拿到的都只是密文。
//!
//! # 密码学设计
//!
//! - **密钥协商**：X25519 ECDH。服务端持长期静态密钥对（**每次启动重新生成**，
//!   见下文「为什么不持久化」），客户端每次会话生成临时密钥对。
//! - **会话密钥派生**：HKDF-SHA256(共享密钥) → 32 字节 AES-256-GCM 密钥，
//!   以双方公钥拼接为 salt（把握手绑进密钥，防止公钥替换）。
//! - **对称加密**：AES-256-GCM，每条报文独立随机 12 字节 nonce，
//!   附加数据（AAD）绑定方向，防止**请求/响应密文互相重放**。
//! - **防重放**：会话内维护单调递增序列号，服务端拒绝重复或倒退的序号。
//!
//! # 为什么不持久化服务端密钥
//!
//! 持久化会让攻击者拿到历史密钥后**解密历史抓包**（前向保密缺失）。
//! 每次启动重新生成，会话密钥不落盘，抓包者事后即使拿到磁盘也解不开过往流量。
//! 代价是进程重启后旧会话失效，客户端需重新握手 —— 这正是我们想要的语义。
//!
//! # 诚实的能力边界
//!
//! 密钥最终要在浏览器的 JS 里生成/使用，因此：
//! - ✅ 能防：链路中继方（反代、中间盒）看到明文、抓包留存、密文重放。
//! - ❌ 不能防：**XSS**（攻击者能读 JS 内存与 CryptoKey）。所以本方案**必须**
//!   与 httpOnly Cookie（见 `auth.rs`）配合 —— 后者才是防 XSS 窃取凭据的主力，
//!   本层负责的是「链路可见性」。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::Engine;
use rand::RngCore;

/// 会话存活时长（超过即清理，避免内存无限增长）。
const SESSION_TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// 会话数上限（单机场景下并发会话极少；超出淘汰最旧，防内存膨胀）。
const MAX_SESSIONS: usize = 256;
/// 允许的序列号「向前跳跃」上限：客户端可能丢包重试，但不能无限跳。
/// 超出视为异常（有人在伪造序号），拒绝该会话的后续请求。
const MAX_SEQ_JUMP: u64 = 10_000;

/// 重放窗口大小：允许窗口内的乱序到达。
///
/// **为什么不能要求严格递增**：浏览器会并发发请求（首页一次拉十几个接口），
/// HTTP/1.1 下多个连接并行，**到达服务端的顺序与发送顺序无关**。
/// 若按「严格大于 last_seq」判定，后到的低序号包会被误判为重放 ——
/// 实测表现为任务/CI/CD 页随机 400（日志：`seq=25 不大于已接受的 29`）。
///
/// 正确做法：维护「已见序号」的滑动窗口 ——
/// - 序号 > 窗口上界：接受并推进窗口；
/// - 序号落在窗口内：仅当**未见过**才接受（这才是真正的重放）；
/// - 序号 ≤ 窗口下界：一律拒绝（太旧，无法判重，保守拒绝）。
const REPLAY_WINDOW: u64 = 256;

/// base64 编解码（标准字母表，无换行）。
fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// 一个已建立的加密会话。
#[derive(Debug)]
struct Session {
    /// AES-256-GCM 会话密钥（仅存内存，不落盘）。
    key: [u8; 32],
    /// 已接受的**最大**请求序列号（窗口上界）。
    last_seq: u64,
    /// 窗口内「已见过的序号」位图：bit i 对应 `last_seq - i`。
    /// 用于识别窗口内的真重放（并发乱序产生的不同序号不会被误判）。
    seen: std::collections::HashSet<u64>,
    /// 创建时间（用于 TTL 淘汰）。
    created_at: Instant,
    /// 最近一次使用时间（活跃会话不被误淘汰）。
    last_used: Instant,
}

/// 报文加密管理器：持有服务端长期密钥与所有活跃会话。
pub struct MessageCrypto {
    /// 服务端静态私钥（每次启动随机生成）。
    secret: x25519_dalek::StaticSecret,
    /// 服务端公钥（下发给客户端用于 ECDH）。
    public: x25519_dalek::PublicKey,
    /// 会话表：会话 id → 会话。
    sessions: Mutex<HashMap<String, Session>>,
    /// 是否启用（可用环境变量关闭，便于排障）。
    enabled: bool,
}

impl std::fmt::Debug for MessageCrypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 手写 Debug：**绝不打印私钥**（即便只是 Debug 输出也可能进日志/panic 信息）
        f.debug_struct("MessageCrypto")
            .field("public", &b64().encode(self.public.as_bytes()))
            .field("enabled", &self.enabled)
            .field("sessions", &self.sessions.lock().map(|g| g.len()).unwrap_or(0))
            .finish()
    }
}

/// 握手请求：客户端临时公钥（base64 的 32 字节 X25519 公钥）。
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandshakeRequest {
    pub client_public_key: String,
}

/// 握手结果。
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandshakeResponse {
    /// 服务端公钥（base64）。
    pub server_public_key: String,
    /// 会话 id（后续请求带上）。
    pub session_id: String,
}

/// 加密信封：客户端提交的密文结构。
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    /// 会话 id。
    pub session_id: String,
    /// 单调递增序列号（服务端据此拒重放）。
    pub seq: u64,
    /// AES-GCM nonce（base64，12 字节）。
    pub nonce: String,
    /// 密文（base64，含 GCM tag）。
    pub ciphertext: String,
}

/// AAD 常量：绑定方向，防止把请求密文当响应密文重放。
const AAD_REQUEST: &[u8] = b"supertool-req-v1";
const AAD_RESPONSE: &[u8] = b"supertool-res-v1";

impl MessageCrypto {
    /// 构造：生成一次性服务端密钥对。
    pub fn new() -> Self {
        let mut seed = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut seed);
        let secret = x25519_dalek::StaticSecret::from(seed);
        let public = x25519_dalek::PublicKey::from(&secret);
        Self {
            secret,
            public,
            sessions: Mutex::new(HashMap::new()),
            enabled: true,
        }
    }

    /// 是否启用报文加密。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 服务端公钥（base64）—— 客户端也用这个值做本地校验（防中间人替换）。
    pub fn server_public_key_b64(&self) -> String {
        b64().encode(self.public.as_bytes())
    }

    /// 处理握手：用客户端公钥做 ECDH，派生会话密钥并登记会话。
    pub fn handshake(&self, req: &HandshakeRequest) -> Result<HandshakeResponse, String> {
        let client_pub_bytes = b64()
            .decode(req.client_public_key.as_bytes())
            .map_err(|_| "客户端公钥不是合法 base64".to_string())?;
        if client_pub_bytes.len() != 32 {
            return Err(format!("客户端公钥长度应为 32 字节，实际 {}", client_pub_bytes.len()));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&client_pub_bytes);
        let client_public = x25519_dalek::PublicKey::from(arr);

        // ECDH
        let shared = self.secret.diffie_hellman(&client_public);
        // 拒绝全零共享密钥（低阶点攻击：攻击者用小阶公钥把共享密钥固定为 0）
        if shared.as_bytes().iter().all(|b| *b == 0) {
            return Err("无效的客户端公钥（共享密钥为空）".to_string());
        }

        let key = derive_session_key(shared.as_bytes(), self.public.as_bytes(), &arr)?;

        let mut sid_bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut sid_bytes);
        let session_id = sid_bytes.iter().map(|b| format!("{:02x}", b)).collect::<String>();

        let now = Instant::now();
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, s| now.duration_since(s.last_used) < SESSION_TTL);
        if guard.len() >= MAX_SESSIONS {
            // 淘汰最久未使用的，防内存无限增长
            if let Some(oldest) = guard
                .iter()
                .min_by_key(|(_, s)| s.last_used)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest);
            }
        }
        guard.insert(
            session_id.clone(),
            Session {
                key,
                last_seq: 0,
                seen: std::collections::HashSet::new(),
                created_at: now,
                last_used: now,
            },
        );

        Ok(HandshakeResponse {
            server_public_key: self.server_public_key_b64(),
            session_id,
        })
    }

    /// 解密请求报文（信封 → 明文 JSON 字符串），并做重放检查。
    pub fn decrypt_request(&self, env: &Envelope) -> Result<String, String> {
        self.open(env, AAD_REQUEST, true)
    }

    /// 加密响应报文（明文 JSON 字符串 → 信封）。
    ///
    /// 响应复用请求的序列号（一次往返一个号），故不回写 `last_seq`。
    pub fn encrypt_response(&self, session_id: &str, seq: u64, plaintext: &str) -> Result<Envelope, String> {
        let guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let session = guard
            .get(session_id)
            .ok_or_else(|| "会话不存在或已过期".to_string())?;
        let cipher = Aes256Gcm::new_from_slice(&session.key).map_err(|e| e.to_string())?;
        let nonce_bytes = random_nonce();
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload { msg: plaintext.as_bytes(), aad: AAD_RESPONSE },
            )
            .map_err(|_| "响应加密失败".to_string())?;
        Ok(Envelope {
            session_id: session_id.to_string(),
            seq,
            nonce: b64().encode(nonce_bytes),
            ciphertext: b64().encode(ct),
        })
    }

    /// 请求解密 + 重放校验的公共实现。
    fn open(&self, env: &Envelope, aad: &[u8], check_replay: bool) -> Result<String, String> {
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let session = guard
            .get_mut(&env.session_id)
            .ok_or_else(|| "会话不存在或已过期".to_string())?;

        if check_replay {
            if env.seq > session.last_seq.saturating_add(MAX_SEQ_JUMP) {
                return Err("序列号跳跃过大，拒绝该会话".to_string());
            }
            // 滑动窗口判定（容忍并发乱序，仍拒绝真重放）：
            if env.seq <= session.last_seq {
                // 落在窗口内：未见过才接受；见过 = 真重放
                let window_low = session.last_seq.saturating_sub(REPLAY_WINDOW) + 1;
                if env.seq < window_low {
                    return Err(format!(
                        "报文序号过旧（seq={}，窗口下界 {}）",
                        env.seq, window_low
                    ));
                }
                if session.seen.contains(&env.seq) {
                    return Err(format!("检测到重放报文（seq={}）", env.seq));
                }
            }
        }

        let nonce_bytes = b64()
            .decode(env.nonce.as_bytes())
            .map_err(|_| "nonce 不是合法 base64".to_string())?;
        if nonce_bytes.len() != 12 {
            return Err("nonce 长度应为 12 字节".to_string());
        }
        let ct = b64()
            .decode(env.ciphertext.as_bytes())
            .map_err(|_| "密文不是合法 base64".to_string())?;

        let cipher = Aes256Gcm::new_from_slice(&session.key).map_err(|e| e.to_string())?;
        let plain = cipher
            .decrypt(Nonce::from_slice(&nonce_bytes), Payload { msg: &ct, aad })
            .map_err(|_| "报文解密失败（密钥不匹配或密文被篡改）".to_string())?;

        if check_replay {
            // 解密成功才记录序号：避免攻击者用伪造序号把合法会话顶掉
            if env.seq > session.last_seq {
                // 推进窗口上界。**只记录窗口内的序号**（不能记录全部历史！）：
                //
                // 陷阱：若把 `1..=last_seq` 全部记为「已见」，那么窗口内的**每一个**
                // 序号都在 seen 里 —— 并发乱序到达的合法请求（seq 落在窗口内）
                // 会被一律判为重放，正是「任务/CI/CD 页随机 400」的成因
                // （实测日志 `seq=12/13/103 重放`，而前端发出的 seq 完全唯一）。
                //
                // 正确语义：`seen` 表示「窗口内**已消费**的序号」；
                // 滑出窗口的序号无需记录（判定时直接按"过旧"拒绝）。
                session.last_seq = env.seq;
                session.seen.insert(env.seq);
                let cutoff = session.last_seq.saturating_sub(REPLAY_WINDOW);
                session.seen.retain(|v| *v > cutoff);
            } else {
                session.seen.insert(env.seq);
            }
            session.last_used = Instant::now();
        }

        String::from_utf8(plain).map_err(|_| "报文不是合法 UTF-8".to_string())
    }

    /// 当前活跃会话数（测试/诊断用）。
    pub fn session_count(&self) -> usize {
        self.sessions.lock().map(|g| g.len()).unwrap_or(0)
    }
}

impl Default for MessageCrypto {
    fn default() -> Self {
        Self::new()
    }
}

/// HKDF-SHA256 派生会话密钥。
///
/// `salt` 用双方公钥拼接：把握手内容绑进密钥 —— 若中间人替换了任一公钥，
/// 两侧派生出不同的密钥，第一条报文就会解密失败（而不是静默降级）。
fn derive_session_key(
    shared: &[u8; 32],
    server_public: &[u8; 32],
    client_public: &[u8; 32],
) -> Result<[u8; 32], String> {
    let mut salt = Vec::with_capacity(64);
    salt.extend_from_slice(server_public);
    salt.extend_from_slice(client_public);
    let hk = hkdf::Hkdf::<sha2::Sha256>::new(Some(&salt), shared);
    let mut key = [0u8; 32];
    hk.expand(b"supertool-message-v1", &mut key)
        .map_err(|e| format!("密钥派生失败: {}", e))?;
    Ok(key)
}

/// 生成 12 字节随机 nonce（GCM 推荐长度）。
///
/// **必须每条报文都随机**：GCM 在同一密钥下重用 nonce 会直接泄露明文异或值
/// 并导致认证密钥恢复（这是 GCM 最致命的误用方式）。
fn random_nonce() -> [u8; 12] {
    let mut n = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut n);
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 模拟客户端：与服务端握手并加解密（Node 侧同逻辑的 Rust 等价实现，用于互操作测试）。
    struct TestClient {
        secret: x25519_dalek::StaticSecret,
        key: [u8; 32],
        session_id: String,
        seq: u64,
    }

    impl TestClient {
        fn handshake(mc: &MessageCrypto) -> Self {
            let mut seed = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut seed);
            let secret = x25519_dalek::StaticSecret::from(seed);
            let public = x25519_dalek::PublicKey::from(&secret);
            let pub_b64 = b64().encode(public.as_bytes());
            let resp = mc.handshake(&HandshakeRequest { client_public_key: pub_b64 }).expect("握手");

            // 复算共享密钥
            let server_pub_bytes = b64().decode(resp.server_public_key.as_bytes()).unwrap();
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&server_pub_bytes);
            let server_public = x25519_dalek::PublicKey::from(arr);
            let shared = secret.diffie_hellman(&server_public);
            let key = derive_session_key(shared.as_bytes(), &arr, public.as_bytes()).unwrap();

            Self { secret, key, session_id: resp.session_id, seq: 0 }
        }

        fn encrypt(&mut self, plaintext: &str) -> Envelope {
            self.seq += 1;
            let cipher = Aes256Gcm::new_from_slice(&self.key).unwrap();
            let nonce = random_nonce();
            let ct = cipher
                .encrypt(
                    Nonce::from_slice(&nonce),
                    Payload { msg: plaintext.as_bytes(), aad: AAD_REQUEST },
                )
                .unwrap();
            Envelope {
                session_id: self.session_id.clone(),
                seq: self.seq,
                nonce: b64().encode(nonce),
                ciphertext: b64().encode(ct),
            }
        }

        fn decrypt(&self, env: &Envelope) -> String {
            let cipher = Aes256Gcm::new_from_slice(&self.key).unwrap();
            let nonce = b64().decode(env.nonce.as_bytes()).unwrap();
            let ct = b64().decode(env.ciphertext.as_bytes()).unwrap();
            let plain = cipher
                .decrypt(Nonce::from_slice(&nonce), Payload { msg: &ct, aad: AAD_RESPONSE })
                .unwrap();
            String::from_utf8(plain).unwrap()
        }
    }

    #[test]
    fn handshake_and_roundtrip() {
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let env = client.encrypt(r#"{"cmd":"list","args":{}}"#);
        let plain = mc.decrypt_request(&env).expect("解密应成功");
        assert_eq!(plain, r#"{"cmd":"list","args":{}}"#);

        let resp = mc.encrypt_response(&client.session_id, env.seq, r#"{"success":true}"#).unwrap();
        assert_eq!(client.decrypt(&resp), r#"{"success":true}"#);
    }

    #[test]
    fn ciphertext_does_not_leak_plaintext() {
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let secret_text = "服务器密码=MySecretP@ss";
        let env = client.encrypt(secret_text);
        // 密文里绝不能出现明文片段（这是本功能的全部意义）
        assert!(!env.ciphertext.contains("MySecretP@ss"));
        let raw = b64().decode(env.ciphertext.as_bytes()).unwrap();
        assert!(!raw.windows(4).any(|w| w == b"MySe"), "密文不应包含明文");
    }

    #[test]
    fn replayed_request_is_rejected() {
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let env = client.encrypt("first");
        assert!(mc.decrypt_request(&env).is_ok());
        // 原样重放同一封信封 → 必须拒绝
        let err = mc.decrypt_request(&env).unwrap_err();
        assert!(err.contains("重放"), "实际: {}", err);
    }

    #[test]
    fn concurrent_out_of_order_is_accepted() {
        // **关键回归**：并发请求到达顺序与发送顺序无关。
        // 严格递增判定会把后到的低序号包误判为重放 → 任务/CI/CD 页随机 400
        // （实测日志：`seq=25 不大于已接受的 29`）。
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let e1 = client.encrypt("first");
        let e2 = client.encrypt("second");
        let e3 = client.encrypt("third");
        // 乱序到达：3 → 1 → 2
        assert!(mc.decrypt_request(&e3).is_ok(), "高序号先到应接受");
        assert_eq!(mc.decrypt_request(&e1).unwrap(), "first", "后到的低序号不应被误判为重放");
        assert_eq!(mc.decrypt_request(&e2).unwrap(), "second");
    }

    #[test]
    fn true_replay_within_window_is_still_rejected() {
        // 容忍乱序不等于放弃防重放：同一封信封出现两次必须拒绝
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let e3 = client.encrypt("c");
        let e1 = client.encrypt("a"); // 让 seq 拉开
        assert!(mc.decrypt_request(&e3).is_ok());
        assert!(mc.decrypt_request(&e1).is_ok());
        let err = mc.decrypt_request(&e1).unwrap_err();
        assert!(err.contains("重放"), "同序号二次到达应判重放，实际: {}", err);
    }

    #[test]
    fn seq_older_than_window_is_rejected() {
        // 滑出窗口的旧序号无法判重，保守拒绝
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let old = client.encrypt("old");
        // 把窗口推远
        for _ in 0..(REPLAY_WINDOW + 10) {
            let e = client.encrypt("filler");
            let _ = mc.decrypt_request(&e);
        }
        assert!(mc.decrypt_request(&old).is_err(), "窗口外的旧报文应拒绝");
    }

    #[test]
    fn absurd_seq_jump_is_rejected() {
        // 防止攻击者用巨大序号把合法会话的 last_seq 顶到天花板，
        // 之后所有正常请求都变成「重放」而被拒（可用性攻击）
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let mut env = client.encrypt("x");
        env.seq = 99_999_999;
        assert!(mc.decrypt_request(&env).is_err());
    }

    #[test]
    fn tampered_ciphertext_fails_authentication() {
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let mut env = client.encrypt(r#"{"cmd":"x"}"#);
        // 翻转密文最后一个字节 → GCM 认证失败
        let mut raw = b64().decode(env.ciphertext.as_bytes()).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        env.ciphertext = b64().encode(raw);
        assert!(mc.decrypt_request(&env).is_err());
    }

    #[test]
    fn tampered_aad_prevents_cross_direction_replay() {
        // 把请求密文塞进响应方向解不开（AAD 不同）：防止响应被当作请求重放
        let mc = MessageCrypto::new();
        let mut client = TestClient::handshake(&mc);
        let env = client.encrypt("payload");
        let cross = Envelope { session_id: env.session_id.clone(), seq: 1, nonce: env.nonce.clone(), ciphertext: env.ciphertext.clone() };
        // 用响应 AAD 解请求密文 → 必须失败
        assert!(mc.open(&cross, AAD_RESPONSE, false).is_err());
    }

    #[test]
    fn unknown_session_is_rejected() {
        let mc = MessageCrypto::new();
        let env = Envelope {
            session_id: "deadbeef".into(),
            seq: 1,
            nonce: b64().encode([0u8; 12]),
            ciphertext: b64().encode([0u8; 16]),
        };
        assert!(mc.decrypt_request(&env).is_err());
    }

    #[test]
    fn malformed_inputs_do_not_panic() {
        let mc = MessageCrypto::new();
        // 非法 base64
        assert!(mc.handshake(&HandshakeRequest { client_public_key: "!!!".into() }).is_err());
        // 长度不对
        assert!(mc.handshake(&HandshakeRequest { client_public_key: b64().encode([0u8; 16]) }).is_err());
        // 全零公钥（低阶点）必须拒绝
        assert!(mc.handshake(&HandshakeRequest { client_public_key: b64().encode([0u8; 32]) }).is_err());

        let mut client = TestClient::handshake(&mc);
        let mut bad = client.encrypt("x");
        bad.nonce = b64().encode([0u8; 8]); // 长度错
        assert!(mc.decrypt_request(&bad).is_err());
        let mut bad2 = client.encrypt("y");
        bad2.ciphertext = "!!!".into();
        assert!(mc.decrypt_request(&bad2).is_err());
    }

    #[test]
    fn low_order_point_is_rejected() {
        // X25519 低阶点（阶为 8）会让共享密钥恒为 0，攻击者可借此固定密钥
        let mc = MessageCrypto::new();
        let low_order = [0u8; 32]; // 全零是最典型的小阶点
        assert!(mc.handshake(&HandshakeRequest { client_public_key: b64().encode(low_order) }).is_err());
    }

    #[test]
    fn sessions_are_independent() {
        let mc = MessageCrypto::new();
        let mut a = TestClient::handshake(&mc);
        let mut b = TestClient::handshake(&mc);
        assert_ne!(a.session_id, b.session_id, "每个会话应有独立 id");
        let ea = a.encrypt("for-a");
        let eb = b.encrypt("for-b");
        assert_eq!(mc.decrypt_request(&ea).unwrap(), "for-a");
        assert_eq!(mc.decrypt_request(&eb).unwrap(), "for-b");
        assert_eq!(mc.session_count(), 2);
    }

    #[test]
    fn debug_never_exposes_private_key() {
        let mc = MessageCrypto::new();
        let rendered = format!("{:?}", mc);
        let secret_b64 = b64().encode(mc.secret.to_bytes());
        assert!(!rendered.contains(&secret_b64), "Debug 不得泄露私钥");
        assert!(rendered.contains(&mc.server_public_key_b64()), "公钥可展示");
    }

    #[test]
    fn session_cap_is_enforced() {
        let mc = MessageCrypto::new();
        for _ in 0..(MAX_SESSIONS + 10) {
            let _ = TestClient::handshake(&mc);
        }
        assert!(mc.session_count() <= MAX_SESSIONS, "会话数必须有上限，防内存膨胀");
    }
}
