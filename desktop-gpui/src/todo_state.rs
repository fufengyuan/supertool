//! 待办页纯状态逻辑（无 GPUI 依赖，覆盖编辑/筛选/子任务/到期统计）。

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub completed: bool,
    pub priority: String,
    pub due_date: String,
    pub tag: String,
    pub created_at: String,
    pub description: String,
    pub order_num: i64,
    pub repeat_type: String,
    pub repeat_interval: i64,
    pub repeat_end_date: String,
    pub project_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtaskItem {
    pub id: String,
    pub todo_id: String,
    pub text: String,
    pub completed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    Open,
    Completed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodoFilter {
    pub status: StatusFilter,
    pub priority: Option<String>,
    pub tag: Option<String>,
    pub search: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TodoSort {
    #[default]
    Default,
    Priority,
    DueDate,
    CreatedAt,
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn bool_field(v: &Value, key: &str) -> bool {
    v.get(key)
        .and_then(|x| x.as_bool().or_else(|| x.as_i64().map(|n| n != 0)))
        .unwrap_or(false)
}

/// 解析 `CoreService::get_all_todos()` 返回的 JSON 数组。
pub fn parse_todos(value: &Value) -> Result<Vec<TodoItem>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| "get_all_todos 返回值不是数组".to_string())?;
    arr.iter()
        .map(|v| {
            Ok(TodoItem {
                id: str_field(v, "id"),
                text: str_field(v, "text"),
                completed: bool_field(v, "completed"),
                priority: {
                    let p = str_field(v, "priority");
                    if p.is_empty() { "medium".into() } else { p }
                },
                due_date: str_field(v, "dueDate"),
                tag: str_field(v, "tag"),
                created_at: str_field(v, "createdAt"),
                description: str_field(v, "description"),
                order_num: v.get("orderNum").and_then(Value::as_i64).unwrap_or(0),
                repeat_type: str_field(v, "repeatType"),
                repeat_interval: v.get("repeatInterval").and_then(Value::as_i64).unwrap_or(1).max(1),
                repeat_end_date: str_field(v, "repeatEndDate"),
                project_id: str_field(v, "projectId"),
            })
        })
        .collect()
}

/// 循环待办规则：无循环 / 每天 / 每周 / 每月 / 每年，间隔 N 与结束日期。
/// 与 core `CoreService::add_todo` / `create_repeat_instance` 字段一一对应。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepeatRule {
    pub repeat_type: String,
    pub interval: i64,
    pub end_date: String,
}

impl RepeatRule {
    pub fn is_active(&self) -> bool {
        !self.repeat_type.is_empty()
    }

    pub fn label(&self) -> String {
        if !self.is_active() {
            return String::new();
        }
        let unit = match self.repeat_type.as_str() {
            "daily" => "每天",
            "weekly" => "每周",
            "monthly" => "每月",
            "yearly" => "每年",
            other => other,
        };
        let mut s = if self.interval <= 1 {
            unit.to_string()
        } else {
            format!("每 {} {}", self.interval, unit)
        };
        if !self.end_date.is_empty() {
            s.push_str(&format!(" 至 {}", self.end_date));
        }
        s
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.repeat_type.is_empty()
            && !matches!(
                self.repeat_type.as_str(),
                "daily" | "weekly" | "monthly" | "yearly"
            )
        {
            return Err(format!("未知重复周期: {}", self.repeat_type));
        }
        if self.interval < 1 || self.interval > 365 {
            return Err("重复间隔须在 1–365 之间".into());
        }
        valid_due_date(&self.end_date).map(|_| ())
    }

    pub fn to_add_params(&self) -> Value {
        if !self.is_active() {
            return json!({});
        }
        json!({
            "repeatType": self.repeat_type,
            "repeatInterval": self.interval.max(1),
            "repeatEndDate": if self.end_date.is_empty() { Value::Null } else { Value::String(self.end_date.clone()) },
        })
    }
}

/// 拖拽/上下移落点重排：把 `src_id` 移到 `target_id` 之前或之后，按当前默认顺序重排并
/// 返回全量 `(id, orderNum)` 清单，供 core `update_todos_order` 持久化。
pub fn reorder_todos(all: &[TodoItem], src_id: &str, target_id: &str, insert_after: bool) -> Vec<(String, i64)> {
    let mut ordered: Vec<TodoItem> = all.to_vec();
    sort_todos(&mut ordered, TodoSort::Default);
    if let Some(from) = ordered.iter().position(|t| t.id == src_id)
        && let item = ordered.remove(from)
    {
        let to = ordered
            .iter()
            .position(|t| t.id == target_id)
            .map(|idx| if insert_after { idx + 1 } else { idx })
            .unwrap_or(ordered.len());
        ordered.insert(to.min(ordered.len()), item);
    }
    ordered
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.clone(), i as i64))
        .collect()
}

