//! 配对状态机：单活跃令牌 + 设备会话表。
//!
//! 移植自 dsh-remote-web-ui `src/pairing.ts` 的核心语义（MIT），改为 Rust 纯逻辑实现，
//! 时钟与随机数注入以便单测覆盖全部安全语义，不依赖 Axum / 文件系统。
//!
//! 安全不变量：
//! - **单活跃令牌**：`issue()` 替换旧令牌，刷新二维码立即让上一条链接失效。
//! - **令牌在有效期内可重复配对**：首次 `accept()` 置 `consumed`，但同一链接在窗口内
//!   可再次配对（每次换新设备会话）。手机扫码常跨 cookie 上下文（相机预览 → 应用内
//!   浏览器 → 系统浏览器），后一个上下文必须能用同一链接完成自己的配对。
//! - **过期即拒**：过期令牌与不存在的令牌返回**同样的错误**，不给出有效性预言机。
//! - **`stop()` 撤销全部**：清令牌 + 所有设备会话，配对设备在下一个门控请求即被切断。
//! - **`revoke()` 撤销单个设备**；空闲超过 `idle_expire_ms` 的会话在 sweep / 门控请求时删除。

use std::collections::HashMap;

/// 默认空闲过期窗口：30 天无心跳或门控请求即删除。
pub const DEFAULT_IDLE_EXPIRE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// 默认令牌有效期：10 分钟。
pub const DEFAULT_TOKEN_TTL_MS: i64 = 10 * 60 * 1000;

/// User-Agent 落库/展示的字符上限。
const MAX_USER_AGENT_CHARS: usize = 180;

/// 时钟与随机数注入（测试用确定性实现）。
pub trait PairingClock: Send + Sync {
    /// 当前时间（毫秒时间戳）。
    fn now(&self) -> i64;
    /// 生成一个随机令牌/设备 id（32 位十六进制）。
    fn random_token(&self) -> String;
}

/// 真实时钟/熵源：每次 16 字节随机，十六进制表示。
pub struct SystemClock;

impl PairingClock for SystemClock {
    fn now(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn random_token(&self) -> String {
        use rand::RngCore;
        let mut buf = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut buf);
        buf.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

/// 服务可调参数。
#[derive(Debug, Clone)]
pub struct PairingConfig {
    /// 令牌有效期（毫秒）：过期后二维码链接不再可用。
    pub token_ttl_ms: i64,
    /// 设备在线判定窗口：`last_seen_at` 在此窗口内视为在线（毫秒）。
    pub offline_after_ms: i64,
    /// 设备会话数量上限（超出按创建时间 FIFO 淘汰最旧）。
    pub max_devices: usize,
    /// 携带设备 id 的 Cookie 名。
    pub cookie_name: String,
    /// 空闲超过此窗口的会话被删除（毫秒）。默认 [`DEFAULT_IDLE_EXPIRE_MS`]。
    pub idle_expire_ms: i64,
}

impl Default for PairingConfig {
    fn default() -> Self {
        Self {
            token_ttl_ms: DEFAULT_TOKEN_TTL_MS,
            offline_after_ms: 60_000,
            max_devices: 16,
            cookie_name: "supertool_remote_device".to_string(),
            idle_expire_ms: DEFAULT_IDLE_EXPIRE_MS,
        }
    }
}

/// 一枚已签发的配对令牌（以密文为 key）。
#[derive(Debug, Clone)]
pub struct TokenRecord {
    /// 单调签发时间（毫秒时间戳）。
    pub issued_at: i64,
    /// 绝对过期时间（毫秒时间戳）；`accept()` 超过即拒。
    pub expires_at: i64,
    /// 首次成功 `accept()` 置位（但窗口内仍可重复配对）。
    pub consumed: bool,
    /// 非密标识（可在快照中展示，绝不展示配对密文）。
    pub id: String,
}

/// 一个已配对设备会话（以 Cookie 中的设备 id 为 key）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeviceSession {
    /// 配对时间（毫秒时间戳）。
    pub created_at: i64,
    /// 最近一次门控请求或心跳时间（毫秒时间戳）。
    pub last_seen_at: i64,
    /// 配对时抓取的、已清洗的 User-Agent。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

/// 设备快照（发给桌面板；id 即会话凭据）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    /// 设备会话 id（Cookie 值）。
    pub id: String,
    /// 配对时间（毫秒时间戳）。
    pub created_at: i64,
    /// 最近一次活跃时间（毫秒时间戳）。
    pub last_seen_at: i64,
    /// 是否在离线窗口内。
    pub online: bool,
    /// 配对时抓取的 User-Agent（已知时）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

/// 配对阶段（面板渲染用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PairingPhase {
    /// 服务未绑定全部网卡（无可用二维码）。
    LanRequired,
    /// 远程控制已停止；签发新二维码（issue）即可重新开启。
    Stopped,
    /// 令牌有效且尚无设备配对。
    Waiting,
    /// 至少一台已配对设备近期活跃。
    Connected,
    /// 有设备配对但均未在离线窗口内活跃。
    Disconnected,
}

/// `accept()` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceptResult {
    /// 配对成功，返回新的设备 id。
    Ok { device_id: String },
    /// 令牌无效（不存在 / 已过期 / 服务已停止）。
    Invalid,
}

