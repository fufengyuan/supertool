use crate::approval;
use crate::output;
use crate::output::*;
use crate::runtime::CliRuntime;
use crate::types::*;
use anyhow::Result;
use supertool_core::db::cicd::CicdConfig;

pub async fn cmd_cicd(rt: &mut CliRuntime, action: &CicdCommands) -> Result<()> {
    check_connection(rt)?;
    match action {
        CicdCommands::List {
            json,
            filter,
            group,
            verbose,
            out,
        } => {
            let configs = rt
                .core
                .get_cicd_configs()
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            // 审批配置不出现在 CLI 列表（开关语义：只能从 GUI 操作）
            let (configs, hidden) =
                approval::split_visible(configs, |c: &CicdConfig| c.requires_approval);
            approval::hint_hidden(approval::KIND_CICD, hidden);
            let total = configs.len();
            // 先建行视图再过滤：行视图只用 5 个字段，过滤/分组因此可以脱离
            // CicdConfig 单测（见文末 cicd_target_guard_tests）。
            let rows_all: Vec<ListRow> = configs.iter().map(list_row).collect();
            let picked = filter_indices(&rows_all, filter.as_deref(), group.as_deref());
            let shown = picked.len();
            let picked_json: Vec<&CicdConfig> = picked.iter().map(|i| &configs[*i]).collect();
            let filtered = filter.is_some() || group.is_some();

            // ★ `-j` 落盘 + 规模回显。
            //
            //   2026-10 真实翻车：`stool cicd list -j | head -200` 把 60KB 的 JSON
            //   截成半截 → parse 失败 → 被当成「列表里没有这个条目」→ 拿错 id 去部署。
            //   stdout 一旦被管道截断，调用方**无法自证完整**，所以：
            //   ① 每次都在 stderr 报真实条数/字节数（stderr 不受 head 影响）；
            //   ② 提供 --out 落盘，事后可用 `jq length` 与条数对账。
            if let Some(path) = out {
                let bytes = write_json_file(path, &serde_json::json!({"ok": true, "data": &picked_json}))?;
                eprintln!(
                    "  ✓ JSON 已写入 {}（{} 条 / {} 字节；全量 {} 条）—— 可用它核对条数：jq '.data|length' {}",
                    path, shown, bytes, total, path
                );
            }

            if *json || rt.json_mode {
                if out.is_none() {
                    print_json(&picked_json);
                    eprintln!(
                        "  ℹ️ JSON 输出 {} 条（全量 {} 条）。管道截断会让 parse 失败，别用 head 截 JSON；需要可校验副本请加 --out <文件>",
                        shown, total
                    );
                }
                warn_if_filtered_empty(shown, total, filtered);
            } else {
                let scope = if filtered {
                    format!("显示 {} / 共 {}", shown, total)
                } else {
                    total.to_string()
                };
                println!("\n  CI/CD 配置 ({}):", scope);
                let rows: Vec<ListRow> = picked.iter().map(|i| rows_all[*i].clone()).collect();
                let grouped = group_and_sort(rows);
                for (group_name, items) in &grouped {
                    println!("▸ {} ({})", group_name, items.len());
                    for r in items {
                        println!("  {}  {}", r.id, display_or_unnamed(&r.name));
                        if *verbose {
                            println!(
                                "       本地: {}   分支: {}",
                                if r.local_path.is_empty() { "-" } else { r.local_path.as_str() },
                                if r.branch.is_empty() { "-" } else { r.branch.as_str() }
                            );
                        }
                    }
                    println!();
                }
                // ★ 末尾再报一次总数。头部数字在 `| head -N` 下能存活，但
                //   **分组数**不能；一行「共 N 条 / M 组」让调用方能把
                //   「我看到几条」与「真实几条」对上，而不是凭印象下结论。
                println!(
                    "  共 {} 条，{} 个分组{}",
                    shown,
                    grouped.len(),
                    if filtered {
                        format!("（全量 {} 条，当前为过滤结果）", total)
                    } else {
                        String::new()
                    }
                );
                warn_if_filtered_empty(shown, total, filtered);
            }
        }
        CicdCommands::Status { project_id, json } => {
            // 该子命令实际参数是配置 id —— 审批配置同样不允许从 CLI 查看
            check_cicd_approval(rt, project_id)?;
            let configs = rt
                .core
                .get_cicd_configs()
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let config = configs.iter().find(|c| c.id == *project_id);
            if let Some(c) = config {
                if *json || rt.json_mode {
                    print_json(c);
                } else {
                    let server_names = load_server_names(rt).await;
                    print!("{}", status_lines(c, &server_names));
                }
            } else {
                // 找不到时给候选 id，而不是让调用方回去猜
                anyhow::bail!(
                    "未找到配置: {}{}",
                    project_id,
                    similar_hint(&configs, project_id)
                );
            }
        }
        CicdCommands::Deploy {
            config_id,
            stream,
            watch,
            branch,
            environment,
            expect_name,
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

            // ★ 部署前置回显 + 名称断言（2026-10-15 真实翻车换来的）
            //
            //   调用方把 1700000000002「mall-server」当成了
            //   1700000000001「seller-mall-server」—— 名字近似、仓库完全不同。
            //   当时**也跑过** `stool cicd status`，但 status 不显示 localPath /
            //   repoUrl，于是「仓库指错了」这个决定性事实根本看不见。
            //
            //   所以：① 发起前把「id/名称/本地路径/仓库/分支/目标服务器」打到 stderr，
            //   ② 允许用 `--expect-name` 断言名称，不符直接 exit 2 拒绝 ——
            //      **一条部署记录都不建**，而不是部署到错仓库后让人去回滚。
            let configs = rt
                .core
                .get_cicd_configs()
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let Some(cfg) = configs.iter().find(|c| c.id == *config_id) else {
                anyhow::bail!(
                    "未找到配置: {}{}",
                    config_id,
                    similar_hint(&configs, config_id)
                );
            };
            if let Some(expect) = expect_name.as_deref() {
                if !name_matches(&cfg.name, expect) {
                    return Err(target_mismatch_error(&configs, cfg, expect));
                }
            }
            let server_names = load_server_names(rt).await;
            let name = if cfg.name.trim().is_empty() {
                config_id.clone()
            } else {
                cfg.name.clone()
            };
            // JSON 模式下不回显（stdout 只有最终对象、stderr 留给进度事件），
            // 四要素随最终 JSON 一起返回，机器调用方照样能核对。
            if !rt.json_mode {
                eprint!(
                    "{}",
                    deploy_target_lines(
                        cfg,
                        &name,
                        branch.as_deref(),
                        environment.as_deref(),
                        &server_names
                    )
                );
            }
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
                let targets: Vec<serde_json::Value> =
                    parse_server_targets(cfg.servers.as_deref())
                        .into_iter()
                        .map(|(sid, dir)| {
                            serde_json::json!({
                                "serverId": sid,
                                "serverName": server_names.get(&sid).cloned(),
                                "deployDir": dir,
                            })
                        })
                        .collect();
                print_json(&serde_json::json!({
                    "success": success && !cancelled,
                    "cancelled": cancelled,
                    "configId": config_id,
                    "configName": name,
                    // 四要素随结果返回：机器调用方也要能核对「部署的是哪个仓库」，
                    // 否则一次错目标部署在 JSON 里看起来和成功的一模一样。
                    "localPath": cfg.local_path.clone(),
                    "repoUrl": cfg.repo_url.clone(),
                    "deployBranch": branch
                        .clone()
                        .unwrap_or_else(|| cfg.deploy_branch.clone()),
                    "servers": targets,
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
            check_cicd_approval(rt, config_id)?;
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
            // 只有 deploy_log_id：先反查所属配置，再套审批门禁
            if let Ok(Some(log)) = rt.core.get_deploy_log_by_id(deploy_log_id) {
                check_cicd_approval(rt, &log.config_id)?;
            }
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
            check_cicd_approval(rt, config_id)?;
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
            check_cicd_approval(rt, config_id)?;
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

// ───────────────────── 列表/核对辅助（纯函数，便于单测） ─────────────────────

/// 列表一行的最小视图。刻意不直接用 CicdConfig：一是单测不必构造 40+ 字段的
/// 结构体（CicdConfig 加字段就失效），二是过滤/分组本来只看这几个字段。
#[derive(Debug, Clone, PartialEq)]
struct ListRow {
    id: String,
    name: String,
    group: String,
    local_path: String,
    branch: String,
}

fn list_row(c: &CicdConfig) -> ListRow {
    ListRow {
        id: c.id.clone(),
        name: c.name.clone(),
        group: group_label(&c.group_name).to_string(),
        local_path: c.local_path.clone().unwrap_or_default(),
        branch: c.deploy_branch.clone(),
    }
}

fn group_label(group: &str) -> &str {
    let g = group.trim();
    if g.is_empty() {
        "未分组"
    } else {
        g
    }
}

fn display_or_unnamed(name: &str) -> &str {
    if name.trim().is_empty() {
        "(未命名)"
    } else {
        name
    }
}

fn or_dash(v: Option<&str>) -> &str {
    match v {
        Some(s) if !s.trim().is_empty() => s,
        _ => "-",
    }
}

/// 名称归一化：去首尾空白、内部连续空白折叠、ASCII 大小写不敏感。
/// 中文不受大小写影响，但 Dev-LVTou 这类混写要能匹配上。
fn normalize_name(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// --expect-name 的判据：**归一化后完全相等**。
///
/// 刻意不做前缀/包含匹配 —— 这次事故正是「mall-server」被当成了
/// 「seller-mall-server」，前缀/包含匹配会把它放行，等于没加校验。
fn name_matches(actual: &str, expect: &str) -> bool {
    normalize_name(actual) == normalize_name(expect)
}

/// 找相近条目的判据（**只用于提示**，绝不用来决定部署目标）。
fn name_contains(name: &str, needle: &str) -> bool {
    let n = normalize_name(needle);
    !n.is_empty() && normalize_name(name).contains(&n)
}

/// --filter 命中 id/名称/分组/本地路径 任一；--group 按分组名包含匹配
/// （用户不一定记得完整分组名，全角括号那种更容易打错）。
fn filter_indices(rows: &[ListRow], filter: Option<&str>, group: Option<&str>) -> Vec<usize> {
    let f = filter.map(normalize_name).filter(|s| !s.is_empty());
    let g = group.map(normalize_name).filter(|s| !s.is_empty());
    rows.iter()
        .enumerate()
        .filter(|(_, r)| {
            if let Some(f) = &f {
                let hay = normalize_name(&format!(
                    "{} {} {} {}",
                    r.id, r.name, r.group, r.local_path
                ));
                if !hay.contains(f.as_str()) {
                    return false;
                }
            }
            if let Some(g) = &g {
                if !normalize_name(&r.group).contains(g.as_str()) {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect()
}

/// 分组 + 组内排序，**结果与 DB 返回顺序无关**。
///
/// DB 的 get_all_cicd_configs 按 lastDeployedAt DESC, updatedAt DESC 排序
/// （core/src/db/cicd.rs），一次部署就会让分组的先后整体漂移 —— 于是同样的
/// 条目在两次 list | head -30 里出现的位置不同，看到的东西也就不同。
fn group_and_sort(rows: Vec<ListRow>) -> Vec<(String, Vec<ListRow>)> {
    let mut groups: Vec<(String, Vec<ListRow>)> = Vec::new();
    for r in rows {
        match groups.iter_mut().find(|(g, _)| g == &r.group) {
            Some((_, items)) => items.push(r),
            None => groups.push((r.group.clone(), vec![r])),
        }
    }
    for (_, items) in groups.iter_mut() {
        items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    }
    // 「未分组」固定排最后：它不是真实分组，混在字母序里会随名字漂移。
    groups.sort_by(|a, b| (a.0 == "未分组", &a.0).cmp(&(b.0 == "未分组", &b.0)));
    groups
}

/// 配置里 servers 是 JSON 数组字符串：[{"serverId":"...","deployDir":"..."}]。
/// 解析失败返回空表而**不 panic**：status/deploy 不该因为一条脏数据整条挂掉。
fn parse_server_targets(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(text) = raw else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    v.as_array()
        .map(|arr| {
            arr.iter()
                .map(|s| {
                    (
                        s.get("serverId")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        s.get("deployDir")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                })
                .filter(|(id, _)| !id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 多环境配置里只有「名字」是稳定可读的，其余字段按环境覆盖。
fn parse_env_names(raw: Option<&str>) -> Vec<String> {
    let Some(text) = raw else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.get("name").and_then(|n| n.as_str()))
                .filter(|n| !n.trim().is_empty())
                .map(|n| n.to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// serverId → 服务器名称。取不到就空表（名称显示为「未在本机登记」），
/// 不让一次读库失败把 status/deploy 打断。
async fn load_server_names(rt: &CliRuntime) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    if let Ok(v) = rt.core.get_all_servers().await {
        if let Some(arr) = v.as_array() {
            for s in arr {
                if let (Some(id), Some(name)) = (
                    s.get("id").and_then(|x| x.as_str()),
                    s.get("name").and_then(|x| x.as_str()),
                ) {
                    map.insert(id.to_string(), name.to_string());
                }
            }
        }
    }
    map
}

fn server_lines(
    targets: &[(String, String)],
    names: &std::collections::HashMap<String, String>,
    indent: &str,
) -> String {
    let mut out = String::new();
    if targets.is_empty() {
        out.push_str(&format!("{}（未配置目标服务器）\n", indent));
        return out;
    }
    for (sid, dir) in targets {
        let name = names
            .get(sid)
            .map(|s| s.as_str())
            .unwrap_or("(未在本机登记的服务器)");
        out.push_str(&format!(
            "{}· {}  serverId={}  deployDir={}\n",
            indent,
            name,
            sid,
            if dir.trim().is_empty() { "-" } else { dir }
        ));
    }
    out
}

/// stool cicd status 的人类可读详情。
///
/// **localPath / repoUrl 是本次事故的决定性证据**：此前 status 完全不显示它们，
/// 于是「看过 status 也发现不了指错仓库」——看过不等于核对过。
fn status_lines(c: &CicdConfig, names: &std::collections::HashMap<String, String>) -> String {
    let mut out = String::new();
    out.push_str("\n  CI/CD 配置详情:\n");
    out.push_str(&format!("  {}\n", "─".repeat(40)));
    out.push_str(&format!("    ID: {}\n", c.id));
    out.push_str(&format!("    名称: {}\n", display_or_unnamed(&c.name)));
    out.push_str(&format!("    分组: {}\n", group_label(&c.group_name)));
    out.push_str(&format!(
        "    构建工具: {}\n",
        c.build_tool.as_deref().unwrap_or("-")
    ));
    out.push_str(&format!("    部署分支: {}\n", or_dash(Some(&c.deploy_branch))));
    out.push_str(&format!("    仓库地址: {}\n", or_dash(c.repo_url.as_deref())));
    out.push_str(&format!("    本地路径: {}\n", or_dash(c.local_path.as_deref())));
    if let Some(bp) = c.build_path.as_deref() {
        if !bp.trim().is_empty() {
            out.push_str(&format!("    构建目录: {}\n", bp));
        }
    }
    out.push_str(&format!("    部署路径: {}\n", or_dash(Some(&c.deploy_path))));
    out.push_str(&format!(
        "    重启脚本: {}\n",
        or_dash(Some(&c.restart_script))
    ));
    let targets = parse_server_targets(c.servers.as_deref());
    out.push_str(&format!("    目标服务器 ({}):\n", targets.len()));
    out.push_str(&server_lines(&targets, names, "      "));
    let envs = parse_env_names(c.environments.as_deref());
    if !envs.is_empty() {
        out.push_str(&format!("    部署环境 ({}): {}\n", envs.len(), envs.join(", ")));
    }
    out.push_str(&format!(
        "    上次部署: {}\n",
        c.last_deployed_at.as_deref().unwrap_or("-")
    ));
    if c.requires_approval {
        out.push_str("    审批: 已开启（CLI 禁止部署/回滚/取消，需 GUI 确认）\n");
    }
    if !c.maven_profile.is_empty() {
        out.push_str(&format!("    Maven Profile: {}\n", c.maven_profile));
    }
    if c.lib_separate {
        out.push_str("    Lib 分离: 是\n");
    }
    out
}

/// 部署**前置回显**：把四要素在发起之前打出来。
///
/// 生成一个完整字符串再一次 eprint：部署进度回调在 tokio worker 线程上跑，
/// 逐行多次 eprintln 会与它交错，回显就散了。
fn deploy_target_lines(
    c: &CicdConfig,
    name: &str,
    branch_override: Option<&str>,
    env: Option<&str>,
    names: &std::collections::HashMap<String, String>,
) -> String {
    let mut out = String::new();
    out.push_str("\n  ▸ 部署目标（发起前核对；名称对不上请用 --expect-name 断言）\n");
    out.push_str(&format!("    id      : {}\n", c.id));
    out.push_str(&format!(
        "    名称    : {}   (分组: {})\n",
        display_or_unnamed(name),
        group_label(&c.group_name)
    ));
    out.push_str(&format!(
        "    本地路径: {}\n",
        or_dash(c.local_path.as_deref())
    ));
    out.push_str(&format!(
        "    仓库地址: {}\n",
        or_dash(c.repo_url.as_deref())
    ));
    match branch_override {
        Some(b) if normalize_name(b) != normalize_name(&c.deploy_branch) => out.push_str(&format!(
            "    分支    : {} → {}（CLI 覆盖）\n",
            c.deploy_branch, b
        )),
        Some(b) => out.push_str(&format!("    分支    : {}\n", b)),
        None => out.push_str(&format!(
            "    分支    : {}\n",
            or_dash(Some(&c.deploy_branch))
        )),
    }
    out.push_str(&format!(
        "    部署路径: {}\n",
        or_dash(Some(&c.deploy_path))
    ));
    if let Some(e) = env.filter(|e| !e.trim().is_empty()) {
        out.push_str(&format!("    环境    : {}\n", e));
    }
    let targets = parse_server_targets(c.servers.as_deref());
    out.push_str(&format!("    目标服务器 ({}):\n", targets.len()));
    out.push_str(&server_lines(&targets, names, "      "));
    out
}

/// 找不到 id 时给候选：id 包含该串、或名称包含该串的条目。
fn similar_hint(configs: &[CicdConfig], needle: &str) -> String {
    let mut cands: Vec<&CicdConfig> = configs
        .iter()
        .filter(|c| c.id.contains(needle) || name_contains(&c.name, needle))
        .collect();
    cands.truncate(8);
    if cands.is_empty() {
        return format!(
            "（全量 {} 条配置；用 stool cicd list --filter {} 或 stool cicd list 核对）",
            configs.len(),
            needle
        );
    }
    let mut s = format!("（id/名称相近的 {} 条）:", cands.len());
    for c in cands {
        s.push_str(&format!("\n    {}  {}", c.id, display_or_unnamed(&c.name)));
    }
    s
}

/// --expect-name 不符时的错误：把「你要的」与「实际条目」并排，再列相近候选。
/// 用 exit 2（参数错误）而不是 1：**没有发生任何部署**，调用方要改的是参数。
fn target_mismatch_error(configs: &[CicdConfig], actual: &CicdConfig, expect: &str) -> anyhow::Error {
    let mut msg = format!(
        "目标名称不匹配，已拒绝部署（未创建任何部署记录）\n  你要部署: {}\n  实际条目: {}  {}",
        expect,
        actual.id,
        display_or_unnamed(&actual.name)
    );
    if !actual.group_name.trim().is_empty() {
        msg.push_str(&format!("   (分组: {})", actual.group_name));
    }
    msg.push_str(&format!(
        "\n    本地: {}\n    仓库: {}\n    分支: {}",
        or_dash(actual.local_path.as_deref()),
        or_dash(actual.repo_url.as_deref()),
        or_dash(Some(&actual.deploy_branch))
    ));
    let cands: Vec<&CicdConfig> = configs
        .iter()
        .filter(|c| c.id != actual.id && name_contains(&c.name, expect))
        .collect();
    if cands.is_empty() {
        msg.push_str(&format!(
            "\n  没有名称包含「{}」的配置（全量 {} 条）。用 stool cicd list --filter {} 核对后再试。",
            expect,
            configs.len(),
            expect
        ));
    } else {
        msg.push_str(&format!(
            "\n  名称包含「{}」的候选（{} 条 —— 你要的可能是其中一条）:",
            expect,
            cands.len()
        ));
        for c in cands {
            msg.push_str(&format!("\n    {}  {}", c.id, display_or_unnamed(&c.name)));
            let local = or_dash(c.local_path.as_deref());
            if local != "-" {
                msg.push_str(&format!("\n      本地: {}", local));
            }
        }
    }
    output::fail(output::EXIT_USAGE, msg)
}

/// 「过滤后 0 条」必须与「全量里没有」区分开。
///
/// 这次事故的核心坏习惯：拿一个**不完整的观察**（文本列表里没看到）当结论。
/// 所以只要带走过滤条件，就必须把全量条数一并说出来。
fn warn_if_filtered_empty(shown: usize, total: usize, filtered: bool) {
    if shown == 0 && filtered {
        eprintln!(
            "  ⚠️ 过滤后 0 条 —— 这是**过滤条件**的结果，不等于全量 {} 条里没有该条目；去掉 --filter/--group 再核对一次。",
            total
        );
    }
}

/// 整份 JSON 落盘（先写临时文件再 rename，避免读到半截文件）。
fn write_json_file(path: &str, value: &serde_json::Value) -> Result<usize> {
    let body = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into());
    let tmp = format!("{}.tmp.{}", path, std::process::id());
    std::fs::write(&tmp, body.as_bytes())
        .map_err(|e| anyhow::anyhow!("写入 {} 失败: {}", tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        anyhow::anyhow!("写入 {} 失败: {}", path, e)
    })?;
    Ok(body.len())
}

#[cfg(test)]
mod cicd_target_guard_tests {
    //! 锁住「拿错条目去部署」这条链上的纯函数。
    //!
    //! 事故原型（2026-10）：把 1700000000002「mall-server」当成了
    //! 1700000000001「seller-mall-server」。名字近似、仓库完全不同。
    //! 四个环节各有一条防线，这里逐条锁住：
    //! ① 名称断言必须精确（包含匹配会放行）→ name_matches
    //! ② 相近条目提示要找得到真正的那条 → name_contains
    //! ③ 列表顺序不能随 DB 漂移（否则 | head 每次截到的都不同）→ group_and_sort
    //! ④ 过滤结果不能冒充全量 → filter_indices 只做筛选，全量由调用方报

    use super::*;

    fn row(id: &str, name: &str, group: &str) -> ListRow {
        ListRow {
            id: id.into(),
            name: name.into(),
            group: group.into(),
            local_path: String::new(),
            branch: "dev".into(),
        }
    }

    #[test]
    fn grouping_is_independent_of_input_order() {
        let a = vec![row("2", "B", "未分组"), row("1", "A", "G1")];
        let b = vec![row("1", "A", "G1"), row("2", "B", "未分组")];
        assert_eq!(
            group_and_sort(a),
            group_and_sort(b),
            "同样的条目集合必须排出同样的顺序；顺序随 DB 漂移会让 list | head 每次截到不同的东西"
        );
        assert_eq!(
            group_and_sort(vec![row("1", "A", "G1"), row("2", "B", "未分组")])
                .last()
                .unwrap()
                .0,
            "未分组",
            "未分组不是真实分组，固定排最后"
        );
    }

    #[test]
    fn grouping_sorts_items_within_group() {
        let g = group_and_sort(vec![row("2", "b", "G"), row("1", "a", "G")]);
        let names: Vec<&str> = g[0].1.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["a", "b"]);
    }

    #[test]
    fn expect_name_requires_exact_match() {
        assert!(name_matches("seller-mall-server", "seller-mall-server"));
        assert!(name_matches(
            "  seller-mall-server ",
            "seller-mall-server"
        ));
        // ★ 事故原型：少两个字的前缀不是匹配
        assert!(
            !name_matches("mall-server", "seller-mall-server"),
            "近似名不算匹配 —— 包含/前缀匹配会让这次事故原样通过"
        );
        assert!(
            !name_matches("seller-mall-server", "seller-mall"),
            "短于实际名称的期望值也不能放行"
        );
        assert!(!name_matches("", "seller-mall-server"));
    }

    #[test]
    fn mismatch_suggestion_finds_the_intended_entry() {
        // 用户想部署「seller-mall」，实际拿到「mall-server」
        assert!(name_contains("seller-mall-server", "seller-mall"));
        assert!(
            !name_contains("mall-server", "seller-mall"),
            "错误条目不该出现在候选里，否则提示自己在制造噪声"
        );
    }

    #[test]
    fn filter_matches_id_name_group_and_path() {
        let mut rows = vec![
            row("1700000000001", "seller-mall-server", "mall-group-test"),
            row("1700000000002", "mall-server", "other-group-test"),
        ];
        rows[0].local_path = "/srv/otherdev/SRC/mall/seller-api".into();

        let by_name = filter_indices(&rows, Some("seller-mall"), None);
        assert_eq!(by_name, vec![0], "按名称过滤要能精确缩小到一条");

        let by_id = filter_indices(&rows, Some("1700000000002"), None);
        assert_eq!(by_id, vec![1]);

        let by_path = filter_indices(&rows, Some("seller-api"), None);
        assert_eq!(by_path, vec![0], "按本地路径过滤要能命中（仓库指错时靠它）");

        let by_group = filter_indices(&rows, None, Some("other"));
        assert_eq!(by_group, vec![1]);

        assert_eq!(
            filter_indices(&rows, Some("不存在的名字"), None),
            Vec::<usize>::new(),
            "过滤 0 条时调用方必须能知道这是过滤结果而非全量结论"
        );
    }

    #[test]
    fn server_targets_parse_and_tolerate_bad_data() {
        let v = parse_server_targets(Some(
            r#"[{"serverId":"s1","deployDir":"/opt/a"},{"serverId":"","deployDir":"/x"}]"#,
        ));
        assert_eq!(v, vec![("s1".to_string(), "/opt/a".to_string())]);
        assert!(parse_server_targets(None).is_empty());
        assert!(
            parse_server_targets(Some("not-json")).is_empty(),
            "脏数据不能让 status/deploy 崩掉"
        );
    }

    #[test]
    fn env_names_parse() {
        let v = parse_env_names(Some(
            r#"[{"name":"dev"},{"name":"prod"},{"name":""}]"#,
        ));
        assert_eq!(v, vec!["dev".to_string(), "prod".to_string()]);
    }
}

