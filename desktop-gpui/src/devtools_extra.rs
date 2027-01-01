//! 开发工具补齐逻辑：国密/AES/RC4、拼音、单位换算、ASCII、原反补码、IP 计算、
//! ARM 汇编、日期计算、Crontab、序列化、代码格式化、文本转换、二维码/条形码、
//! 随机/计算器/房贷、IP 查询、HTML→Markdown、WebSocket、图像处理等。
//! 全部为真实计算；网络/外部依赖失败如实返回错误，不产出占位结果。

use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
use aes::{Aes128, Aes192, Aes256};
use base64::Engine;
use chrono::Datelike;
use num_bigint::{BigInt, BigUint, Sign};
use num_traits::{One, Zero};
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

// ==================== 通用工具 ====================
pub fn md5_hex(s: &str) -> String {
    format!("{:x}", md5::compute(s.as_bytes()))
}

pub fn parse_hex(s: &str) -> Result<Vec<u8>, String> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() % 2 != 0 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("不是合法的 HEX 串（长度须为偶数且只含 0-9a-f）".into());
    }
    hex::decode(&clean).map_err(|e| format!("HEX 解析失败: {}", e))
}

fn pad_pkcs7(data: &[u8], block: usize) -> Vec<u8> {
    let n = block - (data.len() % block);
    let mut out = data.to_vec();
    out.extend(std::iter::repeat(n as u8).take(n));
    out
}

fn unpad_pkcs7(data: &[u8]) -> Result<Vec<u8>, String> {
    let Some(&n) = data.last() else { return Err("密文为空".into()); };
    let n = n as usize;
    if n == 0 || n > 16 || n > data.len() || !data[data.len() - n..].iter().all(|b| *b as usize == n) {
        return Err("PKCS7 填充无效（密钥或密文不正确）".into());
    }
    Ok(data[..data.len() - n].to_vec())
}

fn zero_pad(data: &[u8], block: usize) -> Vec<u8> {
    let rem = data.len() % block;
    let mut out = data.to_vec();
    if rem != 0 {
        out.extend(std::iter::repeat(0u8).take(block - rem));
    }
    out
}

// ==================== SM3 ====================
fn rotl32(x: u32, n: u32) -> u32 {
    x.rotate_left(n % 32)
}

pub fn sm3_bytes(data: &[u8]) -> [u8; 32] {
    let iv: [u32; 8] = [
        0x7380166f, 0x4914b2b9, 0x172442d7, 0xda8a0600,
        0xa96f30bc, 0x163138aa, 0xe38dee4d, 0xb0fb0e4e,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    let mut v = iv;
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 68];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for j in 16..68 {
            let x = w[j - 16] ^ w[j - 9] ^ w[j - 3].rotate_left(15);
            let p1 = x ^ x.rotate_left(15) ^ x.rotate_left(23);
            w[j] = p1 ^ w[j - 13].rotate_left(7) ^ w[j - 6];
        }
        let mut w1 = [0u32; 64];
        for j in 0..64 { w1[j] = w[j] ^ w[j + 4]; }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) =
            (v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]);
        for j in 0..64 {
            let tj = if j < 16 { 0x79cc4519u32 } else { 0x7a879d8au32 };
            let ss1 = (a.rotate_left(12).wrapping_add(e).wrapping_add(tj.rotate_left(j as u32))).rotate_left(7);
            let ss2 = ss1 ^ a.rotate_left(12);
            let ff = if j < 16 { a ^ b ^ c } else { (a & b) | (a & c) | (b & c) };
            let gg = if j < 16 { e ^ f ^ g } else { (e & f) | ((!e) & g) };
            let tt1 = ff.wrapping_add(d).wrapping_add(ss2).wrapping_add(w1[j]);
            let tt2 = gg.wrapping_add(h).wrapping_add(ss1).wrapping_add(w[j]);
            let e_new = tt2 ^ tt2.rotate_left(9) ^ tt2.rotate_left(17);
            let old = (a, b, c, d, e, f, g, h);
            a = tt1;
            b = old.0;
            c = old.1.rotate_left(9);
            d = old.2;
            e = e_new;
            f = old.4;
            g = old.5.rotate_left(19);
            h = old.6;
        }
        v[0] ^= a; v[1] ^= b; v[2] ^= c; v[3] ^= d;
        v[4] ^= e; v[5] ^= f; v[6] ^= g; v[7] ^= h;
    }
    let mut out = [0u8; 32];
    for (i, word) in v.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sm3_hex(data: &[u8]) -> String {
    hex::encode(sm3_bytes(data)).to_uppercase()
}

// ==================== SM4 ====================
const SM4_SBOX: [u8; 256] = [
    0xd6,0x90,0xe9,0xfe,0xcc,0xe1,0x3d,0xb7,0x16,0xb6,0x14,0xc2,0x28,0xfb,0x2c,0x05,
    0x2b,0x67,0x9a,0x76,0x2a,0xbe,0x04,0xc3,0xaa,0x44,0x13,0x26,0x49,0x86,0x06,0x99,
    0x9c,0x42,0x50,0xf4,0x91,0xef,0x98,0x7a,0x33,0x54,0x0b,0x43,0xed,0xcf,0xac,0x62,
    0xe4,0xb3,0x1c,0xa9,0xc9,0x08,0xe8,0x95,0x80,0xdf,0x94,0xfa,0x75,0x8f,0x3f,0xa6,
    0x47,0x07,0xa7,0xfc,0xf3,0x73,0x17,0xba,0x83,0x59,0x3c,0x19,0xe6,0x85,0x4f,0xa8,
    0x68,0x6b,0x81,0xb2,0x71,0x64,0xda,0x8b,0xf8,0xeb,0x0f,0x4b,0x70,0x56,0x9d,0x35,
    0x1e,0x24,0x0e,0x5e,0x63,0x58,0xd1,0xa2,0x25,0x22,0x7c,0x3b,0x01,0x21,0x78,0x87,
    0xd4,0x00,0x46,0x57,0x9f,0xd3,0x27,0x52,0x4c,0x36,0x02,0xe7,0xa0,0xc4,0xc8,0x9e,
    0xea,0xbf,0x8a,0xd2,0x40,0xc7,0x38,0xb5,0xa3,0xf7,0xf2,0xce,0xf9,0x61,0x15,0xa1,
    0xe0,0xae,0x5d,0xa4,0x9b,0x34,0x1a,0x55,0xad,0x93,0x32,0x30,0xf5,0x8c,0xb1,0xe3,
    0x1d,0xf6,0xe2,0x2e,0x82,0x66,0xca,0x60,0xc0,0x29,0x23,0xab,0x0d,0x53,0x4e,0x6f,
    0xd5,0xdb,0x37,0x45,0xde,0xfd,0x8e,0x2f,0x03,0xff,0x6a,0x72,0x6d,0x6c,0x5b,0x51,
    0x8d,0x1b,0xaf,0x92,0xbb,0xdd,0xbc,0x7f,0x11,0xd9,0x5c,0x41,0x1f,0x10,0x5a,0xd8,
    0x0a,0xc1,0x31,0x88,0xa5,0xcd,0x7b,0xbd,0x2d,0x74,0xd0,0x12,0xb8,0xe5,0xb4,0xb0,
    0x89,0x69,0x97,0x4a,0x0c,0x96,0x77,0x7e,0x65,0xb9,0xf1,0x09,0xc5,0x6e,0xc6,0x84,
    0x18,0xf0,0x7d,0xec,0x3a,0xdc,0x4d,0x20,0x79,0xee,0x5f,0x3e,0xd7,0xcb,0x39,0x48,
];

fn sm4_tau(a: u32) -> u32 {
    let b = a.to_be_bytes();
    let s = [SM4_SBOX[b[0] as usize], SM4_SBOX[b[1] as usize], SM4_SBOX[b[2] as usize], SM4_SBOX[b[3] as usize]];
    u32::from_be_bytes(s)
}

fn sm4_l(b: u32) -> u32 {
    b ^ b.rotate_left(2) ^ b.rotate_left(10) ^ b.rotate_left(18) ^ b.rotate_left(24)
}

fn sm4_l_prime(b: u32) -> u32 {
    b ^ b.rotate_left(13) ^ b.rotate_left(23)
}

fn sm4_keys(key: &[u8; 16]) -> [u32; 32] {
    let fk = [0xa3b1bac6u32, 0x56aa3350, 0x677d9197, 0xb27022dc];
    let mut k = [0u32; 36];
    for i in 0..4 {
        k[i] = u32::from_be_bytes([key[i * 4], key[i * 4 + 1], key[i * 4 + 2], key[i * 4 + 3]]) ^ fk[i];
    }
    for i in 0..32 {
        let b = |k: usize| ((((4 * i + k) * 7) % 256) as u32);
        let ck = (b(0) << 24) | (b(1) << 16) | (b(2) << 8) | b(3);
        k[i + 4] = k[i] ^ sm4_l_prime(sm4_tau(k[i + 1] ^ k[i + 2] ^ k[i + 3] ^ ck));
    }
    let mut rk = [0u32; 32];
    rk.copy_from_slice(&k[4..36]);
    rk
}

fn sm4_encrypt_block(key: &[u8; 16], block: [u8; 16]) -> [u8; 16] {
    let rk = sm4_keys(key);
    let mut x = [0u32; 36];
    for i in 0..4 {
        x[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
    }
    for i in 0..32 {
        x[i + 4] = x[i] ^ sm4_l(sm4_tau(x[i + 1] ^ x[i + 2] ^ x[i + 3] ^ rk[i]));
    }
    let mut out = [0u8; 16];
    for i in 0..4 {
        out[i * 4..i * 4 + 4].copy_from_slice(&x[35 - i].to_be_bytes());
    }
    out
}

fn sm4_decrypt_block(key: &[u8; 16], block: [u8; 16]) -> [u8; 16] {
    let rk = sm4_keys(key);
    let mut x = [0u32; 36];
    for i in 0..4 {
        x[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
    }
    for i in 0..32 {
        x[i + 4] = x[i] ^ sm4_l(sm4_tau(x[i + 1] ^ x[i + 2] ^ x[i + 3] ^ rk[31 - i]));
    }
    let mut out = [0u8; 16];
    for i in 0..4 {
        out[i * 4..i * 4 + 4].copy_from_slice(&x[35 - i].to_be_bytes());
    }
    out
}

fn sm4_ecb_raw(key: &[u8], data: &[u8], decrypt: bool) -> Result<Vec<u8>, String> {
    if key.len() != 16 { return Err("SM4 密钥须为 16 字节（32 位 hex）".into()); }
    if data.len() % 16 != 0 { return Err("SM4 ECB 数据长度须为 16 字节倍数".into()); }
    let k: [u8; 16] = key.try_into().unwrap();
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let b: [u8; 16] = chunk.try_into().unwrap();
        let enc = if decrypt { sm4_decrypt_block(&k, b) } else { sm4_encrypt_block(&k, b) };
        out.extend_from_slice(&enc);
    }
    Ok(out)
}

pub fn sm4_ecb_pkcs7_encrypt(key: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 16 { return Err("SM4 密钥须为 16 字节（32 位 hex）".into()); }
    sm4_ecb_raw(key, &pad_pkcs7(plain, 16), false)
}
pub fn sm4_ecb_pkcs7_decrypt(key: &[u8], cipher: &[u8]) -> Result<Vec<u8>, String> {
    let raw = sm4_ecb_raw(key, cipher, true)?;
    unpad_pkcs7(&raw)
}
fn sm4_ecb_zero_encrypt(key: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    sm4_ecb_raw(key, &zero_pad(plain, 16), false)
}
fn sm4_ecb_zero_decrypt_trim(key: &[u8], cipher: &[u8]) -> Result<String, String> {
    let mut raw = sm4_ecb_raw(key, cipher, true)?;
    while raw.last() == Some(&0) { raw.pop(); }
    Ok(String::from_utf8_lossy(&raw).trim().to_string())
}

// ==================== AES / RC4 ====================
fn aes_key_bytes(key: &[u8]) -> Result<&[u8], String> {
    match key.len() { 16 | 24 | 32 => Ok(key), n => Err(format!("AES 密钥长度须为 16/24/32 字节，当前 {} 字节", n)) }
}

fn aes_block_encrypt(key: &[u8], block: [u8; 16]) -> Result<[u8; 16], String> {
    let k = aes_key_bytes(key)?;
    let mut b = GenericArray::clone_from_slice(&block);
    match k.len() {
        16 => Aes128::new_from_slice(k).unwrap().encrypt_block(&mut b),
        24 => Aes192::new_from_slice(k).unwrap().encrypt_block(&mut b),
        _ => Aes256::new_from_slice(k).unwrap().encrypt_block(&mut b),
    }
    Ok(b.into())
}

fn aes_block_decrypt(key: &[u8], block: [u8; 16]) -> Result<[u8; 16], String> {
    let k = aes_key_bytes(key)?;
    let mut b = GenericArray::clone_from_slice(&block);
    match k.len() {
        16 => Aes128::new_from_slice(k).unwrap().decrypt_block(&mut b),
        24 => Aes192::new_from_slice(k).unwrap().decrypt_block(&mut b),
        _ => Aes256::new_from_slice(k).unwrap().decrypt_block(&mut b),
    }
    Ok(b.into())
}

pub fn aes_ecb_raw(key: &[u8], data: &[u8], decrypt: bool) -> Result<Vec<u8>, String> {
    aes_key_bytes(key)?;
    if data.len() % 16 != 0 { return Err("AES 数据长度须为 16 字节倍数".into()); }
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let b: [u8; 16] = chunk.try_into().unwrap();
        let r = if decrypt { aes_block_decrypt(key, b)? } else { aes_block_encrypt(key, b)? };
        out.extend_from_slice(&r);
    }
    Ok(out)
}

pub fn aes_ecb_encrypt(key: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    aes_ecb_raw(key, &pad_pkcs7(plain, 16), false)
}
pub fn aes_ecb_decrypt(key: &[u8], cipher: &[u8]) -> Result<Vec<u8>, String> {
    let raw = aes_ecb_raw(key, cipher, true)?;
    unpad_pkcs7(&raw)
}

pub fn aes_cbc_encrypt(key: &[u8], iv: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    if iv.len() != 16 { return Err("AES-CBC IV 须为 16 字节".into()); }
    let padded = pad_pkcs7(plain, 16);
    let mut prev: [u8; 16] = iv.try_into().unwrap();
    let mut out = Vec::with_capacity(padded.len());
    for chunk in padded.chunks_exact(16) {
        let mut block = [0u8; 16];
        for i in 0..16 { block[i] = chunk[i] ^ prev[i]; }
        let enc = aes_block_encrypt(key, block)?;
        out.extend_from_slice(&enc);
        prev = enc;
    }
    Ok(out)
}

pub fn aes_cbc_decrypt(key: &[u8], iv: &[u8], cipher: &[u8]) -> Result<Vec<u8>, String> {
    if iv.len() != 16 { return Err("AES-CBC IV 须为 16 字节".into()); }
    if cipher.len() % 16 != 0 { return Err("AES-CBC 密文长度须为 16 字节倍数".into()); }
    let mut prev: [u8; 16] = iv.try_into().unwrap();
    let mut out = Vec::with_capacity(cipher.len());
    for chunk in cipher.chunks_exact(16) {
        let raw: [u8; 16] = chunk.try_into().unwrap();
        let dec = aes_block_decrypt(key, raw)?;
        let mut block = [0u8; 16];
        for i in 0..16 { block[i] = dec[i] ^ prev[i]; }
        out.extend_from_slice(&block);
        prev = raw;
    }
    unpad_pkcs7(&out)
}

pub fn rc4_crypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.is_empty() { return Err("RC4 密钥不能为空".into()); }
    let mut s = [0u8; 256];
    for i in 0..256 { s[i] = i as u8; }
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + s[i] as usize + key[i % key.len()] as usize) & 0xff;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0usize, 0usize);
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        i = (i + 1) & 0xff;
        j = (j + s[i] as usize) & 0xff;
        s.swap(i, j);
        let k = s[(s[i] as usize + s[j] as usize) & 0xff];
        out.push(b ^ k);
    }
    Ok(out)
}

// ==================== 编码解析辅助 ====================
fn decode_bytes(s: &str, fmt: &str) -> Result<Vec<u8>, String> {
    match fmt {
        "hex" => parse_hex(s),
        "base64" | "b64" => base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|e| format!("Base64 解码失败: {}", e)),
        _ => Ok(s.as_bytes().to_vec()),
    }
}

fn encode_bytes(b: &[u8], fmt: &str) -> String {
    match fmt {
        "hex" => hex::encode(b),
        "base64" | "b64" => base64::engine::general_purpose::STANDARD.encode(b),
        _ => String::from_utf8_lossy(b).to_string(),
    }
}

/// 解析带前缀/自动识别的密钥：`hex:...` / `base64:...` / `utf8:...`；无前缀时优先按十六进制解析。
fn parse_key_auto(s: &str) -> Result<Vec<u8>, String> {
    let t = s.trim();
    if let Some(r) = t.strip_prefix("hex:") { return parse_hex(r); }
    if let Some(r) = t.strip_prefix("base64:") { return base64::engine::general_purpose::STANDARD.decode(r.trim()).map_err(|e| format!("Base64 解码失败: {}", e)); }
    if let Some(r) = t.strip_prefix("utf8:") { return Ok(r.as_bytes().to_vec()); }
    let clean: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() % 2 == 0 && clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return parse_hex(&clean);
    }
    Ok(t.as_bytes().to_vec())
}

// ==================== Navicat ====================
pub fn navicat_process(input: &str, decrypt: bool) -> Result<String, String> {
    let key: [u8; 16] = *b"libcckeylibcckey";
    let iv: [u8; 16] = *b"libcciv libcciv ";
    let mut out = Vec::new();
    for line in input.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            out.push(String::new());
            continue;
        }
        if decrypt {
            let raw = parse_hex(line).map_err(|_| "密文不是合法的 HEX 串".to_string())?;
            let dec = aes_cbc_decrypt(&key, &iv, &raw).map_err(|e| format!("解密失败: {}", e))?;
            out.push(String::from_utf8_lossy(&dec).to_string());
        } else {
            let enc = aes_cbc_encrypt(&key, &iv, line.as_bytes()).map_err(|e| format!("加密失败: {}", e))?;
            out.push(hex::encode(enc).to_uppercase());
        }
    }
    Ok(out.join("\n"))
}

// ==================== OpenAPI 签名 / AES ====================
fn json_value_to_js_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => "null".into(),
        other => other.to_string(),
    }
}

fn openapi_build_sign_data(obj: &serde_json::Map<String, serde_json::Value>) -> Result<String, String> {
    let mut keys: Vec<&String> = obj.iter().filter(|(_, v)| !v.is_null() && v.as_str() != Some("")).map(|(k, _)| k).collect();
    keys.sort();
    let nested: Vec<&str> = keys.iter().filter(|k| obj.get(**k).is_some_and(|v| v.is_object() || v.is_array())).map(|k| k.as_str()).collect();
    if !nested.is_empty() {
        return Err(format!("参数含嵌套结构（{}）。JS 与 Java 对对象的字符串化结果不同，无法保证签名一致，请先扁平化为字符串/数字/布尔。", nested.join("、")));
    }
    Ok(keys.iter().map(|k| format!("{}={}", k, json_value_to_js_string(&obj[*k]))).collect::<Vec<_>>().join("&"))
}

fn sorted_json_string(obj: &serde_json::Map<String, serde_json::Value>) -> String {
    let mut keys: Vec<&String> = obj.keys().collect();
    keys.sort();
    let mut s = String::from("{");
    for (i, k) in keys.iter().enumerate() {
        if i > 0 { s.push(','); }
        s.push_str(&serde_json::to_string(k).unwrap_or_default());
        s.push(':');
        s.push_str(&serde_json::to_string(&obj[*k]).unwrap_or_default());
    }
    s.push('}');
    s
}

pub fn openapi_tool(mode: &str, input: &str, key: &str) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() { return Err("请填写密钥".into()); }
    match mode {
        "sign" => {
            if input.trim().is_empty() { return Err("请输入请求参数 JSON".into()); }
            let mut v: serde_json::Value = serde_json::from_str(input).map_err(|e| format!("参数不是合法 JSON：{}", e))?;
            let obj = v.as_object_mut().ok_or("参数必须是 JSON 对象（键值对）")?;
            obj.remove("sign");
            let data = openapi_build_sign_data(obj)?;
            let sign = md5_hex(&format!("{}&key={}", data, key));
            Ok(format!("待签名串: {}\nMD5 签名: {}", data, sign))
        }
        "verify" => {
            if input.trim().is_empty() { return Err("请输入响应 JSON".into()); }
            let mut v: serde_json::Value = serde_json::from_str(input).map_err(|e| format!("响应不是合法 JSON：{}", e))?;
            let obj = v.as_object_mut().ok_or("响应必须是 JSON 对象")?;
            let remote = match obj.get("sign").and_then(|s| s.as_str()) {
                Some(s) if !s.is_empty() => s.to_string(),
                _ => return Err("响应中没有 sign 字段".into()),
            };
            obj.remove("sign");
            if let Some(data) = obj.get("data").cloned() {
                if let Some(dobj) = data.as_object() {
                    obj.insert("data".into(), serde_json::Value::String(sorted_json_string(dobj)));
                }
            }
            let data = openapi_build_sign_data(obj)?;
            let local = md5_hex(&format!("{}&key={}", data, key));
            let ok = local.eq_ignore_ascii_case(&remote);
            Ok(format!("{} (本地算法为小写 MD5)\n远程 sign: {}\n本地 sign: {}", if ok { "✅ 验签通过" } else { "❌ 验签失败" }, remote, local))
        }
        "aes-encrypt" | "aes-decrypt" => {
            if input.trim().is_empty() { return Err("请输入内容".into()); }
            let key_bytes = parse_hex(key).map_err(|_| "AES 密钥需要 32 位 hex（16 字节）".to_string())?;
            if key_bytes.len() != 16 { return Err("AES 密钥需要 32 位 hex（16 字节）".into()); }
            if mode == "aes-encrypt" {
                let ct = aes_ecb_encrypt(&key_bytes, input.as_bytes())?;
                Ok(base64::engine::general_purpose::STANDARD.encode(ct))
            } else {
                let ct = base64::engine::general_purpose::STANDARD.decode(input.trim()).map_err(|e| format!("Base64 解码失败: {}", e))?;
                let pt = aes_ecb_decrypt(&key_bytes, &ct).map_err(|_| "解密失败：密钥不正确或密文已损坏".to_string())?;
                String::from_utf8(pt).map_err(|_| "解密结果不是合法 UTF-8".into())
            }
        }
        other => Err(format!("不支持的 OpenAPI 操作: {}", other)),
    }
}

// ==================== 国密报文 ====================
fn smpacket_build_sign_data(map: &serde_json::Map<String, serde_json::Value>, key: &str) -> String {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut sb = String::new();
    for k in keys {
        if k == "sign" { continue; }
        let v = map.get(k).unwrap();
        sb.push_str(&format!("{}={}&", k, json_value_to_js_string(v)));
    }
    sb.push_str(&format!("key={}", key));
    sb
}

fn smpacket_parse(input: &str) -> (Option<serde_json::Map<String, serde_json::Value>>, String) {
    let text = input.trim().to_string();
    if text.is_empty() { return (None, String::new()); }
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Object(map)) => (Some(map), text.clone()),
        _ => (None, text),
    }
}

fn normalize_secret(secret: &str) -> String {
    let s = secret.trim();
    if s.chars().count() > 32 { s.chars().take(32).collect() } else { s.to_string() }
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn strip_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn check_cipher(hex: &str) -> Result<(), String> {
    if hex.is_empty() { return Err("请输入密文".into()); }
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) { return Err("密文含非 hex 字符，请检查是否复制到了多余内容".into()); }
    if hex.len() % 32 != 0 {
        return Err(format!("密文长度 {} 不是 32 的倍数（缺 {} 位），请检查是否复制不全", hex.len(), 32 - (hex.len() % 32)));
    }
    Ok(())
}

pub fn smpacket_tool(mode: &str, input: &str, keys: &str) -> Result<String, String> {
    let key_lines: Vec<&str> = keys.lines().map(|l| l.trim()).collect();
    let first = key_lines.first().copied().unwrap_or("");
    match mode {
        "web-encrypt" | "web-decrypt" => {
            // 前后端报文（Hutool SmUtil.sm4(key.getBytes())）：第一行是 16 位字符密钥
            if first.as_bytes().len() != 16 {
                return Err(format!("SM4 密钥需为 16 位字符（当前 {} 字节）", first.as_bytes().len()));
            }
            let kb = first.as_bytes();
            if input.trim().is_empty() { return Err("请输入内容".into()); }
            if mode == "web-encrypt" {
                let ct = sm4_ecb_pkcs7_encrypt(kb, input.as_bytes())?;
                Ok(hex::encode(ct))
            } else {
                let c = strip_ws(input);
                check_cipher(&c)?;
                let pt = sm4_ecb_pkcs7_decrypt(kb, &parse_hex(&c)?)?;
                String::from_utf8(pt).map_err(|_| "解密结果不是合法 UTF-8".into())
            }
        }
        "sign" => {
            // 第一行 secret（可选），第二行签名 key；若只填一行则把该行当作签名 key
            let sign_key = if let Some(second) = key_lines.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                second.to_string()
            } else {
                first.trim().to_string()
            };
            if sign_key.is_empty() { return Err("请填写 SM3 签名密钥 key".into()); }
            let (data, _) = smpacket_parse(input);
            let map = data.ok_or("请输入报文 JSON 对象")?;
            let data_str = smpacket_build_sign_data(&map, &sign_key);
            let sign = sm3_hex(data_str.as_bytes());
            Ok(match map.get("sign").and_then(|s| s.as_str()) {
                Some(given) if !given.is_empty() => {
                    let g = given.to_uppercase();
                    if g == sign { format!("✅ 验签通过\nsign = {}", sign) }
                    else { format!("❌ 验签不通过\n报文 sign：{}\n重算 sign：{}", given, sign) }
                }
                _ => format!("待签名串: {}\nSM3 签名: {}", data_str, sign),
            })
        }
        "decrypt" | "encrypt" => {
            let secret = normalize_secret(first);
            if !is_hex32(&secret) { return Err("SM4 密钥 secret 需为 32 位 hex".into()); }
            let sk: [u8; 16] = parse_hex(&secret)?.try_into().map_err(|_| "SM4 密钥 secret 需为 32 位 hex".to_string())?;
            let key_bytes = &sk[..];
            let sign_key = key_lines.get(1).map(|s| s.trim()).unwrap_or("").to_string();
            if mode == "decrypt" {
                // 原版解密只要求 secret；有 sign 且填了签名 key 时才做验签
                let (data, raw) = smpacket_parse(input);
                let cipher = match &data {
                    Some(map) => strip_ws(&json_value_to_js_string(map.get("biz_content").unwrap_or(&serde_json::Value::Null))),
                    None => strip_ws(&raw),
                };
                check_cipher(&cipher)?;
                let ct = parse_hex(&cipher)?;
                let plain = sm4_ecb_zero_decrypt_trim(key_bytes, &ct)?;
                let mut out = format!("biz_content 明文:\n{}", plain);
                if let Some(map) = data {
                    if let Some(sign) = map.get("sign").and_then(|s| s.as_str()) {
                        if sign_key.is_empty() {
                            out.push_str("\n\n（未填写签名密钥 key，已跳过验签）");
                        } else {
                            let expect = sm3_hex(smpacket_build_sign_data(&map, &sign_key).as_bytes());
                            let given = sign.to_uppercase();
                            out.push_str(&format!("\n\n{}", if expect == given {
                                format!("✅ 验签通过（sign = {}）", expect)
                            } else {
                                format!("❌ 验签不通过\n报文 sign：{}\n重算 sign：{}", sign, expect)
                            }));
                        }
                    }
                }
                Ok(out)
            } else {
                if sign_key.is_empty() { return Err("请填写 SM3 签名密钥 key".into()); }
                if input.trim().is_empty() { return Err("请输入 biz_content 明文".into()); }
                let cipher = hex::encode(sm4_ecb_zero_encrypt(key_bytes, input.trim().as_bytes())?).to_uppercase();
                let mut map = serde_json::Map::new();
                map.insert("biz_content".into(), cipher.into());
                map.insert("charset".into(), "UTF-8".into());
                map.insert("encrypt_type".into(), "SM4".into());
                map.insert("method".into(), "api.xxx".into());
                map.insert("org_code".into(), "1000000001".into());
                map.insert("request_id".into(), uuid::Uuid::new_v4().to_string().into());
                map.insert("sign_type".into(), "SM3".into());
                map.insert("time_stamp".into(), chrono::Utc::now().timestamp_millis().to_string().into());
                let sign = sm3_hex(smpacket_build_sign_data(&map, &sign_key).as_bytes());
                map.insert("sign".into(), sign.into());
                Ok(serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default())
            }
        }
        other => Err(format!("不支持的操作: {}", other)),
    }
}

// ==================== Encrypt 工具 ====================
pub fn encrypt_tool(input: &str, key_iv: &str, algo: &str, decrypt: bool, hex_out: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入内容".into()); }
    let mut lines = key_iv.lines();
    let key_line = lines.next().unwrap_or("").trim();
    let iv_line = lines.next().unwrap_or("").trim();
    if key_line.is_empty() { return Err("请输入密钥".into()); }
    let mut key = parse_key_auto(key_line)?;
    if key.len() != 16 && key_line.chars().count() == 16 && algo.trim().to_uppercase().starts_with("SM4") {
        key = key_line.as_bytes().to_vec();
    }
    let algo_upper = algo.trim().to_uppercase();
    let out: Vec<u8> = match algo_upper.as_str() {
        "AES-ECB" | "AES" => {
            if decrypt { aes_ecb_decrypt(&key, &parse_cipher_input(input, hex_out)?)? } else { aes_ecb_encrypt(&key, input.as_bytes())? }
        }
        "AES-CBC" => {
            let iv = parse_key_auto(iv_line)?;
            if decrypt { aes_cbc_decrypt(&key, &iv, &parse_cipher_input(input, hex_out)?)? } else { aes_cbc_encrypt(&key, &iv, input.as_bytes())? }
        }
        "SM4-ECB" => {
            if decrypt { sm4_ecb_pkcs7_decrypt(&key, &parse_cipher_input(input, hex_out)?)? } else { sm4_ecb_pkcs7_encrypt(&key, input.as_bytes())? }
        }
        "SM4-CBC" => {
            let iv = parse_key_auto(iv_line)?;
            if iv.len() != 16 { return Err("SM4-CBC IV 须为 16 字节".into()); }
            // 以 SM4-ECB 块函数实现 CBC
            if decrypt {
                let ct = parse_cipher_input(input, hex_out)?;
                if ct.len() % 16 != 0 { return Err("密文长度须为 16 字节倍数".into()); }
                let mut prev: [u8; 16] = iv.try_into().unwrap();
                let kb: [u8; 16] = key.as_slice().try_into().map_err(|_| "SM4 密钥须为 16 字节".to_string())?;
                let mut out = Vec::with_capacity(ct.len());
                for chunk in ct.chunks_exact(16) {
                    let raw: [u8; 16] = chunk.try_into().unwrap();
                    let dec = sm4_decrypt_block(&kb, raw);
                    for i in 0..16 { out.push(dec[i] ^ prev[i]); }
                    prev = raw;
                }
                unpad_pkcs7(&out)?
            } else {
                let padded = pad_pkcs7(input.as_bytes(), 16);
                let kb: [u8; 16] = key.as_slice().try_into().map_err(|_| "SM4 密钥须为 16 字节".to_string())?;
                let mut prev: [u8; 16] = iv.try_into().unwrap();
                let mut out = Vec::with_capacity(padded.len());
                for chunk in padded.chunks_exact(16) {
                    let mut b = [0u8; 16];
                    for i in 0..16 { b[i] = chunk[i] ^ prev[i]; }
                    let enc = sm4_encrypt_block(&kb, b);
                    out.extend_from_slice(&enc);
                    prev = enc;
                }
                out
            }
        }
        "RC4" => {
            if decrypt { rc4_crypt(&key, &parse_cipher_input(input, hex_out)?)? } else { rc4_crypt(&key, input.as_bytes())? }
        }
        "SM3" => {
            if decrypt { return Err("SM3 是摘要算法，不支持解密".into()); }
            return Ok(sm3_hex(input.as_bytes()).to_lowercase());
        }
        other => return Err(format!("不支持的算法: {}（Lite 当前支持 AES-ECB/AES-CBC/SM4-ECB/SM4-CBC/RC4/SM3）", other)),
    };
    if decrypt {
        Ok(String::from_utf8_lossy(&out).to_string())
    } else if hex_out {
        Ok(hex::encode(out))
    } else {
        Ok(base64::engine::general_purpose::STANDARD.encode(out))
    }
}

