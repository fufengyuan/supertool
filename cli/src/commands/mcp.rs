//! MCP (Model Context Protocol) stdio server — 让 AI 通过工具协议原生调用 stool 能力。
//! 协议：JSON-RPC 2.0 over stdio（每行一条消息），手写实现，无第三方依赖。
//! 工具内部直接调用 supertool-core（与 CLI 命令等价），输出 JSON 结构化结果。
//! 安全：危险工具（server_exec/cicd_deploy）在工具层检查高危命令与 requiresApproval。

use crate::approval;
use crate::runtime::CliRuntime;
use crate::utils::is_dangerous_command;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PROTOCOL_VERSION: &str = "2025-06-18";

pub async fn cmd_mcp_serve(rt: &mut CliRuntime, _name: &str) -> anyhow::Result<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    let mut lines = stdin.lines();

    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => {
                // JSON 解析失败：回 JSON-RPC -32700 Parse error（避免客户端挂起等待）
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": "Parse error" }
                });
                let _ = stdout
                    .write_all(serde_json::to_string(&resp).unwrap_or_default().as_bytes())
                    .await;
                let _ = stdout.write_all(b"\n").await;
                let _ = stdout.flush().await;
                continue;
            }
        };
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        // JSON-RPC 2.0：无 id 的消息视为通知，不响应
        let id = msg.get("id").cloned();
        let is_notification = id.is_none();

        let response: Option<Value> = match method {
            "initialize" => Some(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {}, "resources": {} },
                "serverInfo": { "name": "stool", "version": env!("CARGO_PKG_VERSION") }
            })),
            "notifications/initialized" | "notifications/cancelled" => None,
            "ping" => Some(json!({})),
            "tools/list" => Some(list_tools()),
            "tools/call" => {
                let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
                let name = params
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                Some(call_tool(rt, &name, &args).await)
            }
            "resources/list" => Some(list_resources()),
            "resources/read" => {
                let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
                let uri = params
                    .get("uri")
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                Some(read_resource(rt, &uri).await)
            }
            _ => Some(json!({
                "error": { "code": -32601, "message": format!("未知方法: {}", method) }
            })),
        };

        if let Some(res) = response {
            // JSON-RPC 2.0：缺 id 一律视为通知，不响应（tools/call 若忘带 id 由客户端超时自纠）
            if is_notification {
                continue;
            }
            let mut resp = json!({ "jsonrpc": "2.0" });
            if let Some(i) = id {
                resp["id"] = i;
            } else {
                resp["id"] = Value::Null;
            }
            if let Some(err) = res.get("error") {
                resp["error"] = err.clone();
            } else {
                resp["result"] = res;
            }
            let _ = stdout
                .write_all(serde_json::to_string(&resp).unwrap_or_default().as_bytes())
                .await;
            let _ = stdout.write_all(b"\n").await;
            let _ = stdout.flush().await;
        }
    }
    Ok(())
}

/// 打印工具清单（调试用：`stool mcp list-tools`）
pub fn cmd_mcp_list_tools() {
    println!("{}", serde_json::to_string_pretty(&list_tools()).unwrap_or_default());
}

// ============ tools ============

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
        }
    })
}

