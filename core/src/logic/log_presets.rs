use super::ssh;
use regex::Regex;
use rusqlite::params;
use serde_json::{Value, json};

impl super::CoreService {
    pub async fn get_log_presets(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT * FROM log_presets ORDER BY name")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    let server_ids: String = row.get("serverIds")?;
                    let keywords_str: String =
                        row.get("keywords").unwrap_or_else(|_| "[]".to_string());
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "name": row.get::<_, String>("name")?,
                        "serverIds": serde_json::from_str::<Value>(&server_ids)
                            .unwrap_or(Value::Array(vec![])),
                        "logPath": row.get::<_, String>("logPath")?,
                        "logType": row.get::<_, String>("logType")?,
                        "maxLines": row.get::<_, i64>("maxLines")?,
                        "presetGroup": row.get::<_, Option<String>>("presetGroup")?,
                        "keywords": serde_json::from_str::<Value>(&keywords_str)
                            .unwrap_or(Value::Array(vec![])),
                    }))
                })
                .map_err(|e| e.to_string())?;
            let presets: Result<Vec<Value>, _> = rows.collect();
            presets.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_log_preset(&self, params: Value) -> Result<Value, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let name = params["name"].as_str().unwrap_or("").to_string();
        let server_ids =
            serde_json::to_string(&params["serverIds"]).unwrap_or_else(|_| "[]".to_string());
        let log_path = params["logPath"].as_str().unwrap_or("").to_string();
        let log_type = params["logType"].as_str().unwrap_or("file").to_string();
        let max_lines = params["maxLines"].as_i64().unwrap_or(100);
        let preset_group = params.get("presetGroup").and_then(|v| v.as_str());
        let keywords =
            serde_json::to_string(&params["keywords"]).unwrap_or_else(|_| "[]".to_string());
        self.with_db(|db| {
            db.conn_mut().execute(
                "INSERT INTO log_presets (id, name, serverIds, logPath, logType, maxLines, presetGroup, keywords, createdAt, updatedAt) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, datetime('now'), datetime('now'))",
                params![id, name, server_ids, log_path, log_type, max_lines, preset_group, keywords],
            ).map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id, "name": name}))
    }

    pub async fn update_log_preset(&self, id: &str, params: Value) -> Result<Value, String> {
        let name = params["name"].as_str().unwrap_or("").to_string();
        let server_ids =
            serde_json::to_string(&params["serverIds"]).unwrap_or_else(|_| "[]".to_string());
        let log_path = params["logPath"].as_str().unwrap_or("").to_string();
        let log_type = params["logType"].as_str().unwrap_or("file").to_string();
        let max_lines = params["maxLines"].as_i64().unwrap_or(100);
        let preset_group = params.get("presetGroup").and_then(|v| v.as_str());
        let keywords =
            serde_json::to_string(&params["keywords"]).unwrap_or_else(|_| "[]".to_string());
        self.with_db(|db| {
            db.conn_mut().execute(
                "UPDATE log_presets SET name=?2, serverIds=?3, logPath=?4, logType=?5, maxLines=?6, presetGroup=?7, keywords=?8 WHERE id=?1",
                params![id, name, server_ids, log_path, log_type, max_lines, preset_group, keywords],
            ).map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    pub async fn delete_log_preset(&self, id: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("DELETE FROM log_presets WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    // ============ Log Aggregator ============

    pub async fn log_tail(&self, preset_id: &str, lines: usize) -> Result<Value, String> {
        // Get preset from database
        let preset = self.with_db(|db| {
            db.conn()
                .query_row(
                    "SELECT * FROM log_presets WHERE id = ?1",
                    params![preset_id],
                    |row| {
                        Ok(json!({
                            "id": row.get::<_, String>("id")?,
                            "name": row.get::<_, String>("name")?,
                            "serverIds": row.get::<_, String>("serverIds")?,
                            "logPath": row.get::<_, String>("logPath")?,
                            "logType": row.get::<_, String>("logType")?,
                            "maxLines": row.get::<_, i64>("maxLines")?,
                        }))
                    },
                )
                .map_err(preset_not_found_err(preset_id))
        })?;

        let server_ids: Vec<String> = match &preset["serverIds"] {
            Value::Array(arr) => arr.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
            _ => Vec::new(),
        };
        if server_ids.is_empty() {
            return Err(format!("预设 {} 没有配置服务器", preset_id));
        }

        let log_path = preset["logPath"].as_str().unwrap_or("");
        if log_path.trim().is_empty() {
            return Err(format!("预设 {} 没有配置日志路径", preset_id));
        }

        // Build tail command based on log type
        let cmd = build_tail_command(&preset, lines);
        let mut results = Vec::new();

        for server_id in &server_ids {
            // Get server info
            let server = self.with_db(|db| {
                db.conn()
                    .query_row(
                        "SELECT * FROM servers WHERE id = ?1",
                        params![server_id],
                        |row| {
                            Ok(json!({
                                "id": row.get::<_, String>("id")?,
                                "name": row.get::<_, String>("name")?,
                                "host": row.get::<_, String>("host")?,
                                "port": row.get::<_, i64>("port")?,
                                "username": row.get::<_, String>("username")?,
                                "password": row.get::<_, Option<String>>("password")?,
                                "sshKeyPath": row.get::<_, Option<String>>("sshKeyPath")?,
                            }))
                        },
                    )
                    .map_err(|e| e.to_string())
            });

            let Ok(s) = server else {
                continue;
            };

            let host = s["host"].as_str().unwrap_or("").to_string();
            let port = s["port"].as_u64().unwrap_or(22) as u32;
            let username = s["username"].as_str().unwrap_or("").to_string();
            let raw_password = s
                .get("password")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let ssh_key_path = s
                .get("sshKeyPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());

            // 解密密码
            let password = raw_password.map(|pw| crate::encryption::try_decrypt_password(&pw));

            let config = ssh::SshServerConfig {
                id: server_id.clone(),
                name: s["name"].as_str().unwrap_or("").to_string(),
                host,
                port,
                username,
                password,
                ssh_key_path,
            };

            // Connect if not already connected
            if !self.ssh.is_connected(server_id) {
                if let Err(e) = self.ssh.connect(&config) {
                    results.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "error": e,
                        "lines": []
                    }));
                    continue;
                }
            }

            // Execute tail command
            let output = self.ssh.exec_command(server_id, &cmd);
            match output {
                Ok(exec_result) => {
                    let line_list: Vec<String> = exec_result
                        .output
                        .lines()
                        .map(|l| l.to_string())
                        .take(lines)
                        .collect();
                    results.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "lines": line_list,
                        "error": if !exec_result.success { Some(exec_result.error_output) } else { None }
                    }));
                }
                Err(e) => {
                    results.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "error": e,
                        "lines": []
                    }));
                }
            }
        }

        Ok(json!({"presetId": preset_id, "lines": results.len(), "results": results}))
    }

    /// Load more historical log lines for an active stream.
    /// Queries each server for older lines beyond the current count
    /// and returns them as a list of {serverId, serverName, lines[]}.
    pub async fn load_more_logs(
        &self,
        preset_id: &str,
        current_count: usize,
        batch_size: usize,
    ) -> Result<Value, String> {
        let presets = self.get_log_presets().await?;
        let empty_vec = vec![];
        let preset_list = presets.as_array().unwrap_or(&empty_vec);
        if preset_list.is_empty() {
            return Ok(json!({"lines": 0, "results": []}));
        }
	let preset = preset_list
            .iter()
            .find(|p| p["id"].as_str() == Some(preset_id))
            .unwrap_or_else(|| &preset_list[0]); // fallback to first preset

	let server_ids: Vec<String> =
	    serde_json::from_value(preset["serverIds"].clone()).unwrap_or_default();

        if server_ids.is_empty() {
            return Ok(json!({"lines": 0, "results": [], "note": "No servers configured"}));
        }

        let log_type = preset["logType"].as_str().unwrap_or("file");
        let log_path = preset["logPath"].as_str().unwrap_or("");
        let mut results = Vec::new();

        for server_id in &server_ids {
            let server = self.with_db(|db| {
                db.conn()
                    .query_row(
                        "SELECT * FROM servers WHERE id = ?1",
                        params![server_id],
                        |row| {
                            Ok(json!({
                                "id": row.get::<_, String>("id")?,
                                "name": row.get::<_, String>("name")?,
                                "host": row.get::<_, String>("host")?,
                                "port": row.get::<_, i64>("port")?,
                                "username": row.get::<_, String>("username")?,
                                "password": row.get::<_, Option<String>>("password")?,
                                "sshKeyPath": row.get::<_, Option<String>>("sshKeyPath")?,
                            }))
                        },
                    )
                    .map_err(|e| e.to_string())
            });

            let Ok(s) = server else { continue };

            let host = s["host"].as_str().unwrap_or("").to_string();
            let port = s["port"].as_u64().unwrap_or(22) as u32;
            let username = s["username"].as_str().unwrap_or("").to_string();
            let raw_password = s.get("password").and_then(|v| v.as_str()).map(|s| s.to_string());
            let ssh_key_path = s
                .get("sshKeyPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let password = raw_password.map(|pw| crate::encryption::try_decrypt_password(&pw));

            let config = ssh::SshServerConfig {
                id: server_id.clone(),
                name: s["name"].as_str().unwrap_or("").to_string(),
                host, port, username, password, ssh_key_path,
            };

            if !self.ssh.is_connected(server_id) {
                if let Err(e) = self.ssh.connect(&config) {
                    results.push(json!({"serverId": server_id, "serverName": s["name"], "error": e, "lines": []}));
                    continue;
                }
            }

            // Build a command that reads (current_count + batch_size) lines from the end,
            // then takes only the first `batch_size` (the oldest portion of the window).
            // This gives us lines that come BEFORE the currently displayed log lines.
            let cmd = match log_type {
                "docker" => {
                    let containers: Vec<String> = log_path.split('\n')
                        .filter(|c| !c.trim().is_empty()).map(|c| c.trim().to_string()).collect();
                    if containers.is_empty() { continue; }
                    let c = &containers[0];
                    format!("docker logs --tail {} {} 2>&1 | head -n {}", current_count + batch_size, c, batch_size)
                }
                "journal" => {
                    format!("journalctl -n {} --no-pager -o cat | head -n {}", current_count + batch_size, batch_size)
                }
                _ => {
                    // For file logs: get last N+M lines, then take first M
                    format!("tail -n {} {} 2>/dev/null | head -n {}", current_count + batch_size, log_path, batch_size)
                }
            };

            match self.ssh.exec_command(server_id, &cmd) {
                Ok(output) => {
                    let lines: Vec<String> = output.output.lines()
                        .map(|l| l.to_string())
                        .filter(|l| !l.trim().is_empty())
                        .collect();
                    results.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "lines": lines,
                    }));
                }
                Err(e) => {
                    results.push(json!({"serverId": server_id, "serverName": s["name"], "error": e, "lines": []}));
                }
            }
        }

        Ok(json!({"lines": results.len(), "results": results}))
    }

    pub async fn log_search(
        &self,
        preset_id: &str,
        keyword: &str,
        lines: usize,
        date: Option<&str>,
        days: Option<u64>,
        regex_mode: bool,
        summary: bool,
    ) -> Result<Value, String> {
        // 日期参数校验前置：非法 --date 曾被静默忽略并退化为「全量搜索」——用户以为
        // 在查某一天，实际拿到无关全量结果，且无任何提示。这里直接报错，避免误导排障结论。
        let date = normalize_search_date(date)?;
        // 天数上限显式报错（历史实现是静默 min(30)，回显却是原值 —— 说的和做的不是一回事）。
        if let Some(n) = days {
            if n > MAX_SEARCH_DAYS {
                return Err(format!(
                    "--days {} 超出单次上限 {} 天。请分批查（例如 --date 逐天，或 --days {}），\
                     否则会生成上万个 find 条件把远程 shell 拖死",
                    n, MAX_SEARCH_DAYS, MAX_SEARCH_DAYS
                ));
            }
        }

        let spec = LogKeywordSpec::parse(keyword, regex_mode);
        if spec.is_empty() {
            // 与正常返回保持同一字段结构，避免调用方读不到 scope/truncated 而崩溃
            return Ok(json!({
                "presetId": preset_id,
                "keyword": keyword,
                "matches": [],
                "totalMatches": 0,
                "truncated": false,
                "scope": Value::Null,
            }));
        }

        // Get preset from database
        let preset = self.with_db(|db| {
            db.conn()
                .query_row(
                    "SELECT * FROM log_presets WHERE id = ?1",
                    params![preset_id],
                    |row| {
                        Ok(json!({
                            "id": row.get::<_, String>("id")?,
                            "name": row.get::<_, String>("name")?,
                            "serverIds": row.get::<_, String>("serverIds")?,
                            "logPath": row.get::<_, String>("logPath")?,
                            "logType": row.get::<_, String>("logType")?,
                        }))
                    },
                )
                .map_err(preset_not_found_err(preset_id))
        })?;

        let server_ids: Vec<String> = match &preset["serverIds"] {
            Value::Array(arr) => arr.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
            _ => Vec::new(),
        };
        if server_ids.is_empty() {
            return Err(format!("预设 {} 没有配置服务器", preset_id));
        }

        let log_path = preset["logPath"].as_str().unwrap_or("");
        if log_path.trim().is_empty() {
            return Err(format!("预设 {} 没有配置日志路径", preset_id));
        }

        let cmd = if summary {
            build_count_command(&preset, keyword, date.as_deref(), days, regex_mode)
        } else {
            build_grep_command(&preset, keyword, lines, date.as_deref(), days, regex_mode)
        };
        let mut matches = Vec::new();
        // summary 模式：远程只回「文件|命中行数」，本地按日期聚合。
        // 这样输出体积与命中数无关（几百字节），彻底避开 1MB 单命令输出上限 ——
        // 上下文模式在 7 天窗口下必然撞上限，parse 完只剩 1 条 match，等于不可用。
        let mut per_file_counts: Vec<(String, String, u64)> = Vec::new();
        // 诊断行（#DIR/#BASE/find 报错）：0 命中时用来区分「没文件」和「命令失败」
        let mut diagnostics: Vec<String> = Vec::new();
        // 是否有服务器命中输出截断（1MB 上限）——截断会让结果不完整，必须回传给用户，
        // 否则「只搜到 1 条」会被误读为「线上只发生过 1 次」。
        let mut truncated_any = false;
        // 检索失败的服务器（连不上/命令执行失败）。CLI 与 MCP 调用方**必须**据此判定
        // 「本次搜索无效」而不是「无匹配」——含混的失败态会让 AI 编造结论。
        let mut failed_servers: Vec<Value> = Vec::new();

        for server_id in &server_ids {
            let server = self.with_db(|db| {
                db.conn()
                    .query_row(
                        "SELECT * FROM servers WHERE id = ?1",
                        params![server_id],
                        |row| {
                            Ok(json!({
                                "id": row.get::<_, String>("id")?,
                                "name": row.get::<_, String>("name")?,
                                "host": row.get::<_, String>("host")?,
                                "port": row.get::<_, i64>("port")?,
                                "username": row.get::<_, String>("username")?,
                                "password": row.get::<_, Option<String>>("password")?,
                                "sshKeyPath": row.get::<_, Option<String>>("sshKeyPath")?,
                            }))
                        },
                    )
                    .map_err(|e| e.to_string())
            });

            let Ok(s) = server else {
                continue;
            };

            let host = s["host"].as_str().unwrap_or("").to_string();
            let port = s["port"].as_u64().unwrap_or(22) as u32;
            let username = s["username"].as_str().unwrap_or("").to_string();
            let raw_password = s
                .get("password")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let ssh_key_path = s
                .get("sshKeyPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());

            // 解密密码（与 logs_start_stream 一致）
            let password = raw_password.map(|pw| crate::encryption::try_decrypt_password(&pw));

            // 连接失败时要报出「哪台机器连不上」，方便用户定位是 VPN/网络还是配置问题
            let host_for_err = format!("{}:{}", host, port);

            let config = ssh::SshServerConfig {
                id: server_id.clone(),
                name: s["name"].as_str().unwrap_or("").to_string(),
                host,
                port,
                username,
                password,
                ssh_key_path,
            };

            if !self.ssh.is_connected(server_id) {
                if let Err(e) = self.ssh.connect(&config) {
                    failed_servers.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "host": host_for_err,
                        "error": e,
                    }));
                    matches.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "matchCount": 0,
                        "lines": [],
                        "error": e
                    }));
                    continue;
                }
            }

            let output = self.ssh.exec_command(server_id, &cmd);
            let output = match output {
                Ok(r) => Ok(r),
                Err(e) => {
                    // 连接可能已断开，重连一次
                    log::warn!(
                        "[log_search] exec_command failed for {}, retrying: {}",
                        server_id,
                        e
                    );
                    self.ssh.disconnect(server_id);
                    if let Err(re) = self.ssh.connect(&config) {
                        Err(format!("重连失败: {}", re))
                    } else {
                        self.ssh.exec_command(server_id, &cmd)
                    }
                }
            };
            match output {
                Ok(exec_result) => {
                    if summary {
                        if exec_result.truncated {
                            truncated_any = true;
                        }
                        let sname = s["name"].as_str().unwrap_or("").to_string();
                        for (path, count) in parse_count_output(&exec_result.output) {
                            per_file_counts.push((path, sname.clone(), count));
                        }
                        diagnostics.extend(parse_count_diagnostics(&exec_result.output));
                        continue;
                    }
                    let numbered = preset["logType"].as_str().unwrap_or("file") != "journalctl";
                    let lines = parse_grep_output(&exec_result.output, &spec, numbered);
                    let match_count = lines
                        .iter()
                        .filter(|l| l["isMatch"].as_bool().unwrap_or(false))
                        .count();
                    if exec_result.truncated {
                        truncated_any = true;
                    }
                    matches.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "matchCount": match_count,
                        "truncated": exec_result.truncated,
                        "lines": lines
                    }));
                }
                Err(e) => {
                    failed_servers.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "host": host_for_err,
                        "error": e,
                    }));
                    matches.push(json!({
                        "serverId": server_id,
                        "serverName": s["name"],
                        "matchCount": 0,
                        "lines": [],
                        "error": e
                    }));
                }
            }
        }

        // 检索范围回显：让「无匹配」可被区分为「线上确实没有」与「检索范围/截断异常」。
        // 缺了它，用户无从判断结果是否可信（曾因此把「没搜到」误读为「从未发生」）。
        let by_day = if summary {
            summarize_by_day(&per_file_counts)
        } else {
            Vec::new()
        };
        let total_matches: usize = if summary {
            by_day
                .iter()
                .map(|d| d["matches"].as_u64().unwrap_or(0) as usize)
                .sum()
        } else {
            matches
                .iter()
                .map(|m| m["matchCount"].as_u64().unwrap_or(0) as usize)
                .sum()
        };
        let scope = json!({
            "logPaths": preset["logPath"].as_str().unwrap_or(""),
            "serverCount": server_ids.len(),
            "date": date,
            "days": days,
            // 实际生效的天数 = 传入值（超上限已在上方报错），保证「回显 == 执行」
            "effectiveDays": days,
            "daysCap": MAX_SEARCH_DAYS,
            "contextLines": lines,
            "summary": summary,
            "historical": date.is_some() || days.is_some(),
        });

        // 全部服务器都失败 → 这不是「无匹配」，是「本次搜索根本没执行成功」。
        // 必须返回 Err，让调用方（CLI 退出码 / MCP 错误 / AI）明确区分两者。
        // 历史缺陷：失败被塞进 matches 当 0 匹配返回，AI 据此断言「线上未发生」。
        if let Some(msg) = all_servers_failed_message(&failed_servers, server_ids.len()) {
            return Err(msg);
        }

        let mut resp = json!({
            "presetId": preset_id,
            "keyword": keyword,
            "summary": summary,
            "byDay": by_day,
            // 只在 0 命中时回传诊断：#DIR/#BASE/#LS/#FILES 用来区分
            // 「目录不对 / 没匹配到文件 / 匹配到了但没命中」。有结果时不需要噪音。
            "diagnostics": if total_matches == 0 { diagnostics } else { Vec::new() },
            "matches": matches,
            "totalMatches": total_matches,
            "truncated": truncated_any,
            "failedServers": failed_servers,
            "failedCount": failed_servers.len(),
            "scope": scope,
        });
        if total_matches == 0 && failed_servers.is_empty() {
            // 0 命中防呆：AI/用户拿到空结果常盲目连试或自造参数（--grep 不存在）。
            // 以独立 hint 字段附加自查顺序，消费方读不到该字段不受影响（新增字段向后兼容）。
            resp["hint"] = json!(format!(
                "0 命中。自查：①stool log tail {} 20 确认日志源有输出 \
                 ②关键词试小写/更短片段 ③历史日志加 --date YYYY-MM-DD 或 --days N",
                preset_id
            ));
        } else if let Some(hint) = partial_failure_hint(&failed_servers) {
            resp["hint"] = json!(hint);
        }
        Ok(resp)
    }

    /// Load context lines around a specific line number from a specific server.
    /// Returns `context_lines` lines (half before, half after the given line_num).
    pub async fn log_context(
        &self,
        preset_id: &str,
        server_id: &str,
        line_num: usize,
        context_lines: usize,
    ) -> Result<Value, String> {
        let half = context_lines / 2;
        let start = if line_num > half { line_num - half } else { 1 };
        let end = line_num + half;

        let preset = self.with_db(|db| {
            db.conn()
                .query_row(
                    "SELECT * FROM log_presets WHERE id = ?1",
                    params![preset_id],
                    |row| {
                        Ok(json!({
                            "id": row.get::<_, String>("id")?,
                            "logPath": row.get::<_, String>("logPath")?,
                            "logType": row.get::<_, String>("logType")?,
                        }))
                    },
                )
                .map_err(preset_not_found_err(preset_id))
        })?;

        let log_type = preset["logType"].as_str().unwrap_or("file");
        let log_path = preset["logPath"].as_str().unwrap_or("");

        let server = self.with_db(|db| {
            db.conn()
                .query_row(
                    "SELECT * FROM servers WHERE id = ?1",
                    params![server_id],
                    |row| {
                        Ok(json!({
                            "id": row.get::<_, String>("id")?,
                            "name": row.get::<_, String>("name")?,
                            "host": row.get::<_, String>("host")?,
                            "port": row.get::<_, i64>("port")?,
                            "username": row.get::<_, String>("username")?,
                            "password": row.get::<_, Option<String>>("password")?,
                            "sshKeyPath": row.get::<_, Option<String>>("sshKeyPath")?,
                        }))
                    },
                )
                .map_err(|e| e.to_string())
        })?;

        let host = server["host"].as_str().unwrap_or("").to_string();
        let port = server["port"].as_u64().unwrap_or(22) as u32;
        let username = server["username"].as_str().unwrap_or("").to_string();
        let raw_password = server.get("password").and_then(|v| v.as_str()).map(|s| s.to_string());
        let ssh_key_path = server
            .get("sshKeyPath")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let password = raw_password.map(|pw| crate::encryption::try_decrypt_password(&pw));

        let config = ssh::SshServerConfig {
            id: server_id.to_string(),
            name: server["name"].as_str().unwrap_or("").to_string(),
            host, port, username, password, ssh_key_path,
        };

        if !self.ssh.is_connected(server_id) {
            self.ssh.connect(&config).map_err(|e| e.to_string())?;
        }

        let cmd = build_context_command(log_type, log_path, start, end);
        let output = self.ssh.exec_command(server_id, &cmd).map_err(|e| e.to_string())?;

        let lines: Vec<Value> = output.output
            .lines()
            .filter(|l| !l.trim().is_empty())
            .enumerate()
            .map(|(i, content)| {
                json!({"lineNum": start + i, "content": content.to_string()})
            })
            .collect();

        Ok(json!({
            "serverId": server_id,
            "serverName": server["name"],
            "lines": lines,
            "start": start,
            "end": end,
        }))
    }
}

