//! 访问门控中间件。
//!
//! 策略（对照设计文档 §4.3）：
//!
//! | 请求来源 | 行为 |
//! |---|---|
//! | **回环**（`127.0.0.1`/`::1`） | **直接放行**（本机桌面 / CLI 免配对，不破坏现有体验） |
//! | `/pair/*` | 放行（配对链路本身） |
//! | `/api/remote/*` | **仅回环**（管理面，公网 403） |
//! | 静态资源 + 应用壳 | 放行（壳不含数据） |
//! | 其余 `/api/*`、`/ws` | 需**有效设备会话 Cookie**，否则 401 |
//!
//! 与现有 JWT 的关系：**配对是外层门控，JWT 是内层认证**。两者叠加，配对只是"准入"。

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::net::SocketAddr;
use std::sync::Arc;

use crate::state::AppState;

/// 设备会话 Cookie 名（与 `PairingConfig::cookie_name` 保持一致）。
pub const DEVICE_COOKIE_NAME: &str = "supertool_remote_device";

/// 受门控保护的 API 前缀。
const GATED_API_PREFIX: &str = "/api/";
/// 配对链路（自带来源校验，门控放行）。
const PAIR_PREFIX: &str = "/pair/";
/// 远程管理 API（仅回环）。
const REMOTE_ADMIN_PREFIX: &str = "/api/remote/";
/// WebSocket 实时通道（需有效设备会话）。
const GATED_WS_PATH: &str = "/ws";
/// 免门控的公开 API（登录链路必须在配对之前可达）。
///
/// **注意**：这里没有注册端点——账号一律由进程内部创建（首启引导 / desktop IM /
/// 管理员添加），HTTP 层不存在自助开户入口。`/api/admin/*` 也**必须不在**本白名单，
/// 它挂在需要 JWT 的路由下，另由 handler 校验请求来源是否为回环（桌面端独占）。
const PUBLIC_API_PATHS: &[&str] = &[
    "/api/auth/login",
    "/api/auth/has-users",
    "/api/health",
];

/// 门控判定结果（纯决策，无 IO）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateDecision {
    /// 直接放行（回环 / 配对链路 / 静态资源 / 公开 API）。
    Allow,
    /// 需要有效设备会话 Cookie。
    RequiresDevice,
    /// 公网访问管理面：403。
    ForbiddenAdmin,
}

/// 判断路径是否属于静态资源 / 应用壳（壳本身不含数据，放行）。
///
/// 非 `/api/`、非 `/ws` 的路径一律视为壳资源——SPA 由前端路由分发，
/// 未登录时前端自身会跳转登录页，配对门控在 `/pair/*` 上生效。
fn is_shell_path(path: &str) -> bool {
    if path.starts_with(GATED_API_PREFIX) || path == GATED_WS_PATH {
        return false;
    }
    true
}

/// 纯决策：给定「是否回环」与路径，返回门控结论。
///
/// 抽成纯函数便于单测覆盖全部分支，无需构造真实请求。
pub fn decide(is_loopback: bool, path: &str) -> GateDecision {
    // 回环（本机桌面 / CLI）直接放行，绝不破坏现有体验
    if is_loopback {
        return GateDecision::Allow;
    }
    // 配对链路自身放行（令牌校验在路由处理器内）
    if path.starts_with(PAIR_PREFIX) {
        return GateDecision::Allow;
    }
    // 远程管理面仅回环
    if path.starts_with(REMOTE_ADMIN_PREFIX) {
        return GateDecision::ForbiddenAdmin;
    }
    // 公开认证 API：登录/注册链路必须在配对之前可达，否则无法首次登录
    if PUBLIC_API_PATHS.contains(&path) {
        return GateDecision::Allow;
    }
    // 静态资源 + 应用壳放行
    if is_shell_path(path) {
        return GateDecision::Allow;
    }
    // 其余 /api/* 与 /ws 需有效设备会话
    GateDecision::RequiresDevice
}