/// 配对状态机。结构变更（issue/accept/stop/revoke）立即通知订阅者。
pub struct PairingService {
    config: PairingConfig,
    clock: Box<dyn PairingClock>,
    tokens: HashMap<String, TokenRecord>,
    devices: HashMap<String, DeviceSession>,
    listeners: Vec<Box<dyn Fn(&PairingView) + Send + Sync>>,
    stopped: bool,
    token_serial: u64,
    /// 局域网可达基址，按 IP 字面量索引（网卡顺序）。
    lan_bases: Vec<(String, String)>,
    /// 公网（隧道）基址。
    public_base: Option<String>,
    /// 上次已落盘的 `last_seen_at` 是否变更（sweep 时刷盘）。
    dirty: bool,
}

/// 快照（事件流推送用；不含设备名等派生字段）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    /// 当前阶段。
    pub phase: PairingPhase,
    /// 服务是否绑定全部网卡（可构造二维码）。
    pub lan_available: bool,
    /// 可构造二维码的局域网 IP 字面量。
    pub lan_addresses: Vec<String>,
    /// 已配置的公网（隧道）基址。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    /// 活跃令牌的非密标识（停止/未绑定时为 None）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_id: Option<String>,
    /// 活跃令牌的绝对过期时间。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_expires_at: Option<i64>,
    /// 曾配对设备总数。
    pub device_count: usize,
    /// 离线窗口内活跃的设备数。
    pub online_count: usize,
}

impl PairingService {
    /// 以给定参数与时钟构造。持久化由上层（`devices.rs`）注入初始设备表。
    pub fn new(config: PairingConfig, clock: Box<dyn PairingClock>) -> Self {
        Self {
            config,
            clock,
            tokens: HashMap::new(),
            devices: HashMap::new(),
            listeners: Vec::new(),
            stopped: false,
            token_serial: 0,
            lan_bases: Vec::new(),
            public_base: None,
            dirty: false,
        }
    }

    /// 当前参数（只读）。
    pub fn config(&self) -> &PairingConfig {
        &self.config
    }

    /// 载入持久化的设备表（启动时由 `devices.rs` 调用）；会做上限裁剪与空闲清理。
    /// 载入持久化的设备表（启动时由 `devices.rs` 调用）。
    ///
    /// 先做空闲清理再 FIFO 裁剪：死会话先出局，避免它们占用 `max_devices` 的名额
    /// 把仍然活跃的会话挤掉。
    pub fn load_devices(&mut self, devices: HashMap<String, DeviceSession>) {
        self.devices = devices;
        self.evict_idle();
        self.clamp_to_max_devices();
    }

    /// 导出当前设备表（持久化用）。
    pub fn devices_export(&self) -> HashMap<String, DeviceSession> {
        self.devices.clone()
    }

    /// 默认局域网基址（首个网卡；不可达时为 None）。
    pub fn lan_base_url(&self) -> Option<&str> {
        self.lan_bases.first().map(|(_, base)| base.as_str())
    }

    /// 指定 IP 字面量对应的局域网基址。
    pub fn lan_base_url_for(&self, address: &str) -> Option<&str> {
        self.lan_bases
            .iter()
            .find(|(ip, _)| ip == address)
            .map(|(_, base)| base.as_str())
    }

    /// 可构造二维码的全部局域网 IP 字面量（网卡顺序）。
    pub fn lan_addresses(&self) -> Vec<String> {
        self.lan_bases.iter().map(|(ip, _)| ip.clone()).collect()
    }

    /// 设置局域网基址列表（服务绑定已知后调用）。
    pub fn set_lan_bases(&mut self, entries: Vec<(String, String)>) {
        self.lan_bases = entries;
        self.notify();
    }

    /// 已配置的公网（隧道）基址。
    pub fn public_base_url(&self) -> Option<&str> {
        self.public_base.as_deref()
    }

    /// 设置或清除公网基址（隧道 URL 变化时调用）。
    pub fn set_public_base_url(&mut self, url: Option<String>) {
        self.public_base = url;
        self.notify();
    }

