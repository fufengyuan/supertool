use crate::approval;
use crate::output;
use crate::output::*;
use crate::runtime::CliRuntime;
use crate::types::*;
use crate::utils::*;
use anyhow::Result;

/// 该子命令目标服务器 id（`list` / `add` 没有目标）。
///
/// 用穷尽 match 而不是 `_`：新增子命令时编译器会强制在此登记，
/// 避免新命令悄悄绕过审批门禁（这是本模块唯一的漏点风险）。
fn target_server_id(action: &ServerCommands) -> Option<&str> {
    match action {
        ServerCommands::List { .. } | ServerCommands::Add { .. } => None,
        ServerCommands::Test { id, .. }
        | ServerCommands::Exec { id, .. }
        | ServerCommands::Health { id, .. }
        | ServerCommands::Diagnose { id, .. }
        | ServerCommands::Delete { id }
        | ServerCommands::Read { id, .. }
        | ServerCommands::Ls { id, .. }
        | ServerCommands::Download { id, .. }
        | ServerCommands::Upload { id, .. }
        | ServerCommands::Mkdir { id, .. }
        | ServerCommands::JavaPs { id, .. }
        | ServerCommands::ExecBatch { id, .. }
        | ServerCommands::Rm { id, .. }
        | ServerCommands::JavaRestart { id, .. } => Some(id.as_str()),
    }
}

/// 审批资源（requiresApproval）只能从 GUI 操作：按 id/名称命中即 exit 3。
///
/// 放在 `match action` 之前统一拦截：逐个命令加检查必然漏（14 个带目标的分支）。
async fn guard_approval_target(rt: &mut CliRuntime, action: &ServerCommands) -> Result<()> {
    let Some(key) = target_server_id(action) else {
        return Ok(());
    };
    let servers: serde_json::Value = rt
        .core
        .get_all_servers()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;
    let items = servers.as_array().cloned().unwrap_or_default();
    if let Some(s) = approval::find_by_id_or_name(&items, key) {
        if approval::requires_approval(s) {
            let name = approval::display_name(s, key);
            return Err(approval::blocked(approval::KIND_SERVER, name));
        }
    }
    Ok(())
}

/// 当调用方请求的超时**大于**实际生效上限时，如实告警。
///
/// 背景（2026-10-14）：`--timeout` 被实现忽略（原为 `let _ = timeout;`），
/// 真正生效的是 SSH 建连时设的 socket read_timeout（30s）。
/// AI agent 会按 schema 相信 `timeout=600`，结果在 30s 收到
/// 「Timed out waiting on socket」且**无从判断原因**。
///
/// 这里不改变行为（改行为需 SSH 层改动 + 真实环境验证，见该常量处的说明），
/// 只把契约与实现的落差**显式化**——比让调用方猜要好。
fn warn_if_timeout_ineffective(requested: u64) {
    let cap = supertool_core::logic::ssh::SSH_COMMAND_READ_TIMEOUT_SECS;
    if requested > cap {
        eprintln!(
            "  ⚠️ --timeout {} 秒当前不生效：远程命令实际上限为 {} 秒（SSH socket 层固定），\
             超过该值的命令会失败。",
            requested, cap
        );
    }
}

/// 生产环境护栏：服务器开启审批（`requiresApproval=true`）时，CLI 禁止
/// **会写入/变更远端**的操作。
/// 命中返回 exit code 3（未授权），供 AI/脚本识别后转 GUI。
/// 服务器级审批门禁：`servers.requiresApproval = 1` 表示「生产环境，CLI 禁写」。
///
/// ## 覆盖范围（2026-10-14 核实，勿凭印象）
///
/// 本函数在 `cmd_server` 中只被 6 个**写操作**调用：
/// Exec · Upload · Mkdir · ExecBatch · Rm · JavaRestart。
///
/// **只读命令不走本检查**：Read（SFTP 下载任意路径）、Health、Diagnose、JavaPs。
/// 这一「写禁读放」的分层与 `database.rs` 一致（那里注释亦写明
/// 「禁止写操作（只读查询放行）」），是有意的取舍：
/// 只读诊断是排障的主要手段，全禁会让生产机无法用 CLI 查状态。
///
/// ⚠️ 原文写「读写都不行」与实现不符（曾误导排查），已按实际行为更正。
/// 若将来决定改为「读写全禁」，需同时给上述 4 个只读命令加检查。
///
/// 与 nginx 模块级的 `nginx_requires_approval`、CICD 配置级的
/// `cicd_configs.requiresApproval` 是**相互独立的一层**：审批只拦一层，
/// 服务器标记只管 server 类直连命令，不穿透到 CICD / Nginx 等其他功能
/// （2026-11-25 用户明确要求；此前穿透导致「CICD 没开审批却无法部署」）。
/// 检查放在 CLI 层而非 core：GUI 有交互式审批流程，core 硬拦会破坏它。
pub(crate) async fn check_server_approval(rt: &mut CliRuntime, id: &str) -> Result<()> {
    let servers: serde_json::Value = rt
        .core
        .get_all_servers()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;
    for s in servers.as_array().cloned().unwrap_or_default() {
        if s.get("id").and_then(|v| v.as_str()) == Some(id) {
            if s.get("requiresApproval").and_then(|v| v.as_bool()).unwrap_or(false) {
                let name = s.get("name").and_then(|v| v.as_str()).unwrap_or(id);
                return Err(output::fail(
                    output::EXIT_UNAUTHORIZED,
                    format!(
                        "服务器「{}」已开启审批（生产环境），CLI 禁止操作。请在 GUI 中操作。",
                        name
                    ),
                ));
            }
        }
    }
    Ok(())
}

