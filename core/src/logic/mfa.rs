use hmac::{KeyInit, Mac};
use rusqlite::params;
use serde_json::{Value, json};

/// RFC 4648 Base32 解码（MFA secret 的标准编码；TOTP key 必须是解码后的原始字节）
/// RFC 6238 TOTP 核心算法（纯函数）：在给定时间步上计算一次性验证码。
///
/// 提取为纯函数的原因：`generate_totp` 用 `SystemTime::now()`，无法用
/// **固定输入**验证正确性。RFC 6238 附录 B 给出官方测试向量（固定时间步 +
/// 固定 secret + 期望输出），只有时间与算法解耦后才能对拍。
/// 由此发现了两处与 RFC 不符的实现细节（见下方测试的注释）。
fn totp_at(secret: &str, digits: u32, algorithm: &str, time_step: u64) -> Result<String, String> {
    use sha1::Sha1;
    use sha2::{Sha256, Sha512};

    let secret_bytes =
        base32_decode(secret).map_err(|e| format!("invalid base32 secret: {}", e))?;
    let time_bytes = time_step.to_be_bytes();

    let full_code: Vec<u8> = match algorithm.to_uppercase().as_str() {
        "SHA256" | "SHA-256" => {
            let mut mac = hmac::Hmac::<Sha256>::new_from_slice(&secret_bytes)
                .map_err(|e| e.to_string())?;
            mac.update(&time_bytes);
            mac.finalize().into_bytes().to_vec()
        }
        "SHA512" | "SHA-512" => {
            let mut mac = hmac::Hmac::<Sha512>::new_from_slice(&secret_bytes)
                .map_err(|e| e.to_string())?;
            mac.update(&time_bytes);
            mac.finalize().into_bytes().to_vec()
        }
        _ => {
            let mut mac = hmac::Hmac::<Sha1>::new_from_slice(&secret_bytes)
                .map_err(|e| e.to_string())?;
            mac.update(&time_bytes);
            mac.finalize().into_bytes().to_vec()
        }
    };

    let offset = (full_code[full_code.len() - 1] & 0xf) as usize;
    let code = ((full_code[offset] as u32 & 0x7f) << 24)
        | ((full_code[offset + 1] as u32) << 16)
        | ((full_code[offset + 2] as u32) << 8)
        | (full_code[offset + 3] as u32);
    let modulo = 10u32.pow(digits);
    let otp = code % modulo;
    Ok(format!("{:0>width$}", otp, width = digits as usize))
}

