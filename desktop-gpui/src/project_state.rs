//! 项目列表/详情/表单纯逻辑：对齐原版 `ProjectList.vue` / `ProjectDetail.vue` /
//! `ProjectForm.vue` / `ProjectItem.vue` / `ProjectGitPanel.vue` / `ProjectTodoList.vue`
//! 的字段、筛选、下拉选项、日期/进度/优先级展示与表单校验。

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
    pub git_repo_id: String,
    pub git_repo_id2: String,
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
            git_repo_id: s("gitRepoId"),
            git_repo_id2: s("gitRepoId2"),
            created_at: s("createdAt"),
            updated_at: s("updatedAt"),
        }
    }

    /// 组装 core `add_project` / `update_project` 严格反序列化的完整 Project JSON。
    /// 注意必须携带 gitRepoId / gitRepoId2（原版 types.ts 修复记录：缺字段会在编辑保存时覆盖清空）。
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
            "gitRepoId": opt(&self.git_repo_id),
            "gitRepoId2": opt(&self.git_repo_id2),
            "createdAt": self.created_at,
            "updatedAt": self.updated_at,
        })
    }

    pub fn has_git_repos(&self) -> bool {
        !self.repo_path.is_empty() || !self.repo_path2.is_empty()
            || !self.git_url1.is_empty() || !self.git_url2.is_empty()
    }

    pub fn local_repo_count(&self) -> usize {
        usize::from(!self.repo_path.is_empty()) + usize::from(!self.repo_path2.is_empty())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArchiveFilter {
    #[default]
    Active,
    Archived,
    All,
}

pub const ARCHIVE_FILTERS: [ArchiveFilter; 3] = [ArchiveFilter::Active, ArchiveFilter::Archived, ArchiveFilter::All];
pub const ARCHIVE_LABELS: [&str; 3] = ["未归档", "已归档", "全部"];

pub fn archive_label(f: ArchiveFilter) -> &'static str {
    match f {
        ArchiveFilter::Active => "未归档",
        ArchiveFilter::Archived => "已归档",
        ArchiveFilter::All => "全部",
    }
}

pub fn archive_index(f: ArchiveFilter) -> usize {
    match f {
        ArchiveFilter::Active => 0,
        ArchiveFilter::Archived => 1,
        ArchiveFilter::All => 2,
    }
}

pub fn archive_from_index(i: usize) -> ArchiveFilter {
    match i {
        1 => ArchiveFilter::Archived,
        2 => ArchiveFilter::All,
        _ => ArchiveFilter::Active,
    }
}

pub const CATEGORY_FILTER_LABELS: [&str; 6] = ["全部分类", "前端", "后端", "基础设施", "其他", "未分类"];

pub fn category_filter_value(index: usize) -> Option<&'static str> {
    match index {
        0 => Some("all"),
        1 => Some("frontend"),
        2 => Some("backend"),
        3 => Some("infrastructure"),
        4 => Some("other"),
        5 => Some(""),
        _ => Some("all"),
    }
}

pub fn category_filter_index(filter: Option<&str>) -> usize {
    match filter {
        None | Some("all") => 0,
        Some("frontend") => 1,
        Some("backend") => 2,
        Some("infrastructure") => 3,
        Some("other") => 4,
        Some("") => 5,
        _ => 0,
    }
}

pub const FORM_CATEGORY_VALUES: [&str; 5] = ["", "frontend", "backend", "infrastructure", "other"];
pub const FORM_CATEGORY_LABELS: [&str; 5] = ["未分类", "前端", "后端", "基础设施", "其他"];

pub fn form_category_index(value: &str) -> usize {
    FORM_CATEGORY_VALUES.iter().position(|v| *v == value).unwrap_or(0)
}

