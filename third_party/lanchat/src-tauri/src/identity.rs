use mac_address::get_mac_address;
use uuid::Uuid;

/// 解析本机稳定的设备 ID。
///
/// ## 为什么不能只靠 MAC（2026-12-04 实测）
///
/// `mac_address::get_mac_address()` 在 SuperTool 里恒返回占位值
/// `02:00:00:00:00:00`，而同机原版 lanchat.app 能取到真实 MAC。
/// 根因：macOS 15+ 的「本地网络」权限**绑定代码签名**，SuperTool 是
/// adhoc 签名（无 Team ID），系统不会授权，读网卡底层信息被脱敏。
/// 这不是代码能绕过的（需要 Apple 开发者证书正式签名）。
///
/// ## 后果有多严重
///
/// 占位值会出现在**每一台机器**上 → 大家 device_id 相同 →
/// 互相认为"对方就是我自己" → 永远发现不了彼此（peers 表恒空）。
///
/// ## 现在的策略：按可靠性分层，取第一个可用值
///
/// 1. 真实 MAC（有正式签名的环境仍优先用它，保持与原版兼容）
/// 2. macOS 硬件 UUID（`IOPlatformUUID`）：稳定，重装系统才变
/// 3. 主机名（`hostname`）：次稳定，改主机名会变
/// 4. 随机 UUID（极端兜底，至少保证唯一性）
///
/// 前三者都是"每台机器不同且重启不变"，足以支撑局域网发现。
pub fn resolve_device_id() -> String {
    // 第 1 层：真实 MAC（排除占位/全零/全同字符这些无效值）
    if let Ok(Some(mac)) = get_mac_address() {
        let candidate = normalize_device_id(&mac.to_string());
        if is_usable_mac(&candidate) {
            return candidate;
        }
    }

    // 第 2 层：macOS 硬件 UUID（最稳的系统级标识）
    if let Some(hw) = read_platform_uuid() {
        let normalized = normalize_device_id(&hw);
        if !normalized.is_empty() {
            // 转成 MAC 风格便于与原格式共存：取 UUID 的哈希前 12 位十六进制
            return mac_style_from_seed(&normalized);
        }
    }

    // 第 3 层：主机名
    if let Ok(host) = std::env::var("HOSTNAME").or_else(|_| {
        std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string())
    }) {
        if !host.trim().is_empty() {
            return mac_style_from_seed(host.trim());
        }
    }

    // 第 4 层：随机兜底
    format!("uuid_{}", Uuid::new_v4())
}

/// MAC 是否"可用作身份"：排掉占位、全零、全同字符。
///
/// 实测 macOS 的占位值是 `02:00:00:00:00:00`（mac_address crate 的返回），
/// 而 `ff:ff:ff:ff:ff:ff` 这类广播地址同样不能当身份。
fn is_usable_mac(normalized: &str) -> bool {
    if !is_mac_device_id(normalized) {
        return false;
    }
    let compact: String = normalized.chars().filter(|c| *c != ':').collect();
    if compact == "000000000000" || compact == "020000000000" {
        return false;
    }
    let first = &compact[0..1];
    if compact.chars().all(|c| c.to_string() == *first) {
        return false;
    }
    true
}

