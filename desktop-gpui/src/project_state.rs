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

/// 规范化任意输入的颜色：允许省略 `#`，返回带 `#` 的 6 位十六进制色值（保留输入大小写）。
/// 对齐 ColorPicker 的「任意色」语义：任意合法 `#RRGGBB` 都可作为项目颜色。
pub fn normalize_hex_color(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let body = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if body.len() == 6 && body.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", body))
    } else {
        None
    }
}

/// 解析合法 `#RRGGBB` 为 RGB 数值（供色块实时预览使用）。
pub fn parse_hex_opt(hex: &str) -> Option<u32> {
    let norm = normalize_hex_color(hex)?;
    u32::from_str_radix(&norm[1..], 16).ok()
}

pub fn validate_project_form(name: &str, color: &str) -> Result<(), String> {
    if name.trim().is_empty() { return Err("项目名称不能为空".into()); }
    if normalize_hex_color(color).as_deref() != Some(color.trim()) {
        return Err("项目颜色须为 #RRGGBB 格式（例如 #12AB34）".into());
    }
    Ok(())
}

pub const PRESET_COLORS: [&str; 8] = [
    "#6366f1", "#0ea5e9", "#10b981", "#f59e0b", "#ef4444", "#a855f7", "#ec4899", "#64748b",
];

// ==================== Git 提交双栏分文件 Diff 解析 ====================
/// 对齐原版 `SplitDiffViewer.vue`：按文件分组、左旧右新、增删行红绿配色。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffFileStatus { Added, Deleted, Modified }