// ==================== 拼音 ====================
struct PinyinData {
    chars: HashMap<char, &'static str>,
    phrases: HashMap<&'static str, &'static str>,
}

fn pinyin_data() -> &'static PinyinData {
    static DATA: OnceLock<PinyinData> = OnceLock::new();
    DATA.get_or_init(|| {
        let raw = include_str!("../assets/pinyin_data.tsv");
        let mut chars = HashMap::new();
        let mut phrases = HashMap::new();
        for line in raw.lines() {
            let mut parts = line.split('\t');
            let kind = parts.next().unwrap_or("");
            let key = parts.next().unwrap_or("");
            let val = parts.next().unwrap_or("");
            if kind == "c" && key.chars().count() == 1 {
                if let Some(ch) = key.chars().next() { chars.insert(ch, val); }
            } else if kind == "p" && !key.is_empty() {
                phrases.insert(key, val);
            }
        }
        PinyinData { chars, phrases }
    })
}

pub fn strip_tone(s: &str) -> String {
    s.chars().map(|c| match c {
        'ā' | 'á' | 'ǎ' | 'à' => 'a', 'ē' | 'é' | 'ě' | 'è' => 'e',
        'ī' | 'í' | 'ǐ' | 'ì' => 'i', 'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
        'ū' | 'ú' | 'ǔ' | 'ù' => 'u', 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'ü',
        'ń' | 'ň' | 'ǹ' => 'n', 'ḿ' => 'm',
        other => other,
    }).collect()
}

pub fn pinyin_convert(input: &str, mode: &str, sep: &str) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入中文文本".into()); }
    let data = pinyin_data();
    let chars: Vec<char> = input.chars().collect();
    let mut tokens: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        // 最长词组优先（最多 4 字）
        let mut matched = false;
        let max_len = (chars.len() - i).min(4);
        for len in (2..=max_len).rev() {
            let key: String = chars[i..i + len].iter().collect();
            if let Some(val) = data.phrases.get(key.as_str()) {
                let pys: Vec<&str> = val.split(' ').collect();
                let mut k = 0;
                for py in pys {
                    if k >= len { break; }
                    tokens.push(convert_syllable(py, mode));
                    k += 1;
                }
                i += len;
                matched = true;
                break;
            }
        }
        if matched { continue; }
        let c = chars[i];
        if let Some(py) = data.chars.get(&c) {
            tokens.push(convert_syllable(py, mode));
        } else {
            tokens.push(c.to_string());
        }
        i += 1;
    }
    Ok(tokens.join(sep))
}

fn convert_syllable(py: &str, mode: &str) -> String {
    match mode {
        "initials" => {
            let plain = strip_tone(py);
            plain.chars().next().map(|c| c.to_string()).unwrap_or_default()
        }
        "notone" => strip_tone(py),
        _ => py.to_string(),
    }
}

// ==================== 单位换算 ====================
struct UnitCat {
    key: &'static str,
    label: &'static str,
    units: &'static [(&'static str, &'static str, f64)],
}

const UNIT_CATS: &[UnitCat] = &[
    UnitCat { key: "length", label: "长度", units: &[
        ("nm","纳米 (nm)",1e-9),("um","微米 (μm)",1e-6),("mm","毫米 (mm)",0.001),("cm","厘米 (cm)",0.01),
        ("dm","分米 (dm)",0.1),("m","米 (m)",1.0),("km","千米 (km)",1000.0),("in","英寸 (in)",0.0254),
        ("ft","英尺 (ft)",0.3048),("yd","码 (yd)",0.9144),("mi","英里 (mi)",1609.344),("nmi","海里 (nmi)",1852.0),
        ("ly","光年 (ly)",9460730472580800.0),("au","天文单位 (AU)",149597870700.0),
    ]},
    UnitCat { key: "area", label: "面积", units: &[
        ("mm2","平方毫米 (mm²)",1e-6),("cm2","平方厘米 (cm²)",1e-4),("m2","平方米 (m²)",1.0),
        ("km2","平方千米 (km²)",1e6),("ha","公顷 (ha)",1e4),("acre","英亩 (acre)",43560.0*0.3048*0.3048),
        ("ft2","平方英尺 (ft²)",0.3048*0.3048),("in2","平方英寸 (in²)",0.0254*0.0254),
    ]},
    UnitCat { key: "volume", label: "体积", units: &[
        ("ml","毫升 (mL)",0.001),("cl","厘升 (cL)",0.01),("dl","分升 (dL)",0.1),("L","升 (L)",1.0),
        ("m3","立方米 (m³)",1000.0),("gal","加仑 (gal)",3.785411784),("qt","夸脱 (qt)",3.785411784/4.0),
        ("pt","品脱 (pt)",3.785411784/8.0),("cup","杯 (cup)",3.785411784/16.0),("floz","液盎司 (fl oz)",3.785411784/128.0),
        ("tbsp","汤匙 (tbsp)",3.785411784/256.0),("tsp","茶匙 (tsp)",3.785411784/768.0),
    ]},
    UnitCat { key: "mass", label: "质量", units: &[
        ("mg","毫克 (mg)",1e-6),("g","克 (g)",0.001),("kg","千克 (kg)",1.0),("t","吨 (t)",1000.0),
        ("oz","盎司 (oz)",0.45359237/16.0),("lb","磅 (lb)",0.45359237),("st","英石 (st)",0.45359237*14.0),
        ("ct","克拉 (ct)",0.0002),
    ]},
    UnitCat { key: "temperature", label: "温度", units: &[
        ("C","摄氏度 (°C)",1.0),("F","华氏度 (°F)",1.0),("K","开尔文 (K)",1.0),
    ]},
    UnitCat { key: "pressure", label: "压强", units: &[
        ("Pa","帕斯卡 (Pa)",1.0),("kPa","千帕 (kPa)",1000.0),("MPa","兆帕 (MPa)",1e6),("bar","巴 (bar)",1e5),
        ("mbar","毫巴 (mbar)",100.0),("atm","标准大气压 (atm)",101325.0),
        ("psi","磅/平方英寸 (psi)",0.45359237*9.80665/(0.0254*0.0254)),
        ("mmHg","毫米汞柱 (mmHg)",133.322387415),("Torr","托 (Torr)",101325.0/760.0),
    ]},
    UnitCat { key: "power", label: "功率", units: &[
        ("mW","毫瓦 (mW)",0.001),("W","瓦特 (W)",1.0),("kW","千瓦 (kW)",1000.0),("MW","兆瓦 (MW)",1e6),
        ("hp","马力 (hp)",550.0*0.3048*0.45359237*9.80665),("BTUh","BTU/h",1055.05585262/3600.0),
    ]},
    UnitCat { key: "energy", label: "能量", units: &[
        ("J","焦耳 (J)",1.0),("kJ","千焦 (kJ)",1000.0),("cal","卡路里 (cal)",4.184),("kcal","千卡 (kcal)",4184.0),
        ("Wh","瓦时 (Wh)",3600.0),("kWh","千瓦时 (kWh)",3.6e6),("BTU","BTU",1055.05585262),("eV","电子伏特 (eV)",1.602176634e-19),
    ]},
    UnitCat { key: "density", label: "密度", units: &[
        ("kgm3","kg/m³",1.0),("gcm3","g/cm³",1000.0),("kgL","kg/L",1000.0),
        ("lbft3","lb/ft³",0.45359237/(0.3048*0.3048*0.3048)),
        ("lbin3","lb/in³",0.45359237/(0.0254*0.0254*0.0254)),
    ]},
    UnitCat { key: "force", label: "力", units: &[
        ("N","牛顿 (N)",1.0),("kN","千牛 (kN)",1000.0),("dyn","达因 (dyn)",1e-5),
        ("kgf","千克力 (kgf)",9.80665),("lbf","磅力 (lbf)",0.45359237*9.80665),("pdl","磅达 (pdl)",0.45359237*0.3048),
    ]},
    UnitCat { key: "time", label: "时间", units: &[
        ("ns","纳秒 (ns)",1e-9),("us","微秒 (μs)",1e-6),("ms","毫秒 (ms)",0.001),("s","秒 (s)",1.0),
        ("min","分钟 (min)",60.0),("h","小时 (h)",3600.0),("d","天 (d)",86400.0),("wk","周 (wk)",604800.0),
        ("mo","月 (mo)",2592000.0),("yr","年 (yr)",31536000.0),
    ]},
    UnitCat { key: "speed", label: "速度", units: &[
        ("ms","米/秒 (m/s)",1.0),("kmh","千米/时 (km/h)",1000.0/3600.0),
        ("mph","英里/时 (mph)",1609.344/3600.0),("kn","节 (kn)",1852.0/3600.0),
        ("fts","英尺/秒 (ft/s)",0.3048),("mach","马赫 (Ma)",340.3),
    ]},
    UnitCat { key: "data", label: "数据存储", units: &[
        ("bit","比特 (bit)",0.125),("B","字节 (B)",1.0),("kB","kB (1000 字节)",1000.0),("MB","MB (1000 kB)",1e6),
        ("GB","GB (1000 MB)",1e9),("TB","TB (1000 GB)",1e12),("PB","PB (1000 TB)",1e15),
        ("KiB","KiB（1024 字节）",1024.0),("MiB","MiB（1024 KiB）",1048576.0),("GiB","GiB（1024 MiB）",1073741824.0),
        ("TiB","TiB（1024 GiB）",1099511627776.0),("PiB","PiB（1024 TiB）",1125899906842624.0),
    ]},
    UnitCat { key: "angle", label: "角度", units: &[
        ("deg","度 (°)",1.0),("rad","弧度 (rad)",180.0/std::f64::consts::PI),("grad","梯度 (grad)",0.9),
        ("arcmin","角分 (′)",1.0/60.0),("arcsec","角秒 (″)",1.0/3600.0),("rev","转 (rev)",360.0),
    ]},
];

fn unit_format(n: f64) -> String {
    if !n.is_finite() { return "—".into(); }
    if n == 0.0 { return "0".into(); }
    let abs = n.abs();
    if abs >= 1e15 || abs < 1e-10 {
        return format!("{:.6e}", n);
    }
    if (n - n.round()).abs() < 1e-12 && abs < 1e15 {
        return format!("{:.0}", n);
    }
    let exponent = abs.log10().floor() as i32;
    let decimals = (9 - exponent).max(0) as usize;
    let s = format!("{:.*}", decimals, n);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn temp_to_c(v: f64, unit: &str) -> f64 {
    match unit { "F" => (v - 32.0) * 5.0 / 9.0, "K" => v - 273.15, _ => v }
}
fn temp_from_c(v: f64, unit: &str) -> f64 {
    match unit { "F" => v * 9.0 / 5.0 + 32.0, "K" => v + 273.15, _ => v }
}

fn unit_alias(s: &str) -> &str {
    match s.trim() {
        "m/s" => "ms", "km/h" => "kmh", "mi/h" => "mph", "ft/s" => "fts",
        "°C" | "℃" => "C", "°F" | "℉" => "F", "°K" => "K",
        "kg/m³" | "kg/m3" => "kgm3", "g/cm³" | "g/cm3" => "gcm3", "kg/L" => "kgL",
        "lb/ft³" | "lb/ft3" => "lbft3", "lb/in³" | "lb/in3" => "lbin3",
        "mm²" => "mm2", "cm²" => "cm2", "m²" => "m2", "km²" => "km2",
        "ft²" => "ft2", "in²" => "in2", "m³" => "m3",
        "BTU/h" => "BTUh", "BTU" => "BTU",
        other => other,
    }
}

pub fn unit_convert(input: &str, opt: &str) -> Result<String, String> {
    let val: f64 = input.trim().parse().map_err(|_| "请输入数值".to_string())?;
    let trimmed = opt.trim();
    if trimmed.is_empty() { return Err("请填写换算单位，如 m>km 或 C>F".into()); }
    let (from_raw, to_raw) = if let Some((a, b)) = trimmed.split_once('>') {
        (a.trim(), b.trim())
    } else if let Some((a, b)) = trimmed.split_once("->") {
        (a.trim(), b.trim())
    } else {
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 2 { return Err("单位格式须为 从单位>到单位，如 m>km".into()); }
        (parts[0], parts[1])
    };
    let from = unit_alias(from_raw);
    let to = unit_alias(to_raw);
    let cat = UNIT_CATS.iter().find(|c| c.units.iter().any(|u| u.0 == from) && c.units.iter().any(|u| u.0 == to))
        .ok_or_else(|| format!("不支持的单位组合: {} → {}（示例：m>km、kg>lb、C>F、GB>MiB）", from, to))?;
    let base = if cat.key == "temperature" {
        temp_to_c(val, from)
    } else {
        let f = cat.units.iter().find(|u| u.0 == from).map(|u| u.2).ok_or_else(|| format!("未知单位: {}", from))?;
        val * f
    };
    let convert = |u: &str| -> Result<f64, String> {
        if cat.key == "temperature" {
            Ok(temp_from_c(base, u))
        } else {
            let f = cat.units.iter().find(|x| x.0 == u).map(|x| x.2).ok_or_else(|| format!("未知单位: {}", u))?;
            Ok(base / f)
        }
    };
    let target = convert(to)?;
    let from_disp = from_raw.trim();
    let to_disp = to_raw.trim();
    let mut out = format!("{} {} = {} {}\n\n{} · 全部换算结果:\n", unit_format(val), from_disp, unit_format(target), to_disp, cat.label);
    for (key, label, _) in cat.units {
        if *key == from { continue; }
        out.push_str(&format!("{}: {}\n", label, unit_format(convert(key)?)));
    }
    Ok(out)
}

// ==================== ASCII / 补码 / IP 计算 / ARM / 时间 / Cron ====================
pub fn ascii_tool(input: &str) -> Result<String, String> {
    if input.is_empty() { return Err("请输入文本".into()); }
    let mut out = String::from("字符\t十进制 (DEC)\t十六进制 (HEX)\t八进制 (OCT)\t二进制 (BIN)\n");
    let mut decs = Vec::new(); let mut hexs = Vec::new(); let mut octs = Vec::new(); let mut bins = Vec::new();
    for ch in input.chars() {
        let code = ch as u32;
        let dec = code.to_string();
        let hex = format!("0x{:02X}", code);
        let oct = format!("0o{:03o}", code);
        let bin = format!("{:08b}", code);
        let ch_disp = if ch == ' ' { "⎵".to_string() } else { ch.to_string() };
        out.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", ch_disp, dec, hex, oct, bin));
        decs.push(dec); hexs.push(hex); octs.push(oct); bins.push(bin);
    }
    out.push_str(&format!("\n整串编码:\n十进制: {}\n十六进制: {}\n八进制: {}\n二进制: {}",
        decs.join(" "), hexs.join(" "), octs.join(" "), bins.join(" ")));
    Ok(out)
}

pub fn complement_tool(input: &str, width: u32) -> Result<String, String> {
    if !matches!(width, 8 | 16 | 32 | 64) { return Err("位宽须为 8/16/32/64".into()); }
    let value: i128 = input.trim().parse().map_err(|_| "请输入整数".to_string())?;
    let pow = |n: u32| -> u128 { 1u128 << n };
    let max_val = (pow(width - 1) - 1) as i128;
    let min_val = -(pow(width - 1) as i128);
    if value > max_val || value < min_val {
        return Err(format!("超出 {} 位有符号整数范围 [{}, {}]", width, min_val, max_val));
    }
    let neg = value < 0;
    let abs_val = value.unsigned_abs();
    let unsigned_val: u128 = if neg { pow(width) - abs_val } else { abs_val };
    let magnitude_max = pow(width - 1) - 1;
    let not_representable = neg && abs_val > magnitude_max;
    let na_text = format!("不可表示（{} 位原码/反码范围 [{}, {}]，仅补码支持 {}）", width, -(magnitude_max as i128), magnitude_max, -(magnitude_max as i128) - 1);
    let orig_minus = if not_representable { na_text.clone() } else { format!("1{:0width$b}", abs_val, width = (width - 1) as usize) };
    let original = if !neg && !not_representable { format!("0{:0width$b}", abs_val, width = (width - 1) as usize) } else { orig_minus };
    let inverse = if not_representable { na_text.clone() } else if !neg { original.clone() } else {
        let mag = format!("{:0width$b}", abs_val, width = (width - 1) as usize);
        let inv: String = mag.chars().map(|c| if c == '0' { '1' } else { '0' }).collect();
        format!("1{}", inv)
    };
    let complement = if !neg { original.clone() } else { format!("{:0width$b}", unsigned_val, width = width as usize) };
    let mask = if width == 64 { u64::MAX as u128 } else { pow(width) - 1 };
    let shown = unsigned_val & mask;
    let hex = if width == 64 { format!("0x{:X}", shown) } else { format!("0x{:X}", shown) };
    let oct = format!("0o{:o}", shown);
    Ok(format!("原码 (Sign-Magnitude): {}\n反码 (One's Complement): {}\n补码 (Two's Complement): {}\n十六进制: {}\n八进制: {}\n无符号值: {}",
        original, inverse, complement, hex, oct, unsigned_val))
}

fn ip_is_valid(ip: &str) -> bool {
    let parts: Vec<&str> = ip.split('.').collect();
    if parts.len() != 4 { return false; }
    parts.iter().all(|p| {
        if p.is_empty() { return false; }
        let n: u32 = match p.parse() { Ok(n) => n, Err(_) => return false };
        n <= 255 && n.to_string() == *p
    })
}
fn ip_to_u32(ip: &str) -> u32 {
    let p: Vec<u32> = ip.split('.').map(|s| s.parse().unwrap_or(0)).collect();
    (p[0] << 24) | (p[1] << 16) | (p[2] << 8) | p[3]
}
fn u32_to_ip(v: u32) -> String { format!("{}.{}.{}.{}", (v >> 24) & 0xff, (v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff) }
fn u32_to_bin(v: u32) -> String {
    let s = format!("{:032b}", v);
    s.as_bytes().chunks(8).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(".")
}
fn ip_class(ip: &str) -> &'static str {
    let first: u32 = ip.split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
    match first { 1..=126 => "A 类", 128..=191 => "B 类", 192..=223 => "C 类", 224..=239 => "D 类 (组播)", 240..=255 => "E 类 (保留)", _ => "未知" }
}

pub fn ipcalc_tool(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() { return Err("请输入 IP/CIDR".into()); }
    let parts: Vec<&str> = s.split('/').collect();
    let ip = parts[0];
    if !ip_is_valid(ip) { return Err("无效的 IP 地址格式".into()); }
    let cidr: u32 = if parts.len() > 1 {
        let c: u32 = parts[1].parse().map_err(|_| "CIDR 前缀必须在 0-32 之间".to_string())?;
        if c > 32 { return Err("CIDR 前缀必须在 0-32 之间".into()); }
        c
    } else {
        let first: u32 = ip.split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if (1..=126).contains(&first) { 8 } else if (128..=191).contains(&first) { 16 } else { 24 }
    };
    let ip_long = ip_to_u32(ip);
    let mask: u32 = if cidr == 0 { 0 } else { u32::MAX << (32 - cidr) };
    let wildcard = !mask;
    let network = ip_long & mask;
    let broadcast = network | wildcard;
    let first_usable = if cidr >= 31 { network } else { network.wrapping_add(1) };
    let last_usable = if cidr >= 31 { broadcast } else { broadcast.wrapping_sub(1) };
    let host_count = if cidr >= 31 { if cidr == 32 { "1".into() } else { "2".into() } } else { format!("{}", (1u64 << (32 - cidr)) - 2) };
    Ok(format!(
        "IP 地址: {}\nCIDR: /{}\n子网掩码: {}\n反掩码 (Wildcard): {}\n网络地址: {}\n广播地址: {}\n首个可用 IP: {}\n末个可用 IP: {}\n可用主机数: {}\nIP 类型: {}\n\n二进制表示:\nIP 地址: {}\n子网掩码: {}\n网络地址: {}\n\nIP 进制转换:\n十进制: {}\n十六进制: 0x{:08X}\n八进制: 0o{:o}",
        ip, cidr, u32_to_ip(mask), u32_to_ip(wildcard), u32_to_ip(network), u32_to_ip(broadcast),
        u32_to_ip(first_usable), u32_to_ip(last_usable), host_count, ip_class(ip),
        u32_to_bin(ip_long), u32_to_bin(mask), u32_to_bin(network),
        ip_long, ip_long, ip_long
    ))
}

fn arm_cond(cond: u32) -> &'static str {
    match cond { 0=>"EQ",1=>"NE",2=>"CS",3=>"CC",4=>"MI",5=>"PL",6=>"VS",7=>"VC",8=>"HI",9=>"LS",10=>"GE",11=>"LT",12=>"GT",13=>"LE",14=>"",_=>"NV" }
}
fn arm_reg(reg: u32) -> String {
    match reg { 15=>"PC".into(), 14=>"LR".into(), 13=>"SP".into(), 12=>"IP".into(), 11=>"FP".into(), r=>format!("R{}", r) }
}
fn arm_decode(hex: &str) -> String {
    let num = u32::from_str_radix(hex, 16).unwrap_or(0);
    let cond = (num >> 28) & 0xf;
    let bits = num & 0x0fff_ffff;
    let mut mnemonic; let mut details;
    if (bits & 0x0c00_0000) == 0 {
        let dp_op = (bits >> 21) & 0xf;
        let m = ["AND","EOR","SUB","RSB","ADD","ADC","SBC","RSC","TST","TEQ","CMP","CMN","ORR","MOV","BIC","MVN"];
        mnemonic = m[dp_op as usize].to_string();
        let rn = arm_reg((bits >> 16) & 0xf);
        let rd = arm_reg((bits >> 12) & 0xf);
        if bits & 0x0200_0000 != 0 {
            let imm = bits & 0xff;
            let rot = ((bits >> 8) & 0xf) * 2;
            let rotated = if rot == 0 { imm } else { imm.rotate_right(rot) };
            // MOV/MVN 只显示目标寄存器与立即数（不含无意义的 Rn）
            if dp_op == 13 || dp_op == 15 {
                details = format!("{}, #{}", rd, rotated);
            } else {
                details = format!("{}, {}, #{}", rd, rn, rotated);
            }
        } else {
            let rm = arm_reg(bits & 0xf);
            let shift_type = (bits >> 5) & 0x3;
            let shift_val = (bits >> 7) & 0x1f;
            let st = ["LSL","LSR","ASR","ROR"][shift_type as usize];
            details = format!("{}, {}, {}, {} #{}", rd, rn, rm, st, shift_val);
        }
    } else if (bits & 0x0c00_0000) == 0x0400_0000 {
        let is_load = bits & 0x0010_0000 != 0;
        let is_word = bits & 0x0040_0000 != 0;
        mnemonic = match (is_load, is_word) { (true,true)=>"LDR",(true,false)=>"LDRB",(false,true)=>"STR",_=>"STRB" }.into();
        let rn = arm_reg((bits >> 16) & 0xf);
        let rd = arm_reg((bits >> 12) & 0xf);
        let off = bits & 0xfff;
        details = format!("{}, [{}, #{}]", rd, rn, off);
    } else if (bits & 0x0e00_0000) == 0x0a00_0000 {
        let is_link = bits & 0x0100_0000 != 0;
        mnemonic = if is_link { "BL".into() } else { "B".into() };
        let off = bits & 0x00ff_ffff;
        let signed = if off & 0x0080_0000 != 0 { -((( !off & 0x00ff_ffff) + 1) as i32) } else { off as i32 };
        details = format!("#0x{:X}", (signed * 4) as i64);
    } else if (bits & 0x0fc0_0000) == 0 {
        mnemonic = "MUL".into();
        details = "multiply operation".into();
    } else if (bits & 0x0f00_0000) == 0x0f00_0000 {
        mnemonic = "SVC".into();
        details = format!("#{}", bits & 0x00ff_ffff);
    } else {
        mnemonic = "???".into();
        details = format!("0x{}", hex);
    }
    format!("{} {}  {}", mnemonic, arm_cond(cond), details)
}

fn arm_encode_imm(value: u32) -> Option<(u32, u32)> {
    // 返回 (rotate_imm4, imm8)，使 imm8.rotate_right(rot*2) == value
    for steps in 0..16u32 {
        let imm8 = value.rotate_left(steps * 2);
        if imm8 <= 0xff { return Some((steps, imm8)); }
    }
    None
}

fn arm_encode(instr: &str) -> String {
    let re = Regex::new(r"^(MOV|ADD|SUB|BL|B|NOP)(EQ|NE|CS|CC|MI|PL|VS|VC|HI|LS|GE|LT|GT|LE)?\s*(.*)$").unwrap();
    let Some(caps) = re.captures(instr.trim()) else { return String::new(); };
    let mnemonic = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let cond_str = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    let operands = caps.get(3).map(|m| m.as_str()).unwrap_or("").trim();
    let cond_code: u32 = match cond_str { "EQ"=>0,"NE"=>1,"CS"=>2,"CC"=>3,"MI"=>4,"PL"=>5,"VS"=>6,"VC"=>7,"HI"=>8,"LS"=>9,"GE"=>10,"LT"=>11,"GT"=>12,"LE"=>13,_=>14 };
    let reg = |name: &str| -> u32 {
        match name { "PC"=>15,"LR"=>14,"SP"=>13,"IP"=>12,"FP"=>11, _ => name.strip_prefix('R').and_then(|s| s.parse().ok()).unwrap_or(0) }
    };
    let reg_re = r"(R\d+|PC|LR|SP|IP|FP)";
    let encode = |v: u32| format!("{:08X}", v);
    let parse_imm = |s: &str| -> Option<u32> {
        let t = s.trim().trim_start_matches('#');
        if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) { u32::from_str_radix(h, 16).ok() }
        else { t.parse::<u32>().ok() }
    };
    match mnemonic {
        "MOV" => {
            let r = Regex::new(&format!(r"{}\s*,\s*#?([0-9a-fA-FxX]+)", reg_re)).unwrap();
            if let Some(c) = r.captures(operands) {
                let rd = reg(&c[1]);
                if let Some(imm) = parse_imm(&c[2]) {
                    if let Some((rot, imm8)) = arm_encode_imm(imm) {
                        // 真正的 ARM MOV 立即数操作码是 0xD（原实现误写成 0xE = BIC）
                        return encode((cond_code << 28) | (0xD << 21) | (1 << 25) | (rd << 12) | (rot << 8) | imm8);
                    }
                }
            }
        }
        "ADD" | "SUB" => {
            let r = Regex::new(&format!(r"{}\s*,\s*{}\s*,\s*#?([0-9a-fA-FxX]+)", reg_re, reg_re)).unwrap();
            if let Some(c) = r.captures(operands) {
                let rd = reg(&c[1]); let rn = reg(&c[2]);
                if let Some(imm) = parse_imm(&c[3]) {
                    if let Some((rot, imm8)) = arm_encode_imm(imm) {
                        let op = if mnemonic == "ADD" { 0x4u32 } else { 0x2u32 };
                        return encode((cond_code << 28) | (op << 21) | (1 << 25) | (rn << 16) | (rd << 12) | (rot << 8) | imm8);
                    }
                }
            }
        }
        "B" | "BL" => {
            let r = Regex::new(r"#?(?:0x([0-9a-fA-F]+)|(\d+))").unwrap();
            if let Some(c) = r.captures(operands) {
                let offset_val: i64 = if let Some(h) = c.get(1) {
                    i64::from_str_radix(h.as_str(), 16).unwrap_or(0)
                } else { c.get(2).and_then(|m| m.as_str().parse::<i64>().ok()).unwrap_or(0) };
                let off = (offset_val / 4) as u32 & 0xff_ffff;
                let op = if mnemonic == "BL" { 0xBu32 } else { 0xAu32 };
                return encode((cond_code << 28) | (op << 24) | (off & 0xff_ffff));
            }
        }
        "NOP" => return encode((cond_code << 28) | 0x01A0_0000), // MOV R0, R0
        _ => {}
    }
    String::new()
}

pub fn armhex_tool(input: &str, encode: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入内容".into()); }
    if encode {
        let mut results = Vec::new();
        for line in input.lines().filter(|l| !l.trim().is_empty()) {
            let encoded = arm_encode(&line.trim().to_uppercase());
            if !encoded.is_empty() { results.push(encoded); }
        }
        if results.is_empty() { return Err("无法识别的指令".into()); }
        Ok(format!("{}\n\n已编码 {} 条指令", results.join(" "), results.len()))
    } else {
        let tokens: Vec<&str> = input.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|s| !s.is_empty()).collect();
        let mut out = String::from("Address      Hex         Mnemonic        Operands\n─────────────────────────────────────────────────────────────────\n");
        let mut addr: u32 = 0x0000_8000;
        for token in tokens {
            let clean = token.trim_start_matches("0x").trim_start_matches("0X");
            if !clean.chars().all(|c| c.is_ascii_hexdigit()) || clean.is_empty() {
                out.push_str(&format!("  {:08X}  {:08}  [无效的 Hex]\n", addr, clean.to_uppercase()));
                addr += 4;
                continue;
            }
            let padded = format!("{:0>8}", clean).to_uppercase();
            let instr = arm_decode(&padded);
            out.push_str(&format!("  {:08X}  {}  {}\n", addr, padded, instr));
            addr += 4;
        }
        Ok(out.trim_end().to_string())
    }
}

fn chinese_weekday(wd: chrono::Weekday) -> &'static str {
    use chrono::Weekday;
    match wd {
        Weekday::Mon => "星期一", Weekday::Tue => "星期二", Weekday::Wed => "星期三",
        Weekday::Thu => "星期四", Weekday::Fri => "星期五", Weekday::Sat => "星期六", Weekday::Sun => "星期日",
    }
}

pub fn timecalc_tool(mode: &str, input: &str, subtract: bool) -> Result<String, String> {
    use chrono::{Datelike, NaiveDate, Weekday};
    match mode {
        "add" => {
            let parts: Vec<&str> = input.split(',').map(|s| s.trim()).collect();
            if parts.len() < 3 { return Err("格式：YYYY-MM-DD,数量,单位(days/months/years)".into()); }
            let d = NaiveDate::parse_from_str(parts[0], "%Y-%m-%d").map_err(|_| "开始日期格式须为 YYYY-MM-DD".to_string())?;
            let amount: i64 = parts[1].parse().map_err(|_| "数量须为整数".to_string())?;
            let amount = if subtract { -amount } else { amount };
            use chrono::Months;
            let res = match parts[2] {
                "days" => d.checked_add_signed(chrono::Duration::days(amount)).ok_or("日期超出范围")?,
                "months" => {
                    if amount >= 0 { d.checked_add_months(Months::new(amount as u32)).ok_or("日期超出范围")? }
                    else { d.checked_sub_months(Months::new((-amount) as u32)).ok_or("日期超出范围")? }
                }
                "years" => {
                    let total = amount * 12;
                    if total >= 0 { d.checked_add_months(Months::new(total as u32)).ok_or("日期超出范围")? }
                    else { d.checked_sub_months(Months::new((-total) as u32)).ok_or("日期超出范围")? }
                }
                other => return Err(format!("未知单位: {}（days/months/years）", other)),
            };
            Ok(format!("结果: {}年{}月{}日\n星期: {} ({})", res.year(), res.month(), res.day(), chinese_weekday(res.weekday()), res.format("%Y-%m-%d")))
        }
        "diff" => {
            let parts: Vec<&str> = input.split(',').map(|s| s.trim()).collect();
            if parts.len() < 2 { return Err("格式：开始日期,结束日期".into()); }
            let a = NaiveDate::parse_from_str(parts[0], "%Y-%m-%d").map_err(|_| "开始日期格式须为 YYYY-MM-DD".to_string())?;
            let b = NaiveDate::parse_from_str(parts[1], "%Y-%m-%d").map_err(|_| "结束日期格式须为 YYYY-MM-DD".to_string())?;
            let days = (b - a).num_days().abs();
            let weeks = days / 7;
            let months = (days as f64 / 30.44).floor() as i64;
            let years = (days as f64 / 365.25).floor() as i64;
            Ok(format!("天数: {} 天\n周数: {} 周 {} 天\n月数: 约 {} 个月\n年数: 约 {} 年\n小时: {} 小时\n分钟: {} 分钟",
                days, weeks, days % 7, months, years, days * 24, days * 24 * 60))
        }
        "workday" => {
            let parts: Vec<&str> = input.split(',').map(|s| s.trim()).collect();
            if parts.len() < 2 { return Err("格式：开始日期,工作日数量".into()); }
            let mut d = NaiveDate::parse_from_str(parts[0], "%Y-%m-%d").map_err(|_| "开始日期格式须为 YYYY-MM-DD".to_string())?;
            let count: i64 = parts[1].parse().map_err(|_| "工作日数量须为整数".to_string())?;
            let dir = if subtract { -1 } else { 1 };
            let mut remaining = count.abs();
            while remaining > 0 {
                d = d.checked_add_signed(chrono::Duration::days(dir)).ok_or("日期超出范围")?;
                if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) { remaining -= 1; }
            }
            Ok(format!("结果: {}年{}月{}日\n星期: {} ({})", d.year(), d.month(), d.day(), chinese_weekday(d.weekday()), d.format("%Y-%m-%d")))
        }
        other => Err(format!("不支持的模式: {}", other)),
    }
}

