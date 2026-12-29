//! W7 纯逻辑：VPN 配置脱敏与状态解析、磁盘清理路径安全白/黑名单与大小格式化。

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

// ==================== 磁盘清理 ====================

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < UNITS.len() { v /= 1024.0; i += 1; }
    if i == 0 { format!("{} B", bytes) } else { format!("{:.1} {}", v, UNITS[i]) }
}

/// 危险根路径拒绝清单：系统目录、凭据目录与生产数据库目录一律硬编码禁区，
/// 即使被加入自定义白名单也必须拒绝。
pub fn is_hard_forbidden(path: &str) -> Option<&'static str> {
    let clean = path.trim_end_matches('/');
    if clean.is_empty() { return Some("系统根目录"); }
    let home = dirs::home_dir().map(|h| h.to_string_lossy().trim_end_matches('/').to_string()).unwrap_or_default();
    let exact = [
        "/", "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64", "/boot",
        "/var", "/dev", "/proc", "/sys", "/run", "/opt", "/root", "/home", "/tmp",
    ];
    if exact.contains(&clean) {
        return Some("系统根目录");
    }
    let prefixes = ["/etc/", "/usr/", "/bin/", "/sbin/", "/lib/", "/lib64/", "/boot/", "/var/", "/dev/", "/proc/", "/sys/", "/run/", "/root/"];
    if prefixes.iter().any(|p| clean.starts_with(p)) {
        return Some("系统目录");
    }
    if !home.is_empty() {
        if clean == home || clean.starts_with(&format!("{}/", home)) {
            let rel = clean.strip_prefix(&format!("{}/", home)).unwrap_or("");
            for sensitive in [".ssh", ".gnupg", ".supertool", ".supertool-lite", ".config", ".local", ".aws", ".kube"] {
                if rel == sensitive || rel.starts_with(&format!("{}/", sensitive)) {
                    return Some("凭据/生产数据目录");
                }
            }
            if clean == home {
                return Some("用户家目录");
            }
        }
    }
    None
}

/// 路径校验：仅允许 `/tmp/` 下的隔离子目录，或用户显式加入白名单的非禁区目录。
pub fn validate_scan_path(path: &str, whitelist: &[String]) -> Result<String, String> {
    let p = path.trim();
    if p.is_empty() { return Err("扫描路径不能为空".into()); }
    if p.contains('\0') { return Err("安全拦截：路径包含非法空字节".into()); }
    let clean = std::path::Path::new(p).to_string_lossy().to_string().trim_end_matches('/').to_string();
    if clean.is_empty() { return Err("安全拦截：禁止清理系统根目录 /".into()); }
    if clean.contains("..") { return Err("安全拦截：路径禁止包含 .. 穿越".into()); }
    if let Some(reason) = is_hard_forbidden(&clean) {
        return Err(format!("安全拦截：{}禁区 {}（即使用户添加也拒绝）", reason, clean));
    }
    if clean.starts_with("/tmp/") {
        return Ok(clean);
    }
    if whitelist.iter().any(|w| w.trim_end_matches('/') == clean) {
        return Ok(clean);
    }
    Err(format!("安全拦截：非 /tmp 目录 {} 需先在设置/页面显式加入白名单", clean))
}

/// 用户添加自定义清理目录时的校验（比扫描更严格：必须非禁区、绝对路径、不含 ..）。
pub fn validate_custom_clean_dir(path: &str) -> Result<String, String> {
    let clean = validate_scan_path(path, &[]).unwrap_or_else(|_| path.trim().trim_end_matches('/').to_string());
    if clean.contains("..") { return Err("路径禁止包含 .. 穿越".into()); }
    if !clean.starts_with('/') { return Err("请填写绝对路径".into()); }
    if clean.starts_with("/tmp/") { return Err("/tmp 下目录默认已允许，无需添加白名单".into()); }
    if let Some(reason) = is_hard_forbidden(&clean) {
        return Err(format!("内置禁区拒绝添加：{}（{}）", clean, reason));
    }
    Ok(clean)
}

/// 清理任何非 /tmp 目录需要二次确认并列明将删文件清单。
pub fn needs_non_tmp_second_confirm(path: &str) -> bool {
    !path.trim().trim_end_matches('/').starts_with("/tmp/")
}

pub fn deletion_list_text(items: &[CleanItem]) -> String {
    items.iter().filter(|i| i.checked).map(|i| format!("{}（{}，{}）", i.path, format_bytes(i.size), i.risk.label())).collect::<Vec<_>>().join("\n")
}

/// 防止符号链接逃逸：真实路径必须仍在扫描根内且根本身通过白名单校验。
pub fn canonical_delete_target(root: &str, target: &str, whitelist: &[String]) -> Result<std::path::PathBuf, String> {
    let root_clean = validate_scan_path(root, whitelist)?;
    let target_clean = validate_scan_path(target, whitelist)?;
    let root_canon = std::fs::canonicalize(&root_clean).map_err(|e| format!("无法解析扫描根: {}", e))?;
    let target_canon = std::fs::canonicalize(&target_clean).map_err(|e| format!("无法解析待删路径: {}", e))?;
    if !target_canon.starts_with(&root_canon) {
        return Err("安全拦截：待删路径符号链接逃逸出扫描根".into());
    }
    Ok(target_canon)
}

pub const CLEAN_DIRS_FILE: &str = "lite_clean_dirs.json";

