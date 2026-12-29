//! M4 + M8 AI 对话纯状态逻辑：消息状态机、节流合并、工具确认门控与配对、历史上下文构造。

use supertool_core::logic::ai_provider::{AiProtocol, AiRoute};
use supertool_core::logic::assistant_llm::llm::{
    ChatMessage, ChatRequest, LlmEvent, ToolCall, ToolSpec,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCallStatus {
    Pending,
    Confirmed { preview: String },
    Rejected,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub arguments: String,
    pub status: ToolCallStatus,
    pub is_demo: bool,
}

impl ToolCallItem {
    pub fn from_core(call: &ToolCall, is_demo: bool) -> Self {
        let pretty = serde_json::from_str::<serde_json::Value>(&call.arguments)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| call.arguments.clone());
        Self {
            id: call.id.clone(),
            name: call.name.clone(),
            arguments: pretty,
            status: if is_demo {
                ToolCallStatus::Confirmed {
                    preview: "演示卡片（Lite 预览不执行）".into(),
                }
            } else {
                ToolCallStatus::Pending
            },
            is_demo,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatMessageItem {
    pub role: MessageRole,
    pub text: String,
    pub thinking: String,
    pub tool_calls: Vec<ToolCallItem>,
    pub usage: Option<(u64, u64)>,
    pub streaming: bool,
    pub cancelled: bool,
    pub error: Option<String>,
}

impl ChatMessageItem {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: MessageRole::User,
            text: text.into(),
            ..Default::default()
        }
    }

    pub fn assistant() -> Self {
        Self {
            role: MessageRole::Assistant,
            streaming: true,
            ..Default::default()
        }
    }

    pub fn apply_event(&mut self, event: LlmEvent, is_demo: bool) -> bool {
        match event {
            LlmEvent::TextDelta(d) => {
                if d.is_empty() {
                    return false;
                }
                self.text.push_str(&d);
                true
            }
            LlmEvent::ThinkingDelta(d) => {
                if d.is_empty() {
                    return false;
                }
                self.thinking.push_str(&d);
                true
            }
            LlmEvent::ToolCall(call) => {
                self.tool_calls.push(ToolCallItem::from_core(&call, is_demo));
                true
            }
            LlmEvent::Usage { input_tokens, output_tokens } => {
                self.usage = Some((input_tokens, output_tokens));
                true
            }
        }
    }

    /// 当前是否有待用户确认的工具调用（未点击前绝不执行）。
    pub fn has_pending_tools(&self) -> bool {
        self.tool_calls
            .iter()
            .any(|tc| tc.status == ToolCallStatus::Pending)
    }
}

impl Default for ChatMessageItem {
    fn default() -> Self {
        Self {
            role: MessageRole::Assistant,
            text: String::new(),
            thinking: String::new(),
            tool_calls: Vec::new(),
            usage: None,
            streaming: false,
            cancelled: false,
            error: None,
        }
    }
}

/// 流式事件节流合并器：按时间窗口攒批，避免每个 token 触发全量 UI 重建。
#[derive(Debug)]
pub struct StreamThrottle {
    window_ms: u64,
    last_flush_ms: Option<u64>,
    pending: Vec<LlmEvent>,
}

impl StreamThrottle {
    pub fn new(window_ms: u64) -> Self {
        Self {
            window_ms,
            last_flush_ms: None,
            pending: Vec::new(),
        }
    }

    pub fn push(&mut self, event: LlmEvent) {
        self.pending.push(event);
    }

    #[cfg(test)]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn take_if_ready(&mut self, now_ms: u64, force: bool) -> Vec<LlmEvent> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        if force || self.last_flush_ms.is_some_and(|last| now_ms.saturating_sub(last) >= self.window_ms) {
            self.last_flush_ms = Some(now_ms);
            return std::mem::take(&mut self.pending);
        }
        if self.last_flush_ms.is_none() {
            self.last_flush_ms = Some(now_ms);
        }
        Vec::new()
    }
}

