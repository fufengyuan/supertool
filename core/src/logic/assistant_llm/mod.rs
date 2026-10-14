//! LLM 调用引擎 —— 从 `tauri/src/assistant/` 整体下沉，供三端共用。
//!
//! ## 为什么下沉
//!
//! `llm.rs` / `safety.rs` / `pi_sse.rs` 三个文件**零 Tauri 类型依赖**
//! （我一开始误以为 `llm.rs` 有 16 处耦合，那是把 `emit` 当**子串**
//! 匹配的假计数 —— 实际命中的是 `usage_emitted` 这类变量名与注释），
//! 所以它们本就该在 core。
//!
//! 而 Web 的「设置 → AI 模型」需要其中的**连通性测试**与
//! **拉取模型列表**（`test_ai_model` / `test_ai_model_raw` /
//! `fetch_ai_models`），**新用户首次引导向导**（`FirstRunWizard.vue`）
//! 也调用 `test_ai_model_raw` 来验证填好的连接 ——
//! 这三条命令因此在浏览器里全部不可用。
//!
//! ## 为什么保持同样的相对模块结构
//!
//! `llm.rs` 里有 `super::safety::redact_secrets` 与 `super::pi_sse::…`；
//! 把三个文件一起放进同一个目录，**相对路径原样成立**，
//! 于是 core 侧与 Tauri 侧的 48 处 `super::llm::X` 调用都不用改
//! （Tauri 侧只把 `pub mod` 换成从 core 的重导出）。
//! 这样搬迁的行为风险集中在"编译是否通过 + 既有测试是否仍绿"，
//! 而不是散布在几十处手工改写里。

pub mod llm;
pub mod pi_sse;
pub mod safety;