    /// 签发一枚新令牌，替换（作废）上一枚。停止状态经此重新武装。
    ///
    /// 返回 `(令牌密文, 过期时间)`；无任何可达基址时返回 `Err`（调用方应展示
    /// "需绑定局域网"而非铸造不可用的二维码）。
    pub fn issue(&mut self, address: Option<&str>) -> Result<IssuedToken, IssueError> {
        if self.lan_bases.is_empty() && self.public_base.is_none() {
            return Err(IssueError::LanRequired);
        }
        if let Some(addr) = address {
            if self.lan_base_url_for(addr).is_none() {
                return Err(IssueError::UnknownAddress(addr.to_string()));
            }
        }
        let now = self.clock.now();
        let token = self.clock.random_token();
        self.tokens.clear();
        self.stopped = false;
        self.token_serial += 1;
        let expires_at = now + self.config.token_ttl_ms;
        self.tokens.insert(
            token.clone(),
            TokenRecord {
                issued_at: now,
                expires_at,
                consumed: false,
                id: format!("t{}", self.token_serial),
            },
        );
        self.notify();
        Ok(IssuedToken { token, expires_at })
    }

    /// 消费令牌并绑定一个设备会话。
    ///
    /// 令牌在有效期内**可重复配对**（见模块文档）：第二次成功调用会铸造新设备，
    /// 而非拒绝。过期 / 不存在 / 已停止返回 [`AcceptResult::Invalid`]。
    pub fn accept(&mut self, token: &str, user_agent: Option<&str>) -> AcceptResult {
        let record = match self.tokens.get(token) {
            Some(record) => record.clone(),
            None => return AcceptResult::Invalid,
        };
        if self.stopped || self.clock.now() > record.expires_at {
            return AcceptResult::Invalid;
        }
        if let Some(r) = self.tokens.get_mut(token) {
            r.consumed = true;
        }
        let device_id = self.clock.random_token();
        let now = self.clock.now();
        if self.devices.len() >= self.config.max_devices {
            // 淘汰策略：**优先踢离线设备**，同等条件下踢最久未活跃的。
            //
            // 为什么不是纯 FIFO：`created_at` 最早的设备往往正是用户天天在用的
            // 主力机（最早配对的那台），纯 FIFO 会先把主力机踢掉，导致「手机突然
            // 掉线要重扫」——体感极差且难排查。在线设备应受保护。
            self.evict_one_for_new_device(now);
        }
        self.devices.insert(
            device_id.clone(),
            DeviceSession {
                created_at: now,
                last_seen_at: now,
                user_agent: sanitize_user_agent(user_agent),
            },
        );
        self.notify();
        AcceptResult::Ok { device_id }
    }

    /// 为新设备腾位：优先淘汰离线设备，其次最久未活跃；全部在线时踢最久未活跃。
    fn evict_one_for_new_device(&mut self, now: i64) {
        let offline_after = self.config.offline_after_ms;
        let victim = self
            .devices
            .iter()
            .min_by_key(|(_, s)| {
                let offline = now - s.last_seen_at > offline_after;
                // 排序键：(是否在线, 最后活跃时间)。在线的排后面（值 1 > 0），
                // 故优先选到离线设备；同为离线/在线时选 last_seen_at 最小的。
                (if offline { 0 } else { 1 }, s.last_seen_at)
            })
            .map(|(id, _)| id.clone());
        if let Some(id) = victim {
            self.devices.remove(&id);
        }
    }

    /// 停止远程控制：撤销全部设备会话并清空令牌。设备的下一门控请求即被拒。
    pub fn stop(&mut self) {
        self.tokens.clear();
        self.devices.clear();
        self.stopped = true;
        self.notify();
    }

    /// 撤销单个已配对设备；未知 id 为 no-op。返回是否删除了活跃会话。
    pub fn revoke(&mut self, device_id: &str) -> bool {
        if self.stopped {
            return false;
        }
        if self.devices.remove(device_id).is_none() {
            return false;
        }
        self.notify();
        true
    }

    /// 门控路径：记录一次设备活跃并返回是否放行。
    ///
    /// 未知 / 已撤销 / 空闲过期（含 `stop()` 之后）的 id 一律拒绝。
    /// 活跃刷新会先做空闲过期检查（副作用删除），因此过期 Cookie 无法在 sweep 之间穿过门控。
    pub fn touch_device(&mut self, device_id: &str) -> bool {
        if self.stopped {
            return false;
        }
        let expired = match self.devices.get(device_id) {
            Some(session) => {
                self.clock.now() - session.last_seen_at > self.config.idle_expire_ms
            }
            None => return false,
        };
        if expired {
            self.devices.remove(device_id);
            self.notify();
            return false;
        }
        if let Some(session) = self.devices.get_mut(device_id) {
            session.last_seen_at = self.clock.now();
        }
        self.dirty = true;
        true
    }

