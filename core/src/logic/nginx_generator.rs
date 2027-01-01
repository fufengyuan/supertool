/// Nginx Config Generator
///
/// Reads structured data from DB and generates a complete nginx configuration text.
use crate::db::nginx::*;
use rusqlite::Connection;

/// Check if a value needs quoting in nginx config
/// Values with curly braces (not block-style), semicolons, or special chars need quotes
fn needs_quoting(value: &str) -> bool {
    // Already quoted - no need for additional quoting
    if (value.starts_with('"') && value.ends_with('"'))
        || (value.starts_with('\'') && value.ends_with('\''))
    {
        return false;
    }
    // Contains '{' but not as block start (i.e., '{' followed by newline) - needs quoting
    if value.contains('{') && !value.contains("{\n") && !value.contains("{ \n") {
        return true;
    }
    // Contains semicolon - needs quoting
    if value.contains(';') {
        return true;
    }
    false
}

/// Escape single quotes for nginx config output
fn escape_quotes(value: &str) -> String {
    value.replace('\\', "\\\\")
}

/// Quote return_url if it contains spaces, newlines, or special chars
/// Used for `return` directive output
fn quote_return_url(return_url: &str) -> String {
    // If already quoted, don't double-quote
    if return_url.starts_with('"') && return_url.ends_with('"') {
        return return_url.to_string();
    }
    if return_url.contains(' ')
        || return_url.contains('\n')
        || return_url.contains('\t')
        || return_url.contains('"')
        || return_url.contains(';')
    {
        // Escape internal backslashes and quotes, then wrap in quotes
        format!("\"{}\"", return_url.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        return_url.to_string()
    }
}

/// Handle path like nginxWebUI's ToolUtils.handlePath
fn handle_path(path: &str) -> String {
    if path.is_empty() {
        return path.to_string();
    }
    let mut result = path.replace('\\', "/");
    while result.contains("//") {
        result = result.replace("//", "/");
    }
    // Remove special characters
    result
        .replace(' ', "")
        .replace('?', "")
        .replace('<', "")
        .replace('>', "")
        .replace('|', "")
        .replace('"', "")
        .replace('#', "")
        .replace('&', "")
        .replace(';', "")
        .replace('\'', "")
        .replace('`', "")
}

/// 格式化 upstream 节点为 nginx 语法 `地址:端口`。
///
/// IPv6 字面量必须用方括号包裹（`[2001:db8::1]:8080`）。若不包裹，
/// `2001:db8::1:8080` 在 nginx 中是有歧义的 IP 字面量，会导致
/// `nginx -t` 报错、部署失败并触发回滚。参考端同样做此处理
/// （ConfService.java:887-889 `buildNodeStr`）。
fn format_upstream_node(address: &str, port: i64) -> String {
    let addr = address.trim();
    // 已是 [..] 形式则不再重复包裹
    if addr.starts_with('[') && addr.ends_with(']') {
        return format!("{}:{}", addr, port);
    }
    // 含多个冒号 → IPv6 字面量（含 :: 缩写形态）
    if addr.matches(':').count() >= 2 {
        return format!("[{}]:{}", addr, port);
    }
    format!("{}:{}", addr, port)
}

/// Parse a listen string into a list of port numbers.
/// Supports: "80", "80,443", "8080-8090", "127.0.0.1:80", "127.0.0.1:8080-8090"
fn parse_ports(listen: &str) -> Vec<String> {
    let mut result = Vec::new();

    // Extract host prefix if present (e.g., "127.0.0.1:80" -> host="127.0.0.1:", port="80")
    let (host_prefix, port_part) = if let Some(idx) = listen.rfind(':') {
        // Check for IPv6
        if listen.contains('[') {
            ("".to_string(), listen.to_string())
        } else {
            (
                format!("{}:", &listen[..idx]),
                listen[idx + 1..].to_string(),
            )
        }
    } else {
        ("".to_string(), listen.to_string())
    };

    // Split by comma and expand ranges
    for part in port_part.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some(idx) = part.find('-') {
            let start: u16 = part[..idx].parse().unwrap_or(80);
            let end: u16 = part[idx + 1..].parse().unwrap_or(start);
            // 降序范围（如 "82-80"）也须展开：原版 processPort 支持升降序双向。
            // 原先只写 `start..=end`，start>end 时 Rust 产出**空迭代**，
            // 结果落到末尾 fallback 原样输出 "listen 82-80;" —— 而 nginx
            // 没有这种语法（只有升序 80-82），配置会校验失败。
            if start <= end {
                for p in start..=end {
                    result.push(format!("{}{}", host_prefix, p));
                }
            } else {
                for p in (end..=start).rev() {
                    result.push(format!("{}{}", host_prefix, p));
                }
            }
        } else {
            result.push(format!("{}{}", host_prefix, part));
        }
    }

    if result.is_empty() {
        result.push(listen.to_string());
    }
    result
}
pub fn generate_nginx_config(conn: &Connection, preset_id: &str) -> Result<String, String> {
    let mut output = String::new();

    // 1. Basic settings
    append_basic_settings(conn, preset_id, &mut output)?;

    // 2. HTTP block
    append_http_block(conn, preset_id, &mut output)?;

    // 3. Stream block
    append_stream_block(conn, preset_id, &mut output)?;

    // Clean up double semicolons (like nginxWebUI)
    while output.contains(";;") {
        output = output.replace(";;", ";");
    }

    Ok(output)
}

/// Result of a decomposed config generation (multi-file)
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NginxConfigResult {
    pub main_config: String,
    pub sub_files: Vec<NginxSubFile>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NginxSubFile {
    pub filename: String,
    pub content: String,
}

/// Generate nginx config in decomposed mode (separate files for upstreams and server blocks)
pub fn generate_nginx_config_decomposed(
    conn: &Connection,
    preset_id: &str,
) -> Result<NginxConfigResult, String> {
    let mut sub_files: Vec<NginxSubFile> = Vec::new();
    let mut main = String::new();

    // 1. Basic settings (always in main)
    append_basic_settings(conn, preset_id, &mut main)?;

    // 2. HTTP block — decomposed
    append_http_block_decomposed(conn, preset_id, &mut main, &mut sub_files)?;

    // 3. Stream block — decomposed
    append_stream_block_decomposed(conn, preset_id, &mut main, &mut sub_files)?;

    // Clean up double semicolons (like nginxWebUI)
    while main.contains(";;") {
        main = main.replace(";;", ";");
    }
    for file in &mut sub_files {
        while file.content.contains(";;") {
            file.content = file.content.replace(";;", ";");
        }
    }

    Ok(NginxConfigResult {
        main_config: main,
        sub_files,
    })
}

fn append_basic_settings(
    conn: &Connection,
    preset_id: &str,
    out: &mut String,
) -> Result<(), String> {
    let settings = get_basic_settings_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    for s in &settings {
        // 对齐原版：`name.trim() + " " + value.trim()` —— **两端都要 trim**。
        // 原先非 block 分支直接用 s.name / s.value：值含尾部空白或换行时
        // 会产出多余空格，甚至让分号独占一行（生成异常格式）。
        let name = s.name.trim();
        if !name.is_empty() {
            let trimmed = s.value.trim();
            if trimmed.starts_with('{') {
                // Block-style basic setting (e.g. events { ... })
                out.push_str(&format!("{} {}\n", name, trimmed));
            } else {
                out.push_str(&format!("{} {};\n", name, trimmed));
            }
        }
    }
    // No trailing newline after basic_settings - http block will start immediately
    Ok(())
}

fn append_http_block(conn: &Connection, preset_id: &str, out: &mut String) -> Result<(), String> {
    out.push_str("http {\n");
    // 预设级额外参数：position=1 前置（紧跟在 http { 之后）
    append_preset_params(conn, preset_id, 1, out)?;

    // HTTP-level params
    let params = get_http_params_by_preset(conn, preset_id).map_err(|e| e.to_string())?;

    // Check if params already contains include/default_type (from imported config)
    let has_include = params.iter().any(|p| p.enabled && p.name == "include");
    let has_default_type = params.iter().any(|p| p.enabled && p.name == "default_type");

    // Only add default directives if not already present in params
    // NOTE: http block uses 2-space indent (matching nginxWebUI)
    if !has_include {
        out.push_str("  include       mime.types;\n");
    }
    if !has_default_type {
        out.push_str("  default_type  application/octet-stream;\n");
    }

    // Output HTTP-level params (skip include/default_type if we just added defaults)
    for p in &params {
        // ⚠️ 参数名为空时**必须跳过**（2026-10-16 浏览器实测 + 生成器审查）。
        //
        // HttpPage 的保存由 `@change` 触发，原实现不校验，
        // 把参数名清空失焦就会把 `name: ''` 静默写入库
        // （实测在库里撞到一条 `name=''`）。
        // 而下面几处是**直接拼名字**输出的：
        //     out.push_str(&format!("  {}{};\n", p.name, p.value))
        // 名称为空会生成 `  65;` 这种非法行 —— 目标机 `nginx -t` 直接失败。
        //
        // 前端已加校验，但**存量库里可能仍有空名行**，故此处兜底：
        // 护栏放在输出汇聚点，不依赖调用方。
        if p.name.trim().is_empty() {
            continue;
        }
        if p.enabled {
            // Skip include/default_type if we already added them as defaults
            if (!has_include && p.name == "include")
                || (!has_default_type && p.name == "default_type")
            {
                continue;
            }
            // Block-style param: ends with '}' and has '{' followed by newline (like geo/map)
            // value already contains spacing before args from join_args_with_spacing
            if p.value.ends_with('}') && (p.value.contains("{\n") || p.value.contains("{ \n")) {
                out.push_str(&format!("  {}{}\n", p.name, p.value));
            } else if p.name == "log_format" && !p.value.is_empty() {
                // log_format has syntax: log_format name 'format string'
                // value is like "custom '$remote_addr...' '$request...'"
                // Split by first space to get name and format strings
                let value_trimmed = p.value.trim();
                if value_trimmed.split_once(' ').is_some() {
                    // rest may already contain quotes from original format
                    // Just output: log_format name rest;
                    out.push_str(&format!("  {} {};\n", p.name, value_trimmed));
                } else {
                    out.push_str(&format!("  {}{};\n", p.name, p.value));
                }
            } else if needs_quoting(&p.value.trim()) {
                // Value contains special chars that need quoting
                out.push_str(&format!("  {}'{}';\n", p.name, escape_quotes(&p.value.trim())));
            } else {
                // name 与 value 之间恰好一个空格。
                // 注意 value 可能来自 parser 导入（join_args_with_spacing 已带前导空格）
                // 或手工/DB 录入（裸值，如 "on"、"65"），故 trim_start 后统一补一个空格。
                let v = p.value.trim_start();
                if v.is_empty() {
                    out.push_str(&format!("  {};\n", p.name));
                } else {
                    out.push_str(&format!("  {} {};\n", p.name, v));
                }
            }
        }
    }

    // Global HTTP-level IP blacklist/whitelist
    append_global_deny_allow(conn, preset_id, "http", out)?;

    // Upstreams
    let upstreams = get_upstreams_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    for u in &upstreams {
        if u.proxy_type != 0 {
            continue;
        } // only HTTP upstreams in http block
        append_upstream(conn, u, out)?;
    }

    // Servers
    let servers = get_servers_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    for s in &servers {
        if !s.enabled {
            continue;
        }
        if s.proxy_type != 0 {
            continue;
        } // only HTTP servers in http block
        append_server_block(conn, s, out)?;
    }

    // 预设级额外参数：position=0 追加（http 块闭合之前）
    append_preset_params(conn, preset_id, 0, out)?;
    out.push_str("}\n\n");
    Ok(())
}

/// 输出预设级（serverId/locationId/upstreamId 均为空）的额外参数。
/// `position=1` 前置、`position=0` 追加；`template_value` 指向模板 id 时展开模板内容。
fn append_preset_params(
    conn: &Connection,
    preset_id: &str,
    position: i64,
    out: &mut String,
) -> Result<(), String> {
    let params = crate::db::nginx::get_params_by_preset(conn, preset_id)
        .map_err(|e| e.to_string())?;
    for p in &params {
        if p.position != position {
            continue;
        }
        if !p.server_id.trim().is_empty()
            || !p.location_id.trim().is_empty()
            || !p.upstream_id.trim().is_empty()
        {
            continue;
        }
        let tpl_id = p.template_value.trim();
        if !tpl_id.is_empty() {
            if let Ok(Some(tpl)) = crate::db::nginx::get_nginx_template_by_id(conn, tpl_id) {
                for line in tpl.content.lines() {
                    let line = line.trim_end();
                    if line.trim().is_empty() {
                        continue;
                    }
                    out.push_str(&format!("  {}\n", line));
                }
                continue;
            }
        }
        let name = p.name.trim();
        if name.is_empty() {
            continue;
        }
        let value = p.value.trim();
        if value.is_empty() {
            out.push_str(&format!("  {};\n", name));
        } else if value.ends_with('}') && (value.contains("{\n") || value.contains("{ \n")) {
            out.push_str(&format!("  {} {}\n", name, value));
        } else {
            out.push_str(&format!("  {} {};\n", name, value));
        }
    }
    Ok(())
}

/// Add global deny/allow directives for http/stream/server blocks
/// Uses well-known basic settings: denyAllow{Type}, denyId{Type}, allowId{Type}
fn append_global_deny_allow(
    conn: &Connection,
    preset_id: &str,
    block_type: &str,
    out: &mut String,
) -> Result<(), String> {
    let suffix = match block_type {
        "http" => "Http",
        "stream" => "Stream",
        _ => return Ok(()),
    };

    let settings = get_basic_settings_by_preset(conn, preset_id).map_err(|e| e.to_string())?;

    // Look up denyAllow{suffix} value
    let deny_allow_key = format!("denyAllow{}", suffix);
    let deny_id_key = format!("denyId{}", suffix);
    let allow_id_key = format!("allowId{}", suffix);

    let mut deny_allow_val: i64 = 0;
    let mut deny_id = String::new();
    let mut allow_id = String::new();

    for s in &settings {
        if s.name == deny_allow_key {
            deny_allow_val = s.value.parse::<i64>().unwrap_or(0);
        } else if s.name == deny_id_key {
            deny_id = s.value.clone();
        } else if s.name == allow_id_key {
            allow_id = s.value.clone();
        }
    }

    if deny_allow_val == 0 {
        return Ok(());
    }

    let indentation = "    ";

    if deny_allow_val == 1 {
        // Blacklist only
        if !deny_id.is_empty() {
            if let Ok(Some(da)) = get_deny_allow_by_id(conn, &deny_id) {
                for ip in da.ip.lines() {
                    let ip = ip.trim();
                    if !ip.is_empty() {
                        out.push_str(&format!("{}deny {};\n", indentation, ip));
                    }
                }
            }
        }
        out.push_str(&format!("{}allow all;\n", indentation));
    } else if deny_allow_val == 2 {
        // Whitelist only
        if !allow_id.is_empty() {
            if let Ok(Some(da)) = get_deny_allow_by_id(conn, &allow_id) {
                for ip in da.ip.lines() {
                    let ip = ip.trim();
                    if !ip.is_empty() {
                        out.push_str(&format!("{}allow {};\n", indentation, ip));
                    }
                }
            }
        }
        out.push_str(&format!("{}deny all;\n", indentation));
    } else if deny_allow_val == 3 {
        // Both blacklist and whitelist (allow first, then deny)
        if !allow_id.is_empty() {
            if let Ok(Some(da)) = get_deny_allow_by_id(conn, &allow_id) {
                for ip in da.ip.lines() {
                    let ip = ip.trim();
                    if !ip.is_empty() {
                        out.push_str(&format!("{}allow {};\n", indentation, ip));
                    }
                }
            }
        }
        if !deny_id.is_empty() {
            if let Ok(Some(da)) = get_deny_allow_by_id(conn, &deny_id) {
                for ip in da.ip.lines() {
                    let ip = ip.trim();
                    if !ip.is_empty() {
                        out.push_str(&format!("{}deny {};\n", indentation, ip));
                    }
                }
            }
        }
    }

    if !out.ends_with('\n') {
        out.push_str("\n");
    }
    Ok(())
}

/// Decomposed version: extract upstreams and server blocks into separate sub-files
fn append_http_block_decomposed(
    conn: &Connection,
    preset_id: &str,
    out: &mut String,
    sub_files: &mut Vec<NginxSubFile>,
) -> Result<(), String> {
    out.push_str("http {\n");
    append_preset_params(conn, preset_id, 1, out)?;

    // HTTP-level params
    let params = get_http_params_by_preset(conn, preset_id).map_err(|e| e.to_string())?;

    // Check if params already contains include/default_type (from imported config)
    let has_include = params.iter().any(|p| p.enabled && p.name == "include");
    let has_default_type = params.iter().any(|p| p.enabled && p.name == "default_type");

    // Only add default directives if not already present in params
    // NOTE: http block uses 2-space indent (matching nginxWebUI)
    if !has_include {
        out.push_str("  include       mime.types;\n");
    }
    if !has_default_type {
        out.push_str("  default_type  application/octet-stream;\n");
    }

    // Output HTTP-level params (skip include/default_type if we just added defaults)
    for p in &params {
        // ⚠️ 参数名为空时**必须跳过**（2026-10-16 浏览器实测 + 生成器审查）。
        //
        // HttpPage 的保存由 `@change` 触发，原实现不校验，
        // 把参数名清空失焦就会把 `name: ''` 静默写入库
        // （实测在库里撞到一条 `name=''`）。
        // 而下面几处是**直接拼名字**输出的：
        //     out.push_str(&format!("  {}{};\n", p.name, p.value))
        // 名称为空会生成 `  65;` 这种非法行 —— 目标机 `nginx -t` 直接失败。
        //
        // 前端已加校验，但**存量库里可能仍有空名行**，故此处兜底：
        // 护栏放在输出汇聚点，不依赖调用方。
        if p.name.trim().is_empty() {
            continue;
        }
        if p.enabled {
            // Skip include/default_type if we already added them as defaults
            if (!has_include && p.name == "include")
                || (!has_default_type && p.name == "default_type")
            {
                continue;
            }
            // Block-style param: ends with '}' and has '{' followed by newline (like geo/map)
            // value already contains spacing before args from join_args_with_spacing
            if p.value.ends_with('}') && (p.value.contains("{\n") || p.value.contains("{ \n")) {
                out.push_str(&format!("  {}{}\n", p.name, p.value));
            } else if p.name == "log_format" && !p.value.is_empty() {
                // log_format has syntax: log_format name 'format string'
                // value is like "custom '$remote_addr...' '$request...'"
                // Split by first space to get name and format strings
                let value_trimmed = p.value.trim();
                if value_trimmed.split_once(' ').is_some() {
                    // rest may already contain quotes from original format
                    // Just output: log_format name rest;
                    out.push_str(&format!("  {} {};\n", p.name, value_trimmed));
                } else {
                    out.push_str(&format!("  {}{};\n", p.name, p.value));
                }
            } else if needs_quoting(&p.value.trim()) {
                // Value contains special chars that need quoting
                out.push_str(&format!("  {}'{}';\n", p.name, escape_quotes(&p.value.trim())));
            } else {
                // name 与 value 之间恰好一个空格。
                // 注意 value 可能来自 parser 导入（join_args_with_spacing 已带前导空格）
                // 或手工/DB 录入（裸值，如 "on"、"65"），故 trim_start 后统一补一个空格。
                let v = p.value.trim_start();
                if v.is_empty() {
                    out.push_str(&format!("  {};\n", p.name));
                } else {
                    out.push_str(&format!("  {} {};\n", p.name, v));
                }
            }
        }
    }
    if !params.is_empty() {
        out.push_str("\n");
    }

    // Global HTTP-level IP blacklist/whitelist
    append_global_deny_allow(conn, preset_id, "http", out)?;

    // Upstreams (decomposed into separate files)
    let upstreams = get_upstreams_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    for u in &upstreams {
        if u.proxy_type != 0 {
            continue;
        }
        let mut sub = String::new();
        append_upstream(conn, u, &mut sub)?;
        // 原版：addConfFile("upstreams." + name + ".conf")
        let filename = sanitize_filename(&format!("upstreams.{}.conf", u.name));
        add_sub_file(sub_files, &filename, &sub);
        push_include_once(out, &filename);
    }

    // Servers (decomposed into separate files)
    let servers = get_servers_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    for s in &servers {
        if !s.enabled {
            continue;
        }
        if s.proxy_type != 0 {
            continue;
        }
        let mut sub = String::new();
        append_server_block(conn, s, &mut sub)?;
        // 原版：无 serverName 时 fallback 为字面量 "all"
        let name = if !s.server_name.is_empty() {
            s.server_name.clone()
        } else {
            "all".to_string()
        };
        let filename = sanitize_filename(&format!("{}.conf", name));
        add_sub_file(sub_files, &filename, &sub);
        push_include_once(out, &filename);
    }

    append_preset_params(conn, preset_id, 0, out)?;
    out.push_str("}\n\n");
    Ok(())
}

/// Helper: add or merge sub-file entry
fn add_sub_file(sub_files: &mut Vec<NginxSubFile>, filename: &str, content: &str) {
    for sf in sub_files.iter_mut() {
        if sf.filename == filename {
            sf.content.push_str("\n");
            sf.content.push_str(content);
            return;
        }
    }
    sub_files.push(NginxSubFile {
        filename: filename.to_string(),
        content: content.to_string(),
    });
}

/// Sanitize a string for use as a filename: replace invalid chars with _
/// 生成 conf.d 子文件名时净化 server_name，规则**逐字对齐原版**
/// `ConfService.addConfFile` 的第一行：
///
/// ```java
/// name.replace(" ", "_")
///     .replaceAll("[!@#$%^&*()_+=\\{\\}\\[\\]\"<>,/;':\\\\|`~]+", "_");
/// ```
///
/// 两个要点（都曾与原版不一致）：
/// 1. **字符集更宽**——含 `[` `]` `;` `'` 等。其中 `[`/`]` 尤其重要：
///    nginx 的 `include` 接受 *mask*（glob），未净化的方括号会被当作字符类
///    匹配，导致 include 指到错误的文件集合。
/// 2. **`+` 量词**——连续多个特殊字符合并成**一个**下划线（如 `a::b` → `a_b`）。
/// 对齐原版 `noContain`（ConfService:875）：加入 include 行前先查重。
///
/// 多个 server 落到同一子文件名时（如都无 serverName → 均为 `all.conf`），
/// 原版只输出一行 include。重复 include 会让 nginx 加载同一文件两次，
/// 其中的 server 块被重复注册。
fn push_include_once(out: &mut String, filename: &str) {
    let line = format!("    include conf.d/{};", filename);
    if !out.lines().any(|l| l.trim() == line.trim()) {
        out.push_str(&line);
        out.push('\n');
    }
}

fn sanitize_filename(name: &str) -> String {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r#"[!@#$%^&*()_+={}\[\]"<>,/;:'\\|`~]+"#)
            .expect("净化文件名的正则应为合法字面量")
    });
    // 先把空格换成下划线（下划线本身在字符类内，故连续下划线也会被折叠）
    let spaced = name.replace(' ', "_");
    re.replace_all(&spaced, "_").into_owned()
}

