//! W6 周报/任务报告页：对齐原版 `src/views/weekly/WeeklyReport.vue`
//!（ReportConfig / ReportActions / ReportContent：本周/上周/自定义区间、当前/历史周报、
//! 自动保存、Markdown / Word 导出）与 `src/views/reports/TodoReport.vue`
//!（工作报表：上下周切换、本周工作内容、标签分布、与上周对比、上周完成任务）。
//!
//! 所有数据均来自隔离库真实待办 / 项目记录（core `get_all_todos` / `get_all_projects` /
//! `get_weekly_reports` / `save_weekly_report`），不编造任何业务指标；导出真实落盘到
//! 当前隔离数据目录 `exports/`，失败时如实显示错误。

use std::collections::BTreeSet;

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{
    border_c, card, card_bg, chip_btn, color, is_light_mode, muted_c, page_bg, page_header,
    primary_btn, primary_c, primary_hex, secondary_btn, text_c, tinted,
};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Timelike};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Disableable, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::gpui::relative;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyWindowHandle, Context, ElementId, Hsla, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

const SUCCESS: u32 = 0x10b981;
const DANGER: u32 = 0xf87171;
const WARNING: u32 = 0xf59e0b;
const PRIMARY: u32 = 0x5fc8f5;

/// 语义色随主题适配：浅色主题改用高对比深色前景，避免亮色字在白底上发灰。
fn tone(hex: u32) -> Hsla {
    if is_light_mode() {
        match hex {
            SUCCESS => color(0x047857),
            DANGER => color(0xdc2626),
            WARNING => color(0xb45309),
            PRIMARY => color(0x0369a1),
            _ => color(hex),
        }
    } else {
        color(hex)
    }
}

const UNASSIGNED_NAME: &str = "未分类任务";
const UNTAGGED: &str = "未分类";

