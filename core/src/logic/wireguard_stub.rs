//! WireGuard 的**非 Unix 平台 stub**。
//!
//! 为什么需要（2026-11-26）：真实的 `wireguard.rs` 深度依赖 Unix 专有机制：
//! - `std::os::unix::io::{AsRawFd, FromRawFd, RawFd}`
//! - `tokio::net::UnixListener`（接收 SCM_RIGHTS 传入的 TUN fd）
//! - `libc::close` 等
//!
//! 这些在 Windows 上不存在，因此 `core` **无法在 Windows 上编译**。此前
//! CLAUDE.md 声称「Windows 可编译」是不准确的（只门控了 `wireguard_tunnel`，
//! 漏了 `wireguard` 本身）。
//!
//! 本文件提供与真实模块**同名同签名**的 API，让 Windows 版能编译、能启动、
//! 其余功能正常；WireGuard 连接会明确返回「当前平台不支持」，而不是让整个
//! 应用编不过。
//!
//! ## 要真正支持 Windows WireGuard 需要什么
//!
//! 需要改用 **WinTun**（`wintun.dll`）：Windows 没有 `/dev/tun` 也没有
//! SCM_RIGHTS，TUN 适配器通过 WinTun 的 session API 创建，fd 传递机制不存在
//! （同一进程直接持有 session 句柄即可，无需辅助进程）。这是一项独立工程，
//! 不是给现有代码加 `cfg` 就能解决的。

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// 与真实模块一致的 WG 状态结构（stub 下恒为 disconnected）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WireGuardStatus {
    pub connected: bool,
    #[serde(rename = "configId")]
    pub config_id: Option<String>,
    #[serde(rename = "configName")]
    pub config_name: Option<String>,
    pub state: String,
    pub log: Vec<String>,
    #[serde(rename = "connectedSince")]
    pub connected_since: Option<String>,
    #[serde(rename = "bytesSent")]
    pub bytes_sent: u64,
    #[serde(rename = "bytesReceived")]
    pub bytes_received: u64,
    #[serde(rename = "latestHandshake")]
    pub latest_handshake: Option<String>,
    #[serde(rename = "tunIp")]
    pub tun_ip: Option<String>,
    #[serde(rename = "peerEndpoint")]
    pub peer_endpoint: Option<String>,
}

impl WireGuardStatus {
    pub fn new() -> Self {
        Self {
            state: "disconnected".to_string(),
            log: Vec::new(),
            ..Default::default()
        }
    }
}

/// 与真实模块一致的解析结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParsedWgConfig {
    pub name: String,
    pub private_key: String,
    pub public_key: String,
    pub address: String,
    pub dns: Option<String>,
    pub mtu: Option<i64>,
    pub peer_public_key: String,
    pub peer_endpoint: String,
    pub peer_allowed_ips: String,
    pub peer_persistent_keepalive: Option<i64>,
    pub preshared_key: Option<String>,
}

/// Windows 上升级版会禁用一切操作，但保留 API 形态让调用方无需 `cfg`。
pub struct WireGuardManager {
    status: Arc<Mutex<WireGuardStatus>>,
}

impl Default for WireGuardManager {
    fn default() -> Self {
        Self::new()
    }
}

const UNSUPPORTED: &str =
    "当前平台不支持 WireGuard 连接（需要 Unix 的 TUN 设备与 fd 传递机制；Windows 需改用 WinTun，尚未实现）";

impl WireGuardManager {
    pub fn new() -> Self {
        let mut st = WireGuardStatus::new();
        st.log.push(UNSUPPORTED.to_string());
        Self {
            status: Arc::new(Mutex::new(st)),
        }
    }

    /// 密钥生成是纯密码学运算，跨平台可用——但需要 x25519 实现。
    /// stub 里不引入额外依赖，直接返回不支持（UI 上该按钮会给出明确提示）。
    pub fn generate_keypair(&self) -> Result<(String, String), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn public_key_from_private(_private_key_b64: &str) -> Result<String, String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn get_status(&self) -> WireGuardStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn connect(
        &self,
        _config_id: &str,
        _config_name: &str,
        _private_key_b64: &str,
        _peer_public_key_b64: &str,
        _peer_endpoint: &str,
        _preshared_key_b64: Option<&str>,
        _address: Option<&str>,
        _mtu: Option<i64>,
        _peer_allowed_ips: Option<&str>,
        _dns: Option<&str>,
    ) -> Result<bool, String> {
        log::warn!("[WG] {}", UNSUPPORTED);
        if let Ok(mut st) = self.status.lock() {
            st.state = "disconnected".to_string();
            st.connected = false;
            st.log.push(UNSUPPORTED.to_string());
        }
        Err(UNSUPPORTED.to_string())
    }

    pub fn reset_state_if_connecting(&self) {
        if let Ok(mut st) = self.status.lock() {
            if st.state == "connecting" {
                st.state = "disconnected".to_string();
            }
        }
    }

    pub async fn disconnect(&self) -> Result<(), String> {
        self.disconnect_inner("用户主动断开").await
    }

    pub async fn disconnect_inner(&self, _reason: &str) -> Result<(), String> {
        if let Ok(mut st) = self.status.lock() {
            st.state = "disconnected".to_string();
            st.connected = false;
        }
        Ok(())
    }

    /// 解析 `.conf` 是纯文本处理，跨平台可用 —— 这里给出简化实现，
    /// 让 Windows 用户至少能导入配置（只读用途）。
    pub fn parse_conf(content: &str, name: &str) -> Result<ParsedWgConfig, String> {
        let mut out = ParsedWgConfig {
            name: name.to_string(),
            ..Default::default()
        };
        let mut section = String::new();
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].to_lowercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match (section.as_str(), k) {
                ("interface", "PrivateKey") => out.private_key = v.to_string(),
                ("interface", "Address") => out.address = v.to_string(),
                ("interface", "DNS") => out.dns = Some(v.to_string()),
                ("interface", "MTU") => out.mtu = v.parse().ok(),
                ("peer", "PublicKey") => out.peer_public_key = v.to_string(),
                ("peer", "Endpoint") => out.peer_endpoint = v.to_string(),
                ("peer", "AllowedIPs") => out.peer_allowed_ips = v.to_string(),
                ("peer", "PresharedKey") => out.preshared_key = Some(v.to_string()),
                ("peer", "PersistentKeepalive") => {
                    out.peer_persistent_keepalive = v.parse().ok()
                }
                _ => {}
            }
        }
        if out.private_key.is_empty() {
            return Err("配置缺少 PrivateKey".to_string());
        }
        Ok(out)
    }
}

/// Windows 上没有「免密提权辅助进程」这回事（TUN 由 WinTun 直接创建）。
pub fn is_passwordless_installed() -> bool {
    false
}

pub async fn install_passwordless() -> Result<(), String> {
    Err(UNSUPPORTED.to_string())
}

pub async fn uninstall_passwordless() -> Result<(), String> {
    Ok(())
}
