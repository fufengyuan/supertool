//! 用户登录二次验证（TOTP，RFC 6238）的算法层。
//!
//! # 为什么不能直接复用 `logic::mfa::generate_totp`
//!
//! 那个方法是给「第三方服务器凭据」用的，只返回**当前时间步**的动态码。
//! 登录校验需要的是「**验证用户输入的码是否正确**」，必须允许时间漂移：
//! 用户手机时钟与服务端可能差几十秒，严格按当前步校验会导致大量误拒。
//! 故本模块实现 `verify` 并支持 ±1 步窗口。
//!
//! # 安全要点
//!
//! - 校验必须**恒定时间比较**（`subtle::ConstantTimeEq` 语义）：普通 `==`
//!   会在第一个不同字符处短路，理论上可被计时攻击逐位猜出正确码。
//!   这里用固定长度字符串 + 逐字符异或累加实现恒定时间比较。
//! - 校验失败**不区分**"码错误"与"窗口外"，避免给攻击者额外信息。

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

/// 默认时间步长（秒），RFC 6238 推荐值。
pub const DEFAULT_PERIOD: u32 = 30;
/// 默认动态码位数。
pub const DEFAULT_DIGITS: u32 = 6;
/// 允许的时间漂移步数：±1 步 = ±30 秒。
///
/// 取值权衡：0 会让时钟略偏的用户无法登录；2 会扩大暴力破解窗口
/// （6 位码共 100 万种，每步尝试一次，窗口越大越容易被撞）。
/// ±1 是业界通行折中（Google Authenticator 亦如此）。
pub const DEFAULT_SKEW_STEPS: i64 = 1;

/// 生成随机 TOTP 密钥（Base32 编码，160 位 = 20 字节，RFC 4226 推荐）。
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 20];
    // 用 getrandom 直接取密码学随机数（不用 rand::thread_rng 的 PRNG，
    // 密钥生成必须用 OS 熵源）
    getrandom::getrandom(&mut bytes).expect("OS RNG 不可用");
    base32_encode(&bytes)
}