fn list_tools() -> Value {
    let tools = vec![
        // ---- server ----
        tool("server_list", "列出可用 SSH 服务器（含分组）。⚠️ 开启审批的服务器不在列表中，只能到 GUI 操作", json!({}), &[]),
        tool(
            "server_exec",
            "在服务器上执行 shell 命令（危险命令与需审批服务器会被拦截）",
            json!({
                "id": { "type": "string", "description": "服务器 ID" },
                "command": { "type": "string", "description": "要执行的命令" },
                // 如实描述：该参数**当前不生效**（实现不读取）。写清实际上限，
                // 避免 AI 按 schema 相信自己设的超时已生效、失败后无从判断原因。
                "timeout": { "type": "integer", "description": "超时秒数。⚠️ 当前不生效：远程命令上限定于 SSH socket 层 30 秒，超过该值的命令会失败" },
            }),
            &["id", "command"],
        ),
        // ---- cicd ----
        tool("cicd_list", "列出可用 CI/CD 部署配置。⚠️ 开启审批的配置不在列表中，只能到 GUI 操作", json!({}), &[]),
        tool(
            "cicd_deploy",
            "触发一次部署并等待结束（需审批的配置会被拦截，请提示用户在 GUI 确认）",
            json!({
                "config_id": { "type": "string", "description": "部署配置 ID" },
                "branch": { "type": "string", "description": "可选，覆盖配置中的部署分支" },
                "environment": { "type": "string", "description": "可选，多环境配置的部署环境名（对应 GUI 的「部署环境」下拉）；留空用配置默认值" },
            }),
            &["config_id"],
        ),
        tool(
            "cicd_history",
            "查看某配置的部署历史（读 deploy_logs；字段 id/configId/status/startTime/errorMessage/triggeredBy 等，被回滚的记录 errorMessage 含 rolled-back: 标记）",
            json!({
                "config_id": { "type": "string" },
                "limit": { "type": "integer", "description": "条数，默认 10" },
            }),
            &["config_id"],
        ),
        // ---- db ----
        tool("db_list", "列出可用数据库连接（密码隐藏）。⚠️ 开启审批的连接不在列表中，只能到 GUI 操作", json!({}), &[]),
        tool(
            "db_query",
            "执行 SQL 查询并返回结果行（仅建议 SELECT 等只读查询）",
            json!({
                "db_id": { "type": "string", "description": "数据库连接 ID" },
                "sql": { "type": "string", "description": "SQL 语句" },
            }),
            &["db_id", "sql"],
        ),
        tool(
            "db_tables",
            "列出数据库中的表",
            json!({
                "db_id": { "type": "string" },
                "db": { "type": "string", "description": "可选，库名" },
            }),
            &["db_id"],
        ),
        tool(
            "redis_keys",
            "列出 Redis key（支持 pattern）",
            json!({
                "db_id": { "type": "string", "description": "Redis 连接 ID" },
                "pattern": { "type": "string", "description": "pattern，默认 *" },
            }),
            &["db_id"],
        ),
        tool(
            "redis_get",
            "读取 Redis key 的值与类型",
            json!({
                "db_id": { "type": "string" },
                "key": { "type": "string" },
            }),
            &["db_id", "key"],
        ),
        // ---- log ----
        tool("log_list", "列出日志查询预设（含分组）", json!({}), &[]),
        tool(
            "log_search",
            "在日志预设中搜索关键字（grep，支持 | 多选）。\
             【结果可信度判定，必须遵守】\
             ① 工具返回错误（如「全部连接或执行失败」）= 本次搜索未执行成功，你必须原样告知用户失败原因，\
             禁止表述为「未找到」「无记录」「未发生」；\
             ② 返回 failedCount>0 = 有服务器未被检索，结果不代表全貌，回答时必须声明「部分节点检索失败」，\
             禁止据此断定事件未发生；\
             ③ truncated=true = 输出被截断结果不完整，需缩小范围重查（优先改用 summary=true 看每天命中数，或 lines=0 只要命中行）。\
             只有 failedCount=0 且 truncated=false 且 totalMatches=0 时，才允许说「该范围内没有记录」。\
             【参数】仅支持本工具列出的参数；最简用法 log search <preset_id> 'keyword'，\
             多关键词写 a|b（自动 OR 无需转义），历史日志用 date/days。\
             切勿自创 --grep/-i/--tail 等参数，也勿用 server_exec 手拼 grep 绕过本工具。",
            json!({
                "preset": { "type": "string", "description": "预设 ID 或序号" },
                "keyword": { "type": "string", "description": "搜索关键字，支持 | 多选（如 购卡|PrepaidCard）；多关键词共享 lines 配额" },
                "lines": { "type": "integer", "description": "上下文行数（命中行前后各取 N 行），默认 50" },
                "regex": { "type": "boolean", "description": "为 true 时整串按 ERE 正则匹配，默认按字面量" },
                "date": { "type": "string", "description": "查指定日期 YYYY-MM-DD 的轮转日志（含归档），格式非法会报错" },
                "days": { "type": "integer", "description": "查最近 N 天（含今天）的日志，上限 365；超上限报错不静默" },
                "summary": { "type": "boolean", "description": "只返回按天/按文件的命中行数统计（不返回日志内容）。窗口大于 3 天或 truncated=true 时必须用它，否则输出会被 1MB 上限截断" },
            }),
            &["preset", "keyword"],
        ),
        tool(
            "log_tail",
            "静态查看日志预设末尾 N 行",
            json!({
                "preset": { "type": "string", "description": "预设 ID 或序号" },
                "lines": { "type": "integer", "description": "行数，默认 100" },
            }),
            &["preset"],
        ),
        tool(
            "log_context",
            "查看日志某一行周边的上下文（定位问题）",
            json!({
                "preset": { "type": "string" },
                "server_id": { "type": "string" },
                "line_num": { "type": "integer" },
                "context_lines": { "type": "integer", "description": "上下文行数，默认 20" },
            }),
            &["preset", "server_id", "line_num"],
        ),
        // ---- mfa ----
        tool(
            "mfa_code",
            "生成 MFA TOTP 验证码（按 ID / 序号 / 名称关键字）",
            json!({ "identifier": { "type": "string", "description": "MFA 密钥 ID、列表序号或名称关键字" } }),
            &["identifier"],
        ),
        tool(
            "mfa_codes",
            "批量输出所有密钥的当前验证码（登录被 MFA 拦截时直接挑选）",
            json!({}),
            &[],
        ),
        // ---- todo ----
        tool("todo_list", "列出任务（支持按优先级/完成状态）", json!({}), &[]),
        tool(
            "todo_add",
            "添加任务",
            json!({
                "text": { "type": "string" },
                "priority": { "type": "string", "enum": ["high", "medium", "low"] },
                "due": { "type": "string", "description": "截止日期 YYYY-MM-DD" },
            }),
            &["text"],
        ),
        tool("todo_complete", "完成任务", json!({ "id": { "type": "string" } }), &["id"]),
        // ---- audit ----
        tool(
            "audit_list",
            "查询操作审计记录（CLI/GUI 的写操作，参数已脱敏）",
            json!({
                "actor": { "type": "string", "enum": ["cli", "gui", "ai", "user"] },
                "result": { "type": "string", "enum": ["success", "failed", "blocked"] },
                "limit": { "type": "integer", "description": "条数，默认 50" },
            }),
            &[],
        ),
    ];
    json!({ "tools": tools })
}