/// Map a SQLite "no rows" error into a clear "preset not found" hint,
/// so callers (GUI/CLI) can tell the user to re-check the preset id.
fn preset_not_found_err(preset_id: &str) -> impl Fn(rusqlite::Error) -> String {
    let id = preset_id.to_string();
    move |e: rusqlite::Error| {
        if matches!(e, rusqlite::Error::QueryReturnedNoRows) {
            format!("日志预设 {} 不存在（可用 stool log list 核对 id）", id)
        } else {
            e.to_string()
        }
    }
}

fn build_tail_command(preset: &Value, lines: usize) -> String {
    let log_type = preset["logType"].as_str().unwrap_or("file");
    let log_path = preset["logPath"].as_str().unwrap_or("");

    match log_type {
        "docker" => {
            let containers: Vec<String> = log_path
                .split('\n')
                .filter(|c| !c.trim().is_empty())
                .map(|c| c.trim().to_string())
                .collect();
            if containers.is_empty() {
                return "echo 'No containers configured'".to_string();
            }
            containers
                .iter()
                .map(|c| format!("docker logs --tail {} '{}'", lines, c))
                .collect::<Vec<_>>()
                .join(" ; ")
        }
        "journalctl" => {
            let units: Vec<String> = log_path
                .split('\n')
                .filter(|u| !u.trim().is_empty())
                .map(|u| u.trim().to_string())
                .collect();
            if units.is_empty() {
                format!("journalctl -n {} --no-pager 2>/dev/null", lines)
            } else {
                let unit_args: Vec<String> = units.iter().map(|u| format!("-u '{}'", u)).collect();
                format!(
                    "journalctl {} -n {} --no-pager 2>/dev/null",
                    unit_args.join(" "),
                    lines
                )
            }
        }
        _ => {
            let paths: Vec<String> = log_path
                .split('\n')
                .filter(|p| !p.trim().is_empty())
                .map(|p| p.trim().to_string())
                .collect();
            if paths.is_empty() {
                return "echo 'No log paths configured'".to_string();
            }
            let q = |p: &str| shell_quote_path(p);
            format!(
                "tail -n {} {} 2>/dev/null",
                lines,
                paths.iter().map(|p| q(p)).collect::<Vec<_>>().join(" ")
            )
        }
    }
}

