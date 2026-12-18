//! LocalSend **发送侧**的传输失败诊断（纯逻辑，可单测）。
//!
//! ## 为什么要有这个模块
//!
//! 2026-12-18 用户报错：
//!
//! ```text
//! 发送失败: 连接对方失败（HTTPS 连接失败：对方 App 可能已关闭或证书指纹变了）:
//! error sending request for url (https://192.168.1.48:53317/api/localsend/v2/prepare-upload)
//! ```
//!
//! 实测定位（同一台设备、同一时刻，用 curl / openssl / 独立 reqwest 三方对照）：
//!
//! - `curl -k https://192.168.1.48:53317/api/localsend/v2/info` → 200（TLS 正常，证书是
//!   `CN = LocalSend ArkUI` 的自签名 RSA/SHA-256，`-k` 直接接受）
//! - 故障时刻 `nc -z 192.168.1.48 53317` → **端口通**（TCP 三次握手成功）
//! - 故障时刻 `openssl s_client` → **20 秒拿不到 ServerHello**；`curl -m 90` → 90 秒超时
//!
//! 也就是说：**TCP 能连上、但应用层（TLS/HTTP）完全不回应**，这是手机端 LocalSend
//! 被系统挂起（锁屏 / 切后台 / 省电）的典型形态 —— 内核仍按 backlog 接受连接，
//! 上层 App 已被冻结。此时 reqwest 的 `Display` 只有一句
//! `error sending request for url (...)`，把「连不上」「握手超时」「协议不对」全糊在一起，
//! 而旧提示又硬编码了「证书指纹变了」—— **我们根本没校验过证书**
//! （发送客户端是 `danger_accept_invalid_certs(true)`，协议规定自签证书，指纹只是标识），
//! 所以这句话永远不可能成立，属于把用户往错误方向带。
//!
//! 本模块只做两件事：**把 reqwest 错误链摊平成一行**，以及**按「TCP 是否可达 +
//! 是否超时」给出可执行的结论**。网络 I/O 仍在 `tauri/src/commands/localsend.rs`。

/// 把 `reqwest::Error` / `io::Error` 的 source 链摊平成 `a → b → c`。
///
/// reqwest 的 `Display` 只输出最外层（`error sending request for url (...)`），
/// 真正的原因（`TimedOut` / `Connection refused` / `tunnel error`）全在 `source()` 里。
/// 不摊平的话，用户和日志都看不到，历史上就是因此两次误判根因。
pub fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        let text = e.to_string();
        if !text.is_empty() && !parts.iter().any(|p| p == &text) {
            parts.push(text);
        }
        cur = e.source();
    }
    parts.join(" → ")
}

/// 发送失败的用户可读结论。
///
/// 入参全部来自调用方实测，本函数不做 I/O（因此可单测）：
///
/// - `tcp_reachable`：探测阶段 TCP 三次握手是否成功
/// - `timed_out`：失败是否属于超时（`reqwest::Error::is_timeout()`）
/// - `cause`：`error_chain()` 的输出（不是给用户看的重点，附在末尾供排查）
pub fn describe_send_failure(
    ip: &str,
    port: u16,
    scheme: &str,
    tcp_reachable: bool,
    timed_out: bool,
    cause: &str,
) -> String {
    let scheme_upper = scheme.to_ascii_uppercase();

    let head = if !tcp_reachable {
        format!(
            "连不上 {}:{} —— 对方设备不在线，或 LocalSend 没打开。\
             也可能是手机连了别的 Wi-Fi/开了热点、路由器开了 AP 隔离，或对方防火墙拦了这个端口。",
            ip, port
        )
    } else if timed_out {
        format!(
            "对方 {}:{} 端口是通的，但 {} 请求一直没回应（超时）。\
             这通常是手机端 LocalSend 被系统挂起了：锁屏、切到后台、或开了省电模式——\
             内核还会接受 TCP 连接，App 本身不处理请求。\
             请在手机上重新打开 LocalSend 并保持前台，再发一次。",
            ip, port, scheme_upper
        )
    } else {
        format!(
            "对方 {}:{} 端口是通的，但 {} 请求失败。\
             常见原因：设备列表里记录的协议/端口已过期（对方重启过，重新扫描设备即可），\
             或这个端口被别的程序占了（不是 LocalSend）。",
            ip, port, scheme_upper
        )
    };

    if cause.is_empty() {
        head
    } else {
        format!("{}\n底层错误：{}", head, cause)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// source 链必须全部摊平，且重复文案去重。
    #[test]
    fn error_chain_flattens_sources() {
        #[derive(Debug)]
        struct Layer {
            msg: &'static str,
            inner: Option<Box<Layer>>,
        }
        impl std::fmt::Display for Layer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.msg)
            }
        }
        impl std::error::Error for Layer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.inner.as_deref().map(|b| b as &(dyn std::error::Error + 'static))
            }
        }

        let err = Layer {
            msg: "error sending request for url (https://192.0.2.10:53317/x)",
            inner: Some(Box::new(Layer {
                msg: "timed out",
                inner: Some(Box::new(Layer { msg: "timed out", inner: None })),
            })),
        };
        assert_eq!(error_chain(&err), "error sending request for url (https://192.0.2.10:53317/x) → timed out");
    }

    /// TCP 不通 → 直说「连不上」，不能提证书。
    #[test]
    fn unreachable_peer_says_offline() {
        let msg = describe_send_failure("192.0.2.10", 53317, "https", false, false, "Connection refused");
        assert!(msg.contains("连不上 192.0.2.10:53317"), "{}", msg);
        assert!(msg.contains("App") || msg.contains("LocalSend"), "{}", msg);
        assert!(!msg.contains("证书"), "证书指纹不参与校验，不能出现在提示里: {}", msg);
        assert!(msg.contains("Connection refused"), "底层错误要带上: {}", msg);
    }

    /// ★ 本次故障的形态：端口通 + 超时 → 必须指向「手机端被挂起」，并给出动作。
    #[test]
    fn tcp_ok_but_timeout_points_at_suspended_app() {
        let msg = describe_send_failure("192.0.2.10", 53317, "https", true, true, "TimedOut");
        assert!(msg.contains("端口是通的"), "{}", msg);
        assert!(msg.contains("超时"), "{}", msg);
        assert!(msg.contains("挂起"), "{}", msg);
        assert!(msg.contains("HTTPS"), "要说明是哪个协议: {}", msg);
        assert!(msg.contains("保持前台"), "要给出可执行动作: {}", msg);
        assert!(!msg.contains("证书"), "{}", msg);
    }

    /// 端口通但非超时 → 指向协议/端口过期，而不是「对方关机」。
    #[test]
    fn tcp_ok_not_timeout_points_at_stale_protocol() {
        let msg = describe_send_failure("192.0.2.10", 53317, "http", true, false, "connection reset");
        assert!(msg.contains("HTTP"), "{}", msg);
        assert!(msg.contains("协议"), "{}", msg);
        assert!(!msg.contains("证书"), "{}", msg);
    }

    /// 没有底层错误时不要留一个空的「底层错误：」尾巴。
    #[test]
    fn empty_cause_is_omitted() {
        let msg = describe_send_failure("198.51.100.7", 53317, "https", false, false, "");
        assert!(!msg.contains("底层错误"), "{}", msg);
    }
}
