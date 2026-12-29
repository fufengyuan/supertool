//! M4 + M8 基础 AI 对话：Markdown 流式 + 工具确认执行闭环 + MessageScroller 虚拟化 + 会话持久化。

use gpui_kit::component::button::Button;
use super::ai_sessions::{AiSessionStore, SessionMeta};
use super::ai_state::{
    ChatMessageItem, MessageRole, StreamThrottle, ToolCallStatus, build_chat_messages, mock_route,
};
use super::ai_tools::{MAX_TOOL_ROUNDS, execute_tool, tool_specs};
use super::bridge::CoreBridge;
use super::mock_sse::{MockScenario, MockSseServer};
use super::terminal_panels::snippet_bytes;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, DispatchPhase, ElementId, IntoElement,
    Render, Window, canvas, div, px,
};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use supertool_core::logic::ai_provider::{AiProtocol, AiRoute};
use supertool_core::logic::assistant_llm::llm::{
    ChatMessage, LlmEvent, ToolCall, stream_completion,
};

const THROTTLE_MS: u64 = 40;

#[derive(Clone)]
struct ConfiguredModel {
    label: String,
    route: AiRoute,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiSourceKind {
    Mock(MockScenario),
    Configured(usize),
    Custom,
}

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct ConfirmToolCall {
    pub msg_index: usize,
    pub call_index: usize,
}

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct RejectToolCall {
    pub msg_index: usize,
    pub call_index: usize,
}

#[derive(Debug)]
enum AiDemoStep {
    Prompt(String),
    ConfirmFirstPending,
}

pub struct AiView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    mock: MockSseServer,
    configured: Vec<ConfiguredModel>,
    source: AiSourceKind,
    custom_base_url_input: gpui_kit::Entity<InputState>,
    custom_model_input: gpui_kit::Entity<InputState>,
    custom_api_key_input: gpui_kit::Entity<InputState>,
    ai_params_open: bool,
    ai_sys_input: gpui_kit::Entity<InputState>,
    ai_temp_input: gpui_kit::Entity<InputState>,
    ai_max_input: gpui_kit::Entity<InputState>,
    messages: Vec<ChatMessageItem>,
    /// 原始 core 协议消息历史（含 assistant tool_calls + role=tool 回灌）
    protocol_history: Vec<ChatMessage>,
    thinking_open: Vec<bool>,
    input: gpui_kit::Entity<TextareaState>,
    streaming: bool,
    follow_bottom: bool,
    scroll_state: gpui_kit::Entity<MessageScrollerState>,
    cancel: Arc<AtomicBool>,
    task: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<LlmEvent>>,
    done_rx: Option<tokio::sync::oneshot::Receiver<Result<(), String>>>,
    status: String,
    tool_rounds: usize,
    sessions: AiSessionStore,
    session_metas: Vec<SessionMeta>,
    current_session: String,
    show_sessions: bool,
    confirm_delete_session: Option<String>,
    demo_rx: Option<tokio::sync::mpsc::UnboundedReceiver<AiDemoStep>>,
}

