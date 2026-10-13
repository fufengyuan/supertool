use crate::output::{print_error, print_json, print_success};
use crate::output;
use crate::runtime::CliRuntime;
use anyhow::{Result, anyhow};


pub async fn cmd_nginx(
    runtime: &mut CliRuntime,
    action: &crate::types::NginxCommands,
) -> Result<()> {
    use crate::types::NginxCommands;
    match action {
        NginxCommands::List { json } => {
            let resp = runtime
                .core
                .get_all_nginx_presets()
                .await
                .map_err(|e| anyhow!(e))?;
            let data = serde_json::to_value(&resp.data.unwrap_or_default()).unwrap_or_default();
            if *json || runtime.json_mode {
                print_json(&data);
            } else {
                print_nginx_list(&data);
            }
        }
        NginxCommands::Add {
            name,
            server_id,
            config_path,
            content,
        } => {
            let now = chrono::Utc::now().to_rfc3339();
            let preset = supertool_core::db::nginx::NginxPreset {
                id: String::new(),
                name: name.clone(),
                server_id: server_id.clone().unwrap_or_default(),
                config_path: config_path.clone().unwrap_or_default(),
                description: content.clone().unwrap_or_default(),
                group_name: String::new(),
                is_active: false,
                created_at: now.clone(),
                updated_at: now,
            };
            let resp = runtime
                .core
                .add_nginx_preset(preset)
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                print_success(&format!("Nginx 预设已添加: {}", name));
            } else {
                print_error(&format!("添加失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Update {
            id,
            name,
            server_id,
            config_path,
        } => {
            let resp = runtime
                .core
                .update_nginx_preset(supertool_core::db::nginx::NginxPreset {
                    id: id.clone(),
                    name: name.clone().unwrap_or_default(),
                    server_id: server_id.clone().unwrap_or_default(),
                    config_path: config_path.clone().unwrap_or_default(),
                    description: String::new(),
                    group_name: String::new(),
                    is_active: false,
                    created_at: String::new(),
                    updated_at: String::new(),
                })
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                print_success("Nginx 预设已更新");
            } else {
                print_error(&format!("更新失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Delete { id } => {
            let resp = runtime
                .core
                .delete_nginx_preset(id)
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                print_success("Nginx 预设已删除");
            } else {
                print_error(&format!("删除失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Fetch {
            server_id,
            config_path,
            json,
        } => {

            let resp = runtime
                .core
                .fetch_nginx_config(server_id, config_path)
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                if runtime.json_mode {
                    print_json(&serde_json::json!({
                        "ok": true,
                        "serverId": server_id,
                        "configPath": config_path,
                        "content": resp.data.unwrap_or_default(),
                    }));
                } else if let Some(content) = resp.data {
                    println!("{}", content);
                }
            } else {
                print_error(&format!("拉取失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Test {
            server_id,
            config_path,
            json,
        } => {

            let resp = runtime
                .core
                .test_nginx_config(server_id, config_path)
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                if runtime.json_mode {
                    print_json(&serde_json::json!({"ok": true, "serverId": server_id, "configPath": config_path}));
                } else {
                    print_success("Nginx 配置测试通过");
                }
            } else {
                print_error(&format!("测试失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Deploy {
            server_id,
            config_path,
            content,
            json,
        } => {

            runtime.set_json(*json);
            // 生产环境护栏：nginx 模块级审批开关（GUI Nginx 页面「部署需审批」）
            // 开启后 CLI 禁止部署（fetch/test 只读不受限），AI 需提示用户到 GUI 部署
            let approval: serde_json::Value = runtime
                .core
                .get_setting("nginx_requires_approval")
                .await
                .map_err(|e| anyhow!(e))?;
            let approval_enabled = approval.as_str().map(|s| s == "true").unwrap_or(false);
            if approval_enabled {
                return Err(output::fail(
                    output::EXIT_UNAUTHORIZED,
                    "Nginx 已开启部署审批（生产环境），CLI 禁止部署。请在 GUI 中操作。",
                ));
            }

            // 服务器级审批（servers.requiresApproval）：与上面的模块级开关是两个独立层次。
            // 只查模块级会让「已标记为生产」的服务器仍被 CLI 写入（2026-10 实际发生过）。
            crate::commands::server::check_server_approval(runtime, server_id).await?;
            let resp = runtime
                .core
                .deploy_nginx_config(server_id, config_path, content, None)
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                if runtime.json_mode {
                    print_json(&serde_json::json!({"ok": true, "serverId": server_id, "configPath": config_path}));
                } else {
                    print_success("Nginx 配置已部署");
                }
            } else {
                print_error(&format!("部署失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Versions { preset_id, json } => {
            let resp = runtime
                .core
                .get_nginx_config_versions(preset_id)
                .await
                .map_err(|e| anyhow!(e))?;
            let data = serde_json::to_value(&resp.data.unwrap_or_default()).unwrap_or_default();
            if *json || runtime.json_mode {
                print_json(&data);
            } else {
                print_nginx_versions(&data);
            }
        }
        NginxCommands::Sync {
            preset_id,
            content,
            json,
        } => {
            runtime.set_json(*json);
            // 与 deploy 相同的生产护栏：同步会写入多台服务器，绝不能绕过审批
            let approval: serde_json::Value = runtime
                .core
                .get_setting("nginx_requires_approval")
                .await
                .map_err(|e| anyhow!(e))?;
            let approval_enabled = approval.as_str().map(|s| s == "true").unwrap_or(false);
            if approval_enabled {
                return Err(output::fail(
                    output::EXIT_UNAUTHORIZED,
                    "Nginx 已开启部署审批（生产环境），CLI 禁止同步。请在 GUI 中操作。",
                ));
            }

            // 服务器级审批：sync 会写入**多台**服务器，必须先把所有目标逐个检查完，
            // 任一台需审批就整体拒绝——否则会出现「部署了一半」的中间状态。
            // 用 core 的 resolve_sync_targets 取目标，确保与实际部署的集合一致。
            {
                let targets = runtime
                    .core
                    .resolve_sync_targets(preset_id)
                    .map_err(|e| anyhow!(e))?;
                for (sid, _path) in &targets {
                    crate::commands::server::check_server_approval(runtime, sid).await?;
                }
            }

            // 未显式传内容时，用该预设的最新版本内容（与 GUI「生成并同步」语义对齐）
            let body = match content {
                Some(c) => c.clone(),
                None => {
                    let vers = runtime
                        .core
                        .get_nginx_config_versions(preset_id)
                        .await
                        .map_err(|e| anyhow!(e))?;
                    let v = vers.data.unwrap_or_default();
                    let latest = v
                        .iter()
                        .find(|x| x.is_current)
                        .or_else(|| v.first())
                        .map(|x| x.content.clone())
                        .unwrap_or_default();
                    if latest.is_empty() {
                        return Err(output::fail(
                            output::EXIT_BUSINESS,
                            "该预设暂无已生成的配置内容，请先用 --content 指定或先在 GUI 生成。",
                        ));
                    }
                    latest
                }
            };

            let resp = runtime
                .core
                .sync_nginx_preset_to_servers(preset_id, &body, None)
                .await
                .map_err(|e| anyhow!(e))?;
            if !resp.success {
                print_error(&format!("同步失败: {}", resp.error.unwrap_or_default()));
                return Ok(());
            }
            let data = resp.data.unwrap_or_default();
            if *json || runtime.json_mode {
                print_json(&data);
            } else {
                let total = data.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
                let ok = data.get("succeeded").and_then(|v| v.as_u64()).unwrap_or(0);
                let failed = data.get("failed").and_then(|v| v.as_u64()).unwrap_or(0);
                print_success(&format!("同步完成：成功 {}/{}，失败 {}", ok, total, failed));
                if let Some(arr) = data.get("results").and_then(|v| v.as_array()) {
                    for r in arr {
                        let sid = r.get("serverId").and_then(|v| v.as_str()).unwrap_or("-");
                        let ok = r.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
                        let msg = r
                            .get("message")
                            .or_else(|| r.get("error"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if ok {
                            println!("  \x1b[32m✓\x1b[0m {} {}", sid, msg);
                        } else {
                            println!("  \x1b[31m✗\x1b[0m {} {}", sid, msg);
                        }
                    }
                }
            }
        }
        NginxCommands::Targets { preset_id, set, json } => {
            runtime.set_json(*json);
            if let Some(list) = set {
                let ids: Vec<String> = list
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let now = chrono::Local::now().to_rfc3339();
                let targets: Vec<supertool_core::db::nginx::NginxPresetTarget> = ids
                    .iter()
                    .enumerate()
                    .map(|(i, sid)| supertool_core::db::nginx::NginxPresetTarget {
                        id: String::new(),
                        preset_id: preset_id.clone(),
                        server_id: sid.clone(),
                        config_path: String::new(),
                        sort: i as i64,
                        created_at: now.clone(),
                    })
                    .collect();
                let resp = runtime
                    .core
                    .set_nginx_preset_targets(preset_id, targets)
                    .await
                    .map_err(|e| anyhow!(e))?;
                if resp.success {
                    print_success(&format!("已设置 {} 个同步目标", ids.len()));
                } else {
                    print_error(&format!("设置失败: {}", resp.error.unwrap_or_default()));
                }
            } else {
                let resp = runtime
                    .core
                    .get_nginx_preset_targets(preset_id)
                    .await
                    .map_err(|e| anyhow!(e))?;
                let data = serde_json::to_value(&resp.data.unwrap_or_default()).unwrap_or_default();
                if *json || runtime.json_mode {
                    print_json(&data);
                } else if let Some(arr) = data.as_array() {
                    if arr.is_empty() {
                        println!("该预设暂无额外同步目标（仅部署到其绑定的服务器）");
                    } else {
                        println!("\x1b[1;36m{:<4} {:<24} {}\x1b[0m", "#", "服务器 ID", "配置路径");
                        for (i, t) in arr.iter().enumerate() {
                            let sid = t.get("serverId").and_then(|v| v.as_str()).unwrap_or("-");
                            let p = t.get("configPath").and_then(|v| v.as_str()).unwrap_or("(跟随预设)");
                            println!("{:<4} {:<24} {}", i + 1, sid, p);
                        }
                    }
                }
            }
        }
        NginxCommands::Issue { cert_id, json } => {
            runtime.set_json(*json);
            // 服务器级审批门禁（与 Deploy 同源，见 cli/src/commands/server.rs）。
            //
            // 签发会在目标机上执行 acme.sh 并写入证书文件 —— 属**远程写操作**。
            // 此前只有 Deploy/Sync 有这道检查，Issue/Renew 连服务器级都没查，
            // 于是「已标记为生产」的服务器仍可被 CLI 操作（与 2026-10 那次
            // 生产事故同型）。
            //
            // 刻意**不查**模块级 `nginx_requires_approval`：那个开关的语义是
            // 「部署审批」，证书签发是另一类操作；把两者绑死会让用户无法在
            // 允许 CLI 签名的同时限制部署。
            //
            // 也**不影响自动续签**：定时任务在 Tauri 进程内直调 core
            // （tauri/src/acme_renew.rs），不经 CLI 层。
            let target = runtime
                .core
                .cert_target_server_id(cert_id)
                .await
                .map_err(|e| anyhow!(e))?;
            crate::commands::server::check_server_approval(runtime, &target).await?;
            let resp = runtime
                .core
                .issue_nginx_cert(cert_id)
                .await
                .map_err(|e| anyhow!(e))?;
            let data = serde_json::to_value(&resp.data.unwrap_or_default()).unwrap_or_default();
            if *json || runtime.json_mode {
                print_json(&serde_json::json!({
                    "ok": resp.success,
                    "error": resp.error,
                    "data": data,
                }));
            } else if resp.success {
                print_success("证书申请成功");
                if let Some(p) = data.get("pem").and_then(|v| v.as_str()) {
                    println!("  PEM: {}", p);
                }
                if let Some(k) = data.get("key").and_then(|v| v.as_str()) {
                    println!("  Key: {}", k);
                }
            } else {
                print_error(&format!("申请失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::Renew { cert_id, json } => {
            runtime.set_json(*json);
            // 同 Issue：手动续签也是远程写（执行 acme.sh --renew 并落盘证书）。
            // 自动续签走 Tauri 内的定时循环，不经过这里，因此证书过期风险
            // 不受本门禁影响。
            let target = runtime
                .core
                .cert_target_server_id(cert_id)
                .await
                .map_err(|e| anyhow!(e))?;
            crate::commands::server::check_server_approval(runtime, &target).await?;
            let resp = runtime
                .core
                .renew_nginx_cert(cert_id)
                .await
                .map_err(|e| anyhow!(e))?;
            let data = serde_json::to_value(&resp.data.unwrap_or_default()).unwrap_or_default();
            if *json || runtime.json_mode {
                print_json(&serde_json::json!({
                    "ok": resp.success,
                    "error": resp.error,
                    "data": data,
                }));
            } else if resp.success {
                print_success("证书续签成功");
            } else {
                print_error(&format!("续签失败: {}", resp.error.unwrap_or_default()));
            }
        }
        NginxCommands::AcmeCheck { server_id, json } => {
            runtime.set_json(*json);
            let resp = runtime
                .core
                .detect_acme_sh(server_id)
                .await
                .map_err(|e| anyhow!(e))?;
            if resp.success {
                let path = resp.data.unwrap_or_default();
                if *json || runtime.json_mode {
                    print_json(&serde_json::json!({"ok": true, "serverId": server_id, "acmeSh": path}));
                } else {
                    print_success(&format!("acme.sh 可用: {}", path));
                }
            } else {
                print_error(&resp.error.unwrap_or_else(|| "未找到 acme.sh".to_string()));
            }
        }
    }
    Ok(())
}

fn print_nginx_list(result: &serde_json::Value) {
    if let Some(arr) = result.as_array() {
        if arr.is_empty() {
            println!("暂无 Nginx 配置预设");
            return;
        }
        println!(
            "\x1b[1;36m{:<4} {:<20} {:<15} {}\x1b[0m",
            "#", "名称", "服务器", "配置路径"
        );
        for (i, p) in arr.iter().enumerate() {
            let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let server = p.get("serverId").and_then(|v| v.as_str()).unwrap_or("-");
            let path = p.get("configPath").and_then(|v| v.as_str()).unwrap_or("-");
            println!("{:<4} {:<20} {:<15} {}", i + 1, name, server, path);
        }
    }
}

fn print_nginx_versions(result: &serde_json::Value) {
    if let Some(arr) = result.as_array() {
        if arr.is_empty() {
            println!("暂无版本历史");
            return;
        }
        for (i, v) in arr.iter().enumerate() {
            let version = v.get("version").and_then(|v| v.as_str()).unwrap_or("");
            let date = v.get("createdAt").and_then(|v| v.as_str()).unwrap_or("");
            let is_active = v
                .get("isCurrent")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let marker = if is_active {
                " \x1b[32m[当前]\x1b[0m"
            } else {
                ""
            };
            println!("{}  {}  {}{}", i + 1, version, date, marker);
        }
    }
}
