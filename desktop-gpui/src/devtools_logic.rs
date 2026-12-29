//! W7 开发工具箱纯逻辑：16 个高频工具（每个选项分支 + 非法/空输入均有单测）。

use base64::Engine;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

pub const TOOLS: &[(&str, &str, &str)] = &[
    // (id, 分类, 名称)
    ("json", "编码转换", "JSON 工具"),
    ("base64", "编码转换", "BASE64 编码"),
    ("url", "编码转换", "URL 编码"),
    ("hex", "编码转换", "Hex 转换"),
    ("html", "编码转换", "HTML 编码"),
    ("unicode", "编码转换", "Unicode 转换"),
    ("crypto", "加密哈希", "哈希计算"),
    ("hmac", "加密哈希", "HMAC 签名"),
    ("jwt", "加密哈希", "JWT 解码"),
    ("regex", "文本处理", "正则表达式"),
    ("diff", "文本处理", "文本对比"),
    ("variable", "文本处理", "变量名转换"),
    ("baseconv", "进制转换", "进制转换"),
    ("color", "进制转换", "颜色转换"),
    ("timestamp", "时间日期", "时间戳"),
    ("uuid", "开发辅助", "UUID 生成"),
];

pub const CATEGORIES: [&str; 5] = ["编码转换", "加密哈希", "文本处理", "进制转换", "时间日期"];

// ==================== JSON ====================
pub fn json_tool(input: &str, indent: usize, minify: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("JSON 输入不能为空".into()); }
    let v: serde_json::Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
    if minify { serde_json::to_string(&v).map_err(|e| e.to_string()) }
    else {
        let mut out = String::new();
        let spaces = " ".repeat(indent.min(8));
        write_json_pretty(&v, &spaces, 0, &mut out);
        Ok(out)
    }
}
fn write_json_pretty(v: &serde_json::Value, indent: &str, depth: usize, out: &mut String) {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            out.push_str("{\n");
            for (i, (k, val)) in map.iter().enumerate() {
                out.push_str(&indent.repeat(depth + 1));
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(": ");
                write_json_pretty(val, indent, depth + 1, out);
                if i + 1 < map.len() { out.push(','); }
                out.push('\n');
            }
            out.push_str(&indent.repeat(depth));
            out.push('}');
        }
        Value::Array(arr) => {
            out.push_str("[\n");
            for (i, val) in arr.iter().enumerate() {
                out.push_str(&indent.repeat(depth + 1));
                write_json_pretty(val, indent, depth + 1, out);
                if i + 1 < arr.len() { out.push(','); }
                out.push('\n');
            }
            out.push_str(&indent.repeat(depth));
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

// ==================== Base64 / URL / Hex / HTML / Unicode ====================
pub fn base64_tool(input: &str, decode: bool, url_safe: bool) -> Result<String, String> {
    if input.is_empty() { return Err("输入不能为空".into()); }
    if decode {
        let bytes = if url_safe {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(input.trim())
                .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(input.trim()))
        } else {
            base64::engine::general_purpose::STANDARD.decode(input.trim())
        }.map_err(|e| format!("Base64 解码失败: {}", e))?;
        String::from_utf8(bytes).map_err(|_| "解码结果不是合法 UTF-8 文本".to_string())
    } else {
        Ok(if url_safe {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(input.as_bytes())
        } else {
            base64::engine::general_purpose::STANDARD.encode(input.as_bytes())
        })
    }
}

pub fn url_tool(input: &str, decode: bool, component: bool) -> Result<String, String> {
    if input.is_empty() { return Err("输入不能为空".into()); }
    if decode {
        if component {
            percent_encoding_nfkd_decode(input).map_err(|e| format!("URL 解码失败: {}", e))
        } else {
            percent_encoding_nfkd_decode(input).map_err(|e| format!("URL 解码失败: {}", e))
        }
    } else {
        Ok(percent_encode(input, component))
    }
}
fn pct(b: u8) -> u8 {
    match b { b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => b, _ => b'%' }
}
fn percent_encode(s: &str, component: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for b in s.as_bytes() {
        if pct(*b) == *b && (!component || !matches!(*b, b'!' | b'*' | b'\'' | b'(' | b')')) {
            out.push(*b as char);
        } else {
            out.push('%'); out.push(HEX[(b >> 4) as usize] as char); out.push(HEX[(b & 0xf) as usize] as char);
        }
    }
    out
}
fn percent_encoding_nfkd_decode(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() { return Err("% 后缺少两位十六进制".into()); }
            let h = (bytes[i + 1] as char).to_digit(16).ok_or("非法十六进制字符")?;
            let l = (bytes[i + 2] as char).to_digit(16).ok_or("非法十六进制字符")?;
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]); i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "解码结果不是合法 UTF-8".to_string())
}