/// 上移（-1）/下移（+1）一条任务，按默认顺序持久化新 orderNum。
pub fn move_todo_by(all: &[TodoItem], id: &str, delta: isize) -> Option<Vec<(String, i64)>> {
    let mut ordered: Vec<TodoItem> = all.to_vec();
    sort_todos(&mut ordered, TodoSort::Default);
    let idx = ordered.iter().position(|t| t.id == id)?;
    let target = (idx as isize + delta).max(0) as usize;
    if target >= ordered.len() || target == idx {
        return None;
    }
    let item = ordered.remove(idx);
    ordered.insert(target, item);
    Some(ordered.iter().enumerate().map(|(i, t)| (t.id.clone(), i as i64)).collect())
}

pub fn order_items_to_json(items: &[(String, i64)]) -> Vec<Value> {
    items.iter().map(|(id, order)| json!({"id": id, "orderNum": order})).collect()
}

pub fn parse_subtasks(value: &Value) -> Result<Vec<SubtaskItem>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| "get_subtasks_for_todo 返回值不是数组".to_string())?;
    arr.iter()
        .map(|v| {
            Ok(SubtaskItem {
                id: str_field(v, "id"),
                todo_id: str_field(v, "todoId"),
                text: str_field(v, "text"),
                completed: bool_field(v, "completed"),
            })
        })
        .collect()
}