// ============ resources ============

fn list_resources() -> Value {
    json!({
        "resources": [
            { "uri": "stool://servers", "name": "服务器列表", "mimeType": "application/json" },
            { "uri": "stool://log-presets", "name": "日志查询预设", "mimeType": "application/json" },
            { "uri": "stool://cicd-configs", "name": "CI/CD 部署配置", "mimeType": "application/json" },
        ]
    })
}

async fn read_resource(rt: &mut CliRuntime, uri: &str) -> Value {
    let text = match uri {
        "stool://servers" => match visible_servers(rt).await {
            Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
            Err(e) => e,
        },
        "stool://log-presets" => match rt.core.get_log_presets().await {
            Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
            Err(e) => e,
        },
        "stool://cicd-configs" => match visible_cicd_data(rt).await {
            Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
            Err(e) => e,
        },
        _ => {
            return json!({
                "error": { "code": -32002, "message": format!("未知资源: {}", uri) }
            })
        }
    };
    json!({
        "contents": [{
            "uri": uri,
            "mimeType": "application/json",
            "text": text,
        }]
    })
}

// ============ tools/call ============

async fn call_tool(rt: &mut CliRuntime, name: &str, args: &Value) -> Value {
    let result: Result<Value, String> = match name {
        "server_list" => visible_servers(rt).await,
        "server_exec" => server_exec(rt, args).await,
        "cicd_list" => visible_cicd_data(rt).await,
        "cicd_deploy" => cicd_deploy(rt, args).await,
        "cicd_history" => cicd_history(rt, args).await,
        "db_list" => db_list(rt).await,
        "db_query" => db_query(rt, args).await,
        "db_tables" => db_tables(rt, args).await,
        "redis_keys" => redis_keys(rt, args).await,
        "redis_get" => redis_get(rt, args).await,
        "log_list" => rt.core.get_log_presets().await,
        "log_search" => log_search(rt, args).await,
        "log_tail" => log_tail(rt, args).await,
        "log_context" => log_context(rt, args).await,
        "mfa_code" => mfa_code(rt, args).await,
        "mfa_codes" => mfa_codes(rt).await,
        "todo_list" => rt.core.get_all_todos().await,
        "todo_add" => todo_add(rt, args).await,
        "todo_complete" => todo_complete(rt, args).await,
        "audit_list" => {
            rt.core
                .list_audit(
                    args.get("actor").and_then(|v| v.as_str()),
                    args.get("actor_name").and_then(|v| v.as_str()),
                    args.get("result").and_then(|v| v.as_str()),
                    args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize,
                    0,
                )
                .map_err(|e| e.to_string())
        }
        _ => return json!({
            "content": [{ "type": "text", "text": format!("未知工具: {}", name) }],
            "isError": true,
        }),
    };

    // MCP 写工具审计（actor=ai）：与 CLI 分发层同表，参数脱敏
    const AI_WRITE_TOOLS: &[&str] = &["server_exec", "cicd_deploy", "todo_add", "todo_complete"];
    if AI_WRITE_TOOLS.contains(&name) {
        let desc = supertool_core::logic::log_sanitizer::sanitize_string(&format!("mcp:{} {}", name, serde_json::to_string(args).unwrap_or_default()));
        let desc: String = desc.chars().take(500).collect();
        let status = if result.is_ok() { "success" } else { "failed" };
        let _ = rt.core.record_audit("ai", "mcp", &desc, "", "", status, 0);
    }

    match result {
        Ok(v) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }]
        }),
        Err(e) => json!({
            "content": [{ "type": "text", "text": e }],
            "isError": true,
        }),
    }
}

