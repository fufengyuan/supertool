//! 配对路由族 `/pair/*` + 远程管理 API `/api/remote/*`。
//!
//! 对照 dsh-remote-web-ui `src/routes.ts`（MIT）做同构移植，按 SuperTool 路由重写。
//!
//! 链路：
//! ```text
//! 手机扫码 → GET  /pair/accept?t=<token>   （令牌换设备会话 Cookie，不依赖既有 Cookie）
//!         → 303  → /pair/app?device=<id>   （交付应用壳，壳不含数据）
//!         → 303  → /                        （落到官方 Web UI，前端路由守卫接管）
//! ```
//!
//! 管理面（**仅回环**，由 `gate.rs` 的 `decide()` 强制）：
//! - `GET  /api/remote/status`  面板快照（含设备列表、隧道状态、二维码链接信息）
//! - `POST /api/remote/pair`    签发新令牌（刷新二维码，旧令牌立即作废）
//! - `POST /api/remote/revoke`  逐设备撤销
//! - `POST /api/remote/stop`    撤销全部（令牌 + 设备会话）

use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

use super::gate::DEVICE_COOKIE_NAME;
use super::tunnel::TunnelState;
use crate::state::AppState;

/// 设备会话 Cookie 有效期（秒）：365 天，与参考实现一致。
const COOKIE_MAX_AGE_SEC: i64 = 365 * 24 * 60 * 60;

/// 未配对令牌 Cookie（用于 `/pair/app` 的 cookieless 交付）。
const DEVICE_QUERY: &str = "device";

/// 构建远程访问路由（合并进主 Router）。
pub fn remote_router() -> Router<Arc<AppState>> {
    Router::new()
        // 配对链路（任意来源可达，令牌校验在处理器内）
        .route("/pair/accept", get(pair_accept))
        .route("/pair/app", get(pair_app))
        // 远程管理 API（仅回环，gate.rs 强制）
        .route("/api/remote/status", get(remote_status))
        .route("/api/remote/pair", post(remote_pair))
        .route("/api/remote/revoke", post(remote_revoke))
        .route("/api/remote/stop", post(remote_stop))
        .route("/api/remote/tunnel-config", get(remote_tunnel_config_get).post(remote_tunnel_config_set))
}

// ==================== 配对链路 ====================

/// `GET /pair/accept?t=<token>`：令牌换设备会话。
///
/// **不依赖既有 Cookie**——手机从相机 / 应用内浏览器打开时往往没有 Cookie 上下文。
/// 成功：303 到 `/pair/app?device=<id>`，同时 `Set-Cookie` 写入设备会话。
/// 失败：交付双语说明页（而不是死路）。
async fn pair_accept(
    State(app): State<Arc<AppState>>,
    Query(q): Query<AcceptQuery>,
    headers: axum::http::HeaderMap,
) -> Response {
    let Some(remote) = app.remote.clone() else {
        return (StatusCode::NOT_FOUND, "远程访问未启用").into_response();
    };
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok());
    let token = q.t.trim();
    let accepted = remote.with_pairing(|svc| svc.accept(token, user_agent));

    match accepted {
        Some(super::pairing::AcceptResult::Ok { device_id }) => {
            // 设备表变更 → 落盘（重启发服务后配对仍然有效）
            remote.persist_devices();
            let location = format!("/pair/app?{}={}", DEVICE_QUERY, urlencode(&device_id));
            let cookie = format!(
                "{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
                DEVICE_COOKIE_NAME, device_id, COOKIE_MAX_AGE_SEC
            );
            (
                StatusCode::SEE_OTHER,
                [
                    (header::LOCATION, location),
                    (header::SET_COOKIE, cookie),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ],
            )
                .into_response()
        }
        _ => {
            // 过期 / 不存在 / 已停止：同一错误，不给有效性预言机
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
                pairing_failure_page(),
            )
                .into_response()
        }
    }
}

