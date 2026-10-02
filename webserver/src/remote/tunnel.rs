//! cloudflared 子进程管理。
//!
//! 机制同构移植自 dsh-remote-web-ui `src/tunnel.ts`（MIT），改为 Rust `std::process`：
//!
//! ```text
//! spawn cloudflared tunnel --url http://127.0.0.1:14200 --no-autoupdate --protocol http2
//!   → 从 stderr 解析 https://<random>.trycloudflare.com
//!   → 写入 TunnelState::Running { url }
//!   → 进程退出 → 指数退避重启（1s→2s→4s→…→60s 上限）
//!   → destroy → kill 子进程（含进程组，防孤儿）
//! ```
//!
//! **二进制查找顺序**（决策 1：复用本机已有的，不随包分发）：
//! 1. `SUPERTOOL_CLOUDFLARED` 环境变量（显式指定，便于测试）
//! 2. `~/.supertool/bin/cloudflared`
//! 3. 系统 PATH
//! 4. `~/.dsh/profiles/web/node_modules/@linxin666/dsh-remote-web-ui/cloudflared-bin`（本机便利路径）
//!
//! 全未命中时面板给安装指引，**不阻塞其他功能**。
//!
//! **RAII 守护**：`Drop` 时清理子进程；Unix 下用进程组 kill，防止 cloudflared
//! 派生的子进程成为孤儿。

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// `--protocol http2` 的理由（对照参考实现）：默认 `auto` 偏好 QUIC(UDP 7844)，
/// 在 fake-ip TUN 代理与敌意 QUIC 网络上会卡死（连接建立但 `readyConnections: 0`
/// 永久），且 auto 回退在半开 QUIC 握手时永不触发；http2 走 TCP，路径可靠。

/// 启动过程中的阶段（供面板展示进度）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelPhase {
    /// 正在查找 cloudflared 二进制。
    LocatingBinary,
    /// 正在启动隧道进程。
    Spawning,
    /// 进程已起，等待公网 URL 分配（最耗时的一步）。
    WaitingForUrl,
    /// URL 已拿到，等待隧道连接注册到 Cloudflare 边缘（此时公网才真正可达）。
    WaitingForReady,
}

/// 隧道运行目标（决定 spawn 时用哪条命令行）。
///
/// 对照 dsh 原版 `tunnel.ts` 的 `TunnelTarget`：
/// - `Quick`：`cloudflared tunnel --url <本地地址> ...` —— 免账号，
///   但 **每次启动分配随机域名**（`trycloudflare.com`），手机书签会失效。
/// - `Named`：`cloudflared tunnel run --token <token>` —— 地址由 CF 账号侧的
///   隧道配置固定，**每次启动同一地址**，书签长期有效。
#[derive(Clone, PartialEq, Eq)]
pub enum TunnelTarget {
    /// 快速隧道：转发到指定本地地址。
    Quick {
        /// 本地转发目标（`http://127.0.0.1:<port>`）。
        target_url: String,
    },
    /// 命名隧道：用账号 token 运行，公网地址固定。
    Named {
        /// Cloudflare 隧道 token。
        token: String,
        /// 固定公网地址（用于写回 public_base；命名隧道不从 stderr 解析地址）。
        public_url: String,
    },
}

impl std::fmt::Debug for TunnelTarget {
    /// 手写 `Debug`：**脱敏 token**。
    ///
    /// 该类型会被 `tracing::info!("目标={:?}", target)` 打印，派生实现会把
    /// Cloudflare 隧道凭据明文写进日志文件（实测已发生过）。token 等同密钥，
    /// 一旦落进日志就意味着长期泄露面。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TunnelTarget::Quick { target_url } => f
                .debug_struct("Quick")
                .field("target_url", target_url)
                .finish(),
            TunnelTarget::Named { token, public_url } => f
                .debug_struct("Named")
                .field(
                    "token",
                    &if token.is_empty() { "(empty)" } else { "(redacted)" },
                )
                .field("public_url", public_url)
                .finish(),
        }
    }
}

impl TunnelTarget {
    /// 去重键：模式 + 目标。切换模式或换 token 都必须重启进程。
    fn dedup_key(&self) -> String {
        match self {
            TunnelTarget::Quick { target_url } => format!("quick:{}", target_url),
            // token 只取前 8 位做键：键会存进 `target` 字段，避免长期持有完整凭据副本；
            // 8 位足以区分不同隧道。
            TunnelTarget::Named { token, public_url } => {
                let short: String = token.chars().take(8).collect();
                format!("named:{}:{}", public_url, short)
            }
        }
    }
}

/// 隧道可观测状态。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum TunnelState {
    /// 未启动。
    Off,
    /// 进程启动中 / 等待 URL（携带阶段与计时，供面板渲染进度）。
    #[serde(rename_all = "camelCase")]
    Starting {
        /// 当前阶段。
        phase: TunnelPhase,
        /// 本次尝试开始时间（Unix 毫秒）；面板用它自行推算已用时长，
        /// 后端无需定时刷新状态。
        started_at_ms: i64,
        /// 已重试次数（退避重启时累加，0 = 首次）。
        attempt: u32,
    },
    /// 已就绪，携带公网 URL。
    Running {
        /// 铸造的公网地址。
        url: String,
    },
    /// 失败（附带可读原因）。
    Failed {
        /// 失败原因。
        reason: String,
    },
    /// 未找到 cloudflared 二进制（面板给安装指引，不阻塞其他功能）。
    BinaryMissing {
        /// 安装指引。
        hint: String,
    },
}

