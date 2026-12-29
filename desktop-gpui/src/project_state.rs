//! W3 项目列表/详情纯逻辑：原版 ProjectList/ProjectDetail/ProjectForm 字段、筛选、统计与校验。

use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub color: String,
    pub category: String,
    pub archived: bool,
    pub repo_path: String,
    pub repo_path2: String,
    pub branch: String,
    pub branch2: String,
    pub git_url1: String,
    pub git_url2: String,
    pub created_at: String,
    pub updated_at: String,
}

impl ProjectRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"),
            name: s("name"),
            description: s("description"),
            color: if s("color").is_empty() { "#6366f1".into() } else { s("color") },
            category: s("category"),
            archived: v.get("archived").and_then(Value::as_bool).unwrap_or(false)
                || v.get("archived").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
            repo_path: s("repoPath"),
            repo_path2: s("repoPath2"),
            branch: s("branch"),
            branch2: s("branch2"),
            git_url1: s("gitUrl1"),
            git_url2: s("gitUrl2"),
            created_at: s("createdAt"),
            updated_at: s("updatedAt"),
        }
    }

    /// 组装 core `add_project` / `update_project` 严格反序列化的完整 Project JSON。
    pub fn to_core_params(&self) -> Value {
        let opt = |s: &str| if s.trim().is_empty() { Value::Null } else { json!(s.trim()) };
        json!({
            "id": self.id,
            "name": self.name.trim(),
            "description": self.description.trim(),
            "color": self.color,
            "category": opt(&self.category),
            "archived": self.archived,
            "repoPath": opt(&self.repo_path),
            "repoPath2": opt(&self.repo_path2),
            "branch": opt(&self.branch),
            "branch2": opt(&self.branch2),
            "gitUrl1": opt(&self.git_url1),
            "gitUrl2": opt(&self.git_url2),
            "createdAt": self.created_at,
            "updatedAt": self.updated_at,
        })
    }

    pub fn has_git_repos(&self) -> bool {
        !self.repo_path.is_empty() || !self.repo_path2.is_empty()
            || !self.git_url1.is_empty() || !self.git_url2.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArchiveFilter {
    #[default]
    Active,
    Archived,
    All,
}

pub const CATEGORIES: [(&str, &str); 6] = [
    ("all", "全部"), ("frontend", "前端"), ("backend", "后端"),
    ("infrastructure", "基础设施"), ("other", "其他"), ("", "未分类"),
];

pub fn category_label(cat: &str) -> &'static str {
    match cat {
        "frontend" => "前端", "backend" => "后端", "infrastructure" => "基础设施",
        "other" => "其他", _ => "未分类",
    }
}

/// 与 `ProjectList.vue::filteredProjects` 口径一致：归档 → 分类 → 搜索（name/description/repoPath/gitUrl1/gitUrl2）。
pub fn filter_projects(rows: &[ProjectRow], query: &str, archive: ArchiveFilter, category: Option<&str>) -> Vec<ProjectRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|p| match archive {
            ArchiveFilter::Active => !p.archived,
            ArchiveFilter::Archived => p.archived,
            ArchiveFilter::All => true,
        })
        .filter(|p| match category {
            None | Some("all") => true,
            Some("") => p.category.is_empty(),
            Some(c) => p.category == c,
        })
        .filter(|p| q.is_empty()
            || p.name.to_lowercase().contains(&q)
            || p.description.to_lowercase().contains(&q)
            || p.repo_path.to_lowercase().contains(&q)
            || p.git_url1.to_lowercase().contains(&q)
            || p.git_url2.to_lowercase().contains(&q))
        .cloned()
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectStats {
    pub total: i64,
    pub completed: i64,
    pub progress: f64,
}

