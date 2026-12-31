//! W3 CI/CD 纯逻辑：状态筛选/配色、配置分组树、阶段日志解析、事件驱动日志缓冲。

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineRow {
    pub id: String,
    pub config_id: String,
    pub config_name: String,
    pub status: String,
    pub created_at: String,
    pub triggered_by: String,
    pub deploy_branch: String,
    pub environment: String,
    pub current_step: String,
    pub progress: i64,
    pub error_message: String,
    pub log_output: String,
    pub log_file_path: String,
    pub start_time: String,
    pub end_time: String,
    pub artifact_paths: String,
}

impl PipelineRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"),
            config_id: s("configId"),
            config_name: s("configName"),
            status: s("status"),
            created_at: s("createdAt"),
            triggered_by: s("triggeredBy"),
            deploy_branch: s("deployBranch"),
            environment: s("environment"),
            current_step: s("currentStep"),
            progress: v.get("progress").and_then(Value::as_i64).unwrap_or(0),
            error_message: s("errorMessage"),
            log_output: s("logOutput"),
            log_file_path: s("logFilePath"),
            start_time: s("startTime"),
            end_time: s("endTime"),
            artifact_paths: s("artifactPaths"),
        }
    }

    pub fn duration_text(&self) -> String {
        let start = chrono::DateTime::parse_from_rfc3339(&self.start_time).ok();
        let end = chrono::DateTime::parse_from_rfc3339(&self.end_time).ok();
        match (start, end) {
            (Some(s), Some(e)) => {
                let secs = (e - s).num_seconds().max(0);
                if secs >= 60 { format!("{}m{}s", secs / 60, secs % 60) } else { format!("{}s", secs) }
            }
            _ => String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    Success,
    Failed,
    Running,
    Cancelled,
    RolledBack,
}

pub fn status_label(status: &str) -> &'static str {
    match status {
        "success" => "成功", "failed" => "失败", "running" => "运行中",
        "cancelled" => "已取消", "rolled_back" => "已回滚", "pending" => "排队中",
        _ => "未知",
    }
}

pub fn status_color(status: &str) -> u32 {
    match status {
        "success" => 0x10b981, "failed" => 0xf87171, "running" => 0x5fc8f5,
        "cancelled" => 0x94a3b8, "rolled_back" => 0xf59e0b, _ => 0x8b99ad,
    }
}

pub fn status_icon(status: &str) -> &'static str {
    match status {
        "success" => "✓", "failed" => "✗", "running" => "◌",
        "cancelled" => "■", "rolled_back" => "↶", _ => "◷",
    }
}

pub fn filter_pipelines(rows: &[PipelineRow], filter: StatusFilter, query: &str) -> Vec<PipelineRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|p| match filter {
            StatusFilter::All => true,
            StatusFilter::Success => p.status == "success",
            StatusFilter::Failed => p.status == "failed",
            StatusFilter::Running => p.status == "running",
            StatusFilter::Cancelled => p.status == "cancelled",
            StatusFilter::RolledBack => p.status == "rolled_back",
        })
        .filter(|p| q.is_empty()
            || p.config_name.to_lowercase().contains(&q)
            || p.id.to_lowercase().contains(&q)
            || p.deploy_branch.to_lowercase().contains(&q)
            || p.triggered_by.to_lowercase().contains(&q))
        .cloned()
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigItem {
    pub id: String,
    pub name: String,
    pub group_name: String,
    pub branch: String,
    pub server_count: usize,
    pub requires_approval: bool,
    pub last_deployed_at: String,
    pub build_tool: String,
    pub deploy_path: String,
    pub restart_script: String,
    pub environments: Vec<String>,
}

impl ConfigItem {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let servers_count = v.get("servers").and_then(Value::as_str)
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|arr| arr.as_array().map(|a| a.len())).unwrap_or(0);
        let envs: Vec<String> = v.get("environments").and_then(Value::as_str)
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .map(|arr| arr.as_array().map(|a| a.iter().filter_map(|e| e.get("name").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default())
            .unwrap_or_default();
        Self {
            id: s("id"),
            name: s("name"),
            group_name: if s("groupName").is_empty() { "未分组".into() } else { s("groupName") },
            branch: if s("deployBranch").is_empty() { "main".into() } else { s("deployBranch") },
            server_count: servers_count,
            requires_approval: v.get("requiresApproval").and_then(Value::as_bool).unwrap_or(false)
                || v.get("requiresApproval").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
            last_deployed_at: s("lastDeployedAt"),
            build_tool: s("buildTool"),
            deploy_path: s("deployPath"),
            restart_script: s("restartScript"),
            environments: envs,
        }
    }

    pub fn display_name(&self) -> &str {
        if self.name.is_empty() { "未命名配置" } else { &self.name }
    }
}