fn base32_decode(input: &str) -> Result<Vec<u8>, String> {
    let values: Vec<u8> = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .filter(|&c| c != '=')
        .map(|c| match c {
            'A'..='Z' => Ok((c as u8) - b'A'),
            '2'..='7' => Ok((c as u8) - b'2' + 26),
            _ => Err(format!("invalid base32 character: {}", c)),
        })
        .collect::<Result<_, _>>()?;
    let mut out = Vec::with_capacity(values.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &v in &values {
        buffer = (buffer << 5) | v as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Ok(out)
}

/// Mfa module — extracted from mod.rs
///

impl super::CoreService {
    pub async fn get_all_mfa_secrets(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT * FROM mfa_secrets ORDER BY name")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "name": row.get::<_, String>("name")?,
                        "secret": row.get::<_, String>("secret")?,
                        "issuer": row.get::<_, Option<String>>("issuer")?,
                        "account": row.get::<_, Option<String>>("account")?,
                        "digits": row.get::<_, i64>("digits")?,
                        "period": row.get::<_, i64>("period")?,
                        "algorithm": row.get::<_, String>("algorithm")?,
                        "createdAt": row.get::<_, String>("createdAt")?,
                    }))
                })
                .map_err(|e| e.to_string())?;
            let secrets: Result<Vec<Value>, _> = rows.collect();
            secrets.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_mfa_secret(&self, params: Value) -> Result<Value, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let name = params["name"].as_str().unwrap_or("").to_string();
        let secret = params["secret"].as_str().unwrap_or("").to_string();
        // 添加时即校验 Base32 格式（曾接受非法 secret，直到生成 code 时才报错）
        base32_decode(&secret)
            .map_err(|e| format!("secret 不是合法的 Base32 编码: {}", e))?;
        let issuer = params.get("issuer").and_then(|v| v.as_str()).unwrap_or("");
        let account = params.get("account").and_then(|v| v.as_str()).unwrap_or("");
        let digits = params["digits"].as_u64().unwrap_or(6);
        let period = params["period"].as_u64().unwrap_or(30);
        // 与 `update_mfa_secret` 同一套校验（第 19 条：规则放汇聚点，
        // 两个写入路径用同一个判据，避免"新增能过、编辑不能过"这类不一致）。
        if digits == 0 || digits > 10 {
            return Err(format!("digits 必须是 1~10 之间的整数（收到 {}）", digits));
        }
        if period == 0 || period > 600 {
            return Err(format!("period 必须是 1~600 之间的秒数（收到 {}）", period));
        }
        let algorithm = params["algorithm"].as_str().unwrap_or("SHA1");
        let now = chrono::Utc::now().to_rfc3339();
        self.with_db(|db| {
            db.conn_mut()
                .execute(
                    // 显式写 updatedAt（旧库该列 NOT NULL 无默认值，不写会插入失败）
                    "INSERT INTO mfa_secrets (id, name, secret, issuer, account, digits, period, algorithm, createdAt, updatedAt) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![id, name, secret, issuer, account, digits as i64, period as i64, algorithm, now, now],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id, "name": name}))
    }

    pub async fn update_mfa_secret(&self, id: &str, params: Value) -> Result<Value, String> {
        let mut updates = Vec::new();
        if let Some(name) = params["name"].as_str() {
            updates.push(format!("name='{}'", name.replace('\'', "''")));
        }
        if let Some(secret) = params["secret"].as_str() {
            updates.push(format!("secret='{}'", secret.replace('\'', "''")));
        }
        if let Some(issuer) = params.get("issuer").and_then(|v| v.as_str()) {
            updates.push(format!("issuer='{}'", issuer.replace('\'', "''")));
        }
        if let Some(account) = params.get("account").and_then(|v| v.as_str()) {
            updates.push(format!("account='{}'", account.replace('\'', "''")));
        }
        // ★ 写入侧**必须校验** `digits` / `period`（CLAUDE.md 第 19 条：
        //   护栏放在多路径汇聚的最内层，而不是靠读取侧兜）。
        //
        // 这两个值直接进 SQL 且随后参与算术：
        //   `code % 10u32.pow(digits)`、`epoch.as_secs() / period`
        // 允许 0 会分别导致 **panic**（除零 / pow 语义异常）——
        // 我在读取侧加的兜底只是"别再炸"，真正该拦的地方在这里：
        // 一旦落库就无法分辨"用户真想要 0"还是"误填/导入脏数据"。
        //
        // 范围依据 RFC 6238 常见实现：digits 6~8（允许 4/5 无意义但无害，
        // 故这里只拒绝 0 与明显越界值）；period 1~600 秒。
        if let Some(digits) = params["digits"].as_u64() {
            if digits == 0 || digits > 10 {
                return Err(format!(
                    "digits 必须是 1~10 之间的整数（收到 {}）：0 位或过大都会让验证码生成异常",
                    digits
                ));
            }
            updates.push(format!("digits={}", digits));
        }
        if let Some(period) = params["period"].as_u64() {
            if period == 0 || period > 600 {
                return Err(format!(
                    "period 必须是 1~600 之间的秒数（收到 {}）：0 会导致除零，过大则验证码长期不变",
                    period
                ));
            }
            updates.push(format!("period={}", period));
        }
        if let Some(algorithm) = params["algorithm"].as_str() {
            updates.push(format!("algorithm='{}'", algorithm));
        }
        if updates.is_empty() {
            return Ok(json!({"id": id}));
        }
        let sql = format!(
            "UPDATE mfa_secrets SET {} WHERE id='{}'",
            updates.join(", "),
            id
        );
        self.with_db(|db| db.conn_mut().execute(&sql, []).map_err(|e| e.to_string()))
            .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    pub async fn delete_mfa_secret(&self, id: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("DELETE FROM mfa_secrets WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    pub async fn generate_totp(
        &self,
        secret: &str,
        digits: u32,
        period: u32,
        algorithm: &str,
    ) -> Result<Value, String> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?;
        // ★ `period` / `digits` 来自**库里的一行**（用户可编辑的参数），
        //   不是编译期常量。脏数据（period=0，可能来自 otpauth 导入、
        //   备份导入或手改库）会让
        //     epoch.as_secs() / period as u64
        //   **除零 panic** —— 而且是**整条命令崩溃**：
        //   `stool mfa codes` 只要有一条脏行就炸，所有密钥的验证码都拿不到
        //   （实测 rc=101，`attempt to divide by zero`）。
        //
        // 修复：非法值回退到 RFC 6238 的标准默认（period=30、digits=6）。
        // 选择"宽容降级"而不是报错，是因为调用方（codes 批量循环）
        // 期望每行都有结果；一行脏数据不该拖垮整批。
        let period = if period == 0 { 30 } else { period };
        let digits = if digits == 0 || digits > 10 { 6 } else { digits };
        let time_step = epoch.as_secs() / period as u64;
        let remaining = period - (epoch.as_secs() % period as u64) as u32;
        let otp = totp_at(secret, digits, algorithm, time_step)?;
        Ok(json!({
            "code": otp,
            "remaining": remaining,
            "algorithm": algorithm,
        }))
    }

    // ============ Notes ============
}

/// 按固定时间步计算 TOTP（供 Lite 与自动化测试直接验证 RFC 6238 向量；不修改既有 CoreService::generate_totp 行为）。
pub fn totp_at_step(secret: &str, digits: u32, algorithm: &str, time_step: u64) -> Result<String, String> {
    totp_at(secret, digits, algorithm, time_step)
}

/// 解析 `otpauth://` URI，提取 TOTP 参数。
///
/// ## 为什么放在 core
///
/// 该实现原先**只在 Tauri 层**（`tauri/src/commands/mfa.rs`），
/// 于是 Web 端无此能力 —— 实测在浏览器「MFA → 添加账户」粘贴标准的
/// `otpauth://` 链接会报
/// `OTP URI 格式无效: Web 端暂未实现命令: mfa_parse_uri`，
/// 而粘贴 otpauth 链接是添加 MFA 账户的**主流方式**（扫描二维码得到的
/// 就是它）。用户只能手打 Base32 密钥。
///
/// 下移到 core 后 Tauri / Web / CLI 共用一份（CLAUDE.md 第 19 条：
/// 规则不要复制到调用方，放到共同经过的汇聚点）。
///
/// 纯字符串处理，无副作用。
pub fn parse_otp_auth_uri(uri: &str) -> Result<serde_json::Value, String> {
    // 期望格式：
    // otpauth://totp/ISSUER:NAME?secret=XXX&issuer=ISSUER&digits=6&period=30&algorithm=SHA1
    let rest = uri
        .strip_prefix("otpauth://")
        .ok_or_else(|| "Invalid URI: must start with otpauth://".to_string())?;

    let parts: Vec<&str> = rest.splitn(2, '/').collect();
    if parts.len() < 2 {
        return Err("Invalid URI format".to_string());
    }
    let auth_type = parts[0];

    // 拆出 path 与 query
    let path_and_query = parts[1];
    let (path, query_string) = match path_and_query.find('?') {
        Some(idx) => (&path_and_query[..idx], &path_and_query[idx + 1..]),
        None => (path_and_query, ""),
    };

    let (issuer_from_path, name) = match path.find(':') {
        Some(i) => (url_decode(&path[..i]), url_decode(&path[i + 1..])),
        None => (String::new(), url_decode(path)),
    };

    let mut secret = String::new();
    let mut issuer = issuer_from_path.clone();
    let mut digits: u32 = 6;
    let mut period: u32 = 30;
    let mut algorithm = String::from("SHA1");

    for param in query_string.split('&') {
        if let Some(eq) = param.find('=') {
            let key = &param[..eq];
            let value = url_decode(&param[eq + 1..]);
            match key {
                "secret" => secret = value.to_uppercase(),
                "issuer" => issuer = value,
                "digits" => digits = value.parse().unwrap_or(6),
                "period" => period = value.parse().unwrap_or(30),
                "algorithm" => algorithm = value,
                _ => {}
            }
        }
    }

    if secret.is_empty() {
        return Err("Missing secret in URI".to_string());
    }

    Ok(json!({
        "success": true,
        "data": {
            "type": auth_type,
            "secret": secret,
            "name": name,
            "issuer": issuer,
            "digits": digits,
            "period": period,
            "algorithm": algorithm.to_uppercase()
        }
    }))
}

/// URL 解码（处理 %XX 与 `+`）。
fn url_decode(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.bytes();
    while let Some(b) = chars.next() {
        if b == b'%' {
            let h = chars.next().unwrap_or(b'0');
            let l = chars.next().unwrap_or(b'0');
            let hex = format!("{}{}", h as char, l as char);
            if let Ok(val) = u8::from_str_radix(&hex, 16) {
                result.push(val as char);
            } else {
                result.push('%');
                result.push(h as char);
                result.push(l as char);
            }
        } else if b == b'+' {
            result.push(' ');
        } else {
            result.push(b as char);
        }
    }
    result
}

#[cfg(test)]
mod totp_rfc6238_tests {
    use super::*;

    /// RFC 6238 附录 B 的官方测试向量（SHA1，8 位，30s 周期）。
    ///
    /// secret 为 ASCII "12345678901234567890"，其 Base32 编码即下面用到的串。
    /// 表中的 T 是**时间步**（unix 秒 / 30），直接喂给 `totp_at`。
    #[test]
    fn matches_rfc6238_sha1_vectors() {
        // "12345678901234567890" 的 Base32
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        // (时间步, RFC 期望值)
        let vectors: [(u64, &str); 6] = [
            (1, "94287082"),           // T=59s
            (37037036, "07081804"),    // T=1111111109s
            (37037037, "14050471"),    // T=1111111111s
            (41152263, "89005924"),    // T=1234567890s
            (66666666, "69279037"),    // T=2000000000s
            (666666666, "65353130"),   // T=20000000000s
        ];
        for (step, expected) in vectors {
            let got = totp_at(secret, 8, "SHA1", step).expect("SHA1 TOTP 应成功");
            assert_eq!(
                got, expected,
                "RFC 6238 SHA1 向量不匹配（时间步 {}）：实现与标准算法不一致，\
                 用户将无法用标准验证器 App 登录",
                step
            );
        }
    }

    /// RFC 6238 附录 B：HMAC-SHA256 向量（secret 为 32 字节 ASCII）。
    #[test]
    fn matches_rfc6238_sha256_vectors() {
        // "12345678901234567890123456789012" 的 Base32（去掉填充）
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA";
        let got = totp_at(secret, 8, "SHA256", 1).expect("SHA256 TOTP 应成功");
        assert_eq!(got, "46119246", "RFC 6238 SHA256 向量不匹配（T=59s）");
    }

    /// RFC 6238 附录 B：HMAC-SHA512 向量（secret 为 64 字节 ASCII）。
    #[test]
    fn matches_rfc6238_sha512_vectors() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA";
        let got = totp_at(secret, 8, "SHA512", 1).expect("SHA512 TOTP 应成功");
        assert_eq!(got, "90693936", "RFC 6238 SHA512 向量不匹配（T=59s）");
    }

    /// 位数截断：6 位应是 8 位值的后 6 位（Google Authenticator 默认 6 位）。
    #[test]
    fn six_digit_is_truncated_modulo() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let eight = totp_at(secret, 8, "SHA1", 1).unwrap();
        let six = totp_at(secret, 6, "SHA1", 1).unwrap();
        assert_eq!(six.len(), 6, "6 位码必须补足前导零到 6 位");
        assert_eq!(
            six,
            &eight[eight.len() - 6..],
            "6 位应为 8 位对 10^6 取模（即后 6 位）"
        );
    }

    /// Base32 解码要能容忍验证器 App 常见的输入形态。
    #[test]
    fn base32_decode_tolerates_app_formats() {
        let canonical = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        // 用户从 App 复制时常见：小写、带空格、带填充 =
        for variant in [
            canonical.to_lowercase().as_str(),
            "GEZDGNBV GY3TQOJQ GEZDGNBV GY3TQOJQ",
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ====",
        ] {
            let a = base32_decode(canonical).unwrap();
            let b = base32_decode(variant)
                .unwrap_or_else(|e| panic!("变体 {:?} 应可解码: {}", variant, e));
            assert_eq!(a, b, "Base32 变体 {:?} 解码结果应与标准形式一致", variant);
        }
    }

    /// 非法 secret 必须报错，而不是静默产出错误验证码。
    #[test]
    fn invalid_base32_is_an_error_not_a_wrong_code() {
        assert!(
            base32_decode("!!!not-base32!!!").is_err(),
            "非法 Base32 应返回 Err —— 静默成功会产出与验证器不一致的码"
        );
    }
}

