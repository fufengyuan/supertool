//! AI 模型的连通性测试与模型列表拉取 —— 三端共用的汇聚点。
//!
//! ## 为什么下沉
//!
//! 实现原先只在 `tauri/src/assistant/commands.rs`。它们**零 Tauri 依赖**
//! （只用到已下沉的 `assistant_llm::llm` 与 core 的 `ai_provider`），
//! 但 Web 端未注册，导致：
//!
//! - **新用户首次引导向导**（`FirstRunWizard.vue` → `test_ai_model_raw`）
//!   在浏览器里无法验证填好的连接 —— 这是用户配置 AI 的第一步；
//! - 「设置 → AI 模型」的连通性测试与「拉取模型列表」同样不可用。
//!
//! 2026-10-15 用「按视图文件聚合缺口」的方式发现（逐命令测试没覆盖到，
//! 因为调用方是 `api().foo()` 函数式风格，而盘点脚本原先不认这种写法）。
//!
//! ★ 保持与桌面端**完全相同**的校验与文案，不要在这里"顺手改进" ——
//!   否则两端行为漂移，而这类差异只会在用户按下"测试"时暴露。

use serde_json::{json, Value};

use crate::logic::ai_provider::{AiProtocol, AiRoute, DEFAULT_CONTEXT_WINDOW};
use crate::logic::assistant_llm::llm;
use crate::logic::CoreService;

/// 用已保存的提供商+模型做一次最小连通性测试。
pub async fn test_ai_model(core: &CoreService, provider_id: &str, model_id: &str) -> Result<Value, String> {
    let route = core.ai_route_for(provider_id, model_id)?;
    let request = llm::ChatRequest {
        model: route.model_id.clone(),
        messages: vec![llm::ChatMessage::user("只回复两个字：可用")],
        tools: Vec::new(),
        // 探测用，不需要长输出
        max_output_tokens: 32.min(route.context_window.saturating_sub(1).max(1)),
        temperature: Some(0.0),
    };
    let started = std::time::Instant::now();
    let mut collector = String::new();
    let outcome = llm::stream_completion(&route, &request, &mut |event| {
        if let llm::LlmEvent::TextDelta(delta) = event {
            collector.push_str(&delta);
        }
    })
    .await;

    match outcome {
        Ok(turn) => Ok(json!({
            "ok": true,
            "latencyMs": started.elapsed().as_millis() as u64,
            "reply": llm::clip(&turn.text, 200),
            "protocol": route.protocol.as_str(),
            "providerName": route.provider_name,
            "modelId": route.model_id,
            "contextWindow": route.context_window,
            "maxOutputTokens": route.max_output_tokens,
        })),
        Err(e) => Ok(json!({
            "ok": false,
            "error": e,
            "contextWindow": route.context_window,
        })),
    }
}

/// 原始连通性测试：不落库，直接用传入的 baseUrl/apiKey/protocol/modelId
/// 现场发一条最小请求。用于**首次引导**在保存前先验证连接。
/// ⚠️ `api_key` 只用于本次请求，**不进日志**。
pub async fn test_ai_model_raw(
    base_url: String,
    api_key: String,
    protocol: String,
    model_id: String,
) -> Result<Value, String> {
    let protocol = if protocol.trim().eq_ignore_ascii_case("anthropic") {
        AiProtocol::Anthropic
    } else {
        AiProtocol::OpenAi
    };
    let base = base_url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err("缺少接口地址".to_string());
    }
    if model_id.trim().is_empty() {
        return Err("缺少模型 ID".to_string());
    }
    let route = AiRoute {
        provider_name: "临时测试".to_string(),
        protocol,
        base_url: base,
        api_key: api_key.trim().to_string(),
        model_id: model_id.trim().to_string(),
        context_window: DEFAULT_CONTEXT_WINDOW,
        max_output_tokens: 32,
        // 与桌面端一致：探测请求不走视觉输入
        vision: false,
    };
    let request = llm::ChatRequest {
        model: route.model_id.clone(),
        messages: vec![llm::ChatMessage::user("只回复两个字：可用")],
        tools: Vec::new(),
        max_output_tokens: 32,
        temperature: Some(0.0),
    };
    let started = std::time::Instant::now();
    let outcome = llm::stream_completion(&route, &request, &mut |_| {}).await;
    match outcome {
        Ok(turn) => Ok(json!({
            "ok": true,
            "latencyMs": started.elapsed().as_millis() as u64,
            "reply": llm::clip(&turn.text, 200),
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

/// 拉取网关的模型 ID 列表。传 `provider_id` 时用库中已存的凭据补全。
pub async fn fetch_ai_models(
    core: &CoreService,
    provider_id: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    protocol: Option<String>,
) -> Result<Value, String> {
    let pid = provider_id.filter(|p| !p.trim().is_empty());
    let mut base = base_url
        .as_deref()
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let mut key = api_key.unwrap_or_default().trim().to_string();
    let mut is_anthropic = protocol.as_deref() == Some("anthropic");

    if let Some(pid) = &pid {
        let providers = core.ai_providers_decrypted().map_err(|e| e.to_string())?;
        let p = providers
            .iter()
            .find(|p| p.id == *pid)
            .ok_or_else(|| "提供商不存在".to_string())?;
        if base.is_empty() {
            base = p.base_url.trim_end_matches('/').to_string();
        }
        if key.is_empty() {
            key = p.api_key.clone();
        }
        is_anthropic = p.protocol == AiProtocol::Anthropic;
    }

    if base.is_empty() {
        return Err("缺少接口地址".to_string());
    }
    if key.is_empty() {
        return Err("缺少 apiKey（拉取模型需要真实密钥，新增时可先填上）".to_string());
    }

    let url = format!("{base}/models");
    let mut rb = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))?
        .get(&url);
    if is_anthropic {
        rb = rb
            .header("x-api-key", &key)
            .header("anthropic-version", "2023-06-01");
    } else {
        rb = rb.bearer_auth(&key);
    }

    let resp = rb
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败: {e}"))?;
    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Ok(json!({
            "ok": false,
            "error": format!("拉取模型失败（HTTP {}）：{}", status.as_u16(), llm::clip(&body_text, 200)),
        }));
    }
    let parsed: Value =
        serde_json::from_str(&body_text).map_err(|e| format!("返回不是合法 JSON: {e}"))?;
    let ids: Vec<String> = parsed["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["id"].as_str().map(|s| s.to_string()))
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return Ok(json!({
            "ok": false,
            "error": "网关返回了空模型列表，该端点可能不支持 /models",
        }));
    }
    Ok(json!({ "ok": true, "models": ids }))
}
