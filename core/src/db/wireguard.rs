use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::encryption::{encrypt_password_sync, try_decrypt_password};

/// 加密私钥类字段后落库（空值保持空，避免把「未填写」写成密文空串）。
///
/// WireGuard 私钥泄露 = 攻击者可冒充该节点接入内网，属高危凭据，
/// 与 SSH/DB 密码、NginxCert 的 DNS 凭据同等对待（见 CLAUDE.md 第 7 条）。
fn encrypt_secret(plain: &str) -> rusqlite::Result<String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    encrypt_password_sync(plain).map_err(|e| {
        rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(e)))
    })
}

/// 解密私钥类字段。
///
/// 用 `try_decrypt_password`：它对**明文**输入原样返回，
/// 因此历史以明文存储的旧行仍可正常读取（无需一次性迁移）。
fn decrypt_secret(stored: &str) -> String {
    if stored.is_empty() {
        return String::new();
    }
    try_decrypt_password(stored)
}

/// 可选字段版本（None / 空串都返回 None）。
fn encrypt_secret_opt(plain: Option<&str>) -> rusqlite::Result<Option<String>> {
    match plain {
        Some(v) if !v.is_empty() => Ok(Some(encrypt_secret(v)?)),
        _ => Ok(None),
    }
}

fn decrypt_secret_opt(stored: Option<String>) -> Option<String> {
    stored.map(|s| decrypt_secret(&s)).filter(|s| !s.is_empty())
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WireGuardConfig {
    pub id: String,
    pub name: String,
    #[serde(rename = "privateKey")]
    pub private_key: String,
    #[serde(rename = "publicKey")]
    pub public_key: String,
    #[serde(rename = "address")]
    pub address: String,
    #[serde(rename = "dns")]
    pub dns: Option<String>,
    #[serde(rename = "mtu")]
    pub mtu: Option<i64>,
    // Peer info
    #[serde(rename = "peerPublicKey")]
    pub peer_public_key: String,
    #[serde(rename = "peerEndpoint")]
    pub peer_endpoint: String,
    #[serde(rename = "peerAllowedIPs")]
    pub peer_allowed_ips: String,
    #[serde(rename = "peerPersistentKeepalive")]
    pub peer_persistent_keepalive: Option<i64>,
    #[serde(rename = "presharedKey")]
    pub preshared_key: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

pub fn get_all(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<WireGuardConfig>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, privateKey, publicKey, address, dns, mtu, peerPublicKey, peerEndpoint, peerAllowedIPs, peerPersistentKeepalive, presharedKey, createdAt, updatedAt FROM wireguard_configs ORDER BY name COLLATE NOCASE"
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(WireGuardConfig {
            id: row.get(0)?,
            name: row.get(1)?,
            private_key: decrypt_secret(&row.get::<_, String>(2)?),
            public_key: row.get(3)?,
            address: row.get(4)?,
            dns: row.get(5)?,
            mtu: row.get(6)?,
            peer_public_key: row.get(7)?,
            peer_endpoint: row.get(8)?,
            peer_allowed_ips: row.get(9)?,
            peer_persistent_keepalive: row.get(10)?,
            preshared_key: decrypt_secret_opt(row.get(11)?),
            created_at: row.get(12)?,
            updated_at: row.get(13)?,
        })
    })?;
    rows.collect()
}

pub fn get_by_id(
    conn: &rusqlite::Connection,
    id: &str,
) -> rusqlite::Result<Option<WireGuardConfig>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, privateKey, publicKey, address, dns, mtu, peerPublicKey, peerEndpoint, peerAllowedIPs, peerPersistentKeepalive, presharedKey, createdAt, updatedAt FROM wireguard_configs WHERE id = ?"
    )?;
    let mut rows = stmt.query_map(params![id], |row| {
        Ok(WireGuardConfig {
            id: row.get(0)?,
            name: row.get(1)?,
            private_key: decrypt_secret(&row.get::<_, String>(2)?),
            public_key: row.get(3)?,
            address: row.get(4)?,
            dns: row.get(5)?,
            mtu: row.get(6)?,
            peer_public_key: row.get(7)?,
            peer_endpoint: row.get(8)?,
            peer_allowed_ips: row.get(9)?,
            peer_persistent_keepalive: row.get(10)?,
            preshared_key: decrypt_secret_opt(row.get(11)?),
            created_at: row.get(12)?,
            updated_at: row.get(13)?,
        })
    })?;
    match rows.next() {
        Some(Ok(cfg)) => Ok(Some(cfg)),
        _ => Ok(None),
    }
}

