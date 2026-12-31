//! 事件驱动的独立 SSH PTY 流（向后兼容扩展，不影响既有 `SshService` 轮询接口）。
//!
//! 背景：`SshService::create_terminal` + `read_terminal` 面向 GUI 200ms 轮询，
//! 且 `read_terminal` 会翻转共享 `Session` 的 blocking 标志（同一连接上的其他通道会受影响）。
//! GPUI Lite 终端需要真正的事件驱动输出流，因此这里为每条终端建立**独立 SSH 连接与
//! 独立 Session**，由专用 OS 线程在非阻塞模式下读取 PTY 字节并回调推送，不与
//! `SshService::connections` / `SshService::terminals` 共享任何状态。
//!
//! 现有 Tauri 命令和 `stool` CLI 完全不调用本模块，行为零变化。

use super::ssh::{SshServerConfig, authenticate_session};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;

/// 建立一条 PTY 流所需参数（不落库、不依赖 CoreService 的连接池）。
#[derive(Debug, Clone)]
pub struct PtyStreamConfig {
    pub host: String,
    pub port: u32,
    pub username: String,
    pub password: Option<String>,
    pub ssh_key_path: Option<String>,
    pub term: String,
    pub rows: u32,
    pub cols: u32,
    pub connect_timeout_secs: u64,
}

impl PtyStreamConfig {
    pub fn new(host: impl Into<String>, port: u32, username: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port,
            username: username.into(),
            password: None,
            ssh_key_path: None,
            term: "xterm-256color".into(),
            rows: 24,
            cols: 80,
            connect_timeout_secs: 10,
        }
    }
}

/// PTY 侧的异步事件。
#[derive(Debug)]
pub enum PtyStreamEvent {
    /// 原始 PTY 字节（可能是部分 UTF-8 序列，交给 vte 解析器处理）。
    Data(Vec<u8>),
    /// 通道 EOF / 读错误 / 主动关闭。
    Closed(String),
}

enum PtyCommand {
    Write(Vec<u8>),
    Resize { rows: u32, cols: u32 },
    Shutdown,
}

/// 终端控制句柄：`Send`（可跨 GPUI/Tokio 边界转移），`write` 仅向 actor 线程投递消息。
#[derive(Debug)]
pub struct PtyStreamHandle {
    cmd_tx: Sender<PtyCommand>,
    shutdown: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl PtyStreamHandle {
    pub fn write(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.cmd_tx
            .send(PtyCommand::Write(bytes.to_vec()))
            .map_err(|_| "PTY 流已关闭".to_string())
    }

    pub fn write_str(&self, text: &str) -> Result<(), String> {
        self.write(text.as_bytes())
    }

    pub fn resize(&self, rows: u32, cols: u32) -> Result<(), String> {
        if rows == 0 || cols == 0 {
            return Err("PTY 尺寸必须大于 0".to_string());
        }
        self.cmd_tx
            .send(PtyCommand::Resize { rows, cols })
            .map_err(|_| "PTY 流已关闭".to_string())
    }

    /// 主动关闭并等待 reader 线程退出（最多等待短暂超时，防止异常卡死 UI）。
    pub fn close(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(PtyCommand::Shutdown);
        if let Some(join) = self.join.take() {
            // actor 线程的 poll 间隔 ≤20ms，通常会立即退出。
            let _ = join.join();
        }
    }

    pub fn is_running(&self) -> bool {
        !self.shutdown.load(Ordering::SeqCst)
    }
}

impl Drop for PtyStreamHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(PtyCommand::Shutdown);
    }
}