// Cron
fn cron_field_match(field: &str, value: u32, min: u32, max: u32) -> Result<bool, String> {
    let f = field.trim();
    if f == "*" || f == "?" { return Ok(true); }
    for seg in f.split(',') {
        let seg = seg.trim();
        if seg.is_empty() { return Err("Cron 字段含空分段".into()); }
        let mut step = 1u32;
        let mut range = seg;
        if let Some((a, b)) = seg.split_once('/') {
            range = a;
            step = b.parse::<u32>().map_err(|_| format!("非法步长: {}", b))?;
            if step == 0 { return Err("步长不能为 0".into()); }
        }
        let (start, end) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse::<u32>().map_err(|_| format!("非法值: {}", a))?, b.parse::<u32>().map_err(|_| format!("非法值: {}", b))?)
        } else {
            let v = range.parse::<u32>().map_err(|_| format!("非法值: {}", range))?;
            if seg.contains('/') { (v, max) } else { (v, v) }
        };
        if start < min || end > max || start > end {
            return Err(format!("取值超出范围 {}-{}: {}", min, max, seg));
        }
        if value >= start && value <= end && (value - start) % step == 0 { return Ok(true); }
    }
    Ok(false)
}

fn cron_dow_desc(field: &str) -> String {
    let name = |v: u32| -> String {
        match v { 0 | 7 => "周日".into(), 1 => "周一".into(), 2 => "周二".into(),
            3 => "周三".into(), 4 => "周四".into(), 5 => "周五".into(), 6 => "周六".into(),
            other => format!("周{}", other) }
    };
    if field == "1-5" { return "工作日".into(); }
    let mut parts = Vec::new();
    for seg in field.split(',') {
        let seg = seg.trim();
        if let Some((a, b)) = seg.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) {
                parts.push(format!("{}到{}", name(a), name(b)));
                continue;
            }
        }
        if let Ok(v) = seg.parse::<u32>() { parts.push(name(v)); }
        else { parts.push(format!("周 {}", seg)); }
    }
    parts.join("、")
}

fn cron_describe(fields: &[&str]) -> String {
    let (m, h, dom, mon, dow) = (fields[0], fields[1], fields[2], fields[3], fields[4]);
    let all_dom = dom == "*" || dom == "?";
    let all_mon = mon == "*" || mon == "?";
    let all_dow = dow == "*" || dow == "?";
    if m == "*" && h == "*" && all_dom && all_mon && all_dow { return "每分钟".into(); }
    if let Some(rest) = m.strip_prefix("*/") {
        if h == "*" && all_dom && all_mon && all_dow {
            if let Ok(n) = rest.parse::<u32>() { return format!("每 {} 分钟", n); }
        }
    }
    if m == "0" && h == "*" && all_dom && all_mon && all_dow { return "每小时整点".into(); }
    if m == "0" {
        if let Some(rest) = h.strip_prefix("*/") {
            if all_dom && all_mon && all_dow {
                if let Ok(n) = rest.parse::<u32>() { return format!("每 {} 小时", n); }
            }
        }
    }
    if let Ok(mm) = m.parse::<u32>() {
        if let Ok(hh) = h.parse::<u32>() {
            let time = format!("{:02}:{:02}", hh, mm);
            if all_dom && all_mon && all_dow { return format!("每天 {}", time); }
            if !all_dom && all_mon && all_dow && dom.parse::<u32>().is_ok() {
                return format!("每月 {} 日 {}", dom, time);
            }
            if all_dom && !all_mon && all_dow && mon.parse::<u32>().is_ok() {
                return format!("每年 {} 月每天 {}", mon, time);
            }
            if !all_dom && !all_mon && all_dow && dom.parse::<u32>().is_ok() && mon.parse::<u32>().is_ok() {
                return format!("每年 {} 月 {} 日 {}", mon, dom, time);
            }
            if all_dom && all_mon && !all_dow {
                if all_dom {
                    return format!("{} {}", cron_dow_desc(dow), time);
                }
                return format!("每月 {} 日且{} {}", dom, cron_dow_desc(dow), time);
            }
            if !all_dom && all_mon && !all_dow {
                return format!("每月 {} 日且{} {}", dom, cron_dow_desc(dow), time);
            }
            if !all_mon && all_dow && !all_dom && dom.parse::<u32>().is_ok() {
                return format!("每年 {} 月 {} 日 {}", mon, dom, time);
            }
        }
        if h != "*" && all_dom && all_mon && all_dow {
            return format!("每小时第 {} 分（时: {}）", mm, h);
        }
    }
    format!("Cron: {} {} {} {} {}", m, h, dom, mon, dow)
}

fn cron_dow_match(field: &str, value: u32) -> Result<bool, String> {
    if cron_field_match(field, value, 0, 7)? { return Ok(true); }
    if value == 0 && cron_field_match(field, 7, 0, 7)? { return Ok(true); }
    Ok(false)
}

pub fn crontab_tool(expr: &str) -> Result<String, String> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 { return Err("Cron 表达式须为 5 个字段（分 时 日 月 周）".into()); }
    // 校验所有字段
    let (minute, hour, dom, month, dow) = (parts[0], parts[1], parts[2], parts[3], parts[4]);
    for (field, min, max) in [(minute, 0u32, 59u32), (hour, 0, 23), (dom, 1, 31), (month, 1, 12), (dow, 0, 7)] {
        for v in min..=max { let _ = cron_field_match(field, v, min, max)?; }
        // 校验字段内所有数值范围
        let _ = cron_field_match(field, min, min, max)?;
    }
    let desc = cron_describe(&parts);
    use chrono::{Datelike, Local, NaiveDateTime, Timelike};
    let mut times = Vec::new();
    let now = Local::now().naive_local();
    let start = now.with_second(0).and_then(|t| t.with_nanosecond(0)).unwrap_or(now) + chrono::Duration::minutes(1);
    let mut cur = start;
    let max_iter = 525_600 * 2;
    for _ in 0..max_iter {
        let m = cur.minute(); let h = cur.hour(); let d = cur.day(); let mo = cur.month(); let dw = cur.weekday().num_days_from_sunday();
        if cron_field_match(minute, m, 0, 59)? && cron_field_match(hour, h, 0, 23)?
            && cron_field_match(dom, d, 1, 31)? && cron_field_match(month, mo, 1, 12)?
            && cron_dow_match(dow, dw)? {
            times.push(cur.format("%Y/%m/%d %H:%M:%S").to_string());
            if times.len() >= 10 { break; }
        }
        cur += chrono::Duration::minutes(1);
    }
    let mut out = format!("{}\n\n接下来 10 次执行时间:\n", desc);
    for (i, t) in times.iter().enumerate() { out.push_str(&format!("{}. {}\n", i + 1, t)); }
    let _ = (NaiveDateTime::from_timestamp_opt(0, 0), Local::now());
    Ok(out.trim_end().to_string())
}

// ==================== 序列化（JSON/XML/YAML/PHP/Properties） ====================

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&apos;")
}

fn html_unescape_basic(s: &str) -> String {
    let mut out = s
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    if let Ok(re) = Regex::new(r"&#(x[0-9a-fA-F]+|\d+);") {
        out = re.replace_all(&out, |caps: &regex::Captures| {
            let g = &caps[1];
            let cp = if let Some(h) = g.strip_prefix('x') {
                u32::from_str_radix(h, 16).ok()
            } else {
                g.parse::<u32>().ok()
            };
            cp.and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_else(|| caps[0].to_string())
        }).to_string();
    }
    out
}

fn obj_to_xml(v: &Value, tag: &str, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    match v {
        Value::Null => { out.push_str(&format!("{}<{} />\n", pad, tag)); }
        Value::Array(arr) => {
            // 复数数组子标签去掉末尾 s，但 status / class 等以 s 结尾的单数词不误伤
            let child_tag = if tag.len() > 1 && tag.ends_with('s')
                && !tag.ends_with("ss") && !tag.ends_with("us") && !tag.ends_with("is") {
                &tag[..tag.len() - 1]
            } else { tag };
            for item in arr {
                obj_to_xml(item, child_tag, indent, out);
            }
        }
        Value::Object(map) => {
            out.push_str(&format!("{}<{}>\n", pad, tag));
            for (k, val) in map {
                obj_to_xml(val, k, indent + 1, out);
            }
            out.push_str(&format!("{}</{}>\n", pad, tag));
        }
        other => {
            out.push_str(&format!("{}<{}>{}</{}>\n", pad, tag, xml_escape(&json_scalar_text(other)), tag));
        }
    }
}

pub fn json_to_xml(input: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
    let mut out = String::new();
    obj_to_xml(&v, "root", 0, &mut out);
    Ok(out.trim_end().to_string())
}

fn find_tag_end_bytes(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote = 0u8;
    for i in start..bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote { quote = 0; }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
    }
    None
}

fn add_xml_child(map: &mut serde_json::Map<String, Value>, name: &str, value: Value) {
    match map.get_mut(name) {
        Some(existing) => {
            if let Value::Array(arr) = existing {
                arr.push(value);
            } else {
                let first = existing.take();
                *existing = Value::Array(vec![first, value]);
            }
        }
        None => { map.insert(name.to_string(), value); }
    }
}

fn xml_parse_children(content: &str) -> Result<Value, String> {
    let trimmed = content.trim();
    if trimmed.is_empty() { return Ok(Value::Null); }
    if !trimmed.contains('<') { return Ok(Value::String(html_unescape_basic(trimmed))); }
    let mut pos = 0usize;
    let mut map = serde_json::Map::new();
    while pos < content.len() {
        let rel = match content[pos..].find('<') { Some(x) => x, None => break };
        pos += rel;
        let rest = &content[pos..];
        if rest.starts_with("<!--") {
            if let Some(e) = rest.find("-->") { pos += e + 3; continue; } else { break; }
        }
        if rest.starts_with("<?") {
            if let Some(e) = rest.find("?>") { pos += e + 2; continue; } else { break; }
        }
        if rest.starts_with("<![CDATA[") {
            if let Some(e) = rest.find("]]>") {
                let txt = &rest[9..e];
                add_xml_child(&mut map, "text", Value::String(txt.to_string()));
                pos += e + 3; continue;
            } else { break; }
        }
        if rest.starts_with("<!") {
            if let Some(e) = rest.find('>') { pos += e + 1; continue; } else { break; }
        }
        if rest.starts_with("</") {
            if let Some(e) = rest.find('>') {
                let bad = rest[2..e].trim().to_string();
                return Err(format!("XML 解析失败: 多余的结束标签 </{}>", bad));
            }
            return Err("XML 解析失败: 结束标签不完整".into());
        }
        let tag_end_rel = match find_tag_end_bytes(rest, 1) { Some(e) => e, None => break };
        let header = &rest[1..tag_end_rel];
        let self_close = header.trim_end().ends_with('/');
        let name = header.split_whitespace().next().unwrap_or("").trim_end_matches('/').to_string();
        if name.is_empty() { pos += tag_end_rel + 1; continue; }
        pos += tag_end_rel + 1;
        let value = if self_close {
            Value::Null
        } else {
            let mut depth = 1usize;
            let mut search = pos;
            let mut close_at: Option<usize> = None;
            while let Some(lt) = content[search..].find('<') {
                let abs = search + lt;
                let r = &content[abs..];
                if r.starts_with("<!--") {
                    if let Some(e) = r.find("-->") { search = abs + e + 3; continue; } else { break; }
                }
                if r.starts_with("</") {
                    let gt = match r.find('>') { Some(e) => abs + e, None => content.len() - 1 };
                    let inner_name = r[2..gt - abs].trim();
                    if inner_name == name {
                        depth -= 1;
                        if depth == 0 { close_at = Some(abs); break; }
                    }
                    search = gt + 1;
                    continue;
                }
                if r.starts_with('<') {
                    let gt_rel = find_tag_end_bytes(r, 1).unwrap_or(r.len().saturating_sub(1));
                    let hdr = &r[1..gt_rel];
                    let selfc = hdr.trim_end().ends_with('/');
                    let n = hdr.split_whitespace().next().unwrap_or("").trim_end_matches('/');
                    if n == name && !selfc { depth += 1; }
                    search = abs + gt_rel + 1;
                    continue;
                }
                search = abs + 1;
            }
            if let Some(ca) = close_at {
                let inner = &content[pos..ca];
                pos = ca + format!("</{}>", name).len();
                xml_parse_children(inner)?
            } else {
                return Err(format!("XML 解析失败: 标签 <{}> 缺少结束标签", name));
            }
        };
        add_xml_child(&mut map, &name, value);
    }
    if map.is_empty() { Ok(Value::Null) } else { Ok(Value::Object(map)) }
}

pub fn xml_to_json(input: &str) -> Result<String, String> {
    let mut s = input.trim();
    loop {
        if s.starts_with("<?") {
            if let Some(i) = s.find("?>") { s = s[i + 2..].trim_start(); continue; }
        }
        if s.starts_with("<!--") {
            if let Some(i) = s.find("-->") { s = s[i + 3..].trim_start(); continue; }
        }
        break;
    }
    if !s.starts_with('<') { return Err("XML 解析失败: 输入不是有效的 XML 文档".into()); }
    let tag_end = find_tag_end_bytes(s, 1).ok_or_else(|| "XML 解析失败: 找不到标签结束 >".to_string())?;
    let header = &s[1..tag_end];
    let name = header.split_whitespace().next().unwrap_or("").trim_end_matches('/').to_string();
    if name.is_empty() { return Err("XML 解析失败: 根标签名为空".into()); }
    let self_close = header.trim_end().ends_with('/');
    let value = if self_close {
        Value::Null
    } else {
        let close_plain = format!("</{}>", name);
        let rest = &s[tag_end + 1..];
        let close_at = rest.rfind(&close_plain)
            .ok_or_else(|| format!("XML 解析失败: 找不到 </{}>", name))?;
        xml_parse_children(&rest[..close_at])?
    };
    let mut obj = serde_json::Map::new();
    obj.insert(name, value);
    serde_json::to_string_pretty(&Value::Object(obj)).map_err(|e| format!("JSON 序列化失败: {}", e))
}

pub fn json_to_yaml(input: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
    serde_yaml::to_string(&v).map_err(|e| format!("YAML 序列化失败: {}", e))
}

pub fn yaml_to_json(input: &str) -> Result<String, String> {
    let v: serde_yaml::Value = serde_yaml::from_str(input).map_err(|e| format!("YAML 解析失败: {}", e))?;
    let j: Value = serde_json::to_value(&v).map_err(|e| format!("YAML 转 JSON 失败: {}", e))?;
    serde_json::to_string_pretty(&j).map_err(|e| format!("JSON 序列化失败: {}", e))
}

fn php_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn val_to_php_array(v: &Value, indent: usize) -> String {
    let pad = "  ".repeat(indent);
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{}'", php_escape(s)),
        Value::Array(arr) => {
            if arr.is_empty() { return "[]".to_string(); }
            let mut out = String::from("[\n");
            for item in arr {
                out.push_str(&format!("{}  {},\n", pad, val_to_php_array(item, indent + 1)));
            }
            out.push_str(&pad);
            out.push(']');
            out
        }
        Value::Object(map) => {
            if map.is_empty() { return "[]".to_string(); }
            let mut out = String::from("[\n");
            for (k, val) in map {
                out.push_str(&format!("{}  '{}' => {},\n", pad, php_escape(k), val_to_php_array(val, indent + 1)));
            }
            out.push_str(&pad);
            out.push(']');
            out
        }
    }
}

pub fn json_to_php_array(input: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
    Ok(val_to_php_array(&v, 0))
}

fn php_skip_ws(c: &[char], pos: &mut usize) {
    while *pos < c.len() && c[*pos].is_whitespace() { *pos += 1; }
}

fn php_parse_quoted(c: &[char], pos: &mut usize) -> Result<String, String> {
    let quote = c[*pos];
    *pos += 1;
    let mut out = String::new();
    while *pos < c.len() {
        let ch = c[*pos];
        *pos += 1;
        if ch == quote { return Ok(out); }
        if ch == '\\' && *pos < c.len() {
            let esc = c[*pos];
            *pos += 1;
            out.push(match esc { 'n' => '\n', 't' => '\t', 'r' => '\r', other => other });
        } else {
            out.push(ch);
        }
    }
    Err("PHP 数组解析失败: 字符串缺少结束引号".into())
}

fn php_array_value_to_key(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "".into(),
        other => other.to_string(),
    }
}

fn php_parse_array_value(c: &[char], pos: &mut usize) -> Result<Value, String> {
    php_skip_ws(c, pos);
    if *pos >= c.len() { return Err("PHP 数组解析失败: 意外结束".into()); }
    let ch = c[*pos];
    if ch == '[' || ch == '(' {
        let close = if ch == '[' { ']' } else { ')' };
        *pos += 1;
        let mut entries: Vec<(Option<String>, Value)> = Vec::new();
        loop {
            php_skip_ws(c, pos);
            if *pos >= c.len() { return Err("PHP 数组解析失败: 缺少右括号".into()); }
            if c[*pos] == close { *pos += 1; break; }
            let first = php_parse_array_value(c, pos)?;
            php_skip_ws(c, pos);
            if *pos + 1 < c.len() && c[*pos] == '=' && c[*pos + 1] == '>' {
                *pos += 2;
                let key = php_array_value_to_key(&first);
                let val = php_parse_array_value(c, pos)?;
                entries.push((Some(key), val));
            } else {
                entries.push((None, first));
            }
            php_skip_ws(c, pos);
            if *pos < c.len() && c[*pos] == ',' { *pos += 1; continue; }
            if *pos < c.len() && c[*pos] == close { *pos += 1; break; }
            return Err(format!("PHP 数组解析失败: 位置 {} 缺少逗号或右括号", *pos));
        }
        let is_assoc = entries.iter().any(|(k, _)| k.is_some());
        if is_assoc {
            let mut map = serde_json::Map::new();
            for (idx, (k, v)) in entries.into_iter().enumerate() {
                map.insert(k.unwrap_or_else(|| idx.to_string()), v);
            }
            Ok(Value::Object(map))
        } else {
            Ok(Value::Array(entries.into_iter().map(|(_, v)| v).collect()))
        }
    } else if ch == '"' || ch == '\'' {
        Ok(Value::String(php_parse_quoted(c, pos)?))
    } else if ch == '-' || ch.is_ascii_digit() {
        let start = *pos;
        if c[*pos] == '-' { *pos += 1; }
        while *pos < c.len() && (c[*pos].is_ascii_digit() || c[*pos] == '.') { *pos += 1; }
        let text: String = c[start..*pos].iter().collect();
        if let Ok(i) = text.parse::<i64>() { Ok(Value::Number(i.into())) }
        else if let Ok(f) = text.parse::<f64>() {
            Ok(serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null))
        } else { Err(format!("PHP 数组解析失败: 无效数字 {}", text)) }
    } else if ch.is_alphabetic() {
        let start = *pos;
        while *pos < c.len() && (c[*pos].is_alphanumeric() || c[*pos] == '_') { *pos += 1; }
        let word: String = c[start..*pos].iter().collect();
        match word.as_str() {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            _ => Ok(Value::String(word)),
        }
    } else {
        Err(format!("PHP 数组解析失败: 无法识别的字符 {}", ch))
    }
}

pub fn php_array_to_json(input: &str) -> Result<String, String> {
    let t = input.trim().trim_end_matches(';');
    let c: Vec<char> = t.chars().collect();
    let mut pos = 0usize;
    let v = php_parse_array_value(&c, &mut pos)?;
    php_skip_ws(&c, &mut pos);
    if pos < c.len() { return Err(format!("PHP 数组转 JSON 失败: 位置 {} 有多余内容", pos)); }
    serde_json::to_string_pretty(&v).map_err(|e| format!("JSON 序列化失败: {}", e))
}

fn php_serialize_val(v: &Value) -> Result<String, String> {
    match v {
        Value::Null => Ok("N;".to_string()),
        Value::Bool(b) => Ok(format!("b:{};", if *b { "1" } else { "0" })),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() { Ok(format!("i:{};", i)) }
            else if let Some(u) = n.as_u64() { Ok(format!("i:{};", u)) }
            else if let Some(f) = n.as_f64() { Ok(format!("d:{};", f)) }
            else { Err("不支持的数值".into()) }
        }
        Value::String(s) => Ok(format!("s:{}:\"{}\";", s.len(), s)),
        Value::Array(arr) => {
            let mut out = format!("a:{}:{{", arr.len());
            for (i, item) in arr.iter().enumerate() {
                out.push_str(&php_serialize_val(&Value::Number((i as i64).into()))?);
                out.push_str(&php_serialize_val(item)?);
            }
            out.push('}');
            Ok(out)
        }
        Value::Object(map) => {
            let mut out = format!("a:{}:{{", map.len());
            for (k, item) in map {
                out.push_str(&php_serialize_val(&Value::String(k.clone()))?);
                out.push_str(&php_serialize_val(item)?);
            }
            out.push('}');
            Ok(out)
        }
    }
}

pub fn php_serialize(input: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
    php_serialize_val(&v)
}

fn parse_php_int(c: &[char], mut i: usize) -> Result<(i64, usize), String> {
    while i < c.len() && c[i].is_whitespace() { i += 1; }
    let start = i;
    if i < c.len() && (c[i] == '-' || c[i] == '+') { i += 1; }
    while i < c.len() && c[i].is_ascii_digit() { i += 1; }
    let s: String = c[start..i].iter().collect();
    let n = s.parse::<i64>().map_err(|_| format!("PHP 反序列化失败: 无效整数 '{}'", s))?;
    Ok((n, i))
}

fn parse_php_until(c: &[char], mut i: usize, delim: char) -> Result<(String, usize), String> {
    let start = i;
    while i < c.len() && c[i] != delim { i += 1; }
    if i >= c.len() { return Err("PHP 反序列化失败: 缺少分隔符".into()); }
    let s: String = c[start..i].iter().collect();
    Ok((s, i + 1))
}

fn parse_php_value(c: &[char], mut i: usize) -> Result<(Value, usize), String> {
    while i < c.len() && c[i].is_whitespace() { i += 1; }
    if i >= c.len() { return Err("PHP 反序列化失败: 输入提前结束".into()); }
    match c[i] {
        'N' => {
            i += 1;
            if c.get(i) != Some(&';') { return Err("PHP 反序列化失败: N 后缺少 ;".into()); }
            Ok((Value::Null, i + 1))
        }
        'b' => {
            i += 1;
            if c.get(i) != Some(&':') { return Err("PHP 反序列化失败: b 后缺少 :".into()); }
            i += 1;
            let v = c.get(i).copied().unwrap_or('0') == '1';
            i += 1;
            if c.get(i) == Some(&';') { i += 1; }
            Ok((Value::Bool(v), i))
        }
        'i' => {
            if c.get(i + 1) != Some(&':') { return Err("PHP 反序列化失败: i 后缺少 :".into()); }
            let (n, mut ni) = parse_php_int(c, i + 2)?;
            if c.get(ni) == Some(&';') { ni += 1; }
            Ok((Value::Number(n.into()), ni))
        }
        'd' => {
            let colon = c[i + 1..].iter().position(|&x| x == ':').map(|p| i + 1 + p)
                .ok_or_else(|| "PHP 反序列化失败: d 后缺少 :".to_string())?;
            let (num, mut ni) = parse_php_until(c, colon + 1, ';')?;
            let f = num.trim().parse::<f64>().map_err(|_| format!("PHP 反序列化失败: 无效浮点数 '{}'", num))?;
            if c.get(ni - 1) == Some(&';') { /* consumed */ }
            let val = serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null);
            if c.get(ni) == Some(&';') { ni += 1; }
            Ok((val, ni))
        }
        's' => {
            if c.get(i + 1) != Some(&':') { return Err("PHP 反序列化失败: s 后缺少 :".into()); }
            let (len_s, ni) = parse_php_until(c, i + 2, ':')?;
            let len = len_s.trim().parse::<usize>().map_err(|_| format!("PHP 反序列化失败: 无效字符串长度 '{}'", len_s))?;
            let mut p = ni;
            if c.get(p) != Some(&'"') { return Err("PHP 反序列化失败: 字符串缺少引号".into()); }
            p += 1;
            // PHP serialize 的 s:<len> 是 UTF-8 字节长度（不是字符数）
            let mut bytes_acc = 0usize;
            let mut end_idx = p;
            while end_idx < c.len() && bytes_acc < len {
                bytes_acc += c[end_idx].len_utf8();
                end_idx += 1;
            }
            if bytes_acc != len { return Err("PHP 反序列化失败: 字符串长度超出输入或不在字符边界".into()); }
            let s: String = c[p..end_idx].iter().collect();
            p = end_idx;
            if c.get(p) == Some(&'"') { p += 1; }
            if c.get(p) == Some(&';') { p += 1; }
            Ok((Value::String(s), p))
        }
        'a' => {
            if c.get(i + 1) != Some(&':') { return Err("PHP 反序列化失败: a 后缺少 :".into()); }
            let (cnt_s, ni) = parse_php_until(c, i + 2, ':')?;
            let count = cnt_s.trim().parse::<usize>().map_err(|_| format!("PHP 反序列化失败: 无效数组长度 '{}'", cnt_s))?;
            let mut p = ni;
            if c.get(p) != Some(&'{') { return Err("PHP 反序列化失败: 数组缺少 {".into()); }
            p += 1;
            let mut entries: Vec<(Value, Value)> = Vec::new();
            for _ in 0..count {
                let (k, np) = parse_php_value(c, p)?;
                let (v, np2) = parse_php_value(c, np)?;
                entries.push((k, v));
                p = np2;
            }
            if c.get(p) == Some(&'}') { p += 1; }
            let sequential = entries.iter().enumerate().all(|(idx, (k, _))| {
                k.as_i64().map(|x| x == idx as i64).unwrap_or(false)
            });
            if sequential {
                Ok((Value::Array(entries.into_iter().map(|(_, v)| v).collect()), p))
            } else {
                let mut map = serde_json::Map::new();
                for (k, v) in entries {
                    let ks = match k {
                        Value::String(s) => s,
                        Value::Number(n) => n.to_string(),
                        other => json_scalar_text(&other),
                    };
                    map.insert(ks, v);
                }
                Ok((Value::Object(map), p))
            }
        }
        other => Err(format!("PHP 反序列化失败: 不支持的标记 '{}'", other)),
    }
}

pub fn php_unserialize(input: &str) -> Result<String, String> {
    let c: Vec<char> = input.trim().chars().collect();
    if c.is_empty() { return Err("PHP 反序列化失败: 输入为空".into()); }
    let (v, _) = parse_php_value(&c, 0)?;
    serde_json::to_string_pretty(&v).map_err(|e| format!("JSON 序列化失败: {}", e))
}

fn json_scalar_text(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => format!("[object Object]{}", other), // 占位分支不会用于正常标量
    }
}

fn props_flatten(v: &Value, prefix: &str, lines: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                let key = if prefix.is_empty() { k.clone() } else { format!("{}.{}", prefix, k) };
                props_flatten(val, &key, lines);
            }
        }
        Value::Array(arr) => {
            for (i, item) in arr.iter().enumerate() {
                let key = format!("{}[{}]", prefix, i);
                props_flatten(item, &key, lines);
            }
        }
        other => lines.push(format!("{}={}", prefix, json_scalar_text(other))),
    }
}

pub fn json_to_properties(input: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
    let mut lines = Vec::new();
    props_flatten(&v, "", &mut lines);
    Ok(lines.join("\n"))
}

enum PropSeg { Key(String), Index(usize) }

fn props_parse_segments(raw: &str) -> Vec<PropSeg> {
    let mut segs = Vec::new();
    for part in raw.split('.') {
        if part.is_empty() { continue; }
        let mut rest = part;
        if let Some(bracket) = rest.find('[') {
            let key = &rest[..bracket];
            if !key.is_empty() { segs.push(PropSeg::Key(key.to_string())); }
            let mut tail = &rest[bracket..];
            while let Some(open) = tail.find('[') {
                if let Some(close) = tail[open..].find(']') {
                    let idx_s = &tail[open + 1..open + close];
                    if let Ok(idx) = idx_s.trim().parse::<usize>() {
                        segs.push(PropSeg::Index(idx));
                    } else {
                        segs.push(PropSeg::Key(format!("[{}]", idx_s)));
                    }
                    tail = &tail[open + close + 1..];
                } else { break; }
            }
        } else {
            segs.push(PropSeg::Key(part.to_string()));
        }
    }
    segs
}

fn props_set_path(target: &mut Value, segs: &[PropSeg], val: Value) {
    if segs.is_empty() { *target = val; return; }
    match &segs[0] {
        PropSeg::Key(k) => {
            if !target.is_object() { *target = Value::Object(serde_json::Map::new()); }
            let map = target.as_object_mut().unwrap();
            let entry = map.entry(k.clone()).or_insert(Value::Null);
            props_set_path(entry, &segs[1..], val);
        }
        PropSeg::Index(idx) => {
            if !target.is_array() { *target = Value::Array(Vec::new()); }
            let arr = target.as_array_mut().unwrap();
            while arr.len() <= *idx { arr.push(Value::Null); }
            props_set_path(&mut arr[*idx], &segs[1..], val);
        }
    }
}

pub fn properties_to_json(input: &str) -> Result<String, String> {
    let mut root = Value::Object(serde_json::Map::new());
    for line in input.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with('!') { continue; }
        let Some(eq) = t.find('=') else { continue; };
        let raw_key = t[..eq].trim();
        let raw_val = t[eq + 1..].trim();
        if raw_key.is_empty() { continue; }
        let val: Value = serde_json::from_str(raw_val)
            .unwrap_or_else(|_| Value::String(raw_val.to_string()));
        let segs = props_parse_segments(raw_key);
        props_set_path(&mut root, &segs, val);
    }
    serde_json::to_string_pretty(&root).map_err(|e| format!("JSON 序列化失败: {}", e))
}

pub fn serialize_tool(input: &str, mode: &str) -> Result<String, String> {
    let t = input.trim();
    if t.is_empty() { return Err("请输入要转换的内容".into()); }
    match mode {
        "xml2json" => xml_to_json(t),
        "json2yaml" => json_to_yaml(t),
        "yaml2json" => yaml_to_json(t),
        "json2php" => json_to_php_array(t),
        "php2json" => php_array_to_json(t),
        "json2serialize" => php_serialize(t),
        "serialize2json" => php_unserialize(t),
        "json2properties" => json_to_properties(t),
        "properties2json" => properties_to_json(t),
        _ => json_to_xml(t),
    }
}

// ==================== 代码格式化 ====================

fn simple_format(input: &str, indent_width: usize) -> String {
    let mut indent = 0usize;
    let mut out = Vec::new();
    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() { continue; }
        if line.starts_with('}') || line.starts_with(')') || line.starts_with(']') {
            indent = indent.saturating_sub(1);
        }
        out.push(format!("{}{}", " ".repeat(indent * indent_width), line));
        if line.ends_with('{') || line.ends_with('(') || line.ends_with('[') {
            indent += 1;
        }
    }
    out.join("\n").trim().to_string()
}