/// 读 macOS 硬件 UUID（IOPlatformUUID）。
///
/// 用 `ioreg` 而非系统 API：Tauri app 可正常执行系统命令，
/// 而 IOPlatformExpertDevice 的属性需要 IOKit 绑定，加依赖不值得。
#[cfg(target_os = "macos")]
fn read_platform_uuid() -> Option<String> {
    let out = std::process::Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(rest) = line.split("IOPlatformUUID").nth(1) {
            // 行格式：`"IOPlatformUUID" = "6376D289-..."`
            // 先按 '=' 切成键值，再剥掉空白与引号，避免把 `= "` 混进种子。
            let v = rest
                .split('=')
                .nth(1)
                .unwrap_or(rest)
                .trim()
                .trim_matches('"')
                .trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

#[cfg(not(target_os = "macos"))]
fn read_platform_uuid() -> Option<String> {
    None
}

/// 把任意稳定字符串转成 MAC 风格的 12 位十六进制 ID。
///
/// 为什么保持 MAC 格式：lanchat 的 `mdns_instance_name`、协议字段、
/// 前端展示都按 MAC 风格处理（`is_mac_device_id` 会校验冒号数量）。
/// 保持同格式可以让这些既有逻辑零改动，且与原版设备能共存。
fn mac_style_from_seed(seed: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(6).map(|b| format!("{:02x}", b)).collect();
    // 组成 aa:bb:cc:dd:ee:ff
    hex.as_bytes()
        .chunks(2)
        .map(|c| std::str::from_utf8(c).unwrap_or("00"))
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(test)]
pub fn normalize_mac(input: &str) -> String {
    normalize_device_id(input)
}

pub fn normalize_device_id(input: &str) -> String {
    let trimmed = input.trim().to_lowercase();
    let compact: String = trimmed
        .chars()
        .filter(|ch| *ch != ':' && *ch != '-')
        .collect();
    if compact.len() == 12 && compact.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return compact
            .as_bytes()
            .chunks(2)
            .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(":");
    }
    trimmed
}

pub fn is_mac_device_id(input: &str) -> bool {
    let normalized = normalize_device_id(input);
    let compact: String = normalized.chars().filter(|ch| *ch != ':').collect();
    normalized.matches(':').count() == 5
        && compact.len() == 12
        && compact.chars().all(|ch| ch.is_ascii_hexdigit())
}

/// 决定档案里最终使用的 device_id。
///
/// 2026-12-04 修正：原实现只在 `resolved` 是合法 MAC 时才迁移，
/// 而占位值 `02:00:00:00:00:00` **本身就能通过 `is_mac_device_id`**，
/// 于是它一直被当成"合法身份"保留，永远迁不出去。
///
/// 新规则：
/// - `resolved` 是**可用**身份 → 采用（真实 MAC 或硬件 UUID 派生值）
/// - 否则若 `stored` **不可用**（占位/全零）→ 也要换成 resolved，避免全网同身份
/// - 其余保留 stored（尊重用户既有稳定身份）
pub fn resolve_profile_device_id(stored: &str, resolved: &str) -> String {
    let stored = normalize_device_id(stored);
    let resolved = normalize_device_id(resolved);

    // 解析出可用身份：直接采用
    if is_usable_mac(&resolved) && stored != resolved {
        return resolved;
    }
    // 存的本身是废值：换成 resolved 的任何非空值
    if !is_usable_mac(&stored) && !resolved.is_empty() {
        return resolved;
    }
    stored
}

#[cfg(test)]
pub fn device_id_from_mac(input: &str) -> String {
    normalize_mac(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_stable_device_id_from_raw_mac() {
        let first = device_id_from_mac("AA:BB:CC:DD:EE:FF");
        let second = device_id_from_mac("aa-bb-cc-dd-ee-ff");

        assert_eq!(first, second);
        assert_eq!("aa:bb:cc:dd:ee:ff", first);
    }

    #[test]
    fn normalizes_mac_addresses_before_use() {
        assert_eq!(
            normalize_mac("AA-BB-CC-DD-EE-FF"),
            normalize_mac("aa:bb:cc:dd:ee:ff")
        );
    }

    #[test]
    fn migrates_existing_non_mac_profile_id_to_real_mac() {
        assert_eq!(
            "aa:bb:cc:dd:ee:ff",
            resolve_profile_device_id("uuid_old-install-id", "AA-BB-CC-DD-EE-FF")
        );
        assert_eq!(
            "aa:bb:cc:dd:ee:ff",
            resolve_profile_device_id("old-derived-device-id", "aa:bb:cc:dd:ee:ff")
        );
    }

    /// ★ 核心回归：占位 MAC 必须被判为不可用。
    ///
    /// 2026-12-04 实测：adhoc 签名的 app 在 macOS 15+ 读不到真实 MAC，
    /// `mac_address` 恒返回 `02:00:00:00:00:00`。若把它当身份，
    /// **全网设备 ID 相同** → 互相认为"是自己" → 永远发现不了对方。
    #[test]
    fn placeholder_mac_is_rejected() {
        assert!(!is_usable_mac("02:00:00:00:00:00"), "占位值必须被拒");
        assert!(!is_usable_mac("00:00:00:00:00:00"), "全零必须被拒");
        assert!(!is_usable_mac("ff:ff:ff:ff:ff:ff"), "全同字符必须被拒");
        assert!(is_usable_mac("4a:cb:a2:9e:74:4c"), "真实 MAC 必须被接受");
    }

    /// 真机断言：resolve_device_id 必须给出**可用且唯一**的值。
    ///
    /// 这条直接对当前机器跑：若哪天分层兜底失效又退回占位值，会立刻红。
    #[test]
    fn resolve_device_id_is_usable_on_this_machine() {
        let id = resolve_device_id();
        assert!(!id.is_empty(), "device_id 不能为空");
        assert_ne!(id, "02:00:00:00:00:00", "绝不能返回占位值（会让全网同身份）");
        if is_mac_device_id(&id) {
            assert!(is_usable_mac(&id), "MAC 形式但不可用: {}", id);
        }
    }

    /// macOS 硬件 UUID 必须能读到（分层策略的关键兜底）。
    #[cfg(target_os = "macos")]
    #[test]
    fn platform_uuid_is_readable() {
        let uuid = read_platform_uuid();
        assert!(uuid.is_some(), "macOS 上应能读到 IOPlatformUUID");
        let uuid = uuid.unwrap();
        assert!(uuid.len() >= 32, "UUID 长度异常: {}", uuid);
        // 不应含 shell 输出里的引号/等号残留
        assert!(!uuid.contains('"'), "UUID 不应含引号: {}", uuid);
        assert!(!uuid.contains('='), "UUID 不应含等号: {}", uuid);
    }

    /// 同一台机器多次调用必须给出**相同**的 device_id（稳定性）。
    #[test]
    fn device_id_is_stable_across_calls() {
        let a = resolve_device_id();
        let b = resolve_device_id();
        assert_eq!(a, b, "同一台机器的 device_id 必须稳定，不能每次变");
    }

    #[test]
    fn keeps_stored_mac_when_runtime_unavailable() {
        // 语义已变更（2026-12-04）：存的是**可用** MAC 时，即使解析不出
        // 新身份也要保留它 —— 尊重既有稳定身份，不做无意义迁移。
        assert_eq!(
            "4a:cb:a2:9e:74:4c",
            resolve_profile_device_id("4a:cb:a2:9e:74:4c", "uuid_runtime-fallback")
        );
    }

    /// ★ 占位值必须能被迁出（这是"全网同身份"的直接成因）。
    #[test]
    fn placeholder_stored_id_is_migrated_out() {
        // 存占位值 + 解析出硬件 UUID 派生值 → 迁移
        assert_eq!(
            "7d:d4:d5:b3:8d:99",
            resolve_profile_device_id("02:00:00:00:00:00", "7d:d4:d5:b3:8d:99")
        );
        // 存占位值 + 只有 uuid 兜底 → 也要迁（否则永远同身份）
        assert_eq!(
            "uuid_abc",
            resolve_profile_device_id("02:00:00:00:00:00", "uuid_abc")
        );
        // 全零同样迁出
        assert_eq!(
            "uuid_xyz",
            resolve_profile_device_id("00:00:00:00:00:00", "uuid_xyz")
        );
    }
}