/// 按 groupName 分层（'/' 表示层级），祖先组节点与配置叶节点交替返回：
/// 例如 "生产/后端" 会产出 ("生产", depth0, count) 与 ("生产/后端", depth1, count+items)。
pub fn group_configs(items: &[ConfigItem], query: &str) -> Vec<(String, usize, usize, Vec<ConfigItem>)> {
    let q = query.trim().to_lowercase();
    let mut leaves: std::collections::BTreeMap<String, Vec<ConfigItem>> = std::collections::BTreeMap::new();
    for c in items {
        if !q.is_empty() && !c.display_name().to_lowercase().contains(&q) && !c.group_name.to_lowercase().contains(&q) {
            continue;
        }
        leaves.entry(c.group_name.clone()).or_default().push(c.clone());
    }
    let mut ancestors: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for key in leaves.keys() {
        let parts: Vec<&str> = key.split('/').collect();
        for n in 1..parts.len() {
            let prefix = parts[..n].join("/");
            *ancestors.entry(prefix).or_insert(0) += leaves.get(key).map(|v| v.len()).unwrap_or(0);
        }
    }
    let mut out: Vec<(String, usize, usize, Vec<ConfigItem>)> = Vec::new();
    let mut keys: Vec<String> = ancestors.keys().cloned().collect();
    keys.extend(leaves.keys().cloned());
    keys.sort();
    keys.dedup();
    for key in keys {
        let depth = key.matches('/').count();
        let anc = ancestors.get(&key).copied().unwrap_or(0);
        if let Some(list) = leaves.get(&key) {
            out.push((key, depth, list.len() + anc, list.clone()));
        } else {
            out.push((key, depth, anc, Vec::new()));
        }
    }
    out
}

#[cfg(test)]
mod group_tree_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn slash_group_names_expand_into_ancestor_nodes() {
        let items = vec![
            ConfigItem::from_value(&json!({"id":"1","name":"后端生产","groupName":"生产/后端"})),
            ConfigItem::from_value(&json!({"id":"2","name":"前端生产","groupName":"生产/前端"})),
        ];
        let rows = group_configs(&items, "");
        let keys: Vec<&str> = rows.iter().map(|(k, d, _, _)| if *d == 0 { k.as_str() } else { "" }).collect();
        assert!(rows.iter().any(|(k, d, c, list)| k == "生产" && *d == 0 && *c == 2 && list.is_empty()));
        assert!(rows.iter().any(|(k, d, _, list)| k == "生产/后端" && *d == 1 && list.len() == 1));
        assert_eq!(keys.iter().filter(|s| !s.is_empty()).count(), 1);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub time: String,
    pub stage: String,
    pub message: String,
    pub error: bool,
}

pub fn stage_color(stage: &str) -> u32 {
    match stage {
        "git" => 0x10b981, "maven" | "rollback" => 0xf59e0b,
        "ssh" | "deploy" | "info" | "" => 0x5fc8f5, "restart" => 0xa855f7,
        "error" => 0xf87171, "collect" => 0xfb923c, "queue" => 0xfbbf24,
        "health" => 0x2dd4bf, _ => 0x8b99ad,
    }
}

pub fn is_error_log_line(message: &str) -> bool {
    ["npm error", "npm ERR!", "yarn error", "pnpm error", "Missing script",
     "ENOENT", "Module not found", "Build failed", "构建失败"]
        .iter().any(|p| message.contains(p))
}

pub fn parse_log_line(v: &Value) -> Option<LogLine> {
    let message = v.get("message").and_then(Value::as_str)?.to_string();
    let stage = v.get("stage").and_then(Value::as_str).unwrap_or("info").to_string();
    let time = v.get("time").and_then(Value::as_str).unwrap_or("").to_string();
    let error = stage == "error" || is_error_log_line(&message);
    Some(LogLine { time, stage, message, error })
}

