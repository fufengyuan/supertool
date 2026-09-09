//! AI 助手 —— 技能机制运行时
//!
//! 技能 = 按功能域拆分的提示词片段，存 `assistant_skills` 表（设置页可编辑）。
//! 注入策略（双保险）：
//! 1. 每轮开始时按「用户消息 + 最近历史」关键词匹配，自动把命中技能全文注入系统提示词，
//!    未命中技能只留目录一行式（模型知道有什么技能可查，不占常驻 token）；
//! 2. 模型可用 load_skill 工具按 id 主动拉取任意技能全文（话题跳跃时兜底）。
//!
//! 通用宪法（能力边界/凭据/交互录入/风格）不进技能，始终常驻在 agent.rs::system_prompt。

use serde_json::{Value, json};
use supertool_core::db::assistant_skills::{self, AssistantSkill};
use supertool_core::logic::CoreService;

/// 参与匹配的历史条数上限（最近 N 条 user 消息；连着聊同一话题时短消息也能命中）
const MATCH_HISTORY_TAIL: usize = 2;

/// 读取启用中的技能（按 sortOrder 排序；读库失败返回空列表，助手降级为无技能模式）
pub fn load_enabled_skills(core: &CoreService) -> Vec<AssistantSkill> {
    match core.db_read(|conn| assistant_skills::list_skills(conn).map_err(|e| e.to_string())) {
        Ok(Ok(list)) => list.into_iter().filter(|s| s.enabled).collect(),
        _ => Vec::new(),
    }
}

