use crate::output;
use crate::output::*;
use crate::runtime::CliRuntime;
use crate::types::*;
use anyhow::Result;
use supertool_core::logic::log_presets::LogKeywordSpec;

pub async fn cmd_log(runtime: &mut CliRuntime, action: &LogCommands) -> Result<()> {
    match action {
        LogCommands::List { json } => {
            let presets: serde_json::Value = runtime
                .core
                .get_log_presets()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            let presets = presets.as_array().cloned().unwrap_or_default();
            if *json || runtime.json_mode {
                print_json(&presets);
            } else {
                println!("\n  日志预设 ({}):", presets.len());
                // 按分组聚合
                let mut groups: Vec<(String, Vec<&serde_json::Value>)> = Vec::new();
                for p in &presets {
                    let group = p
                        .get("presetGroup")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未分组");
                    if let Some((_, items)) = groups.iter_mut().find(|(g, _)| g == group) {
                        items.push(p);
                    } else {
                        groups.push((group.to_string(), vec![p]));
                    }
                }
                for (group, items) in &groups {
                    println!("▸ {}", group);
                    for p in items {
                        let id = p.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        println!("  {}  {}", id, name);
                    }
                    println!();
                }
            }
        }
        LogCommands::Add {
            name,
            server_ids,
            log_path,
            log_type,
        } => {
            let ids: Vec<String> = server_ids
                .split(',')
                .map(|s| s.trim().to_string())
                .collect();
            let _ = runtime
                .core
                .add_log_preset(serde_json::json!({
                    "name": name,
                    "serverIds": ids,
                    "logPath": log_path,
                    "logType": log_type,
                    "keywords": [],
                    "maxLines": 1000
                }))
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            print_success(&format!(
                "日志预设已添加: {} ({} 服务器, {})",
                name, server_ids, log_path
            ));
        }
        LogCommands::Delete { id } => {
            let _ = runtime
                .core
                .delete_log_preset(id)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            print_success(&format!("日志预设已删除: {}", id));
        }
        LogCommands::Search {
            preset_id,
            keyword,
            lines,
            match_only,
            summary,
            date,
            days,
            json,
            regex,
        } => {
            runtime.set_json(*json);
            let actual_id = resolve_preset_id(runtime, preset_id).await?;
            // --match-only 就是 -l 0 的显式写法：不再要求用户猜「-l 是上下文还是条数」
            let context_lines = if *match_only { 0 } else { *lines };
            let resp: serde_json::Value = runtime
                .core
                .log_search(
                    &actual_id,
                    keyword,
                    context_lines,
                    date.as_deref(),
                    *days,
                    *regex,
                    *summary,
                )
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;

            if runtime.json_mode {
                print_json(&resp);
                return Ok(());
            }
            let preset_name = resp
                .get("presetId")
                .and_then(|v| v.as_str())
                .unwrap_or(preset_id);
            println!("\n  🔍 搜索日志: {} → \"{}\"", preset_name, keyword);
            // 检索范围回显：没有它，「无匹配」无法区分「线上真没有」与「检索范围/截断异常」，
            // 用户会把工具漏检误读成业务未发生（本次反馈的核心危害）。
            if let Some(scope) = resp.get("scope").filter(|v| !v.is_null()) {
                let servers = scope.get("serverCount").and_then(|v| v.as_u64()).unwrap_or(0);
                let ctx = scope.get("contextLines").and_then(|v| v.as_u64()).unwrap_or(0);
                let is_summary = scope.get("summary").and_then(|v| v.as_bool()).unwrap_or(false);
                let mut range = String::from("当前日志文件");
                if let Some(d) = scope.get("date").and_then(|v| v.as_str()) {
                    range = format!("日期 {}", d);
                } else if let Some(n) = scope.get("days").and_then(|v| v.as_u64()) {
                    range = format!("最近 {} 天", n);
                }
                println!(
                    "  📋 检索范围: {} 台服务器 · {} · {}{}",
                    servers,
                    range,
                    if is_summary {
                        "按天统计命中行数（不返回内容，含轮转归档）".to_string()
                    } else if ctx == 0 {
                        "仅命中行（无上下文）".to_string()
                    } else {
                        format!("命中行前后各 {} 行上下文", ctx)
                    },
                    if is_summary || range.contains("当前日志文件") { "" } else { "（含轮转归档）" }
                );
                // 多关键词 OR 时 grep -E 的命中行与上下文行按出现顺序共用同一份输出，
                // 排在后的关键词更容易被输出上限挤出——说明清楚以免用户误以为各查一份
                let spec = LogKeywordSpec::parse(keyword, *regex);
                if spec.grep_flag == "-E" {
                    println!("  ⚠️  多关键词 OR 共用同一份输出，排在后的关键词结果可能偏少");
                }
            }
            println!("  {}", "─".repeat(60));
            if resp.get("truncated").and_then(|v| v.as_bool()).unwrap_or(false) {
                println!(
                    "  🚨 输出超过单次上限已被截断，结果不完整！改法：① 加 --summary 只看每天命中数（输出极小、不会截断） ② 加 --match-only 去掉上下文的 50 倍放大 ③ 用 --date 指定单天"
                );
                println!("  {}", "─".repeat(60));
            }
            // 统计模式：只出「按天命中数」表，再让用户挑一天下钻。
            // 这是「最近 N 天」最合适的入口 —— 大窗口下上下文模式必然被 1MB 输出上限切碎。
            if resp.get("summary").and_then(|v| v.as_bool()).unwrap_or(false) {
                let by_day = resp
                    .get("byDay")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                println!("  {}", "─".repeat(60));
                if by_day.is_empty() {
                    println!("  0 命中（该范围内没有任何文件命中该关键字）");
                    print_diagnostics(&resp);
                }
                for d in &by_day {
                    let date = d.get("date").and_then(|v| v.as_str()).unwrap_or("-");
                    let n = d.get("matches").and_then(|v| v.as_u64()).unwrap_or(0);
                    let files = d
                        .get("files")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    println!("  {}  {:>9} 行  ({} 个文件)", date, n, files.len());
                    // 多机预设里同一个路径会在每台机器各出现一次，只打路径会看着像重复行
                    let multi_server = resp
                        .get("scope")
                        .and_then(|s| s.get("serverCount"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        > 1;
                    for f in files.iter().take(5) {
                        let path = f.get("path").and_then(|v| v.as_str()).unwrap_or("");
                        let c = f.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
                        if multi_server {
                            let sname = f.get("serverName").and_then(|v| v.as_str()).unwrap_or("");
                            println!("      {:>9}  {}:{}", c, sname, path);
                        } else {
                            println!("      {:>9}  {}", c, path);
                        }
                    }
                    if files.len() > 5 {
                        println!("      ... 另 {} 个文件", files.len() - 5);
                    }
                }
                println!("  {}", "─".repeat(60));
                let total = resp.get("totalMatches").and_then(|v| v.as_u64()).unwrap_or(0);
                println!(
                    "  合计 {} 行命中。下钻某天：stool log search {} '{}' --date <上面的日期>",
                    total, preset_id, keyword
                );
                return Ok(());
            }

            if let Some(matches) = resp.get("matches").and_then(|v| v.as_array()) {
                for r in matches {
                    let sname = r.get("serverName").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(error) = r.get("error").and_then(|v| v.as_str()) {
                        if !error.is_empty() {
                            println!("  ❌ {} 连接/执行失败: {}", sname, error);
                            continue;
                        }
                    }
                    if let Some(lines_arr) = r.get("lines").and_then(|v| v.as_array()) {
                        let match_count = r.get("matchCount").and_then(|v| v.as_u64()).unwrap_or(0);
                        if match_count == 0 {
                            // 该服务器被截断且无命中：不能断言「没有」，只能说明「范围内没搜到」
                            if r.get("truncated").and_then(|v| v.as_bool()).unwrap_or(false) {
                                println!("  {} (无匹配 — ⚠️ 该服务器输出被截断，结论不可信)", sname);
                            } else {
                                println!("  {} (无匹配)", sname);
                            }
                        } else {
                            for line in lines_arr {
                                // lines 可能是字符串（tail）或对象 {content, isMatch, lineNum}（search）
                                let text = line
                                    .as_str()
                                    .or_else(|| {
                                        line.get("content").and_then(|v| v.as_str())
                                    })
                                    .unwrap_or("");
                                if !text.is_empty() {
                                    println!("  {}", text);
                                }
                            }
                        }
                    }
                }
                // 结论行：区分「真无匹配」/「部分失败」/「全部失败」三种语义，
                // 让读输出的 AI 无法把失败误读成「线上未发生」。
                let total = resp.get("totalMatches").and_then(|v| v.as_u64()).unwrap_or(0);
                let failed = resp
                    .get("failedServers")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                println!("  {}", "─".repeat(60));
                if !failed.is_empty() {
                    println!(
                        "  ❗ {} 台服务器检索失败：{}",
                        failed.len(),
                        failed
                            .iter()
                            .map(|f| f["serverName"].as_str().unwrap_or(""))
                            .collect::<Vec<_>>()
                            .join("、")
                    );
                    println!("  ⚠️  上述节点的日志未被检索，本次结果不代表全貌，不可据此断定「未发生」");
                } else if total == 0 {
                    println!("  ℹ️  检索范围内未出现该关键词（范围见上方「检索范围」行）");
                }
                // 0 命中自查提示 / 部分失败警示（core 注入 hint 字段；文本模式随结论输出）
                if let Some(hint) = resp.get("hint").and_then(|v| v.as_str()) {
                    if !hint.is_empty() {
                        println!("  💡 {}", hint);
                    }
                }
            }
        }
        LogCommands::Tail { preset_id, lines, json } => {
            runtime.set_json(*json);
            let actual_id = resolve_preset_id(runtime, preset_id).await?;
            // CoreService log_tail returns a static result (not streaming)
            let resp: serde_json::Value = runtime
                .core
                .log_tail(&actual_id, *lines)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if runtime.json_mode {
                print_json(&resp);
                return Ok(());
            }
            if let Some(results) = resp.get("results").and_then(|v| v.as_array()) {
                for r in results {
                    let sname = r.get("serverName").and_then(|v| v.as_str()).unwrap_or("");
                    let sid = r.get("serverId").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(error) = r.get("error").and_then(|v| v.as_str()) {
                        if !error.is_empty() {
                            eprintln!("  ❌ {} ({}) 错误: {}", sid, sname, error);
                        }
                    }
                    if let Some(lines_arr) = r.get("lines").and_then(|v| v.as_array()) {
                        for line in lines_arr {
                            if let Some(l) = line.as_str() {
                                println!("  {}", l);
                            }
                        }
                    }
                }
            }
        }
        LogCommands::Context {
            preset_id,
            server_id,
            line_num,
            context_lines,
            json,
        } => {
            runtime.set_json(*json);
            let actual_id = resolve_preset_id(runtime, preset_id).await?;
            let resp: serde_json::Value = runtime
                .core
                .log_context(&actual_id, server_id, *line_num, *context_lines)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))?;
            if runtime.json_mode {
                print_json(&resp);
                return Ok(());
            }
            let sname = resp
                .get("serverName")
                .and_then(|v| v.as_str())
                .unwrap_or(server_id);
            let start = resp.get("start").and_then(|v| v.as_u64()).unwrap_or(0);
            let end = resp.get("end").and_then(|v| v.as_u64()).unwrap_or(0);
            println!(
                "\n  📋 日志上下文: {} (行 {} 周边, 范围 {}-{})",
                sname, line_num, start, end
            );
            println!("  {}", "─".repeat(60));
            if let Some(lines) = resp.get("lines").and_then(|v| v.as_array()) {
                for l in lines {
                    let ln = l
                        .get("lineNum")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let content = l
                        .get("content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let marker = if ln as usize == *line_num {
                        "▶"
                    } else {
                        " "
                    };
                    println!("  {} {:>6} │ {}", marker, ln, content);
                }
            } else {
                println!("  (无上下文内容)");
            }
        }
    }
    Ok(())
}


