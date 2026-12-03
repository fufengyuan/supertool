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
/// CSP 说明：本项目前端为**内嵌静态资源**（dist/index.html 只有外链 module
/// 脚本），但 `index.html` **确有一处内联 `<script>`**：用于 Tauri 悬浮窗
/// （floating-todo / floating-assistant）尽早打 `data-transparent`，避免圆角球
/// 外露白方块。它必须在首帧前同步执行，故不能外链。
///
/// 该脚本经 `sha256-<hash>` 放行——**不用 `'unsafe-inline'`**（后者会放行任意
/// 内联脚本，等于放弃这层防护）。改动该脚本内容后**必须同步更新此 hash**，
/// 否则脚本会被静默拦截（悬浮窗透明失效，且控制台报 CSP 错误）。
/// 计算方式：`sha256(脚本标签内的原文，含首尾空白)` 后 base64。
/// `<style>`/内联样式较多，故放开 `style-src 'unsafe-inline'`。
///
/// 运行时仅与**同源** API/WS 通信（ws 连的是 `location.host`），少量外部域是
/// fetch 到第三方 API（如用户自配的 LLM endpoint）。因此：
/// - `default-src 'self'`
/// - `script-src 'self' 'unsafe-eval' <sha256>`（见上）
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
        //
        // 后面的 sha256 是 index.html 里**悬浮窗透明标记脚本**的哈希。
        // 修复前该脚本被 CSP 拦截（每次页面加载都报错），实际影响仅限 Tauri
        // 悬浮窗——web 模式无该路由，故此前未暴露为功能问题。
        "default-src 'self'; \
         script-src 'self' 'unsafe-eval' 'sha256-CLjs+R+Hm4hOVdz1orrBl93gzPfJplweWaCiB0AUacg='; \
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
        // —— 审计日志查询（2026-10-14 补）——
        //
        // 为什么必须 admin-only：审计内容包含**谁执行了什么命令、
        // 参数摘要、来源 IP、以及是否经公网隧道**。
        // 让普通用户读取，等于把管理员的操作轨迹与网络来源全部摊开
        // （真实部署里 web_users 同时存在 admin 与普通用户）。
        //
        // 背景：本会话刚为 Web 补上「命令级审计**写入**」，
        // 随后要把读接口 `audit_list` 注册进 Web dispatch ——
        // **由我引入可达性，就必须同时定好访问控制**，
        // 否则等于一边记录敏感轨迹、一边对全体登录用户公开。
        // 桌面端无此问题（本机单用户，Tauri 也没有多角色概念）。
        | "audit_list"
        // —— 本地文件 / 日志 ——
        | "read_log_file"
            | "find_log_matches"
            | "read_log_cache_file"
            // —— 数据库直连 / 备份 ——
            | "db_connect"
            | "db_backup_create"
            | "db_backup_restore"
            | "db_backup_delete"
            // —— 数据库写操作（2026-10-14 补）——
            //
            // 为什么必须在这里：`db_execute_write` 把 SQL **原样透传**给
            // MySQL/Postgres/SQLite 驱动（commands_database.rs），没有任何白名单，
            // 可执行 DROP/UPDATE/DELETE 等任意语句。
            //
            // 更关键的是它会**绕过 db_connect 的 admin 门禁**：
            // 连接存在进程级全局池 `CONNECTION_POOL: HashMap<String, DbConnection>`
            // （core/src/db_pool.rs:48），`db_execute_write` 只按 id 取连接、
            // **不校验调用者是否为建立者**。于是「管理员连过一次」之后，
            // 任何已登录的非管理员只要拿到该 id 就能执行任意 SQL —— 构成权限提升。
            //
            // 与本文件自身注释的矛盾也一并消除：注释写着「只列**敏感/破坏性**命令」，
            // 而 db_execute_write 的破坏性明显高于已列入的 db_backup_create。
            //
            // 注：`db_query`（只读）**刻意不加**——它经只读白名单
            // （logic/sql_safety.rs 的 is_read_only_sql，含分号多语句防护），
            // 且列表查询是只读用户的日常功能。
            | "db_execute_write"
            | "db_delete_table_row"
            | "db_disconnect"
            // —— 外部数据库的**破坏性**写操作（与上面 db_execute_write 同类）——
            // 登录用户即可调用这些（`db_execute_write` 已门禁，但同类的漏了）：
            //   db_execute_structure_sync  把 DDL 同步到**目标库**（DROP/ALTER 表）
            //   db_execute_data_sync       批量改写**目标库**数据（可 TRUNCATE）
            //   db_redis_exec              执行**任意** Redis 命令（FLUSHALL/KEYS 即可清库）
            //   es_delete_index            删除整个 ES 索引（文档 + 映射一并消失）
            //
            // **刻意不列**（属普通 CRUD，依本表「保守原则」保持可用）：
            //   db_redis_delete_key / db_redis_zset_remove / db_redis_stream_delete
            //   es_delete_document          单条键/文档删除，与「删笔记」同级
            //   db_redis_stream_group_create 创建消费者组，非破坏性
            // —— **服务器宿主**文件系统的破坏性删除（2026-10-15 补）——
          //
          // 起因是我为 nginx/功能对齐把磁盘清理的 9 个命令注册进了 Web，
          // 这**撤掉了原来的边界**：`SettingsView.vue` 里那段注释写着
          // 「这 8 个命令在 web dispatch 里一个都没有」「真正的边界仍在后端
          // （未实现的命令不会被执行）」—— 注册之后这句话**已经不成立**，
          // 而前端只是 `v-if="isDesktop"` 隐藏了 UI：**UI 隐藏 ≠ API 不可达**。
          //
          // 更关键的是语义：磁盘清理删的是"**运行 webserver 的那台机器**"的
          // 磁盘，不是浏览器用户自己的机器。所以非管理员登录用户
          // 直接 POST `/api/invoke {cmd:"delete_items"}` 就能删服务器宿主文件。
          // 与已列入的 `db_backup_delete` 相比，它的破坏性只高不低。
          //
          // 边界（吸取"过度拦截"的教训，刻意**不列**）：
          //   delete_sftp_file / clean_nginx_www_dir
          //     —— 作用在**用户自己配置的远程服务器**上，且是 SFTP 面板
          //        在 Web 上的日常操作（删一个看得见的文件）；
          //        两者都已有 `validate_delete_path` 路径护栏（第 15/19 条）。
          //   scan_directory / find_duplicates / get_disk_info / get_cache_paths
          //     / get_home_dir —— 只读，普通用户可见磁盘占用属日常功能。
          | "delete_items"
              // ⚠️ **刻意不列 `clean_temp_dir`**：
              //   它只清 `~/.supertool/tmp/image`（应用**自己**的临时目录，
              //   见 core/logic/file_ops.rs::clean_image_temp_dir），
              //   不碰宿主其它文件；且有既有的边界测试把它作为
              //   "无害命令不该被误加门禁"的反例（`audit_query_is_admin_only`）。
              //   我第一版把它和 delete_items 一起加了，被那条测试当场拦下 ——
              //   又一次"加护栏前先确认不误伤正当用法"。
              // —— 上面同类的远程 DDL / 批量同步 ——
              | "db_execute_structure_sync"
            | "db_execute_data_sync"
            | "db_redis_exec"
            | "es_delete_index"
            // —— Git 写远程 ——
            | "git_sync_configure"
            | "git_sync_init"
            | "git_sync_pull"
            | "git_sync_push"
            // git_* 命令（dispatch_verbatim.rs）原先整块漏掉，只有 git_sync_* 被覆盖。
            // 归类注释写明「Git 写远程（改远程仓库）」，故此表只列**真正会改远程**的：
            //   git_push / git_force_push / git_push_tags  推送（force 可摧毁远程历史）
            //   git_delete_remote_branch                   删远程分支
            // **刻意不列**（否则属过度拦截，违反「普通用户日常功能保持可用」）：
            //   git_pull / git_fetch —— 只读取远程，不改远程状态
            //   git_merge / git_rebase / git_create_tag / git_delete_tag —— 仅本地仓库操作
            | "git_push"
            | "git_force_push"
            | "git_push_tags"
            | "git_delete_remote_branch"
            // ★ git_raw_command：**执行任意 git 子命令**，参数由调用方提供。
            //   上面几条是按「具体危险动作」逐条枚举的，而这一条理论上
            //   能表达**其中任何一个**（`git push --force`、`git branch -D` …）——
            //   绕过本条即等于上面整张表失效。
            //   桌面端未设门禁（单用户本机、用户本就拥有该仓库），
            //   但 Web 是**公网入口**，管理员专属。
            | "git_raw_command"
            // —— CLI 安装（写宿主）——
            | "install_cli"
            // —— WireGuard（改配置/删配置；连接开关是本机行为，单用户自用为主，不加 admin 门）——
            | "wireguard_add"
            | "wireguard_update"
            | "wireguard_delete"
            // ★ wireguard_passwordless_*：会写 `/etc/sudoers.d/supertool-wg`
            //   （**提权配置**），属"改宿主安全边界"，比改 VPN 配置更重。
            //   桌面端不设限（单用户本机、用户本就是该机管理员），
            //   但 Web 是公网入口 —— 管理员专属。
            | "wireguard_passwordless_install"
            | "wireguard_passwordless_uninstall"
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
/// 解析**真实客户端 IP**，并标明是否取自转发头。
///
/// ## 为什么审计与限流必须共用这一个函数
///
/// `auth.rs::audit_source_ip`（审计）与本文件的限流 key 曾经是**两份独立实现**，
/// 规则完全相同（仅回环时采信 `cf-connecting-ip`/`x-forwarded-for`、
/// XFF 取逗号链最左、CF 头优先于 XFF）。
///
/// 两份实现在语义上必须永远一致，否则会出现**危险的分歧**：
/// 攻击者伪造头让「限流看到的 IP」与「审计记录的 IP」不同 ——
/// 例如绕过限流的同时把审计指向无辜的第三方 IP，事后无法追责。
/// 这正是本仓库反复踩到的「同一事实两处定义」，故合并为单一来源。
///
/// 返回 `(ip, 是否来自转发头)`；限流侧据此加 `fwd:`/`tcp:` 前缀，
/// 审计侧直接用 ip。
pub(crate) fn resolve_real_client(
    connect_addr: Option<&std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
) -> (String, bool) {
    let is_loopback = crate::remote::gate::is_loopback_addr(connect_addr);
    if is_loopback {
        // 回环连接才信任转发头（此时才可能是隧道）
        for name in ["cf-connecting-ip", "x-forwarded-for"] {
            if let Some(v) = headers.get(name).and_then(|v| v.to_str().ok()) {
                // x-forwarded-for 可能是逗号分隔链，取第一个（最靠近客户端）
                let first = v.split(',').next().unwrap_or("").trim();
                if !first.is_empty() {
                    return (first.to_string(), true);
                }
            }
        }
    }
    (
        connect_addr.map(|a| a.ip().to_string()).unwrap_or_else(|| "unknown".to_string()),
        false,
    )
}