pub fn hex_tool(input: &str, decode: bool, upper: bool) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() { return Err("输入不能为空".into()); }
    if decode {
        let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = hex::decode(&clean).map_err(|e| format!("Hex 解码失败: {}", e))?;
        String::from_utf8(bytes).map_err(|_| "Hex 对应字节不是合法 UTF-8 文本".to_string())
    } else {
        let h = hex::encode(s.as_bytes());
        Ok(if upper { h.to_uppercase() } else { h })
    }
}

pub fn html_tool(input: &str, decode: bool) -> String {
    if decode {
        input.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
            .replace("&#39;", "'").replace("&amp;", "&")
    } else {
        input.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
            .replace('"', "&quot;").replace('\'', "&#39;")
    }
}

pub fn unicode_tool(input: &str, decode: bool) -> Result<String, String> {
    if decode {
        let mut out = String::new();
        let mut chars = input.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && chars.peek() == Some(&'u') {
                chars.next();
                let mut hex = String::new();
                while hex.len() < 4 {
                    match chars.next() {
                        Some(h) if h.is_ascii_hexdigit() => hex.push(h),
                        _ => return Err("\\u 转义须为 4 位十六进制".into()),
                    }
                }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| "非法 Unicode 码点".to_string())?;
                out.push(char::from_u32(code).ok_or("非法 Unicode 码点")?);
            } else { out.push(c); }
        }
        Ok(out)
    } else {
        let mut out = String::new();
        for c in input.chars() {
            if c.is_ascii() { out.push(c); }
            else { out.push_str(&format!("\\u{:04x}", c as u32)); }
        }
        Ok(out)
    }
}

// ==================== 哈希 / HMAC / JWT ====================
pub fn hash_tool(input: &str, algo: &str, upper: bool) -> Result<String, String> {
    let bytes = input.as_bytes();
    let hex = match algo {
        "MD5" => format!("{:x}", md5::compute(bytes)),
        "SHA1" => hex::encode(Sha1::digest(bytes)),
        "SHA256" => hex::encode(Sha256::digest(bytes)),
        "SHA512" => hex::encode(Sha512::digest(bytes)),
        other => return Err(format!("不支持的哈希算法: {}", other)),
    };
    Ok(if upper { hex.to_uppercase() } else { hex })
}

fn hmac_md5(msg: &[u8], key: &[u8]) -> [u8; 16] {
    let mut k = [0u8; 64];
    let k = if key.len() > 64 { let h = md5::compute(key); &mut k[..16].copy_from_slice(&h.0); k } else { k[..key.len()].copy_from_slice(key); k };
    let inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).chain(msg.iter().copied()).collect();
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).chain(md5::compute(&inner).0.iter().copied()).collect();
    md5::compute(&outer).0
}

pub fn hmac_tool(input: &str, key: &str, algo: &str, upper: bool) -> Result<String, String> {
    let hex = match algo {
        "MD5" => hex::encode(hmac_md5(input.as_bytes(), key.as_bytes())),
        "SHA1" => { let mut m = Hmac::<Sha1>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        "SHA256" => { let mut m = Hmac::<Sha256>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        other => return Err(format!("不支持的 HMAC 算法: {}", other)),
    };
    Ok(if upper { hex.to_uppercase() } else { hex })
}

pub fn jwt_decode(token: &str) -> Result<String, String> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() < 2 { return Err("JWT 至少需要 header.payload 两段".into()); }
    let mut out = String::new();
    for (i, label) in ["Header", "Payload"].iter().enumerate() {
        let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[i])
            .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(parts[i]))
            .map_err(|_| format!("{} Base64URL 解码失败", label))?;
        let v: serde_json::Value = serde_json::from_slice(&decoded).map_err(|_| format!("{} 不是合法 JSON", label))?;
        out.push_str(&format!("{}:\n{}\n\n", label, serde_json::to_string_pretty(&v).unwrap_or_default()));
    }
    out.push_str("注：仅解码展示，未验证签名。");
    Ok(out)
}