/* ─────────────────────────── 纯逻辑结构 ─────────────────────────── */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportKind {
    Weekly,
    TodoReport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeeklyTab {
    Current,
    History,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportTask {
    pub id: String,
    pub text: String,
    pub completed: bool,
    pub priority: String,
    pub tag: String,
    pub project_id: String,
    pub completed_at: String,
    pub updated_at: String,
    pub due_date: String,
    pub created_at: String,
}

impl ReportTask {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let completed = v
            .get("completed")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                v.get("completed")
                    .and_then(Value::as_i64)
                    .map(|n| n != 0)
                    .unwrap_or(false)
            });
        let priority = v
            .get("priority")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("medium")
            .to_string();
        Self {
            id: s("id"),
            text: s("text"),
            completed,
            priority,
            tag: s("tag"),
            project_id: s("projectId"),
            completed_at: s("completedAt"),
            updated_at: s("updatedAt"),
            due_date: s("dueDate"),
            created_at: s("createdAt"),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "text": self.text,
            "completed": self.completed,
            "priority": self.priority,
            "tag": self.tag,
            "projectId": self.project_id,
            "completedAt": self.completed_at,
            "updatedAt": self.updated_at,
            "dueDate": self.due_date,
            "createdAt": self.created_at,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportProject {
    pub id: String,
    pub name: String,
}

impl ReportProject {
    pub fn from_value(v: &Value) -> Self {
        Self {
            id: v.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectStat {
    pub project_id: String,
    pub project_name: String,
    pub days_active: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkGroup {
    pub project_id: String,
    pub project_name: String,
    pub tasks: Vec<ReportTask>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeeklyReportData {
    pub start_date: String,
    pub end_date: String,
    pub completed_count: usize,
    pub completed_tasks: Vec<ReportTask>,
    pub projects: Vec<ReportProject>,
    pub project_stats: Vec<ProjectStat>,
    pub weekly_work: Vec<WorkGroup>,
    pub next_week_plan: Vec<WorkGroup>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodoWeekReport {
    pub offset: i64,
    pub start_date: String,
    pub end_date: String,
    pub label: String,
    pub current_tasks: Vec<ReportTask>,
    pub last_tasks: Vec<ReportTask>,
    pub current_total: usize,
    pub high: usize,
    pub medium: usize,
    pub low: usize,
    pub by_tag: Vec<(String, usize)>,
    pub last_total: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WeeklyHistoryRow {
    id: i64,
    week_start: String,
    week_end: String,
    created_at: String,
}

impl WeeklyHistoryRow {
    fn from_value(v: &Value) -> Option<Self> {
        let id = v
            .get("id")
            .and_then(Value::as_i64)
            .or_else(|| v.get("id").and_then(Value::as_str).and_then(|s| s.parse().ok()))?;
        Some(Self {
            id,
            week_start: v.get("weekStart").and_then(Value::as_str).unwrap_or("").to_string(),
            week_end: v.get("weekEnd").and_then(Value::as_str).unwrap_or("").to_string(),
            created_at: v.get("createdAt").and_then(Value::as_str).unwrap_or("").to_string(),
        })
    }
}

#[derive(Clone, Debug)]
struct HistoryDetail {
    data: Option<WeeklyReportData>,
    raw: String,
    week_start: String,
    week_end: String,
}

/* ─────────────────────────── 日期与统计 ─────────────────────────── */

fn parse_ymd(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

fn date_of_local(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Local).date_naive());
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d);
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, fmt) {
            return Some(ndt.date());
        }
    }
    None
}

/// 对齐原版 `formatDate`：`toLocaleDateString('zh-CN')` -> `2026/10/12`（月/日不补零）。
fn format_cn_date(v: &str) -> String {
    let v = v.trim();
    if v.is_empty() {
        return String::new();
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(v) {
        let l = dt.with_timezone(&Local);
        return format!("{}/{}/{}", l.year(), l.month(), l.day());
    }
    if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        return format!("{}/{}/{}", d.year(), d.month(), d.day());
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(v, fmt) {
            return format!("{}/{}/{}", ndt.year(), ndt.month(), ndt.day());
        }
    }
    v.to_string()
}

fn format_cn_datetime(v: &str) -> String {
    let v = v.trim();
    if v.is_empty() {
        return String::new();
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(v) {
        let l = dt.with_timezone(&Local);
        return format!(
            "{}/{}/{} {:02}:{:02}:{:02}",
            l.year(), l.month(), l.day(), l.hour(), l.minute(), l.second()
        );
    }
    v.to_string()
}

fn format_cn_naive(d: NaiveDate) -> String {
    format!("{}/{}/{}", d.year(), d.month(), d.day())
}

fn format_md_day(d: NaiveDate) -> String {
    format!("{}/{}", d.month(), d.day())
}

/// 原版 `fileDate`：显示日期把 `/` 换成 `-`，避免导出文件名含路径分隔符。
fn file_date(v: &str) -> String {
    format_cn_date(v).replace('/', "-")
}

fn export_filename(base: &str, start: &str, end: &str, ext: &str) -> String {
    format!("{}_{}_{}.{}", base, file_date(start), file_date(end), ext)
}

/// 原版 WeeklyReport `calculateDateRange` 的周一 ~ 周日区间（本地日期）。
fn week_bounds_monday(offset_weeks: i64, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let dow = today.weekday().num_days_from_monday() as i64;
    let start = today - Duration::days(dow) + Duration::days(offset_weeks * 7);
    (start, start + Duration::days(6))
}

/// 原版 TodoReport `getWeekRange` 的周日 ~ 周六区间（本地日期，offset 可正可负）。
fn week_bounds_sunday(offset_weeks: i64, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let dow = today.weekday().num_days_from_sunday() as i64;
    let start = today - Duration::days(dow) + Duration::days(offset_weeks * 7);
    (start, start + Duration::days(6))
}

fn project_name_for(projects: &[ReportProject], pid: &str) -> String {
    projects
        .iter()
        .find(|p| p.id == pid)
        .map(|p| p.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| UNASSIGNED_NAME.to_string())
}

fn group_for<'a>(groups: &'a mut Vec<WorkGroup>, pid: &str, projects: &[ReportProject]) -> &'a mut WorkGroup {
    if let Some(idx) = groups.iter().position(|g| g.project_id == pid) {
        return &mut groups[idx];
    }
    groups.push(WorkGroup {
        project_id: pid.to_string(),
        project_name: project_name_for(projects, pid),
        tasks: Vec::new(),
    });
    let last = groups.len() - 1;
    &mut groups[last]
}

/// 按原版 WeeklyReport.vue `generateReport` 构建周报：完成/进行中任务按周期过滤，
/// 项目统计按“不同日期数”累计，下周计划取 [end, end+7] 内到期的未完成任务。
pub fn build_weekly_report(
    tasks: &[ReportTask],
    projects: Vec<ReportProject>,
    start: NaiveDate,
    end: NaiveDate,
) -> WeeklyReportData {
    let completed: Vec<ReportTask> = tasks
        .iter()
        .filter(|t| {
            t.completed
                && date_of_local(&t.completed_at)
                    .map(|d| d >= start && d <= end)
                    .unwrap_or(false)
        })
        .cloned()
        .collect();
    let active: Vec<ReportTask> = tasks
        .iter()
        .filter(|t| {
            !t.completed
                && date_of_local(&t.updated_at)
                    .map(|d| d >= start && d <= end)
                    .unwrap_or(false)
        })
        .cloned()
        .collect();
    let next_plan: Vec<ReportTask> = tasks
        .iter()
        .filter(|t| {
            if t.completed {
                return false;
            }
            let Some(d) = date_of_local(&t.due_date) else {
                return false;
            };
            d > end && d <= end + Duration::days(7)
        })
        .cloned()
        .collect();

    let mut day_sets: Vec<(String, BTreeSet<NaiveDate>)> = Vec::new();
    let mut weekly_work: Vec<WorkGroup> = Vec::new();
    for t in completed.iter().chain(active.iter()) {
        let pid = if t.project_id.trim().is_empty() {
            "unassigned".to_string()
        } else {
            t.project_id.clone()
        };
        let day = if t.completed {
            date_of_local(&t.completed_at)
        } else {
            date_of_local(&t.updated_at)
        };
        if let Some((_, set)) = day_sets.iter_mut().find(|(p, _)| *p == pid) {
            if let Some(d) = day {
                set.insert(d);
            }
        } else {
            let mut set = BTreeSet::new();
            if let Some(d) = day {
                set.insert(d);
            }
            day_sets.push((pid.clone(), set));
        }
        group_for(&mut weekly_work, &pid, &projects).tasks.push(t.clone());
    }
    let project_stats: Vec<ProjectStat> = day_sets
        .into_iter()
        .map(|(pid, set)| ProjectStat {
            project_name: project_name_for(&projects, &pid),
            project_id: pid,
            days_active: set.len(),
        })
        .collect();

    let mut next_week_plan: Vec<WorkGroup> = Vec::new();
    for t in &next_plan {
        let pid = if t.project_id.trim().is_empty() {
            "unassigned".to_string()
        } else {
            t.project_id.clone()
        };
        group_for(&mut next_week_plan, &pid, &projects).tasks.push(t.clone());
    }

    WeeklyReportData {
        start_date: start.format("%Y-%m-%d").to_string(),
        end_date: end.format("%Y-%m-%d").to_string(),
        completed_count: completed.len(),
        completed_tasks: completed,
        projects,
        project_stats,
        weekly_work,
        next_week_plan,
    }
}

fn collect_completed_in_range(tasks: &[ReportTask], start: NaiveDate, end: NaiveDate) -> Vec<ReportTask> {
    tasks
        .iter()
        .filter(|t| {
            if !t.completed {
                return false;
            }
            let ts = if !t.completed_at.is_empty() { &t.completed_at } else { &t.updated_at };
            date_of_local(ts).map(|d| d >= start && d <= end).unwrap_or(false)
        })
        .cloned()
        .collect()
}

/// 按原版 TodoReport.vue 计算当前周/上周任务与统计（标签分布、上下周对比）。
pub fn compute_todo_report(tasks: &[ReportTask], offset: i64, today: NaiveDate) -> TodoWeekReport {
    let (start, end) = week_bounds_sunday(offset, today);
    let (prev_start, prev_end) = week_bounds_sunday(offset - 1, today);
    let current_tasks = collect_completed_in_range(tasks, start, end);
    let last_tasks = collect_completed_in_range(tasks, prev_start, prev_end);
    let mut high = 0usize;
    let mut medium = 0usize;
    let mut low = 0usize;
    let mut by_tag: Vec<(String, usize)> = Vec::new();
    for t in &current_tasks {
        match t.priority.as_str() {
            "high" => high += 1,
            "low" => low += 1,
            _ => medium += 1,
        }
        let tag = if t.tag.trim().is_empty() { UNTAGGED } else { t.tag.as_str() };
        if let Some((_, c)) = by_tag.iter_mut().find(|(n, _)| n == tag) {
            *c += 1;
        } else {
            by_tag.push((tag.to_string(), 1));
        }
    }
    let range_text = format!("{} - {}", format_md_day(start), format_md_day(end));
    let label = if offset == 0 {
        format!("本周 ({})", range_text)
    } else if offset == -1 {
        format!("上周 ({})", range_text)
    } else {
        range_text
    };
    TodoWeekReport {
        offset,
        start_date: start.format("%Y-%m-%d").to_string(),
        end_date: end.format("%Y-%m-%d").to_string(),
        label,
        current_total: current_tasks.len(),
        last_total: last_tasks.len(),
        current_tasks,
        last_tasks,
        high,
        medium,
        low,
        by_tag,
    }
}

/// 原版 WeeklyReport `exportMarkdown` 同款 Markdown。
pub fn weekly_markdown(data: &WeeklyReportData) -> String {
    let mut markdown = String::from("# 周报\n\n");
    markdown.push_str(&format!(
        "**时间范围**: {} 至 {}\n\n",
        format_cn_date(&data.start_date),
        format_cn_date(&data.end_date)
    ));
    markdown.push_str("## 项目统计表\n\n| 项目 | 耗时天数 |\n| --- | --- |\n");
    for stat in &data.project_stats {
        markdown.push_str(&format!("| {} | {} |\n", stat.project_name, stat.days_active));
    }
    markdown.push_str("\n## 本周工作总结\n\n");
    for group in &data.weekly_work {
        markdown.push_str(&format!("### {}\n\n", group.project_name));
        for task in &group.tasks {
            markdown.push_str(&format!("- {}\n", task.text));
        }
        markdown.push('\n');
    }
    markdown.push_str("## 下周工作计划\n\n");
    for group in &data.next_week_plan {
        markdown.push_str(&format!("### {}\n\n", group.project_name));
        for task in &group.tasks {
            markdown.push_str(&format!("- {}\n", task.text));
        }
        markdown.push('\n');
    }
    markdown
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 原版 WeeklyReport `exportWord`：前端生成 HTML 包装的 `.doc`（Word 可直接打开）。
pub fn weekly_word_html(data: &WeeklyReportData) -> String {
    let mut rows = String::new();
    for stat in &data.project_stats {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td></tr>",
            esc_html(&stat.project_name),
            stat.days_active
        ));
    }
    let mut work_html = String::new();
    for group in &data.weekly_work {
        work_html.push_str(&format!("<h3>{}</h3><ul>", esc_html(&group.project_name)));
        for task in &group.tasks {
            work_html.push_str(&format!("<li>{}</li>", esc_html(&task.text)));
        }
        work_html.push_str("</ul>");
    }
    let mut plan_html = String::new();
    for group in &data.next_week_plan {
        plan_html.push_str(&format!("<h3>{}</h3><ul>", esc_html(&group.project_name)));
        for task in &group.tasks {
            plan_html.push_str(&format!("<li>{}</li>", esc_html(&task.text)));
        }
        plan_html.push_str("</ul>");
    }
    format!(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:w=\"urn:schemas-microsoft-com:office:word\"><head><meta charset=\"utf-8\"><title>周报</title></head><body><h1>周报</h1><p><b>时间范围</b>: {} 至 {}</p><h2>项目统计表</h2><table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><tr><th>项目</th><th>耗时天数</th></tr>{}</table><h2>本周工作总结</h2>{}<h2>下周工作计划</h2>{}</body></html>",
        esc_html(&format_cn_date(&data.start_date)),
        esc_html(&format_cn_date(&data.end_date)),
        rows,
        work_html,
        plan_html
    )
}

/// 任务报告 Markdown（复制/导出用，结构对应原版 TodoReport 页面区块）。
pub fn todo_report_markdown(r: &TodoWeekReport) -> String {
    let mut md = String::from("# 工作报表\n\n");
    md.push_str(&format!(
        "**统计周期**: {}（{} ~ {}）\n\n",
        r.label,
        format_cn_date(&r.start_date),
        format_cn_date(&r.end_date)
    ));
    md.push_str("## 本周工作内容\n\n");
    md.push_str(&format!("- 完成任务数: {}\n", r.current_total));
    md.push_str(&format!("- 高优先级: {}\n", r.high));
    md.push_str(&format!("- 中优先级: {}\n", r.medium));
    md.push_str(&format!("- 低优先级: {}\n\n", r.low));
    md.push_str("### 本周完成任务\n\n");
    if r.current_tasks.is_empty() {
        md.push_str("- 本周暂无完成任务\n");
    } else {
        for t in &r.current_tasks {
            let ts = if !t.completed_at.is_empty() { &t.completed_at } else { &t.updated_at };
            let day = date_of_local(ts).map(format_md_day).unwrap_or_default();
            md.push_str(&format!("- [{}] {}\n", day, t.text));
        }
    }
    md.push_str("\n## 标签分布\n\n");
    if r.by_tag.is_empty() {
        md.push_str("- 暂无标签数据\n");
    } else {
        for (tag, count) in &r.by_tag {
            let pct = if r.current_total > 0 { (*count * 100) / r.current_total } else { 0 };
            md.push_str(&format!("- {}: {}（{}%）\n", tag, count, pct));
        }
    }
    let change = r.current_total as i64 - r.last_total as i64;
    let change_text = if change > 0 { format!("+{}", change) } else { change.to_string() };
    md.push_str("\n## 与上周对比\n\n");
    md.push_str(&format!("- 本周完成: {}\n", r.current_total));
    md.push_str(&format!("- 上周完成: {}\n", r.last_total));
    md.push_str(&format!("- 变化: {}\n\n", change_text));
    md.push_str("### 上周完成任务\n\n");
    if r.last_tasks.is_empty() {
        md.push_str("- 上周暂无完成任务\n");
    } else {
        for t in &r.last_tasks {
            let ts = if !t.completed_at.is_empty() { &t.completed_at } else { &t.updated_at };
            let day = date_of_local(ts).map(format_md_day).unwrap_or_default();
            md.push_str(&format!("- [{}] {}\n", day, t.text));
        }
    }
    md
}

pub fn todo_report_word_html(r: &TodoWeekReport) -> String {
    let mut tasks = String::new();
    if r.current_tasks.is_empty() {
        tasks.push_str("<p>本周暂无完成任务</p>");
    } else {
        tasks.push_str("<ul>");
        for t in &r.current_tasks {
            let ts = if !t.completed_at.is_empty() { &t.completed_at } else { &t.updated_at };
            let day = date_of_local(ts).map(format_md_day).unwrap_or_default();
            tasks.push_str(&format!("<li>[{}] {}</li>", esc_html(&day), esc_html(&t.text)));
        }
        tasks.push_str("</ul>");
    }
    let mut tags = String::new();
    if r.by_tag.is_empty() {
        tags.push_str("<p>暂无标签数据</p>");
    } else {
        tags.push_str("<ul>");
        for (tag, count) in &r.by_tag {
            tags.push_str(&format!("<li>{}: {}</li>", esc_html(tag), count));
        }
        tags.push_str("</ul>");
    }
    let mut last = String::new();
    if r.last_tasks.is_empty() {
        last.push_str("<p>上周暂无完成任务</p>");
    } else {
        last.push_str("<ul>");
        for t in &r.last_tasks {
            let ts = if !t.completed_at.is_empty() { &t.completed_at } else { &t.updated_at };
            let day = date_of_local(ts).map(format_md_day).unwrap_or_default();
            last.push_str(&format!("<li>[{}] {}</li>", esc_html(&day), esc_html(&t.text)));
        }
        last.push_str("</ul>");
    }
    let change = r.current_total as i64 - r.last_total as i64;
    let change_text = if change > 0 { format!("+{}", change) } else { change.to_string() };
    format!(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:w=\"urn:schemas-microsoft-com:office:word\"><head><meta charset=\"utf-8\"><title>工作报表</title></head><body><h1>工作报表</h1><p><b>统计周期</b>: {}（{} ~ {}）</p><h2>本周工作内容</h2><p>完成任务数: {} / 高优先级: {} / 中优先级: {} / 低优先级: {}</p><h3>本周完成任务</h3>{}<h2>标签分布</h2>{}<h2>与上周对比</h2><p>本周完成: {} / 上周完成: {} / 变化: {}</p><h3>上周完成任务</h3>{}</body></html>",
        esc_html(&r.label),
        esc_html(&format_cn_date(&r.start_date)),
        esc_html(&format_cn_date(&r.end_date)),
        r.current_total, r.high, r.medium, r.low,
        tasks, tags, r.current_total, r.last_total, esc_html(&change_text), last
    )
}

fn groups_to_json(groups: &[WorkGroup]) -> Value {
    let mut map = serde_json::Map::new();
    for g in groups {
        let arr: Vec<Value> = g.tasks.iter().map(ReportTask::to_json).collect();
        map.insert(g.project_id.clone(), Value::Array(arr));
    }
    Value::Object(map)
}

fn report_content_json(d: &WeeklyReportData) -> String {
    let completed: Vec<Value> = d.completed_tasks.iter().map(ReportTask::to_json).collect();
    let projects: Vec<Value> = d
        .projects
        .iter()
        .map(|p| json!({"id": p.id, "name": p.name}))
        .collect();
    let stats: Vec<Value> = d
        .project_stats
        .iter()
        .map(|s| json!({"projectId": s.project_id, "daysActive": s.days_active}))
        .collect();
    json!({
        "startDate": d.start_date,
        "endDate": d.end_date,
        "completedTasks": completed,
        "projects": projects,
        "projectStats": stats,
        "weeklyWork": groups_to_json(&d.weekly_work),
        "nextWeekPlan": groups_to_json(&d.next_week_plan),
        "gitCommits": [],
    })
    .to_string()
}

/// 解析历史周报 content（原版保存的是 reportData 的 JSON；老数据/纯文本会解析失败以便降级展示）。
fn parse_report_content(raw: &str) -> Result<WeeklyReportData, String> {
    let value: Value = serde_json::from_str(raw).map_err(|e| format!("解析周报内容失败: {}", e))?;
    let obj = value.as_object().ok_or_else(|| "周报内容不是 JSON 对象".to_string())?;
    let start = obj.get("startDate").and_then(Value::as_str).unwrap_or("").to_string();
    let end = obj.get("endDate").and_then(Value::as_str).unwrap_or("").to_string();
    if start.is_empty() || end.is_empty() {
        return Err("周报内容缺少 startDate/endDate".to_string());
    }
    let completed_tasks: Vec<ReportTask> = obj
        .get("completedTasks")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(ReportTask::from_value).collect())
        .unwrap_or_default();
    let projects: Vec<ReportProject> = obj
        .get("projects")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(ReportProject::from_value).collect())
        .unwrap_or_default();
    let project_stats: Vec<ProjectStat> = obj
        .get("projectStats")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|v| {
                    let pid = v.get("projectId").and_then(Value::as_str).unwrap_or("").to_string();
                    let days = v
                        .get("daysActive")
                        .and_then(Value::as_u64)
                        .or_else(|| v.get("daysActive").and_then(Value::as_i64).map(|n| n.max(0) as u64))
                        .unwrap_or(0) as usize;
                    ProjectStat {
                        project_name: project_name_for(&projects, &pid),
                        project_id: pid,
                        days_active: days,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let parse_groups = |key: &str| -> Vec<WorkGroup> {
        obj.get(key)
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(pid, v)| WorkGroup {
                        project_id: pid.clone(),
                        project_name: project_name_for(&projects, pid),
                        tasks: v
                            .as_array()
                            .map(|a| a.iter().map(ReportTask::from_value).collect())
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let weekly_work = parse_groups("weeklyWork");
    let next_week_plan = parse_groups("nextWeekPlan");
    Ok(WeeklyReportData {
        start_date: start,
        end_date: end,
        completed_count: completed_tasks.len(),
        completed_tasks,
        projects,
        project_stats,
        weekly_work,
        next_week_plan,
    })
}

/* ─────────────────────────── 页面实体 ─────────────────────────── */

pub struct WeeklyView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    kind: ReportKind,
    weekly_tab: WeeklyTab,
    /// 周报时间范围：thisWeek / lastWeek / custom（对齐 ReportConfig.vue 下拉）
    weekly_range: String,
    weekly_offset: i64,
    custom_start: String,
    custom_end: String,
    f_custom_start: gpui_kit::Entity<InputState>,
    f_custom_end: gpui_kit::Entity<InputState>,
    d_range: Dropdown,
    needs_dropdown_sync: bool,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    /// 任务报告周偏移：0=本周，-1=上周，+1=下周（对齐 TodoReport weekOffset）
    report_offset: i64,
    report_data: Option<WeeklyReportData>,
    history: Vec<WeeklyHistoryRow>,
    history_loading: bool,
    history_detail: Option<HistoryDetail>,
    selected_history_id: Option<i64>,
    report_todos: Vec<ReportTask>,
    todo_loaded: bool,
    loading: bool,
    status: String,
    seq: u64,
    history_seq: u64,
}

impl WeeklyView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let today = Local::now().date_naive();
        let (start, end) = week_bounds_monday(0, today);
        let custom_start = start.format("%Y-%m-%d").to_string();
        let custom_end = end.format("%Y-%m-%d").to_string();
        let f_custom_start = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("YYYY-MM-DD")
                .default_value(custom_start.clone())
        });
        let f_custom_end = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("YYYY-MM-DD")
                .default_value(custom_end.clone())
        });
        let d_range = Dropdown::new(vec!["本周".to_string()], Some(0), window, cx);

        let mut view = Self {
            bridge,
            window: window.window_handle(),
            kind: ReportKind::Weekly,
            weekly_tab: WeeklyTab::Current,
            weekly_range: "thisWeek".into(),
            weekly_offset: 0,
            custom_start,
            custom_end,
            f_custom_start,
            f_custom_end,
            d_range,
            needs_dropdown_sync: true,
            pending_inputs: Vec::new(),
            report_offset: 0,
            report_data: None,
            history: Vec::new(),
            history_loading: false,
            history_detail: None,
            selected_history_id: None,
            report_todos: Vec::new(),
            todo_loaded: false,
            loading: false,
            status: "正在聚合隔离库真实数据…".into(),
            seq: 0,
            history_seq: 0,
        };

        cx.subscribe(&view.f_custom_start, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.custom_start = this.f_custom_start.read(cx).value().to_string();
                if this.kind == ReportKind::Weekly && this.weekly_range == "custom" {
                    this.on_custom_dates_changed(cx);
                }
            }
        })
        .detach();
        cx.subscribe(&view.f_custom_end, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.custom_end = this.f_custom_end.read(cx).value().to_string();
                if this.kind == ReportKind::Weekly && this.weekly_range == "custom" {
                    this.on_custom_dates_changed(cx);
                }
            }
        })
        .detach();

        view.sync_dropdowns(window, cx);
        view
    }

    fn queue_input(&mut self, input: &gpui_kit::Entity<InputState>, value: &str) {
        self.pending_inputs.push((input.clone(), value.to_string()));
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = false;
        let opts = vec!["本周".to_string(), "上周".to_string(), "自定义".to_string()];
        let sel = match self.weekly_range.as_str() {
            "lastWeek" => 1,
            "custom" => 2,
            _ => 0,
        };
        self.d_range = Dropdown::new(opts, Some(sel), window, cx);
        on_select_confirm(&self.d_range.state, cx, |v, sel, cx| {
            let Some(label) = sel else { return };
            let today = Local::now().date_naive();
            match label.as_str() {
                "上周" => {
                    v.weekly_range = "lastWeek".into();
                    v.weekly_offset = -1;
                    let (s, e) = week_bounds_monday(-1, today);
                    v.custom_start = s.format("%Y-%m-%d").to_string();
                    v.custom_end = e.format("%Y-%m-%d").to_string();
                    let val = v.custom_start.clone();
                    let inp = v.f_custom_start.clone();
                    v.queue_input(&inp, &val);
                    let val = v.custom_end.clone();
                    let inp = v.f_custom_end.clone();
                    v.queue_input(&inp, &val);
                    v.needs_dropdown_sync = true;
                    v.generate_weekly(cx);
                }
                "自定义" => {
                    v.weekly_range = "custom".into();
                    v.weekly_offset = 0;
                    if parse_ymd(&v.custom_start).is_none() || parse_ymd(&v.custom_end).is_none() {
                        let (s, e) = week_bounds_monday(0, today);
                        v.custom_start = s.format("%Y-%m-%d").to_string();
                        v.custom_end = e.format("%Y-%m-%d").to_string();
                        let val = v.custom_start.clone();
                        let inp = v.f_custom_start.clone();
                        v.queue_input(&inp, &val);
                        let val = v.custom_end.clone();
                        let inp = v.f_custom_end.clone();
                        v.queue_input(&inp, &val);
                    }
                    v.needs_dropdown_sync = true;
                    v.status = format!(
                        "自定义区间 {} ~ {}：可修改起止日期或点击「自动生成」",
                        v.custom_start, v.custom_end
                    );
                    cx.notify();
                }
                _ => {
                    v.weekly_range = "thisWeek".into();
                    v.weekly_offset = 0;
                    let (s, e) = week_bounds_monday(0, today);
                    v.custom_start = s.format("%Y-%m-%d").to_string();
                    v.custom_end = e.format("%Y-%m-%d").to_string();
                    let val = v.custom_start.clone();
                    let inp = v.f_custom_start.clone();
                    v.queue_input(&inp, &val);
                    let val = v.custom_end.clone();
                    let inp = v.f_custom_end.clone();
                    v.queue_input(&inp, &val);
                    v.needs_dropdown_sync = true;
                    v.generate_weekly(cx);
                }
            }
        });
    }

    fn effective_weekly_dates(&self, today: NaiveDate) -> (Option<NaiveDate>, Option<NaiveDate>) {
        match self.weekly_range.as_str() {
            "custom" => (parse_ymd(&self.custom_start), parse_ymd(&self.custom_end)),
            "lastWeek" => {
                let (s, e) = week_bounds_monday(-1, today);
                (Some(s), Some(e))
            }
            _ => {
                let (s, e) = week_bounds_monday(0, today);
                (Some(s), Some(e))
            }
        }
    }

    fn on_custom_dates_changed(&mut self, cx: &mut Context<Self>) {
        let s = parse_ymd(&self.custom_start);
        let e = parse_ymd(&self.custom_end);
        match (s, e) {
            (Some(s), Some(e)) if s <= e => {
                self.weekly_range = "custom".into();
                self.weekly_offset = 0;
                self.generate_weekly(cx);
            }
            (Some(_), Some(_)) => {
                // 实时输入过程中出现无效组合时，取消在途请求并清掉旧周期数据，避免「工具栏显示无效日期、
                // 内容却仍显示上一段有效范围」的假刷新（实测 2026-02-30 输入到前缀 2026-02-3 时会触发）。
                self.seq = self.seq.wrapping_add(1);
                self.loading = false;
                self.report_data = None;
                self.status = "开始日期不能晚于结束日期".into();
                cx.notify();
            }
            _ => {
                if !self.custom_start.trim().is_empty() && !self.custom_end.trim().is_empty() {
                    self.seq = self.seq.wrapping_add(1);
                    self.loading = false;
                    self.report_data = None;
                    self.status = "自定义日期格式应为 YYYY-MM-DD（如 2026-12-28）".into();
                    cx.notify();
                }
            }
        }
    }

    fn apply_weekly_dates(&mut self, ns: NaiveDate, ne: NaiveDate, today: NaiveDate, cx: &mut Context<Self>) {
        let (cs, ce) = week_bounds_monday(0, today);
        let (ls, le) = week_bounds_monday(-1, today);
        if (ns, ne) == (cs, ce) {
            self.weekly_range = "thisWeek".into();
            self.weekly_offset = 0;
        } else if (ns, ne) == (ls, le) {
            self.weekly_range = "lastWeek".into();
            self.weekly_offset = -1;
        } else {
            self.weekly_range = "custom".into();
            self.weekly_offset = 0;
        }
        self.custom_start = ns.format("%Y-%m-%d").to_string();
        self.custom_end = ne.format("%Y-%m-%d").to_string();
        let val = self.custom_start.clone();
        let inp = self.f_custom_start.clone();
        self.queue_input(&inp, &val);
        let val = self.custom_end.clone();
        let inp = self.f_custom_end.clone();
        self.queue_input(&inp, &val);
        self.needs_dropdown_sync = true;
        self.generate_weekly(cx);
    }

    fn weekly_shift(&mut self, delta: i64, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let (s, e) = self.effective_weekly_dates(today);
        let (ns, ne) = match (s, e) {
            (Some(s), Some(e)) => (
                s + Duration::days(delta * 7),
                e + Duration::days(delta * 7),
            ),
            _ => week_bounds_monday(delta, today),
        };
        self.apply_weekly_dates(ns, ne, today, cx);
    }

    pub fn generate_weekly(&mut self, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let (start, end) = match self.weekly_range.as_str() {
            "custom" => match (parse_ymd(&self.custom_start), parse_ymd(&self.custom_end)) {
                (Some(s), Some(e)) if s <= e => (s, e),
                (Some(_), Some(_)) => {
                    self.loading = false;
                    self.status = "开始日期不能晚于结束日期".into();
                    cx.notify();
                    return;
                }
                _ => {
                    self.loading = false;
                    self.status = "自定义区间格式应为 YYYY-MM-DD（如 2026-12-28）".into();
                    cx.notify();
                    return;
                }
            },
            "lastWeek" => week_bounds_monday(-1, today),
            _ => week_bounds_monday(self.weekly_offset, today),
        };
        let start_s = start.format("%Y-%m-%d").to_string();
        let end_s = end.format("%Y-%m-%d").to_string();
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        self.loading = true;
        self.status = format!("正在聚合隔离库真实数据（{} ~ {}）…", start_s, end_s);
        cx.notify();

        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let todos = core.get_all_todos().await?;
                let projects = core.get_all_projects(true).await?;
                let tasks: Vec<ReportTask> = todos
                    .as_array()
                    .map(|a| a.iter().map(ReportTask::from_value).collect())
                    .unwrap_or_default();
                let projs: Vec<ReportProject> = projects
                    .as_array()
                    .map(|a| a.iter().map(ReportProject::from_value).collect())
                    .unwrap_or_default();
                Ok((tasks, projs))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if this.seq != seq {
                        return;
                    }
                    this.loading = false;
                    match res {
                        Ok((tasks, projs)) => {
                            let data = build_weekly_report(&tasks, projs, start, end);
                            this.status = format!(
                                "周期 {} ~ {} · 完成任务 {} 项 · 涉及项目 {} 个（隔离库真实数据）",
                                data.start_date,
                                data.end_date,
                                data.completed_count,
                                data.projects.len()
                            );
                            this.report_data = Some(data.clone());
                            this.save_weekly_report(data, seq, cx);
                        }
                        Err(e) => {
                            this.status = format!("加载周报数据失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn save_weekly_report(&mut self, data: WeeklyReportData, seq: u64, cx: &mut Context<Self>) {
        let content = report_content_json(&data);
        let params = json!({
            "weekStart": data.start_date,
            "weekEnd": data.end_date,
            "content": content,
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.save_weekly_report(params).await.map(|_| ()) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if this.seq != seq {
                        return;
                    }
                    match res {
                        Ok(_) => {
                            if !this.status.contains("已自动保存") {
                                this.status.push_str(" · 已自动保存到周报历史");
                            }
                        }
                        Err(e) => {
                            this.status = format!("{}（自动保存失败: {}）", this.status, e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn reload_todo_report(&mut self, cx: &mut Context<Self>) {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        self.loading = true;
        self.status = "正在加载隔离库任务数据…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.get_all_todos().await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if this.seq != seq {
                        return;
                    }
                    this.loading = false;
                    match res {
                        Ok(v) => {
                            this.report_todos = v
                                .as_array()
                                .map(|a| a.iter().map(ReportTask::from_value).collect())
                                .unwrap_or_default();
                            this.todo_loaded = true;
                            let r = compute_todo_report(
                                &this.report_todos,
                                this.report_offset,
                                Local::now().date_naive(),
                            );
                            this.status = format!(
                                "{} · 本周完成任务 {} 项（隔离库真实数据）",
                                r.label, r.current_total
                            );
                        }
                        Err(e) => {
                            this.status = format!("加载任务数据失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        match self.kind {
            ReportKind::Weekly => {
                if self.weekly_tab == WeeklyTab::History {
                    self.load_history(cx);
                } else {
                    self.generate_weekly(cx);
                }
            }
            ReportKind::TodoReport => self.reload_todo_report(cx),
        }
    }

    fn set_kind(&mut self, kind: ReportKind, cx: &mut Context<Self>) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        if kind == ReportKind::TodoReport {
            self.weekly_tab = WeeklyTab::Current;
            self.reload_todo_report(cx);
        } else {
            self.generate_weekly(cx);
        }
    }

    fn set_weekly_tab(&mut self, tab: WeeklyTab, cx: &mut Context<Self>) {
        self.weekly_tab = tab;
        match tab {
            WeeklyTab::History => {
                self.history_detail = None;
                self.selected_history_id = None;
                self.load_history(cx);
            }
            WeeklyTab::Current => cx.notify(),
        }
    }

    fn load_history(&mut self, cx: &mut Context<Self>) {
        self.history_seq = self.history_seq.wrapping_add(1);
        let seq = self.history_seq;
        self.history_loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.get_weekly_reports(50).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if this.history_seq != seq {
                        return;
                    }
                    this.history_loading = false;
                    match res {
                        Ok(v) => {
                            this.history = v
                                .as_array()
                                .map(|a| a.iter().filter_map(WeeklyHistoryRow::from_value).collect())
                                .unwrap_or_default();
                            this.status = format!("历史周报 {} 条（隔离库 weekly_reports）", this.history.len());
                        }
                        Err(e) => {
                            this.status = format!("加载历史周报失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn load_history_report(&mut self, id: i64, cx: &mut Context<Self>) {
        self.selected_history_id = Some(id);
        self.status = format!("正在加载周报 #{}…", id);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.get_weekly_report(id).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let week_start = v.get("weekStart").and_then(Value::as_str).unwrap_or("").to_string();
                            let week_end = v.get("weekEnd").and_then(Value::as_str).unwrap_or("").to_string();
                            let raw = v.get("content").and_then(Value::as_str).unwrap_or("").to_string();
                            match parse_report_content(&raw) {
                                Ok(data) => {
                                    this.status = format!(
                                        "已加载周报详情 {} ~ {}（隔离库周报 #{}）",
                                        format_cn_date(&data.start_date),
                                        format_cn_date(&data.end_date),
                                        id
                                    );
                                    this.history_detail = Some(HistoryDetail {
                                        data: Some(data),
                                        raw,
                                        week_start,
                                        week_end,
                                    });
                                }
                                Err(e) => {
                                    this.status = format!("周报 #{} 内容为原始/旧格式：{}", id, e);
                                    this.history_detail = Some(HistoryDetail {
                                        data: None,
                                        raw,
                                        week_start,
                                        week_end,
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            this.status = format!("加载周报详情失败: {}", e);
                            this.selected_history_id = None;
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn restore_history(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.history_detail.clone() else { return };
        let Some(data) = detail.data else {
            self.status = "该历史周报不是结构化数据，无法恢复到当前视图".into();
            cx.notify();
            return;
        };
        // 同步工具栏时间范围显示与恢复的周报保持一致，避免「摘要显示 1/4~1/10、工具栏仍显示本周」的错位。
        if let (Some(s), Some(e)) = (parse_ymd(&data.start_date), parse_ymd(&data.end_date)) {
            let today = Local::now().date_naive();
            let (cs, ce) = week_bounds_monday(0, today);
            let (ls, le) = week_bounds_monday(-1, today);
            if (s, e) == (cs, ce) {
                self.weekly_range = "thisWeek".into();
                self.weekly_offset = 0;
            } else if (s, e) == (ls, le) {
                self.weekly_range = "lastWeek".into();
                self.weekly_offset = -1;
            } else {
                self.weekly_range = "custom".into();
                self.weekly_offset = 0;
                self.custom_start = s.format("%Y-%m-%d").to_string();
                self.custom_end = e.format("%Y-%m-%d").to_string();
                let val = self.custom_start.clone();
                let inp = self.f_custom_start.clone();
                self.queue_input(&inp, &val);
                let val = self.custom_end.clone();
                let inp = self.f_custom_end.clone();
                self.queue_input(&inp, &val);
            }
            self.needs_dropdown_sync = true;
        }
        self.report_data = Some(data);
        self.weekly_tab = WeeklyTab::Current;
        self.selected_history_id = None;
        self.history_detail = None;
        self.status = "已从历史周报恢复当前视图".into();
        cx.notify();
    }

    fn set_report_offset(&mut self, delta: i64, cx: &mut Context<Self>) {
        let next = (self.report_offset + delta).clamp(-520, 1);
        if next == self.report_offset {
            return;
        }
        self.report_offset = next;
        if self.todo_loaded {
            let r = compute_todo_report(&self.report_todos, self.report_offset, Local::now().date_naive());
            self.status = format!(
                "{} · 本周完成任务 {} 项（隔离库真实数据）",
                r.label, r.current_total
            );
            cx.notify();
        } else {
            self.reload_todo_report(cx);
        }
    }

    fn current_markdown(&self) -> Option<String> {
        match self.kind {
            ReportKind::Weekly => self.report_data.as_ref().map(weekly_markdown),
            ReportKind::TodoReport => {
                if !self.todo_loaded {
                    return None;
                }
                let r = compute_todo_report(&self.report_todos, self.report_offset, Local::now().date_naive());
                Some(todo_report_markdown(&r))
            }
        }
    }

    pub fn copy_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.current_markdown() else {
            self.status = "暂无可复制的内容（等待数据加载完成）".into();
            cx.notify();
            return;
        };
        let len = text.chars().count();
        // Context 可直接解引用到 App，直接写入系统剪贴板（避免窗口句柄失效时静默失败）。
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
        self.status = format!("已复制 Markdown 到剪贴板（{} 字符）", len);
        cx.notify();
    }

    fn write_export(&mut self, filename: &str, content: &str, label: &str, cx: &mut Context<Self>) {
        let dir = self.bridge.core().app_dir().join("exports");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status = format!("导出失败: {}", e);
            cx.notify();
            return;
        }
        let path = dir.join(filename);
        let bytes = content.as_bytes().len();
        self.status = match std::fs::write(&path, content.as_bytes()) {
            Ok(_) => format!("{}已导出: {}（{} 字节）", label, path.display(), bytes),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }

    pub fn export_markdown(&mut self, cx: &mut Context<Self>) {
        match self.kind {
            ReportKind::Weekly => {
                let Some(data) = self.report_data.clone() else {
                    self.status = "暂无可导出的周报数据（等待加载完成）".into();
                    cx.notify();
                    return;
                };
                let filename = export_filename("weekly_report", &data.start_date, &data.end_date, "md");
                let md = weekly_markdown(&data);
                self.write_export(&filename, &md, "Markdown ", cx);
            }
            ReportKind::TodoReport => {
                if !self.todo_loaded {
                    self.status = "暂无可导出的任务报告数据（等待加载完成）".into();
                    cx.notify();
                    return;
                }
                let r = compute_todo_report(&self.report_todos, self.report_offset, Local::now().date_naive());
                let filename = export_filename("todo_report", &r.start_date, &r.end_date, "md");
                let md = todo_report_markdown(&r);
                self.write_export(&filename, &md, "Markdown ", cx);
            }
        }
    }

    pub fn export_word(&mut self, cx: &mut Context<Self>) {
        match self.kind {
            ReportKind::Weekly => {
                let Some(data) = self.report_data.clone() else {
                    self.status = "暂无可导出的周报数据（等待加载完成）".into();
                    cx.notify();
                    return;
                };
                let filename = export_filename("weekly_report", &data.start_date, &data.end_date, "doc");
                let html = format!("\u{feff}{}", weekly_word_html(&data));
                self.write_export(&filename, &html, "Word 文档", cx);
            }
            ReportKind::TodoReport => {
                if !self.todo_loaded {
                    self.status = "暂无可导出的任务报告数据（等待加载完成）".into();
                    cx.notify();
                    return;
                }
                let r = compute_todo_report(&self.report_todos, self.report_offset, Local::now().date_naive());
                let filename = export_filename("todo_report", &r.start_date, &r.end_date, "doc");
                let html = format!("\u{feff}{}", todo_report_word_html(&r));
                self.write_export(&filename, &html, "Word 文档", cx);
            }
        }
    }
}

/* ─────────────────────────── 渲染辅助 ─────────────────────────── */

fn section_title(text: impl Into<gpui_kit::SharedString>) -> Label {
    Label::new(text)
        .text_sm()
        .text_color(text_c())
        .font_semibold()
}

fn empty_row(id: &'static str, text: &str) -> AnyElement {
    h_flex()
        .id(id)
        .w_full()
        .py(px(16.))
        .justify_center()
        .child(
            Label::new(text.to_string())
                .id(ElementId::Name(format!("{}-label", id).into()))
                .text_sm()
                .text_color(muted_c()),
        )
        .into_any_element()
}

fn table_head(id: &'static str, cols: Vec<(&'static str, f32, bool)>) -> AnyElement {
    h_flex()
        .id(id)
        .w_full()
        .px(px(8.))
        .py(px(7.))
        .items_center()
        .bg(tinted(super::ui_style::active_theme().muted, 0.14))
        .children(cols.into_iter().enumerate().map(|(i, (label, w, flex))| {
            let mut d = div().flex_shrink_0().pr_2();
            if flex {
                d = d.flex_1().min_w(px(0.));
            } else {
                d = d.w(px(w));
            }
            d.child(
                Label::new(label)
                    .id(ElementId::Name(format!("{}-col-{}", id, i).into()))
                    .text_xs()
                    .text_color(muted_c())
                    .font_semibold(),
            )
        }))
        .into_any_element()
}

fn render_weekly_report_content(data: &WeeklyReportData) -> AnyElement {
    let summary = div()
        .id("weekly-summary")
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(8.))
        .bg(page_bg())
        .child(section_title("周报摘要"))
        .child(
            Label::new(format!(
                "时间范围: {} 至 {}",
                format_cn_date(&data.start_date),
                format_cn_date(&data.end_date)
            ))
            .text_sm()
            .text_color(muted_c()),
        )
        .child(Label::new(format!("完成任务数: {}", data.completed_count)).text_sm().text_color(muted_c()))
        .child(Label::new(format!("涉及项目数: {}", data.projects.len())).text_sm().text_color(muted_c()));

    let mut stats_rows = v_flex().id("weekly-project-stats").w_full();
    if data.project_stats.is_empty() {
        stats_rows = stats_rows.child(empty_row("weekly-project-stats-empty", "暂无项目统计数据"));
    } else {
        for (i, stat) in data.project_stats.iter().enumerate() {
            stats_rows = stats_rows.child(
                h_flex()
                    .id(ElementId::Name(format!("weekly-project-stat-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(8.))
                    .items_center()
                    .border_b_1()
                    .border_color(border_c())
                    .child(
                        div().w(px(220.)).flex_shrink_0().pr_2().child(
                            Label::new(stat.project_name.clone())
                                .id(ElementId::Name(format!("weekly-project-stat-name-{}", i).into()))
                                .text_sm()
                                .text_color(text_c()),
                        ),
                    )
                    .child(
                        Label::new(stat.days_active.to_string())
                            .id(ElementId::Name(format!("weekly-project-stat-days-{}", i).into()))
                            .text_sm()
                            .text_color(text_c()),
                    ),
            );
        }
    }
    let project_stats_table = v_flex()
        .id("weekly-project-stats-section")
        .w_full()
        .gap_2()
        .child(section_title("项目统计表"))
        .child(
            v_flex()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .overflow_hidden()
                .child(table_head("weekly-project-stats-head", vec![("项目", 220., false), ("耗时天数", 120., false)]))
                .child(stats_rows),
        );

    let mut work_rows = v_flex().id("weekly-work").w_full();
    if data.weekly_work.is_empty() {
        work_rows = work_rows.child(empty_row("weekly-work-empty", "本周暂无工作记录"));
    } else {
        for (i, group) in data.weekly_work.iter().enumerate() {
            let mut col = v_flex().gap(px(3.)).min_w(px(0.));
            for (j, task) in group.tasks.iter().enumerate() {
                col = col.child(
                    h_flex()
                        .id(ElementId::Name(format!("weekly-work-task-{}-{}", i, j).into()))
                        .gap_1()
                        .items_start()
                        .child(
                            Label::new("•")
                                .id(ElementId::Name(format!("weekly-work-bullet-{}-{}", i, j).into()))
                                .text_sm()
                                .text_color(muted_c()),
                        )
                        .child(
                            Label::new(task.text.clone())
                                .id(ElementId::Name(format!("weekly-work-text-{}-{}", i, j).into()))
                                .text_sm()
                                .text_color(text_c()),
                        ),
                );
            }
            work_rows = work_rows.child(
                h_flex()
                    .id(ElementId::Name(format!("weekly-work-row-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(8.))
                    .items_start()
                    .border_b_1()
                    .border_color(border_c())
                    .child(
                        div().w(px(180.)).flex_shrink_0().pr_2().child(
                            Label::new(group.project_name.clone())
                                .id(ElementId::Name(format!("weekly-work-name-{}", i).into()))
                                .text_sm()
                                .text_color(text_c())
                                .font_semibold(),
                        ),
                    )
                    .child(div().flex_1().min_w(px(0.)).child(col)),
            );
        }
    }
    let work_table = v_flex()
        .id("weekly-work-section")
        .w_full()
        .gap_2()
        .child(section_title("本周工作表"))
        .child(
            v_flex()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .overflow_hidden()
                .child(table_head("weekly-work-head", vec![("项目", 180., false), ("内容", 0., true)]))
                .child(work_rows),
        );

    let mut plan_rows = v_flex().id("weekly-plan").w_full();
    if data.next_week_plan.is_empty() {
        plan_rows = plan_rows.child(empty_row("weekly-plan-empty", "暂无下周计划"));
    } else {
        for (i, group) in data.next_week_plan.iter().enumerate() {
            let mut col = v_flex().gap(px(3.)).min_w(px(0.));
            for (j, task) in group.tasks.iter().enumerate() {
                col = col.child(
                    h_flex()
                        .id(ElementId::Name(format!("weekly-plan-task-{}-{}", i, j).into()))
                        .gap_1()
                        .items_start()
                        .child(
                            Label::new("•")
                                .id(ElementId::Name(format!("weekly-plan-bullet-{}-{}", i, j).into()))
                                .text_sm()
                                .text_color(muted_c()),
                        )
                        .child(
                            Label::new(task.text.clone())
                                .id(ElementId::Name(format!("weekly-plan-text-{}-{}", i, j).into()))
                                .text_sm()
                                .text_color(text_c()),
                        ),
                );
            }
            plan_rows = plan_rows.child(
                h_flex()
                    .id(ElementId::Name(format!("weekly-plan-row-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(8.))
                    .items_start()
                    .border_b_1()
                    .border_color(border_c())
                    .child(
                        div().w(px(180.)).flex_shrink_0().pr_2().child(
                            Label::new(group.project_name.clone())
                                .id(ElementId::Name(format!("weekly-plan-name-{}", i).into()))
                                .text_sm()
                                .text_color(text_c())
                                .font_semibold(),
                        ),
                    )
                    .child(div().flex_1().min_w(px(0.)).child(col)),
            );
        }
    }
    let plan_table = v_flex()
        .id("weekly-plan-section")
        .w_full()
        .gap_2()
        .child(section_title("下周计划表"))
        .child(
            v_flex()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .overflow_hidden()
                .child(table_head("weekly-plan-head", vec![("项目", 180., false), ("计划", 0., true)]))
                .child(plan_rows),
        );

    v_flex()
        .id("weekly-preview")
        .w_full()
        .gap_4()
        .p_4()
        .rounded(px(12.))
        .border_1()
        .border_color(border_c())
        .bg(card_bg())
        .child(summary)
        .child(project_stats_table)
        .child(work_table)
        .child(plan_table)
        .into_any_element()
}

fn task_list_block(
    id_prefix: &str,
    title: &str,
    tasks: &[ReportTask],
    empty_text: &str,
) -> AnyElement {
    let mut list = v_flex()
        .id(ElementId::Name(format!("{}-list", id_prefix).into()))
        .flex()
        .flex_col()
        .gap_2()
        .max_h(px(200.))
        .overflow_y_scrollbar();
    if tasks.is_empty() {
        list = list.child(
            div()
                .id(ElementId::Name(format!("{}-empty", id_prefix).into()))
                .w_full()
                .py(px(18.))
                .flex()
                .justify_center()
                .child(Label::new(empty_text.to_string()).text_sm().text_color(muted_c())),
        );
    } else {
        for (i, t) in tasks.iter().enumerate() {
            let ts = if !t.completed_at.is_empty() { &t.completed_at } else { &t.updated_at };
            let date_text = date_of_local(ts).map(format_md_day).unwrap_or_default();
            list = list.child(
                h_flex()
                    .id(ElementId::Name(format!("{}-item-{}", id_prefix, i).into()))
                    .justify_between()
                    .items_center()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border_c())
                    .bg(card_bg())
                    .child(
                        Label::new(t.text.clone())
                            .id(ElementId::Name(format!("{}-text-{}", id_prefix, i).into()))
                            .text_sm()
                            .text_color(text_c()),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(6.))
                            .bg(tinted(SUCCESS, 0.12))
                            .child(
                                Label::new(date_text)
                                    .id(ElementId::Name(format!("{}-date-{}", id_prefix, i).into()))
                                    .text_xs()
                                    .text_color(tone(SUCCESS))
                                    .font_semibold(),
                            ),
                    ),
            );
        }
    }
    v_flex()
        .gap_2()
        .w_full()
        .min_w(px(0.))
        .child(Label::new(title.to_string()).text_sm().text_color(text_c()).font_semibold())
        .child(list)
        .into_any_element()
}

fn render_todo_report_content(r: &TodoWeekReport) -> AnyElement {
    let stat_box = |id: &'static str, label: &'static str, value: String| -> AnyElement {
        div()
            .id(id)
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(
                Label::new(value)
                    .id(ElementId::Name(format!("{}-value", id).into()))
                    .text_size(px(28.))
                    .line_height(px(34.))
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .text_color(tone(PRIMARY)),
            )
            .child(
                Label::new(label)
                    .id(ElementId::Name(format!("{}-label", id).into()))
                    .text_sm()
                    .text_color(muted_c()),
            )
            .into_any_element()
    };
    let stats_grid = h_flex()
        .id("weekly-report-stats")
        .w_full()
        .gap_3()
        .items_stretch()
        .child(stat_box("weekly-report-stat-total", "完成任务数", r.current_total.to_string()))
        .child(stat_box("weekly-report-stat-high", "高优先级", r.high.to_string()))
        .child(stat_box("weekly-report-stat-medium", "中优先级", r.medium.to_string()))
        .child(stat_box("weekly-report-stat-low", "低优先级", r.low.to_string()));

    let work_card = div()
        .id("weekly-report-work")
        .flex_grow(2.)
        .flex_shrink(1.)
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(8.))
        .border_1()
        .border_color(border_c())
        .bg(card_bg())
        .child(section_title("本周工作内容"))
        .child(stats_grid)
        .child(task_list_block(
            "weekly-report-current-tasks",
            "本周完成任务",
            &r.current_tasks,
            "本周暂无完成任务",
        ));

    let tag_body: AnyElement = if r.by_tag.is_empty() {
        div()
            .id("weekly-report-tags-empty")
            .py(px(18.))
            .w_full()
            .flex()
            .justify_center()
            .child(Label::new("暂无标签数据").text_xs().text_color(muted_c()))
            .into_any_element()
    } else {
        v_flex()
            .id("weekly-report-tags-list")
            .gap_2()
            .w_full()
            .children(r.by_tag.iter().enumerate().map(|(i, (tag, count))| {
                let frac = if r.current_total > 0 {
                    (*count as f32 / r.current_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                h_flex()
                    .id(ElementId::Name(format!("weekly-report-tag-{}", i).into()))
                    .gap_2()
                    .items_center()
                    .w_full()
                    .child(
                        div().w(px(80.)).flex_shrink_0().child(
                            Label::new(tag.clone())
                                .id(ElementId::Name(format!("weekly-tag-name-{}", i).into()))
                                .text_xs()
                                .text_color(text_c()),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(24.))
                            .rounded(px(12.))
                            .bg(tinted(super::ui_style::active_theme().muted, 0.16))
                            .p(px(4.))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(frac))
                                    .rounded(px(8.))
                                    .bg(tone(PRIMARY)),
                            ),
                    )
                    .child(
                        div().w(px(28.)).flex_shrink_0().flex().justify_end().child(
                            Label::new(count.to_string())
                                .id(ElementId::Name(format!("weekly-tag-count-{}", i).into()))
                                .text_xs()
                                .text_color(text_c())
                                .font_semibold(),
                        ),
                    )
            }))
            .into_any_element()
    };
    let tag_card = div()
        .id("weekly-report-tags")
        .flex_grow(1.)
        .flex_shrink(1.)
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded(px(8.))
        .border_1()
        .border_color(border_c())
        .bg(card_bg())
        .child(section_title("标签分布"))
        .child(tag_body);

    let change = r.current_total as i64 - r.last_total as i64;
    let change_text = if change > 0 { format!("+{}", change) } else { change.to_string() };
    let change_col = if change > 0 {
        tone(SUCCESS)
    } else if change < 0 {
        tone(DANGER)
    } else {
        muted_c()
    };
    let compare_box = |id: &'static str, label: &'static str, value: String, value_color: Hsla, highlight: bool| -> AnyElement {
        let mut b = div()
            .id(id)
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(if highlight { primary_c() } else { border_c() })
            .bg(if highlight { tinted(primary_hex(), 0.10) } else { card_bg() })
            .child(
                Label::new(label)
                    .id(ElementId::Name(format!("{}-label", id).into()))
                    .text_xs()
                    .text_color(muted_c()),
            )
            .child(
                Label::new(value)
                    .id(ElementId::Name(format!("{}-value", id).into()))
                    .text_xl()
                    .text_color(value_color)
                    .font_bold(),
            );
        if highlight {
            b = b.border_2();
        } else {
            b = b.border_1();
        }
        b.into_any_element()
    };
    let comparison_card = div()
        .id("weekly-report-comparison")
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(8.))
        .border_1()
        .border_color(border_c())
        .bg(tinted(SUCCESS, 0.06))
        .child(section_title("与上周对比"))
        .child(
            h_flex()
                .id("weekly-report-compare-grid")
                .w_full()
                .gap_3()
                .items_stretch()
                .child(compare_box("weekly-report-compare-current", "本周完成", r.current_total.to_string(), text_c(), false))
                .child(compare_box("weekly-report-compare-last", "上周完成", r.last_total.to_string(), text_c(), false))
                .child(compare_box("weekly-report-compare-change", "变化", change_text, change_col, true)),
        )
        .child(task_list_block(
            "weekly-report-last-tasks",
            "上周完成任务",
            &r.last_tasks,
            "上周暂无完成任务",
        ));

    v_flex()
        .id("weekly-report-content")
        .w_full()
        .gap_4()
        .child(
            h_flex()
                .id("weekly-report-top")
                .w_full()
                .gap_4()
                .items_start()
                .child(work_card)
                .child(tag_card),
        )
        .child(comparison_card)
        .into_any_element()
}

impl Render for WeeklyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_inputs);
            for (input, value) in items {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
        if self.needs_dropdown_sync {
            self.sync_dropdowns(window, cx);
        }

        let kind = self.kind;
        let weekly_tab = self.weekly_tab;
        let loading = self.loading;
        let generating = loading && kind == ReportKind::Weekly;
        let can_export = match kind {
            ReportKind::Weekly => self.report_data.is_some(),
            ReportKind::TodoReport => self.todo_loaded,
        };
        let today = Local::now().date_naive();
        let todo_report = compute_todo_report(&self.report_todos, self.report_offset, today);
        let report_data = self.report_data.clone();
        let history_rows = self.history.clone();
        let history_detail = self.history_detail.clone();
        let history_loading = self.history_loading;
        let selected_history_id = self.selected_history_id;
        let status = self.status.clone();
        let weekly_range = self.weekly_range.clone();
        let report_offset = self.report_offset;
        let (range_s, range_e) = self.effective_weekly_dates(today);
        let range_label = match (range_s, range_e) {
            (Some(s), Some(e)) => format!("{} ~ {}", format_cn_naive(s), format_cn_naive(e)),
            _ => "自定义区间（待填写有效日期）".to_string(),
        };
        let status_color = if status.contains("失败")
            || status.contains("不能")
            || status.contains("格式")
            || status.contains("无法")
        {
            tone(DANGER)
        } else {
            muted_c()
        };

        // ---------- Header（原版 PageHeader + ReportActions/复制） ----------
        let mut actions = h_flex().gap_2().items_center().flex_wrap();
        if kind == ReportKind::Weekly {
            actions = actions.child(
                primary_btn("weekly-generate")
                    .xsmall()
                    .label(if generating { "生成中..." } else { "自动生成" })
                    .disabled(generating)
                    .on_click(cx.listener(|v, _, _, cx| v.generate_weekly(cx))),
            );
        }
        actions = actions
            .child(
                secondary_btn("weekly-export")
                    .xsmall()
                    .label("导出 Markdown")
                    .disabled(!can_export)
                    .on_click(cx.listener(|v, _, _, cx| v.export_markdown(cx))),
            )
            .child(
                secondary_btn("weekly-export-word")
                    .xsmall()
                    .label("导出 Word")
                    .disabled(!can_export)
                    .on_click(cx.listener(|v, _, _, cx| v.export_word(cx))),
            )
            .child(
                secondary_btn("weekly-copy")
                    .xsmall()
                    .label("复制 Markdown")
                    .on_click(cx.listener(|v, _, _, cx| v.copy_markdown(cx))),
            );

        let header = page_header(
            "weekly-header",
            "报告",
            "weekly-eyebrow",
            if kind == ReportKind::Weekly { "周报生成" } else { "工作报表" },
            "weekly-title",
            if kind == ReportKind::Weekly {
                "按周 / 月 / 自定义区间汇总项目投入"
            } else {
                "按周统计任务完成情况与标签分布"
            },
            "weekly-subtitle",
            None,
            Some(actions.into_any_element()),
        );

        // ---------- 模式切换 + 周期/筛选工具栏 ----------
        let mut toolbar = card("weekly-toolbar")
            .flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(
                chip_btn("weekly-mode-weekly", "周报", kind == ReportKind::Weekly)
                    .on_click(cx.listener(|v, _, _, cx| v.set_kind(ReportKind::Weekly, cx))),
            )
            .child(
                chip_btn("weekly-mode-report", "任务报告", kind == ReportKind::TodoReport)
                    .on_click(cx.listener(|v, _, _, cx| v.set_kind(ReportKind::TodoReport, cx))),
            );
        if kind == ReportKind::Weekly {
            toolbar = toolbar
                .child(div().w(px(1.)).h(px(20.)).bg(border_c()))
                .child(Label::new("时间范围").text_xs().text_color(muted_c()))
                .child(
                    div()
                        .w(px(112.))
                        .flex_shrink_0()
                        .child(self.d_range.element("weekly-range-select", 112.)),
                )
                .when(weekly_range == "custom", |p| {
                    p.child(Input::new(&self.f_custom_start).id("weekly-custom-start").w(px(128.)))
                        .child(Label::new("至").text_xs().text_color(muted_c()))
                        .child(Input::new(&self.f_custom_end).id("weekly-custom-end").w(px(128.)))
                })
                .child(
                    secondary_btn("weekly-prev")
                        .xsmall()
                        .label("‹ 上一期")
                        .on_click(cx.listener(|v, _, _, cx| v.weekly_shift(-1, cx))),
                )
                .child(
                    Label::new(range_label)
                        .text_sm()
                        .text_color(text_c())
                        .font_semibold()
                        .id("weekly-range-label"),
                )
                .child(
                    secondary_btn("weekly-next")
                        .xsmall()
                        .label("下一期 ›")
                        .on_click(cx.listener(|v, _, _, cx| v.weekly_shift(1, cx))),
                );
        } else {
            let next_disabled = report_offset >= 1;
            toolbar = toolbar
                .child(div().w(px(1.)).h(px(20.)).bg(border_c()))
                .child(
                    secondary_btn("weekly-prev")
                        .xsmall()
                        .label("← 上一周")
                        .on_click(cx.listener(|v, _, _, cx| v.set_report_offset(-1, cx))),
                )
                .child(
                    Label::new(todo_report.label.clone())
                        .text_sm()
                        .text_color(text_c())
                        .font_semibold()
                        .id("weekly-range-label"),
                )
                .child(
                    secondary_btn("weekly-next")
                        .xsmall()
                        .label("下一周 →")
                        .disabled(next_disabled)
                        .on_click(cx.listener(|v, _, _, cx| v.set_report_offset(1, cx))),
                );
        }

        // ---------- 周报 tab 条（当前周报 / 历史周报） ----------
        let current_active = weekly_tab == WeeklyTab::Current;
        let history_active = weekly_tab == WeeklyTab::History;
        let tabs = h_flex()
            .id("weekly-tabs")
            .w_full()
            .gap_1()
            .border_b_1()
            .border_color(border_c())
            .child(
                div()
                    .id("weekly-tab-current")
                    .flex()
                    .items_center()
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_2()
                    .border_color(if current_active { primary_c() } else { tinted(0x000000, 0.0) })
                    .cursor_pointer()
                    .on_click(cx.listener(|v, _, _, cx| v.set_weekly_tab(WeeklyTab::Current, cx)))
                    .child(
                        Label::new("当前周报")
                            .text_sm()
                            .text_color(if current_active { text_c() } else { muted_c() })
                            .font_semibold(),
                    ),
            )
            .child(
                div()
                    .id("weekly-tab-history")
                    .flex()
                    .items_center()
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_2()
                    .border_color(if history_active { primary_c() } else { tinted(0x000000, 0.0) })
                    .cursor_pointer()
                    .on_click(cx.listener(|v, _, _, cx| v.set_weekly_tab(WeeklyTab::History, cx)))
                    .child(
                        Label::new("历史周报")
                            .text_sm()
                            .text_color(if history_active { text_c() } else { muted_c() })
                            .font_semibold(),
                    ),
            );

        // ---------- 主体内容 ----------
        let body: AnyElement = if kind == ReportKind::Weekly {
            if weekly_tab == WeeklyTab::Current {
                if let Some(data) = report_data {
                    let mut col = v_flex().id("weekly-current-body").w_full().gap_2();
                    if loading {
                        col = col.child(
                            Label::new("生成中...")
                                .text_xs()
                                .text_color(muted_c())
                                .id("weekly-generating-hint"),
                        );
                    }
                    col.child(render_weekly_report_content(&data)).into_any_element()
                } else if loading {
                    div()
                        .id("weekly-loading")
                        .w_full()
                        .py(px(36.))
                        .flex()
                        .justify_center()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(border_c())
                        .bg(card_bg())
                        .child(Label::new("加载中...").text_sm().text_color(muted_c()))
                        .into_any_element()
                } else {
                    div()
                        .id("weekly-empty")
                        .w_full()
                        .py(px(36.))
                        .flex()
                        .justify_center()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(border_c())
                        .bg(card_bg())
                        .child(
                            Label::new("请选择时间范围并点击\"自动生成\"来生成周报")
                                .text_sm()
                                .text_color(muted_c()),
                        )
                        .into_any_element()
                }
            } else {
                let mut history_el = v_flex().id("weekly-history").w_full().gap_3();
                if let Some(detail) = history_detail.clone() {
                    let detail_header = h_flex()
                        .id("weekly-history-detail-head")
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            Label::new(format!(
                                "周报详情: {} ~ {}",
                                format_cn_date(&detail.week_start),
                                format_cn_date(&detail.week_end)
                            ))
                            .text_base()
                            .text_color(text_c())
                            .font_semibold()
                            .id("weekly-history-detail-title"),
                        )
                        .child(
                            secondary_btn("weekly-history-restore")
                                .xsmall()
                                .label("恢复到当前视图")
                                .disabled(detail.data.is_none())
                                .on_click(cx.listener(|v, _, _, cx| v.restore_history(cx))),
                        );
                    let detail_body: AnyElement = if let Some(data) = &detail.data {
                        render_weekly_report_content(data)
                    } else {
                        div()
                            .id("weekly-history-raw")
                            .w_full()
                            .p_4()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(border_c())
                            .bg(card_bg())
                            .child(Label::new(detail.raw.clone()).text_sm().text_color(text_c()))
                            .into_any_element()
                    };
                    history_el = history_el
                        .child(detail_header)
                        .child(div().w_full().child(detail_body));
                }
                if history_loading {
                    history_el = history_el.child(
                        div()
                            .id("weekly-history-loading")
                            .w_full()
                            .py(px(36.))
                            .flex()
                            .justify_center()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(border_c())
                            .bg(card_bg())
                            .child(Label::new("加载中...").text_sm().text_color(muted_c())),
                    );
                } else if history_rows.is_empty() {
                    history_el = history_el.child(
                        div()
                            .id("weekly-history-empty")
                            .w_full()
                            .py(px(36.))
                            .flex()
                            .justify_center()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(border_c())
                            .bg(card_bg())
                            .child(Label::new("暂无历史周报").text_sm().text_color(muted_c())),
                    );
                } else {
                    let mut list = v_flex().id("weekly-history-list").w_full().gap_2();
                    for row in &history_rows {
                        let id = row.id;
                        let selected = selected_history_id == Some(id);
                        list = list.child(
                            h_flex()
                                .id(ElementId::Name(format!("weekly-history-row-{}", id).into()))
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if selected { primary_c() } else { border_c() })
                                .bg(if selected { tinted(primary_hex(), 0.10) } else { card_bg() })
                                .cursor_pointer()
                                .on_click(cx.listener(move |v, _, _, cx| v.load_history_report(id, cx)))
                                .child(
                                    v_flex().gap_1().min_w(px(0.))
                                        .child(
                                            Label::new(format!(
                                                "{} ~ {}",
                                                format_cn_date(&row.week_start),
                                                format_cn_date(&row.week_end)
                                            ))
                                            .text_sm()
                                            .text_color(text_c())
                                            .font_semibold(),
                                        )
                                        .child(
                                            Label::new(format!(
                                                "创建于 {}",
                                                format_cn_datetime(&row.created_at)
                                            ))
                                            .text_xs()
                                            .text_color(muted_c()),
                                        ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("weekly-history-view-{}", id).into(),
                                    ))
                                    .ghost()
                                    .xsmall()
                                    .label("查看")
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.load_history_report(id, cx)
                                    })),
                                ),
                        );
                    }
                    history_el = history_el.child(list);
                }
                history_el.into_any_element()
            }
        } else if !self.todo_loaded && loading {
            div()
                .id("weekly-report-loading")
                .w_full()
                .py(px(36.))
                .flex()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .bg(card_bg())
                .child(Label::new("加载中...").text_sm().text_color(muted_c()))
                .into_any_element()
        } else if !self.todo_loaded {
            div()
                .id("weekly-report-empty")
                .w_full()
                .py(px(36.))
                .flex()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .bg(card_bg())
                .child(Label::new("暂无任务数据").text_sm().text_color(muted_c()))
                .into_any_element()
        } else {
            render_todo_report_content(&todo_report)
        };

        let mut page = v_flex()
            .id("weekly-root")
            .size_full()
            .bg(page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            .child(header)
            .child(toolbar);
        if kind == ReportKind::Weekly {
            page = page.child(tabs);
        }
        page.child(body)
            .child(Label::new(status).text_xs().text_color(status_color).id("weekly-status"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, text: &str, completed: bool, project: &str, completed_at: &str, updated_at: &str, due: &str, priority: &str, tag: &str) -> ReportTask {
        ReportTask {
            id: id.into(),
            text: text.into(),
            completed,
            priority: priority.into(),
            tag: tag.into(),
            project_id: project.into(),
            completed_at: completed_at.into(),
            updated_at: updated_at.into(),
            due_date: due.into(),
            created_at: "2026-12-01T00:00:00+00:00".into(),
        }
    }

    #[test]
    fn week_bounds_match_original_monday_and_sunday() {
        // 2026-12-30 周三
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        assert_eq!(
            week_bounds_monday(0, today),
            (NaiveDate::from_ymd_opt(2026, 12, 28).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 3).unwrap())
        );
        assert_eq!(
            week_bounds_monday(-1, today),
            (NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 27).unwrap())
        );
        // 原版 TodoReport 以周日为一周起点：2026-12-27 周日 ~ 2027-01-02 周六
        assert_eq!(
            week_bounds_sunday(0, today),
            (NaiveDate::from_ymd_opt(2026, 12, 27).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 2).unwrap())
        );
        assert_eq!(
            week_bounds_sunday(-1, today),
            (NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 26).unwrap())
        );
        // 周日当天：offset 0 起点就是当天
        let sunday = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        assert_eq!(
            week_bounds_sunday(0, sunday),
            (NaiveDate::from_ymd_opt(2026, 12, 27).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 2).unwrap())
        );
    }

    #[test]
    fn weekly_report_groups_tasks_by_project_and_next_plan() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let end = NaiveDate::from_ymd_opt(2027, 1, 3).unwrap();
        let tasks = vec![
            // 本周已完成（项目 P1）
            task("t1", "完成接口联调", true, "p1", "2026-12-29", "2026-12-29", "", "high", "研发"),
            // 同一项目另一天完成
            task("t2", "修复导入导出", true, "p1", "2026-12-31", "2026-12-31", "", "medium", "研发"),
            // 本周进行中（项目 P2，按 updatedAt 计入）
            task("t3", "撰写文档", false, "p2", "", "2027-01-01", "2027-01-05", "low", "文档"),
            // 未分配项目的进行中任务
            task("t4", "整理待办", false, "", "", "2027-01-02", "", "medium", ""),
            // 下周计划（dueDate 在 end 之后 7 天内）
            task("t5", "下周发布", false, "p2", "", "2026-12-20", "2027-01-06", "high", "发布"),
            // 超出下周窗口，不应出现
            task("t6", "更远计划", false, "p2", "", "2026-12-20", "2027-01-11", "high", "发布"),
            // 上周完成，不应计入
            task("t7", "上周旧任务", true, "p1", "2026-12-27", "2026-12-27", "", "high", "研发"),
            // 本周完成但已完成日期在范围外
            task("t8", "范围外", true, "p1", "2027-01-04", "2027-01-04", "", "high", "研发"),
        ];
        let projects = vec![
            ReportProject { id: "p1".into(), name: "Alpha 项目".into() },
            ReportProject { id: "p2".into(), name: "Beta 项目".into() },
        ];
        let d = build_weekly_report(&tasks, projects, start, end);
        assert_eq!(d.start_date, "2026-12-28");
        assert_eq!(d.end_date, "2027-01-03");
        assert_eq!(d.completed_count, 2);
        assert_eq!(d.completed_tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2"]);
        assert_eq!(d.projects.len(), 2);
        // P1 两天完成 -> daysActive 2；P2 本周进行中 1 天 -> 1；未分配 1 天 -> 1
        let stat = |pid: &str| d.project_stats.iter().find(|s| s.project_id == pid).unwrap();
        assert_eq!(stat("p1").days_active, 2);
        assert_eq!(stat("p1").project_name, "Alpha 项目");
        assert_eq!(stat("p2").days_active, 1);
        assert_eq!(stat("unassigned").days_active, 1);
        assert_eq!(stat("unassigned").project_name, "未分类任务");
        // weeklyWork: P1 包含 t1,t2；P2 包含 t3；unassigned 包含 t4；不含 t5/t6/t7/t8
        let grp = |pid: &str| d.weekly_work.iter().find(|g| g.project_id == pid).unwrap();
        assert_eq!(grp("p1").tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2"]);
        assert_eq!(grp("p2").tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t3"]);
        assert_eq!(grp("unassigned").tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t4"]);
        // 下周计划只包含 t5
        assert_eq!(d.next_week_plan.len(), 1);
        assert_eq!(d.next_week_plan[0].project_id, "p2");
        assert_eq!(d.next_week_plan[0].tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t3", "t5"]);
    }

    #[test]
    fn weekly_markdown_word_html_and_filename_match_original_contract() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let end = NaiveDate::from_ymd_opt(2027, 1, 3).unwrap();
        let tasks = vec![
            task("t1", "完成 <A&B> 任务", true, "p1", "2026-12-29", "2026-12-29", "", "high", "研发"),
            task("t2", "准备发布", false, "p1", "", "2027-01-01", "2027-01-06", "high", "发布"),
        ];
        let projects = vec![ReportProject { id: "p1".into(), name: "Alpha \"项目\"".into() }];
        let d = build_weekly_report(&tasks, projects, start, end);
        let md = weekly_markdown(&d);
        assert!(md.starts_with("# 周报\n\n"));
        assert!(md.contains("**时间范围**: 2026/12/28 至 2027/1/3"));
        assert!(md.contains("## 项目统计表\n\n| 项目 | 耗时天数 |"));
        assert!(md.contains("| Alpha \"项目\" | 2 |"));
        assert!(md.contains("## 本周工作总结"));
        assert!(md.contains("### Alpha \"项目\""));
        assert!(md.contains("- 完成 <A&B> 任务"));
        assert!(md.contains("## 下周工作计划"));
        assert!(md.contains("- 准备发布"));
        let html = weekly_word_html(&d);
        assert!(html.contains("<html xmlns:o="));
        assert!(html.contains("Alpha &quot;项目&quot;"));
        assert!(html.contains("完成 &lt;A&amp;B&gt; 任务"));
        assert!(html.contains("<h2>项目统计表</h2>"));
        // 文件名：不含 `/`，与界面显示日期同源
        assert_eq!(file_date("2027-01-03"), "2027-1-3");
        let name = export_filename("weekly_report", &d.start_date, &d.end_date, "md");
        assert_eq!(name, "weekly_report_2026-12-28_2027-1-3.md");
        assert!(!name.contains('/'));
        assert_eq!(name.matches('.').count(), 1);
        let name_doc = export_filename("weekly_report", &d.start_date, &d.end_date, "doc");
        assert_eq!(name_doc, "weekly_report_2026-12-28_2027-1-3.doc");
    }

    #[test]
    fn report_content_json_roundtrip_preserves_original_shape() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let end = NaiveDate::from_ymd_opt(2027, 1, 3).unwrap();
        let tasks = vec![
            task("t1", "完成任务一", true, "p1", "2026-12-29", "2026-12-29", "", "high", "研发"),
            task("t2", "下周任务", false, "p1", "", "2027-01-01", "2027-01-06", "high", "发布"),
        ];
        let projects = vec![ReportProject { id: "p1".into(), name: "Alpha".into() }];
        let d = build_weekly_report(&tasks, projects, start, end);
        let raw = report_content_json(&d);
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert!(v.get("startDate").is_some());
        assert!(v.get("endDate").is_some());
        assert!(v.get("completedTasks").and_then(Value::as_array).is_some());
        assert!(v.get("projects").and_then(Value::as_array).is_some());
        assert!(v.get("projectStats").and_then(Value::as_array).is_some());
        assert!(v.get("weeklyWork").and_then(Value::as_object).is_some());
        assert!(v.get("nextWeekPlan").and_then(Value::as_object).is_some());
        assert_eq!(v.get("gitCommits").and_then(Value::as_array).map(|a| a.len()), Some(0));
        let parsed = parse_report_content(&raw).unwrap();
        assert_eq!(parsed.start_date, d.start_date);
        assert_eq!(parsed.end_date, d.end_date);
        assert_eq!(parsed.completed_count, 1);
        assert_eq!(parsed.project_stats.len(), 1);
        assert_eq!(parsed.project_stats[0].project_name, "Alpha");
        assert_eq!(parsed.project_stats[0].days_active, 2);
        assert_eq!(parsed.weekly_work[0].tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), vec!["完成任务一", "下周任务"]);
        assert_eq!(parsed.next_week_plan[0].tasks[0].text, "下周任务");
        // 旧版纯文本 content 不是 JSON，解析必须失败以走降级展示（不 panic）
        assert!(parse_report_content("本周完成了迁移排查").is_err());
    }

    #[test]
    fn todo_report_week_offset_stats_tags_and_comparison() {
        // 2026-12-30 周三；TodoReport 周起点为周日 2026-12-27 ~ 2027-01-02
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let tasks = vec![
            task("c1", "本周高优先", true, "", "2026-12-28", "2026-12-28", "", "high", "研发"),
            task("c2", "本周中优先", true, "", "2026-12-29", "2026-12-29", "", "medium", "研发"),
            task("c3", "本周低优先", true, "", "2026-12-30", "2026-12-30", "", "low", ""),
            task("c4", "上周完成", true, "", "2026-12-22", "2026-12-22", "", "high", "运维"),
            task("c5", "上周二完成", true, "", "2026-12-23", "2026-12-23", "", "high", "研发"),
            // completed=false 不计
            task("c6", "未完成", false, "", "", "2026-12-29", "2026-12-30", "high", "研发"),
            // completed=true 但缺 completedAt 时用 updatedAt 兜底
            task("c7", "更新时间兜底", true, "", "", "2026-12-31", "", "low", "研发"),
        ];
        let r = compute_todo_report(&tasks, 0, today);
        assert_eq!(r.label, "本周 (12/27 - 1/2)");
        assert_eq!(r.start_date, "2026-12-27");
        assert_eq!(r.end_date, "2027-01-02");
        assert_eq!(r.current_total, 4);
        assert_eq!(r.last_total, 2);
        assert_eq!(r.high, 1);
        assert_eq!(r.medium, 1);
        assert_eq!(r.low, 2);
        assert_eq!(r.by_tag, vec![("研发".to_string(), 3), ("未分类".to_string(), 1)]);
        assert_eq!(r.current_tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["c1", "c2", "c3", "c7"]);
        assert_eq!(r.last_tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["c4", "c5"]);
        // 上一周：0 -> -1，标签/统计同步切换
        let last = compute_todo_report(&tasks, -1, today);
        assert_eq!(last.label, "上周 (12/20 - 12/26)");
        assert_eq!(last.current_total, 2);
        assert_eq!(last.high, 2);
        assert_eq!(last.by_tag, vec![("运维".to_string(), 1), ("研发".to_string(), 1)]);
        assert_eq!(last.last_total, 0);
        // 下一周：offset +1（原版 TodoReport 允许下一周）
        let next = compute_todo_report(&tasks, 1, today);
        assert_eq!(next.label, "1/3 - 1/9");
        assert_eq!(next.current_total, 0);
        assert_eq!(next.last_total, 4);
        // Markdown 内容包含对应区块与数据
        let md = todo_report_markdown(&r);
        assert!(md.contains("# 工作报表"));
        assert!(md.contains("完成任务数: 4"));
        assert!(md.contains("研发: 3（75%）"));
        assert!(md.contains("变化: +2"));
        assert!(md.contains("[12/31] 更新时间兜底"));
        let html = todo_report_word_html(&r);
        assert!(html.contains("<h2>标签分布</h2>"));
        assert!(html.contains("变化: +2"));
    }

    #[test]
    fn date_format_matches_original_locale_and_handles_invalid() {
        assert_eq!(format_cn_date("2026-10-12"), "2026/10/12");
        assert_eq!(format_cn_date("2026-01-01"), "2026/1/1");
        assert_eq!(format_cn_date(""), "");
        assert_eq!(format_cn_date("not-a-date"), "not-a-date");
        assert_eq!(format_cn_datetime(""), "");
        // 解析日期：非法日期返回 None
        assert!(parse_ymd("2026-02-30").is_none());
        assert_eq!(parse_ymd("2026-12-28"), Some(NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()));
        assert_eq!(date_of_local("2026-12-28"), Some(NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()));
        assert_eq!(date_of_local(""), None);
    }
}