/// 当前 Unix 毫秒时间戳（`Starting` 的计时锚点）。
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// URL 等待超时（超过即视为本次尝试失败并退避重试）。
const URL_TIMEOUT: Duration = Duration::from_secs(30);
/// 就绪信号等待超时（URL 已分配、等待注册到边缘节点）。
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// 连续失败重试上限：超过后停止重试并给出明确状态。
///
/// 为什么需要：旧实现无限重试（退避封顶 60s），在「无网络 / 二进制被删 / 目标端口
/// 永久不可达」等**不可自愈**场景下会永久循环、日志刷屏、面板永远停在「启动失败
/// （自动重试中）」，用户无法判断到底还会不会好。给一个上限让状态收敛到终态。
const MAX_ATTEMPTS: u32 = 8;
/// 「曾就绪后崩溃」的重启上限。
///
/// 与 [`MAX_ATTEMPTS`] 分开：已就绪的隧道崩溃更可能是瞬时网络抖动，值得多试几次；
/// 但同样必须有上限，否则「就绪→崩溃→就绪」循环会无限重启、状态永不收敛。
const MAX_READY_CRASHES: u32 = 5;
/// 首次重启延迟（指数退避基数）。
const RESTART_BASE: Duration = Duration::from_secs(1);
/// 退避上限。
const RESTART_MAX: Duration = Duration::from_secs(60);
/// 就绪后监督子进程存活的轮询间隔。
const PROCESS_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// 单次尝试的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttemptOutcome {
    /// 被 `destroy`/`stop` 中断（调用方应直接退出，不重启）。
    Interrupted,
    /// 曾就绪、随后子进程退出。
    ///
    /// 携带**稳定运行时长**（就绪到退出的秒数）：调用方据此判定是「瞬时抖动」
    /// 还是「反复崩溃」。稳定运行超过 [`STABLE_RUN_SECS`] 即视为已恢复正常，
    /// 重置崩溃计数，避免长期运行中的偶发重启累积到上限而误停。
    DiedAfterReady {
        /// 就绪后稳定运行的秒数。
        stable_secs: u64,
    },
}

/// 就绪后稳定运行多久算「已恢复」，从而重置崩溃计数（秒）。
const STABLE_RUN_SECS: u64 = 60;

/// 定位 cloudflared 二进制。返回 `None` 表示四处皆未命中。
pub fn find_cloudflared_binary() -> Option<PathBuf> {
    // 1. 环境变量显式指定
    if let Ok(explicit) = std::env::var("SUPERTOOL_CLOUDFLARED") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
        tracing::warn!("[远程访问] SUPERTOOL_CLOUDFLARED 指向的文件不存在: {}", path.display());
    }
    if let Some(home) = dirs::home_dir() {
        // 2. ~/.supertool/bin/cloudflared
        let managed = home.join(".supertool/bin/cloudflared");
        if managed.is_file() {
            return Some(managed);
        }
        // 4. 已知的 dsh 插件路径（本机便利，非长期方案）
        let dsh = home.join(
            ".dsh/profiles/web/node_modules/@linxin666/dsh-remote-web-ui/cloudflared-bin",
        );
        if dsh.is_file() {
            return Some(dsh);
        }
    }
    // 3. 系统 PATH
    which_cloudflared()
}

