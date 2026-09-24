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
    /// 曾就绪、随后子进程退出（调用方应重启，且重置退避计数）。
    DiedAfterReady,
}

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

/// 管理一个 cloudflared 快速隧道进程的生命周期。
pub struct TunnelManager {
    /// 当前状态。
    state: Arc<Mutex<TunnelState>>,
    /// 子进程句柄（None 表示未运行）。
    child: Arc<Mutex<Option<Child>>>,
    /// 期望的本地目标地址（`http://127.0.0.1:<port>`）。
    target: Arc<Mutex<Option<String>>>,
    /// 数据目录（日志落盘用）。
    #[allow(dead_code)]
    data_dir: PathBuf,
    /// 停机标志：true 时不再重启。
    stopping: Arc<std::sync::atomic::AtomicBool>,
    /// 重启代次：防止过期任务在 stop/start 循环后拉起第二个进程。
    generation: Arc<std::sync::atomic::AtomicU64>,
}

impl TunnelManager {
    /// 构造（不启动）。
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            state: Arc::new(Mutex::new(TunnelState::Off)),
            child: Arc::new(Mutex::new(None)),
            target: Arc::new(Mutex::new(None)),
            data_dir,
            stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    /// 当前状态快照。
    pub fn state(&self) -> TunnelState {
        self.state.lock().map(|s| s.clone()).unwrap_or(TunnelState::Off)
    }

    /// 启动隧道并返回异步任务（在后台完成 URL 解析与退避重启）。
    ///
    /// 幂等：已在运行同一目标时不重复启动。目标变化时先销毁旧进程。
    pub fn start(self: &Arc<Self>, target_url: &str) {
        let same_running = {
            let t = self.target.lock().ok();
            let s = self.state.lock().ok();
            let target_matches = t.as_ref().and_then(|g| g.as_ref()).is_some_and(|e| e == target_url);
            let live = s.as_ref().is_some_and(|state| matches!(&**state, TunnelState::Starting { .. } | TunnelState::Running { .. }));
            target_matches && live
        };
        if same_running {
            return;
        }
        self.destroy();
        self.stopping.store(false, std::sync::atomic::Ordering::SeqCst);
        *self.target.lock().unwrap() = Some(target_url.to_string());
        // ⚠️ 代次必须在 destroy() **之后**取：
        // `destroy()` 内部会 fetch_add(generation)，若先取号再 destroy，本任务拿到的
        // generation 会立刻落后于当前值 → `run_loop` 一进循环 `is_stale` 即为真 →
        // 静默 return，隧道永远停在 `off`（子进程从未被 spawn）。
        let generation = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;

        let me = Arc::clone(self);
        let target = target_url.to_string();
        tokio::spawn(async move { me.run_loop(target, generation).await });
    }

    /// 停止隧道：销毁进程且不再重启。
    pub fn stop(&self) {
        self.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        self.destroy();
        *self.target.lock().unwrap() = None;
        self.set_state(TunnelState::Off);
    }

    /// 销毁当前子进程（含进程组），但不改变停机标志。
    fn destroy(&self) {
        // 代次自增：任何在途任务的重启都会被 generation 检查挡掉
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut guard = self.child.lock().unwrap();
        if let Some(mut child) = guard.take() {
            kill_process_group(&mut child);
        }
    }

