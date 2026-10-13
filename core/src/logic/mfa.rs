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
        if let Some(digits) = params["digits"].as_u64() {
            updates.push(format!("digits={}", digits));
        }
        if let Some(period) = params["period"].as_u64() {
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