pub fn load_clean_dirs(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(CLEAN_DIRS_FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| validate_custom_clean_dir(p).is_ok())
        .collect()
}

pub fn save_clean_dirs(dir: &std::path::Path, dirs: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let s = serde_json::to_string_pretty(dirs).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(CLEAN_DIRS_FILE), s).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiskLevel { Safe, Caution, Dangerous }

impl RiskLevel {
    pub fn label(&self) -> &'static str {
        match self { RiskLevel::Safe => "安全可清", RiskLevel::Caution => "谨慎确认", RiskLevel::Dangerous => "不建议清理" }
    }
    pub fn color(&self) -> u32 {
        match self { RiskLevel::Safe => 0x10b981, RiskLevel::Caution => 0xf59e0b, RiskLevel::Dangerous => 0xf87171 }
    }
    /// 高风险默认不勾选。
    pub fn default_checked(&self) -> bool { matches!(self, RiskLevel::Safe) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanItem {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub files: usize,
    pub risk: RiskLevel,
    pub checked: bool,
}

pub fn classify_risk(path: &str) -> RiskLevel {
    let p = path.trim_start_matches("/tmp/").to_lowercase();
    if p.contains(".git") || p.contains("src/") || p.contains("supertool") || p.contains("config") {
        RiskLevel::Dangerous
    } else if p.ends_with(".log") || p.contains("cache") || p.contains("tmp") {
        RiskLevel::Safe
    } else {
        RiskLevel::Caution
    }
}

pub fn total_selected_size(items: &[CleanItem]) -> u64 {
    items.iter().filter(|i| i.checked).map(|i| i.size).sum()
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
    }

    #[test]
    fn disk_path_guard_size_risk_and_selection() {
        assert_eq!(validate_scan_path("/tmp/disk-w7-test-abc", &[]).unwrap(), "/tmp/disk-w7-test-abc");
        for bad in ["/", "/etc", "/usr/bin", "/home/fufy", "/home/fufy/.cache", "/tmp/../etc", "/var/log", "/tmp"] {
            assert!(validate_scan_path(bad, &[]).is_err(), "应拒绝危险路径 {}", bad);
        }
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(classify_risk("/tmp/x/app.log"), RiskLevel::Safe);
        assert_eq!(classify_risk("/tmp/x/.git/config"), RiskLevel::Dangerous);
        assert_eq!(classify_risk("/tmp/x/notes.md"), RiskLevel::Caution);
        assert!(!RiskLevel::Dangerous.default_checked() && RiskLevel::Safe.default_checked());
        let items = vec![
            CleanItem { path: "/tmp/a.log".into(), name: "a.log".into(), size: 100, files: 1, risk: RiskLevel::Safe, checked: true },
            CleanItem { path: "/tmp/keep.md".into(), name: "keep.md".into(), size: 999, files: 1, risk: RiskLevel::Dangerous, checked: false },
        ];
        assert_eq!(total_selected_size(&items), 100);
    }

    #[test]
    fn custom_clean_dir_whitelist_persists_and_hard_forbidden_always_rejected() {
        let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/home/fufy"));
        let ssh = home.join(".ssh").to_string_lossy().to_string();
        let prod = home.join(".supertool").to_string_lossy().to_string();
        for bad in ["/", "/etc", "/usr/bin", "/bin", "/lib", "/boot", "/var/lib", &ssh, &prod] {
            assert!(validate_custom_clean_dir(bad).is_err(), "禁区应拒绝 {}", bad);
            assert!(validate_scan_path(bad, &[bad.to_string()]).is_err(), "白名单也不能放行禁区 {}", bad);
        }
        let custom = home.join("Downloads/lite-clean-demo").to_string_lossy().to_string();
        assert!(validate_custom_clean_dir(&custom).is_ok());
        assert!(validate_scan_path(&custom, &[]).is_err(), "未加入白名单应拒绝");
        assert_eq!(validate_scan_path(&custom, &[custom.clone()]).unwrap(), custom);
        assert!(needs_non_tmp_second_confirm(&custom));
        assert!(!needs_non_tmp_second_confirm("/tmp/demo"));
        let dir = std::env::temp_dir().join(format!("lite-clean-cfg-{}", uuid::Uuid::new_v4()));
        save_clean_dirs(&dir, &[custom.clone()]).unwrap();
        assert_eq!(load_clean_dirs(&dir), vec![custom.clone()]);
        // 篡改持久化文件塞入禁区时加载阶段也会被过滤
        std::fs::write(dir.join(CLEAN_DIRS_FILE), serde_json::json!(["/etc", ssh, custom]).to_string()).unwrap();
        assert_eq!(load_clean_dirs(&dir), vec![custom]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deletion_list_and_canonical_escape_guard() {
        let items = vec![
            CleanItem { path: "/tmp/a.log".into(), name: "a.log".into(), size: 100, files: 1, risk: RiskLevel::Safe, checked: true },
            CleanItem { path: "/tmp/keep.md".into(), name: "keep.md".into(), size: 999, files: 1, risk: RiskLevel::Dangerous, checked: false },
        ];
        let text = deletion_list_text(&items);
        assert!(text.contains("/tmp/a.log") && !text.contains("/tmp/keep.md"));
        let root = std::env::temp_dir().join(format!("lite-canon-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let inside = root.join("a.log");
        std::fs::write(&inside, b"x").unwrap();
        assert!(canonical_delete_target(root.to_str().unwrap(), inside.to_str().unwrap(), &[]).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