fn simple_minify(input: &str) -> String {
    // 字符串/注释感知压缩：保留字符串原样（不改引号、不动字符串内空格），只去注释与多余空白
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    let mut quote: Option<char> = None;
    let mut pending_space = false;
    let is_punct = |c: char| matches!(c, '{' | '}' | '(' | ')' | '[' | ']' | ';' | ',' | ':' | '=' | '+' | '-' | '*' | '/' | '%' | '<' | '>' | '!' | '&' | '|' | '?');
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == q { quote = None; }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' || c == '`' {
            if pending_space && !out.is_empty() {
                let last = out.chars().last().unwrap_or(' ');
                if !is_punct(last) { out.push(' '); }
            }
            pending_space = false;
            quote = Some(c);
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' { i += 1; }
            pending_space = true;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') { i += 1; }
            i = (i + 2).min(chars.len());
            pending_space = true;
            continue;
        }
        if c.is_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }
        if pending_space && !out.is_empty() {
            let last = out.chars().last().unwrap_or(' ');
            if !is_punct(c) && !is_punct(last) { out.push(' '); }
        }
        pending_space = false;
        out.push(c);
        i += 1;
    }
    out.trim().to_string()
}

fn format_yaml_simple(input: &str) -> String {
    let re = Regex::new(r"^(\s*-?\s*)([^:#]+?):\s*(.*)$").unwrap();
    let lines: Vec<String> = input.lines().map(|raw| {
        let t = raw.trim_end();
        if let Some(c) = re.captures(t) {
            format!("{}{}: {}", &c[1], c[2].trim(), c[3].trim())
        } else {
            t.trim().to_string()
        }
    }).collect();
    let joined = lines.join("\n");
    let collapsed = Regex::new(r"\n{3,}").unwrap().replace_all(&joined, "\n\n").to_string();
    collapsed.trim().to_string()
}

fn format_markdown(input: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_code = false;
    for raw in input.lines() {
        let t = raw.trim_end();
        let trimmed = t.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            lines.push(trimmed.to_string());
            continue;
        }
        if in_code {
            lines.push(t.to_string());
            continue;
        }
        if trimmed.starts_with('#') {
            if lines.last().map(|l: &String| !l.is_empty()).unwrap_or(false) { lines.push(String::new()); }
            let level = trimmed.chars().take_while(|c| *c == '#').count().min(6);
            let text = trimmed.trim_start_matches('#').trim();
            lines.push(format!("{} {}", "#".repeat(level), text));
            lines.push(String::new());
            continue;
        }
        lines.push(trimmed.to_string());
    }
    let joined = lines.join("\n");
    let collapsed = Regex::new(r"\n{3,}").unwrap().replace_all(&joined, "\n\n").to_string();
    collapsed.trim().to_string()
}

pub fn format_code_tool(input: &str, lang: &str, tab_width: usize, compress: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入需要格式化的代码".into()); }
    let lang = if lang.trim().is_empty() { "js" } else { lang.trim() };
    let width = if tab_width == 0 { 4 } else { tab_width.clamp(1, 16) };
    if compress {
        return Ok(match lang {
            "json" => {
                let v: Value = serde_json::from_str(input).map_err(|e| format!("JSON 解析失败: {}", e))?;
                serde_json::to_string(&v).map_err(|e| format!("JSON 序列化失败: {}", e))?
            }
            "sql" => Regex::new(r"\s+").unwrap().replace_all(input, " ").trim().to_string(),
            _ => simple_minify(input),
        });
    }
    match lang {
        "json" => super::devtools_logic::json_tool(input, width, false),
        "sql" => Ok(sqlformat::format(input, &sqlformat::QueryParams::None, &sqlformat::FormatOptions::default())),
        "yaml" => Ok(format_yaml_simple(input)),
        "markdown" | "md" => Ok(format_markdown(input)),
        _ => Ok(simple_format(input, width)),
    }
}

// ==================== 文本转换 ====================

fn to_title_case(s: &str) -> String {
    let mut out = String::new();
    let mut new_word = true;
    for c in s.chars() {
        if new_word && c.is_alphanumeric() {
            out.extend(c.to_uppercase());
            new_word = false;
        } else {
            out.push(c);
            if !c.is_alphanumeric() && c != '_' { new_word = true; }
            else if c.is_whitespace() { new_word = true; }
        }
    }
    out
}

fn to_camel_case(s: &str) -> String {
    let parts: Vec<&str> = s.split(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .filter(|p| !p.is_empty()).collect();
    let mut out = String::new();
    for (i, p) in parts.iter().enumerate() {
        let mut chars = p.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.extend(first.to_lowercase());
            } else {
                out.extend(first.to_uppercase());
            }
            out.push_str(&chars.as_str().to_lowercase());
        }
    }
    out
}

fn to_snake_case(s: &str) -> String {
    let re = Regex::new(r"([a-z0-9])([A-Z])").unwrap();
    let t = re.replace_all(s, "${1}_${2}");
    let t = Regex::new(r"[\s\-]+").unwrap().replace_all(&t, "_");
    Regex::new(r"_+").unwrap().replace_all(&t, "_").trim_matches('_').to_lowercase()
}

fn to_sentence_case(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut out = String::new();
    let mut new_sentence = true;
    for c in lower.chars() {
        if new_sentence && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            new_sentence = false;
        } else {
            out.push(c);
            if c == '.' || c == '!' || c == '?' { new_sentence = true; }
            else if !c.is_whitespace() && c != '"' && c != '\'' && c != ')' && c != ']' { new_sentence = false; }
        }
    }
    out
}

fn text_stats(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let char_count = chars.len();
    let char_no_space = chars.iter().filter(|c| !c.is_whitespace()).count();
    let lines = if input.is_empty() { 0 } else { input.lines().count() };
    let words = input.split_whitespace().count();
    let mut freq: HashMap<String, usize> = HashMap::new();
    let lower = input.to_lowercase();
    for tok in lower.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if tok.is_empty() { continue; }
        for c in tok.chars() {
            *freq.entry(c.to_string()).or_insert(0) += 1;
        }
    }
    let mut top: Vec<(String, usize)> = freq.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top = top.into_iter().take(10).map(|(k, v)| format!("{} ({})", k, v)).collect::<Vec<_>>().join("、");
    let bytes = input.len();
    let chinese = chars.iter().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(*c)).count();
    format!("字符数: {}\n不含空白: {}\n行数: {}\n词数: {}\n字节数: {}\n中文字符: {}\n高频字符: {}", char_count, char_no_space, lines, words, bytes, chinese, if top.is_empty() { "—".to_string() } else { top })
}

pub fn text_transform_tool(input: &str, op: &str) -> Result<String, String> {
    let op = if op.trim().is_empty() { "upper" } else { op.trim() };
    let out = match op {
        "upper" => input.to_uppercase(),
        "lower" => input.to_lowercase(),
        "title" => to_title_case(input),
        "camel" => to_camel_case(input),
        "snake" => to_snake_case(input),
        "sentence" => to_sentence_case(input),
        "alternating" => input.chars().enumerate().map(|(i, c)| if i % 2 == 0 { c.to_lowercase().collect::<String>() } else { c.to_uppercase().collect::<String>() }).collect::<String>(),
        "inverse" => input.chars().map(|c| {
            let up: String = c.to_uppercase().collect();
            if up == c.to_string() { c.to_lowercase().collect() } else { up }
        }).collect(),
        "cn2en" => input
            .replace("，", ",").replace("。", ".").replace("！", "!").replace("？", "?")
            .replace("；", ";").replace("：", ":").replace("（", "(").replace("）", ")")
            .replace("【", "[").replace("】", "]").replace("“", "\"").replace("”", "\"")
            .replace("‘", "'").replace("’", "'").replace("《", "<").replace("》", ">")
            .replace("……", "...").replace("—", "-").replace("、", ","),
        "en2cn" => input
            .replace(',', "，").replace('.', "。").replace('!', "！").replace('?', "？")
            .replace(';', "；").replace(':', "：").replace('(', "（").replace(')', "）")
            .replace('[', "【").replace(']', "】").replace('"', "“").replace('\'', "‘"),
        "dedup" => {
            let mut seen = std::collections::HashSet::new();
            input.lines().filter(|l| seen.insert(l.to_string())).collect::<Vec<_>>().join("\n")
        }
        "sort" => {
            let mut v: Vec<&str> = input.lines().collect();
            v.sort();
            v.join("\n")
        }
        "reverse_lines" => {
            let mut v: Vec<&str> = input.lines().collect();
            v.reverse();
            v.join("\n")
        }
        "shuffle" => {
            let mut v: Vec<String> = input.lines().map(|s| s.to_string()).collect();
            let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
            for b in uuid::Uuid::new_v4().as_bytes() { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(*b as u64 + 1); }
            for i in (1..v.len()).rev() {
                seed = rand_next(&mut seed);
                let j = (seed as usize) % (i + 1);
                v.swap(i, j);
            }
            v.join("\n")
        }
        "sort_desc" => {
            let mut v: Vec<&str> = input.lines().collect();
            v.sort();
            v.reverse();
            v.join("\n")
        }
        "sort_length" => {
            let mut v: Vec<&str> = input.lines().collect();
            v.sort_by_key(|l| l.chars().count());
            v.join("\n")
        }
        "trim" => input.lines().map(|l| l.trim()).collect::<Vec<_>>().join("\n"),
        "remove_empty" => input.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n"),
        "add_line_numbers" => input.lines().enumerate().map(|(i, l)| format!("{:4}  {}", i + 1, l)).collect::<Vec<_>>().join("\n"),
        "remove_line_numbers" => {
            let re = Regex::new(r"^\s*\d+\s+").unwrap();
            input.lines().map(|l| re.replace(l, "").to_string()).collect::<Vec<_>>().join("\n")
        }
        "reverse" => input.chars().rev().collect(),
        "merge_lines" => input.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "),
        "split_comma" => Regex::new(r",\s*").unwrap().split(input).map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n"),
        "unique_words" => {
            let mut seen = std::collections::HashSet::new();
            input.split_whitespace().filter(|w| seen.insert(w.to_string())).collect::<Vec<_>>().join(" ")
        }
        "stats" => text_stats(input),
        _ => input.to_string(),
    };
    Ok(out)
}

// ==================== 随机密码 ====================

fn rand_next(state: &mut u64) -> u64 {
    let mut x = *state;
    if x == 0 { x = 0x9e3779b97f4a7c15; }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

pub fn random_tool(input: &str, opt: &str, exclude_similar: bool, no_repeat: bool) -> Result<String, String> {
    let raw = opt.trim();
    let parts: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(',').collect() };
    let length = parts.get(0).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(16).clamp(1, 4096);
    let count = parts.get(1).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(5).clamp(1, 500);
    let charsets = parts.get(2).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("ULD");
    let sep_raw = if parts.len() > 3 { parts[3..].join(",") } else { "\\n".to_string() };
    let sep = match sep_raw.as_str() {
        "\\n" | "" => "\n".to_string(),
        "\\t" => "\t".to_string(),
        other => other.to_string(),
    };
    let mut pool: Vec<char> = Vec::new();
    for flag in charsets.chars() {
        match flag.to_ascii_uppercase() {
            'U' => pool.extend('A'..='Z'),
            'L' => pool.extend('a'..='z'),
            'D' => pool.extend('0'..='9'),
            'S' => pool.extend("!@#$%^&*()-_=+[]{};:,.<>?/|~".chars()),
            _ => {}
        }
    }
    // 输入框作为自定义附加字符集（空白也算，按用户要求）
    pool.extend(input.chars());
    if exclude_similar {
        let bad = "0O1lI|`'\"";
        pool.retain(|c| !bad.contains(*c));
    }
    // 去重保持顺序
    let mut seen = std::collections::HashSet::new();
    pool.retain(|c| seen.insert(*c));
    if pool.is_empty() { return Err("字符池为空，请检查字符集选项".into()); }
    if no_repeat && length > pool.len() {
        return Err(format!("不重复模式下字符池只有 {} 个字符，无法生成 {} 位", pool.len(), length));
    }
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    seed ^= (pool.len() as u64) << 32 ^ (length as u64) << 16 ^ count as u64;
    let result: Vec<String> = (0..count).map(|_| {
        let mut chars = pool.clone();
        let mut out = String::new();
        if no_repeat {
            for i in (1..chars.len()).rev() {
                let j = (rand_next(&mut seed) as usize) % (i + 1);
                chars.swap(i, j);
            }
            out.extend(chars.into_iter().take(length));
        } else {
            for _ in 0..length {
                let j = (rand_next(&mut seed) as usize) % chars.len();
                out.push(chars[j]);
            }
        }
        out
    }).collect();
    Ok(result.join(&sep))
}

// ==================== 计算器 ====================

#[derive(Clone, Debug, PartialEq)]
enum CalcTok { Num(f64), Ident(String), Op(char), LParen, RParen, Comma, Bang }

fn calc_tokenize(input: &str) -> Result<Vec<CalcTok>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut toks = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() { i += 1; continue; }
        if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') { i += 1; }
            // scientific notation
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let save = i;
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') { i += 1; }
                if i < chars.len() && chars[i].is_ascii_digit() {
                    while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
                } else { i = save; }
            }
            let s: String = chars[start..i].iter().collect();
            let n = s.parse::<f64>().map_err(|_| format!("无效数字: {}", s))?;
            toks.push(CalcTok::Num(n));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') { i += 1; }
            toks.push(CalcTok::Ident(chars[start..i].iter().collect::<String>().to_lowercase()));
        } else if c.is_ascii_digit() {
            i += 1;
        } else if "+-*/^%".contains(c) {
            toks.push(CalcTok::Op(c)); i += 1;
        } else if c == '(' { toks.push(CalcTok::LParen); i += 1; }
        else if c == ')' { toks.push(CalcTok::RParen); i += 1; }
        else if c == ',' { toks.push(CalcTok::Comma); i += 1; }
        else if c == '!' { toks.push(CalcTok::Bang); i += 1; }
        else { return Err(format!("无法识别的字符: {}", c)); }
    }
    Ok(toks)
}

struct CalcParser { toks: Vec<CalcTok>, pos: usize }

impl CalcParser {
    fn peek(&self) -> Option<&CalcTok> { self.toks.get(self.pos) }
    fn next(&mut self) -> Option<CalcTok> { let t = self.toks.get(self.pos).cloned(); if t.is_some() { self.pos += 1; } t }
    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut left = self.parse_term()?;
        loop {
            match self.peek() {
                Some(CalcTok::Op('+')) => { self.pos += 1; left += self.parse_term()?; }
                Some(CalcTok::Op('-')) => { self.pos += 1; left -= self.parse_term()?; }
                _ => break,
            }
        }
        Ok(left)
    }
    fn parse_term(&mut self) -> Result<f64, String> {
        let mut left = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(CalcTok::Op('*')) => { self.pos += 1; left *= self.parse_unary()?; }
                Some(CalcTok::Op('/')) => { self.pos += 1; let r = self.parse_unary()?; left /= r; }
                Some(CalcTok::Op('%')) => {
                    // 兼顾两种用法：50% → 0.5（百分号后没有操作数）；10%3 → 取模（后接操作数）
                    let next_is_operand = matches!(self.toks.get(self.pos + 1),
                        Some(CalcTok::Num(_)) | Some(CalcTok::Ident(_)) | Some(CalcTok::LParen));
                    self.pos += 1;
                    if next_is_operand {
                        let r = self.parse_unary()?;
                        left %= r;
                    } else {
                        left /= 100.0;
                    }
                }
                _ => break,
            }
        }
        Ok(left)
    }
    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(CalcTok::Op('-')) => { self.pos += 1; Ok(-self.parse_unary()?) }
            Some(CalcTok::Op('+')) => { self.pos += 1; self.parse_unary() }
            _ => self.parse_power(),
        }
    }
    fn parse_power(&mut self) -> Result<f64, String> {
        let base = self.parse_postfix()?;
        if let Some(CalcTok::Op('^')) = self.peek() {
            self.pos += 1;
            let exp = self.parse_unary()?;
            Ok(base.powf(exp))
        } else {
            Ok(base)
        }
    }
    fn parse_postfix(&mut self) -> Result<f64, String> {
        let mut v = self.parse_primary()?;
        while let Some(CalcTok::Bang) = self.peek() {
            self.pos += 1;
            if v < 0.0 || v.fract() != 0.0 || v > 170.0 || v.is_nan() {
                return Err("阶乘仅支持 0~170 的整数".into());
            }
            let mut acc = 1.0f64;
            let n = v as u64;
            for k in 2..=n { acc *= k as f64; }
            v = acc;
        }
        Ok(v)
    }
    fn parse_primary(&mut self) -> Result<f64, String> {
        match self.next() {
            Some(CalcTok::Num(n)) => Ok(n),
            Some(CalcTok::Ident(name)) => {
                if let Some(CalcTok::LParen) = self.peek() {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(&CalcTok::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            match self.peek() {
                                Some(CalcTok::Comma) => { self.pos += 1; }
                                _ => break,
                            }
                        }
                    }
                    match self.next() {
                        Some(CalcTok::RParen) => {}
                        _ => return Err(format!("函数 {} 缺少右括号", name)),
                    }
                    return call_calc_func(&name, &args);
                }
                match name.as_str() {
                    "pi" | "π" => Ok(std::f64::consts::PI),
                    "e" => Ok(std::f64::consts::E),
                    _ => Err(format!("未知标识符: {}", name)),
                }
            }
            Some(CalcTok::LParen) => {
                let v = self.parse_expr()?;
                match self.next() {
                    Some(CalcTok::RParen) => Ok(v),
                    _ => Err("缺少右括号)".into()),
                }
            }
            Some(other) => Err(format!("表达式语法错误: {:?}", other)),
            None => Err("表达式不完整".into()),
        }
    }
}

fn call_calc_func(name: &str, args: &[f64]) -> Result<f64, String> {
    let one = |n: &str| -> Result<f64, String> {
        if args.len() != 1 { return Err(format!("函数 {} 需要 1 个参数", n)); }
        Ok(args[0])
    };
    match name {
        "sin" => Ok(one(name)?.sin()),
        "cos" => Ok(one(name)?.cos()),
        "tan" => Ok(one(name)?.tan()),
        "asin" => Ok(one(name)?.asin()),
        "acos" => Ok(one(name)?.acos()),
        "atan" => Ok(one(name)?.atan()),
        "sinh" => Ok(one(name)?.sinh()),
        "cosh" => Ok(one(name)?.cosh()),
        "tanh" => Ok(one(name)?.tanh()),
        "sqrt" => Ok(one(name)?.sqrt()),
        "abs" => Ok(one(name)?.abs()),
        "exp" => Ok(one(name)?.exp()),
        "ln" => Ok(one(name)?.ln()),
        "log" | "log10" => Ok(one(name)?.log10()),
        "log2" => Ok(one(name)?.log2()),
        "floor" => Ok(one(name)?.floor()),
        "ceil" => Ok(one(name)?.ceil()),
        "round" => Ok(one(name)?.round()),
        "cbrt" => Ok(one(name)?.cbrt()),
        "fact" | "factorial" => {
            let v = one(name)?;
            if v < 0.0 || v.fract() != 0.0 || v > 170.0 { return Err("阶乘仅支持 0~170 的整数".into()); }
            let mut acc = 1.0f64;
            for k in 2..=(v as u64) { acc *= k as f64; }
            Ok(acc)
        }
        "pow" => {
            if args.len() != 2 { return Err("函数 pow 需要 2 个参数".into()); }
            Ok(args[0].powf(args[1]))
        }
        "square" => { let x = one(name)?; Ok(x * x) }
        "cube" => { let x = one(name)?; Ok(x * x * x) }
        "inv" => { let x = one(name)?; Ok(if x == 0.0 { f64::NAN } else { 1.0 / x }) }
        "pi" => {
            if !args.is_empty() { return Err("函数 pi 不需要参数".into()); }
            Ok(std::f64::consts::PI)
        }
        "e" => {
            if !args.is_empty() { return Err("函数 e 不需要参数".into()); }
            Ok(std::f64::consts::E)
        }
        "min" => {
            if args.is_empty() { return Err("函数 min 需要参数".into()); }
            Ok(args.iter().cloned().fold(f64::INFINITY, f64::min))
        }
        "max" => {
            if args.is_empty() { return Err("函数 max 需要参数".into()); }
            Ok(args.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
        }
        _ => Err(format!("未知函数: {}", name)),
    }
}

fn calc_format_result(x: f64) -> String {
    if x.is_nan() { return "Error".to_string(); }
    if x.is_infinite() { return if x > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() }; }
    if x == 0.0 { return "0".to_string(); }
    let abs = x.abs();
    if abs >= 1e15 || abs < 1e-10 {
        let s = format!("{:.8e}", x);
        if let Some(ei) = s.find('e') {
            let mant = s[..ei].trim_end_matches('0').trim_end_matches('.').to_string();
            let exp: i32 = s[ei + 1..].parse().unwrap_or(0);
            return format!("{}e{}{}", mant, if exp >= 0 { "+" } else { "-" }, exp.abs());
        }
        return s;
    }
    let mag = abs.log10().floor();
    let decimals = (11.0 - mag).max(0.0).min(20.0) as usize;
    let s = format!("{:.*}", decimals, x);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".to_string() } else { s }
}

pub fn calc_expr(input: &str) -> Result<String, String> {
    let t = input.trim();
    if t.is_empty() { return Err("请输入数学表达式".into()); }
    let toks = calc_tokenize(t)?;
    if toks.is_empty() { return Err("请输入数学表达式".into()); }
    let mut p = CalcParser { toks, pos: 0 };
    let v = p.parse_expr()?;
    if p.pos < p.toks.len() {
        return Err(format!("表达式末尾有多余内容: {:?}", p.toks[p.pos]));
    }
    Ok(calc_format_result(v))
}

// ==================== 房贷/提前还款计算器 ====================

fn fmt_currency(x: f64, decimals: usize) -> String {
    let neg = x < 0.0;
    let val = x.abs();
    let s = format!("{:.*}", decimals, val);
    let (int_part, frac) = s.split_once('.').map(|(a, b)| (a.to_string(), Some(b.to_string()))).unwrap_or((s, None));
    let mut grouped = String::new();
    let chars: Vec<char> = int_part.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 { grouped.push(','); }
        grouped.push(*c);
    }
    let mut out = format!("{}{}", if neg { "-" } else { "" }, grouped);
    if let Some(f) = frac { out.push('.'); out.push_str(&f); }
    out
}

fn loan_pmt(principal: f64, monthly_rate: f64, months: u32) -> f64 {
    if months == 0 { return 0.0; }
    if monthly_rate <= 0.0 { return principal / months as f64; }
    let r = monthly_rate;
    let p = (1.0 + r).powi(months as i32);
    principal * r * p / (p - 1.0)
}

struct LoanPlanItem { year: u32, amount: f64, strategy: String }

struct LoanParams {
    amount: f64, rate: f64, years: u32, method: String, paid_months: u32,
    plan: Vec<LoanPlanItem>,
}

fn parse_loan_params(input: &str) -> LoanParams {
    let t = input.trim();
    let mut p = LoanParams { amount: 1_000_000.0, rate: 4.2, years: 30, method: "equalPI".into(), paid_months: 12, plan: vec![] };
    let parsed: Option<Value> = if t.is_empty() { None } else {
        serde_json::from_str(t).ok().or_else(|| {
            // 支持 amount=1000000;rate=4.2;... 形式
            let mut map = serde_json::Map::new();
            for part in t.split(|c| c == ';' || c == '\n') {
                if let Some((k, v)) = part.split_once('=') {
                    let val = serde_json::from_str(v.trim()).unwrap_or_else(|_| Value::String(v.trim().to_string()));
                    map.insert(k.trim().to_string(), val);
                }
            }
            if map.is_empty() { None } else { Some(Value::Object(map)) }
        })
    };
    if let Some(v) = parsed {
        if let Some(x) = v.get("amount").and_then(|x| x.as_f64()) { p.amount = x; }
        if let Some(x) = v.get("rate").and_then(|x| x.as_f64()) { p.rate = x; }
        if let Some(x) = v.get("years").and_then(|x| x.as_f64()) { p.years = x.max(1.0).min(50.0) as u32; }
        if let Some(x) = v.get("method").and_then(|x| x.as_str()) { p.method = x.to_string(); }
        if let Some(x) = v.get("paidMonths").or(v.get("paid_months")).and_then(|x| x.as_f64()) {
            let total = p.years * 12;
            p.paid_months = (x.max(0.0) as u32).min(total);
        }
        if let Some(arr) = v.get("plan").and_then(|x| x.as_array()) {
            for item in arr {
                if let Some(y) = item.get("year").and_then(|x| x.as_f64()) {
                    let amount = item.get("amount").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let strategy = item.get("strategy").and_then(|x| x.as_str()).unwrap_or("shorten").to_string();
                    if y >= 1.0 && amount > 0.0 {
                        p.plan.push(LoanPlanItem { year: y as u32, amount, strategy });
                    }
                }
            }
        }
    }
    p.plan.sort_by_key(|x| x.year);
    p
}

struct LoanYearRow { year: u32, payment: f64, principal: f64, interest: f64, prepay: f64, strategy: String, balance: f64, saved_interest: f64 }

struct LoanSim {
    rows: Vec<LoanYearRow>,
    total_months: u32,
    remaining_interest: f64,
    remaining_principal: f64,
    total_prepay: f64,
    current_payment: f64,
    current_principal: f64,
    finished_month: u32,
    remaining_balance: f64,
}

fn simulate_loan(p: &LoanParams, prepay: bool) -> LoanSim {
    let total = (p.years * 12) as usize;
    let r = p.rate / 100.0 / 12.0;
    let paid = p.paid_months as usize;
    if paid >= total {
        return LoanSim { rows: vec![], total_months: 0, remaining_interest: 0.0, remaining_principal: 0.0, total_prepay: 0.0, current_payment: 0.0, current_principal: 0.0, finished_month: 0, remaining_balance: 0.0 };
    }
    let equal_p = p.method == "equalP";
    // 先模拟已还期数，得到剩余本金
    let mut balance = p.amount;
    let base_pmt = if equal_p { 0.0 } else { loan_pmt(p.amount, r, total as u32) };
    let base_principal = if equal_p { p.amount / total as f64 } else { 0.0 };
    for _ in 0..paid {
        let interest = balance * r;
        let principal = if equal_p { base_principal.min(balance) } else { (base_pmt - interest).min(balance) };
        balance -= principal;
    }
    let remaining_balance_at_start = balance;
    let mut monthly_payment = if equal_p { base_principal + balance * r } else { base_pmt };
    let mut principal_fixed = if equal_p { base_principal } else { 0.0 };
    let mut rows: Vec<LoanYearRow> = Vec::new();
    let mut year_acc = (0u32, 0.0, 0.0, 0.0, 0.0, String::new());
    let mut year_last_balance = balance;
    let mut total_interest = 0.0;
    let mut total_prepay = 0.0;
    let mut finished_month = 0u32;
    let mut total_payment_sum = 0.0;
    let mut spent_plan_years: HashMap<u32, bool> = HashMap::new();
    for m_idx in 0..(total - paid) {
        let month_no = paid + m_idx + 1; // 期数（1-based，绝对）
        let month_no_u = month_no as u32;
        if balance <= 0.00001 { break; }
        // 相对剩余年份（与原版 buildYearRows 的 ceil(row.m / 12) 一致，从当前起算第 1 年）
        let year_idx = (m_idx / 12 + 1) as u32;
        if year_acc.0 != year_idx {
            if year_acc.0 > 0 {
                rows.push(LoanYearRow { year: year_acc.0, payment: year_acc.1, principal: year_acc.2, interest: year_acc.3, prepay: year_acc.4, strategy: year_acc.5.clone(), balance: year_last_balance, saved_interest: 0.0 });
            }
            year_acc = (year_idx, 0.0, 0.0, 0.0, 0.0, String::new());
        }
        let interest = balance * r;
        let principal;
        if equal_p {
            principal = principal_fixed.min(balance);
            monthly_payment = principal + interest;
        } else {
            // 保持当前月供不变（缩短年限）；若选择了减少月供，monthly_payment 已被重算
            principal = (monthly_payment - interest).min(balance);
        }
        balance -= principal;
        total_interest += interest;
        total_payment_sum += principal + interest;
        let mut prepay_this = 0.0;
        let mut strat_this = String::new();
        // 年末提前还款（相对当前的第 year 年；原版在 relMonth % 12 == 0 时执行）
        for item in &p.plan {
            if !prepay { break; }
            let target_month = paid as u32 + item.year * 12;
            if month_no_u == target_month.min(total as u32) && !spent_plan_years.get(&item.year).unwrap_or(&false) {
                let amt = item.amount.min(balance);
                if amt > 0.0 {
                    prepay_this += amt;
                    total_prepay += amt;
                    balance -= amt;
                    strat_this = if item.strategy == "reduce" { "减少月供".into() } else { "缩短年限".into() };
                    if item.strategy == "reduce" {
                        let remain_months = (total as u32).saturating_sub(month_no_u);
                        if remain_months > 0 && !equal_p {
                            monthly_payment = loan_pmt(balance, r, remain_months);
                        } else if equal_p {
                            if remain_months > 0 { principal_fixed = balance / remain_months as f64; }
                        }
                    }
                    // 等额本金「缩短年限」：保持每月还本额不变（原版 curPrincipal 不变），自然提前结清
                }
                spent_plan_years.insert(item.year, true);
                break;
            }
        }
        year_acc.1 += principal + interest + prepay_this;
        year_acc.2 += principal;
        year_acc.3 += interest;
        year_acc.4 += prepay_this;
        if !strat_this.is_empty() { year_acc.5 = strat_this; }
        year_last_balance = balance;
        if balance <= 0.00001 {
            finished_month = month_no_u;
            break;
        }
    }
    if year_acc.0 > 0 {
        rows.push(LoanYearRow { year: year_acc.0, payment: year_acc.1, principal: year_acc.2, interest: year_acc.3, prepay: year_acc.4, strategy: year_acc.5.clone(), balance: year_last_balance, saved_interest: 0.0 });
    }
    let remaining_principal = remaining_balance_at_start;
    LoanSim {
        rows,
        total_months: if finished_month > 0 { finished_month } else { total as u32 },
        remaining_interest: total_interest,
        remaining_principal,
        total_prepay,
        current_payment: if equal_p { principal_fixed + remaining_principal * r } else { monthly_payment },
        current_principal: principal_fixed,
        finished_month,
        remaining_balance: balance,
    }
}

pub fn loan_calc_tool(input: &str) -> Result<String, String> {
    let p = parse_loan_params(input);
    if p.amount <= 0.0 { return Err("贷款金额必须大于 0".into()); }
    if p.rate < 0.0 { return Err("年利率不能为负".into()); }
    let total = p.years * 12;
    if total == 0 { return Err("贷款年限必须大于 0".into()); }
    let r = p.rate / 100.0 / 12.0;
    let equal_p = p.method == "equalP";
    let paid = p.paid_months.min(total);
    // 当前月供（第 paid+1 期开始时）
    let paid_balance = {
        let mut bal = p.amount;
        let pmt = loan_pmt(p.amount, r, total);
        let prin = p.amount / total as f64;
        for _ in 0..paid {
            let interest = bal * r;
            let pp = if equal_p { prin.min(bal) } else { (pmt - interest).min(bal) };
            bal -= pp;
        }
        bal
    };
    let remain_total_months = total - paid;
    let baseline_current_payment = if equal_p { p.amount / total as f64 + paid_balance * r } else { loan_pmt(p.amount, r, total) };
    let base_sim = simulate_loan(&LoanParams { amount: p.amount, rate: p.rate, years: p.years, method: p.method.clone(), paid_months: paid, plan: vec![] }, false);
    let plan_sim = simulate_loan(&p, !p.plan.is_empty());
    let no_prepay_interest = base_sim.remaining_interest;
    let plan_interest = if p.plan.is_empty() { no_prepay_interest } else { plan_sim.remaining_interest };
    let saved_interest = (no_prepay_interest - plan_interest).max(0.0);
    let months_after = if p.plan.is_empty() { remain_total_months } else if plan_sim.finished_month > 0 { plan_sim.finished_month - paid } else { remain_total_months };
    let method_name = if equal_p { "等额本金" } else { "等额本息" };
    let mut out = String::new();
    out.push_str(&format!("贷款金额：¥{}\n", fmt_currency(p.amount, 0)));
    out.push_str(&format!("年利率：{:.2}%  ·  贷款年限：{} 年（{} 个月）\n", p.rate, p.years, total));
    out.push_str(&format!("还款方式：{}  ·  已还期数：{} 个月\n", method_name, paid));
    if paid >= total {
        out.push_str("贷款已结清。\n");
        return Ok(out);
    }
    out.push_str(&format!("当前月供：¥{}\n", fmt_currency(baseline_current_payment, 2)));
    out.push_str(&format!("剩余本金：¥{}\n", fmt_currency(paid_balance, 2)));
    out.push_str(&format!("不提前还款：剩余总利息 ¥{}，剩余总额 ¥{}\n",
        fmt_currency(no_prepay_interest, 2),
        fmt_currency(paid_balance + no_prepay_interest, 2)));
    if !p.plan.is_empty() {
        out.push_str(&format!("提前还款计划：{} 次，计划提前还款合计 ¥{}\n",
            p.plan.len(), fmt_currency(plan_sim.total_prepay, 0)));
        out.push_str(&format!("按计划剩余总利息：¥{}，预计省息：¥{}\n",
            fmt_currency(plan_interest, 2), fmt_currency(saved_interest, 2)));
        out.push_str(&format!("按计划剩余还款总额：¥{}\n",
            fmt_currency(paid_balance + plan_interest, 2)));
        let now = chrono::Local::now();
        let finish_total_months = if plan_sim.finished_month > 0 { plan_sim.finished_month } else { total };
        let extra = finish_total_months.saturating_sub(paid);
        let (y, m) = {
            let total_m = (now.year() as i32) * 12 + (now.month() as i32 - 1) + extra as i32;
            let y = total_m / 12;
            let m = total_m % 12 + 1;
            (y, m)
        };
        out.push_str(&format!("预计还需 {} 个月（约 {:.1} 年），结清时间约 {} 年 {} 月\n",
            extra, extra as f64 / 12.0, y, m));
    }
    let sim = if p.plan.is_empty() { &base_sim } else { &plan_sim };
    out.push_str("\n逐年明细：\n");
    out.push_str("年份 | 还款额 | 还本 | 利息 | 提前还款 | 策略 | 年末余额\n");
    for row in &sim.rows {
        out.push_str(&format!("第{}年 | ¥{} | ¥{} | ¥{} | ¥{} | {} | ¥{}\n",
            row.year,
            fmt_currency(row.payment, 2),
            fmt_currency(row.principal, 2),
            fmt_currency(row.interest, 2),
            fmt_currency(row.prepay, 2),
            if row.strategy.is_empty() { "—" } else { &row.strategy },
            fmt_currency(row.balance, 2)));
    }
    Ok(out.trim_end().to_string())
}


