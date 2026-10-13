//! Web 安全加固：
//! - HTTP 安全响应头中间件（CSP / X-Frame-Options / nosniff / Referrer-Policy）
//! - 高危命令白名单（`requires_admin`），普通用户调用返回 403
//! - 请求体积上限（`/api/invoke` 可携带大 payload，公网入口需设闸）
//! - 公网来源 API 限流（本机桌面/CLI 不受限，见 `api_rate_limit_middleware`）
//!
//! 注意：本地 http（非 https）开发环境**不加 HSTS**，否则浏览器会把本地服务
//! 强制升级到 https 导致打不开。HSTS 仅在 https 环境（反代终止 TLS）才安全。

use axum::{
    extract::{ConnectInfo, Request},
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::{IntoResponse, Response},
};

/// 需要在响应上加的安全头（名称, 值）。
///
/// CSP 说明：本项目前端为**内嵌静态资源**，无内联 `<script>`（dist/index.html
/// 只有外链 module 脚本），但 `<style>`/内联样式较多故放开 `style-src 'unsafe-inline'`。
/// 运行时仅与**同源** API/WS 通信（ws 连的是 `location.host`），少量外部域是 fetch 到
/// 第三方 API（如用户自配的 LLM endpoint）。因此：
/// - `default-src 'self'`
/// - `script-src 'self'`（无 eval / inline script）
/// - `style-src 'self' 'unsafe-inline'`（Vue 内联样式）
/// - `img-src 'self' data: blob:`（图片/头像/base64）
/// - `connect-src 'self'`（同源 API + 同源 ws；外部 API 请求由后端代理，不在此 CSP 范围）
/// - `font-src 'self' data:`
/// - `frame-ancestors 'none'` / `base-uri 'self'` / `form-action 'self'`
const SECURITY_HEADERS: &[(&str, &str)] = &[
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "DENY"),
    ("Referrer-Policy", "strict-origin-when-cross-origin"),
    (
        "Content-Security-Policy",
        // script-src 需要 'unsafe-eval'：vue-i18n 运行时编译消息用 new Function，
        // 无 eval 会导致重度 i18n 页面（设置页）渲染崩溃（2026-09-13 回归修复）。
        "default-src 'self'; \
         script-src 'self' 'unsafe-eval'; \
         style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob:; \
         font-src 'self' data:; \
         connect-src 'self' ws: wss:; \
         object-src 'none'; \
         frame-ancestors 'none'; \
         base-uri 'self'; \
         form-action 'self'",
    ),
];

/// 安全头中间件：给每个响应统一追加安全头。
pub async fn security_headers_middleware(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    for (name, value) in SECURITY_HEADERS {
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(n, v);
        }
    }
    res
}

/// 高危命令表：这些命令**仅管理员**可调用。
///
/// 归类：
/// - 数据全量导入导出（可能带出/篡改全库数据）
/// - 本地文件 / 日志读取（越权读宿主文件系统）
/// - 数据库直连 / 备份（连任意库、备份任意库）
/// - Git 写远程（改远程仓库）
/// - CLI 安装（写宿主）
/// - WireGuard（改网络配置）
///
/// ⚠️ 保守原则：只列**敏感/破坏性**命令，普通用户日常功能（待办/笔记/记账/
/// 服务器查看/nginx 查看等）保持可用，不在此表。
pub fn requires_admin(cmd: &str) -> bool {
    matches!(
        cmd,
        // —— 数据全量导入导出 ——
        "export_all_data"
            | "import_all_data"
            | "import_json"
        // —— 本地文件 / 日志 ——
        | "read_log_file"
            | "find_log_matches"
            | "read_log_cache_file"
            // —— 数据库直连 / 备份 ——
            | "db_connect"
            | "db_backup_create"
            | "db_backup_restore"
            | "db_backup_delete"
            // —— Git 写远程 ——
            | "git_sync_configure"
            | "git_sync_init"
            | "git_sync_pull"
            | "git_sync_push"
            // —— CLI 安装（写宿主）——
            | "install_cli"
            // —— WireGuard（改配置/删配置；连接开关是本机行为，单用户自用为主，不加 admin 门）——
            | "wireguard_add"
            | "wireguard_update"
            | "wireguard_delete"
            | "wireguard_parse_conf"
    )
}