/// Shell-引用路径，将 ~ 展开为 $HOME（在引号外）
/// 与前端 quotePath() 逻辑一致
fn shell_quote_path(p: &str) -> String {
    if let Some(rest) = p.strip_prefix('~') {
        if rest.is_empty() {
            "$HOME".to_string()
        } else {
            let escaped = rest.replace('\'', "'\\''");
            format!("$HOME'{}'", escaped)
        }
    } else {
        format!("'{}'", p.replace('\'', "'\\''"))
    }
}

/// 单次历史查询允许的最大天数（显式上限，超了报错而不是静默夹断）。
///
/// 取值理由：按文件名日期匹配，一天一个轮转文件；365 天覆盖「查一年内某次故障」，
/// 同时防止 --days 99999 生成上万个 find 条件把远程 shell 拖死。
const MAX_SEARCH_DAYS: u64 = 365;

/// 校验并归一化 `--date` 参数。
///
/// 历史实现：`date_name_filters` 解析失败会返回空串，调用方见过滤条件为空就直接
/// 走「全量搜索」分支——用户以为在查某一天，实际拿到无关的全量结果且无任何提示，
/// 排障结论会被直接带偏。这里在入口处显式报错，绝不静默换语义。
fn normalize_search_date(date: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = date else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        Ok(d) => Ok(Some(d.format("%Y-%m-%d").to_string())),
        Err(_) => Err(format!(
            "日期格式不正确: \"{}\"（应为 YYYY-MM-DD，如 2026-09-11）。\
             若想查最近若干天请改用 --days N",
            trimmed
        )),
    }
}

/// 生成 shell case 的日期通配分支（替代 find -name）。
///
/// 为什么不用 find：生产机实测 find DIR -maxdepth 1 只打印目录本身、枚举不到子项
/// （同机 ls 正常），于是所有历史查询静默 0 命中 —— 症状与「目录里真没文件」一样，
/// 排查代价极高。shell 通配由 shell 自己展开，不依赖 find 的实现。
fn shell_date_case_pattern(date: Option<&str>, days: Option<u64>) -> String {
    // 既没给 --date 也没给 --days = 查「当前日志文件」，不做任何文件名日期过滤。
    // （早期漏了这个早退，会把无日期参数误当成「只看今天」，把活动日志也过滤掉。）
    if date.is_none() && days.is_none() {
        return String::new();
    }
    if date.is_none() {
        let n = days.unwrap_or(1).max(1).min(MAX_SEARCH_DAYS) as i64;
        let today = chrono::Local::now().date_naive();
        let mut parts: Vec<String> = Vec::new();
        for i in 0..n {
            let d = today - chrono::Duration::days(i);
            parts.push(format!("*{}*", d.format("%Y-%m-%d")));
            parts.push(format!("*{}*", d.format("%Y%m%d")));
        }
        return parts.join("|");
    }
    let Some(date) = date else {
        return String::new();
    };
    let Ok(d) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
        return String::new();
    };
    let mut parts = vec![format!("*{}*", d.format("%Y-%m-%d"))];
    parts.push(format!("*{}*", d.format("%Y%m%d")));
    parts.join("|")
}

/// 生成历史轮转日志的 find -name 匹配条件（按文件名中的日期后缀对齐，而非 mtime）。
///
/// 背景：gzip 轮转日志的文件名后缀等于「数据日期」，而 mtime 是「压缩/轮转时间」（多为次日），
/// 旧实现用 `-newermt` 按 mtime 匹配会有一天的数据偏移（搜 08-19 命中 08-18 数据）。
/// 这里改为匹配文件名后缀，常见两种命名：`app.log.2026-08-06(.gz)` 与 `app.log-20260806(.gz)`；
/// 当日日期同时出现在未轮转（无日期后缀）的活动日志中，故当天额外纳入 `$BASE`。
#[allow(dead_code)]
fn date_name_filters(date: Option<&str>, days: Option<u64>) -> String {
    let today = chrono::Local::now().date_naive();
    let today_iso = today.format("%Y-%m-%d").to_string();
    let mut dates: Vec<chrono::NaiveDate> = Vec::new();
    if let Some(d) = date {
        if let Ok(parsed) = chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d") {
            dates.push(parsed);
        }
    } else {
        // ★ 这里**不能**再夹断。历史上是 .min(30)，于是 --days 90 实际只查 30 天，
        // 而 scope 回报的却是用户传的 90 —— 回显与真实执行不一致，用户以为查了 90 天。
        // 2026-10-30 实测：--days 30/90/200 的结果行数几乎相同（35477/35474/35477）。
        // 超上限由 log_search 入口显式报错（见 MAX_SEARCH_DAYS），绝不静默换语义。
        let n = days.unwrap_or(1).max(1) as i64;
        for i in 0..n {
            dates.push(today - chrono::Duration::days(i));
        }
    }
    let mut filters: Vec<String> = Vec::new();
    for d in &dates {
        let iso = d.format("%Y-%m-%d").to_string();
        let compact = d.format("%Y%m%d").to_string();
        filters.push(format!("-name \"*{}*\"", iso));
        if compact != iso {
            filters.push(format!("-name \"*{}*\"", compact));
        }
        if iso == today_iso {
            filters.push("-name \"$BASE\"".to_string());
        }
    }
    if filters.is_empty() {
        String::new()
    } else if filters.len() == 1 {
        filters[0].clone()
    } else {
        format!("\\( {} \\)", filters.join(" -o "))
    }
}