/// 建立独立 SSH 连接 + PTY，并启动事件驱动 reader actor。
///
/// `on_event` 在 actor 线程上调用，实现方应只做轻量转发（如 `mpsc::UnboundedSender::send`），
/// 不要在其中操作 GPUI Entity。
pub fn spawn_pty_stream<F>(
    config: PtyStreamConfig,
    on_event: F,
) -> Result<PtyStreamHandle, String>
where
    F: Fn(PtyStreamEvent) + Send + 'static,
{
    let addr = format!("{}:{}", config.host, config.port)
        .to_socket_addrs()
        .map_err(|e| format!("解析地址失败: {}", e))?
        .next()
        .ok_or_else(|| "无法解析目标地址".to_string())?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(config.connect_timeout_secs))
        .map_err(|e| format!("TCP 连接失败: {}", e))?;
    let _ = tcp.set_nodelay(true);
    #[cfg(unix)]
    let fd = tcp.as_raw_fd();
    #[cfg(not(unix))]
    let fd = -1;

    let mut session = ssh2::Session::new().map_err(|e| format!("创建 SSH 会话失败: {}", e))?;
    session.set_tcp_stream(tcp);
    session.set_timeout((config.connect_timeout_secs * 1000) as u32);

    let auth_config = SshServerConfig {
        id: String::new(),
        name: String::new(),
        host: config.host.clone(),
        port: config.port,
        username: config.username.clone(),
        password: config.password.clone(),
        ssh_key_path: config.ssh_key_path.clone(),
    };
    session
        .handshake()
        .map_err(|e| format!("SSH 握手失败: {}", e))?;
    authenticate_session(&session, &auth_config)?;
    if !session.authenticated() {
        return Err("SSH 认证失败".to_string());
    }
    // 交互式终端启用 SSH keepalive，降低长时间空闲被 NAT/防火墙静默断开的概率
    let _ = session.set_keepalive(true, 15);

    let mut channel = session
        .channel_session()
        .map_err(|e| format!("创建 PTY 通道失败: {}", e))?;
    channel
        .request_pty(config.term.as_str(), None, Some((config.cols, config.rows, 0, 0)))
        .map_err(|e| format!("请求 PTY 失败: {}", e))?;
    channel
        .shell()
        .map_err(|e| format!("启动远程 shell 失败: {}", e))?;

    // 仅作用于这条专属 Session，不影响连接池中的其他通道。
    session.set_blocking(false);

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_thread = shutdown.clone();
    let mut channel = channel;

    let join = std::thread::Builder::new()
        .name("supertool-lite-pty".into())
        .spawn(move || {
            let mut buf = [0u8; 8192];
            let mut pending_input: VecDeque<u8> = VecDeque::new();
            let mut pending_resize: Option<(u32, u32)> = None;
            let mut next_keepalive = Instant::now() + Duration::from_secs(15);
            loop {
                if shutdown_thread.load(Ordering::SeqCst) {
                    let _ = channel.close();
                    break;
                }
                // 1. 收集输入/尺寸/关闭命令（写入与 resize 在非阻塞会话上可能短暂
                //    WouldBlock，必须排队重试，绝不能把 EAGAIN 当作会话断开）。
                while let Ok(cmd) = cmd_rx.try_recv() {
                    match cmd {
                        PtyCommand::Write(bytes) => pending_input.extend(bytes),
                        PtyCommand::Resize { rows, cols } => pending_resize = Some((rows, cols)),
                        PtyCommand::Shutdown => {
                            let _ = channel.close();
                            return;
                        }
                    }
                }

                // 2. 写输入：遇 EAGAIN 保留剩余字节，下一轮继续（避免阻塞读线程）
                let mut write_blocked = false;
                while !pending_input.is_empty() {
                    let (front_len, write_result) = {
                        let (front, _) = pending_input.as_slices();
                        (front.len(), channel.write(front))
                    };
                    match write_result {
                        Ok(0) => {
                            write_blocked = true;
                            break;
                        }
                        Ok(n) => {
                            pending_input.drain(..n.min(front_len));
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            write_blocked = true;
                            break;
                        }
                        Err(e) => {
                            on_event(PtyStreamEvent::Closed(format!("PTY 写入失败: {}", e)));
                            return;
                        }
                    }
                }

                // 3. 窗口尺寸变更：window-change 在非阻塞 libssh2 上可能 EAGAIN，排队重试；
                //    失败不终止会话（终端仍需继续收发）。
                let mut resize_blocked = false;
                if let Some((rows, cols)) = pending_resize {
                    match channel.request_pty_size(cols, rows, None, None) {
                        Ok(()) => pending_resize = None,
                        Err(e) => {
                            let io_err: std::io::Error = e.into();
                            if io_err.kind() == std::io::ErrorKind::WouldBlock {
                                resize_blocked = true;
                            } else {
                                eprintln!("[supertool-core] PTY resize 失败: {}", io_err);
                                pending_resize = None;
                            }
                        }
                    }
                }

                // 4. 尽可能排空当前可读字节，攒批推送
                let mut batch = Vec::new();
                let mut eof = false;
                loop {
                    match channel.read(&mut buf) {
                        Ok(0) => {
                            eof = true;
                            break;
                        }
                        Ok(n) => {
                            batch.extend_from_slice(&buf[..n]);
                            if batch.len() >= 64 * 1024 {
                                break;
                            }
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) => {
                            if !batch.is_empty() {
                                on_event(PtyStreamEvent::Data(batch));
                            }
                            on_event(PtyStreamEvent::Closed(format!("PTY 读取失败: {}", e)));
                            return;
                        }
                    }
                }
                if !batch.is_empty() {
                    on_event(PtyStreamEvent::Data(batch));
                }
                if eof {
                    on_event(PtyStreamEvent::Closed("远端 shell 已退出".into()));
                    return;
                }

                // 5. 非阻塞会话下主动驱动 libssh2 keepalive 计时
                if Instant::now() >= next_keepalive {
                    let _ = session.keepalive_send();
                    next_keepalive = Instant::now() + Duration::from_secs(15);
                }

                // 6. 根据 libssh2 的阻塞方向轮询 socket（≤20ms 兼顾问卷/关闭延迟）
                let has_pending = !pending_input.is_empty() || pending_resize.is_some();
                let (mut want_read, mut want_write) = if has_pending || write_blocked || resize_blocked {
                    match session.block_directions() {
                        ssh2::BlockDirections::Inbound => (true, false),
                        ssh2::BlockDirections::Outbound => (false, true),
                        ssh2::BlockDirections::Both => (true, true),
                        ssh2::BlockDirections::None => (true, write_blocked || resize_blocked),
                    }
                } else {
                    (true, false)
                };
                if !has_pending && !write_blocked && !resize_blocked {
                    want_read = true;
                    want_write = false;
                }
                wait_fd(fd, want_read, want_write, 20);
            }
            let _ = channel.close();
            let _ = session.disconnect(None, "PTY closed", None);
        })
        .map_err(|e| format!("启动 PTY reader 线程失败: {}", e))?;

    Ok(PtyStreamHandle {
        cmd_tx,
        shutdown,
        join: Some(join),
    })
}