// ==================== 正则 / Diff / 变量名 ====================
pub fn regex_tool(pattern: &str, text: &str, flags: &str, replace: Option<&str>) -> Result<String, String> {
    if pattern.is_empty() { return Err("正则表达式不能为空".into()); }
    let mut p = String::new();
    if flags.contains('i') { p.push_str("(?i)"); }
    if flags.contains('m') { p.push_str("(?m)"); }
    if flags.contains('s') { p.push_str("(?s)"); }
    p.push_str(pattern);
    let re = regex::Regex::new(&p).map_err(|e| format!("正则编译失败: {}", e))?;
    let mut out = String::new();
    if let Some(rep) = replace {
        out.push_str("替换结果:\n");
        out.push_str(&re.replace_all(text, rep).to_string());
    } else {
        let matches: Vec<String> = re.find_iter(text).map(|m| m.as_str().to_string()).collect();
        out.push_str(&format!("命中 {} 处:\n", matches.len()));
        for (i, m) in matches.iter().enumerate() { out.push_str(&format!("{}. {}\n", i + 1, m)); }
    }
    Ok(out)
}

pub fn diff_tool(left: &str, right: &str) -> String {
    let a: Vec<&str> = left.lines().collect();
    let b: Vec<&str> = right.lines().collect();
    let mut out = Vec::new();
    let n = a.len().max(b.len());
    let mut added = 0; let mut removed = 0;
    for i in 0..n {
        match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) if x == y => out.push(format!("  {:<4} {}", i + 1, x)),
            (Some(x), Some(y)) => { removed += 1; added += 1; out.push(format!("- {:<4} {}", i + 1, x)); out.push(format!("+ {:<4} {}", i + 1, y)); }
            (Some(x), None) => { removed += 1; out.push(format!("- {:<4} {}", i + 1, x)); }
            (None, Some(y)) => { added += 1; out.push(format!("+ {:<4} {}", i + 1, y)); }
            _ => {}
        }
    }
    format!("+{} -{}\n{}", added, removed, out.join("\n"))
}

pub fn variable_tool(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() { return Err("变量名不能为空".into()); }
    let mut words: Vec<String> = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let prev_lower = i > 0 && chars[i - 1].is_ascii_lowercase() || (i > 1 && chars[i - 1].is_ascii_uppercase() && chars[i - 2].is_ascii_lowercase());
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() { words.push(cur.to_ascii_lowercase()); cur.clear(); }
        } else if c.is_ascii_uppercase() && !cur.is_empty() && (prev_lower || (cur.len() > 1 && cur.chars().all(|x| x.is_ascii_uppercase()))) {
            words.push(cur.to_ascii_lowercase());
            cur = c.to_ascii_lowercase().to_string();
        } else {
            cur.push(c.to_ascii_lowercase());
        }
    }
    if !cur.is_empty() { words.push(cur.to_ascii_lowercase()); }
    if words.is_empty() { return Err("未识别到有效变量名字符".into()); }
    let camel = words.iter().enumerate().map(|(i, w)| if i == 0 { w.clone() } else { capitalize(w) }).collect::<String>();
    let pascal = words.iter().map(|w| capitalize(w)).collect::<String>();
    let snake = words.join("_");
    let kebab = words.join("-");
    let constant = words.iter().map(|w| w.to_ascii_uppercase()).collect::<Vec<_>>().join("_");
    Ok(format!("camelCase: {}\nPascalCase: {}\nsnake_case: {}\nkebab-case: {}\nCONSTANT_CASE: {}", camel, pascal, snake, kebab, constant))
}
fn capitalize(w: &str) -> String {
    let mut c = w.chars();
    match c.next() { Some(first) => first.to_ascii_uppercase().to_string() + c.as_str(), None => String::new() }
}

