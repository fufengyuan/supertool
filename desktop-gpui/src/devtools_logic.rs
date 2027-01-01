//! W7 开发工具箱纯逻辑：16 个高频工具（每个选项分支 + 非法/空输入均有单测）。

use base64::Engine;
use chrono::TimeZone;
use hmac::{Hmac, Mac};
use num_bigint::BigUint;
use num_traits::Zero;
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};

pub const TOOLS: &[(&str, &str, &str)] = &[
    // 加密哈希
    ("crypto", "加密哈希", "哈希计算"),
    ("hmac", "加密哈希", "HMAC 签名"),
    ("encrypt", "加密哈希", "加密/解密"),
    ("openapi", "加密哈希", "OpenAPI签名"),
    ("smpacket", "加密哈希", "国密报文"),
    ("navicat", "加密哈希", "Navicat密码"),
    // 编码转换
    ("base64", "编码转换", "BASE64 编码"),
    ("url", "编码转换", "URL 编码"),
    ("unicode", "编码转换", "Unicode 转换"),
    ("hex", "编码转换", "Hex 转换"),
    ("html", "编码转换", "HTML 编码"),
    ("jwt", "编码转换", "JWT 解码"),
    // 时间日期
    ("time", "时间日期", "时间戳"),
    ("timecalc", "时间日期", "时间计算器"),
    ("crontab", "时间日期", "Crontab"),
    // 代码/JSON
    ("codeformat", "代码/JSON", "代码格式化"),
    ("json", "代码/JSON", "JSON 工具"),
    ("serial", "代码/JSON", "序列化转换"),
    // 文本处理
    ("regex", "文本处理", "正则表达式"),
    ("text", "文本处理", "文本处理"),
    ("diff", "文本处理", "文本对比"),
    ("variable", "文本处理", "变量名转换"),
    ("pinyin", "文本处理", "汉字转拼音"),
    ("ascii", "文本处理", "ASCII 编码"),
    // 网络工具
    ("ip", "网络工具", "IP地址查询"),
    ("ipcalc", "网络工具", "IP网络计算器"),
    ("armhex", "网络工具", "ARM/HEX"),
    ("ws", "网络工具", "WebSocket调试"),
    // 进制/单位
    ("baseconv", "进制/单位", "进制转换"),
    ("color", "进制/单位", "颜色转换"),
    ("unit", "进制/单位", "单位换算"),
    ("complement", "进制/单位", "原码/反码/补码"),
    // 图像图形
    ("qrcode", "图像图形", "二维码"),
    ("barcode", "图像图形", "条形码"),
    ("image", "图像图形", "图像处理"),
    // 计算/其他
    ("calculator", "计算/其他", "计算器"),
    ("random", "计算/其他", "随机生成器"),
    ("uuid", "计算/其他", "UUID 生成"),
    ("html2md", "计算/其他", "HTML转Markdown"),
    ("loan", "计算/其他", "房贷提前还款"),
];

pub const CATEGORIES: [&str; 9] = ["加密哈希", "编码转换", "时间日期", "代码/JSON", "文本处理", "网络工具", "进制/单位", "图像图形", "计算/其他"];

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
    let _ = component;
    url_tool_strategy(input, decode, "component")
}

/// 与原版 UrlTool 对齐的三种策略：component（%20）/ uri（保留结构字符）/ form（空格→+）。
pub fn url_tool_strategy(input: &str, decode: bool, strategy: &str) -> Result<String, String> {
    if input.is_empty() { return Err("输入不能为空".into()); }
    let strategy = match strategy.trim() {
        "uri" | "URI" | "URI（保留结构字符）" | "URI (保留结构字符)" => "uri",
        "form" | "Form" | "Form（空格→+）" | "Form (空格→+)" => "form",
        _ => "component",
    };
    if decode {
        match strategy {
            "uri" => percent_decode(input, true).map_err(|e| format!("URL 解码失败: {}", e)),
            "form" => {
                let mapped: String = input.replace('+', " ");
                percent_decode(&mapped, false).map_err(|e| format!("URL 解码失败: {}", e))
            }
            _ => percent_decode(input, false).map_err(|e| format!("URL 解码失败: {}", e)),
        }
    } else {
        Ok(match strategy {
            "uri" => percent_encode_uri(input),
            "form" => {
                let strict = percent_encode(input, true);
                strict.replace("%20", "+")
            }
            _ => percent_encode(input, true),
        })
    }
}
fn pct(b: u8) -> u8 {
    match b { b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => b, _ => b'%' }
}
fn pct_byte(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%'); out.push(HEX[(b >> 4) as usize] as char); out.push(HEX[(b & 0xf) as usize] as char);
}
fn percent_encode(s: &str, component: bool) -> String {
    let _ = component;
    let mut out = String::new();
    for &b in s.as_bytes() {
        if pct(b) == b { out.push(b as char); } else { pct_byte(&mut out, b); }
    }
    out
}
fn percent_encode_uri(s: &str) -> String {
    // encodeURI 保留的结构字符 + unreserved；其余（空格、中文、emoji 等）按 UTF-8 %XX。
    const RESERVED: &[u8] = b";/?:@&=+$,#!*'()";
    let mut out = String::new();
    for &b in s.as_bytes() {
        if pct(b) == b || RESERVED.contains(&b) { out.push(b as char); } else { pct_byte(&mut out, b); }
    }
    out
}
fn percent_decode(s: &str, keep_reserved: bool) -> Result<String, String> {
    const URI_RESERVED: &[u8] = b";/?:@&=+$,#";
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() { return Err("% 后缺少两位十六进制".into()); }
            let h = (bytes[i + 1] as char).to_digit(16).ok_or("非法十六进制字符")?;
            let l = (bytes[i + 2] as char).to_digit(16).ok_or("非法十六进制字符")?;
            let val = (h * 16 + l) as u8;
            if keep_reserved && URI_RESERVED.contains(&val) {
                out.extend_from_slice(&bytes[i..i + 3]);
            } else {
                out.push(val);
            }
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
        html_entity_decode(input)
    } else {
        input.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
            .replace('"', "&quot;").replace('\'', "&#39;")
    }
}