pub fn parse_tags(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Object(o) => o.get("name").and_then(Value::as_str).map(str::to_string),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectOption {
    pub id: String,
    pub name: String,
    pub color: String,
}

impl ProjectOption {
    pub fn from_value(v: &Value) -> Self {
        let color = v.get("color").and_then(Value::as_str).unwrap_or("").trim().to_string();
        Self {
            id: v.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            color: if color.is_empty() { "#6366f1".into() } else { color },
        }
    }
}

/// 解析 `CoreService::get_all_projects(true)` 返回的活跃项目数组。
pub fn parse_projects(value: &Value) -> Vec<ProjectOption> {
    value
        .as_array()
        .map(|arr| arr.iter().map(ProjectOption::from_value).filter(|p| !p.id.is_empty()).collect())
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoGroup {
    pub project_id: String,
    pub project_name: String,
    pub project_color: String,
    /// 是否匹配到项目表；false 时按「无项目」样式显示（对齐原版 group.project ? ... : ...）。
    pub has_project: bool,
    pub todos: Vec<TodoItem>,
}

/// 对齐原版 `groupedActiveTodos`：有项目的分组在前（按项目加载顺序），未知项目其后，
/// 无项目（projectId 为空）最后；组内保持传入列表的当前排序。
pub fn group_todos_by_project(items: &[TodoItem], projects: &[ProjectOption]) -> Vec<TodoGroup> {
    let mut raw: Vec<(String, Vec<TodoItem>)> = Vec::new();
    for t in items {
        let pid = t.project_id.trim().to_string();
        if let Some((_, list)) = raw.iter_mut().find(|(k, _)| *k == pid) {
            list.push(t.clone());
        } else {
            raw.push((pid, vec![t.clone()]));
        }
    }
    let mut ranked: Vec<(usize, TodoGroup)> = raw
        .into_iter()
        .map(|(pid, todos)| {
            let pos = if pid.is_empty() { None } else { projects.iter().position(|p| p.id == pid) };
            let found = pos.map(|i| &projects[i]);
            let rank = if pid.is_empty() {
                usize::MAX
            } else {
                pos.unwrap_or(projects.len())
            };
            (
                rank,
                TodoGroup {
                    project_id: pid,
                    project_name: found.map(|p| p.name.clone()).unwrap_or_else(|| "无项目".into()),
                    project_color: found.map(|p| p.color.clone()).unwrap_or_default(),
                    has_project: found.is_some(),
                    todos,
                },
            )
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, g)| g).collect()
}

/// 原版 TodoItem.formatDue：今天/明天/昨天/M/D，并返回是否已过期。
pub fn format_due_label(due: &str, today: chrono::NaiveDate) -> (String, bool) {
    use chrono::Datelike;
    let s = due.trim();
    if s.is_empty() {
        return (String::new(), false);
    }
    let date_part = &s[..s.len().min(10)];
    let Ok(date) = chrono::NaiveDate::parse_from_str(date_part, "%Y-%m-%d") else {
        return (s.to_string(), false);
    };
    let diff = (date - today).num_days();
    let label = match diff {
        0 => "今天".to_string(),
        1 => "明天".to_string(),
        -1 => "昨天".to_string(),
        _ => format!("{}/{}", date.month(), date.day()),
    };
    (label, diff < 0)
}

pub fn toggle_completed(item: &TodoItem) -> TodoItem {
    TodoItem {
        completed: !item.completed,
        ..item.clone()
    }
}

pub fn apply_toggle(items: &mut [TodoItem], id: &str) -> bool {
    if let Some(item) = items.iter_mut().find(|t| t.id == id) {
        *item = toggle_completed(item);
        true
    } else {
        false
    }
}

/// 编辑待办字段（纯状态转换；空标题/非法优先级返回 Err）。
pub fn apply_edit(
    items: &mut [TodoItem],
    id: &str,
    title: &str,
    priority: &str,
    due_date: &str,
) -> Result<(), String> {
    let title = normalize_new_text(title).ok_or_else(|| "标题不能为空".to_string())?;
    if !matches!(priority, "high" | "medium" | "low") {
        return Err("优先级必须是 high/medium/low".to_string());
    }
    let item = items
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| "待办不存在".to_string())?;
    item.text = title;
    item.priority = priority.to_string();
    item.due_date = due_date.trim().to_string();
    Ok(())
}

pub fn filter_todos(items: &[TodoItem], filter: &TodoFilter) -> Vec<TodoItem> {
    let q = filter.search.trim().to_lowercase();
    items
        .iter()
        .filter(|t| match filter.status {
            StatusFilter::All => true,
            StatusFilter::Open => !t.completed,
            StatusFilter::Completed => t.completed,
        })
        .filter(|t| filter.priority.as_deref().is_none_or(|p| t.priority == p))
        .filter(|t| filter.tag.as_deref().is_none_or(|tag| t.tag == tag))
        .filter(|t| q.is_empty() || t.text.to_lowercase().contains(&q) || t.description.to_lowercase().contains(&q) || t.tag.to_lowercase().contains(&q))
        .cloned()
        .collect()
}

pub fn sort_todos(items: &mut [TodoItem], sort: TodoSort) {
    let prio_rank = |p: &str| match p { "high" => 0, "medium" => 1, _ => 2 };
    match sort {
        TodoSort::Default => items.sort_by(|a, b| a.order_num.cmp(&b.order_num).then_with(|| b.created_at.cmp(&a.created_at))),
        TodoSort::Priority => items.sort_by_key(|t| prio_rank(&t.priority)),
        TodoSort::DueDate => items.sort_by(|a, b| {
            let ad = if a.due_date.is_empty() { "9999-12-31" } else { &a.due_date };
            let bd = if b.due_date.is_empty() { "9999-12-31" } else { &b.due_date };
            ad.cmp(bd)
        }),
        TodoSort::CreatedAt => items.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
    }
}

pub fn query_todos(items: &[TodoItem], filter: &TodoFilter, sort: TodoSort) -> Vec<TodoItem> {
    let mut out = filter_todos(items, filter);
    sort_todos(&mut out, sort);
    out
}

pub fn todos_to_csv(items: &[TodoItem]) -> String {
    let mut out = String::from("\u{feff}id,任务,completed,priority,dueDate,tag\r\n");
    for t in items {
        let text = super::db_history::escape_csv_field(&t.text);
        let tag = super::db_history::escape_csv_field(&t.tag);
        out.push_str(&format!("{},{},{},{},{},{}\r\n", t.id, text, t.completed as i32, t.priority, t.due_date, tag));
    }
    out
}

/// 对齐原版 `exportTodosAsMarkdown`：每行 `- [x] 文本`，非 medium 优先级追加 `` `priority` ``。
pub fn todos_to_markdown(items: &[TodoItem]) -> String {
    items
        .iter()
        .map(|t| {
            let mut line = format!("- [{}] {}", if t.completed { "x" } else { " " }, t.text);
            if !t.priority.is_empty() && t.priority != "medium" {
                line.push_str(&format!("  `{}`", t.priority));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// 对齐原版 `exportTodosAsWord`：生成 Word 可打开的 HTML 文档（表格：任务/状态/优先级）。
pub fn todos_to_word_html(items: &[TodoItem]) -> String {
    let rows: String = items
        .iter()
        .map(|t| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(&t.text),
                if t.completed { "已完成" } else { "进行中" },
                escape_html(if t.priority.is_empty() { "medium" } else { &t.priority })
            )
        })
        .collect();
    format!(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:w=\"urn:schemas-microsoft-com:office:word\"><head><meta charset=\"utf-8\"><title>任务列表</title></head><body><h1>任务列表</h1><table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><tr><th>任务</th><th>状态</th><th>优先级</th></tr>{}</table></body></html>",
        rows
    )
}

/// 今日到期或已过期（仅按 YYYY-MM-DD 前 10 位比较，不依赖时区细节）。
pub fn is_due_today_or_overdue(item: &TodoItem, today: &str) -> bool {
    if item.completed {
        return false;
    }
    let date = item.due_date.get(..10).unwrap_or("");
    !date.is_empty() && date <= today
}

pub fn due_today_or_overdue_count(items: &[TodoItem], today: &str) -> usize {
    items.iter().filter(|t| is_due_today_or_overdue(t, today)).count()
}

pub fn apply_subtask_toggle(items: &mut [SubtaskItem], id: &str) -> bool {
    if let Some(item) = items.iter_mut().find(|s| s.id == id) {
        item.completed = !item.completed;
        true
    } else {
        false
    }
}

/// 子任务完成联动判据：空集不改父任务、全部完成→父任务完成。
#[allow(dead_code)]
pub fn should_parent_complete(subtasks: &[SubtaskItem]) -> Option<bool> {
    if subtasks.is_empty() {
        None
    } else {
        Some(subtasks.iter().all(|s| s.completed))
    }
}

pub fn open_count(items: &[TodoItem]) -> usize {
    items.iter().filter(|t| !t.completed).count()
}

pub fn completed_count(items: &[TodoItem]) -> usize {
    items.len() - open_count(items)
}

pub fn normalize_new_text(raw: &str) -> Option<String> {
    let text = raw.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Vec<TodoItem> {
        vec![
            TodoItem {
                id: "a".into(), text: "写 M1".into(), completed: false,
                priority: "high".into(), due_date: "2026-12-28".into(), tag: "dev".into(), created_at: "2026-12-28".into(), description: String::new(), order_num: 0,
                repeat_type: String::new(), repeat_interval: 1, repeat_end_date: String::new(), project_id: String::new(),
            },
            TodoItem {
                id: "b".into(), text: "跑测试".into(), completed: true,
                priority: "medium".into(), due_date: "".into(), tag: "qa".into(), created_at: "2026-12-27".into(), description: "测试用例回归".into(), order_num: 1,
                repeat_type: String::new(), repeat_interval: 1, repeat_end_date: String::new(), project_id: String::new(),
            },
            TodoItem {
                id: "c".into(), text: "修 Bug".into(), completed: false,
                priority: "high".into(), due_date: "2026-12-30".into(), tag: "dev".into(), created_at: "2026-12-26".into(), description: String::new(), order_num: 2,
                repeat_type: String::new(), repeat_interval: 1, repeat_end_date: String::new(), project_id: String::new(),
            },
        ]
    }

    #[test]
    fn parse_handles_nullable_columns_tags_due_and_subtasks() {
        let v = json!([
            {"id": "1", "text": "first", "completed": false, "priority": "high", "tag": null, "dueDate": "2026-12-28"},
            {"id": "2", "text": "second", "completed": true}
        ]);
        let items = parse_todos(&v).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].priority, "high");
        assert_eq!(items[0].due_date, "2026-12-28");
        assert_eq!(items[1].priority, "medium");
        assert!(items[1].tag.is_empty());
        assert!(parse_todos(&json!({"error": "x"})).is_err());

        let subs = parse_subtasks(&json!([
            {"id": "s1", "todoId": "1", "text": "子任务", "completed": 1}
        ])).unwrap();
        assert_eq!(subs[0].todo_id, "1");
        assert!(subs[0].completed);
        assert_eq!(parse_tags(&json!(["dev", {"name": "qa"}])), vec!["dev", "qa"]);
    }

    #[test]
    fn toggle_is_involution_and_targets_only_one_item() {
        let mut items = sample();
        assert!(apply_toggle(&mut items, "a"));
        assert!(items[0].completed);
        assert!(items[1].completed);
        assert_eq!(apply_toggle(&mut items, "missing"), false);
        assert_eq!(open_count(&items), 1);
        assert_eq!(completed_count(&items), 2);
        let toggled = toggle_completed(&items[1]);
        assert!(!toggled.completed);
        assert!(items[1].completed);
    }

    #[test]
    fn edit_updates_title_priority_and_due_date() {
        let mut items = sample();
        assert!(apply_edit(&mut items, "a", "  新标题  ", "low", "2027-01-01").is_ok());
        assert_eq!(items[0].text, "新标题");
        assert_eq!(items[0].priority, "low");
        assert_eq!(items[0].due_date, "2027-01-01");
        assert!(apply_edit(&mut items, "a", "  ", "high", "").is_err());
        assert!(apply_edit(&mut items, "a", "x", "urgent", "").is_err());
        assert!(apply_edit(&mut items, "missing", "x", "high", "").is_err());
    }

    #[test]
    fn filter_by_status_priority_and_tag() {
        let items = sample();
        let all = filter_todos(&items, &TodoFilter::default());
        assert_eq!(all.len(), 3);
        let open_high_dev = filter_todos(&items, &TodoFilter {
            status: StatusFilter::Open,
            priority: Some("high".into()),
            tag: Some("dev".into()),
            search: String::new(),
        });
        assert_eq!(open_high_dev.len(), 2);
        assert_eq!(open_high_dev[0].id, "a");
        assert_eq!(open_high_dev[1].id, "c");
        let done = filter_todos(&items, &TodoFilter { status: StatusFilter::Completed, ..Default::default() });
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].id, "b");
    }

    #[test]
    fn due_today_or_overdue_and_subtask_parent_linkage() {
        let items = sample();
        assert_eq!(due_today_or_overdue_count(&items, "2026-12-28"), 1);
        assert_eq!(items[2].due_date, "2026-12-30", "未来到期不计入");

        let mut subs = vec![
            SubtaskItem { id: "s1".into(), todo_id: "a".into(), text: "x".into(), completed: false },
            SubtaskItem { id: "s2".into(), todo_id: "a".into(), text: "y".into(), completed: true },
        ];
        assert_eq!(should_parent_complete(&subs), Some(false));
        assert!(apply_subtask_toggle(&mut subs, "s1"));
        assert_eq!(should_parent_complete(&subs), Some(true));
        assert_eq!(should_parent_complete(&[]), None, "无子任务不改父任务");
    }

    #[test]
    fn normalize_new_text_trims_and_rejects_blank() {
        assert_eq!(normalize_new_text("  hello  ").as_deref(), Some("hello"));
        assert_eq!(normalize_new_text("   \t\n"), None);
    }

    #[test]
    fn search_sort_and_export_helpers() {
        let items = sample();
        let f = TodoFilter { search: "测试".into(), ..Default::default() };
        assert_eq!(filter_todos(&items, &f).len(), 1);
        let tagf = TodoFilter { search: "dev".into(), ..Default::default() };
        assert_eq!(filter_todos(&items, &tagf).len(), 2, "搜索应匹配标签（对齐原版）");
        let sorted = query_todos(&items, &TodoFilter::default(), TodoSort::DueDate);
        assert_eq!(sorted[0].due_date, "2026-12-28");
        let csv = todos_to_csv(&items);
        assert!(csv.starts_with("\u{feff}id,任务"));
        let md = todos_to_markdown(&items);
        assert!(md.contains("- [x] 跑测试"));
    }

    #[test]
    fn project_grouping_orders_known_projects_then_unknown_then_ungrouped() {
        let projects = parse_projects(&json!([
            {"id": "pa", "name": "运维平台", "color": "#6366f1"},
            {"id": "pb", "name": "商城项目", "color": "#10b981"},
            {"id": "pc", "name": "测试项目", "color": ""}
        ]));
        assert_eq!(projects.len(), 3);
        assert_eq!(projects[2].color, "#6366f1", "缺省颜色兜底");
        let items = parse_todos(&json!([
            {"id": "1", "text": "无项目任务", "projectId": null},
            {"id": "2", "text": "测试组任务", "projectId": "pc"},
            {"id": "3", "text": "未知项目任务", "projectId": "px"},
            {"id": "4", "text": "运维任务1", "projectId": "pa"},
            {"id": "5", "text": "运维任务2", "projectId": "pa"},
            {"id": "6", "text": "商城任务", "projectId": "pb"}
        ])).unwrap();
        assert_eq!(items[3].project_id, "pa");
        assert_eq!(items[0].project_id, "");
        let groups = group_todos_by_project(&items, &projects);
        let names: Vec<&str> = groups.iter().map(|g| g.project_name.as_str()).collect();
        assert_eq!(names, vec!["运维平台", "商城项目", "测试项目", "无项目", "无项目"]);
        assert_eq!(groups[0].todos.len(), 2);
        assert!(groups[0].has_project);
        assert!(groups[4].project_id.is_empty());
        assert!(!groups[4].has_project);
        assert_eq!(groups[3].project_id, "px", "未知项目保留 pid 但按无项目样式");
    }

    #[test]
    fn due_label_formats_today_tomorrow_yesterday_and_overdue() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        assert_eq!(format_due_label("2026-12-30", today).0, "今天");
        assert_eq!(format_due_label("2026-12-31", today), ("明天".into(), false));
        assert_eq!(format_due_label("2026-12-29", today), ("昨天".into(), true));
        assert_eq!(format_due_label("2027-01-05", today), ("1/5".into(), false));
        assert_eq!(format_due_label("", today), (String::new(), false));
    }
}