    /// 显式心跳（手机客户端主动发送）。
    pub fn heartbeat(&mut self, device_id: &str) -> bool {
        self.touch_device(device_id)
    }

    /// 周期清扫：清空闲会话、刷脏的 `last_seen_at`，并重新评估派生快照
    /// （设备越过离线窗口时 phase 翻转为 disconnected）。
    ///
    /// 返回是否需要持久化（空闲删除或 `last_seen_at` 变更）。
    pub fn sweep(&mut self) -> bool {
        let evicted = self.evict_idle();
        // 令牌表不落盘（只有 `devices` 持久化），故这里的回收不影响 `need_persist`
        self.evict_expired_tokens();
        let need_persist = evicted || self.dirty;
        self.dirty = false;
        self.notify();
        need_persist
    }

    /// 删除已过期 / 已消费的令牌。
    ///
    /// 为什么要清理：`tokens` 是内存表，过去只在 `issue()` 里整体 `clear()` 后被
    /// 新令牌覆盖。若用户生成二维码后**再无任何操作**（没配对、没刷新、没停止），
    /// 那条过期令牌会一直留在表里直到进程重启 —— 长期挂着的服务会缓慢累积
    /// （每次 issue 只留 1 条，但正常关闭路径之外的残留无人回收）。
    /// 这里随 sweep（10s 一轮）顺带回收，并返回是否真的删了（便于单测断言）。
    fn evict_expired_tokens(&mut self) -> bool {
        let now = self.clock.now();
        let before = self.tokens.len();
        self.tokens.retain(|_, r| now <= r.expires_at);
        self.tokens.len() != before
    }

    /// 当前快照。
    pub fn snapshot(&self) -> PairingView {
        let now = self.clock.now();
        let online_count = self
            .devices
            .values()
            .filter(|s| now - s.last_seen_at <= self.config.offline_after_ms)
            .count();
        let token = self.active_token();
        PairingView {
            phase: self.derive_phase(online_count, token.is_some()),
            lan_available: !self.lan_bases.is_empty(),
            lan_addresses: self.lan_addresses(),
            public_url: self.public_base.clone(),
            token_id: token.as_ref().map(|(_, r)| r.id.clone()),
            token_expires_at: token.as_ref().map(|(_, r)| r.expires_at),
            device_count: self.devices.len(),
            online_count,
        }
    }

    /// 设备列表（按配对时间排序）。id 即会话凭据，**仅**用于回环面板。
    pub fn device_snapshots(&self) -> Vec<DeviceSnapshot> {
        let now = self.clock.now();
        let mut list: Vec<DeviceSnapshot> = self
            .devices
            .iter()
            .map(|(id, s)| DeviceSnapshot {
                id: id.clone(),
                created_at: s.created_at,
                last_seen_at: s.last_seen_at,
                online: now - s.last_seen_at <= self.config.offline_after_ms,
                user_agent: s.user_agent.clone(),
            })
            .collect();
        list.sort_by_key(|d| d.created_at);
        list
    }

    /// Cookie 值是否指向一个当前活跃（未空闲过期）的设备会话。
    pub fn has_device(&mut self, device_id: &str) -> bool {
        if self.stopped {
            return false;
        }
        match self.devices.get(device_id) {
            Some(session) => {
                self.clock.now() - session.last_seen_at <= self.config.idle_expire_ms
            }
            None => false,
        }
    }

    /// 订阅快照变更。
    pub fn on_state(&mut self, listener: Box<dyn Fn(&PairingView) + Send + Sync>) {
        self.listeners.push(listener);
    }

    /// 活跃令牌（未过期且未停止时）。采用"过期即跳过"与 `accept()` 一致。
    fn active_token(&self) -> Option<(String, TokenRecord)> {
        if self.stopped {
            return None;
        }
        let now = self.clock.now();
        self.tokens
            .iter()
            .find(|(_, r)| now <= r.expires_at)
            .map(|(t, r)| (t.clone(), r.clone()))
    }

