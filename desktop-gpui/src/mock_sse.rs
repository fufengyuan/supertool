//! 本地回环 OpenAI 兼容 Mock SSE 服务（M4 基础 AI 对话开箱即用，不花真实额度）。
//!
//! 仅监听 `127.0.0.1` 随机端口，按 `data: {...}\n\n` + `data: [DONE]\n\n` 分片慢速吐出；
//! 构造真实 `AiRoute` 喂给 core `stream_completion`，测的是真实 HTTP SSE +
//! core 解析器 + UI 流式刷新全链路。

use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockScenario {
    Markdown,
    Thinking,
    Tool,
    Agent,
    Error,
}

impl MockScenario {
    pub fn from_input(input: &str) -> (Self, String) {
        let trimmed = input.trim_start();
        for (prefix, scenario) in [
            ("/markdown", Self::Markdown),
            ("/thinking", Self::Thinking),
            ("/tool", Self::Tool),
            ("/agent", Self::Agent),
            ("/error", Self::Error),
        ] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                return (scenario, rest.trim().to_string());
            }
        }
        (Self::Markdown, input.to_string())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown 长回复",
            Self::Thinking => "思考 + 正文",
            Self::Tool => "工具调用卡片",
            Self::Agent => "工具确认闭环",
            Self::Error => "HTTP 500 错误兜底",
        }
    }

    pub const ALL: [Self; 5] = [Self::Markdown, Self::Thinking, Self::Tool, Self::Agent, Self::Error];
}

pub struct MockSseServer {
    pub base_url: String,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MockSseServer {
    pub fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("启动本地 Mock SSE 服务失败: {}", e))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("读取 Mock 端口失败: {}", e))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("设置非阻塞失败: {}", e))?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("supertool-lite-mock-sse".into())
            .spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                            handle_connection(stream);
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| format!("启动 Mock 线程失败: {}", e))?;
        Ok(Self {
            base_url: format!("http://{}", addr),
            shutdown,
            thread: Some(thread),
        })
    }

    pub fn disabled() -> Self {
        Self {
            base_url: "http://127.0.0.1:1".into(),
            shutdown: Arc::new(AtomicBool::new(true)),
            thread: None,
        }
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for MockSseServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_connection(mut stream: TcpStream) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length.min(256 * 1024)];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }
    let body_text = String::from_utf8_lossy(&body);
    let user_text = extract_last_user_text(&body_text);
    let (scenario, prompt) = MockScenario::from_input(&user_text);
    let has_tool_result = body_text.contains("\"role\":\"tool\"")
        || body_text.contains("\"role\": \"tool\"");
    let prompt = if prompt.is_empty() {
        "SuperTool Lite 验证".to_string()
    } else {
        prompt
    };

    if scenario == MockScenario::Error {
        let payload = json!({"error": {"message": "mock upstream 500 (scenario /error)", "type": "server_error"}}).to_string();
        let response = format!(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            payload.len(),
            payload
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
        return;
    }

    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    let _ = stream.flush();

    let chunks: Vec<serde_json::Value> = match scenario {
        MockScenario::Markdown => markdown_chunks(&prompt),
        MockScenario::Thinking => thinking_chunks(&prompt),
        MockScenario::Tool => tool_chunks(),
        MockScenario::Agent => {
            if has_tool_result {
                agent_final_chunks(&body_text)
            } else {
                agent_tool_call_chunks()
            }
        }
        MockScenario::Error => unreachable!(),
    };
    for chunk in chunks {
        let frame = format!("data: {}\n\n", chunk);
        if stream.write_all(frame.as_bytes()).is_err() {
            return;
        }
        let _ = stream.flush();
        std::thread::sleep(Duration::from_millis(30));
    }
    let _ = stream.write_all(b"data: [DONE]\n\n");
    let _ = stream.flush();
}

fn extract_last_user_text(body: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return String::new();
    };
    v.get("messages")
        .and_then(serde_json::Value::as_array)
        .and_then(|arr| arr.iter().rev().find(|m| m["role"] == "user"))
        .and_then(|m| m["content"].as_str())
        .unwrap_or("")
        .to_string()
}

fn chunk_delta(delta: serde_json::Value, finish_reason: Option<&str>, usage: Option<serde_json::Value>) -> serde_json::Value {
    let mut choice = json!({"index": 0, "delta": delta, "finish_reason": finish_reason});
    if let Some(u) = usage {
        choice = json!({"index": 0, "delta": delta, "finish_reason": finish_reason});
        return json!({
            "id": "mock-sse", "object": "chat.completion.chunk", "created": 1,
            "model": "mock-model", "choices": [choice], "usage": u
        });
    }
    json!({
        "id": "mock-sse", "object": "chat.completion.chunk", "created": 1,
        "model": "mock-model", "choices": [choice]
    })
}