/// 把历史用户/助手文本与已完成的 tool 配对转成 core `ChatRequest.messages`。
/// 对任何残留的 Pending 工具调用补一条拒绝 tool 消息，避免 OpenAI 400（dangling tool_calls）。
pub fn build_chat_messages(history: &[ChatMessageItem]) -> Vec<ChatMessage> {
    let mut out = Vec::new();
    for m in history {
        if m.error.is_some() {
            continue;
        }
        match m.role {
            MessageRole::User => {
                if !m.text.trim().is_empty() {
                    out.push(ChatMessage::text("user", m.text.clone()));
                }
            }
            MessageRole::Assistant => {
                // 仅把已 paired 的 assistant tool_calls 带入请求
                let paired: Vec<ToolCall> = m
                    .tool_calls
                    .iter()
                    .filter(|tc| tc.status != ToolCallStatus::Pending)
                    .filter(|tc| out.iter().any(|msg| msg.tool_call_id.as_deref() == Some(tc.id.as_str())))
                    .map(|tc| ToolCall {
                        id: tc.id.clone(),
                        name: tc.name.clone(),
                        arguments: tc.arguments.clone(),
                    })
                    .collect();
                if !m.text.trim().is_empty() || !paired.is_empty() {
                    let mut msg = ChatMessage::text("assistant", m.text.clone());
                    msg.tool_calls = paired;
                    out.push(msg);
                }
                // 对未处理的 Pending 工具补齐拒绝 tool 消息，保持角色配对合法
                for tc in m.tool_calls.iter().filter(|tc| tc.status == ToolCallStatus::Pending) {
                    out.push(ChatMessage::tool(
                        &tc.id,
                        &tc.name,
                        serde_json::json!({"rejected": true, "reason": "用户未确认或未拒绝，已按拒绝处理"}),
                    ));
                }
            }
        }
    }
    out
}

#[allow(dead_code)]
pub fn build_chat_request(history: &[ChatMessageItem], model: &str, tools: Vec<supertool_core::logic::assistant_llm::llm::ToolSpec>) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: build_chat_messages(history),
        tools,
        max_output_tokens: 2048,
        temperature: None,
    }
}

pub fn mock_route(base_url: &str) -> AiRoute {
    AiRoute {
        provider_name: "MockSSE".into(),
        protocol: AiProtocol::OpenAi,
        base_url: base_url.to_string(),
        api_key: "mock".into(),
        model_id: "mock-model".into(),
        context_window: 8192,
        max_output_tokens: 1024,
        vision: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn now_ms() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
    }

    #[test]
    fn assistant_message_applies_text_thinking_tool_and_usage() {
        let mut msg = ChatMessageItem::assistant();
        assert!(msg.apply_event(LlmEvent::ThinkingDelta("先想一下".into()), true));
        assert!(msg.apply_event(LlmEvent::TextDelta("# 标题".into()), true));
        assert!(msg.apply_event(
            LlmEvent::ToolCall(ToolCall {
                id: "t1".into(),
                name: "list_servers".into(),
                arguments: "{\"limit\":10}".into(),
            }),
            false
        ));
        assert!(msg.apply_event(LlmEvent::Usage { input_tokens: 5, output_tokens: 9 }, true));
        assert_eq!(msg.thinking, "先想一下");
        assert_eq!(msg.text, "# 标题");
        assert_eq!(msg.tool_calls.len(), 1);
        assert_eq!(msg.tool_calls[0].status, ToolCallStatus::Pending);
        assert!(msg.tool_calls[0].arguments.contains("\"limit\": 10"));
        assert_eq!(msg.usage, Some((5, 9)));
        assert!(!msg.apply_event(LlmEvent::TextDelta(String::new()), true));
    }

    #[test]
    fn throttle_merges_deltas_until_window_elapses() {
        let mut throttle = StreamThrottle::new(40);
        let t0 = now_ms();
        throttle.push(LlmEvent::TextDelta("a".into()));
        throttle.push(LlmEvent::TextDelta("b".into()));
        assert!(throttle.take_if_ready(t0, false).is_empty(), "窗口内不应刷新");
        assert_eq!(throttle.pending_len(), 2);
        let batch = throttle.take_if_ready(t0 + 45, false);
        assert_eq!(batch.len(), 2);
        assert!(throttle.pending_len() == 0);
        throttle.push(LlmEvent::TextDelta("c".into()));
        assert_eq!(throttle.take_if_ready(t0 + 46, true).len(), 1, "force 应立即刷新");
    }

    #[test]
    fn chat_history_pairs_pending_tools_and_skips_errors() {
        let mut assistant = ChatMessageItem::default();
        assistant.tool_calls.push(ToolCallItem {
            id: "call_1".into(),
            name: "list_todos".into(),
            arguments: "{}".into(),
            status: ToolCallStatus::Pending,
            is_demo: false,
        });
        let history = vec![
            ChatMessageItem::user("第一问"),
            ChatMessageItem { text: "第一答".into(), ..Default::default() },
            assistant,
            ChatMessageItem { error: Some("失败".into()), ..Default::default() },
            ChatMessageItem::user("第二问"),
        ];
        let msgs = build_chat_messages(&history);
        // user, assistant, tool(拒绝补齐), user —— 无悬挂 tool_calls
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[0].content, "第一问");
        assert_eq!(msgs[1].content, "第一答");
        assert_eq!(msgs[2].role, "tool");
        assert_eq!(msgs[2].tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(msgs[3].content, "第二问");
        let req = build_chat_request(&history, "mock-model", vec![]);
        assert_eq!(req.messages.len(), 4);
    }
}

