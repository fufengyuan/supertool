//! W7 纯逻辑：VPN 配置脱敏与状态解析、大小格式化。

use serde_json::{Value, json};

// ==================== VPN ====================

/// 脱敏配置文本中的 PrivateKey / PresharedKey / 私钥类字段（逐行替换为 ***）。
pub fn redact_vpn_config(text: &str) -> String {
    text.lines().map(|line| {
        let (k, rest) = match line.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (line.trim(), None),
        };
        let secret = k.contains("PrivateKey") || k.contains("PresharedKey")
            || k.contains("Private") || k.to_lowercase().contains("secret") || k.to_lowercase().contains("password");
        if secret && rest.is_some() { format!("{} = ***", k) } else { line.to_string() }
    }).collect::<Vec<_>>().join("\n")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnPeerRow {
    pub id: String, pub name: String, pub interface: String, pub endpoint: String,
    pub status: String, pub bytes_sent: Option<u64>, pub bytes_received: Option<u64>,
    pub latest_handshake: String,
}

impl VpnPeerRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), interface: s("interface"), endpoint: s("endpoint"),
            status: s("status"),
            bytes_sent: v.get("bytesSent").and_then(Value::as_u64),
            bytes_received: v.get("bytesReceived").and_then(Value::as_u64),
            latest_handshake: s("latestHandshake"),
        }
    }
    pub fn status_color(&self) -> u32 {
        match self.status.as_str() {
            "connected" | "active" => 0x10b981,
            "connecting" => 0x5fc8f5,
            "error" => 0xf87171,
            _ => 0x8b99ad,
        }
    }
    /// 读不到流量统计时明确显示 "-"，绝不编造数字。
    pub fn traffic_text(&self) -> String {
        match (self.bytes_sent, self.bytes_received) {
            (Some(s), Some(r)) => format!("↑ {} ↓ {}", format_bytes(s), format_bytes(r)),
            _ => "↑ - ↓ -".into(),
        }
    }
}

// ==================== 通用 ====================

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < UNITS.len() { v /= 1024.0; i += 1; }
    if i == 0 { format!("{} B", bytes) } else { format!("{:.1} {}", v, UNITS[i]) }
}

#[cfg(test)]
mod w7_tests {
    use super::*;

    #[test]
    fn vpn_config_redaction_and_peer_status() {
        let conf = "[Interface]\nAddress = 10.0.0.2/32\nPrivateKey = SUPER_SECRET_PRIVATE_KEY_ABC\n[Peer]\nPresharedKey = PSK_12345\nPublicKey = PUBLIC_OK\nEndpoint = 203.0.113.1:51820\n";
        let red = redact_vpn_config(conf);
        assert!(!red.contains("SUPER_SECRET_PRIVATE_KEY_ABC") && !red.contains("PSK_12345"));
        assert!(red.contains("PrivateKey = ***") && red.contains("PresharedKey = ***"));
        assert!(red.contains("PublicKey = PUBLIC_OK") && red.contains("203.0.113.1:51820"));
        let p = VpnPeerRow::from_value(&json!({"id":"1","name":"demo","status":"connected"}));
        assert_eq!(p.traffic_text(), "↑ - ↓ -");
        assert_eq!(p.status_color(), 0x10b981);
        let p2 = VpnPeerRow::from_value(&json!({"id":"2","name":"demo","status":"active","bytesSent":2048,"bytesReceived":4096}));
        assert_eq!(p2.traffic_text(), "↑ 2.0 KB ↓ 4.0 KB");
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
    }
}