fn append_upstream(conn: &Connection, u: &NginxUpstream, out: &mut String) -> Result<(), String> {
    // Description as comments - BEFORE the block starts (matching nginxWebUI)
    // nginxWebUI uses 2-space indent for http block first level
    if !u.descr.is_empty() {
        for line in u.descr.lines() {
            if !line.trim().is_empty() {
                out.push_str(&format!("  # {}\n", line.trim()));
            }
        }
    }

    out.push_str(&format!("  upstream {} {{\n", u.name));

    // Strategy
    //
    // 参考端把 tactics 作为自由字符串原样输出（ConfService.java:139-143），
    // 原实现只认 5 个硬编码值，其他策略（如 `least_time header`、`hash $request_uri
    // consistent`、`random two least_conn`）会被静默丢弃。
    // 现改为：空则不输出；否则原样输出，已是 `xxx;` 形式的不重复加分号。
    if !u.strategy.trim().is_empty() {
        let strategy = u.strategy.trim().trim_end_matches(';').trim();
        if !strategy.is_empty() {
            out.push_str(&format!("        {};\n", strategy));
        }
    }

    // Custom params - prepend mode (position=1, matching nginxWebUI HTTP upstream)
    if !u.param_json.is_empty() {
        if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&u.param_json) {
            for extra in &extras {
                let pos = extra.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
                if pos == 1 {
                    // Check if this entry references a template
                    if let Some(tid) = extra.get("templateId").and_then(|v| v.as_str()) {
                        if !tid.is_empty() {
                            if let Ok(Some(tpl)) = get_nginx_template_by_id(conn, tid) {
                                for line in tpl.content.lines() {
                                    out.push_str(&format!("        {}\n", line));
                                }
                                continue;
                            }
                        }
                    }
                    let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    if !name.is_empty() {
                        if name == "if" || value.contains('{') {
                            out.push_str(&format!("    if {}\n", value));
                        } else {
                            out.push_str(&format!("        {} {};\n", name, value));
                        }
                    }
                }
            }
        }
    }

    // Upstream servers
    // Upstream servers - nginxWebUI uses 4-space indent inside upstream
    let servers = crate::db::nginx::get_upstream_servers(conn, &u.id).map_err(|e| e.to_string())?;
    for srv in &servers {
        if !srv.enabled {
            continue;
        }
        out.push_str(&format!(
            "    server {}",
            format_upstream_node(&srv.address, srv.port)
        ));
        // P0-4: 输出条件 = 「用户显式填写过」或「值本身非默认」。
        // 旧逻辑只看 `!= 默认值`，会把用户显式写的 max_fails=3（恰等于默认值）
        // 静默丢弃，导致配置无法忠实复现。*_explicit 为 false 时退回旧行为。
        if srv.weight_explicit || srv.weight > 1 {
            out.push_str(&format!(" weight={}", srv.weight));
        }
        // 参数顺序对齐原版 ConfService.buildNodeStr：
        //   weight → fail_timeout → max_fails → max_conns
        // nginx 本身不关心并列参数顺序，但与原版逐字符一致可让「配置对比」
        // 不产生伪差异（曾被对照测试发现顺序不同，见 compare_upstream_node_line_with_reference）。
        if !srv.fail_timeout.is_empty() && (srv.fail_timeout_explicit || srv.fail_timeout != "10s")
        {
            out.push_str(&format!(" fail_timeout={}", srv.fail_timeout));
        }
        if srv.max_fails_explicit || srv.max_fails != 3 {
            out.push_str(&format!(" max_fails={}", srv.max_fails));
        }
        if srv.max_conns_explicit || srv.max_conns > 0 {
            out.push_str(&format!(" max_conns={}", srv.max_conns));
        }
        if srv.backup {
            out.push_str(" backup");
        }
        if srv.down {
            out.push_str(" down");
        }
        if !srv.param.is_empty() {
            out.push_str(&format!(" {}", srv.param));
        }
        // nginxWebUI style: space before semicolon
        out.push_str(" ;\n");
    }

    // Custom params - append mode (position=0 or null, matching nginxWebUI HTTP upstream)
    if !u.param_json.is_empty() {
        if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&u.param_json) {
            for extra in &extras {
                let pos = extra.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
                if pos == 0 {
                    let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    if !name.is_empty() {
                        if name == "if" || value.contains('{') {
                            out.push_str(&format!("    if {}\n", value));
                        } else {
                            out.push_str(&format!("        {} {};\n", name, value));
                        }
                    }
                }
            }
        }
    }

    out.push_str("  }\n");
    Ok(())
}

fn append_server_block(conn: &Connection, s: &NginxServer, out: &mut String) -> Result<(), String> {
    let locations =
        crate::db::nginx::get_locations_by_server(conn, &s.id).map_err(|e| e.to_string())?;
    append_server_block_inner(conn, s, &locations, out)
}