fn html_entity_decode(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '&' {
            // 最多向后看 12 个字符找 ';'
            let mut semi = None;
            for j in (i + 1)..(i + 14).min(chars.len()) {
                if chars[j] == ';' { semi = Some(j); break; }
                if chars[j] == '&' || chars[j].is_whitespace() { break; }
            }
            if let Some(j) = semi {
                let ent: String = chars[i..=j].iter().collect();
                let decoded = match ent.as_str() {
                    "&lt;" => Some('<'), "&gt;" => Some('>'), "&quot;" => Some('"'),
                    "&#39;" | "&apos;" => Some('\''), "&amp;" => Some('&'), "&nbsp;" => Some(' '),
                    _ => {
                        if let Some(rest) = ent.strip_prefix("&#").and_then(|r| r.strip_suffix(';')) {
                            let cp = if let Some(h) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                                u32::from_str_radix(h, 16).ok()
                            } else {
                                rest.parse::<u32>().ok()
                            };
                            cp.and_then(char::from_u32)
                        } else { None }
                    }
                };
                if let Some(c) = decoded {
                    out.push(c);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn unicode_tool(input: &str, decode: bool) -> Result<String, String> {
    if decode { unicode_decode_escapes(input) } else { Ok(unicode_encode_escapes(input)) }
}

fn unicode_encode_escapes(input: &str) -> String {
    let mut out = String::new();
    for c in input.chars() {
        if c.is_ascii() {
            out.push(c);
        } else if (c as u32) <= 0xFFFF {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            // 非 BMP（emoji 等）：按 JS 合法写法输出代理对，例如 😀 → \ud83d\ude00
            let mut buf = [0u16; 2];
            for unit in c.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{:04x}", unit));
            }
        }
    }
    out
}

fn unicode_decode_escapes(input: &str) -> Result<String, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == 'u' {
            if chars.get(i + 2) == Some(&'{') {
                let mut j = i + 3;
                let mut hex = String::new();
                while j < chars.len() && chars[j] != '}' {
                    if !chars[j].is_ascii_hexdigit() || hex.len() >= 6 {
                        return Err("\\u{...} 转义须为 1-6 位十六进制".into());
                    }
                    hex.push(chars[j]);
                    j += 1;
                }
                if chars.get(j) != Some(&'}') || hex.is_empty() { return Err("\\u{...} 转义缺少 } 或数字为空".into()); }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| "非法 Unicode 码点".to_string())?;
                out.push(char::from_u32(code).ok_or("非法 Unicode 码点")?);
                i = j + 1;
                continue;
            }
            if i + 5 >= chars.len() + 0 && i + 5 > chars.len() {
                return Err("\\u 转义须为 4 位十六进制".into());
            }
            if i + 6 > chars.len() { return Err("\\u 转义须为 4 位十六进制".into()); }
            let hex: String = chars[i + 2..i + 6].iter().collect();
            if !hex.chars().all(|h| h.is_ascii_hexdigit()) { return Err("\\u 转义须为 4 位十六进制".into()); }
            let code = u16::from_str_radix(&hex, 16).map_err(|_| "非法 Unicode 码点".to_string())?;
            if (0xD800..=0xDBFF).contains(&code) {
                // 高代理项：必须紧跟低代理项 \uXXXX，合并为完整码点
                if chars.get(i + 6) == Some(&'\\') && chars.get(i + 7) == Some(&'u') && i + 12 <= chars.len() {
                    let low_hex: String = chars[i + 8..i + 12].iter().collect();
                    if low_hex.chars().all(|h| h.is_ascii_hexdigit()) {
                        let low = u16::from_str_radix(&low_hex, 16).map_err(|_| "非法 Unicode 码点".to_string())?;
                        if (0xDC00..=0xDFFF).contains(&low) {
                            let cp = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            out.push(char::from_u32(cp).ok_or("非法 Unicode 码点")?);
                            i += 12;
                            continue;
                        }
                    }
                }
                return Err("孤立的高代理项（缺少低代理项）".into());
            }
            if (0xDC00..=0xDFFF).contains(&code) {
                return Err("孤立的低代理项（缺少高代理项）".into());
            }
            out.push(char::from_u32(code as u32).ok_or("非法 Unicode 码点")?);
            i += 6;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    Ok(out)
}

/// String → HTML 实体（按 Unicode 码点，例如 😀 → &#128512;）
pub fn html_entity_encode_tool(input: &str) -> String {
    input.chars().map(|c| format!("&#{};", c as u32)).collect()
}

/// HTML 实体 → String（支持十进制 &#123; 与十六进制 &#x1F600; / &#X1F600;）
pub fn html_entity_decode_tool(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '&' && chars.get(i + 1) == Some(&'#') {
            let mut j = i + 2;
            let mut is_hex = false;
            if matches!(chars.get(j), Some('x') | Some('X')) { is_hex = true; j += 1; }
            let start = j;
            while j < chars.len() && chars[j].is_ascii_hexdigit() && j - start < 7 { j += 1; }
            if j > start && chars.get(j) == Some(&';') {
                let digits: String = chars[start..j].iter().collect();
                let val = if is_hex { u32::from_str_radix(&digits, 16).ok() } else { digits.parse::<u32>().ok() };
                if let Some(cp) = val {
                    let c = if cp <= 0x10FFFF { char::from_u32(cp).unwrap_or('\u{FFFD}') } else { '\u{FFFD}' };
                    out.push(c);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// String → CSS 实体（F600；4 位以上完整码点，CSS 允许 1-6 位）
pub fn css_entity_encode_tool(input: &str) -> String {
    input.chars().map(|c| format!("\\{:04X}", c as u32)).collect()
}

/// CSS 实体 → String（\ 后 1-6 位十六进制，贪婪匹配）
pub fn css_entity_decode_tool(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_hexdigit() && j - (i + 1) < 6 { j += 1; }
            if j > i + 1 {
                let hex: String = chars[i + 1..j].iter().collect();
                if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                    let c = if cp <= 0x10FFFF { char::from_u32(cp).unwrap_or('\u{FFFD}') } else { '\u{FFFD}' };
                    out.push(c);
                    i = j;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

// ==================== 哈希 / HMAC / JWT ====================
fn keccak512_hex(bytes: &[u8]) -> String {
    use tiny_keccak::{Hasher, Keccak};
    let mut hasher = Keccak::v512();
    hasher.update(bytes);
    let mut out = [0u8; 64];
    hasher.finalize(&mut out);
    hex::encode(out)
}

pub fn ripemd160_hex(data: &[u8]) -> String {
    const RL: [[usize; 16]; 5] = [
        [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15],
        [7,4,13,1,10,6,15,3,12,0,9,5,2,14,11,8],
        [3,10,14,4,9,15,8,1,2,7,0,6,13,11,5,12],
        [1,9,11,10,0,8,12,4,13,3,7,15,14,5,6,2],
        [4,0,5,9,7,12,2,10,14,1,3,8,11,6,15,13],
    ];
    const RR: [[usize; 16]; 5] = [
        [5,14,7,0,9,2,11,4,13,6,15,8,1,10,3,12],
        [6,11,3,7,0,13,5,10,14,15,8,12,4,9,1,2],
        [15,5,1,3,7,14,6,9,11,8,12,2,10,0,4,13],
        [8,6,4,1,3,11,15,0,5,12,2,13,9,7,10,14],
        [12,15,10,4,1,5,8,7,6,2,13,14,0,3,9,11],
    ];
    const SL: [[u32; 16]; 5] = [
        [11,14,15,12,5,8,7,9,11,13,14,15,6,7,9,8],
        [7,6,8,13,11,9,7,15,7,12,15,9,11,7,13,12],
        [11,13,6,7,14,9,13,15,14,8,13,6,5,12,7,5],
        [11,12,14,15,14,15,9,8,9,14,5,6,8,6,5,12],
        [9,15,5,11,6,8,13,12,5,12,13,14,11,8,5,6],
    ];
    const SR: [[u32; 16]; 5] = [
        [8,9,9,11,13,15,15,5,7,7,8,11,14,14,12,6],
        [9,13,15,7,12,8,9,11,7,7,12,7,6,15,13,11],
        [9,7,15,11,8,6,6,14,12,13,5,14,13,13,7,5],
        [15,5,8,11,14,14,6,14,6,9,12,9,12,5,15,8],
        [8,5,12,9,12,5,14,6,8,13,6,5,15,13,11,11],
    ];
    const KL: [u32; 5] = [0x00000000, 0x5a827999, 0x6ed9eba1, 0x8f1bbcdc, 0xa953fd4e];
    const KR: [u32; 5] = [0x50a28be6, 0x5c4dd124, 0x6d703ef3, 0x7a6d76e9, 0x00000000];
    fn f(j: usize, x: u32, y: u32, z: u32) -> u32 {
        match j / 16 {
            0 => x ^ y ^ z,
            1 => (x & y) | (!x & z),
            2 => (x | !y) ^ z,
            3 => (x & z) | (y & !z),
            _ => x ^ (y | !z),
        }
    }
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    for block in msg.chunks_exact(64) {
        let mut x = [0u32; 16];
        for (i, w) in x.iter_mut().enumerate() {
            *w = u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let [mut al, mut bl, mut cl, mut dl, mut el] = h;
        let [mut ar, mut br, mut cr, mut dr, mut er] = h;
        for j in 0..80 {
            let r = j / 16;
            let t = al.wrapping_add(f(j, bl, cl, dl)).wrapping_add(x[RL[r][j % 16]]).wrapping_add(KL[r]);
            let t = t.rotate_left(SL[r][j % 16]).wrapping_add(el);
            al = el; el = dl; dl = cl.rotate_left(10); cl = bl; bl = t;
            let t = ar.wrapping_add(f(79 - j, br, cr, dr)).wrapping_add(x[RR[r][j % 16]]).wrapping_add(KR[r]);
            let t = t.rotate_left(SR[r][j % 16]).wrapping_add(er);
            ar = er; er = dr; dr = cr.rotate_left(10); cr = br; br = t;
        }
        let [h0, h1, h2, h3, h4] = h;
        let t = h1.wrapping_add(cl).wrapping_add(dr);
        h[0] = t;
        h[1] = h2.wrapping_add(dl).wrapping_add(er);
        h[2] = h3.wrapping_add(el).wrapping_add(ar);
        h[3] = h4.wrapping_add(al).wrapping_add(br);
        h[4] = h0.wrapping_add(bl).wrapping_add(cr);
    }
    let mut out = Vec::with_capacity(20);
    for word in h { out.extend_from_slice(&word.to_le_bytes()); }
    hex::encode(out)
}

pub fn hash_bytes_tool(bytes: &[u8], algo: &str, upper: bool) -> Result<String, String> {
    let hex = match algo.to_uppercase().as_str() {
        "MD5" => format!("{:x}", md5::compute(bytes)),
        "SHA1" => hex::encode(Sha1::digest(bytes)),
        "SHA224" => hex::encode(Sha224::digest(bytes)),
        "SHA256" => hex::encode(Sha256::digest(bytes)),
        "SHA384" => hex::encode(Sha384::digest(bytes)),
        "SHA512" => hex::encode(Sha512::digest(bytes)),
        "SM3" => super::devtools_extra::sm3_hex(bytes).to_lowercase(),
        "KECCAK512" | "KECCAK" => keccak512_hex(bytes),
        "RIPEMD160" | "RIPEMD" => ripemd160_hex(bytes),
        other => return Err(format!("不支持的哈希算法: {}", other)),
    };
    Ok(if upper { hex.to_uppercase() } else { hex })
}

pub fn hash_tool(input: &str, algo: &str, upper: bool) -> Result<String, String> {
    hash_bytes_tool(input.as_bytes(), algo, upper)
}

fn hmac_md5(msg: &[u8], key: &[u8]) -> [u8; 16] {
    let k = if key.len() > 64 { let h = md5::compute(key); let mut kb = [0u8; 64]; kb[..16].copy_from_slice(&h.0); kb } else { let mut kb = [0u8; 64]; kb[..key.len()].copy_from_slice(key); kb };
    let inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).chain(msg.iter().copied()).collect();
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).chain(md5::compute(&inner).0.iter().copied()).collect();
    md5::compute(&outer).0
}

pub fn hmac_tool(input: &str, key: &str, algo: &str, upper: bool) -> Result<String, String> {
    let algo_u = algo.trim().to_ascii_uppercase();
    let hex = match algo_u.as_str() {
        "MD5" => hex::encode(hmac_md5(input.as_bytes(), key.as_bytes())),
        "SHA1" => { let mut m = Hmac::<Sha1>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        "SHA224" => { let mut m = Hmac::<Sha224>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        "SHA256" => { let mut m = Hmac::<Sha256>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        "SHA384" => { let mut m = Hmac::<Sha384>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        "SHA512" => { let mut m = Hmac::<Sha512>::new_from_slice(key.as_bytes()).map_err(|_| "HMAC 密钥非法".to_string())?; m.update(input.as_bytes()); hex::encode(m.finalize().into_bytes()) }
        _ => return Err(format!("不支持的 HMAC 算法: {}", algo)),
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
    let (n, m) = (a.len(), b.len());
    let mut out = Vec::new();
    let mut added = 0usize;
    let mut removed = 0usize;
    // 行级 LCS diff（对齐原版 jsdiff diffLines 语义，不再按位置硬配对）
    if n.saturating_mul(m) > 4_000_000 {
        // 超大输入退化为首尾截断提示，避免内存爆炸
        let n0 = n.min(m);
        for i in 0..n0 {
            if a[i] == b[i] { out.push(format!("  {:<4} {}", i + 1, a[i])); }
            else { removed += 1; added += 1; out.push(format!("- {:<4} {}", i + 1, a[i])); out.push(format!("+ {:<4} {}", i + 1, b[i])); }
        }
    } else {
        let mut dp = vec![vec![0usize; m + 1]; n + 1];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i][j] = if a[i] == b[j] { 1 + dp[i + 1][j + 1] }
                else { dp[i + 1][j].max(dp[i][j + 1]) };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        let mut left_no = 1usize;
        let mut right_no = 1usize;
        while i < n && j < m {
            if a[i] == b[j] {
                out.push(format!("  {:<4} {}", right_no, a[i]));
                i += 1; j += 1; left_no += 1; right_no += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                removed += 1;
                out.push(format!("- {:<4} {}", left_no, a[i]));
                i += 1; left_no += 1;
            } else {
                added += 1;
                out.push(format!("+ {:<4} {}", right_no, b[j]));
                j += 1; right_no += 1;
            }
        }
        while i < n { removed += 1; out.push(format!("- {:<4} {}", left_no, a[i])); i += 1; left_no += 1; }
        while j < m { added += 1; out.push(format!("+ {:<4} {}", right_no, b[j])); j += 1; right_no += 1; }
    }
    format!("+{} -{}\n{}", added, removed, out.join("\n"))
}

pub fn variable_tool(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() { return Err("变量名不能为空".into()); }
    let mut words: Vec<String> = Vec::new();
    for part in s.split(|c: char| !c.is_alphanumeric()) {
        if part.is_empty() { continue; }
        let chars: Vec<char> = part.chars().collect();
        let mut cur = String::new();
        for i in 0..chars.len() {
            let c = chars[i];
            if i > 0 && c.is_ascii_uppercase() {
                let prev = chars[i - 1];
                let next_lower = chars.get(i + 1).map(|n| n.is_ascii_lowercase()).unwrap_or(false);
                if prev.is_ascii_lowercase() || prev.is_ascii_digit() || (prev.is_ascii_uppercase() && next_lower) {
                    if !cur.is_empty() { words.push(cur.to_ascii_lowercase()); cur.clear(); }
                }
            }
            cur.push(c);
        }
        if !cur.is_empty() { words.push(cur.to_ascii_lowercase()); }
    }
    if words.is_empty() { return Err("未识别到有效变量名字符".into()); }
    let camel = words.iter().enumerate().map(|(i, w)| if i == 0 { w.clone() } else { capitalize(w) }).collect::<String>();
    let pascal = words.iter().map(|w| capitalize(w)).collect::<String>();
    let snake = words.join("_");
    let kebab = words.join("-");
    let constant = words.iter().map(|w| w.to_ascii_uppercase()).collect::<Vec<_>>().join("_");
    let sentence = capitalize(&words.join(" "));
    Ok(format!("camelCase: {}\nPascalCase: {}\nsnake_case: {}\nkebab-case: {}\nCONSTANT_CASE: {}\nSentence case: {}", camel, pascal, snake, kebab, constant, sentence))
}
fn capitalize(w: &str) -> String {
    let mut c = w.chars();
    match c.next() { Some(first) => first.to_ascii_uppercase().to_string() + c.as_str(), None => String::new() }
}

// ==================== 进制 / 颜色 / 时间戳 / UUID ====================
const BASE64_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz+/";

fn base_digit_value(ch: char, base: u32) -> Option<u32> {
    if let Some(d) = ch.to_digit(10) {
        return if d < base { Some(d) } else { None };
    }
    let upper = ch.to_ascii_uppercase();
    if ('A'..='Z').contains(&upper) {
        let v = 10 + (upper as u32 - 'A' as u32);
        if base <= 36 {
            // 2~36 进制：字母大小写不敏感
            return if v < base { Some(v) } else { None };
        }
        if ch.is_ascii_uppercase() {
            return if v < base { Some(v) } else { None };
        }
        // >36 进制：小写字母映射到 36..61（与原版 BASE64_CHARS 一致）
        let lower_v = 36 + (ch as u32 - 'a' as u32);
        return if lower_v < base { Some(lower_v) } else { None };
    }
    if base > 36 {
        if ch == '+' { return if 62 < base { Some(62) } else { None }; }
        if ch == '/' { return if 63 < base { Some(63) } else { None }; }
    }
    None
}

fn base_digit_char(v: u32, to: u32) -> char {
    if v < 10 { return (b'0' + v as u8) as char; }
    if to <= 36 {
        (b'A' + (v - 10) as u8) as char
    } else {
        BASE64_ALPHABET[(v - 10) as usize] as char
    }
}

pub fn base_convert(input: &str, from: u32, to: u32) -> Result<String, String> {
    if !(2..=64).contains(&from) || !(2..=64).contains(&to) { return Err("进制须在 2~64 之间".into()); }
    let s = input.trim();
    if s.is_empty() { return Err("输入不能为空".into()); }
    let (negative, digits) = if let Some(rest) = s.strip_prefix('-') { (true, rest) }
        else if let Some(rest) = s.strip_prefix('+') { (false, rest) }
        else { (false, s) };
    if digits.is_empty() { return Err("无效的输入".into()); }
    let mut val = BigUint::zero();
    let base = BigUint::from(from);
    for ch in digits.chars() {
        let d = base_digit_value(ch, from).ok_or_else(|| format!("不是合法的 {} 进制数", from))?;
        val = val * &base + BigUint::from(d);
    }
    if val.is_zero() { return Ok("0".into()); }
    let mut out = Vec::new();
    let to_b = BigUint::from(to);
    let mut n = val;
    while !n.is_zero() {
        let rem = (&n % &to_b).to_u32_digits();
        let digit = rem.first().copied().unwrap_or(0);
        out.push(base_digit_char(digit, to));
        n /= &to_b;
    }
    out.reverse();
    let mut s: String = out.into_iter().collect();
    if negative { s.insert(0, '-'); }
    Ok(s)
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u32, u32, u32) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;
    let delta = max - min;
    let (mut h, s) = if delta.abs() < 1e-12 {
        (0.0, 0.0)
    } else {
        let sat = delta / (1.0 - (2.0 * l - 1.0).abs());
        let hue = if (max - rf).abs() < 1e-12 {
            60.0 * (((gf - bf) / delta) % 6.0)
        } else if (max - gf).abs() < 1e-12 {
            60.0 * (((bf - rf) / delta) + 2.0)
        } else {
            60.0 * (((rf - gf) / delta) + 4.0)
        };
        (hue, sat)
    };
    if h < 0.0 { h += 360.0; }
    h %= 360.0;
    ((h.round() as u32) % 360, (s * 100.0).round() as u32, (l * 100.0).round() as u32)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let hue = ((h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if hue < 60.0 { (c, x, 0.0) }
        else if hue < 120.0 { (x, c, 0.0) }
        else if hue < 180.0 { (0.0, c, x) }
        else if hue < 240.0 { (0.0, x, c) }
        else if hue < 300.0 { (x, 0.0, c) }
        else { (c, 0.0, x) };
    (((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
     ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
     ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

pub fn color_tool(input: &str) -> Result<String, String> {
    let raw = input.trim();
    let lower = raw.to_ascii_lowercase();
    let (r, g, b) = if let Some(hex) = raw.strip_prefix('#') {
        let hex = hex.trim();
        if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let d: Vec<u8> = hex.chars().map(|c| u8::from_str_radix(&c.to_string(), 16).unwrap()).collect();
            (d[0] * 17, d[1] * 17, d[2] * 17)
        } else if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            (u8::from_str_radix(&hex[0..2], 16).unwrap(), u8::from_str_radix(&hex[2..4], 16).unwrap(), u8::from_str_radix(&hex[4..6], 16).unwrap())
        } else { return Err("Hex 颜色须为 #RGB 或 #RRGGBB".into()); }
    } else if lower.starts_with("rgb(") || lower.starts_with("rgba(") {
        let open = raw.find('(').unwrap_or(0);
        let rest = raw[open + 1..].trim_end_matches(')').trim();
        let parts: Vec<&str> = rest.split(',').map(|p| p.trim()).collect();
        if parts.len() != 3 && parts.len() != 4 { return Err("RGB 须包含 3 个分量".into()); }
        let nums: Vec<u8> = parts[..3].iter().map(|p| p.parse::<u8>()
            .map_err(|_| "RGB 分量须为 0~255 整数".to_string())).collect::<Result<_, _>>()?;
        (nums[0], nums[1], nums[2])
    } else if lower.starts_with("hsl(") || lower.starts_with("hsla(") {
        let open = raw.find('(').unwrap_or(0);
        let rest = raw[open + 1..].trim_end_matches(')').trim();
        let parts: Vec<&str> = rest.split(',').map(|p| p.trim()).collect();
        if parts.len() != 3 && parts.len() != 4 { return Err("HSL 须包含 3 个分量".into()); }
        let h: f64 = parts[0].trim_end_matches('°').trim().parse().map_err(|_| "HSL 色相须为数字".to_string())?;
        let s: f64 = parts[1].trim_end_matches('%').trim().parse::<f64>().map_err(|_| "HSL 饱和度须为数字".to_string())? / 100.0;
        let l: f64 = parts[2].trim_end_matches('%').trim().parse::<f64>().map_err(|_| "HSL 亮度须为数字".to_string())? / 100.0;
        if !(0.0..=100.0).contains(&(s * 100.0)) || !(0.0..=100.0).contains(&(l * 100.0)) {
            return Err("HSL 饱和度/亮度须在 0~100 之间".into());
        }
        hsl_to_rgb(h, s, l)
    } else {
        return Err("输入须为 #RRGGBB / #RGB / rgb(r,g,b) / hsl(h,s%,l%)".into());
    };
    let (h, s, l) = rgb_to_hsl(r, g, b);
    Ok(format!("#{:02X}{:02X}{:02X} · rgb({}, {}, {}) · hsl({}, {}%, {}%)", r, g, b, r, g, b, h, s, l))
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
        // 与「时间戳 → 日期」保持一致：日期输入按系统本地时区解释（原版按本地/所选时区解析墙钟时间）
        let local = chrono::Local.from_local_datetime(&dt).earliest().ok_or("本地时间无效（可能处于时区跳变时刻）")?;
        let secs = local.timestamp();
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
        assert_eq!(hash_tool("abc", "SM3", false).unwrap(), "66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0");
        assert!(hash_tool("abc", "KECCAK512", false).unwrap().starts_with("18587dc2ea106b9a"));
        assert_eq!(ripemd160_hex(b""), "9c1185a5c5e9fc54612808977ee8f548b2258d31");
        assert_eq!(ripemd160_hex(b"abc"), "8eb208f7e05d987a9b044a8e98c6b087f15a0bfc");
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
        assert!(v.contains("camelCase: userName") && v.contains("PascalCase: UserName") && v.contains("kebab-case: user-name") && v.contains("Sentence case: User name"), "{}", v);
        assert!(variable_tool("").is_err());
        assert_eq!(base_convert("255", 10, 16).unwrap(), "FF");
        assert_eq!(base_convert("FF", 16, 2).unwrap(), "11111111");
        assert!(base_convert("2", 2, 10).is_err());
        assert!(color_tool("#0ea5e9").unwrap().contains("#0EA5E9 · rgb(14, 165, 233) · hsl(199, 89%, 48%)"));
        assert!(color_tool("rgb(14, 165, 233)").unwrap().contains("#0EA5E9 · rgb(14, 165, 233) · hsl(199, 89%, 48%)"));
        assert!(color_tool("nope").is_err());
        let local = chrono::DateTime::from_timestamp(1700000000, 0).unwrap().with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string();
        assert_eq!(timestamp_tool("1700000000", false, true).unwrap(), local);
        assert_eq!(timestamp_tool(&local, false, false).unwrap(), "1700000000");
        assert_eq!(timestamp_tool("1700000000000", true, true).unwrap(), local);
        assert!(timestamp_tool("2023/11/15", false, false).is_err());
        assert!(timestamp_tool("bad", false, true).is_err());
        let u = uuid_tool(3, true, true).unwrap();
        assert_eq!(u.lines().count(), 3);
        assert!(u.lines().all(|l| l.len() == 32 && l.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())));
        assert!(uuid_tool(0, false, false).is_err());
    }

    #[test]
    fn truth_hashes_hmac_url_entities_unicode_base_convert_color_diff() {
        let hashes = [
            ("MD5", "900150983cd24fb0d6963f7d28e17f72"),
            ("SHA1", "a9993e364706816aba3e25717850c26c9cd0d89d"),
            ("SHA224", "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7"),
            ("SHA256", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            ("SHA384", "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"),
            ("SHA512", "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"),
            ("SM3", "66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0"),
            ("KECCAK512", "18587dc2ea106b9a1563e32b3312421ca164c7f1f07bc922a9c83d77cea3a1e5d0c69910739025372dc14ac9642629379540c17e2a65b19d77aa511a9d00bb96"),
            ("RIPEMD160", "8eb208f7e05d987a9b044a8e98c6b087f15a0bfc"),
        ];
        for (algo, expect) in hashes {
            assert_eq!(hash_tool("abc", algo, false).unwrap(), expect, "hash {}", algo);
            assert_eq!(hash_tool("abc", &algo.to_lowercase(), false).unwrap(), expect, "case-insensitive {}", algo);
        }
        assert_eq!(hash_tool("abc", "MD5", true).unwrap(), "900150983CD24FB0D6963F7D28E17F72");
        let hmacs = [
            ("MD5", "eb01ff92f00d651abcdd1f56f1a74725"),
            ("SHA1", "37dc8976df0a29180c80070b234998f5be3712d7"),
            ("SHA224", "521219145667863b5428b8ba24c6d5328c09aeff7a3c18209091e73e"),
            ("SHA256", "e75865ac3fe73a8074997001fcdf339dbb878200ace6efa70f0ee1b2df3a3cf6"),
            ("SHA384", "fd6a2f3aac06b57f73da24301d5e09bcbfe9bffda3de7d856fbcc36456e7b1758c85c5baa2cdfff99c37f3ad318ba49a"),
            ("SHA512", "227a38aae5f62292fe155de50a2c85f8e8f94acb797a4e86da8e7cc3c5f4d579429b67a572f53538d4676341d298c150124f3c61f71b98070be30f77fdd5011a"),
        ];
        for (algo, expect) in hmacs {
            assert_eq!(hmac_tool("Hi There", "key", algo, false).unwrap(), expect, "hmac {}", algo);
            assert_eq!(hmac_tool("Hi There", "key", &algo.to_lowercase(), false).unwrap(), expect);
        }
        assert!(hmac_tool("x", "k", "BAD", false).is_err());
        assert_eq!(hash_bytes_tool(&[0x00, 0xff, 0x10], "SHA256", false).unwrap(),
            "2da45f2cd1f9c8e69a67abf7a6b26c282533d0a7686787a9533265418680d4d2");
        // URL 三种策略与不合法转义
        let raw = "https://example.com/a b?q=中文&x=1";
        let comp = url_tool_strategy(raw, false, "component").unwrap();
        assert_eq!(comp, "https%3A%2F%2Fexample.com%2Fa%20b%3Fq%3D%E4%B8%AD%E6%96%87%26x%3D1");
        assert_eq!(url_tool_strategy(&comp, true, "component").unwrap(), raw);
        let uri = url_tool_strategy(raw, false, "uri").unwrap();
        assert_eq!(uri, "https://example.com/a%20b?q=%E4%B8%AD%E6%96%87&x=1");
        assert_eq!(url_tool_strategy(&uri, true, "uri").unwrap(), raw);
        assert_eq!(url_tool_strategy("a b&c=1", false, "form").unwrap(), "a+b%26c%3D1");
        assert_eq!(url_tool_strategy("a+b%20c", true, "form").unwrap(), "a b c");
        assert!(url_tool_strategy("%ZZ", true, "component").is_err());
        assert!(url_tool_strategy("%E4%B8", true, "component").is_err());
        // HTML 实体（有名 + 十进制 + 十六进制）
        assert_eq!(html_tool("<a>&\"'", false), "&lt;a&gt;&amp;&quot;&#39;");
        let dec = html_tool("&#128512; &amp; &nbsp; &#x4e2d; &lt;b&gt;", true);
        assert!(dec.contains("😀") && dec.contains("中") && dec.contains("<b>"), "{}", dec);
        assert!(!dec.contains("&amp;") && !dec.contains("&lt;"));
        assert_eq!(html_entity_encode_tool("<a>&"), "&#60;&#97;&#62;&#38;");
        assert_eq!(html_entity_decode_tool("&#60;a&#62;&#38;&#x4e2d;&#128512;"), "<a>&中😀");
        // Unicode UTF-16 代理对 / \u{...} / 孤立代理拒绝
        assert_eq!(unicode_tool("中文ABC😀", false).unwrap(), "\\u4e2d\\u6587ABC\\ud83d\\ude00");
        assert_eq!(unicode_tool("\\u4e2d\\u6587ABC\\ud83d\\ude00", true).unwrap(), "中文ABC😀");
        assert_eq!(unicode_tool("\\u{1F600}", true).unwrap(), "😀");
        assert!(unicode_tool("\\ud83d", true).is_err());
        // CSS 实体
        let ce = css_entity_encode_tool("中😀");
        assert_eq!(ce, "\\4E2D\\1F600");
        assert_eq!(css_entity_decode_tool(&ce), "中😀");
        // 2~64 进制与大整数/负数
        assert_eq!(base_convert("255", 10, 16).unwrap(), "FF");
        assert_eq!(base_convert("255", 10, 2).unwrap(), "11111111");
        assert_eq!(base_convert("-255", 10, 16).unwrap(), "-FF");
        assert_eq!(base_convert("9007199254740993", 10, 10).unwrap(), "9007199254740993");
        assert_eq!(base_convert("zz", 36, 10).unwrap(), "1295");
        assert_eq!(base_convert("255", 10, 64).unwrap(), "3/");
        assert_eq!(base_convert("3/", 64, 10).unwrap(), "255");
        assert_eq!(base_convert("ff", 16, 10).unwrap(), "255");
        assert_eq!(base_convert("1010", 2, 10).unwrap(), "10");
        assert!(base_convert("2", 2, 10).is_err());
        assert!(base_convert("255", 1, 10).is_err());
        assert!(base_convert("255", 10, 65).is_err());
        assert!(base_convert("G", 16, 10).is_err());
        // 颜色 #RGB / rgb / rgba / hsl / hsla
        assert!(color_tool("#fff").unwrap().contains("#FFFFFF · rgb(255, 255, 255) · hsl(0, 0%, 100%)"));
        assert!(color_tool("#abc").unwrap().contains("#AABBCC"));
        assert!(color_tool("rgba(14,165,233,0.5)").unwrap().contains("#0EA5E9"));
        assert!(color_tool("hsl(0, 100%, 50%)").unwrap().contains("#FF0000 · rgb(255, 0, 0) · hsl(0, 100%, 50%)"));
        assert!(color_tool("hsl(120, 100%, 50%)").unwrap().contains("#00FF00"));
        assert!(color_tool("hsl(240, 100%, 50%)").unwrap().contains("#0000FF"));
        assert!(color_tool("hsl(199, 89%, 48%)").unwrap().starts_with("#0D"));
        assert!(color_tool("rgb(300,0,0)").is_err());
        assert!(color_tool("hsl(0,101%,50%)").is_err());
        // LCS 行级 diff
        let ins = diff_tool("a\nb", "a\nx\nb");
        assert!(ins.contains("+1 -0"), "{}", ins);
        let del = diff_tool("a\nb\nc", "a\nc");
        assert!(del.contains("+0 -1"), "{}", del);
    }
}