    /// 裁剪到 `max_devices`（持久化文件可能超出后来调低的上限）。
    ///
    /// 与 `evict_one_for_new_device` 同一策略：**优先保留在线设备**，先裁离线、
    /// 同条件下裁最久未活跃的（纯按 `created_at` 会先踢掉最早配对的主力机）。
    fn clamp_to_max_devices(&mut self) {
        if self.devices.len() <= self.config.max_devices {
            return;
        }
        let overflow = self.devices.len() - self.config.max_devices;
        let now = self.clock.now();
        let offline_after = self.config.offline_after_ms;
        let mut ordered: Vec<(String, bool, i64)> = self
            .devices
            .iter()
            .map(|(id, s)| (id.clone(), now - s.last_seen_at > offline_after, s.last_seen_at))
            .collect();
        // 离线优先被裁（false 排前），同组内最久未活跃优先
        ordered.sort_by_key(|(_, online, last_seen)| (*online, *last_seen));
        for (id, _, _) in ordered.into_iter().take(overflow) {
            self.devices.remove(&id);
        }
    }

    /// 删除 `last_seen_at` 超过 `idle_expire_ms` 的会话。
    fn evict_idle(&mut self) -> bool {
        let now = self.clock.now();
        let before = self.devices.len();
        self.devices
            .retain(|_, s| now - s.last_seen_at <= self.config.idle_expire_ms);
        self.devices.len() != before
    }

    fn derive_phase(&self, online_count: usize, has_token: bool) -> PairingPhase {
        if self.lan_bases.is_empty() && self.public_base.is_none() {
            return PairingPhase::LanRequired;
        }
        if self.stopped {
            return PairingPhase::Stopped;
        }
        if online_count > 0 {
            return PairingPhase::Connected;
        }
        if !self.devices.is_empty() {
            return PairingPhase::Disconnected;
        }
        if has_token {
            return PairingPhase::Waiting;
        }
        PairingPhase::Stopped
    }

    fn notify(&self) {
        if self.listeners.is_empty() {
            return;
        }
        let view = self.snapshot();
        for listener in &self.listeners {
            listener(&view);
        }
    }
}

/// `issue()` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedToken {
    /// 令牌密文。
    pub token: String,
    /// 绝对过期时间（毫秒时间戳）。
    pub expires_at: i64,
}

/// `issue()` 失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueError {
    /// 无任何可达基址（未绑定全部网卡且无公网地址）。
    LanRequired,
    /// 指定的局域网字面量未知。
    UnknownAddress(String),
}

impl std::fmt::Display for IssueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IssueError::LanRequired => write!(f, "配对需要可达的绑定（--host 0.0.0.0 或公网地址）"),
            IssueError::UnknownAddress(a) => write!(f, "未知的局域网地址: {}", a),
        }
    }
}

impl std::error::Error for IssueError {}

