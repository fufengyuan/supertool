//! WireGuard 隧道的**非 Unix 平台 stub**。
//!
//! 为什么需要它（2026-11-26）：真实的 `wireguard_tunnel.rs` 深度依赖
//! Unix 专有机制——SCM_RIGHTS 传 fd、`libc::read/fcntl/ioctl`、
//! `std::os::unix::net::UnixListener`、boringtun 的 Unix TUN。这些在 Windows
//! 上根本不存在，因此 `core` 之前**无法在 Windows 上编译**（`tauri.conf.json`
//! 却把 msi/nsis 列为打包目标，说明计划支持 Windows）。
//!
//! 本文件提供与真实模块**同名同签名的 API**，让 Windows 版能编译、能启动、
//! 其余功能正常，而 WireGuard 连接会明确返回「当前平台不支持」，
//! 而不是让整个应用编不过或静默失败。
//!
//! 注意：这里刻意保留 `OwnedFd` 形态的签名以匹配调用方——Windows 上
//! `std::os::fd::OwnedFd` 在较新 Rust 中是跨平台的（Windows 也有 fd 抽象），
//! 若目标平台没有该类型，编译期会直接暴露出来，而不是运行时才崩。

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// 与真实模块一致的隧道配置（仅用于承载 JSON，stub 不使用）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelConfig {
    #[serde(rename = "configId")]
    pub config_id: String,
    #[serde(rename = "configName")]
    pub config_name: String,
    #[serde(rename = "privateKey")]
    pub private_key: String,
    #[serde(rename = "peerPublicKey")]
    pub peer_public_key: String,
    #[serde(rename = "peerEndpoint")]
    pub peer_endpoint: String,
    #[serde(rename = "presharedKey")]
    pub preshared_key: Option<String>,
    pub address: Option<String>,
    pub mtu: Option<i64>,
    #[serde(rename = "peerAllowedIPs", default)]
    pub peer_allowed_ips: Option<String>,
    #[serde(default)]
    pub dns: Option<String>,
}

impl TunnelConfig {
    pub fn load(conf_path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(conf_path)
            .map_err(|e| format!("读取配置文件失败: {}", e))?;
        serde_json::from_str(&text).map_err(|e| format!("解析配置失败: {}", e))
    }
}

/// 与真实模块一致的隧道状态（stub 下永远 disconnected）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelStatus {
    pub connected: bool,
    #[serde(rename = "bytesSent")]
    pub bytes_sent: u64,
    #[serde(rename = "bytesReceived")]
    pub bytes_received: u64,
    #[serde(rename = "latestHandshake")]
    pub latest_handshake: Option<String>,
    #[serde(rename = "connectedSince")]
    pub connected_since: Option<String>,
    #[serde(rename = "tunInterface")]
    pub tun_interface: Option<String>,
    #[serde(rename = "routeWarnings")]
    pub route_warnings: Vec<String>,
    #[serde(rename = "endpointRoutes")]
    pub endpoint_routes: Vec<String>,
    pub handshaking: bool,
    #[serde(rename = "handshakeFailed")]
    pub handshake_failed: bool,
    #[serde(rename = "retryCount")]
    pub retry_count: u32,
    #[serde(rename = "linkState")]
    pub link_state: String,
    #[serde(skip)]
    pub shutdown: bool,
    pub log: Vec<String>,
}

impl TunnelStatus {
    pub fn new() -> Self {
        Self {
            connected: false,
            bytes_sent: 0,
            bytes_received: 0,
            latest_handshake: None,
            connected_since: None,
            tun_interface: None,
            route_warnings: Vec::new(),
            endpoint_routes: Vec::new(),
            handshaking: false,
            handshake_failed: false,
            retry_count: 0,
            link_state: "down".to_string(),
            shutdown: false,
            log: Vec::new(),
        }
    }
}

impl Default for TunnelStatus {
    fn default() -> Self {
        Self::new()
    }
}

/// 路由计划（与真实模块一致，stub 只读写 sidecar 文件，不真正加路由）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutePlan {
    #[serde(rename = "routeWarnings", default)]
    pub route_warnings: Vec<String>,
    #[serde(rename = "endpointRoutes", default)]
    pub endpoint_routes: Vec<String>,
}

pub fn route_plan_path(conf_path: &str) -> String {
    format!("{}.routes.json", conf_path)
}

pub fn write_route_plan(sidecar_path: &str, plan: &RoutePlan) {
    if let Ok(text) = serde_json::to_string(plan) {
        let _ = std::fs::write(sidecar_path, text);
    }
}

pub fn read_route_plan(sidecar_path: &str) -> RoutePlan {
    std::fs::read_to_string(sidecar_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// 本平台无 SCM_RIGHTS，无法传递 fd。
pub fn send_fd(_sock: i32, _fd_to_send: i32) -> Result<(), String> {
    Err("当前平台不支持 WireGuard 隧道（需要 Unix 的 fd 传递机制）".to_string())
}

pub fn recv_fd(_sock: i32) -> Result<i32, String> {
    Err("当前平台不支持 WireGuard 隧道（需要 Unix 的 fd 传递机制）".to_string())
}

/// 主进程内运行隧道：本平台不支持，直接返回明确错误。
///
/// 签名与真实模块保持一致的「接收 OwnedFd」形态；`OwnedFd` 在 Windows 上同样存在
/// （Rust 的 std::os::fd 跨平台），因此这里不引入平台专有类型。
pub async fn run_tunnel_in_process(
    _conf: TunnelConfig,
    _route_sidecar_path: &str,
    _tun_fd: std::os::fd::OwnedFd,
    status: Arc<Mutex<TunnelStatus>>,
) -> Result<(), String> {
    const MSG: &str = "当前平台不支持 WireGuard 隧道（仅 macOS / Linux 可用）";
    if let Ok(mut st) = status.lock() {
        st.connected = false;
        st.handshaking = false;
        st.handshake_failed = true;
        st.link_state = "down".to_string();
        st.log.push(MSG.to_string());
    }
    log::warn!("[WG] {}", MSG);
    Err(MSG.to_string())
}