/// 事件驱动日志环形缓冲上限（对齐原版 MAX_REALTIME_LOGS = 500）。
pub fn push_log_line(buf: &mut Vec<LogLine>, line: LogLine, max: usize) {
    if buf.len() >= max { buf.remove(0); }
    buf.push(line);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepLog {
    pub stage: String,
    pub status: String,
    pub message: String,
    pub timestamp: String,
}

pub fn parse_step_logs(v: &Value) -> Vec<StepLog> {
    v.as_array().map(|arr| arr.iter().map(|s| StepLog {
        stage: s.get("stage").and_then(Value::as_str).unwrap_or("").into(),
        status: s.get("status").and_then(Value::as_str).unwrap_or("").into(),
        message: s.get("message").and_then(Value::as_str).unwrap_or("").into(),
        timestamp: s.get("timestamp").and_then(Value::as_str).unwrap_or("").into(),
    }).collect()).unwrap_or_default()
}

/// 把 core 的 deploy-progress 事件 payload 合并到状态（无轮询）。
pub fn apply_progress_event(
    state: &mut PipelineState,
    fields: &Value,
    max_lines: usize,
) {
    if let Some(lines) = fields.get("lines").and_then(Value::as_array) {
        for l in lines {
            if let Some(line) = parse_log_line(l) {
                push_log_line(&mut state.logs, line, max_lines);
            }
        }
    }
    if let Some(pct) = fields.get("progress").and_then(Value::as_i64) {
        state.progress = pct;
    }
    if let Some(step) = fields.get("message").and_then(Value::as_str) {
        if !step.is_empty() { state.current_step = step.to_string(); }
    }
    if let Some(stage) = fields.get("stage").and_then(Value::as_str) {
        state.stage = stage.to_string();
    }
    if let Some(status) = fields.get("status").and_then(Value::as_str) {
        if status == "waiting" { state.queued = true; }
        if status == "success" || status == "failed" || status == "cancelled" {
            state.running = false;
            state.queued = false;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PipelineState {
    pub running: bool,
    pub queued: bool,
    pub progress: i64,
    pub stage: String,
    pub current_step: String,
    pub deploy_log_id: String,
    pub logs: Vec<LogLine>,
}

impl PipelineState {
    pub fn push_line(&mut self, line: LogLine, max: usize) {
        push_log_line(&mut self.logs, line, max);
    }
}

#[cfg(test)]
mod w3_cicd_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_filter_and_colors() {
        let rows = vec![
            PipelineRow::from_value(&json!({"id":"1","configName":"Api","status":"success","deployBranch":"main"})),
            PipelineRow::from_value(&json!({"id":"2","configName":"Web","status":"failed","deployBranch":"release-dev"})),
            PipelineRow::from_value(&json!({"id":"3","configName":"Api","status":"running"})),
        ];
        assert_eq!(filter_pipelines(&rows, StatusFilter::All, "").len(), 3);
        assert_eq!(filter_pipelines(&rows, StatusFilter::Success, "").len(), 1);
        assert_eq!(filter_pipelines(&rows, StatusFilter::Failed, "WEB").len(), 1);
        assert_eq!(filter_pipelines(&rows, StatusFilter::Running, "").len(), 1);
        assert_eq!(status_label("rolled_back"), "已回滚");
        assert_eq!(status_color("success"), 0x10b981);
        assert_eq!(status_icon("failed"), "✗");
    }

    #[test]
    fn config_grouping_tree_and_multienv() {
        let items = vec![
            ConfigItem::from_value(&json!({"id":"1","name":"mall-server","groupName":"商城/后端","deployBranch":"release-dev","servers":"[{\"serverId\":\"s1\"}]","environments":"[{\"name\":\"prod\"},{\"name\":\"test\"}]"})),
            ConfigItem::from_value(&json!({"id":"2","name":"mall-h5","groupName":"商城/前端","servers":"[]"})),
            ConfigItem::from_value(&json!({"id":"3","name":"ops","servers":"[]"})),
        ];
        assert_eq!(items[0].server_count, 1);
        assert_eq!(items[0].environments, vec!["prod", "test"]);
        assert_eq!(items[2].group_name, "未分组");
        let groups = group_configs(&items, "");
        assert_eq!(groups.len(), 4, " ancestor 商城 + 商城/后端 + 商城/前端 + 未分组");
        assert_eq!(groups[0].0, "商城");
        assert_eq!(groups[1].1, 1, "商城/后端 深度 1");
        assert_eq!(group_configs(&items, "mall").len(), 3);
    }

    #[test]
    fn log_line_parsing_and_event_driven_state() {
        let mut st = PipelineState::default();
        st.running = true;
        apply_progress_event(&mut st, &json!({
            "stage":"git","progress":35,"message":"同步代码","status":"building",
            "lines":[{"time":"12:00:00","stage":"git","message":"fetch ok"},
                     {"time":"12:00:01","stage":"error","message":"npm ERR! ENOENT"}]
        }), 500);
        assert_eq!(st.progress, 35);
        assert_eq!(st.current_step, "同步代码");
        assert_eq!(st.logs.len(), 2);
        assert!(!st.logs[0].error && st.logs[1].error);
        apply_progress_event(&mut st, &json!({"status":"success","progress":100}), 500);
        assert!(!st.running);
        assert_eq!(stage_color("error"), 0xf87171);
    }

    #[test]
    fn step_logs_and_duration() {
        let steps = parse_step_logs(&json!([
            {"stage":"git","status":"success","message":"ok","timestamp":"2026-12-20T00:00:00Z"}
        ]));
        assert_eq!(steps[0].stage, "git");
        let p = PipelineRow::from_value(&json!({
            "startTime":"2026-12-20T00:00:00Z","endTime":"2026-12-20T00:01:25Z"
        }));
        assert_eq!(p.duration_text(), "1m25s");
    }
}