impl DiffFileStatus {
    pub fn label(self) -> &'static str {
        match self {
            DiffFileStatus::Added => "A",
            DiffFileStatus::Deleted => "D",
            DiffFileStatus::Modified => "M",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffCellKind { Context, Remove, Add, Whitespace, Placeholder }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffCell {
    pub line_num: Option<u32>,
    pub content: String,
    pub kind: DiffCellKind,
}

impl DiffCell {
    fn placeholder() -> Self {
        Self { line_num: None, content: String::new(), kind: DiffCellKind::Placeholder }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitDiffRow {
    pub old: DiffCell,
    pub new: DiffCell,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub old_path: String,
    pub new_path: String,
    pub old_name: String,
    pub new_name: String,
    pub status: DiffFileStatus,
    pub additions: usize,
    pub deletions: usize,
    pub rows: Vec<SplitDiffRow>,
    pub old_content: String,
    pub new_content: String,
}

impl FileDiff {
    /// 文件列表右侧变更摘要：`+新增 -删除`（二进制/无文本差异返回中文提示）。
    pub fn changes_summary(&self) -> String {
        if self.rows.is_empty() {
            "二进制/无文本差异".to_string()
        } else {
            format!("+{} -{}", self.additions, self.deletions)
        }
    }

    pub fn basename(&self) -> String {
        let p = if self.path.is_empty() { self.new_path.as_str() } else { self.path.as_str() };
        p.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(p).to_string()
    }
}

fn parse_diff_git_paths(header: &str) -> (String, String) {
    let rest = header.strip_prefix("diff --git ").unwrap_or("").trim();
    if let Some(idx) = rest.rfind(" b/") {
        let old = rest[..idx].trim();
        let new = rest[idx + 3..].trim();
        (
            old.strip_prefix("a/").unwrap_or(old).to_string(),
            new.strip_prefix("b/").unwrap_or(new).to_string(),
        )
    } else {
        let mut parts = rest.split_whitespace();
        let old = parts.next().unwrap_or("").strip_prefix("a/").unwrap_or("");
        let new = parts.next().unwrap_or("").strip_prefix("b/").unwrap_or("");
        (old.to_string(), new.to_string())
    }
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let inner = line.trim_start_matches('@').trim();
    let mut parts = inner.split_whitespace();
    let old = parts.next()?;
    let new = parts.next()?;
    let old_start = old.trim_start_matches('-').split(',').next()?.parse::<u32>().ok()?;
    let new_start = new.trim_start_matches('+').split(',').next()?.parse::<u32>().ok()?;
    Some((old_start, new_start))
}

fn flush_change_block(
    removes: &mut Vec<(String, u32)>,
    adds: &mut Vec<(String, u32)>,
    rows: &mut Vec<SplitDiffRow>,
) {
    if removes.is_empty() && adds.is_empty() {
        return;
    }
    let mut rem_used = vec![false; removes.len()];
    let mut add_used = vec![false; adds.len()];
    // 仅缩进/空白变化的行对：标记为 whitespace（淡色），两侧同一行展示
    for i in 0..removes.len() {
        for j in 0..adds.len() {
            if !add_used[j] && removes[i].0.trim() == adds[j].0.trim() {
                rows.push(SplitDiffRow {
                    old: DiffCell { line_num: Some(removes[i].1), content: removes[i].0.clone(), kind: DiffCellKind::Whitespace },
                    new: DiffCell { line_num: Some(adds[j].1), content: adds[j].0.clone(), kind: DiffCellKind::Whitespace },
                });
                rem_used[i] = true;
                add_used[j] = true;
                break;
            }
        }
    }
    // 真正的删除/新增按索引成对对齐，一侧不足时以 placeholder 填充
    let rem_idx: Vec<usize> = (0..removes.len()).filter(|i| !rem_used[*i]).collect();
    let add_idx: Vec<usize> = (0..adds.len()).filter(|j| !add_used[*j]).collect();
    let count = rem_idx.len().max(add_idx.len());
    for k in 0..count {
        let old = rem_idx.get(k).map(|i| DiffCell {
            line_num: Some(removes[*i].1), content: removes[*i].0.clone(), kind: DiffCellKind::Remove,
        }).unwrap_or_else(DiffCell::placeholder);
        let new = add_idx.get(k).map(|j| DiffCell {
            line_num: Some(adds[*j].1), content: adds[*j].0.clone(), kind: DiffCellKind::Add,
        }).unwrap_or_else(DiffCell::placeholder);
        rows.push(SplitDiffRow { old, new });
    }
    removes.clear();
    adds.clear();
}

fn parse_file_section(section: &[&str]) -> Option<FileDiff> {
    let header = *section.first()?;
    let (header_old, header_new) = parse_diff_git_paths(header);
    let mut old_path = header_old;
    let mut new_path = header_new;
    let mut old_name = old_path.clone();
    let mut new_name = new_path.clone();
    let mut status = DiffFileStatus::Modified;
    let mut additions = 0usize;
    let mut deletions = 0usize;
    let mut rows: Vec<SplitDiffRow> = Vec::new();
    let mut old_out: Vec<String> = Vec::new();
    let mut new_out: Vec<String> = Vec::new();
    let mut in_hunk = false;
    let mut old_num: u32 = 0;
    let mut new_num: u32 = 0;
    let mut removes: Vec<(String, u32)> = Vec::new();
    let mut adds: Vec<(String, u32)> = Vec::new();

    for line in section.iter().skip(1) {
        let l = *line;
        if !in_hunk {
            if l.starts_with("new file mode") { status = DiffFileStatus::Added; continue; }
            if l.starts_with("deleted file mode") { status = DiffFileStatus::Deleted; continue; }
            if l.starts_with("rename from ") {
                old_name = l.trim_start_matches("rename from ").to_string();
                old_path = old_name.clone();
                continue;
            }
            if l.starts_with("rename to ") {
                new_name = l.trim_start_matches("rename to ").to_string();
                new_path = new_name.clone();
                continue;
            }
            if l.starts_with("--- ") {
                let p = l.trim_start_matches("--- ").trim();
                if p == "/dev/null" {
                    old_name = "/dev/null".into();
                    status = DiffFileStatus::Added;
                } else {
                    let p2 = p.strip_prefix("a/").unwrap_or(p);
                    old_name = p2.to_string();
                    old_path = p2.to_string();
                }
                continue;
            }
            if l.starts_with("+++ ") {
                let p = l.trim_start_matches("+++ ").trim();
                if p == "/dev/null" {
                    new_name = "/dev/null".into();
                    status = DiffFileStatus::Deleted;
                } else {
                    let p2 = p.strip_prefix("b/").unwrap_or(p);
                    new_name = p2.to_string();
                    new_path = p2.to_string();
                }
                continue;
            }
            if l.starts_with("@@") {
                in_hunk = true;
                if let Some((o, n)) = parse_hunk_header(l) {
                    old_num = o;
                    new_num = n;
                }
                continue;
            }
            continue;
        }

        if l.starts_with("@@") {
            flush_change_block(&mut removes, &mut adds, &mut rows);
            if let Some((o, n)) = parse_hunk_header(l) {
                old_num = o;
                new_num = n;
            }
            continue;
        }
        if l.starts_with("\\ No newline") {
            continue;
        }
        let mut chars = l.chars();
        let prefix = chars.next();
        let content: String = chars.as_str().to_string();
        match prefix {
            Some('-') => {
                let num = old_num;
                old_num += 1;
                deletions += 1;
                removes.push((content.clone(), num));
                old_out.push(content);
            }
            Some('+') => {
                let num = new_num;
                new_num += 1;
                additions += 1;
                adds.push((content.clone(), num));
                new_out.push(content);
            }
            Some(' ') | None => {
                flush_change_block(&mut removes, &mut adds, &mut rows);
                let old_line = old_num;
                let new_line = new_num;
                old_num += 1;
                new_num += 1;
                old_out.push(content.clone());
                new_out.push(content.clone());
                rows.push(SplitDiffRow {
                    old: DiffCell { line_num: Some(old_line), content: content.clone(), kind: DiffCellKind::Context },
                    new: DiffCell { line_num: Some(new_line), content, kind: DiffCellKind::Context },
                });
            }
            Some(_) => {
                // 其他元数据行（如 \ No newline 之外的异常行）：保持已积累块顺序
            }
        }
    }
    flush_change_block(&mut removes, &mut adds, &mut rows);

    let path = if new_name != "/dev/null" && !new_path.is_empty() { new_path.clone() } else { old_path.clone() };
    Some(FileDiff {
        path,
        old_path,
        new_path,
        old_name,
        new_name,
        status,
        additions,
        deletions,
        rows,
        old_content: old_out.join("\n"),
        new_content: new_out.join("\n"),
    })
}

/// 把 `git show`/`git diff` 输出按文件分组解析为双栏 diff 行。
pub fn parse_split_diff(raw: &str) -> Vec<FileDiff> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut starts: Vec<usize> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if l.starts_with("diff --git ") {
            starts.push(i);
        }
    }
    if starts.is_empty() {
        if lines.iter().any(|l| l.starts_with("--- ") || l.starts_with("+++ ")) {
            // 容错：缺少 `diff --git` 头的单文件 diff
            let pseudo = format!("diff --git a/unknown b/unknown");
            let mut sec: Vec<&str> = vec![pseudo.as_str()];
            sec.extend(lines.iter().copied());
            return parse_file_section(&sec).into_iter().collect();
        }
        return Vec::new();
    }
    let mut out = Vec::new();
    for idx in 0..starts.len() {
        let start = starts[idx];
        let end = starts.get(idx + 1).copied().unwrap_or(lines.len());
        if let Some(fd) = parse_file_section(&lines[start..end]) {
            out.push(fd);
        }
    }
    out
}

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
        // 任意色 ColorPicker：任意合法 hex（保留大小写）与非法值校验
        assert_eq!(normalize_hex_color("#12AB34").as_deref(), Some("#12AB34"));
        assert_eq!(normalize_hex_color(" 12ab34 ").as_deref(), Some("#12ab34"));
        assert_eq!(parse_hex_opt("#12AB34"), Some(0x12ab34));
        assert_eq!(parse_hex_opt("#GGGGGG"), None);
        assert_eq!(normalize_hex_color("#12345").as_deref(), None);
        assert_eq!(normalize_hex_color("#1234567").as_deref(), None);
        assert!(validate_project_form("Demo", "#12AB34").is_ok());
        assert!(validate_project_form("Demo", "#12AB3").is_err());
        assert!(validate_project_form("Demo", "").is_err());
    }