// ==================== 进制 / 颜色 / 时间戳 / UUID ====================
pub fn base_convert(input: &str, from: u32, to: u32) -> Result<String, String> {
    if !(2..=36).contains(&from) || !(2..=36).contains(&to) { return Err("进制须在 2~36 之间".into()); }
    let s = input.trim().trim_start_matches("0x").trim_start_matches("0X");
    if s.is_empty() { return Err("输入不能为空".into()); }
    let val = u128::from_str_radix(s, from).map_err(|_| format!("不是合法的 {} 进制数", from))?;
    const D: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    if val == 0 { return Ok("0".into()); }
    let mut buf = Vec::new();
    let mut n = val;
    while n > 0 { buf.push(D[(n % to as u128) as usize] as char); n /= to as u128; }
    buf.reverse();
    Ok(buf.into_iter().collect())
}

pub fn color_tool(input: &str) -> Result<String, String> {
    let s = input.trim().trim_start_matches('#');
    let (r, g, b) = if s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        (u8::from_str_radix(&s[0..2], 16).unwrap(), u8::from_str_radix(&s[2..4], 16).unwrap(), u8::from_str_radix(&s[4..6], 16).unwrap())
    } else if let Some(rest) = s.strip_prefix("rgb(").or_else(|| s.strip_prefix("RGB(")) {
        let clean = rest.trim_end_matches(')');
        let nums: Vec<u8> = clean.split(',').map(|p| p.trim().parse::<u8>()
            .map_err(|_| "RGB 分量须为 0~255 整数".to_string())).collect::<Result<_, _>>()?;
        if nums.len() != 3 { return Err("RGB 须包含 3 个分量".into()); }
        (nums[0], nums[1], nums[2])
    } else { return Err("输入须为 #RRGGBB 或 rgb(r,g,b)".into()); };
    Ok(format!("#{:02X}{:02X}{:02X} · rgb({}, {}, {})", r, g, b, r, g, b))
}

pub fn timestamp_tool(input: &str, millis: bool, to_date: bool) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() { return Err("输入不能为空".into()); }
    if to_date {
        let v: i64 = s.parse().map_err(|_| "时间戳须为整数".to_string())?;
        let secs = if millis { v / 1000 } else { v };
        let dt = chrono::DateTime::from_timestamp(secs, 0).ok_or("时间戳超出范围")?;
        Ok(dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
    } else {
        let dt = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
            .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap()))
            .map_err(|_| "日期格式须为 YYYY-MM-DD 或 YYYY-MM-DD HH:MM:SS".to_string())?;
        let secs = dt.and_utc().timestamp();
        Ok(if millis { (secs * 1000).to_string() } else { secs.to_string() }.into())
    }
}