/// Base32 编码（RFC 4648，无填充，大写）—— 认证器 App 通用格式。
fn base32_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &b in data {
        buffer = (buffer << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((buffer >> (bits - 5)) & 0x1f) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

/// Base32 解码（容忍小写、空格与 `=` 填充）。
pub fn base32_decode(input: &str) -> Result<Vec<u8>, String> {
    let values: Vec<u8> = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .filter(|&c| c != '=')
        .map(|c| match c {
            'A'..='Z' => Ok((c as u8) - b'A'),
            '2'..='7' => Ok((c as u8) - b'2' + 26),
            _ => Err(format!("非法的 Base32 字符: {}", c)),
        })
        .collect::<Result<_, _>>()?;
    let mut out = Vec::with_capacity(values.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &v in &values {
        buffer = (buffer << 5) | v as u32;
        bits += 5;
        if bits >= 8 {
            out.push(((buffer >> (bits - 8)) & 0xff) as u8);
            bits -= 8;
        }
    }
    Ok(out)
}

/// 计算指定时间步的动态码。
fn code_at_step(secret_bytes: &[u8], step: u64, digits: u32, algorithm: &str) -> Result<String, String> {
    let time_bytes = step.to_be_bytes();
    let mac_bytes: Vec<u8> = match algorithm.to_uppercase().as_str() {
        "SHA256" | "SHA-256" => {
            let mut mac = Hmac::<Sha256>::new_from_slice(secret_bytes).map_err(|e| e.to_string())?;
            mac.update(&time_bytes);
            mac.finalize().into_bytes().to_vec()
        }
        "SHA512" | "SHA-512" => {
            let mut mac = Hmac::<Sha512>::new_from_slice(secret_bytes).map_err(|e| e.to_string())?;
            mac.update(&time_bytes);
            mac.finalize().into_bytes().to_vec()
        }
        _ => {
            let mut mac = Hmac::<Sha1>::new_from_slice(secret_bytes).map_err(|e| e.to_string())?;
            mac.update(&time_bytes);
            mac.finalize().into_bytes().to_vec()
        }
    };

    // RFC 4226 动态截断
    let offset = (mac_bytes[mac_bytes.len() - 1] & 0x0f) as usize;
    let code = ((mac_bytes[offset] as u32 & 0x7f) << 24)
        | ((mac_bytes[offset + 1] as u32) << 16)
        | ((mac_bytes[offset + 2] as u32) << 8)
        | (mac_bytes[offset + 3] as u32);
    let otp = code % 10u32.pow(digits);
    Ok(format!("{:0>width$}", otp, width = digits as usize))
}

/// 恒定时间字符串比较（等长时逐字符异或累加；不等长直接 false）。
///
/// 普通 `==` 会在首个不同字符短路，理论上可被计时攻击逐位猜码。
/// 本函数无论差异位置如何，耗时只与长度相关。
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// 校验用户输入的动态码。
///
/// 允许 `skew_steps` 步的时间漂移（覆盖手机与服务器时钟偏差）。
/// 返回 `Ok(true)` 表示通过；`Ok(false)` 表示不通过（**不区分**具体原因）。
pub fn verify_code(
    secret_base32: &str,
    input: &str,
    digits: u32,
    period: u32,
    algorithm: &str,
    skew_steps: i64,
) -> Result<bool, String> {
    let input = input.trim().replace(' ', "");
    // 输入必须是纯数字且长度正确（提前拒绝可减少无谓的 HMAC 计算）
    if input.len() != digits as usize || !input.chars().all(|c| c.is_ascii_digit()) {
        return Ok(false);
    }
    let secret_bytes = base32_decode(secret_base32)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let current_step = (now / period as u64) as i64;

    // 恒定时间比较：**不提前 return**，把窗口内所有候选都比一遍，
    // 避免通过响应时间推断"命中了第几个窗口"。
    let mut matched = false;
    for delta in -skew_steps..=skew_steps {
        let step = current_step + delta;
        if step < 0 {
            continue;
        }
        let expected = code_at_step(&secret_bytes, step as u64, digits, algorithm)?;
        matched |= constant_time_eq(&expected, &input);
    }
    Ok(matched)
}

/// 生成一次性恢复码（TOTP 设备丢失时的救命通道）。
///
/// 返回 (明文列表, )。明文只在生成时展示一次，落库的是哈希。
pub fn generate_recovery_codes(count: usize) -> Vec<String> {
    (0..count)
        .map(|_| {
            let mut b = [0u8; 5];
            getrandom::getrandom(&mut b).expect("OS RNG 不可用");
            // 用易读的 Base32（去掉易混字符由 base32 字母表天然保证：无 0/1/8/9）
            base32_encode(&b)
        })
        .collect()
}

/// 恢复码的存储形式：哈希后比较（不存明文，避免库被读走即可登录）。
pub fn hash_recovery_code(code: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(code.trim().to_uppercase().as_bytes());
    // sha2 0.11 的 finalize 返回值不实现 LowerHex，手动转十六进制
    h.finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 官方测试向量（SHA1, 8 位码, 密钥 "12345678901234567890"）。
    /// 这些向量是验证实现正确性的权威依据 —— 自己算的码"看起来对"但可能偏离标准，
    /// 那样认证器 App 生成的码就无法通过校验。
    #[test]
    fn matches_rfc6238_sha1_vectors() {
        let secret_b32 = base32_encode(b"12345678901234567890");
        let cases: &[(u64, &str)] = &[
            (59, "94287082"),
            (1111111109, "07081804"),
            (1111111111, "14050471"),
            (1234567890, "89005924"),
            (2000000000, "69279037"),
            (20000000000, "65353130"),
        ];
        for (t, expected) in cases {
            let step = t / 30;
            let got = code_at_step(&base32_decode(&secret_b32).unwrap(), step, 8, "SHA1").unwrap();
            assert_eq!(&got, expected, "RFC 6238 时间戳 {} 应为 {}", t, expected);
        }
    }

    #[test]
    fn matches_rfc6238_sha256_and_sha512_vectors() {
        // SHA256 用的密钥是 32 字节、SHA512 是 64 字节（RFC 6238 附录 B 规定）
        let s256 = base32_encode(b"12345678901234567890123456789012");
        let got256 = code_at_step(&base32_decode(&s256).unwrap(), 59 / 30, 8, "SHA256").unwrap();
        assert_eq!(got256, "46119246");

        let s512 = base32_encode(b"1234567890123456789012345678901234567890123456789012345678901234");
        let got512 = code_at_step(&base32_decode(&s512).unwrap(), 59 / 30, 8, "SHA512").unwrap();
        assert_eq!(got512, "90693936");
    }

    #[test]
    fn verify_accepts_current_code() {
        let secret = generate_secret();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let expected = code_at_step(&base32_decode(&secret).unwrap(), now / 30, 6, "SHA1").unwrap();
        assert!(verify_code(&secret, &expected, 6, 30, "SHA1", 1).unwrap());
    }

    #[test]
    fn verify_accepts_previous_and_next_step_within_skew() {
        let secret = generate_secret();
        let bytes = base32_decode(&secret).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let step = now / 30;
        let prev = code_at_step(&bytes, step - 1, 6, "SHA1").unwrap();
        let next = code_at_step(&bytes, step + 1, 6, "SHA1").unwrap();
        assert!(verify_code(&secret, &prev, 6, 30, "SHA1", 1).unwrap(), "上一步应接受（时钟偏慢）");
        assert!(verify_code(&secret, &next, 6, 30, "SHA1", 1).unwrap(), "下一步应接受（时钟偏快）");
    }

    #[test]
    fn verify_rejects_outside_skew_window() {
        let secret = generate_secret();
        let bytes = base32_decode(&secret).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let step = now / 30;
        // ±3 步远超 ±1 窗口
        let far = code_at_step(&bytes, step + 3, 6, "SHA1").unwrap();
        assert!(!verify_code(&secret, &far, 6, 30, "SHA1", 1).unwrap(), "窗口外的码必须拒绝");
    }

    #[test]
    fn verify_rejects_wrong_code_and_malformed_input() {
        let secret = generate_secret();
        assert!(!verify_code(&secret, "000000", 6, 30, "SHA1", 1).unwrap());
        assert!(!verify_code(&secret, "abc", 6, 30, "SHA1", 1).unwrap(), "非数字应拒绝");
        assert!(!verify_code(&secret, "12345", 6, 30, "SHA1", 1).unwrap(), "长度不足应拒绝");
        assert!(!verify_code(&secret, "", 6, 30, "SHA1", 1).unwrap());
    }

    #[test]
    fn verify_tolerates_spaces_in_input() {
        // 认证器 App 常显示 "123 456"，用户可能连空格一起粘贴
        let secret = generate_secret();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let code = code_at_step(&base32_decode(&secret).unwrap(), now / 30, 6, "SHA1").unwrap();
        let spaced = format!("{} {}", &code[..3], &code[3..]);
        assert!(verify_code(&secret, &spaced, 6, 30, "SHA1", 1).unwrap());
    }

    #[test]
    fn constant_time_eq_basic_semantics() {
        assert!(constant_time_eq("123456", "123456"));
        assert!(!constant_time_eq("123456", "123457"));
        assert!(!constant_time_eq("123456", "12345"), "长度不同必须 false");
        assert!(!constant_time_eq("", "1"));
        assert!(constant_time_eq("", ""));
    }

    #[test]
    fn base32_roundtrip() {
        for len in [1usize, 5, 10, 20, 32] {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 % 256) as u8).collect();
            let encoded = base32_encode(&data);
            assert_eq!(base32_decode(&encoded).unwrap(), data, "长度 {} 往返失败", len);
        }
    }

    #[test]
    fn base32_decode_tolerates_formatting() {
        let data = b"hello";
        let enc = base32_encode(data);
        // 小写 + 空格 + 填充都应能解
        let messy = format!(" {}== ", enc.to_lowercase());
        assert_eq!(base32_decode(&messy).unwrap(), data);
        assert!(base32_decode("!!!").is_err(), "非法字符应报错");
    }

    #[test]
    fn generated_secret_is_valid_and_unique() {
        let a = generate_secret();
        let b = generate_secret();
        assert_ne!(a, b, "密钥必须随机，不能重复");
        assert_eq!(a.len(), 32, "20 字节 → 32 个 Base32 字符");
        assert!(base32_decode(&a).is_ok(), "生成的密钥必须可解码");
        assert!(a.chars().all(|c| c.is_ascii_uppercase() || ('2'..='7').contains(&c)));
    }

    #[test]
    fn recovery_codes_are_unique_and_hashable() {
        let codes = generate_recovery_codes(10);
        assert_eq!(codes.len(), 10);
        let unique: std::collections::HashSet<_> = codes.iter().collect();
        assert_eq!(unique.len(), 10, "恢复码必须互不相同");
        // 哈希后比较：大小写与空格不敏感
        let h = hash_recovery_code(&codes[0]);
        assert_eq!(h, hash_recovery_code(&format!(" {} ", codes[0].to_lowercase())));
        assert_ne!(h, hash_recovery_code(&codes[1]));
    }

    #[test]
    fn secret_from_authenticator_app_format_is_accepted() {
        // 认证器 App 通常给出 "JBSWY3DPEHPK3PXP" 这类无填充 Base32
        let secret = "JBSWY3DPEHPK3PXP";
        let bytes = base32_decode(secret).unwrap();
        assert_eq!(bytes, b"Hello!\xDE\xAD\xBE\xEF");
        // 带填充也应可解（部分 App 会带）
        assert_eq!(base32_decode("JBSWY3DPEHPK3PXP====").unwrap(), bytes);
    }
}