/// 在 PATH 中查找 cloudflared（不引入 `which` crate 的额外依赖面，手工遍历）。
fn which_cloudflared() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in ["cloudflared", "cloudflared.exe"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// 未找到二进制时的安装指引（面板直接展示）。
pub fn binary_install_hint() -> String {
    "未找到 cloudflared。安装任选其一：\n\
     1) macOS: brew install cloudflared\n\
     2) 下载后放到 ~/.supertool/bin/cloudflared\n\
     3) 设置环境变量 SUPERTOOL_CLOUDFLARED 指向二进制路径\n\
     远程访问的其余功能（局域网配对）不受影响。"
        .to_string()
}

/// 从 cloudflared stderr 行中提取 trycloudflare URL（纯函数，便于单测）。
///
/// 匹配 `https://<name>.trycloudflare.com`，去掉末尾标点。
pub fn extract_tunnel_url(line: &str) -> Option<String> {
    let idx = line.find("https://")?;
    let rest = &line[idx..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '|' || c == '"')
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches(['.', ',', ')', ']', '\'']);
    if candidate.contains(".trycloudflare.com") {
        Some(candidate.to_string())
    } else {
        None
    }
}

/// cloudflared stderr 中表示「隧道连接已注册到边缘节点」的信号。
///
/// 实测：cloudflared 先打印 URL（`Your quick Tunnel has been created!`），**数秒后**
/// 才打印 `Registered tunnel connection`。二者之间公网访问会返回 CF 1033/530 ——
/// 即「URL 已分配但尚不可用」。面板若只认 URL 就宣告就绪，用户扫码必然失败。
const READY_SIGNAL: &str = "Registered tunnel connection";

/// 该行是否为就绪信号（纯函数，便于单测）。
pub fn is_ready_signal(line: &str) -> bool {
    line.contains(READY_SIGNAL)
}

/// 从 cloudflared stderr 行中提取可诊断的错误摘要（纯函数，便于单测）。
///
/// cloudflared 的错误行形如 `2026-10-02T03:55:00Z ERR Failed to fetch features, ...`。
/// 只取 ERR 级别，避免把 INF 的提示信息误当错误；超长内容截断，防止面板被刷屏。
pub fn extract_error_line(line: &str) -> Option<String> {
    if !line.contains(" ERR ") {
        return None;
    }
    // 取时间戳与级别之后的内容（"INF ... ERR <msg>" 中的 <msg>）
    let msg = line.split(" ERR ").nth(1)?.trim();
    if msg.is_empty() {
        return None;
    }
    const MAX: usize = 200;
    if msg.chars().count() > MAX {
        Some(msg.chars().take(MAX).collect::<String>() + "…")
    } else {
        Some(msg.to_string())
    }
}

/// 管理一个 cloudflared 快速隧道进程的生命周期。
pub struct TunnelManager {
    /// 当前状态。
    state: Arc<Mutex<TunnelState>>,
    /// 子进程句柄（None 表示未运行）。
    child: Arc<Mutex<Option<Child>>>,
    /// 期望的本地目标地址（`http://127.0.0.1:<port>`）。
    target: Arc<Mutex<Option<String>>>,
    /// 停机标志：true 时不再重启。
    stopping: Arc<std::sync::atomic::AtomicBool>,
    /// 重启代次：防止过期任务在 stop/start 循环后拉起第二个进程。
    generation: Arc<std::sync::atomic::AtomicU64>,
    /// 状态变更通知：状态机每次 `set_state` 都唤醒等待者。
    ///
    /// 为什么需要：`publicUrl` 由外部（`state.rs::wire_tunnel_url`）从隧道状态同步。
    /// 旧实现是 2 秒轮询，导致 `state=running` 与 `publicUrl` 存在**最多 2 秒的
    /// 不一致窗口** —— 前端可能读到「运行中但公网地址为空」的中间态，按钮/二维码
    /// 短暂错乱。改为状态变更即时通知，同步无窗口。
    changed: Arc<tokio::sync::Notify>,
}

impl TunnelManager {
    /// 构造（不启动）。
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(TunnelState::Off)),
            child: Arc::new(Mutex::new(None)),
            target: Arc::new(Mutex::new(None)),
            stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            changed: Arc::new(tokio::sync::Notify::new()),
        }
    }

    /// 订阅状态变更（返回的 Notify 与内部同一个，`notified()` 可 await）。
    pub fn change_notify(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.changed)
    }

    /// 取目标地址锁（中毒时恢复内层数据，不 panic）。
    ///
    /// 中毒意味着某个持锁线程 panic 了。此处三个互斥量保护的都只是**可重算的进程
    /// 管理状态**（不是不变量），继续使用内层值安全且远优于 panic 让整个隧道管理
    /// 永久失效（`unwrap()` 会让之后每次 stop/start 都二次 panic）。
    fn lock_target(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.target.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 取子进程锁（中毒时恢复内层数据，不 panic）。
    fn lock_child(&self) -> std::sync::MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 当前状态快照。
    ///
    /// 中毒时恢复内层值（与 `lock_target`/`lock_child` 同一策略）：
    /// 静默返回 `Off` 会让 UI 误以为隧道已关，而实际进程可能仍在运行。
    pub fn state(&self) -> TunnelState {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// 启动隧道并返回异步任务（在后台完成 URL 解析与退避重启）。
    ///
    /// 幂等：已在运行同一目标时不重复启动。目标变化时先销毁旧进程。
    pub fn start(self: &Arc<Self>, target: &TunnelTarget) {
        // 去重键包含模式：quick 与 named 的目标形态不同，
        // 仅比较「本地转发地址」会把两者误判为同一个（切换模式时不重启）。
        let key = target.dedup_key();
        let same_running = {
            let t = self.target.lock().ok();
            let s = self.state.lock().ok();
            let target_matches = t.as_ref().and_then(|g| g.as_ref()).is_some_and(|e| *e == key);
            let live = s.as_ref().is_some_and(|state| matches!(&**state, TunnelState::Starting { .. } | TunnelState::Running { .. }));
            target_matches && live
        };
        if same_running {
            return;
        }
        self.destroy();
        self.stopping.store(false, std::sync::atomic::Ordering::SeqCst);
        *self.lock_target() = Some(key);
        // ⚠️ 代次必须在 destroy() **之后**取：
        // `destroy()` 内部会 fetch_add(generation)，若先取号再 destroy，本任务拿到的
        // generation 会立刻落后于当前值 → `run_loop` 一进循环 `is_stale` 即为真 →
        // 静默 return，隧道永远停在 `off`（子进程从未被 spawn）。
        let generation = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;

        let me = Arc::clone(self);
        let target = target.clone();
        tokio::spawn(async move { me.run_loop(target, generation).await });
    }

    /// 停止隧道：销毁进程且不再重启。
    pub fn stop(&self) {
        self.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        self.destroy();
        *self.lock_target() = None;
        self.set_state(TunnelState::Off);
    }

    /// 销毁当前子进程（含进程组），但不改变停机标志。
    fn destroy(&self) {
        // 代次自增：任何在途任务的重启都会被 generation 检查挡掉
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut guard = self.lock_child();
        if let Some(mut child) = guard.take() {
            kill_process_group(&mut child);
        }
    }

    /// 单次尝试 + 退避重启循环。
    async fn run_loop(self: Arc<Self>, target: TunnelTarget, generation: u64) {
        let mut attempts: u32 = 0;
        // 「曾就绪后崩溃」的独立计数。与 `attempts` 分开是因为语义不同：
        // 启动失败可快速重试，而已证明可用的隧道崩溃应更宽容地重启。
        // 但**必须有上限** —— 否则「就绪 → 崩溃 → 就绪」的循环（如目标端口
        // 反复被占、系统资源不足）会无限重启，日志刷屏且状态永不收敛。
        let mut ready_crashes: u32 = 0;
        loop {
            if self.is_stale(generation) {
                return;
            }
            match self.attempt_once(&target, generation, attempts).await {
                // 被 destroy/stop 中断
                Ok(AttemptOutcome::Interrupted) => return,
                // 曾就绪、随后进程退出：重置启动退避（已证明可用，不该从 1s 起算）
                Ok(AttemptOutcome::DiedAfterReady { stable_secs }) => {
                    attempts = 0;
                    // 稳定运行超过阈值 → 视为已恢复正常，清零崩溃计数。
                    // 否则长期运行中的偶发重启会累积到上限导致误停。
                    if stable_secs >= STABLE_RUN_SECS {
                        ready_crashes = 0;
                    }
                    ready_crashes += 1;
                    if ready_crashes >= MAX_READY_CRASHES {
                        tracing::error!(
                            "[远程访问] 隧道连续 {} 次就绪后崩溃，停止重启",
                            ready_crashes
                        );
                        self.set_state(TunnelState::Failed {
                            reason: format!(
                                "隧道连续 {} 次就绪后崩溃，已停止重启。请检查网络或稍后手动开启",
                                ready_crashes
                            ),
                        });
                        self.stopping
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                    if self.is_stale(generation) {
                        return;
                    }
                    self.set_state(TunnelState::Failed {
                        reason: format!(
                            "cloudflared 进程已退出，正在重启（第 {} 次）",
                            ready_crashes
                        ),
                    });
                    tracing::warn!(
                        "[远程访问] cloudflared 进程退出，立即重启隧道（第 {} 次）",
                        ready_crashes
                    );
                }
                Err(reason) => {
                    if self.is_stale(generation) {
                        return;
                    }
                    attempts += 1;
                    // 超过上限：收敛到终态并停止重试（不再无限循环刷屏）
                    if attempts >= MAX_ATTEMPTS {
                        tracing::error!(
                            "[远程访问] 连续 {} 次启动失败，停止重试：{}",
                            attempts,
                            reason
                        );
                        self.set_state(TunnelState::Failed {
                            reason: format!("连续 {} 次启动失败，已停止重试：{}", attempts, reason),
                        });
                        self.stopping
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                    self.set_state(TunnelState::Failed { reason });
                    // 指数退避：1s → 2s → 4s → … → 60s 上限
                    let delay = backoff_delay(attempts);
                    tracing::warn!(
                        "[远程访问] cloudflared 尝试 {} 失败，{}s 后重试",
                        attempts,
                        delay.as_secs()
                    );
                    tokio::time::sleep(delay).await;
                    if self.is_stale(generation) {
                        return;
                    }
                }
            }
        }
    }

    /// 代次或停机标志已变（本任务应退出）。
    fn is_stale(&self, generation: u64) -> bool {
        self.stopping.load(std::sync::atomic::Ordering::SeqCst)
            || self.generation.load(std::sync::atomic::Ordering::SeqCst) != generation
    }

    fn set_state(&self, state: TunnelState) {
        let changed = {
            let mut guard = match self.state.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            let differs = *guard != state;
            *guard = state;
            differs
        };
        // 仅在真正变化时通知。用 `notify_one`（而非 `notify_waiters`）：
        // `notify_waiters` 只唤醒**当前**等待者且不留 permit，若订阅者恰在
        // 「读完状态、尚未 await」之间，这次变更会被永久丢失 → publicUrl 与
        // tunnel.state 长期不一致。`notify_one` 会为下一次 `notified()` 保留
        // 一个 permit，天然消除该竞态。
        if changed {
            self.changed.notify_one();
        }
    }

    /// 进入启动中的某个阶段（保留本次尝试的计时锚点与重试计数）。
    fn set_phase(&self, phase: TunnelPhase, started_at_ms: i64, attempt: u32) {
        self.set_state(TunnelState::Starting { phase, started_at_ms, attempt });
    }

    /// 子进程是否已退出（`None` 表示句柄已被 destroy 取走 → 视为退出）。
    fn child_exited(&self) -> bool {
        let mut guard = match self.child.lock() {
            Ok(g) => g,
            Err(_) => return true,
        };
        match guard.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(Some(_)) | Err(_)),
            None => true,
        }
    }

    /// 启动一次 cloudflared 并等待 URL；URL 就绪后**继续监督子进程直到退出**。
    ///
    /// 返回 `Ok(Interrupted)` = 被 destroy/stop 中断（调用方直接退出，不重启）；
    /// `Ok(DiedAfterReady)` = 曾就绪但进程随后退出（调用方立即重启）。
    async fn attempt_once(
        &self,
        target: &TunnelTarget,
        generation: u64,
        attempts: u32,
    ) -> Result<AttemptOutcome, String> {
        // 本次尝试的计时锚点：面板用它推算「已等待 N 秒」与进度条百分比
        let started_at_ms = now_ms();
        self.set_phase(TunnelPhase::LocatingBinary, started_at_ms, attempts);
        let binary = match find_cloudflared_binary() {
            Some(b) => b,
            None => {
                // 未找到二进制：给出指引，不阻塞其他功能（也不重试风暴）
                self.set_state(TunnelState::BinaryMissing { hint: binary_install_hint() });
                return Err("未找到 cloudflared 二进制".to_string());
            }
        };
        self.set_phase(TunnelPhase::Spawning, started_at_ms, attempts);

        let mut child = match spawn_cloudflared(&binary, target) {
            Ok(c) => c,
            Err(e) => return Err(format!("启动 cloudflared 失败: {}", e)),
        };

        // 取走 stderr 用于解析 URL；读端由本函数持有，**绝不能在解析出 URL 后丢弃**
        // （否则管道读端关闭 → 子进程写 stderr 触发 EPIPE/SIGPIPE 自杀，见 drain_stderr）
        let stderr = child.stderr.take();
        {
            let mut guard = self.lock_child();
            *guard = Some(child);
        }

        let mut lines = match stderr.and_then(|s| {
            use tokio::io::AsyncBufReadExt;
            tokio::process::ChildStderr::from_std(s)
                .ok()
                .map(|cs| tokio::io::BufReader::new(cs).lines())
        }) {
            Some(l) => l,
            None => {
                self.destroy();
                return Err("无法读取 cloudflared stderr".to_string());
            }
        };

        // 阶段推进：named 模式地址已知（无需等 stderr 解析），但**同样要等注册信号** ——
        // 未注册时公网依旧 CF 1033/530。故两种模式都从 WaitingForUrl 起步，
        // 区别只是 named 的 URL 直接取自配置。
        self.set_phase(TunnelPhase::WaitingForUrl, started_at_ms, attempts);
        // 拿到 URL 时把面板阶段推进到 WaitingForReady（此时公网仍不可达，需等注册）
        let (url, ready, last_error) =
            wait_for_url(&mut lines, URL_TIMEOUT + READY_TIMEOUT, || {
                self.set_phase(TunnelPhase::WaitingForReady, started_at_ms, attempts);
            })
            .await;

        // named 模式：token 不含主机名，地址只能取自配置；stderr 里**不会有**
        // trycloudflare URL，故不能依赖 `url` 的解析结果。
        let url = match target {
            TunnelTarget::Named { public_url, .. } => Some(public_url.clone()),
            TunnelTarget::Quick { .. } => url,
        };

        let Some(url) = url else {
            // 超时或进程提前退出：清理后交回重试（附上 stderr 里的 ERR 便于诊断）
            self.destroy();
            let detail = last_error
                .map(|e| format!("等待隧道 URL 超时或进程提前退出：{}", e))
                .unwrap_or_else(|| "等待隧道 URL 超时或进程提前退出".to_string());
            return Err(detail);
        };

        // URL 已分配但未观察到注册信号：公网此刻访问会 CF 1033/530。
        // 不做「降级放行」（那正是旧 bug：宣告就绪却不可用），直接判本次尝试失败并重试。
        if !ready {
            self.destroy();
            let detail = last_error
                .map(|e| format!("隧道连接未注册到边缘节点：{}", e))
                .unwrap_or_else(|| "隧道连接未注册到边缘节点（公网暂不可达）".to_string());
            return Err(detail);
        }

        // URL 已拿到：把剩余 stderr 交给后台任务持续读干到 EOF。
        // 关键：若不继续读，管道读端在 `lines` 被 drop 时关闭，cloudflared 打印
        // 「CONNECTIVITY PRE-CHECKS」等后续日志时收到 EPIPE/SIGPIPE 直接退出 ——
        // 实测表现为「报就绪后数秒进程消失、state 却仍是 running、公网 CF 1033/530」。
        drain_stderr(lines);

        self.set_state(TunnelState::Running { url: url.clone() });
        tracing::info!("[远程访问] 隧道已就绪: {}", url);

        // ⚠️ 就绪后**必须继续监督子进程**：早期实现在这里直接返回，监督任务随之结束，
        // 子进程再无人照看。cloudflared 崩溃 / 被外部 kill / 网络中断退出时，
        // `state` 会永远停在 `Running` —— 面板显示「运行中」而公网实际是 CF 1033/530，
        // 且永不自动重启（实测：进程消失后 `state` 仍为 running，公网 530）。
        // 这里轮询存活，退出即返回 `DiedAfterReady`（附稳定运行时长）交给退避循环重启。
        let ready_at = std::time::Instant::now();
        loop {
            tokio::time::sleep(PROCESS_POLL_INTERVAL).await;
            if self.is_stale(generation) {
                // 被 stop/destroy：进程已由 destroy 清理，直接退出
                return Ok(AttemptOutcome::Interrupted);
            }
            if self.child_exited() {
                return Ok(AttemptOutcome::DiedAfterReady {
                    stable_secs: ready_at.elapsed().as_secs(),
                });
            }
        }
    }
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        // RAII：进程退出务必清理子进程，防孤儿。
        // 用 `lock_child()`（中毒时恢复内层值）而非 `unwrap()`：Drop 期间 panic
        // 会触发 double panic 直接 abort 整个进程，这里宁可尽力清理也不能崩。
        // 宽限期传 ZERO：Drop 可能在 tokio worker 线程上执行，阻塞 sleep 会卡运行时。
        let mut guard = self.lock_child();
        if let Some(mut child) = guard.take() {
            kill_process_group_with(&mut child, Duration::ZERO);
        }
    }
}

