use crate::output;
use crate::output::*;
use crate::runtime::CliRuntime;
use crate::types::*;
use anyhow::Result;
use supertool_core::db::cicd::CicdConfig;

pub async fn cmd_cicd(rt: &mut CliRuntime, action: &CicdCommands) -> Result<()> {
    check_connection(rt)?;
    match action {
        CicdCommands::List { json } => {
            let configs = rt
                .core
                .get_cicd_configs()
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if *json || rt.json_mode {
                print_json(&configs);
            } else {
                println!("\n  CI/CD 配置 ({}):", configs.len());
                // 按分组聚合
                let mut groups: Vec<(String, Vec<&CicdConfig>)> = Vec::new();
                for c in &configs {
                    let group_name = if !c.group_name.is_empty() {
                        &c.group_name
                    } else {
                        "未分组"
                    };
                    if let Some((_, items)) = groups.iter_mut().find(|(g, _)| g == group_name) {
                        items.push(c);
                    } else {
                        groups.push((group_name.to_string(), vec![c]));
                    }
                }
                for (group_name, items) in &groups {
                    println!("▸ {}", group_name);
                    for c in items {
                        println!("  {}  {}", c.id, c.name);
                    }
                    println!();
                }
            }
        }
        CicdCommands::Status { project_id, json } => {
            let configs = rt
                .core
                .get_cicd_configs()
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let config = configs.iter().find(|c| c.id == *project_id);
            if let Some(c) = config {
                if *json || rt.json_mode {
                    print_json(c);
                } else {
                    let name = if !c.name.is_empty() {
                        &c.name
                    } else if !c.group_name.is_empty() {
                        &c.group_name
                    } else {
                        "-"
                    };
                    let build_tool = c.build_tool.as_deref().unwrap_or("-");
                    let deploy_branch = &c.deploy_branch;
                    let deploy_path = &c.deploy_path;
                    let restart_script = &c.restart_script;
                    let last_deployed = c.last_deployed_at.as_deref().unwrap_or("-");
                    let server_count = c
                        .servers
                        .as_ref()
                        .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(s).ok())
                        .map(|v| v.len())
                        .unwrap_or(0);
                    println!("\n  CI/CD 配置详情:");
                    println!("  {}", "─".repeat(40));
                    println!(
                        "    名称: {}\n    构建工具: {}\n    部署分支: {}\n    部署路径: {}\n    重启脚本: {}\n    服务器数: {}\n    上次部署: {}",
                        name,
                        build_tool,
                        deploy_branch,
                        deploy_path,
                        restart_script,
                        server_count,
                        last_deployed
                    );
                    if !c.maven_profile.is_empty() {
                        println!("    Maven Profile: {}", c.maven_profile);
                    }
                    if c.lib_separate {
                        println!("    Lib 分离: 是");
                    }
                }
            } else {
                anyhow::bail!("未找到配置: {}（可用 stool cicd list 核对 id）", project_id);
            }
        }
        CicdCommands::Deploy {
            config_id,
            stream,
            watch,
            branch,
            environment,
            json,
        } => {
            rt.set_json(*json);
            if *stream && *watch {
                eprintln!("  ⚠️ --stream 和 --watch 互斥，同时指定时 --stream 优先");
            }
            if let Some(b) = branch {
                eprintln!("  🌿 使用分支: {}", b);
            }
            if let Some(e) = environment {
                if !e.is_empty() {
                    eprintln!("  🌐 使用环境: {}", e);
                }
            }

            let name = resolve_cicd_name(rt, config_id);
            // 进度输出到 stderr：JSON 模式下 stdout 必须保持纯净（只有最终结果一个对象），
            // 人类可读模式下同样走 stderr，避免与结果混流。
            // `--stream` 此前名不副实（旧实现内部 event_tx 恒为 None），现在真正生效。
            let show_progress = *stream || !rt.json_mode;

            // 与 GUI 共用 core_cicd::deploy_core：环境覆盖、并发队列、审批确认、
            // 部署日志落库全部走同一份实现（CLI 曾走另一条未下沉的旧路径，行为漂移）。
            // deploy_core 是异步非阻塞（立即返回 deployId），CLI 用 notification 回调
            // 作为完成信号阻塞等待，保持「一条命令跑完即知成败」的既有语义。
            let (done_tx, done_rx) = tokio::sync::oneshot::channel::<serde_json::Value>();
            let done_tx = std::sync::Arc::new(std::sync::Mutex::new(Some(done_tx)));

            let sink = supertool_core::commands_cicd::DeploySink {
                progress: show_progress.then(|| {
                    std::sync::Arc::new(
                        move |_deploy_id: &str, _config_id: &str, fields: serde_json::Value| {
                            print_deploy_progress(&fields);
                        },
                    ) as std::sync::Arc<dyn Fn(&str, &str, serde_json::Value) + Send + Sync>
                }),
                log_id_created: None,
                notification: Some(std::sync::Arc::new(move |payload: serde_json::Value| {
                    if let Ok(mut guard) = done_tx.lock() {
                        if let Some(tx) = guard.take() {
                            let _ = tx.send(payload);
                        }
                    }
                })),
                tray_notify: None,
            };

            let resp = supertool_core::commands_cicd::deploy_core(
                &rt.core,
                config_id.clone(),
                // CLI 无交互确认入口：approval 配置下由 deploy_core 返回 requiresApproval，
                // 这里转成 exit 3 引导用户去 GUI（与一致前的行为保持）
                None,
                branch.clone(),
                environment.clone().filter(|s| !s.is_empty()),
                sink,
            )
            .await
            .map_err(|e| anyhow::anyhow!("{}", e))?;

            // 审批拦截：deploy_core 在 requiresApproval 时不会真正启动部署，直接返回
            if resp.get("requiresApproval").and_then(|v| v.as_bool()) == Some(true) {
                return Err(output::fail(
                    output::EXIT_UNAUTHORIZED,
                    format!("配置「{}」已开启部署审核，请在 GUI 中手动确认部署", name),
                ));
            }

            // 等待部署结束（deploy_core 已 spawn 后台任务，立即返回的是「已启动」）
            let final_payload = match done_rx.await {
                Ok(p) => p,
                Err(_) => {
                    // 发送端被丢弃：说明后台任务异常结束（panic 或 runtime 关闭）
                    anyhow::bail!("部署任务异常结束，未收到完成通知（可用 stool cicd logs {} 查看日志）", config_id);
                }
            };

            let success = final_payload.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
            let cancelled = final_payload.get("cancelled").and_then(|v| v.as_bool()).unwrap_or(false);
            let error = final_payload.get("error").and_then(|v| v.as_str()).unwrap_or("");
            let deploy_id = final_payload
                .get("deployLogId")
                .and_then(|v| v.as_str())
                .unwrap_or("");

            // 日志文件路径从部署历史取：完成通知 payload 不含该字段，
            // 而旧的 CLI JSON 输出带 logFilePath，脚本/AI 会读它，这里保持字段兼容。
            let log_path = rt
                .core
                .get_deploy_logs_by_config(config_id, 1)
                .ok()
                .and_then(|logs| logs.into_iter().next())
                .filter(|l| l.id == deploy_id)
                .and_then(|l| l.log_file_path)
                .unwrap_or_default();

            if *watch && !rt.json_mode {
                // --watch 保留：语义已由上面的阻塞等待覆盖，这里仅提示兼容
                eprintln!("  ℹ️ --watch 已无需指定（CLI 默认等待部署完成）");
            }

            if rt.json_mode {
                // stdout 只出最终结果一个 JSON 对象；字段保持与旧版一致（deployId/logFilePath 不可少）
                print_json(&serde_json::json!({
                    "success": success && !cancelled,
                    "cancelled": cancelled,
                    "configId": config_id,
                    "configName": name,
                    "deployId": deploy_id,
                    "logFilePath": log_path,
                    "error": if error.is_empty() { serde_json::Value::Null } else { serde_json::json!(error) },
                }));
            }
            if cancelled {
                return Err(output::fail(
                    output::EXIT_BUSINESS,
                    format!("部署已取消: {}", name),
                ));
            }
            if !success {
                anyhow::bail!("部署失败: {}", if error.is_empty() { "未知错误" } else { error });
            }
            if !rt.json_mode {
                print_success(&format!(
                    "部署完成: {} (ID: {}){}",
                    name,
                    deploy_id,
                    if log_path.is_empty() {
                        String::new()
                    } else {
                        format!("\n日志: {}", log_path)
                    }
                ));
            }
        }
        CicdCommands::Logs {
            config_id,
            limit,
            json,
        } => {
            rt.set_json(*json);
            let logs = rt
                .core
                .get_deploy_logs_by_config(config_id, *limit as i64)
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if rt.json_mode {
                print_json(&logs);
            } else {
                println!("  部署日志 ({} 条):", logs.len());
                for l in &logs {
                    println!("    {} {}", l.start_time, l.status);
                }
            }
        }
        CicdCommands::StepLogs {
            deploy_log_id,
            json,
        } => {
            let step_logs = rt
                .core
                .get_deploy_step_logs(deploy_log_id)
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if *json || rt.json_mode {
                print_json(&step_logs);
            } else {
                if !step_logs.is_empty() {
                    println!("\n  部署步骤日志: {}", deploy_log_id);
                    println!("  {}", "─".repeat(60));
                    for step in &step_logs {
                        let icon = match step.status.as_str() {
                            "success" => "✅",
                            "failed" => "❌",
                            _ => "⏳",
                        };
                        println!("  {} {}", icon, step.stage);
                        if let Some(ref msg) = step.message {
                            if !msg.trim().is_empty() {
                                for line in msg.lines().take(10) {
                                    println!("    {}", line);
                                }
                            }
                        }
                    }
                } else {
                    println!("  无步骤日志");
                }
            }
        }
        CicdCommands::Rollback {
            config_id,
            deploy_log_id,
            json,
        } => {
            check_cicd_approval(rt, config_id)?;
            rt.set_json(*json);
            let resp = rt
                .core
                .cicd_rollback(config_id, deploy_log_id)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp.get("success").and_then(|v| v.as_bool()) == Some(true) {
                let name = resolve_cicd_name(rt, config_id);
                if rt.json_mode {
                    print_json(&resp);
                } else {
                    print_success(&format!("回滚成功: {} → 版本 {}", name, deploy_log_id));
                }
            } else {
                let errors = resp
                    .get("errors")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let error_msgs: Vec<String> = errors
                    .iter()
                    .filter_map(|e| e.as_str().map(|s| s.to_string()))
                    .collect();
                if error_msgs.is_empty() {
                    anyhow::bail!("回滚失败: 未知错误");
                } else {
                    anyhow::bail!("回滚部分失败: {}", error_msgs.join("; "));
                }
            }
        }
        CicdCommands::Cancel { config_id, json } => {
            check_cicd_approval(rt, config_id)?;
            rt.set_json(*json);
            // Get latest running deploy for this config
            let history = rt
                .core
                .get_deploy_history_by_config(config_id, 1)
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let deploy_log_id = history
                .first()
                .filter(|h| h.status == "running" || h.status == "pending")
                .map(|h| h.id.clone())
                .ok_or_else(|| anyhow::anyhow!("未找到正在进行的部署"))?;
            let resp = rt
                .core
                .cicd_cancel_deploy(&deploy_log_id)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if resp.get("success").and_then(|v| v.as_bool()) == Some(true) {
                let name = resolve_cicd_name(rt, config_id);
                if rt.json_mode {
                    print_json(&resp);
                } else {
                    print_success(&format!("部署已取消: {} ({})", name, config_id));
                }
            } else {
                anyhow::bail!(
                    "取消失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
        CicdCommands::Modules { config_id, json } => {
            let modules = rt
                .core
                .get_deploy_modules(config_id)
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if *json || rt.json_mode {
                print_json(&modules);
            } else {
                println!("  部署模块 ({}):", modules.len());
                for m in &modules {
                    println!(
                        "    {} → {}",
                        m.module_name,
                        m.deploy_path.as_deref().unwrap_or("")
                    );
                }
            }
        }
        CicdCommands::History {
            config_id,
            limit,
            status,
            json,
        } => {
            let history = rt
                .core
                .get_deploy_history_by_config(config_id, *limit as i64)
                .map_err(|e| anyhow::anyhow!("{}", e))?;

            // Filter by status if specified
            let filtered: Vec<&supertool_core::db::cicd::DeployLog> = if let Some(s) = status {
                history.iter().filter(|h| h.status == *s).collect()
            } else {
                history.iter().collect()
            };

            if *json || rt.json_mode {
                print_json(&filtered);
            } else if filtered.is_empty() {
                println!("  无部署记录");
            } else {
                println!("  部署历史 ({} 条):", filtered.len());
                for h in filtered {
                    let deploy_id = &h.id;
                    let status_val = &h.status;
                    let icon = match status_val.as_str() {
                        "success" => "✅",
                        "failed" => "❌",
                        "cancelled" => "⛔",
                        _ => "⏳",
                    };
                    // 回滚标记在 errorMessage（"rolled-back:..."），有则加 ↩️
                    let rolled = h
                        .error_message
                        .as_deref()
                        .map(|m| m.contains("rolled-back:"))
                        .unwrap_or(false);
                    let deployed = h.start_time.get(..16).unwrap_or("");
                    let triggered = if h.triggered_by.is_empty() {
                        "manual"
                    } else {
                        &h.triggered_by
                    };
                    println!(
                        "    {} {}{} {} by {} ({})",
                        deploy_id,
                        icon,
                        if rolled { " ↩️" } else { "" },
                        status_val,
                        triggered,
                        deployed
                    );
                }
            }
        }
        CicdCommands::Tools { scan_path, json } => {
            // Detect installed build tools
            let tools = rt.core.detect_tools();
            let tool_paths = rt.core.detect_tool_paths();
            let sdk_versions = rt.core.detect_sdk_versions();

            let mut output = serde_json::json!({
                "tools": tools,
                "toolPaths": tool_paths,
                "sdkVersions": sdk_versions,
            });

            // Optionally scan a project path for modules
            if let Some(path) = scan_path {
                let scan_result = rt.core.scan_project_modules(path);
                output["projectScan"] = scan_result;
            }

            if *json || rt.json_mode {
                print_json(&output);
            } else {
                println!("\n  🔧 构建工具检测:");
                println!("  {}", "─".repeat(50));
                println!("  工具状态:");
                for (name, info) in &tools {
                    let icon = if info.available { "✅" } else { "❌" };
                    let version = info.version.as_deref().unwrap_or("-");
                    let path = info.path.as_deref().unwrap_or("");
                    println!("    {} {:<10} {:<16} {}", icon, name, version, path);
                }
                println!();
                println!("  工具路径:");
                println!("    JAVA_HOME  : {}", tool_paths.java_home);
                println!("    MAVEN_HOME : {}", tool_paths.maven_home);
                println!("    NODE_HOME  : {}", tool_paths.node_home);
                if !tool_paths.npm_home.is_empty() {
                    println!("    NPM_HOME   : {}", tool_paths.npm_home);
                }
                if !tool_paths.pnpm_home.is_empty() {
                    println!("    PNPM_HOME  : {}", tool_paths.pnpm_home);
                }
                if !tool_paths.yarn_home.is_empty() {
                    println!("    YARN_HOME  : {}", tool_paths.yarn_home);
                }

                // Print SDK versions
                if let Some(sdk_obj) = sdk_versions.as_object() {
                    println!();
                    println!("  SDK 版本:");
                    for (sdk_name, versions) in sdk_obj {
                        if let Some(ver_arr) = versions.as_array() {
                            let installed: Vec<String> = ver_arr
                                .iter()
                                .filter_map(|v| {
                                    if v.get("installed").and_then(|i| i.as_bool()) == Some(true) {
                                        v.get("version")
                                            .and_then(|ver| ver.as_str())
                                            .map(|s| s.to_string())
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            if installed.is_empty() {
                                println!("    {:<10} (无已安装版本)", sdk_name);
                            } else {
                                println!("    {:<10} {}", sdk_name, installed.join(", "));
                            }
                        }
                    }
                }

                // Print project scan results
                if let Some(scan) = output.get("projectScan") {
                    println!();
                    println!("  项目扫描:");
                    // ★ 只能读 core **真的返回**的东西。
                    //
                    // `scan_project_modules`（core/src/logic/cicd_tools.rs）
                    // 返回的是 `{success, modules: [{name, path, type, children}]}`
                    // —— **没有** `hasPomXml` / `hasBuildGradle` / `hasPackageJson`
                    // 这三个键。原先读它们 → 全部 `unwrap_or(false)` →
                    // **三个恒显示 ❌**，即使仓库里明明有 package.json：
                    //
                    //     $ stool cicd tools --scan-path <有 package.json 的仓库>
                    //       pom.xml: ❌ | build.gradle: ❌ | package.json: ❌
                    //
                    // 改为**从 modules 的 type 推导**（core 已判定：
                    // npm / maven / gradle …），这才是真实依据。
                    let shapes: Vec<String> = scan
                        .get("modules")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|m| m.get("type").and_then(|t| t.as_str()))
                                .map(|t| t.to_ascii_lowercase())
                                .collect()
                        })
                        .unwrap_or_default();
                    let has_pom = shapes.iter().any(|t| t.contains("maven") || t.contains("pom"));
                    let has_gradle = shapes.iter().any(|t| t.contains("gradle"));
                    let has_pkg = shapes
                        .iter()
                        .any(|t| t.contains("npm") || t.contains("node") || t.contains("pnpm") || t.contains("yarn"));
                    println!(
                        "    pom.xml: {} | build.gradle: {} | package.json: {}",
                        if has_pom { "✅" } else { "❌" },
                        if has_gradle { "✅" } else { "❌" },
                        if has_pkg { "✅" } else { "❌" }
                    );
                    if let Some(modules) = scan.get("modules").and_then(|v| v.as_array()) {
                        if !modules.is_empty() {
                            println!("    模块 ({}):", modules.len());
                            for m in modules {
                                let mname = m
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let mpath = m
                                    .get("path")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                println!("      {} ({})", mname, mpath);
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Check connection by attempting a simple DB read
fn check_connection(rt: &CliRuntime) -> Result<()> {
    let result = rt.core.db_read(|conn| {
        conn.prepare("SELECT 1")
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
    if result.is_err() {
        anyhow::bail!("无法连接到 SuperTool 数据库\n请确保数据目录存在且数据库文件未损坏。");
    }
    Ok(())
}

/// 生产环境护栏：CICD 配置开启审批（requiresApproval=true）时，CLI 禁止执行部署/回滚/取消等变更操作。
/// 命中返回 exit code 3（未授权），供 AI/脚本识别后转 GUI。
fn check_cicd_approval(rt: &CliRuntime, config_id: &str) -> Result<(), anyhow::Error> {
    let configs = match rt.core.get_cicd_configs() {
        Ok(c) => c,
        Err(e) => return Err(anyhow::anyhow!("{}", e)),
    };
    if let Some(c) = configs.iter().find(|c| c.id == config_id) {
        if c.requires_approval {
            let name = if c.name.is_empty() { config_id } else { &c.name };
            return Err(output::fail(
                output::EXIT_UNAUTHORIZED,
                format!(
                    "配置「{}」已开启审批（生产环境），CLI 禁止操作。请在 GUI 中操作。",
                    name
                ),
            ));
        }
    }
    Ok(())
}

fn resolve_cicd_name(rt: &CliRuntime, config_id: &str) -> String {
    let configs = match rt.core.get_cicd_configs() {
        Ok(c) => c,
        Err(_) => return config_id.to_string(),
    };
    configs
        .iter()
        .find(|c| c.id == config_id)
        .map(|c| c.name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| config_id.to_string())
}

/// 把部署进度事件打到 stderr（stdout 留给最终结果，JSON 模式下 stdout 必须是单个纯 JSON）。
///
/// payload 形态与桌面端 `deploy-progress` 事件完全一致（同一个 sink 出口）：
/// - 普通事件：`{stage, status, message, progress?}`
/// - 攒批事件：`{stage:"batch", status:"lines", lines:[{stage,status,message}]}`
///   （后端已按 200ms 攒批，CLI 直接顺序展开即可，无需再节流）
fn print_deploy_progress(fields: &serde_json::Value) {
    // 攒批事件：拼成一个字符串一次性写出——回调在 tokio worker 线程执行，
    // 逐行多次 eprintln 会与其他事件交错，导致日志行错位
    if fields.get("stage").and_then(|v| v.as_str()) == Some("batch") {
        if let Some(lines) = fields.get("lines").and_then(|v| v.as_array()) {
            let mut buf = String::new();
            for line in lines {
                let msg = line.get("message").and_then(|v| v.as_str()).unwrap_or("");
                if !msg.trim().is_empty() {
                    buf.push_str("    ");
                    buf.push_str(msg);
                    buf.push('\n');
                }
            }
            if !buf.is_empty() {
                eprint!("{}", buf);
            }
        }
        return;
    }

    let stage = fields.get("stage").and_then(|v| v.as_str()).unwrap_or("");
    let status = fields.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let message = fields.get("message").and_then(|v| v.as_str()).unwrap_or("");
    if message.trim().is_empty() {
        return;
    }
    let progress = fields.get("progress").and_then(|v| v.as_i64());
    let prefix = match status {
        "error" | "failed" => "  ❌",
        "success" => "  ✅",
        "warning" => "  ⚠️ ",
        _ => "  ▸",
    };
    match (stage, progress) {
        // 阶段状态行带百分比，便于长构建判断进度
        (s, Some(p)) if !s.is_empty() && s != "info" => {
            eprintln!("{} [{:>3}%] {}", prefix, p, message)
        }
        (s, _) if !s.is_empty() && s != "info" => eprintln!("{} [{}] {}", prefix, s, message),
        _ => eprintln!("{} {}", prefix, message),
    }
}