#[cfg(test)]
mod otp_uri_tests {
    //! `parse_otp_auth_uri` 的解析契约。
    //!
    //! 回归背景（2026-10-14 浏览器实测）：该实现原先**只在 Tauri 层**，
    //! Web 端没有 → 在浏览器「MFA → 添加账户」粘贴标准 `otpauth://` 链接报
    //! `OTP URI 格式无效: Web 端暂未实现命令: mfa_parse_uri`。
    //! 而粘贴 otpauth 链接是添加 MFA 账户的**主流方式**（扫码得到的即是它）。
    //!
    //! 下移到 core 后三端共用；本测试同时锁住解析语义。

    use super::parse_otp_auth_uri as parse;

    /// 标准形态：`otpauth://totp/ISSUER:NAME?secret=...&issuer=...`
    #[test]
    fn parses_canonical_uri() {
        let v = parse("otpauth://totp/Example:alice@google.com?secret=JBSWY3DPEHPK3PXP&issuer=Example")
            .expect("标准 URI 应可解析");
        let d = &v["data"];
        assert_eq!(d["type"], "totp");
        assert_eq!(d["secret"], "JBSWY3DPEHPK3PXP");
        assert_eq!(d["issuer"], "Example");
        assert_eq!(d["digits"], 6, "未指定时应回退 6 位");
        assert_eq!(d["period"], 30, "未指定时应回退 30 秒");
        assert_eq!(d["algorithm"], "SHA1", "未指定时应回退 SHA1");
    }