pub fn add(
    conn: &rusqlite::Connection,
    name: &str,
    private_key: &str,
    public_key: &str,
    address: &str,
    dns: Option<&str>,
    mtu: Option<i64>,
    peer_public_key: &str,
    peer_endpoint: &str,
    peer_allowed_ips: &str,
    peer_persistent_keepalive: Option<i64>,
    preshared_key: Option<&str>,
) -> rusqlite::Result<String> {
    let id = format!("wg_{}", uuid::Uuid::new_v4().simple());
    let now = chrono::Utc::now().to_rfc3339();
    // 私钥与预共享密钥**加密后落库**（公钥/地址等非敏感字段保持明文）。
    // 读取侧对应 `decrypt_secret*`；两侧必须同时改，否则私钥会被当成密文使用。
    let enc_private = encrypt_secret(private_key)?;
    let enc_psk = encrypt_secret_opt(preshared_key)?;
    conn.execute(
        "INSERT INTO wireguard_configs (id, name, privateKey, publicKey, address, dns, mtu, peerPublicKey, peerEndpoint, peerAllowedIPs, peerPersistentKeepalive, presharedKey, createdAt, updatedAt) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![id, name, enc_private, public_key, address, dns, mtu, peer_public_key, peer_endpoint, peer_allowed_ips, peer_persistent_keepalive, enc_psk, now, now],
    )?;
    Ok(id)
}

pub fn update(
    conn: &rusqlite::Connection,
    id: &str,
    name: &str,
    private_key: &str,
    public_key: &str,
    address: &str,
    dns: Option<&str>,
    mtu: Option<i64>,
    peer_public_key: &str,
    peer_endpoint: &str,
    peer_allowed_ips: &str,
    peer_persistent_keepalive: Option<i64>,
    preshared_key: Option<&str>,
) -> rusqlite::Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    let enc_private = encrypt_secret(private_key)?;
    let enc_psk = encrypt_secret_opt(preshared_key)?;
    conn.execute(
        "UPDATE wireguard_configs SET name=?2, privateKey=?3, publicKey=?4, address=?5, dns=?6, mtu=?7, peerPublicKey=?8, peerEndpoint=?9, peerAllowedIPs=?10, peerPersistentKeepalive=?11, presharedKey=?12, updatedAt=?13 WHERE id=?1",
        params![id, name, enc_private, public_key, address, dns, mtu, peer_public_key, peer_endpoint, peer_allowed_ips, peer_persistent_keepalive, enc_psk, now],
    )?;
    Ok(())
}

pub fn delete(conn: &rusqlite::Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM wireguard_configs WHERE id = ?", params![id])?;
    Ok(())
}

#[cfg(test)]
mod secret_encryption_tests {
    //! WireGuard 私钥/预共享密钥的**落库加密**契约。
    //!
    //! 回归背景（2026-10-14 浏览器实测）：`wireguard_configs.privateKey` 曾是
    //! **明文**落库（44 字符 base64，直接可解）。对照 CLAUDE.md 第 7 条，
    //! SSH/DB 密码、NginxCert 的 15 个 DNS 凭据都加密了，唯独 WireGuard 漏了。
    //! 私钥泄露 = 攻击者可冒充该节点接入内网，属高危。
    //!
    //! 本测试锁两头：
    //!   ① 库里的字节**不能**是明文（防止写入侧回退）
    //!   ② 读回来必须**等于原始明文**（防止读取侧漏解密 —— 这比 ① 更隐蔽：
    //!      配置能存能读，只是拿到的密钥是密文，连接时才静默失败）