// ---- server ----

async fn server_exec(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let id = req_str(args, "id")?;
    let command = req_str(args, "command")?;
    // 高危命令拦截（与 CLI 一致）
    if is_dangerous_command(&command) {
        return Err(format!(
            "高危命令已被拦截。替代写法：{}；确需原样执行请使用 GUI 手动操作",
            crate::utils::danger_hint(&command).unwrap_or("（无对应替代写法，请拆分命令后重试）")
        ));
    }
    // requiresApproval 检查
    let servers = rt.core.get_all_servers().await?;
    for s in servers.as_array().unwrap_or(&vec![]) {
        if s.get("id").and_then(|v| v.as_str()) == Some(id) {
            if s.get("requiresApproval").and_then(|v| v.as_bool()).unwrap_or(false) {
                return Err("服务器已开启执行审核（requiresApproval），请提示用户到 GUI 确认后执行".into());
            }
        }
    }
    rt.core.exec_ssh_command(id, &command).await
}

// ---- cicd ----

/// 与 CLI `cicd deploy` 走同一份 core 实现（deploy_core）：环境覆盖、并发队列、
/// 审批确认全部一致。MCP 面向 AI 客户端，需要拿到部署最终结果，故同样阻塞等待。
async fn cicd_deploy(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let config_id = req_str(args, "config_id")?;
    let branch = args.get("branch").and_then(|v| v.as_str());
    let environment = args
        .get("environment")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());

    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<Value>();
    let done_tx = std::sync::Arc::new(std::sync::Mutex::new(Some(done_tx)));
    // MCP 不输出人类可读进度（调用方是 AI），只留完成信号
    let sink = supertool_core::commands_cicd::DeploySink {
        progress: None,
        log_id_created: None,
        notification: Some(std::sync::Arc::new(move |payload: Value| {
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
        config_id.to_string(),
        None,
        branch.map(|s| s.to_string()),
        environment.map(|s| s.to_string()),
        sink,
    )
    .await?;

    if resp.get("requiresApproval").and_then(|v| v.as_bool()) == Some(true) {
        return Err("该配置已开启部署审核，请提示用户到 GUI 手动确认部署".into());
    }

    let final_payload = done_rx
        .await
        .map_err(|_| "部署任务异常结束，未收到完成通知".to_string())?;
    let success = final_payload.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
    let cancelled = final_payload.get("cancelled").and_then(|v| v.as_bool()).unwrap_or(false);
    if cancelled {
        return Ok(json!({ "success": false, "cancelled": true, "deployId": final_payload.get("deployLogId") }));
    }
    if !success {
        return Err(format!(
            "部署失败: {}",
            final_payload.get("error").and_then(|v| v.as_str()).unwrap_or("未知错误")
        ));
    }
    Ok(json!({
        "success": true,
        "deployId": final_payload.get("deployLogId"),
        "configId": config_id,
    }))
}

async fn cicd_history(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let config_id = req_str(args, "config_id")?;
    ensure_cicd_not_gated(rt, &config_id)?;
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as i64;
    let history = rt.core.get_deploy_history_by_config(config_id, limit);
    Ok(serde_json::to_value(history).map_err(|e| e.to_string())?)
}

// ---- db ----

async fn db_list(rt: &mut CliRuntime) -> Result<Value, String> {
    let setting = rt.core.get_setting("db_connections").await?;
    let mut conns: Value = match setting {
        Value::String(s) => serde_json::from_str(&s).unwrap_or_else(|_| json!([])),
        Value::Array(arr) => Value::Array(arr),
        _ => json!([]),
    };
    // 脱敏：移除密码（与 CLI database.rs 一致），避免 AI 客户端拿到明文
    if let Some(arr) = conns.as_array_mut() {
        for c in arr.iter_mut() {
            if let Some(obj) = c.as_object_mut() {
                obj.remove("password");
            }
        }
    }
    // 审批连接不出现在 AI 可见列表（开关语义：只能从 GUI 操作）
    let (visible, _hidden) = approval::split_visible(
        conns.as_array().cloned().unwrap_or_default(),
        |c| approval::requires_approval(c),
    );
    Ok(Value::Array(visible))
}

/// 可见服务器列表：审批服务器（requiresApproval）不出现在 AI 可见面。
async fn visible_servers(rt: &mut CliRuntime) -> Result<Value, String> {
    let all = rt.core.get_all_servers().await?;
    let items = all.as_array().cloned().unwrap_or_default();
    let (visible, _hidden) = approval::split_visible(items, |s| approval::requires_approval(s));
    Ok(Value::Array(visible))
}

/// 可见 CICD 全量数据：去掉审批配置**及其**模块/日志/历史/步骤日志
/// （只删配置本身不够，子表里的 configId 仍会把 id 泄漏给 AI）。
async fn visible_cicd_data(rt: &mut CliRuntime) -> Result<Value, String> {
    let data = rt.core.get_all_cicd_data().await?;
    let (filtered, _hidden) = approval::filter_cicd_data(data);
    Ok(filtered)
}

/// CICD 配置审批门禁（AI 面）：命中即返回可读错误（MCP 工具返回 String）。
fn ensure_cicd_not_gated(rt: &CliRuntime, config_id: &str) -> Result<(), String> {
    let configs = rt.core.get_cicd_configs().map_err(|e| e.to_string())?;
    if let Some(c) = configs.iter().find(|c| c.id == config_id) {
        if c.requires_approval {
            let name = if c.name.is_empty() { config_id } else { &c.name };
            return Err(approval::blocked_message(approval::KIND_CICD, name));
        }
    }
    Ok(())
}

async fn db_query(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let db_id = req_str(args, "db_id")?;
    let sql = req_str(args, "sql")?;
    // 只读白名单：AI 遭 prompt injection 时可防 DROP/TRUNCATE/DELETE 等破坏
    // （与 CLI 审批连接同规则：SELECT/SHOW/EXPLAIN/DESC/PRAGMA 查询；WITH 可携带写语句故不放行）
    if !supertool_core::logic::sql_safety::is_read_only_sql(sql) {
        return Err(
            "MCP 仅允许只读 SQL（SELECT/SHOW/EXPLAIN/DESC/PRAGMA 查询），写操作请使用 GUI 或 CLI".into(),
        );
    }
    let config = get_db_config(rt, db_id).await?;
    rt.core.execute_db_query(config, sql).await
}

async fn db_tables(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let db_id = req_str(args, "db_id")?;
    let config = get_db_config(rt, db_id).await?;
    let db_name = args
        .get("db")
        .and_then(|v| v.as_str())
        .or(config.db_name.as_deref())
        .unwrap_or("");
    rt.core.db_get_tables(&config, db_name).await
}

async fn redis_keys(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let db_id = req_str(args, "db_id")?;
    let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("*");
    let config = get_db_config(rt, db_id).await?;
    let db_index = config.db_index.unwrap_or(0);
    rt.core.db_redis_list_keys(&config, db_index, pattern).await
}

async fn redis_get(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let db_id = req_str(args, "db_id")?;
    let key = req_str(args, "key")?;
    let config = get_db_config(rt, db_id).await?;
    let db_index = config.db_index.unwrap_or(0);
    rt.core.db_redis_get_value(&config, db_index, key).await
}

// ---- log ----

async fn resolve_preset(rt: &mut CliRuntime, preset: &str) -> Result<String, String> {
    if let Ok(idx) = preset.parse::<usize>() {
        let presets = rt.core.get_log_presets().await?;
        let arr = presets.as_array().ok_or("日志预设数据格式错误")?;
        if idx > 0 && idx <= arr.len() {
            if let Some(id) = arr[idx - 1].get("id").and_then(|v| v.as_str()) {
                return Ok(id.to_string());
            }
        }
        return Err(format!("预设序号越界: {}", idx));
    }
    Ok(preset.to_string())
}


async fn log_search(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let preset = req_str(args, "preset")?;
    let keyword = req_str(args, "keyword")?;
    let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
    let regex = args.get("regex").and_then(|v| v.as_bool()).unwrap_or(false);
    // 历史查询参数与 CLI/GUI 对齐：此前 MCP 不透传，工具调用方无法查轮转日志
    let date = args.get("date").and_then(|v| v.as_str());
    let days = args.get("days").and_then(|v| v.as_u64());
    let summary = args.get("summary").and_then(|v| v.as_bool()).unwrap_or(false);
    let id = resolve_preset(rt, preset).await?;
    rt.core
        .log_search(&id, &keyword, lines, date, days, regex, summary)
        .await
}

async fn log_tail(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let preset = req_str(args, "preset")?;
    let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
    let id = resolve_preset(rt, preset).await?;
    rt.core.log_tail(&id, lines).await
}

async fn log_context(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let preset = req_str(args, "preset")?;
    let server_id = req_str(args, "server_id")?;
    let line_num = args.get("line_num").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let ctx = args.get("context_lines").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
    let id = resolve_preset(rt, preset).await?;
    rt.core.log_context(&id, server_id, line_num, ctx).await
}

// ---- mfa ----

async fn mfa_code(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let identifier = req_str(args, "identifier")?;
    let secrets = rt.core.get_all_mfa_secrets().await?;
    let arr = secrets.as_array().ok_or("MFA 数据格式错误")?;
    let target: Option<Value> = if let Ok(idx) = identifier.parse::<usize>() {
        if idx > 0 && idx <= arr.len() {
            Some(arr[idx - 1].clone())
        } else {
            None
        }
    } else {
        // 精确 ID → 名称模糊匹配（与 CLI mfa code 一致，AI 按名称最顺手）
        let kw = identifier.to_lowercase();
        arr.iter()
            .find(|s| {
                s.get("id").and_then(|v| v.as_str()) == Some(identifier)
                    || s.get("name")
                        .and_then(|v| v.as_str())
                        .map(|n| n.to_lowercase().contains(&kw))
                        .unwrap_or(false)
            })
            .cloned()
    };
    let s = target.ok_or_else(|| format!("未找到 MFA 密钥: {}（可用 mfa_codes 查看全部）", identifier))?;
    let secret = s.get("secret").and_then(|v| v.as_str()).unwrap_or("");
    let digits = s.get("digits").and_then(|v| v.as_u64()).unwrap_or(6) as u32;
    let period = s.get("period").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
    let algorithm = s.get("algorithm").and_then(|v| v.as_str()).unwrap_or("SHA1");
    let result = rt.core.generate_totp(secret, digits, period, algorithm).await?;
    Ok(json!({
        "name": s.get("name").and_then(|v| v.as_str()).unwrap_or("?"),
        "code": result.get("code").and_then(|v| v.as_str()).unwrap_or("?"),
        "remainingSeconds": result.get("remaining").and_then(|v| v.as_u64()).unwrap_or(0),
        "id": s.get("id").and_then(|v| v.as_str()).unwrap_or(""),
    }))
}

/// 批量输出所有密钥的当前验证码（AI 登录被 MFA 拦截时直接挑选）
async fn mfa_codes(rt: &mut CliRuntime) -> Result<Value, String> {
    let secrets = rt.core.get_all_mfa_secrets().await?;
    let arr = secrets.as_array().cloned().unwrap_or_default();
    if arr.is_empty() {
        return Ok(json!([]));
    }
    let mut results: Vec<Value> = Vec::new();
    for s in &arr {
        let secret = s.get("secret").and_then(|v| v.as_str()).unwrap_or("");
        let digits = s.get("digits").and_then(|v| v.as_u64()).unwrap_or(6) as u32;
        let period = s.get("period").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
        let algorithm = s.get("algorithm").and_then(|v| v.as_str()).unwrap_or("SHA1");
        if let Ok(result) = rt.core.generate_totp(secret, digits, period, algorithm).await {
            results.push(json!({
                "name": s.get("name").and_then(|v| v.as_str()).unwrap_or("?"),
                "code": result.get("code").and_then(|v| v.as_str()).unwrap_or("?"),
                "remainingSeconds": result.get("remaining").and_then(|v| v.as_u64()).unwrap_or(0),
                "id": s.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            }));
        }
    }
    Ok(Value::Array(results))
}

// ---- todo ----

async fn todo_add(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let text = req_str(args, "text")?;
    let params = json!({
        "text": text,
        "priority": args.get("priority").cloned().unwrap_or_else(|| json!("medium")),
        "due": args.get("due").cloned().unwrap_or_else(|| json!(null)),
    });
    rt.core.add_todo(params).await
}

async fn todo_complete(rt: &mut CliRuntime, args: &Value) -> Result<Value, String> {
    let id = req_str(args, "id")?;
    rt.core
        .update_todo(json!({ "id": id, "completed": true }))
        .await
}

// ---- helpers ----

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("缺少参数: {}", key))
}

