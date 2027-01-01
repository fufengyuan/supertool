/// SSH Service — 连接池 + 命令执行 + SFTP + PTY 终端
///
/// 替代 Electron 的 ssh2 npm 包，使用 Rust 的 ssh2 crate（libssh2 绑定）。
/// 支持密码认证和密钥文件认证。
///
/// ## 架构设计
/// - `connections` 用 `Mutex<HashMap<String, Arc<Session>>>` — 只负责存/取/删
/// - **所有阻塞 I/O（channel_session, exec, read）都在 Mutex 之外执行**
/// - `Session` 是线程安全的（所有方法 `&self`），`Arc<Session>` 允许多线程共享
/// - 一个连接卡住（如网络断开）**不会**影响其他服务器或全局功能
/// - TCP 读写超时 + SSH keepalive + 输出大小限制，三重防卡死
use serde::{Deserialize, Serialize};
use ssh2::{Channel, OpenFlags, OpenType, RenameFlags, Session, Sftp};
use std::collections::HashMap;
use std::io::prelude::*;
use std::io::{Seek, SeekFrom};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// 命令执行结果
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ExecResult {
    pub success: bool,
    pub output: String,
    pub error_output: String,
    pub exit_code: Option<u32>,
    /// 输出是否因超过 `MAX_COMMAND_OUTPUT` 被截断。
    /// 调用方必须显式检查：截断意味着结果不完整，静默接受会让用户把「没搜到」
    /// 误判为「线上没发生」（日志搜索曾因此误报只命中 1 条）。
    pub truncated: bool,
}

/// 单条远程命令的输出上限（字节）。原为 1MB —— 日志搜索带 `-C` 上下文时极易撞顶，
/// 且截断发生在第一个文件中途，导致 `find ... -exec` 的后续文件完全未被扫描，
/// 表现为「带了时间参数反而只搜到 1 条」。提到 16MB 并配合 `truncated` 标记回传。
pub const MAX_COMMAND_OUTPUT: usize = 16 * 1024 * 1024;

/// 远程命令的**有效时间上限**（秒）—— 由建连时设置的 TCP `read_timeout` 决定。
///
/// ## 为什么必须导出这个常量（而不是各处写死 30）
///
/// 本项目的 `cli/src/commands/server.rs` 与 MCP schema 都对外**声明**了
/// `timeout` 参数（默认 60），但实现里从未读取它（`let _ = timeout;`），
/// 真正生效的是下面建连时设的 socket 超时。调用方（尤其是 AI agent）
/// 会以为 `timeout=600` 已生效 —— 这是**契约与实现脱节**。
///
/// 导出常量后，CLI/MCP 可以据此**如实告知**上限，而不用再抄一个字面量
/// （同一事实两处定义正是本仓库反复踩到的缺陷模式）。
///
/// ## 为什么是 30 秒、为什么不能随便调大
///
/// 该值来自提交 d7946172（2026-05-09）修复「日志搜索卡死」——SSH 连接无超时
/// 会导致调用方永久阻塞。副作用是它成了所有远程命令的硬上限。
///
/// 注意生效点在 **socket 层**（`tcp.set_read_timeout`），不在 ssh2 的
/// `session.set_timeout`：后者管 SSH 协议层操作，管不到 channel 的 socket 读。
/// 因此「在 CoreService 层包一个 tokio 超时」**只能缩短、不能延长**这个上限。
/// 若要真正支持更长的命令超时，需把超时并入连接配置并在建连时设置
/// （且要处理连接复用：`connect` 对已存在的 id 直接返回，改配置需重连才生效）。
pub const SSH_COMMAND_READ_TIMEOUT_SECS: u64 = 30;

/// SFTP 文件信息
#[derive(Debug, Serialize)]
pub struct SftpFile {
    pub name: String,
    #[serde(rename = "type")]
    pub file_type: String,
    pub size: u64,
    #[serde(rename = "modifyTime")]
    pub modify_time: String,
    pub permissions: String,
    /// 是否符号链接。readdir 返回的是**链接自身**属性，所以必须单独标记，
    /// 否则「链接到目录」会被当成普通文件（双击打开报错、也进不去目录）。
    #[serde(rename = "isSymlink", default)]
    pub is_symlink: bool,
    /// 链接指向的目标（readlink 结果）；非链接为 None
    #[serde(rename = "linkTarget", default)]
    pub link_target: Option<String>,
}

/// 服务器连接配置
#[derive(Debug, Clone)]
pub struct SshServerConfig {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u32,
    pub username: String,
    pub password: Option<String>,
    pub ssh_key_path: Option<String>,
}

/// 统一的 SSH 认证入口（connect / test_connection / 一次性会话共用）
///
/// ## 为什么必须有这个函数
/// 数据库里 `sshKeyPath` 对「未配置密钥」的服务器存的是**空字符串 `''`**，不是 NULL。
/// 若照 `if let Some(path) = &config.ssh_key_path` 直接判断，`Some("")` 会被当成有效路径，
/// ssh2 于是去打开空路径，报 `Unable to open private key file`；
/// 因为密钥分支在密码分支之前，配了密码的服务器**永远轮不到密码认证**。
/// 这与 GUI 侧（`tauri/src/commands/logs.rs` 密码优先）行为不一致，
/// 表现为「GUI 能连、CLI 报私钥打不开」。
///
/// ## 策略
/// 1. 仅当密钥路径非空（去空白后）才尝试密钥认证
/// 2. 密钥未配置或认证失败时，回退到密码认证
/// 3. 两者都不可用才报错，并带上密钥失败的原因
/// 返回应当用于认证的密钥路径，未配置则返回 `None`。
///
/// 关键：数据库里「未配置密钥」存的是**空字符串 `''`** 而不是 NULL，
/// 所以空串（或纯空白）必须视为未配置 —— 否则 ssh2 会去打开空路径并报
/// `Unable to open private key file`。
fn usable_key_path(config: &SshServerConfig) -> Option<&str> {
    config
        .ssh_key_path
        .as_deref()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
}

pub(crate) fn authenticate_session(session: &Session, config: &SshServerConfig) -> Result<(), String> {
    let key_path = usable_key_path(config);

    let mut key_error: Option<String> = None;
    if let Some(path) = key_path {
        match session.userauth_pubkey_file(&config.username, None, Path::new(path), None) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let msg = format!("密钥认证失败({}): {}", path, e);
                log::warn!("[SSH] {} 将尝试回退密码认证", msg);
                key_error = Some(msg);
            }
        }
    }

    if let Some(ref password) = config.password {
        return session
            .userauth_password(&config.username, password)
            .map_err(|e| {
                match key_error {
                    // 密钥也试过了，把两条信息都带上，便于排查
                    Some(k) => format!("{}；密码认证也失败: {}", k, e),
                    None => format!("密码认证失败: {}", e),
                }
            });
    }

    Err(key_error.unwrap_or_else(|| "没有可用的认证方式".to_string()))
}

/// PTY 终端封装
pub struct PtyTerminal {
    pub channel: Channel,
    pub rows: u32,
    pub cols: u32,
    pub server_id: String,
}

/// SSH 服务 — 管理所有 SSH 连接和终端
///
/// ## 锁设计（关键）
/// `connections: Mutex<HashMap<String, Arc<Session>>>` 只做**索引查询**：
/// 1. 拿 `Arc<Session>` 的 clone（原子操作，O(1)）
/// 2. 释放 Mutex 锁
/// 3. 在锁外用 Session 做所有阻塞 I/O
///
/// 一个连接卡死在 `channel_session()` 中，**不会**锁住其他服务器的操作。
pub struct SshService {
    pub connections: Mutex<HashMap<String, Arc<Session>>>,
    terminals: Mutex<HashMap<String, Arc<Mutex<PtyTerminal>>>>,
    sftp_sessions: Mutex<HashMap<String, Arc<Mutex<Sftp>>>>,
}