/// 搜索关键字的匹配规格：把用户输入的单个 keyword 编译成两份东西
///   1. 远端 grep 表达式（`grep_flag` + `pattern`）
///   2. 本地判定器（`is_match`），用于给上下文行回填 `isMatch`
///
/// 语义：
///   - 默认整串字面量匹配（`grep -F`），与历史行为一致
///   - 含 `|`（或 shell 转义写法 `\|`）时按 OR 拆分，每支仍按字面量处理（`grep -E`）
///   - `--regex/-E` 时整串作为 ERE 正则原样下传
pub struct LogKeywordSpec {
    /// grep 选项：`-F` 字面量 / `-E` 扩展正则
    pub grep_flag: &'static str,
    /// 交给 grep 的模式串（**未做** shell 单引号转义）
    pub pattern: String,
    /// 字面量判定分支（已小写），多关键词时为拆分后的各支
    branches: Vec<String>,
    /// `--regex` 模式下的已编译正则；编译失败为 None（退化为子串包含）
    regex: Option<Regex>,
}

impl LogKeywordSpec {
    pub fn parse(keyword: &str, regex_mode: bool) -> Self {
        if regex_mode {
            let regex = Regex::new(keyword).ok();
            // Rust regex 与远端 GNU/BSD grep 的 ERE 语法并非完全等价，编译失败时
            // 不拦截（仍原样下发给 grep），本地判定退回子串包含，避免所有行都丢高亮
            let branches = if regex.is_some() {
                Vec::new()
            } else {
                vec![keyword.to_lowercase()]
            };
            return Self {
                grep_flag: "-E",
                pattern: keyword.to_string(),
                branches,
                regex,
            };
        }
        let parts = split_alternatives_raw(keyword);
        if parts.len() > 1 {
            let branches: Vec<String> = parts
                .iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            // 只有分隔符（如 `|`）：空模式会匹配所有行，直接置空让调用方短路返回
            if branches.is_empty() {
                return Self {
                    grep_flag: "-F",
                    pattern: String::new(),
                    branches: Vec::new(),
                    regex: None,
                };
            }
            let pattern = branches
                .iter()
                .map(|b| escape_ere_literal(b))
                .collect::<Vec<_>>()
                .join("|");
            return Self {
                grep_flag: "-E",
                pattern,
                branches: branches.iter().map(|b| b.to_lowercase()).collect(),
                regex: None,
            };
        }
        Self {
            grep_flag: "-F",
            pattern: keyword.to_string(),
            branches: vec![keyword.to_lowercase()],
            regex: None,
        }
    }

    /// 空模式（如输入只有分隔符）不应下发 grep——空模式会匹配所有行
    pub fn is_empty(&self) -> bool {
        self.pattern.is_empty()
    }

    pub fn is_match(&self, content: &str) -> bool {
        if let Some(re) = &self.regex {
            return re.is_match(content);
        }
        let lower = content.to_lowercase();
        self.branches
            .iter()
            .any(|b| !b.is_empty() && lower.contains(b))
    }
}

/// 按 OR 分隔符拆分关键字（未做 trim / 空支过滤）。`|` 与 shell 常见的 `\|`
/// 写法都视为分隔符，`\\` 折叠为单个字面反斜杠。
fn split_alternatives_raw(keyword: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut chars = keyword.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.peek() {
                Some('|') => {
                    chars.next();
                    parts.push(std::mem::take(&mut cur));
                }
                Some('\\') => {
                    chars.next();
                    cur.push('\\');
                }
                _ => cur.push('\\'),
            },
            '|' => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(std::mem::take(&mut cur));
    parts
}

/// 把一个分支转义成 ERE 字面量：只转义真正的 ERE 元字符，
/// 保留 `/`、`-` 等普通字符的原样写法（GNU grep 对未知转义会告警）。
fn escape_ere_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '.' | '[' | ']' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '{' | '}' | '|'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// 判定「全部服务器检索失败」的失败摘要。
///
/// 抽成纯函数以便测试：这是「失败 vs 无匹配」的判定核心，语义错一次就会让
/// AI 把「连不上」说成「线上没发生」。返回 `Some(错误消息)` 表示本次搜索无效。
fn all_servers_failed_message(failed: &[Value], total_servers: usize) -> Option<String> {
    if total_servers == 0 || failed.len() != total_servers {
        return None;
    }
    let detail = failed
        .iter()
        .map(|f| {
            format!(
                "{}（{}）: {}",
                f["serverName"].as_str().unwrap_or(""),
                f["host"].as_str().unwrap_or(""),
                f["error"].as_str().unwrap_or("未知错误")
            )
        })
        .collect::<Vec<_>>()
        .join("；");
    Some(format!(
        "日志搜索失败：{} 台服务器全部连接或执行失败，本次未取得任何日志。\
         请检查网络/VPN 与服务器可达性后重试。明细：{}",
        failed.len(),
        detail
    ))
}

/// 部分失败时的提示文案（提醒结果不代表全貌）。无失败返回 None。
fn partial_failure_hint(failed: &[Value]) -> Option<String> {
    if failed.is_empty() {
        return None;
    }
    Some(format!(
        "注意：{} 台服务器检索失败，其余服务器的结果不代表全貌，\
         禁止据此推断「该事件未发生」。失败节点：{}",
        failed.len(),
        failed
            .iter()
            .map(|f| f["serverName"].as_str().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("、")
    ))
}

/// 生成 summary 模式的「按文件计数」命令。
///
/// 与 build_grep_command 的区别：不返回日志内容，只返回「路径|命中行数」。
/// 体积与命中数无关（每文件一行、几百字节），因此不可能撞 1MB 单命令输出上限 ——
/// 而带上下文的搜索在 7 天窗口下必然撞上限、parse 完只剩 1 条 match，等于不可用。
fn build_count_command(
    preset: &Value,
    keyword: &str,
    date: Option<&str>,
    days: Option<u64>,
    regex_mode: bool,
) -> String {
    let log_type = preset["logType"].as_str().unwrap_or("file");
    let log_path = preset["logPath"].as_str().unwrap_or("");
    if log_type != "file" {
        return format!(
            "echo '{} 类型暂不支持 --summary 统计（历史按文件计数），请用 log tail 或普通 search'",
            log_type
        );
    }
    let spec = LogKeywordSpec::parse(keyword, regex_mode);
    let escaped_kw = spec.pattern.replace('\'', "'\\''");
    let case_pat = shell_date_case_pattern(date, days);

    let paths: Vec<String> = log_path
        .split('\n')
        .filter(|p| !p.trim().is_empty())
        .map(|p| p.trim().to_string())
        .collect();
    let cmds: Vec<String> = paths
        .iter()
        .map(|p| {
            let q = shell_quote_path(p);
            let date_clause = if case_pat.is_empty() {
                String::new()
            } else {
                format!("case \"$f\" in {} ) ;; *) continue ;; esac; ", case_pat)
            };
            // 纯 shell 通配枚举：不依赖 find（生产机上 find 枚举不到子项，见
            // shell_date_case_pattern 的注释）。-f/-L 双判据兼容「普通文件」与「符号链接」。
            // 尾行 #FILES 是探针：本次实际参与统计的文件数，用来区分「没文件」与「没命中」。
            format!(
                "DIR=$(dirname {q}); BASE=$(basename {q}); echo \"#DIR $DIR\"; echo \"#BASE $BASE\"; echo \"#LS\" $(ls -1 \"$DIR\" 2>&1 | wc -l); n=0; for f in \"$DIR\"/\"$BASE\" \"$DIR\"/\"$BASE\".* \"$DIR\"/\"$BASE\"-*; do [ -f \"$f\" ] || [ -L \"$f\" ] || continue; {date_clause}case \"$f\" in *.gz) c=$(gzip -cd -- \"$f\" 2>/dev/null | grep -c {flag} -e '{kw}' || true) ;; *) c=$(grep -c {flag} -e '{kw}' -- \"$f\" 2>/dev/null || true) ;; esac; n=$((n+1)); printf \"%s|%s\\n\" \"$f\" \"${{c:-0}}\"; done; echo \"#FILES $n\"",
                q = q,
                date_clause = date_clause,
                flag = spec.grep_flag,
                kw = escaped_kw,
            )
        })
        .collect();
    cmds.join(" ; ")
}

/// 收集 summary 输出里的诊断行：#DIR / #BASE 回显，以及 find 的报错（No such file 等）。
///
/// 0 命中必须能区分「目录里确实没有匹配文件」与「命令根本没跑对」。
/// 生产机踩过：HOME 未展开导致路径成了 /logs，find 报错被 2>/dev/null 吞掉，
/// 用户只看到一句「搜不到」。
fn parse_count_diagnostics(output: &str) -> Vec<String> {
    // 口径：**任何不能被解析成「路径|数字」的行**都是诊断信息。
    // 错误行优先（find/grep 不可用、目录不存在、权限不足），其余按出现顺序补足，
    // 上限 12 条 —— 太小的上限会把真正的错误挤出视野（踩过：8 条里全是 # 探针行）。
    let mut errors: Vec<String> = Vec::new();
    let mut others: Vec<String> = Vec::new();
    for line in output.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let parseable = match t.rsplit_once('|') {
            Some((path, cnt)) => !path.trim().is_empty() && cnt.trim().parse::<u64>().is_ok(),
            None => false,
        };
        if parseable {
            continue;
        }
        let looks_like_error = t.contains("not found")
            || t.contains("No such file")
            || t.contains("Permission denied")
            || t.contains("error")
            || t.contains("error");
        if looks_like_error {
            if !errors.contains(&t.to_string()) {
                errors.push(t.to_string());
            }
        } else if !others.contains(&t.to_string()) {
            others.push(t.to_string());
        }
    }
    errors.extend(others);
    errors.truncate(12);
    errors
}

/// 解析 summary 输出：每行「路径|命中行数」。无法解析的行直接丢弃（echo 提示等）。
fn parse_count_output(output: &str) -> Vec<(String, u64)> {
    output
        .lines()
        .filter_map(|line| {
            let (path, cnt) = line.rsplit_once('|')?;
            let path = path.trim();
            if path.is_empty() {
                return None;
            }
            let cnt: u64 = cnt.trim().parse().ok()?;
            Some((path.to_string(), cnt))
        })
        .collect()
}

