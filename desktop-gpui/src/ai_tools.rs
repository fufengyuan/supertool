//! M8 AI 工具白名单：只暴露 core 已有纯只读能力，执行前必须用户确认。

use super::db_sql::wrap_page_sql;
use super::overview_view::{OverviewStats, parse_overview_stats};
use supertool_core::logic::assistant_llm::llm::{ChatMessage, ToolSpec};
use supertool_core::logic::CoreService;
use serde_json::{Value, json};

pub const MAX_TOOL_RESULT_CHARS: usize = 4000;
pub const MAX_TOOL_ROUNDS: usize = 3;

pub fn tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "list_todos".into(),
            description: "列出 Lite 当前隔离库的待办（可选 status: all/open/completed）".into(),
            parameters: json!({"type":"object","properties":{"status":{"type":"string","enum":["all","open","completed"]}}}),
        },
        ToolSpec {
            name: "list_servers".into(),
            description: "列出 Lite 当前隔离库的服务器（脱敏，不含密码和私钥）".into(),
            parameters: json!({"type":"object","properties":{}}),
        },
        ToolSpec {
            name: "get_overview_stats".into(),
            description: "获取 Lite 概览统计（待办/服务器/数据库连接数量）".into(),
            parameters: json!({"type":"object","properties":{}}),
        },
        ToolSpec {
            name: "query_database_readonly".into(),
            description: "对已登记的 SQLite 测试连接执行只读 SELECT（最多 50 行）".into(),
            parameters: json!({"type":"object","properties":{"connectionId":{"type":"string"},"sql":{"type":"string"}},"required":["connectionId","sql"]}),
        },
    ]
}

pub fn is_whitelisted(name: &str) -> bool {
    matches!(
        name,
        "list_todos" | "list_servers" | "get_overview_stats" | "query_database_readonly"
    )
}

/// 服务器列表严格脱敏：只保留安全展示字段，绝不返回 password / sshKeyPath 等凭据。
pub fn sanitize_servers(value: &Value) -> Value {
    let allowed = ["id", "name", "host", "port", "username", "description", "tags", "groupId"];
    let arr = value.as_array().cloned().unwrap_or_default();
    let safe: Vec<Value> = arr
        .iter()
        .map(|v| {
            let mut obj = serde_json::Map::new();
            for k in allowed {
                if let Some(val) = v.get(k) {
                    obj.insert(k.to_string(), val.clone());
                }
            }
            Value::Object(obj)
        })
        .collect();
    json!({"servers": safe, "count": safe.len()})
}

/// 待办精简字段，不返回冗余描述/加密/归属字段。
pub fn sanitize_todos(value: &Value, status: Option<&str>) -> Value {
    let arr = value.as_array().cloned().unwrap_or_default();
    let safe: Vec<Value> = arr
        .iter()
        .filter(|v| match status {
            Some("open") => v.get("completed").and_then(Value::as_bool) != Some(true),
            Some("completed") => v.get("completed").and_then(Value::as_bool) == Some(true),
            _ => true,
        })
        .map(|v| {
            let mut obj = serde_json::Map::new();
            for k in ["id", "text", "completed", "priority", "dueDate", "tag"] {
                if let Some(val) = v.get(k) {
                    obj.insert(k.to_string(), val.clone());
                }
            }
            Value::Object(obj)
        })
        .collect();
    json!({"todos": safe, "count": safe.len()})
}

pub fn truncate_result(value: &Value) -> Value {
    let text = value.to_string();
    if text.chars().count() <= MAX_TOOL_RESULT_CHARS {
        return value.clone();
    }
    let prefix: String = text.chars().take(MAX_TOOL_RESULT_CHARS).collect();
    json!({"truncated": true, "preview": prefix})
}

