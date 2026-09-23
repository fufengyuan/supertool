//! 隧道模式决策（纯函数，无 IO）。
//!
//! 移植自 dsh-remote-web-ui `src/tunnel-plan.ts`（MIT）。
//! 首版只支持 `off` / `quick` 两种模式（决策 3：不做 VPS 中继；
//! Cloudflare 快速隧道免账号免域名）。

/// 是否是可解析的 http(s) URL（带 host）。
pub fn is_http_url(value: &str) -> bool {
    match url::Url::parse(value) {
        Ok(u) => (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some_and(|h: &str| !h.is_empty()),
        Err(_) => false,
    }
}

/// 隧道应当如何运行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelPlan {
    /// 不运行隧道。
    Off,
    /// 快速隧道（免账号，`https://<random>.trycloudflare.com`，每次启动换域名）。
    Quick {
        /// 隧道要转发到的本地地址（`http://127.0.0.1:<port>`）。
        target_url: String,
    },
}

/// 依据设置决定隧道模式。
///
/// `auto_tunnel` 开启即运行快速隧道；否则不运行。
pub fn tunnel_plan_of(auto_tunnel: bool, port: u16) -> TunnelPlan {
    if auto_tunnel {
        TunnelPlan::Quick {
            target_url: format!("http://127.0.0.1:{}", port),
        }
    } else {
        TunnelPlan::Off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_tunnel_on_yields_quick_target() {
        assert_eq!(
            tunnel_plan_of(true, 14200),
            TunnelPlan::Quick { target_url: "http://127.0.0.1:14200".into() }
        );
    }

    #[test]
    fn auto_tunnel_off_yields_off() {
        assert_eq!(tunnel_plan_of(false, 14200), TunnelPlan::Off);
    }

    #[test]
    fn url_validation() {
        assert!(is_http_url("https://example.com"));
        assert!(is_http_url("http://192.168.1.5:14200"));
        assert!(!is_http_url("not-a-url"));
        assert!(!is_http_url("ftp://example.com"));
        assert!(!is_http_url(""));
    }
}