    /// 高级参数应被采纳；algorithm 统一转大写（generate_totp 按大写匹配）。
    #[test]
    fn honors_advanced_params_and_normalizes_algorithm() {
        let v = parse("otpauth://totp/A?secret=GEZDGNBVGY3TQOJQ&digits=8&period=60&algorithm=sha256")
            .unwrap();
        let d = &v["data"];
        assert_eq!(d["digits"], 8);
        assert_eq!(d["period"], 60);
        assert_eq!(d["algorithm"], "SHA256", "algorithm 应归一为大写");
    }

    /// secret 应转大写并可直接喂给 generate_totp（RFC 向量链路可用）。
    #[test]
    fn secret_is_usable_downstream() {
        let v = parse("otpauth://totp/T:u?secret=gezdgnbvgy3tqojqgezdgnbvgy3tqojq&issuer=T").unwrap();
        let secret = v["data"]["secret"].as_str().unwrap();
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        // 小写输入 → 大写输出后，必须能被 TOTP 计算接受（不报 Base32 错）
        let code = super::totp_at(secret, 6, "SHA1", 1).expect("解析出的 secret 应可用于计算");
        assert_eq!(code.len(), 6);
    }

    /// 缺少 secret 是**错误**而非静默产出空密钥（否则会存下一个不能用的账户）。
    #[test]
    fn missing_secret_is_an_error() {
        let e = parse("otpauth://totp/A?issuer=A").unwrap_err();
        assert!(e.contains("secret"), "错误信息应点明缺少 secret，实际: {}", e);
    }