// ==================== 二维码 / 条形码 ====================

const CODE128_BARS: [&str; 107] = [
    "11011001100", "11001101100", "11001100110", "10010011000", "10010001100", "10001001100", "10011001000", "10011000100",
    "10001100100", "11001001000", "11001000100", "11000100100", "10110011100", "10011011100", "10011001110", "10111001100",
    "10011101100", "10011100110", "11001110010", "11001011100", "11001001110", "11011100100", "11001110100", "11101101110",
    "11101001100", "11100101100", "11100100110", "11101100100", "11100110100", "11100110010", "11011011000", "11011000110",
    "11000110110", "10100011000", "10001011000", "10001000110", "10110001000", "10001101000", "10001100010", "11010001000",
    "11000101000", "11000100010", "10110111000", "10110001110", "10001101110", "10111011000", "10111000110", "10001110110",
    "11101110110", "11010001110", "11000101110", "11011101000", "11011100010", "11011101110", "11101011000", "11101000110",
    "11100010110", "11101101000", "11101100010", "11100011010", "11101111010", "11001000010", "11110001010", "10100110000",
    "10100001100", "10010110000", "10010000110", "10000101100", "10000100110", "10110010000", "10110000100", "10011010000",
    "10011000010", "10000110100", "10000110010", "11000010010", "11001010000", "11110111010", "11000010100", "10001111010",
    "10100111100", "10010111100", "10010011110", "10111100100", "10011110100", "10011110010", "11110100100", "11110010100",
    "11110010010", "11011011110", "11011110110", "11110110110", "10101111000", "10100011110", "10001011110", "10111101000",
    "10111100010", "11110101000", "11110100010", "10111011110", "10111101110", "11101011110", "11110101110", "11010000100",
    "11010010000", "11010011100", "1100011101011",
];
const CODE39_CHARS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%*";
const CODE39_PATTERNS: [(&str, &str); 44] = [
    ("0", "101000111011101"),
    ("1", "111010001010111"),
    ("2", "101110001010111"),
    ("3", "111011100010101"),
    ("4", "101000111010111"),
    ("5", "111010001110101"),
    ("6", "101110001110101"),
    ("7", "101000101110111"),
    ("8", "111010001011101"),
    ("9", "101110001011101"),
    ("A", "111010100010111"),
    ("B", "101110100010111"),
    ("C", "111011101000101"),
    ("D", "101011100010111"),
    ("E", "111010111000101"),
    ("F", "101110111000101"),
    ("G", "101010001110111"),
    ("H", "111010100011101"),
    ("I", "101110100011101"),
    ("J", "101011100011101"),
    ("K", "111010101000111"),
    ("L", "101110101000111"),
    ("M", "111011101010001"),
    ("N", "101011101000111"),
    ("O", "111010111010001"),
    ("P", "101110111010001"),
    ("Q", "101010111000111"),
    ("R", "111010101110001"),
    ("S", "101110101110001"),
    ("T", "101011101110001"),
    ("U", "111000101010111"),
    ("V", "100011101010111"),
    ("W", "111000111010101"),
    ("X", "100010111010111"),
    ("Y", "111000101110101"),
    ("Z", "100011101110101"),
    ("-", "100010101110111"),
    (".", "111000101011101"),
    (" ", "100011101011101"),
    ("$", "100010001000101"),
    ("/", "100010001010001"),
    ("+", "100010100010001"),
    ("%", "101000100010001"),
    ("*", "1000101110111010"),
];

#[derive(Clone, Debug, PartialEq)]
pub enum GraphicKind { Qr, Barcode }

#[derive(Clone, Debug)]
pub struct MatrixGraphic {
    pub kind: GraphicKind,
    pub modules: Vec<Vec<bool>>,
    pub bits: String,
    pub label: String,
    pub suggested_name: String,
    pub preferred_size: u32,
}

const EAN_L: [&str; 10] = ["0001101","0011001","0010011","0111101","0100011","0110001","0101111","0111011","0110111","0001011"];
const EAN_G: [&str; 10] = ["0100111","0110011","0011011","0100001","0011101","0111001","0000101","0010001","0001001","0010111"];
const EAN_R: [&str; 10] = ["1110010","1100110","1101100","1000010","1011100","1001110","1010000","1000100","1001000","1110100"];
const EAN13_STRUCTURE: [&str; 10] = ["LLLLLL","LLGLGG","LLGGLG","LLGGGL","LGLLGG","LGGLLG","LGGGLL","LGLGLG","LGLGGL","LGGLGL"];
const ITF_BINARIES: [&str; 10] = ["00110","10001","01001","11000","00101","10100","01100","00011","10010","01010"];

fn ean13_checksum(first12: &str) -> u8 {
    let sum: u32 = first12.chars().enumerate().map(|(i, c)| {
        let d = c.to_digit(10).unwrap_or(0);
        if i % 2 == 1 { d * 3 } else { d }
    }).sum();
    ((10 - (sum % 10)) % 10) as u8
}

fn ean_encode_digits(digits: &str, structure: &str) -> Result<String, String> {
    let mut out = String::new();
    for (c, s) in digits.chars().zip(structure.chars()) {
        let d = c.to_digit(10).ok_or_else(|| "条形码只能包含数字".to_string())? as usize;
        let pat = match s {
            'L' => EAN_L[d],
            'G' => EAN_G[d],
            'R' => EAN_R[d],
            _ => return Err("无效 EAN 编码结构".into()),
        };
        out.push_str(pat);
    }
    Ok(out)
}

fn encode_barcode_data(format: &str, raw: &str) -> Result<(String, String), String> {
    let mut fmt = format.trim().to_ascii_uppercase();
    if fmt.is_empty() { fmt = "CODE128".into(); }
    match fmt.as_str() {
        "CODE128" | "CODE128B" | "CODE128AUTO" => {
            let data = raw;
            if data.is_empty() { return Err("请输入条形码内容".into()); }
            if !data.chars().all(|c| (' '..='~').contains(&c)) {
                return Err("CODE128 仅支持 ASCII 可见字符（0x20-0x7E）".into());
            }
            let start = 104u8; // Start B
            let mut bits = String::from(CODE128_BARS[start as usize]);
            let mut values = Vec::new();
            for c in data.chars() { values.push((c as u8).wrapping_sub(32)); }
            let mut checksum_sum: u32 = start as u32;
            for (i, v) in values.iter().enumerate() {
                bits.push_str(CODE128_BARS[*v as usize]);
                checksum_sum += (*v as u32) * (i as u32 + 1);
            }
            let checksum = (checksum_sum % 103) as usize;
            bits.push_str(CODE128_BARS[checksum]);
            bits.push_str(CODE128_BARS[106]); // Stop
            Ok((bits, data.to_string()))
        }
        "CODE39" => {
            let data = raw.to_ascii_uppercase();
            if data.is_empty() { return Err("请输入条形码内容".into()); }
            let chars = CODE39_CHARS;
            if !data.chars().all(|c| chars.contains(c)) {
                return Err("CODE39 仅支持 0-9、A-Z、- . 空格 $ / + %".into());
            }
            let pat = |ch: char| -> Result<&'static str, String> {
                let idx = chars.find(ch).ok_or_else(|| format!("CODE39 不支持的字符: {}", ch))?;
                Ok(CODE39_PATTERNS[idx].1)
            };
            let mut bits = String::from(pat('*')?);
            for ch in data.chars() {
                bits.push_str(pat(ch)?);
                bits.push('0');
            }
            bits.push_str(pat('*')?);
            Ok((bits, data))
        }
        "EAN13" => {
            let digits: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
            if !digits.chars().all(|c| c.is_ascii_digit()) || (digits.len() != 12 && digits.len() != 13) {
                return Err("EAN13 需要 12 或 13 位数字（缺校验位时自动补全）".into());
            }
            let mut data = digits;
            if data.len() == 12 {
                let cs = ean13_checksum(&data);
                data.push((b'0' + cs) as char);
            } else if data.as_bytes()[12] != b'0' + ean13_checksum(&data[..12]) {
                return Err("EAN13 校验位错误".into());
            }
            let first = data.as_bytes()[0] as char;
            let struct_idx = first.to_digit(10).unwrap_or(0) as usize;
            let left = ean_encode_digits(&data[1..7], EAN13_STRUCTURE[struct_idx])?;
            let right_full = format!("RRRRRR");
            let right = ean_encode_digits(&data[7..13], &right_full)?;
            Ok((format!("101{}01010{}101", left, right), data))
        }
        "EAN8" => {
            let digits: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
            if !digits.chars().all(|c| c.is_ascii_digit()) || (digits.len() != 7 && digits.len() != 8) {
                return Err("EAN8 需要 7 或 8 位数字（缺校验位时自动补全）".into());
            }
            let mut data = digits;
            let cs_for = |s: &str| -> u8 {
                let sum: u32 = s.chars().enumerate().map(|(i, c)| {
                    let d = c.to_digit(10).unwrap_or(0);
                    if i % 2 == 1 { d } else { d * 3 }
                }).sum();
                ((10 - (sum % 10)) % 10) as u8
            };
            let cs = cs_for(&data[..7]);
            if data.len() == 7 {
                data.push((b'0' + cs) as char);
            } else if data.as_bytes()[7] != b'0' + cs {
                return Err("EAN8 校验位错误".into());
            }
            let left = ean_encode_digits(&data[0..4], "LLLL")?;
            let right = ean_encode_digits(&data[4..8], "RRRR")?;
            Ok((format!("101{}01010{}101", left, right), data))
        }
        "UPC" | "UPC-A" | "UPCA" => {
            let digits: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
            if !digits.chars().all(|c| c.is_ascii_digit()) || (digits.len() != 11 && digits.len() != 12) {
                return Err("UPC-A 需要 11 或 12 位数字（缺校验位时自动补全）".into());
            }
            let mut body = digits;
            let ean = format!("0{}", &body[..body.len().min(11)]);
            let cs = ean13_checksum(&ean);
            if body.len() == 11 {
                body.push((b'0' + cs) as char);
            } else if body.as_bytes()[11] != b'0' + cs {
                return Err("UPC-A 校验位错误".into());
            }
            let left = ean_encode_digits(&body[0..6], "LLLLLL")?;
            let right = ean_encode_digits(&body[6..12], "RRRRRR")?;
            Ok((format!("101{}01010{}101", left, right), body))
        }
        "ITF" | "ITF14" | "ITF-14" => {
            let mut digits: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
            if !digits.chars().all(|c| c.is_ascii_digit()) { return Err("ITF 只能包含数字".into()); }
            if fmt.contains("14") {
                if digits.len() == 13 {
                    // GTIN-14 校验位：13 位数据从左起权重 3,1,3,1...
                    let sum: u32 = digits.chars().enumerate().map(|(i, c)| {
                        let d = c.to_digit(10).unwrap_or(0);
                        d * if i % 2 == 0 { 3 } else { 1 }
                    }).sum();
                    let cs = ((10 - (sum % 10)) % 10).to_string();
                    digits.push_str(&cs);
                }
                if digits.len() != 14 { return Err("ITF14 需要 13 或 14 位数字".into()); }
            }
            if digits.len() % 2 != 0 || digits.len() < 2 {
                return Err("ITF 需要偶数位数字".into());
            }
            let mut bits = String::from("1010");
            for pair in digits.as_bytes().chunks(2) {
                let d1 = (pair[0] - b'0') as usize;
                let d2 = (pair[1] - b'0') as usize;
                let first = ITF_BINARIES[d1 % 10];
                let second = ITF_BINARIES[d2 % 10];
                for idx in 0..5 {
                    bits.push_str(if first.as_bytes()[idx] == b'1' { "111" } else { "1" });
                    bits.push_str(if second.as_bytes()[idx] == b'1' { "000" } else { "0" });
                }
            }
            bits.push_str("11101");
            Ok((bits, digits))
        }
        "MSI" => {
            let digits: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return Err("MSI 只能包含数字".into());
            }
            let mut bits = String::from("110");
            for c in digits.chars() {
                let d = c.to_digit(10).unwrap_or(0);
                let bin = format!("{:04b}", d);
                for b in bin.chars() { bits.push_str(if b == '0' { "100" } else { "110" }); }
            }
            bits.push_str("1001");
            Ok((bits, digits))
        }
        "PHARMACODE" | "PHARMA" => {
            let n: i64 = raw.trim().parse().map_err(|_| "Pharmacode 需要整数 3~131070".to_string())?;
            if !(3..=131070).contains(&n) { return Err("Pharmacode 需要整数 3~131070".into()); }
            let mut z = n;
            let mut result = String::new();
            while z != 0 {
                if z % 2 == 0 {
                    result = format!("11100{}", result);
                    z = (z - 2) / 2;
                } else {
                    result = format!("100{}", result);
                    z = (z - 1) / 2;
                }
            }
            let result = result[..result.len().saturating_sub(2)].to_string();
            Ok((result, n.to_string()))
        }
        "CODABAR" => {
            let input = raw.to_ascii_uppercase();
            if input.is_empty() { return Err("请输入条形码内容".into()); }
            let allowed_mid = |c: char| c.is_ascii_digit() || "-$:./+".contains(c);
            let mut data = if input.chars().all(|c| allowed_mid(c)) {
                format!("A{}A", input)
            } else if input.chars().next().map(|c| "ABCD".contains(c)).unwrap_or(false)
                && input.chars().last().map(|c| "ABCD".contains(c)).unwrap_or(false) {
                input
            } else {
                return Err("Codabar 需要 A-D 开头结尾，中间仅支持 0-9 - $ : . / +".into());
            };
            if data.len() < 3 { return Err("Codabar 内容太短".into()); }
            let enc = |ch: char| -> Result<&'static str, String> {
                Ok(match ch {
                    '0' => "101010011", '1' => "101011001", '2' => "101001011", '3' => "110010101",
                    '4' => "101101001", '5' => "110101001", '6' => "100101011", '7' => "100101101",
                    '8' => "100110101", '9' => "110100101", '-' => "101001101", '$' => "101100101",
                    ':' => "1101011011", '/' => "1101101011", '.' => "1101101101", '+' => "1011011011",
                    'A' => "1011001001", 'B' => "1001001011", 'C' => "1010010011", 'D' => "1010011001",
                    _ => return Err(format!("Codabar 不支持的字符: {}", ch)),
                })
            };
            let mut bits = String::new();
            for (i, ch) in data.chars().enumerate() {
                if i > 0 { bits.push('0'); }
                bits.push_str(enc(ch)?);
            }
            data = data.trim_matches(|c| "ABCD".contains(c)).to_string();
            Ok((bits, data))
        }
        other => Err(format!("不支持的条形码格式: {}（支持 CODE128/CODE39/EAN13/EAN8/UPC/ITF14/MSI/Pharmacode/Codabar）", other)),
    }
}

fn qr_ecc(name: &str) -> qrcodegen::QrCodeEcc {
    match name.trim().to_ascii_uppercase().as_str() {
        "L" => qrcodegen::QrCodeEcc::Low,
        "Q" => qrcodegen::QrCodeEcc::Quartile,
        "H" => qrcodegen::QrCodeEcc::High,
        _ => qrcodegen::QrCodeEcc::Medium,
    }
}

pub fn generate_graphic(input: &str, opt: &str) -> Result<MatrixGraphic, String> {
    let raw = input.trim();
    if raw.is_empty() { return Err("请输入要生成的内容".into()); }
    let parts: Vec<&str> = opt.split(',').map(|s| s.trim()).collect();
    let kind = parts.get(0).map(|s| s.to_ascii_uppercase()).unwrap_or_else(|| "QR".into());
    if kind.is_empty() || kind == "QR" || kind == "QRCODE" || kind == "二维码" {
        let size = parts.get(1).and_then(|s| s.parse::<u32>().ok()).unwrap_or(256).clamp(64, 2048);
        let ecc_name = parts.get(2).map(|s| s.to_string()).unwrap_or_else(|| "M".to_string());
        let qr = qrcodegen::QrCode::encode_text(raw, qr_ecc(&ecc_name))
            .map_err(|e| format!("二维码生成失败: {}", e))?;
        let n = qr.size() as usize;
        let margin = 4usize;
        let total = n + margin * 2;
        let mut modules = vec![vec![false; total]; total];
        for y in 0..n {
            for x in 0..n {
                modules[y + margin][x + margin] = qr.get_module(x as i32, y as i32);
            }
        }
        return Ok(MatrixGraphic {
            kind: GraphicKind::Qr,
            modules,
            bits: String::new(),
            label: format!("二维码已生成（{}×{} 模块，容错 {}，圆形/方形均支持）", n, n, ecc_name.to_ascii_uppercase()),
            suggested_name: "qrcode.png".into(),
            preferred_size: size,
        });
    }
    let barcode_format = parts.get(0).map(|s| s.to_string()).unwrap_or_else(|| "CODE128".into());
    let (bits_core, text) = encode_barcode_data(&barcode_format, raw)?;
    let quiet = "0000000000";
    let bits = format!("{}{}{}", quiet, bits_core, quiet);
    let bits_len = bits.len();
    Ok(MatrixGraphic {
        kind: GraphicKind::Barcode,
        modules: vec![],
        bits,
        label: format!("条形码 {}（{}，{} 模块）", barcode_format.to_ascii_uppercase(), text, bits_len),
        suggested_name: "barcode.png".into(),
        preferred_size: 512,
    })
}

pub fn save_graphic_png(g: &MatrixGraphic, path: &str) -> Result<String, String> {
    let p = path.trim().trim_matches('"');
    if p.is_empty() { return Err("请填写保存路径".into()); }
    match g.kind {
        GraphicKind::Qr => {
            let n = g.modules.len();
            if n == 0 { return Err("二维码数据为空".into()); }
            let size = g.preferred_size.max(n as u32).min(4096);
            let mut img = image::GrayImage::from_pixel(size, size, image::Luma([255u8]));
            for y in 0..size {
                for x in 0..size {
                    let my = (y as usize * n) / size as usize;
                    let mx = (x as usize * n) / size as usize;
                    if g.modules[my][mx] {
                        img.put_pixel(x, y, image::Luma([0u8]));
                    }
                }
            }
            img.save(p).map_err(|e| format!("保存 PNG 失败: {}", e))?;
            Ok(format!("已保存二维码 PNG: {}（{}×{}）", p, size, size))
        }
        GraphicKind::Barcode => {
            let modules = g.bits.len();
            if modules == 0 { return Err("条形码数据为空".into()); }
            let module_px = 2u32;
            let padding = 16u32;
            let bar_h = 96u32;
            let width = modules as u32 * module_px + padding * 2;
            let height = bar_h + padding * 2 + 16;
            let mut img = image::GrayImage::from_pixel(width, height, image::Luma([255u8]));
            for (i, b) in g.bits.chars().enumerate() {
                if b == '1' {
                    for y in padding..padding + bar_h {
                        for x in 0..module_px {
                            img.put_pixel(padding + i as u32 * module_px + x, y, image::Luma([0u8]));
                        }
                    }
                }
            }
            img.save(p).map_err(|e| format!("保存 PNG 失败: {}", e))?;
            Ok(format!("已保存条形码 PNG: {}（{}×{}）", p, width, height))
        }
    }
}

// ==================== 图像处理 ====================

pub fn image_process(input_path: &str, opt: &str) -> Result<String, String> {
    let src = input_path.trim().trim_matches('"');
    if src.is_empty() { return Err("请填写或选择要处理的图片路径".into()); }
    let path = PathBuf::from(src);
    if !path.is_file() { return Err(format!("图片文件不存在: {}", src)); }
    let parts: Vec<&str> = opt.split(',').map(|s| s.trim()).collect();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut format = "png".to_string();
    let mut quality = 80u8;
    if let Some(first) = parts.get(0).filter(|s| !s.is_empty()) {
        if let Some((w, h)) = first.split_once('x') {
            let parse_dim = |name: &str, t: &str| -> Result<u32, String> {
                let n = t.trim().parse::<u32>().map_err(|_| format!("尺寸{}须为正整数: {}", name, first))?;
                if n == 0 || n > 8192 { return Err(format!("尺寸{}须在 1~8192 之间: {}", name, first)); }
                Ok(n)
            };
            width = parse_dim("宽", w)?;
            height = parse_dim("高", h)?;
            if let Some(f) = parts.get(1).filter(|s| !s.is_empty()) {
                format = f.to_ascii_lowercase().trim_start_matches('.').to_string();
            }
            if let Some(qraw) = parts.get(2).filter(|s| !s.is_empty()) {
                let q = qraw.parse::<u8>().map_err(|_| format!("质量须为 1~100 的整数: {}", qraw))?;
                if q == 0 || q > 100 { return Err(format!("质量须在 1~100 之间: {}", qraw)); }
                quality = q;
            }
        } else if ["png", "jpg", "jpeg", "webp", "bmp", "gif"].contains(&first.to_ascii_lowercase().as_str()) {
            format = first.to_ascii_lowercase().trim_start_matches('.').to_string();
            if let Some(qraw) = parts.get(1).filter(|s| !s.is_empty()) {
                let q = qraw.parse::<u8>().map_err(|_| format!("质量须为 1~100 的整数: {}", qraw))?;
                if q == 0 || q > 100 { return Err(format!("质量须在 1~100 之间: {}", qraw)); }
                quality = q;
            }
        } else {
            return Err(format!("选项格式须为 宽x高,格式,质量 或 格式,质量（收到: {}）", opt));
        }
    }
    let ext = match format.as_str() {
        "jpg" | "jpeg" => "jpg",
        "png" => "png",
        "webp" => "webp",
        "bmp" => "bmp",
        "gif" => "gif",
        other => return Err(format!("不支持的输出格式: {}（支持 png/jpg/webp/bmp/gif）", other)),
    };
    let img = image::open(&path).map_err(|e| format!("读取图片失败: {}", e))?;
    let (ow, oh) = (img.width(), img.height());
    let mut out = img;
    if width > 0 && height > 0 {
        out = out.resize_exact(width, height, image::imageops::FilterType::Lanczos3);
    } else if width > 0 {
        let nh = ((width as f64) * (oh as f64) / (ow.max(1) as f64)).round().max(1.0) as u32;
        out = out.resize(width, nh, image::imageops::FilterType::Lanczos3);
    } else if height > 0 {
        let nw = ((height as f64) * (ow as f64) / (oh.max(1) as f64)).round().max(1.0) as u32;
        out = out.resize(nw, height, image::imageops::FilterType::Lanczos3);
    }
    let (nw, nh) = (out.width(), out.height());
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
    let out_path = path.with_file_name(format!("{}_lite.{}", stem, ext));
    match ext {
        "jpg" => {
            let file = std::fs::File::create(&out_path).map_err(|e| format!("创建输出文件失败: {}", e))?;
            let mut writer = std::io::BufWriter::new(file);
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, quality);
            enc.encode_image(&out.to_rgb8()).map_err(|e| format!("JPEG 编码失败: {}", e))?;
        }
        _ => {
            out.save(&out_path).map_err(|e| format!("保存图片失败（格式可能不被支持）: {}", e))?;
        }
    }
    let in_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let out_size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    Ok(format!(
        "原尺寸：{}×{}\n输出尺寸：{}×{}\n格式：{}（质量 {}）\n原大小：{} 字节\n输出大小：{} 字节\n输出路径：{}",
        ow, oh, nw, nh, ext.to_ascii_uppercase(), quality, in_size, out_size, out_path.display()
    ))
}

// ==================== 网络工具：IP 查询 / HTML→Markdown / WebSocket ====================

fn http_get(url: &str, timeout_secs: u64) -> Result<(u16, String), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()
        .map_err(|e| format!("初始化网络运行时失败: {}", e))?;
    let url_owned = url.to_string();
    rt.block_on(async move {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .build()
            .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))?;
        let resp = client.get(&url_owned)
            .header("User-Agent", "SuperTool-Lite/0.11")
            .send().await
            .map_err(|e| format!("网络请求失败: {}（{}）", e, url_owned))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| format!("读取响应失败: {}", e))?;
        Ok((status, text))
    })
}

pub fn ip_lookup_tool(input: &str) -> Result<String, String> {
    let q = input.trim();
    if !q.is_empty() && !q.chars().all(|c| c.is_ascii_alphanumeric() || ".:-_".contains(c)) {
        return Err("请输入合法的 IP 或域名".into());
    }
    let url = if q.is_empty() {
        "https://ip-api.com/json/?lang=zh-CN".to_string()
    } else {
        format!("https://ip-api.com/json/{}?lang=zh-CN", q)
    };
    let (status, body) = http_get(&url, 8)?;
    if status != 200 { return Err(format!("IP 查询接口返回 HTTP {}", status)); }
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("解析查询响应失败: {}", e))?;
    if v.get("status").and_then(|x| x.as_str()) != Some("success") {
        let msg = v.get("message").and_then(|x| x.as_str()).unwrap_or("查询失败");
        return Err(format!("IP 查询失败: {}", msg));
    }
    let get = |k: &str| v.get(k).map(|x| match x {
        Value::String(s) => s.clone(),
        Value::Null => "—".into(),
        other => other.to_string(),
    }).unwrap_or_else(|| "—".into());
    Ok(format!(
        "查询目标：{}\nIP：{}\n国家/地区：{}\n省份：{}\n城市：{}\n运营商：{}\n组织：{}\n时区：{}\n经纬度：{}, {}\n",
        if q.is_empty() { "本机公网 IP" } else { q },
        get("query"), get("country"), get("regionName"), get("city"),
        get("isp"), get("org"), get("timezone"), get("lat"), get("lon"),
    ))
}

fn strip_html_inline(s: &str) -> String {
    let s = Regex::new(r"(?is)<br\s*/?>").unwrap().replace_all(s, "\n").to_string();
    let s = Regex::new(r"(?is)<[^>]+>").unwrap().replace_all(&s, "").to_string();
    html_unescape_basic(&s).trim().to_string()
}

pub fn html_to_markdown_html(html: &str) -> String {
    let mut s = html.to_string();
    for pat in [r"(?is)<script\b.*?</script>", r"(?is)<style\b.*?</style>", r"(?s)<!--.*?-->"] {
        if let Ok(re) = Regex::new(pat) {
            s = re.replace_all(&s, "").to_string();
        }
    }
    // 代码块
    if let Ok(re) = Regex::new(r"(?is)<pre\b[^>]*>\s*<code\b[^>]*>(.*?)</code>\s*</pre>") {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            let code = html_unescape_basic(&caps[1]);
            format!("\n\n```\n{}\n```\n\n", code.trim_end())
        }).to_string();
    }
    if let Ok(re) = Regex::new(r"(?is)<pre\b[^>]*>(.*?)</pre>") {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            let code = strip_tags_keep_br(&caps[1]);
            format!("\n\n```\n{}\n```\n\n", html_unescape_basic(&code).trim_end())
        }).to_string();
    }
    // 标题
    for level in 1..=6usize {
        let pat = format!(r"(?is)<h{0}\b[^>]*>(.*?)</h{0}>", level);
        if let Ok(re) = Regex::new(&pat) {
            let hashes = "#".repeat(level);
            s = re.replace_all(&s, |caps: &regex::Captures| {
                format!("\n\n{} {}\n\n", hashes, strip_html_inline(&caps[1]).replace('\n', " "))
            }).to_string();
        }
    }
    // 图片
    if let Ok(re) = Regex::new(r"(?is)<img\b[^>]*>") {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            let tag = &caps[0];
            let src = Regex::new(r#"(?is)\bsrc\s*=\s*["']([^"']*)["']"#).unwrap()
                .captures(tag).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
            let alt = Regex::new(r#"(?is)\balt\s*=\s*["']([^"']*)["']"#).unwrap()
                .captures(tag).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
            if src.is_empty() { String::new() } else { format!("![{}]({})", alt, src) }
        }).to_string();
    }
    // 链接
    if let Ok(re) = Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']*)["'][^>]*>(.*?)</a>"#) {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            format!("[{}]({})", strip_html_inline(&caps[2]), caps[1].trim())
        }).to_string();
    }
    // 强调
    for (pat, mark) in [
        (r"(?is)<strong\b[^>]*>(.*?)</strong>", "**"),
        (r"(?is)<b\b[^>]*>(.*?)</b>", "**"),
        (r"(?is)<em\b[^>]*>(.*?)</em>", "*"),
        (r"(?is)<i\b[^>]*>(.*?)</i>", "*"),
    ] {
        if let Ok(re) = Regex::new(pat) {
            s = re.replace_all(&s, |caps: &regex::Captures| {
                format!("{}{}{}", mark, strip_html_inline(&caps[1]), mark)
            }).to_string();
        }
    }
    // 行内代码
    if let Ok(re) = Regex::new(r"(?is)<code\b[^>]*>(.*?)</code>") {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            format!("`{}`", html_unescape_basic(&caps[1]).trim())
        }).to_string();
    }
    // 引用
    if let Ok(re) = Regex::new(r"(?is)<blockquote\b[^>]*>(.*?)</blockquote>") {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            let inner = strip_html_inline(&caps[1]);
            let lines: Vec<String> = inner.lines().map(|l| format!("> {}", l.trim())).collect();
            format!("\n\n{}\n\n", lines.join("\n"))
        }).to_string();
    }
    // 列表项
    if let Ok(re) = Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>") {
        s = re.replace_all(&s, |caps: &regex::Captures| {
            format!("\n- {}\n", strip_html_inline(&caps[1]).replace('\n', " "))
        }).to_string();
    }
    // 分隔线 / 换行 / 块级
    for (pat, repl) in [
        (r"(?is)<hr\b[^>]*>", "\n\n---\n\n"),
        (r"(?is)<br\s*/?>", "\n"),
        (r"(?is)</p\s*>", "\n\n"),
        (r"(?is)<p\b[^>]*>", ""),
        (r"(?is)</div\s*>", "\n"),
        (r"(?is)<div\b[^>]*>", ""),
        (r"(?is)</tr\s*>", "\n"),
        (r"(?is)</td\s*>", " | "),
        (r"(?is)</th\s*>", " | "),
    ] {
        if let Ok(re) = Regex::new(pat) {
            s = re.replace_all(&s, repl).to_string();
        }
    }
    s = Regex::new(r"(?is)<[^>]+>").unwrap().replace_all(&s, "").to_string();
    s = html_unescape_basic(&s);
    // 规整空白与空行
    let mut lines: Vec<String> = Vec::new();
    for line in s.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            if lines.last().map(|x: &String| !x.is_empty()).unwrap_or(false) {
                lines.push(String::new());
            }
        } else {
            lines.push(l.to_string());
        }
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) { lines.pop(); }
    lines.join("\n").trim().to_string()
}

fn strip_tags_keep_br(s: &str) -> String {
    let s = Regex::new(r"(?is)<br\s*/?>").unwrap().replace_all(s, "\n").to_string();
    Regex::new(r"(?is)<[^>]+>").unwrap().replace_all(&s, "").to_string()
}

pub fn html_to_md_tool(input: &str) -> Result<String, String> {
    let t = input.trim();
    if t.is_empty() { return Err("请输入 HTML 或网页 URL".into()); }
    let html = if t.starts_with("http://") || t.starts_with("https://") {
        let (status, body) = http_get(t, 12)?;
        if status < 200 || status >= 400 { return Err(format!("抓取网页失败: HTTP {}", status)); }
        body
    } else {
        t.to_string()
    };
    let md = html_to_markdown_html(&html);
    if md.is_empty() { return Err("未能从 HTML 提取出正文".into()); }
    Ok(md)
}