/// Shared server block generation logic used by both DB-backed and preview paths
fn append_server_block_inner(
    conn: &Connection,
    s: &NginxServer,
    locations: &[NginxLocation],
    out: &mut String,
) -> Result<(), String> {
    // Description as comments
    if !s.descr.is_empty() {
        for line in s.descr.lines() {
            if !line.trim().is_empty() {
                out.push_str(&format!("    # {}\n", line.trim()));
            }
        }
    }

    out.push_str("  server {\n");

    if s.proxy_type == 0 {
        // HTTP proxy

        // server_name
        if !s.server_name.is_empty() {
            out.push_str(&format!("    server_name {};\n", s.server_name));
        }

        // listen directive (BEFORE http2/ssl_certs, matching nginxWebUI order)
        // SSL listen (443 ssl) goes first, then http2 on, then ssl_certs
        let ports = parse_ports(&s.listen);
        for port in &ports {
            let mut listen_val = format!("listen {}", port);
            if s.def {
                listen_val += " default_server";
            }
            if s.proxy_protocol {
                listen_val += " proxy_protocol";
            }
            if s.ssl {
                listen_val += " ssl";
                if s.http2 == 1 {
                    listen_val += " http2";
                } // old-style http2
            }
            out.push_str(&format!("    {};\n", listen_val));
        }
        if s.ipv6 {
            for port in &ports {
                let mut listen_ipv6 = format!("listen [::]:{}", port);
                if s.def {
                    listen_ipv6 += " default_server";
                }
                if s.proxy_protocol {
                    listen_ipv6 += " proxy_protocol";
                }
                if s.ssl {
                    listen_ipv6 += " ssl";
                }
                out.push_str(&format!("    {};\n", listen_ipv6));
            }
        }

        // HTTP2 new-style (http2 on;) - AFTER listen, BEFORE ssl_certs
        if s.ssl && s.http2 == 2 {
            out.push_str("    http2 on;\n");
        }

        // Password auth (after http2 on, before SSL)
        if !s.password_id.is_empty() {
            // Look up Password by ID
            if let Ok(Some(pw)) = get_password_by_id(conn, &s.password_id) {
                if !pw.descr.is_empty() {
                    out.push_str(&format!("    auth_basic           \"{}\";\n", pw.descr));
                }
                if !pw.path.is_empty() {
                    out.push_str(&format!(
                        "    auth_basic_user_file {};\n",
                        handle_path(&pw.path)
                    ));
                }
            }
        }

// SSL certs (after http2 on, before listen)
        if s.ssl {
            // Use pem/key directly from server fields (imported configs)
            if !s.pem.is_empty() {
                out.push_str(&format!(
                    "    ssl_certificate {};\n",
                    handle_path(&s.pem)
                ));
            }
            if !s.key.is_empty() {
                out.push_str(&format!(
                    "    ssl_certificate_key {};\n",
                    handle_path(&s.key)
                ));
            }
            // Or lookup cert by ID if pem/key are empty
            if s.pem.is_empty() && s.key.is_empty() && !s.cert_id.is_empty() {
                if let Ok(Some(cert)) = get_cert_by_id(conn, &s.cert_id) {
                    out.push_str(&format!(
                        "    ssl_certificate {};\n",
                        handle_path(&cert.pem)
                    ));
                    out.push_str(&format!(
                        "    ssl_certificate_key {};\n",
                        handle_path(&cert.key)
                    ));
                }
            }
            // ssl_protocols 必须嵌在「确实写出了证书」之内（对齐原版
            // setServerSsl：protocols 在 pem && key 都非空的分支内）。
            // 否则会产出「有 ssl_protocols 却无 ssl_certificate」的配置——
            // nginx 会因缺少证书而报错，且与原版输出不一致。
            let wrote_cert = !s.pem.is_empty() && !s.key.is_empty()
                || (!s.cert_id.is_empty()
                    && matches!(get_cert_by_id(conn, &s.cert_id), Ok(Some(_))));
            if wrote_cert && !s.protocols.is_empty() {
                out.push_str(&format!(
                    "    ssl_protocols {};\n",
                    s.protocols.replace(",", " ")
                ));
            }
        }

        // IP blacklist/whitelist (before custom params)
        if s.deny_allow > 0 {
            if !s.deny_id.is_empty() || s.deny_allow == 2 || s.deny_allow == 3 {
                if let Ok(Some(da)) = get_deny_allow_by_id(
                    conn,
                    if s.deny_allow == 2 {
                        &s.allow_id
                    } else {
                        &s.deny_id
                    },
                ) {
                    for ip in da.ip.lines() {
                        let ip = ip.trim();
                        if !ip.is_empty() {
                            if s.deny_allow == 1 || s.deny_allow == 3 {
                                out.push_str(&format!("        deny {};\n", ip));
                            }
                            if s.deny_allow == 2 || s.deny_allow == 3 {
                                out.push_str(&format!("        allow {};\n", ip));
                            }
                        }
                    }
                }
            }
            if s.deny_allow == 1 {
                out.push_str("        allow all;\n");
            }
            if s.deny_allow == 2 {
                out.push_str("        deny all;\n");
            }
        }

        // Rewrite listen (HTTP→HTTPS redirect second port) - output listen 80 AFTER SSL directives
        if s.rewrite && !s.rewrite_listen.is_empty() && s.rewrite_listen != s.listen {
            out.push_str(&format!("    listen {};\n", s.rewrite_listen));
            // IPv6 for rewrite_listen
            if s.ipv6 {
                let rewrite_port = s
                    .rewrite_listen
                    .rsplit(':')
                    .next()
                    .unwrap_or(&s.rewrite_listen);
                out.push_str(&format!("    listen [::]:{};\n", rewrite_port));
            }
        }

        // HTTP→HTTPS redirect if block (BEFORE locations, matching nginxWebUI)
        // nginxWebUI outputs if block before locations
        // return 301 should redirect to SSL listen port (443), not rewrite_listen port (80)
// Rewrite HTTP->HTTPS redirect if block
        if s.ssl && s.rewrite {
            let port = s.listen.rsplit(':').next().unwrap_or(&s.listen).to_string();
            out.push_str(&format!(
                "    if ($scheme = http) {{\n      return 301 https://$host:{}$request_uri;\n    }}\n",
                port
            ));
        }

        // Custom params (param_json) - output AFTER if block, BEFORE locations, matching nginxWebUI
        // nginxWebUI outputs server-level params like client_max_body_size after the if block
        if !s.param_json.is_empty() {
            if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&s.param_json) {
                for extra in &extras {
                    // Check if this entry references a template
                    if let Some(tid) = extra.get("templateId").and_then(|v| v.as_str()) {
                        if !tid.is_empty() {
                            if let Ok(Some(tpl)) = get_nginx_template_by_id(conn, tid) {
                                for line in tpl.content.lines() {
                                    out.push_str(&format!("    {}\n", line));
                                }
                                continue;
                            }
                        }
                    }
                    let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    if !name.is_empty() {
                        // For block directives (like "if"), the value already contains the full block
                        if name == "if" || value.contains('{') {
                            out.push_str(&format!("    if {}\n", value));
                        } else {
                            out.push_str(&format!("    {} {};\n", name, value));
                        }
                    }
                }
            }
        }

        // Locations (at the end, after all server-level directives)
        for loc in locations {
            if !loc.enabled {
                continue;
            }
            append_location_block(conn, loc, s, out)?;
        }
    } else {
        // TCP/UDP proxy (proxyType 1 or 2)

        let mut listen_val = format!("listen {}", s.listen);
        if s.proxy_protocol {
            listen_val += " proxy_protocol";
        }
        if s.proxy_type == 2 {
            listen_val += " udp";
        }
        if s.ssl {
            listen_val += " ssl";
        }
        out.push_str(&format!("        {};\n", listen_val));
        if s.ipv6 {
            let mut listen_ipv6 = format!("listen [::]:{}", s.listen);
            if s.proxy_protocol {
                listen_ipv6 += " proxy_protocol";
            }
            if s.ssl {
                listen_ipv6 += " ssl";
            }
            out.push_str(&format!("        {};\n", listen_ipv6));
        }

        // SSL certs
        if s.ssl && !s.cert_id.is_empty() {
            if let Ok(Some(cert)) = get_cert_by_id(conn, &s.cert_id) {
                out.push_str(&format!(
                    "    ssl_certificate      {};\n",
                    handle_path(&cert.pem)
                ));
                out.push_str(&format!(
                    "    ssl_certificate_key  {};\n",
                    handle_path(&cert.key)
                ));
            }
        }

        // Proxy pass
        if !s.proxy_upstream_id.is_empty() {
            let upstream_name = get_upstream_name(conn, &s.proxy_upstream_id);
            out.push_str(&format!("        proxy_pass {};\n", upstream_name));
        }
    }

    out.push_str("  }\n");
    Ok(())
}

/// Generate a single server block for preview (without saving to DB).
/// All DB lookups for reference data (certs, templates, etc.) still work
/// since those entities are already saved.
pub fn generate_server_block_preview(
    conn: &Connection,
    server: &NginxServer,
    locations: &[NginxLocation],
) -> Result<String, String> {
    let mut out = String::new();
    append_server_block_inner(conn, server, locations, &mut out)?;
    Ok(out)
}

fn append_location_block(
    conn: &Connection,
    loc: &NginxLocation,
    server: &NginxServer,
    out: &mut String,
) -> Result<(), String> {
    // Description as comments
    if !loc.descr.is_empty() {
        for line in loc.descr.lines() {
            if !line.trim().is_empty() {
                out.push_str(&format!("        # {}\n", line.trim()));
            }
        }
    }

    out.push_str(&format!("    location {} {{\n", loc.path));

    // Custom params - prepend mode
    append_location_param_json_prepend(conn, loc, out);

    match loc.loc_type {
        0 | 2 => {
            // proxy_pass (type 0) or upstream (type 2)

            // proxy_pass directive
            if loc.upstream_type == 0 && !loc.value.is_empty() {
                out.push_str(&format!("      proxy_pass {};\n", loc.value));
            } else if loc.upstream_type == 2 || (!loc.upstream_id.is_empty()) {
                let upstream_type = if loc.upstream_type == 1 {
                    "https"
                } else {
                    "http"
                };
                let upstream_name = get_upstream_name(conn, &loc.upstream_id);
                let path = if loc.upstream_path.is_empty() {
                    ""
                } else {
                    &loc.upstream_path
                };
                out.push_str(&format!(
                    "      proxy_pass {}://{}{};\n",
                    upstream_type, upstream_name, path
                ));
            } else if loc.upstream_type == 1 && !loc.upstream_id.is_empty() {
                // Manual upstream reference
                out.push_str(&format!(
                    "      proxy_pass http://{};\n",
                    loc.upstream_id
                ));
            }

// Header settings (before websocket, matching nginxWebUI order)
            // Only output hardcoded headers if this location has actual proxy_pass (value non-empty)
            // Non-proxy locations (rewrite/return/root) shouldn't output hardcoded headers even if loc.header=true
            if loc.header && !loc.value.is_empty() {
                out.push_str(&format!(
                    "      proxy_set_header Host {};\n",
                    if loc.header_host.is_empty() {
                        "$host"
                    } else {
                        &loc.header_host
                    }
                ));
                out.push_str("      proxy_set_header X-Real-IP $remote_addr;\n");
                out.push_str(
                    "      proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n",
                );
                // 原版此处同样用 headerHost（ConfService.java:665），**不是** $http_host。
                // 差异有实际影响：headerHost 默认 "$host"，而 "$http_host" 取的是请求头
                // 原始 Host（含端口），两者在上游判断 Host 时行为不同。
                out.push_str(&format!(
                    "      proxy_set_header X-Forwarded-Host {};\n",
                    if loc.header_host.is_empty() {
                        "$host"
                    } else {
                        &loc.header_host
                    }
                ));
                out.push_str("      proxy_set_header X-Forwarded-Port $server_port;\n");
                out.push_str("      proxy_set_header X-Forwarded-Proto $scheme;\n");
            }

            // Websocket support (after header, matching nginxWebUI order)
            if loc.websocket {
                out.push_str("      proxy_http_version 1.1;\n");
                out.push_str("      proxy_set_header Upgrade $http_upgrade;\n");
                out.push_str("      proxy_set_header Connection \"upgrade\";\n");
            }

            // CORS support
            if loc.cros {
                out.push_str("      add_header Access-Control-Allow-Origin *;\n");
                out.push_str("      add_header Access-Control-Allow-Methods *;\n");
                out.push_str("      add_header Access-Control-Allow-Headers *;\n");
                out.push_str("      add_header Access-Control-Allow-Credentials true;\n");
                out.push_str("      if ($request_method = 'OPTIONS') {\n");
                out.push_str("        return 204;\n");
                out.push_str("      }\n");
            }

            // proxy_redirect for SSL — only if this location has actual proxy_pass (value non-empty)
            // Rewrite/return-only locations (value empty) don't need proxy_redirect
            if server.ssl && server.rewrite && !loc.value.is_empty() {
                out.push_str("      proxy_redirect http:// https://;\n");
            }
        }
1 => {
            // Root / static
            // Skip if root_path is empty (no actual root directive to output)
            if loc.root_path.is_empty() {
                if !loc.return_url.is_empty() {
                    let return_url_quoted = quote_return_url(&loc.return_url);
                    out.push_str(&format!(
                        "        return {} {};\n",
                        if loc.value.is_empty() {
                            "302"
                        } else {
                            &loc.value
                        },
                        return_url_quoted
                    ));
                }
            } else {
                let root_type = if loc.root_type == "alias" {
                    "alias"
                } else {
                    "root"
                };
                if loc.root_path.contains('$') {
                    // Dynamic path — use as-is
                    out.push_str(&format!("      {} {};\n", root_type, loc.root_path));
                } else {
                    let path = handle_path(&loc.root_path);
                    // For root directive, preserve trailing slash from original
                    // For alias directive, always add trailing slash
                    let final_path = if root_type == "alias" {
                        if path.ends_with('/') {
                            path
                        } else {
                            format!("{}/", path)
                        }
                    } else {
                        // root directive: preserve original trailing slash
                        path
                    };
                    out.push_str(&format!(
                        "      {} {};\n",
                        root_type,
                        final_path
                    ));
                    if !loc.root_page.is_empty() {
                        out.push_str(&format!("      index {};\n", loc.root_page));
                    }
                }
                // Also output return/redirect if present (e.g. "return" directive before "root" in config)
                if !loc.return_url.is_empty() {
                    let return_url_quoted = quote_return_url(&loc.return_url);
                    out.push_str(&format!(
                        "      return {} {};\n",
                        if loc.value.is_empty() {
                            "302"
                        } else {
                            &loc.value
                        },
                        return_url_quoted
                    ));
                }
            }
        }
        3 => {} // blank — placeholder
4 => {
            // Return/redirect — also output root if present (nginx still serves root when return isn't hit)
            if !loc.root_path.is_empty() {
                let root_type = if loc.root_type == "alias" {
                    "alias"
                } else {
                    "root"
                };
                out.push_str(&format!(
                    "      {} {};\n",
                    root_type,
                    loc.root_path.trim_end_matches('/')
                ));
            }
            let ret_url = if loc.return_path {
                format!("{}$request_uri", loc.return_url)
            } else {
                loc.return_url.clone()
            };
let ret_url_quoted = quote_return_url(&ret_url);
            if ret_url_quoted.is_empty() {
                // return 404; — no URL, just status code
                out.push_str(&format!(
                    "      return {};\n",
                    if loc.value.is_empty() {
                        "302"
                    } else {
                        &loc.value
                    }
                ));
            } else {
                out.push_str(&format!(
                    "      return {} {};\n",
                    if loc.value.is_empty() {
                        "302"
                    } else {
                        &loc.value
                    },
                    ret_url_quoted
                ));
            }
        }
        _ => {}
    }

    // Custom params - append mode
    append_location_param_json_append(conn, loc, out);

    out.push_str("    }\n");
    Ok(())
}

#[allow(dead_code)]
fn append_param_json_prepend(conn: &Connection, s: &NginxServer, out: &mut String) {
    if !s.param_json.is_empty() {
        if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&s.param_json) {
            for extra in &extras {
                let pos = extra.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
                if pos == 1 {
                    // Check if this entry references a template
                    if let Some(tid) = extra.get("templateId").and_then(|v| v.as_str()) {
                        if !tid.is_empty() {
                            if let Ok(Some(tpl)) = get_nginx_template_by_id(conn, tid) {
                                for line in tpl.content.lines() {
                                    out.push_str(&format!("        {}\n", line));
                                }
                                continue;
                            }
                        }
                    }
                    let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    if !name.is_empty() {
                        // Block directives (if { ... }) contain { in their value → no trailing semicolon
                        if value.contains('{') {
                            out.push_str(&format!("        {} {}\n", name, value));
                        } else {
                            out.push_str(&format!("        {} {};\n", name, value));
                        }
                    }
                }
            }
        }
    }
}

fn append_stream_param_json_prepend(conn: &Connection, s: &NginxStream, out: &mut String) {
    if !s.param_json.is_empty() {
        if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&s.param_json) {
            for extra in &extras {
                if let Some(tid) = extra.get("templateId").and_then(|v| v.as_str()) {
                    if !tid.is_empty() {
                        if let Ok(Some(tpl)) = get_nginx_template_by_id(conn, tid) {
                            for line in tpl.content.lines() {
                                out.push_str(&format!("        {}\n", line));
                            }
                            continue;
                        }
                    }
                }
                let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                if !name.is_empty() {
                    out.push_str(&format!("        {} {};\n", name, value));
                }
            }
        }
    }
}