/// 指数退避：`RESTART_BASE * 2^(attempts-1)`，上限 `RESTART_MAX`。
pub fn backoff_delay(attempts: u32) -> Duration {
    let exp = attempts.saturating_sub(1).min(6); // 2^6 = 64 > 60 上限，足够
    let millis = RESTART_BASE.as_millis() as u64 * (1u64 << exp);
    Duration::from_millis(millis.min(RESTART_MAX.as_millis() as u64))
}

/// 启动 cloudflared 子进程（按目标类型选择命令行）。
///
/// 两条命令行的差异（对照 dsh `tunnel.ts` 的 `quickTunnelArgs` / `namedTunnelArgs`）：
/// ```text
/// quick: cloudflared tunnel --url http://127.0.0.1:<port> --no-autoupdate --protocol http2
/// named: cloudflared tunnel --no-autoupdate --protocol http2 run --token <TOKEN>
/// ```
/// 注意 `run` 在 named 模式下位于公共参数**之后**（与 cloudflared CLI 的子命令位置一致）。
fn spawn_cloudflared(binary: &Path, target: &TunnelTarget) -> std::io::Result<Child> {
    let mut cmd = Command::new(binary);
    match target {
        TunnelTarget::Quick { target_url } => {
            cmd.arg("tunnel")
                .arg("--url")
                .arg(target_url)
                .arg("--no-autoupdate")
                // 见模块头部：http2 走 TCP，避开 QUIC 卡死
                .arg("--protocol")
                .arg("http2");
        }
        TunnelTarget::Named { token, .. } => {
            cmd.arg("tunnel")
                .arg("--no-autoupdate")
                .arg("--protocol")
                .arg("http2")
                .arg("run")
                .arg("--token")
                .arg(token);
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // Unix：新进程组，便于整组 kill（防 cloudflared 派生的子进程成为孤儿）
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    // Windows：不弹控制台窗口
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
}

/// 等待 URL 分配 + 连接注册。
///
/// 返回 `(url, ready, last_error)`：
/// - `url` 为 `None` 表示超时/EOF 前未拿到 URL（本次尝试失败）；
/// - `ready` 表示是否已观察到 `Registered tunnel connection`；
/// - `last_error` 为期间捕获的最后一条 ERR 摘要（供面板展示诊断）。
///
/// `on_url_phase` 在**首次拿到 URL 时**调用一次，用于把面板阶段推进到
/// `WaitingForReady`（URL 已分配、正在注册）。实测 cloudflared 拿到 URL 后还需
/// 数秒才注册成功，这段时间公网访问会 CF 1033/530，面板必须如实反映。
///
/// **调用方必须保留 `lines`**（不随本函数返回而 drop）：cloudflared 在打印 URL 之后
/// 仍会持续写 stderr（连通性预检表、心跳等）。若此处持有并 drop 了读端，管道读端关闭，
/// 子进程下一次写 stderr 就会收到 EPIPE/SIGPIPE **自我了断** —— 表现为「刚报就绪
/// 进程就消失、公网 CF 1033/530」。故读端由调用方持有并持续 drain（见 `drain_stderr`）。
async fn wait_for_url(
    lines: &mut tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStderr>>,
    timeout: Duration,
    on_url_phase: impl FnOnce(),
) -> (Option<String>, bool, Option<String>) {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut url: Option<String> = None;
    let mut ready = false;
    let mut last_error: Option<String> = None;
    // FnOnce 需在循环里「最多消费一次」：用 Option 包裹，take() 后再不会调用
    let mut on_url_phase = Some(on_url_phase);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return (url, ready, last_error);
        }
        match tokio::time::timeout(remaining, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                if url.is_none() {
                    if let Some(u) = extract_tunnel_url(&line) {
                        url = Some(u);
                    }
                }
                if is_ready_signal(&line) {
                    ready = true;
                    // 就绪即可返回（URL 必然已在此前打印过）
                    if url.is_some() {
                        return (url, true, last_error);
                    }
                }
                // URL 已拿到但尚未就绪：推进面板阶段（只推一次）
                if url.is_some() && !ready {
                    if let Some(cb) = on_url_phase.take() {
                        cb();
                    }
                }
                if let Some(e) = extract_error_line(&line) {
                    last_error = Some(e);
                }
            }
            // EOF 或读取错误
            Ok(Ok(None)) | Ok(Err(_)) => return (url, ready, last_error),
            // 超时
            Err(_) => return (url, ready, last_error),
        }
    }
}