fn ws_write_frame(stream: &mut std::net::TcpStream, opcode: u8, payload: &[u8]) -> Result<(), String> {
    let mut header = Vec::new();
    header.push(0x80 | (opcode & 0x0f));
    let mask: [u8; 4] = uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap_or([1, 2, 3, 4]);
    let len = payload.len();
    if len <= 125 {
        header.push(0x80 | len as u8);
    } else if len <= 65535 {
        header.push(0x80 | 126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(0x80 | 127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    header.extend_from_slice(&mask);
    let mut body = Vec::with_capacity(len);
    for (i, b) in payload.iter().enumerate() {
        body.push(b ^ mask[i % 4]);
    }
    stream.write_all(&header).map_err(|e| format!("发送帧失败: {}", e))?;
    stream.write_all(&body).map_err(|e| format!("发送帧失败: {}", e))?;
    stream.flush().ok();
    Ok(())
}

pub fn ws_tool(url: &str, message: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() { return Err("请输入 WebSocket 地址（ws://...）".into()); }
    if url.starts_with("wss://") {
        return Err("暂不支持 wss://（TLS WebSocket）；请使用 ws:// 或通过本地反向代理".into());
    }
    let rest = url.strip_prefix("ws://").ok_or_else(|| "WebSocket 地址必须以 ws:// 开头".to_string())?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{}", p)),
        None => (rest.to_string(), "/".to_string()),
    };
    if hostport.is_empty() { return Err("WebSocket 地址缺少主机".into()); }
    let addr_str = if hostport.contains(':') { hostport.clone() } else { format!("{}:80", hostport) };
    let mut addrs = addr_str.to_socket_addrs().map_err(|e| format!("解析地址失败: {}", e))?;
    let addr = addrs.next().ok_or_else(|| "无法解析 WebSocket 主机地址".to_string())?;
    let mut stream = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(5))
        .map_err(|e| format!("连接 {} 失败: {}", addr_str, e))?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).ok();
    stream.set_write_timeout(Some(std::time::Duration::from_secs(3))).ok();
    let key = base64::engine::general_purpose::STANDARD.encode(uuid::Uuid::new_v4().as_bytes());
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        path, hostport, key
    );
    stream.write_all(req.as_bytes()).map_err(|e| format!("握手发送失败: {}", e))?;
    stream.flush().ok();
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 1024];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).map_err(|e| format!("握手读取失败: {}", e))?;
        if n == 0 { return Err("服务器在握手阶段关闭连接".into()); }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 16384 { return Err("握手响应过大".into()); }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let status_line = head.lines().next().unwrap_or("");
    if !status_line.contains(" 101") {
        return Err(format!("WebSocket 握手失败: {}", status_line));
    }
    let mut logs = vec![format!("已连接 {}", url), format!("握手响应: {}", status_line)];
    if !message.is_empty() {
        ws_write_frame(&mut stream, 1, message.as_bytes())?;
        logs.push(format!("已发送: {}", message));
    }
    // 读取一帧（若服务端有欢迎消息/回显）；无消息或超时按情况返回
    let mut pending = buf[header_end..].to_vec();
    let mut received: Vec<String> = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        // 尝试从 pending 解析完整帧
        if pending.len() >= 2 {
            let b0 = pending[0];
            let b1 = pending[1];
            let opcode = b0 & 0x0f;
            let masked = (b1 & 0x80) != 0;
            let mut len = (b1 & 0x7f) as usize;
            let mut off = 2usize;
            if len == 126 {
                if pending.len() < 4 { /* need more */ }
                else { len = u16::from_be_bytes([pending[2], pending[3]]) as usize; off = 4; }
            } else if len == 127 {
                if pending.len() >= 10 {
                    let mut arr = [0u8; 8];
                    arr.copy_from_slice(&pending[2..10]);
                    len = u64::from_be_bytes(arr) as usize;
                    off = 10;
                }
            }
            if len <= 16 * 1024 * 1024 {
                let mask_len = if masked { 4 } else { 0 };
                if pending.len() >= off + mask_len + len && !(len == 126 && off == 2) && !(len == 127 && off == 2) {
                    let mask = if masked { Some(&pending[off..off + 4]) } else { None };
                    let data_start = off + mask_len;
                    let payload = &pending[data_start..data_start + len];
                    let decoded: Vec<u8> = payload.iter().enumerate().map(|(i, b)| {
                        match mask { Some(m) => b ^ m[i % 4], None => *b }
                    }).collect();
                    pending.drain(..data_start + len);
                    match opcode {
                        1 => {
                            let text = String::from_utf8_lossy(&decoded).to_string();
                            logs.push(format!("收到消息: {}", text));
                            received.push(text);
                        }
                        8 => { logs.push("收到关闭帧".into()); break; }
                        9 => {
                            ws_write_frame(&mut stream, 10, &decoded).ok();
                        }
                        10 => { /* pong */ }
                        other => { logs.push(format!("收到 opcode {} 帧（{} 字节）", other, decoded.len())); }
                    }
                    if !received.is_empty() { break; }
                    continue;
                }
            }
        }
        if std::time::Instant::now() >= deadline { break; }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        stream.set_read_timeout(Some(remaining.max(std::time::Duration::from_millis(200)))).ok();
        match stream.read(&mut tmp) {
            Ok(0) => { logs.push("服务器关闭连接".into()); break; }
            Ok(n) => { pending.extend_from_slice(&tmp[..n]); }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => { break; }
            Err(e) => { logs.push(format!("读取失败: {}", e)); break; }
        }
    }
    if received.is_empty() && !message.is_empty() {
        logs.push("等待响应超时（3 秒），未收到服务端消息".into());
    } else if received.is_empty() {
        logs.push("连接建立成功（未收到消息）".into());
    }
    Ok(logs.join("\n"))
}

// ==================== DES / TripleDES ====================

const DES_IP: [u8; 64] = [
    58,50,42,34,26,18,10,2, 60,52,44,36,28,20,12,4,
    62,54,46,38,30,22,14,6, 64,56,48,40,32,24,16,8,
    57,49,41,33,25,17,9,1, 59,51,43,35,27,19,11,3,
    61,53,45,37,29,21,13,5, 63,55,47,39,31,23,15,7,
];
const DES_FP: [u8; 64] = [
    40,8,48,16,56,24,64,32, 39,7,47,15,55,23,63,31,
    38,6,46,14,54,22,62,30, 37,5,45,13,53,21,61,29,
    36,4,44,12,52,20,60,28, 35,3,43,11,51,19,59,27,
    34,2,42,10,50,18,58,26, 33,1,41,9,49,17,57,25,
];
const DES_E: [u8; 48] = [
    32,1,2,3,4,5, 4,5,6,7,8,9, 8,9,10,11,12,13, 12,13,14,15,16,17,
    16,17,18,19,20,21, 20,21,22,23,24,25, 24,25,26,27,28,29, 28,29,30,31,32,1,
];
const DES_P: [u8; 32] = [
    16,7,20,21,29,12,28,17, 1,15,23,26,5,18,31,10,
    2,8,24,14,32,27,3,9, 19,13,30,6,22,11,4,25,
];
const DES_PC1: [u8; 56] = [
    57,49,41,33,25,17,9, 1,58,50,42,34,26,18, 10,2,59,51,43,35,27, 19,11,3,60,52,44,36,
    63,55,47,39,31,23,15, 7,62,54,46,38,30,22, 14,6,61,53,45,37,29, 21,13,5,28,20,12,4,
];
const DES_PC2: [u8; 48] = [
    14,17,11,24,1,5, 3,28,15,6,21,10, 23,19,12,4,26,8, 16,7,27,20,13,2,
    41,52,31,37,47,55, 30,40,51,45,33,48, 44,49,39,56,34,53, 46,42,50,36,29,32,
];
const DES_SHIFTS: [u32; 16] = [1,1,2,2,2,2,2,2,1,2,2,2,2,2,2,1];
const DES_S: [[u8; 64]; 8] = [
    [14,4,13,1,2,15,11,8,3,10,6,12,5,9,0,7, 0,15,7,4,14,2,13,1,10,6,12,11,9,5,3,8,
     4,1,14,8,13,6,2,11,15,12,9,7,3,10,5,0, 15,12,8,2,4,9,1,7,5,11,3,14,10,0,6,13],
    [15,1,8,14,6,11,3,4,9,7,2,13,12,0,5,10, 3,13,4,7,15,2,8,14,12,0,1,10,6,9,11,5,
     0,14,7,11,10,4,13,1,5,8,12,6,9,3,2,15, 13,8,10,1,3,15,4,2,11,6,7,12,0,5,14,9],
    [10,0,9,14,6,3,15,5,1,13,12,7,11,4,2,8, 13,7,0,9,3,4,6,10,2,8,5,14,12,11,15,1,
     13,6,4,9,8,15,3,0,11,1,2,12,5,10,14,7, 1,10,13,0,6,9,8,7,4,15,14,3,11,5,2,12],
    [7,13,14,3,0,6,9,10,1,2,8,5,11,12,4,15, 13,8,11,5,6,15,0,3,4,7,2,12,1,10,14,9,
     10,6,9,0,12,11,7,13,15,1,3,14,5,2,8,4, 3,15,0,6,10,1,13,8,9,4,5,11,12,7,2,14],
    [2,12,4,1,7,10,11,6,8,5,3,15,13,0,14,9, 14,11,2,12,4,7,13,1,5,0,15,10,3,9,8,6,
     4,2,1,11,10,13,7,8,15,9,12,5,6,3,0,14, 11,8,12,7,1,14,2,13,6,15,0,9,10,4,5,3],
    [12,1,10,15,9,2,6,8,0,13,3,4,14,7,5,11, 10,15,4,2,7,12,9,5,6,1,13,14,0,11,3,8,
     9,14,15,5,2,8,12,3,7,0,4,10,1,13,11,6, 4,3,2,12,9,5,15,10,11,14,1,7,6,0,8,13],
    [4,11,2,14,15,0,8,13,3,12,9,7,5,10,6,1, 13,0,11,7,4,9,1,10,14,3,5,12,2,15,8,6,
     1,4,11,13,12,3,7,14,10,15,6,8,0,5,9,2, 6,11,13,8,1,4,10,7,9,5,0,15,14,2,3,12],
    [13,2,8,4,6,15,11,1,10,9,3,14,5,0,12,7, 1,15,13,8,10,3,7,4,12,5,6,11,0,14,9,2,
     7,11,4,1,9,12,14,2,0,6,10,13,15,3,5,8, 2,1,14,7,4,10,8,13,15,12,9,0,3,5,6,11],
];

fn permute_bits(v: u64, in_bits: u32, table: &[u8]) -> u64 {
    let mut out = 0u64;
    for &p in table {
        let bit = (v >> (in_bits - p as u32)) & 1;
        out = (out << 1) | bit;
    }
    out
}

fn des_subkeys(key: &[u8; 8]) -> [u64; 16] {
    let k = u64::from_be_bytes(*key);
    let k56 = permute_bits(k, 64, &DES_PC1);
    let mut c = ((k56 >> 28) & 0x0fff_ffff) as u32;
    let mut d = (k56 & 0x0fff_ffff) as u32;
    let mut subs = [0u64; 16];
    for i in 0..16 {
        let s = DES_SHIFTS[i];
        c = ((c << s) | (c >> (28 - s))) & 0x0fff_ffff;
        d = ((d << s) | (d >> (28 - s))) & 0x0fff_ffff;
        let joined = ((c as u64) << 28) | d as u64;
        subs[i] = permute_bits(joined, 56, &DES_PC2);
    }
    subs
}

fn des_block_with_subkeys(subs: &[u64; 16], block: [u8; 8], decrypt: bool) -> [u8; 8] {
    let v = u64::from_be_bytes(block);
    let ip = permute_bits(v, 64, &DES_IP);
    let mut l = (ip >> 32) as u32;
    let mut r = ip as u32;
    for round in 0..16 {
        let sub = if decrypt { subs[15 - round] } else { subs[round] };
        let e = permute_bits(r as u64, 32, &DES_E) ^ sub;
        let mut sout = 0u64;
        for i in 0..8 {
            let six = ((e >> (42 - (i as u32) * 6)) & 0x3f) as usize;
            let row = ((six & 0x20) >> 4) | (six & 1);
            let col = (six >> 1) & 0x0f;
            sout = (sout << 4) | (DES_S[i][row * 16 + col] as u64);
        }
        let f = permute_bits(sout, 32, &DES_P) as u32;
        let nr = l ^ f;
        l = r;
        r = nr;
    }
    let pre = ((r as u64) << 32) | l as u64;
    permute_bits(pre, 64, &DES_FP).to_be_bytes()
}

fn des_crypt_block(key: &[u8; 8], block: [u8; 8], decrypt: bool) -> [u8; 8] {
    des_block_with_subkeys(&des_subkeys(key), block, decrypt)
}

fn tdes_crypt_block(key: &[u8; 24], block: [u8; 8], decrypt: bool) -> [u8; 8] {
    let k1: [u8; 8] = key[0..8].try_into().unwrap();
    let k2: [u8; 8] = key[8..16].try_into().unwrap();
    let k3: [u8; 8] = key[16..24].try_into().unwrap();
    let s1 = des_subkeys(&k1);
    let s2 = des_subkeys(&k2);
    let s3 = des_subkeys(&k3);
    if !decrypt {
        let b = des_block_with_subkeys(&s1, block, false);
        let b = des_block_with_subkeys(&s2, b, true);
        des_block_with_subkeys(&s3, b, false)
    } else {
        let b = des_block_with_subkeys(&s3, block, true);
        let b = des_block_with_subkeys(&s2, b, false);
        des_block_with_subkeys(&s1, b, true)
    }
}

fn parse_cipher_input(s: &str, prefer_hex: bool) -> Result<Vec<u8>, String> {
    let t = s.trim();
    if let Some(r) = t.strip_prefix("hex:") { return parse_hex(r); }
    if let Some(r) = t.strip_prefix("base64:") {
        return base64::engine::general_purpose::STANDARD.decode(r.trim()).map_err(|e| format!("Base64 解码失败: {}", e));
    }
    let strip_ws: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if prefer_hex {
        parse_hex(&strip_ws).or_else(|_| {
            base64::engine::general_purpose::STANDARD.decode(&strip_ws).map_err(|e| format!("密文既不是合法 Hex 也不是 Base64: {}", e))
        })
    } else {
        base64::engine::general_purpose::STANDARD.decode(&strip_ws)
            .or_else(|_| parse_hex(&strip_ws))
            .map_err(|e| format!("密文不是合法 Base64/Hex: {}", e))
    }
}

pub fn encrypt_legacy_tool(input: &str, key_data: &str, algo: &str, decrypt: bool, hex_out: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入内容".into()); }
    let mut lines = key_data.lines();
    let key_line = lines.next().unwrap_or("").trim();
    let iv_line = lines.next().unwrap_or("").trim();
    if key_line.is_empty() { return Err("请填写密钥（DES 8 字节，3DES 24 字节，支持 hex:/base64:/utf8: 前缀）".into()); }
    let kb = parse_key_auto(key_line)?;
    let up = algo.to_uppercase();
    let is3 = up.starts_with("3DES") || up.starts_with("TRIPLEDES");
    let cbc = up.contains("CBC");
    let key_len = if is3 { 24 } else { 8 };
    if kb.len() != key_len {
        return Err(format!("{} 密钥须为 {} 字节（当前 {} 字节）", if is3 { "3DES" } else { "DES" }, key_len, kb.len()));
    }
    let iv: [u8; 8] = if cbc {
        if iv_line.is_empty() { return Err("CBC 模式需要第二行填写 8 字节 IV".into()); }
        let b = parse_key_auto(iv_line)?;
        b.as_slice().try_into().map_err(|_| format!("IV 须为 8 字节（当前 {} 字节）", b.len()))?
    } else { [0u8; 8] };
    let crypt = |block: [u8; 8], dec: bool| -> [u8; 8] {
        if is3 {
            let mut k = [0u8; 24]; k.copy_from_slice(&kb);
            tdes_crypt_block(&k, block, dec)
        } else {
            let mut k = [0u8; 8]; k.copy_from_slice(&kb);
            des_crypt_block(&k, block, dec)
        }
    };
    let out: Vec<u8> = if decrypt {
        let ct = parse_cipher_input(input, hex_out)?;
        if ct.len() % 8 != 0 { return Err("密文长度须为 8 字节倍数".into()); }
        let mut plain = Vec::with_capacity(ct.len());
        if cbc {
            let mut prev = iv;
            for chunk in ct.chunks_exact(8) {
                let b: [u8; 8] = chunk.try_into().unwrap();
                let dec = crypt(b, true);
                for i in 0..8 { plain.push(dec[i] ^ prev[i]); }
                prev = b;
            }
        } else {
            for chunk in ct.chunks_exact(8) {
                let b: [u8; 8] = chunk.try_into().unwrap();
                plain.extend_from_slice(&crypt(b, true));
            }
        }
        unpad_pkcs7_8(&plain)?
    } else {
        let padded = pad_pkcs7(input.as_bytes(), 8);
        let mut ct = Vec::with_capacity(padded.len());
        if cbc {
            let mut prev = iv;
            for chunk in padded.chunks_exact(8) {
                let mut b = [0u8; 8];
                for i in 0..8 { b[i] = chunk[i] ^ prev[i]; }
                let enc = crypt(b, false);
                ct.extend_from_slice(&enc);
                prev = enc;
            }
        } else {
            for chunk in padded.chunks_exact(8) {
                let b: [u8; 8] = chunk.try_into().unwrap();
                ct.extend_from_slice(&crypt(b, false));
            }
        }
        ct
    };
    if decrypt {
        Ok(String::from_utf8_lossy(&out).to_string())
    } else if hex_out {
        Ok(hex::encode(out))
    } else {
        Ok(base64::engine::general_purpose::STANDARD.encode(out))
    }
}

fn unpad_pkcs7_8(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.is_empty() || data.len() % 8 != 0 { return Err("解密结果长度非法".into()); }
    let pad = *data.last().unwrap() as usize;
    if pad == 0 || pad > 8 || pad > data.len() { return Err("解密失败：填充无效（密钥/IV 不正确或数据损坏）".into()); }
    if !data[data.len() - pad..].iter().all(|&b| b as usize == pad) {
        return Err("解密失败：填充无效（密钥/IV 不正确或数据损坏）".into());
    }
    Ok(data[..data.len() - pad].to_vec())
}

// ==================== Rabbit（CryptoJS 兼容，OpenSSL Salted__ 格式） ====================

struct RabbitState { x: [u32; 8], c: [u32; 8], b: u32 }

impl RabbitState {
    fn new(key: &[u8], iv: Option<&[u8]>) -> Self {
        let mut kw = [0u32; 4];
        for i in 0..4 {
            kw[i] = u32::from_be_bytes(key[i * 4..i * 4 + 4].try_into().unwrap()).swap_bytes();
        }
        let mut x = [
            kw[0], (kw[3] << 16) | (kw[2] >> 16),
            kw[1], (kw[0] << 16) | (kw[3] >> 16),
            kw[2], (kw[1] << 16) | (kw[0] >> 16),
            kw[3], (kw[2] << 16) | (kw[1] >> 16),
        ];
        let mut c = [
            (kw[2] << 16) | (kw[2] >> 16),
            (kw[0] & 0xffff0000) | (kw[1] & 0x0000ffff),
            (kw[3] << 16) | (kw[3] >> 16),
            (kw[1] & 0xffff0000) | (kw[2] & 0x0000ffff),
            (kw[0] << 16) | (kw[0] >> 16),
            (kw[2] & 0xffff0000) | (kw[3] & 0x0000ffff),
            (kw[1] << 16) | (kw[1] >> 16),
            (kw[3] & 0xffff0000) | (kw[0] & 0x0000ffff),
        ];
        let mut st = Self { x, c, b: 0 };
        for _ in 0..4 { st.next_state(); }
        for i in 0..8 { st.c[i] ^= st.x[(i + 4) & 7]; }
        if let Some(iv) = iv {
            let i0 = u32::from_be_bytes(iv[0..4].try_into().unwrap()).swap_bytes();
            let i2 = u32::from_be_bytes(iv[4..8].try_into().unwrap()).swap_bytes();
            let i1 = (i0 >> 16) | (i2 & 0xffff0000);
            let i3 = (i2 << 16) | (i0 & 0x0000ffff);
            st.c[0] ^= i0; st.c[1] ^= i1; st.c[2] ^= i2; st.c[3] ^= i3;
            st.c[4] ^= i0; st.c[5] ^= i1; st.c[6] ^= i2; st.c[7] ^= i3;
            for _ in 0..4 { st.next_state(); }
        }
        let _ = (&mut x, &mut c);
        st
    }

    fn next_state(&mut self) {
        let old = self.c;
        let consts = [0x4d34d34d_u32, 0xd34d34d3, 0x34d34d34, 0x4d34d34d, 0xd34d34d3, 0x34d34d34, 0x4d34d34d, 0xd34d34d3];
        for i in 0..8 {
            let carry = if i == 0 {
                self.b
            } else if self.c[i - 1] < old[i - 1] { 1 } else { 0 };
            self.c[i] = self.c[i].wrapping_add(consts[i]).wrapping_add(carry);
        }
        self.b = if self.c[7] < old[7] { 1 } else { 0 };
        let mut g = [0u32; 8];
        for i in 0..8 {
            let gx = self.x[i].wrapping_add(self.c[i]);
            let ga = gx & 0xffff;
            let gb = gx >> 16;
            let mut t = ga.wrapping_mul(ga) >> 17;
            t = t.wrapping_add(ga.wrapping_mul(gb));
            let gh = (t >> 15).wrapping_add(gb.wrapping_mul(gb));
            let gl = (gx & 0xffff0000).wrapping_mul(gx)
                .wrapping_add((gx & 0xffff).wrapping_mul(gx));
            g[i] = gh ^ gl;
        }
        self.x[0] = g[0].wrapping_add(g[7].rotate_left(16)).wrapping_add(g[6].rotate_left(16));
        self.x[1] = g[1].wrapping_add(g[0].rotate_left(8)).wrapping_add(g[7]);
        self.x[2] = g[2].wrapping_add(g[1].rotate_left(16)).wrapping_add(g[0].rotate_left(16));
        self.x[3] = g[3].wrapping_add(g[2].rotate_left(8)).wrapping_add(g[1]);
        self.x[4] = g[4].wrapping_add(g[3].rotate_left(16)).wrapping_add(g[2].rotate_left(16));
        self.x[5] = g[5].wrapping_add(g[4].rotate_left(8)).wrapping_add(g[3]);
        self.x[6] = g[6].wrapping_add(g[5].rotate_left(16)).wrapping_add(g[4].rotate_left(16));
        self.x[7] = g[7].wrapping_add(g[6].rotate_left(8)).wrapping_add(g[5]);
    }

    fn process(&mut self, data: &mut [u8]) {
        let mut off = 0usize;
        while off < data.len() {
            self.next_state();
            let x = self.x;
            let s = [
                x[0] ^ (x[5] >> 16) ^ (x[3] << 16),
                x[2] ^ (x[7] >> 16) ^ (x[5] << 16),
                x[4] ^ (x[1] >> 16) ^ (x[7] << 16),
                x[6] ^ (x[3] >> 16) ^ (x[1] << 16),
            ];
            for j in 0..4 {
                let ks = s[j].swap_bytes().to_be_bytes();
                let p = off + j * 4;
                if p >= data.len() { break; }
                let take = (data.len() - p).min(4);
                for k in 0..take { data[p + k] ^= ks[k]; }
            }
            off += 16;
        }
    }
}

fn evp_bytes_to_key(password: &[u8], salt: &[u8; 8], total: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev: Vec<u8> = Vec::new();
    while out.len() < total {
        let mut input = Vec::new();
        if !prev.is_empty() { input.extend_from_slice(&prev); }
        input.extend_from_slice(password);
        input.extend_from_slice(salt);
        let digest = md5::compute(&input).0.to_vec();
        out.extend_from_slice(&digest);
        prev = digest;
    }
    out.truncate(total);
    out
}

pub fn rabbit_tool(input: &str, key_data: &str, _opt: &str, decrypt: bool, hex_out: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入内容".into()); }
    let pw = key_data.lines().next().unwrap_or("").trim();
    let pw = pw.strip_prefix("utf8:").unwrap_or(pw);
    if pw.is_empty() { return Err("Rabbit 需要口令（密钥框填文本口令）".into()); }
    if decrypt {
        let raw = parse_cipher_input(input, hex_out)?;
        if raw.len() < 16 || &raw[..8] != b"Salted__" {
            return Err("Rabbit 密文格式错误：应为 Salted__ + 8 字节 salt + 密文的 Base64/Hex".into());
        }
        let salt: [u8; 8] = raw[8..16].try_into().unwrap();
        let derived = evp_bytes_to_key(pw.as_bytes(), &salt, 24);
        let mut st = RabbitState::new(&derived[..16], Some(&derived[16..24]));
        let mut data = raw[16..].to_vec();
        st.process(&mut data);
        Ok(String::from_utf8_lossy(&data).to_string())
    } else {
        let salt: [u8; 8] = uuid::Uuid::new_v4().as_bytes()[..8].try_into().unwrap();
        let derived = evp_bytes_to_key(pw.as_bytes(), &salt, 24);
        let mut st = RabbitState::new(&derived[..16], Some(&derived[16..24]));
        let mut data = input.as_bytes().to_vec();
        st.process(&mut data);
        let mut out = b"Salted__".to_vec();
        out.extend_from_slice(&salt);
        out.extend_from_slice(&data);
        if hex_out { Ok(hex::encode(out)) } else { Ok(base64::engine::general_purpose::STANDARD.encode(out)) }
    }
}
// ==================== SM2（纯 BigUint 椭圆曲线实现） ====================

struct Sm2Curve { p: BigUint, a: BigUint, b: BigUint, n: BigUint, gx: BigUint, gy: BigUint }

fn hex_big(s: &str) -> BigUint {
    BigUint::parse_bytes(s.as_bytes(), 16).expect("固定曲线常量必须是合法 hex")
}

fn sm2_curve() -> &'static Sm2Curve {
    static CURVE: OnceLock<Sm2Curve> = OnceLock::new();
    CURVE.get_or_init(|| {
        let p = hex_big("FFFFFFFEFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF00000000FFFFFFFFFFFFFFFF");
        let a = &p - 3u32;
        let b = hex_big("28E9FA9E9D9F5E344D5A9E4BCF6509A7F39789F515AB8F92DDBCBD414D940E93");
        let n = hex_big("FFFFFFFEFFFFFFFFFFFFFFFFFFFFFFFF7203DF6B21C6052B53BBF40939D54123");
        let gx = hex_big("32C4AE2C1F1981195F9904466A39C9948FE30BBFF2660BE1715A4589334C74C7");
        let gy = hex_big("BC3736A2F4F6779C59BDCEE36B692153D0A9877CC62A474002DF32E52139F0A0");
        Sm2Curve { p, a, b, n, gx, gy }
    })
}

type EcPoint = Option<(BigUint, BigUint)>;

fn sm2_mod_sub(a: &BigUint, b: &BigUint, p: &BigUint) -> BigUint {
    if a >= b { (a - b) % p } else { (a + p - b) % p }
}

fn sm2_inv(x: &BigUint, p: &BigUint) -> BigUint {
    x.modpow(&(p - 2u32), p)
}

fn sm2_add(p1: &EcPoint, p2: &EcPoint, c: &Sm2Curve) -> EcPoint {
    match (p1, p2) {
        (None, q) => q.clone(),
        (q, None) => q.clone(),
        (Some((x1, y1)), Some((x2, y2))) => {
            if x1 == x2 {
                if (y1 + y2) % &c.p == BigUint::from(0u32) { return None; }
                if y1 == y2 {
                    // doubling
                    let two_y = (y1 << 1u32) % &c.p;
                    if two_y == BigUint::from(0u32) { return None; }
                    let num = (BigUint::from(3u32) * x1 * x1 + &c.a) % &c.p;
                    let lambda = (num * sm2_inv(&two_y, &c.p)) % &c.p;
                    let x3 = sm2_mod_sub(&(&lambda * &lambda % &c.p), &((x1 << 1u32) % &c.p), &c.p);
                    let y3 = sm2_mod_sub(&(&lambda * &sm2_mod_sub(x1, &x3, &c.p) % &c.p), y1, &c.p);
                    return Some((x3, y3));
                }
                return None;
            }
            let dx = sm2_mod_sub(x2, x1, &c.p);
            let dy = sm2_mod_sub(y2, y1, &c.p);
            let lambda = (dy * sm2_inv(&dx, &c.p)) % &c.p;
            let x3 = sm2_mod_sub(&sm2_mod_sub(&(&lambda * &lambda % &c.p), x1, &c.p), x2, &c.p);
            let y3 = sm2_mod_sub(&(&lambda * &sm2_mod_sub(x1, &x3, &c.p) % &c.p), y1, &c.p);
            Some((x3, y3))
        }
    }
}

fn sm2_mul(k: &BigUint, point: &EcPoint, c: &Sm2Curve) -> EcPoint {
    let Some(pt) = point else { return None; };
    let mut res: EcPoint = None;
    let bits = k.bits();
    for i in (0..bits).rev() {
        res = sm2_add(&res, &res, c);
        if k.bit(i) {
            res = sm2_add(&res, &Some(pt.clone()), c);
        }
    }
    res
}

fn sm2_on_curve(pt: &(BigUint, BigUint), c: &Sm2Curve) -> bool {
    let (x, y) = pt;
    let lhs = (y * y) % &c.p;
    let x2 = (x * x) % &c.p;
    let x3 = (x2 * x) % &c.p;
    let rhs = (x3 + (&c.a * x) + &c.b) % &c.p;
    lhs == rhs
}

fn sm2_rand_scalar(c: &Sm2Curve) -> BigUint {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x12345678);
    for b in uuid::Uuid::new_v4().as_bytes() { seed ^= (*b as u64) << 8 | *b as u64; }
    loop {
        let mut bytes = [0u8; 32];
        for chunk in bytes.chunks_mut(8) {
            seed = rand_next(&mut seed);
            chunk.copy_from_slice(&seed.to_be_bytes());
        }
        let v = BigUint::from_bytes_be(&bytes) % &c.n;
        if !v.is_zero() { return v; }
    }
}

fn big_to_32(v: &BigUint) -> [u8; 32] {
    let raw = v.to_bytes_be();
    let mut out = [0u8; 32];
    let take = raw.len().min(32);
    out[32 - take..].copy_from_slice(&raw[raw.len() - take..]);
    out
}

fn sm2_point_hex(pt: &(BigUint, BigUint)) -> (String, String) {
    (hex::encode(big_to_32(&pt.0)), hex::encode(big_to_32(&pt.1)))
}

fn sm3_digest_bytes(data: &[u8]) -> Vec<u8> {
    hex::decode(sm3_hex(data)).unwrap_or_default()
}

fn sm2_kdf(z: &[u8], klen: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut ct: u32 = 1;
    while out.len() < klen {
        let mut buf = Vec::with_capacity(z.len() + 4);
        buf.extend_from_slice(z);
        buf.extend_from_slice(&ct.to_be_bytes());
        out.extend_from_slice(&sm3_digest_bytes(&buf));
        ct = ct.wrapping_add(1);
        if ct == 0 { break; }
    }
    out.truncate(klen);
    out
}

fn sm2_secret_hex(s: &str) -> String {
    let cleaned: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let cleaned = cleaned.strip_prefix("0x").or_else(|| cleaned.strip_prefix("0X")).unwrap_or(&cleaned).to_string();
    cleaned
}

pub fn sm2_generate_key_pair() -> Result<(String, String), String> {
    let c = sm2_curve();
    let d = sm2_rand_scalar(c);
    let pub_pt = sm2_mul(&d, &Some((c.gx.clone(), c.gy.clone())), c).ok_or("SM2 生成公钥失败")?;
    let (x, y) = sm2_point_hex(&pub_pt);
    let pub_hex = format!("04{}{}", x, y);
    let priv_hex = hex::encode(big_to_32(&d));
    Ok((pub_hex, priv_hex))
}

