//! 访问门控中间件。
//!
//! 策略（对照设计文档 §4.3）：
//!
//! | 请求来源 | 行为 |
//! |---|---|
//! | **真本机**（TCP 回环 **且 非隧道**） | **直接放行**（本机桌面 / CLI 免配对，不破坏现有体验） |
//! | **隧道公网**（TCP 回环 **但带 CF 转发头**） | 按非本机处理（与局域网/公网一视同仁） |
//! | `/pair/*` | 放行（配对链路本身） |
//! | `/api/remote/*` | **仅真本机**（管理面，公网 403） |
//! | 静态资源 + 应用壳 | 放行（壳不含数据） |
//! | 其余 `/api/*`、`/ws` | 需**有效设备会话 Cookie**，否则 401 |
//!
//! ⚠️ **来源判定不能只看 TCP 对端**：cloudflared 与本服务同机运行时，隧道回连的
//! 物理对端恒为 `127.0.0.1`，只看 `ConnectInfo` 会把所有公网请求误判为「本机」，
//! 门控彻底失效。故本模块的「真本机」= [`is_local_request`]（TCP 回环 **且** 不带
//! Cloudflare 注入头），转发头**仅在 TCP 回环时才被信任**（防手工伪造）。
//!
//! 与现有 JWT 的关系：**配对是外层门控，JWT 是内层认证**。两者叠加，配对只是"准入"。

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::net::SocketAddr;
use std::sync::Arc;

use crate::state::AppState;

/// 设备会话 Cookie 名（与 `PairingConfig::cookie_name` 保持一致）。
pub const DEVICE_COOKIE_NAME: &str = "supertool_remote_device";

/// Cloudflare 隧道注入的请求头（小写，HTTP 头名大小写不敏感）。
///
/// - `cf-ray`：Cloudflare 请求 ID，**经隧道 / 经 CF 边缘的流量必有**
/// - `cf-connecting-ip`：Cloudflare 记录的真实客户端 IP
///
/// 二者只在请求确实走过 Cloudflare 边缘时才由 CF 注入；cloudflared 跑在同一台机器上
/// 回连 `127.0.0.1:<port>`，对端物理上就是回环，**只有靠这两个头才能区分
/// 「隧道转发的公网请求」与「本机桌面/CLI 直连」**。
const CF_TUNNEL_HEADERS: &[&str] = &["cf-ray", "cf-connecting-ip"];

/// 判定请求的 TCP 对端是否为回环地址（只看 `ConnectInfo`，不给安全结论）。
///
/// 单独抽出来是为了让「物理对端」与「安全结论」的差异显式化：
/// 隧道场景下物理对端恒为回环，但**语义上不是本机**（见 [`is_local_request`]）。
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

/// 判定请求是否来自「经隧道的公网」（纯函数，输入 `HeaderMap`，便于单测）。
///
/// **关键安全点（反伪造）**：Cloudflare 头**只在 TCP 对端为回环时才被信任**。
///
/// - 隧道流量：cloudflared 与本服务同机，回连对端是 `127.0.0.1`，同时 CF 注入 `cf-ray`
///   → `tcp_loopback && contains_cf_header` → 判定为「隧道公网」✅
/// - 本机直连：curl / 桌面端 webview 打 `127.0.0.1:14200`，没有任何 CF 头
///   → `tcp_loopback && !contains_cf_header` → 真本机 ✅
/// - 伪造攻击：局域网/公网直连者手工带上 `CF-Ray: xxxx` 伪装隧道
///   → `!tcp_loopback` → **头被忽略**，仍按原来源（非回环）处理 ✅
///
/// 若不加「先确认 TCP 回环」这一前置条件，任何外部攻击者只要加一个 `CF-Ray` 头就能把
/// 自己伪装成隧道流量（虽无大害），反之若不加「CF 头」判定，隧道流量会被误判成本机
/// （就是本次修复的缺陷：管理面裸奔）。
pub fn is_tunneled_public(tcp_loopback: bool, headers: &HeaderMap) -> bool {
    tcp_loopback && CF_TUNNEL_HEADERS.iter().any(|name| headers.contains_key(*name))
}

/// 判定请求是否为**真·本机**（桌面端 / CLI 直连）。
///
/// 语义 = 「TCP 对端回环」**且**「不是隧道转发的公网请求」。
/// 这是 `decide()` 与 `admin.rs` 共用的唯一口径，避免两份判定漂移。
///
/// ⚠️ **云隧道场景的坑**：cloudflared 同机运行时，隧道回连的 TCP 对端物理上就是
/// `127.0.0.1`。若只按 `ConnectInfo` 判定，则**所有经隧道的公网请求都会被当成
/// 「本机」直接放行** —— 门控形同虚设：未配对设备可读 `/api/remote/status`（管理面
/// 裸奔）、可直达 `/api/invoke` 业务层，`/api/admin/*` 的「桌面端独占」也一并失效。
/// 因此必须叠加转发头判定（见 [`is_tunneled_public`]）。
pub fn is_local_request(tcp_loopback: bool, headers: &HeaderMap) -> bool {
    tcp_loopback && !is_tunneled_public(tcp_loopback, headers)
}