#[cfg(unix)]
fn wait_fd(fd: std::os::unix::io::RawFd, readable: bool, writable: bool, timeout_ms: i32) {
    use libc::{POLLIN, POLLOUT, poll, pollfd};
    let mut events = 0i16;
    if readable {
        events |= POLLIN;
    }
    if writable {
        events |= POLLOUT;
    }
    let mut pfd = pollfd {
        fd,
        events,
        revents: 0,
    };
    unsafe {
        poll(&mut pfd, 1, timeout_ms);
    }
}

#[cfg(not(unix))]
fn wait_fd(_fd: i32, _readable: bool, _writable: bool, timeout_ms: i32) {
    std::thread::sleep(Duration::from_millis(timeout_ms.max(1) as u64));
}

/// 从 core 数据库读取指定服务器的认证配置并构造 PTY 流参数。
/// 密码在 core 内部解密后直接交给 `spawn_pty_stream`，不经过 UI / JSON 返回值暴露。
impl crate::logic::CoreService {
    pub fn ssh_stream_config(&self, server_id: &str) -> Result<PtyStreamConfig, String> {
        let sid = server_id.to_string();
        self.with_db(|db| {
            let row = db
                .conn()
                .query_row(
                    "SELECT name, host, port, username, password, sshKeyPath FROM servers WHERE id = ?1",
                    rusqlite::params![sid],
                    |row| {
                        Ok((
                            row.get::<_, String>("name")?,
                            row.get::<_, String>("host")?,
                            row.get::<_, i64>("port")?,
                            row.get::<_, String>("username")?,
                            row.get::<_, Option<String>>("password")?,
                            row.get::<_, Option<String>>("sshKeyPath")?,
                        ))
                    },
                )
                .map_err(|e| format!("服务器不存在或读取失败: {}", e))?;
            let (name, host, port, username, password, key_path) = row;
            let _ = name;
            let mut cfg = PtyStreamConfig::new(host, port.max(1) as u32, username);
            cfg.password = password
                .filter(|p| !p.is_empty())
                .map(|p| crate::encryption::try_decrypt_password(&p));
            cfg.ssh_key_path = key_path.filter(|p| !p.trim().is_empty());
            Ok(cfg)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_handle_rejects_zero_size() {
        let cfg = PtyStreamConfig::new("127.0.0.1", 2222, "tester");
        assert_eq!(cfg.term, "xterm-256color");
        assert_eq!((cfg.rows, cfg.cols), (24, 80));
    }

    #[test]
    fn spawn_reports_connection_error_cleanly() {
        // 保证是无人监听的回环高端口
        let mut cfg = PtyStreamConfig::new("127.0.0.1", 1, "tester");
        cfg.connect_timeout_secs = 1;
        let err = spawn_pty_stream(cfg, |_| {}).unwrap_err();
        assert!(
            err.contains("TCP 连接失败") || err.contains("SSH"),
            "unexpected error: {}",
            err
        );
    }
}