/// 单次请求体上限：8 MiB。
///
/// 取值权衡：正常业务里最大的 payload 是**批量备份导入**与**大表 SQL**，
/// 实测都在数 MiB 内；8 MiB 给出余量。此前完全无上限 —— 公网入口一个
/// `Content-Length: 10G` 的请求就能把内存打爆（OOM），且由于要读完 body
/// 才鉴权，连未登录请求都能触发。
pub const MAX_REQUEST_BODY_BYTES: usize = 8 * 1024 * 1024;

/// 从请求头解析「真实客户端 IP」，作为限流 key。
///
/// **为什么不能只看 TCP 对端**：cloudflared 与本服务同机，隧道流量回连时对端
/// 恒为 `127.0.0.1` —— 用它做 key 会让所有公网用户共用一个桶（一人刷爆全员被限），
/// 或反过来把全世界的公网流量当成"本机"而不限。
///
/// 安全前提：转发头**仅在 TCP 对端确为回环时**才被采信（与 `gate.rs` 同一原则）——
/// 否则直连者可以伪造 `cf-connecting-ip` 来绕过限流。
pub fn client_key_for_limiter(
    connect_addr: Option<&std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
) -> String {
    let is_loopback = crate::remote::gate::is_loopback_addr(connect_addr);
    if is_loopback {
        // 回环连接才信任转发头（此时才可能是隧道）
        for name in ["cf-connecting-ip", "x-forwarded-for"] {
            if let Some(v) = headers.get(name).and_then(|v| v.to_str().ok()) {
                // x-forwarded-for 可能是逗号分隔链，取第一个（最靠近客户端）
                let first = v.split(',').next().unwrap_or("").trim();
                if !first.is_empty() {
                    return format!("fwd:{}", first);
                }
            }
        }
    }
    match connect_addr {
        Some(a) => format!("tcp:{}", a.ip()),
        None => "unknown".to_string(),
    }
}