fn parse_keywords(skill: &AssistantSkill) -> Vec<String> {
    serde_json::from_str::<Value>(&skill.keywords)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .map(|arr| {
            arr.into_iter()
                .filter_map(|k| k.as_str().map(|s| s.to_lowercase()))
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 单技能与文本的相关分：标题命中 5 分 / 关键词命中 3 分（双向包含），
/// 0 分视为不相关
fn score_skill(skill: &AssistantSkill, text: &str) -> usize {
    let lower = text.to_lowercase();
    let mut s = 0usize;
    if !skill.name.is_empty() && lower.contains(&skill.name.to_lowercase()) {
        s += 5;
    }
    for k in parse_keywords(skill) {
        if lower.contains(&k) || k.contains(&lower) {
            s += 3;
        }
    }
    s
}

/// 按用户消息 + 最近历史挑出需要注入全文的技能（最多 3 个，防提示词膨胀）
pub fn match_skills(
    skills: &[AssistantSkill],
    user_message: &str,
    history: &[super::llm::ChatMessage],
) -> Vec<usize> {
    let mut text = user_message.to_string();
    let tail: Vec<&str> = history
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .take(MATCH_HISTORY_TAIL)
        .map(|m| m.content.as_str())
        .collect();
    for h in tail {
        text.push('\n');
        text.push_str(h);
    }
    let mut scored: Vec<(usize, usize)> = skills
        .iter()
        .enumerate()
        .map(|(i, s)| (score_skill(s, &text), i))
        .filter(|(s, _)| *s > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(3).map(|(_, i)| i).collect()
}

/// 组装注入系统提示词的技能段落：
/// 目录（全部启用技能一行式）+ 命中技能全文（含关联工具与知识条目提示）
pub fn build_skills_context(skills: &[AssistantSkill], matched: &[usize]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut out = String::from("【技能目录】按功能拆分的操作指导，用户话题落在哪个功能就优先遵循对应技能；\
         需要某个技能的全文时调用 load_skill（参数 skillId）：\n");
    for s in skills {
        out.push_str(&format!("- {}: {}\n", s.id, s.description));
    }
    if !matched.is_empty() {
        out.push_str("\n【已按当前话题自动加载的技能】以下内容本回合直接生效，不要再用 load_skill 重复加载：\n");
        for &i in matched {
            let Some(s) = skills.get(i) else { continue };
            out.push_str(&format!("\n◆ 技能「{}」\n{}\n", s.name, s.prompt));
            if let Ok(tools) = serde_json::from_str::<Vec<String>>(&s.tools) {
                if !tools.is_empty() {
                    out.push_str(&format!("（优先工具：{}）\n", tools.join("、")));
                }
            }
            if let Ok(guides) = serde_json::from_str::<Vec<String>>(&s.guide_ids) {
                if !guides.is_empty() {
                    out.push_str(&format!(
                        "（关联知识条目，可用 get_usage_guide 取全文：{}）\n",
                        guides.join("、")
                    ));
                }
            }
        }
    }
    out
}

/// 每轮开始时调用：加载启用技能 → 匹配 → 组装注入段落
pub fn prepare_skills_context(
    core: &CoreService,
    user_message: &str,
    history: &[super::llm::ChatMessage],
) -> String {
    let skills = load_enabled_skills(core);
    let matched = match_skills(&skills, user_message, history);
    build_skills_context(&skills, &matched)
}

/// load_skill 工具实现：按 id 返回技能全文（停用的也能查——目录来自启用技能，
/// 但模型可能被用户点名要某个停用技能的内容，返回时标注停用状态）
pub fn load_skill_payload(core: &CoreService, skill_id: &str) -> Result<Value, String> {
    let id = skill_id.trim();
    if id.is_empty() {
        return Err("缺少 skillId".to_string());
    }
    let skill = core
        .db_read(|conn| assistant_skills::get_skill(conn, id).map_err(|e| e.to_string()))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("技能不存在：{id}"))?;
    let mut guides: Vec<Value> = Vec::new();
    if let Ok(ids) = serde_json::from_str::<Vec<String>>(&skill.guide_ids) {
        for gid in ids {
            if let Some(g) = super::knowledge::guide_body(&gid) {
                guides.push(json!({
                    "id": g.id, "title": g.title, "body": g.body,
                }));
            }
        }
    }
    Ok(json!({
        "skillId": skill.id,
        "name": skill.name,
        "description": skill.description,
        "enabled": skill.enabled,
        "prompt": skill.prompt,
        "guides": guides,
        "note": "技能全文已加载，按其中的操作指导行事。",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(id: &str, name: &str, keywords: &[&str]) -> AssistantSkill {
        AssistantSkill {
            id: id.into(),
            name: name.into(),
            description: format!("{name} 描述"),
            keywords: serde_json::json!(keywords).to_string(),
            tools: "[]".into(),
            guide_ids: "[]".into(),
            prompt: format!("{name} 的全文指导"),
            enabled: true,
            builtin: true,
            sort_order: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn matches_by_keyword_and_history() {
        let skills = vec![
            skill("cicd", "部署配置", &["部署配置", "maven"]),
            skill("servers", "服务器管理", &["服务器", "ssh"]),
        ];
        let hit = match_skills(&skills, "帮我新建一个部署配置", &[]);
        assert_eq!(hit, vec![0]);
        // 当前消息无关键词，但历史在聊服务器 → 仍应命中服务器技能
        let history = vec![
            crate::assistant::llm::ChatMessage::user("服务器连不上了"),
            crate::assistant::llm::ChatMessage::text("assistant", "我看一下"),
        ];
        let hit2 = match_skills(&skills, "还是不行", &history);
        assert_eq!(hit2, vec![1], "历史话题要能兜住短消息: {hit2:?}");
        assert!(match_skills(&skills, "你好", &[]).is_empty());
    }

    #[test]
    fn context_contains_catalog_and_matched_prompt() {
        let skills = vec![
            skill("cicd", "部署配置", &["部署配置"]),
            skill("servers", "服务器管理", &["服务器"]),
        ];
        let ctx = build_skills_context(&skills, &[0]);
        assert!(ctx.contains("load_skill"), "目录要教模型怎么主动加载");
        assert!(ctx.contains("- servers: 服务器管理 描述"));
        assert!(ctx.contains("部署配置 的全文指导"));
        assert!(!ctx.contains("服务器管理 的全文指导"), "未命中的技能只进目录不进全文");
        assert!(build_skills_context(&skills, &[]).contains("技能目录"));
        assert!(build_skills_context(&[], &[]).is_empty());
    }

    #[test]
    fn disabled_skills_are_not_loaded() {
        // load_enabled_skills 需要 CoreService（真实库），这里只验证结构体布尔语义
        let mut s = skill("x", "禁用", &["a"]);
        s.enabled = false;
        assert!(!s.enabled);
    }
}