/// 从 `get_all_todos` 原始 JSON 提取真实存在的 `markdownDescription`（保持 TodoItem 结构不扩张）。
pub fn parse_markdown_descriptions(value: &Value) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    if let Some(arr) = value.as_array() {
        for v in arr {
            let id = str_field(v, "id");
            let md = str_field(v, "markdownDescription");
            if !id.is_empty() && !md.is_empty() {
                out.insert(id, md);
            }
        }
    }
    out
}

pub fn todos_to_json(items: &[TodoItem]) -> String {
    todos_to_json_with_markdown(items, &std::collections::HashMap::new())
}

pub fn todos_to_json_with_markdown(
    items: &[TodoItem],
    markdowns: &std::collections::HashMap<String, String>,
) -> String {
    let arr: Vec<Value> = items
        .iter()
        .map(|t| {
            let md = markdowns.get(&t.id).filter(|s| !s.is_empty());
            json!({
                "id": t.id, "text": t.text, "completed": t.completed,
                "priority": t.priority, "dueDate": t.due_date, "tag": t.tag,
                "createdAt": t.created_at, "description": t.description,
                "markdownDescription": md,
                "orderNum": t.order_num,
                "repeatType": if t.repeat_type.is_empty() { Value::Null } else { Value::String(t.repeat_type.clone()) },
                "repeatInterval": t.repeat_interval,
                "repeatEndDate": if t.repeat_end_date.is_empty() { Value::Null } else { Value::String(t.repeat_end_date.clone()) },
                "projectId": if t.project_id.is_empty() { Value::Null } else { Value::String(t.project_id.clone()) },
            })
        })
        .collect();
    serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".into())
}