/// 应用用户设置中的系统提示词与采样参数到 ChatRequest。
pub fn apply_runtime_prefs(
    messages: &mut Vec<ChatMessage>,
    system_prompt: &str,
    temperature_raw: &str,
    max_tokens_raw: &str,
) -> (Option<f64>, u32) {
    let trimmed = system_prompt.trim();
    if !trimmed.is_empty() {
        let already = messages.first().map(|m| m.role == "system").unwrap_or(false);
        if already {
            messages[0].content = trimmed.to_string();
        } else {
            messages.insert(0, ChatMessage::system(trimmed));
        }
    }
    let temp = temperature_raw.trim().parse::<f64>().ok().filter(|t| (0.0..=2.0).contains(t));
    let max_tokens = max_tokens_raw.trim().parse::<u32>().unwrap_or(2048).clamp(128, 32768);
    (temp, max_tokens)
}

#[cfg(test)]
mod prefs_tests {
    use super::*;

    #[test]
    fn runtime_prefs_injects_system_once_and_clamps_params() {
        let mut msgs = vec![ChatMessage::text("user", "hi")];
        let (t, mt) = apply_runtime_prefs(&mut msgs, "  简洁专业  ", "1.5", "1024");
        assert_eq!(msgs[0].role, "system");
        assert_eq!(msgs[0].content, "简洁专业");
        assert_eq!(t, Some(1.5));
        assert_eq!(mt, 1024);

        let (t2, mt2) = apply_runtime_prefs(&mut msgs, "更新提示", "9.9", "0");
        assert_eq!(msgs.len(), 2, "已有 system 不重复插入");
        assert_eq!(msgs[0].content, "更新提示");
        assert_eq!(t2, None);
        assert_eq!(mt2, 128);
    }
}

/// 组装完整 ChatRequest（供 AiView 与单测共用，直接断言请求结构）。
pub fn build_chat_request_with_prefs(
    model: &str,
    messages: Vec<ChatMessage>,
    tools: Vec<ToolSpec>,
    pass_tools: bool,
    system_prompt: &str,
    temp_raw: &str,
    tokens_raw: &str,
) -> ChatRequest {
    let mut messages = messages;
    let (temperature, max_tokens) = apply_runtime_prefs(&mut messages, system_prompt, temp_raw, tokens_raw);
    ChatRequest {
        model: model.to_string(),
        messages,
        tools: if pass_tools { tools } else { Vec::new() },
        max_output_tokens: max_tokens,
        temperature,
    }
}

#[cfg(test)]
mod chat_request_tests {
    use super::*;

    #[test]
    fn chat_request_carries_system_prompt_temperature_and_tokens() {
        let tools = vec![ToolSpec {
            name: "list_todos".into(),
            description: "列出待办".into(),
            parameters: serde_json::json!({"type": "object"}),
        }];
        let req = build_chat_request_with_prefs("test-model", vec![ChatMessage::text("user", "你好")], tools.clone(), true, "你是运维助手", "0.3", "4096");
        assert_eq!(req.model, "test-model");
        assert_eq!(req.messages[0].role, "system");
        assert_eq!(req.messages[0].content, "你是运维助手");
        assert_eq!(req.messages[1].content, "你好");
        assert_eq!(req.temperature, Some(0.3));
        assert_eq!(req.max_output_tokens, 4096);
        assert_eq!(req.tools.len(), 1);
        let req_no_tools = build_chat_request_with_prefs("m", vec![ChatMessage::text("user", "hi")], tools, false, "", "bad", "x");
        assert!(req_no_tools.tools.is_empty());
        assert_eq!(req_no_tools.messages.len(), 1);
        assert_eq!(req_no_tools.temperature, None);
    }
}