/// 请求体上限中间件：按 `Content-Length` 提前拒绝超大请求。
///
/// 提前看 `Content-Length` 而非读满再判，是为了**在读入前**就断开 ——
/// 否则攻击者仍能靠持续发送逼出内存分配。
pub async fn body_limit_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Some(len) = req
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
    {
        if len > MAX_REQUEST_BODY_BYTES {
            return (
                axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                axum::Json(serde_json::json!({
                    "success": false,
                    "error": format!(
                        "请求体过大（{} 字节，上限 {} 字节）",
                        len, MAX_REQUEST_BODY_BYTES
                    )
                })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

/// 公网来源的 API 限流中间件。
///
/// **仅对非本机来源生效**：桌面端 Web 模式、CLI、本机脚本都不该被限流影响
/// （它们本来就跑在同一台机器上，限流对它们没有安全意义，只会误伤）。
pub async fn api_rate_limit_middleware(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::state::AppState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let connect_info = req
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .cloned();

    // 本机来源直接放行（与门控的「真本机」判定同源，避免出现
    // 「门控放行但限流拦截」的不一致）
    if crate::remote::gate::is_local_request_from(connect_info.as_ref(), req.headers()) {
        return next.run(req).await;
    }

    let key = client_key_for_limiter(
        connect_info.as_ref().map(|c| &c.0),
        req.headers(),
    );
    if !state.api_limiter.check_and_record(&key) {
        tracing::warn!("[安全] API 限流命中，来源={}", key);
        return (
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({
                "success": false,
                "error": "请求过于频繁，请稍后重试"
            })),
        )
            .into_response();
    }
    next.run(req).await
}


/// 报文加密中间件：透明解密请求体、加密响应体。
///
/// # 触发条件
///
/// 仅当请求带 `X-SuperTool-Encrypted: 1` 头（且 body 是 [`Envelope`] 信封）时启用。
/// **不做强制**：这样旧前端、CLI、IM 桥仍走明文，且前端可在探测失败时优雅降级。
///
/// # 处理流程
///
/// 1. 读入请求体 → 解析信封 → 解密 → **替换请求体为明文 JSON**（下游 handler 无感）；
/// 2. 调下游 → 拿到响应体 → 用**同一会话密钥 + 请求的 seq** 加密 → 替换响应体。
///
/// # 与 TLS 的关系
///
/// TLS 保护传输段，本层保护「中间方终止 TLS 后的明文可见性」。两层叠加，
/// 任何单一环节被突破都不会直接暴露服务器密码/SQL。
pub async fn msg_crypto_middleware(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::state::AppState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    // 未声明加密 → 原样放行（旧客户端/CLI 路径）
    let encrypted = req
        .headers()
        .get("x-supertool-encrypted")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == "1");
    if !encrypted || !state.msg_crypto.is_enabled() {
        return next.run(req).await;
    }

    // 解构请求，取出 body
    let (mut parts, body) = req.into_parts();
    let body_bytes = match axum::body::to_bytes(body, MAX_REQUEST_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => {
            return (
                axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                axum::Json(serde_json::json!({ "success": false, "error": "请求体过大" })),
            )
                .into_response()
        }
    };

    let envelope: crate::msg_crypto::Envelope = match serde_json::from_slice(&body_bytes) {
        Ok(e) => e,
        Err(e) => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({
                    "success": false,
                    "error": format!("加密信封格式错误: {}", e)
                })),
            )
                .into_response()
        }
    };

    // 记住会话与序号：响应要用同一会话的密钥 + 同一 seq 加密
    let session_id = envelope.session_id.clone();
    let seq = envelope.seq;

    let plaintext = match state.msg_crypto.decrypt_request(&envelope) {
        Ok(p) => p,
        Err(why) => {
            // 解密失败**不泄露细节**给客户端（避免成为解密预言机）；
            // 具体原因只进日志供运维排查。
            tracing::warn!("[安全] 报文解密失败: {}", why);
            return (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({ "success": false, "error": "报文解密失败" })),
            )
                .into_response();
        }
    };

    // 移除加密标记：下游若再检查会误判
    parts.headers.remove("x-supertool-encrypted");

    // 用明文替换请求体，下游 handler 完全无感知
    let forwarded = axum::http::Request::from_parts(parts, axum::body::Body::from(plaintext.into_bytes()));
    let upstream = next.run(forwarded).await;

    // 加密响应体（含错误响应：状态码保留，密文里带原始 JSON）
    let status = upstream.status();
    let resp_headers = upstream.headers().clone();
    let resp_bytes = match axum::body::to_bytes(upstream.into_body(), MAX_RESPONSE_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => return (status, "响应体过大，无法加密").into_response(),
    };

    // 非文本响应（文件下载等）不做加密：前端按 Content-Type 分流
    let is_json = resp_headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("json"));
    if !is_json {
        return (status, resp_headers, resp_bytes).into_response();
    }

    let plain = String::from_utf8_lossy(&resp_bytes).to_string();
    match state.msg_crypto.encrypt_response(&session_id, seq, &plain) {
        Ok(env) => {
            let body = match serde_json::to_vec(&env) {
                Ok(b) => b,
                Err(_) => return (status, "响应加密失败").into_response(),
            };
            let mut res = (status, body).into_response();
            res.headers_mut().insert(
                axum::http::header::CONTENT_TYPE,
                axum::http::HeaderValue::from_static("application/json"),
            );
            // 标记响应已加密，前端据此解密
            res.headers_mut().insert(
                axum::http::HeaderName::from_static("x-supertool-encrypted"),
                axum::http::HeaderValue::from_static("1"),
            );
            res
        }
        Err(why) => {
            tracing::error!("[安全] 响应加密失败: {}", why);
            (status, "响应加密失败").into_response()
        }
    }
}