/// 判断 TCP 对端地址是否回环（RFC 5735 127/8、::1、IPv4-mapped ::ffff:127/8）。
pub fn is_loopback_addr(addr: Option<&SocketAddr>) -> bool {
    let Some(addr) = addr else { return false };
    match addr.ip() {
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
        std::net::IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            // IPv4-mapped（::ffff:127.0.0.1）
            v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// 从 Cookie 头读取指定名字的值。
pub fn read_cookie(header: Option<&str>, name: &str) -> Option<String> {
    let header = header?;
    for part in header.split(';') {
        let Some(eq) = part.find('=') else { continue };
        if part[..eq].trim() == name {
            return Some(part[eq + 1..].trim().to_string());
        }
    }
    None
}

/// 门控中间件：挂在路由最外层（在 CORS / 安全头之下、业务路由之上）。
pub async fn gate_middleware(
    State(app): State<Arc<AppState>>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    req: Request,
    next: Next,
) -> Response {
    // 诊断：证明请求真正进入中间件（限流，避免刷屏）
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        if n < 10 || n % 500 == 0 {
            tracing::info!(
                "[gate][trace] 请求进入门控 #{} {} {}",
                n,
                req.method(),
                req.uri().path()
            );
        }
    }
    let Some(remote) = app.remote.clone() else {
        // 未启用远程访问：保持原有行为，完全放行
        return next.run(req).await;
    };
    let is_loopback = is_loopback_addr(connect_info.as_ref().map(|c| &c.0));
    let path = req.uri().path().to_string();

    match decide(is_loopback, &path) {
        GateDecision::Allow => next.run(req).await,
        GateDecision::ForbiddenAdmin => (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "success": false,
                "error": "远程访问管理接口仅限本机使用",
                "code": "loopback-only",
            })),
        )
            .into_response(),
        GateDecision::RequiresDevice => {
            let cookie = req
                .headers()
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok());
            let device_id = read_cookie(cookie, DEVICE_COOKIE_NAME);
            let paired = device_id
                .as_deref()
                .map(|id| {
                    remote
                        .with_pairing(|svc| svc.touch_device(id))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if paired {
                return next.run(req).await;
            }
            // 未配对：API / WS 返回 401 JSON；页面导航交给前端拦截页
            unpaired_response(&path)
        }
    }
}

/// 未配对响应：API/WS 给 401 JSON，页面导航给带配对指引的最小 HTML 壳。
fn unpaired_response(path: &str) -> Response {
    if path.starts_with(GATED_API_PREFIX) || path == GATED_WS_PATH {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({
                "success": false,
                "error": "设备未配对，请先扫码配对",
                "code": "unpaired",
            })),
        )
            .into_response();
    }
    // 页面导航：交付不含任何数据的配对指引页（前端壳会接管并渲染 RemotePair 视图）
    let body = UNPAIRED_PAGE;
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        )],
        body,
    )
        .into_response()
}