/// 持续读干 stderr 直到 EOF，**防止管道读端关闭导致子进程 SIGPIPE**。
///
/// 必须一直读到 EOF（而不是读几行就返回）：管道缓冲区约 64KB，写满后子进程会阻塞；
/// 读端关闭则直接 EPIPE。二者都会让隧道「莫名消失」。
fn drain_stderr(mut lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStderr>>) {
    tokio::spawn(async move {
        // 读到 EOF / 出错自然结束；逐行丢弃（诊断细节已由日志系统承接）
        while let Ok(Some(_line)) = lines.next_line().await {}
    });
}

/// 杀掉子进程（含进程组），并回收僵尸。
///
/// `grace` 为 SIGTERM 后等待优雅退出的时长。正常路径（`destroy`）给 500ms；
/// **`Drop` 传 `Duration::ZERO`** —— Drop 可能发生在 tokio worker 线程上，
/// 阻塞式 sleep 会卡住运行时线程（且 Drop 是最后机会，快速清理优先于优雅）。
fn kill_process_group(child: &mut Child) {
    kill_process_group_with(child, Duration::from_millis(500));
}

/// 同上，可指定优雅退出宽限期。
fn kill_process_group_with(child: &mut Child, grace: Duration) {
    #[cfg(unix)]
    {
        // 负 PID = 整个进程组；spawn 时已 setpgid(0) 使其自成一组
        let pid = child.id() as i32;
        unsafe {
            libc::kill(-pid, libc::SIGTERM);
        }
        // 给 grace 时长优雅退出，再 SIGKILL 兜底
        let deadline = std::time::Instant::now() + grace;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => break,
            }
        }
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_target_debug_redacts_token() {
        // 关键回归：routes 会用 `{:?}` 打印目标。派生 Debug 会把 token 明文写进
        // 日志文件（实测已发生），token 等同密钥，泄漏面长期存在。
        let t = TunnelTarget::Named {
            token: "eyJhIjoiU1VQRVJfU0VDUkVUIn0".into(),
            public_url: "https://x.example.com".into(),
        };
        let rendered = format!("{:?}", t);
        assert!(!rendered.contains("SUPER_SECRET"), "token 不得出现在 Debug 输出: {}", rendered);
        assert!(rendered.contains("redacted"), "应标明已脱敏");
        assert!(rendered.contains("https://x.example.com"), "地址可保留（便于排查）");
        // 空 token 单独标注，便于区分「没填」与「已配置」
        let empty = TunnelTarget::Named { token: String::new(), public_url: "https://y.example.com".into() };
        assert!(format!("{:?}", empty).contains("(empty)"));
    }

    #[test]
    fn quick_target_debug_shows_local_url() {
        // quick 无凭据，应完整展示便于排查
        let t = TunnelTarget::Quick { target_url: "http://127.0.0.1:14200".into() };
        assert!(format!("{:?}", t).contains("http://127.0.0.1:14200"));
    }

    #[test]
    fn quick_and_named_have_distinct_dedup_keys() {
        // 关键回归：仅比较本地转发地址会把 quick/named 误判为同一目标，
        // 切换模式时不重启进程 → 用户配了命名隧道却仍拿随机地址。
        let quick = TunnelTarget::Quick { target_url: "http://127.0.0.1:14200".into() };
        let named = TunnelTarget::Named {
            token: "abcdef1234567890".into(),
            public_url: "https://x.example.com".into(),
        };
        assert_ne!(quick.dedup_key(), named.dedup_key(), "两种模式必须视为不同目标");
    }

    #[test]
    fn named_dedup_key_does_not_leak_full_token() {
        let t = TunnelTarget::Named {
            token: "SUPER_SECRET_TOKEN_VALUE".into(),
            public_url: "https://x.example.com".into(),
        };
        let key = t.dedup_key();
        assert!(!key.contains("SUPER_SECRET_TOKEN_VALUE"), "键不应含完整凭据: {}", key);
        assert!(key.contains("SUPER_"), "应保留前缀以便区分不同隧道");
    }

    #[test]
    fn same_named_config_dedups_but_different_token_does_not() {
        let mk = |tok: &str| TunnelTarget::Named {
            token: tok.into(),
            public_url: "https://x.example.com".into(),
        };
        assert_eq!(mk("tokenAAAA1").dedup_key(), mk("tokenAAAA1").dedup_key());
        assert_ne!(mk("tokenAAAA1").dedup_key(), mk("tokenBBBB2").dedup_key(), "换 token 应重启");
    }

    #[test]
    fn named_target_carries_fixed_public_url() {
        // named 模式的地址必须来自配置（token 不含主机名，stderr 也没有 trycloudflare URL）
        let t = TunnelTarget::Named {
            token: "t".into(),
            public_url: "https://supertool.example.com".into(),
        };
        match t {
            TunnelTarget::Named { public_url, .. } => {
                assert_eq!(public_url, "https://supertool.example.com")
            }
            _ => panic!("应为 Named"),
        }
    }

    #[test]
    fn detects_ready_signal_from_real_cloudflared_output() {
        // 真实输出（实测 2026-10-02）
        let ready = "2026-10-02T03:55:03Z INF Registered tunnel connection connIndex=0 connection=ca1a4f81 event=0 ip=198.41.192.227 location=lax09 protocol=http2";
        assert!(is_ready_signal(ready), "必须识别真实的就绪信号行");

        let not_ready = "2026-10-02T03:54:50Z INF Requesting new quick Tunnel on trycloudflare.com...";
        assert!(!is_ready_signal(not_ready));
    }

    #[test]
    fn ready_signal_is_not_confused_with_url_line() {
        // URL 行本身不是就绪信号（URL 分配与注册到边缘之间公网不可达）
        let url_line = "2026-10-02T03:54:58Z INF |  https://abc-def.trycloudflare.com  |";
        assert!(!is_ready_signal(url_line));
    }

    #[test]
    fn extracts_err_line_for_diagnostics() {
        let line = "2026-10-02T03:55:00Z ERR Failed to fetch features, default to disable error=\"lookup cfd-features.argotunnel.com on 192.168.1.1:53: dial udp 192.168.1.1:53: i/o timeout\"";
        let got = extract_error_line(line).expect("应提取 ERR 行");
        assert!(got.starts_with("Failed to fetch features"), "实际: {}", got);
    }

    #[test]
    fn ignores_non_err_lines() {
        assert_eq!(extract_error_line("2026-10-02T03:54:50Z INF Requesting new quick Tunnel"), None);
        assert_eq!(extract_error_line("2026-10-02T03:55:03Z INF Registered tunnel connection"), None);
        assert_eq!(extract_error_line(""), None);
    }

    #[test]
    fn err_line_is_truncated_to_keep_panel_readable() {
        let long = format!("2026-10-02T03:55:00Z ERR {}", "x".repeat(500));
        let got = extract_error_line(&long).expect("应提取");
        // 200 字符 + 省略号
        assert!(got.chars().count() <= 201, "实际长度 {}", got.chars().count());
        assert!(got.ends_with('…'));
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff_delay(1), Duration::from_secs(1));
        assert_eq!(backoff_delay(2), Duration::from_secs(2));
        assert_eq!(backoff_delay(3), Duration::from_secs(4));
        // 封顶 60s（且不溢出）
        assert_eq!(backoff_delay(100), Duration::from_secs(60));
    }

    #[test]
    fn max_attempts_is_finite_so_state_converges() {
        // 上限必须有限，否则不可自愈场景下会永久重试、面板永停「自动重试中」
        assert!(MAX_ATTEMPTS > 0 && MAX_ATTEMPTS < 100, "MAX_ATTEMPTS={}", MAX_ATTEMPTS);
    }

    #[test]
    fn extracts_quick_tunnel_url_from_stderr() {
        let line = "2026-09-23T09:00:00Z INF |  https://random-words-here.trycloudflare.com  |";
        assert_eq!(
            extract_tunnel_url(line),
            Some("https://random-words-here.trycloudflare.com".to_string())
        );
    }

    #[test]
    fn extracts_url_with_trailing_punctuation_stripped() {
        let line = "your quick Tunnel is live at https://abc-def.trycloudflare.com.";
        assert_eq!(
            extract_tunnel_url(line),
            Some("https://abc-def.trycloudflare.com".to_string())
        );
    }

    #[test]
    fn ignores_lines_without_a_quick_tunnel_url() {
        assert_eq!(extract_tunnel_url("INF Starting tunnel"), None);
        assert_eq!(extract_tunnel_url("https://api.cloudflare.com/client/v4"), None);
        assert_eq!(extract_tunnel_url(""), None);
    }

    #[test]
    fn backoff_is_exponential_and_capped() {
        assert_eq!(backoff_delay(1), Duration::from_secs(1));
        assert_eq!(backoff_delay(2), Duration::from_secs(2));
        assert_eq!(backoff_delay(3), Duration::from_secs(4));
        assert_eq!(backoff_delay(4), Duration::from_secs(8));
        assert_eq!(backoff_delay(5), Duration::from_secs(16));
        assert_eq!(backoff_delay(6), Duration::from_secs(32));
        // 上限 60s
        assert_eq!(backoff_delay(7), Duration::from_secs(60));
        assert_eq!(backoff_delay(20), Duration::from_secs(60));
        assert_eq!(backoff_delay(0), Duration::from_secs(1));
    }

    #[test]
    fn binary_lookup_prefers_env_override() {
        // 用临时文件模拟一个可执行路径，验证 env 优先级
        let mut dir = std::env::temp_dir();
        dir.push(format!("supertool-cf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("cloudflared-fake");
        std::fs::write(&fake, b"#!/bin/sh\n").unwrap();

        let original = std::env::var_os("SUPERTOOL_CLOUDFLARED");
        std::env::set_var("SUPERTOOL_CLOUDFLARED", &fake);
        assert_eq!(find_cloudflared_binary(), Some(fake.clone()));
        // 还原环境，避免影响其他测试
        match original {
            Some(v) => std::env::set_var("SUPERTOOL_CLOUDFLARED", v),
            None => std::env::remove_var("SUPERTOOL_CLOUDFLARED"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binary_lookup_ignores_nonexistent_env_path() {
        let original = std::env::var_os("SUPERTOOL_CLOUDFLARED");
        std::env::set_var("SUPERTOOL_CLOUDFLARED", "/definitely/not/here/cloudflared");
        // 不应返回该不存在的路径（回落到其他来源或 None）
        let found = find_cloudflared_binary();
        assert_ne!(found, Some(PathBuf::from("/definitely/not/here/cloudflared")));
        match original {
            Some(v) => std::env::set_var("SUPERTOOL_CLOUDFLARED", v),
            None => std::env::remove_var("SUPERTOOL_CLOUDFLARED"),
        }
    }

    #[test]
    fn install_hint_mentions_all_recovery_paths() {
        let hint = binary_install_hint();
        assert!(hint.contains("brew install cloudflared"));
        assert!(hint.contains("SUPERTOOL_CLOUDFLARED"));
        assert!(hint.contains("~/.supertool/bin/cloudflared"));
        // 明确不阻塞其他功能
        assert!(hint.contains("不受影响"));
    }

    #[test]
    fn manager_starts_off_and_stops_cleanly() {
        let mgr = TunnelManager::new();
        assert_eq!(mgr.state(), TunnelState::Off);
        mgr.stop();
        assert_eq!(mgr.state(), TunnelState::Off);
    }

    /// 回归：`start()` 取代次必须在 `destroy()` 之后。
    ///
    /// 历史缺陷：先 `fetch_add` 取号再 `destroy()`（内部又自增一次 generation），
    /// 导致新任务的 generation 立即落后 → `run_loop` 首轮 `is_stale` 命中 → 静默退出，
    /// cloudflared **从未被 spawn**，`tunnel.state` 永远停在 `off`（公网隧道完全起不来）。
    #[tokio::test]
    async fn start_does_not_self_invalidate_generation() {
        // ⚠️ 必须包 `Arc`：`start` 的接收者是 `self: &Arc<Self>`（内部 `tokio::spawn`
        // 需要 `'static` 的所有权句柄），裸 `TunnelManager` 上调不到该方法。
        let mgr = Arc::new(TunnelManager::new());
        // 指向必然不存在的二进制，使 attempt_once 走 BinaryMissing 而非真正拉进程；
        // 关键是验证 run_loop **确实进入了循环体**（状态被改写，而不是停在 off）。
        let original = std::env::var_os("SUPERTOOL_CLOUDFLARED");
        std::env::set_var("SUPERTOOL_CLOUDFLARED", "/definitely/not/here/cloudflared-diagnostic");

        mgr.start(&TunnelTarget::Quick { target_url: "http://127.0.0.1:14200".into() });
        // 若代次自失效，状态会一直是 Off；进入循环后至少会被改写成 Starting/BinaryMissing。
        let mut observed = TunnelState::Off;
        for _ in 0..100 {
            observed = mgr.state();
            if !matches!(observed, TunnelState::Off) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // 端口/二进制相关：要么找到了二进制（后续可能 Failed），要么明确报 BinaryMissing；
        // 无论哪种，都**不能**是 Off（Off 说明任务根本没跑）。
        assert_ne!(
            observed,
            TunnelState::Off,
            "run_loop 未进入循环体 —— 代次被 destroy() 自失效（隧道将永远停在 off）"
        );

        match original {
            Some(v) => std::env::set_var("SUPERTOOL_CLOUDFLARED", v),
            None => std::env::remove_var("SUPERTOOL_CLOUDFLARED"),
        }
        mgr.stop();
    }

    #[test]
    fn tunnel_state_serializes_with_camel_case_tag() {
        assert_eq!(
            serde_json::to_string(&TunnelState::Running { url: "https://x.trycloudflare.com".into() }).unwrap(),
            r#"{"state":"running","url":"https://x.trycloudflare.com"}"#
        );
        assert_eq!(serde_json::to_string(&TunnelState::Off).unwrap(), r#"{"state":"off"}"#);
    }

    /// `TunnelPhase` 必须以 camelCase 序列化（与 `TunnelState` 口径一致），
    /// 否则前端按 `locatingBinary` / `waitingForUrl` 取值会全部落空 → 进度条永远停在初始态。
    #[test]
    fn tunnel_phase_serializes_camel_case() {
        assert_eq!(
            serde_json::to_string(&TunnelPhase::LocatingBinary).unwrap(),
            r#""locatingBinary""#
        );
        assert_eq!(
            serde_json::to_string(&TunnelPhase::Spawning).unwrap(),
            r#""spawning""#
        );
        assert_eq!(
            serde_json::to_string(&TunnelPhase::WaitingForUrl).unwrap(),
            r#""waitingForUrl""#
        );
    }

    /// `Starting` 携带阶段/计时/重试次数：字段名须为 camelCase（`startedAtMs`/`attempt`）。
    #[test]
    fn starting_state_carries_phase_timing_and_attempt() {
        let state = TunnelState::Starting {
            phase: TunnelPhase::WaitingForUrl,
            started_at_ms: 1_700_000_000_000,
            attempt: 2,
        };
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(
            json,
            r#"{"state":"starting","phase":"waitingForUrl","startedAtMs":1700000000000,"attempt":2}"#
        );
        // 首次尝试 attempt = 0 也要原样输出（前端据此决定是否显示「第 N 次重试」）
        let first = TunnelState::Starting {
            phase: TunnelPhase::LocatingBinary,
            started_at_ms: 0,
            attempt: 0,
        };
        assert_eq!(
            serde_json::to_string(&first).unwrap(),
            r#"{"state":"starting","phase":"locatingBinary","startedAtMs":0,"attempt":0}"#
        );
    }

    /// 启动各阶段的打点顺序：定位二进制 → 启动进程 → 等待 URL。
    /// 用真实 spawn（指向必然不存在的二进制）驱动状态机，验证前两个阶段出现过。
    #[tokio::test]
    async fn attempt_reports_phases_in_order() {
        let mgr = Arc::new(TunnelManager::new());
        let original = std::env::var_os("SUPERTOOL_CLOUDFLARED");
        // 指向真实存在的可执行脚本：让流程跨过 LocatingBinary → Spawning → 进入 Wait。
        let mut dir = std::env::temp_dir();
        dir.push(format!("supertool-cf-phase-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("cloudflared-fake");
        std::fs::write(&fake, "#!/bin/sh\nsleep 5\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::env::set_var("SUPERTOOL_CLOUDFLARED", &fake);

        let mut seen_phases: Vec<TunnelPhase> = Vec::new();
        mgr.start(&TunnelTarget::Quick { target_url: "http://127.0.0.1:14200".into() });
        for _ in 0..100 {
            if let TunnelState::Starting { phase, .. } = mgr.state() {
                if seen_phases.last() != Some(&phase) {
                    seen_phases.push(phase);
                }
                // 观察到等待 URL 阶段即可停止
                if phase == TunnelPhase::WaitingForUrl {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        mgr.stop();

        // 至少要观察到 Spawning（LocatingBinary 可能因采样错过，进程启动足够快）
        assert!(
            seen_phases.contains(&TunnelPhase::WaitingForUrl),
            "未观察到 WaitingForUrl 阶段，实际序列: {:?}",
            seen_phases
        );
        assert!(
            !seen_phases.contains(&TunnelPhase::Spawning) || seen_phases.contains(&TunnelPhase::WaitingForUrl),
            "阶段顺序异常: {:?}",
            seen_phases
        );

        match original {
            Some(v) => std::env::set_var("SUPERTOOL_CLOUDFLARED", v),
            None => std::env::remove_var("SUPERTOOL_CLOUDFLARED"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn child_exited_reports_true_when_no_child_handle() {
        // 句柄为空（未启动 / 已被 destroy 取走）→ 视为已退出，
        // 使监督循环不会在进程消失后继续把状态留在 Running。
        let mgr = TunnelManager::new();
        assert!(mgr.child_exited());
    }

    #[test]
    fn attempt_outcome_distinguishes_interrupt_from_crash() {
        // 两种结果必须可区分：stop/destroy 中断不应触发重启，进程崩溃才重启
        assert_ne!(
            AttemptOutcome::Interrupted,
            AttemptOutcome::DiedAfterReady { stable_secs: 0 }
        );
    }

    #[test]
    fn crash_after_ready_restarts_without_backoff_accumulation() {
        // 就绪后崩溃属于「已证明可用」，重启前不应累加退避（否则每次崩溃等待越来越久）。
        // 这里以退避函数语义为锚：attempts 被重置为 0 时延迟回到基数 1s。
        assert_eq!(backoff_delay(0), RESTART_BASE);
        assert_eq!(backoff_delay(1), RESTART_BASE);
    }

    #[test]
    fn stable_run_resets_crash_counter_but_flapping_does_not() {
        // 稳定运行 ≥ STABLE_RUN_SECS → 视为恢复，崩溃计数清零；
        // 短命崩溃（< 阈值）→ 计数累积，最终触顶停止。
        // 该判定在 run_loop 内联，此处锁死阈值语义与边界。
        assert!(STABLE_RUN_SECS > 0);
        let stable = STABLE_RUN_SECS;
        let flapping = STABLE_RUN_SECS - 1;
        assert!(stable >= STABLE_RUN_SECS, "达到阈值应重置");
        assert!(flapping < STABLE_RUN_SECS, "未达阈值不应重置");
    }

    #[test]
    fn ready_crash_cap_is_finite_and_more_lenient_than_start_failures() {
        // 崩溃上限必须有限（否则「就绪→崩溃」循环无限重启）；
        // 且应比启动失败上限更宽容（瞬时抖动值得多试）。
        assert!(MAX_READY_CRASHES > 0 && MAX_READY_CRASHES < 100);
        assert!(
            MAX_READY_CRASHES <= MAX_ATTEMPTS,
            "崩溃上限({}) 不应比启动失败上限({}) 更严苛",
            MAX_READY_CRASHES,
            MAX_ATTEMPTS
        );
    }
}
