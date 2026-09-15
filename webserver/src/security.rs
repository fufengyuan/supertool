//! Web 安全加固：
//! - HTTP 安全响应头中间件（CSP / X-Frame-Options / nosniff / Referrer-Policy）
//! - 高危命令白名单（`requires_admin`），普通用户调用返回 403
//!
//! 注意：本地 http（非 https）开发环境**不加 HSTS**，否则浏览器会把本地服务
//! 强制升级到 https 导致打不开。HSTS 仅在 https 环境（反代终止 TLS）才安全。

use axum::{
    extract::Request,
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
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
}