impl AiView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mock = MockSseServer::start().unwrap_or_else(|_| MockSseServer::disabled());
        let input = cx.new(|cx| TextareaState::new(window, cx));
        let custom_base_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("Base URL (http://127.0.0.1:8000/v1)"));
        let custom_model_input = cx.new(|cx| InputState::new(window, cx).placeholder("Model ID"));
        let custom_api_key_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("API Key（仅存内存）"));
        let init_prefs = super::theme::load_prefs(bridge.core().app_dir());
        let ai_sys_input = cx.new(|cx| InputState::new(window, cx).placeholder("系统提示词（留空则不注入）"));
        let ai_temp_input = cx.new(|cx| InputState::new(window, cx).placeholder("0.2 ~ 1.0"));
        let ai_max_input = cx.new(|cx| InputState::new(window, cx).placeholder("2048 / 4096"));
        cx.subscribe(&input, |this, _input, event, cx| match event {
            InputEvent::PressEnter { shift, .. } => {
                if !*shift {
                    this.send(cx);
                }
            }
            _ => {}
        })
        .detach();
        let sessions = AiSessionStore::open(bridge.core().app_dir())
            .unwrap_or_else(|_| AiSessionStore::open(std::env::temp_dir().as_path()).expect("temp session store"));
        let session_metas = sessions.list_sessions().unwrap_or_default();
        let scroll_state = cx.new(|cx| MessageScrollerState::new(0, cx));
        let mut view = Self {
            bridge,
            window: window.window_handle(),
            mock,
            configured: Vec::new(),
            source: AiSourceKind::Mock(MockScenario::Markdown),
            custom_base_url_input,
            custom_model_input,
            custom_api_key_input,
            messages: Vec::new(),
            protocol_history: Vec::new(),
            thinking_open: Vec::new(),
            input,
            streaming: false,
            follow_bottom: true,
            scroll_state,
            cancel: Arc::new(AtomicBool::new(false)),
            task: Arc::new(std::sync::Mutex::new(None)),
            event_rx: None,
            done_rx: None,
            status: "就绪 · 默认本地 Mock SSE（Enter 发送 / Shift+Enter 换行）".to_string(),
            tool_rounds: 0,
            sessions,
            session_metas,
            current_session: String::new(),
            show_sessions: false,
            confirm_delete_session: None,
            demo_rx: None,
            ai_params_open: false,
            ai_sys_input,
            ai_temp_input,
            ai_max_input,
        };
        view.init_ai_param_inputs(init_prefs, window, cx);
        view.load_configured_models(cx);
        if std::env::var("SUPERTOOL_LITE_M8_DEMO").as_deref() == Ok("agent") {
            view.start_demo(cx);
        }
        view
    }

    fn start_demo(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.demo_rx = Some(rx);
        std::thread::Builder::new()
            .name("supertool-lite-m8-ai".into())
            .spawn(move || {
                use std::time::Duration;
                std::thread::sleep(Duration::from_millis(1500));
                let _ = tx.send(AiDemoStep::Prompt("/agent 查看待办并总结".into()));
                std::thread::sleep(Duration::from_millis(3500));
                let _ = tx.send(AiDemoStep::ConfirmFirstPending);
            })
            .ok();
        let handle = cx.entity().clone();
        App::spawn(cx, async move |app| {
            let rx = app.update(|cx| handle.update(cx, |view, _| view.demo_rx.take()));
            let Some(mut rx) = rx else { return };
            while let Some(step) = rx.recv().await {
                app.update(|cx| {
                    let _ = handle.update(cx, |view, cx| match step {
                        AiDemoStep::Prompt(p) => {
                            let window = view.window;
                            let input = view.input.clone();
                            let _ = window.update(cx, |_, window, cx| {
                                input.update(cx, |state, cx| state.set_value(p, window, cx));
                            });
                            view.send(cx);
                        }
                        AiDemoStep::ConfirmFirstPending => {
                            let pending = view.messages.iter().enumerate().find_map(|(mi, m)| {
                                m.tool_calls.iter().enumerate().find_map(|(ci, t)| {
                                    if t.status == ToolCallStatus::Pending {
                                        Some((mi, ci))
                                    } else {
                                        None
                                    }
                                })
                            });
                            if let Some((mi, ci)) = pending {
                                view.handle_tool_call(mi, ci, true, cx);
                            }
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn load_configured_models(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let providers = core.ai_providers_decrypted()?;
                let active = core.get_active_ai_model().await.ok();
                let active_provider = active
                    .as_ref()
                    .and_then(|v| v.get("providerId").and_then(serde_json::Value::as_str))
                    .unwrap_or("");
                let active_model = active
                    .as_ref()
                    .and_then(|v| v.get("modelId").and_then(serde_json::Value::as_str))
                    .unwrap_or("");
                let mut out = Vec::new();
                for p in providers.into_iter().filter(|p| p.enabled) {
                    for m in p.models.iter() {
                        let is_active = p.id == active_provider && m.id == active_model;
                        let name = if m.label.is_empty() { m.id.clone() } else { m.label.clone() };
                        let label = if p.name.is_empty() { name } else { format!("{} · {}", p.name, name) };
                        let context_window = m.context_window.clamp(512, 4_000_000);
                        out.push((is_active, ConfiguredModel {
                            label,
                            route: AiRoute {
                                provider_name: p.name.clone(),
                                protocol: p.protocol,
                                base_url: p.base_url.clone(),
                                api_key: p.api_key.clone(),
                                model_id: m.id.clone(),
                                context_window,
                                max_output_tokens: m.max_output_tokens.max(1).min(context_window.saturating_sub(1).max(1)),
                                vision: m.vision,
                            },
                        }));
                    }
                }
                out.sort_by_key(|(active, _)| !*active);
                Ok(out.into_iter().map(|(_, m)| m).collect::<Vec<_>>())
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(models) => {
                        this.status = if models.is_empty() {
                            "就绪 · 默认本地 Mock SSE（隔离库未配置真实模型）".to_string()
                        } else {
                            format!("就绪 · 已读取 {} 个隔离库模型，默认仍使用 Mock SSE", models.len())
                        };
                        this.configured = models;
                        cx.notify();
                    }
                    Err(e) => {
                        this.status = format!("读取模型配置失败（仍可用 Mock）: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    fn current_route(&self, cx: &Context<Self>) -> Result<(AiRoute, bool), String> {
        match &self.source {
            AiSourceKind::Mock(_) => Ok((mock_route(&self.mock.base_url), true)),
            AiSourceKind::Configured(idx) => self
                .configured
                .get(*idx)
                .map(|m| (m.route.clone(), false))
                .ok_or_else(|| "所选模型不存在".to_string()),
            AiSourceKind::Custom => {
                let base_url = self.custom_base_url_input.read(cx).value().to_string();
                let model = self.custom_model_input.read(cx).value().to_string();
                let api_key = self.custom_api_key_input.read(cx).value().to_string();
                if base_url.trim().is_empty() || model.trim().is_empty() {
                    return Err("请先填写 Base URL 和 Model ID".to_string());
                }
                Ok((
                    AiRoute {
                        provider_name: "Custom".into(),
                        protocol: AiProtocol::OpenAi,
                        base_url: base_url.trim().trim_end_matches('/').into(),
                        api_key,
                        model_id: model.trim().into(),
                        context_window: 8192,
                        max_output_tokens: 2048,
                        vision: false,
                    },
                    false,
                ))
            }
        }
    }

    fn persist_current(&mut self, cx: &mut Context<Self>) {
        if self.current_session.is_empty() {
            match self.sessions.create_session("新会话") {
                Ok(meta) => self.current_session = meta.id,
                Err(e) => {
                    self.status = format!("会话持久化失败: {}", e);
                    return;
                }
            }
        }
        let _ = self.sessions.save_messages(&self.current_session, &self.messages);
        self.session_metas = self.sessions.list_sessions().unwrap_or_default();
        let _ = cx;
    }

    pub fn new_chat(&mut self, cx: &mut Context<Self>) {
        if self.streaming {
            self.stop(cx);
        }
        self.persist_current(cx);
        self.messages.clear();
        self.protocol_history.clear();
        self.thinking_open.clear();
        self.current_session.clear();
        self.tool_rounds = 0;
        self.follow_bottom = true;
        self.status = "新对话已开始".to_string();
        self.sync_scroller(cx);
        cx.notify();
    }

    pub fn load_session(&mut self, id: String, cx: &mut Context<Self>) {
        if self.streaming {
            self.stop(cx);
        }
        self.persist_current(cx);
        match self.sessions.load_messages(&id) {
            Ok(msgs) => {
                self.messages = msgs;
                self.protocol_history.clear();
                self.thinking_open = vec![false; self.messages.len()];
                self.current_session = id;
                self.tool_rounds = 0;
                self.follow_bottom = true;
                self.status = format!("已恢复历史会话（{} 条消息）", self.messages.len());
                self.sync_scroller(cx);
            }
            Err(e) => self.status = format!("加载会话失败: {}", e),
        }
        cx.notify();
    }

    pub fn delete_session(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete_session = None;
        let _ = self.sessions.delete_session(&id);
        if self.current_session == id {
            self.current_session.clear();
            self.messages.clear();
            self.protocol_history.clear();
            self.thinking_open.clear();
        }
        self.session_metas = self.sessions.list_sessions().unwrap_or_default();
        self.status = "会话已删除".to_string();
        cx.notify();
    }

    pub fn send(&mut self, cx: &mut Context<Self>) {
        if self.streaming {
            return;
        }
        // 若上轮有未确认的工具调用，补齐拒绝 tool 消息，防止悬挂 tool_calls 导致 API 400
        self.close_pending_tools_as_rejected();
        let raw = snippet_bytes(&self.input.read(cx).value().to_string());
        if raw.is_empty() {
            return;
        }
        let (route, is_demo) = match self.current_route(cx) {
            Ok(r) => r,
            Err(e) => {
                self.status = format!("模型配置错误: {}", e);
                cx.notify();
                return;
            }
        };
        if let AiSourceKind::Mock(_) = self.source {
            self.source = AiSourceKind::Mock(MockScenario::from_input(&raw).0);
        }
        let window = self.window;
        let input = self.input.clone();
        let _ = window.update(cx, |_, window, cx| {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        });
        self.tool_rounds = 0;
        self.messages.push(ChatMessageItem::user(raw));
        self.messages.push(ChatMessageItem::assistant());
        self.thinking_open.push(false);
        self.follow_bottom = true;
        self.streaming = true;
        self.status = "正在流式接收…".to_string();
        self.cancel.store(false, Ordering::SeqCst);
        self.sync_scroller(cx);
        self.launch_stream(route, is_demo, cx);
    }

    fn close_pending_tools_as_rejected(&mut self) {
        for m in &mut self.messages {
            for tc in &mut m.tool_calls {
                if tc.status == ToolCallStatus::Pending {
                    tc.status = ToolCallStatus::Rejected;
                }
            }
        }
    }

    fn init_ai_param_inputs(&self, prefs: super::theme::UiPrefs, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_sys_input.update(cx, |s, cx| s.set_value(prefs.ai_system_prompt, window, cx));
        self.ai_temp_input.update(cx, |s, cx| s.set_value(prefs.ai_temperature, window, cx));
        self.ai_max_input.update(cx, |s, cx| s.set_value(prefs.ai_max_tokens, window, cx));
    }

    fn set_ai_param_input(&self, which: &str, value: &str, cx: &mut Context<Self>) {
        let entity = match which {
            "temp" => self.ai_temp_input.clone(),
            "max" => self.ai_max_input.clone(),
            _ => self.ai_sys_input.clone(),
        };
        let v = value.to_string();
        let _ = self.window.update(cx, |_, window, app| { entity.update(app, |s, cx| s.set_value(v, window, cx)); });
    }

    fn launch_stream(&mut self, route: AiRoute, is_demo: bool, cx: &mut Context<Self>) {
        let pass_tools = !is_demo || matches!(self.source, AiSourceKind::Mock(MockScenario::Agent));
        let messages = if self.protocol_history.iter().any(|m| m.role == "tool") {
            self.protocol_history.clone()
        } else {
            build_chat_messages(&self.messages)
        };
        let sys_prompt = self.ai_sys_input.read(cx).value().to_string();
        let temp_raw = self.ai_temp_input.read(cx).value().to_string();
        let max_raw = self.ai_max_input.read(cx).value().to_string();
        let req = super::ai_state::build_chat_request_with_prefs(
            &route.model_id, messages, tool_specs(), pass_tools, &sys_prompt, &temp_raw, &max_raw,
        );
        self.status = format!("{} 正在流式接收…", if is_demo { "Mock SSE" } else { "模型" });
        self.streaming = true;
        cx.notify();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        self.event_rx = Some(rx);
        self.done_rx = Some(done_rx);
        let cancel = self.cancel.clone();
        let runtime = self.bridge.runtime_handle();
        let task = runtime.spawn(async move {
            let mut on_event = move |ev: LlmEvent| {
                if !cancel.load(Ordering::SeqCst) {
                    let _ = tx.send(ev);
                }
            };
            let result = stream_completion(&route, &req, &mut on_event)
                .await
                .map(|_| ());
            let _ = done_tx.send(result);
        });
        *self.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(task);

        let app_handle = cx.entity().clone();
        App::spawn(cx, async move |app| {
            let rx = app.update(|cx| app_handle.update(cx, |view, _| view.event_rx.take()));
            let done_rx = app.update(|cx| app_handle.update(cx, |view, _| view.done_rx.take()));
            let Some(mut rx) = rx else { return };
            let mut throttle = StreamThrottle::new(THROTTLE_MS);
            let mut last = Instant::now();
            while let Some(ev) = rx.recv().await {
                throttle.push(ev);
                let elapsed = last.elapsed().as_millis() as u64;
                let batch = throttle.take_if_ready(elapsed, false);
                if !batch.is_empty() {
                    app.update(|cx| {
                        let _ = app_handle.update(cx, |view, cx| view.apply_batch(batch, cx));
                    });
                    last = Instant::now();
                }
            }
            let rest = throttle.take_if_ready(0, true);
            if !rest.is_empty() {
                app.update(|cx| {
                    let _ = app_handle.update(cx, |view, cx| view.apply_batch(rest, cx));
                });
            }
            if let Some(done_rx) = done_rx
                && let Ok(result) = done_rx.await
            {
                app.update(|cx| {
                    let _ = app_handle.update(cx, |view, cx| {
                        let cancelled = view.cancel.load(Ordering::SeqCst);
                        view.finish_stream(result, cancelled, cx)
                    });
                });
            }
        })
        .detach();
    }

    fn apply_batch(&mut self, batch: Vec<LlmEvent>, cx: &mut Context<Self>) {
        let is_demo = matches!(self.source, AiSourceKind::Mock(s) if s != MockScenario::Agent);
        if let Some(last) = self.messages.last_mut() {
            for ev in batch {
                last.apply_event(ev, is_demo);
            }
        }
        if self.follow_bottom {
            self.sync_scroller(cx);
        }
        cx.notify();
    }

    fn finish_stream(&mut self, result: Result<(), String>, cancelled: bool, cx: &mut Context<Self>) {
        self.streaming = false;
        *self.task.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(last) = self.messages.last_mut() {
            last.streaming = false;
            if cancelled {
                last.cancelled = true;
                self.status = "已停止生成".to_string();
            } else if let Err(e) = result {
                last.error = Some(e.clone());
                self.status = format!("请求失败: {}", e);
            } else {
                self.status = "回复完成".to_string();
            }
        }
        // 非演示模式且未达上限时，有工具调用则等待用户确认（绝不自动执行）
        if let Some(last) = self.messages.last()
            && last.has_pending_tools()
        {
            if self.tool_rounds >= MAX_TOOL_ROUNDS {
                for tc in &mut self.messages.last_mut().unwrap().tool_calls {
                    if tc.status == ToolCallStatus::Pending {
                        tc.status = ToolCallStatus::Rejected;
                    }
                }
                self.status = format!("已达本轮工具调用上限（{} 次）", MAX_TOOL_ROUNDS);
            } else {
                self.status = "检测到工具调用请求，请点击「确认执行」或「拒绝执行」".to_string();
            }
        }
        self.persist_current(cx);
        if !self.messages.last().is_some_and(|m| m.has_pending_tools()) {
            self.protocol_history.clear();
        }
        if self.follow_bottom {
            self.sync_scroller(cx);
        }
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(task) = self.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            task.abort();
        }
        self.finish_stream(Ok(()), true, cx);
    }

    /// 用户点击「确认执行」/「拒绝执行」统一入口；未点击前绝不调用。
    pub fn handle_tool_call(
        &mut self,
        msg_index: usize,
        call_index: usize,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(call) = self
            .messages
            .get(msg_index)
            .and_then(|m| m.tool_calls.get(call_index))
            .cloned()
        else { return };
        if call.status != ToolCallStatus::Pending {
            return;
        }
        self.tool_rounds += 1;
        if self.tool_rounds > MAX_TOOL_ROUNDS {
            self.status = format!("已达本轮工具调用上限（{} 次）", MAX_TOOL_ROUNDS);
            cx.notify();
            return;
        }

        let call_id = call.id.clone();
        let name = call.name.clone();
        let name_for_done = name.clone();
        if !confirmed {
            if let Some(tc) = self.messages.get_mut(msg_index).and_then(|m| m.tool_calls.get_mut(call_index)) {
                tc.status = ToolCallStatus::Rejected;
            }
            self.protocol_history.push(ChatMessage::tool(
                &call_id,
                &name,
                serde_json::json!({"rejected": true, "reason": "用户拒绝执行该工具"}),
            ));
            self.status = "已拒绝工具调用".to_string();
            self.persist_current(cx);
            self.continue_after_tool(cx);
            return;
        }
        if !super::ai_tools::is_whitelisted(&name) {
            if let Some(tc) = self.messages.get_mut(msg_index).and_then(|m| m.tool_calls.get_mut(call_index)) {
                tc.status = ToolCallStatus::Failed("不支持的工具，已拒绝".into());
            }
            self.protocol_history.push(ChatMessage::tool(
                &call_id,
                &name,
                serde_json::json!({"error": "不支持的工具，已拒绝"}),
            ));
            self.status = "非白名单工具已拒绝".to_string();
            self.persist_current(cx);
            self.continue_after_tool(cx);
            return;
        }

        let args: serde_json::Value = serde_json::from_str(&call.arguments).unwrap_or_default();
        self.status = format!("正在执行只读工具 {}…", name);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { execute_tool(&core, &name, &args).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let (status, result) = match res {
                        Ok(v) => {
                            let preview = v.to_string().chars().take(200).collect::<String>();
                            (ToolCallStatus::Confirmed { preview }, v)
                        }
                        Err(e) => (
                            ToolCallStatus::Failed(e.clone()),
                            serde_json::json!({"error": e}),
                        ),
                    };
                    if let Some(tc) = this.messages.get_mut(msg_index).and_then(|m| m.tool_calls.get_mut(call_index)) {
                        tc.status = status;
                    }
                    this.protocol_history.push(ChatMessage::tool(&call_id, &name_for_done, result));
                    this.persist_current(cx);
                    this.continue_after_tool(cx);
                });
            },
        );
    }

    fn continue_after_tool(&mut self, cx: &mut Context<Self>) {
        if self.tool_rounds >= MAX_TOOL_ROUNDS {
            self.status = format!("已达本轮工具调用上限（{} 次）", MAX_TOOL_ROUNDS);
            cx.notify();
            return;
        }
        // 把 protocol_history 的 tool 配对与 UI 消息同步，再发起下一轮流式总结
        self.sync_protocol_history();
        let (route, is_demo) = match self.current_route(cx) {
            Ok(r) => r,
            Err(e) => {
                self.status = e;
                cx.notify();
                return;
            }
        };
        self.messages.push(ChatMessageItem::assistant());
        self.thinking_open.push(false);
        self.follow_bottom = true;
        self.sync_scroller(cx);
        self.launch_stream(route, is_demo, cx);
    }

    /// 从 UI 消息状态重建 core 协议历史（含已确认/拒绝/失败的 tool 消息）
    fn sync_protocol_history(&mut self) {
        let mut out = Vec::new();
        for m in &self.messages {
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
                    let calls: Vec<ToolCall> = m
                        .tool_calls
                        .iter()
                        .map(|tc| ToolCall {
                            id: tc.id.clone(),
                            name: tc.name.clone(),
                            arguments: tc.arguments.clone(),
                        })
                        .collect();
                    if !m.text.trim().is_empty() || !calls.is_empty() {
                        let mut msg = ChatMessage::text("assistant", m.text.clone());
                        msg.tool_calls = calls;
                        out.push(msg);
                    }
                }
            }
        }
        // 追加本轮已确认/拒绝产生的 tool 消息（按调用顺序）
        for tm in self.protocol_history.iter().filter(|m| m.role == "tool") {
            out.push(tm.clone());
        }
        self.protocol_history = out;
    }

    fn sync_scroller(&mut self, cx: &mut Context<Self>) {
        let count = self.messages.len();
        self.scroll_state.update(cx, |state, cx| state.reset(count, cx));
        if self.follow_bottom {
            self.scroll_state.update(cx, |state, cx| state.scroll_to_end(cx));
        }
    }

    #[allow(dead_code)]
    pub fn set_input_text(
        &self,
        input: &gpui_kit::Entity<InputState>,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        });
    }

    pub fn set_source(&mut self, source: AiSourceKind, cx: &mut Context<Self>) {
        self.source = source;
        self.status = match &self.source {
            AiSourceKind::Mock(s) => format!("本地 Mock SSE · {}", s.label()),
            AiSourceKind::Configured(_) => "隔离库真实模型（发送时连接配置地址）".to_string(),
            AiSourceKind::Custom => "自定义 OpenAI 兼容端点（密钥仅存内存）".to_string(),
        };
        cx.notify();
    }

    /// 渲染单条消息（供 MessageScroller 虚拟化回调复制使用）
    fn render_message(
        index: usize,
        msg: &ChatMessageItem,
        think_open: bool,
        cx: &mut App,
    ) -> impl IntoElement {
        let is_user = msg.role == MessageRole::User;
        let mut card = v_flex()
            .id(ElementId::Name(format!("ai-msg-{}", index).into()))
            .p_3()
            .rounded_lg()
            .gap_2()
            .when(is_user, |this| this.bg(cx.theme().accent).self_start().max_w(px(900.)))
            .when(!is_user, |this| {
                this.border_1().border_color(cx.theme().border).bg(cx.theme().background)
            });
        if is_user {
            card = card.child(
                Label::new(msg.text.clone())
                    .id(ElementId::Name(format!("ai-user-text-{}", index).into())),
            );
        } else {
            if !msg.thinking.is_empty() {
                card = card.child(
                    v_flex()
                        .id(ElementId::Name(format!("ai-thinking-{}", index).into()))
                        .gap_1()
                        .child(
                            Button::new(ElementId::Name(format!("ai-thinking-toggle-{}", index).into()))
                                .xsmall()
                                .label(if think_open { "收起思考过程" } else { "展开思考过程" })
                                .on_click(move |_, _, app| {
                                    app.dispatch_action(&ToggleThinking { index });
                                }),
                        )
                        .when(think_open, |this| {
                            this.child(
                                Label::new(msg.thinking.clone())
                                    .id(ElementId::Name(format!("ai-thinking-text-{}", index).into()))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        }),
                );
            }
            if !msg.text.is_empty() {
                card = card.child(TextView::markdown(
                    ElementId::Name(format!("ai-md-{}", index).into()),
                    msg.text.clone(),
                ));
            }
            for (ti, tool) in msg.tool_calls.iter().enumerate() {
                let status_text = match &tool.status {
                    ToolCallStatus::Pending => "待确认（未执行）".to_string(),
                    ToolCallStatus::Confirmed { preview } => format!("已执行 · {}", preview),
                    ToolCallStatus::Rejected => "已拒绝执行".to_string(),
                    ToolCallStatus::Failed(e) => format!("执行失败: {}", e),
                };
                let action_bar = if tool.status == ToolCallStatus::Pending {
                    Some(
                        h_flex()
                            .id(ElementId::Name(format!("ai-tool-actions-{}-{}", index, ti).into()))
                            .gap_2()
                            .child(
                                Button::new(ElementId::Name(format!("ai-tool-yes-{}-{}", index, ti).into()))
                                    .primary().xsmall().label("确认执行")
                                    .on_click(move |_, _, app| {
                                        app.dispatch_action(&ConfirmToolCall { msg_index: index, call_index: ti });
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("ai-tool-no-{}-{}", index, ti).into()))
                                    .xsmall().label("拒绝执行")
                                    .on_click(move |_, _, app| {
                                        app.dispatch_action(&RejectToolCall { msg_index: index, call_index: ti });
                                    }),
                            ),
                    )
                } else {
                    None
                };
                card = card.child(
                    v_flex()
                        .id(ElementId::Name(format!("ai-tool-{}-{}", index, ti).into()))
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .gap_1()
                        .child(
                            Label::new(format!("工具调用: {}", tool.name))
                                .id(ElementId::Name(format!("ai-tool-name-{}-{}", index, ti).into()))
                                .text_sm(),
                        )
                        .child(
                            Label::new(status_text)
                            .id(ElementId::Name(format!("ai-tool-hint-{}-{}", index, ti).into()))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            Label::new(tool.arguments.clone())
                                .id(ElementId::Name(format!("ai-tool-args-{}-{}", index, ti).into()))
                                .text_xs(),
                        )
                        .when_some(action_bar, |this, bar| this.child(bar)),
                );
            }
            if let Some((input, output)) = msg.usage {
                card = card.child(
                    Label::new(format!("tokens: {} in / {} out", input, output))
                        .id(ElementId::Name(format!("ai-usage-{}", index).into()))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                );
            }
            if let Some(err) = &msg.error {
                card = card.child(
                    Label::new(format!("错误: {}", err))
                        .id(ElementId::Name(format!("ai-err-{}", index).into()))
                        .text_sm()
                        .text_color(gpui_kit::rgb(0xdd4444)),
                );
            }
            if msg.cancelled {
                card = card.child(
                    Label::new("已停止生成")
                        .id(ElementId::Name(format!("ai-cancelled-{}", index).into()))
                        .text_xs(),
                );
            }
        }
        card
    }
}

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
struct ToggleThinking {
    index: usize,
}

impl Render for AiView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().clone();
        let entity_handle = this.clone();
        let action_handle = this.clone();
        let messages = Rc::new(self.messages.clone());
        let thinking_open = Rc::new(self.thinking_open.clone());
        let status = self.status.clone();
        let streaming = self.streaming;
        let source = self.source.clone();
        let configured_len = self.configured.len();
        let sessions = self.session_metas.clone();
        let show_sessions = self.show_sessions;
        let confirm_delete = self.confirm_delete_session.clone();
        let scroll_state = self.scroll_state.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .p_3()
            .gap_2()
            .child(canvas(
                |_, _, _| {},
                move |_, _, window, _cx| {
                    let confirm_h = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<ConfirmToolCall>(), move |action, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && let Some(a) = action.downcast_ref::<ConfirmToolCall>()
                        {
                            let _ = confirm_h.update(cx, |view, cx| {
                                view.handle_tool_call(a.msg_index, a.call_index, true, cx)
                            });
                        }
                    });
                    let reject_h = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<RejectToolCall>(), move |action, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && let Some(a) = action.downcast_ref::<RejectToolCall>()
                        {
                            let _ = reject_h.update(cx, |view, cx| {
                                view.handle_tool_call(a.msg_index, a.call_index, false, cx)
                            });
                        }
                    });
                    let think_h = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<ToggleThinking>(), move |action, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && let Some(a) = action.downcast_ref::<ToggleThinking>()
                        {
                            let _ = think_h.update(cx, |view, cx| {
                                if let Some(slot) = view.thinking_open.get_mut(a.index) {
                                    *slot = !*slot;
                                }
                                cx.notify();
                            });
                        }
                    });
                },
            ))
            .child(
                h_flex()
                    .id("ai-header")
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(Label::new("AI 助手 · Markdown 流式 + 工具确认闭环").text_lg())
                    .children(MockScenario::ALL.into_iter().enumerate().map(|(i, s)| {
                        let handle = this.clone();
                        let active = source == AiSourceKind::Mock(s);
                        Button::new(ElementId::Name(format!("ai-mock-{}", i).into()))
                            .xsmall()
                            .when(active, |b| b.primary())
                            .label(s.label())
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| view.set_source(AiSourceKind::Mock(s), cx));
                            })
                    }))
                    .child(
                        Button::new("ai-sessions-toggle")
                            .xsmall()
                            .when(show_sessions, |b| b.primary())
                            .label("会话")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_sessions = !view.show_sessions;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("ai-new-chat")
                            .label("新对话")
                            .on_click(cx.listener(|view, _, _, cx| view.new_chat(cx))),
                    ),
            )
            .when(show_sessions, |panel| {
                panel.child(
                    v_flex()
                        .id("ai-sessions-panel")
                        .max_h(px(140.))
                        .overflow_y_scroll()
                        .px_2()
                        .py_1()
                        .gap_1()
                        .bg(cx.theme().background)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(Label::new(format!("历史会话（{} 条）", sessions.len())).text_xs().id("ai-sessions-count"))
                        .children(sessions.into_iter().enumerate().map(|(i, s)| {
                            let handle = entity_handle.clone();
                            let confirm_delete = confirm_delete.clone();
                            let id = s.id.clone();
                            let h_load = handle.clone();
                            let h_del = handle.clone();
                            let sid_clone = s.id.clone();
                            h_flex()
                                .id(ElementId::Name(format!("ai-session-row-{}", i).into()))
                                .gap_2()
                                .child(
                                    Button::new(ElementId::Name(format!("ai-session-load-{}", i).into()))
                                        .xsmall()
                                        .label(s.title.clone())
                                        .on_click(move |_, _, app| {
                                            let id = id.clone();
                                            h_load.update(app, |view, cx| view.load_session(id, cx));
                                        }),
                                )
                                .child(
                                    Button::new(ElementId::Name(format!("ai-session-del-{}", i).into()))
                                        .xsmall().label("删除")
                                        .on_click(move |_, _, app| {
                                            let sid = sid_clone.clone();
                                            let is_confirm = confirm_delete.as_deref() == Some(sid.as_str());
                                            h_del.update(app, |view, cx| {
                                                if is_confirm {
                                                    view.delete_session(sid, cx);
                                                } else {
                                                    view.confirm_delete_session = Some(sid);
                                                    cx.notify();
                                                }
                                            });
                                        })
                                )
                        }))
                )
            })
            .child(
                h_flex()
                    .id("ai-source-bar")
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(Label::new("模型:").text_xs())
                    .children((0..configured_len).map(|idx| {
                        let handle = this.clone();
                        let label = self.configured[idx].label.clone();
                        let active = source == AiSourceKind::Configured(idx);
                        Button::new(ElementId::Name(format!("ai-cfg-model-{}", idx).into()))
                            .xsmall()
                            .when(active, |b| b.primary())
                            .label(label)
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| view.set_source(AiSourceKind::Configured(idx), cx));
                            })
                    }))
                    .child({
                        let handle = this.clone();
                        let active = source == AiSourceKind::Custom;
                        Button::new("ai-custom-model")
                            .xsmall()
                            .when(active, |b| b.primary())
                            .label("自定义端点")
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| view.set_source(AiSourceKind::Custom, cx));
                            })
                    })
                    .child(Button::new("ai-params-toggle").xsmall().label(if self.ai_params_open { "收起参数" } else { "AI 参数" })
                        .on_click(cx.listener(|v, _, _, cx| { v.ai_params_open = !v.ai_params_open; cx.notify(); })))
                    .child(Label::new(status.clone()).text_xs().id("ai-status")),
            )
            .when(source == AiSourceKind::Custom, |this| {
                this.child(
                    v_flex().id("ai-custom-card").gap_2().p_2().rounded(px(6.)).border_1().border_color(super::ui_style::border_c())
                        .child(
                            h_flex().id("ai-custom-bar").gap_3().items_end()
                                .child(v_flex().flex_1().gap_1().child(Label::new("Base URL").text_xs().id("lbl-base-url")).child(Input::new(&self.custom_base_url_input)))
                                .child(v_flex().flex_1().gap_1().child(Label::new("Model ID").text_xs().id("lbl-model-id")).child(Input::new(&self.custom_model_input)))
                                .child(v_flex().flex_1().gap_1().child(Label::new("API Key（密码遮蔽）").text_xs().id("lbl-api-key")).child(Input::new(&self.custom_api_key_input).mask_toggle()))
                                .child(Button::new("ai-use-custom").xsmall().primary().label("使用自定义端点")
                                    .on_click(cx.listener(|v, _, _, cx| { v.set_source(AiSourceKind::Custom, cx); v.status = "已启用自定义端点（API Key 遮蔽显示）".into(); cx.notify(); }))),
                        )
                )
            })
            .when(self.ai_params_open, |panel| {
                panel.child(
                    v_flex().id("ai-params-panel").gap_2().p_2().rounded(px(6.)).border_1().border_color(super::ui_style::border_c())
                        .child(Label::new("AI 对话参数（随消息注入 system，不存 API Key）").text_xs().id("ai-params-caption"))
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Label::new("系统提示词").text_xs().w(px(86.)))
                                .child(Input::new(&self.ai_sys_input).flex_1()),
                        )
                        .child(
                            h_flex().gap_2().items_center().flex_wrap()
                                .child(Label::new("temperature").text_xs().w(px(86.)))
                                .child(Input::new(&self.ai_temp_input).w(px(120.)))
                                .children([("0.2", "0.2"), ("0.7", "0.7"), ("1.0", "1.0")].into_iter().map(|(val, lbl)| {
                                    Button::new(ElementId::Name(format!("ai-temp-preset-{}", val).into())).xsmall().label(lbl)
                                        .on_click(cx.listener(move |v, _, _, cx| v.set_ai_param_input("temp", val, cx)))
                                }))
                                .child(Label::new("max_tokens").text_xs().px_1())
                                .child(Input::new(&self.ai_max_input).w(px(120.)))
                                .children([("2048", "2048"), ("4096", "4096")].into_iter().map(|(val, lbl)| {
                                    Button::new(ElementId::Name(format!("ai-max-preset-{}", val).into())).xsmall().label(lbl)
                                        .on_click(cx.listener(move |v, _, _, cx| v.set_ai_param_input("max", val, cx)))
                                })),
                        )
                )
            })
            .child(
                div()
                    .id("ai-messages")
                    .flex_1()
                    .min_h_0()
                    .child(
                        MessageScroller::new(
                            "ai-message-scroller",
                            scroll_state,
                            move |index, _window, cx| {
                                let msg = messages.get(index);
                                let think = thinking_open.get(index).copied().unwrap_or(false);
                                match msg {
                                    Some(m) => Self::render_message(index, m, think, cx).into_any_element(),
                                    None => div().id(("ai-empty", index)).into_any_element(),
                                }
                            },
                        )
                        .with_jump_button_label("回到最新")
                        .scrollbar(true),
                    ),
            )
            .child(
                h_flex()
                    .id("ai-input-bar")
                    .gap_2()
                    .items_end()
                    .child(div().flex_1().h(px(76.)).child(Textarea::new(&self.input)))
                    .child(
                        if streaming {
                            Button::new("ai-stop").danger().label("停止")
                                .on_click(cx.listener(|view, _, _, cx| view.stop(cx)))
                        } else {
                            Button::new("ai-send").primary().label("发送")
                                .on_click(cx.listener(|view, _, _, cx| view.send(cx)))
                        },
                    ),
            )
            .child(
                Label::new("Enter 发送 · Shift+Enter 换行 · 前缀 /markdown /thinking /tool /agent /error 切换 Mock 场景；工具需确认后执行")
                    .text_xs()
                    .id("ai-input-hint"),
            )
    }
}

impl AiView {
    pub fn show_ai_params_for_demo(&mut self, cx: &mut Context<Self>) {
        self.source = AiSourceKind::Custom;
        self.ai_params_open = true;
        let _ = self.ai_sys_input;
        cx.notify();
    }
}