    use super::*;
    use rusqlite::Connection;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE wireguard_configs (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, privateKey TEXT NOT NULL,
                publicKey TEXT NOT NULL, address TEXT NOT NULL, dns TEXT, mtu INTEGER,
                peerPublicKey TEXT NOT NULL, peerEndpoint TEXT NOT NULL,
                peerAllowedIPs TEXT NOT NULL, peerPersistentKeepalive INTEGER,
                presharedKey TEXT, createdAt TEXT NOT NULL, updatedAt TEXT NOT NULL);",
        )
        .unwrap();
        c
    }

    const PRIV: &str = "iB3romsmwQMJOPUFBYqxPQqrmYCDRy/1jqfpV3ZwxBo=";
    const PSK: &str = "qF9z9VhF3mM0vQ8Xz1T2V4wS5K6J7H8G9F0D1C2B3A4=";

    #[test]
    fn private_key_is_not_stored_in_plaintext() {
        let c = mem();
        add(&c, "t", PRIV, "pub", "10.0.0.2/32", None, None, "peer", "e:1", "0.0.0.0/0", None, Some(PSK))
            .unwrap();
        let stored: String = c
            .query_row("SELECT privateKey FROM wireguard_configs", [], |r| r.get(0))
            .unwrap();
        assert_ne!(stored, PRIV, "私钥必须以密文落库，不能是明文");
        assert!(
            !stored.starts_with("iB3romsmwQMJ"),
            "私钥应被加密，实际存储开头: {}",
            &stored[..stored.len().min(20)]
        );
        let stored_psk: Option<String> = c
            .query_row("SELECT presharedKey FROM wireguard_configs", [], |r| r.get(0))
            .unwrap();
        assert_ne!(stored_psk.as_deref(), Some(PSK), "预共享密钥也必须加密");
    }

    /// 最关键的一条：读回来必须还原成**原始明文**（私钥要能直接喂给
    /// `public_key_from_private`／生成 .conf）。
    #[test]
    fn round_trip_returns_the_original_plaintext() {
        let c = mem();
        let id = add(&c, "t", PRIV, "pub", "10.0.0.2/32", None, None, "peer", "e:1", "0.0.0.0/0", None, Some(PSK)).unwrap();

        let got = get_by_id(&c, &id).unwrap().expect("应能取回");
        assert_eq!(got.private_key, PRIV, "读回的私钥必须解密还原");
        assert_eq!(got.preshared_key.as_deref(), Some(PSK), "PSK 也必须还原");

        // 还必须是能用的 base64（32 字节）—— 防止解出一堆垃圾
        use base64::Engine;
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&got.private_key)
            .expect("解出的私钥应是合法 base64");
        assert_eq!(raw.len(), 32, "X25519 私钥应为 32 字节");
    }

    /// 历史以明文存的旧行必须仍能读（否则升级即数据不可用）。
    #[test]
    fn legacy_plaintext_rows_still_readable() {
        let c = mem();
        c.execute(
            "INSERT INTO wireguard_configs (id,name,privateKey,publicKey,address,peerPublicKey,peerEndpoint,peerAllowedIPs,createdAt,updatedAt)
             VALUES ('legacy','l',?1,'pub','10.0.0.9/32','peer','e:1','0.0.0.0/0','x','x')",
            params![PRIV],
        ).unwrap();
        let got = get_by_id(&c, "legacy").unwrap().unwrap();
        assert_eq!(got.private_key, PRIV, "明文旧行应原样返回（try_decrypt_password 对明文原样返回）");
    }

    /// update 同样加密，且能读回。
    #[test]
    fn update_also_encrypts_and_round_trips() {
        let c = mem();
        let id = add(&c, "t", "old", "pub", "a", None, None, "p", "e:1", "0.0.0.0/0", None, None).unwrap();
        update(&c, &id, "t", PRIV, "pub", "a", None, None, "p", "e:1", "0.0.0.0/0", None, Some(PSK)).unwrap();

        let stored: String = c
            .query_row("SELECT privateKey FROM wireguard_configs", [], |r| r.get(0))
            .unwrap();
        assert_ne!(stored, PRIV, "update 也必须加密");
        let got = get_by_id(&c, &id).unwrap().unwrap();
        assert_eq!(got.private_key, PRIV);
        assert_eq!(got.preshared_key.as_deref(), Some(PSK));
    }
}
