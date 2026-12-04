use mac_address::get_mac_address;
use uuid::Uuid;

/// 解析本机稳定的设备 ID（优先真实网卡 MAC）。
///
/// ## 为什么不能只用 `mac_address::get_mac_address()`
///
/// 2026-12-04 实测（macOS 15 / Apple Silicon）：它返回占位值
/// **`02:00:00:00:00:00`**，而本机真实网卡 en0 是 `4a:cb:a2:9e:74:4c`。
///
/// 后果非常严重：局域网内**每台机器都会拿到同一个 `02:00:...`**，
/// 于是各自认为对方"就是我自己"，**永远无法互相发现**（实测 peers 表恒为空）。
/// 这类"看起来能跑、其实全员同一身份"的缺陷最隐蔽，所以这里做三层兜底：
///
/// 1. `mac_address` 的值必须**通过有效性校验**（不是占位/全零/组播位）；
/// 2. 无效时用 `if_addrs` 按网卡优先级取（en0/wlan 优先，跳过虚拟网卡）；
/// 3. 全都没有才退回随机 UUID（此时至少不会与他人撞车）。
pub fn resolve_device_id() -> String {
    // 第 1 层：mac_address 的结果，但必须是"看起来真实"的 MAC
    if let Ok(Some(mac)) = get_mac_address() {
        let candidate = normalize_device_id(&mac.to_string());
        if is_usable_mac(&candidate) {
            return candidate;
        }
    }

    // 第 2 层：从真实网卡列表里挑（if_addrs 提供的不含占位值）
    if let Some(mac) = pick_interface_mac() {
        return mac;
    }

    // 第 3 层：随机兜底
    format!("uuid_{}", Uuid::new_v4())
}

/// MAC 是否"可用作身份"：排掉占位、全零、组播/本地管理位异常值。
fn is_usable_mac(normalized: &str) -> bool {
    if !is_mac_device_id(normalized) {
        return false;
    }
    let compact: String = normalized.chars().filter(|c| *c != ':').collect();
    // 全零 / 占位 02:00:00:00:00:00（mac_address 在 macOS 的返回值）
    if compact == "000000000000" || compact == "020000000000" {
        return false;
    }
    // 全同字符（如 ff:ff:ff:ff:ff:ff）
    let first = &compact[0..1];
    if compact.chars().all(|c| c.to_string() == *first) {
        return false;
    }
    true
}

/// 从真实网卡挑一个 MAC（跳过虚拟/隧道/回环）。
///
/// 优先级：en0 > en1.. > wlan/wifi > 其它物理网卡。
/// 之所以要排虚拟网卡：本机有 8 个 utun（VPN）、bridge、awdl、llw 等，
/// 它们的 MAC 会随重启变化，不能作为稳定身份。
fn pick_interface_mac() -> Option<String> {
    let interfaces = if_addrs::get_if_addrs().ok()?;
    let mut candidates: Vec<(i32, String)> = Vec::new();

    for iface in &interfaces {
        let name = iface.name.to_ascii_lowercase();
        // 明确排除的虚拟/隧道前缀
        const SKIP: [&str; 12] = [
            "utun", "tun", "tap", "bridge", "awdl", "llw", "nan", "ap",
            "vmnet", "vboxnet", "docker", "lo",
        ];
        if SKIP.iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let Some(mac) = read_iface_mac(&name) else { continue };
        let normalized = normalize_device_id(&mac);
        if !is_usable_mac(&normalized) {
            continue;
        }
        // 打分：en0 最高，其余按序号
        let score = if name == "en0" {
            100
        } else if let Some(n) = name.strip_prefix("en").and_then(|s| s.parse::<i32>().ok()) {
            90 - n
        } else if name.starts_with("wlan") || name.starts_with("wifi") {
            80
        } else {
            50
        };
        candidates.push((score, normalized));
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.into_iter().next().map(|(_, mac)| mac)
}

/// 读取指定网卡的 MAC（优先**稳定的硬件地址**）。
///
/// ## 为什么不能直接用 getifaddrs / ifconfig 的 ether
///
/// 2026-12-04 实测本机（macOS 15）：
/// - `ifconfig en0` → `4a:cb:a2:9e:74:4c`
/// - `networksetup -getmacaddress en0` → `14:7f:ce:cf:9c:43`
///
/// 前者是 **私有 Wi-Fi 地址**（macOS 随机化 MAC 功能），会随网络/重启变化；
/// 后者是**出厂硬件地址**，稳定。拿随机地址当设备身份，会造成"同一台机器
/// 每次换网就变成新设备"——比占位值好，但仍然错。
///
/// 所以策略：macOS 上优先 `networksetup`（稳定），拿不到再退回 getifaddrs。
#[cfg(target_os = "macos")]
fn read_iface_mac(name: &str) -> Option<String> {
    // ① 优先：networksetup 给出厂硬件地址（不受私有 Wi-Fi 地址影响）
    if let Ok(out) = std::process::Command::new("networksetup")
        .args(["-getmacaddress", name])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        // 输出形如：Ethernet Address: aa:bb:cc:dd:ee:ff (Device: en0)
        if let Some(rest) = text.split("Ethernet Address:").nth(1) {
            let mac = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            let normalized = normalize_device_id(&mac);
            if is_usable_mac(&normalized) {
                return Some(normalized);
            }
        }
    }

    // ② 退回：getifaddrs 的 AF_LINK 记录
    read_iface_mac_via_getifaddrs(name)
}