impl SshService {
    pub fn new() -> Self {
        Self {
            connections: Mutex::new(HashMap::new()),
            terminals: Mutex::new(HashMap::new()),
            sftp_sessions: Mutex::new(HashMap::new()),
        }
    }

    /// 获取某个服务器的 Session（克隆 Arc，立刻释放全局锁）
    fn get_session(&self, server_id: &str) -> Result<Arc<Session>, String> {
        let conns = self.connections.lock().map_err(|e| e.to_string())?;
        conns
            .get(server_id)
            .ok_or_else(|| "服务器未连接".to_string())
            .map(|s| s.clone())
    }

    /// 创建 PTY 终端（交互式 shell）
    ///
    /// 与 Electron `conn.shell({ term: 'xterm-256color', rows, cols })` 对应。
    /// Rust ssh2: session.channel_session().request_pty("xterm", ...) + channel.shell()
    pub fn create_terminal(
        &self,
        server_id: &str,
        terminal_id: &str,
        rows: u32,
        cols: u32,
    ) -> Result<bool, String> {
        let session = self.get_session(server_id)?;

        let mut channel = session
            .channel_session()
            .map_err(|e| format!("创建通道失败: {}", e))?;

        // 请求 PTY（与 Electron 的 xterm-256color 对应）
        channel
            .request_pty("xterm", None, Some((cols, rows, 0, 0)))
            .map_err(|e| format!("请求 PTY 失败: {}", e))?;

        // 启动交互式 shell
        channel
            .shell()
            .map_err(|e| format!("启动 shell 失败: {}", e))?;

        let terminal = PtyTerminal {
            channel,
            rows,
            cols,
            server_id: server_id.to_string(),
        };
        let mut terminals = self.terminals.lock().map_err(|e| e.to_string())?;
        terminals.insert(terminal_id.to_string(), Arc::new(Mutex::new(terminal)));

        log::info!(
            "[SSH] PTY terminal created: terminal_id={} server_id={} pty={}x{}",
            terminal_id,
            server_id,
            cols,
            rows
        );
        Ok(true)
    }