/// 未配对拦截页（内联最小壳，仅含配对指引，**不含任何工作区数据**）。
///
/// 前端已构建时会在导航到 `/` 后由路由守卫渲染 `RemotePair` 视图；此内联页是
/// 静态资源尚未加载（或 JS 被禁）时的兜底，语义与之一致。
const UNPAIRED_PAGE: &str = r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>需要配对 · SuperTool</title>
<style>
:root{color-scheme:light dark}
body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;
font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;
background:#f8fafc;color:#0f172a;padding:24px;padding-bottom:calc(24px + env(safe-area-inset-bottom))}
@media(prefers-color-scheme:dark){body{background:#0f172a;color:#e2e8f0}}
.card{max-width:480px;width:100%;background:#fff;border:1px solid rgba(15,23,42,.1);
border-radius:16px;padding:28px 24px;box-shadow:0 8px 32px rgba(15,23,42,.08)}
@media(prefers-color-scheme:dark){.card{background:#1e293b;border-color:rgba(226,232,240,.12)}}
h1{margin:0 0 8px;font-size:20px}
p{margin:0 0 16px;line-height:1.6;font-size:14px;opacity:.8}
ol{margin:0 0 20px;padding-left:20px;line-height:1.9;font-size:14px}
input{width:100%;box-sizing:border-box;font-size:16px;padding:12px 14px;min-height:44px;
border:1px solid rgba(15,23,42,.2);border-radius:10px;background:transparent;color:inherit}
button{margin-top:12px;width:100%;min-height:44px;font-size:15px;font-weight:600;
border:0;border-radius:10px;background:#2563eb;color:#fff;cursor:pointer}
button:active{opacity:.85}
.hint{font-size:12px;opacity:.6;margin-top:16px;line-height:1.6}
</style></head><body>
<div class="card">
<h1>此设备尚未配对</h1>
<p>SuperTool 未在本设备上配对，因此看不到任何数据。请在已登录的本机 SuperTool 中打开
「设置 → 远程访问」，扫描二维码，或手动粘贴配对令牌。</p>
<ol><li>在本机打开 SuperTool 设置 → 远程访问</li><li>点击「生成二维码」</li>
<li>用本设备扫码，或复制配对链接在本设备打开</li></ol>
<label for="pair-token" style="font-size:13px;font-weight:600">配对令牌</label>
<input id="pair-token" type="text" inputmode="text" autocomplete="off"
placeholder="粘贴配对令牌后点击下方按钮" />
<button onclick="(function(){var t=document.getElementById('pair-token').value.trim();
if(!t){alert('请先粘贴配对令牌');return;}
location.href='/pair/accept?t='+encodeURIComponent(t);})()">配对</button>
<div class="hint">配对设备拥有完全控制权。只配对你自己的设备。<br>
This device is not paired yet. Scan the QR code in SuperTool → Settings → Remote Access,
or paste a pairing token above.</div>
</div></body></html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_is_always_allowed() {
        // 回环放行一切，包括管理面与 API（本机桌面/CLI 免配对）
        assert_eq!(decide(true, "/api/remote/status"), GateDecision::Allow);
        assert_eq!(decide(true, "/api/invoke"), GateDecision::Allow);
        assert_eq!(decide(true, "/ws"), GateDecision::Allow);
        assert_eq!(decide(true, "/any/page"), GateDecision::Allow);
    }

    #[test]
    fn pair_routes_are_allowed_from_anywhere() {
        assert_eq!(decide(false, "/pair/accept"), GateDecision::Allow);
        assert_eq!(decide(false, "/pair/app"), GateDecision::Allow);
    }

    #[test]
    fn remote_admin_is_loopback_only() {
        assert_eq!(decide(false, "/api/remote/status"), GateDecision::ForbiddenAdmin);
        assert_eq!(decide(false, "/api/remote/pair"), GateDecision::ForbiddenAdmin);
        assert_eq!(decide(false, "/api/remote/devices"), GateDecision::ForbiddenAdmin);
        assert_eq!(decide(false, "/api/remote/stop"), GateDecision::ForbiddenAdmin);
    }

    #[test]
    fn login_chain_stays_public_so_first_login_works() {
        // 关键：公网设备配对后必须先能登录（JWT 是内层认证）
        assert_eq!(decide(false, "/api/auth/login"), GateDecision::Allow);
        assert_eq!(decide(false, "/api/auth/has-users"), GateDecision::Allow);
        assert_eq!(decide(false, "/api/health"), GateDecision::Allow);
    }

    #[test]
    fn register_endpoint_is_gone_from_public_whitelist() {
        // 注册端点已删除：既不在白名单，也不再有任何放行语义
        assert!(!PUBLIC_API_PATHS.contains(&"/api/auth/register"));
        // 即便有请求打过来，也一律按未配对处理（401），绝不放行
        assert_eq!(decide(false, "/api/auth/register"), GateDecision::RequiresDevice);
    }

    #[test]
    fn admin_api_is_never_public() {
        // 管理 API 必须走「配对门控 + JWT + 回环来源」三重校验
        // （账号管理是桌面端独占功能，**不看角色**，见 admin.rs::authorize）
        assert!(!PUBLIC_API_PATHS.contains(&"/api/admin/users"));
        assert_eq!(decide(false, "/api/admin/users"), GateDecision::RequiresDevice);
        assert_eq!(decide(false, "/api/admin/users/abc"), GateDecision::RequiresDevice);
        // 已配对（门控放行）后仍由内层 auth_middleware + handler 回环校验拦截
        assert_eq!(decide(false, "/api/admin/users"), GateDecision::RequiresDevice);
    }

    #[test]
    fn shell_and_static_assets_are_allowed() {
        assert_eq!(decide(false, "/"), GateDecision::Allow);
        assert_eq!(decide(false, "/assets/index-abc123.js"), GateDecision::Allow);
        assert_eq!(decide(false, "/settings"), GateDecision::Allow);
        assert_eq!(decide(false, "/favicon.ico"), GateDecision::Allow);
    }

    #[test]
    fn gated_api_requires_a_device_session() {
        assert_eq!(decide(false, "/api/invoke"), GateDecision::RequiresDevice);
        assert_eq!(decide(false, "/api/im/file/abc"), GateDecision::RequiresDevice);
        assert_eq!(decide(false, "/api/auth/me"), GateDecision::RequiresDevice);
    }

    #[test]
    fn websocket_requires_a_device_session() {
        assert_eq!(decide(false, "/ws"), GateDecision::RequiresDevice);
    }

    #[test]
    fn cookie_parsing_handles_multiple_pairs_and_whitespace() {
        assert_eq!(
            read_cookie(Some("a=1; supertool_remote_device=dev123; b=2"), DEVICE_COOKIE_NAME),
            Some("dev123".to_string())
        );
        // 值两端空白被裁剪
        assert_eq!(
            read_cookie(Some("supertool_remote_device= dev9 "), DEVICE_COOKIE_NAME),
            Some("dev9".to_string())
        );
        // 缺失 / 空头
        assert_eq!(read_cookie(Some("other=1"), DEVICE_COOKIE_NAME), None);
        assert_eq!(read_cookie(None, DEVICE_COOKIE_NAME), None);
        // 无等号的片段被跳过
        assert_eq!(read_cookie(Some("malformed; supertool_remote_device=d"), DEVICE_COOKIE_NAME), Some("d".to_string()));
    }

    #[test]
    fn loopback_addr_detection() {
        let v4: SocketAddr = "127.0.0.1:5555".parse().unwrap();
        let v4_other: SocketAddr = "127.9.9.9:5555".parse().unwrap();
        let v6: SocketAddr = "[::1]:5555".parse().unwrap();
        let mapped: SocketAddr = "[::ffff:127.0.0.1]:5555".parse().unwrap();
        let lan: SocketAddr = "192.168.1.20:5555".parse().unwrap();
        assert!(is_loopback_addr(Some(&v4)));
        assert!(is_loopback_addr(Some(&v4_other)), "127/8 全段都算回环");
        assert!(is_loopback_addr(Some(&v6)));
        assert!(is_loopback_addr(Some(&mapped)), "IPv4-mapped 回环");
        assert!(!is_loopback_addr(Some(&lan)));
        assert!(!is_loopback_addr(None));
    }
}