pub fn sm2_tool(input: &str, key_data: &str, decrypt: bool, opt: &str, hex_out: bool) -> Result<String, String> {
    let c = sm2_curve();
    let opt_l = opt.to_lowercase();
    let old_order = opt_l.contains("c1c2c3");
    let no_prefix = opt_l.contains("no04");
    if decrypt {
        let key_line = key_data.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).last().unwrap_or("");
        let d_hex = sm2_secret_hex(key_line.strip_prefix("PRIV:").unwrap_or(key_line));
        if d_hex.len() != 64 || !d_hex.chars().all(|x| x.is_ascii_hexdigit()) {
            return Err("SM2 私钥需为 64 位 hex（生成密钥对后填在密钥框第二行或单独粘贴）".into());
        }
        let d = BigUint::parse_bytes(d_hex.as_bytes(), 16).ok_or("SM2 私钥解析失败")?;
        if d.is_zero() || d >= c.n { return Err("SM2 私钥超出曲线阶范围".into()); }
        let raw = parse_cipher_input(input, hex_out)?;
        let mut hs = hex::encode(raw);
        if !no_prefix && hs.len() >= 130 && hs.starts_with("04") { hs = hs[2..].to_string(); }
        if hs.len() < 192 { return Err("SM2 密文长度不足（应为 C1 + C3 + C2）".into()); }
        let (c1x, rest) = (hs[..64].to_string(), &hs[64..]);
        let (c1y, rest) = (rest[..64].to_string(), &rest[64..]);
        let c1x_v = BigUint::parse_bytes(c1x.as_bytes(), 16).ok_or("SM2 C1 x 解析失败")?;
        let c1y_v = BigUint::parse_bytes(c1y.as_bytes(), 16).ok_or("SM2 C1 y 解析失败")?;
        let c1_pt = (c1x_v, c1y_v);
        if !sm2_on_curve(&c1_pt, c) { return Err("SM2 密文 C1 不在曲线上".into()); }
        let shared = sm2_mul(&d, &Some(c1_pt), c).ok_or("SM2 解密失败：共享点无穷远（私钥不匹配）")?;
        let (c3hex, c2hex) = if old_order {
            if rest.len() <= 64 { return Err("SM2 密文缺少 C2/C3".into()); }
            (&rest[rest.len() - 64..], &rest[..rest.len() - 64])
        } else {
            (&rest[..64], &rest[64..])
        };
        if c2hex.len() % 2 != 0 { return Err("SM2 C2 长度非法".into()); }
        let c2 = parse_hex(c2hex)?;
        let x2 = big_to_32(&shared.0);
        let y2 = big_to_32(&shared.1);
        let mut z = Vec::with_capacity(64);
        z.extend_from_slice(&x2); z.extend_from_slice(&y2);
        let t = sm2_kdf(&z, c2.len());
        let m: Vec<u8> = c2.iter().zip(t.iter()).map(|(a, b)| a ^ b).collect();
        let mut dinput = Vec::with_capacity(32 + m.len() + 32);
        dinput.extend_from_slice(&x2);
        dinput.extend_from_slice(&m);
        dinput.extend_from_slice(&y2);
        let expect = hex::encode(sm3_digest_bytes(&dinput));
        if expect != c3hex.to_ascii_lowercase() {
            return Err("SM2 解密失败：C3 校验不通过（私钥不匹配、密文排列或 04 前缀选项不对，或数据损坏）".into());
        }
        return String::from_utf8(m).map_err(|_| "SM2 解密结果不是合法 UTF-8 文本".into());
    }
    // 加密
    if input.is_empty() { return Err("请输入要加密的明文".into()); }
    let key_line = key_data.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).next().unwrap_or("");
    let key_clean = sm2_secret_hex(key_line.strip_prefix("PUB:").unwrap_or(key_line));
    let key_h = if key_clean.len() == 130 && key_clean.starts_with("04") {
        key_clean[2..].to_string()
    } else { key_clean };
    if key_h.len() != 128 || !key_h.chars().all(|x| x.is_ascii_hexdigit()) {
        return Err("SM2 公钥需为 128 位 hex（可带 04 前缀共 130 位）".into());
    }
    let px = BigUint::parse_bytes(&key_h.as_bytes()[..64], 16).ok_or("SM2 公钥 x 解析失败")?;
    let py = BigUint::parse_bytes(&key_h.as_bytes()[64..], 16).ok_or("SM2 公钥 y 解析失败")?;
    let pub_pt = (px, py);
    if !sm2_on_curve(&pub_pt, c) { return Err("SM2 公钥不在曲线上".into()); }
    let m = input.as_bytes();
    loop {
        let k = sm2_rand_scalar(c);
        let c1 = match sm2_mul(&k, &Some((c.gx.clone(), c.gy.clone())), c) { Some(p) => p, None => continue };
        let shared = match sm2_mul(&k, &Some(pub_pt.clone()), c) { Some(p) => p, None => continue };
        let x2 = big_to_32(&shared.0);
        let y2 = big_to_32(&shared.1);
        let mut z = Vec::with_capacity(64);
        z.extend_from_slice(&x2); z.extend_from_slice(&y2);
        let t = sm2_kdf(&z, m.len());
        if t.iter().all(|b| *b == 0) { continue; }
        let c2: Vec<u8> = m.iter().zip(t.iter()).map(|(a, b)| a ^ b).collect();
        let mut dinput = Vec::with_capacity(32 + m.len() + 32);
        dinput.extend_from_slice(&x2);
        dinput.extend_from_slice(m);
        dinput.extend_from_slice(&y2);
        let c3 = hex::encode(sm3_digest_bytes(&dinput));
        let (c1x, c1y) = sm2_point_hex(&c1);
        let c2hex = hex::encode(c2);
        let mut hexstr = format!("{}{}", c1x, c1y);
        if old_order {
            hexstr.push_str(&c2hex);
            hexstr.push_str(&c3);
        } else {
            hexstr.push_str(&c3);
            hexstr.push_str(&c2hex);
        }
        if !no_prefix { hexstr = format!("04{}", hexstr); }
        return if hex_out {
            Ok(hexstr)
        } else {
            let bytes = parse_hex(&hexstr)?;
            Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
        };
    }
}

// ==================== RSA（BigUint，PKCS#1 v1.5 / PEM） ====================

fn bigint_mod_inv(a: &BigInt, m: &BigInt) -> Result<BigInt, String> {
    let mut old_r = a.clone();
    let mut r = m.clone();
    let mut old_s = BigInt::from(1);
    let mut s = BigInt::from(0);
    while !r.is_zero() {
        let q = &old_r / &r;
        let nr = &old_r - &q * &r;
        old_r = r;
        r = nr;
        let ns = &old_s - &q * &s;
        old_s = s;
        s = ns;
    }
    if old_r != BigInt::from(1) { return Err("RSA 模逆不存在".into()); }
    let mut res = old_s % m;
    if res < BigInt::from(0) { res += m; }
    Ok(res)
}

fn der_read_tlv<'a>(data: &'a [u8], pos: &mut usize) -> Result<(u8, &'a [u8]), String> {
    if *pos >= data.len() { return Err("DER 数据提前结束".into()); }
    let tag = data[*pos]; *pos += 1;
    if *pos >= data.len() { return Err("DER 缺少长度".into()); }
    let l = data[*pos]; *pos += 1;
    let len = if l < 0x80 {
        l as usize
    } else {
        let n = (l & 0x7f) as usize;
        if n == 0 || n > 4 || *pos + n > data.len() { return Err("DER 长度字段非法".into()); }
        let mut v = 0usize;
        for _ in 0..n { v = (v << 8) | data[*pos] as usize; *pos += 1; }
        v
    };
    if *pos + len > data.len() { return Err("DER 内容超出数据范围".into()); }
    let slice = &data[*pos..*pos + len];
    *pos += len;
    Ok((tag, slice))
}

fn der_read_int(data: &[u8], pos: &mut usize) -> Result<BigUint, String> {
    let (tag, content) = der_read_tlv(data, pos)?;
    if tag != 0x02 { return Err("DER 期望 INTEGER".into()); }
    let content = if content.first() == Some(&0) { &content[1..] } else { content };
    Ok(BigUint::from_bytes_be(content))
}

fn der_parse_pkcs1_int_sequence(der: &[u8]) -> Result<Vec<BigUint>, String> {
    let mut pos = 0usize;
    let (tag, seq) = der_read_tlv(der, &mut pos)?;
    if tag != 0x30 { return Err("DER 期望 SEQUENCE".into()); }
    let mut inner = 0usize;
    let mut out = Vec::new();
    while inner < seq.len() {
        out.push(der_read_int(seq, &mut inner)?);
    }
    if out.len() < 2 { return Err("RSA 整数数量不足".into()); }
    Ok(out)
}

fn der_parse_public(der: &[u8]) -> Result<(BigUint, BigUint), String> {
    let mut pos = 0usize;
    let (tag, seq) = der_read_tlv(der, &mut pos)?;
    if tag != 0x30 { return Err("公钥 DER 期望 SEQUENCE".into()); }
    let mut ip = 0usize;
    let (first_tag, _first) = der_read_tlv(seq, &mut ip)?;
    if first_tag == 0x02 {
        // PKCS#1 RSAPublicKey
        let mut p = 0usize;
        let ints = der_parse_pkcs1_int_sequence(der)?;
        let _ = p;
        return Ok((ints[0].clone(), ints[1].clone()));
    }
    if first_tag == 0x30 {
        // SPKI: skip algorithm, then BIT STRING
        let (bs_tag, bs) = der_read_tlv(seq, &mut ip)?;
        if bs_tag != 0x03 || bs.is_empty() { return Err("SPKI 公钥缺少 BIT STRING".into()); }
        let inner = &bs[1..]; // unused bits byte should be 0
        return der_parse_public(inner);
    }
    Err("无法识别的 RSA 公钥 DER 结构".into())
}

fn der_parse_private(der: &[u8]) -> Result<(BigUint, BigUint, BigUint), String> {
    // 返回 (n, e, d)
    let mut pos = 0usize;
    let (tag, seq) = der_read_tlv(der, &mut pos)?;
    if tag != 0x30 { return Err("私钥 DER 期望 SEQUENCE".into()); }
    let mut ip = 0usize;
    let (first_tag, _) = der_read_tlv(seq, &mut ip)?;
    if first_tag == 0x02 {
        let ints = der_parse_pkcs1_int_sequence(der)?;
        if ints.len() < 4 { return Err("PKCS#1 私钥整数不足".into()); }
        return Ok((ints[1].clone(), ints[2].clone(), ints[3].clone()));
    }
    if first_tag == 0x30 {
        // PKCS#8: version INTEGER, alg SEQUENCE, OCTET STRING
        // reread for version
        let mut p = 0usize;
        let (_, inner) = der_read_tlv(der, &mut p)?;
        let mut q = 0usize;
        let _ = der_read_tlv(inner, &mut q)?; // version
        let _ = der_read_tlv(inner, &mut q)?; // alg
        let (otag, oct) = der_read_tlv(inner, &mut q)?;
        if otag != 0x04 { return Err("PKCS#8 私钥缺少 OCTET STRING".into()); }
        return der_parse_private(oct);
    }
    Err("无法识别的 RSA 私钥 DER 结构".into())
}

fn pem_extract_blocks(text: &str, label: &str) -> Vec<Vec<u8>> {
    let begin = format!("-----BEGIN {}-----", label);
    let end = format!("-----END {}-----", label);
    let mut out = Vec::new();
    let mut search = text;
    while let Some(start) = search.find(&begin) {
        let after = &search[start + begin.len()..];
        let Some(end_at) = after.find(&end) else { break; };
        let b64: String = after[..end_at].chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&b64) {
            out.push(bytes);
        }
        search = &after[end_at + end.len()..];
    }
    out
}

fn rsa_extract_public(text: &str) -> Result<(BigUint, BigUint), String> {
    for label in ["PUBLIC KEY", "RSA PUBLIC KEY"] {
        for der in pem_extract_blocks(text, label) {
            if let Ok(k) = der_parse_public(&der) { return Ok(k); }
        }
    }
    Err("RSA 公钥解析失败：请粘贴 PEM 格式公钥（-----BEGIN PUBLIC KEY----- 或 RSA PUBLIC KEY）".into())
}

fn rsa_extract_private(text: &str) -> Result<(BigUint, BigUint, BigUint), String> {
    for label in ["RSA PRIVATE KEY", "PRIVATE KEY"] {
        for der in pem_extract_blocks(text, label) {
            if let Ok(k) = der_parse_private(&der) { return Ok(k); }
        }
    }
    Err("RSA 私钥解析失败：请粘贴 PEM 格式私钥（-----BEGIN PRIVATE KEY----- 或 RSA PRIVATE KEY）".into())
}

fn rsa_der_len(len: usize) -> Vec<u8> {
    if len < 0x80 { vec![len as u8] }
    else if len <= 0xff { vec![0x81, len as u8] }
    else if len <= 0xffff { vec![0x82, (len >> 8) as u8, len as u8] }
    else { vec![0x83, (len >> 16) as u8, (len >> 8) as u8, len as u8] }
}

fn rsa_der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&rsa_der_len(content.len()));
    out.extend_from_slice(content);
    out
}

fn rsa_der_int(v: &BigUint) -> Vec<u8> {
    let mut bytes = v.to_bytes_be();
    if bytes.is_empty() { bytes.push(0); }
    if bytes[0] & 0x80 != 0 { bytes.insert(0, 0); }
    rsa_der_tlv(0x02, &bytes)
}

fn rsa_der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    for p in parts { body.extend_from_slice(p); }
    rsa_der_tlv(0x30, &body)
}

fn pem_encode(label: &str, der: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {}-----\n", label);
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(&String::from_utf8_lossy(chunk));
        out.push('\n');
    }
    out.push_str(&format!("-----END {}-----\n", label));
    out
}

fn rsa_small_primes() -> &'static Vec<u32> {
    static P: OnceLock<Vec<u32>> = OnceLock::new();
    P.get_or_init(|| {
        let mut v = Vec::new();
        for n in 2..1000u32 {
            if v.iter().filter(|&&p| p * p <= n).all(|p| n % *p != 0) { v.push(n); }
        }
        v
    })
}

fn rsa_random_bytes(len: usize) -> Vec<u8> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9e3779b97f4a7c15);
    for b in uuid::Uuid::new_v4().as_bytes() { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(*b as u64 + 1); }
    let mut out = vec![0u8; len];
    for chunk in out.chunks_mut(8) {
        seed = rand_next(&mut seed);
        let bytes = seed.to_be_bytes();
        let take = chunk.len();
        chunk.copy_from_slice(&bytes[..take]);
    }
    out
}

fn rsa_is_probable_prime(n: &BigUint) -> bool {
    let two = BigUint::from(2u32);
    if n < &two { return false; }
    for &p in rsa_small_primes() {
        let pb = BigUint::from(p);
        if n == &pb { return true; }
        if (n % &pb).is_zero() { return false; }
    }
    let nm1 = n - 1u32;
    let mut d = nm1.clone();
    let mut s = 0u32;
    while !d.bit(0) {
        d >>= 1u32;
        s += 1;
    }
    for &a in &[2u32, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37] {
        let ab = BigUint::from(a);
        let mut x = ab.modpow(&d, n);
        if x.is_one() || x == nm1 { continue; }
        let mut witness = true;
        for _ in 1..s {
            x = (&x * &x) % n;
            if x == nm1 { witness = false; break; }
            if x.is_one() { return false; }
        }
        if witness { return false; }
    }
    true
}

fn rsa_generate_prime(bits: usize) -> BigUint {
    let bytes_len = bits / 8;
    loop {
        let mut bytes = rsa_random_bytes(bytes_len);
        bytes[0] |= 0xC0; // 保证两个 1024-bit 质数乘积为 2048-bit
        let last = bytes.len() - 1;
        bytes[last] |= 1;
        let base = BigUint::from_bytes_be(&bytes);
        let mut cand = base;
        for _ in 0..2500 {
            if rsa_is_probable_prime(&cand) { return cand; }
            cand += 2u32;
        }
    }
}

pub fn rsa_generate_key_pair() -> Result<(String, String), String> {
    let p = rsa_generate_prime(1024);
    let q = loop {
        let q2 = rsa_generate_prime(1024);
        if q2 != p { break q2; }
    };
    let n = &p * &q;
    let one = BigUint::from(1u32);
    let phi = (&p - &one) * (&q - &one);
    let e = BigUint::from(65537u32);
    let phi_i = BigInt::from_biguint(Sign::Plus, phi.clone());
    let d_i = bigint_mod_inv(&BigInt::from_biguint(Sign::Plus, e.clone()), &phi_i)?;
    let d = d_i.to_biguint().ok_or("RSA 私钥指数计算失败")?;
    let p_i = BigInt::from_biguint(Sign::Plus, p.clone());
    let dp = &d % (&p - &one);
    let dq = &d % (&q - &one);
    let qinv_i = bigint_mod_inv(&BigInt::from_biguint(Sign::Plus, q.clone()), &p_i)?;
    let qinv = qinv_i.to_biguint().ok_or("RSA qInv 计算失败")?;
    let pkcs1_pub = rsa_der_seq(&[rsa_der_int(&n), rsa_der_int(&e)]);
    // 生成与原版 JSEncrypt 一致的 SPKI 公钥（-----BEGIN PUBLIC KEY-----）
    let rsa_alg = vec![0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00];
    let mut bit_content = Vec::with_capacity(1 + pkcs1_pub.len());
    bit_content.push(0);
    bit_content.extend_from_slice(&pkcs1_pub);
    let bit_str = rsa_der_tlv(0x03, &bit_content);
    let pub_der = rsa_der_seq(&[rsa_alg, bit_str]);
    let priv_der = rsa_der_seq(&[
        rsa_der_int(&BigUint::from(0u32)), rsa_der_int(&n), rsa_der_int(&e), rsa_der_int(&d),
        rsa_der_int(&p), rsa_der_int(&q), rsa_der_int(&dp), rsa_der_int(&dq), rsa_der_int(&qinv),
    ]);
    Ok((pem_encode("PUBLIC KEY", &pub_der), pem_encode("RSA PRIVATE KEY", &priv_der)))
}

fn rsa_encrypt_bytes(n: &BigUint, e: &BigUint, plain: &[u8]) -> Result<Vec<u8>, String> {
    let k = ((n.bits() + 7) / 8) as usize;
    if plain.len() + 11 > k { return Err(format!("RSA 明文过长：最多 {} 字节，当前 {} 字节", k - 11, plain.len())); }
    let ps_len = k - plain.len() - 3;
    let mut em = Vec::with_capacity(k);
    em.push(0u8); em.push(2u8);
    let mut rand = rsa_random_bytes(ps_len);
    for b in &mut rand { if *b == 0 { *b = 1; } }
    em.extend_from_slice(&rand);
    em.push(0u8);
    em.extend_from_slice(plain);
    let m = BigUint::from_bytes_be(&em);
    let c = m.modpow(e, n);
    let mut out = c.to_bytes_be();
    if out.len() > k { return Err("RSA 密文长度异常".into()); }
    let mut padded = vec![0u8; k - out.len()];
    padded.append(&mut out);
    Ok(padded)
}

fn rsa_decrypt_bytes(n: &BigUint, d: &BigUint, ct: &[u8]) -> Result<Vec<u8>, String> {
    let k = ((n.bits() + 7) / 8) as usize;
    if ct.len() != k { return Err(format!("RSA 密文长度须为 {} 字节（当前 {} 字节）", k, ct.len())); }
    let c = BigUint::from_bytes_be(ct);
    if c >= *n { return Err("RSA 密文超出模数范围".into()); }
    let m = c.modpow(d, n);
    let mut em = m.to_bytes_be();
    if em.len() > k { return Err("RSA 解密失败".into()); }
    let mut padded = vec![0u8; k - em.len()];
    padded.append(&mut em);
    if padded.len() < 11 || padded[0] != 0 || padded[1] != 2 {
        return Err("RSA 解密失败：填充头错误（私钥不匹配或数据损坏）".into());
    }
    let Some(sep) = padded[2..].iter().position(|&b| b == 0).map(|i| i + 2) else {
        return Err("RSA 解密失败：找不到填充分隔符".into());
    };
    if sep < 10 { return Err("RSA 解密失败：填充长度不足".into()); }
    Ok(padded[sep + 1..].to_vec())
}