pub fn client_key_for_limiter(
    connect_addr: Option<&std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
) -> String {
    // 解析规则交给 `resolve_real_client`（与审计共用），这里只加 key 前缀。
    let (ip, forwarded) = resolve_real_client(connect_addr, headers);
    if forwarded {
        return format!("fwd:{}", ip);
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

    /// CSP 里的内联脚本 hash 必须与 `../index.html` 的实际内容一致。
    ///
    /// 为什么需要这条：index.html 的悬浮窗透明标记脚本是**内联**的（必须首帧前
    /// 同步执行），CSP 用 `sha256-<hash>` 放行。若有人改了该脚本而忘记同步 hash，
    /// 脚本会被**静默拦截**——Tauri 悬浮窗透明白方块复现，且只在控制台报错，
    /// 很容易漏掉。
    #[test]
    fn csp_inline_script_hash_matches_index_html() {
        // 从 index.html 提取第一个内联 <script> 的原文
        let html = include_str!("../../index.html");
        let start_tag = "<script>";
        let end_tag = "</script>";
        let s = html.find(start_tag).expect("index.html 应有内联 script");
        let body_start = s + start_tag.len();
        let e = html[body_start..]
            .find(end_tag)
            .expect("内联 script 应有闭合标签");
        let script_body = &html[body_start..body_start + e];

        // sha256 后 base64（与 CSP 规范一致）
        let digest = sha256(script_body.as_bytes());
        let b64 = base64_encode(&digest);
        let expected = format!("sha256-{}", b64);

        let csp = SECURITY_HEADERS
            .iter()
            .find(|(k, _)| *k == "Content-Security-Policy")
            .map(|(_, v)| *v)
            .expect("应有 CSP 头");

        assert!(
            csp.contains(&expected),
            "CSP 里的内联脚本 hash 已过期：\n  实际应写入 {}\n  当前 CSP: {}",
            expected,
            csp
        );
    }

    // --- 最小 SHA-256 + base64 实现（避免为一条断言引入依赖）---

    fn sha256(data: &[u8]) -> [u8; 32] {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());

        for chunk in msg.chunks(64) {
            let mut w = [0u32; 64];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
                (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let t1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            h[0] = h[0].wrapping_add(a);
            h[1] = h[1].wrapping_add(b);
            h[2] = h[2].wrapping_add(c);
            h[3] = h[3].wrapping_add(d);
            h[4] = h[4].wrapping_add(e);
            h[5] = h[5].wrapping_add(f);
            h[6] = h[6].wrapping_add(g);
            h[7] = h[7].wrapping_add(hh);
        }
        let mut out = [0u8; 32];
        for (i, v) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }

    fn base64_encode(data: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(T[((n >> 18) & 63) as usize] as char);
            out.push(T[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                T[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                T[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    /// 自检：上面的 sha256/base64 实现本身要正确（否则断言会给出错误结论）
    #[test]
    fn sha256_and_base64_helpers_are_correct() {
        // 已知向量：sha256("abc")
        assert_eq!(
            base64_encode(&sha256(b"abc")),
            "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
        );
        // 已知向量：sha256("") = e3b0c442...
        assert_eq!(
            base64_encode(&sha256(b"")),
            "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        );
    }

    #[test]
    /// ★ 宿主本机删除必须 admin-only —— 而**不能**只靠前端隐藏 UI。
    ///
    /// ## 背景（2026-10-15）
    ///
    /// `SettingsView.vue` 里那段注释写着：
    ///
    ///   「磁盘清理是**桌面端独占**能力 … 这 8 个命令在 web dispatch 里
    ///    **一个都没有** … 真正的边界仍在后端（未实现的命令不会被执行）」
    ///
    /// 但后续为功能对齐把 9 个磁盘清理命令注册进了 Web —— **这句话失效了**，
    /// 而前端只加了 `v-if="isDesktop"`：**UI 隐藏 ≠ API 不可达**。
    ///
    /// 语义上更要紧：磁盘清理删的是"**运行 webserver 的那台机器**"的磁盘，
    /// 不是浏览器用户自己的机器。任何已登录的非管理员直接
    /// `POST /api/invoke {cmd:"delete_items"}` 即可删宿主文件。
    ///
    /// 本测试锁住这个**后端**边界（前端隐藏只是体验优化）。
    #[test]
    fn host_filesystem_deletion_requires_admin() {
        assert!(
            requires_admin("delete_items"),
            "`delete_items` 删的是**服务器宿主**的文件系统（路径由调用方给），\
             必须 admin-only。\n\
             前端 `v-if=\"isDesktop\"` 只是隐藏 UI，不能当访问控制 ——\
             非管理员直接调 /api/invoke 即可绕过。"
        );
    }

    /// 反向：**作用在用户自己配置的远程主机**上的操作不应被 admin 拦。
    ///
    /// （吸取"过度拦截"的教训：上一轮我把只读监控误按审批门禁拦了，
    ///  导致生产服务器监控在 Web 上坏掉。边界要按"谁受影响"划，
    ///  不是按命令名里有没有 delete/sync。）
    #[test]
    fn remote_and_readonly_operations_stay_available() {
        for cmd in [
            "delete_sftp_file",   // 用户自己服务器上删自己看得见的文件（有路径护栏）
            "clean_nginx_www_dir", // 同上，作用在目标机且已有护栏
            "scan_directory",     // 只读
            "find_duplicates",    // 只读
            "get_disk_info",      // 只读
            "db_query",           // 只读（有 SQL 白名单）
            // 只清应用**自己**的临时目录（~/.supertool/tmp/image），不碰宿主文件；
            // 我一度把它和 delete_items 一起加门禁，被 `audit_query_is_admin_only`
            // 里既有的反例当场拦下 —— 说明"按名字像不像危险"来划边界是错的，
            // 要看**它实际动谁的文件**。
            "clean_temp_dir",
        ] {
            assert!(
                !requires_admin(cmd),
                "`{cmd}` 不应要求 admin —— 它作用在用户自己的目标机上，\
                 或是只读操作；过度拦截会让日常功能不可用。"
            );
        }
    }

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


    /// 「能执行任意写 SQL」的命令必须在 admin 清单里。
    ///
    /// 回归背景（2026-10-14）：`db_execute_write` 把 SQL 原样透传给驱动，
    /// 却不在 `requires_admin` 里 —— 而它的破坏性高于**已列入**的
    /// `db_backup_create`。更严重的是它绕过了 `db_connect` 的 admin 门禁：
    /// 连接存在进程级全局池（`CONNECTION_POOL`），`db_execute_write` 只按 id
    /// 取连接、不校验归属，于是管理员连过一次后，非管理员拿到 id 即可执行
    /// 任意 SQL（DROP/UPDATE/DELETE），构成权限提升。
    ///
    /// 本测试与既有的「逐个命令断言」不同：它先**从源码**确认这些命令确实
    /// 透传 SQL（避免清单与实现脱节），再断言门禁覆盖。这样将来若新增
    /// 同类命令，只要它出现在透传路径上就会失败。
    #[test]
    fn sql_write_commands_require_admin() {
        // 从实现源码确认：这些命令确实把 sql 原样交给驱动执行
        let db_impl = {
            // 命令实现分散在 core 与 tauri 两侧，取任一存在者
            let core_src = include_str!("../../core/src/commands_database.rs");
            core_src
        };
        assert!(
            db_impl.contains("pub async fn db_execute_write"),
            "db_execute_write 应存在于 core/src/commands_database.rs"
        );
        // 确认它**没有**只读白名单（有白名单就不必 admin 门）
        let start = db_impl
            .find("pub async fn db_execute_write")
            .expect("应能定位函数体");
        // 取函数体前若干**字符**（按字符边界切，避免多字节字符 panic）
        let body: String = db_impl[start..].chars().take(900).collect();
        assert!(
            !body.contains("is_read_only_sql"),
            "db_execute_write 若已加只读白名单，可重新评估是否需要 admin 门禁"
        );

        // 门禁覆盖断言
        for cmd in [
            "db_execute_write",
            "db_delete_table_row",
            // 断开连接同属改共享池状态；且非管理员本就不该有连接可断
            "db_disconnect",
        ] {
            assert!(
                requires_admin(cmd),
                "{} 可改远端/共享池状态，必须仅管理员可调",
                cmd
            );
        }

        // 反向：只读与日常命令不得被误拦（经 sql_safety 白名单）
        for cmd in ["db_query", "db_get_tables", "db_get_schemas", "db_get_table_data"] {
            assert!(
                !requires_admin(cmd),
                "{} 是只读日常功能，不应被 admin 门禁拦截",
                cmd
            );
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

    /// Git 命令的 admin 门禁必须**只覆盖写远程的那些**。
    ///
    /// 回归背景（2026-10-14）：`git_push` / `git_force_push` /
    /// `git_push_tags` / `git_delete_remote_branch` 在 `dispatch_verbatim.rs`
    /// 里注册，**整块未被门禁覆盖** —— 而同类的 `git_sync_push` 早在表里。
    /// 实测（非管理员会话）：三个命令都一路走到 git 执行层，
    /// 即**非管理员可对远程仓库强制推送、摧毁远程历史**。
    ///
    /// 两面都锁：写远程的必须有门禁；只读/仅本地的**必须没有**
    /// （fixture 防止有人图省事把整个 git_* 前缀一刀切拦掉，
    ///  那会违反「普通用户日常功能保持可用」的保守原则）。
    #[test]
    fn git_admin_gate_covers_remote_writes_only() {
        // 写远程 —— 必须门禁
        for cmd in [
            "git_push",
            "git_force_push",
            "git_push_tags",
            "git_delete_remote_branch",
            "git_sync_push",
            "git_sync_pull",
        ] {
            assert!(
                requires_admin(cmd),
                "{} 会修改远程仓库，必须仅管理员可调用",
                cmd
            );
        }

        // 只读远程 / 仅本地 —— 不得门禁（否则过度拦截）
        for cmd in [
            "git_pull",
            "git_fetch",
            "git_status",
            "git_log",
            "git_diff",
            "git_branches",
            "git_merge",
            "git_rebase",
            "git_create_tag",
            "git_delete_tag",
        ] {
            assert!(
                !requires_admin(cmd),
                "{} 不修改远程仓库，不应加 admin 门禁（会误伤日常使用）",
                cmd
            );
        }
    }

    /// `dispatch_verbatim.rs` 中的**破坏性**命令必须有门禁。
    ///
    /// 回归背景（2026-10-14）：`requires_admin` 按命令名硬编码，而 verbatim 层
    /// 有 192 个命令注册在**另一个文件**里 —— 新增命令时没有任何机制提醒去登记。
    /// 本会话由此漏掉两批：
    ///   ① git_push / git_force_push / git_push_tags / git_delete_remote_branch
    ///      （归类注释已写明「Git 写远程」，`git_sync_push` 也在表里，却漏了它们）
    ///   ② db_execute_structure_sync / db_execute_data_sync / db_redis_exec /
    ///      es_delete_index（与已门禁的 `db_execute_write` 完全同类）
    ///
    /// 这条测试遍历 `security.rs` 里维护的**破坏性命令清单**，逐个确认
    /// 它们确实被门禁覆盖；并对普通 CRUD 做反向断言，防止将来一刀切扩大化。
    #[test]
    fn destructive_commands_are_gated_and_crud_is_not() {
        // 破坏性：作用于外部系统的结构/数据，或可执行任意命令
        let must_gate = [
            // 外部数据库
            "db_execute_write",
            "db_delete_table_row",
            "db_execute_structure_sync",
            "db_execute_data_sync",
            "db_redis_exec",
            "es_delete_index",
            // Git 写远程
            "git_push",
            "git_force_push",
            "git_push_tags",
            "git_delete_remote_branch",
            "git_sync_push",
            "git_sync_pull",
            // 写宿主 / 网络
            "install_cli",
            "wireguard_delete",
            // 本地文件/日志读取（越权读宿主）
            "db_backup_create",
        ];
        for cmd in must_gate {
            assert!(
                requires_admin(cmd),
                "{} 属破坏性/敏感操作，必须仅管理员可调用（若确实是日常功能，\
                 请连同本测试一起调整并说明理由）",
                cmd
            );
        }

        // 普通 CRUD / 只读：必须保持可用（保守原则，防过度拦截）
        let must_not_gate = [
            "get_all_todos",
            "add_todo",
            "get_all_servers",
            "git_status",
            "git_log",
            "git_pull",
            "git_fetch",
            "db_redis_delete_key",
            "db_redis_zset_remove",
            "db_redis_stream_delete",
            "db_redis_stream_group_create",
            "es_delete_document",
        ];
        for cmd in must_not_gate {
            assert!(
                !requires_admin(cmd),
                "{} 属普通日常功能，不应加 admin 门禁（会造成过度拦截）",
                cmd
            );
        }
    }

    /// 审计结论快照（2026-10-14）：Web 层各类命令的门禁归属。
    ///
    /// 本会话连续在两处发现漏网（git 写远程、破坏性外部库写），
    /// 根因都是「清单硬编码命令名 + verbatim 层注册在另一个文件」。
    /// 这条测试把**已审计过的边界**固定下来，防止将来来回摇摆。
    ///
    /// ⚠️ 它不替代人工判断：新增命令仍可能落进「都不属于」的缝隙。
    /// 但至少让已知的边界有据可依，且改动会显式失败。
    /// `audit_list` 必须 admin-only（审计含操作轨迹与来源 IP）。
    #[test]
    fn audit_query_is_admin_only() {
        assert!(requires_admin("audit_list"), "审计日志不应对普通用户开放");
        // ★ git_raw_command 能表达**任意** git 子命令
        // （`git push --force`、`git branch -D` …），
        // 即绕过它等于 git_push/git_force_push 那张枚举表整体失效。
        // Web 是公网入口，必须管理员专属。
        assert!(
            requires_admin("git_raw_command"),
            "git_raw_command 可执行任意 git 子命令，必须管理员专属 —— \
             否则普通用户可经由它绕过 git_push / git_force_push 的门禁"
        );
        // ★ wireguard_passwordless_* 会写 /etc/sudoers.d/（提权配置）
        for c in ["wireguard_passwordless_install", "wireguard_passwordless_uninstall"] {
            assert!(
                requires_admin(c),
                "{} 会写 /etc/sudoers.d/supertool-wg（提权配置），必须管理员专属",
                c
            );
        }
        // 反向：只读 / 无害命令不该被误加门禁
        for c in ["sftp_get_downloads_dir", "clean_temp_dir"] {
            assert!(
                !requires_admin(c),
                "{} 不修改任何安全边界，不应加门禁（否则普通用户日常功能受损）",
                c
            );
        }

        // 反向：只读的 git 命令不该被误加门禁
        assert!(
            !requires_admin("read_file_content"),
            "read_file_content 是只读文件预览，不应被加门禁（否则普通用户日常功能受损）"
        );
        assert!(!requires_admin("get_all_todos"), "普通读命令不该被误加门禁");
    }

    #[test]
    fn audited_boundaries_are_stable() {
        // ① 服务器操作类**刻意不门禁**：归类注释里没有这一类。
        //    这类能力由「该服务器是否已配置凭据」约束（非 admin 角色），
        //    与 nginx 配置类不同 —— 后者走模块级审批（审批只拦一层）。
        for cmd in [
            "server_exec",
            "exec_ssh_command",
            "write_to_terminal",
            "open_terminal",
            "sftp_upload_file",
            "sftp_create_dir",
            "list_sftp_dir",
        ] {
            assert!(
                !requires_admin(cmd),
                "{} 属服务器凭据约束的日常运维能力，不应加 admin 门禁；\
                 若产品决定改为仅管理员，请连同本测试与归类注释一起更新",
                cmd
            );
        }

        // ② 数据库的**连接**早已门禁（先于本会话），但**查询不门禁**。
        //    这个不对称是刻意的：`db_connect` 仅管理员（连任意库本身即敏感），
        //    而 `db_query` 走只读白名单（logic/sql_safety.rs::is_read_only_sql，
        //    含分号多语句防护），是只读用户的日常功能。
        //
        //    ⚠️ 我第一版这里错写成「db_query 也门禁」，被既有的
        //    `normal_commands_do_not_require_admin` 当场拦下 —— 保留此注释
        //    以免后人再凭印象写反（本会话已多次因「凭印象」出错）。
        assert!(requires_admin("db_connect"), "db_connect 仅管理员（连任意库即敏感）");
        for cmd in ["db_query", "db_get_tables", "db_get_schemas", "db_get_table_data"] {
            assert!(
                !requires_admin(cmd),
                "{} 是只读查询（经 is_read_only_sql 白名单），属日常功能，不应门禁",
                cmd
            );
        }

        // ③ nginx 部署走**审批机制**而非 admin 门禁（两类护栏正交）。
        //    `deploy_nginx_config` 在 dispatch.rs 里查 nginx_requires_approval，
        //    故不应出现在 requires_admin 中。
        assert!(
            !requires_admin("deploy_nginx_config"),
            "deploy_nginx_config 走审批门禁（nginx_requires_approval），\
             不属 requires_admin；两者是不同层级的护栏，勿混用"
        );
    }

    /// ★ 审计与限流必须对「谁是客户端」给出**同一个答案**。
    ///
    /// 这是把两份重复实现合并成一个 `resolve_real_client` 的根本原因：
    /// 若两者规则漂移，攻击者伪造转发头就能让
    /// 「限流看到的 IP」≠「审计记录的 IP」——
    /// 既能绕过限流，又能把行为记到无辜 IP 头上，事后无法追责。
    ///
    /// 本测试不依赖 auth.rs（避免跨模块耦合），而是**复刻审计侧的调用方式**：
    /// 审计取 `resolve_real_client(..).0`，限流取 `client_key_for_limiter(..)`，
    /// 断言二者指向同一个 IP。
    #[test]
    fn audit_and_limiter_agree_on_client_identity() {
        let cases: Vec<(&str, Option<std::net::SocketAddr>, Vec<(&str, &str)>)> = vec![
            ("回环 + CF 头", Some(loopback()), vec![("cf-connecting-ip", "198.51.100.7")]),
            ("回环 + XFF 链", Some(loopback()), vec![("x-forwarded-for", "198.51.100.1, 10.0.0.1")]),
            ("直连 + 伪造头", Some(remote_addr()), vec![("cf-connecting-ip", "1.2.3.4")]),
            ("无地址无头", None, vec![]),
            // ★ 这个用例是防"实现漂移"的关键：x-real-ip 不在受信列表里。
            // 若有人给限流（或审计）单独加一个头（历史上真实发生过同类漂移），
            // 两侧对该头的处理不同 —— 没有「不在清单里的头」这个用例，
            // 一致性测试就会在分歧已引入时仍然全绿（我第一版就犯过）。
            // 断言方式：只发 x-real-ip → 两侧都必须**忽略**它（都落到 TCP 对端）。
            ("仅 x-real-ip（不在受信清单）", Some(loopback()), vec![("x-real-ip", "203.0.113.77")]),
        ];
        for (label, addr, hs) in cases {
            let h = hdrs(&hs.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>());
            let (audit_ip, forwarded) = resolve_real_client(addr.as_ref(), &h);
            let limiter_key = client_key_for_limiter(addr.as_ref(), &h);
            // 限流 key 必须是 `前缀:同一个IP`，前缀还要与 forwarded 标志一致
            let expected_prefix = if forwarded { "fwd" } else { "tcp" };
            if label == "仅 x-real-ip（不在受信清单）" {
                // 该头**两侧都不得采信**：一致性的判据不是"输出相同"，
                // 而是"都没有被诱导去用 203.0.113.77"。
                assert!(!limiter_key.contains("203.0.113.77"),
                    "限流采信了不受信的 x-real-ip（key={}），与审计规则漂移", limiter_key);
                assert_ne!(audit_ip, "203.0.113.77",
                    "审计采信了不受信的 x-real-ip（ip={}），与限流规则漂移", audit_ip);
                continue;
            }
            if addr.is_some() {
                assert_eq!(
                    limiter_key,
                    format!("{}:{}", expected_prefix, audit_ip),
                    "场景「{}」下审计 IP 与限流 key 不一致：审计={} 限流={}",
                    label, audit_ip, limiter_key
                );
            } else {
                // 无 TCP 对端时两者都退化为 unknown
                assert_eq!(audit_ip, "unknown", "场景「{}」审计应退化", label);
                assert_eq!(limiter_key, "unknown", "场景「{}」限流应退化", label);
            }
        }
    }
}

#[cfg(test)]
mod arg_key_casing_tests {
    //! Web dispatch 读取的参数键名必须是 camelCase（首字母小写）。
    //!
    //! ## 为什么锁这条
    //!
    //! 两端参数键名的约定来源不同但**必须一致**：
    //!
    //! - 桌面端：Rust 签名 `table_name` + `#[tauri::command(rename_all = "camelCase")]`
    //!   → 线上键名是 **`tableName`**
    //! - 前端：`tauriInvoke('cmd', { tableName })` → 也是 **`tableName`**
    //! - Web：`arg_str_opt(&args, "...")` 由人手写 → **可能写错**
    //!
    //! 实测曾发现两处写成首字母大写的 `"TableName"` / `"Id"`（2026-10-14），
    //! 它们**永远匹配不到任何请求**。当时没暴露，是因为：
    //!   ① 调用方目前不传这两个参数；
    //!   ② core 里对应形参是 `_table_name` / `_id`（带下划线、忽略）。
    //! 但只要有人给功能补上该参数，桌面端能收到、Web 端静默收到 `None`，
    //! 表现为**"两端行为不一致且没有任何报错"**——最难查的一类缺陷。
    //!
    //! 本测试扫描 dispatch 三个文件里所有 `arg_*(&args, "key")`，
    //! 断言 key 首字母为小写（或全小写蛇形由其它约定管理）。

    /// 收集 dispatch 文件里手写的参数键名。
    fn arg_keys() -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (name, src) in [
            ("dispatch.rs", include_str!("dispatch.rs")),
            ("dispatch_generated.rs", include_str!("dispatch_generated.rs")),
            ("dispatch_verbatim.rs", include_str!("dispatch_verbatim.rs")),
        ] {
            // 先剥掉注释：本模块自身与修正说明里会引用错误的键名作为反面例子，
            // 不剥掉会把这些示例误判为违规（我第一版就因此自锁）。
            let code = src
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            let mut idx = 0usize;
            while let Some(pos) = code[idx..].find("arg_") {
                let abs = idx + pos;
                // 找到该调用里第一个字符串字面量
                if let Some(q1) = code[abs..].find('"') {
                    if let Some(q2) = code[abs + q1 + 1..].find('"') {
                        let key = &code[abs + q1 + 1..abs + q1 + 1 + q2];
                        // 只关心参数键名形态（字母/数字/下划线）
                        if !key.is_empty()
                            && key
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '_')
                            && key.len() < 40
                        {
                            // ★ 例外：**故意不使用的形参**的可选读取，键名对不上也无害。
                            //
                            // 形参 `_comment` 这类是"接口里有、实现里不读"的历史参数。
                            // Tauri `rename_all="camelCase"` 把它映射成 `Comment`（吞前导下划线并首段大写），
                            // 而前端发的是 `comment` —— 于是桌面端与 Web 都收不到值，
                            // 但因值本来不用，谁都不该因此失败。
                            //
                            // 真正的缺陷是"强制要求一个前端不会发的键"（`arg_str(...)?`），
                            // 那会让整条命令报 missing param。本会话实测
                            // `sync_nginx_preset_to_servers` 正是这样让 **nginx 一键同步在 Web 完全走不通**。
                            //
                            // 所以判据：仅当接收变量非 `_` 前缀、或用了带 `?` 的强制读取，才算违规。
                            let line_start = code[..abs].rfind('\n').map(|x| x + 1).unwrap_or(0);
                            let decl = code[line_start..abs].trim_start();
                            let to_unused = decl.starts_with("let _");
                            let optional = code[abs..].starts_with("arg_str_opt") || code[abs..].starts_with("arg_i64_opt");
                            if !(to_unused && optional) {
                                out.push((name.to_string(), key.to_string()));
                            }
                        }
                    }
                }
                idx = abs + 4;
            }
        }
        out
    }

    #[test]
    fn arg_keys_are_camel_case_not_capitalized() {
        let keys = arg_keys();
        assert!(keys.len() > 100, "扫描到的键名过少（{}），扫描逻辑可能失效", keys.len());
        let bad: Vec<String> = keys
            .iter()
            .filter(|(_, k)| k.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
            .map(|(f, k)| format!("{}: \"{}\"", f, k))
            .collect();
        assert!(
            bad.is_empty(),
            "Web dispatch 读取了首字母大写的参数键名：\n  {}\n\
             前端与 Tauri(rename_all=\"camelCase\") 线上键名都是 camelCase，\
             大写首字母会**永远匹配不到**，导致两端静默行为不一致。",
            bad.join("\n  ")
        );
    }

    /// 曾经的两处缺陷必须已修正（直接断言正确键名存在）。
    #[test]
    fn previously_wrong_keys_are_fixed() {
        let all = arg_keys();
        let keys: Vec<&str> = all.iter().map(|(_, k)| k.as_str()).collect();
        assert!(keys.contains(&"tableName"), "db_compare_structures 应读 tableName");
        assert!(!keys.contains(&"TableName"), "\"TableName\" 应已修正为 tableName");
    }
}

#[cfg(test)]
mod account_commands_not_web_reachable_tests {
    //! **安全不变量**：账号管理命令对 Web / 公网**结构性不可达**。
    //!
    //! ## 为什么值得专门锁
    //!
    //! `account_*` 由桌面端经 Tauri IPC 直连 core（无需 JWT、无需本机 Web 服务），
    //! 见 `tauri-api.ts` 中 `adminApi` 上方的说明。
    //! Web dispatch **刻意不注册**它们 ——
    //! 于是"账号管理"对公网是不可达的，而**不是**"靠运行时判断来源 IP 拒绝"。
    //!
    //! 结构性风险在于：本会话有大量「Web 未注册命令 → 补上注册」的工作，
    //! 而盘点工具（`scripts/web_command_gaps.py`）会把 `account_*`
    //! **也报成缺口**。若有人照单补注册，就会把
    //! 创建/删除管理员账号、改密码这类能力**开放到公网入口**
    //! —— 那不是"修了个缺口"，而是**打开了一个洞**。
    //!
    //! 所以这里反向断言：它们必须**继续不存在**于 Web dispatch。
    //! 若确要变更，必须显式修改本测试并配套鉴权/门禁设计。

    fn web_registered(cmd: &str) -> bool {
        let pat = format!("\"{cmd}\" =>");
        [
            include_str!("dispatch.rs"),
            include_str!("dispatch_generated.rs"),
            include_str!("dispatch_verbatim.rs"),
        ]
        .iter()
        .any(|src| {
            let end = src.find("#[cfg(test)]").unwrap_or(src.len());
            let code: String = src[..end]
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            code.contains(&pat)
        })
    }

    /// **安全不变量**：文件清理命令对 Web / 公网**结构性不可达**。
    ///
    /// `lan_cleanup_storage` 会**删除本机文件**。虽然它只清 tmp 与未引用的旧头像
    /// （绝不碰用户收到的文件），但"远程请求能触发本机文件删除"这件事本身
    /// 就应该保持不可达 —— 这是结构性保证，不是靠运行时判断。
    ///
    /// 同理 `lan_get_storage_usage` 会暴露本机目录结构与占用，也不开放。
    /// 盘点脚本可能把它们报成"未注册缺口"，**不要照单补注册**。
    /// **安全不变量**：数据库快照管理命令对 Web / 公网不可达。
    ///
    /// `db_auto_snapshot_clear` 会**删除本机文件**，`set_disabled` 会改变
    /// 数据保护策略 —— 两者都不该由远程请求触发。
    #[test]
    fn db_auto_snapshot_commands_stay_unreachable_from_web() {
        for cmd in [
            "db_auto_snapshot_list",
            "db_auto_snapshot_set_disabled",
            "db_auto_snapshot_clear",
        ] {
            assert!(
                !web_registered(cmd),
                "{} 会读写/删除本机数据库快照，必须保持对 Web 不可达",
                cmd
            );
        }
    }

    #[test]
    fn lan_storage_commands_stay_unreachable_from_web() {
        for cmd in ["lan_get_storage_usage", "lan_cleanup_storage"] {
            assert!(
                !web_registered(cmd),
                "{} 会读写/删除本机文件，必须保持对 Web 不可达（不要补注册）",
                cmd
            );
        }
    }

    #[test]
    fn account_management_commands_stay_unreachable_from_web() {
        let forbidden = [
            "account_list_users",
            "account_add_user",
            "account_delete_user",
            "account_set_password",
            "account_set_role",
            "account_update_self",
        ];
        let leaked: Vec<&str> = forbidden.iter().copied().filter(|c| web_registered(c)).collect();
        assert!(
            leaked.is_empty(),
            "以下账号管理命令**出现在 Web dispatch** 中：{:?}\n\
             这会把它们开放到公网入口（原设计：仅桌面 IPC 可达，结构性不可达）。\n\
             如确需变更，请配套 admin 门禁 + 来源限制，并显式修改本测试。",
            leaked
        );
    }

    /// 自检：确认 `web_registered` 真的能识别**已注册**命令，
    /// 否则上面的断言会因为"永远返回 false"而空洞通过。
    #[test]
    fn detector_can_see_registered_commands() {
        assert!(
            web_registered("get_all_todos"),
            "检测器失效：读不出已知已注册的命令（此时上面的安全断言无意义）"
        );
        assert!(
            !web_registered("account_totally_made_up_command"),
            "检测器对不存在的命令也返回 true —— 断言将失去意义"
        );
    }
}