async fn resolve_preset_id(runtime: &mut CliRuntime, preset_id: &str) -> Result<String> {
    if let Ok(idx) = preset_id.parse::<usize>() {
        let presets: serde_json::Value = runtime
            .core
            .get_log_presets()
            .await
            .map_err(|e| anyhow::anyhow!("{}", e))?;
        let presets = presets.as_array().cloned().unwrap_or_default();
        if idx == 0 || idx > presets.len() {
            anyhow::bail!("预设序号 {} 超出范围 (1-{})", idx, presets.len());
        }
        let actual_id = presets
            .get(idx - 1)
            .and_then(|p| p.get("id").and_then(|v| v.as_str()))
            .unwrap_or("");
        if actual_id.is_empty() {
            anyhow::bail!("预设 #{} 没有有效 ID", idx);
        }
        return Ok(actual_id.to_string());
    }
    Ok(preset_id.to_string())
}

/// 打印 0 命中的检索诊断（#DIR/#BASE/#LS/#FILES）。
///
/// 有它才能区分三种「0 命中」：目录不对/无权限、匹配到 0 个文件、匹配到了但关键字没命中。
/// 生产机上就是因为没有这层信息，把「命令没跑对」当成了「线上没发生」。
fn print_diagnostics(resp: &serde_json::Value) {
    let Some(diags) = resp.get("diagnostics").and_then(|v| v.as_array()) else {
        return;
    };
    if diags.is_empty() {
        return;
    }
    println!("  \u{1F50E} 检索诊断（0 命中的原因线索）：");
    for d in diags.iter().filter_map(|v| v.as_str()) {
        println!("      {}", d);
    }
}