/// 从文件名里取日期：优先 YYYY-MM-DD，其次 YYYYMMDD；取不到返回 None
/// （调用方按「今天」处理 —— 未轮转的活动日志就是今天的数据）。
fn date_from_filename(path: &str) -> Option<chrono::NaiveDate> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let b = name.as_bytes();
    if b.len() >= 10 {
        for i in 0..=(b.len() - 10) {
            if let Ok(seg) = std::str::from_utf8(&b[i..i + 10]) {
                if let Ok(d) = chrono::NaiveDate::parse_from_str(seg, "%Y-%m-%d") {
                    return Some(d);
                }
            }
        }
    }
    if b.len() >= 8 {
        for i in 0..=(b.len() - 8) {
            let seg = &b[i..i + 8];
            if seg.iter().all(|c| c.is_ascii_digit()) {
                if let Ok(d) = chrono::NaiveDate::parse_from_str(
                    std::str::from_utf8(seg).unwrap_or_default(),
                    "%Y%m%d",
                ) {
                    return Some(d);
                }
            }
        }
    }
    None
}

/// 把「文件 → 命中数」按日期聚合成按天倒序的表（最近的在最前）。
fn summarize_by_day(rows: &[(String, String, u64)]) -> Vec<Value> {
    let today = chrono::Local::now().date_naive();
    let mut agg: std::collections::BTreeMap<chrono::NaiveDate, (u64, Vec<Value>)> =
        std::collections::BTreeMap::new();
    for (path, server, count) in rows {
        let d = date_from_filename(path).unwrap_or(today);
        let entry = agg.entry(d).or_insert((0, Vec::new()));
        entry.0 += *count;
        if *count > 0 {
            entry.1.push(json!({
                "path": path,
                "serverName": server,
                "count": count,
            }));
        }
    }
    agg.into_iter()
        .rev()
        .map(|(d, (matches, files))| {
            json!({
                "date": d.format("%Y-%m-%d").to_string(),
                "matches": matches,
                "files": files,
            })
        })
        .collect()
}

fn build_grep_command(
    preset: &Value,
    keyword: &str,
    context_lines: usize,
    date: Option<&str>,
    days: Option<u64>,
    regex_mode: bool,
) -> String {
    let log_type = preset["logType"].as_str().unwrap_or("file");
    let log_path = preset["logPath"].as_str().unwrap_or("");
    let spec = LogKeywordSpec::parse(keyword, regex_mode);
    let escaped_kw = spec.pattern.replace('\'', "'\\''");
    let grep_ctx = if context_lines > 0 {
        format!(" -C {}", context_lines)
    } else {
        String::new()
    };
    // 默认 `-F` 固定字符串匹配：traceId / 完整关键字原样按字面子串匹配，
    // 避免 grep 把关键字当作 BRE 正则（如 traceId 含 `.`/`-` 等元字符时
    // 用完整 traceId 搜不到，而后缀纯数字能搜到——正是正则解析差异导致）。
    // 多关键词（`a|b`）或 --regex 时切 `-E`，各分支已按字面量转义。
    let grep = format!(
        "grep{} -i {} -n -e '{}'",
        grep_ctx, spec.grep_flag, escaped_kw
    );
    // 历史轮转日志多为 gzip，按扩展名分支解压：
    //   *.gz  → gzip -cd | grep（管道自动解压，不依赖 `zgrep`——部分服务器 zgrep
    //            对非 gzip 文件静默不出结果，与 gzip 版本相关）
    //   其余  → grep 直读。仅历史分支使用。
    // 参数布局（sh -c 'SCRIPT' sh <KW> <FILE>，find --exec \; 每次传一个文件）：
    //   $1 = 关键字；$2 = 当前文件名。用 $2 定位文件，避免 `$@` 把 $1 关键字也带进循环，
    //   导致对不存在的"名为关键字的路径"多做一次无效 grep。
    let gz_grep_script = format!(
        "case \"$2\" in *.gz) gzip -cd -- \"$2\" 2>/dev/null | grep{} -i {} -n -e \"$1\" ;; *) grep{} -i {} -n -e \"$1\" -- \"$2\" 2>/dev/null ;; esac",
        grep_ctx, spec.grep_flag, grep_ctx, spec.grep_flag,
    );
    // 关键字以位置参数 "$1" 传入（脚本内除 "$1"/"$2" 外不含任何 shell 元字符引用，规避嵌套引号）
    // 用 `\;`（每文件一次 sh）而非 `+`（批量）：busybox find/sh 对 `-exec ... +` 支持不完整
    let gz_exec = format!("-exec sh -c '{}' sh '{}' {{}} \\;", gz_grep_script, escaped_kw);
    // journalctl --grep 走 ERE：字面量模式需整体正则转义，多关键词/--regex 直接下传
    let journal_kw = if spec.grep_flag == "-E" {
        spec.pattern.clone()
    } else {
        regex::escape(&spec.pattern)
    }
    .replace('\'', "'\\''");

    // 历史查询目前仅支持 file 类型（docker/journalctl 的历史时间范围语法差异大）
    if (date.is_some() || days.is_some()) && (log_type == "docker" || log_type == "journalctl") {
        return format!(
            "echo '{} 类型暂不支持 --date/--days 历史查询，请查看当前日志'",
            log_type
        );
    }

    match log_type {
        "docker" => {
            let containers: Vec<String> = log_path
                .split('\n')
                .filter(|c| !c.trim().is_empty())
                .map(|c| c.trim().to_string())
                .collect();
            containers
                .iter()
                .map(|c| {
                    format!(
                        "docker logs '{}' 2>&1 | {} 2>/dev/null",
                        c, grep
                    )
                })
                .collect::<Vec<_>>()
                .join(" ; ")
        }
        "journalctl" => {
            let units: Vec<String> = log_path
                .split('\n')
                .filter(|u| !u.trim().is_empty())
                .map(|u| u.trim().to_string())
                .collect();
            if units.is_empty() {
                format!("journalctl --grep='{}' --no-pager 2>/dev/null", journal_kw)
            } else {
                let unit_args: Vec<String> = units
                    .iter()
                    .map(|u| format!("-u '{}'", u.replace('\'', "'\\''")))
                    .collect();
                format!(
                    "journalctl {} --grep='{}' --no-pager 2>/dev/null",
                    unit_args.join(" "),
                    journal_kw
                )
            }
        }
        _ => {
            let paths: Vec<String> = log_path
                .split('\n')
                .filter(|p| !p.trim().is_empty())
                .map(|p| p.trim().to_string())
                .collect();
            if paths.is_empty() {
                return "echo 'No log paths configured'".to_string();
            }
            let q = |p: &str| shell_quote_path(p);
            // 历史日志：按文件名中的日期后缀对齐（app.log.2026-08-06 / app.log-20260806），
            // 取代按 mtime（-newermt）匹配，避免 gz 轮转日志 mtime=压缩次日导致的日期偏移。
            // 解压分支（gz_exec）自解压 *.gz，其余经 sh -c 透传 grep 直读，
            //  2>/dev/null 抑制 gzip 的 "not in gzip format" 噪音
            if date.is_some() || days.is_some() {
                let case_pat = shell_date_case_pattern(date, days);
                if !case_pat.is_empty() {
                    // 与统计路径保持一致：纯 shell 通配 + 不依赖 find（原因见
                    // shell_date_case_pattern 注释）。gz 分支自解压，其余直读。
                    let cmds: Vec<String> = paths
                        .iter()
                        .map(|p| {
                            let q = shell_quote_path(p);
                            format!(
                                "DIR=$(dirname {q}); BASE=$(basename {q}); for f in \"$DIR\"/\"$BASE\" \"$DIR\"/\"$BASE\".* \"$DIR\"/\"$BASE\"-*; do [ -f \"$f\" ] || [ -L \"$f\" ] || continue; case \"$f\" in {pat}) ;; *) continue ;; esac; case \"$f\" in *.gz) gzip -cd -- \"$f\" 2>/dev/null | {grep} ;; *) {grep} -- \"$f\" 2>/dev/null ;; esac; done",
                                q = q,
                                pat = case_pat,
                                grep = grep,
                            )
                        })
                        .collect();
                    return cmds.join(" ; ");
                }
            }
            format!(
                "{} {} 2>/dev/null",
                grep,
                paths.iter().map(|p| q(p)).collect::<Vec<_>>().join(" ")
            )
        }
    }
}

fn build_context_command(log_type: &str, log_path: &str, start: usize, end: usize) -> String {
    let count = end - start + 1;
    match log_type {
        "docker" => {
            let containers: Vec<String> = log_path
                .split('\n')
                .filter(|c| !c.trim().is_empty())
                .map(|c| c.trim().to_string())
                .collect();
            if containers.is_empty() {
                return "echo 'No containers configured'".to_string();
            }
            containers.iter()
                .map(|c| format!("docker logs '{}' 2>&1 | tail -n +{} | head -n {}", c.replace('\'', "'\\''"), start, count))
                .collect::<Vec<_>>()
                .join(" ; ")
        }
        "journalctl" => {
            let units: Vec<String> = log_path
                .split('\n')
                .filter(|u| !u.trim().is_empty())
                .map(|u| u.trim().to_string())
                .collect();
            let base_cmd = if units.is_empty() {
                "journalctl --no-pager -o cat 2>/dev/null".to_string()
            } else {
                let unit_args: Vec<String> = units.iter().map(|u| format!("-u '{}'", u.replace('\'', "'\\''"))).collect();
                format!("journalctl {} --no-pager -o cat 2>/dev/null", unit_args.join(" "))
            };
            format!("{} | tail -n +{} | head -n {}", base_cmd, start, count)
        }
        _ => {
            let paths: Vec<String> = log_path
                .split('\n')
                .filter(|p| !p.trim().is_empty())
                .map(|p| p.trim().to_string())
                .collect();
            if paths.is_empty() {
                return "echo 'No log paths configured'".to_string();
            }
            let q = |p: &str| shell_quote_path(p);
            paths.iter()
                .map(|p| format!("tail -n +{} {} 2>/dev/null | head -n {}", start, q(p), count))
                .collect::<Vec<_>>()
                .join(" ; ")
        }
    }
}

fn strip_ansi_basic(s: &str) -> String {
    s.replace("\x1b[0m", "")
        .replace("\x1b[31m", "")
        .replace("\x1b[32m", "")
}