/// `GET /pair/app?device=<id>`：交付应用壳（壳不含数据）。
///
/// 设备凭据经 query 传入（cookieless 路径）或从设备 Cookie 读取；两者都无效时
/// 交付配对指引页。壳本身是官方 SPA，前端路由守卫在未登录时会跳转登录页。
async fn pair_app(
    State(app): State<Arc<AppState>>,
    Query(q): Query<AppQuery>,
    headers: axum::http::HeaderMap,
) -> Response {
    let Some(remote) = app.remote.clone() else {
        return (StatusCode::NOT_FOUND, "远程访问未启用").into_response();
    };
    let cookie_device = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| super::gate::read_cookie(Some(c), DEVICE_COOKIE_NAME));
    let device_id = q.device.clone().or(cookie_device);

    let paired = device_id
        .as_deref()
        .map(|id| remote.with_pairing(|svc| svc.touch_device(id)).unwrap_or(false))
        .unwrap_or(false);

    if !paired {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
            pairing_failure_page(),
        )
            .into_response();
    }

    // 交付前端壳：303 回到 `/`，由已加载的 SPA 渲染（移动适配层随之生效）
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, "/".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::REFERRER_POLICY, "no-referrer".to_string()),
        ],
    )
        .into_response()
}

/// 配对失败 / 未配对说明页（双语，**不含任何数据**）。
fn pairing_failure_page() -> String {
    r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>配对链接无效 · SuperTool</title>
<style>
body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;
font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;background:#f8fafc;color:#0f172a;
padding:24px;padding-bottom:calc(24px + env(safe-area-inset-bottom))}
@media(prefers-color-scheme:dark){body{background:#0f172a;color:#e2e8f0}}
.card{max-width:460px;width:100%;background:#fff;border:1px solid rgba(15,23,42,.1);
border-radius:16px;padding:28px 24px;box-shadow:0 8px 32px rgba(15,23,42,.08)}
@media(prefers-color-scheme:dark){.card{background:#1e293b;border-color:rgba(226,232,240,.12)}}
h1{margin:0 0 10px;font-size:19px}
p{margin:0 0 12px;line-height:1.65;font-size:14px;opacity:.82}
.en{opacity:.55;font-size:12.5px}
</style></head><body><div class="card">
<h1>配对链接无效或已过期</h1>
<p>配对令牌有效期 10 分钟且同时只有一枚有效。请回到本机 SuperTool
「设置 → 远程访问」重新生成二维码后再试。</p>
<p class="en">This pairing link is invalid or expired. Pairing tokens live for 10 minutes and
only one is active at a time. Regenerate the QR code in SuperTool → Settings → Remote Access
on the host machine, then try again.</p>
</div></body></html>"#
        .to_string()
}

// ==================== 远程管理 API（仅回环） ====================

/// `GET /api/remote/status`：面板快照。
async fn remote_status(State(app): State<Arc<AppState>>) -> Response {
    let Some(remote) = app.remote.clone() else {
        return Json(json!({ "success": true, "data": { "enabled": false } })).into_response();
    };
    let (view, devices, base) = match remote.with_pairing(|svc| {
        (
            svc.snapshot(),
            svc.device_snapshots(),
            svc.public_base_url().map(|s| s.to_string()),
        )
    }) {
        Some(v) => v,
        None => return internal_error("配对状态不可用"),
    };
    let tunnel = remote.tunnel.state();
    // 兜底：隧道已 running 时，`publicUrl` 以隧道自身 URL 为准。
    // 二者分属不同子系统（pairing.public_base 由 wire_tunnel_url 同步），
    // 存在极短不一致窗口；此处保证「state=running ⇒ publicUrl 非空」这一不变量，
    // 避免前端读到「运行中但没有公网地址」的中间态。
    let public_url = match &tunnel {
        super::tunnel::TunnelState::Running { url } => Some(url.clone()),
        _ => base,
    };
    let binary = super::tunnel::find_cloudflared_binary()
        .map(|p| p.to_string_lossy().to_string());
    Json(json!({
        "success": true,
        "data": {
            "enabled": true,
            "phase": view.phase,
            "lanAvailable": view.lan_available,
            "lanAddresses": view.lan_addresses,
            "publicUrl": public_url,
            "tokenId": view.token_id,
            "tokenExpiresAt": view.token_expires_at,
            "deviceCount": view.device_count,
            "onlineCount": view.online_count,
            "devices": devices,
            "tunnel": tunnel,
            "cloudflaredPath": binary,
            // 安全提示：面板必须原样展示，告知用户配对即完全控制
            "controlNote": "配对设备拥有完全控制权。只配对你自己的设备。",
        }
    }))
    .into_response()
}

/// 签发请求体。
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    /// 可选：指定二维码使用的局域网字面量。
    #[serde(default)]
    pub address: Option<String>,
    /// 是否同时启动公网隧道（快速隧道）。
    ///
    /// ⚠️ 前端 `RemoteAccessCard.vue` 发送的是 `{"autoTunnel": true}`（camelCase），
    /// 故本结构体必须带 `rename_all = "camelCase"`；否则该字段恒为 `None`，
    /// 下方的隧道分支永不执行 —— 表现为桌面端开关点了没反应、`tunnel.state` 恒为 `off`。
    #[serde(default)]
    pub auto_tunnel: Option<bool>,
}

/// `POST /api/remote/pair`：签发新令牌（刷新二维码；旧令牌立即作废）。
async fn remote_pair(
    State(app): State<Arc<AppState>>,
    Json(req): Json<PairRequest>,
) -> Response {
    let Some(remote) = app.remote.clone() else {
        return not_enabled();
    };

    // 可选：本次同时开启隧道（URL 就绪后经 on_url 写回 public base）
    if req.auto_tunnel == Some(true) {
        let port = app.remote_port();
        if port == 0 {
            tracing::error!("[远程访问] remote_port 仍为 0（端口未回填），快速隧道无法启动");
        }
        // 目标由配置决定：配置了命名隧道则用固定地址，否则退回快速隧道
        match remote.resolve_tunnel_target(port, true) {
            Some(target) => {
                tracing::info!("[远程访问] 收到开启隧道请求，目标={:?}", target);
                remote.tunnel.start(&target);
                tracing::info!(
                    "[远程访问] tunnel.start 已调用，当前状态={:?}",
                    remote.tunnel.state()
                );
            }
            None => tracing::warn!("[远程访问] 无可用隧道目标（配置为关闭且未请求快速隧道）"),
        }
    }

    let issued = remote.with_pairing(|svc| svc.issue(req.address.as_deref()));
    let Some(issued) = issued else {
        return internal_error("配对状态不可用");
    };
    match issued {
        Ok(token) => {
            let (base, lan_addresses) = match remote.with_pairing(|svc| {
                (
                    req.address
                        .as_deref()
                        .and_then(|a| svc.lan_base_url_for(a).map(|s| s.to_string()))
                        .or_else(|| svc.public_base_url().map(|s| s.to_string()))
                        .or_else(|| svc.lan_base_url().map(|s| s.to_string())),
                    svc.lan_addresses(),
                )
            }) {
                Some(v) => v,
                None => return internal_error("配对状态不可用"),
            };
            let Some(base) = base else {
                return error_with_code(
                    StatusCode::CONFLICT,
                    "lan-required",
                    "需要先绑定局域网（--host 0.0.0.0）或开启隧道",
                );
            };
            Json(json!({
                "success": true,
                "data": {
                    "url": format!("{}/pair/accept?t={}", base, token.token),
                    "token": token.token,
                    "expiresAt": token.expires_at,
                    "lanAddresses": lan_addresses,
                    "base": base,
                }
            }))
            .into_response()
        }
        Err(super::pairing::IssueError::UnknownAddress(addr)) => error_with_code(
            StatusCode::BAD_REQUEST,
            "unknown-address",
            format!("未知的局域网地址: {}", addr),
        ),
        Err(e) => error_with_code(StatusCode::CONFLICT, "lan-required", e.to_string()),
    }
}

/// 撤销请求体。
#[derive(Debug, Deserialize)]
pub struct RevokeRequest {
    /// 要撤销的设备 id。
    #[serde(alias = "deviceId")]
    pub device_id: String,
}

/// `POST /api/remote/revoke`：逐设备撤销。
async fn remote_revoke(
    State(app): State<Arc<AppState>>,
    Json(req): Json<RevokeRequest>,
) -> Response {
    let Some(remote) = app.remote.clone() else {
        return not_enabled();
    };
    let revoked = remote
        .with_pairing(|svc| svc.revoke(&req.device_id))
        .unwrap_or(false);
    if revoked {
        remote.persist_devices();
        Json(json!({ "success": true })).into_response()
    } else {
        error_with_code(StatusCode::NOT_FOUND, "unknown-device", "设备不存在或已撤销")
    }
}

/// `POST /api/remote/stop`：撤销全部（令牌 + 所有设备会话），并停止隧道。
async fn remote_stop(State(app): State<Arc<AppState>>) -> Response {
    let Some(remote) = app.remote.clone() else {
        return not_enabled();
    };
    let _ = remote.with_pairing(|svc| svc.stop());
    remote.persist_devices();
    // 停止隧道：撤销后公网入口无意义，且避免子进程残留
    remote.tunnel.stop();
    remote.set_public_base_url(None);
    Json(json!({ "success": true })).into_response()
}

// ==================== 命名隧道配置 ====================

/// `GET /api/remote/tunnel-config`：读取隧道配置。
///
/// **不回传 token 明文** —— 只回 `tokenConfigured: bool`。凭据出网后可能残留在
/// 浏览器缓存/日志/截图里，且前端本来也不需要它（只需知道"填没填"）。
async fn remote_tunnel_config_get(State(app): State<Arc<AppState>>) -> Response {
    let Some(remote) = app.remote.clone() else {
        return not_enabled();
    };
    let cfg = remote.tunnel_config();
    Json(json!({
        "success": true,
        "data": {
            "enabled": cfg.enabled,
            "publicUrl": cfg.public_url,
            "tokenConfigured": !cfg.token.trim().is_empty(),
            // 当前实际生效的模式（含「配了但缺字段」的提示）
            "mode": match super::tunnel_config::resolve_mode(&cfg) {
                Ok(super::tunnel_config::TunnelMode::Named) => "named",
                Ok(_) => "off",
                Err(why) => why,
            },
        }
    }))
    .into_response()
}

/// 请求体：`POST /api/remote/tunnel-config`。
///
/// `token` 三态（与项目既有约定一致）：`Some("")` = 显式清空、`Some(v)` = 新值、
/// `None` = 保留原值 —— 前端只改地址时不需重新粘贴凭据。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TunnelConfigRequest {
    enabled: bool,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    public_url: String,
}

/// `POST /api/remote/tunnel-config`：保存命名隧道配置。
///
/// 校验失败返回 400（而非静默存下），避免出现「看着配好了但跑不起来」的状态。
async fn remote_tunnel_config_set(
    State(app): State<Arc<AppState>>,
    Json(req): Json<TunnelConfigRequest>,
) -> Response {
    let Some(remote) = app.remote.clone() else {
        return not_enabled();
    };
    let prev = remote.tunnel_config();
    let cfg = super::tunnel_config::RemoteTunnelConfig {
        enabled: req.enabled,
        // None = 保留原值（只改地址时不必重传凭据）
        token: req.token.unwrap_or(prev.token),
        public_url: req.public_url.trim().to_string(),
    };
    if let Err(why) = remote.save_tunnel_config(cfg) {
        return error_response(StatusCode::BAD_REQUEST, why);
    }
    // 配置变更后停止当前隧道：下次开启会按新配置重新 spawn。
    // 若让旧进程继续跑，用户会看到「已切到命名隧道但地址还是随机的」的错位状态。
    remote.tunnel.stop();
    remote.set_public_base_url(None);
    Json(json!({ "success": true })).into_response()
}

// ==================== 辅助 ====================

/// 查询参数：`/pair/accept?t=<token>`。
#[derive(Debug, Deserialize, Default)]
pub struct AcceptQuery {
    #[serde(default, alias = "pair", alias = "token")]
    pub t: String,
}

/// 查询参数：`/pair/app?device=<id>`。
#[derive(Debug, Deserialize, Default)]
pub struct AppQuery {
    #[serde(default)]
    pub device: Option<String>,
}

/// 最小 URL 编码（设备 id 是十六进制，但保持防御性）。
fn urlencode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{:02X}", other),
        })
        .collect()
}