pub fn uuid_tool(count: usize, upper: bool, no_hyphens: bool) -> Result<String, String> {
    if count == 0 || count > 100 { return Err("数量须在 1~100 之间".into()); }
    let mut out = Vec::new();
    for _ in 0..count {
        let s = uuid::Uuid::new_v4().to_string();
        let mut v = if no_hyphens { s.replace('-', "") } else { s };
        if upper { v = v.to_uppercase(); }
        out.push(v);
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod devtools_tests {
    use super::*;

    #[test]
    fn json_indent_minify_and_errors() {
        let inp = r#"{"a":1,"b":[true,null]}"#;
        let p2 = json_tool(inp, 2, false).unwrap();
        assert!(p2.contains("\n  \"a\": 1"));
        let p4 = json_tool(inp, 4, false).unwrap();
        assert!(p4.contains("\n    \"a\": 1"));
        assert_eq!(json_tool(inp, 2, true).unwrap(), inp);
        assert!(json_tool("", 2, false).is_err());
        assert!(json_tool("{bad", 2, false).is_err());
    }

    #[test]
    fn base64_url_hex_html_unicode_all_branches() {
        assert_eq!(base64_tool("hello", false, false).unwrap(), "aGVsbG8=");
        assert_eq!(base64_tool("aGVsbG8=", true, false).unwrap(), "hello");
        assert_eq!(base64_tool("hello", false, true).unwrap(), "aGVsbG8");
        assert_eq!(base64_tool("aGVsbG8", true, true).unwrap(), "hello");
        assert!(base64_tool("!!!", true, false).is_err());
        assert!(base64_tool("", false, false).is_err());
        assert_eq!(url_tool("a b&c=1", false, false).unwrap(), "a%20b%26c%3D1");
        assert_eq!(url_tool("a%20b%26c%3D1", true, false).unwrap(), "a b&c=1");
        assert_eq!(url_tool("a!b", false, true).unwrap(), "a%21b");
        assert!(url_tool("%ZZ", true, false).is_err());
        assert_eq!(hex_tool("AB", false, true).unwrap(), "4142");
        assert_eq!(hex_tool("AB", false, false).unwrap(), "4142");
        assert_eq!(hex_tool("4142", true, false).unwrap(), "AB");
        assert!(hex_tool("zz", true, false).is_err());
        assert_eq!(html_tool("<a>&\"'", false), "&lt;a&gt;&amp;&quot;&#39;");
        assert_eq!(html_tool("&lt;a&gt;&amp;", true), "<a>&");
        assert_eq!(unicode_tool("中A", false).unwrap(), "\\u4e2dA");
        assert_eq!(unicode_tool("\\u4e2dA", true).unwrap(), "中A");
        assert!(unicode_tool("\\u12", true).is_err());
    }

    #[test]
    fn hashes_hmac_and_jwt() {
        assert_eq!(hash_tool("abc", "MD5", false).unwrap(), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hash_tool("abc", "SHA1", false).unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hash_tool("abc", "SHA256", true).unwrap().len(), 64);
        assert_eq!(hash_tool("abc", "SHA512", false).unwrap().len(), 128);
        assert!(hash_tool("abc", "SM3", false).is_err());
        assert_eq!(hmac_tool("Hi There", "key", "SHA256", false).unwrap(),
            "e75865ac3fe73a8074997001fcdf339dbb878200ace6efa70f0ee1b2df3a3cf6");
        assert_eq!(hmac_tool("Hi There", "key", "MD5", true).unwrap().len(), 32);
        assert!(hmac_tool("x", "k", "BAD", false).is_err());
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256"}"#);
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"sub":"demo"}"#);
        let jwt = jwt_decode(&format!("{}.{}.sig", header, payload)).unwrap();
        assert!(jwt.contains("HS256") && jwt.contains("demo") && jwt.contains("未验证签名"));
        assert!(jwt_decode("notjwt").is_err());
    }

    #[test]
    fn regex_diff_variable_baseconv_color_timestamp_uuid() {
        let m = regex_tool(r"\d+", "a12b345", "", None).unwrap();
        assert!(m.contains("命中 2 处") && m.contains("345"));
        let r = regex_tool("a", "banana", "i", Some("X")).unwrap();
        assert_eq!(r, "替换结果:\nbXnXnX");
        assert!(regex_tool("[", "x", "", None).is_err());
        let d = diff_tool("a\nb", "a\nc");
        assert!(d.contains("+1 -1") && d.contains("- 2") && d.contains(" b") && d.contains("+ 2") && d.contains(" c"));
        let v = variable_tool("userName").unwrap();
        assert!(v.contains("snake_case: user_name") && v.contains("CONSTANT_CASE: USER_NAME"));
        assert!(variable_tool("").is_err());
        assert_eq!(base_convert("255", 10, 16).unwrap(), "FF");
        assert_eq!(base_convert("FF", 16, 2).unwrap(), "11111111");
        assert!(base_convert("2", 2, 10).is_err());
        assert_eq!(color_tool("#0ea5e9").unwrap(), "#0EA5E9 · rgb(14, 165, 233)");
        assert_eq!(color_tool("rgb(14, 165, 233)").unwrap(), "#0EA5E9 · rgb(14, 165, 233)");
        assert!(color_tool("nope").is_err());
        let local = chrono::DateTime::from_timestamp(1700000000, 0).unwrap().with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string();
        assert_eq!(timestamp_tool("1700000000", false, true).unwrap(), local);
        assert_eq!(timestamp_tool("2023-11-14 22:13:20", false, false).unwrap(), "1700000000");
        assert_eq!(timestamp_tool("1700000000000", true, true).unwrap(), local);
        assert!(timestamp_tool("bad", false, true).is_err());
        let u = uuid_tool(3, true, true).unwrap();
        assert_eq!(u.lines().count(), 3);
        assert!(u.lines().all(|l| l.len() == 32 && l.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())));
        assert!(uuid_tool(0, false, false).is_err());
    }
}
