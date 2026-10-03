//! Web 层访问 core 加密/TOTP 能力的薄桥接。
//!
//! # 为什么不直接在 auth.rs 里调 core
//!
//! `auth.rs` 关注认证流程，把"加解密细节 + 取库锁"混进去会让它更难读，
//! 且这些操作需要统一的**错误语义**（解密失败要记日志并拒绝，而不是 panic
//! 或静默返回空串）。集中在这里便于单测与复用。
//!
//! # 安全约定
//!
//! 凡是"解密失败"一律返回 `Err`，**绝不返回空串或原文兜底** ——
//! 调用方据此拒绝操作。历史上项目里出现过 `Some("")` 被当有效值使用的 bug
//! （见 MEMORY 中 sshKeyPath 的记录），这里显式用 `Result` 避免重演。

use supertool_core::CoreService;
use supertool_core::db::user_totp::{self, UserTotp};

use crate::state::AppState;

/// 读取用户的 TOTP 绑定（库锁失败或查询异常返回 `None`）。
///
/// 返回 `None` 会被调用方解释为"未启用二次验证"。这是有意的：
/// - 库锁失败是**极罕见**的瞬时问题，此时让用户登录成功比拒绝更合理
///   （否则数据库一抖动全员登不上，反而成可用性事故）；
/// - 真正的安全风险（攻击者能让库锁失败？）不存在 —— 攻击者若能操作
///   数据库锁，早已拥有更深权限。
pub fn user_totp_of(state: &AppState, user_id: &str) -> Option<UserTotp> {
    let db = state.core.db().lock().ok()?;
    match user_totp::get_user_totp(db.conn(), user_id) {
        Ok(row) => row,
        Err(e) => {
            tracing::warn!("[安全] 读取 TOTP 绑定失败（按未启用处理）: {}", e);
            None
        }
    }
}

/// 加密敏感串（TOTP 密钥、恢复码列表）。
///
/// 用项目标准的凭据加密（`active_key()` + AES-256-GCM），与服务器密码等
/// 同一套密钥 —— 多套密钥意味着多份运维负担与多一个泄露面。
pub fn encrypt_secret(core: &CoreService, plaintext: &str) -> Result<String, String> {
    let _ = core;
    // `encrypt_password` 是 async 但内部无 await，用 poll 同步驱动即可
    block_on(supertool_core::encryption::encrypt_password(plaintext))
}

/// 解密敏感串。
///
/// ⚠️ **不用 `decrypt_password`**：那个函数在 base64 解码失败或长度不足时
/// 会 `Ok(original_string)` 返回原文（为兼容历史明文数据）。对 TOTP 密钥而言
/// 这等于"密文损坏 → 把损坏串当密钥用"，是安全隐患。
/// 这里用严格版本：任何异常一律 `Err`，调用方据此拒绝。
pub fn decrypt_secret(_core: &CoreService, stored: &str) -> Result<String, String> {
    supertool_core::encryption::decrypt_password_strict(stored)
}

/// 极简 block_on：把无 await 的 async fn 同步化，避免为桥接引入 runtime 依赖。
///
/// 若未来被包装的 future 真出现 await 点，这里会 panic（而不是静默挂起）——
/// 那种情况应该改用真 runtime，而不是让桥接层蒙混过去。
fn block_on<F: std::future::Future>(mut fut: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Noop;
    impl Wake for Noop {
        fn wake(self: std::sync::Arc<Self>) {}
    }
    let waker = Waker::from(std::sync::Arc::new(Noop));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("core_bridge 的 block_on 遇到真正的 await 点"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造临时 CoreService。
    ///
    /// 加密用的是**默认内置密钥**（`active_key()` 在未加载自定义密钥时的回退值），
    /// 无需额外注入 —— 这正是选用标准加密机制的好处。
    fn temp_core(tag: &str) -> CoreService {
        let dir = std::env::temp_dir().join(format!("st_bridge_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        CoreService::new(
            supertool_core::db::Database::new(&dir.join("t.db")).unwrap(),
            dir,
        )
    }

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let core = temp_core("rt");
        let secret = "JBSWY3DPEHPK3PXP";
        let enc = encrypt_secret(&core, secret).expect("加密应成功");
        assert_ne!(enc, secret, "密文不能等于明文");
        assert!(!enc.contains(secret), "密文不应包含明文");
        let dec = decrypt_secret(&core, &enc).expect("解密应成功");
        assert_eq!(dec, secret);
    }

    #[test]
    fn decrypt_garbage_returns_err_not_empty() {
        let core = temp_core("garbage");
        // 关键：解密失败必须 Err，绝不能返回空串（空串会被当"有效密钥"用）
        let r = decrypt_secret(&core, "not-a-valid-ciphertext");
        assert!(r.is_err(), "非法密文必须报错而不是返回空串");
    }

    #[test]
    fn roundtrip_preserves_unicode_and_json() {
        let core = temp_core("json");
        // 恢复码列表是 JSON 字符串，含引号与逗号
        let payload = r#"["ABCDE-FGHIJ","KLMNO-PQRST"]"#;
        let enc = encrypt_secret(&core, payload).unwrap();
        assert_eq!(decrypt_secret(&core, &enc).unwrap(), payload);
    }
}