fn markdown_chunks(prompt: &str) -> Vec<serde_json::Value> {
    let text = format!(
        "# SuperTool Lite 验证回复\n\n你好，针对「{prompt}」这是一段 **Markdown 流式渲染** 验证：\n\n\
         - 标题、加粗、列表\n- 行内代码 `CoreBridge::request` 与代码块\n\n\
         ```rust\nlet bridge = CoreBridge::isolated()?;\nlet todos = bridge.run(|c| async move {{ c.get_all_todos().await }}).await?;\n```\n\n\
         | 模块 | 状态 | 说明 |\n|---|---|---|\n| M2 终端 | Go | 事件驱动 PTY |\n| M3 数据库 | Go | 10 万行虚拟滚动 |\n| M4 对话 | 验证中 | Markdown 流式 |\n\n\
         > 所有内容均由本地 Mock SSE 分片吐出，经 core `stream_completion` 解析。\n"
    );
    text.chars()
        .collect::<Vec<char>>()
        .chunks(18)
        .map(|c| chunk_delta(json!({"content": c.iter().collect::<String>()}), None, None))
        .chain(std::iter::once(chunk_delta(json!({}), Some("stop"), Some(json!({"prompt_tokens": 12, "completion_tokens": 96})))))
        .collect()
}

fn thinking_chunks(prompt: &str) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for piece in [
        "先确认用户需求：",
        &format!("围绕「{prompt}」"),
        "组织回答结构，",
        "并验证思考增量与正文增量分离。",
    ] {
        out.push(chunk_delta(json!({"reasoning_content": piece}), None, None));
    }
    for piece in ["分析完成。\n\n", "**思考过程**不会写入正文，", "仅作为可折叠面板展示；", "下面是最终答案：GPUI + supertool-core 链路可用。"] {
        out.push(chunk_delta(json!({"content": piece}), None, None));
    }
    out.push(chunk_delta(json!({}), Some("stop"), Some(json!({"prompt_tokens": 8, "completion_tokens": 30}))));
    out
}

fn tool_chunks() -> Vec<serde_json::Value> {
    vec![
        chunk_delta(json!({"content": "我来查询服务器列表（Lite 预览只展示工具调用，不执行）。"}), None, None),
        chunk_delta(json!({"tool_calls": [{"index": 0, "id": "call_mock_1", "type": "function", "function": {"name": "list_servers", "arguments": "{\"limit\":"}}]}), None, None),
        chunk_delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": "10,\"group\":\"all\"}"}}]}), None, None),
        chunk_delta(json!({}), Some("tool_calls"), Some(json!({"prompt_tokens": 10, "completion_tokens": 24}))),
    ]
}

fn agent_tool_call_chunks() -> Vec<serde_json::Value> {
    vec![
        chunk_delta(json!({"content": "我先查询当前隔离库待办，再为你总结。"}), None, None),
        chunk_delta(json!({"tool_calls": [{"index": 0, "id": "call_mock_agent", "type": "function", "function": {"name": "list_todos", "arguments": "{\"status\":\"all\""}}]}), None, None),
        chunk_delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": "}"}}]}), None, None),
        chunk_delta(json!({}), Some("tool_calls"), Some(json!({"prompt_tokens": 15, "completion_tokens": 22}))),
    ]
}