/// 从 db_connections 设置中查找连接配置（含密码，与 CLI database.rs 等价）
async fn get_db_config(
    rt: &mut CliRuntime,
    db_id: &str,
) -> Result<supertool_core::db_pool::DbConnectionConfig, String> {
    let setting = rt.core.get_setting("db_connections").await?;
    let connections: Vec<Value> = match setting {
        Value::String(s) => serde_json::from_str(&s).unwrap_or_default(),
        Value::Array(arr) => arr,
        _ => vec![],
    };
    let conn = connections
        .iter()
        .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(db_id))
        .ok_or_else(|| format!("未找到数据库连接: {}", db_id))?;
    if approval::requires_approval(conn) {
        return Err(approval::blocked_message(
            approval::KIND_DB,
            approval::display_name(conn, db_id),
        ));
    }
    serde_json::from_value(conn.clone()).map_err(|e| format!("解析连接配置失败: {}", e))
}

/// `stool mcp` 命令分发
pub async fn cmd_mcp(rt: &mut CliRuntime, action: &crate::types::McpCommands) -> anyhow::Result<()> {
    match action {
        crate::types::McpCommands::Serve { name } => cmd_mcp_serve(rt, name).await,
        crate::types::McpCommands::ListTools => {
            cmd_mcp_list_tools();
            Ok(())
        }
    }
}