/// 批量多选纯逻辑：切换/清空选择、筛选可批量完成/删除的 id。
pub fn toggle_selected(selected: &mut std::collections::HashSet<String>, id: &str) {
    if !selected.remove(id) {
        selected.insert(id.to_string());
    }
}

pub fn prune_selection(items: &[TodoItem], selected: &mut std::collections::HashSet<String>) {
    selected.retain(|id| items.iter().any(|t| &t.id == id));
}

/// 原版 `batchComplete` 只更新选中且尚未完成的任务。
pub fn batch_complete_ids(
    items: &[TodoItem],
    selected: &std::collections::HashSet<String>,
) -> Vec<String> {
    items
        .iter()
        .filter(|t| !t.completed && selected.contains(&t.id))
        .map(|t| t.id.clone())
        .collect()
}

/// 原版 `batchDelete` 删除全部选中任务（包含已完成的）。
pub fn batch_delete_ids(
    items: &[TodoItem],
    selected: &std::collections::HashSet<String>,
) -> Vec<String> {
    items
        .iter()
        .filter(|t| selected.contains(&t.id))
        .map(|t| t.id.clone())
        .collect()
}

pub fn valid_due_date(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    let d = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| format!("截止日期格式应为 YYYY-MM-DD 的真实日期: {}", s))?;
    if d.format("%Y-%m-%d").to_string() != s {
        return Err(format!("截止日期格式应为 YYYY-MM-DD: {}", s));
    }
    Ok(s.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodoForm {
    pub id: String,
    pub text: String,
    pub priority: String,
    pub tag: String,
    pub description: String,
    pub due_date: String,
    pub project_id: String,
}

impl TodoForm {
    pub fn validate(&self) -> Result<(), String> {
        if self.text.trim().is_empty() {
            return Err("任务标题不能为空".into());
        }
        if !matches!(self.priority.as_str(), "high" | "medium" | "low") {
            return Err(format!("非法优先级: {}", self.priority));
        }
        valid_due_date(&self.due_date).map(|_| ())
    }

    pub fn to_add_params(&self) -> Result<Value, String> {
        self.validate()?;
        Ok(json!({
            "text": self.text.trim(), "priority": self.priority,
            "tag": self.tag.trim(), "description": self.description,
            "dueDate": valid_due_date(&self.due_date)?,
            "projectId": if self.project_id.trim().is_empty() { Value::Null } else { json!(self.project_id.trim()) },
        }))
    }

    pub fn to_update_params(&self) -> Result<Value, String> {
        self.validate()?;
        if self.id.is_empty() {
            return Err("编辑任务缺少 id".into());
        }
        Ok(json!({
            "id": self.id, "text": self.text.trim(), "priority": self.priority,
            "tag": self.tag.trim(), "description": self.description,
            "dueDate": valid_due_date(&self.due_date)?,
            // 清空项目时传空串让 core 覆盖旧值（core update_todo 只接受字符串）
            "projectId": self.project_id.trim(),
        }))
    }
}

#[cfg(test)]
mod batch2b_tests {
    use super::*;

    fn t(id: &str, prio: &str, due: &str, created: &str, order: i64) -> TodoItem {
        TodoItem {
            id: id.into(), text: format!("任务{}", id), completed: false,
            priority: prio.into(), due_date: due.into(), tag: "ops".into(),
            created_at: created.into(), description: format!("Deploy Service {}", id),
            order_num: order,
            repeat_type: String::new(), repeat_interval: 1, repeat_end_date: String::new(), project_id: String::new(),
        }
    }

    #[test]
    fn search_description_case_and_sort_edge_cases() {
        let mut items = vec![
            t("a", "low", "", "2026-12-20", 3),
            t("b", "high", "2026-12-30", "2026-12-25", 2),
            t("c", "medium", "2026-12-29", "2026-12-28", 1),
        ];
        let f = TodoFilter { search: "deploy".into(), ..Default::default() };
        assert_eq!(filter_todos(&items, &f).len(), 3, "描述大小写不敏感包含匹配");
        let combo = TodoFilter { status: StatusFilter::Open, priority: Some("high".into()), tag: Some("ops".into()), search: "service b".into() };
        assert_eq!(filter_todos(&items, &combo).len(), 1);
        let by_due = query_todos(&items, &TodoFilter::default(), TodoSort::DueDate);
        assert_eq!(by_due[0].due_date, "2026-12-29");
        assert_eq!(by_due.last().unwrap().due_date, "", "空日期排最后");
        let by_created = query_todos(&items, &TodoFilter::default(), TodoSort::CreatedAt);
        assert_eq!(by_created[0].id, "c");
        let by_def = query_todos(&items, &TodoFilter::default(), TodoSort::Default);
        assert_eq!(by_def[0].id, "c", "默认按 orderNum 升序");
        sort_todos(&mut items, TodoSort::Priority);
        assert_eq!(items[0].priority, "high");
    }

    #[test]
    fn due_date_and_form_and_json_export() {
        assert_eq!(valid_due_date("").unwrap(), "");
        assert_eq!(valid_due_date(" 2028-02-29 ").unwrap(), "2028-02-29");
        assert!(valid_due_date("2026-02-29").is_err(), "非闰年2月29非法");
        assert!(valid_due_date("2026/12/30").is_err());
        let form = TodoForm { id: "x1".into(), text: " 上线演练 ".into(), priority: "high".into(), tag: "release".into(), description: "灰度验证".into(), due_date: "2027-01-05".into(), project_id: "p1".into() };
        assert!(form.validate().is_ok());
        let add = form.to_add_params().unwrap();
        assert_eq!(add["dueDate"], "2027-01-05");
        assert_eq!(add["tag"], "release");
        let upd = form.to_update_params().unwrap();
        assert_eq!(upd["id"], "x1");
        assert!(TodoForm { id: String::new(), ..form.clone() }.to_update_params().is_err());
        let mut bad = form.clone();
        bad.due_date = "not-a-date".into();
        assert!(bad.validate().is_err());

        let items = vec![t("1", "high", "2026-12-30", "2026-12-20", 0)];
        let js: Value = serde_json::from_str(&todos_to_json(&items)).unwrap();
        assert_eq!(js.as_array().unwrap().len(), 1);
        assert_eq!(js[0]["text"], "任务1");
        assert!(todos_to_markdown(&items).contains("- [ ] 任务1"));
    }
}

#[cfg(test)]
mod phase4_tests {
    use super::*;
    use serde_json::json;

    fn t(id: &str, order: i64) -> TodoItem {
        TodoItem {
            id: id.into(), text: format!("任务{}", id), completed: false,
            priority: "medium".into(), due_date: String::new(), tag: String::new(),
            created_at: "2026-12-28".into(), description: String::new(), order_num: order,
            repeat_type: String::new(), repeat_interval: 1, repeat_end_date: String::new(), project_id: String::new(),
        }
    }

    #[test]
    fn repeat_rule_parse_validate_and_core_params() {
        let v = json!([
            {"id": "r1", "text": "每日巡检", "repeatType": "daily", "repeatInterval": 2, "repeatEndDate": "2027-01-01"},
            {"id": "r2", "text": "普通"}
        ]);
        let items = parse_todos(&v).unwrap();
        assert_eq!(items[0].repeat_type, "daily");
        assert_eq!(items[0].repeat_interval, 2);
        assert_eq!(items[0].repeat_end_date, "2027-01-01");
        assert!(items[1].repeat_type.is_empty());
        let rule = RepeatRule { repeat_type: "weekly".into(), interval: 1, end_date: String::new() };
        assert!(rule.validate().is_ok());
        assert_eq!(rule.label(), "每周");
        assert_eq!(rule.to_add_params()["repeatType"], "weekly");
        assert_eq!(RepeatRule::default().to_add_params(), json!({}));
        assert!(RepeatRule { repeat_type: "hourly".into(), ..Default::default() }.validate().is_err());
        assert!(RepeatRule { repeat_type: "daily".into(), interval: 0, ..Default::default() }.validate().is_err());
        assert!(RepeatRule { repeat_type: "daily".into(), interval: 1, end_date: "2026-02-29".into() }.validate().is_err());
    }

    #[test]
    fn reorder_and_move_persist_sequential_order_nums() {
        let items = vec![t("a", 0), t("b", 1), t("c", 2)];
        let after = reorder_todos(&items, "c", "a", false);
        assert_eq!(after.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec!["c", "a", "b"]);
        assert_eq!(after.iter().map(|(_, n)| *n).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(order_items_to_json(&after).len(), 3);
        let down = move_todo_by(&items, "a", 1).unwrap();
        assert_eq!(down.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec!["b", "a", "c"]);
        assert!(move_todo_by(&items, "a", -1).is_none());
        assert!(move_todo_by(&items, "c", 1).is_none());
        assert_eq!(reorder_todos(&items, "missing", "a", false).len(), 3);
    }
}

#[cfg(test)]
mod g12_tests {
    use super::*;
    use std::collections::HashSet;
    use serde_json::json;

    fn mk(id: &str, completed: bool, priority: &str, text: &str) -> TodoItem {
        TodoItem {
            id: id.into(), text: text.into(), completed, priority: priority.into(),
            due_date: "2026-12-30".into(), tag: "ops".into(), created_at: "2026-12-28".into(),
            description: "desc".into(), order_num: 0,
            repeat_type: String::new(), repeat_interval: 1, repeat_end_date: String::new(),
            project_id: String::new(),
        }
    }

    #[test]
    fn parse_keeps_markdown_description() {
        let value = json!([
            {"id": "m1", "text": "md", "markdownDescription": "# 标题\n正文"},
            {"id": "m2", "text": "none", "markdownDescription": null}
        ]);
        let items = parse_todos(&value).unwrap();
        assert_eq!(items.len(), 2);
        let map = parse_markdown_descriptions(&value);
        assert_eq!(map.get("m1").map(String::as_str), Some("# 标题\n正文"));
        assert!(!map.contains_key("m2"));
    }

    #[test]
    fn selection_toggle_prune_and_batch_partition() {
        let mut sel = HashSet::new();
        toggle_selected(&mut sel, "a");
        toggle_selected(&mut sel, "b");
        assert!(sel.contains("a") && sel.contains("b"));
        toggle_selected(&mut sel, "a");
        assert!(!sel.contains("a"));
        let items = vec![
            mk("a", false, "high", "A"),
            mk("b", true, "medium", "B"),
            mk("c", false, "low", "C"),
        ];
        let mut all = HashSet::new();
        all.insert("a".into()); all.insert("b".into()); all.insert("c".into());
        assert_eq!(batch_complete_ids(&items, &all), vec!["a", "c"], "已完成不重复计入");
        assert_eq!(batch_delete_ids(&items, &all), vec!["a", "b", "c"], "删除包含已完成");
        all.insert("missing".into());
        prune_selection(&items, &mut all);
        assert!(!all.contains("missing"));
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn export_json_markdown_word_content_matches_items() {
        let items = vec![
            mk("a", false, "high", "写 <周报> & 部署"),
            mk("b", true, "medium", "跑测试"),
        ];
        let mut md_map = std::collections::HashMap::new();
        md_map.insert("a".to_string(), "## 细节".to_string());
        let js: Value = serde_json::from_str(&todos_to_json_with_markdown(&items, &md_map)).unwrap();
        let arr = js.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["markdownDescription"], "## 细节");
        assert_eq!(arr[1]["markdownDescription"], Value::Null);
        assert_eq!(arr[0]["projectId"], Value::Null);
        assert_eq!(arr[0]["repeatInterval"], 1);

        let md = todos_to_markdown(&items);
        assert_eq!(md, "- [ ] 写 <周报> & 部署  `high`\n- [x] 跑测试");

        let html = todos_to_word_html(&items);
        assert!(html.contains("<td>写 &lt;周报&gt; &amp; 部署</td><td>进行中</td><td>high</td>"));
        assert!(html.contains("<td>跑测试</td><td>已完成</td><td>medium</td>"));
        assert!(html.contains("<h1>任务列表</h1>"));
    }
}