fn agent_final_chunks(body: &str) -> Vec<serde_json::Value> {
    // 从请求体里摘出 tool 结果片段作为最终总结依据（不泄漏任何凭据）
    let snippet = body
        .split("\"role\":\"tool\"")
        .nth(1)
        .map(|s| s.chars().take(120).collect::<String>())
        .unwrap_or_default();
    let text = format!(
        "# 工具执行结果总结\n\n已基于真实查询结果完成总结：\n\n- 工具回灌内容片段：`{}`\n- **确认执行 → 结果回灌 → 模型总结** 闭环验证通过。\n\n> 本轮由本地 Mock SSE 驱动，仅调用白名单只读工具。\n",
        snippet.replace(['\n', '\r'], " ")
    );
    text.chars()
        .collect::<Vec<char>>()
        .chunks(20)
        .map(|c| chunk_delta(json!({"content": c.iter().collect::<String>()}), None, None))
        .chain(std::iter::once(chunk_delta(json!({}), Some("stop"), Some(json!({"prompt_tokens": 60, "completion_tokens": 80})))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use supertool_core::logic::ai_provider::{AiProtocol, AiRoute};
    use supertool_core::logic::assistant_llm::llm::{ChatMessage, ChatRequest, LlmEvent, stream_completion};

    fn route(base_url: &str) -> AiRoute {
        AiRoute {
            provider_name: "MockSse".into(),
            protocol: AiProtocol::OpenAi,
            base_url: base_url.into(),
            api_key: "mock-key".into(),
            model_id: "mock-model".into(),
            context_window: 8192,
            max_output_tokens: 1024,
            vision: false,
        }
    }

    fn request(prompt: &str) -> ChatRequest {
        ChatRequest {
            model: "mock-model".into(),
            messages: vec![ChatMessage::text("user", prompt)],
            tools: vec![],
            max_output_tokens: 1024,
            temperature: None,
        }
    }

    #[tokio::test]
    async fn mock_sse_streams_markdown_thinking_tool_and_error() {
        let server = MockSseServer::start().unwrap();
        let route = route(&server.base_url);

        // 1) Markdown 长回复：TextDelta + Usage
        let mut events = Vec::new();
        let turn = stream_completion(&route, &request("/markdown"), &mut |e| events.push(e))
            .await
            .unwrap();
        assert!(turn.text.contains("# SuperTool Lite 验证回复"));
        assert!(turn.text.contains("| M3 数据库 |"));
        assert!(events.iter().any(|e| matches!(e, LlmEvent::TextDelta(_))));
        assert!(events.iter().any(|e| matches!(e, LlmEvent::Usage { .. })));

        // 2) 思考增量 + 正文增量
        let mut events = Vec::new();
        let turn = stream_completion(&route, &request("/thinking 测试"), &mut |e| events.push(e))
            .await
            .unwrap();
        assert!(!turn.thinking.is_empty(), "应收到 ThinkingDelta");
        assert!(!turn.text.is_empty(), "应收到 TextDelta");
        assert!(events.iter().any(|e| matches!(e, LlmEvent::ThinkingDelta(_))));

        // 3) 工具调用卡片：core 解析出合法 ToolCall JSON
        let mut events = Vec::new();
        let turn = stream_completion(&route, &request("/tool"), &mut |e| events.push(e))
            .await
            .unwrap();
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "list_servers");
        let args: serde_json::Value = serde_json::from_str(&turn.tool_calls[0].arguments).unwrap();
        assert_eq!(args["limit"], 10);
        assert!(events.iter().any(|e| matches!(e, LlmEvent::ToolCall(_))));

        // 4) 错误兜底
        let err = stream_completion(&route, &request("/error"), &mut |_| {})
            .await
            .unwrap_err();
        assert!(err.contains("500"), "unexpected error: {}", err);

        drop(server);
    }

    #[test]
    fn scenario_prefix_parsing() {
        assert_eq!(MockScenario::from_input("/thinking hi"), (MockScenario::Thinking, "hi".into()));
        assert_eq!(MockScenario::from_input("普通问题"), (MockScenario::Markdown, "普通问题".into()));
    }

    #[tokio::test]
    async fn two_turn_tool_confirm_and_feedback_loop() {
        use crate::ai_tools::{append_tool_pair, execute_tool, tool_specs};
        use supertool_core::db::Database;
        use supertool_core::logic::CoreService;

        let server = MockSseServer::start().unwrap();
        let route = route(&server.base_url);
        let dir = std::env::temp_dir().join(format!("lite-m8-tool-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = CoreService::new(Database::new(&dir.join("t.db")).unwrap(), dir.clone());
        core.add_todo(json!({"text": "M8 真实待办验证"})).await.unwrap();

        // 第一轮：用户提问 → 模型返回 tool_calls 分片
        let mut history = vec![ChatMessage::text("user", "/agent 查看待办")];
        let mut first_events = Vec::new();
        let turn1 = stream_completion(
            &route,
            &ChatRequest {
                model: "mock-model".into(),
                messages: history.clone(),
                tools: tool_specs(),
                max_output_tokens: 1024,
                temperature: None,
            },
            &mut |e| first_events.push(e),
        )
        .await
        .unwrap();
        assert_eq!(turn1.tool_calls.len(), 1);
        assert_eq!(turn1.tool_calls[0].name, "list_todos");
        assert_eq!(turn1.tool_calls[0].id, "call_mock_agent");
        assert!(first_events.iter().any(|e| matches!(e, LlmEvent::ToolCall(_))));

        // 用户未确认前：不执行任何工具（历史里没有 tool 消息）
        assert!(!history.iter().any(|m| m.role == "tool"));

        // 点击确认执行 → 真实查隔离库 → 回灌 tool 消息
        let tool_result = execute_tool(&core, "list_todos", &json!({"status":"all"}))
            .await
            .unwrap();
        assert!(tool_result.to_string().contains("M8 真实待办验证"));
        append_tool_pair(
            &mut history,
            &turn1.text,
            &[(
                turn1.tool_calls[0].id.clone(),
                turn1.tool_calls[0].name.clone(),
                turn1.tool_calls[0].arguments.clone(),
            )],
            &[(
                turn1.tool_calls[0].id.clone(),
                turn1.tool_calls[0].name.clone(),
                tool_result.clone(),
            )],
        );
        assert_eq!(history.last().unwrap().role, "tool");
        assert_eq!(history.last().unwrap().tool_call_id.as_deref(), Some("call_mock_agent"));

        // 第二轮：模型基于 tool 结果流式给出最终总结
        let mut second_events = Vec::new();
        let turn2 = stream_completion(
            &route,
            &ChatRequest {
                model: "mock-model".into(),
                messages: history.clone(),
                tools: tool_specs(),
                max_output_tokens: 1024,
                temperature: None,
            },
            &mut |e| second_events.push(e),
        )
        .await
        .unwrap();
        assert!(turn2.text.contains("# 工具执行结果总结"));
        assert!(turn2.text.contains("闭环验证通过"));
        assert!(second_events.iter().any(|e| matches!(e, LlmEvent::TextDelta(_))));
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