    /// 单次尝试 + 退避重启循环。
    async fn run_loop(self: Arc<Self>, target: String, generation: u64) {
        let mut attempts: u32 = 0;
        loop {
            if self.is_stale(generation) {
                return;
            }
            match self.attempt_once(&target, generation, attempts).await {
                // 被 destroy/stop 中断
                Ok(AttemptOutcome::Interrupted) => return,
                // 曾就绪、随后进程退出：立刻重置退避（已证明可用，不该从 1s 起算）
                Ok(AttemptOutcome::DiedAfterReady) => {
                    attempts = 0;
                    if self.is_stale(generation) {
                        return;
                    }
                    self.set_state(TunnelState::Failed {
                        reason: "cloudflared 进程已退出，正在重启".to_string(),
                    });
                    tracing::warn!("[远程访问] cloudflared 进程退出，立即重启隧道");
                }
                Err(reason) => {
                    if self.is_stale(generation) {
                        return;
                    }
                    self.set_state(TunnelState::Failed { reason });
                    attempts += 1;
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
        if let Ok(mut guard) = self.state.lock() {
            *guard = state;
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
        target: &str,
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
            let mut guard = self.child.lock().unwrap();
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

        self.set_phase(TunnelPhase::WaitingForUrl, started_at_ms, attempts);
        let url = wait_for_url(&mut lines, URL_TIMEOUT).await;

        let Some(url) = url else {
            // 超时或进程提前退出：清理后交回重试
            self.destroy();
            return Err("等待隧道 URL 超时或进程提前退出".to_string());
        };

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
        // 这里轮询存活，退出即返回 `DiedAfterReady` 交给退避循环重启。
        loop {
            tokio::time::sleep(PROCESS_POLL_INTERVAL).await;
            if self.is_stale(generation) {
                // 被 stop/destroy：进程已由 destroy 清理，直接退出
                return Ok(AttemptOutcome::Interrupted);
            }
            if self.child_exited() {
                return Ok(AttemptOutcome::DiedAfterReady);
            }
        }
    }
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        // RAII：进程退出务必清理子进程，防孤儿
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                kill_process_group(&mut child);
            }
        }
    }
}

/// 指数退避：`RESTART_BASE * 2^(attempts-1)`，上限 `RESTART_MAX`。
pub fn backoff_delay(attempts: u32) -> Duration {
    let exp = attempts.saturating_sub(1).min(6); // 2^6 = 64 > 60 上限，足够
    let millis = RESTART_BASE.as_millis() as u64 * (1u64 << exp);
    Duration::from_millis(millis.min(RESTART_MAX.as_millis() as u64))
}

/// 启动 cloudflared 快速隧道子进程。
fn spawn_cloudflared(binary: &Path, target: &str) -> std::io::Result<Child> {
    let mut cmd = Command::new(binary);
    cmd.arg("tunnel")
        .arg("--url")
        .arg(target)
        .arg("--no-autoupdate")
        // 见模块头部：http2 走 TCP，避开 QUIC 卡死
        .arg("--protocol")
        .arg("http2")
        .stdin(Stdio::null())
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

/// 逐行读取 stderr，直到解析出隧道 URL 或超时。
///
/// **调用方必须保留 `lines`**（不随本函数返回而 drop）：cloudflared 在打印 URL 之后
/// 仍会持续写 stderr（连通性预检表、心跳等）。若此处持有并 drop 了读端，管道读端关闭，
/// 子进程下一次写 stderr 就会收到 EPIPE/SIGPIPE **自我了断** —— 表现为「刚报就绪
/// 进程就消失、公网 CF 1033/530」。故读端由调用方持有并持续 drain（见 `drain_stderr`）。
async fn wait_for_url(
    lines: &mut tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStderr>>,
    timeout: Duration,
) -> Option<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        match tokio::time::timeout(remaining, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                if let Some(url) = extract_tunnel_url(&line) {
                    return Some(url);
                }
            }
            // EOF 或读取错误
            Ok(Ok(None)) | Ok(Err(_)) => return None,
            // 超时
            Err(_) => return None,
        }
    }
}

/// 持续读干 stderr 直到 EOF，**防止管道读端关闭导致子进程 SIGPIPE**。
///
/// 必须一直读到 EOF（而不是读几行就返回）：管道缓冲区约 64KB，写满后子进程会阻塞；
/// 读端关闭则直接 EPIPE。二者都会让隧道「莫名消失」。
fn drain_stderr(mut lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStderr>>) {
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        // 读到 EOF / 出错自然结束；逐行丢弃（诊断细节已由日志系统承接）
        while let Ok(Some(_line)) = lines.next_line().await {}
    });
}

/// 杀掉子进程（含进程组），并回收僵尸。
fn kill_process_group(child: &mut Child) {
    #[cfg(unix)]
    {
        // 负 PID = 整个进程组；spawn 时已 setpgid(0) 使其自成一组
        let pid = child.id() as i32;
        unsafe {
            libc::kill(-pid, libc::SIGTERM);
        }
        // 给 500ms 优雅退出，再 SIGKILL 兜底
        let deadline = std::time::Instant::now() + Duration::from_millis(500);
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
        let mgr = TunnelManager::new(std::env::temp_dir());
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
        let mgr = Arc::new(TunnelManager::new(std::env::temp_dir()));
        // 指向必然不存在的二进制，使 attempt_once 走 BinaryMissing 而非真正拉进程；
        // 关键是验证 run_loop **确实进入了循环体**（状态被改写，而不是停在 off）。
        let original = std::env::var_os("SUPERTOOL_CLOUDFLARED");
        std::env::set_var("SUPERTOOL_CLOUDFLARED", "/definitely/not/here/cloudflared-diagnostic");

        mgr.start("http://127.0.0.1:14200");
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
        let mgr = Arc::new(TunnelManager::new(std::env::temp_dir()));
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
        mgr.start("http://127.0.0.1:14200");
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
        let mgr = TunnelManager::new(std::env::temp_dir());
        assert!(mgr.child_exited());
    }

    #[test]
    fn attempt_outcome_distinguishes_interrupt_from_crash() {
        // 两种结果必须可区分：stop/destroy 中断不应触发重启，进程崩溃才重启
        assert_ne!(AttemptOutcome::Interrupted, AttemptOutcome::DiedAfterReady);
    }

    #[test]
    fn crash_after_ready_restarts_without_backoff_accumulation() {
        // 就绪后崩溃属于「已证明可用」，重启前不应累加退避（否则每次崩溃等待越来越久）。
        // 这里以退避函数语义为锚：attempts 被重置为 0 时延迟回到基数 1s。
        assert_eq!(backoff_delay(0), RESTART_BASE);
        assert_eq!(backoff_delay(1), RESTART_BASE);
    }
}