/// 响应体加密上限（比请求宽：列表/查询结果可能很大；超限则原样返回明文，
/// 由前端按是否带加密标记判断 —— 宁可个别大响应不加密，也不能失败）。
pub const MAX_RESPONSE_BODY_BYTES: usize = 32 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_risk_commands_require_admin() {
        for cmd in [
            "export_all_data",
            "import_all_data",
            "import_json",
            "read_log_file",
            "find_log_matches",
            "read_log_cache_file",
            "db_connect",
            "db_backup_create",
            "db_backup_restore",
            "git_sync_push",
            "install_cli",
            "wireguard_delete",
        ] {
            assert!(requires_admin(cmd), "{cmd} 应为 admin-only");
        }
    }

    /// WG 连接开关是本机行为（改路由但不改配置库），日常账号（user 角色）必须可操作。
    /// QA 实测：user 角色点「连接」被 admin 门拦截报「无权执行该操作（仅管理员）」。
    #[test]
    fn wireguard_connect_disconnect_do_not_require_admin() {
        for cmd in ["wireguard_connect", "wireguard_disconnect"] {
            assert!(!requires_admin(cmd), "{cmd} 不应为 admin-only（本机连接开关）");
        }
    }

    #[test]
    fn normal_commands_do_not_require_admin() {
        // 普通用户日常功能必须放行
        for cmd in [
            "get_all_todos",
            "add_todo",
            "get_all_notes",
            "add_note",
            "get_accounting_records",
            "add_accounting_record",
            "get_all_servers",
            "get_server_by_id",
            "nginx_get_config",
            "fetch_nginx_config",
            "db_query",
            "db_get_tables",
            "db_get_schemas",
            "db_get_table_data",
            "wireguard_get_all",
            "wireguard_get_status",
            "wireguard_connect",
            "wireguard_disconnect",
            "git_status",
            "log_tail",
        ] {
            assert!(!requires_admin(cmd), "{cmd} 不应为 admin-only");
        }
    }

    #[test]
    fn header_set_is_complete() {
        let names: Vec<&str> = SECURITY_HEADERS.iter().map(|(n, _)| *n).collect();
        assert!(names.contains(&"X-Content-Type-Options"));
        assert!(names.contains(&"X-Frame-Options"));
        assert!(names.contains(&"Referrer-Policy"));
        assert!(names.contains(&"Content-Security-Policy"));
        // 明确不包含 HSTS（本地 http 会被搞挂）
        assert!(!names.contains(&"Strict-Transport-Security"));
    }
    // ── 限流 key 与体积上限 ──

    fn hdrs(pairs: &[(&str, &str)]) -> axum::http::HeaderMap {
        let mut h = axum::http::HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                axum::http::HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    fn loopback() -> std::net::SocketAddr {
        "127.0.0.1:55555".parse().unwrap()
    }

    fn remote_addr() -> std::net::SocketAddr {
        "203.0.113.9:55555".parse().unwrap()
    }

    #[test]
    fn limiter_key_uses_forwarded_ip_only_over_loopback() {
        // 隧道场景：TCP 对端是回环，真实 IP 在 CF 头里 —— 必须用它做 key，
        // 否则所有公网用户共用一个桶（一人刷爆，全员被限）。
        let key = client_key_for_limiter(
            Some(&loopback()),
            &hdrs(&[("cf-connecting-ip", "198.51.100.7")]),
        );
        assert_eq!(key, "fwd:198.51.100.7");
    }

    #[test]
    fn limiter_key_ignores_forwarded_ip_from_direct_connection() {
        // 直连（非回环）时**不得采信**转发头：否则攻击者可伪造
        // cf-connecting-ip 无限换 key，限流形同虚设。
        let key = client_key_for_limiter(
            Some(&remote_addr()),
            &hdrs(&[("cf-connecting-ip", "1.2.3.4")]),
        );
        assert_eq!(key, "tcp:203.0.113.9", "直连必须按真实 TCP 对端计数");
    }

    #[test]
    fn limiter_key_takes_first_of_xff_chain() {
        // x-forwarded-for 是逗号链，取最左（最靠近客户端）那个
        let key = client_key_for_limiter(
            Some(&loopback()),
            &hdrs(&[("x-forwarded-for", "198.51.100.1, 10.0.0.1, 10.0.0.2")]),
        );
        assert_eq!(key, "fwd:198.51.100.1");
    }

    #[test]
    fn limiter_key_prefers_cf_connecting_ip_over_xff() {
        // Cloudflare 的 CF-Connecting-IP 才是权威值（XFF 可能被中间层追加）
        let key = client_key_for_limiter(
            Some(&loopback()),
            &hdrs(&[
                ("cf-connecting-ip", "198.51.100.7"),
                ("x-forwarded-for", "10.0.0.9"),
            ]),
        );
        assert_eq!(key, "fwd:198.51.100.7");
    }

    #[test]
    fn limiter_key_falls_back_to_tcp_when_no_headers() {
        let key = client_key_for_limiter(Some(&loopback()), &hdrs(&[]));
        assert_eq!(key, "tcp:127.0.0.1");
        // 没有 ConnectInfo 也不能 panic（如某些测试/嵌入式场景）
        assert_eq!(client_key_for_limiter(None, &hdrs(&[])), "unknown");
    }

    #[test]
    fn body_limit_is_bounded_and_not_absurdly_small() {
        // 上限必须存在（此前无限制 → OOM），但也要容得下真实业务
        // （批量备份导入、大表 SQL 都在数 MiB 级）
        assert!(MAX_REQUEST_BODY_BYTES >= 1024 * 1024, "过小会误伤正常业务");
        assert!(MAX_REQUEST_BODY_BYTES <= 64 * 1024 * 1024, "过大失去防 OOM 意义");
        assert_eq!(MAX_REQUEST_BODY_BYTES, 8 * 1024 * 1024);
    }
}