pub fn rsa_tool(input: &str, key_data: &str, decrypt: bool, _opt: &str, hex_out: bool) -> Result<String, String> {
    if input.trim().is_empty() { return Err("请输入内容".into()); }
    if decrypt {
        let (n, _e, d) = rsa_extract_private(key_data)?;
        let ct = parse_cipher_input(input, hex_out)?;
        let plain = rsa_decrypt_bytes(&n, &d, &ct)?;
        Ok(String::from_utf8_lossy(&plain).to_string())
    } else {
        let (n, e) = rsa_extract_public(key_data)?;
        let ct = rsa_encrypt_bytes(&n, &e, input.as_bytes())?;
        if hex_out { Ok(hex::encode(ct)) } else { Ok(base64::engine::general_purpose::STANDARD.encode(ct)) }
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;
    use super::super::devtools_logic::{regex_tool, uuid_tool};

    #[test]
    fn sm3_sm4_aes_rc4_vectors() {
        assert_eq!(sm3_hex(b"abc"), "66C7F0F462EEEDD9D1F2D46BDC10E4E24167C4875CF2F7A2297DA02B8F4BA8E0");
        let key = parse_hex("0123456789abcdeffedcba9876543210").unwrap();
        let k: [u8; 16] = key.as_slice().try_into().unwrap();
        let pt: [u8; 16] = parse_hex("0123456789abcdeffedcba9876543210").unwrap().try_into().unwrap();
        let ct = sm4_encrypt_block(&k, pt);
        assert_eq!(hex::encode(ct), "681edf34d206965e86b3e94f536e4246");
        assert_eq!(sm4_decrypt_block(&k, ct), pt);
        let pk = parse_hex("000102030405060708090a0b0c0d0e0f").unwrap();
        let pp = parse_hex("00112233445566778899aabbccddeeff").unwrap();
        let pe = parse_hex("69c4e0d86a7b0430d8cdb78070b4c55a").unwrap();
        assert_eq!(aes_ecb_raw(&pk, &pp, false).unwrap(), pe);
        assert_eq!(aes_ecb_raw(&pk, &pe, true).unwrap(), pp);
        assert_eq!(hex::encode(rc4_crypt(b"Key", b"Plaintext").unwrap()), "bbf316e8d940af0ad3");
    }

    #[test]
    fn navicat_and_openapi_vectors() {
        assert_eq!(navicat_process("123456", false).unwrap(), "833E4ABBC56C89041A9070F043641E3B");
        assert_eq!(navicat_process("833E4ABBC56C89041A9070F043641E3B", true).unwrap(), "123456");
        let obj = r#"{"partnerId":"C1740965852","outTradeNo":"VQ1","faceValue":10,"buyCount":2}"#;
        let sign = openapi_tool("sign", obj, "k").unwrap();
        let md5 = md5_hex("buyCount=2&faceValue=10&outTradeNo=VQ1&partnerId=C1740965852&key=k");
        assert!(sign.contains(&md5), "{}", sign);
    }

    #[test]
    fn pinyin_unit_ascii_complement_ip_arm_time_cron() {
        assert_eq!(pinyin_convert("重庆银行", "tone", " ").unwrap(), "chóng qìng yín háng");
        assert_eq!(pinyin_convert("你好", "initials", "").unwrap(), "nh");
        let u = unit_convert("1", "m>km").unwrap();
        assert!(u.contains("0.001") && u.contains("毫米 (mm): 1000"), "{}", u);
        let t = unit_convert("100", "C>F").unwrap();
        assert!(t.contains("212"), "{}", t);
        assert!(ascii_tool("A").unwrap().contains("0x41"));
        let c = complement_tool("-1", 8).unwrap();
        assert!(c.contains("补码 (Two's Complement): 11111111"));
        let ip = ipcalc_tool("192.168.1.10/24").unwrap();
        assert!(ip.contains("网络地址: 192.168.1.0") && ip.contains("广播地址: 192.168.1.255"));
        let dec = armhex_tool("E0800000", false).unwrap();
        assert!(dec.contains("ADD") && dec.contains("R0, R0, R0"), "{}", dec);
        let enc = armhex_tool("MOV R0, #0", true).unwrap();
        assert!(enc.contains("E3A00000"), "{}", enc);
        let dec_mov = armhex_tool("E3A00000", false).unwrap();
        assert!(dec_mov.contains("MOV") && dec_mov.contains("#0"), "{}", dec_mov);
        assert!(armhex_tool("ADD R1, R2, #0x10", true).unwrap().contains("E2821010"));
        assert!(armhex_tool("MOVEQ R0, #0", true).unwrap().contains("03A00000"));
        assert!(armhex_tool("NOP", true).unwrap().contains("E1A00000"));
        let tm = timecalc_tool("add", "2026-01-01,10,days", false).unwrap();
        assert!(tm.contains("2026-01-11"), "{}", tm);
        let cron = crontab_tool("*/5 * * * *").unwrap();
        assert!(cron.contains("每 5 分钟") && cron.matches("\n").count() >= 11, "{}", cron);
    }
    #[test]
    fn serialization_text_calc_loan_barcode_image_smoke() {
        let json = r#"{"name":"张三","age":30,"tags":["a","b"],"nested":{"ok":true}}"#;
        let xml = json_to_xml(json).unwrap();
        assert!(xml.contains("<name>张三</name>") && xml.contains("<tag>a</tag>"), "{}", xml);
        let back_xml: Value = serde_json::from_str(&xml_to_json(&xml).unwrap()).unwrap();
        assert_eq!(back_xml["root"]["name"].as_str(), Some("张三"));
        assert_eq!(back_xml["root"]["tag"][1].as_str(), Some("b"));
        let php = json_to_php_array(json).unwrap();
        assert!(php.contains("'name' => '张三'"), "{}", php);
        let back_php: Value = serde_json::from_str(&php_array_to_json(&php).unwrap()).unwrap();
        let orig: Value = serde_json::from_str(json).unwrap();
        assert_eq!(back_php, orig);
        let ser = php_serialize(json).unwrap();
        let back_ser: Value = serde_json::from_str(&php_unserialize(&ser).unwrap()).unwrap();
        assert_eq!(back_ser, orig);
        let props = json_to_properties(json).unwrap();
        assert!(props.contains("nested.ok=true") && props.contains("tags[1]=b"), "{}", props);
        let back_props: Value = serde_json::from_str(&properties_to_json(&props).unwrap()).unwrap();
        assert_eq!(back_props["age"], 30);
        assert_eq!(back_props["nested"]["ok"], true);
        let yaml = json_to_yaml(json).unwrap();
        let back_yaml: Value = serde_json::from_str(&yaml_to_json(&yaml).unwrap()).unwrap();
        assert_eq!(back_yaml, orig);
        assert_eq!(format_code_tool("{\"a\":1,\"b\":[2]}", "json", 2, true).unwrap(), "{\"a\":1,\"b\":[2]}");
        assert_eq!(text_transform_tool("hello world", "camel").unwrap(), "helloWorld");
        assert_eq!(text_transform_tool("helloWorld__test", "snake").unwrap(), "hello_world_test");
        assert_eq!(text_transform_tool("你好，世界！", "cn2en").unwrap(), "你好,世界!");
        assert_eq!(calc_expr("1+2*3").unwrap(), "7");
        assert_eq!(calc_expr("(1+2)*3^2").unwrap(), "27");
        assert_eq!(calc_expr("0.1+0.2").unwrap(), "0.3");
        assert_eq!(calc_expr("sqrt(16)+5!").unwrap(), "124");
        assert!(calc_expr("1/0").unwrap() == "Infinity");
        let rnd = random_tool("", "8,3,UD,", false, false).unwrap();
        assert_eq!(rnd.lines().count(), 3);
        assert!(rnd.lines().all(|l| l.chars().count() == 8));
        assert!(random_tool("", "12,1,D,", false, true).is_err());
        let loan = loan_calc_tool(r#"{"amount":100000,"rate":4.2,"years":30,"method":"equalPI","paidMonths":12,"plan":[{"year":1,"amount":20000,"strategy":"shorten"}]}"#).unwrap();
        assert!(loan.contains("等额本息") && loan.contains("省息") && loan.contains("第2年"), "{}", loan);
        let qr = generate_graphic("HELLO", "QR,128,M").unwrap();
        assert_eq!(qr.kind, GraphicKind::Qr);
        assert!(qr.modules.len() >= 21 && qr.modules.len() == qr.modules[0].len());
        let bc = generate_graphic("123456", "CODE128").unwrap();
        assert!(bc.bits.len() == 121, "len={} {}", bc.bits.len(), bc.bits);
        let ean = generate_graphic("590123412345", "EAN13").unwrap();
        assert!(ean.bits.len() == 115 && ean.label.contains("5901234123457"), "{}", ean.label);
        let c39 = generate_graphic("ABC-123", "CODE39").unwrap();
        assert!(!c39.bits.is_empty() && c39.bits.chars().all(|c| c == '0' || c == '1'));
        let codabar = generate_graphic("12345", "CODABAR").unwrap();
        assert!(!codabar.bits.is_empty());
        let itf = generate_graphic("123456", "ITF").unwrap();
        assert!(itf.bits.starts_with("00000000001010") && itf.bits.ends_with("111010000000000"));
        // 图像处理
        let dir = std::env::temp_dir().join(format!("st-lite-img-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("sample.png");
        let img = image::GrayImage::from_pixel(20, 10, image::Luma([120u8]));
        img.save(&src).unwrap();
        let out = image_process(&src.to_string_lossy(), "10x5,png,80").unwrap();
        assert!(out.contains("原尺寸：20×10") && out.contains("输出尺寸：10×5"), "{}", out);
        assert!(dir.join("sample_lite.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
        // HTML → Markdown
        let md = html_to_markdown_html(r#"<h1>标题</h1><p>你好 <b>世界</b> <a href="https://example.com">链接</a></p><ul><li>一</li><li>二</li></ul>"#);
        assert!(md.contains("# 标题") && md.contains("**世界**") && md.contains("[链接](https://example.com)") && md.contains("- 一"), "{}", md);
    }

    #[test]
    fn legacy_des_and_rabbit_vectors() {
        let kd = "0123456789abcdef";
        let ct_hex = encrypt_legacy_tool("0123456789abcdef", kd, "DES-ECB", false, true).unwrap();
        assert!(ct_hex.to_lowercase().starts_with("fece28f58618b10a"), "{}", ct_hex);
        let pt = encrypt_legacy_tool(&ct_hex, kd, "DES-ECB", true, true).unwrap();
        assert_eq!(pt, "0123456789abcdef");
        let kd3 = "0123456789abcdeffedcba98765432100123456789abcdef";
        let ct3 = encrypt_legacy_tool("0123456789abcdef", kd3, "3DES-ECB", false, true).unwrap();
        assert!(ct3.to_lowercase().starts_with("3bfd3355a8582f5eb2c7b637b2807225"), "{}", ct3);
        let pt3 = encrypt_legacy_tool(&ct3, kd3, "3DES-ECB", true, true).unwrap();
        assert_eq!(pt3, "0123456789abcdef");
        // Rabbit 往返
        let node_c = "U2FsdGVkX18BAgMEBQYHCC4hci3orbpSFQR6rA==";
        let node_dec = rabbit_tool(node_c, "passphrase", "", true, false).unwrap();
        assert_eq!(node_dec, "hello rabbit");
        let rb = rabbit_tool("hello rabbit 中文", "passphrase", "", false, false).unwrap();
        let plain = rabbit_tool(&rb, "passphrase", "", true, false).unwrap();
        assert_eq!(plain, "hello rabbit 中文");
        let rb_hex = rabbit_tool("hello rabbit", "passphrase", "", false, true).unwrap();
        assert_eq!(rabbit_tool(&rb_hex, "passphrase", "", true, true).unwrap(), "hello rabbit");
    }

    #[test]
    fn sm2_roundtrip_and_wire_compat() {
        let (pubk, privk) = sm2_generate_key_pair().unwrap();
        assert!(pubk.starts_with("04") && pubk.len() == 130 && privk.len() == 64);
        let keys = format!("{}\n{}", pubk, privk);
        let ct_b64 = sm2_tool("hello SM2 中文测试", &keys, false, "", false).unwrap();
        let pt = sm2_tool(&ct_b64, &keys, true, "", false).unwrap();
        assert_eq!(pt, "hello SM2 中文测试");
        let ct_old = sm2_tool("legacy order", &keys, false, "c1c2c3 no04", true).unwrap();
        assert_eq!(sm2_tool(&ct_old, &keys, true, "c1c2c3 no04", true).unwrap(), "legacy order");
        // 与 sm-crypto（Node）交叉验证：私钥 d=1 对应公钥为基点 G
        let priv1 = "00".repeat(31) + "01";
        let node_c1 = "19f9ce003d95171a354d171fc49386c777b14f2ec137e9b4ad62f99ed113d46ae8bfe4aa2ef4999e1b67446a14510f3642248f94bddc39042046ba145ba26327320c715918380722ad3798e520541123b286d547369079883818062366a00e6e1c3132d05314dcc1b8d5cb";
        assert_eq!(sm2_tool(node_c1, &priv1, true, "no04", true).unwrap(), "cross-check");
        let node_c0 = "9907003b763c094e84c14eac9a12f04d901447c35b9d485817e65dce12257fca41433f0a2ca3ae0b89bf1a810e61753988238efb2c832d463e216e6d059bcc5173eb87d2bf10c78a190333d5b164b2d3580c1446d9e38837b414508dfbc05cfef12d160ca95de62bed725b8a3ecaf1";
        assert_eq!(sm2_tool(node_c0, &priv1, true, "c1c2c3 no04", true).unwrap(), "old-order-check");
    }

    #[test]
    fn rsa_keygen_and_roundtrip() {
        let (pubpem, privpem) = rsa_generate_key_pair().unwrap();
        assert!(pubpem.starts_with("-----BEGIN PUBLIC KEY-----"), "SPKI header required: {}", pubpem.lines().next().unwrap_or(""));
        assert!(privpem.starts_with("-----BEGIN RSA PRIVATE KEY-----"), "PKCS#1 private header required");
        let comb = format!("{}\n{}", pubpem, privpem);
        let ct = rsa_tool("hello RSA 中文", &comb, false, "", false).unwrap();
        assert_eq!(rsa_tool(&ct, &comb, true, "", false).unwrap(), "hello RSA 中文");
        let cth = rsa_tool("hex route", &comb, false, "", true).unwrap();
        assert_eq!(rsa_tool(&cth, &comb, true, "", true).unwrap(), "hex route");
    }

    #[test]
    fn crypto_openapi_smpacket_truth() {
        let key = "000102030405060708090a0b0c0d0e0f";
        let iv = "101112131415161718191a1b1c1d1e1f";
        // AES-128-ECB/CBC（真值来自 openssl enc -aes-128-ecb/-cbc）
        assert_eq!(encrypt_tool("Hello World", key, "AES-ECB", false, true).unwrap(), "7dac0ef1c64ed14497730815a8ac4e84");
        assert_eq!(encrypt_tool("7dac0ef1c64ed14497730815a8ac4e84", key, "AES-ECB", true, true).unwrap(), "Hello World");
        assert_eq!(encrypt_tool("Hello World", &format!("{}\n{}", key, iv), "AES-CBC", false, true).unwrap(), "837b064e9869328b99eeece694813aae");
        assert_eq!(encrypt_tool("837b064e9869328b99eeece694813aae", &format!("{}\n{}", key, iv), "AES-CBC", true, true).unwrap(), "Hello World");
        let k256 = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
        assert_eq!(encrypt_tool("Hello World", k256, "AES-ECB", false, true).unwrap(), "f2dcf99e1f76190cea379a3bdd855712");
        assert_eq!(encrypt_tool("f2dcf99e1f76190cea379a3bdd855712", k256, "AES-ECB", true, true).unwrap(), "Hello World");
        // SM4-ECB/CBC（真值来自 openssl enc -sm4-ecb/-cbc 与 sm-crypto）
        assert_eq!(encrypt_tool("Hello World", key, "SM4-ECB", false, true).unwrap(), "4a06f7f1ea2d1868a017a6730d277694");
        assert_eq!(encrypt_tool("4a06f7f1ea2d1868a017a6730d277694", key, "SM4-ECB", true, true).unwrap(), "Hello World");
        assert_eq!(encrypt_tool("Hello World", &format!("{}\n{}", key, iv), "SM4-CBC", false, true).unwrap(), "2b30dd6f3247427df2fce0ec3fb37c10");
        assert_eq!(encrypt_tool("2b30dd6f3247427df2fce0ec3fb37c10", &format!("{}\n{}", key, iv), "SM4-CBC", true, true).unwrap(), "Hello World");
        // RC4
        assert_eq!(encrypt_tool("Plaintext", "Key", "RC4", false, true).unwrap(), "bbf316e8d940af0ad3");
        assert_eq!(encrypt_tool("bbf316e8d940af0ad3", "Key", "RC4", true, true).unwrap(), "Plaintext");
        // DES / 3DES ECB + CBC（CBC 真值来自 openssl enc -des-cbc / -des-ede3-cbc）
        let desk = "0123456789abcdef";
        let des_iv = "1011121314151617";
        assert_eq!(encrypt_legacy_tool("Hello World", &format!("{}\n{}", desk, des_iv), "DES-CBC", false, true).unwrap(), "422164cc47a76a228eb1a4d301f6c10b");
        assert_eq!(encrypt_legacy_tool("422164cc47a76a228eb1a4d301f6c10b", &format!("{}\n{}", desk, des_iv), "DES-CBC", true, true).unwrap(), "Hello World");
        let tdesk = "0123456789abcdeffedcba98765432100123456789abcdef";
        assert_eq!(encrypt_legacy_tool("Hello World", &format!("{}\n{}", tdesk, des_iv), "3DES-CBC", false, true).unwrap(), "3567234a5afdf7f76e51385a7c6a31cf");
        assert_eq!(encrypt_legacy_tool("3567234a5afdf7f76e51385a7c6a31cf", &format!("{}\n{}", tdesk, des_iv), "3DES-CBC", true, true).unwrap(), "Hello World");
        assert!(encrypt_legacy_tool("Hello World", "0123", "DES-ECB", false, true).is_err());
        assert!(encrypt_tool("x", "1234", "AES-ECB", false, true).is_err());
        assert!(encrypt_tool("x", key, "BCRYPT", false, true).unwrap_err().contains("不支持"));
        // OpenAPI 签名/验签/AES-ECB 字段加解密
        let obj = r#"{"partnerId":"C1740965852","outTradeNo":"VQ1","faceValue":10,"buyCount":2}"#;
        let sign = openapi_tool("sign", obj, "k").unwrap();
        assert!(sign.contains("buyCount=2&faceValue=10&outTradeNo=VQ1&partnerId=C1740965852"), "{}", sign);
        assert!(sign.contains("31e060b2b1af3b4c8af1cdb7556bd02d"), "{}", sign);
        let good_resp = r#"{"code":0,"data":{"orderNo":"VQ1","status":"OK"},"msg":"","sign":"5ec7672be49908188ccf69a65615abee"}"#;
        let verify = openapi_tool("verify", good_resp, "k").unwrap();
        assert!(verify.contains("✅ 验签通过"), "{}", verify);
        let bad_resp = r#"{"code":0,"data":{"orderNo":"VQ1","status":"OK"},"msg":"","sign":"x"}"#;
        assert!(openapi_tool("verify", bad_resp, "k").unwrap().contains("❌ 验签失败"));
        assert!(openapi_tool("verify", r#"{"code":0}"#, "k").is_err());
        let aes_key = "238be0efdc748197317021efdbc9ecde";
        assert_eq!(openapi_tool("aes-encrypt", "13800000000", aes_key).unwrap(), "/T7IcquR2VtRpr1T0G52WA==");
        assert_eq!(openapi_tool("aes-decrypt", "/T7IcquR2VtRpr1T0G52WA==", aes_key).unwrap(), "13800000000");
        assert!(openapi_tool("aes-decrypt", "/T7IcquR2VtRpr1T0G52WA==", "00112233445566778899aabbccddeeff").is_err());
        // 国密报文：加密信封、解密/验签、仅 secret 跳过验签、签名/验签、Web SM4 PKCS7
        let secret = "00112233445566778899aabbccddeeff";
        let keys = format!("{}\nsignkey", secret);
        let env = r#"{"biz_content":"35474249A1C65E9C53B46F9236D43636DF441FD94E44AB0BEA8E0CAC1DCCA30E9D3A12EE2806F42F960495CEC6444019","charset":"UTF-8","encrypt_type":"SM4","method":"api.xxx","org_code":"1000000001","request_id":"7484de8b-f4bf-472e-afa8-4e433906a3d1","sign_type":"SM3","time_stamp":"1788714000819","sign":"32EF151D0515EA9D045D8E2E25A45A19C52E98C69CEB4AF24741AC06C14FFE54"}"#;
        let dec = smpacket_tool("decrypt", env, &keys).unwrap();
        assert!(dec.contains("{\"orderNo\":\"202609070001\",\"amt\":1}"), "{}", dec);
        assert!(dec.contains("✅ 验签通过"), "{}", dec);
        let dec_no_key = smpacket_tool("decrypt", env, secret).unwrap();
        assert!(dec_no_key.contains("未填写签名密钥 key，已跳过验签"), "{}", dec_no_key);
        let signed = smpacket_tool("sign", env, "signkey").unwrap();
        assert!(signed.contains("✅ 验签通过") && signed.contains("32EF151D0515EA9D045D8E2E25A45A19C52E98C69CEB4AF24741AC06C14FFE54"), "{}", signed);
        let no_sign = smpacket_tool("sign", env.replace(",\"sign\":\"32EF151D0515EA9D045D8E2E25A45A19C52E98C69CEB4AF24741AC06C14FFE54\"", "").as_str(), "signkey").unwrap();
        assert!(no_sign.contains("SM3 签名: 32EF151D0515EA9D045D8E2E25A45A19C52E98C69CEB4AF24741AC06C14FFE54"), "{}", no_sign);
        assert_eq!(smpacket_tool("web-encrypt", r#"{"a":1}"#, "0123456789abcdef\n").unwrap(), "b530431ba319d61616353194c688691f");
        assert_eq!(smpacket_tool("web-decrypt", "b530431ba319d61616353194c688691f", "0123456789abcdef\n").unwrap(), r#"{"a":1}"#);
        assert!(smpacket_tool("web-encrypt", "x", "short").is_err());
        assert!(smpacket_tool("encrypt", "x", "abcd\nsignkey").is_err());
        let made = smpacket_tool("encrypt", r#"{"orderNo":"202609070001","amt":1}"#, &keys).unwrap();
        let env2: Value = serde_json::from_str(&made).unwrap();
        assert!(env2.get("sign").and_then(|v| v.as_str()).is_some());
        let dec2 = smpacket_tool("decrypt", &made, &keys).unwrap();
        assert!(dec2.contains("✅ 验签通过") && dec2.contains("{\"orderNo\":\"202609070001\",\"amt\":1}"), "{}", dec2);
        let long_secret = format!("{}ffffff", secret);
        let dec_trunc = smpacket_tool("decrypt", env, &format!("{}\nsignkey", long_secret)).unwrap();
        assert!(dec_trunc.contains("{\"orderNo\":\"202609070001\",\"amt\":1}"), "{}", dec_trunc);
    }

    #[test]
    fn serialization_codeformat_text_pinyin_truth() {
        let json = r#"{"name":"张三","age":30,"tags":["a","b"],"nested":{"ok":true}}"#;
        let ser = php_serialize(json).unwrap();
        assert_eq!(ser, r#"a:4:{s:4:"name";s:6:"张三";s:3:"age";i:30;s:4:"tags";a:2:{i:0;s:1:"a";i:1;s:1:"b";}s:6:"nested";a:1:{s:2:"ok";b:1;}}"#);
        let orig: Value = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&php_unserialize(&ser).unwrap()).unwrap(), orig);
        let real = php_unserialize(r#"a:2:{s:4:"name";s:6:"张三";s:3:"age";i:30;}"#).unwrap();
        let realv: Value = serde_json::from_str(&real).unwrap();
        assert_eq!(realv["name"], "张三");
        assert_eq!(realv["age"], 30);
        assert!(php_unserialize("garbage").is_err());
        // XML 数组标签（tags→tag，status 不能被去复数成 statu）
        let xml = json_to_xml(json).unwrap();
        assert!(xml.contains("<name>张三</name>") && xml.contains("<tag>a</tag>") && xml.contains("<tag>b</tag>"), "{}", xml);
        let xml2 = json_to_xml(r#"{"status":["a","b"]}"#).unwrap();
        assert!(xml2.contains("<status>a</status>") && xml2.contains("<status>b</status>") && !xml2.contains("<statu>"), "{}", xml2);
        let back_xml: Value = serde_json::from_str(&xml_to_json(&xml).unwrap()).unwrap();
        assert_eq!(back_xml["root"]["nested"]["ok"], "true");
        assert!(xml_to_json("<a><b></a>").is_err());
        // YAML / PHP Array / Properties 往返
        let yaml = json_to_yaml(json).unwrap();
        let back_yaml: Value = serde_json::from_str(&yaml_to_json(&yaml).unwrap()).unwrap();
        assert_eq!(back_yaml, orig);
        let php = json_to_php_array(json).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&php_array_to_json(&php).unwrap()).unwrap(), orig);
        assert!(php_array_to_json("not php array").is_err());
        let props = json_to_properties(r#"{"m":[[1,2],[3,4]],"s":"x"}"#).unwrap();
        assert_eq!(props, "m[0][0]=1\nm[0][1]=2\nm[1][0]=3\nm[1][1]=4\ns=x");
        let back_props: Value = serde_json::from_str(&properties_to_json("name=demo\nage=30\nnested.ok=true\ntags[0]=a\ntags[1]=b").unwrap()).unwrap();
        assert_eq!(back_props["nested"]["ok"], true);
        assert_eq!(back_props["tags"][1], "b");
        // 代码格式化 / 压缩
        assert_eq!(format_code_tool(r#"{"a":1,"b":[2]}"#, "json", 4, false).unwrap(),
            "{\n    \"a\": 1,\n    \"b\": [\n        2\n    ]\n}");
        assert_eq!(format_code_tool(r#"{"a":1,"b":[2]}"#, "json", 4, true).unwrap(), r#"{"a":1,"b":[2]}"#);
        assert_eq!(format_code_tool("function a() { var s = \"a  b\"; // c\n return s; }", "js", 4, true).unwrap(),
            "function a(){var s=\"a  b\";return s;}");
        let sql = format_code_tool("select a,b from t where x=1", "sql", 2, false).unwrap();
        assert!(sql.to_uppercase().contains("SELECT") && sql.contains('\n'), "{}", sql);
        assert_eq!(format_code_tool("select  a\nfrom t", "sql", 2, true).unwrap(), "select a from t");
        assert_eq!(format_code_tool("a:  1", "yaml", 2, false).unwrap(), "a: 1");
        assert!(format_code_tool("# 标题\n正文", "markdown", 2, false).unwrap().contains("# 标题"));
        assert!(format_code_tool("", "js", 4, false).is_err());
        // 正则替换 $1 / 多行
        let rep = regex_tool(r"(\d+)", "a12 b34", "", Some("[$1]")).unwrap();
        assert_eq!(rep, "替换结果:\na[12] b[34]");
        let mline = regex_tool("^b", "a\nb", "m", None).unwrap();
        assert!(mline.contains("命中 1 处"), "{}", mline);
        assert!(regex_tool("[", "x", "", None).is_err());
        // 文本处理
        assert_eq!(text_transform_tool("hello world_TEST-case", "title").unwrap(), "Hello World_TEST-Case");
        assert_eq!(text_transform_tool("hello world", "camel").unwrap(), "helloWorld");
        assert_eq!(text_transform_tool("helloWorld__test", "snake").unwrap(), "hello_world_test");
        assert_eq!(text_transform_tool("hello", "alternating").unwrap(), "hElLo");
        assert_eq!(text_transform_tool("Hello", "inverse").unwrap(), "hELLO");
        assert_eq!(text_transform_tool("你好，世界！", "cn2en").unwrap(), "你好,世界!");
        assert_eq!(text_transform_tool("你好,世界!", "en2cn").unwrap(), "你好，世界！");
        assert_eq!(text_transform_tool("a\nb\na", "dedup").unwrap(), "a\nb");
        assert_eq!(text_transform_tool("b\na\nc", "sort").unwrap(), "a\nb\nc");
        assert_eq!(text_transform_tool("b\na\nc", "sort_desc").unwrap(), "c\nb\na");
        assert_eq!(text_transform_tool("a\nb\nc", "reverse_lines").unwrap(), "c\nb\na");
        assert_eq!(text_transform_tool("  a  \n\n b ", "remove_empty").unwrap(), "  a  \n b ");
        assert_eq!(text_transform_tool("a\nb", "add_line_numbers").unwrap(), "   1  a\n   2  b");
        assert_eq!(text_transform_tool("   1  a\n   2  b", "remove_line_numbers").unwrap(), "a\nb");
        assert_eq!(text_transform_tool("abc😀", "reverse").unwrap(), "😀cba");
        assert_eq!(text_transform_tool("a\nb", "merge_lines").unwrap(), "a b");
        assert_eq!(text_transform_tool("a, b,c", "split_comma").unwrap(), "a\nb\nc");
        assert_eq!(text_transform_tool("a b a c", "unique_words").unwrap(), "a b c");
        let stats = text_transform_tool("hello 你好 hello", "stats").unwrap();
        assert!(stats.contains("字节数: 18") && stats.contains("中文字符: 2"), "{}", stats);
        let sh = text_transform_tool("a\nb\nc\nd", "shuffle").unwrap();
        let mut shl: Vec<&str> = sh.lines().collect(); shl.sort(); assert_eq!(shl, vec!["a","b","c","d"]);
        // 拼音（词组多音字 + 分隔符 + 声调）
        assert_eq!(pinyin_convert("重庆银行", "tone", " ").unwrap(), "chóng qìng yín háng");
        assert_eq!(pinyin_convert("长城", "tone", " ").unwrap(), "cháng chéng");
        assert_eq!(pinyin_convert("音乐", "tone", " ").unwrap(), "yīn yuè");
        assert_eq!(pinyin_convert("重庆银行", "notone", ",").unwrap(), "chong,qing,yin,hang");
        assert_eq!(pinyin_convert("你好世界", "initials", "").unwrap(), "nhsj");
        assert_eq!(pinyin_convert("重庆银行", "tone", "-").unwrap(), "chóng-qìng-yín-háng");
        assert_eq!(strip_tone("cháng qìng"), "chang qing");
        assert_eq!(pinyin_convert("A1中", "notone", "").unwrap(), "A1zhong");
        assert!(pinyin_convert("  ", "tone", " ").is_err());
    }

    #[test]
    fn calc_random_uuid_ip_time_cron_unit_complement_ascii_boundary_truth() {
        // 计算器
        assert_eq!(calc_expr("50%").unwrap(), "0.5");
        assert_eq!(calc_expr("10%3").unwrap(), "1");
        assert_eq!(calc_expr("200*10%").unwrap(), "20");
        assert_eq!(calc_expr("sin(pi/2)").unwrap(), "1");
        assert_eq!(calc_expr("cos(0)").unwrap(), "1");
        assert_eq!(calc_expr("log(100)").unwrap(), "2");
        assert_eq!(calc_expr("ln(e)").unwrap(), "1");
        assert_eq!(calc_expr("abs(-3)").unwrap(), "3");
        assert_eq!(calc_expr("floor(2.9)").unwrap(), "2");
        assert_eq!(calc_expr("ceil(1.1)").unwrap(), "2");
        assert_eq!(calc_expr("round(2.5)").unwrap(), "3");
        assert_eq!(calc_expr("5!").unwrap(), "120");
        assert_eq!(calc_expr("2^10").unwrap(), "1024");
        assert_eq!(calc_expr("inv(4)").unwrap(), "0.25");
        assert_eq!(calc_expr("square(5)").unwrap(), "25");
        assert_eq!(calc_expr("cube(3)").unwrap(), "27");
        assert_eq!(calc_expr("pi()").unwrap(), "3.14159265359");
        assert_eq!(calc_expr("e()").unwrap(), "2.71828182846");
        assert_eq!(calc_expr("2e3").unwrap(), "2000");
        assert!(calc_expr("1+").is_err());
        assert!(calc_expr("(1+2").is_err());
        assert!(calc_expr("foo(1)").is_err());
        assert!(calc_expr("fact(-1)").is_err());
        // 随机 / UUID
        let rnd = random_tool("", "8,3,UD,", false, false).unwrap();
        assert_eq!(rnd.lines().count(), 3);
        assert!(rnd.lines().all(|l| l.chars().count() == 8 && l.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())));
        let rnd2 = random_tool("", "50,1,ULD", true, false).unwrap();
        assert_eq!(rnd2.chars().count(), 50);
        assert!(rnd2.chars().all(|c| !"0O1lI|".contains(c)));
        let rnd3 = random_tool("", "10,1,UD,", false, true).unwrap();
        assert_eq!(rnd3.chars().count(), 10);
        let uniq: std::collections::HashSet<char> = rnd3.chars().collect();
        assert_eq!(uniq.len(), 10);
        assert!(random_tool("", "20,1,D,", false, true).is_err());
        let rnd4 = random_tool("ab", "4,2,U,;", false, false).unwrap();
        assert_eq!(rnd4.split(';').count(), 2);
        assert!(rnd4.split(';').all(|p| p.chars().count() == 4 && p.chars().all(|c| c.is_ascii_uppercase() || c == 'a' || c == 'b')));
        assert!(random_tool("", "4,1,Z,", false, false).is_err());
        let u1 = uuid_tool(2, false, false).unwrap();
        let lines: Vec<&str> = u1.lines().collect();
        assert_eq!(lines.len(), 2);
        for l in &lines {
            assert_eq!(l.len(), 36);
            assert_eq!(&l[14..15], "4");
            assert!(matches!(&l[19..20], "8" | "9" | "a" | "b"), "{}", l);
        }
        let u2 = uuid_tool(1, true, true).unwrap();
        assert_eq!(u2.len(), 32);
        assert_eq!(&u2[12..13], "4");
        assert!(matches!(&u2[16..17], "8" | "9" | "A" | "B"), "{}", u2);
        assert!(uuid_tool(0, false, false).is_err());
        assert!(uuid_tool(101, false, false).is_err());
        // IP 计算
        let ip = ipcalc_tool("192.168.1.10/24").unwrap();
        assert!(ip.contains("子网掩码: 255.255.255.0") && ip.contains("网络地址: 192.168.1.0") && ip.contains("广播地址: 192.168.1.255") && ip.contains("可用主机数: 254"), "{}", ip);
        assert!(ip.contains("首个可用 IP: 192.168.1.1") && ip.contains("末个可用 IP: 192.168.1.254"));
        let ip30 = ipcalc_tool("10.0.0.5/30").unwrap();
        assert!(ip30.contains("网络地址: 10.0.0.4") && ip30.contains("广播地址: 10.0.0.7") && ip30.contains("可用主机数: 2"), "{}", ip30);
        assert!(ip30.contains("首个可用 IP: 10.0.0.5") && ip30.contains("末个可用 IP: 10.0.0.6"));
        let ip31 = ipcalc_tool("192.168.1.0/31").unwrap();
        assert!(ip31.contains("可用主机数: 2") && ip31.contains("网络地址: 192.168.1.0") && ip31.contains("广播地址: 192.168.1.1"), "{}", ip31);
        let ip32 = ipcalc_tool("192.168.1.5/32").unwrap();
        assert!(ip32.contains("可用主机数: 1") && ip32.contains("网络地址: 192.168.1.5"), "{}", ip32);
        assert!(ipcalc_tool("10.1.2.3").unwrap().contains("CIDR: /8"));
        assert!(ipcalc_tool("172.16.0.1").unwrap().contains("CIDR: /16"));
        assert!(ipcalc_tool("192.168.1.1").unwrap().contains("CIDR: /24"));
        assert!(ipcalc_tool("").is_err());
        assert!(ipcalc_tool("999.1.1.1/24").is_err());
        assert!(ipcalc_tool("1.2.3/24").is_err());
        assert!(ipcalc_tool("1.2.3.4/33").is_err());
        assert!(ipcalc_tool("1.2.3.4/abc").is_err());
        // 时间计算 / 工作日 / 时间戳
        assert!(timecalc_tool("add", "2026-01-01,10,days", false).unwrap().contains("2026-01-11"));
        assert!(timecalc_tool("add", "2026-01-01,10,days", true).unwrap().contains("2025-12-22"));
        assert!(timecalc_tool("add", "2026-01-31,1,months", false).unwrap().contains("2026-02-28"));
        assert!(timecalc_tool("add", "2024-02-29,1,years", false).unwrap().contains("2025-02-28"));
        let diff = timecalc_tool("diff", "2026-01-01,2026-12-31", false).unwrap();
        assert!(diff.contains("天数: 364 天") && diff.contains("周数: 52 周 0 天") && diff.contains("月数: 约 11 个月"), "{}", diff);
        let wd = timecalc_tool("workday", "2026-01-01,3", false).unwrap();
        assert!(wd.contains("2026-01-06") && wd.contains("星期二"), "{}", wd);
        let wd_sub = timecalc_tool("workday", "2026-01-01,1", true).unwrap();
        assert!(wd_sub.contains("2025-12-31") && wd_sub.contains("星期三"), "{}", wd_sub);
        let wd_weekend = timecalc_tool("workday", "2026-01-03,1", false).unwrap();
        assert!(wd_weekend.contains("2026-01-05") && wd_weekend.contains("星期一"), "{}", wd_weekend);
        assert!(timecalc_tool("add", "bad", false).is_err());
        assert!(timecalc_tool("unknown", "2026-01-01", false).is_err());
        // Cron 描述 + 周日=7 + dom/dow AND 语义 + 范围校验
        let cron = crontab_tool("*/5 * * * *").unwrap();
        assert!(cron.contains("每 5 分钟") && cron.matches("\n").count() >= 11, "{}", cron);
        let cron_sun = crontab_tool("0 0 * * 7").unwrap();
        assert!(cron_sun.starts_with("周日 00:00") && cron_sun.contains("接下来 10 次执行时间"), "{}", cron_sun);
        let cron_work = crontab_tool("0 9 * * 1-5").unwrap();
        assert!(cron_work.starts_with("工作日 09:00"), "{}", cron_work);
        let cron_year = crontab_tool("0 0 1 1 *").unwrap();
        assert!(cron_year.starts_with("每年 1 月 1 日 00:00"), "{}", cron_year);
        let cron_and = crontab_tool("0 0 1 * 1").unwrap();
        assert!(cron_and.contains("每月 1 日且周一 00:00"), "{}", cron_and);
        assert!(crontab_tool("0 0 * * 8").is_err());
        assert!(crontab_tool("60 * * * *").is_err());
        assert!(crontab_tool("* * *").is_err());
        // 单位换算
        assert!(unit_convert("1", "m>km").unwrap().contains("0.001 km") && unit_convert("1", "m>km").unwrap().contains("毫米 (mm): 1000"));
        assert!(unit_convert("1", "m/s>km/h").unwrap().contains("3.6 km/h"));
        assert!(unit_convert("1", "ms>kmh").unwrap().contains("3.6 kmh"));
        assert!(unit_convert("1", "lb>oz").unwrap().contains("16 oz"));
        assert!(unit_convert("100", "C>F").unwrap().contains("212 F"));
        assert!(unit_convert("32", "F>C").unwrap().contains("0 C"));
        assert!(unit_convert("0", "K>C").unwrap().contains("-273.15 C"));
        assert!(unit_convert("1", "GB>MiB").unwrap().contains("953.6743164 MiB"));
        assert!(unit_convert("1", "GiB>MB").unwrap().contains("1073.741824 MB"));
        assert!(unit_convert("180", "deg>rad").unwrap().contains("3.141592654 rad"));
        assert!(unit_convert("1", "ly>m").unwrap().contains("9.460730e15"));
        assert!(unit_convert("1", "m>kg").is_err());
        assert!(unit_convert("x", "m>km").is_err());
        assert!(unit_convert("1", "").is_err());
        // 原码/反码/补码
        let c8 = complement_tool("-1", 8).unwrap();
        assert!(c8.contains("补码 (Two's Complement): 11111111") && c8.contains("十六进制: 0xFF") && c8.contains("无符号值: 255"), "{}", c8);
        let c8min = complement_tool("-128", 8).unwrap();
        assert!(c8min.contains("补码 (Two's Complement): 10000000") && c8min.contains("不可表示"), "{}", c8min);
        let c16 = complement_tool("32767", 16).unwrap();
        assert!(c16.contains("原码 (Sign-Magnitude): 0111111111111111") && c16.contains("十六进制: 0x7FFF"), "{}", c16);
        let c64 = complement_tool("-1", 64).unwrap();
        assert!(c64.contains("0xFFFFFFFFFFFFFFFF") && c64.contains("无符号值: 18446744073709551615"), "{}", c64);
        assert!(complement_tool("128", 8).is_err());
        assert!(complement_tool("-129", 8).is_err());
        assert!(complement_tool("1", 7).is_err());
        assert!(complement_tool("abc", 8).is_err());
        // ASCII
        let ascii = ascii_tool("A ").unwrap();
        assert!(ascii.contains("0x41") && ascii.contains("十进制: 65 32") && ascii.contains("十六进制: 0x41 0x20"), "{}", ascii);
        assert!(ascii_tool("").is_err());
        // 边界：wss 不支持、非法 ws 地址、空输入
        let err = ws_tool("wss://example.com/ws", "hi").unwrap_err();
        assert!(err.contains("暂不支持 wss://") && err.contains("TLS"), "{}", err);
        assert!(ws_tool("http://example.com", "x").unwrap_err().contains("ws://"));
        assert!(ws_tool("", "").is_err());
        assert!(html_to_md_tool("  ").is_err());
    }

    #[test]
    fn qr_barcode_image_files_truth() {
        let dir = std::env::temp_dir().join(format!("st-lite-g11-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // QR 四种容错 + 保存 PNG 可读 + 白边/黑块
        for (ecc, size) in [("L", 256u32), ("M", 256), ("Q", 128), ("H", 512)] {
            let g = generate_graphic("https://example.com/g11", &format!("QR,{},{}", size, ecc)).unwrap();
            assert_eq!(g.kind, GraphicKind::Qr);
            let n = g.modules.len();
            assert!(n >= 21 && g.modules.iter().all(|r| r.len() == n));
            // 4 模块 quiet zone 全白
            for y in 0..4 { for x in 0..n { assert!(!g.modules[y][x] && !g.modules[n-1-y][x]); } }
            for y in 0..4 { for x in 0..n { assert!(!g.modules[x][y] && !g.modules[x][n-1-y]); } }
            assert!(g.label.contains(&format!("容错 {}", ecc)), "{}", g.label);
            let path = dir.join(format!("qr_{}.png", ecc));
            let msg = save_graphic_png(&g, &path.to_string_lossy()).unwrap();
            assert!(msg.contains(&format!("{}×{}", size, size)), "{}", msg);
            let img = image::open(&path).unwrap();
            assert_eq!((img.width(), img.height()), (size, size));
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
            let gray = img.to_luma8();
            assert!(gray.iter().any(|&p| p == 0) && gray.iter().any(|&p| p == 255));
        }
        // 条形码 9 种格式内容/校验位/静区 + 全部保存 PNG 尺寸与像素
        let cases = [
            ("CODE128", "123456", "123456", Some(121usize)),
            ("CODE39", "ABC-123", "ABC-123", None),
            ("EAN13", "590123412345", "5901234123457", None),
            ("EAN8", "9638507", "96385074", None),
            ("UPC-A", "12345678901", "123456789012", None),
            ("ITF14", "1234567890123", "12345678901231", None),
            ("MSI", "123456", "123456", None),
            ("Pharmacode", "1234", "1234", None),
            ("Codabar", "12345", "12345", None),
        ];
        for (fmt, data, expect_text, expect_len) in cases {
            let g = generate_graphic(data, fmt).unwrap();
            assert_eq!(g.kind, GraphicKind::Barcode, "{}", fmt);
            assert!(g.bits.chars().all(|c| c == '0' || c == '1'), "{}", fmt);
            assert!(g.bits.starts_with("0000000000") && g.bits.ends_with("0000000000"), "{}", fmt);
            if let Some(len) = expect_len { assert_eq!(g.bits.len(), len, "{}", fmt); }
            assert!(g.label.contains(expect_text), "{} label={}", fmt, g.label);
            assert!(g.label.to_uppercase().contains(&fmt.replace('-', "-").to_uppercase()), "{}", g.label);
            let path = dir.join(format!("bc_{}.png", fmt.replace('-', "_")));
            save_graphic_png(&g, &path.to_string_lossy()).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
            let img = image::open(&path).unwrap();
            let expected_w = g.bits.len() as u32 * 2 + 32;
            assert_eq!((img.width(), img.height()), (expected_w, 144), "{}", fmt);
            let gray = img.to_luma8();
            let first_one = g.bits.chars().position(|c| c == '1').unwrap();
            let px_x = 16 + first_one as u32 * 2;
            assert_eq!(gray.get_pixel(px_x, 16 + 10).0[0], 0, "{} bar pixel", fmt);
            assert_eq!(gray.get_pixel(10, 16 + 10).0[0], 255, "{} quiet pixel", fmt);
            let first_zero = g.bits.chars().position(|c| c == '0').unwrap();
            assert_eq!(gray.get_pixel(16 + first_zero as u32 * 2, 16 + 10).0[0], 255, "{} zero pixel", fmt);
        }
        // 图像处理：5 种输出格式真实文件与尺寸
        let src = dir.join("sample.png");
        let img = image::RgbImage::from_fn(40, 20, |x, y| image::Rgb([(x * 6) as u8, (y * 12) as u8, 128]));
        img.save(&src).unwrap();
        for (opt, ext, fmt) in [
            ("20x10,png,80", "png", image::ImageFormat::Png),
            ("20x10,jpg,70", "jpg", image::ImageFormat::Jpeg),
            ("20x10,webp,80", "webp", image::ImageFormat::WebP),
            ("20x10,bmp,80", "bmp", image::ImageFormat::Bmp),
            ("20x10,gif,80", "gif", image::ImageFormat::Gif),
        ] {
            let msg = image_process(&src.to_string_lossy(), opt).unwrap();
            assert!(msg.contains("原尺寸：40×20") && msg.contains("输出尺寸：20×10"), "{}", msg);
            let out = dir.join(format!("sample_lite.{}", ext));
            assert!(out.is_file(), "{}", out.display());
            assert_eq!(image::guess_format(&std::fs::read(&out).unwrap()).unwrap(), fmt, "{}", opt);
            let o = image::open(&out).unwrap();
            assert_eq!((o.width(), o.height()), (20, 10), "{}", opt);
        }
        // 仅宽度/仅高度/仅格式/非法参数
        let msg = image_process(&src.to_string_lossy(), "jpg,50").unwrap();
        assert!(msg.contains("输出尺寸：40×20") && dir.join("sample_lite.jpg").is_file(), "{}", msg);
        assert!(image_process("", "").is_err());
        assert!(image_process(&dir.join("missing.png").to_string_lossy(), "").is_err());
        assert!(image_process(&src.to_string_lossy(), "badx10,png,80").is_err());
        assert!(image_process(&src.to_string_lossy(), "20x10,tiff,80").is_err());
        assert!(image_process(&src.to_string_lossy(), "20x10,png,101").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

}