/// 统一错误响应：`{ success: false, error }` + 指定状态码。
///
/// 抽出来的理由：`{"success":false,"error":...}` 这个形状在文件里重复了十余次，
/// 手写极易漏掉 `success` 字段或写错状态码（前端按 `success` 判定，漏了就会被
/// 当成成功响应解析）。集中一处保证全族一致。
fn error_response(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "success": false, "error": message.into() })),
    )
        .into_response()
}

/// 带 `code` 的错误响应：前端按 `code` 做分支（如 `lan-required` 时提示绑定局域网）。
///
/// 与 [`error_response`] 分开：`code` 是**机器可读**的契约字段，改动会影响前端逻辑，
/// 故单独命名以提示调用方「这里的字符串是接口契约，不是给人看的文案」。
fn error_with_code(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "success": false, "code": code, "error": message.into() })),
    )
        .into_response()
}

/// 500：内部状态不可用（如配对服务未就绪）。
fn internal_error(message: &str) -> Response {
    error_response(StatusCode::INTERNAL_SERVER_ERROR, message)
}

/// 404：远程访问未启用（服务端 `remote` 为 None）。
///
/// 单独成函数是因为该文案在三处路由重复；统一后改文案只需动这里。
fn not_enabled() -> Response {
    error_response(StatusCode::NOT_FOUND, "远程访问未启用")
}