pub fn category_label(cat: &str) -> &'static str {
    match cat {
        "frontend" => "前端",
        "backend" => "后端",
        "infrastructure" => "基础设施",
        "other" => "其他",
        _ => "未分类",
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

/// 与原版 Vue 模板直接插值 f64 一致（JS `Number.toString` 与 Rust `Display` 的最短
/// 往返表示一致：50.0 → `50`、1/3*100 → `33.33333333333333`）。
pub fn format_progress(progress: f64) -> String {
    let p = if progress.is_finite() { progress.clamp(0.0, 100.0) } else { 0.0 };
    format!("{}%", p)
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

pub fn priority_label(priority: &str) -> &'static str {
    match priority {
        "low" => "低",
        "high" => "高",
        _ => "中",
    }
}

/// 进行中任务行优先级徽标色（原版：低绿 / 高红 / 其余黄）。
pub fn priority_color_hex(priority: &str) -> u32 {
    match priority {
        "low" => 0x10b981,
        "high" => 0xf87171,
        _ => 0xf59e0b,
    }
}

/// 已完成任务行优先级徽标色（原版 badge-info 低蓝 / badge-error 高红 / badge-warning 中黄）。
pub fn completed_priority_color_hex(priority: &str) -> u32 {
    match priority {
        "low" => 0x5fc8f5,
        "high" => 0xf87171,
        _ => 0xf59e0b,
    }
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

pub fn parse_branch_names(v: &[Value]) -> Vec<String> {
    v.iter().filter_map(|b| match b {
        Value::String(s) => Some(s.clone()),
        _ => b.get("name").and_then(Value::as_str).map(|s| s.to_string()),
    })
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
    .collect()
}

pub fn short_hash(hash: &str) -> String {
    hash.chars().take(8).collect()
}

/// 列表卡片/格式化短日期：`YYYY-MM-DD...` → `MM/DD`（对齐原版 `toLocaleDateString({month,day})`）。
pub fn format_short_date(d: &str) -> String {
    if d.len() >= 10 && d.is_ascii() {
        format!("{}/{}", &d[5..7], &d[8..10])
    } else {
        d.to_string()
    }
}

/// 详情头部 / 已完成时间 / 提交时间：`MM/DD HH:MM`（对齐原版 `month/day/hour/minute`）。
pub fn format_detail_date(d: &str) -> String {
    if d.len() >= 16 && d.is_ascii() && (d.as_bytes().get(10) == Some(&b'T') || d.as_bytes().get(10) == Some(&b' ')) {
        format!("{}/{} {}:{}", &d[5..7], &d[8..10], &d[11..13], &d[14..16])
    } else {
        format_short_date(d)
    }
}

/// 任务截止日期：`YYYY/MM/DD`（对齐原版 `toLocaleDateString('zh-CN')`）。
pub fn format_full_date(d: &str) -> String {
    if d.len() >= 10 && d.is_ascii() {
        format!("{}/{}/{}", &d[0..4], &d[5..7], &d[8..10])
    } else {
        d.to_string()
    }
}

/// 列表卡/Git 面板仓库名：只显示路径末段（原版 `path.split('/').pop()`）。
pub fn repo_basename(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_string()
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
            "gitRepoId":"gr_1","createdAt":"2026-12-01","updatedAt":"2026-12-20"
        }));
        a.git_url2 = "https://example.test/front.git".into();
        a.git_repo_id2 = "gr_2".into();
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
        assert_eq!(archive_label(ArchiveFilter::Active), "未归档");
        assert_eq!(archive_from_index(archive_index(ArchiveFilter::All)), ArchiveFilter::All);
        assert_eq!(category_filter_value(category_filter_index(Some(""))), Some(""));
        assert_eq!(category_filter_value(0), Some("all"));
        assert_eq!(FORM_CATEGORY_LABELS[form_category_index("infrastructure")], "基础设施");
    }

    #[test]
    fn core_params_roundtrip_and_form_validation() {
        let p = &sample()[0];
        let params = p.to_core_params();
        assert_eq!(params["name"], "Mall Server");
        assert_eq!(params["gitRepoId"], "gr_1");
        assert_eq!(params["gitRepoId2"], "gr_2");
        assert_eq!(ProjectRow::from_value(&params), *p);
        assert_eq!(category_label("frontend"), "前端");
        assert!(validate_project_form("Demo", "#0ea5e9").is_ok());
        assert!(validate_project_form("  ", "#0ea5e9").is_err());
        assert!(validate_project_form("Demo", "red").is_err());
        assert_eq!(p.local_repo_count(), 1);
    }

    #[test]
    fn stats_and_todo_split_and_commit_parse() {
        let st = ProjectStats::from_value(&json!({"total":4,"completed":1}));
        assert_eq!(st.progress, 25.0);
        assert_eq!(st.open(), 3);
        assert_eq!(format_progress(st.progress), "25%");
        assert_eq!(format_progress(50.0), "50%");
        assert_eq!(format_progress((1.0 / 3.0) * 100.0), "33.33333333333333%");
        let todos = parse_project_todos(&json!([
            {"id":"1","text":"a","completed":false,"priority":"high","dueDate":"2026-12-31"},
            {"id":"2","text":"b","completed":true,"priority":"low","completedAt":"2026-12-20T08:30:00Z"}
        ]));
        let (active, completed) = split_project_todos(&todos);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].due_date, "2026-12-31");
        assert_eq!(completed.len(), 1);
        assert_eq!(format_detail_date(&completed[0].completed_at), "12/20 08:30");
        let commits = parse_git_commits(&json!({"commits":[{"hash":"abcdef123456","authorName":"Dev","message":"fix","date":"2026-12-20T09:15:00Z"}]}), "本地仓库 1", "repo1");
        assert_eq!(short_hash(&commits[0].hash), "abcdef12");
        assert_eq!(commits[0].author, "Dev");
        assert_eq!(format_short_date(&commits[0].date), "12/20");
        assert_eq!(format_detail_date(&commits[0].date), "12/20 09:15");
    }

    #[test]
    fn labels_dates_repo_basename_and_branches() {
        assert_eq!(priority_label("low"), "低");
        assert_eq!(priority_label("medium"), "中");
        assert_eq!(priority_label("high"), "高");
        assert_eq!(priority_label(""), "中");
        assert_eq!(format_full_date("2026-12-31"), "2026/12/31");
        assert_eq!(format_full_date("2026-12-31T10:00:00Z"), "2026/12/31");
        assert_eq!(repo_basename("/home/u/work/mall-server/"), "mall-server");
        assert_eq!(repo_basename("C:\\work\\api"), "api");
        assert_eq!(repo_basename(""), "");
        let names = parse_branch_names(&[
            json!({"name": "main", "isCurrent": true}),
            json!("dev"),
            json!({"name": ""}),
        ]);
        assert_eq!(names, vec!["main".to_string(), "dev".to_string()]);
    }
}