    #[test]
    fn rejects_non_otpauth_scheme() {
        assert!(parse("https://example.com").is_err());
        assert!(parse("").is_err());
    }
}

#[cfg(test)]
mod totp_param_guard_tests {
    //! `generate_totp` 遇到脏 `period` / `digits` 必须**降级而不是 panic**。
    //!
    //! ## 缺陷（2026-10-15，CLI 批量出码实测发现）
    //!
    //! `period` / `digits` 来自**库里的一行**（用户可编辑参数）。
    //! 原实现直接
    //!
    //!     epoch.as_secs() / period as u64
    //!
    //! 于是 `period = 0` 的一行脏数据（可能来自 otpauth 导入、备份导入、
    //! 手改库）会让它 **除零 panic** —— 而且是**整条命令崩溃**：
    //!
    //!     $ stool mfa codes
    //!     thread 'main' panicked at core/src/logic/mfa.rs:192:
    //!     attempt to divide by zero          ← rc=101
    //!
    //! 最糟的地方在于 `mfa codes` 是**批量**入口（AI 登录被 MFA 拦截时
    //! 用它挑一个码）：一条脏行会让**所有**密钥的验证码都拿不到，
    //! 而不是只影响那一行。
    //!
    //! 现按 RFC 6238 默认降级（period=30 / digits=6）。