    #[test]
    fn split_diff_groups_files_and_aligns_old_new_rows() {
        let raw = "commit deadbeef\nAuthor: Dev\n\ndiff --git a/src/app.txt b/src/app.txt\nindex 111..222 100644\n--- a/src/app.txt\n+++ b/src/app.txt\n@@ -1,3 +1,3 @@\n keep\n-old line\n+new line\n end\n\\ No newline at end of file\ndiff --git a/notes.md b/notes.md\nnew file mode 100644\nindex 000..333\n--- /dev/null\n+++ b/notes.md\n@@ -0,0 +1,2 @@\n+hello\n+world\n";
        let files = parse_split_diff(raw);
        assert_eq!(files.len(), 2);
        let f0 = &files[0];
        assert_eq!(f0.path, "src/app.txt");
        assert_eq!(f0.basename(), "app.txt");
        assert_eq!(f0.status, DiffFileStatus::Modified);
        assert_eq!(f0.additions, 1);
        assert_eq!(f0.deletions, 1);
        assert_eq!(f0.changes_summary(), "+1 -1");
        assert_eq!(f0.old_name, "src/app.txt");
        assert_eq!(f0.new_name, "src/app.txt");
        assert_eq!(f0.rows.len(), 3);
        assert_eq!(f0.rows[0].old.kind, DiffCellKind::Context);
        assert_eq!(f0.rows[1].old.kind, DiffCellKind::Remove);
        assert_eq!(f0.rows[1].old.line_num, Some(2));
        assert_eq!(f0.rows[1].old.content, "old line");
        assert_eq!(f0.rows[1].new.kind, DiffCellKind::Add);
        assert_eq!(f0.rows[1].new.line_num, Some(2));
        assert_eq!(f0.rows[1].new.content, "new line");
        assert_eq!(f0.rows[2].old.kind, DiffCellKind::Context);
        assert_eq!(f0.old_content, "keep\nold line\nend");
        assert_eq!(f0.new_content, "keep\nnew line\nend");
        let f1 = &files[1];
        assert_eq!(f1.path, "notes.md");
        assert_eq!(f1.status, DiffFileStatus::Added);
        assert_eq!(f1.old_name, "/dev/null");
        assert_eq!(f1.additions, 2);
        assert_eq!(f1.deletions, 0);
        assert_eq!(f1.rows[0].old.kind, DiffCellKind::Placeholder);
        assert_eq!(f1.rows[0].new.kind, DiffCellKind::Add);
        assert_eq!(f1.rows[0].new.content, "hello");
        assert_eq!(f1.old_content, "");
        assert_eq!(f1.new_content, "hello\nworld");
    }