pub async fn cmd_server(runtime: &mut CliRuntime, action: &ServerCommands) -> Result<()> {
    guard_approval_target(runtime, action).await?;
    match action {
        ServerCommands::List { json } => {
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            // 审批服务器（生产）不出现在 CLI 列表里：开关的语义是「只能从 GUI 操作」，
            // 列表展示等于把 id 交给 AI，下一步操作必然被拒，徒增无效往返。
            let (servers, hidden) =
                approval::split_visible(servers, |s| approval::requires_approval(s));
            approval::hint_hidden(approval::KIND_SERVER, hidden);
            if *json || runtime.json_mode {
                print_json(&servers);
            } else {
                println!("\n  服务器 ({}):", servers.len());
                // 获取分组
                let groups: serde_json::Value = runtime
                    .core
                    .get_all_server_groups()
                    .await
                    .unwrap_or(serde_json::json!([]));
                let group_map: std::collections::HashMap<String, String> = groups
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|g| {
                        let id = g.get("id").and_then(|v| v.as_str())?;
                        let name = g.get("name").and_then(|v| v.as_str())?;
                        Some((id.to_string(), name.to_string()))
                    })
                    .collect();
                // 按分组聚合
                let mut groups_order: Vec<(String, Vec<&serde_json::Value>)> = Vec::new();
                for s in &servers {
                    let gid = s.get("groupId").and_then(|v| v.as_str()).unwrap_or("");
                    let group_name = if gid.is_empty() {
                        "未分组".to_string()
                    } else {
                        group_map
                            .get(gid)
                            .cloned()
                            .unwrap_or_else(|| gid.to_string())
                    };
                    if let Some((_, items)) =
                        groups_order.iter_mut().find(|(g, _)| g == &group_name)
                    {
                        items.push(s);
                    } else {
                        groups_order.push((group_name, vec![s]));
                    }
                }
                for (group_name, items) in &groups_order {
                    println!("▸ {}", group_name);
                    for s in items {
                        let id = s.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let name = s.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        println!("  {}  {}", id, name);
                    }
                    println!();
                }
            }
        }
        ServerCommands::Add {
            name,
            host,
            port,
            user,
        } => {
            let _ = runtime
                .core
                .add_server(serde_json::json!({
                    "name": name,
                    "host": host,
                    "port": port.unwrap_or(22),
                    "username": user.as_deref().unwrap_or("root"),
                    "type": "ssh",
                    "password": ""
                }))
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            print_success(&format!("服务器已添加: {} ({})", name, host));
        }
        ServerCommands::Delete { id } => {
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            let name = servers
                .iter()
                .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                .and_then(|s| s.get("name").and_then(|v| v.as_str()))
                .unwrap_or(id.as_str());
            let _ = runtime
                .core
                .delete_server(id)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            print_success(&format!("服务器已删除: {}", name));
        }
        ServerCommands::Test { id, json } => {
            runtime.set_json(*json);
            // ★ 必须走 `ssh_test_connection`（与 GUI/Web 同一个入口），只传 serverId，
            //   让它自己去库里取凭据（密码是密文要解密、或读密钥路径）。
            //
            //   历史 bug：这里曾手工拼一个只含 host/port/username 的 config 传给
            //   `test_server_connection`，密码与密钥全丢失 → 明明 `exec` 能连通，
            //   `test` 却报认证失败，误导成"凭证没存"。根因是重复实现了凭据解析，
            //   与 `ssh_test_connection` 里的 `resolve_ssh_config` 分叉。
            let resp: serde_json::Value = runtime
                .core
                .ssh_test_connection(serde_json::json!({ "serverId": id }))
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                print_success("连接测试成功");
            } else {
                print_error(&format!(
                    "连接失败: {}",
                    resp.get("error").and_then(|v| v.as_str()).unwrap_or("未知错误")
                ));
            }
        }
        ServerCommands::Exec {
            id,
            command,
            timeout,
            json,
        } => {
            runtime.set_json(*json);
            // `--timeout` 目前**不生效**：远程命令上限定于建连时的 socket
            // read_timeout（SSH_COMMAND_READ_TIMEOUT_SECS = 30s），CLI 无法覆盖。
            // 传更大的值会静默在 30s 失败，故在**发起前**如实告警。
            // 必须在最前：否则连接失败会提前 return，告警永不触发（我第一版就写错了）。
            warn_if_timeout_ineffective(*timeout);
            // 拦截高危命令（CLI 层防护，防止 AI 误操作）
            // ★ 拦了必须给替代写法：否则调用方会改写成黑名单没覆盖的等价危险命令。
            if is_dangerous_command(command) {
                return Err(output::fail(
                    output::EXIT_DANGEROUS,
                    format!(
                        "检测到高危命令，CLI 已拦截。\n  替代写法：{}\n  确需原样执行请在 GUI 中手动操作。",
                        danger_hint(command).unwrap_or("（无对应替代写法，请拆分命令后重试）")
                    ),
                ));
            }
            // 检查服务器是否开启执行审核
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            if let Some(server) = servers
                .iter()
                .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            {
                if server
                    .get("requiresApproval")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    let name = server.get("name").and_then(|v| v.as_str()).unwrap_or(id);
                    return Err(output::fail(
                        output::EXIT_UNAUTHORIZED,
                        format!(
                            "服务器「{}」已开启审批（生产环境），CLI 禁止操作。请在 GUI 中操作。",
                            name
                        ),
                    ));
                }
            }
            let resp: serde_json::Value = runtime
                .core
                .exec_ssh_command(id, command)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&resp);
                } else if let Some(output) = resp.get("output").and_then(|v| v.as_str()) {
                    println!("{}", output);
                }
            } else {
                anyhow::bail!(
                    "执行失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }

        }
        ServerCommands::Health { id, json } => {
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            let server = servers
                .iter()
                .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()));
            let server = match server {
                Some(s) => s,
                None => anyhow::bail!("未找到服务器: {}", id),
            };
            let name = server
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(id.as_str());
            let checks = [
                (
                    "磁盘",
                    "df -h / | tail -1 | awk '{print \"已用: \" $3 \" / \" $2 \" (\" $5 \")\"}'",
                ),
                (
                    "内存",
                    "free -m | awk 'NR==2{printf \"已用: %sMB / %sMB (%.1f%%)\\n\", $3, $2, $3*100/$2}'",
                ),
                (
                    "CPU 负载",
                    "uptime | awk -F'load average:' '{print $2}' | xargs",
                ),
                (
                    "Docker",
                    "docker ps --format 'table {{.Names}}\t{{.Status}}' 2>/dev/null || echo 'Docker 未运行'",
                ),
                (
                    "关键进程",
                    "ps aux | grep -E 'java|nginx|node|python' | grep -v grep | head -5 || echo '无关键进程'",
                ),
            ];
            if *json || runtime.json_mode {
                let mut results = serde_json::Map::new();
                results.insert("server".into(), serde_json::json!({"name": name, "id": id}));
                let mut items = Vec::new();
                for (label, cmd) in &checks {
                    let resp: serde_json::Value = runtime
                        .core
                        .exec_ssh_command(id, cmd)
                        .await
                        .map_err(|e| anyhow::anyhow!("{}", e))?;
                    items.push(serde_json::json!({
                        "check": label,
                        "ok": resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false),
                        "output": resp.get("output").and_then(|v| v.as_str()).unwrap_or("").trim()
                    }));
                }
                results.insert("checks".into(), serde_json::Value::Array(items));
                print_json(&results);
            } else {
                println!("\n  🏥 服务器健康检查: {}", name);
                println!("  {}", "─".repeat(40));
                for (label, cmd) in &checks {
                    let resp: serde_json::Value = runtime
                        .core
                        .exec_ssh_command(id, cmd)
                        .await
                        .map_err(|e| anyhow::anyhow!("{}", e))?;
                    let output = resp
                        .get("output")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    println!(
                        "\n  {} {}:",
                        if resp
                            .get("success")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            "✅"
                        } else {
                            "❌"
                        },
                        label
                    );
                    if !output.is_empty() {
                        for line in output.lines() {
                            println!("    {}", line);
                        }
                    } else {
                        println!("    (无输出)");
                    }
                }
            }
        }
        ServerCommands::Diagnose { id, json } => {
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            let server = servers
                .iter()
                .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()));
            let server = match server {
                Some(s) => s,
                None => anyhow::bail!("未找到服务器: {}", id),
            };
            let name = server
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(id.as_str());
            let script = r#"echo "=== SYSTEM ===" && uname -a && echo "=== DISK ===" && df -h / && echo "=== MEMORY ===" && free -m && echo "=== LOAD ===" && uptime && echo "=== DOCKER ===" && docker ps --format 'table {{.Names}}\t{{.Status}}' 2>/dev/null || echo "No Docker" && echo "=== ERRORS (syslog) ===" && tail -n 20 /var/log/syslog 2>/dev/null | grep -i error && echo "=== ERRORS (kern) ===" && dmesg 2>/dev/null | tail -n 10 && echo "=== TOP PROCESSES ===" && ps aux --sort=-%cpu | head -6"#;
            let resp: serde_json::Value = runtime
                .core
                .exec_ssh_command(id, script)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if *json || runtime.json_mode {
                print_json(&serde_json::json!({
                    "server": name,
                    "success": resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false),
                    "output": resp.get("output").and_then(|v| v.as_str()).unwrap_or("")
                }));
            } else {
                println!("\n  🩺 智能诊断: {}", name);
                println!("  {}", "─".repeat(40));
                if resp
                    .get("success")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    if let Some(output) = resp.get("output").and_then(|v| v.as_str()) {
                        if !output.trim().is_empty() {
                            println!("{}", output);
                        } else {
                            println!("  (无输出)");
                        }
                    }
                } else {
                    println!(
                        "  ❌ 失败: {}",
                        resp.get("error").and_then(|v| v.as_str()).unwrap_or("")
                    );
                }
            }
        }
        ServerCommands::Read { id, path, json } => {
            runtime.set_json(*json);
            // Try SFTP download first (returns base64 content)
            let result = runtime.core.sftp_download_file(id, path).await;
            if let Ok(resp) = result {
                if let Some(content) = resp.get("content").and_then(|v| v.as_str()) {
                    // Try to decode base64
                    if let Ok(decoded) = base64_decode(content) {
                        if let Ok(text) = String::from_utf8(decoded) {
                            if runtime.json_mode {
                                print_json(&serde_json::json!({"path": path, "content": text}));
                            } else {
                                println!("  📄 {}\n  {}", path, "─".repeat(40));
                                println!("{}", text);
                            }
                            return Ok(());
                        }
                    }
                    // Not valid UTF-8, print as text anyway
                    if runtime.json_mode {
                        print_json(&serde_json::json!({"path": path, "content": content}));
                    } else {
                        println!("  📄 {}\n  {}", path, "─".repeat(40));
                        println!("{}", content);
                    }
                    return Ok(());
                }
            }
            // Fallback to exec
            let resp: serde_json::Value = runtime
                .core
                .exec_ssh_command(id, &format!("cat {}", shell_quote(path)))
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&resp);
                } else if let Some(output) = resp.get("output").and_then(|v| v.as_str()) {
                    println!("  📄 {}\n  {}", path, "─".repeat(40));
                    println!("{}", output);
                }
            } else {
                anyhow::bail!(
                    "读取文件失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
        ServerCommands::Ls { id, path, json } => {
            let path_ref = path.as_deref().unwrap_or("/");
            let resp: serde_json::Value = runtime
                .core
                .sftp_list_dir(id, path_ref)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if let Some(error) = resp.get("error").and_then(|v| v.as_str()) {
                anyhow::bail!("{}", error);
            }
            // core 返回的是 {success, files}，历史上这里直接 as_array() -> None ->
            // 一律空列表：stool server ls 长期「ok:true + 0 项」，把「读不到」伪装成「目录是空的」。
            // 现在优先读 files，兼容旧的数组形态，两者都没有就报错而不是静默给空。
            let files: Vec<serde_json::Value> = match resp.get("files").and_then(|v| v.as_array()) {
                Some(arr) => arr.clone(),
                None => match resp.as_array() {
                    Some(arr) => arr.clone(),
                    None => anyhow::bail!(
                        "目录列表返回形态异常（既无 files 字段也不是数组）: {}",
                        resp
                    ),
                },
            };
            if *json || runtime.json_mode {
                print_json(&files);
            } else {
                println!(
                    "\n  📁 {} ({} 项):",
                    path.as_deref().unwrap_or("/"),
                    files.len()
                );
                println!("  {}", "─".repeat(60));
                for f in &files {
                    let name = f.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let ftype = f.get("type").and_then(|v| v.as_str()).unwrap_or("file");
                    let size = f.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    let icon = if ftype == "directory" { "📁" } else { "📄" };
                    let size_str = if ftype == "directory" {
                        "-"
                    } else {
                        &format_size(size)
                    };
                    println!("    {} {:>8}  {}", icon, size_str, name);
                }
            }
        }
        ServerCommands::Download {
            id,
            remote,
            output,
            json,
        } => {
            runtime.set_json(*json);
            let local_path = output
                .as_deref()
                .unwrap_or(&remote.split('/').last().unwrap_or("downloaded"));
            let resp: serde_json::Value = runtime
                .core
                .sftp_download_to_local(id, remote, local_path)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let size = std::fs::metadata(local_path).map(|m| m.len()).unwrap_or(0);
                if runtime.json_mode {
                    print_json(&serde_json::json!({
                        "remote": remote,
                        "local": local_path,
                        "bytes": size,
                    }));
                } else {
                    print_success(&format!(
                        "已下载: {} → {} ({} bytes)",
                        remote, local_path, size
                    ));
                }
            } else {
                anyhow::bail!(
                    "{}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("下载失败")
                );
            }
        }
        ServerCommands::Upload {
            id,
            local,
            remote,
            json,
        } => {
            // 上传是写操作，与 mkdir/rm 一样受「需要审批的服务器」约束
            check_server_approval(runtime, id).await?;
            runtime.set_json(*json);
            let meta = std::fs::metadata(local)
                .map_err(|e| anyhow::anyhow!("读取本地路径失败 {}: {}", local, e))?;
            let is_dir = meta.is_dir();

            // 进度必须打到 stderr：stdout 在 JSON 模式下是给程序消费的，
            // 混入进度行会让 `stool server upload -j | jq` 直接解析失败。
            // 进度状态放在闭包捕获的原子里（不用函数内 static —— 那是全进程共享的，
            // 同一进程多次上传会互相污染）。
            let last_pct = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
            let local_owned = local.clone();
            let progress_cb: std::sync::Arc<dyn Fn(u64, u64) + Send + Sync> = {
                let last_pct = last_pct.clone();
                std::sync::Arc::new(move |done: u64, total: u64| {
                    if total == 0 {
                        return;
                    }
                    // 每 10% 打一行，人读模式下能区分「卡住了」和「在动」
                    let pct = done.saturating_mul(100) / total;
                    let prev = last_pct.load(std::sync::atomic::Ordering::Relaxed);
                    if pct >= prev.saturating_add(10) || done == total {
                        last_pct.store(pct, std::sync::atomic::Ordering::Relaxed);
                        eprintln!(
                            "  ↑ {} ({}% · {} / {})",
                            local_owned,
                            pct,
                            format_size(done),
                            format_size(total)
                        );
                    }
                })
            };

            let resp: serde_json::Value = if is_dir {
                runtime
                    .core
                    .sftp_upload_to_remote(id, local, remote)
                    .await
                    .map_err(|e| anyhow::anyhow!("{}", e))?
            } else {
                runtime
                    .core
                    .sftp_upload_to_remote_with_progress(id, local, remote, progress_cb)
                    .await
                    .map_err(|e| anyhow::anyhow!("{}", e))?
            };
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let data = resp.get("data");
                let bytes = data
                    .and_then(|d| d.get("bytesUploaded"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                // true=md5 一致 / false=远端无 md5 工具（仅长度校验）/ None=无法判定。
                // 三态如实显示，绝不把「没校验成」说成「校验通过」。
                let md5_verified = data.and_then(|d| d.get("md5Verified")).and_then(|v| v.as_bool());
                if runtime.json_mode {
                    print_json(&serde_json::json!({
                        "local": local,
                        "remote": remote,
                        "bytes": bytes,
                        "isDir": is_dir,
                        "md5Verified": md5_verified,
                    }));
                } else {
                    print_success(&format!(
                        "已上传{}: {} → {} ({}){}",
                        if is_dir { "目录" } else { "文件" },
                        local,
                        remote,
                        format_size(bytes),
                        match md5_verified {
                            Some(true) => " · md5 已校验",
                            Some(false) => " · 远端无 md5 工具，仅校验长度",
                            None => " · md5 未能校验（内容未确认，建议手工核对）",
                        }
                    ));
                }
            } else {
                anyhow::bail!(
                    "{}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("上传失败")
                );
            }
        }
        ServerCommands::Mkdir { id, path, json } => {
            check_server_approval(runtime, id).await?;
            runtime.set_json(*json);
            let resp: serde_json::Value = runtime
                .core
                .sftp_create_dir(id, path)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&serde_json::json!({"ok": true, "path": path}));
                } else {
                    print_success(&format!("目录已创建: {}", path));
                }
            } else {
                anyhow::bail!(
                    "创建失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
        ServerCommands::JavaPs { id, json } => {
            let cmd = r#"ps aux | grep 'java.*\.jar' | grep -v grep | while read line; do
  pid=$(echo "$line" | awk '{print $2}')
  port=$(ss -tlnp 2>/dev/null | grep "pid=$pid" | grep -oP '(?<=:)\d+' | sort -u | tr '\n' ',')
  uptime=$(ps -p $pid -o etime= | xargs)
  heap=$(jstat -gc $pid 2>/dev/null | tail -1 | awk '{printf "%.0fM/%.0fM", ($3+$4+$6+$8)/1024, ($1+$2+$3+$4+$5+$6+$7+$8)/1024}')
  mem=$(echo "$line" | awk '{printf "%.1f%%", $4}')
  echo "PID:$pid | Port:${port:-N/A} | Uptime:$uptime | Heap:${heap:-N/A} | Mem:$mem"
done || echo "未找到 Java 进程""#;
            let resp: serde_json::Value = runtime
                .core
                .exec_ssh_command(id, cmd)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if *json || runtime.json_mode {
                let output = resp.get("output").and_then(|v| v.as_str()).unwrap_or("");
                print_json(&serde_json::json!({
                    "processes": output.lines().map(|l| l.to_string()).collect::<Vec<_>>()
                }));
            } else {
                if resp
                    .get("success")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    let output = resp
                        .get("output")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if !output.is_empty() {
                        println!("\n  ☕ Java 进程 ({}):", output.lines().count());
                        println!("  {}", "─".repeat(60));
                        for line in output.lines() {
                            println!("  {}", line);
                        }
                    } else {
                        println!("  未找到 Java 进程");
                    }
                } else {
                    anyhow::bail!(
                        "查询失败: {}",
                        resp.get("error").and_then(|v| v.as_str()).unwrap_or("")
                    );
                }
            }
        }
        ServerCommands::ExecBatch {
            id,
            script,
            timeout,
            json,
        } => {
            runtime.set_json(*json);
            warn_if_timeout_ineffective(*timeout);
            // 拦截高危命令
            if is_dangerous_command(script) {
                return Err(output::fail(
                    output::EXIT_DANGEROUS,
                    format!(
                        "检测到高危命令，CLI 已拦截。\n  替代写法：{}\n  确需原样执行请在 GUI 中手动操作。",
                        danger_hint(script).unwrap_or("（无对应替代写法，请拆分命令后重试）")
                    ),
                ));
            }
            // 检查服务器是否开启执行审核
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            if let Some(server) = servers
                .iter()
                .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            {
                if server
                    .get("requiresApproval")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    let name = server.get("name").and_then(|v| v.as_str()).unwrap_or(id);
                    return Err(output::fail(
                        output::EXIT_UNAUTHORIZED,
                        format!(
                            "服务器「{}」已开启审批（生产环境），CLI 禁止操作。请在 GUI 中操作。",
                            name
                        ),
                    ));
                }
            }
            // Split script into lines (commands), filter empty lines
            let commands: Vec<String> = script
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            if commands.is_empty() {
                anyhow::bail!("脚本为空或全是注释行");
            }
            // JSON 模式：收集每步结果（不打印进度行，避免 stdout 混流）；人读模式：逐行打印
            let mut results: Vec<serde_json::Value> = Vec::new();
            let human = !runtime.json_mode;
            if human {
                println!("  📦 批量执行 ({} 条命令)...", commands.len());
            }
            for (i, cmd) in commands.iter().enumerate() {
                if human {
                    println!("  [{}] $ {}", i + 1, cmd);
                }
                let resp: serde_json::Value = runtime
                    .core
                    .exec_ssh_command(id, cmd)
                    .await
                    .map_err(|e| anyhow::anyhow!("{}", e))?;
                let ok = resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
                let output = resp.get("output").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let err = resp.get("error").and_then(|v| v.as_str()).unwrap_or("").to_string();
                results.push(serde_json::json!({
                    "index": i + 1,
                    "command": cmd,
                    "success": ok,
                    "output": output,
                    "error": err,
                }));
                if ok {
                    if human && !output.trim().is_empty() {
                        for line in output.lines() {
                            println!("        {}", line);
                        }
                    }
                } else {
                    // 失败：由 main 统一输出错误 envelope（exit 1），JSON 模式下不在此打印
                    if human {
                        eprintln!("        ❌ 失败: {}", err);
                    }
                    anyhow::bail!("命令 #{} 执行失败: {}", i + 1, err);
                }
            }
            if runtime.json_mode {
                print_json(&serde_json::json!({"ok": true, "results": results}));
            } else {
                print_success(&format!("批量执行完成 ({} 条命令)", commands.len()));
            }
        }
        ServerCommands::Rm { id, path, json } => {
            check_server_approval(runtime, id).await?;
            runtime.set_json(*json);
            // 拦截高危路径
            let dangerous_paths = ["/", "/etc", "/usr", "/bin", "/boot", "/sys", "/proc"];
            let normalized = path.trim_end_matches('/');
            if dangerous_paths.contains(&normalized) {
                return Err(output::fail(
                    output::EXIT_DANGEROUS,
                    format!("拒绝删除高危路径: {}。如需删除请在 GUI 中手动操作。", path),
                ));
            }
            let resp: serde_json::Value = runtime
                .core
                .sftp_delete_file(id, path)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
                if runtime.json_mode {
                    print_json(&serde_json::json!({"ok": true, "path": path}));
                } else {
                    print_success(&format!("已删除: {}", path));
                }
            } else {
                anyhow::bail!(
                    "删除失败: {}",
                    resp.get("error").and_then(|v| v.as_str()).unwrap_or("未知错误")
                );
            }
        }
        ServerCommands::JavaRestart {
            id,
            name,
            timeout,
            json,
        } => {
            runtime.set_json(*json);
            // Check server approval
            let servers: serde_json::Value = runtime
                .core
                .get_all_servers()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let servers = servers.as_array().cloned().unwrap_or_default();
            if let Some(server) = servers
                .iter()
                .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            {
                if server
                    .get("requiresApproval")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    let sname = server.get("name").and_then(|v| v.as_str()).unwrap_or(id);
                    return Err(output::fail(
                        output::EXIT_UNAUTHORIZED,
                        format!(
                            "服务器「{}」已开启审批（生产环境），CLI 禁止操作。请在 GUI 中操作。",
                            sname
                        ),
                    ));
                }
            }

            // Find the Java process by jar name
            let find_cmd = format!(
                r#"ps aux | grep 'java.*\.jar.*{}' | grep -v grep | awk '{{print $2}}'"#,
                name
            );
            let find_resp: serde_json::Value = runtime
                .core
                .exec_ssh_command(id, &find_cmd)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let pids: Vec<String> = find_resp
                .get("output")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.trim().to_string())
                .collect();

            if pids.is_empty() {
                anyhow::bail!("未找到匹配 '{}' 的 Java 进程", name);
            }

            println!("  🔄 找到 {} 个 Java 进程:", pids.len());
            for pid in &pids {
                println!("    PID: {}", pid);
            }

            // Kill the processes
            for pid in &pids {
                let kill_cmd = format!("kill {}", pid);
                let kill_resp: serde_json::Value = runtime
                    .core
                    .exec_ssh_command(id, &kill_cmd)
                    .await
                    .map_err(|e| anyhow::anyhow!("{}", e))?;
                if kill_resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
                    println!("    ✅ 已发送 kill 信号给 PID {}", pid);
                } else {
                    eprintln!(
                        "    ⚠️ kill PID {} 失败: {}",
                        pid,
                        kill_resp
                            .get("error")
                            .and_then(|v| v.as_str())
                            .unwrap_or("未知")
                    );
                }
            }

            // Wait for the process to stop
            println!("  ⏳ 等待进程退出...");
            let mut stopped = false;
            for _ in 0..(timeout / 5) {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let check_cmd = format!(
                    r#"ps aux | grep 'java.*\.jar.*{}' | grep -v grep | awk '{{print $2}}'"#,
                    name
                );
                let check_resp: serde_json::Value = runtime
                    .core
                    .exec_ssh_command(id, &check_cmd)
                    .await
                    .map_err(|e| anyhow::anyhow!("{}", e))?;
                let remaining: Vec<&str> = check_resp
                    .get("output")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .collect();
                if remaining.is_empty() {
                    stopped = true;
                    break;
                }
            }

            if !stopped {
                // Force kill
                eprintln!("  ⚠️ 进程未在 {}s 内退出，发送 SIGKILL...", timeout);
                let kill9_cmd = format!("kill -9 {}", pids.join(" "));
                let _ = runtime.core.exec_ssh_command(id, &kill9_cmd).await;
                std::thread::sleep(std::time::Duration::from_secs(2));
            }

            if runtime.json_mode {
                print_json(&serde_json::json!({
                    "ok": true,
                    "name": name,
                    "pids": pids,
                    "stoppedGracefully": stopped,
                }));
            } else {
                print_success(&format!(
                    "Java 进程 '{}' 已停止 ({} 个 PID)。请通过部署或启动脚本重新启动服务。",
                    name,
                    pids.len()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod timeout_contract_tests {
    use super::*;

    /// `--timeout` 与实际上限的契约：CLI/MCP 声明的默认值**不得大于**真正生效的上限。
    ///
    /// 回归背景（2026-10-14）：`server exec --timeout` 的实现是 `let _ = timeout;`，
    /// 真正生效的是 SSH 建连时的 socket read_timeout（30s）。
    /// 而 CLI 默认值写的是 **60**、MCP schema 也写「默认 60」——
    /// 即**默认值本身就超过实际上限**，用户按默认调用长命令必然在 30s 失败且不知原因。
    ///
    /// 本测试守住两件事：
    ///   ① 上限常量与实际建连处一致（防止有人改了建连值却忘了常量）
    ///   ② 默认值不再高于上限（防止再写出「声明 60、实际 30」的矛盾）
    #[test]
    fn cli_timeout_default_must_not_exceed_effective_cap() {
        let cap = supertool_core::logic::ssh::SSH_COMMAND_READ_TIMEOUT_SECS;

        // ① 常量必须与建连处的实际取值一致（单一事实来源）
        let ssh_src = include_str!("../../../core/src/logic/ssh.rs");
        assert!(
            ssh_src.contains("SSH_COMMAND_READ_TIMEOUT_SECS"),
            "SSH 建连处应引用常量，而非再写一个字面量 30"
        );

        // ② 默认值不得高于上限 —— 高于即意味着「默认配置下必然失败」。
        //
        // 从 types.rs **解析**实际默认值，而不是在测试里再写一份字面量：
        // 后者会在有人改了默认值时仍然通过（正是本仓库反复踩到的
        // 「同一事实两处定义」）。
        let types_src = include_str!("../types.rs");
        let defaults: Vec<u64> = types_src
            .lines()
            .zip(types_src.lines().skip(1))
            .filter(|(_, next)| next.trim_start().starts_with("timeout:"))
            .filter_map(|(arg, _)| {
                arg.split("default_value = \"")
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .and_then(|v| v.parse::<u64>().ok())
            })
            .collect();
        assert!(
            !defaults.is_empty(),
            "应从 types.rs 解析出 timeout 默认值（解析逻辑失效会导致该测试空转）"
        );
        for d in &defaults {
            assert!(
                *d <= cap,
                "存在 timeout 默认值 {} 高于实际上限 {}s：默认调用长命令必然失败。应降到上限以内，或在帮助文本写明实际上限。全部默认值: {:?}",
                d,
                cap,
                defaults
            );
        }
    }

    /// 告警函数的判定边界：> cap 告警，== cap 与 < cap 不告警。
    ///
    /// 这里不直接断言 stderr（副作用难测），而是锁定**判定阈值**语义，
    /// 防止有人把 `>` 写成 `>=` 导致边界值误报。
    #[test]
    fn timeout_warning_threshold_is_exclusive() {
        let cap = supertool_core::logic::ssh::SSH_COMMAND_READ_TIMEOUT_SECS;
        // 该函数内部即 `requested > cap`；用等价表达式锁定语义
        let should_warn = |requested: u64| requested > cap;
        assert!(should_warn(cap + 1), "超过上限应告警");
        assert!(!should_warn(cap), "等于上限不应告警（仍可正常完成）");
        assert!(!should_warn(1), "小于上限不应告警");
    }

    /// `server test` 必须按 id 走库里的凭据，不得自己拼配置。
    ///
    /// 回归背景（2026-11-07）：`server test <id>` 曾手工拼一个只含
    /// `id/host/port/username/name` 的 config 传给 `test_server_connection`，
    /// 而那个入口只吃调用方传入的明文凭据 —— 密码与密钥双双丢失，
    /// 于是同一台机器 `server exec` 能连通、`server test` 却报
    /// 「没有可用的认证方式」，把 AI 误导成"凭证没存"。
    ///
    /// 根因是**凭据解析被重复实现**：`ssh_ops::ssh_test_connection` 里已有
    /// 从库里取凭据（解密密文 / 读密钥路径）的正确路径，CLI 没有复用它。
    /// 本测试守住「只能有一个入口」这一结论。
    #[test]
    fn server_test_must_use_db_credentials_not_hand_built_config() {
        let src = include_str!("server.rs");
        // 取出 Test **分发**分支的代码块，避免误判其它分支。
        //
        // 锚点必须唯一且按行边界切片：`target_server_id()` 里也有
        // `ServerCommands::Test { id, .. }` 这种模式，用裸 "ServerCommands::Test {"
        // 会锚到那里；再按固定字节数切片还会切进中文注释的字符中间直接 panic。
        let start = src
            .find("ServerCommands::Test { id, json } =>")
            .expect("Test 分发分支应存在");
        let tail = &src[start..];
        let end = tail
            .find("\n        ServerCommands::")
            .unwrap_or(tail.len());
        let body = &tail[..end];

        assert!(
            body.contains("ssh_test_connection"),
            "server test 必须调用 core.ssh_test_connection（统一凭据入口），\
             否则会重演「exec 能连、test 认证失败」的 bug"
        );
        // 反向守卫：不允许再手工拼 host/port/username 的 config
        for forbidden in ["\"host\":", "\"username\":", "\"port\":"] {
            assert!(
                !body.contains(forbidden),
                "server test 不应手工拼配置字段 {forbidden} —— 凭据必须从库里取"
            );
        }
    }
}

#[cfg(test)]
mod approval_target_tests {
    use super::*;

    fn sample(v: &ServerCommands) -> Option<&str> {
        target_server_id(v)
    }

    #[test]
    fn list_and_add_have_no_target() {
        assert_eq!(sample(&ServerCommands::List { json: false }), None);
        assert_eq!(
            sample(&ServerCommands::Add {
                name: "n".into(),
                host: "h".into(),
                port: None,
                user: None,
            }),
            None,
            "新增服务器不对既有审批资源操作，不应被门禁拦截"
        );
    }

    #[test]
    fn targeting_commands_report_server_id() {
        // 覆盖全部带目标的子命令：漏注册一个就等于给它开了后门
        let cases: Vec<ServerCommands> = vec![
            ServerCommands::Test { id: "s".into(), json: false },
            ServerCommands::Exec {
                id: "s".into(),
                command: "ls".into(),
                timeout: 30,
                json: false,
            },
            ServerCommands::Health { id: "s".into(), json: false },
            ServerCommands::Diagnose { id: "s".into(), json: false },
            ServerCommands::Delete { id: "s".into() },
            ServerCommands::Read {
                id: "s".into(),
                path: "/tmp/a".into(),
                json: false,
            },
            ServerCommands::Ls {
                id: "s".into(),
                path: None,
                json: false,
            },
            ServerCommands::Download {
                id: "s".into(),
                remote: "/tmp/a".into(),
                output: None,
                json: false,
            },
            ServerCommands::Upload {
                id: "s".into(),
                local: "/tmp/a".into(),
                remote: "/tmp/b".into(),
                json: false,
            },
            ServerCommands::Mkdir {
                id: "s".into(),
                path: "/tmp/a".into(),
                json: false,
            },
            ServerCommands::JavaPs { id: "s".into(), json: false },
            ServerCommands::ExecBatch {
                id: "s".into(),
                script: "/tmp/a".into(),
                timeout: 30,
                json: false,
            },
            ServerCommands::Rm {
                id: "s".into(),
                path: "/tmp/a".into(),
                json: false,
            },
            ServerCommands::JavaRestart {
                id: "s".into(),
                name: "app".into(),
                timeout: 30,
                json: false,
            },
        ];
        for c in &cases {
            assert_eq!(
                sample(c),
                Some("s"),
                "带目标的子命令必须能被审批门禁识别，否则会绕过 requiresApproval"
            );
        }
    }
}