    /// 读取终端输出
    pub fn read_terminal(&self, terminal_id: &str) -> Result<String, String> {
        let mut output = String::new();

        // 先获取 server_id（短暂持有 terminal 锁）
        let server_id = {
            let terminals = self.terminals.lock().map_err(|e| e.to_string())?;
            let terminal = terminals
                .get(terminal_id)
                .ok_or_else(|| "终端不存在".to_string())?;
            terminal
                .lock()
                .map_err(|e| e.to_string())?
                .server_id
                .clone()
        };

        // 切换 session 为非阻塞模式（短暂持有 connections 锁）
        if let Ok(session) = self.get_session(&server_id) {
            session.set_blocking(false);
        }

        // 读取输出（此时没有锁）
        {
            let terminals = self.terminals.lock().map_err(|e| e.to_string())?;
            let terminal = terminals
                .get(terminal_id)
                .ok_or_else(|| "终端不存在".to_string())?;
            let mut terminal = terminal.lock().map_err(|e| e.to_string())?;
            let mut buf = [0u8; 4096];
            loop {
                match std::io::Read::read(&mut terminal.channel, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        output.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if n < buf.len() {
                            break;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }

        // 恢复阻塞模式
        if let Ok(session) = self.get_session(&server_id) {
            session.set_blocking(true);
        }

        Ok(output)
    }

    /// 调整终端 PTY 尺寸（发送 SIGWINCH 信号）
    ///
    /// 与 Electron `stream.setWindow(rows, cols)` 对应。
    pub fn resize_terminal(&self, terminal_id: &str, rows: u32, cols: u32) -> Result<bool, String> {
        let terminals = self.terminals.lock().map_err(|e| e.to_string())?;
        let terminal = terminals
            .get(terminal_id)
            .ok_or_else(|| "终端不存在".to_string())?;

        let mut terminal = terminal.lock().map_err(|e| e.to_string())?;
        terminal
            .channel
            .request_pty_size(cols, rows, None, None)
            .map_err(|e| format!("调整终端尺寸失败: {}", e))?;

        terminal.rows = rows;
        terminal.cols = cols;

        log::info!(
            "[SSH] Terminal resized: terminal_id={} pty={}x{}",
            terminal_id,
            cols,
            rows
        );
        Ok(true)
    }

    /// 向终端写入数据
    ///
    /// 与 Electron `stream.write(data)` 对应。
    pub fn write_to_terminal(&self, terminal_id: &str, data: &str) -> Result<bool, String> {
        let terminals = self.terminals.lock().map_err(|e| e.to_string())?;
        let terminal = terminals
            .get(terminal_id)
            .ok_or_else(|| "终端不存在".to_string())?;

        let mut terminal = terminal.lock().map_err(|e| e.to_string())?;

        // 检查通道是否还活跃
        if terminal.channel.eof() {
            return Err("终端连接已断开".to_string());
        }

        terminal
            .channel
            .write_all(data.as_bytes())
            .map_err(|e| format!("写入终端失败: {}", e))?;

        Ok(true)
    }

    /// 关闭终端
    ///
    /// 与 Electron `stream.end()` 对应。
    pub fn close_terminal(&self, terminal_id: &str) -> Result<bool, String> {
        let mut terminals = self.terminals.lock().map_err(|e| e.to_string())?;
        if let Some(terminal) = terminals.remove(terminal_id) {
            let mut terminal = terminal.lock().map_err(|e| e.to_string())?;
            let _ = terminal.channel.close();
            let _ = terminal.channel.wait_close();
            log::info!("[SSH] Terminal closed: terminal_id={}", terminal_id);
        }
        Ok(true)
    }

    /// 检查终端是否还存活
    pub fn is_terminal_active(&self, terminal_id: &str) -> bool {
        let terminals = self.terminals.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(terminal) = terminals.get(terminal_id) {
            if let Ok(t) = terminal.lock() {
                return !t.channel.eof();
            }
        }
        false
    }

    /// 连接服务器
    pub fn connect(&self, config: &SshServerConfig) -> Result<bool, String> {
        // 先检查是否已连（短锁）
        {
            let conns = self.connections.lock().map_err(|e| e.to_string())?;
            if conns.contains_key(&config.id) {
                return Ok(true);
            }
        }

        log::info!(
            "[SSH] Connecting to {} {}:{} as {}",
            config.id,
            config.host,
            config.port,
            config.username
        );

        let tcp = TcpStream::connect(format!("{}:{}", config.host, config.port))
            .map_err(|e| format!("TCP 连接失败: {}", e))?;

        // 设置 TCP 读写超时，防止阻塞读卡死
        let _ = tcp.set_read_timeout(Some(std::time::Duration::from_secs(
            SSH_COMMAND_READ_TIMEOUT_SECS,
        )));
        let _ = tcp.set_write_timeout(Some(std::time::Duration::from_secs(15)));

        let mut session = Session::new().map_err(|e| format!("创建 SSH 会话失败: {}", e))?;
        session.set_tcp_stream(tcp.try_clone().map_err(|e| e.to_string())?);
        session.set_timeout(30_000); // SSH 层超时：握手+认证+操作
        session
            .handshake()
            .map_err(|e| format!("SSH 握手失败: {}", e))?;

        // 认证（空密钥路径会回退到密码，详见 authenticate_session 注释）
        authenticate_session(&session, config)?;

        if !session.authenticated() {
            return Err("认证失败".to_string());
        }

        // 启用 SSH keepalive（每30秒发一次心跳，防止防火墙断开连接）
        let _ = session.set_keepalive(true, 30);

        // 存入连接池（短锁）
        {
            let mut conns = self.connections.lock().map_err(|e| e.to_string())?;
            // 二次检查：认证期间另一个线程可能已经连上了
            if conns.contains_key(&config.id) {
                log::info!(
                    "[SSH] Already connected to {} (concurrent connect)",
                    config.id
                );
                return Ok(true);
            }
            conns.insert(config.id.clone(), Arc::new(session));
        }

        log::info!("[SSH] Connected to {} ({})", config.id, config.name);
        Ok(true)
    }

    /// 测试连接（不保存连接）
    pub fn test_connection(&self, config: &SshServerConfig) -> Result<bool, String> {
        let tcp = TcpStream::connect(format!("{}:{}", config.host, config.port))
            .map_err(|e| format!("TCP 连接失败: {}", e))?;

        let _ = tcp.set_read_timeout(Some(std::time::Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(std::time::Duration::from_secs(10)));

        let mut session = Session::new().map_err(|e| format!("创建 SSH 会话失败: {}", e))?;
        session.set_tcp_stream(tcp.try_clone().map_err(|e| e.to_string())?);
        session.set_timeout(15_000);
        session
            .handshake()
            .map_err(|e| format!("SSH 握手失败: {}", e))?;

        // 认证（空密钥路径会回退到密码，详见 authenticate_session 注释）
        authenticate_session(&session, config)?;

        if !session.authenticated() {
            return Err("认证失败".to_string());
        }

        Ok(true)
    }

    /// 断开连接
    pub fn disconnect(&self, server_id: &str) {
        if let Ok(mut conns) = self.connections.lock() {
            if conns.remove(server_id).is_some() {
                log::info!("[SSH] Disconnected from {}", server_id);
            }
        }
        // 清理缓存的 SFTP 会话
        if let Ok(mut cache) = self.sftp_sessions.lock() {
            cache.remove(server_id);
        }
    }

    /// 检查是否已连接
    /// 注：仅检查连接池中是否存在，不做实际探活（探活会阻塞锁）
    pub fn is_connected(&self, server_id: &str) -> bool {
        let conns = match self.connections.lock() {
            Ok(c) => c,
            Err(_) => return false,
        };
        conns.contains_key(server_id)
    }

    /// 执行命令（锁外执行所有阻塞 I/O）
    ///
    /// 流程：
    /// 1. 短锁取 Arc<Session> clone → 释放锁
    /// 2. 锁外调用 channel_session()（可能阻塞，但不影响其他连接）
    /// 3. 分块读取输出，TCP 超时 + 1MB 上限防卡死
    pub fn exec_command(&self, server_id: &str, command: &str) -> Result<ExecResult, String> {
        let session = self.get_session(server_id)?;

        // === 以下所有阻塞 I/O 均在 Mutex 之外执行 ===

        let mut channel = match session.channel_session() {
            Ok(ch) => {
                let mut ch = ch;
                if let Err(e) = ch.exec(command) {
                    let _ = self.disconnect(server_id);
                    return Err(format!("执行命令失败（连接可能已断开）: {}", e));
                }
                ch
            }
            Err(e) => {
                let _ = self.disconnect(server_id);
                return Err(format!("打开通道失败（连接可能已断开）: {}", e));
            }
        };

        // 分块读取 + 大小限制 + TCP 超时保护（30s read_timeout 已设）
        let mut output = String::new();
        let mut buf = [0u8; 8192];
        let mut truncated = false;

        loop {
            if output.len() >= MAX_COMMAND_OUTPUT {
                output.push_str("\n--- [输出超过上限, 截断] ---");
                truncated = true;
                log::warn!(
                    "[SSH] exec_command 输出超 {} 字节已截断（server={}），结果可能不完整",
                    MAX_COMMAND_OUTPUT,
                    server_id
                );
                break;
            }
            match channel.read(&mut buf) {
                Ok(0) => break, // EOF
                Ok(n) => {
                    output.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                Err(e) => {
                    // TCP 超时或断开 — 有部分输出也比卡死好
                    if output.is_empty() {
                        return Err(format!("读取命令输出失败: {}", e));
                    }
                    log::warn!(
                        "[SSH] exec_command read error (returning partial output): {}",
                        e
                    );
                    break;
                }
            }
        }

        let exit_code = channel.exit_status().ok();
        let success = exit_code.map(|c| c == 0).unwrap_or(false);

        let _ = channel.close();
        let _ = channel.wait_close();

        Ok(ExecResult {
            success,
            output,
            error_output: String::new(),
            exit_code: exit_code.map(|c| c as u32),
            truncated,
        })
    }

    /// 在独立连接上批量执行命令（不共享连接池，不影响终端 shell 会话）
    ///
    /// 创建临时 SSH 连接 → 逐条执行命令 → 断开连接。
    /// 用于监控面板等场景，避免与终端的 shell 通道争用同一 session。
    pub fn exec_commands_independent(
        &self,
        config: &SshServerConfig,
        commands: &[String],
    ) -> Result<HashMap<String, ExecResult>, String> {
        // 创建临时 TCP 连接
        let tcp = TcpStream::connect(format!("{}:{}", config.host, config.port))
            .map_err(|e| format!("TCP 连接失败: {}", e))?;
        let _ = tcp.set_read_timeout(Some(std::time::Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(std::time::Duration::from_secs(10)));

        let mut session = Session::new().map_err(|e| format!("创建 SSH 会话失败: {}", e))?;
        session.set_tcp_stream(tcp.try_clone().map_err(|e| e.to_string())?);
        session.set_timeout(20_000);
        session
            .handshake()
            .map_err(|e| format!("SSH 握手失败: {}", e))?;

        // 认证（空密钥路径会回退到密码，详见 authenticate_session 注释）
        authenticate_session(&session, config)?;

        if !session.authenticated() {
            return Err("认证失败".to_string());
        }

        // 逐条执行命令
        let mut results = HashMap::new();
        for cmd in commands {
            let mut channel = session
                .channel_session()
                .map_err(|e| format!("打开通道失败: {}", e))?;
            if let Err(e) = channel.exec(cmd) {
                results.insert(
                    cmd.clone(),
                    ExecResult {
                        success: false,
                        output: String::new(),
                        error_output: format!("执行失败: {}", e),
                        exit_code: None,
                        truncated: false,
                    },
                );
                continue;
            }

            let mut output = String::new();
            let mut buf = [0u8; 8192];
            let mut truncated = false;
            loop {
                if output.len() >= MAX_COMMAND_OUTPUT {
                    output.push_str("\n--- [输出超过上限, 截断] ---");
                    truncated = true;
                    break;
                }
                match channel.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => output.push_str(&String::from_utf8_lossy(&buf[..n])),
                    Err(e) => {
                        if output.is_empty() {
                            output = format!("读取输出失败: {}", e);
                        }
                        break;
                    }
                }
            }

            let exit_code = channel.exit_status().ok();
            let success = exit_code.map(|c| c == 0).unwrap_or(false);
            let _ = channel.close();
            let _ = channel.wait_close();

            results.insert(
                cmd.clone(),
                ExecResult {
                    success,
                    output,
                    error_output: String::new(),
                    exit_code: exit_code.map(|c| c as u32),
                    truncated,
                },
            );
        }

        // 断开临时连接（drop session + tcp）
        drop(session);
        Ok(results)
    }

    /// 在独立连接上**流式**执行单条命令，逐行回调输出（非阻塞轮询）。
    ///
    /// 这是 `exec_commands_independent` 的流式版本：GUI 实时日志（tail/搜索）需要
    /// 逐步把输出推给前端，而不是一次性收集。SSH 的「连接 + 认证 + 通道 + 非阻塞读」
    /// 完整链路收敛在 core，GUI 只需提供「收到一行做什么」的回调与取消判断，不再手工
    /// new `ssh2::Session`（曾有两份手工复制品：tauri/logs.rs::stream_server_logs 与
    /// tauri/cicd.rs::execute_remote_restart）。
    ///
    /// - `config`：目标服务器连接信息（密码/密钥认证策略与 core 其它入口一致）
    /// - `on_line`：每收到一行（按 `\n` 切分，剔除 `\r`）调用一次；末尾残留也补一次
    /// - `should_cancel`：返回 true 时尽快中断读取（GUI 停止按钮）
    ///
    /// 返回 `Err` 仅代表连接/认证/建通道失败或执行时致命错误；取消或正常 EOF 返回 `Ok`。
    pub fn stream_command_independent(
        &self,
        config: &SshServerConfig,
        command: &str,
        on_line: &mut dyn FnMut(&str),
        should_cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        // 创建临时 TCP 连接
        let tcp = TcpStream::connect(format!("{}:{}", config.host, config.port))
            .map_err(|e| format!("TCP 连接失败: {}", e))?;
        let _ = tcp.set_read_timeout(Some(std::time::Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(std::time::Duration::from_secs(10)));

        let mut session = Session::new().map_err(|e| format!("创建 SSH 会话失败: {}", e))?;
        session.set_tcp_stream(tcp.try_clone().map_err(|e| e.to_string())?);
        session.set_timeout(20_000);
        session
            .handshake()
            .map_err(|e| format!("SSH 握手失败: {}", e))?;

        // 认证（空密钥路径会回退到密码，策略与其它入口一致）
        authenticate_session(&session, config)?;
        if !session.authenticated() {
            return Err("认证失败".to_string());
        }

        let mut channel = session
            .channel_session()
            .map_err(|e| format!("打开通道失败: {}", e))?;
        if let Err(e) = channel.exec(command) {
            return Err(format!("执行命令失败: {}", e));
        }

        // 执行后切非阻塞，配合 should_cancel 轮询
        session.set_blocking(false);

        let mut buf = [0u8; 8192];
        let mut leftover = String::new();
        loop {
            if should_cancel() {
                break;
            }
            match channel.read(&mut buf) {
                Ok(0) => {
                    if channel.eof() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                Ok(n) => {
                    leftover.push_str(&String::from_utf8_lossy(&buf[..n]));
                    while let Some(pos) = leftover.find('\n') {
                        let line = leftover[..pos].trim_end_matches('\r').to_string();
                        leftover = leftover[pos + 1..].to_string();
                        on_line(&line);
                    }
                }
                Err(e) => {
                    if e.kind() == std::io::ErrorKind::WouldBlock {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        continue;
                    }
                    break;
                }
            }
        }

        // 末尾残留
        if !leftover.trim().is_empty() {
            on_line(leftover.trim());
        }

        let _ = channel.close();
        let _ = channel.wait_close();
        drop(session);
        Ok(())
    }

    /// 创建 SFTP 会话并列出目录
    /// 判断 readdir 返回的 perm 是否为符号链接（S_IFLNK 位）。
    ///
    /// 抽成纯函数是为了能单测：readdir 给的是链接自身属性，
    /// 不判这一位，「链接目录」就会退化成文件（真实用户反馈的缺陷）。
    fn mode_is_symlink(perm: Option<u32>) -> bool {
        matches!(perm, Some(p) if p & 0o170000 == 0o120000)
    }

    pub fn list_remote_dir(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Vec<SftpFile>, String> {
        // SFTP readdir 偶发 WouldBlock（libssh2 通道状态残留），
        // 检测后丢弃缓存重建 SFTP 通道重试一次
        let result = self.list_remote_dir_inner(server_id, remote_path);
        if let Err(ref e) = result {
            if e.contains("Would block") {
                log::warn!(
                    "[SFTP] WouldBlock on {} dir {}, clearing cache and retrying",
                    server_id,
                    remote_path
                );
                if let Ok(mut cache) = self.sftp_sessions.lock() {
                    cache.remove(server_id);
                }
                return self.list_remote_dir_inner(server_id, remote_path);
            }
        }
        result
    }

    fn list_remote_dir_inner(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Vec<SftpFile>, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        let readdir = sftp
            .readdir(Path::new(&expanded_path))
            .map_err(|e| format!("读取目录失败: {}", e))?;

        let files: Vec<SftpFile> = readdir
            .iter()
            .map(|(path, stat)| {
                let is_symlink = Self::mode_is_symlink(stat.perm);
                let mut file_type = if stat.is_dir() { "directory" } else { "file" };
                let mut link_target = None;
                if is_symlink {
                    // stat() 跟随链接，用它判断「链接指向的是不是目录」；
                    // 目录链接必须报 directory，前端才敢进入。
                    if let Ok(target) = sftp.stat(path) {
                        if target.is_dir() {
                            file_type = "directory";
                        }
                    }
                    if let Ok(t) = sftp.readlink(path) {
                        link_target = Some(t.to_string_lossy().to_string());
                    }
                }
                let size = stat.size.unwrap_or(0);
                let mtime = stat
                    .mtime
                    .map(|t| {
                        chrono::DateTime::<chrono::Utc>::from_timestamp(t as i64, 0)
                            .map(|dt| dt.to_rfc3339())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                let perms = format!("{:o}", stat.perm.unwrap_or(0));
                SftpFile {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                    file_type: file_type.to_string(),
                    size,
                    modify_time: mtime,
                    permissions: perms,
                    is_symlink,
                    link_target,
                }
            })
            .collect();

        Ok(files)
    }

    /// 下载文件内容为 Base64
    pub fn download_file_base64(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<String, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        let mut file = sftp
            .open(Path::new(&expanded_path))
            .map_err(|e| format!("打开文件失败: {}", e))?;

        let mut contents = Vec::new();
        file.read_to_end(&mut contents)
            .map_err(|e| format!("读取文件失败: {}", e))?;

        Ok(base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &contents,
        ))
    }

    /// 覆盖写入远程文本文件（编辑器保存）。
    ///
    /// 走 SFTP 而不是把内容拼进 shell 重定向：文件内容里的引号、换行、$( )
    /// 一旦拼进命令就是注入面（CLAUDE.md 第 9 条），SFTP 写入没有这个入口。
    pub fn write_remote_text_file(
        &self,
        server_id: &str,
        remote_path: &str,
        content: &str,
    ) -> Result<u64, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        let mut file = sftp
            .create(Path::new(&expanded_path))
            .map_err(|e| format!("创建远程文件失败: {}", e))?;
        file.write_all(content.as_bytes())
            .map_err(|e| format!("写入远程文件失败: {}", e))?;
        file.flush()
            .map_err(|e| format!("刷新远程文件失败: {}", e))?;
        Ok(content.len() as u64)
    }

    /// 解析远端路径（展开 `~`；不跟随不存在的路径）。
    pub fn resolve_remote_path(&self, server_id: &str, remote_path: &str) -> Result<String, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        Self::expand_remote_path(&sftp, remote_path)
    }

    /// 重命名/移动远端路径（SFTP rename）。
    pub fn rename_remote_path(
        &self,
        server_id: &str,
        from: &str,
        to: &str,
    ) -> Result<bool, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let from = Self::expand_remote_path(&sftp, from)?;
        let to = Self::expand_remote_path(&sftp, to)?;
        // 绝不静默覆盖已有文件/链接（MyXterm F2 同语义）
        if sftp.lstat(Path::new(&to)).is_ok() {
            return Err(format!("目标已存在，拒绝覆盖: {}", to));
        }
        sftp.rename(Path::new(&from), Path::new(&to), None)
            .map(|_| true)
            .map_err(|e| format!("重命名失败: {}", e))
    }

    /// 删除远端文件或目录（目录递归删除，符号链接只删链接本身不跟随）。
    pub fn delete_remote_path(
        &self,
        server_id: &str,
        remote_path: &str,
        is_dir: bool,
    ) -> Result<bool, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded = Self::expand_remote_path(&sftp, remote_path)?;
        // 必须先 lstat 根路径：指向目录的符号链接绝不能被当成目录递归（会清空目标内容）。
        let root_stat = sftp
            .lstat(Path::new(&expanded))
            .map_err(|e| format!("读取远端路径失败: {}", e))?;
        if matches!(root_stat.perm, Some(p) if p & 0o170000 == 0o120000) {
            sftp.unlink(Path::new(&expanded))
                .map_err(|e| format!("删除符号链接失败: {}", e))?;
            return Ok(true);
        }
        if is_dir {
            delete_sftp_tree(&sftp, Path::new(&expanded))?;
        } else {
            sftp.unlink(Path::new(&expanded))
                .map_err(|e| format!("删除文件失败: {}", e))?;
        }
        Ok(true)
    }

    /// 创建远程目录
    pub fn create_remote_dir(&self, server_id: &str, remote_path: &str) -> Result<bool, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        sftp.mkdir(Path::new(&expanded_path), 0o755)
            .map(|_| true)
            .map_err(|e| format!("创建目录失败: {}", e))
    }

    /// 删除远程文件
    pub fn delete_remote_file(&self, server_id: &str, remote_path: &str) -> Result<bool, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        sftp.unlink(Path::new(&expanded_path))
            .map(|_| true)
            .map_err(|e| format!("删除文件失败: {}", e))
    }

    /// 上传文件到远程服务器（无进度回调）
    pub fn upload_file(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<u64, String> {
        self.upload_file_with_progress(server_id, local_path, remote_path, None)
    }

    /// 上传文件到远程服务器，支持进度回调（**可断点续传**）。
    ///
    /// ## 为什么原实现必然在大文件上失败（2026-12-16 实测复现）
    ///
    /// 原实现是「一次 open + 一路 write_all 到底」：
    /// 1. **没有续传**：任何一次 socket 超时（Timed out waiting on socket）都让
    ///    整个文件从 0 重来。跨公网 30MB 只要卡 1 次就永远传不完，用户看到的就是
    ///    「上传持续超时」。
    /// 2. **直写目标路径**：失败后目标文件是**半截**（实测 20MB 文件卡住后远端剩
    ///    8MB），而 CICD/部署侧随后把它当完整二进制打包 —— 这就是「构建出来的是
    ///    旧二进制」的真实来源。
    /// 3. **收尾不校验**：flush().ok() 把关闭错误吞掉，write_all 成功就报成功，
    ///    远端是否真的落盘、长度对不对从未验证（用户只能自己跑 md5 才发现不一致）。
    ///
    /// ## 现在的做法
    ///
    /// - 写到 <remote>.part，**完成并校验通过后**才 rename 到目标路径
    ///   （rename 是原子的：目标路径要么是旧的完整文件、要么是新的完整文件）；
    /// - 开传前读 .part 已有长度，本地文件 seek 到同一偏移续写 —— 重连/重试
    ///   只补剩余字节，不再从 0 重来；
    /// - 每块错误都带上「已传/总量 + 可续传」的上下文，而不是裸的 socket 错误；
    /// - close / stat 的失败一律上抛，绝不吞。
    ///
    /// 内容校验（md5）不在这里做：它需要 exec 通道，放在 ssh_ops 编排层，
    /// 避免 SFTP 句柄与 exec 通道交叉持锁。
    pub fn upload_file_with_progress(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
        progress_callback: Option<&dyn Fn(u64, u64)>,
    ) -> Result<u64, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let local = Path::new(local_path);
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        // 本地文件大小（用于进度计算与续传判定）
        let file_size = std::fs::metadata(local)
            .map(|m| m.len())
            .map_err(|e| format!("读取文件信息失败: {}", e))?;

        let part_path = part_path_for(&expanded_path);

        // 断点续传：远端 .part 已传多少就从哪儿继续。取 min(已有, 本地大小)，
        // 防止上次残留的 .part 比本次文件还大导致 seek 越界。
        let part_size = sftp.stat(Path::new(&part_path)).ok().and_then(|a| a.size);
        let resume_from = resume_offset(part_size, file_size);

        let mut local_file =
            std::fs::File::open(local).map_err(|e| format!("打开本地文件失败: {}", e))?;
        if resume_from > 0 {
            local_file
                .seek(SeekFrom::Start(resume_from))
                .map_err(|e| format!("定位本地文件失败: {}", e))?;
            log::info!(
                "[SFTP] Resuming upload {} at {}/{} bytes (part={})",
                local_path,
                resume_from,
                file_size,
                part_path
            );
        }

        // 打开远端 .part：续传用 WRITE（不截断）后 seek；新传用 TRUNCATE。
        let mut remote_file = {
            let flags = if resume_from > 0 {
                OpenFlags::WRITE
            } else {
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
            };
            let mut f = sftp
                .open_mode(Path::new(&part_path), flags, 0o644, OpenType::File)
                .map_err(|e| {
                    if resume_from > 0 {
                        format!(
                            "打开远程临时文件失败（续传 {} 字节）: {} —— 若上次残留已损坏，可删除 {} 后重传",
                            resume_from, e, part_path
                        )
                    } else {
                        format!("创建远程临时文件失败: {}", e)
                    }
                })?;
            if resume_from > 0 {
                f.seek(SeekFrom::Start(resume_from))
                    .map_err(|e| format!("定位远程文件失败: {}", e))?;
            }
            f
        };

        // 分块写入。任何错误都保留 .part，下一轮从 resume 处继续。
        let chunk_size: usize = 64 * 1024;
        let mut buffer = vec![0u8; chunk_size];
        let mut uploaded: u64 = resume_from;
        let mut last_report = std::time::Instant::now();

        loop {
            if uploaded >= file_size {
                break;
            }
            let n = local_file
                .read(&mut buffer)
                .map_err(|e| format!("读取本地文件失败: {}", e))?;
            if n == 0 {
                break;
            }
            let n = n.min((file_size - uploaded) as usize);
            remote_file.write_all(&buffer[..n]).map_err(|e| {
                format!(
                    "写入远程文件失败: {}（已传 {}/{} 字节，{} 已保留，重试会从该处续传）",
                    e, uploaded, file_size, part_path
                )
            })?;
            uploaded += n as u64;

            if let Some(cb) = progress_callback {
                let now = std::time::Instant::now();
                if now.duration_since(last_report).as_millis() >= 100 || uploaded == file_size {
                    cb(uploaded, file_size);
                    last_report = now;
                }
            }
        }

        // close 必须显式调用并检查：ssh2 的 flush() 是空实现，Drop 里的 close
        // 会把错误丢掉 —— 那正是「本地报成功、远端不完整」的来源。
        remote_file.close().map_err(|e| {
            format!(
                "关闭远程文件失败（刷新可能未完成）: {}（已传 {}/{} 字节）",
                e, uploaded, file_size
            )
        })?;

        // 落盘长度必须与本地一致，否则绝不允许改名成目标文件。
        let landed = sftp
            .stat(Path::new(&part_path))
            .map_err(|e| format!("校验远程文件失败: {}", e))?
            .size
            .unwrap_or(0);
        if landed != file_size {
            return Err(format!(
                "上传不完整：远端 {} 字节 / 本地 {} 字节（{} 已保留，重试会续传）",
                landed, file_size, part_path
            ));
        }

        // 原子改名。OVERWRITE 让目标已存在时直接替换（不先删，避免中途无文件）。
        let finalized = sftp
            .rename(
                Path::new(&part_path),
                Path::new(&expanded_path),
                Some(RenameFlags::OVERWRITE | RenameFlags::ATOMIC),
            )
            .or_else(|_| {
                sftp.rename(
                    Path::new(&part_path),
                    Path::new(&expanded_path),
                    Some(RenameFlags::OVERWRITE),
                )
            })
            .or_else(|_| {
                // 最保守：先删目标再改名（非原子但不至于失败）
                let _ = sftp.unlink(Path::new(&expanded_path));
                sftp.rename(Path::new(&part_path), Path::new(&expanded_path), None)
            });
        finalized.map_err(|e| {
            format!(
                "上传内容已就绪但改名失败: {}（临时文件 {} 保留，可直接 mv 到目标）",
                e, part_path
            )
        })?;

        if let Some(cb) = progress_callback {
            cb(file_size, file_size);
        }
        log::info!(
            "[SFTP] Uploaded {} ({}) to {}:{}",
            local_path,
            uploaded,
            server_id,
            expanded_path
        );
        Ok(uploaded)
    }

    /// 下载文件到本地
    pub fn download_file(
        &self,
        server_id: &str,
        remote_path: &str,
        local_path: &str,
    ) -> Result<u64, String> {
        // 无进度回调版本：直接调用带回调版本，传入 noop
        self.download_file_with_progress(server_id, remote_path, local_path, None)
    }

    /// SFTP 下载文件到本地，支持进度回调
    /// progress_callback: 参数为 (已下载字节, 文件总字节)，每隔 ~100ms 调用一次
    pub fn download_file_with_progress(
        &self,
        server_id: &str,
        remote_path: &str,
        local_path: &str,
        progress_callback: Option<&dyn Fn(u64, u64)>,
    ) -> Result<u64, String> {
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let expanded_path = Self::expand_remote_path(&sftp, remote_path)?;

        // 打开远程文件
        let mut remote_file = sftp
            .open(Path::new(&expanded_path))
            .map_err(|e| format!("打开远程文件失败: {}", e))?;

        // 获取文件大小（用于进度计算）
        let file_size = sftp
            .stat(Path::new(&expanded_path))
            .map(|attr| attr.size.unwrap_or(0))
            .unwrap_or(0);

        // 确保本地目录存在
        if let Some(parent) = Path::new(local_path).parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建本地目录失败: {}", e))?;
        }

        // 创建本地文件
        let mut local_file = std::fs::File::create(local_path)
            .map_err(|e| format!("创建本地文件失败: {}", e))?;

        // 分块读取写入，支持进度回调
        let chunk_size: usize = 64 * 1024;  // 64KB chunks
        let mut buffer = vec![0u8; chunk_size];
        let mut downloaded: u64 = 0;
        let mut last_report = std::time::Instant::now();

        loop {
            let n = remote_file
                .read(&mut buffer)
                .map_err(|e| format!("读取远程文件失败: {}", e))?;
            if n == 0 {
                break;
            }
            local_file
                .write_all(&buffer[..n])
                .map_err(|e| format!("写入本地文件失败: {}", e))?;
            downloaded += n as u64;

            // 进度回调：每 100ms 上报一次，避免过于频繁
            if let Some(cb) = progress_callback {
                let now = std::time::Instant::now();
                if now.duration_since(last_report).as_millis() >= 100 || downloaded == file_size {
                    cb(downloaded, file_size);
                    last_report = now;
                }
            }
        }

        local_file.flush().ok();

        log::info!(
            "[SFTP] Downloaded {}:{} to {} ({})",
            server_id,
            remote_path,
            local_path,
            downloaded
        );
        Ok(downloaded)
    }

    /// 递归上传目录
    /// 递归统计远端目录下的项目数（不跟随符号链接；用于删除确认卡片的递归范围）。
    pub fn count_remote_tree(&self, server_id: &str, remote_path: &str) -> Result<u64, String> {
        let root = self.resolve_remote_path(server_id, remote_path)?;
        let sftp_lock = self.get_sftp(server_id)?;
        let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
        let stat = sftp
            .lstat(Path::new(&root))
            .map_err(|e| format!("读取远端路径失败: {}", e))?;
        if matches!(stat.perm, Some(p) if p & 0o170000 == 0o120000) {
            return Err(format!("目标是符号链接，不递归统计: {}", root));
        }
        if !stat.is_dir() {
            return Ok(1);
        }
        count_sftp_tree(&sftp, Path::new(&root), 0)
    }

    /// 递归下载远端目录（跳过符号链接，强制本地路径为相对顺序，不跟随链接防止环）。
    /// 返回 (下载字节总数, 下载文件数)。
    pub fn download_dir_recursive(
        &self,
        server_id: &str,
        remote_path: &str,
        local_path: &str,
    ) -> Result<(u64, u64), String> {
        let root = self.resolve_remote_path(server_id, remote_path)?;
        {
            let sftp_lock = self.get_sftp(server_id)?;
            let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
            let stat = sftp
                .lstat(Path::new(&root))
                .map_err(|e| format!("读取远端路径失败: {}", e))?;
            if matches!(stat.perm, Some(p) if p & 0o170000 == 0o120000) {
                return Err(format!("目标是符号链接，拒绝递归下载: {}", root));
            }
            if !stat.is_dir() {
                return Err(format!("远端路径不是文件夹: {}", root));
            }
        }
        let mut total_bytes = 0u64;
        let mut total_files = 0u64;
        self.download_dir_recursive_inner(
            server_id,
            &root,
            Path::new(local_path),
            &mut total_bytes,
            &mut total_files,
            0,
        )?;
        Ok((total_bytes, total_files))
    }

    fn download_dir_recursive_inner(
        &self,
        server_id: &str,
        remote_dir: &str,
        local_dir: &Path,
        total_bytes: &mut u64,
        total_files: &mut u64,
        depth: u32,
    ) -> Result<(), String> {
        if depth > 32 {
            return Err("远端目录层级过深（超过 32 层），已中止下载".to_string());
        }
        std::fs::create_dir_all(local_dir)
            .map_err(|e| format!("创建本地目录失败 {}: {}", local_dir.display(), e))?;
        let entries: Vec<(String, bool, bool)> = {
            let sftp_lock = self.get_sftp(server_id)?;
            let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
            let readdir = sftp
                .readdir(Path::new(remote_dir))
                .map_err(|e| format!("读取远端目录失败 {}: {}", remote_dir, e))?;
            let mut out = Vec::new();
            for (path, stat) in readdir.iter() {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name == "." || name == ".." || name.is_empty() {
                    continue;
                }
                out.push((
                    name,
                    stat.is_dir(),
                    Self::mode_is_symlink(stat.perm),
                ));
            }
            out
        };
        let mut entries = entries;
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let base = remote_dir.trim_end_matches('/');
        for (name, is_dir, is_symlink) in entries {
            if is_symlink {
                // 不跟随符号链接，避免越界或目录环
                continue;
            }
            let remote_child = format!("{}/{}", base, name);
            let local_child = local_dir.join(&name);
            if is_dir {
                self.download_dir_recursive_inner(
                    server_id,
                    &remote_child,
                    &local_child,
                    total_bytes,
                    total_files,
                    depth + 1,
                )?;
            } else {
                let size = self.download_file(
                    server_id,
                    &remote_child,
                    &local_child.to_string_lossy(),
                )?;
                *total_bytes += size;
                *total_files += 1;
            }
        }
        Ok(())
    }

    pub fn upload_dir_recursive(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<u64, String> {
        let local = Path::new(local_path);
        if !local.is_dir() {
            return Err("本地路径不是目录".to_string());
        }

        // 创建远程目录（短暂持锁）
        let expanded_path = {
            let sftp_lock = self.get_sftp(server_id)?;
            let sftp = sftp_lock.lock().map_err(|e| e.to_string())?;
            let path = Self::expand_remote_path(&sftp, remote_path)?;
            let _ = sftp.mkdir(Path::new(&path), 0o755);
            path
        };

        let mut total_size: u64 = 0;
        for entry in std::fs::read_dir(local).map_err(|e| format!("读取本地目录失败: {}", e))?
        {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            let new_remote = format!("{}/{}", expanded_path, file_name);

            if path.is_dir() {
                let size =
                    self.upload_dir_recursive(server_id, &path.to_string_lossy(), &new_remote)?;
                total_size += size;
            } else {
                let size = self.upload_file(server_id, &path.to_string_lossy(), &new_remote)?;
                total_size += size;
            }
        }

        log::info!(
            "[SFTP] Uploaded directory {} to {}:{} ({} bytes total)",
            local_path,
            server_id,
            expanded_path,
            total_size
        );
        Ok(total_size)
    }

    // ============ 内部辅助方法 ============

    /// 获取 SFTP 会话（锁外执行所有阻塞 I/O），复用缓存避免频繁创建通道
    fn get_sftp(&self, server_id: &str) -> Result<Arc<Mutex<Sftp>>, String> {
        // 先查缓存
        {
            let cache = self.sftp_sessions.lock().map_err(|e| e.to_string())?;
            if let Some(sftp) = cache.get(server_id) {
                return Ok(sftp.clone());
            }
        }

        let session = self.get_session(server_id)?;

        // 检查连接是否还活着
        if !session.authenticated() {
            self.disconnect(server_id);
            return Err("SSH 连接已断开".to_string());
        }

        // 确保 session 处于阻塞模式
        session.set_blocking(true);

        let sftp = session.sftp().map_err(|e| {
            log::warn!("[SSH] SFTP creation failed for {}: {}", server_id, e);
            let _ = self.disconnect(server_id);
            format!("创建 SFTP 会话失败（连接可能已断开）: {}", e)
        })?;

        let sftp = Arc::new(Mutex::new(sftp));
        let mut cache = self.sftp_sessions.lock().map_err(|e| e.to_string())?;
        cache.insert(server_id.to_string(), sftp.clone());
        Ok(sftp)
    }

    // ============ 上传续传辅助（纯函数，便于单测） ============

    /// 上传临时文件路径：`<remote>.part`。
    ///
    /// 不直接用目标路径写，是为了让「目标路径永远是一个完整的文件」成为不变量：
    /// 只有长度校验通过后才 rename 覆盖。历史上直接写目标路径导致失败后留下
    /// 半截二进制，被下游当完整文件打包（用户报的「构建出来的是旧二进制」）。
    pub fn part_path_for(remote_path: &str) -> String {
        part_path_for(remote_path)
    }

    /// 断点续传的起始偏移：取 min(远端已传, 本地大小)。
    ///
    /// 远端 `.part` 可能比本次文件更大（上一次传的是另一个版本），
    /// 直接按远端大小 seek 会越过本地文件末尾 —— 必须夹到本地大小。
    pub fn resume_offset(part_size: Option<u64>, file_size: u64) -> u64 {
        resume_offset(part_size, file_size)
    }

    /// 展开远程路径中的 ~ 为实际路径（使用 SFTP realpath）
    /// openssh sftp-server 支持 ~ 语法；某些嵌入式/受限 sftp-server 不支持，
    /// 此时分两步：realpath(".") 拿到 home 目录，再手工替换 ~ 前缀。
    fn expand_remote_path(sftp: &Sftp, remote_path: &str) -> Result<String, String> {
        let remote_path = remote_path.trim();
        if !remote_path.starts_with('~') {
            return Ok(remote_path.to_string());
        }
        if remote_path == "~" || remote_path.starts_with("~/") {
            // 不能用 realpath("~")：OpenSSH sftp-server 会把它当作当前目录下名为 "~" 的路径，
            // 返回 "/home/user/~" 这类不存在的路径（实测）。SFTP 初始工作目录即用户 home，
            // 所以用 realpath(".") 获取 home 后再拼接。
            let home = sftp
                .realpath(Path::new("."))
                .map_err(|e| format!("展开路径 '{}' 失败: 无法获取 home 目录: {}", remote_path, e))?
                .to_string_lossy()
                .to_string();
            let home = home.trim_end_matches('/');
            let home = if home.is_empty() { "/" } else { home };
            if remote_path == "~" {
                return Ok(home.to_string());
            }
            let rest = remote_path.strip_prefix("~/").unwrap_or("");
            if home == "/" {
                return Ok(format!("/{}", rest));
            }
            return Ok(format!("{}/{}", home, rest));
        }
        Err(format!("不支持 ~user 形式路径: {}", remote_path))
    }
}


/// 上传临时文件路径：`<remote>.part`（见 `SshService::part_path_for`）。
///
/// 单独做成自由函数是为了能被单元测试直接调用，不必构造 `SshService`（它会连库）。
fn part_path_for(remote_path: &str) -> String {
    format!("{}.part", remote_path.trim_end_matches('/'))
}

/// 断点续传起始偏移（见 `SshService::resume_offset`）。
///
/// - 远端无 `.part` → 0（从头传）
/// - `.part` 比本地文件大 → 夹到本地大小（否则 seek 越界，写出来的文件必错）
/// - 否则从 `.part` 长度继续
fn resume_offset(part_size: Option<u64>, file_size: u64) -> u64 {
    match part_size {
        Some(n) => n.min(file_size),
        None => 0,
    }
}

/// 递归统计远端目录下的项目数（含每层子目录与文件；符号链接计 1 项但不跟随）。
fn count_sftp_tree(sftp: &Sftp, path: &Path, depth: u32) -> Result<u64, String> {
    if depth > 32 {
        return Err("目录层级过深（超过 32 层）".to_string());
    }
    let entries = sftp
        .readdir(path)
        .map_err(|e| format!("读取目录失败: {}", e))?;
    let mut total = 0u64;
    for (entry_path, stat) in entries {
        let Some(name) = entry_path.file_name().and_then(|n| n.to_str()) else { continue };
        if name == "." || name == ".." {
            continue;
        }
        total += 1;
        let is_link = matches!(stat.perm, Some(p) if p & 0o170000 == 0o120000);
        if stat.is_dir() && !is_link {
            total += count_sftp_tree(sftp, &entry_path, depth + 1)?;
        }
    }
    Ok(total)
}

/// 递归删除 SFTP 目录：符号链接只 unlink，不跟随目录链接；`.`/`..` 跳过。
fn delete_sftp_tree(sftp: &Sftp, path: &Path) -> Result<(), String> {
    // 根路径自身是符号链接：只 unlink 链接，绝不 readdir 跟随目标目录。
    let root_stat = sftp
        .lstat(path)
        .map_err(|e| format!("读取路径失败: {}", e))?;
    if matches!(root_stat.perm, Some(p) if p & 0o170000 == 0o120000) {
        sftp.unlink(path)
            .map_err(|e| format!("删除符号链接失败: {}", e))?;
        return Ok(());
    }
    let entries = sftp
        .readdir(path)
        .map_err(|e| format!("读取目录失败: {}", e))?;
    for (entry_path, stat) in entries {
        let Some(name) = entry_path.file_name().and_then(|n| n.to_str()) else { continue };
        if name == "." || name == ".." {
            continue;
        }
        let is_link = matches!(stat.perm, Some(p) if p & 0o170000 == 0o120000);
        if stat.is_dir() && !is_link {
            delete_sftp_tree(sftp, &entry_path)?;
        } else {
            sftp.unlink(&entry_path)
                .map_err(|e| format!("删除 {} 失败: {}", entry_path.display(), e))?;
        }
    }
    sftp.rmdir(path)
        .map_err(|e| format!("删除目录失败: {}", e))
}


#[cfg(test)]
mod tests {
    use super::*;

    fn config_with_key(key: Option<&str>) -> SshServerConfig {
        SshServerConfig {
            id: "s1".to_string(),
            name: "test".to_string(),
            host: "127.0.0.1".to_string(),
            port: 22,
            username: "root".to_string(),
            password: Some("pw".to_string()),
            ssh_key_path: key.map(|s| s.to_string()),
        }
    }

    /// 回归用例：数据库里「未配置密钥」存的是空字符串 `''` 而非 NULL。
    /// 空串绝不能被当成有效密钥路径，否则 ssh2 会去打开空路径而报
    /// `Unable to open private key file`，且因为密钥认证先于密码认证，
    /// 配了密码的服务器会永远走不到密码分支。
    // ============ 上传续传回归（2026-12-16） ============

    /// `.part` 命名绝不能把目标路径本身当临时文件 —— 那是「失败留下半截二进制」的根源。
    #[test]
    fn part_path_is_distinct_from_target() {
        assert_eq!(part_path_for("/opt/app/app.jar"), "/opt/app/app.jar.part");
        assert_ne!(part_path_for("/opt/app/app.jar"), "/opt/app/app.jar");
        // 结尾斜杠不应产生 "..part"
        assert_eq!(part_path_for("/opt/app/"), "/opt/app.part");
    }

    /// 续传偏移必须夹到本地文件大小。
    ///
    /// 反例：远端 `.part` 是上一次传的**更大**文件残留（比如换版本），
    /// 按远端大小 seek 会越过本地末尾，写出来的内容必然错位。
    #[test]
    fn resume_offset_never_exceeds_local_size() {
        assert_eq!(resume_offset(None, 1000), 0);
        assert_eq!(resume_offset(Some(0), 1000), 0);
        assert_eq!(resume_offset(Some(400), 1000), 400);
        assert_eq!(resume_offset(Some(1000), 1000), 1000, "已传完 → 无需再写");
        assert_eq!(
            resume_offset(Some(5000), 1000),
            1000,
            "远端 .part 比本地大时必须夹到本地大小，否则 seek 越界"
        );
    }

    /// 空文件不应卡在续传分支里。
    #[test]
    fn empty_file_has_zero_resume() {
        assert_eq!(resume_offset(Some(0), 0), 0);
        assert_eq!(resume_offset(None, 0), 0);
    }

    #[test]
    fn empty_ssh_key_path_is_treated_as_unset() {
        assert_eq!(usable_key_path(&config_with_key(None)), None);
        assert_eq!(usable_key_path(&config_with_key(Some(""))), None);
        assert_eq!(usable_key_path(&config_with_key(Some("   "))), None);
        assert_eq!(usable_key_path(&config_with_key(Some("\t\n"))), None);
    }

    #[test]
    fn real_ssh_key_path_is_preserved() {
        assert_eq!(
            usable_key_path(&config_with_key(Some("/Users/me/.ssh/id_ed25519_github"))),
            Some("/Users/me/.ssh/id_ed25519_github")
        );
        // 首尾空白应被去掉，避免把 " /path " 当成一个不存在的相对路径
        assert_eq!(
            usable_key_path(&config_with_key(Some("  /Users/me/.ssh/id_rsa  "))),
            Some("/Users/me/.ssh/id_rsa")
        );
    }

    /// 回归：删除指向目录的符号链接只能 unlink 链接本身，绝不能递归清空目标目录；
    /// 递归下载也必须拒绝跟随根符号链接。
    /// 依赖本地隔离 sshd（127.0.0.1:22222 + /tmp/term-sshd/client_key）；环境不存在时跳过。
    #[test]
    #[cfg(unix)]
    fn deleting_directory_symlink_never_touches_target() {
        let key = Path::new("/tmp/term-sshd/client_key");
        if !key.exists() {
            eprintln!("skip: 本地隔离 sshd 密钥不存在");
            return;
        }
        let addr = "127.0.0.1:22222".parse().unwrap();
        if TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500)).is_err() {
            eprintln!("skip: 本地隔离 sshd 未监听 127.0.0.1:22222");
            return;
        }
        let user = std::env::var("USER").unwrap_or_else(|_| "fufy".to_string());
        let svc = SshService::new();
        let cfg = SshServerConfig {
            id: format!("sftp-symlink-test-{}", std::process::id()),
            name: "sftp-symlink-test".to_string(),
            host: "127.0.0.1".to_string(),
            port: 22222,
            username: user,
            password: None,
            ssh_key_path: Some(key.to_string_lossy().to_string()),
        };
        if let Err(e) = svc.connect(&cfg) {
            eprintln!("skip: 连接本地隔离 sshd 失败: {}", e);
            return;
        }

        let root = format!("/tmp/supertool-sftp-symlink-test-{}", std::process::id());
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(format!("{}/victim", root)).unwrap();
        std::fs::write(format!("{}/victim/important.txt", root), "PRECIOUS").unwrap();
        let link = format!("{}/victim-link", root);
        std::os::unix::fs::symlink("victim", &link).unwrap();

        // 即使调用方错误地传入 is_dir=true，也必须只 unlink 根链接。
        let result = svc.delete_remote_path(&cfg.id, &link, true);
        assert!(result.is_ok(), "删除目录符号链接应成功: {:?}", result);
        assert!(
            std::fs::symlink_metadata(&link).is_err(),
            "链接本身必须被删除"
        );
        assert_eq!(
            std::fs::read_to_string(format!("{}/victim/important.txt", root)).unwrap(),
            "PRECIOUS",
            "目标目录里的真实文件绝不能被触碰"
        );

        // 递归下载遇到根符号链接必须拒绝，且不得在本地创建目标目录内容。
        std::os::unix::fs::symlink("victim", &link).unwrap();
        let local = format!("{}/download-link", root);
        let dl = svc.download_dir_recursive(&cfg.id, &link, &local);
        assert!(dl.is_err(), "递归下载根符号链接必须被拒绝");
        assert!(
            !Path::new(&local).join("important.txt").exists(),
            "不得跟随根符号链接下载目标内容"
        );
        let _ = svc.delete_remote_path(&cfg.id, &link, false);
        let _ = std::fs::remove_dir_all(&root);
    }

}