    #[test]
    fn split_diff_pairs_whitespace_only_changes_and_deleted_files() {
        let raw = "diff --git a/lib.rs b/lib.rs\n--- a/lib.rs\n+++ b/lib.rs\n@@ -1,2 +1,2 @@\n-    indented();\n+\tindented();\n ctx\ndiff --git a/old.txt b/old.txt\ndeleted file mode 100644\n--- a/old.txt\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-bye\n";
        let files = parse_split_diff(raw);
        assert_eq!(files.len(), 2);
        let f0 = &files[0];
        assert_eq!(f0.rows[0].old.kind, DiffCellKind::Whitespace);
        assert_eq!(f0.rows[0].new.kind, DiffCellKind::Whitespace);
        assert_eq!(f0.rows[0].old.content, "    indented();");
        assert_eq!(f0.rows[0].new.content, "\tindented();");
        assert_eq!(f0.rows[1].old.kind, DiffCellKind::Context);
        let f1 = &files[1];
        assert_eq!(f1.status, DiffFileStatus::Deleted);
        assert_eq!(f1.new_name, "/dev/null");
        assert_eq!(f1.deletions, 1);
        assert_eq!(f1.rows[0].old.kind, DiffCellKind::Remove);
        assert_eq!(f1.rows[0].new.kind, DiffCellKind::Placeholder);
        assert_eq!(f1.new_content, "");
        assert!(parse_split_diff("").is_empty());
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