/// 清洗 User-Agent：去除控制字符、压缩空白、截断长度。
pub fn sanitize_user_agent(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    if collapsed.chars().count() <= MAX_USER_AGENT_CHARS {
        Some(collapsed)
    } else {
        Some(collapsed.chars().take(MAX_USER_AGENT_CHARS).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::sync::Arc;

    /// 确定性时钟：固定起点 + 手动推进；令牌按序号生成，便于断言。
    ///
    /// 通过 `Arc` 共享，测试持有同一份句柄以推进时间（服务内只保留 trait object）。
    #[derive(Clone)]
    struct TestClock {
        now: Arc<AtomicI64>,
        seq: Arc<AtomicUsize>,
    }

    impl TestClock {
        fn new(start: i64) -> Self {
            Self {
                now: Arc::new(AtomicI64::new(start)),
                seq: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn advance(&self, ms: i64) {
            self.now.fetch_add(ms, Ordering::SeqCst);
        }
    }

    impl PairingClock for TestClock {
        fn now(&self) -> i64 {
            self.now.load(Ordering::SeqCst)
        }
        fn random_token(&self) -> String {
            format!("tok{:06}", self.seq.fetch_add(1, Ordering::SeqCst))
        }
    }

    /// 测试夹具：服务 + 可推进的时钟句柄。
    struct Fixture {
        service: PairingService,
        clock: TestClock,
    }

    impl Fixture {
        fn new(start: i64) -> Self {
            let clock = TestClock::new(start);
            Self {
                service: PairingService::new(PairingConfig::default(), Box::new(clock.clone())),
                clock,
            }
        }

        /// 构造一个已有公网基址（可签发二维码）的夹具。
        fn armed(start: i64) -> Self {
            let mut f = Self::new(start);
            f.service
                .set_public_base_url(Some("https://pair.example.trycloudflare.com".into()));
            f
        }
    }

    #[test]
    fn sweep_reclaims_expired_token() {
        // 过期令牌应被 sweep 回收（此前只 issue 时整体 clear，
        // 「生成二维码后再无操作」的残留无人回收）
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        assert!(s.active_token().is_some(), "签发后应存在活跃令牌");

        // 未过期：sweep 不应误删
        s.sweep();
        assert!(s.active_token().is_some(), "未过期令牌不得被 sweep 删除");

        // 过期后：sweep 回收
        f.clock.advance(DEFAULT_TOKEN_TTL_MS + 1);
        assert!(s.active_token().is_none(), "过期令牌不应再是活跃令牌");
        s.sweep();
        assert!(
            !s.tokens.contains_key(&issued.token),
            "过期令牌应被 sweep 从表中移除"
        );
    }

    #[test]
    fn sweep_keeps_unexpired_token_and_returns_persist_flag() {
        // sweep 的返回值语义：仅设备变化/dirty 时需要落盘；令牌回收不触发落盘
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let _ = s.issue(None).expect("issue");
        // 无设备变化、无 dirty → 不需要落盘
        assert!(!s.sweep(), "仅令牌回收不应要求持久化");
        assert!(s.active_token().is_some(), "未过期令牌应保留");
    }

    #[test]
    fn token_expires_and_is_refused_like_unknown() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        // 未过期可配对
        assert!(matches!(s.accept(&issued.token, None), AcceptResult::Ok { .. }));
        // 推进到过期之后
        f.clock.advance(DEFAULT_TOKEN_TTL_MS + 1);
        // 过期令牌与不存在令牌返回完全相同的错误（无有效性预言机）
        assert_eq!(s.accept(&issued.token, None), AcceptResult::Invalid);
        assert_eq!(s.accept("nonexistent-token", None), AcceptResult::Invalid);
    }

    #[test]
    fn issuing_a_new_token_invalidates_the_old_one() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let first = s.issue(None).expect("issue 1");
        let second = s.issue(None).expect("issue 2");
        assert_ne!(first.token, second.token);
        // 旧令牌立即失效（单活跃令牌）
        assert_eq!(s.accept(&first.token, None), AcceptResult::Invalid);
        assert!(matches!(s.accept(&second.token, None), AcceptResult::Ok { .. }));
    }

    #[test]
    fn same_token_can_pair_repeatedly_within_window() {
        // 关键场景：手机拍照 → 应用内浏览器 → 系统浏览器，跨 cookie 上下文。
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let a = s.accept(&issued.token, Some("Mozilla/5.0 InAppBrowser"));
        let b = s.accept(&issued.token, Some("Mozilla/5.0 SystemBrowser"));
        let a = match a {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("first accept should succeed"),
        };
        let b = match b {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("re-accept within window must mint a fresh session"),
        };
        // 每次配对换一个新会话
        assert_ne!(a, b);
        assert!(s.has_device(&a));
        assert!(s.has_device(&b));
        assert_eq!(s.snapshot().device_count, 2);
    }

    #[test]
    fn stop_revokes_every_device_and_token() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let device = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };
        assert!(s.touch_device(&device));
        s.stop();
        // 旧会话失效
        assert!(!s.touch_device(&device));
        assert!(!s.has_device(&device));
        // 旧令牌失效
        assert_eq!(s.accept(&issued.token, None), AcceptResult::Invalid);
        assert_eq!(s.snapshot().phase, PairingPhase::Stopped);
        assert_eq!(s.snapshot().device_count, 0);
        // 重新签发可再次配对
        let reissued = s.issue(None).expect("re-issue");
        assert!(matches!(s.accept(&reissued.token, None), AcceptResult::Ok { .. }));
    }

    #[test]
    fn stop_then_touch_is_refused_even_for_a_repaired_device() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let first = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };
        s.stop();
        // stop 后即便旧设备 id 被重新注入，也不放行
        s.load_devices(HashMap::from([(
            first.clone(),
            DeviceSession { created_at: 1_000_000, last_seen_at: 1_000_000, user_agent: None },
        )]));
        assert!(!s.touch_device(&first));
    }

    #[test]
    fn revoke_drops_one_device_and_keeps_the_other() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let a = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept a"),
        };
        let b = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept b"),
        };
        assert!(s.revoke(&a));
        assert!(!s.revoke(&a), "重复撤销应为 no-op");
        assert!(!s.touch_device(&a));
        assert!(s.touch_device(&b));
    }

    #[test]
    fn idle_device_is_swept_and_cannot_pass_the_gate() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let device = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };
        // 越过空闲窗口
        f.clock.advance(DEFAULT_IDLE_EXPIRE_MS + 1);
        // 门控直接拒绝（副作用删除），不给出有效性预言机
        assert!(!s.touch_device(&device));
        assert_eq!(s.snapshot().device_count, 0);
    }

    #[test]
    fn phase_transitions_waiting_connected_disconnected() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        // 刚签发：waiting
        let issued = s.issue(None).expect("issue");
        assert_eq!(s.snapshot().phase, PairingPhase::Waiting);
        let device = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };
        // 刚配对：connected
        assert_eq!(s.snapshot().phase, PairingPhase::Connected);
        // 越过离线窗口但未到空闲窗口：disconnected（在线计数归零）
        f.clock.advance(s.config.offline_after_ms + 1);
        assert_eq!(s.snapshot().phase, PairingPhase::Disconnected);
        assert_eq!(s.snapshot().online_count, 0);
        // 再次活跃：connected
        assert!(s.touch_device(&device));
        assert_eq!(s.snapshot().phase, PairingPhase::Connected);
    }

    #[test]
    fn lan_required_when_no_reachable_base() {
        let mut f = Fixture::new(1_000_000);
        let s = &mut f.service; // 未设置任何基址
        assert_eq!(s.snapshot().phase, PairingPhase::LanRequired);
        assert_eq!(s.issue(None), Err(IssueError::LanRequired));
        // 仅设局域网基址即可签发
        s.set_lan_bases(vec![("192.168.1.5".into(), "http://192.168.1.5:14200".into())]);
        assert!(s.issue(None).is_ok());
        assert_eq!(s.snapshot().phase, PairingPhase::Waiting);
    }

    #[test]
    fn issue_rejects_unknown_lan_address() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        s.set_lan_bases(vec![("192.168.1.5".into(), "http://192.168.1.5:14200".into())]);
        assert_eq!(
            s.issue(Some("10.0.0.9")),
            Err(IssueError::UnknownAddress("10.0.0.9".into()))
        );
        assert!(s.issue(Some("192.168.1.5")).is_ok());
    }

    #[test]
    fn device_cap_evicts_oldest_fifo() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        s.config.max_devices = 2;
        let issued = s.issue(None).expect("issue");
        let first = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept 1"),
        };
        f.clock.advance(10);
        let second = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept 2"),
        };
        f.clock.advance(10);
        let third = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept 3"),
        };
        assert!(!s.has_device(&first), "最早会话应被淘汰");
        assert!(s.has_device(&second));
        assert!(s.has_device(&third));
        assert_eq!(s.snapshot().device_count, 2);
    }

    #[test]
    fn load_devices_clamps_to_cap_and_drops_idle() {
        let mut f = Fixture::new(10_000_000);
        let s = &mut f.service;
        s.config.max_devices = 2;
        s.config.idle_expire_ms = 1_000;
        let devices = HashMap::from([
            ("old".into(), DeviceSession { created_at: 1, last_seen_at: 10_000_000, user_agent: None }),
            ("mid".into(), DeviceSession { created_at: 2, last_seen_at: 9_999_999, user_agent: None }),
            ("new".into(), DeviceSession { created_at: 3, last_seen_at: 10_000_000, user_agent: None }),
            ("stale".into(), DeviceSession { created_at: 4, last_seen_at: 1, user_agent: None }),
        ]);
        s.load_devices(devices);
        // 载入顺序：先空闲清理（删 stale）→ 再裁剪到 max_devices=2。
        // 裁剪策略是「优先保留在线设备，同组内裁最久未活跃」：
        // stale(last_seen=1) 先被空闲清理删掉（4→3）；
        // 剩 old(1e7)/mid(9999999)/new(1e7) 均在线，裁 last_seen 最小的 mid → 剩 old 与 new。
        assert!(!s.has_device(&"stale"), "空闲会话应被删除");
        assert!(!s.has_device(&"mid"), "最久未活跃的会话应被裁剪");
        assert!(s.has_device(&"old"));
        assert!(s.has_device(&"new"));
        assert_eq!(s.snapshot().device_count, 2);
    }

    #[test]
    fn load_devices_clamps_without_idle_eviction() {
        // 验证裁剪：所有会话都新鲜（在线），超上限时裁最久未活跃的
        let mut f = Fixture::new(10_000_000);
        let s = &mut f.service;
        s.config.max_devices = 2;
        let devices = HashMap::from([
            ("old".into(), DeviceSession { created_at: 1, last_seen_at: 10_000_000, user_agent: None }),
            ("mid".into(), DeviceSession { created_at: 2, last_seen_at: 9_990_000, user_agent: None }),
            ("new".into(), DeviceSession { created_at: 3, last_seen_at: 10_000_000, user_agent: None }),
        ]);
        s.load_devices(devices);
        assert!(!s.has_device(&"mid"), "最久未活跃的会话应被裁剪");
        assert!(s.has_device(&"old"));
        assert!(s.has_device(&"new"));
        assert_eq!(s.snapshot().device_count, 2);
    }

    #[test]
    fn device_cap_prefers_evicting_offline_over_online() {
        // 核心回归：容量满时**优先踢离线设备**，绝不动在线设备。
        // 历史问题：纯 FIFO 按 created_at 淘汰，会把「最早配对但天天在用」的
        // 主力机先踢掉，用户手机莫名掉线需重扫。
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        s.config.max_devices = 2;
        s.config.offline_after_ms = 60_000;

        // 预置两台：online（刚活跃）与 offline（很久没动）
        s.devices.insert(
            "online".into(),
            DeviceSession { created_at: 1, last_seen_at: f.clock.now(), user_agent: None },
        );
        s.devices.insert(
            "offline".into(),
            DeviceSession { created_at: 2, last_seen_at: f.clock.now() - 999_999, user_agent: None },
        );

        let issued = s.issue(None).expect("issue");
        let new_device = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };

        assert!(s.has_device(&"online"), "在线设备必须保留（即便它配对更早）");
        assert!(!s.has_device(&"offline"), "应优先淘汰离线设备");
        assert!(s.has_device(&new_device));
        assert_eq!(s.snapshot().device_count, 2);
    }

    #[test]
    fn device_cap_evicts_least_recently_seen_when_all_online() {
        // 全部在线时：踢最久未活跃的（而非最早创建的）
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        s.config.max_devices = 2;
        s.config.offline_after_ms = 60_000;

        // 两台都在线，但 "older-created" 反而更活跃
        s.devices.insert(
            "older-created-but-active".into(),
            DeviceSession { created_at: 1, last_seen_at: f.clock.now(), user_agent: None },
        );
        s.devices.insert(
            "newer-created-but-idle".into(),
            DeviceSession { created_at: 2, last_seen_at: f.clock.now() - 30_000, user_agent: None },
        );

        let issued = s.issue(None).expect("issue");
        let _new = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };

        assert!(s.has_device(&"older-created-but-active"), "更活跃的设备应保留");
        assert!(!s.has_device(&"newer-created-but-idle"), "最久未活跃的应被淘汰");
    }

    #[test]
    fn touch_refreshes_last_seen_and_marks_dirty_for_sweep() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let device = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };
        f.clock.advance(500_000);
        assert!(s.touch_device(&device));
        // 内存中 lastSeenAt 已被刷新（touch 立即更新内存）
        assert_eq!(s.devices_export()[&device].last_seen_at, 1_500_000);
        // sweep 返回"需要落盘"（lastSeenAt 变更置脏），落盘后不再要求
        assert!(s.sweep(), "lastSeenAt 变更后 sweep 应要求持久化");
        assert_eq!(s.devices_export()[&device].last_seen_at, 1_500_000);
        // 无脏数据时 sweep 不要求持久化
        assert!(!s.sweep());
    }

    #[test]
    fn user_agent_is_sanitized_and_capped() {
        assert_eq!(sanitize_user_agent(None), None);
        assert_eq!(sanitize_user_agent(Some("   ")), None);
        assert_eq!(sanitize_user_agent(Some("a\u{0}b")), Some("a b".to_string()));
        let long = "x".repeat(500);
        assert_eq!(sanitize_user_agent(Some(&long)).unwrap().chars().count(), MAX_USER_AGENT_CHARS);
    }

    #[test]
    fn snapshot_never_exposes_the_token_secret() {
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let issued = s.issue(None).expect("issue");
        let view = s.snapshot();
        // 只暴露非密 id
        assert_eq!(view.token_id.as_deref(), Some("t1"));
        assert_eq!(view.token_expires_at, Some(1_000_000 + DEFAULT_TOKEN_TTL_MS));
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains(&issued.token), "快照不得包含令牌密文");
    }

    #[test]
    fn listeners_are_notified_on_structural_changes() {
        use std::sync::atomic::AtomicUsize;
        let mut f = Fixture::armed(1_000_000);
        let s = &mut f.service;
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        s.on_state(Box::new(move |_| {
            h.fetch_add(1, Ordering::SeqCst);
        }));
        let issued = s.issue(None).expect("issue");
        let after_issue = hits.load(Ordering::SeqCst);
        assert!(after_issue >= 1);
        let device = match s.accept(&issued.token, None) {
            AcceptResult::Ok { device_id } => device_id,
            _ => panic!("accept"),
        };
        assert!(hits.load(Ordering::SeqCst) > after_issue);
        s.revoke(&device);
        assert!(hits.load(Ordering::SeqCst) > after_issue);
    }
}