fn append_location_param_json_prepend(conn: &Connection, loc: &NginxLocation, out: &mut String) {
    if !loc.param_json.is_empty() {
        if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&loc.param_json) {
            for extra in &extras {
                let pos = extra.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
                if pos == 1 {
                    // Check if this entry references a template
                    if let Some(tid) = extra.get("templateId").and_then(|v| v.as_str()) {
                        if !tid.is_empty() {
                            if let Ok(Some(tpl)) = get_nginx_template_by_id(conn, tid) {
                                for line in tpl.content.lines() {
                                    out.push_str(&format!("      {}\n", line));
                                }
                                continue;
                            }
                        }
                    }
                    let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    if !name.is_empty() {
                        // Block directives (if) value contains full block, simple directives need semicolon
                        if value.contains('{') {
                            // Multi-line block directive - output each line with proper indent
                            for line in value.lines() {
                                out.push_str(&format!("      {}\n", line));
                            }
                        } else if value.contains("\n") {
                            // Value contains literal \n (escaped newline from JSON storage)
                            // Split on \n and output each directive
                            let parts: Vec<&str> = value.split("\n").collect();
                            for part in parts {
                                let trimmed = part.trim();
                                if !trimmed.is_empty() {
                                    out.push_str(&format!("      {};\n", trimmed));
                                }
                            }
                        } else if value.contains('\n') {
                            // Multi-line simple directive - split and output each line
                            for line in value.lines() {
                                if !line.trim().is_empty() {
                                    out.push_str(&format!("      {};\n", line.trim()));
                                }
                            }
                        } else {
                            // Single-line directive - trim leading space from value (args_spacing artifact)
                            out.push_str(&format!("      {} {};\n", name, value.trim_start()));
                        }
                    }
                }
            }
        }
    }
}

fn append_location_param_json_append(conn: &Connection, loc: &NginxLocation, out: &mut String) {
    if !loc.param_json.is_empty() {
        if let Ok(extras) = serde_json::from_str::<Vec<serde_json::Value>>(&loc.param_json) {
            for extra in &extras {
                let pos = extra.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
                // Default position 0 = append
                if pos == 0 || pos == 2 {
                    // Check if this entry references a template
                    if let Some(tid) = extra.get("templateId").and_then(|v| v.as_str()) {
                        if !tid.is_empty() {
                            if let Ok(Some(tpl)) = get_nginx_template_by_id(conn, tid) {
                                for line in tpl.content.lines() {
                                    out.push_str(&format!("      {}\n", line));
                                }
                                continue;
                            }
                        }
                    }
                    let name = extra.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let value = extra.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    if !name.is_empty() {
                        // Block directives (if) value contains full block, simple directives need semicolon
                        if value.contains('{') {
                            // Multi-line block directive - output each line with proper indent
                            for line in value.lines() {
                                out.push_str(&format!("      {}\n", line));
                            }
                        } else if value.contains('\n') {
                            // Multi-line directive with newline - preserve the full format
                            // Value contains args_spacing from parser: " arg1\n        arg2\n        arg3"
                            // Output as-is, then add semicolon at the end
                            // Note: args_spacing already has proper indentation from original
                            // Check if last line already has semicolon
                            if value.trim().ends_with(';') {
                                out.push_str(&format!("      {}{}\n", name, value));
                            } else {
                                out.push_str(&format!("      {}{};\n", name, value));
                            }
                        } else {
                            // Single-line directive - trim leading space from value (args_spacing artifact)
                            out.push_str(&format!("      {} {};\n", name, value.trim_start()));
                        }
                    }
                }
            }
        }
    }
}

fn get_upstream_name(conn: &Connection, upstream_id: &str) -> String {
    if let Ok(Some(u)) = crate::db::nginx::get_upstream_by_id(conn, upstream_id) {
        u.name
    } else {
        upstream_id.to_string()
    }
}

fn get_cert_path(conn: &Connection, cert_id: &str) -> (String, String) {
    if let Ok(Some(cert)) = get_cert_by_id(conn, cert_id) {
        (cert.pem, cert.key)
    } else {
        (String::new(), String::new())
    }
}

fn append_stream_block(conn: &Connection, preset_id: &str, out: &mut String) -> Result<(), String> {
    let streams =
        crate::db::nginx::get_streams_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    if streams.is_empty() {
        return Ok(());
    }

    out.push_str("stream {\n");
    // Stream upstreams (proxy_type=1) - output BEFORE stream servers
    let all_upstreams = get_upstreams_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    for u in &all_upstreams {
        if u.proxy_type == 1 { // Stream upstream
            append_upstream(conn, u, out)?;
        }
    }
    // Global stream-level IP blacklist/whitelist
    append_global_deny_allow(conn, preset_id, "stream", out)?;
    for s in &streams {
        if !s.enabled {
            continue;
        }
        // Description as comments - BEFORE the server block
        if !s.descr.is_empty() {
            for line in s.descr.lines() {
                if !line.trim().is_empty() {
                    out.push_str(&format!("    # {}\n", line.trim()));
                }
            }
        }
        out.push_str(&format!("    server {{\n"));
        // 原版 tcpListenPort 会把 ssl 标志写在 listen 行上（`listen 9000 ssl;`）。
        // supertool 原先只输出裸端口，而 streams 表的 ssl 列是真实可达的。
        let listen_line = if s.ssl {
            format!("    listen {} ssl;\n", s.listen)
        } else {
            format!("    listen {};\n", s.listen)
        };
        out.push_str(&listen_line);
        if s.ssl {
            if !s.cert_id.is_empty() {
                let (pem, key) = get_cert_path(conn, &s.cert_id);
                if !pem.is_empty() {
                    out.push_str(&format!("        ssl_certificate {};\n", handle_path(&pem)));
                }
                if !key.is_empty() {
                    out.push_str(&format!(
                        "        ssl_certificate_key {};\n",
                        handle_path(&key)
                    ));
                }
            }
            out.push_str("        ssl_protocols TLSv1.2 TLSv1.3;\n");
        }
        // 注：**不输出 `protocol` 指令**——nginx 无此指令（stream 模块也没有），
        // 实测 `protocol TCP;` 会让 `nginx -t` 报
        //   "protocol" directive is not allowed here
        // 原版同样不输出（其 Server 模型只有 `protocols`，用于 ssl_protocols）。
        // 该字段仅保留用于数据兼容与导入回读，不再参与生成。
        if !s.proxy_upstream_id.is_empty() {
            let upstream_name = get_upstream_name(conn, &s.proxy_upstream_id);
            out.push_str(&format!("        proxy_pass {};\n", upstream_name));
        } else if !s.proxy_pass.is_empty() {
            out.push_str(&format!("        proxy_pass {};\n", s.proxy_pass));
        }
        // Custom params - prepend mode
        append_stream_param_json_prepend(conn, s, out);
        out.push_str("  }\n\n");
    }
    out.push_str("}\n\n");
    Ok(())
}