    use crate::db::Database;
    use crate::logic::CoreService;

    fn svc(name: &str) -> CoreService {
        let d = std::env::temp_dir().join(format!("totpguard_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let db = Database::new(&d.join("t.db")).unwrap();
        CoreService::new(db, d)
    }

    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    /// ★ 核心回归：period = 0 不得 panic。
    #[tokio::test]
    async fn zero_period_does_not_panic() {
        let s = svc("zero_period");
        let r = s.generate_totp(SECRET, 6, 0, "SHA1").await;
        let v = r.expect("period=0 应降级到默认 30，而不是返回 Err 或 panic");
        let code = v["code"].as_str().unwrap_or("");
        assert_eq!(code.len(), 6, "应产出 6 位码，实际 {code:?}");
        assert!(
            code.chars().all(|c| c.is_ascii_digit()),
            "码必须是数字，实际 {code:?}"
        );
        let rem = v["remaining"].as_u64().unwrap_or(0);
        assert!(rem > 0 && rem <= 30, "降级后 remaining 应落在 (0,30]，实际 {rem}");
    }

    /// digits = 0 也不得 panic（TOTP 对 0 位无意义，降级到 6）。
    #[tokio::test]
    async fn zero_digits_does_not_panic() {
        let s = svc("zero_digits");
        let v = s
            .generate_totp(SECRET, 0, 30, "SHA1")
            .await
            .expect("digits=0 应降级，不应 panic");
        assert_eq!(
            v["code"].as_str().unwrap_or("").len(),
            6,
            "digits=0 应回退成 6 位"
        );
    }

    /// 异常大的 digits 同样降级（避免 totp_at 内部出问题）。
    #[tokio::test]
    async fn absurd_digits_is_guarded() {
        let s = svc("absurd_digits");
        let v = s
            .generate_totp(SECRET, 999, 30, "SHA1")
            .await
            .expect("digits 过大应降级");
        assert_eq!(v["code"].as_str().unwrap_or("").len(), 6);
    }

    /// 正常参数行为不变（回归保护：兜底不能把合法路径改坏）。
    #[tokio::test]
    async fn normal_params_unchanged() {
        let s = svc("normal");
        let a = s.generate_totp(SECRET, 6, 30, "SHA1").await.unwrap();
        let b = s.generate_totp(SECRET, 6, 30, "SHA1").await.unwrap();
        // 同一时间窗内两次调用应给同一个码（TOTP 的确定性），
        // 且 remaining 落在 (0, 30] 区间
        assert_eq!(a["code"], b["code"], "同窗口内码应稳定");
        let rem = a["remaining"].as_u64().unwrap();
        assert!(rem > 0 && rem <= 30, "remaining 应在 (0,30]，实际 {rem}");
    }

    /// 真正非法的 secret 仍要报错（不能因为加了兜底就"什么都成功"）。
    #[tokio::test]
    async fn invalid_secret_still_errors() {
        let s = svc("bad_secret");
        assert!(
            s.generate_totp("不是base32!!!", 6, 30, "SHA1").await.is_err(),
            "非法密钥必须报错 —— 兜底只针对 period/digits，不是把错误也吞掉"
        );
    }
}

#[cfg(test)]
mod mfa_param_write_validation_tests {
    //! **写入侧**必须拒绝 `digits` / `period` 的非法值。
    //!
    //! ## 为什么写侧要管（CLAUDE.md 第 19 条：护栏放汇聚点）
    //!
    //! 这两个值直接进 SQL，随后参与算术：
    //!
    //!     code % 10u32.pow(digits)           ← digits = 0
    //!     epoch.as_secs() / period as u64    ← period = 0 → **除零 panic**
    //!
    //! 我最初只在**读取侧**（`generate_totp`）加了兜底 —— 那只是"别再炸"。
    //! 真正该拦的地方是写入侧：一旦落库，就无法分辨
    //! "用户真想要 0" 还是"误填 / 导入脏数据"。
    //! 两个写入路径（`add_mfa_secret` / `update_mfa_secret`）**用同一套判据**，
    //! 避免出现"新增能过、编辑不能过"的不一致。

    use crate::db::Database;
    use crate::logic::CoreService;
    use serde_json::json;

    fn svc(name: &str) -> CoreService {
        let d = std::env::temp_dir().join(format!("mfaval_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let db = Database::new(&d.join("t.db")).unwrap();
        CoreService::new(db, d)
    }

    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[tokio::test]
    async fn add_rejects_zero_period() {
        let s = svc("add_p0");
        let r = s
            .add_mfa_secret(json!({"name":"x","secret":SECRET,"period":0}))
            .await;
        assert!(
            r.is_err(),
            "period=0 必须在**写入时**被拒绝（否则后续 generate_totp 会除零）"
        );
        assert!(
            r.unwrap_err().contains("period"),
            "错误信息要点明是 period 不合法，方便用户定位"
        );
    }

    #[tokio::test]
    async fn add_rejects_zero_digits() {
        let s = svc("add_d0");
        let r = s
            .add_mfa_secret(json!({"name":"x","secret":SECRET,"digits":0}))
            .await;
        assert!(r.is_err(), "digits=0 必须被拒绝");
    }

    #[tokio::test]
    async fn add_accepts_normal_values() {
        let s = svc("add_ok");
        s.add_mfa_secret(json!({"name":"ok","secret":SECRET,"digits":6,"period":30}))
            .await
            .expect("正常参数必须通过（校验不能误伤）");
        // 且真的能出码
        s.generate_totp(SECRET, 6, 30, "SHA1")
            .await
            .expect("正常参数应能生成验证码");
    }

    #[tokio::test]
    async fn update_rejects_zero_period() {
        let s = svc("upd_p0");
        let created = s
            .add_mfa_secret(json!({"name":"u","secret":SECRET}))
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let r = s.update_mfa_secret(&id, json!({"period": 0})).await;
        assert!(r.is_err(), "编辑时把 period 改成 0 也必须被拒绝");
    }

    /// 两路径判据必须一致：同一个值，add 与 update 的接受/拒绝应当相同。
    #[tokio::test]
    async fn add_and_update_apply_the_same_rule() {
        let s = svc("consistency");
        let created = s
            .add_mfa_secret(json!({"name":"c","secret":SECRET}))
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();

        for bad_period in [0u64, 601, 9999] {
            let add_bad = s
                .add_mfa_secret(json!({"name":"x","secret":SECRET,"period":bad_period}))
                .await
                .is_err();
            let upd_bad = s
                .update_mfa_secret(&id, json!({"period": bad_period}))
                .await
                .is_err();
            assert_eq!(
                add_bad, upd_bad,
                "period={bad_period} 在 add 与 update 上的判定必须一致（add 拒绝={add_bad}，update 拒绝={upd_bad}）"
            );
            assert!(add_bad, "period={bad_period} 本应被两条路径都拒绝");
        }
    }
}