fn parse_grep_output(output: &str, spec: &LogKeywordSpec, numbered: bool) -> Vec<Value> {
    // 按 lineNum 去重：grep -C 上下文行在多匹配邻近时会重叠，且 docker 多容器/多文件
    // 场景同一物理行可能被多个 grep 重复匹配。同一 lineNum 只保留一条，
    // 匹配行(isMatch=true)优先于上下文行。
    let mut seen: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    let mut order: Vec<String> = Vec::new();

    if !numbered {
        // journalctl --grep 输出本身不带行号（如 `Jan 01 12:34:56 host app: msg`），
        // 不能再按冒号硬拆行号，否则 HH:MM:SS 里的 "34" 会被误当行号。
        // 这里按输出顺序合成 1-based 行号，保留完整原始内容。
        let mut seq = 0usize;
        for raw in output.lines() {
            let line = strip_ansi_basic(raw);
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "--" || trimmed.starts_with("-- ") {
                continue;
            }
            seq += 1;
            let line_num = seq.to_string();
            let is_match = spec.is_match(&line) || spec.pattern.is_empty();
            if !is_match {
                continue;
            }
            seen.insert(
                line_num.clone(),
                json!({"content": line, "isMatch": true, "lineNum": line_num}),
            );
            order.push(line_num);
        }
        return order.into_iter().filter_map(|k| seen.remove(&k)).collect();
    }

    for line in output.lines() {
        if line.trim().is_empty() || line == "--" {
            continue;
        }
        let parsed = parse_numbered_line(line);
        if let Some((line_num, content)) = parsed {
            let content = strip_ansi_basic(&content);
            let is_match = spec.is_match(&content);
            if let Some(existing) = seen.get(&line_num) {
                // 已存在：仅当新行是匹配行、旧行不是时才替换（匹配行优先）
                let existing_match = existing["isMatch"].as_bool().unwrap_or(false);
                if is_match && !existing_match {
                    seen.insert(line_num.clone(), json!({
                        "content": content,
                        "isMatch": is_match,
                        "lineNum": line_num
                    }));
                }
            } else {
                seen.insert(line_num.clone(), json!({
                    "content": content,
                    "isMatch": is_match,
                    "lineNum": line_num
                }));
                order.push(line_num);
            }
        }
    }

    order.into_iter().filter_map(|k| seen.remove(&k)).collect()
}