/// 从 `ConnectInfo` + 请求头判定是否为真本机（`gate.rs` 与 `admin.rs` 共用入口）。
pub fn is_local_request_from(
    connect_info: Option<&ConnectInfo<SocketAddr>>,
    headers: &HeaderMap,
) -> bool {
    is_local_request(is_loopback_addr(connect_info.map(|c| &c.0)), headers)
}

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
    // ⚠️ 不能只看 `ConnectInfo`：cloudflared 与本服务同机，隧道回连的对端物理上就是
    // `127.0.0.1`，单靠来源 IP 会把**所有公网请求误判为本机**（门控失效、管理面裸奔）。
    // `is_local_request_from` 在回环基础上叠加「是否带 Cloudflare 隧道头」，
    // 只有「回环 且 非隧道」才算真本机；隧道头仅在回环来源时才被信任（防伪造）。
    let tcp_loopback = is_loopback_addr(connect_info.as_ref().map(|c| &c.0));
    let tunneled = is_tunneled_public(tcp_loopback, req.headers());
    let is_loopback = is_local_request(tcp_loopback, req.headers());
    let path = req.uri().path().to_string();
    if tunneled {
        tracing::info!(
            "[gate][trace] 隧道公网请求（TCP 回环 + CF 转发头）→ 按非本机门控: {} {}",
            req.method(),
            path
        );
    }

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

    // ===== 隧道来源判定（本次修复的核心）=====

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    fn empty_headers() -> HeaderMap {
        HeaderMap::new()
    }

    fn conn(addr: &str) -> ConnectInfo<SocketAddr> {
        ConnectInfo::<SocketAddr>(addr.parse().unwrap())
    }

    #[test]
    fn loopback_without_cf_headers_is_the_real_local_machine() {
        // 本机桌面 / CLI 直连：TCP 回环 + 无任何 CF 头 → 真本机（放行，体验不变）
        assert!(!is_tunneled_public(true, &empty_headers()));
        assert!(is_local_request(true, &empty_headers()));
        assert!(is_local_request_from(Some(&conn("127.0.0.1:5555")), &empty_headers()));
        assert!(is_local_request_from(Some(&conn("[::ffff:127.0.0.1]:5555")), &empty_headers()));
    }

    #[test]
    fn loopback_with_cf_ray_is_tunneled_public() {
        // 隧道回连：TCP 物理对端是回环，但带 CF-Ray → **隧道公网，不是本机**
        let h = headers(&[("cf-ray", "8a1b2c3d4e5f6789-SJC")]);
        assert!(is_tunneled_public(true, &h));
        assert!(!is_local_request(true, &h), "隧道请求绝不能被当作本机放行");
        assert!(!is_local_request_from(Some(&conn("127.0.0.1:57561")), &h));
        // 头名大小写不敏感
        let h_upper = headers(&[("CF-Ray", "8a1b2c3d4e5f6789-SJC")]);
        assert!(is_tunneled_public(true, &h_upper));
    }

    #[test]
    fn loopback_with_cf_connecting_ip_is_tunneled_public() {
        // CF-Connecting-IP 单独出现也应判定为隧道公网
        let h = headers(&[("cf-connecting-ip", "203.0.113.7")]);
        assert!(is_tunneled_public(true, &h));
        assert!(!is_local_request(true, &h));
        assert!(!is_local_request_from(Some(&conn("127.0.0.1:57561")), &h));
    }

    #[test]
    fn non_loopback_with_cf_headers_does_not_trust_them() {
        // ⚠️ 防伪造：TCP 非回环（局域网/公网直连）时，CF 头**一律不信任**
        let h = headers(&[
            ("cf-ray", "fake-ray-SJC"),
            ("cf-connecting-ip", "198.51.100.9"),
            ("x-forwarded-for", "1.2.3.4"),
        ]);
        assert!(
            !is_tunneled_public(false, &h),
            "非回环来源必须忽略 CF 头，否则攻击者可手工带 CF-Ray 伪装隧道"
        );
        assert!(!is_local_request(false, &h));
        assert!(!is_local_request_from(Some(&conn("192.168.1.20:5555")), &h));
        assert!(!is_local_request_from(Some(&conn("203.0.113.9:5555")), &h));
    }

    #[test]
    fn non_loopback_without_headers_stays_non_loopback() {
        // 普通局域网直连：无头 → 按原逻辑处理（非本机）
        assert!(!is_tunneled_public(false, &empty_headers()));
        assert!(!is_local_request(false, &empty_headers()));
        assert!(!is_local_request_from(Some(&conn("192.168.1.20:5555")), &empty_headers()));
        // 拿不到 ConnectInfo 时保守判为非本机
        assert!(!is_local_request_from(None, &empty_headers()));
        assert!(!is_local_request_from(None, &headers(&[("cf-ray", "x-SJC")])));
    }

    #[test]
    fn tunneled_public_requests_hit_the_gate_instead_of_allow() {
        // 端到端语义：隧道公网请求必须走门控，而不是 `decide(true, ..)` 的 Allow 分支
        let h = headers(&[("cf-ray", "8a1b2c3d4e5f6789-SJC")]);
        let is_local = is_local_request(true, &h);
        // 管理面 → 403；业务 API / WS → 需设备会话
        assert_eq!(decide(is_local, "/api/remote/status"), GateDecision::ForbiddenAdmin);
        assert_eq!(decide(is_local, "/api/invoke"), GateDecision::RequiresDevice);
        assert_eq!(decide(is_local, "/ws"), GateDecision::RequiresDevice);
        // 配对链路与静态壳仍放行（配对本身必须可达）
        assert_eq!(decide(is_local, "/pair/accept"), GateDecision::Allow);
        assert_eq!(decide(is_local, "/"), GateDecision::Allow);
    }
}