/// Decomposed version: extract stream upstreams and servers into sub-files
fn append_stream_block_decomposed(
    conn: &Connection,
    preset_id: &str,
    out: &mut String,
    sub_files: &mut Vec<NginxSubFile>,
) -> Result<(), String> {
    let streams =
        crate::db::nginx::get_streams_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    if streams.is_empty() {
        return Ok(());
    }

    // Stream upstreams 分解到子文件，include 放在 stream{} 块内
    let upstreams = get_upstreams_by_preset(conn, preset_id).map_err(|e| e.to_string())?;
    let mut stream_upstream_includes: Vec<String> = Vec::new();
    for u in &upstreams {
        if u.proxy_type != 1 {
            continue;
        }
        let mut sub = String::new();
        append_upstream(conn, u, &mut sub)?;
        // 原版：stream upstream 同样用 "upstreams." 前缀（与 http 一致）
        let filename = sanitize_filename(&format!("upstreams.{}.conf", u.name));
        add_sub_file(sub_files, &filename, &sub);
        stream_upstream_includes.push(filename);
    }

    out.push_str("stream {\n");
    // Stream upstreams (proxy_type=1) - 通过 include 引用子文件，避免重复输出
    for filename in &stream_upstream_includes {
        push_include_once(out, &filename);
    }
    // Global stream-level IP blacklist/whitelist
    append_global_deny_allow(conn, preset_id, "stream", out)?;
    for s in &streams {
        if !s.enabled {
            continue;
        }

        // Generate stream server block into sub-file
        let mut sub = String::new();
        // Description as comments - BEFORE the server block
        if !s.descr.is_empty() {
            for line in s.descr.lines() {
                if !line.trim().is_empty() {
                    sub.push_str(&format!("    # {}\n", line.trim()));
                }
            }
        }
        sub.push_str(&format!("    server {{\n"));
        // 同非分解路径：ssl 标志须写在 listen 行上（原版 tcpListenPort 行为）
        let listen_line = if s.ssl {
            format!("    listen {} ssl;\n", s.listen)
        } else {
            format!("    listen {};\n", s.listen)
        };
        sub.push_str(&listen_line);
        if s.ssl {
            if !s.cert_id.is_empty() {
                let (pem, key) = get_cert_path(conn, &s.cert_id);
                if !pem.is_empty() {
                    sub.push_str(&format!("        ssl_certificate {};\n", handle_path(&pem)));
                }
                if !key.is_empty() {
                    sub.push_str(&format!(
                        "        ssl_certificate_key {};\n",
                        handle_path(&key)
                    ));
                }
            }
            sub.push_str("        ssl_protocols TLSv1.2 TLSv1.3;\n");
        }
        if !s.proxy_upstream_id.is_empty() {
            let upstream_name = get_upstream_name(conn, &s.proxy_upstream_id);
            sub.push_str(&format!("        proxy_pass {};\n", upstream_name));
        } else if !s.proxy_pass.is_empty() {
            sub.push_str(&format!("        proxy_pass {};\n", s.proxy_pass));
        }
        // Custom params - prepend mode
        append_stream_param_json_prepend(conn, s, &mut sub);
        sub.push_str("    }\n\n");

        // 原版："{type}.{listen}.conf"，type 由 proxyType 决定
        //   0→http  1→tcp  2→udp  （其他值原版留空字符串，此处同样处理）
        let proxy_type = {
            let pt: i64 = conn
                .query_row(
                    "SELECT proxyType FROM nginx_servers WHERE id = ?1",
                    rusqlite::params![s.id],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            pt
        };
        let type_str = match proxy_type {
            0 => "http",
            1 => "tcp",
            2 => "udp",
            _ => "",
        };
        let filename = sanitize_filename(&format!("{}.{}.conf", type_str, s.listen));
        add_sub_file(sub_files, &filename, &sub);
        push_include_once(out, &filename);
    }
    out.push_str("}\n\n");
    Ok(())
}

// ============ Extra helpers needed for the generator ============

pub fn get_cert_by_id(conn: &Connection, id: &str) -> rusqlite::Result<Option<NginxCert>> {
    let mut stmt = conn.prepare("SELECT * FROM nginx_certs WHERE id = ?1")?;
    match stmt.query_row(rusqlite::params![id], row_to_nginx_cert) {
        Ok(cert) => Ok(Some(cert)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: set up an in-memory DB with all tables and a test preset.
    fn setup_test_db() -> (Connection, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::init_db(&conn).unwrap();
        let preset_id = "test-preset-001";
        let now = "2025-01-01T00:00:00Z";
        conn.execute(
            "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![preset_id, "test-preset", "server-1", "/etc/nginx/nginx.conf",
             "Test preset", "default", 1, now, now],
        ).unwrap();
        (conn, preset_id.to_string())
    }

    #[test]
    fn test_generate_empty_db() {
        // DB with just a preset, no basic settings or servers
        let (conn, preset_id) = setup_test_db();
        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        // Should have basic settings section and http block
        assert!(result.contains("http {"), "should generate http block");
        assert!(result.contains("}"), "should close blocks");
    }

    #[test]
    fn test_generate_basic_settings() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        // Add basic settings
        crate::db::nginx::add_nginx_basic_setting(
            &conn,
            &NginxBasicSetting {
                id: "bs-1".into(),
                preset_id: preset_id.clone(),
                name: "worker_processes".into(),
                value: "auto".into(),
                sort: 0,
                created_at: now.into(),
            },
        )
        .unwrap();
        crate::db::nginx::add_nginx_basic_setting(
            &conn,
            &NginxBasicSetting {
                id: "bs-2".into(),
                preset_id: preset_id.clone(),
                name: "worker_rlimit_nofile".into(),
                value: "65535".into(),
                sort: 1,
                created_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            result.contains("worker_processes auto;"),
            "should output worker_processes"
        );
        assert!(
            result.contains("worker_rlimit_nofile 65535;"),
            "should output worker_rlimit_nofile"
        );
    }

    #[test]
    fn test_generate_http_params() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        crate::db::nginx::add_nginx_http_param(
            &conn,
            &NginxHttpParam {
                id: "hp-1".into(),
                preset_id: preset_id.clone(),
                name: "sendfile".into(),
                value: "on".into(),
                enabled: true,
                sort: 0,
                created_at: now.into(),
            },
        )
        .unwrap();
        crate::db::nginx::add_nginx_http_param(
            &conn,
            &NginxHttpParam {
                id: "hp-2".into(),
                preset_id: preset_id.clone(),
                name: "keepalive_timeout".into(),
                value: "65".into(),
                enabled: true,
                sort: 1,
                created_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(result.contains("sendfile on;"), "should output sendfile");
        assert!(
            result.contains("keepalive_timeout 65;"),
            "should output keepalive_timeout"
        );
    }

    #[test]
    fn test_generate_upstream() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let upstream_id = "up-1";
        crate::db::nginx::add_nginx_upstream(
            &conn,
            &NginxUpstream {
                id: upstream_id.into(),
                preset_id: preset_id.clone(),
                name: "backend".into(),
                proxy_type: 0,
                strategy: "ip_hash".into(),
                descr: "Main backend pool".into(),
                param_json: "".into(),
                sort: 0,
                monitor: false,
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        crate::db::nginx::add_nginx_upstream_server(
            &conn,
            &NginxUpstreamServer {
                id: "us-1".into(),
                upstream_id: upstream_id.into(),
                address: "10.0.0.1".into(),
                port: 8080,
                weight: 5,
                max_fails: 3,
                fail_timeout: "10s".into(),
                max_conns: 100,
                backup: false,
                down: false,
                sort: 0,
                enabled: true,
                param: "".into(),
                weight_explicit: false,
                max_fails_explicit: false,
                fail_timeout_explicit: false,
                max_conns_explicit: false,
                monitor_status: -1,
            },
        )
        .unwrap();
        crate::db::nginx::add_nginx_upstream_server(
            &conn,
            &NginxUpstreamServer {
                id: "us-2".into(),
                upstream_id: upstream_id.into(),
                address: "10.0.0.2".into(),
                port: 8080,
                weight: 3,
                max_fails: 5,
                fail_timeout: "30s".into(),
                max_conns: 0,
                backup: true,
                down: false,
                sort: 1,
                enabled: true,
                param: "".into(),
                weight_explicit: false,
                max_fails_explicit: false,
                fail_timeout_explicit: false,
                max_conns_explicit: false,
                monitor_status: -1,
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            result.contains("upstream backend {"),
            "should have upstream block"
        );
        assert!(result.contains("ip_hash;"), "should have strategy");
        assert!(result.contains("10.0.0.1:8080"), "should have first server");
        assert!(
            result.contains("10.0.0.2:8080"),
            "should have second server"
        );
        assert!(result.contains("weight=5"), "weight 5");
        assert!(result.contains("weight=3"), "weight 3");
        assert!(result.contains("backup"), "backup flag");
        assert!(result.contains("max_conns=100"), "max_conns 100");
    }


    /// 与原版 `ConfServiceNodeStrTest`（nginxWebUI）**同一组用例**的输出对照。
    ///
    /// 原版的期望值是运行其单元测试得到的地面真值；本测试打印 supertool 对
    /// 相同输入的实际输出，便于逐条比对格式差异（字段顺序 / 边界值）。
    #[test]
    fn compare_upstream_node_line_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        let upstream_id = "cmp-ups";
        crate::db::nginx::add_nginx_upstream(
            &conn,
            &NginxUpstream {
                id: upstream_id.into(),
                preset_id: preset_id.clone(),
                name: "cmp".into(),
                proxy_type: 0,
                strategy: "".into(),
                descr: "".into(),
                param_json: "".into(),
                sort: 0,
                monitor: false,
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let mk = |id: &str,
                  addr: &str,
                  port: i64,
                  weight: i64,
                  w_exp: bool,
                  max_fails: i64,
                  mf_exp: bool,
                  fail_timeout: &str,
                  ft_exp: bool,
                  max_conns: i64,
                  mc_exp: bool,
                  backup: bool,
                  down: bool,
                  param: &str| NginxUpstreamServer {
            id: id.into(),
            upstream_id: upstream_id.into(),
            address: addr.into(),
            port,
            weight,
            max_fails,
            fail_timeout: fail_timeout.into(),
            max_conns,
            backup,
            down,
            sort: 0,
            enabled: true,
            param: param.into(),
            weight_explicit: w_exp,
            max_fails_explicit: mf_exp,
            fail_timeout_explicit: ft_exp,
            max_conns_explicit: mc_exp,
            monitor_status: -1,
        };

        // 与原版测试同名同义的 10 个用例
        let cases: Vec<(&str, NginxUpstreamServer)> = vec![
            ("minimalNode", mk("c1", "10.0.0.1", 8080, 1, false, 3, false, "10s", false, 0, false, false, false, "")),
            ("ipv6GetsBrackets", mk("c2", "::1", 8080, 1, false, 3, false, "10s", false, 0, false, false, false, "")),
            ("weightHasNoUnit", mk("c3", "10.0.0.1", 8080, 3, true, 3, false, "10s", false, 0, false, false, false, "")),
            ("failTimeoutHasSecondsUnit", mk("c4", "10.0.0.1", 8080, 1, false, 3, false, "30s", true, 0, false, false, false, "")),
            ("fieldOrderIsStable", mk("c5", "10.0.0.1", 8080, 3, true, 2, true, "30s", true, 100, true, false, false, "")),
            ("statusDownAppendedAfterParams", mk("c6", "10.0.0.1", 8080, 1, true, 3, false, "10s", false, 0, false, false, true, "")),
            ("statusBackup", mk("c7", "10.0.0.1", 8080, 1, false, 3, false, "10s", false, 0, false, true, false, "")),
            ("paramAppendedLast", mk("c8", "10.0.0.1", 8080, 1, false, 2, true, "10s", false, 0, false, false, true, "resolve")),
            ("zeroWeightIsEmitted", mk("c9", "10.0.0.1", 8080, 0, true, 3, false, "10s", false, 0, false, false, false, "")),
        ];
        for (_, srv) in &cases {
            crate::db::nginx::add_nginx_upstream_server(&conn, srv).unwrap();
        }
        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        let lines: Vec<&str> = conf.lines().filter(|l| l.trim_start().starts_with("server ")).collect();

        // 原版 ConfServiceNodeStrTest 的期望值（去除缩进/serve 前缀/尾分号后的核心部分）。
        // 本断言即「与原版逐字符一致」的回归防线。
        let expected: Vec<(&str, &str)> = vec![
            ("minimalNode", "10.0.0.1:8080"),
            ("ipv6GetsBrackets", "[::1]:8080"),
            ("weightHasNoUnit", "10.0.0.1:8080 weight=3"),
            ("failTimeoutHasSecondsUnit", "10.0.0.1:8080 fail_timeout=30s"),
            (
                "fieldOrderIsStable",
                "10.0.0.1:8080 weight=3 fail_timeout=30s max_fails=2 max_conns=100",
            ),
            ("statusDownAppendedAfterParams", "10.0.0.1:8080 weight=1 down"),
            ("statusBackup", "10.0.0.1:8080 backup"),
            ("paramAppendedLast", "10.0.0.1:8080 max_fails=2 down resolve"),
            ("zeroWeightIsEmitted", "10.0.0.1:8080 weight=0"),
        ];
        assert_eq!(lines.len(), expected.len(), "应生成同样数量的 server 行");

        for ((name, exp), line) in expected.iter().zip(lines.iter()) {
            // supertool 输出形如 "    server <core> ;" —— 取核心部分比对
            let core = line
                .trim()
                .trim_start_matches("server ")
                .trim_end_matches(';')
                .trim_end();
            assert_eq!(
                core,
                *exp,
                "用例 {} 的输出与原版不一致：supertool=[{}] 原版=[{}]",
                name,
                core,
                exp
            );
        }
    }

    /// 与原版 `ConfServiceListenPortTest`（nginxWebUI）**同一组用例**的 listen 对照。
    ///
    /// 期望值全部来自原版单元测试的实际输出（地面真值）。覆盖：
    /// IPv6 分支强制 [::]、端口逗号/范围解析（含**降序**）、
    /// default_server → proxy_protocol → ssl → http2 的追加顺序。
    #[test]
    fn compare_listen_directive_with_reference() {
        let now = "2025-01-01T00:00:00Z";

        // (用例名, listen, def, proxy_protocol, ssl, http2, ipv6, 原版期望)
        // 原版期望取自 ConfServiceListenPortTest 的断言（非 ipv6 用例取 httpListenPort 结果）
        let cases: Vec<(&str, &str, bool, bool, bool, i64, bool, Vec<&str>)> = vec![
            ("plainPort", "80", false, false, false, 0, false, vec!["listen 80"]),
            ("hostAndPort", "127.0.0.1:80", false, false, false, 0, false,
             vec!["listen 127.0.0.1:80"]),
            ("commaSeparatedPorts", "80,443", false, false, false, 0, false,
             vec!["listen 80", "listen 443"]),
            ("portRangeExpands", "80-82", false, false, false, 0, false,
             vec!["listen 80", "listen 81", "listen 82"]),
            // 降序范围：原版展开为 82/81/80；supertool 曾输出非法的 "listen 82-80"
            ("descendingRange", "82-80", false, false, false, 0, false,
             vec!["listen 82", "listen 81", "listen 80"]),
            ("flagOrder", "443", true, true, true, 1, false,
             vec!["listen 443 default_server proxy_protocol ssl http2"]),
            // http2 仅在 ssl 开启时输出
            ("http2RequiresSsl", "443", false, false, false, 1, false,
             vec!["listen 443"]),
            // IPv6：原版先调 httpListenPort(...,false) 再调 (...,true)，
            // 因此**两行都输出**（ConfService.java:569-571）。IPv6 行强制 [::]。
            ("ipv6EmitsBothLines", "80", false, false, false, 0, true,
             vec!["listen 80", "listen [::]:80"]),
        ];

        for (name, listen, def, pp, ssl, http2, ipv6, expected) in cases {
            let (conn, preset_id) = setup_test_db();
            crate::db::nginx::add_nginx_server(
                &conn,
                &NginxServer {
                    id: "s".into(),
                    preset_id: preset_id.clone(),
                    proxy_type: 0,
                    listen: listen.into(),
                    ip: "".into(),
                    def,
                    ipv6,
                    proxy_protocol: pp,
                    server_name: "t.com".into(),
                    ssl,
                    cert_id: "".into(),
                    rewrite: false,
                    rewrite_listen: "".into(),
                    http2,
                    protocols: "".into(),
                    password_id: "".into(),
                    deny_allow: 0,
                    deny_id: "".into(),
                    allow_id: "".into(),
                    proxy_upstream_id: "".into(),
                    descr: "".into(),
                    key: "".into(),
                    pem: "".into(),
                    enabled: true,
                    sort: 0,
                    param_json: "".into(),
                    created_at: now.into(),
                    updated_at: now.into(),
                },
            )
            .unwrap();

            let conf = generate_nginx_config(&conn, &preset_id).unwrap();
            let got: Vec<String> = conf
                .lines()
                .map(|l| l.trim())
                .filter(|l| l.starts_with("listen "))
                .map(|l| l.trim_end_matches(';').trim().to_string())
                .collect();
            let exp: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
            assert_eq!(got, exp, "用例 {} 的 listen 输出与原版不一致", name);
        }
    }

    /// 与原版 `ConfService.bulidBlockServer` 中 location 段（第 613-700 行）的对照。
    ///
    /// 期望值取自原版源码的字面量（原始为 Java 字符串拼接，此处逐字对齐）：
    /// - header 6 条：`Host` 与 `X-Forwarded-Host` **都用 headerHost**（默认 $host）
    /// - websocket 3 条、CORS 4 条 + OPTIONS→204
    /// - 顺序：header → websocket → cors
    #[test]
    fn compare_location_sub_blocks_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: "s".into(), preset_id: preset_id.clone(), proxy_type: 0,
                listen: "80".into(), ip: "".into(), def: false, ipv6: false,
                proxy_protocol: false, server_name: "t.com".into(), ssl: false,
                cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
                http2: 0, protocols: "".into(), password_id: "".into(),
                deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
                proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
                pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
                created_at: now.into(), updated_at: now.into(),
            },
        ).unwrap();

        crate::db::nginx::add_nginx_location(
            &conn,
            &NginxLocation {
                id: "loc1".into(), server_id: "s".into(), enabled: true,
                path: "/api".into(), loc_type: 0,
                value: "http://127.0.0.1:9000".into(),
                upstream_type: 0, upstream_id: "".into(), upstream_path: "".into(),
                root_path: "".into(), root_page: "".into(), root_type: "".into(),
                header: true, websocket: true, cros: true,
                header_host: "example.com".into(), // 非默认值，用于捕获是否被使用
                return_url: "".into(), return_path: false, param_json: "".into(),
                sort: 0, descr: "".into(), created_at: now.into(),
            },
        ).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        let block = conf
            .split("location /api {")
            .nth(1)
            .expect("应生成 location /api 块");

        // 原版期望（逐字）
        for expected in [
            "proxy_pass http://127.0.0.1:9000;",
            "proxy_set_header Host example.com;",
            "proxy_set_header X-Real-IP $remote_addr;",
            "proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;",
            // 关键：原版此处也用 headerHost，而不是 $http_host
            "proxy_set_header X-Forwarded-Host example.com;",
            "proxy_set_header X-Forwarded-Port $server_port;",
            "proxy_set_header X-Forwarded-Proto $scheme;",
            "proxy_http_version 1.1;",
            "proxy_set_header Upgrade $http_upgrade;",
            "proxy_set_header Connection \"upgrade\";",
            "add_header Access-Control-Allow-Origin *;",
            "add_header Access-Control-Allow-Methods *;",
            "add_header Access-Control-Allow-Headers *;",
            "add_header Access-Control-Allow-Credentials true;",
            "if ($request_method = 'OPTIONS') {",
            "return 204;",
        ] {
            assert!(
                block.contains(expected),
                "location 块缺少原版期望内容: {}\n--- 实际块 ---\n{}",
                expected,
                block
            );
        }

        // 反向断言：原实现曾硬编码 $http_host，须确保已不再出现
        assert!(
            !block.contains("X-Forwarded-Host $http_host"),
            "X-Forwarded-Host 不应硬编码 $http_host（原版用 headerHost）"
        );
    }

    /// 对照原版 `ConfService.setServerSsl`（第 801-846 行）的 ssl 段嵌套结构。
    ///
    /// 原版：`ssl_protocols` **嵌在**「pem 与 key 都非空」之内——先写出
    /// ssl_certificate/ssl_certificate_key，才可能跟 ssl_protocols。
    /// supertool 原先放在外层 `if s.ssl`，会在**没有写出任何证书**的情况下
    /// 输出 ssl_protocols（如 pem/key 均空时），与原版不一致。
    #[test]
    fn compare_ssl_block_with_reference() {
        let now = "2025-01-01T00:00:00Z";

        // 用例 A：pem+key 齐备 → 应输出证书 + protocols
        let (conn, pid) = setup_test_db();
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s".into(), preset_id: pid.clone(), proxy_type: 0,
            listen: "443".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: true,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "TLSv1.2,TLSv1.3".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(),
            key: "/etc/nginx/a.key".into(), pem: "/etc/nginx/a.pem".into(),
            enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();
        let conf = generate_nginx_config(&conn, &pid).unwrap();
        assert!(conf.contains("ssl_certificate /etc/nginx/a.pem;"), "应有证书: {}", conf);
        assert!(conf.contains("ssl_certificate_key /etc/nginx/a.key;"));
        assert!(
            conf.contains("ssl_protocols TLSv1.2 TLSv1.3;"),
            "protocols 逗号应转为空格: {}", conf
        );

        // 用例 B：ssl=true 但 pem/key/certId 全空 → **不应**输出 ssl_protocols
        let (conn2, pid2) = setup_test_db();
        crate::db::nginx::add_nginx_server(&conn2, &NginxServer {
            id: "s".into(), preset_id: pid2.clone(), proxy_type: 0,
            listen: "443".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: true,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "TLSv1.2".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(),
            key: "".into(), pem: "".into(),
            enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();
        let conf2 = generate_nginx_config(&conn2, &pid2).unwrap();
        assert!(
            !conf2.contains("ssl_protocols"),
            "无证书时不应输出 ssl_protocols（原版嵌套在 pem&&key 之内）:\n{}",
            conf2
        );
    }

    /// **有意保留的差异**：rewriteListen == listen 时不重复输出 listen。
    ///
    /// 原版 setServerSsl 只要 rewriteListen 非空就输出 `listen <rewriteListen>;`，
    /// 于是当它与主 listen 相同时会产出：
    ///     listen 443 ssl;
    ///     listen 443;      ← 同一 address:port 重复且参数集不同
    /// nginx 官方文档（ngx_http_core_module, listen）明确：
    ///   "These parameters can be specified in any listen directive,
    ///    but only once for a given `address:port` pair."
    /// 故此处**不跟随原版**，仍用 `!= s.listen` 跳过重复项。
    ///
    /// 本测试锁定该行为，避免将来「对齐原版」时把它改回去而引入冲突配置。
    #[test]
    fn keep_divergence_no_duplicate_listen_on_same_port() {
        let (conn, pid) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s".into(), preset_id: pid.clone(), proxy_type: 0,
            listen: "443".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: true,
            cert_id: "".into(),
            rewrite: true, rewrite_listen: "443".into(), // ← 与主 listen 相同
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(),
            key: "/k".into(), pem: "/p".into(),
            enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        let conf = generate_nginx_config(&conn, &pid).unwrap();
        let listens: Vec<&str> = conf
            .lines()
            .map(|l| l.trim())
            .filter(|l| l.starts_with("listen "))
            .collect();
        assert_eq!(
            listens,
            vec!["listen 443 ssl;"],
            "同一端口不得重复 listen（nginx 文档：address:port 参数只能指定一次）:\n{}",
            conf
        );
        // 注释：原版会额外输出一条 "listen 443;"
        assert!(conf.contains("if ($scheme = http)"));
    }

    /// 与原版 `ConfFileNamingTest`（nginxWebUI）同一组用例的**文件名净化**对照。
    ///
    /// 期望值取自原版 `ConfService.addConfFile` 净化规则的实际输出（地面真值）。
    /// 覆盖两处曾不一致的要点：更宽的字符集（含 `[` `]` `;` `'`）与 `+` 折叠语义。
    #[test]
    fn compare_filename_sanitization_with_reference() {
        // (输入, 原版地面真值)
        let cases = [
            ("example.com.conf", "example.com.conf"),
            ("a.com b.com.conf", "a.com_b.com.conf"),
            // ~ ^ \ + $ 被替换；`.` 不在字符集内故保留
            (r"~^www\d+\.example\.com$.conf", "_www_d_.example_.com_.conf"),
            // 连续特殊字符折叠为一个下划线（+ 量词）
            ("a::b.conf", "a_b.conf"),
            // 下划线本身在字符集内，连续下划线同样折叠
            ("a__b.conf", "a_b.conf"),
            // 正则形式的 server_name（运维常见用法）——含 ~ ^ \ + $ 等特殊字符
            (r"~^api-.*\.example\.com$.conf", "_api-._.example_.com_.conf"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                sanitize_filename(input),
                expected,
                "文件名净化与原版不一致: 输入 {:?}",
                input
            );
        }

        // 重点：glob 元字符 `[` `]` 必须被净化——nginx 的 include 接受 mask，
        // 未净化会让 include 按字符类匹配到错误的文件集合。
        let got = sanitize_filename("a[b]c.conf");
        assert!(
            !got.contains('[') && !got.contains(']'),
            "方括号是 nginx include 的 glob 元字符，必须净化，实际: {}",
            got
        );
    }

    #[test]
    fn test_generate_server_basic() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let server_id = "srv-1";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: true,
                ipv6: false,
                proxy_protocol: false,
                server_name: "example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "Main server".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(result.contains("server {"), "should have server block");
        assert!(
            result.contains("listen 80 default_server"),
            "should have listen with default_server"
        );
        assert!(
            result.contains("server_name example.com"),
            "should have server_name"
        );
    }

    #[test]
    fn test_generate_server_ssl() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let cert_id = "cert-1";
        crate::db::nginx::add_nginx_cert(
            &conn,
            &NginxCert::manual(
                cert_id.into(),
                preset_id.clone(),
                "test-cert".into(),
                "/etc/nginx/certs/fullchain.pem".into(),
                "/etc/nginx/certs/privkey.pem".into(),
                "example.com".into(),
                now.into(),
            ),
        )
        .unwrap();

        let server_id = "srv-ssl";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "443".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "secure.example.com".into(),
                ssl: true,
                cert_id: cert_id.into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "TLSv1.2 TLSv1.3".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "SSL server".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            result.contains("listen 443 ssl"),
            "should have ssl on listen"
        );
        assert!(
            result.contains("ssl_certificate"),
            "should have ssl_certificate"
        );
        assert!(
            result.contains("fullchain.pem"),
            "should reference pem file"
        );
        assert!(result.contains("privkey.pem"), "should reference key file");
        assert!(
            result.contains("ssl_protocols"),
            "should have ssl_protocols"
        );
        assert!(result.contains("TLSv1.2"), "should have TLSv1.2");
    }

    #[test]
    fn test_generate_server_with_locations() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let upstream_id = "up-api";
        crate::db::nginx::add_nginx_upstream(
            &conn,
            &NginxUpstream {
                id: upstream_id.into(),
                preset_id: preset_id.clone(),
                name: "api".into(),
                proxy_type: 0,
                strategy: "".into(),
                descr: "".into(),
                param_json: "".into(),
                sort: 0,
                monitor: false,
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let server_id = "srv-loc";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "loc-test.example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        // Location: proxy_pass
        // 注：此处用裸 SQL 仅为便于一次构造完整字段；`add_nginx_location`
        // 本身是可用的（其列/参数一致，已有 test_add_nginx_location_works 验证）。
        // 旧注释称其「column/parameter mismatch」——经核实在引入时（2026-05）
        // 签名就已正确，该说法不成立，故更正以免误导。
        conn.execute(
            "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
             upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
             header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
            rusqlite::params![
                "loc-1", server_id, 1, "/", 0, "",
                0, upstream_id, "/", "", "", "",
                1, 1, 0, "", "", 0, "", 0, "root location", now
            ],
        ).unwrap();

        // Location: root
        conn.execute(
            "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
             upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
             header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
            rusqlite::params![
                "loc-2", server_id, 1, "/static", 1, "",
                1, "", "", "/var/www/static", "index.html", "",
                0, 0, 0, "", "", 0, "", 1, "static files", now
            ],
        ).unwrap();

        // Location: return
        conn.execute(
            "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
             upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
             header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
            rusqlite::params![
                "loc-3", server_id, 1, "/old", 1, "301",
                4, "", "", "", "", "",
                0, 0, 0, "", "https://new.example.com", 1, "", 2, "redirect", now
            ],
        ).unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        // Check the server block exists
        assert!(result.contains("server {"), "should have server block");
        assert!(result.contains("location / {"), "should have root location");
        assert!(result.contains("proxy_pass"), "should have proxy_pass");
        assert!(
            result.contains("proxy_http_version 1.1"),
            "websocket support"
        );
        assert!(
            result.contains("proxy_set_header Upgrade"),
            "websocket upgrade"
        );
        assert!(
            result.contains("location /static {"),
            "should have static location"
        );
        assert!(
            result.contains("root /var/www/static"),
            "should have root directive"
        );
        assert!(
            result.contains("location /old {"),
            "should have redirect location"
        );
        assert!(
            result.contains("return 301"),
            "should have return directive"
        );
    }

    #[test]
    fn test_generate_stream() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        crate::db::nginx::add_nginx_stream(
            &conn,
            &NginxStream {
                id: "stream-1".into(),
                preset_id: preset_id.clone(),
                listen: "1234".into(),
                proxy_upstream_id: "".into(),
                proxy_pass: "10.0.0.1:5678".into(),
                ssl: false,
                cert_id: "".into(),
                protocol: "TCP".into(),
                descr: "MySQL proxy".into(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(result.contains("stream {"), "should have stream block");
        assert!(
            result.contains("listen 1234;"),
            "should have listen directive"
        );
        assert!(
            result.contains("proxy_pass 10.0.0.1:5678;"),
            "should have proxy_pass"
        );
    }

    #[test]
    fn test_generate_decomposed() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        // Add a server
        let server_id = "srv-dec";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "decomposed.example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config_decomposed(&conn, &preset_id).unwrap();
        assert!(
            result.main_config.contains("http {"),
            "main config should have http block"
        );
        assert!(
            result.main_config.contains("include conf.d/"),
            "main config should include subfiles"
        );
        assert!(
            !result.sub_files.is_empty(),
            "should have at least one subfile"
        );
        let server_file = result
            .sub_files
            .iter()
            .find(|f| f.filename.contains("decomposed.example.com"));
        assert!(
            server_file.is_some(),
            "should have a subfile for the server"
        );
        if let Some(sf) = server_file {
            assert!(
                sf.content.contains("server {"),
                "subfile should contain server block"
            );
        }
    }

    /// conf.d 子文件名**逐条对齐原版** `ConfService` 的四处命名规则：
    ///
    /// | 场景            | 原版                              | 出处            |
    /// |-----------------|-----------------------------------|-----------------|
    /// | HTTP upstream   | `upstreams.{name}.conf`           | ConfService:172 |
    /// | HTTP server     | `{serverName}.conf` 或 `all.conf` | ConfService:196 |
    /// | STREAM upstream | `upstreams.{name}.conf`           | ConfService:243 |
    /// | STREAM server   | `{http|tcp|udp}.{listen}.conf`    | ConfService:264 |
    ///
    /// supertool 原先四处都用了自定义前缀（`http-upstream-` / `http-{listen}` /
    /// `stream-upstream-` / `stream-{listen}`），与原版不一致——这会让同一份
    /// 配置生成不同的文件名与 include 行，影响与原版的可比性与平滑迁移。
    #[test]
    fn compare_sub_file_naming_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        // HTTP server（有 serverName）
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "a.example.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // HTTP server（无 serverName → fallback "all"）
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s2".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "8080".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 1, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // STREAM server（proxyType=1 → tcp）
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s3".into(), preset_id: preset_id.clone(), proxy_type: 1,
            listen: "9000".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 2, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // HTTP upstream（proxyType=0）——同样是 "upstreams.{name}.conf"
        crate::db::nginx::add_nginx_upstream(&conn, &NginxUpstream {
            id: "u1".into(), preset_id: preset_id.clone(), name: "httpup".into(),
            proxy_type: 0, strategy: "".into(), descr: "".into(),
            param_json: "".into(), sort: 0, monitor: false,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // STREAM upstream（proxyType=1）
        crate::db::nginx::add_nginx_upstream(&conn, &NginxUpstream {
            id: "u2".into(), preset_id: preset_id.clone(), name: "tcpup".into(),
            proxy_type: 1, strategy: "".into(), descr: "".into(),
            param_json: "".into(), sort: 0, monitor: false,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // stream 块的生成以 nginx_streams 非空为前提（原版同样按 stream 表驱动）
        crate::db::nginx::add_nginx_stream(&conn, &NginxStream {
            id: "st1".into(), preset_id: preset_id.clone(),
            listen: "9000".into(), proxy_upstream_id: "u2".into(),
            proxy_pass: "".into(), ssl: false, cert_id: "".into(),
            protocol: "".into(), descr: "".into(), enabled: true,
            param_json: "".into(), sort: 0,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        let result = generate_nginx_config_decomposed(&conn, &preset_id).unwrap();
        let names: Vec<&str> = result.sub_files.iter().map(|f| f.filename.as_str()).collect();

        for expected in [
            "a.example.com.conf",   // HTTP server
            "all.conf",             // HTTP server 无 serverName 的 fallback
            "tcp.9000.conf",        // STREAM server（proxyType=1 → tcp）
            "upstreams.tcpup.conf", // STREAM upstream
            "upstreams.httpup.conf", // HTTP upstream（与 stream 同规则）
        ] {
            assert!(
                names.contains(&expected),
                "conf.d 子文件名应含 {:?}（对齐原版），实际: {:?}",
                expected,
                names
            );
        }

        // 反向断言：不应再出现自定义前缀
        for bad in ["http-upstream-", "stream-upstream-", "stream-9000", "http-8080"] {
            assert!(
                !names.iter().any(|n| n.contains(bad)),
                "不应再使用自定义命名前缀 {:?}，实际: {:?}",
                bad,
                names
            );
        }

        // include 行必须与实际文件名一致
        for n in &names {
            assert!(
                result.main_config.contains(&format!("include conf.d/{};", n)),
                "主配置应 include 子文件 {:?}",
                n
            );
        }
    }

    /// 对照原版 `noContain`（ConfService:875）——include 行必须去重。
    ///
    /// 原版在加入 `include conf.d/<file>;` 前用 noContain 检查该行是否已存在
    /// （按整行字符串比较）。当多个 server 落到**同一个子文件名**时
    /// （例如都无 serverName → fallback 均为 "all.conf"），
    /// 原版只输出一行 include；supertool 原先每次都 push，产生重复 include。
    ///
    /// nginx 对同一文件重复 include 会**加载两次**，其中的 server 块被重复注册
    /// （同 name 同 listen 的 server 冲突）。
    #[test]
    fn compare_include_dedup_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        let mk = |id: &str, listen: &str, sort: i64| NginxServer {
            id: id.into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: listen.into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "".into(), // ← 无 serverName
            ssl: false, cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        };
        crate::db::nginx::add_nginx_server(&conn, &mk("s1", "80", 0)).unwrap();
        crate::db::nginx::add_nginx_server(&conn, &mk("s2", "8080", 1)).unwrap();

        let result = generate_nginx_config_decomposed(&conn, &preset_id).unwrap();
        let include_lines: Vec<&str> = result
            .main_config
            .lines()
            .map(|l| l.trim())
            .filter(|l| l.starts_with("include conf.d/"))
            .collect();

        // 两个无 serverName 的 server 都落到 all.conf → include 只应出现一次
        let all_incs = include_lines.iter().filter(|l| l.contains("all.conf")).count();
        assert_eq!(
            all_incs, 1,
            "同一子文件的 include 不应重复（原版用 noContain 去重）:\n{}",
            result.main_config
        );

        // 且子文件本身仍是两个 server 块的合并（addConfFile 的合并语义）
        let all_file = result.sub_files.iter().find(|f| f.filename == "all.conf").unwrap();
        assert_eq!(
            all_file.content.matches("server {").count(),
            2,
            "同一文件内的多个 server 应被合并到一个子文件"
        );
    }

    /// 模板展开（`param_json[].templateId`）的输出格式。
    ///
    /// supertool 的模板是**一段可粘贴的配置文本**（`NginxTemplate.content`，
    /// UI 提示语为「粘贴 Nginx 配置片段」），与原版不同——原版的 Template
    /// 只是「一组子 Param 的命名分组」，展开时逐条输出并**由 NgxDumper 补分号**。
    ///
    /// 因此 supertool 要求 content 自带分号（用户粘贴完整片段）。本测试锁定：
    /// ① content 原样逐行输出（带缩进）；② 不额外补分号（设计如此）；
    /// ③ 与普通 param 的 `name value;` 形式共存时不互相干扰。
    #[test]
    fn template_content_expands_verbatim() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        // 模板：带分号的完整片段（UI 提示「粘贴 Nginx 配置片段」的用法）
        crate::db::nginx::add_nginx_template(&conn, &NginxTemplate {
            id: "tpl1".into(),
            preset_id: preset_id.clone(),
            name: "proxy-headers".into(),
            content: "proxy_set_header X-A 1;\nproxy_set_header X-B 2;".into(),
            created_at: now.into(),
        }).unwrap();

        // server 级 param_json：一条普通 param + 一条模板引用
        let pj = r#"[{"name":"client_max_body_size","value":"50m","position":0},{"templateId":"tpl1","position":0}]"#;
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: pj.into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();

        // ① 模板内容逐行原样输出
        assert!(
            conf.contains("proxy_set_header X-A 1;"),
            "模板第一行应原样输出:\n{}", conf
        );
        assert!(
            conf.contains("proxy_set_header X-B 1;") || conf.contains("proxy_set_header X-B 2;"),
            "模板第二行应原样输出:\n{}", conf
        );
        // ② 普通 param 仍按 "name value;" 输出
        assert!(
            conf.contains("client_max_body_size 50m;"),
            "普通 param 应带分号输出:\n{}", conf
        );
    }

    /// 对照原版 Basic 设置输出：**name 与 value 两端都要 trim**。
    ///
    /// 原版：`addValue(basic.getName().trim() + " " + basic.getValue().trim())`
    /// supertool 原先非 block 分支直接用 `s.name` 与 `s.value`（均未 trim），
    /// 值含尾部空白/换行时会产出多余空格，甚至让分号独占一行。
    #[test]
    fn compare_basic_settings_trim_with_reference() {
        let (conn, preset_id) = setup_test_db();

        // 普通设置：name/value 两端含空白
        crate::db::nginx::add_nginx_basic_setting(&conn, &NginxBasicSetting {
            id: "b1".into(), preset_id: preset_id.clone(),
            name: "  worker_processes  ".into(),
            value: "  auto  ".into(),
            sort: 0, created_at: "t".into(),
        }).unwrap();

        // 值以换行结尾（导入配置时常见）
        crate::db::nginx::add_nginx_basic_setting(&conn, &NginxBasicSetting {
            id: "b2".into(), preset_id: preset_id.clone(),
            name: "pid".into(),
            value: "/run/nginx.pid\n".into(),
            sort: 1, created_at: "t".into(),
        }).unwrap();

        // block 形式（events { ... }）应保持原样的多行结构
        crate::db::nginx::add_nginx_basic_setting(&conn, &NginxBasicSetting {
            id: "b3".into(), preset_id: preset_id.clone(),
            name: "events".into(),
            value: "{\n  worker_connections 1024;\n}".into(),
            sort: 2, created_at: "t".into(),
        }).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();

        assert!(
            conf.contains("worker_processes auto;"),
            "name/value 两端应被 trim（原版行为）:\n{}", conf
        );
        assert!(
            !conf.contains("worker_processes  auto"),
            "不应出现双空格:\n{}", conf
        );
        assert!(
            conf.contains("pid /run/nginx.pid;"),
            "尾部换行应被 trim，分号不得独占一行:\n{}", conf
        );
        assert!(
            !conf.contains("\n;"),
            "分号不应出现在行首:\n{}", conf
        );
        // block 形式仍保留多行
        assert!(
            conf.contains("events {"),
            "block 形式的 basic setting 应保留:\n{}", conf
        );
    }

    /// 对照原版 location type=1（静态 html）分支（ConfService:725-740）。
    ///
    /// 原版逻辑很简单，且**无附加条件**：
    ///   alias/root + handlePath(rootPath)，随后 rootPage 非空则输出 index。
    ///
    /// supertool 额外做了三件事，其中「alias 自动补尾斜杠」与原版不一致；
    /// 另两件（rootPath 为空时改写 return、含 $ 时跳过 handlePath）是扩展分支。
    #[test]
    fn compare_static_location_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        let mk = |id: &str, path: &str, root_type: &str, root_path: &str,
                  root_page: &str, sort: i64| NginxLocation {
            id: id.into(), server_id: "s1".into(), enabled: true,
            path: path.into(), loc_type: 1, value: "".into(),
            upstream_type: 0, upstream_id: "".into(), upstream_path: "".into(),
            root_path: root_path.into(), root_page: root_page.into(),
            root_type: root_type.into(), header: false, websocket: false,
            cros: false, header_host: "".into(), return_url: "".into(),
            return_path: false, param_json: "".into(), sort,
            descr: "".into(), created_at: now.into(),
        };
        // root 形式（尾斜杠原样保留）
        crate::db::nginx::add_nginx_location(&conn, &mk("l1", "/a/", "", "/var/www/a/", "", 0)).unwrap();
        // alias 形式（**原版不补尾斜杠**）
        crate::db::nginx::add_nginx_location(&conn, &mk("l2", "/b/", "alias", "/var/www/b", "", 1)).unwrap();
        // root + index
        crate::db::nginx::add_nginx_location(&conn, &mk("l3", "/c/", "", "/var/www/c", "index.html", 2)).unwrap();
        // 变量路径（含 $，原版 handlePath 本就不动 $）
        crate::db::nginx::add_nginx_location(&conn, &mk("l4", "/d/", "", "$document_root/sub", "", 3)).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();

        assert!(conf.contains("root /var/www/a/;"), "root 应保留尾斜杠:\n{}", conf);
        // **有意保留的差异**：原版对 alias 直接输出 handlePath(rootPath)，
        // supertool 会补尾斜杠。nginx 官方文档（ngx_http_core_module, alias）：
        //   location /i/ { alias /data/w3/images/; }
        //   → 请求 /i/top.gif 取 /data/w3/images/top.gif
        // 即尾斜杠参与 URI→路径的拼接；若用户填 `alias /var/www/b`（无斜杠）
        // 且 location 为 `/b/`，nginx 会拼成 `/var/www/bx`（几乎必然是误配）。
        // 故 supertool 的补斜杠是**更安全**的行为，此处不跟随原版。
        assert!(
            conf.contains("alias /var/www/b/;"),
            "alias 应补尾斜杠（比原版更安全，防 URI 拼接误配）:\n{}", conf
        );
        assert!(conf.contains("index index.html;"), "index 应输出:\n{}", conf);
        assert!(
            conf.contains("root $document_root/sub;"),
            "变量路径应保留 $:\n{}", conf
        );
    }

    /// **有意保留的差异**：重定向（type=4）尊重用户设置的状态码。
    ///
    /// 原版硬编码 `return 301 <url>`（ConfService:745），**完全忽略**
    /// `location.value`。而该字段在 UI 中是可选的（301/302），真实库中
    /// 6 条 type=4 记录里 2 条填 301、**4 条填 302**。
    ///
    /// 若跟随原版，那 4 条会被静默写成 301（永久重定向）——浏览器与 CDN 会
    /// 长期缓存 301，事后很难纠正。supertool 尊重 value（默认 302），
    /// 与用户意图一致，故此处**不跟随原版**。
    #[test]
    fn keep_divergence_redirect_respects_status_code() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        let mk = |id: &str, path: &str, value: &str, url: &str, sort: i64| NginxLocation {
            id: id.into(), server_id: "s1".into(), enabled: true,
            path: path.into(), loc_type: 4, value: value.into(),
            upstream_type: 0, upstream_id: "".into(), upstream_path: "".into(),
            root_path: "".into(), root_page: "".into(), root_type: "".into(),
            header: false, websocket: false, cros: false, header_host: "".into(),
            return_url: url.into(), return_path: false, param_json: "".into(),
            sort, descr: "".into(), created_at: now.into(),
        };
        crate::db::nginx::add_nginx_location(&conn, &mk("l1", "/a/", "302", "/h5/index", 0)).unwrap();
        crate::db::nginx::add_nginx_location(&conn, &mk("l2", "/b/", "301", "https://example.com/x", 1)).unwrap();
        // value 为空 → 默认 302
        crate::db::nginx::add_nginx_location(&conn, &mk("l3", "/c/", "", "/fallback", 2)).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(conf.contains("return 302 /h5/index;"), "应尊重用户设的 302:\n{}", conf);
        assert!(conf.contains("return 301 https://example.com/x;"), "应尊重用户设的 301:\n{}", conf);
        assert!(conf.contains("return 302 /fallback;"), "空值应默认 302:\n{}", conf);
    }

    /// stream server 的 listen 行：`ssl` 标志必须输出（对齐原版 `tcpListenPort`）。
    ///
    /// 原版 tcpListenPort 会在 listen 行尾依次追加
    /// `proxy_protocol` / `udp` / `ssl`，且 IPv6 分支走**同一段**逻辑。
    ///
    /// supertool 的 stream 路径原先只输出裸 `listen <port>;`。其中
    /// **`ssl` 是可达缺陷**——`nginx_streams` 表确有 ssl 列，用户勾选后
    /// 生成的配置却不带 ssl 标志，TLS 不生效。
    ///
    /// 另两项（`udp` / `proxy_protocol`）属**架构差异**：原版复用 `servers`
    /// 表（proxyType=1/2），supertool 用独立 `nginx_streams` 表且**无这两列**，
    /// 故无法表达。修复需加列+迁移+UI，属独立功能缺口，见
    /// docs/nginx-parity-audit.md。本测试只覆盖可达的 ssl 情形。
    #[test]
    fn compare_stream_listen_ssl_flag_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 1,
            listen: "9000".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // 带 ssl 的 stream server
        crate::db::nginx::add_nginx_stream(&conn, &NginxStream {
            id: "st1".into(), preset_id: preset_id.clone(),
            listen: "9443".into(), proxy_upstream_id: "".into(),
            proxy_pass: "127.0.0.1:5000".into(), ssl: true, cert_id: "".into(),
            protocol: "".into(), descr: "".into(), enabled: true,
            param_json: "".into(), sort: 0,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();
        // 不带 ssl
        crate::db::nginx::add_nginx_stream(&conn, &NginxStream {
            id: "st2".into(), preset_id: preset_id.clone(),
            listen: "9001".into(), proxy_upstream_id: "".into(),
            proxy_pass: "127.0.0.1:5001".into(), ssl: false, cert_id: "".into(),
            protocol: "".into(), descr: "".into(), enabled: true,
            param_json: "".into(), sort: 1,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // 非分解路径
        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            conf.contains("listen 9443 ssl;"),
            "ssl 型 stream server 的 listen 行应带 ssl 标志（原版行为）:\n{}", conf
        );
        assert!(
            conf.contains("listen 9001;"),
            "非 ssl 的不应带标志:\n{}", conf
        );

        // 分解路径（conf.d）同样
        let dec = generate_nginx_config_decomposed(&conn, &preset_id).unwrap();
        let joined: String = dec.sub_files.iter().map(|f| f.content.clone()).collect();
        assert!(
            joined.contains("listen 9443 ssl;"),
            "分解路径的 listen 行也应带 ssl 标志:\n{}", joined
        );
    }

    /// `param_json` **append 模式**（position=0/2）的输出，覆盖真实库中
    /// type=3（SPA rewrite）的用法。
    ///
    /// 真实数据形如：
    ///   [{"name":"rewrite","value":" ^.*$ /index.html last","position":0}]
    /// 注意 value **以空格开头**（parser 的 args_spacing 产物），
    /// 单行分支须 `trim_start()` 才能得到 `rewrite ^.*$ /index.html last;`。
    #[test]
    fn compare_param_json_append_mode_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        // 真实库中的 SPA rewrite 用法（value 带前导空格）
        let pj = r#"[{"name":"rewrite","value":" ^.*$ /index.html last","position":0}]"#;
        crate::db::nginx::add_nginx_location(&conn, &NginxLocation {
            id: "l1".into(), server_id: "s1".into(), enabled: true,
            path: "@router".into(), loc_type: 3, value: "".into(),
            upstream_type: 0, upstream_id: "".into(), upstream_path: "".into(),
            root_path: "".into(), root_page: "".into(), root_type: "".into(),
            header: false, websocket: false, cros: false, header_host: "".into(),
            return_url: "".into(), return_path: false, param_json: pj.into(),
            sort: 0, descr: "".into(), created_at: now.into(),
        }).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(conf.contains("location @router {"), "命名 location 应输出:\n{}", conf);
        assert!(
            conf.contains("rewrite ^.*$ /index.html last;"),
            "前导空格应被 trim，且带分号（原版 setSameParam 的 name+value 语义）:\n{}",
            conf
        );
        assert!(
            !conf.contains("rewrite  ^"),
            "不应出现双空格:\n{}", conf
        );
    }

    /// 用**真实库中的 stream 数据形态**验证生成（8 条，含裸端口与 `0.0.0.0:port`）。
    ///
    /// 真实记录形如：
    ///   listen = "6580"          （裸端口）
    ///   listen = "0.0.0.0:6379"  （地址:端口）
    /// 两者都应原样出现在 `listen` 行；且 ssl=0 时不带标志。
    #[test]
    fn stream_listen_matches_real_data_shapes() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        for (i, listen) in ["6580", "0.0.0.0:6379", "0.0.0.0:3306"].iter().enumerate() {
            crate::db::nginx::add_nginx_stream(&conn, &NginxStream {
                id: format!("st{}", i), preset_id: preset_id.clone(),
                listen: (*listen).into(), proxy_upstream_id: "".into(),
                proxy_pass: "127.0.0.1:5000".into(), ssl: false,
                cert_id: "".into(), protocol: "".into(), descr: "".into(),
                enabled: true, param_json: "".into(), sort: i as i64,
                created_at: now.into(), updated_at: now.into(),
            }).unwrap();
        }

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        for listen in ["listen 6580;", "listen 0.0.0.0:6379;", "listen 0.0.0.0:3306;"] {
            assert!(
                conf.contains(listen),
                "真实数据形态 {:?} 应原样输出:\n{}", listen, conf
            );
        }
        // ssl=0 → 不得带 ssl 标志
        assert!(
            !conf.contains("listen 6580 ssl;"),
            "ssl=0 不应带标志:\n{}", conf
        );
    }

    /// 用**真实 nginx 二进制**校验生成结果（若本机无 nginx 则跳过）。
    ///
    /// 这是比逐块字符串对比更强的验证：语法错误、非法指令组合、路径问题
    /// 都会在此暴露。环境变量 `NGINX_BIN` 指向 nginx 可执行文件；
    /// 未设置或不可执行时直接返回（不 fail），保证 CI 无需 nginx。
    #[test]
    fn generated_config_passes_real_nginx_syntax_check() {
        let Ok(nginx_bin) = std::env::var("NGINX_BIN") else {
            eprintln!("跳过：未设置 NGINX_BIN");
            return;
        };
        if !std::path::Path::new(&nginx_bin).exists() {
            eprintln!("跳过：NGINX_BIN 不存在");
            return;
        }

        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        // 最小自包含 basic settings：显式给出所有会走默认路径的项，
        // 避免 nginx 去访问编译期 prefix（/opt/homebrew/...）。
        for (i, (name, value)) in [
            ("worker_processes", "1"),
            ("error_log", "logs/error.log"),
            ("pid", "logs/nginx.pid"),
            ("events", "{\n    worker_connections 64;\n}"),
        ]
        .iter()
        .enumerate()
        {
            crate::db::nginx::add_nginx_basic_setting(&conn, &NginxBasicSetting {
                id: format!("b{}", i), preset_id: preset_id.clone(),
                name: (*name).into(), value: (*value).into(),
                sort: i as i64, created_at: now.into(),
            }).unwrap();
        }
        // http 级参数：显式 temp 路径与 access_log（否则 nginx 用编译期默认）
        for (i, (name, value)) in [
            ("access_log", " logs/access.log"),
            ("client_body_temp_path", " temp"),
            ("proxy_temp_path", " temp"),
            ("fastcgi_temp_path", " temp"),
            ("uwsgi_temp_path", " temp"),
            ("scgi_temp_path", " temp"),
        ]
        .iter()
        .enumerate()
        {
            crate::db::nginx::add_nginx_http_param(&conn, &NginxHttpParam {
                id: format!("h{}", i), preset_id: preset_id.clone(),
                name: (*name).into(), value: (*value).into(),
                sort: i as i64, enabled: true, created_at: now.into(),
            }).unwrap();
        }

        // 一个真实的 server：含 location、proxy_pass、upstream
        crate::db::nginx::add_nginx_upstream(&conn, &NginxUpstream {
            id: "u1".into(), preset_id: preset_id.clone(), name: "backend".into(),
            proxy_type: 0, strategy: "least_conn".into(), descr: "".into(),
            param_json: "".into(), sort: 0, monitor: false,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();
        crate::db::nginx::add_nginx_upstream_server(&conn, &NginxUpstreamServer {
            id: "us1".into(), upstream_id: "u1".into(), address: "127.0.0.1".into(),
            port: 9000, weight: 3, max_fails: 2, fail_timeout: "30s".into(),
            max_conns: 100, backup: false, down: false, sort: 0, enabled: true,
            param: "".into(), weight_explicit: true, max_fails_explicit: true,
            fail_timeout_explicit: true, max_conns_explicit: true,
            monitor_status: -1,
        }).unwrap();
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "8080".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "verify.example.com".into(),
            ssl: false, cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();
        crate::db::nginx::add_nginx_location(&conn, &NginxLocation {
            id: "l1".into(), server_id: "s1".into(), enabled: true,
            path: "/api".into(), loc_type: 0,
            value: "http://backend".into(), upstream_type: 0,
            upstream_id: "".into(), upstream_path: "".into(),
            root_path: "".into(), root_page: "".into(), root_type: "".into(),
            header: true, websocket: true, cros: false, header_host: "".into(),
            return_url: "".into(), return_path: false, param_json: "".into(),
            sort: 0, descr: "".into(), created_at: now.into(),
        }).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();

        // 准备沙箱：conf + mime.types + logs/ + temp/
        let dir = std::env::temp_dir().join(format!("ngxsyn_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        std::fs::create_dir_all(dir.join("temp")).unwrap();
        // mime.types：优先从 nginx 安装目录取，取不到则写一个最小版
        let mime_src = std::path::Path::new(&nginx_bin)
            .parent().and_then(|p| p.parent())
            .map(|p| p.join("conf/mime.types"));
        let mime_ok = mime_src
            .as_ref()
            .filter(|p| p.exists())
            .map(|p| std::fs::copy(p, dir.join("mime.types")).is_ok())
            .unwrap_or(false);
        if !mime_ok {
            std::fs::write(dir.join("mime.types"), "types { text/html html; }\n").unwrap();
        }
        let conf_path = dir.join("nginx.conf");
        std::fs::write(&conf_path, &conf).unwrap();

        let out = std::process::Command::new(&nginx_bin)
            .arg("-t")
            .arg("-p").arg(&dir)
            .arg("-c").arg(&conf_path)
            .output()
            .expect("应能执行 nginx");
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();

        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            out.status.success() || stderr.contains("test is successful"),
            "生成的配置未通过真实 nginx 语法校验:\n{}\n--- 配置 ---\n{}",
            stderr, conf
        );
    }

    /// `upstreamType` 的 http/https 必须贯通到 `proxy_pass`（对齐原版
    /// ConfService.java:646：`proxy_pass {upstreamType}://{name}{path}`）。
    ///
    /// 原版该字段是 String（UI 下拉 http/https）；supertool 存 INTEGER
    /// （1=https，其余=http），故需确认整数映射与生成结果正确。
    /// 此前 supertool 的**前端没有该字段的入口**，生成端虽已支持 https
    /// 但用户无法设置（真实库 365 条 location 全为 0）。本次补齐 UI 后
    /// 用本测试锁定生成端行为。
    #[test]
    fn compare_upstream_type_http_https_with_reference() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_upstream(&conn, &NginxUpstream {
            id: "u1".into(), preset_id: preset_id.clone(), name: "backend".into(),
            proxy_type: 0, strategy: "".into(), descr: "".into(),
            param_json: "".into(), sort: 0, monitor: false,
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();
        crate::db::nginx::add_nginx_server(&conn, &NginxServer {
            id: "s1".into(), preset_id: preset_id.clone(), proxy_type: 0,
            listen: "80".into(), ip: "".into(), def: false, ipv6: false,
            proxy_protocol: false, server_name: "t.com".into(), ssl: false,
            cert_id: "".into(), rewrite: false, rewrite_listen: "".into(),
            http2: 0, protocols: "".into(), password_id: "".into(),
            deny_allow: 0, deny_id: "".into(), allow_id: "".into(),
            proxy_upstream_id: "".into(), descr: "".into(), key: "".into(),
            pem: "".into(), enabled: true, sort: 0, param_json: "".into(),
            created_at: now.into(), updated_at: now.into(),
        }).unwrap();

        let mk = |id: &str, path: &str, ut: i64, up_path: &str, sort: i64| NginxLocation {
            id: id.into(), server_id: "s1".into(), enabled: true,
            path: path.into(), loc_type: 2, value: "".into(),
            upstream_type: ut, upstream_id: "u1".into(), upstream_path: up_path.into(),
            root_path: "".into(), root_page: "".into(), root_type: "".into(),
            header: false, websocket: false, cros: false, header_host: "".into(),
            return_url: "".into(), return_path: false, param_json: "".into(),
            sort, descr: "".into(), created_at: now.into(),
        };
        // 0 → http（默认，老数据）
        crate::db::nginx::add_nginx_location(&conn, &mk("l1", "/a/", 0, "", 0)).unwrap();
        // 1 → https
        crate::db::nginx::add_nginx_location(&conn, &mk("l2", "/b/", 1, "", 1)).unwrap();
        // 带 path
        crate::db::nginx::add_nginx_location(&conn, &mk("l3", "/c/", 1, "/api", 2)).unwrap();

        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            conf.contains("proxy_pass http://backend;"),
            "upstreamType=0 应输出 http://（原版默认）:\n{}", conf
        );
        assert!(
            conf.contains("proxy_pass https://backend;"),
            "upstreamType=1 应输出 https://（原版 UI 的 https 选项）:\n{}", conf
        );
        assert!(
            conf.contains("proxy_pass https://backend/api;"),
            "upstreamPath 应拼在协议与名字之后（原版同序）:\n{}", conf
        );
    }

    #[test]
    fn test_generate_server_with_ipv6() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let server_id = "srv-ipv6";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: false,
                ipv6: true,
                proxy_protocol: false,
                server_name: "ipv6.example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(result.contains("listen [::]:80"), "should have IPv6 listen");
    }

    #[test]
    fn test_generate_server_with_http2_new_style() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let cert_id = "cert-h2";
        crate::db::nginx::add_nginx_cert(
            &conn,
            &NginxCert::manual(
                cert_id.into(),
                preset_id.clone(),
                "h2-cert".into(),
                "/etc/ssl/certs/h2.pem".into(),
                "/etc/ssl/certs/h2.key".into(),
                "h2.example.com".into(),
                now.into(),
            ),
        )
        .unwrap();

        let server_id = "srv-h2";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "443".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "h2.example.com".into(),
                ssl: true,
                cert_id: cert_id.into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 2,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            result.contains("http2 on;"),
            "new-style http2 should output 'http2 on;'"
        );
    }

    #[test]
    fn test_generate_server_with_auth_basic() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let pw_id = "pw-1";
        crate::db::nginx::add_nginx_password(
            &conn,
            &NginxPassword {
                id: pw_id.into(),
                preset_id: preset_id.clone(),
                name: "test-pw".into(),
                pass: "".into(),
                descr: "Restricted Area".into(),
                path: "/etc/nginx/.htpasswd".into(),
                created_at: now.into(),
            },
        )
        .unwrap();

        let server_id = "srv-auth";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "auth.example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: pw_id.into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".into(),
                pem: "".into(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            result.contains("auth_basic"),
            "should have auth_basic directive"
        );
        assert!(
            result.contains("Restricted Area"),
            "should contain realm description"
        );
        assert!(
            result.contains("auth_basic_user_file"),
            "should have auth_basic_user_file"
        );
        assert!(
            result.contains(".htpasswd"),
            "should reference htpasswd file"
        );
    }

    #[test]
    fn test_generate_server_with_post_param_override() {
        // Server with param_json containing custom proxy params
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let server_id = "srv-param";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "param.example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: r#"[{"name":"client_max_body_size","value":"100M","position":1}]"#
                    .into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            result.contains("client_max_body_size 100M;"),
            "should include custom param from param_json"
        );
    }

    #[test]
    fn test_parse_ports_basic() {
        let ports = parse_ports("80");
        assert_eq!(ports, vec!["80"]);

        let ports2 = parse_ports("443");
        assert_eq!(ports2, vec!["443"]);
    }

    #[test]
    fn test_parse_ports_with_host() {
        let ports = parse_ports("127.0.0.1:8080");
        assert_eq!(ports, vec!["127.0.0.1:8080"]);
    }

    #[test]
    fn test_parse_ports_range() {
        let ports = parse_ports("8080-8082");
        assert_eq!(ports, vec!["8080", "8081", "8082"]);
    }

    #[test]
    fn test_parse_ports_comma_separated() {
        let ports = parse_ports("80,443");
        assert_eq!(ports, vec!["80", "443"]);
    }

    #[test]
    fn test_parse_ports_empty() {
        let ports = parse_ports("");
        // Should return the original string when no splitting can be done
        // but the logic pushes the original listen if result is empty
        // Actually: empty → splits to nothing → pushes original ""
        assert_eq!(ports, vec![""]);
    }

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(sanitize_filename("hello world"), "hello_world");
        assert_eq!(sanitize_filename("foo/bar:baz"), "foo_bar_baz");
        assert_eq!(sanitize_filename("simple"), "simple");
    }

    #[test]
    fn test_generate_disabled_server_skipped() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let server_id = "srv-disabled";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 0,
                listen: "80".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "disabled.example.com".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "".into(),
                descr: "".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: false,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            !result.contains("disabled.example.com"),
            "disabled server should not appear in output"
        );
    }

    #[test]
    fn test_generate_tcp_udp_proxy_not_in_http_block() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";

        let server_id = "srv-tcp";
        crate::db::nginx::add_nginx_server(
            &conn,
            &NginxServer {
                id: server_id.into(),
                preset_id: preset_id.clone(),
                proxy_type: 1,
                listen: "3306".into(),
                ip: "".into(),
                def: false,
                ipv6: false,
                proxy_protocol: false,
                server_name: "".into(),
                ssl: false,
                cert_id: "".into(),
                rewrite: false,
                rewrite_listen: "".into(),
                http2: 0,
                protocols: "".into(),
                password_id: "".into(),
                deny_allow: 0,
                deny_id: "".into(),
                allow_id: "".into(),
                proxy_upstream_id: "db-upstream".into(),
                descr: "MySQL proxy".into(),
                key: "".to_string(),
                pem: "".to_string(),
                enabled: true,
                sort: 0,
                param_json: "".into(),
                created_at: now.into(),
                updated_at: now.into(),
            },
        )
        .unwrap();

        // TCP/UDP proxy servers (proxy_type != 0) are filtered out of the http block
        // by `if s.proxy_type != 0 { continue; }` in append_http_block
        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        assert!(
            !result.contains("listen 3306"),
            "TCP proxy servers should NOT appear in http block output"
        );
    }

    /// 参数名为空时**绝不能**被拼进配置。
    ///
    /// 背景（2026-10-16 浏览器实测）：`HttpPage.vue` 的保存由 `@change` 触发，
    /// 原实现不校验 —— 把参数名清空后失焦，`name: ''` 会被**静默写入库**
    /// （实测撞到一条 `('hp-e2','pre-e2','', 65, 1)`）。
    ///
    /// 生成器是直接拼名字的：
    ///
    /// ```text
    /// out.push_str(&format!("  {}{};\n", p.name, p.value))
    /// ```
    ///
    /// 名称为空时输出 `  65;` —— **非法 nginx 指令**，目标机 `nginx -t` 直接失败。
    /// 前端已加校验，但存量库里可能仍有空名行，故生成端必须自己兜住。
    #[test]
    fn blank_http_param_name_is_not_emitted() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_http_param(
            &conn,
            &NginxHttpParam {
                id: "hp-blank".into(),
                preset_id: preset_id.clone(),
                name: "".into(),
                value: "65".into(),
                enabled: true,
                sort: 1,
                created_at: now.into(),
            },
        )
        .unwrap();
        crate::db::nginx::add_nginx_http_param(
            &conn,
            &NginxHttpParam {
                id: "hp-good".into(),
                preset_id: preset_id.clone(),
                name: "keepalive_timeout".into(),
                value: " 65".into(),
                enabled: true,
                sort: 2,
                created_at: now.into(),
            },
        )
        .unwrap();

        let result = generate_nginx_config(&conn, &preset_id).unwrap();
        // 打印便于诊断（--nocapture 时可见）
        println!("HTTP_BLOCK_SNIPPET_START\n{result}\nHTTP_BLOCK_SNIPPET_END");
        assert!(
            result.contains("keepalive_timeout"),
            "正常参数应仍被输出（否则本测试可能是空输出假通过）\n实际:\n{result}"
        );
        assert!(
            // ⚠️ 断言的是 `"\n  65;"`：空名称时 format!("  {}{};\n", "", " 65")
            //   产出 `"    65;\n"`（2 空格缩进 + value 自带的 1 空格）。
            //   我第一版写成 `"  65;"`（少一个空格）→ 断言**永不触发**，
            //   撤掉护栏也照样通过（探针实测确认）。
            !result.contains("\n   65;"),
            "空名称参数绝不能被拼成 `  65;` 这种非法指令。\n实际:\n{result}"
        );
    }

    #[test]
    fn preset_level_extra_params_and_template_are_emitted_in_http_block() {
        let (conn, preset_id) = setup_test_db();
        let now = "2025-01-01T00:00:00Z";
        crate::db::nginx::add_nginx_template(
            &conn,
            &NginxTemplate {
                id: "tpl-g15".into(),
                preset_id: preset_id.clone(),
                name: "g15-tpl".into(),
                content: "proxy_set_header X-G15 \"yes\";\nadd_header X-Tpl ok;".into(),
                created_at: now.into(),
            },
        )
        .unwrap();
        crate::db::nginx::add_nginx_param(
            &conn,
            &NginxParam {
                id: "p-g15-pre".into(),
                preset_id: preset_id.clone(),
                server_id: "".into(),
                location_id: "".into(),
                upstream_id: "".into(),
                name: "client_max_body_size".into(),
                value: "8m".into(),
                position: 1,
                template_value: "".into(),
                sort: 1,
                created_at: now.into(),
            },
        )
        .unwrap();
        crate::db::nginx::add_nginx_param(
            &conn,
            &NginxParam {
                id: "p-g15-tpl".into(),
                preset_id: preset_id.clone(),
                server_id: "".into(),
                location_id: "".into(),
                upstream_id: "".into(),
                name: "".into(),
                value: "".into(),
                position: 0,
                template_value: "tpl-g15".into(),
                sort: 2,
                created_at: now.into(),
            },
        )
        .unwrap();
        let conf = generate_nginx_config(&conn, &preset_id).unwrap();
        let http_start = conf.find("http {").expect("http block should exist");
        assert!(conf[http_start..].contains("client_max_body_size 8m;"), "preset-level param must be emitted in http block:\n{conf}");
        assert!(conf[http_start..].contains("proxy_set_header X-G15 \"yes\";"), "template content must be expanded:\n{conf}");
        assert!(conf[http_start..].contains("add_header X-Tpl ok;"), "all template lines must be expanded:\n{conf}");
        let decomp = generate_nginx_config_decomposed(&conn, &preset_id).unwrap();
        assert!(decomp.main_config.contains("client_max_body_size 8m;"), "decomposed main config must include preset params");
        assert!(decomp.main_config.contains("proxy_set_header X-G15 \"yes\";"));
    }
}