/// 仅执行白名单工具；非白名单直接拒绝，不触碰 core。
pub async fn execute_tool(
    core: &CoreService,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    if !is_whitelisted(name) {
        return Err(format!("不支持的工具 {}，已拒绝", name));
    }
    let result = match name {
        "list_todos" => {
            let todos = core.get_all_todos().await?;
            let status = args.get("status").and_then(Value::as_str);
            sanitize_todos(&todos, status)
        }
        "list_servers" => {
            let servers = core.get_all_servers().await?;
            sanitize_servers(&servers)
        }
        "get_overview_stats" => {
            let todos = core.get_all_todos().await?;
            let servers = core.get_all_servers().await?;
            let conn_count = core.db_read(|conn| {
                conn.query_row(
                    "SELECT COUNT(*) FROM db_connections",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| e.to_string())
            })?;
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            let conn_count = conn_count?;
            let stats: OverviewStats =
                parse_overview_stats(&todos, &servers, conn_count.max(0) as usize, 0, 0, 0, &today)?;
            serde_json::to_value(stats).map_err(|e| e.to_string())?
        }
        "query_database_readonly" => {
            let conn_id = args
                .get("connectionId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let sql = args.get("sql").and_then(Value::as_str).unwrap_or("").to_string();
            let db_type = core.db_read(|conn| {
                conn.query_row(
                    "SELECT type FROM db_connections WHERE id = ?1",
                    rusqlite::params![conn_id],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|e| e.to_string())
            })?;
            let db_type = db_type?;
            if db_type.trim().to_ascii_lowercase() != "sqlite" {
                return Err("query_database_readonly 仅支持已登记的 SQLite 连接".into());
            }
            let paged = wrap_page_sql(&sql, 50, 0)?;
            let value = supertool_core::commands_database::db_query(conn_id, paged).await?;
            let qr = super::db_state::QueryResult::from_json(&value)?;
            json!({"columns": qr.columns, "row_count": qr.rows.len(), "limit": 50})
        }
        _ => return Err(format!("不支持的工具 {}，已拒绝", name)),
    };
    Ok(truncate_result(&result))
}

/// 把工具结果/拒绝说明按 OpenAI 协议回灌历史；返回带有 `tool_calls` 的 assistant 消息与对应 tool 消息。
    #[allow(dead_code)]
    pub fn append_tool_pair(
    history: &mut Vec<ChatMessage>,
    assistant_text: &str,
    calls: &[(String, String, String)],
    results: &[(String, String, Value)],
) {
    let mut assistant = ChatMessage::text("assistant", assistant_text);
    assistant.tool_calls = calls
        .iter()
        .map(|(id, name, arguments)| supertool_core::logic::assistant_llm::llm::ToolCall {
            id: id.clone(),
            name: name.clone(),
            arguments: arguments.clone(),
        })
        .collect();
    history.push(assistant);
    for (call_id, name, result) in results {
        history.push(ChatMessage::tool(call_id, name, result.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db_sql::check_read_only_sql;

    #[test]
    fn server_sanitization_removes_all_secret_fields() {
        let raw = json!([
            {"id":"s1","name":"prod","host":"203.0.113.10","port":22,"username":"root",
             "password":"secret-pw","sshKeyPath":"/root/.ssh/id_rsa","privateKey":"-----BEGIN",
             "description":"test","tags":["db"],"groupId":"g1"}
        ]);
        let safe = sanitize_servers(&raw).to_string();
        for forbidden in ["secret-pw", "id_rsa", "BEGIN", "password", "sshKeyPath", "privateKey"] {
            assert!(!safe.contains(forbidden), "敏感字段泄漏: {}", forbidden);
        }
        assert!(safe.contains("203.0.113.10"));
        assert!(safe.contains("\"count\":1"));
    }

    #[test]
    fn todo_sanitization_keeps_only_list_fields_and_filters_status() {
        let raw = json!([
            {"id":"1","text":"a","completed":false,"priority":"high","dueDate":"2026-12-28","tag":"dev","description":"secret-note","owner":"x"},
            {"id":"2","text":"b","completed":true,"priority":"low","dueDate":"","tag":""}
        ]);
        let open = sanitize_todos(&raw, Some("open")).to_string();
        assert!(open.contains("\"count\":1"));
        assert!(!open.contains("secret-note"));
        assert!(!open.contains("owner"));
        assert_eq!(sanitize_todos(&raw, None)["count"], 2);
    }

    #[test]
    fn whitelist_and_truncation_and_readonly_guard() {
        for name in ["list_todos", "list_servers", "get_overview_stats", "query_database_readonly"] {
            assert!(is_whitelisted(name));
        }
        assert!(!is_whitelisted("exec_command"));
        assert!(!is_whitelisted("delete_todo"));
        let big = json!({"data": "x".repeat(8000)});
        assert_eq!(truncate_result(&big)["truncated"], true);
        assert!(check_read_only_sql("SELECT * FROM t").is_ok());
        assert!(check_read_only_sql("SELECT 1; DROP TABLE t").is_err());
    }

    #[test]
    fn tool_pair_keeps_openai_role_pairing() {
        let mut history = Vec::new();
        append_tool_pair(
            &mut history,
            "",
            &[("call_1".into(), "list_servers".into(), "{}".into())],
            &[("call_1".into(), "list_servers".into(), json!({"servers": []}))],
        );
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].role, "assistant");
        assert_eq!(history[0].tool_calls[0].id, "call_1");
        assert_eq!(history[1].role, "tool");
        assert_eq!(history[1].tool_call_id.as_deref(), Some("call_1"));
        let body = supertool_core::logic::assistant_llm::llm::build_body(
            supertool_core::logic::ai_provider::AiProtocol::OpenAi,
            &supertool_core::logic::assistant_llm::llm::ChatRequest {
                model: "m".into(),
                messages: history,
                tools: tool_specs(),
                max_output_tokens: 100,
                temperature: None,
            },
            true,
        );
        assert_eq!(body["messages"][1]["tool_call_id"], "call_1");
        assert_eq!(body["tools"].as_array().unwrap().len(), 4);
    }
}