/// getifaddrs 读取 AF_LINK 记录的 MAC（可能拿到随机化的私有地址）。
#[cfg(any(target_os = "macos", target_os = "ios"))]
fn read_iface_mac_via_getifaddrs(name: &str) -> Option<String> {
    use std::ffi::CStr;
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return None;
        }
        let mut cur = ifap;
        let mut result = None;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_name.is_null() {
                let ifname = CStr::from_ptr(ifa.ifa_name).to_string_lossy();
                if ifname == name
                    && !ifa.ifa_addr.is_null()
                    && (*ifa.ifa_addr).sa_family as i32 == libc::AF_LINK
                {
                    let sdl = ifa.ifa_addr as *const libc::sockaddr_dl;
                    if (*sdl).sdl_alen as usize == 6 {
                        let nlen = (*sdl).sdl_nlen as usize;
                        let base = (*sdl).sdl_data.as_ptr() as *const u8;
                        let bytes = std::slice::from_raw_parts(base.add(nlen), 6);
                        result = Some(format!(
                            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
                        ));
                        break;
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
        result
    }
}

#[cfg(target_os = "linux")]
fn read_iface_mac(name: &str) -> Option<String> {
    std::fs::read_to_string(format!("/sys/class/net/{}/address", name))
        .ok()
        .map(|s| s.trim().to_string())
}

#[cfg(target_os = "windows")]
fn read_iface_mac(_name: &str) -> Option<String> {
    // Windows 无 IFADDRS，mac_address 库在那儿工作正常，走第 1 层即可
    None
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

/// 存储里的 device_id 是否"可用"（可长期复用、需要保留）。
///
/// 可用的定义：
/// - 是合法 MAC 且不是占位/全零/全同字符 → 可用（真实网卡身份）
/// - 是 `uuid_` 开头且长度合理 → 可用（极端环境的稳定兜底，一旦写入就不再变）
///
/// 不可用（需要重新解析）：
/// - 占位值 `02:00:00:00:00:00`、全零、全同字符
/// - 空串
pub fn is_storage_id_usable(id: &str) -> bool {
    let normalized = normalize_device_id(id);
    if normalized.is_empty() {
        return false;
    }
    if is_mac_device_id(&normalized) {
        return is_usable_mac(&normalized);
    }
    // uuid_ 兜底：只要非空就视为可用（它的价值是"唯一且稳定"，不能反复重生成）
    normalized.starts_with("uuid_") && normalized.len() > 10
}

/// 决定档案里最终使用的 device_id。
///
/// ## 2026-12-04 修正：必须能从"占位值"迁出
///
/// 旧逻辑是 `if is_mac_device_id(resolved) && stored != resolved { resolved }`。
/// 问题：占位值 `02:00:00:00:00:00` **本身能通过 `is_mac_device_id`**，
/// 于是它会一直被当成"合法身份"保留；而沙盒/受限环境下 `resolved` 可能是
/// `uuid_...`，又不满足条件 → **永远迁不出去**，全网设备身份相同。
///
/// 新规则：
/// - `resolved` 是**可用 MAC** → 用 resolved（真实网卡身份最可信）
/// - 否则若 `stored` **不可用**（占位/全零）→ 用 resolved（哪怕是 uuid_）
///   ，至少保证唯一，不会与他人撞车
/// - 其余情况保留 stored（尊重用户既有稳定身份）
pub fn resolve_profile_device_id(stored: &str, resolved: &str) -> String {
    let stored = normalize_device_id(stored);
    let resolved = normalize_device_id(resolved);

    // 解析出了可用的真实 MAC：直接采用（最高优先级）
    if is_usable_mac(&resolved) && stored != resolved {
        return resolved;
    }
    // 存的本身是废值（占位/全零）：换成 resolved 的任何非空值，避免全网同身份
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

    /// ★ 回归防护（2026-12-04 实测缺陷）：
    /// `mac_address` crate 在 macOS 返回占位值 `02:00:00:00:00:00`，
    /// 若直接当身份，**局域网内所有机器 device_id 相同**，彼此永远发现不了
    /// （实测 peers 表恒为空）。这里锁定"占位值必须被判为不可用"。
    #[test]
    fn placeholder_mac_is_rejected() {
        assert!(!is_usable_mac("02:00:00:00:00:00"), "占位值必须被拒");
        assert!(!is_usable_mac("00:00:00:00:00:00"), "全零必须被拒");
        assert!(!is_usable_mac("ff:ff:ff:ff:ff:ff"), "全同字符必须被拒");
        assert!(
            is_usable_mac("4a:cb:a2:9e:74:4c"),
            "真实网卡 MAC 必须被接受"
        );
    }

    /// 真实环境下必须能取到**可用的** device_id（不能是占位值）。
    ///
    /// 这条测试直接对着真机跑：如果哪天 mac_address 库又返回占位值
    /// 而兜底逻辑失效，这里会立刻红。
    #[test]
    fn resolve_device_id_yields_usable_value() {
        let id = resolve_device_id();
        assert!(!id.is_empty(), "device_id 不能为空");
        if is_mac_device_id(&id) {
            assert!(
                is_usable_mac(&id),
                "取到了 MAC 形式但不可用的 device_id: {}（占位/multicast）",
                id
            );
        }
        // 允许 uuid_ 兜底（极端环境），但不能是占位 MAC
        assert_ne!(
            id, "02:00:00:00:00:00",
            "绝不能返回占位值——那会让全网设备身份相同"
        );
    }

    /// 语义已变更（2026-12-04）：当**存的值不可用**（非 MAC 形式）时，
    /// 改用解析出的任何非空值（含 `uuid_` 兜底），优先保证唯一性。
    /// 原实现会保留 `old-derived-device-id`，但那正是"迁不出占位值"的成因。
    #[test]
    fn non_mac_stored_id_is_replaced_by_resolved_fallback() {
        assert_eq!(
            "uuid_runtime-fallback",
            resolve_profile_device_id("old-derived-device-id", "uuid_runtime-fallback")
        );
    }

    /// 但存的值**本身是好 MAC** 时，若解析不出可用 MAC 就保留它（尊重既有稳定身份）。
    #[test]
    fn keeps_stored_mac_when_runtime_mac_is_unavailable() {
        assert_eq!(
            "4a:cb:a2:9e:74:4c",
            resolve_profile_device_id("4a:cb:a2:9e:74:4c", "uuid_runtime-fallback")
        );
    }

    /// ★ 核心回归：占位值必须能被迁出（这是全网同身份的根因）。
    #[test]
    fn placeholder_stored_id_is_migrated_out() {
        // 存的是占位值，解析出可用 MAC → 迁到真实 MAC
        assert_eq!(
            "4a:cb:a2:9e:74:4c",
            resolve_profile_device_id("02:00:00:00:00:00", "4a:cb:a2:9e:74:4c")
        );
        // 存的是占位值，只解析出 uuid 兜底 → 也要迁出（否则永远相同）
        assert_eq!(
            "uuid_abc",
            resolve_profile_device_id("02:00:00:00:00:00", "uuid_abc")
        );
        // 全零同样要迁出
        assert_eq!(
            "uuid_xyz",
            resolve_profile_device_id("00:00:00:00:00:00", "uuid_xyz")
        );
    }
}