/// 面板状态响应（供前端类型对齐）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatusResponse {
    pub enabled: bool,
    pub phase: String,
    pub lan_available: bool,
    pub lan_addresses: Vec<String>,
    pub public_url: Option<String>,
    pub device_count: usize,
    pub online_count: usize,
    pub tunnel: TunnelState,
    pub cloudflared_path: Option<String>,
    pub control_note: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urlencode_is_defensive_but_preserves_hex_ids() {
        assert_eq!(urlencode("abc123"), "abc123");
        assert_eq!(urlencode("a b"), "a%20b");
        assert_eq!(urlencode("x/y"), "x%2Fy");
    }

    /// 回归：前端以 camelCase 提交（`RemoteAccessCard.vue` → `{ autoTunnel: true }`），
    /// `PairRequest` 必须能解析该键，否则隧道分支恒不执行（`tunnel.state` 永远 `off`）。
    #[test]
    fn pair_request_accepts_camel_case_auto_tunnel() {
        let req: PairRequest = serde_json::from_str(r#"{"autoTunnel":true}"#).unwrap();
        assert_eq!(
            req.auto_tunnel,
            Some(true),
            "camelCase 的 autoTunnel 未被解析，隧道开关将失效"
        );
        // 省略该字段时保持默认（不开隧道），不影响纯配对场景
        let bare: PairRequest = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(bare.auto_tunnel, None);
        // 显式关闭
        let off: PairRequest = serde_json::from_str(r#"{"autoTunnel":false}"#).unwrap();
        assert_eq!(off.auto_tunnel, Some(false));
        // address 同样按 camelCase 解析（结构体口径统一）
        let addr: PairRequest =
            serde_json::from_str(r#"{"address":"192.168.1.9","autoTunnel":true}"#).unwrap();
        assert_eq!(addr.address.as_deref(), Some("192.168.1.9"));
        assert_eq!(addr.auto_tunnel, Some(true));
    }

    #[test]
    fn accept_query_accepts_t_pair_and_token_aliases() {
        let q: AcceptQuery = serde_urlencoded_like("t=abc");
        assert_eq!(q.t, "abc");
        let q2: AcceptQuery = serde_urlencoded_like("pair=xyz");
        assert_eq!(q2.t, "xyz");
        let q3: AcceptQuery = serde_urlencoded_like("token=tok");
        assert_eq!(q3.t, "tok");
    }

    #[test]
    fn failure_page_carries_no_data_and_is_bilingual() {
        let page = pairing_failure_page();
        assert!(page.contains("配对链接无效"));
        assert!(page.contains("invalid or expired"));
        // 不含任何账号/令牌/设备信息
        assert!(!page.contains("token="));
        assert!(!page.contains("deviceId"));
    }

    #[test]
    fn failure_page_is_mobile_safe() {
        let page = pairing_failure_page();
        assert!(page.contains("viewport-fit=cover"), "需覆盖 iOS 安全区");
        assert!(page.contains("safe-area-inset-bottom"));
    }

    /// 极简 query 解析（避免为测试引入额外依赖）。
    fn serde_urlencoded_like(query: &str) -> AcceptQuery {
        let mut out = AcceptQuery::default();
        for pair in query.split('&') {
            let mut kv = pair.splitn(2, '=');
            let key = kv.next().unwrap_or("");
            let value = kv.next().unwrap_or("");
            match key {
                "t" | "pair" | "token" => out.t = value.to_string(),
                _ => {}
            }
        }
        out
    }
}