impl ProjectStats {
    pub fn from_value(v: &Value) -> Self {
        let total = v.get("total").and_then(Value::as_i64).unwrap_or(0);
        let completed = v.get("completed").and_then(Value::as_i64).unwrap_or(0);
        let progress = v.get("progress").and_then(Value::as_f64).unwrap_or_else(|| {
            if total > 0 { completed as f64 * 100.0 / total as f64 } else { 0.0 }
        });
        Self { total, completed, progress }
    }
    pub fn open(&self) -> i64 { (self.total - self.completed).max(0) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectTodo {
    pub id: String,
    pub text: String,
    pub completed: bool,
    pub priority: String,
    pub due_date: String,
    pub completed_at: String,
}

pub fn parse_project_todos(v: &Value) -> Vec<ProjectTodo> {
    v.as_array().map(|arr| arr.iter().map(|t| ProjectTodo {
        id: t.get("id").and_then(Value::as_str).unwrap_or("").into(),
        text: t.get("text").and_then(Value::as_str).unwrap_or("").into(),
        completed: t.get("completed").and_then(Value::as_bool).unwrap_or(false)
            || t.get("completed").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
        priority: t.get("priority").and_then(Value::as_str).unwrap_or("medium").into(),
        due_date: t.get("dueDate").and_then(Value::as_str).unwrap_or("").into(),
        completed_at: t.get("completedAt").and_then(Value::as_str).unwrap_or("").into(),
    }).collect()).unwrap_or_default()
}

pub fn split_project_todos(todos: &[ProjectTodo]) -> (Vec<ProjectTodo>, Vec<ProjectTodo>) {
    let active: Vec<_> = todos.iter().filter(|t| !t.completed).cloned().collect();
    let mut completed: Vec<_> = todos.iter().filter(|t| t.completed).cloned().collect();
    completed.sort_by(|a, b| b.completed_at.cmp(&a.completed_at));
    (active, completed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRow {
    pub hash: String,
    pub author: String,
    pub message: String,
    pub date: String,
    pub repo: String,
    pub repo_key: String,
}

pub fn parse_git_commits(v: &Value, repo_label: &str, repo_key: &str) -> Vec<CommitRow> {
    let arr = v.get("commits").and_then(Value::as_array).or_else(|| v.as_array());
    arr.map(|arr| arr.iter().map(|c| CommitRow {
        hash: c.get("hash").and_then(Value::as_str).unwrap_or("").into(),
        author: c.get("authorName").or_else(|| c.get("author")).and_then(Value::as_str).unwrap_or("").into(),
        message: c.get("message").and_then(Value::as_str).unwrap_or("").into(),
        date: c.get("date").and_then(Value::as_str).unwrap_or("").into(),
        repo: repo_label.into(),
        repo_key: repo_key.into(),
    }).collect()).unwrap_or_default()
}

pub fn short_hash(hash: &str) -> String {
    hash.chars().take(8).collect()
}

pub fn format_short_date(d: &str) -> String {
    if d.len() >= 10 { d[5..10].replace('-', "/") } else { d.to_string() }
}

pub fn validate_project_form(name: &str, color: &str) -> Result<(), String> {
    if name.trim().is_empty() { return Err("项目名称不能为空".into()); }
    if !color.starts_with('#') || color.len() != 7 || !color[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("项目颜色须为 #RRGGBB 格式".into());
    }
    Ok(())
}

pub const PRESET_COLORS: [&str; 8] = [
    "#6366f1", "#0ea5e9", "#10b981", "#f59e0b", "#ef4444", "#a855f7", "#ec4899", "#64748b",
];

#[cfg(test)]
mod w3_project_tests {
    use super::*;

    fn sample() -> Vec<ProjectRow> {
        let mut a = ProjectRow::from_value(&json!({
            "id":"p1","name":"Mall Server","description":"后端 API","color":"#6366f1",
            "category":"backend","archived":false,"repoPath":"/tmp/mall","gitUrl1":"https://example.test/mall.git",
            "createdAt":"2026-12-01","updatedAt":"2026-12-20"
        }));
        a.git_url2 = "https://example.test/front.git".into();
        let b = ProjectRow::from_value(&json!({"id":"p2","name":"Old Ops","category":"infrastructure","archived":true}));
        vec![a, b]
    }

    #[test]
    fn filter_matches_original_archive_category_and_search() {
        let rows = sample();
        assert_eq!(filter_projects(&rows, "", ArchiveFilter::Active, None).len(), 1);
        assert_eq!(filter_projects(&rows, "", ArchiveFilter::Archived, None).len(), 1);
        assert_eq!(filter_projects(&rows, "", ArchiveFilter::All, None).len(), 2);
        assert_eq!(filter_projects(&rows, "", ArchiveFilter::All, Some("backend")).len(), 1);
        assert_eq!(filter_projects(&rows, "", ArchiveFilter::All, Some("")).len(), 0);
        assert_eq!(filter_projects(&rows, "example.test/front", ArchiveFilter::All, None).len(), 1);
        assert_eq!(filter_projects(&rows, "SERVER", ArchiveFilter::All, None).len(), 1);
        assert!(filter_projects(&rows, "no-match", ArchiveFilter::All, None).is_empty());
    }

    #[test]
    fn core_params_roundtrip_and_form_validation() {
        let p = &sample()[0];
        let params = p.to_core_params();
        assert_eq!(params["name"], "Mall Server");
        assert_eq!(ProjectRow::from_value(&params), *p);
        assert_eq!(category_label("frontend"), "前端");
        assert!(validate_project_form("Demo", "#0ea5e9").is_ok());
        assert!(validate_project_form("  ", "#0ea5e9").is_err());
        assert!(validate_project_form("Demo", "red").is_err());
    }

    #[test]
    fn stats_and_todo_split_and_commit_parse() {
        let st = ProjectStats::from_value(&json!({"total":4,"completed":1}));
        assert_eq!(st.progress, 25.0);
        assert_eq!(st.open(), 3);
        let todos = parse_project_todos(&json!([
            {"id":"1","text":"a","completed":false,"priority":"high"},
            {"id":"2","text":"b","completed":true,"priority":"low","completedAt":"2026-12-20"}
        ]));
        let (active, completed) = split_project_todos(&todos);
        assert_eq!(active.len(), 1);
        assert_eq!(completed.len(), 1);
        let commits = parse_git_commits(&json!({"commits":[{"hash":"abcdef123456","authorName":"Dev","message":"fix","date":"2026-12-20"}]}), "本地仓库 1", "repo1");
        assert_eq!(short_hash(&commits[0].hash), "abcdef12");
        assert_eq!(commits[0].author, "Dev");
        assert_eq!(format_short_date(&commits[0].date), "12/20");
    }
}