/// 避免把 `2026-01-01 12` / `Jan 01 12` 这类日志时间戳前缀误认成 grep 的文件名前缀。
fn looks_like_timestamp_prefix(prefix: &str) -> bool {
    let t = prefix.trim();
    if t.is_empty() {
        return true;
    }
    let parts: Vec<&str> = t.split_whitespace().collect();
    if parts.len() >= 2 {
        let last = parts[parts.len() - 1];
        // 含空白且末尾 token 是 2 位小时（`Jan 01 12`、`2026-01-01 12`、
        // `app.log-2-2026-01-01 12`）均视为时间戳前缀，避免把 HH:MM:SS 拆成行号。
        if last.len() == 2 && last.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    // `12:34` 形式的时间前缀
    let b = t.as_bytes();
    if b.len() == 5 && b[2] == b':' && b[0..2].iter().all(|c| c.is_ascii_digit()) && b[3..5].iter().all(|c| c.is_ascii_digit()) {
        return true;
    }
    false
}

/// 解析数字前缀：`123:content` / `123-content` / `file:123:content` / `file-123-content`。
/// 从行首向右扫描第一个真实分隔符，绝不回头去 content 里的时间戳/冒号里找分隔符。
fn parse_numbered_line(line: &str) -> Option<(String, String)> {
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    // 无文件名前缀：行首即数字 + 分隔符（grep -n 单文件输出）
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i < bytes.len() && (bytes[i] == b':' || bytes[i] == b'-') {
        return Some((line[..i].to_string(), line[i + 1..].to_string()));
    }
    // 带文件名前缀：从左向右找最早的 ':' 或 '-'，后面紧跟 `数字 + ':'/'-'`。
    // GNU grep 多文件上下文格式是 `FILE-NUM-CONTENT`，匹配行是 `FILE:NUM:CONTENT`。
    let mut start = 0usize;
    while start < bytes.len() {
        let Some(rel) = line[start..].find(|c: char| c == ':' || c == '-') else {
            break;
        };
        let delim = start + rel;
        if delim == 0 || looks_like_timestamp_prefix(&line[..delim]) {
            start = delim + 1;
            continue;
        }
        let rest = &line[delim + 1..];
        let rb = rest.as_bytes();
        if !rb.is_empty() && rb[0].is_ascii_digit() {
            let mut j = 0usize;
            while j < rb.len() && rb[j].is_ascii_digit() {
                j += 1;
            }
            if j < rb.len() && (rb[j] == b':' || rb[j] == b'-') {
                return Some((rest[..j].to_string(), rest[j + 1..].to_string()));
            }
        }
        start = delim + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // ==================== 时间参数校验（问题 2 回归） ====================
    // 历史缺陷：非法 --date 被静默忽略，date_name_filters 返回空串 → 调用方走全量分支，
    // 用户以为在查某一天却拿到全量结果。现在必须在入口报错。

    #[test]
    fn count_command_shape_is_executable() {
        let preset = json!({
            "logPath": "/var/log/app/server.log",
            "logType": "file",
        });
        let cmd = build_count_command(&preset, "ERROR", None, Some(3), false);
        println!("CMD>>>{}<<<", cmd);
        // 不再依赖 find（生产机 find 失效的回归锁）
        assert!(!cmd.contains("find "), "历史查询不应再依赖 find：{cmd}");
        assert!(cmd.contains("for f in "), "应使用 shell 通配循环：{cmd}");
        assert!(
            cmd.contains("[ -f \"$f\" ] || [ -L \"$f\" ]"),
            "需同时接受普通文件与符号链接：{cmd}"
        );
        assert!(cmd.contains("case \"$f\" in *20"), "应有日期通配过滤：{cmd}");
        assert!(cmd.contains("gzip -cd -- \"$f\""), "gz 必须自解压：{cmd}");
        assert!(cmd.contains("printf \"%s|%s") && cmd.contains("\"$f\""), "必须输出 path|count：{cmd}");
        assert!(cmd.contains("${c:-0}"), "计数值要有兜底：{cmd}");
        assert!(cmd.contains("#FILES"), "应回传参与统计的文件数（诊断）：{cmd}");
    }

    /// 日期通配分支：--date 单天；--days 展开成 N 天 × 两种命名。
    #[test]
    fn shell_date_case_pattern_covers_both_naming_styles() {
        let one = shell_date_case_pattern(Some("2026-11-01"), None);
        assert!(one.contains("*2026-11-01*"), "{}", one);
        assert!(one.contains("*20261101*"), "{}", one);

        let three = shell_date_case_pattern(None, Some(3));
        assert_eq!(three.matches('*').count(), 12, "3 天 × 2 命名 × 2 星号：{}", three);

        // 非法日期不应产出能匹配一切的空分支
        assert!(shell_date_case_pattern(Some("2026-13-99"), None).is_empty());
    }

    #[test]
    fn count_command_actually_counts_in_a_real_shell() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path().join("app.log");
        std::fs::write(&base, "INFO ok\nERROR one\nERROR two\n").expect("write active");
        std::fs::write(
            dir.path().join("app.log.2026-10-29"),
            "ERROR three\nINFO ok\n",
        )
        .expect("write rotated");

        let preset = json!({
            "logPath": base.to_string_lossy().to_string(),
            "logType": "file",
        });
        // 不传 date/days：不做日期过滤，直接验证「匹配 + 计数 + 输出」整条链路
        let cmd = build_count_command(&preset, "ERROR", None, None, false);
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(&cmd)
            .output()
            .expect("run count command");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let rows = parse_count_output(&stdout);
        assert_eq!(
            rows.iter()
                .find(|(p, _)| p.ends_with("app.log"))
                .map(|(_, c)| *c),
            Some(2),
            "活动日志应数到 2 行；实际输出：{stdout:?}"
        );
        assert_eq!(
            rows.iter()
                .find(|(p, _)| p.ends_with("app.log.2026-10-29"))
                .map(|(_, c)| *c),
            Some(1),
            "轮转日志应数到 1 行；实际输出：{stdout:?}"
        );
    }

    #[test]
    fn count_output_parses_and_ignores_noise() {
        let out = "/var/log/a.log|12
/var/log/a.log.2026-10-29.gz|7
echo noise

/var/log/zero.log|0
";
        let rows = parse_count_output(out);
        assert_eq!(
            rows,
            vec![
                ("/var/log/a.log".to_string(), 12),
                ("/var/log/a.log.2026-10-29.gz".to_string(), 7),
                ("/var/log/zero.log".to_string(), 0),
            ]
        );
    }

    #[test]
    fn date_from_filename_handles_both_naming_styles() {
        assert_eq!(
            date_from_filename("/var/log/app.log.2026-10-29.gz"),
            chrono::NaiveDate::from_ymd_opt(2026, 10, 29)
        );
        assert_eq!(
            date_from_filename("/var/log/app.log-20261028"),
            chrono::NaiveDate::from_ymd_opt(2026, 10, 28)
        );
        assert_eq!(date_from_filename("/var/log/app.log"), None);
        // 数字轮转（.1/.2）没有日期，不能瞎猜
        assert_eq!(date_from_filename("/var/log/app.log.3.gz"), None);
    }

    #[test]
    fn summary_groups_by_day_desc_and_sums() {
        let today = chrono::Local::now().date_naive();
        let rows = vec![
            ("/var/log/app.log".to_string(), "s1".to_string(), 5u64),
            ("/var/log/app.log.2026-10-29.gz".to_string(), "s1".to_string(), 7u64),
            ("/var/log/app.log.2026-10-29.1.gz".to_string(), "s1".to_string(), 100u64),
            ("/var/log/other.log.2026-10-28.gz".to_string(), "s2".to_string(), 0u64),
        ];
        let by_day = summarize_by_day(&rows);
        // 最近的在最前
        assert_eq!(by_day[0]["date"].as_str().unwrap(), today.format("%Y-%m-%d").to_string());
        assert_eq!(by_day[0]["matches"].as_u64().unwrap(), 5);
        // 同一天两个文件要合并，且只保留有命中的文件
        let d29 = by_day
            .iter()
            .find(|d| d["date"].as_str().unwrap() == "2026-10-29")
            .expect("2026-10-29 应存在");
        assert_eq!(d29["matches"].as_u64().unwrap(), 107);
        assert_eq!(d29["files"].as_array().unwrap().len(), 2);
        // 0 命中的文件不进 files 列表
        let d28 = by_day
            .iter()
            .find(|d| d["date"].as_str().unwrap() == "2026-10-28")
            .expect("2026-10-28 应存在");
        assert_eq!(d28["matches"].as_u64().unwrap(), 0);
        assert!(d28["files"].as_array().unwrap().is_empty());
    }

    #[test]
    fn normalize_search_date_rejects_malformed_values() {
        // 报告中的实际输入：斜杠格式与完全非法的字符串都必须被拒
        let err = normalize_search_date(Some("2026/09/11")).unwrap_err();
        assert!(err.contains("YYYY-MM-DD"), "报错要给出正确格式: {err}");
        assert!(err.contains("2026/09/11"), "报错要回显用户输入便于定位: {err}");
        assert!(normalize_search_date(Some("baddate")).is_err());
        assert!(normalize_search_date(Some("2026-13-01")).is_err(), "月份越界应拒绝");
        assert!(normalize_search_date(Some("2026-02-30")).is_err(), "非法日历日应拒绝");
    }

    #[test]
    fn normalize_search_date_accepts_valid_and_normalizes() {
        assert_eq!(
            normalize_search_date(Some("2026-09-11")).unwrap().as_deref(),
            Some("2026-09-11")
        );
        // 前后空白应被 trim 后接受
        assert_eq!(
            normalize_search_date(Some("  2026-09-11  ")).unwrap().as_deref(),
            Some("2026-09-11")
        );
        // 未传 / 空串按「未指定」处理，不报错
        assert!(normalize_search_date(None).unwrap().is_none());
        assert!(normalize_search_date(Some("")).unwrap().is_none());
        assert!(normalize_search_date(Some("   ")).unwrap().is_none());
    }

    /// 非法日期绝不能退化出「全量搜索」命令：以前空 date_filter 会掉到无过滤分支
    #[test]
    fn invalid_date_never_yields_unfiltered_command() {
        let preset = serde_json::json!({
            "logType": "file",
            "logPath": "/opt/logs/app.log",
        });
        // 入口校验应拦住，不会走到 build_grep_command
        assert!(normalize_search_date(Some("2026/09/11")).is_err());
        // 而合法日期必须产出带日期过滤的历史命令
        let cmd = build_grep_command(&preset, "kw", 0, Some("2026-09-11"), None, false);
        assert!(cmd.contains("for f in "), "历史查询应走 shell 通配分支: {cmd}");
        assert!(cmd.contains("2026-09-11"), "应含日期过滤条件: {cmd}");
    }

    // ==================== 输出截断（问题 1 回归） ====================

    /// 截断是「结果不完整」的强信号，上限必须足够大以免常规搜索误触发
    #[test]
    fn command_output_limit_is_large_enough_for_log_search() {
        // 报告场景：-C 3 上下文 + 1500 命中 ≈ 上万行，旧 1MB 上限会被撞穿
        let per_line = 200usize; // 典型日志行长度上限估计
        let lines = 1500 * 7; // 命中 × (1 命中行 + 前后各 3 行)
        let worst_case = lines * per_line;
        assert!(
            super::super::ssh::MAX_COMMAND_OUTPUT > worst_case,
            "上限 {} 不足以覆盖 {} 字节的典型搜索结果",
            super::super::ssh::MAX_COMMAND_OUTPUT,
            worst_case
        );
    }

    // ==================== 失败 vs 无匹配（幻觉防护） ====================
    // 背景：连接失败曾被当作「0 匹配」成功返回，AI 读后断言「线上未发生」。
    // 「搜索没执行成功」与「执行成功但没搜到」必须严格区分。

    fn failed(name: &str, host: &str, err: &str) -> Value {
        json!({ "serverName": name, "host": host, "error": err })
    }

    /// 全部服务器失败 → 必须产出错误（调用方据此退出/报错），不能当无匹配
    #[test]
    fn all_servers_failed_is_an_error_not_empty_result() {
        let f = vec![
            failed("主服务器prepay", "10.0.0.1:22", "TCP 连接失败: Operation timed out"),
            failed("从服务器prepay", "10.0.0.2:22", "TCP 连接失败: Operation timed out"),
        ];
        let msg = all_servers_failed_message(&f, 2).expect("全失败必须报错");
        assert!(msg.contains("全部连接或执行失败"), "要说清是全失败: {msg}");
        assert!(msg.contains("未取得任何日志"), "要明确本次无有效数据: {msg}");
        // 明细必须含服务器名与 host，便于用户定位是网络还是配置问题
        assert!(msg.contains("主服务器prepay"), "要含服务器名: {msg}");
        assert!(msg.contains("10.0.0.1:22"), "要含 host 便于排查: {msg}");
        assert!(msg.contains("VPN"), "要提示检查 VPN：{msg}");
    }

    /// 部分失败 → 不算错误，但必须给出「结果不完整」提示
    #[test]
    fn partial_failure_is_flagged_but_not_an_error() {
        let f = vec![failed("从服务器prepay", "10.0.0.2:22", "timeout")];
        assert!(
            all_servers_failed_message(&f, 2).is_none(),
            "只有部分失败时不应整体报错"
        );
        let hint = partial_failure_hint(&f).expect("部分失败必须有提示");
        assert!(hint.contains("1 台服务器检索失败"), "要说明失败台数: {hint}");
        assert!(hint.contains("不代表全貌"), "要说明结论不完整: {hint}");
        assert!(hint.contains("禁止据此推断"), "要明确禁止过度解读: {hint}");
        assert!(hint.contains("从服务器prepay"), "要点出失败节点: {hint}");
    }

    /// 无失败 → 无提示；服务器数为 0 不应误判为「全失败」
    #[test]
    fn no_failure_yields_no_hint_and_empty_server_set_is_not_failure() {
        assert!(partial_failure_hint(&[]).is_none());
        assert!(all_servers_failed_message(&[], 0).is_none(), "0 台服务器不是全失败");
        // 有失败记录但没有服务器总数可比对时不应报全失败
        assert!(all_servers_failed_message(&[failed("a", "h", "e")], 0).is_none());
    }

    #[test]
    fn parse_grep_output_dedupes_overlapping_context_lines() {
        // grep -C 输出：匹配行 10 的上下文(8,9,10,11,12) 与匹配行 12 的上下文(10,11,12,13,14)
        // 重叠，10/11/12 各出现两次。同一 lineNum 只保留一条，匹配行优先。
        let output = "\
8-before line 8
9-before line 9
10:match keyword here
11-context line 11
12-match keyword too
--
10-context line 10 dup
11-context line 11 dup
12:match keyword too
13-after line 13
14-after line 14
";
        let lines = parse_grep_output(output, &LogKeywordSpec::parse("keyword", false), true);
        let nums: Vec<String> = lines
            .iter()
            .map(|l| l["lineNum"].as_str().unwrap_or("").to_string())
            .collect();
        // 每个 lineNum 只出现一次
        assert_eq!(
            nums,
            vec!["8", "9", "10", "11", "12", "13", "14"],
            "lineNum 不应重复"
        );
        // lineNum=10 和 12 应标记为匹配行（isMatch=true）
        let l10 = lines.iter().find(|l| l["lineNum"] == "10").unwrap();
        let l12 = lines.iter().find(|l| l["lineNum"] == "12").unwrap();
        assert_eq!(l10["isMatch"], true, "lineNum=10 应为匹配行");
        assert_eq!(l12["isMatch"], true, "lineNum=12 应为匹配行");
    }

    #[test]
    fn parse_grep_output_prefers_match_over_context_for_same_lineno() {
        // 同一 lineNum 既是上下文行又是匹配行时，保留匹配行版本
        let output = "\
5-keyword appears here
--
5-context only line
";
        let lines = parse_grep_output(output, &LogKeywordSpec::parse("keyword", false), true);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["lineNum"], "5");
        assert_eq!(lines[0]["isMatch"], true);
    }

    #[test]
    fn date_name_filters_matches_iso_and_compact_suffix() {
        // 指定某一天：应同时生成 ISO(-) 与紧凑(纯数字) 两种 -name 后缀条件
        let f = date_name_filters(Some("2026-08-19"), None);
        assert!(f.contains("2026-08-19"), "应包含 ISO 日期后缀: {}", f);
        assert!(f.contains("20260819"), "应包含紧凑日期后缀: {}", f);
        // 非当天，不应纳入无日期后缀的活动日志 BASE
        assert!(!f.contains("$BASE"), "非当天不应匹配活动日志: {}", f);
    }

    #[test]
    fn date_name_filters_today_includes_active_log() {
        // 当天（date 未指定、days=1 即今天）：除日期后缀外应额外纳入 $BASE
        // 以保证搜索当天时能命中尚未轮转（无日期后缀）的活动日志
        let f = date_name_filters(None, Some(1));
        assert!(f.contains("$BASE"), "当天应匹配活动日志 BASE: {}", f);
    }

    #[test]
    fn date_name_filters_days_builds_backward_range() {
        // days=3 应覆盖今天 + 前 2 天，且彼此用 -o 连接
        let today = chrono::Local::now().date_naive();
        let y1 = (today - chrono::Duration::days(1)).format("%Y%m%d").to_string();
        let y2 = (today - chrono::Duration::days(2)).format("%Y%m%d").to_string();
        let f = date_name_filters(None, Some(3));
        assert!(f.contains(&y1), "应包含前一天紧凑后缀: {}", f);
        assert!(f.contains(&y2), "应包含前两天紧凑后缀: {}", f);
        assert!(f.contains("$BASE"), "今天应含活动日志 BASE: {}", f);
        assert!(f.contains(" -o "), "多日期应 OR 连接: {}", f);
    }

    #[test]
    fn build_grep_file_historical_uses_date_filter_and_gz_branch() {
        // file 类型 + 指定 date：命令应包含按文件名后缀的日期过滤与 gz 解压分支
        // （不含 mtime 的 -newermt，说明已按文件名后缀对齐日期的实现生效）
        let preset = serde_json::json!({
            "logType": "file",
            "logPath": "/opt/logs/mall-server.log",
        });
        let cmd = build_grep_command(&preset, "支付下单", 0, Some("2026-08-18"), None, false);
        assert!(!cmd.contains("newermt"), "不应再按 mtime 匹配: {}", cmd);
        assert!(cmd.contains("gzip -cd"), "应含 gz 解压分支: {}", cmd);
        // 日期过滤改为 shell case 通配（不再依赖 find -name）
        assert!(
            cmd.contains("case \"$f\" in *2026-08-18*") || cmd.contains("*20260818*"),
            "应按文件名后缀日期过滤: {}",
            cmd
        );
        // 关键字内联在 -e 里（不再走 sh -c 位置参数）
        assert!(cmd.contains("-e '支付下单'"), "关键字应内联传入: {}", cmd);
    }

    #[test]
    fn keyword_spec_single_keyword_stays_fixed_string() {
        // 单关键词保持历史行为：-F 字面量，不做任何正则解析
        let spec = LogKeywordSpec::parse("trace-1.2.3", false);
        assert_eq!(spec.grep_flag, "-F");
        assert_eq!(spec.pattern, "trace-1.2.3");
        assert!(spec.is_match("xx trace-1.2.3 yy"));
    }

    #[test]
    fn keyword_spec_splits_escaped_pipe_into_or() {
        // shell 里常见的 `购卡\|buy-card\|PrepaidCard` 写法（反斜杠保留）应拆成多支 OR
        let spec = LogKeywordSpec::parse(r"购卡\|buy-card\|buy-card/cards\|生成卡\|面值\|PrepaidCard", false);
        assert_eq!(spec.grep_flag, "-E", "多关键词应切 -E: {}", spec.pattern);
        assert_eq!(
            spec.pattern,
            "购卡|buy-card|buy-card/cards|生成卡|面值|PrepaidCard"
        );
        assert!(spec.is_match("用户 buy-card/cards 请求"));
        assert!(spec.is_match("PrepaidCard 面值不足"));
        assert!(!spec.is_match("无关日志一行"));
    }

    #[test]
    fn keyword_spec_splits_bare_pipe_into_or() {
        // 未转义的 `|` 同样按 OR 处理
        let spec = LogKeywordSpec::parse("ERROR|WARN", false);
        assert_eq!(spec.grep_flag, "-E");
        assert_eq!(spec.pattern, "ERROR|WARN");
    }

    #[test]
    fn keyword_spec_branch_keeps_literal_semantics() {
        // 分支内的正则元字符按字面量转义：a.b 不应匹配 axb
        let spec = LogKeywordSpec::parse("a.b|c+d", false);
        assert_eq!(spec.pattern, r"a\.b|c\+d", "分支内应转义元字符: {}", spec.pattern);
        assert!(spec.is_match("xx a.b yy"));
        assert!(!spec.is_match("xx axb yy"), "分支内不应按正则解析");
    }

    #[test]
    fn keyword_spec_regex_mode_passes_pattern_through() {
        let spec = LogKeywordSpec::parse(r"ERROR.*timeout|panic", true);
        assert_eq!(spec.grep_flag, "-E");
        assert_eq!(spec.pattern, r"ERROR.*timeout|panic");
        assert!(spec.is_match("ERROR connect timeout"));
        assert!(!spec.is_match("ERROR ok"));
    }

    #[test]
    fn keyword_spec_regex_mode_falls_back_when_rust_regex_rejects() {
        // Rust regex 与远端 grep 的 ERE 语法不完全等价：编译失败不应拦截下发，
        // 但本地判定需退回子串包含，否则匹配行全部丢失高亮
        let spec = LogKeywordSpec::parse(r"a\{2\}", true);
        assert_eq!(spec.grep_flag, "-E");
        assert_eq!(spec.pattern, r"a\{2\}", "模式串应原样下发给 grep");
        assert!(spec.is_match("xx a{2} yy"), "编译失败时应退回子串包含判定");
    }

    #[test]
    fn keyword_spec_is_empty_for_separator_only_input() {
        // 只有分隔符时不应下发 grep（空模式会匹配所有行）
        assert!(LogKeywordSpec::parse("|", false).is_empty());
        assert!(LogKeywordSpec::parse(r"\|", false).is_empty());
        assert!(!LogKeywordSpec::parse("a", false).is_empty());
    }

    /// 安全：搜索关键字来自用户输入，必须无法注入额外命令。
    ///
    /// 用**真实 sh** 执行脚本中的关键字片段来验证，而不是字符串匹配——
    /// 后者会把正确的 `'\''` 转义误判为漏洞（本测试初版即如此，已纠正）。
    #[test]
    fn build_grep_command_keyword_cannot_inject() {
        let preset = serde_json::json!({"logType": "file", "logPath": "/opt/logs/app.log"});
        let marker = format!("/tmp/PWNED_GREP_{}", std::process::id());
        let _ = std::fs::remove_file(&marker);

        for kw in [
            format!("a'; touch {}; echo '", marker),
            format!("a$(touch {})", marker),
            format!("a`touch {}`", marker),
            format!("a|touch {}", marker),
        ] {
            let cmd = build_grep_command(&preset, &kw, 0, None, None, false);

            // 把关键字片段单独交给真实 sh 求值（用 echo 观察它是否被当字面量）
            // grep 命令中关键字位于 -e '<escaped>' ，这里提取并复算其字面量形态
            let escaped = kw.replace('\'', "'\\''");
            let script = format!("printf '%s' '{}'", escaped);
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(&script)
                .output()
                .expect("应能执行 sh");
            let echoed = String::from_utf8_lossy(&out.stdout).to_string();

            assert!(
                !std::path::Path::new(&marker).exists(),
                "关键字触发了命令执行（注入）: kw={:?}",
                kw
            );
            assert_eq!(
                echoed, kw,
                "转义后应还原为字面量: kw={:?} echoed={:?}",
                kw, echoed
            );
            assert!(cmd.contains(&escaped), "命令中应含转义后的关键字");
        }
        let _ = std::fs::remove_file(&marker);
    }

    #[test]
    fn build_grep_command_multi_keyword_uses_extended_regex() {
        let preset = serde_json::json!({"logType": "file", "logPath": "/opt/logs/app.log"});
        let cmd = build_grep_command(&preset, "购卡|PrepaidCard", 5, None, None, false);
        assert!(cmd.contains("grep -C 5 -i -E -n -e '购卡|PrepaidCard'"),
            "多关键词应走 -E 并保留上下文行数: {}", cmd);
        assert!(!cmd.contains(" -F "), "不应再用 -F: {}", cmd);
    }

    #[test]
    fn build_grep_command_single_keyword_uses_fixed_string() {
        let preset = serde_json::json!({"logType": "file", "logPath": "/opt/logs/app.log"});
        let cmd = build_grep_command(&preset, "购卡", 0, None, None, false);
        assert!(cmd.contains("grep -i -F -n -e '购卡'"), "单关键词应保持 -F: {}", cmd);
    }

    #[test]
    fn parse_grep_output_marks_match_when_any_branch_hits() {
        let output = "\
10-上下文行
11:用户 购卡 请求
12:PrepaidCard 面值不足
13:无关行
";
        let lines = parse_grep_output(output, &LogKeywordSpec::parse("购卡|PrepaidCard", false), true);
        let l11 = lines.iter().find(|l| l["lineNum"] == "11").unwrap();
        let l12 = lines.iter().find(|l| l["lineNum"] == "12").unwrap();
        assert_eq!(l11["isMatch"], true, "命中任一分支应标记匹配行");
        assert_eq!(l12["isMatch"], true, "命中第二分支也应标记匹配行");
        let l10 = lines.iter().find(|l| l["lineNum"] == "10").unwrap();
        let l13 = lines.iter().find(|l| l["lineNum"] == "13").unwrap();
        assert_eq!(l10["isMatch"], false, "上下文行不应标记匹配");
        assert_eq!(l13["isMatch"], false, "未命中行不应标记匹配");
    }

    #[test]
    fn parse_grep_output_handles_context_timestamps_and_multifile_forms() {
        // 单文件 + 多文件（GNU grep 上下文线为 `file-NUM-content`）含 HH:MM:SS 时间戳，
        // 不得把时间戳里的冒号/数字当行号。
        let multi = "\
app.log:1:2026-01-01 12:34:56 ERROR boom
app.log-2-2026-01-01 12:34:57 INFO ctx
app.log-3-12:34:58 WARN ctx2
app.log:4:2026-01-01 12:34:59 ERROR boom2
";
        let lines = parse_grep_output(multi, &LogKeywordSpec::parse("ERROR", false), true);
        let nums: Vec<String> = lines.iter().map(|l| l["lineNum"].as_str().unwrap().to_string()).collect();
        assert_eq!(nums, vec!["1", "2", "3", "4"], "行号不应被时间戳污染");
        assert_eq!(lines[1]["content"], "2026-01-01 12:34:57 INFO ctx");
        assert_eq!(lines[2]["content"], "12:34:58 WARN ctx2");
        assert_eq!(lines[1]["isMatch"], false);
        assert_eq!(lines[3]["isMatch"], true);

        // 单文件上下文行 `NUM-CONTENT` 含 HH:MM:SS
        let single = "10-12:34:56 - context\n11:12:34:57 ERROR hit\n12-12:34:58 - ctx\n";
        let lines = parse_grep_output(single, &LogKeywordSpec::parse("ERROR", false), true);
        let nums: Vec<String> = lines.iter().map(|l| l["lineNum"].as_str().unwrap().to_string()).collect();
        assert_eq!(nums, vec!["10", "11", "12"]);
        assert_eq!(lines[0]["content"], "12:34:56 - context");
        assert_eq!(lines[1]["content"], "12:34:57 ERROR hit");
        assert!(lines[1]["isMatch"].as_bool().unwrap());
    }

    #[test]
    fn parse_grep_output_unnumbered_journalctl_lines_keep_timestamp_content() {
        // journalctl --grep 输出不带行号；时间戳中的 :34: 不能被误判为行号 34。
        let output = "\
-- Logs begin at Mon 2026-01-01 00:00:00 CST. --
Jan 01 12:34:56 host app[1]: ERROR boom
2026-01-01T12:34:57+0800 host app[1]: INFO ok
-- No entries --
";
        let lines = parse_grep_output(output, &LogKeywordSpec::parse("ERROR", false), false);
        assert_eq!(lines.len(), 1, "只有命中的日志行，不含 journalctl 头");
        assert_eq!(lines[0]["lineNum"], "1");
        assert_eq!(lines[0]["content"], "Jan 01 12:34:56 host app[1]: ERROR boom");
        assert!(lines[0]["isMatch"].as_bool().unwrap());
    }

    #[test]
    fn parse_grep_output_does_not_misjudge_hh_mm_ss_context_line_with_dash() {
        // 旧实现 rfind(':') 会把 `12:34:56 -` 的 `:56 -` 当作文件名行号分隔，
        // 或把时间戳的 34 当行号；现在必须得到正确的 lineNum=7。
        let output = "7-12:34:56 - WARN context\n8:12:34:57 ERROR hit\n";
        let lines = parse_grep_output(output, &LogKeywordSpec::parse("ERROR", false), true);
        assert_eq!(lines[0]["lineNum"], "7");
        assert_eq!(lines[0]["content"], "12:34:56 - WARN context");
        assert_eq!(lines[1]["lineNum"], "8");
    }
}
