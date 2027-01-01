//! Git 仓库管理：对齐 `src/views/git/GitRepoList.vue` + `GitManager.vue`。
//!
//! - 仓库列表：PageHeader、扫描本地目录面板、搜索、仓库卡片、居中新增/编辑弹窗、居中删除确认；
//! - 仓库管理：28px 顶栏 + 左 320px 变更树（分组折叠 + 提交区）/ 中 220px 分支树 /
//!   右 flex 日志表 + 280px 提交详情或文件 Diff（文件折叠树、增删行红绿配色）；
//! - 分支/标签/推送/拉取/变基/修改/历史/作者/比较等表单统一居中 Modal；
//! - 所有写操作只作用于用户打开/测试的仓库（自测仅使用 /tmp 下临时仓库）。

use super::bridge::CoreBridge;
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{card, color, danger_btn, modal_overlay, primary_btn, secondary_btn, tinted};
use super::w4_state::{DiffFile, DiffLineKind, RepoRow, filter_repos, parse_unified_diff};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, ClickEvent, Context, ElementId, Hsla,
    IntoElement, MouseButton, Render, Window, div, px,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const PRIMARY: u32 = 0x5fc8f5;
const GREEN: u32 = 0x10b981;
const YELLOW: u32 = 0xf59e0b;
const RED: u32 = 0xf87171;
const PURPLE: u32 = 0xa78bfa;
const MUTED: u32 = 0x8b99ad;

/// 浅色主题下把高饱和语义色映射为更深、对比更高的同色系；深色主题保持原色。
fn tone_hex(hex: u32) -> u32 {
    if !super::ui_style::is_light_mode() {
        return hex;
    }
    match hex {
        PRIMARY | 0x5fc8f5 => 0x0369a1,
        GREEN | 0x10b981 => 0x047857,
        YELLOW | 0xf59e0b => 0xb45309,
        RED | 0xf87171 => 0xdc2626,
        PURPLE | 0xa78bfa => 0x6d28d9,
        MUTED | 0x8b99ad => 0x475569,
        0x22c55e => 0x15803d,
        0x3b82f6 | 0x60a5fa => 0x1d4ed8,
        0xfacc15 => 0xa16207,
        _ => hex,
    }
}

fn tone(hex: u32) -> Hsla {
    color(tone_hex(hex))
}

/// 行悬停/列表 hover：深色主题用白色 6% 提亮，浅色主题用黑色 5% 压暗（避免浅色下白叠白无反馈）。
fn hover_bg() -> Hsla {
    if super::ui_style::is_light_mode() {
        tinted(0x000000, 0.05)
    } else {
        tinted(0xffffff, 0.06)
    }
}

/// 把 core `validate_repo_path` 的英文错误转换成如实的中文状态提示。
fn localize_repo_path_error(err: &str) -> String {
    let e = err.trim();
    if e.contains("does not exist") {
        "路径不存在".to_string()
    } else if e.contains("not a directory") {
        "路径不是文件夹".to_string()
    } else if e.contains("Not a git repository") {
        "不是 Git 仓库".to_string()
    } else if e.is_empty() {
        "无效的 Git 仓库路径".to_string()
    } else {
        e.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogViewMode {
    Table,
    Graph,
    Console,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRow {
    pub hash: String,
    pub author: String,
    pub author_email: String,
    pub date: String,
    pub message: String,
    pub parent_hashes: String,
    pub refs: Vec<String>,
    pub file_count: Option<usize>,
}

impl CommitRow {
    fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let refs = v
            .get("refs")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Self {
            hash: s("hash"),
            author: {
                let a = s("authorName");
                if a.is_empty() { s("author") } else { a }
            },
            author_email: s("authorEmail"),
            date: s("date"),
            message: s("message"),
            parent_hashes: s("parentHashes"),
            refs,
            file_count: v.get("fileCount").and_then(Value::as_i64).map(|n| n as usize),
        }
    }

    fn short(&self) -> String {
        self.hash.chars().take(7).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct StatusData {
    modified: Vec<String>,
    added: Vec<String>,
    deleted: Vec<String>,
    untracked: Vec<String>,
    conflicted: Vec<String>,
    ahead: i64,
    behind: i64,
}

impl StatusData {
    fn total(&self) -> usize {
        self.modified.len()
            + self.added.len()
            + self.deleted.len()
            + self.untracked.len()
            + self.conflicted.len()
    }
    fn all_files(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.extend(self.modified.iter().cloned());
        out.extend(self.added.iter().cloned());
        out.extend(self.deleted.iter().cloned());
        out.extend(self.untracked.iter().cloned());
        out.extend(self.conflicted.iter().cloned());
        out
    }
    fn files_for(&self, group: &str) -> &Vec<String> {
        match group {
            "modified" => &self.modified,
            "added" => &self.added,
            "deleted" => &self.deleted,
            "conflicted" => &self.conflicted,
            _ => &self.untracked,
        }
    }
    fn group_count(&self, group: &str) -> usize {
        self.files_for(group).len()
    }
}

fn parse_status(value: &Value) -> StatusData {
    let mut st = StatusData::default();
    if let Some(arr) = value.get("files").and_then(Value::as_array) {
        for f in arr {
            let path = f.get("path").and_then(Value::as_str).unwrap_or("").to_string();
            if path.is_empty() {
                continue;
            }
            let status = f.get("status").and_then(Value::as_str).unwrap_or("");
            let ty = f.get("type").and_then(Value::as_str).unwrap_or("");
            if status.contains('U') || ty == "conflicted" {
                st.conflicted.push(path);
            } else if ty == "deleted" || status.contains('D') {
                st.deleted.push(path);
            } else if ty == "added" || status.contains('A') {
                st.added.push(path);
            } else if ty == "modified" || status.contains('M') || status.contains('R') || status.contains('C') {
                st.modified.push(path);
            } else {
                st.untracked.push(path);
            }
        }
    }
    st
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BranchInfo {
    name: String,
    upstream: String,
    is_current: bool,
    ahead: i64,
    behind: i64,
    is_remote: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RemoteInfo {
    name: String,
    url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScannedRepo {
    name: String,
    path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DiffSummaryFile {
    path: String,
    changes: String,
    status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CommitDetail {
    files: Vec<DiffSummaryFile>,
    diff: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StashRow {
    reference: String,
    hash: String,
    date: String,
    message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TagRow {
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SubmoduleRow {
    path: String,
    hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileHistoryRow {
    hash: String,
    date: String,
    message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CompareResult {
    changed_files: usize,
    insertions: usize,
    deletions: usize,
}

#[derive(Clone, Debug)]
struct RepoSnapshot {
    current_branch: String,
    branches: Vec<BranchInfo>,
    remotes: Vec<RemoteInfo>,
    status: StatusData,
    commits: Vec<CommitRow>,
    rebase_in_progress: bool,
}

#[derive(Clone, Debug)]
struct FileCtx {
    file: String,
    file_type: String,
}

struct ConsoleEntry {
    command: String,
    output: String,
    is_error: bool,
}

fn short_hash(hash: &str) -> String {
    hash.chars().take(7).collect()
}

fn queue_input(pending: &mut Vec<(gpui_kit::Entity<InputState>, String)>, input: &gpui_kit::Entity<InputState>, value: &str) {
    pending.push((input.clone(), value.to_string()));
}

fn queue_textarea(pending: &mut Vec<(gpui_kit::Entity<TextareaState>, String)>, input: &gpui_kit::Entity<TextareaState>, value: &str) {
    pending.push((input.clone(), value.to_string()));
}

fn extract_name_from_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    let last = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let name = last.trim_end_matches(".git");
    if name.is_empty() { trimmed.to_string() } else { name.to_string() }
}

fn parse_date(date_str: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(date_str)
        .ok()
        .or_else(|| chrono::DateTime::parse_from_str(date_str, "%Y-%m-%d %H:%M:%S %z").ok())
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(date_str, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|n| n.and_local_timezone(chrono::Local).single())
                .flatten()
                .map(|d| d.fixed_offset())
        })
}

fn format_repo_time(date_str: &str) -> String {
    let Some(date) = parse_date(date_str) else {
        return date_str.chars().take(16).collect();
    };
    let now = chrono::Local::now().fixed_offset();
    let diff = now.signed_duration_since(date);
    let mins = diff.num_minutes();
    if mins < 1 {
        "刚刚".into()
    } else if mins < 60 {
        format!("{} 分钟前", mins)
    } else if diff.num_hours() < 24 {
        format!("{} 小时前", diff.num_hours())
    } else if diff.num_days() < 7 {
        format!("{} 天前", diff.num_days())
    } else {
        date.format("%Y/%m/%d").to_string()
    }
}

fn format_relative_date(date_str: &str) -> String {
    let Some(date) = parse_date(date_str) else {
        return date_str.chars().take(10).collect();
    };
    let now = chrono::Local::now().fixed_offset();
    let days = now.signed_duration_since(date).num_days();
    if days <= 0 {
        "今天".into()
    } else if days == 1 {
        "昨天".into()
    } else if days < 7 {
        format!("{}天前", days)
    } else if days < 30 {
        format!("{}周前", days / 7)
    } else {
        format!("{}月前", days / 30)
    }
}

fn format_full_date(date_str: &str) -> String {
    match parse_date(date_str) {
        Some(d) => d.format("%Y/%m/%d %H:%M:%S").to_string(),
        None => date_str.to_string(),
    }
}

fn is_double_click(ev: &ClickEvent) -> bool {
    match ev {
        ClickEvent::Mouse(e) => e.down.click_count >= 2,
        ClickEvent::Touch(t) => t.tap_count >= 2,
        _ => false,
    }
}

fn group_meta(group: &str) -> (&'static str, &'static str, u32) {
    match group {
        "modified" => ("已修改", "M", tone_hex(YELLOW)),
        "added" => ("已添加", "A", tone_hex(GREEN)),
        "deleted" => ("已删除", "D", tone_hex(RED)),
        "conflicted" => ("冲突", "C", tone_hex(PURPLE)),
        _ => ("未跟踪", "U", tone_hex(MUTED)),
    }
}

fn parse_refs(raw: &[String]) -> Vec<String> {
    raw.iter()
        .map(|r| r.trim().trim_start_matches("HEAD -> ").to_string())
        .filter(|r| !r.is_empty())
        .collect()
}

fn ref_color(r: &str) -> u32 {
    let raw = if r.contains("HEAD") {
        0x22c55e
    } else if r.contains("origin") {
        PURPLE
    } else {
        0x3b82f6
    };
    tone_hex(raw)
}

fn parse_git_branches(value: &Value, remotes: &[RemoteInfo], current: &str) -> Vec<BranchInfo> {
    let arr = value
        .get("branches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    arr.iter()
        .filter_map(|b| {
            let name = if let Some(s) = b.as_str() {
                s.to_string()
            } else {
                b.get("name").and_then(Value::as_str)?.to_string()
            };
            if name.is_empty() {
                return None;
            }
            let is_remote = name.starts_with("remotes/")
                || remotes.iter().any(|r| !r.name.is_empty() && name.starts_with(&format!("{}/", r.name)));
            let is_current = b
                .get("isCurrent")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || (!is_remote && name == current)
                || b.get("current").and_then(Value::as_bool).unwrap_or(false);
            Some(BranchInfo {
                name,
                upstream: b.get("upstream").and_then(Value::as_str).unwrap_or("").to_string(),
                is_current,
                ahead: b.get("ahead").and_then(Value::as_i64).unwrap_or(0),
                behind: b.get("behind").and_then(Value::as_i64).unwrap_or(0),
                is_remote,
            })
        })
        .collect()
}

fn parse_remotes(value: &Value) -> Vec<RemoteInfo> {
    value
        .get("remotes")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    let name = r.get("name").and_then(Value::as_str)?.to_string();
                    let url = r
                        .get("fetchUrl")
                        .or_else(|| r.get("pushUrl"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    Some(RemoteInfo { name, url })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_commits(value: &Value) -> Vec<CommitRow> {
    value
        .get("commits")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .map(|arr| arr.iter().map(CommitRow::from_value).collect())
        .unwrap_or_default()
}

fn parse_commit_detail(value: &Value) -> CommitDetail {
    let files = value
        .get("files")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|f| DiffSummaryFile {
                    path: f.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
                    changes: f.get("changes").and_then(Value::as_str).unwrap_or("").to_string(),
                    status: f.get("status").and_then(Value::as_str).unwrap_or("modified").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    CommitDetail {
        files,
        diff: value.get("diff").and_then(Value::as_str).unwrap_or("").to_string(),
    }
}

fn parse_stashes(value: &Value) -> Vec<StashRow> {
    value
        .get("stashes")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|s| StashRow {
                    reference: s.get("ref").and_then(Value::as_str).unwrap_or("").to_string(),
                    hash: s.get("hash").and_then(Value::as_str).unwrap_or("").to_string(),
                    date: s.get("date").and_then(Value::as_str).unwrap_or("").to_string(),
                    message: s.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_tags(value: &Value) -> Vec<TagRow> {
    value
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let name = if let Some(s) = t.as_str() {
                        s.to_string()
                    } else {
                        t.get("name").and_then(Value::as_str)?.to_string()
                    };
                    Some(TagRow { name })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_submodules(value: &Value) -> Vec<SubmoduleRow> {
    value
        .get("submodules")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|s| SubmoduleRow {
                    path: s.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
                    hash: s.get("hash").and_then(Value::as_str).unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn filter_commits(
    commits: &[CommitRow],
    search: &str,
    date_from: &str,
    date_to: &str,
    authors: &HashSet<String>,
) -> Vec<CommitRow> {
    let q = search.trim().to_lowercase();
    commits
        .iter()
        .filter(|c| {
            if !q.is_empty()
                && !c.message.to_lowercase().contains(&q)
                && !c.hash.to_lowercase().contains(&q)
                && !c.author.to_lowercase().contains(&q)
            {
                return false;
            }
            let day = if c.date.len() >= 10 { &c.date[..10] } else { c.date.as_str() };
            let from = date_from.trim();
            let to = date_to.trim();
            if !from.is_empty() && day < from {
                return false;
            }
            if !to.is_empty() && day > to {
                return false;
            }
            if !authors.is_empty() && !authors.contains(&c.author) {
                return false;
            }
            true
        })
        .cloned()
        .collect()
}

fn local_branch_names(branches: &[BranchInfo]) -> Vec<String> {
    branches
        .iter()
        .filter(|b| !b.is_remote)
        .map(|b| b.name.clone())
        .collect()
}

fn parse_remote_branch(name: &str, remotes: &[RemoteInfo]) -> (String, String) {
    let trimmed = name.trim_start_matches("remotes/");
    if let Some((remote, branch)) = trimmed.split_once('/') {
        if remotes.iter().any(|r| r.name == remote) || remote == "origin" {
            return (remote.to_string(), branch.to_string());
        }
    }
    ("origin".into(), trimmed.to_string())
}

fn parse_numstat(diff: &str) -> CompareResult {
    let mut files = 0usize;
    let mut insertions = 0usize;
    let mut deletions = 0usize;
    for line in diff.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3 && parts[0] != "-" && parts[1] != "-" {
            if let (Ok(a), Ok(d)) = (parts[0].parse::<usize>(), parts[1].parse::<usize>()) {
                files += 1;
                insertions += a;
                deletions += d;
            }
        }
    }
    CompareResult { changed_files: files, insertions, deletions }
}

// ==================== 双栏分文件 Diff（原版 SplitDiffViewer 语义） ====================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitKind {
    Context,
    Add,
    Del,
    Placeholder,
    Whitespace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SplitCell {
    num: Option<usize>,
    text: String,
    kind: SplitKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SplitRow {
    Hunk(String),
    Pair { left: SplitCell, right: SplitCell },
}

/// 把按文件解析后的 unified diff 转成左右对齐的 split 行：
/// 删除行在左（旧版本），新增行在右（新版本）；同一 hunk 内删除/新增块按顺序成对对齐，
/// 仅缩进变化的行对标记为 Whitespace（淡色），缺失一侧用 Placeholder 占位。
fn split_rows(file: &DiffFile) -> Vec<SplitRow> {
    let mut rows: Vec<SplitRow> = Vec::new();
    let mut dels: Vec<SplitCell> = Vec::new();
    let mut adds: Vec<SplitCell> = Vec::new();

    fn flush(dels: &mut Vec<SplitCell>, adds: &mut Vec<SplitCell>, rows: &mut Vec<SplitRow>) {
        if dels.is_empty() && adds.is_empty() {
            return;
        }
        let n = dels.len().max(adds.len());
        for i in 0..n {
            let mut left = match dels.get(i) {
                Some(d) => d.clone(),
                None => SplitCell { num: None, text: String::new(), kind: SplitKind::Placeholder },
            };
            let mut right = match adds.get(i) {
                Some(a) => a.clone(),
                None => SplitCell { num: None, text: String::new(), kind: SplitKind::Placeholder },
            };
            if left.kind == SplitKind::Del
                && right.kind == SplitKind::Add
                && left.text.trim() == right.text.trim()
            {
                left.kind = SplitKind::Whitespace;
                right.kind = SplitKind::Whitespace;
            }
            rows.push(SplitRow::Pair { left, right });
        }
        dels.clear();
        adds.clear();
    }

    for line in &file.lines {
        match line.kind {
            DiffLineKind::Hunk => {
                flush(&mut dels, &mut adds, &mut rows);
                rows.push(SplitRow::Hunk(line.text.clone()));
            }
            DiffLineKind::Del => dels.push(SplitCell {
                num: line.old_no,
                text: line.text.clone(),
                kind: SplitKind::Del,
            }),
            DiffLineKind::Add => adds.push(SplitCell {
                num: line.new_no,
                text: line.text.clone(),
                kind: SplitKind::Add,
            }),
            DiffLineKind::Context => {
                flush(&mut dels, &mut adds, &mut rows);
                rows.push(SplitRow::Pair {
                    left: SplitCell { num: line.old_no, text: line.text.clone(), kind: SplitKind::Context },
                    right: SplitCell { num: line.new_no, text: line.text.clone(), kind: SplitKind::Context },
                });
            }
        }
    }
    flush(&mut dels, &mut adds, &mut rows);
    rows
}

fn split_cell_style(kind: SplitKind) -> (Hsla, Hsla, &'static str) {
    match kind {
        SplitKind::Context => (
            super::ui_style::diff_context_c(),
            super::ui_style::fg_c(),
            " ",
        ),
        SplitKind::Add => {
            let (b, f) = super::ui_style::diff_add_c();
            (b, f, "+")
        }
        SplitKind::Del => {
            let (b, f) = super::ui_style::diff_del_c();
            (b, f, "-")
        }
        SplitKind::Placeholder => (
            super::ui_style::surface_alt_c(),
            super::ui_style::code_muted_c(),
            "",
        ),
        SplitKind::Whitespace => {
            let bg = if super::ui_style::is_light_mode() {
                color(0xeef2f7)
            } else {
                tinted(0xffffff, 0.05)
            };
            (bg, super::ui_style::code_muted_c(), " ")
        }
    }
}

pub struct GitView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    // ===== 仓库列表 =====
    pub repos: Vec<RepoRow>,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    status: String,
    status_seq: u64,
    loading: bool,
    // 扫描本地目录
    show_scan: bool,
    scan_input: gpui_kit::Entity<TextareaState>,
    scanning: bool,
    scan_result: Option<usize>,
    scanned_repos: Vec<ScannedRepo>,
    // 添加/编辑仓库 Modal
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_path: gpui_kit::Entity<InputState>,
    form_remote: gpui_kit::Entity<InputState>,
    form_branch: gpui_kit::Entity<InputState>,
    form_validation: Option<(bool, String)>,
    form_validating: bool,
    form_validate_seq: u64,
    form_saving: bool,
    confirm_delete_repo: Option<RepoRow>,
    // ===== 仓库详情 =====
    pub active_repo: Option<RepoRow>,
    repo_loading: bool,
    current_branch: String,
    branches: Vec<BranchInfo>,
    remotes: Vec<RemoteInfo>,
    local_branch_collapsed: bool,
    remote_branch_collapsed: bool,
    selected_branch_filter: Option<String>,
    rebase_in_progress: bool,
    // 变更面板
    status_data: StatusData,
    selected_files: HashSet<String>,
    collapsed_groups: HashSet<String>,
    preview_diff: Option<String>,
    selected_preview_file: Option<String>,
    loading_preview: bool,
    preview_diff_files: Vec<DiffFile>,
    // 提交区
    commit_message_input: gpui_kit::Entity<TextareaState>,
    commit_signoff: bool,
    commit_no_verify: bool,
    committing: bool,
    // 日志
    pub commits: Vec<CommitRow>,
    log_limit: usize,
    log_search: String,
    log_search_input: gpui_kit::Entity<InputState>,
    log_date_from_input: gpui_kit::Entity<InputState>,
    log_date_to_input: gpui_kit::Entity<InputState>,
    log_view_mode: LogViewMode,
    show_author_filter: bool,
    selected_authors: HashSet<String>,
    selected_log_commits: HashSet<String>,
    selected_commit: Option<CommitRow>,
    commit_detail: Option<CommitDetail>,
    loading_diff: bool,
    collapsed_diff_files: HashSet<String>,
    console_input: gpui_kit::Entity<InputState>,
    console_history: Vec<ConsoleEntry>,
    // 顶栏菜单
    show_stash_menu: bool,
    show_git_menu: bool,
    // Stash
    show_stash_dialog: bool,
    show_stash_save: bool,
    stash_message_input: gpui_kit::Entity<InputState>,
    stash_include_untracked: bool,
    stashes: Vec<StashRow>,
    selected_stash: Option<String>,
    stash_preview: String,
    // 分支管理
    show_branches_popup: bool,
    branch_search_input: gpui_kit::Entity<InputState>,
    show_create_branch: bool,
    new_branch_name_input: gpui_kit::Entity<InputState>,
    new_branch_from: String,
    d_new_branch_from: Dropdown,
    show_merge_dialog: bool,
    merge_search_input: gpui_kit::Entity<InputState>,
    merge_target: Option<String>,
    merging: bool,
    show_branch_rename: bool,
    branch_rename_old: String,
    branch_rename_new_input: gpui_kit::Entity<InputState>,
    confirm_delete_branch: Option<(String, bool)>,
    branch_ctx: Option<(String, bool)>,
    // 比较分支
    show_compare_branches: bool,
    d_compare_branch: Dropdown,
    compare_branch_target: String,
    compare_result: Option<CompareResult>,
    // 标签
    show_tags_dialog: bool,
    tags: Vec<TagRow>,
    show_create_tag: bool,
    tag_name_input: gpui_kit::Entity<InputState>,
    tag_commit_input: gpui_kit::Entity<InputState>,
    tag_message_input: gpui_kit::Entity<InputState>,
    confirm_delete_tag: Option<String>,
    // 推送 / 拉取
    show_push_dialog: bool,
    d_push_remote: Dropdown,
    push_remote: String,
    push_branch_input: gpui_kit::Entity<InputState>,
    push_force: bool,
    push_set_upstream: bool,
    push_unpushed: Vec<CommitRow>,
    pushing: bool,
    show_pull_dialog: bool,
    d_pull_remote: Dropdown,
    pull_remote: String,
    pull_branch_input: gpui_kit::Entity<InputState>,
    d_pull_mode: Dropdown,
    pull_rebase: bool,
    pull_auto_stash: bool,
    pulling: bool,
    // 变基
    show_rebase_dialog: bool,
    d_rebase_target: Dropdown,
    rebase_target: String,
    rebasing: bool,
    // 修改上次提交
    show_amend_dialog: bool,
    amend_message_input: gpui_kit::Entity<TextareaState>,
    amend_no_edit: bool,
    amending: bool,
    // 右键菜单
    file_ctx: Option<FileCtx>,
    log_ctx: Option<CommitRow>,
    // 文件历史 / 作者
    file_history: Option<(String, Vec<FileHistoryRow>)>,
    blame_dialog: Option<(String, String)>,
    // 提交操作确认/比较
    confirm_cherry: Option<String>,
    confirm_revert: Option<String>,
    confirm_checkout: Option<(String, bool)>,
    confirm_file_action: Option<(String, String)>,
    confirm_stash_action: Option<(String, String)>,
    // 重置到提交
    show_reset_dialog: bool,
    reset_target_input: gpui_kit::Entity<InputState>,
    d_reset_mode: Dropdown,
    reset_mode: String,
    resetting: bool,
    show_cherry_multi: bool,
    cherry_multi_no_commit: bool,
    show_compare_commits: bool,
    compare_commits_from_input: gpui_kit::Entity<InputState>,
    compare_commits_to_input: gpui_kit::Entity<InputState>,
    compare_commits_diff: Option<String>,
    show_get_file_revision: bool,
    get_file_commit_input: gpui_kit::Entity<InputState>,
    get_file_path_input: gpui_kit::Entity<InputState>,
    show_file_preview: Option<(String, String)>,
    // 子模块
    show_submodules_dialog: bool,
    submodules: Vec<SubmoduleRow>,
    sm_loading: bool,
    // 下拉重建标记 / 待回填输入
    needs_dropdown_sync: bool,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    pending_textareas: Vec<(gpui_kit::Entity<TextareaState>, String)>,
    picker: FilePickerState,
}

impl GitView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索仓库..."));
        let scan_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("/home/user/projects\n/home/user/workspace")
        });
        let form_name = cx.new(|cx| InputState::new(window, cx).placeholder("仓库名称（留空将自动从路径提取）"));
        let form_path = cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/your/repo"));
        let form_remote = cx.new(|cx| InputState::new(window, cx).placeholder("https://github.com/user/repo.git"));
        let form_branch = cx.new(|cx| InputState::new(window, cx).placeholder("main"));
        let reset_target_input = cx.new(|cx| InputState::new(window, cx).placeholder("HEAD~1, abc1234, etc."));
        let commit_message_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("输入提交信息...")
        });
        let log_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索..."));
        let log_date_from_input = cx.new(|cx| InputState::new(window, cx).placeholder("起始"));
        let log_date_to_input = cx.new(|cx| InputState::new(window, cx).placeholder("结束"));
        let console_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入 git 命令参数..."));
        let stash_message_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入 stash 描述..."));
        let branch_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索分支..."));
        let new_branch_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("feature/xxx"));
        let merge_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索分支..."));
        let branch_rename_new_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入新的分支名称..."));
        let tag_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("v1.0.0"));
        let tag_commit_input = cx.new(|cx| InputState::new(window, cx).placeholder("HEAD"));
        let tag_message_input = cx.new(|cx| InputState::new(window, cx).placeholder("Tag 描述..."));
        let push_branch_input = cx.new(|cx| InputState::new(window, cx).placeholder("默认当前分支"));
        let pull_branch_input = cx.new(|cx| InputState::new(window, cx).placeholder("默认当前分支"));
        let amend_message_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("输入新的提交信息 (留空则使用原信息)")
        });
        let compare_commits_from_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入提交哈希或引用 (如 HEAD~5)"));
        let compare_commits_to_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入提交哈希或引用 (如 HEAD)"));
        let get_file_commit_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入提交哈希或引用"));
        let get_file_path_input = cx.new(|cx| InputState::new(window, cx).placeholder("path/to/file.txt"));

        cx.subscribe(&query_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.query = this.query_input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&log_search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.log_search = this.log_search_input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&console_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.exec_console_command(cx);
            }
        })
        .detach();
        cx.subscribe(&form_path, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                let path = this.form_path.read(cx).value().to_string();
                this.schedule_form_validation(path, cx);
            }
        })
        .detach();

        // 输入变更后重绘（用于按钮禁用态、过滤列表与内联校验展示）
        for inp in [
            &log_date_from_input, &log_date_to_input,
            &branch_search_input, &merge_search_input, &new_branch_name_input,
            &branch_rename_new_input, &tag_name_input,
            &push_branch_input, &pull_branch_input, &compare_commits_from_input,
            &compare_commits_to_input, &get_file_commit_input, &get_file_path_input,
            &reset_target_input,
        ] {
            cx.subscribe(inp, |_this, _i, _ev: &InputEvent, cx| cx.notify()).detach();
        }
        for ta in [&commit_message_input, &amend_message_input] {
            cx.subscribe(ta, |_this, _i, _ev: &InputEvent, cx| cx.notify()).detach();
        }

        let mut view = Self {
            bridge,
            window: window.window_handle(),
            repos: Vec::new(),
            query: String::new(),
            query_input,
            status: String::new(),
            status_seq: 0,
            loading: true,
            show_scan: false,
            scan_input,
            scanning: false,
            scan_result: None,
            scanned_repos: Vec::new(),
            form_open: false,
            form_id: String::new(),
            form_name,
            form_path,
            form_remote,
            form_branch,
            form_validation: None,
            form_validating: false,
            form_validate_seq: 0,
            form_saving: false,
            confirm_delete_repo: None,
            active_repo: None,
            repo_loading: false,
            current_branch: String::new(),
            branches: Vec::new(),
            remotes: Vec::new(),
            local_branch_collapsed: false,
            remote_branch_collapsed: true,
            selected_branch_filter: None,
            rebase_in_progress: false,
            status_data: StatusData::default(),
            selected_files: HashSet::new(),
            collapsed_groups: HashSet::new(),
            preview_diff: None,
            selected_preview_file: None,
            loading_preview: false,
            preview_diff_files: Vec::new(),
            commit_message_input,
            commit_signoff: false,
            commit_no_verify: false,
            committing: false,
            commits: Vec::new(),
            log_limit: 50,
            log_search: String::new(),
            log_search_input,
            log_date_from_input,
            log_date_to_input,
            log_view_mode: LogViewMode::Table,
            show_author_filter: false,
            selected_authors: HashSet::new(),
            selected_log_commits: HashSet::new(),
            selected_commit: None,
            commit_detail: None,
            loading_diff: false,
            collapsed_diff_files: HashSet::new(),
            console_input,
            console_history: Vec::new(),
            show_stash_menu: false,
            show_git_menu: false,
            show_stash_dialog: false,
            show_stash_save: false,
            stash_message_input,
            stash_include_untracked: false,
            stashes: Vec::new(),
            selected_stash: None,
            stash_preview: String::new(),
            show_branches_popup: false,
            branch_search_input,
            show_create_branch: false,
            new_branch_name_input,
            new_branch_from: String::new(),
            d_new_branch_from: Dropdown::new(Vec::new(), None, window, cx),
            show_merge_dialog: false,
            merge_search_input,
            merge_target: None,
            merging: false,
            show_branch_rename: false,
            branch_rename_old: String::new(),
            branch_rename_new_input,
            confirm_delete_branch: None,
            branch_ctx: None,
            show_compare_branches: false,
            d_compare_branch: Dropdown::new(Vec::new(), None, window, cx),
            compare_branch_target: String::new(),
            compare_result: None,
            show_tags_dialog: false,
            tags: Vec::new(),
            show_create_tag: false,
            tag_name_input,
            tag_commit_input,
            tag_message_input,
            confirm_delete_tag: None,
            show_push_dialog: false,
            d_push_remote: Dropdown::new(Vec::new(), None, window, cx),
            push_remote: String::new(),
            push_branch_input,
            push_force: false,
            push_set_upstream: false,
            push_unpushed: Vec::new(),
            pushing: false,
            show_pull_dialog: false,
            d_pull_remote: Dropdown::new(Vec::new(), None, window, cx),
            pull_remote: String::new(),
            pull_branch_input,
            d_pull_mode: Dropdown::new(Vec::new(), None, window, cx),
            pull_rebase: false,
            pull_auto_stash: false,
            pulling: false,
            show_rebase_dialog: false,
            d_rebase_target: Dropdown::new(Vec::new(), None, window, cx),
            rebase_target: String::new(),
            rebasing: false,
            show_amend_dialog: false,
            amend_message_input,
            amend_no_edit: false,
            amending: false,
            file_ctx: None,
            log_ctx: None,
            file_history: None,
            blame_dialog: None,
            confirm_cherry: None,
            confirm_revert: None,
            confirm_checkout: None,
            confirm_file_action: None,
            confirm_stash_action: None,
            show_reset_dialog: false,
            reset_target_input,
            d_reset_mode: Dropdown::new(Vec::new(), None, window, cx),
            reset_mode: "hard".into(),
            resetting: false,
            show_cherry_multi: false,
            cherry_multi_no_commit: false,
            show_compare_commits: false,
            compare_commits_from_input,
            compare_commits_to_input,
            compare_commits_diff: None,
            show_get_file_revision: false,
            get_file_commit_input,
            get_file_path_input,
            show_file_preview: None,
            show_submodules_dialog: false,
            submodules: Vec::new(),
            sm_loading: false,
            needs_dropdown_sync: true,
            pending_inputs: Vec::new(),
            pending_textareas: Vec::new(),
            picker: FilePickerState::new("git-fp"),
        };
        view.sync_dropdowns(window, cx);
        view.reload(cx);
        view
    }

    fn queue_input(&mut self, input: &gpui_kit::Entity<InputState>, value: &str) {
        self.pending_inputs.push((input.clone(), value.to_string()));
    }
    fn queue_textarea(&mut self, input: &gpui_kit::Entity<TextareaState>, value: &str) {
        self.pending_textareas.push((input.clone(), value.to_string()));
    }

    fn set_status(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.status = msg.into();
        self.status_seq = self.status_seq.wrapping_add(1);
        let seq = self.status_seq;
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        self.bridge.tokio_handle().spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(2800)).await;
            let _ = tx.send(());
        });
        let h = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            let _ = rx.await;
            let _ = h.update(app, |v, cx| {
                if v.status_seq == seq {
                    v.status.clear();
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = false;

        // 新建分支：基于
        let mut base_opts = vec![format!("当前分支 ({})", if self.current_branch.is_empty() { "HEAD" } else { &self.current_branch })];
        for b in self.branches.iter().filter(|b| !b.is_remote) {
            base_opts.push(b.name.clone());
        }
        for b in self.branches.iter().filter(|b| b.is_remote) {
            base_opts.push(b.name.clone());
        }
        let base_sel = if self.new_branch_from.is_empty() {
            0
        } else {
            base_opts.iter().position(|x| x == &self.new_branch_from).unwrap_or(0)
        };
        self.d_new_branch_from = Dropdown::new(base_opts, Some(base_sel), window, cx);
        on_select_confirm(&self.d_new_branch_from.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if label.starts_with("当前分支") {
                    v.new_branch_from.clear();
                } else {
                    v.new_branch_from = label;
                }
                cx.notify();
            }
        });

        // 比较分支 / 变基下拉：原版把当前分支置为 disabled，这里按可选值过滤掉当前分支
        let local_all = local_branch_names(&self.branches);
        let local_names: Vec<String> = local_all
            .iter()
            .filter(|n| n.as_str() != self.current_branch.as_str())
            .cloned()
            .collect();
        let compare_sel = local_names.iter().position(|n| n == &self.compare_branch_target);
        self.d_compare_branch = Dropdown::new(local_names.clone(), compare_sel, window, cx);
        on_select_confirm(&self.d_compare_branch.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.compare_branch_target = label;
                v.compare_result = None;
                v.do_compare_branches(cx);
                cx.notify();
            }
        });

        // 推送远程
        let push_opts: Vec<String> = if self.remotes.is_empty() {
            vec!["（未配置远程）".into()]
        } else {
            self.remotes.iter().map(|r| r.name.clone()).collect()
        };
        let push_sel = push_opts.iter().position(|r| r == &self.push_remote).or(Some(0));
        self.d_push_remote = Dropdown::new(push_opts, push_sel, window, cx);
        on_select_confirm(&self.d_push_remote.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if !label.starts_with("（") {
                    v.push_remote = label;
                }
                cx.notify();
            }
        });

        // 拉取远程
        let pull_opts: Vec<String> = if self.remotes.is_empty() {
            vec!["（未配置远程）".into()]
        } else {
            self.remotes.iter().map(|r| r.name.clone()).collect()
        };
        let pull_sel = pull_opts.iter().position(|r| r == &self.pull_remote).or(Some(0));
        self.d_pull_remote = Dropdown::new(pull_opts, pull_sel, window, cx);
        on_select_confirm(&self.d_pull_remote.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if !label.starts_with("（") {
                    v.pull_remote = label;
                }
                cx.notify();
            }
        });

        // 拉取方式
        let pull_mode_opts = vec!["合并".to_string(), "变基".to_string()];
        self.d_pull_mode = Dropdown::new(pull_mode_opts, Some(if self.pull_rebase { 1 } else { 0 }), window, cx);
        on_select_confirm(&self.d_pull_mode.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.pull_rebase = label == "变基";
                cx.notify();
            }
        });

        // 变基目标
        let reb_sel = local_names.iter().position(|n| n == &self.rebase_target);
        self.d_rebase_target = Dropdown::new(local_names, reb_sel, window, cx);
        on_select_confirm(&self.d_rebase_target.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.rebase_target = label;
                cx.notify();
            }
        });

        // 重置模式（对齐原版 GitFormDialogs 的 Soft / Mixed / Hard 选项）
        let reset_opts = vec![
            "Soft — 保留变更到暂存区".to_string(),
            "Mixed — 保留变更到工作区 (默认)".to_string(),
            "Hard — 丢弃所有变更".to_string(),
        ];
        let reset_sel = match self.reset_mode.as_str() {
            "soft" => 0,
            "mixed" => 1,
            _ => 2,
        };
        self.d_reset_mode = Dropdown::new(reset_opts, Some(reset_sel), window, cx);
        on_select_confirm(&self.d_reset_mode.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.reset_mode = if label.starts_with("Soft") {
                    "soft"
                } else if label.starts_with("Mixed") {
                    "mixed"
                } else {
                    "hard"
                }
                .to_string();
                cx.notify();
            }
        });
    }

    fn active_path(&self) -> Option<String> {
        self.active_repo.as_ref().map(|r| r.path.clone())
    }

    // ==================== 仓库列表加载 / CRUD ====================

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                Ok(core.db_read(|conn| {
                    let mut stmt = conn
                        .prepare("SELECT id, name, path, remote, branch, lastOpened FROM git_repos ORDER BY updatedAt DESC")
                        .map_err(|e| e.to_string())?;
                    let rows = stmt
                        .query_map([], |r| {
                            let g = |k: &str| r.get::<_, Option<String>>(k).unwrap_or(None).unwrap_or_default();
                            Ok(json!({
                                "id": g("id"), "name": g("name"), "path": g("path"),
                                "remote": g("remote"), "branch": g("branch"), "lastOpened": g("lastOpened"),
                            }))
                        })
                        .map_err(|e| e.to_string())?;
                    Ok::<Vec<Value>, String>(rows.filter_map(|r| r.ok()).collect())
                })??)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.loading = false;
                    match res {
                        Ok(v) => {
                            this.repos = v.iter().map(RepoRow::from_value).collect();
                            if let Some(id) = this.active_repo.as_ref().map(|r| r.id.clone()) {
                                if let Some(r) = this.repos.iter().find(|r| r.id == id).cloned() {
                                    this.active_repo = Some(r.clone());
                                }
                            }
                        }
                        Err(e) => {
                            this.set_status(format!("读取 Git 仓库失败: {}", e), cx);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    /// 输入路径时防抖校验（对齐原版 GitRepoList 的 500ms 延迟校验 + validationStatus 状态条）。
    fn schedule_form_validation(&mut self, path: String, cx: &mut Context<Self>) {
        self.form_validate_seq = self.form_validate_seq.wrapping_add(1);
        let seq = self.form_validate_seq;
        let trimmed = path.trim().to_string();
        if trimmed.is_empty() {
            self.form_validating = false;
            self.form_validation = None;
            cx.notify();
            return;
        }
        self.form_validating = true;
        self.form_validation = None;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        bridge.tokio_handle().spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
            let _ = tx.send(());
        });
        cx.spawn(async move |_this, app| {
            if rx.await.is_err() {
                return;
            }
            let _ = handle.update(app, move |v, cx| {
                if v.form_validate_seq != seq || !v.form_open {
                    return;
                }
                let path_c = trimmed.clone();
                let handle2 = cx.entity().clone();
                let bridge2 = v.bridge.clone();
                bridge2.request(
                    cx,
                    move |_core| async move {
                        supertool_core::logic::git::validate_repo_path(path_c)
                    },
                    move |res, app| {
                        let _ = handle2.update(app, move |this, cx| {
                            if this.form_validate_seq != seq {
                                return;
                            }
                            this.form_validating = false;
                            match res {
                                Ok(v) => {
                                    if v.get("valid").and_then(Value::as_bool).unwrap_or(false) {
                                        let editing = !this.form_id.is_empty();
                                        let name_now = this.form_name.read(cx).value().trim().to_string();
                                        if !editing && name_now.is_empty() {
                                            let p = this.form_path.read(cx).value().to_string();
                                            let auto = extract_name_from_path(&p);
                                            let name_input = this.form_name.clone();
                                            queue_input(&mut this.pending_inputs, &name_input, &auto);
                                        }
                                        this.form_validation = Some((true, "✓ 有效的 Git 仓库".into()));
                                    } else {
                                        let err = v
                                            .get("error")
                                            .and_then(Value::as_str)
                                            .unwrap_or("无效的 Git 仓库路径");
                                        this.form_validation =
                                            Some((false, format!("✗ {}", localize_repo_path_error(err))));
                                    }
                                }
                                Err(e) => {
                                    this.form_validation = Some((
                                        false,
                                        format!("✗ 校验失败: {}", localize_repo_path_error(&e)),
                                    ));
                                }
                            }
                            cx.notify();
                        });
                    },
                );
            });
        })
        .detach();
    }

    fn open_add(&mut self, cx: &mut Context<Self>) {
        self.form_id.clear();
        self.form_open = true;
        self.form_validate_seq = self.form_validate_seq.wrapping_add(1);
        self.form_validating = false;
        self.form_validation = None;
        queue_input(&mut self.pending_inputs, &self.form_name, "");
        queue_input(&mut self.pending_inputs, &self.form_path, "");
        queue_input(&mut self.pending_inputs, &self.form_remote, "");
        queue_input(&mut self.pending_inputs, &self.form_branch, "");
        cx.notify();
    }

    fn open_edit(&mut self, row: RepoRow, cx: &mut Context<Self>) {
        self.form_id = row.id.clone();
        self.form_open = true;
        self.form_validate_seq = self.form_validate_seq.wrapping_add(1);
        self.form_validating = false;
        self.form_validation = None;
        queue_input(&mut self.pending_inputs, &self.form_name, &row.name);
        queue_input(&mut self.pending_inputs, &self.form_path, &row.path);
        queue_input(&mut self.pending_inputs, &self.form_remote, &row.remote);
        queue_input(&mut self.pending_inputs, &self.form_branch, &row.branch);
        cx.notify();
    }

    pub fn open_add_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_add(cx);
    }

    pub fn open_create_branch_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_create_branch(None, cx);
    }

    pub fn open_branch_popup_for_demo(&mut self, cx: &mut Context<Self>) {
        self.show_branches_popup = true;
        let e = self.branch_search_input.clone();
        queue_input(&mut self.pending_inputs, &e, "");
        cx.notify();
    }

    pub fn open_push_dialog_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_push_dialog(cx);
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form_open = false;
        self.form_id.clear();
        self.form_validate_seq = self.form_validate_seq.wrapping_add(1);
        self.form_validating = false;
        self.form_validation = None;
        cx.notify();
    }

    fn pick_directory(&mut self, cx: &mut Context<Self>) {
        let existing = self.form_path.read(cx).value().to_string();
        self.picker.open("选择 Git 仓库本地路径", true, &[], &existing);
        cx.notify();
    }

    fn save_form(&mut self, cx: &mut Context<Self>) {
        if self.form_saving {
            return;
        }
        let name_raw = self.form_name.read(cx).value().trim().to_string();
        let path = self.form_path.read(cx).value().trim().to_string();
        let remote = self.form_remote.read(cx).value().trim().to_string();
        let branch = self.form_branch.read(cx).value().trim().to_string();
        let name = if name_raw.is_empty() { extract_name_from_path(&path) } else { name_raw };
        if path.is_empty() {
            self.form_validation = Some((false, "请输入或选择一个 Git 仓库路径".into()));
            self.set_status("请输入仓库路径", cx);
            return;
        }
        if name.is_empty() {
            self.form_validation = Some((false, "仓库名称不能为空".into()));
            cx.notify();
            return;
        }
        let editing = !self.form_id.is_empty();
        let id = self.form_id.clone();
        self.form_saving = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if !editing {
                    let v = supertool_core::logic::git::validate_repo_path(path.clone()).map_err(|e| e)?;
                    if !v.get("valid").and_then(Value::as_bool).unwrap_or(false) {
                        let err = v.get("error").and_then(Value::as_str).unwrap_or("无效的 Git 仓库路径");
                        return Err(format!("✗ {}", localize_repo_path_error(err)));
                    }
                }
                let remote_opt = if remote.is_empty() { None } else { Some(remote.as_str()) };
                let branch_opt = if branch.is_empty() { None } else { Some(branch.as_str()) };
                if editing {
                    core.update_git_repo(&id, &name, &path, remote_opt, branch_opt).map_err(|e| e)?;
                } else {
                    core.add_git_repo(&name, &path, remote_opt, branch_opt).map_err(|e| e)?;
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.form_saving = false;
                    match res {
                        Ok(_) => {
                            this.form_open = false;
                            this.form_id.clear();
                            this.form_validate_seq = this.form_validate_seq.wrapping_add(1);
                            this.form_validating = false;
                            this.form_validation = None;
                            this.set_status(if editing { "仓库信息已更新" } else { "仓库已添加" }, cx);
                            this.reload(cx);
                        }
                        Err(e) => {
                            this.form_validating = false;
                            this.form_validation = Some((false, e.clone()));
                            this.set_status(format!("保存失败: {}", e), cx);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn perform_delete_repo(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete_repo = None;
        let id_cb = id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.delete_git_repo(&id).map_err(|e| e)?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            if this.active_repo.as_ref().map(|r| r.id.as_str()) == Some(id_cb.as_str()) {
                                this.active_repo = None;
                            }
                            this.set_status("仓库已删除（未触碰磁盘文件）", cx);
                            this.reload(cx);
                        }
                        Err(e) => this.set_status(format!("删除失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_scan(&mut self, cx: &mut Context<Self>) {
        let raw = self.scan_input.read(cx).value().to_string();
        let dirs: Vec<String> = raw
            .split('\n')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if dirs.is_empty() {
            self.set_status("请至少输入一个工作目录路径", cx);
            return;
        }
        self.scanning = true;
        self.scanned_repos.clear();
        self.scan_result = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::scan_local_repos(Some(dirs.clone()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.scanning = false;
                    match res {
                        Ok(v) => {
                            this.scanned_repos = v
                                .iter()
                                .filter_map(|r| {
                                    let path = r.get("path").and_then(Value::as_str)?.to_string();
                                    let name = r.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                                    Some(ScannedRepo { name, path })
                                })
                                .collect();
                            this.scan_result = Some(this.scanned_repos.len());
                            let n = this.scanned_repos.len();
                            this.set_status(
                                if n == 0 { "未找到 Git 仓库".to_string() } else { format!("发现 {} 个 Git 仓库", n) },
                                cx,
                            );
                        }
                        Err(e) => {
                            this.scan_result = Some(0);
                            this.set_status(format!("扫描失败: {}", e), cx);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn add_scanned_repo(&mut self, repo: ScannedRepo, cx: &mut Context<Self>) {
        if self.repos.iter().any(|r| r.path == repo.path) {
            return;
        }
        let path = repo.path.clone();
        let name = repo.name.clone();
        let name_cb = name.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.add_git_repo(&name, &path, None, None).map_err(|e| e)?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("已添加仓库「{}」", name_cb), cx);
                            this.reload(cx);
                        }
                        Err(e) => this.set_status(format!("添加失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn open_repo(&mut self, row: RepoRow, cx: &mut Context<Self>) {
        let path = row.path.clone();
        let id = row.id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let v = supertool_core::logic::git::validate_repo_path(path.clone())?;
                if !v.get("valid").and_then(Value::as_bool).unwrap_or(false) {
                    let err = v.get("error").and_then(Value::as_str).unwrap_or("路径不存在或不是 Git 仓库");
                    return Err(format!("仓库路径无效: {}", err));
                }
                let now = chrono::Utc::now().to_rfc3339();
                let _ = core.db_write(move |conn| {
                    conn.execute(
                        "UPDATE git_repos SET lastOpened=?2 WHERE id=?1",
                        rusqlite::params![id, now],
                    )
                    .map_err(|e| e.to_string())
                });
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.active_repo = Some(row.clone());
                            this.current_branch.clear();
                            this.branches.clear();
                            this.remotes.clear();
                            this.selected_branch_filter = None;
                            this.selected_files.clear();
                            this.collapsed_groups.clear();
                            this.selected_commit = None;
                            this.commit_detail = None;
                            this.preview_diff = None;
                            this.selected_preview_file = None;
                            this.preview_diff_files.clear();
                            this.log_limit = 50;
                            this.log_search.clear();
                            queue_input(&mut this.pending_inputs, &this.log_search_input, "");
                            this.selected_authors.clear();
                            this.selected_log_commits.clear();
                            this.selected_commit = None;
                            this.commit_detail = None;
                            this.set_status(format!("打开仓库: {}", row.name), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(e, cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.active_repo = None;
        self.selected_commit = None;
        self.commit_detail = None;
        self.preview_diff = None;
        self.preview_diff_files.clear();
        self.status.clear();
        cx.notify();
        self.reload(cx);
    }

    fn refresh_repo(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let limit = self.log_limit;
        self.repo_loading = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let current_val = supertool_core::logic::git::git_current_branch(&path).await?;
                let current = current_val
                    .get("branch")
                    .or_else(|| current_val.get("current"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let branches_val = supertool_core::logic::git::git_branches(&path).await?;
                let remotes_val = supertool_core::logic::git::git_remotes(&path).await.unwrap_or(json!({"remotes": []}));
                let status_val = supertool_core::logic::git::git_status(&path).await?;
                let commits_val = supertool_core::logic::git::git_log(&path, Some(limit)).await?;
                let rebase = std::path::Path::new(&path).join(".git/rebase-merge").exists()
                    || std::path::Path::new(&path).join(".git/rebase-apply").exists();
                let remotes = parse_remotes(&remotes_val);
                let branches = parse_git_branches(&branches_val, &remotes, &current);
                let mut status = parse_status(&status_val);
                if let Some(cur) = branches.iter().find(|b| !b.is_remote && (b.is_current || b.name == current)) {
                    status.ahead = cur.ahead;
                    status.behind = cur.behind;
                }
                let commits = parse_commits(&commits_val);
                Ok(RepoSnapshot { current_branch: current, branches, remotes, status, commits, rebase_in_progress: rebase })
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.repo_loading = false;
                    match res {
                        Ok(snap) => {
                            this.current_branch = snap.current_branch;
                            this.branches = snap.branches;
                            this.remotes = snap.remotes;
                            this.status_data = snap.status;
                            this.commits = snap.commits;
                            this.rebase_in_progress = snap.rebase_in_progress;
                            let valid: HashSet<String> = this.status_data.all_files().into_iter().collect();
                            this.selected_files.retain(|f| valid.contains(f));
                            this.needs_dropdown_sync = true;
                        }
                        Err(e) => this.set_status(format!("刷新仓库失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }
    fn toggle_group(&mut self, group: &str, cx: &mut Context<Self>) {
        if self.collapsed_groups.contains(group) {
            self.collapsed_groups.remove(group);
        } else {
            self.collapsed_groups.insert(group.to_string());
        }
        cx.notify();
    }

    fn toggle_file_select(&mut self, file: &str, cx: &mut Context<Self>) {
        if self.selected_files.contains(file) {
            self.selected_files.remove(file);
        } else {
            self.selected_files.insert(file.to_string());
        }
        cx.notify();
    }

    fn select_all_files(&mut self, cx: &mut Context<Self>) {
        for f in self.status_data.all_files() {
            self.selected_files.insert(f);
        }
        cx.notify();
    }

    fn preview_file(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        self.selected_preview_file = Some(file.clone());
        self.loading_preview = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_diff(&path, Some(&file)).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.loading_preview = false;
                    match res {
                        Ok(v) => {
                            let diff = v.get("diff").and_then(Value::as_str).unwrap_or("").to_string();
                            this.preview_diff_files = parse_unified_diff(&diff);
                            this.preview_diff = Some(diff);
                        }
                        Err(e) => {
                            this.preview_diff = None;
                            this.preview_diff_files.clear();
                            this.selected_preview_file = None;
                            this.set_status(format!("加载预览失败: {}", e), cx);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn clear_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_diff = None;
        self.preview_diff_files.clear();
        self.selected_preview_file = None;
        cx.notify();
    }

    fn do_commit(&mut self, push: bool, cx: &mut Context<Self>) {
        if self.committing {
            return;
        }
        let message = self.commit_message_input.read(cx).value().trim().to_string();
        let files: Vec<String> = self.selected_files.iter().cloned().collect();
        if message.is_empty() {
            self.set_status("请输入提交信息", cx);
            return;
        }
        if files.is_empty() {
            self.set_status("请选择要提交的文件", cx);
            return;
        }
        let Some(path) = self.active_path() else { return };
        let signoff = self.commit_signoff;
        let no_verify = self.commit_no_verify;
        self.committing = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                // 仅暂存选中的文件；已从索引删除（已暂存删除）的路径不再重复 git add，
                // 否则 git 会报 "pathspec did not match any files"。
                let mut add_files: Vec<String> = Vec::new();
                for f in &files {
                    let full = std::path::Path::new(&path).join(f);
                    let should_add = if full.exists() {
                        true
                    } else {
                        let args = vec!["ls-files".to_string(), "--".to_string(), f.clone()];
                        match supertool_core::logic::git::git_raw_command(&path, &args).await {
                            Ok(out) => !out.trim().is_empty(),
                            Err(_) => false,
                        }
                    };
                    if should_add {
                        add_files.push(f.clone());
                    }
                }
                if !add_files.is_empty() {
                    let file_refs: Vec<&str> = add_files.iter().map(|s| s.as_str()).collect();
                    supertool_core::logic::git::git_add(&path, &file_refs).await?;
                }
                supertool_core::logic::git::git_commit(
                    &path,
                    &message,
                    None,
                    signoff,
                    no_verify,
                )
                .await?;
                if push {
                    supertool_core::logic::git::git_push(&path).await?;
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.committing = false;
                    match res {
                        Ok(_) => {
                            queue_textarea(&mut this.pending_textareas, &this.commit_message_input, "");
                            this.selected_files.clear();
                            this.set_status(if push { "提交并推送成功" } else { "提交成功" }, cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("提交失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn checkout_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let branch_cb = branch.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_checkout(&path, &branch).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("已切换到分支 {}", branch_cb), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("切换分支失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn checkout_remote_branch(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let (remote, branch) = parse_remote_branch(&name, &self.remotes);
        let branch_cb = branch.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_checkout_remote_branch(&path, &remote, &branch).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("已检出远程分支 {}", branch_cb), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("检出失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_create_branch(&mut self, from: Option<String>, cx: &mut Context<Self>) {
        self.show_branches_popup = false;
        self.branch_ctx = None;
        self.show_create_branch = true;
        self.new_branch_from = from.unwrap_or_default();
        queue_input(&mut self.pending_inputs, &self.new_branch_name_input, "");
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn do_create_branch(&mut self, cx: &mut Context<Self>) {
        let name = self.new_branch_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.set_status("请输入分支名", cx);
            return;
        }
        let Some(path) = self.active_path() else { return };
        let from = if self.new_branch_from.is_empty() { None } else { Some(self.new_branch_from.clone()) };
        let from_cb = from.clone();
        let name_cb = name.clone();
        self.show_create_branch = false;
        queue_input(&mut self.pending_inputs, &self.new_branch_name_input, "");
        self.new_branch_from.clear();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_create_branch(&path, &name, from_cb.as_deref()).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("分支 {} 已创建", name_cb), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("创建分支失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_merge_dialog(&mut self, from: Option<String>, cx: &mut Context<Self>) {
        self.show_branches_popup = false;
        self.branch_ctx = None;
        self.show_merge_dialog = true;
        self.merge_target = from;
        queue_input(&mut self.pending_inputs, &self.merge_search_input, "");
        cx.notify();
    }

    fn do_merge(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.merge_target.clone() else { return };
        let Some(path) = self.active_path() else { return };
        if self.merging {
            return;
        }
        self.merging = true;
        let target_cb = target.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_merge(&path, &target).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.merging = false;
                    match res {
                        Ok(_) => {
                            this.show_merge_dialog = false;
                            this.show_branches_popup = false;
                            this.merge_target = None;
                            this.set_status(format!("已合并分支 {}", target_cb), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("合并失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_branch_rename(&mut self, old: String, cx: &mut Context<Self>) {
        self.show_branches_popup = false;
        self.branch_ctx = None;
        self.branch_rename_old = old;
        self.show_branch_rename = true;
        queue_input(&mut self.pending_inputs, &self.branch_rename_new_input, "");
        cx.notify();
    }

    fn do_branch_rename(&mut self, cx: &mut Context<Self>) {
        let new_name = self.branch_rename_new_input.read(cx).value().trim().to_string();
        if new_name.is_empty() {
            self.set_status("请输入新的分支名称", cx);
            return;
        }
        let Some(path) = self.active_path() else { return };
        let old = self.branch_rename_old.clone();
        self.show_branch_rename = false;
        let new_cb = new_name.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_rename_branch(&path, &old, &new_name).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("分支已重命名为 {}", new_cb), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("重命名失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn perform_delete_branch(&mut self, name: String, is_remote: bool, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        self.confirm_delete_branch = None;
        let (remote, branch) = parse_remote_branch(&name, &self.remotes);
        let name_cb = name.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                if is_remote {
                    supertool_core::logic::git::git_delete_remote_branch(&path, &remote, &branch).await?;
                } else {
                    supertool_core::logic::git::git_delete_branch(&path, &name, false).await?;
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("已删除分支 {}", name_cb), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("删除分支失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_compare_branches(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        self.show_branches_popup = false;
        self.branch_ctx = None;
        self.show_compare_branches = true;
        self.compare_result = None;
        if let Some(t) = target {
            self.compare_branch_target = t;
        }
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn do_compare_branches(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let target = self.compare_branch_target.clone();
        if target.is_empty() {
            return;
        }
        let cur = self.current_branch.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let args = vec!["diff".to_string(), "--numstat".into(), format!("{}...{}", cur, target)];
                let out = supertool_core::logic::git::git_raw_command(&path, &args).await;
                let res = match out {
                    Ok(s) => parse_numstat(&s),
                    Err(_) => CompareResult { changed_files: 0, insertions: 0, deletions: 0 },
                };
                Ok(res)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(r) => this.compare_result = Some(r),
                        Err(e) => this.set_status(format!("对比失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    // ==================== 文件右键菜单 ====================

    fn file_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let Some(ctx) = self.file_ctx.clone() else { return };
        self.file_ctx = None;
        let file = ctx.file.clone();
        match action {
            "diff" => self.preview_file(file, cx),
            "history" => self.load_file_history(file, cx),
            "blame" => self.load_file_blame(file, cx),
            "compareBranch" => self.open_compare_branches(None, cx),
            "discard" | "add" | "reset" | "gitignore" => {
                self.confirm_file_action = Some((action.to_string(), file));
                cx.notify();
            }
            _ => {}
        }
    }

    fn file_write_action(&mut self, action: &str, file: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let action = action.to_string();
        let action_cb = action.clone();
        let file_cb = file.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                match action.as_str() {
                    "discard" => {
                        supertool_core::logic::git::git_discard_changes(&path, &file).await?;
                    }
                    "add" => {
                        supertool_core::logic::git::git_add(&path, &[file.as_str()]).await?;
                    }
                    "reset" => {
                        supertool_core::logic::git::git_reset(&path, Some(&file)).await?;
                    }
                    "gitignore" => {
                        let gi = std::path::Path::new(&path).join(".gitignore");
                        let mut content = std::fs::read_to_string(&gi).unwrap_or_default();
                        let exists = content.lines().any(|l| l.trim() == file.trim());
                        if !exists {
                            if !content.is_empty() && !content.ends_with('\n') {
                                content.push('\n');
                            }
                            content.push_str(&file);
                            content.push('\n');
                            std::fs::write(&gi, content).map_err(|e| format!("写入 .gitignore 失败: {}", e))?;
                        }
                    }
                    _ => {}
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            let label = match action_cb.as_str() {
                                "discard" => "已撤销更改",
                                "add" => "已添加到暂存区",
                                "reset" => "已从暂存区移除",
                                "gitignore" => "已添加到 .gitignore",
                                _ => "完成",
                            };
                            this.set_status(label, cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("操作失败 ({}): {}", file_cb, e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn load_file_history(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let file_cb = file.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_file_history(&path, &file, Some(20)).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let rows = v
                                .get("commits")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .map(|c| FileHistoryRow {
                                            hash: c.get("hash").and_then(Value::as_str).unwrap_or("").into(),
                                            date: c.get("date").and_then(Value::as_str).unwrap_or("").into(),
                                            message: c.get("message").and_then(Value::as_str).unwrap_or("").into(),
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            this.file_history = Some((file_cb, rows));
                        }
                        Err(e) => this.set_status(format!("加载文件历史失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn load_file_blame(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let file_cb = file.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_file_blame(&path, &file).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let text = v.get("blame").and_then(Value::as_str).unwrap_or("").to_string();
                            this.blame_dialog = Some((file_cb, text));
                        }
                        Err(e) => this.set_status(format!("加载作者信息失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    // ==================== 提交 / 日志操作 ====================

    fn select_commit(&mut self, commit: CommitRow, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        self.selected_commit = Some(commit.clone());
        self.commit_detail = None;
        self.loading_diff = true;
        let hash = commit.hash.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_commit_diff(&path, &hash).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.loading_diff = false;
                    match res {
                        Ok(v) => this.commit_detail = Some(parse_commit_detail(&v)),
                        Err(e) => this.set_status(format!("读取提交 diff 失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn show_commit_diff(&mut self, hash: String, cx: &mut Context<Self>) {
        if let Some(c) = self.commits.iter().find(|c| c.hash == hash).cloned() {
            self.select_commit(c, cx);
        } else {
            let c = CommitRow {
                hash,
                author: String::new(),
                author_email: String::new(),
                date: String::new(),
                message: String::new(),
                parent_hashes: String::new(),
                refs: Vec::new(),
                file_count: None,
            };
            self.select_commit(c, cx);
        }
    }

    fn toggle_diff_collapsed(&mut self, key: String, cx: &mut Context<Self>) {
        if self.collapsed_diff_files.contains(&key) {
            self.collapsed_diff_files.remove(&key);
        } else {
            self.collapsed_diff_files.insert(key);
        }
        cx.notify();
    }

    fn load_more_log(&mut self, cx: &mut Context<Self>) {
        if self.repo_loading || self.commits.len() < self.log_limit {
            return;
        }
        self.log_limit += 50;
        self.refresh_repo(cx);
    }

    fn toggle_log_commit_select(&mut self, hash: String, cx: &mut Context<Self>) {
        if self.selected_log_commits.contains(&hash) {
            self.selected_log_commits.remove(&hash);
        } else {
            self.selected_log_commits.insert(hash);
        }
        cx.notify();
    }

    fn toggle_select_all_log_commits(&mut self, cx: &mut Context<Self>) {
        let filtered = filter_commits(
            &self.commits,
            &self.log_search,
            &self.log_date_from_input.read(cx).value(),
            &self.log_date_to_input.read(cx).value(),
            &self.selected_authors,
        );
        let all_selected = !filtered.is_empty() && filtered.iter().all(|c| self.selected_log_commits.contains(&c.hash));
        if all_selected {
            for c in filtered {
                self.selected_log_commits.remove(&c.hash);
            }
        } else {
            for c in filtered {
                self.selected_log_commits.insert(c.hash);
            }
        }
        cx.notify();
    }

    fn toggle_author(&mut self, author: String, cx: &mut Context<Self>) {
        if self.selected_authors.contains(&author) {
            self.selected_authors.remove(&author);
        } else {
            self.selected_authors.insert(author);
        }
        cx.notify();
    }

    fn exec_console_command(&mut self, cx: &mut Context<Self>) {
        let raw = self.console_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        let Some(path) = self.active_path() else { return };
        let args: Vec<String> = raw.split_whitespace().map(str::to_string).collect();
        queue_input(&mut self.pending_inputs, &self.console_input, "");
        let cmd_cb = raw.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        self.console_history.push(ConsoleEntry { command: raw, output: String::new(), is_error: false });
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_raw_command(&path, &args).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(out) => {
                            if let Some(last) = this.console_history.last_mut() {
                                last.output = out;
                            }
                        }
                        Err(e) => {
                            if let Some(last) = this.console_history.last_mut() {
                                last.output = e;
                                last.is_error = true;
                            }
                        }
                    }
                    let _ = cmd_cb;
                    cx.notify();
                });
            },
        );
    }

    // ==================== Stash / Tag / Push / Pull / Rebase / Amend ====================

    fn open_stash_save(&mut self, include_untracked: bool, cx: &mut Context<Self>) {
        self.show_stash_menu = false;
        self.show_stash_save = true;
        self.stash_include_untracked = include_untracked;
        queue_input(&mut self.pending_inputs, &self.stash_message_input, "");
        cx.notify();
    }

    fn do_stash_save(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let msg = self.stash_message_input.read(cx).value().trim().to_string();
        let include = self.stash_include_untracked;
        self.show_stash_save = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let msg_opt = if msg.is_empty() { None } else { Some(msg.as_str()) };
                supertool_core::logic::git::git_stash_save(&path, msg_opt, include, false).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status("暂存保存成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("暂存失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn load_stashes(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_stash_list(&path).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.stashes = parse_stashes(&v);
                            if this.selected_stash.is_none() {
                                this.selected_stash = this.stashes.first().map(|s| s.reference.clone());
                            }
                        }
                        Err(e) => this.set_status(format!("加载暂存列表失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_stash_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_stash_menu = false;
        self.show_stash_dialog = true;
        self.stash_preview.clear();
        self.selected_stash = None;
        self.load_stashes(cx);
        cx.notify();
    }

    fn select_stash(&mut self, reference: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        self.selected_stash = Some(reference.clone());
        self.stash_preview = "加载中...".into();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_stash_show(&path, Some(&reference)).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.stash_preview = v
                                .get("diff")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("(无内容)")
                                .to_string();
                        }
                        Err(e) => this.stash_preview = format!("加载失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn stash_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let reference = self.selected_stash.clone();
        self.confirm_stash_action = None;
        let action = action.to_string();
        let action_cb = action.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                match action.as_str() {
                    "apply" => { supertool_core::logic::git::git_stash_apply(&path, reference.as_deref()).await?; }
                    "pop" => { supertool_core::logic::git::git_stash_pop(&path, reference.as_deref()).await?; }
                    "drop" => { supertool_core::logic::git::git_stash_drop(&path, reference.as_deref()).await?; }
                    _ => {}
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(match action_cb.as_str() { "apply" => "Stash 应用成功", "pop" => "Stash 弹出成功", _ => "Stash 已删除" }, cx);
                            this.refresh_repo(cx);
                            this.load_stashes(cx);
                        }
                        Err(e) => this.set_status(format!("Stash 操作失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_tags_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.show_tags_dialog = true;
        let Some(path) = self.active_path() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move { supertool_core::logic::git::git_list_tags(&path).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => this.tags = parse_tags(&v),
                        Err(e) => this.set_status(format!("加载标签失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_create_tag(&mut self, commit: Option<String>, cx: &mut Context<Self>) {
        self.show_tags_dialog = false;
        self.log_ctx = None;
        self.show_create_tag = true;
        queue_input(&mut self.pending_inputs, &self.tag_name_input, "");
        queue_input(&mut self.pending_inputs, &self.tag_commit_input, commit.as_deref().unwrap_or("HEAD"));
        queue_input(&mut self.pending_inputs, &self.tag_message_input, "");
        cx.notify();
    }

    fn do_create_tag(&mut self, cx: &mut Context<Self>) {
        let name = self.tag_name_input.read(cx).value().trim().to_string();
        let commit = self.tag_commit_input.read(cx).value().trim().to_string();
        let message = self.tag_message_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.set_status("请输入标签名", cx);
            return;
        }
        let Some(path) = self.active_path() else { return };
        self.show_create_tag = false;
        let name_cb = name.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let msg_opt = if message.is_empty() { None } else { Some(message.as_str()) };
                if commit.is_empty() || commit == "HEAD" {
                    supertool_core::logic::git::git_create_tag(&path, &name, msg_opt, false).await?;
                } else {
                    let mut args = vec!["tag".to_string()];
                    if !message.is_empty() {
                        args.push("-a".into());
                    }
                    args.push(name.clone());
                    args.push(commit);
                    if !message.is_empty() {
                        args.push("-m".into());
                        args.push(message);
                    }
                    supertool_core::logic::git::git_raw_command(&path, &args).await?;
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("标签 {} 已创建", name_cb), cx);
                            this.refresh_repo(cx);
                            if this.show_tags_dialog {
                                this.open_tags_dialog(cx);
                            }
                        }
                        Err(e) => this.set_status(format!("创建标签失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn perform_delete_tag(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        self.confirm_delete_tag = None;
        let name_cb = name.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_delete_tag(&path, &name).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("标签 {} 已删除", name_cb), cx);
                            this.open_tags_dialog(cx);
                        }
                        Err(e) => this.set_status(format!("删除标签失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_push_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.show_branches_popup = false;
        self.branch_ctx = None;
        self.show_push_dialog = true;
        if self.push_remote.is_empty() {
            if let Some(r) = self.remotes.first() {
                self.push_remote = r.name.clone();
            }
        }
        queue_input(&mut self.pending_inputs, &self.push_branch_input, "");
        self.needs_dropdown_sync = true;
        if let Some(path) = self.active_path() {
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(
                cx,
                move |_core| async move { supertool_core::logic::git::git_unpushed_commits(&path).await },
                move |res, app| {
                    handle.update(app, |this, cx| {
                        if let Ok(v) = res {
                            this.push_unpushed = parse_commits(&v);
                        }
                        cx.notify();
                    });
                },
            );
        }
        cx.notify();
    }

    fn do_push_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        if self.pushing {
            return;
        }
        let remote = self.push_remote.clone();
        let branch = self.push_branch_input.read(cx).value().trim().to_string();
        let force = self.push_force;
        let set_upstream = self.push_set_upstream;
        self.pushing = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let remote = if remote.starts_with('（') { String::new() } else { remote };
                let mut args: Vec<String> = vec!["push".into()];
                if force {
                    args.push("--force".into());
                }
                if set_upstream {
                    args.push("--set-upstream".into());
                }
                if !remote.is_empty() {
                    args.push(remote);
                }
                if !branch.is_empty() {
                    args.push(branch);
                }
                supertool_core::logic::git::git_raw_command(&path, &args).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.pushing = false;
                    match res {
                        Ok(_) => {
                            this.show_push_dialog = false;
                            this.set_status("推送成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("推送失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_pull_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.show_branches_popup = false;
        self.branch_ctx = None;
        self.show_pull_dialog = true;
        if self.pull_remote.is_empty() {
            if let Some(r) = self.remotes.first() {
                self.pull_remote = r.name.clone();
            }
        }
        queue_input(&mut self.pending_inputs, &self.pull_branch_input, "");
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn do_pull_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        if self.pulling {
            return;
        }
        let remote = self.pull_remote.clone();
        let branch = self.pull_branch_input.read(cx).value().trim().to_string();
        let rebase = self.pull_rebase;
        let auto_stash = self.pull_auto_stash;
        self.pulling = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                if auto_stash {
                    let _ = supertool_core::logic::git::git_stash_save(&path, Some("auto stash before pull"), true, false).await;
                }
                let remote = if remote.starts_with('（') { String::new() } else { remote };
                let mut args: Vec<String> = vec!["pull".into()];
                if rebase {
                    args.push("--rebase".into());
                }
                if !remote.is_empty() {
                    args.push(remote);
                }
                if !branch.is_empty() {
                    args.push(branch);
                }
                supertool_core::logic::git::git_raw_command(&path, &args).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.pulling = false;
                    match res {
                        Ok(_) => {
                            this.show_pull_dialog = false;
                            this.set_status("拉取成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("拉取失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_fetch(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_fetch(&path, None).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status("获取远程信息成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("获取失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_push_tags(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let remote = self.remotes.first().map(|r| r.name.clone()).unwrap_or_else(|| "origin".into());
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_push_tags(&path, &remote).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => this.set_status("推送标签成功", cx),
                        Err(e) => this.set_status(format!("推送标签失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_undo_last_commit(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_undo_last_commit(&path).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status("已撤销上次提交（变更保留）", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("撤销失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_direct_pull(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        if self.pulling {
            return;
        }
        self.pulling = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_pull(&path).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.pulling = false;
                    match res {
                        Ok(_) => {
                            this.set_status("拉取成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("拉取失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_direct_push(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        if self.pushing {
            return;
        }
        self.pushing = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                if force {
                    supertool_core::logic::git::git_force_push(&path).await?;
                } else {
                    supertool_core::logic::git::git_push(&path).await?;
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.pushing = false;
                    match res {
                        Ok(_) => {
                            this.set_status(if force { "强制推送成功" } else { "推送成功" }, cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("推送失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_rebase_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.show_rebase_dialog = true;
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn do_rebase(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let target = self.rebase_target.clone();
        if target.is_empty() {
            self.set_status("请选择变基目标分支", cx);
            return;
        }
        self.rebasing = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_rebase(&path, &target, None).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.rebasing = false;
                    match res {
                        Ok(_) => {
                            this.show_rebase_dialog = false;
                            this.set_status("变基成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => {
                            this.set_status(format!("变基失败: {}", e), cx);
                            this.refresh_repo(cx);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_rebase_abort(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_rebase_abort(&path).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status("已中止变基", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("中止变基失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_rebase_continue(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_rebase_continue(&path).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status("变基已继续", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("继续变基失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_amend_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.show_amend_dialog = true;
        self.amend_no_edit = false;
        queue_textarea(&mut self.pending_textareas, &self.amend_message_input, "");
        cx.notify();
    }

    fn do_amend(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        if self.amending {
            return;
        }
        let msg = if self.amend_no_edit {
            String::new()
        } else {
            self.amend_message_input.read(cx).value().trim().to_string()
        };
        self.amending = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_amend_commit(&path, &msg).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.amending = false;
                    match res {
                        Ok(_) => {
                            this.show_amend_dialog = false;
                            this.set_status("修改提交成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("修改提交失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_submodules_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.show_submodules_dialog = true;
        self.load_submodules(cx);
        cx.notify();
    }

    fn load_submodules(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        self.sm_loading = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move { supertool_core::logic::git::git_submodule_list(&path).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.sm_loading = false;
                    match res {
                        Ok(v) => this.submodules = parse_submodules(&v),
                        Err(e) => this.set_status(format!("加载子模块失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn submodule_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let action = action.to_string();
        if action == "refresh" {
            self.sm_loading = false;
            self.load_submodules(cx);
            return;
        }
        if action.starts_with("update:") || action.starts_with("init:") {
            // 单模块操作走初始化全部（保持与 core 能力一致）
        }
        self.sm_loading = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                match action.as_str() {
                    "init_all" => supertool_core::logic::git::git_submodule_init(&path, true).await?,
                    "update_all" | "refresh" => supertool_core::logic::git::git_submodule_update_all(&path, true).await?,
                    _ => supertool_core::logic::git::git_submodule_update_all(&path, true).await?,
                };
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.sm_loading = false;
                    match res {
                        Ok(_) => {
                            this.set_status("子模块操作完成", cx);
                            this.load_submodules(cx);
                        }
                        Err(e) => this.set_status(format!("子模块操作失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    // ==================== 日志右键 / 提交比较 / 拣选 ====================

    fn log_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let Some(commit) = self.log_ctx.clone() else { return };
        self.log_ctx = None;
        match action {
            "view-detail" => {
                self.select_commit(commit.clone(), cx);
            }
            "copy-hash" => {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(commit.hash.clone()));
                self.set_status(format!("已复制提交哈希 {}", short_hash(&commit.hash)), cx);
            }
            "cherry-pick" => {
                self.confirm_cherry = Some(commit.hash);
            }
            "revert" => {
                self.confirm_revert = Some(commit.hash);
            }
            "reset" => {
                self.open_reset_dialog(Some(commit.hash), cx);
            }
            "create-tag" => self.open_create_tag(Some(commit.hash), cx),
            "compare-commits" | "compare-with" => {
                self.open_compare_commits(Some(commit.hash), None, cx);
            }
            "get-file" => {
                self.show_get_file_revision = true;
                queue_input(&mut self.pending_inputs, &self.get_file_commit_input, &commit.hash);
                queue_input(&mut self.pending_inputs, &self.get_file_path_input, "");
            }
            "cherry-pick-multi" => {
                self.show_cherry_multi = true;
                self.cherry_multi_no_commit = false;
            }
            _ => {}
        }
        cx.notify();
    }

    fn do_cherry_pick(&mut self, cx: &mut Context<Self>) {
        let Some(hash) = self.confirm_cherry.clone() else { return };
        let Some(path) = self.active_path() else { return };
        self.confirm_cherry = None;
        let h7 = short_hash(&hash);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_cherry_pick(&path, &hash, false).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("已拣选提交 {}", h7), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("拣选提交失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_revert(&mut self, cx: &mut Context<Self>) {
        let Some(hash) = self.confirm_revert.clone() else { return };
        let Some(path) = self.active_path() else { return };
        self.confirm_revert = None;
        let h7 = short_hash(&hash);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_revert(&path, &hash, false).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.set_status(format!("已回退提交 {}", h7), cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("回退提交失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_cherry_pick_multi(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let hashes: Vec<String> = self.selected_log_commits.iter().cloned().collect();
        if hashes.is_empty() {
            return;
        }
        let no_commit = self.cherry_multi_no_commit;
        self.show_cherry_multi = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                for h in hashes {
                    supertool_core::logic::git::git_cherry_pick(&path, &h, no_commit).await?;
                }
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.selected_log_commits.clear();
                            this.set_status("批量拣选完成", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("批量拣选失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_reset_dialog(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        self.show_git_menu = false;
        self.log_ctx = None;
        self.show_reset_dialog = true;
        self.reset_mode = "hard".into();
        queue_input(
            &mut self.pending_inputs,
            &self.reset_target_input,
            target.as_deref().unwrap_or(""),
        );
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn do_reset_to_commit(&mut self, cx: &mut Context<Self>) {
        if self.resetting {
            return;
        }
        let target = self.reset_target_input.read(cx).value().trim().to_string();
        if target.is_empty() {
            self.set_status("请输入要重置到的提交", cx);
            return;
        }
        let Some(path) = self.active_path() else { return };
        let mode = self.reset_mode.clone();
        self.resetting = true;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_reset_to_commit(&path, &target, &mode).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.resetting = false;
                    match res {
                        Ok(_) => {
                            this.show_reset_dialog = false;
                            this.set_status("重置成功", cx);
                            this.refresh_repo(cx);
                        }
                        Err(e) => this.set_status(format!("重置失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_compare_commits(&mut self, from: Option<String>, to: Option<String>, cx: &mut Context<Self>) {
        self.show_compare_commits = true;
        self.compare_commits_diff = None;
        queue_input(&mut self.pending_inputs, &self.compare_commits_from_input, from.as_deref().unwrap_or(""));
        queue_input(&mut self.pending_inputs, &self.compare_commits_to_input, to.as_deref().unwrap_or("HEAD"));
        cx.notify();
    }

    fn do_compare_commits(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let from = self.compare_commits_from_input.read(cx).value().trim().to_string();
        let to = self.compare_commits_to_input.read(cx).value().trim().to_string();
        if from.is_empty() || to.is_empty() {
            return;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_compare_commits(&path, &from, &to).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let diff = v.get("diff").and_then(Value::as_str).unwrap_or("").to_string();
                            this.compare_commits_diff = Some(if diff.trim().is_empty() { "(无差异)".into() } else { diff });
                        }
                        Err(e) => this.set_status(format!("比较失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn do_get_file_at_revision(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_path() else { return };
        let commit = self.get_file_commit_input.read(cx).value().trim().to_string();
        let file = self.get_file_path_input.read(cx).value().trim().to_string();
        if commit.is_empty() || file.is_empty() {
            return;
        }
        self.show_get_file_revision = false;
        let file_cb = file.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_file_at_revision(&path, &file, &commit).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let content = v.get("content").and_then(Value::as_str).unwrap_or("").to_string();
                            this.show_file_preview = Some((file_cb, content));
                        }
                        Err(e) => this.set_status(format!("获取文件失败: {}", e), cx),
                    }
                    cx.notify();
                });
            },
        );
    }

    // ==================== 渲染辅助 ====================

    fn render_diff_sections(
        &self,
        files: &[DiffFile],
        prefix: &str,
        handle: &gpui_kit::Entity<GitView>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if files.is_empty() {
            return out;
        }
        // ===== 顶部文件汇总（原版 SplitDiffViewer file-list-header） =====
        let all_keys: Vec<String> = files.iter().map(|f| format!("{}:{}", prefix, f.path)).collect();
        let keys_collapse = all_keys.clone();
        let h_collapse = handle.clone();
        let keys_expand = all_keys.clone();
        let h_expand = handle.clone();
        let border = super::ui_style::border_c();
        out.push(
            h_flex()
                .id(ElementId::Name(format!("git-diff-summary-{}", prefix).into()))
                .h(px(22.))
                .px(px(6.))
                .gap_2()
                .items_center()
                .rounded(px(4.))
                .border_1()
                .border_color(border)
                .bg(super::ui_style::card_bg())
                .child(div().text_xs().text_color(super::ui_style::text_c()).child("变更文件"))
                .child(div().flex_1())
                .child(
                    div()
                        .text_xs()
                        .text_color(super::ui_style::muted_c())
                        .child(format!("{} 个文件", files.len())),
                )
                .child(
                    Button::new(ElementId::Name(format!("git-diff-collapse-all-{}", prefix).into()))
                        .ghost()
                        .xsmall()
                        .label("全部折叠")
                        .on_click(move |_, _, app| {
                            let ks = keys_collapse.clone();
                            let _ = h_collapse.update(app, move |v, cx| {
                                for k in &ks {
                                    v.collapsed_diff_files.insert(k.clone());
                                }
                                cx.notify();
                            });
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("git-diff-expand-all-{}", prefix).into()))
                        .ghost()
                        .xsmall()
                        .label("全部展开")
                        .on_click(move |_, _, app| {
                            let ks = keys_expand.clone();
                            let _ = h_expand.update(app, move |v, cx| {
                                for k in &ks {
                                    v.collapsed_diff_files.remove(k);
                                }
                                cx.notify();
                            });
                        }),
                )
                .into_any_element(),
        );
        for (fi, file) in files.iter().enumerate() {
            let key = format!("{}:{}", prefix, file.path);
            let collapsed = self.collapsed_diff_files.contains(&key);
            let key_click = key.clone();
            let h = handle.clone();
            let (status_letter, status_hex) = if file.removed == 0 && file.added > 0 {
                ("A", GREEN)
            } else if file.added == 0 && file.removed > 0 {
                ("D", RED)
            } else {
                ("M", YELLOW)
            };
            let head = h_flex()
                .id(ElementId::Name(format!("git-diff-file-{}-{}", prefix, fi).into()))
                .gap_1()
                .items_center()
                .px(px(6.))
                .py(px(3.))
                .bg(super::ui_style::page_bg())
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .w(px(15.))
                        .h(px(15.))
                        .rounded(px(2.))
                        .bg(tinted(tone_hex(status_hex), 0.18))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(tone(status_hex))
                        .child(status_letter),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(super::ui_style::muted_c())
                        .child(if collapsed { "▸" } else { "▾" }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family("monospace")
                        .text_xs()
                        .text_color(super::ui_style::text_c())
                        .child(file.path.clone()),
                )
                .child(div().text_xs().text_color(tone(GREEN)).child(format!("+{}", file.added)))
                .child(div().text_xs().text_color(tone(RED)).child(format!("-{}", file.removed)))
                .on_click(move |_, _, app| {
                    let _ = h.update(app, |v, cx| v.toggle_diff_collapsed(key_click.clone(), cx));
                });
            let mut node = v_flex()
                .id(ElementId::Name(format!("git-diff-section-{}-{}", prefix, fi).into()))
                .gap_0()
                .border_1()
                .border_color(border)
                .rounded(px(4.))
                .overflow_hidden()
                .child(head);
            if !collapsed {
                let mut body = v_flex()
                    .id(ElementId::Name(format!("git-diff-body-{}-{}", prefix, fi).into()))
                    .gap_0()
                    .overflow_hidden();
                // 双栏表头：左旧右新
                body = body.child(
                    h_flex()
                        .w_full()
                        .bg(super::ui_style::surface_alt_c())
                        .border_b_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .px(px(6.))
                                .py(px(2.))
                                .gap_1()
                                .items_center()
                                .child(div().text_xs().text_color(super::ui_style::text_c()).child("旧版本"))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_xs()
                                        .text_color(super::ui_style::muted_c())
                                        .child(file.path.clone()),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .border_l_1()
                                .border_color(border)
                                .px(px(6.))
                                .py(px(2.))
                                .gap_1()
                                .items_center()
                                .child(div().text_xs().text_color(super::ui_style::text_c()).child("新版本"))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_xs()
                                        .text_color(super::ui_style::muted_c())
                                        .child(file.path.clone()),
                                ),
                        ),
                );
                let rows = split_rows(file);
                for (li, row) in rows.iter().enumerate() {
                    match row {
                        SplitRow::Hunk(text) => {
                            let (bg, fg) = super::ui_style::diff_hunk_c();
                            body = body.child(
                                div()
                                    .id(ElementId::Name(format!("git-diff-line-{}-{}-{}", prefix, fi, li).into()))
                                    .px(px(4.))
                                    .py(px(1.))
                                    .bg(bg)
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(fg)
                                    .child(text.clone()),
                            );
                        }
                        SplitRow::Pair { left, right } => {
                            let (lbg, lfg, lsign) = split_cell_style(left.kind);
                            let (rbg, rfg, rsign) = split_cell_style(right.kind);
                            let left_el = h_flex()
                                .id(ElementId::Name(format!("git-diff-old-{}-{}-{}", prefix, fi, li).into()))
                                .flex_1()
                                .min_w(px(0.))
                                .min_h(px(18.))
                                .gap_1()
                                .px(px(4.))
                                .bg(lbg)
                                .child(
                                    div()
                                        .w(px(26.))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(super::ui_style::code_muted_c())
                                        .child(left.num.map(|n| format!("{:>4}", n)).unwrap_or_default()),
                                )
                                .child(div().w(px(10.)).flex_shrink_0().text_xs().text_color(lfg).child(lsign))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family("monospace")
                                        .text_xs()
                                        .text_color(lfg)
                                        .child(left.text.clone()),
                                );
                            let right_el = h_flex()
                                .id(ElementId::Name(format!("git-diff-new-{}-{}-{}", prefix, fi, li).into()))
                                .flex_1()
                                .min_w(px(0.))
                                .min_h(px(18.))
                                .border_l_1()
                                .border_color(border)
                                .gap_1()
                                .px(px(4.))
                                .bg(rbg)
                                .child(
                                    div()
                                        .w(px(26.))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(super::ui_style::code_muted_c())
                                        .child(right.num.map(|n| format!("{:>4}", n)).unwrap_or_default()),
                                )
                                .child(div().w(px(10.)).flex_shrink_0().text_xs().text_color(rfg).child(rsign))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family("monospace")
                                        .text_xs()
                                        .text_color(rfg)
                                        .child(right.text.clone()),
                                );
                            body = body.child(
                                h_flex()
                                    .id(ElementId::Name(format!("git-diff-line-{}-{}-{}", prefix, fi, li).into()))
                                    .w_full()
                                    .items_start()
                                    .child(left_el)
                                    .child(right_el),
                            );
                        }
                    }
                }
                node = node.child(body);
            }
            out.push(node.into_any_element());
        }
        out
    }

    fn render_topbar(&self, handle: &gpui_kit::Entity<GitView>) -> AnyElement {
        let repo = self.active_repo.clone().unwrap_or(RepoRow::default());
        let branch = if self.current_branch.is_empty() { "...".to_string() } else { self.current_branch.clone() };
        let mut top = h_flex()
            .id("git-topbar")
            .h(px(28.))
            .px(px(8.))
            .gap_2()
            .items_center()
            .flex_shrink_0()
            .border_b_1()
            .border_color(super::ui_style::border_c())
            .bg(super::ui_style::page_bg());
        // 左：返回 + 仓库名/路径
        let h_back = handle.clone();
        top = top.child(
            h_flex().gap_1().items_center().min_w(px(180.))
                .child(
                    Button::new("git-back")
                        .ghost()
                        .xsmall()
                        .label("‹")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.back_to_list(cx));
                        }),
                )
                .child(
                    v_flex().gap_0().min_w(px(0.))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child(repo.name.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(super::ui_style::muted_c())
                                .max_w(px(300.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(repo.path.clone()),
                        ),
                ),
        );
        // 中：分支选择器 + ahead/behind
        let h_branch = handle.clone();
        let mut center = h_flex().flex_1().justify_center().items_center().gap_1()
            .child(
                h_flex()
                    .id("git-branch-btn")
                    .h(px(22.))
                    .px(px(8.))
                    .gap_1()
                    .items_center()
                    .rounded(px(2.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::card_bg())
                    .hover(|s| s.border_color(tone(PRIMARY)))
                    .on_click(move |_, _, app| {
                        let _ = h_branch.update(app, |v, cx| {
                            v.show_branches_popup = true;
                            v.branch_ctx = None;
                            queue_input(&mut v.pending_inputs, &v.branch_search_input, "");
                            v.needs_dropdown_sync = true;
                            cx.notify();
                        });
                    })
                    .child(super::icons::tabler_icon("git", 12.).text_color(super::ui_style::muted_c()))
                    .child(div().text_xs().text_color(tone(PRIMARY)).child(branch))
                    .child(div().text_xs().text_color(super::ui_style::muted_c()).child("▾")),
            );
        if self.status_data.ahead > 0 || self.status_data.behind > 0 {
            let mut ab = h_flex().gap_1();
            if self.status_data.ahead > 0 {
                ab = ab.child(div().text_xs().text_color(tone(GREEN)).child(format!("↑{}", self.status_data.ahead)));
            }
            if self.status_data.behind > 0 {
                ab = ab.child(div().text_xs().text_color(tone(0x60a5fa)).child(format!("↓{}", self.status_data.behind)));
            }
            center = center.child(ab);
        }
        top = top.child(center);
        // 右：Stash / Git 菜单 / 拉取 / 推送 / 强制推送 / 分支 / 刷新
        let mut right = h_flex().gap_1().items_center();
        let h_stash_btn = handle.clone();
        let mut stash_wrap = div().relative()
            .child(
                Button::new("git-stash-menu-btn")
                    .ghost()
                    .xsmall()
                    .label(if self.show_stash_menu { "暂存 ▴" } else { "暂存 ▾" })
                    .on_click(move |_, _, app| {
                        let _ = h_stash_btn.update(app, |v, cx| {
                            v.show_stash_menu = !v.show_stash_menu;
                            v.show_git_menu = false;
                            cx.notify();
                        });
                    }),
            );
        right = right.child(stash_wrap);

        let h_git_btn = handle.clone();
        let mut git_wrap = div().relative()
            .child(
                Button::new("git-menu-btn")
                    .ghost()
                    .xsmall()
                    .label(if self.show_git_menu { "Git ▴" } else { "Git ▾" })
                    .on_click(move |_, _, app| {
                        let _ = h_git_btn.update(app, |v, cx| {
                            v.show_git_menu = !v.show_git_menu;
                            v.show_stash_menu = false;
                            cx.notify();
                        });
                    }),
            );
        right = right.child(git_wrap);

        let h_pull = handle.clone();
        right = right.child(
            Button::new("git-top-pull").ghost().xsmall().label(if self.pulling { "拉取…" } else { "拉取" })
                .on_click(move |_, _, app| {
                    let _ = h_pull.update(app, |v, cx| v.do_direct_pull(cx));
                }),
        );
        let h_push = handle.clone();
        right = right.child(
            Button::new("git-top-push").ghost().xsmall().label(if self.pushing { "推送…" } else { "推送" })
                .on_click(move |_, _, app| {
                    let _ = h_push.update(app, |v, cx| v.do_direct_push(false, cx));
                }),
        );
        let h_fpush = handle.clone();
        right = right.child(
            Button::new("git-top-force-push").ghost().xsmall().label(if self.pushing { "推送…" } else { "强制推送" })
                .on_click(move |_, _, app| {
                    let _ = h_fpush.update(app, |v, cx| v.do_direct_push(true, cx));
                }),
        );
        let h_br = handle.clone();
        right = right.child(
            Button::new("git-top-branches").ghost().xsmall().label("分支")
                .on_click(move |_, _, app| {
                    let _ = h_br.update(app, |v, cx| {
                        v.show_branches_popup = true;
                        v.branch_ctx = None;
                        queue_input(&mut v.pending_inputs, &v.branch_search_input, "");
                        cx.notify();
                    });
                }),
        );
        let h_ref = handle.clone();
        right = right.child(
            Button::new("git-top-refresh").ghost().xsmall().label(if self.repo_loading { "刷新…" } else { "刷新" })
                .on_click(move |_, _, app| {
                    let _ = h_ref.update(app, |v, cx| v.refresh_repo(cx));
                }),
        );
        top.child(right).into_any_element()
    }

    fn render_topbar_menus(&self, handle: &gpui_kit::Entity<GitView>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !self.show_stash_menu && !self.show_git_menu {
            return out;
        }
        // 点击空白处关闭下拉菜单（对齐原版 document click 关闭）
        let h_bg1 = handle.clone();
        let h_bg2 = handle.clone();
        out.push(
            div()
                .id("git-topbar-menu-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_mouse_down(MouseButton::Left, move |_, _, app| {
                    let _ = h_bg1.update(app, |v, cx| {
                        v.show_stash_menu = false;
                        v.show_git_menu = false;
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Right, move |_, _, app| {
                    let _ = h_bg2.update(app, |v, cx| {
                        v.show_stash_menu = false;
                        v.show_git_menu = false;
                        cx.notify();
                    });
                })
                .into_any_element(),
        );
        let border = super::ui_style::border_c();
        if self.show_stash_menu {
            let h1 = handle.clone();
            let h2 = handle.clone();
            let h3 = handle.clone();
            out.push(
                v_flex()
                    .id("git-stash-menu")
                    .occlude()
                    .absolute()
                    .top(px(26.))
                    .right(px(205.))
                    .w(px(180.))
                    .p_1()
                    .gap_0p5()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(border)
                    .bg(super::ui_style::card_bg())
                    .child(
                        div()
                            .id("git-stash-save-item")
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(3.))
                            .text_xs()
                            .text_color(super::ui_style::text_c())
                            .hover(|s| s.bg(hover_bg()))
                            .child("＋ 保存暂存...")
                            .on_click(move |_, _, app| {
                                let _ = h1.update(app, |v, cx| v.open_stash_save(false, cx));
                            }),
                    )
                    .child(div().h(px(1.)).bg(border).my(px(2.)))
                    .child(
                        div()
                            .id("git-stash-save-all-item")
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(3.))
                            .text_xs()
                            .text_color(super::ui_style::text_c())
                            .hover(|s| s.bg(hover_bg()))
                            .child("暂存全部(含未跟踪)")
                            .on_click(move |_, _, app| {
                                let _ = h2.update(app, |v, cx| v.open_stash_save(true, cx));
                            }),
                    )
                    .child(
                        div()
                            .id("git-stash-show-item")
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(3.))
                            .text_xs()
                            .text_color(super::ui_style::text_c())
                            .hover(|s| s.bg(hover_bg()))
                            .child("显示暂存列表")
                            .on_click(move |_, _, app| {
                                let _ = h3.update(app, |v, cx| v.open_stash_dialog(cx));
                            }),
                    )
                    .into_any_element(),
            );
        }
        if self.show_git_menu {
            let mut menu = v_flex()
                .id("git-menu")
                .occlude()
                .absolute()
                .top(px(26.))
                .right(px(175.))
                .w(px(190.))
                .p_1()
                .gap_0p5()
                .rounded(px(4.))
                .border_1()
                .border_color(border)
                .bg(super::ui_style::card_bg());
            let items: [(&str, &str, &str); 13] = [
                ("rebase", "变基...", "git-action-rebase"),
                ("compare", "比较分支...", "git-action-compare"),
                ("tags", "标签...", "git-action-tags"),
                ("submodules", "子模块...", "git-action-submodules"),
                ("", "", ""),
                ("push", "推送...", "git-action-push"),
                ("pull", "拉取...", "git-action-pull"),
                ("fetch", "获取", "git-action-fetch"),
                ("push-tags", "推送标签", "git-action-push-tags"),
                ("", "", ""),
                ("undo", "撤销上次提交", "git-action-undo"),
                ("reset", "重置到提交...", "git-action-reset"),
                ("amend", "修改上次提交...", "git-action-amend"),
            ];
            for (act, label, id) in items {
                if act.is_empty() {
                    menu = menu.child(div().h(px(1.)).bg(border).my(px(2.)));
                    continue;
                }
                let acc = act.to_string();
                let h = handle.clone();
                menu = menu.child(
                    div()
                        .id(id)
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(3.))
                        .text_xs()
                        .text_color(super::ui_style::text_c())
                        .hover(|s| s.bg(hover_bg()))
                        .child(label)
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| {
                                v.show_git_menu = false;
                                match acc.as_str() {
                                    "rebase" => v.open_rebase_dialog(cx),
                                    "compare" => v.open_compare_branches(None, cx),
                                    "tags" => v.open_tags_dialog(cx),
                                    "submodules" => v.open_submodules_dialog(cx),
                                    "push" => v.open_push_dialog(cx),
                                    "pull" => v.open_pull_dialog(cx),
                                    "fetch" => v.do_fetch(cx),
                                    "push-tags" => v.do_push_tags(cx),
                                    "undo" => v.do_undo_last_commit(cx),
                                    "reset" => v.open_reset_dialog(None, cx),
                                    "amend" => v.open_amend_dialog(cx),
                                    _ => {}
                                }
                            });
                        }),
                );
            }
            out.push(menu.into_any_element());
        }
        out
    }

    fn render_commit_panel(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> AnyElement {
        let total = self.status_data.total();
        let commit_msg = self.commit_message_input.read(cx).value().to_string();
        let can_commit = !self.committing && !self.selected_files.is_empty() && !commit_msg.trim().is_empty();
        let mut panel = v_flex()
            .id("git-changes-panel")
            .w(px(320.))
            .min_w(px(260.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(super::ui_style::border_c())
            .bg(super::ui_style::card_bg())
            .overflow_hidden();
        // 外层头部：变更 + count + stash 切换
        let h_stash = handle.clone();
        panel = panel.child(
            h_flex()
                .id("git-changes-header")
                .h(px(28.))
                .px(px(8.))
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .border_b_1()
                .border_color(super::ui_style::border_c())
                .bg(tinted(0x8b99ad, 0.08))
                .child(
                    h_flex().gap_1().items_center()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("✎"))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child("变更"))
                        .when(total > 0, |q| {
                            q.child(
                                div()
                                    .id("git-total-changes")
                                    .px(px(5.))
                                    .rounded(px(99.))
                                    .bg(tone(PRIMARY))
                                    .text_color(super::ui_style::primary_content_c())
                                    .text_xs()
                                    .child(total.to_string()),
                            )
                        }),
                )
                .child(
                    Button::new("git-stash-toggle")
                        .ghost()
                        .xsmall()
                        .label("▤")
                        .on_click(move |_, _, app| {
                            let _ = h_stash.update(app, |v, cx| v.open_stash_dialog(cx));
                        }),
                ),
        );
        // 内层头部：变更 + 全选
        let h_all = handle.clone();
        panel = panel.child(
            h_flex()
                .id("git-commit-panel-header")
                .h(px(24.))
                .px(px(8.))
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .border_b_1()
                .border_color(super::ui_style::border_c())
                .bg(super::ui_style::page_bg())
                .child(
                    h_flex().gap_1().items_center()
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child("变更"))
                        .when(total > 0, |q| q.child(div().text_xs().text_color(tone(PRIMARY)).child(total.to_string()))),
                )
                .child(
                    Button::new("git-select-all")
                        .ghost()
                        .xsmall()
                        .label("全选")
                        .disabled(total == 0)
                        .on_click(move |_, _, app| {
                            let _ = h_all.update(app, |v, cx| v.select_all_files(cx));
                        }),
                ),
        );
        // 文件列表
        let mut list = v_flex()
            .id("git-status-files")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scrollbar();
        for group in ["modified", "added", "deleted", "untracked", "conflicted"] {
            let files = self.status_data.files_for(group);
            if files.is_empty() {
                continue;
            }
            let (label, letter, gcolor) = group_meta(group);
            let collapsed = self.collapsed_groups.contains(group);
            let h_grp = handle.clone();
            let gname = group.to_string();
            let mut gh = h_flex()
                .id(ElementId::Name(format!("git-group-{}", group).into()))
                .h(px(22.))
                .px(px(8.))
                .gap_1()
                .items_center()
                .bg(super::ui_style::page_bg())
                .border_b_1()
                .border_color(tinted(0x8b99ad, 0.12))
                .cursor_pointer()
                .hover(|s| s.bg(hover_bg()))
                .on_click(move |_, _, app| {
                    let _ = h_grp.update(app, |v, cx| v.toggle_group(&gname, cx));
                })
                .child(div().text_xs().text_color(super::ui_style::muted_c()).child(if collapsed { "▸" } else { "▾" }))
                .child(
                    div()
                        .w(px(16.))
                        .h(px(16.))
                        .rounded(px(2.))
                        .bg(tinted(gcolor, 0.18))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(color(gcolor))
                        .text_xs()
                        .child(letter),
                )
                .child(div().text_xs().text_color(super::ui_style::text_c()).child(label))
                .child(div().flex_1())
                .child(div().text_xs().text_color(super::ui_style::muted_c()).child(files.len().to_string()));
            list = list.child(gh);
            if !collapsed {
                for (i, f) in files.iter().enumerate() {
                    let f_cb = f.clone();
                    let selected = self.selected_files.contains(f);
                    let previewing = self.selected_preview_file.as_deref() == Some(f.as_str());
                    let h_check = handle.clone();
                    let h_dbl = handle.clone();
                    let f_dbl = f.clone();
                    let h_ctx = handle.clone();
                    let f_ctx = f.clone();
                    let ty = group.to_string();
                    let bg = if selected || previewing { tinted(tone_hex(PRIMARY), 0.10) } else { super::ui_style::card_bg() };
                    let row = h_flex()
                        .id(ElementId::Name(format!("git-file-{}-{}", group, i).into()))
                        .h(px(24.))
                        .pl(px(16.))
                        .pr(px(8.))
                        .gap_1p5()
                        .items_center()
                        .bg(bg)
                        .hover(|s| s.bg(tinted(tone_hex(PRIMARY), 0.08)))
                        .on_mouse_down(MouseButton::Right, move |_, _, app| {
                            let file = f_ctx.clone();
                            let ftype = ty.clone();
                            let _ = h_ctx.update(app, move |v, cx| {
                                v.file_ctx = Some(FileCtx { file: file.clone(), file_type: ftype.clone() });
                                v.branch_ctx = None;
                                v.log_ctx = None;
                                cx.notify();
                            });
                        })
                        .child(
                            Checkbox::new(ElementId::Name(format!("git-file-check-{}-{}", group, i).into()))
                                .checked(selected)
                                .xsmall()
                                .on_click(move |_, _, app| {
                                    let _ = h_check.update(app, |v, cx| v.toggle_file_select(&f_cb, cx));
                                }),
                        )
                        .child(
                            div()
                                .w(px(14.))
                                .h(px(14.))
                                .rounded(px(2.))
                                .bg(tinted(gcolor, 0.18))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(color(gcolor))
                                .text_xs()
                                .child(letter),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("git-file-name-{}-{}", group, i).into()))
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family("monospace")
                                .text_xs()
                                .text_color(super::ui_style::text_c())
                                .child(f.clone())
                                .on_click(move |ev, _, app| {
                                    if is_double_click(ev) {
                                        let _ = h_dbl.update(app, |v, cx| v.preview_file(f_dbl.clone(), cx));
                                    }
                                }),
                        );
                    list = list.child(row);
                }
            }
        }
        panel = panel.child(list);
        if total == 0 && !self.repo_loading {
            panel = panel.child(
                v_flex()
                    .id("git-clean")
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(div().text_xl().text_color(tone(GREEN)).child("✓"))
                    .child(div().text_xs().text_color(super::ui_style::muted_c()).child("没有文件变更")),
            );
        }
        // 左栏 Diff 预览（max-height 180）
        if let Some(diff) = self.preview_diff.clone() {
            let h_close = handle.clone();
            let files = self.preview_diff_files.clone();
            panel = panel.child(
                v_flex()
                    .id("git-file-preview-area")
                    .flex_shrink_0()
                    .max_h(px(180.))
                    .border_t_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::card_bg())
                    .child(
                        h_flex()
                            .h(px(22.))
                            .px(px(8.))
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(super::ui_style::border_c())
                            .bg(super::ui_style::page_bg())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_xs()
                                    .text_color(super::ui_style::text_c())
                                    .child(self.selected_preview_file.clone().unwrap_or_default()),
                            )
                            .child(
                                Button::new("git-preview-close").ghost().xsmall().label("×")
                                    .on_click(move |_, _, app| {
                                        let _ = h_close.update(app, |v, cx| v.clear_preview(cx));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("git-file-preview-body")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scrollbar()
                            .p(px(2.))
                            .when(self.loading_preview, |q| q.child(div().text_xs().text_color(super::ui_style::muted_c()).child("加载中...")))
                            .when(!self.loading_preview && files.is_empty(), |q| {
                                q.child(
                                    div().p_1().text_xs().text_color(super::ui_style::muted_c())
                                        .child(if diff.trim().is_empty() { "(无差异内容)" } else { "(该文件为二进制或无可解析差异)" }),
                                )
                            })
                            .children(self.render_diff_sections(&files, "p", handle)),
                    ),
            );
        }
        // 提交区
        let h_signoff = handle.clone();
        let h_noverify = handle.clone();
        let h_commit = handle.clone();
        let h_commit_push = handle.clone();
        panel = panel.child(
            v_flex()
                .id("git-commit-area")
                .flex_shrink_0()
                .border_t_1()
                .border_color(super::ui_style::border_c())
                .bg(super::ui_style::card_bg())
                .child(
                    div().px(px(10.)).py(px(4.)).border_b_1().border_color(tinted(0x8b99ad, 0.10))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child("提交信息")),
                )
                .child(Textarea::new(&self.commit_message_input).h(px(72.)).w_full())
                .child(
                    h_flex()
                        .gap_3()
                        .px(px(10.))
                        .py(px(6.))
                        .border_b_1()
                        .border_color(tinted(0x8b99ad, 0.10))
                        .child(
                            h_flex().gap_1().items_center()
                                .child(
                                    Checkbox::new("git-commit-signoff").checked(self.commit_signoff).xsmall()
                                        .on_click(move |_, _, app| {
                                            let _ = h_signoff.update(app, |v, cx| { v.commit_signoff = !v.commit_signoff; cx.notify(); });
                                        }),
                                )
                                .child(div().text_xs().text_color(super::ui_style::text_c()).child("签署 (-s)")),
                        )
                        .child(
                            h_flex().gap_1().items_center()
                                .child(
                                    Checkbox::new("git-commit-noverify").checked(self.commit_no_verify).xsmall()
                                        .on_click(move |_, _, app| {
                                            let _ = h_noverify.update(app, |v, cx| { v.commit_no_verify = !v.commit_no_verify; cx.notify(); });
                                        }),
                                )
                                .child(div().text_xs().text_color(super::ui_style::text_c()).child("跳过验证 (--no-verify)")),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .px(px(10.))
                        .py(px(6.))
                        .child(
                            primary_btn("git-commit-btn").xsmall().label(if self.committing { "提交中…" } else { "提交" }).disabled(!can_commit)
                                .on_click(move |_, _, app| {
                                    let _ = h_commit.update(app, |v, cx| v.do_commit(false, cx));
                                }),
                        )
                        .child(
                            primary_btn("git-commit-push-btn").xsmall().label("提交并推送").disabled(!can_commit)
                                .on_click(move |_, _, app| {
                                    let _ = h_commit_push.update(app, |v, cx| v.do_commit(true, cx));
                                }),
                        ),
                ),
        );
        panel.into_any_element()
    }

    fn render_branch_tree(&self, handle: &gpui_kit::Entity<GitView>) -> AnyElement {
        let local: Vec<BranchInfo> = self.branches.iter().filter(|b| !b.is_remote).cloned().collect();
        let remote: Vec<BranchInfo> = self.branches.iter().filter(|b| b.is_remote).cloned().collect();
        let mut panel = v_flex()
            .id("git-branch-tree")
            .w(px(220.))
            .min_w(px(180.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(super::ui_style::border_c())
            .bg(super::ui_style::card_bg())
            .overflow_hidden();
        let h_add = handle.clone();
        panel = panel.child(
            h_flex()
                .h(px(28.))
                .px(px(8.))
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .border_b_1()
                .border_color(super::ui_style::border_c())
                .bg(tinted(0x8b99ad, 0.08))
                .child(
                    h_flex().gap_1().items_center()
                        .child(super::icons::tabler_icon("git", 12.).text_color(tone(PRIMARY)))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child("分支")),
                )
                .child(
                    Button::new("git-branch-manage-open").ghost().xsmall().label("＋")
                        .on_click(move |_, _, app| {
                            let _ = h_add.update(app, |v, cx| {
                                v.show_branches_popup = true;
                                v.branch_ctx = None;
                                queue_input(&mut v.pending_inputs, &v.branch_search_input, "");
                                cx.notify();
                            });
                        }),
                ),
        );
        let mut content = v_flex()
            .id("git-branch-tree-content")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scrollbar()
            .py(px(4.));
        // 本地分支组
        let h_local_head = handle.clone();
        content = content.child(
            h_flex()
                .id("git-local-branches-head")
                .h(px(26.))
                .px(px(10.))
                .gap_1()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.bg(super::ui_style::page_bg()))
                .on_click(move |_, _, app| {
                    let _ = h_local_head.update(app, |v, cx| {
                        v.local_branch_collapsed = !v.local_branch_collapsed;
                        cx.notify();
                    });
                })
                .child(div().text_xs().text_color(super::ui_style::muted_c()).child(if self.local_branch_collapsed { "▸" } else { "▾" }))
                .child(div().text_xs().text_color(super::ui_style::muted_c()).child(format!("本地分支 ({})", local.len()))),
        );
        if !self.local_branch_collapsed {
            if local.is_empty() {
                content = content.child(
                    div().px(px(16.)).py(px(8.)).text_xs().text_color(super::ui_style::muted_c()).child("没有分支"),
                );
            }
            for (i, b) in local.iter().enumerate() {
                let bname = b.name.clone();
                let h_click = handle.clone();
                let h_ctx = handle.clone();
                let ctx_name = b.name.clone();
                let is_current = b.is_current;
                let selected = self.selected_branch_filter.as_deref() == Some(b.name.as_str());
                let bg = if is_current {
                    tinted(tone_hex(PRIMARY), 0.08)
                } else if selected {
                    tinted(tone_hex(PRIMARY), 0.12)
                } else {
                    super::ui_style::card_bg()
                };
                let mut badges = h_flex().gap_0p5();
                if b.ahead > 0 {
                    badges = badges.child(
                        div().px(px(3.)).rounded(px(3.)).bg(tinted(tone_hex(0x22c55e), 0.16)).text_color(tone(0x22c55e)).text_xs().child(format!("↑{}", b.ahead)),
                    );
                }
                if b.behind > 0 {
                    badges = badges.child(
                        div().px(px(3.)).rounded(px(3.)).bg(tinted(tone_hex(YELLOW), 0.16)).text_color(tone(YELLOW)).text_xs().child(format!("↓{}", b.behind)),
                    );
                }
                let mut row = h_flex()
                    .id(ElementId::Name(format!("git-branch-{}", i).into()))
                    .h(px(24.))
                    .mx(px(4.))
                    .px(px(6.))
                    .rounded(px(4.))
                    .gap_1()
                    .items_center()
                    .bg(bg)
                    .hover(|s| s.bg(super::ui_style::page_bg()))
                    .on_click(move |ev, _, app| {
                        let dbl = is_double_click(ev);
                        let _ = h_click.update(app, |v, cx| {
                            if dbl {
                                if !is_current {
                                    v.checkout_branch(bname.clone(), cx);
                                }
                            } else if !is_current {
                                v.selected_branch_filter = Some(bname.clone());
                                cx.notify();
                            }
                        });
                    })
                    .on_mouse_down(MouseButton::Right, move |_, _, app| {
                        let ctx_name = ctx_name.clone();
                        let _ = h_ctx.update(app, move |v, cx| {
                            v.branch_ctx = Some((ctx_name.clone(), false));
                            v.file_ctx = None;
                            v.log_ctx = None;
                            cx.notify();
                        });
                    })
                    .child(super::icons::tabler_icon("git", 12.).text_color(if is_current { tone(PRIMARY) } else { super::ui_style::muted_c() }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_xs()
                            .text_color(super::ui_style::text_c())
                            .child(b.name.clone()),
                    )
                    .child(badges);
                if is_current {
                    row = row.child(div().text_xs().text_color(tone(YELLOW)).child("★"));
                }
                content = content.child(row);
            }
        }
        // 远程分支组
        if !remote.is_empty() {
            let h_remote_head = handle.clone();
            content = content.child(
                h_flex()
                    .id("git-remote-branches-head")
                    .h(px(26.))
                    .px(px(10.))
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(super::ui_style::page_bg()))
                    .on_click(move |_, _, app| {
                        let _ = h_remote_head.update(app, |v, cx| {
                            v.remote_branch_collapsed = !v.remote_branch_collapsed;
                            cx.notify();
                        });
                    })
                    .child(div().text_xs().text_color(super::ui_style::muted_c()).child(if self.remote_branch_collapsed { "▸" } else { "▾" }))
                    .child(div().text_xs().text_color(super::ui_style::muted_c()).child(format!("远程分支 ({})", remote.len()))),
            );
            if !self.remote_branch_collapsed {
                for (i, b) in remote.iter().enumerate() {
                    let bname = b.name.clone();
                    let h_click = handle.clone();
                    let h_ctx = handle.clone();
                    let ctx_name = b.name.clone();
                    let selected = self.selected_branch_filter.as_deref() == Some(b.name.as_str());
                    let bg = if selected { tinted(tone_hex(PRIMARY), 0.12) } else { super::ui_style::card_bg() };
                    content = content.child(
                        h_flex()
                            .id(ElementId::Name(format!("git-remote-branch-{}", i).into()))
                            .h(px(24.))
                            .mx(px(4.))
                            .px(px(6.))
                            .rounded(px(4.))
                            .gap_1()
                            .items_center()
                            .bg(bg)
                            .hover(|s| s.bg(super::ui_style::page_bg()))
                            .on_click(move |ev, _, app| {
                                let dbl = is_double_click(ev);
                                let _ = h_click.update(app, |v, cx| {
                                    if dbl {
                                        v.checkout_remote_branch(bname.clone(), cx);
                                    } else {
                                        v.selected_branch_filter = Some(bname.clone());
                                        cx.notify();
                                    }
                                });
                            })
                            .on_mouse_down(MouseButton::Right, move |_, _, app| {
                                let ctx_name = ctx_name.clone();
                                let _ = h_ctx.update(app, move |v, cx| {
                                    v.branch_ctx = Some((ctx_name.clone(), true));
                                    v.file_ctx = None;
                                    v.log_ctx = None;
                                    cx.notify();
                                });
                            })
                            .child(Icon::new(IconName::Globe).size(px(12.)).text_color(super::ui_style::muted_c()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_xs()
                                    .text_color(super::ui_style::text_c())
                                    .child(b.name.clone()),
                            ),
                    );
                }
            }
        }
        panel = panel.child(content);
        panel.into_any_element()
    }

    fn filtered_commits(&self, cx: &App) -> Vec<CommitRow> {
        let from = self.log_date_from_input.read(cx).value().to_string();
        let to = self.log_date_to_input.read(cx).value().to_string();
        filter_commits(&self.commits, &self.log_search, &from, &to, &self.selected_authors)
    }

    fn log_authors(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in &self.commits {
            if !c.author.is_empty() && !out.contains(&c.author) {
                out.push(c.author.clone());
            }
        }
        out
    }

    fn render_detail_pane(&self, handle: &gpui_kit::Entity<GitView>) -> AnyElement {
        let mut pane = v_flex()
            .id("git-detail-pane")
            .w(px(280.))
            .flex_shrink_0()
            .h_full()
            .border_l_1()
            .border_color(super::ui_style::border_c())
            .bg(tinted(0x8b99ad, 0.10))
            .overflow_hidden();
        if let Some(commit) = self.selected_commit.clone() {
            let h_close = handle.clone();
            pane = pane.child(
                h_flex()
                    .h(px(28.))
                    .px(px(12.))
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(super::ui_style::border_c())
                    .bg(tinted(0x8b99ad, 0.08))
                    .child(div().text_xs().text_color(super::ui_style::text_c()).child("提交详情"))
                    .child(
                        Button::new("git-detail-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| {
                                    v.selected_commit = None;
                                    v.commit_detail = None;
                                    cx.notify();
                                });
                            }),
                    ),
            );
            let mut meta = v_flex()
                .id("git-detail-meta")
                .flex_shrink_0()
                .p(px(12.))
                .gap_1()
                .border_b_1()
                .border_color(super::ui_style::border_c());
            meta = meta
                .child(
                    div()
                        .font_family("monospace")
                        .text_xs()
                        .text_color(tone(PRIMARY))
                        .child(commit.short()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(super::ui_style::text_c())
                        .child(commit.message.clone()),
                )
                .child(
                    h_flex().gap_1().items_center()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("👤"))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child(commit.author.clone())),
                )
                .child(
                    h_flex().gap_1().items_center()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("◷"))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child(format_full_date(&commit.date))),
                );
            let refs = parse_refs(&commit.refs);
            if !refs.is_empty() {
                let mut wrap = h_flex().flex_wrap().gap_1().mt_1();
                for r in refs {
                    let rc = ref_color(&r);
                    wrap = wrap.child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(3.))
                            .bg(tinted(rc, 0.18))
                            .border_1()
                            .border_color(tinted(rc, 0.35))
                            .font_family("monospace")
                            .text_xs()
                            .text_color(color(rc))
                            .child(r),
                    );
                }
                meta = meta.child(wrap);
            }
            pane = pane.child(meta);
            // Diff 区
            let mut diff_area = v_flex()
                .id("git-detail-diff")
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden();
            let detail = self.commit_detail.clone();
            if detail.is_some() || self.loading_diff {
                diff_area = diff_area.child(
                    h_flex()
                        .h(px(24.))
                        .px(px(12.))
                        .items_center()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(super::ui_style::border_c())
                        .bg(tinted(0x8b99ad, 0.08))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child("Diff")),
                );
                let mut body = v_flex()
                    .id("git-detail-diff-body")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scrollbar()
                    .p(px(6.))
                    .gap_1();
                if self.loading_diff {
                    body = body.child(div().p_2().text_xs().text_color(super::ui_style::muted_c()).child("加载中..."));
                } else if let Some(d) = detail {
                    let files = parse_unified_diff(&d.diff);
                    if files.is_empty() {
                        body = body.child(div().p_2().text_xs().text_color(super::ui_style::muted_c()).child("(无差异内容)"));
                    } else {
                        for e in self.render_diff_sections(&files, "c", handle) {
                            body = body.child(e);
                        }
                    }
                }
                diff_area = diff_area.child(body);
                pane = pane.child(diff_area);
            }
        } else if let Some(diff) = self.preview_diff.clone() {
            let h_close = handle.clone();
            pane = pane.child(
                h_flex()
                    .h(px(28.))
                    .px(px(12.))
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(super::ui_style::border_c())
                    .bg(tinted(0x8b99ad, 0.08))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family("monospace")
                            .text_xs()
                            .text_color(super::ui_style::text_c())
                            .child(self.selected_preview_file.clone().unwrap_or_default()),
                    )
                    .child(
                        Button::new("git-detail-preview-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| v.clear_preview(cx));
                            }),
                    ),
            );
            let mut body = v_flex()
                .id("git-detail-preview-body")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scrollbar()
                .p(px(6.))
                .gap_1();
            if self.loading_preview {
                body = body.child(div().p_2().text_xs().text_color(super::ui_style::muted_c()).child("加载中..."));
            } else if self.preview_diff_files.is_empty() {
                body = body.child(
                    div().p_2().text_xs().text_color(super::ui_style::muted_c())
                        .child(if diff.trim().is_empty() { "(无差异内容)" } else { "(该文件为二进制或无可解析差异)" }),
                );
            } else {
                for e in self.render_diff_sections(&self.preview_diff_files, "p", handle) {
                    body = body.child(e);
                }
            }
            pane = pane.child(body);
        }
        pane.into_any_element()
    }

    fn render_log_panel(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> AnyElement {
        let filtered = self.filtered_commits(cx);
        let authors = self.log_authors();
        let all_selected = !filtered.is_empty() && filtered.iter().all(|c| self.selected_log_commits.contains(&c.hash));
        let mut panel = v_flex()
            .id("git-log-panel")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(super::ui_style::card_bg());
        // 右栏外层头部：日志 + 分支筛选
        let h_clear = handle.clone();
        panel = panel.child(
            h_flex()
                .h(px(28.))
                .px(px(8.))
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .border_b_1()
                .border_color(super::ui_style::border_c())
                .bg(tinted(0x8b99ad, 0.08))
                .child(
                    h_flex().gap_1().items_center()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("◷"))
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child("日志"))
                        .when_some(self.selected_branch_filter.clone(), |q, b| {
                            q.child(div().text_xs().text_color(tone(PRIMARY)).child(format!("· {}", b)))
                        }),
                )
                .child(
                    h_flex().gap_1().items_center().when(self.selected_branch_filter.is_some(), |q| {
                        q.child(
                            Button::new("git-clear-branch-filter").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_clear.update(app, |v, cx| {
                                        v.selected_branch_filter = None;
                                        cx.notify();
                                    });
                                }),
                        )
                    }),
                ),
        );
        let mut inner = h_flex()
            .id("git-log-body")
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden();
        // ===== 日志列表区 =====
        let mut main = v_flex()
            .id("git-log-main")
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .bg(super::ui_style::page_bg());
        // 内部工具条
        let h_ref = handle.clone();
        let h_mode_table = handle.clone();
        let h_mode_graph = handle.clone();
        let h_mode_console = handle.clone();
        let h_author_btn = handle.clone();
        let table_active = self.log_view_mode == LogViewMode::Table;
        let graph_active = self.log_view_mode == LogViewMode::Graph;
        let console_active = self.log_view_mode == LogViewMode::Console;
        let author_active = !self.selected_authors.is_empty();
        main = main.child(
            h_flex()
                .id("git-log-toolbar")
                .h(px(28.))
                .px(px(8.))
                .gap_1()
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .border_b_1()
                .border_color(super::ui_style::border_c())
                .bg(super::ui_style::page_bg())
                .child(div().text_xs().text_color(super::ui_style::text_c()).child("日志"))
                .child(
                    h_flex().gap_1().items_center()
                        .child(
                            h_flex()
                                .gap_0()
                                .p(px(1.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(super::ui_style::border_c())
                                .bg(super::ui_style::card_bg())
                                .child(
                                    Button::new("git-log-view-table").ghost().xsmall().icon(Icon::new(IconName::LayoutDashboard)).tooltip("表格视图")
                                        .when(table_active, |b| b.bg(tinted(tone_hex(PRIMARY), 0.18)).text_color(tone(PRIMARY)))
                                        .on_click(move |_, _, app| {
                                            let _ = h_mode_table.update(app, |v, cx| {
                                                v.log_view_mode = LogViewMode::Table;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("git-log-view-graph").ghost().xsmall().icon(Icon::new(IconName::Network)).tooltip("图形视图")
                                        .when(graph_active, |b| b.bg(tinted(tone_hex(PRIMARY), 0.18)).text_color(tone(PRIMARY)))
                                        .on_click(move |_, _, app| {
                                            let _ = h_mode_graph.update(app, |v, cx| {
                                                v.log_view_mode = LogViewMode::Graph;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("git-log-view-console").ghost().xsmall().icon(Icon::new(IconName::SquareTerminal)).tooltip("命令控制台")
                                        .when(console_active, |b| b.bg(tinted(tone_hex(PRIMARY), 0.18)).text_color(tone(PRIMARY)))
                                        .on_click(move |_, _, app| {
                                            let _ = h_mode_console.update(app, |v, cx| {
                                                v.log_view_mode = LogViewMode::Console;
                                                cx.notify();
                                            });
                                        }),
                                ),
                        )
                        .child(Input::new(&self.log_search_input).w(px(120.)))
                        .child(Input::new(&self.log_date_from_input).w(px(100.)))
                        .child(Input::new(&self.log_date_to_input).w(px(100.)))
                        .child(
                            Button::new("git-author-filter-btn").ghost().xsmall().icon(Icon::new(IconName::User)).tooltip("作者")
                                .when(author_active, |b| b.bg(tinted(tone_hex(PRIMARY), 0.18)).text_color(tone(PRIMARY)))
                                .on_click(move |_, _, app| {
                                    let _ = h_author_btn.update(app, |v, cx| {
                                        v.show_author_filter = !v.show_author_filter;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Button::new("git-log-refresh").ghost().xsmall().icon(Icon::new(IconName::RefreshCw)).tooltip("刷新")
                                .on_click(move |_, _, app| {
                                    let _ = h_ref.update(app, |v, cx| v.refresh_repo(cx));
                                }),
                        ),
                ),
        );
        let mut author_pop: Option<AnyElement> = None;
        if self.show_author_filter {
            let mut pop = v_flex()
                .id("git-author-filter")
                .absolute()
                .top(px(28.))
                .right(px(8.))
                .w(px(160.))
                .max_h(px(180.))
                .overflow_y_scrollbar()
                .p(px(4.))
                .gap_1()
                .rounded(px(6.))
                .border_1()
                .border_color(super::ui_style::border_c())
                .bg(super::ui_style::card_bg());
            if authors.is_empty() {
                pop = pop.child(div().p_2().text_xs().text_color(super::ui_style::muted_c()).child("无数据"));
            }
            for (i, a) in authors.iter().enumerate() {
                let h = handle.clone();
                let aname = a.clone();
                let checked = self.selected_authors.contains(a);
                pop = pop.child(
                    h_flex()
                        .id(ElementId::Name(format!("git-author-row-{}", i).into()))
                        .gap_1()
                        .items_center()
                        .px(px(4.))
                        .py(px(2.))
                        .rounded(px(3.))
                        .hover(|s| s.bg(hover_bg()))
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.toggle_author(aname.clone(), cx));
                        })
                        .child(Checkbox::new(ElementId::Name(format!("git-author-check-{}", i).into())).checked(checked).xsmall())
                        .child(div().text_xs().text_color(super::ui_style::text_c()).child(a.clone())),
                );
            }
            author_pop = Some(pop.into_any_element());
        }
        // ===== 视图内容 =====
        match self.log_view_mode {
            LogViewMode::Table => {
                let h_all = handle.clone();
                let mut table = v_flex().id("git-log-table").flex_1().min_h(px(0.)).overflow_hidden();
                table = table.child(
                    h_flex()
                        .id("git-log-table-head")
                        .h(px(24.))
                        .px(px(8.))
                        .gap_1()
                        .items_center()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(super::ui_style::border_c())
                        .bg(super::ui_style::page_bg())
                        .child(
                            div().w(px(22.)).child(
                                Checkbox::new("git-log-select-all").checked(all_selected).xsmall()
                                    .on_click(move |_, _, app| {
                                        let _ = h_all.update(app, |v, cx| v.toggle_select_all_log_commits(cx));
                                    }),
                            ),
                        )
                        .child(div().w(px(60.)).text_xs().text_color(super::ui_style::muted_c()).child("哈希"))
                        .child(div().w(px(82.)).min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(super::ui_style::muted_c()).child("作者"))
                        .child(div().w(px(64.)).text_xs().text_color(super::ui_style::muted_c()).child("日期"))
                        .child(div().flex_1().min_w(px(80.)).text_xs().text_color(super::ui_style::muted_c()).child("消息"))
                        .child(div().w(px(36.)).text_xs().text_color(super::ui_style::muted_c()).child("文件"))
                        .child(div().w(px(120.)).text_xs().text_color(super::ui_style::muted_c()).child("引用")),
                );
                let mut rows = v_flex().id("git-log-rows").flex_1().min_h(px(0.)).overflow_y_scrollbar();
                for (i, c) in filtered.iter().enumerate() {
                    let h_click = handle.clone();
                    let h_check = handle.clone();
                    let h_ctx = handle.clone();
                    let c_sel = c.clone();
                    let hash_check = c.hash.clone();
                    let c_ctx = c.clone();
                    let checked = self.selected_log_commits.contains(&c.hash);
                    let selected = self.selected_commit.as_ref().map(|s| s.hash.as_str()) == Some(c.hash.as_str());
                    let bg = if selected || checked { tinted(tone_hex(PRIMARY), 0.10) } else { super::ui_style::page_bg() };
                    let refs = parse_refs(&c.refs);
                    let mut refs_wrap = h_flex().w(px(120.)).gap_1().flex_wrap();
                    for r in refs {
                        let rc = ref_color(&r);
                        refs_wrap = refs_wrap.child(
                            div()
                                .px(px(4.))
                                .rounded(px(2.))
                                .max_w(px(110.))
                                .overflow_hidden()
                                .text_ellipsis()
                                .bg(tinted(rc, 0.18))
                                .text_color(color(rc))
                                .text_xs()
                                .whitespace_nowrap()
                                .child(r),
                        );
                    }
                    let mut row = h_flex()
                        .id(ElementId::Name(format!("git-commit-row-{}", i).into()))
                        .min_h(px(24.))
                        .py(px(2.))
                        .px(px(8.))
                        .gap_1()
                        .items_center()
                        .bg(bg)
                        .hover(|s| s.bg(tinted(tone_hex(PRIMARY), 0.08)))
                        .on_click(move |_, _, app| {
                            let _ = h_click.update(app, |v, cx| v.select_commit(c_sel.clone(), cx));
                        })
                        .on_mouse_down(MouseButton::Right, move |_, _, app| {
                            let c = c_ctx.clone();
                            let _ = h_ctx.update(app, move |v, cx| {
                                v.log_ctx = Some(c.clone());
                                v.file_ctx = None;
                                v.branch_ctx = None;
                                cx.notify();
                            });
                        })
                        .child(
                            div().w(px(22.)).child(
                                Checkbox::new(ElementId::Name(format!("git-log-check-{}", i).into()))
                                    .checked(checked)
                                    .xsmall()
                                    .on_click(move |_, _, app| {
                                        let _ = h_check.update(app, |v, cx| v.toggle_log_commit_select(hash_check.clone(), cx));
                                    }),
                            ),
                        )
                        .child(
                            div().w(px(60.)).child(
                                div()
                                    .px(px(4.))
                                    .rounded(px(2.))
                                    .bg(tinted(tone_hex(PRIMARY), 0.12))
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(tone(PRIMARY))
                                    .child(short_hash(&c.hash)),
                            ),
                        )
                        .child(
                            div().w(px(82.)).min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                                .text_xs().text_color(super::ui_style::text_c()).child(c.author.clone()),
                        )
                        .child(
                            div().w(px(64.)).text_xs().text_color(super::ui_style::muted_c())
                                .child(format_relative_date(&c.date)),
                        )
                        .child(
                            div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                                .text_xs().text_color(super::ui_style::text_c()).child(c.message.clone()),
                        )
                        .child(
                            div().w(px(36.)).flex().justify_center().when_some(c.file_count, |q, fc| {
                                q.child(
                                    div()
                                        .px(px(5.))
                                        .h(px(18.))
                                        .rounded(px(99.))
                                        .bg(tinted(tone_hex(PRIMARY), 0.12))
                                        .font_family("monospace")
                                        .text_xs()
                                        .text_color(tone(PRIMARY))
                                        .child(fc.to_string()),
                                )
                            }),
                        )
                        .child(div().w(px(120.)).min_w(px(0.)).child(refs_wrap));
                    rows = rows.child(row);
                }
                if filtered.is_empty() && !self.repo_loading {
                    rows = rows.child(
                        v_flex().id("git-log-empty").h(px(100.)).items_center().justify_center()
                            .child(div().text_xs().text_color(super::ui_style::muted_c()).child("没有提交记录")),
                    );
                }
                table = table.child(rows);
                if self.commits.len() >= self.log_limit {
                    let h_more = handle.clone();
                    table = table.child(
                        h_flex()
                            .id("git-log-load-more")
                            .justify_center()
                            .p(px(6.))
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(super::ui_style::border_c())
                            .bg(super::ui_style::card_bg())
                            .child(
                                Button::new("git-load-more")
                                    .ghost()
                                    .xsmall()
                                    .label(format!("加载更多 ({}/{})", self.commits.len(), self.commits.len() + 50))
                                    .disabled(self.repo_loading)
                                    .on_click(move |_, _, app| {
                                        let _ = h_more.update(app, |v, cx| v.load_more_log(cx));
                                    }),
                            ),
                    );
                }
                main = main.child(table);
            }
            LogViewMode::Graph => {
                let palette = [PRIMARY, GREEN, PURPLE, YELLOW, RED];
                let mut graph = v_flex()
                    .id("git-log-graph")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scrollbar()
                    .m(px(4.))
                    .rounded(px(4.))
                    .bg(super::ui_style::surface_alt_c())
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .p(px(4.))
                    .gap_0();
                if filtered.is_empty() && !self.repo_loading {
                    graph = graph.child(div().p_4().text_xs().text_color(super::ui_style::code_muted_c()).child("没有提交记录"));
                }
                for (i, c) in filtered.iter().enumerate() {
                    let seed: usize = c.hash.bytes().take(4).map(|b| b as usize).sum::<usize>() % palette.len();
                    let refs = parse_refs(&c.refs);
                    let dot_color = refs.first().map(|r| ref_color(r)).unwrap_or(palette[seed]);
                    let h_click = handle.clone();
                    let c_sel = c.clone();
                    let selected = self.selected_commit.as_ref().map(|s| s.hash.as_str()) == Some(c.hash.as_str());
                    let mut refs_wrap = h_flex().gap_1();
                    for r in refs {
                        let rc = ref_color(&r);
                        refs_wrap = refs_wrap.child(
                            div().px(px(4.)).rounded(px(2.)).bg(tinted(rc, 0.25)).text_color(color(rc)).text_xs().child(r),
                        );
                    }
                    graph = graph.child(
                        h_flex()
                            .id(ElementId::Name(format!("git-graph-row-{}", i).into()))
                            .h(px(26.))
                            .gap_2()
                            .items_center()
                            .px(px(4.))
                            .when(selected, |q| q.bg(tinted(tone_hex(PRIMARY), 0.16)))
                            .on_click(move |_, _, app| {
                                let _ = h_click.update(app, |v, cx| v.select_commit(c_sel.clone(), cx));
                            })
                            .child(
                                div().w(px(38.)).h_full().relative().flex().items_center()
                                    .child(div().absolute().left(px(18.)).top_0().h_full().w(px(2.)).bg(tinted(dot_color, 0.55)))
                                    .child(div().absolute().left(px(14.)).w(px(10.)).h(px(10.)).rounded_full().bg(color(dot_color))),
                            )
                            .child(
                                div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.25)).font_family("monospace")
                                    .text_xs().text_color(tone(PRIMARY)).child(short_hash(&c.hash)),
                            )
                            .child(refs_wrap)
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                                    .text_xs().text_color(super::ui_style::code_fg_c()).child(c.message.clone()),
                            )
                            .child(div().text_xs().text_color(super::ui_style::code_muted_c()).child(c.author.clone()))
                            .child(div().text_xs().text_color(super::ui_style::code_muted_c()).child(format_relative_date(&c.date))),
                    );
                }
                main = main.child(graph);
            }
            LogViewMode::Console => {
                let mut cons = v_flex()
                    .id("git-log-console")
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .m(px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::surface_alt_c());
                let mut out = v_flex().id("git-console-output").flex_1().min_h(px(0.)).overflow_y_scrollbar().p(px(8.)).gap_2();
                if self.console_history.is_empty() {
                    out = out
                        .child(div().text_xs().text_color(super::ui_style::code_muted_c()).child("命令控制台 — 输入任意 git 命令"))
                        .child(div().text_xs().text_color(super::ui_style::code_muted_c()).child("例如: status, log --oneline -10, branch -vv"));
                }
                for entry in &self.console_history {
                    out = out.child(
                        v_flex().gap_1().pb_2().border_b_1().border_color(super::ui_style::border_c())
                            .child(
                                h_flex().gap_1().items_center()
                                    .child(div().text_xs().text_color(if super::ui_style::is_light_mode() { color(0x15803d) } else { tone(0x22c55e) }).child("λ"))
                                    .child(div().text_xs().text_color(if entry.is_error { if super::ui_style::is_light_mode() { color(0x991b1b) } else { color(0xf85149) } } else { super::ui_style::code_fg_c() }).child(entry.command.clone())),
                            )
                            .when(!entry.output.is_empty(), |q| {
                                q.child(
                                    v_flex().gap_0().ml(px(12.)).p(px(6.)).rounded(px(4.)).border_1().border_color(super::ui_style::border_c()).bg(if super::ui_style::is_light_mode() { color(0xf1f5f9) } else { tinted(0xffffff, 0.05) })
                                        .children(entry.output.lines().map(|line| {
                                            div().font_family("monospace").text_xs()
                                                .text_color(if entry.is_error { if super::ui_style::is_light_mode() { color(0x991b1b) } else { color(0xf85149) } } else { super::ui_style::code_fg_c() })
                                                .child(line.to_string())
                                        })),
                                )
                            }),
                    );
                }
                cons = cons.child(out);
                cons = cons.child(
                    h_flex()
                        .px(px(8.))
                        .py(px(6.))
                        .gap_2()
                        .items_center()
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(super::ui_style::border_c())
                        .bg(if super::ui_style::is_light_mode() { color(0xf8fafc) } else { tinted(0xffffff, 0.05) })
                        .child(div().text_xs().text_color(if super::ui_style::is_light_mode() { color(0x15803d) } else { tone(0x22c55e) }).child("λ git"))
                        .child(Input::new(&self.console_input).flex_1()),
                );
                main = main.child(cons);
            }
        }
        if let Some(pop) = author_pop {
            main = main.child(pop);
        }
        inner = inner.child(main);
        if self.selected_commit.is_some() || self.preview_diff.is_some() {
            inner = inner.child(self.render_detail_pane(handle));
        }
        panel = panel.child(inner);
        panel.into_any_element()
    }

    fn render_manager(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> AnyElement {
        let top = self.render_topbar(handle);
        let commit_panel = self.render_commit_panel(handle, cx);
        let branch_tree = self.render_branch_tree(handle);
        let log_panel = self.render_log_panel(handle, cx);
        let body = h_flex()
            .id("git-manager-body")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_hidden()
            .child(commit_panel)
            .child(branch_tree)
            .child(log_panel);
        let mut root = v_flex()
            .id("git-manager")
            .size_full()
            .relative()
            .bg(super::ui_style::page_bg())
            .overflow_hidden()
            .child(top)
            .child(body);
        for m in self.render_topbar_menus(handle) {
            root = root.child(m);
        }
        if !self.status.is_empty() {
            root = root.child(
                div()
                    .id("git-toast")
                    .absolute()
                    .bottom(px(16.))
                    .right(px(16.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::card_bg())
                    .text_xs()
                    .text_color(super::ui_style::text_c())
                    .child(self.status.clone()),
            );
        }
        for m in self.render_modals(handle, cx) {
            root = root.child(m);
        }
        root.into_any_element()
    }

    fn render_list(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> AnyElement {
        let visible = filter_repos(&self.repos, &self.query);
        let mut root = v_flex()
            .id("git-repo-page")
            .size_full()
            .relative()
            .bg(super::ui_style::page_bg())
            .overflow_hidden();
        let mut scroll = v_flex()
            .id("git-repo-page-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .p(px(16.))
            .gap_3();
        // 页头
        let h_scan = handle.clone();
        let h_add = handle.clone();
        let scan_label = if self.show_scan { "扫描本地目录 ▴" } else { "扫描本地目录" };
        scroll = scroll.child(
            super::ui_style::page_header(
                "git-list-header",
                "代码", "git-list-eyebrow",
                "Git 仓库", "git-list-title",
                "仓库登记、分支与提交浏览；CI/CD 配置的来源", "git-list-subtitle",
                None,
                Some(
                    h_flex().gap(px(8.)).items_center()
                        .child(
                            secondary_btn("git-scan").small().label(scan_label)
                                .on_click(move |_, _, app| {
                                    let _ = h_scan.update(app, |v, cx| {
                                        v.show_scan = !v.show_scan;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            primary_btn("git-add").small().label("+ 添加仓库")
                                .on_click(move |_, _, app| {
                                    let _ = h_add.update(app, |v, cx| v.open_add(cx));
                                }),
                        )
                        .into_any_element(),
                ),
            ),
        );
        // 扫描面板
        if self.show_scan {
            let h_close = handle.clone();
            let h_do_scan = handle.clone();
            let mut panel = v_flex()
                .id("git-scan-panel")
                .rounded(px(8.))
                .border_1()
                .border_color(super::ui_style::border_c())
                .bg(super::ui_style::card_bg())
                .overflow_hidden();
            panel = panel.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px(px(12.))
                    .py(px(8.))
                    .bg(tinted(0x8b99ad, 0.10))
                    .border_b_1()
                    .border_color(super::ui_style::border_c())
                    .child(div().text_xs().text_color(super::ui_style::text_c()).child("扫描本地目录"))
                    .child(
                        Button::new("git-scan-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| { v.show_scan = false; cx.notify(); });
                            }),
                    ),
            );
            let mut body = v_flex().p(px(12.)).gap_2();
            body = body
                .child(div().text_xs().text_color(super::ui_style::muted_c()).child("输入工作目录路径，每行一个"))
                .child(Textarea::new(&self.scan_input).h(px(72.)).w_full());
            let mut row = h_flex().gap_3().items_center().child(
                primary_btn("git-scan-run").small()
                    .label(if self.scanning { "扫描中..." } else { "扫描" })
                    .disabled(self.scanning)
                    .on_click(move |_, _, app| {
                        let _ = h_do_scan.update(app, |v, cx| v.do_scan(cx));
                    }),
            );
            if let Some(n) = self.scan_result {
                let text = if n == 0 { "未找到仓库".to_string() } else { format!("找到 {} 个仓库", n) };
                row = row.child(div().text_xs().text_color(super::ui_style::muted_c()).child(text));
            }
            body = body.child(row);
            if !self.scanned_repos.is_empty() {
                let mut list = v_flex().id("git-scan-results").gap_1().max_h(px(200.)).overflow_y_scrollbar();
                for (i, r) in self.scanned_repos.iter().enumerate() {
                    let already = self.repos.iter().any(|x| x.path == r.path);
                    let h = handle.clone();
                    let repo = r.clone();
                    list = list.child(
                        h_flex()
                            .id(ElementId::Name(format!("git-scan-row-{}", i).into()))
                            .justify_between()
                            .items_center()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .bg(tinted(0x8b99ad, 0.08))
                            .gap_2()
                            .child(
                                v_flex().min_w(px(0.)).flex_1().gap_0p5()
                                    .child(div().text_xs().text_color(super::ui_style::text_c()).child(r.name.clone()))
                                    .child(
                                        div().font_family("monospace").text_xs().text_color(super::ui_style::muted_c())
                                            .overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.path.clone()),
                                    ),
                            )
                            .child(
                                if already {
                                    secondary_btn(ElementId::Name(format!("git-scan-add-{}", i).into())).xsmall().label("已添加").disabled(true)
                                } else {
                                    primary_btn(ElementId::Name(format!("git-scan-add-{}", i).into())).xsmall().label("添加")
                                }
                                .on_click(move |_, _, app| {
                                    let repo = repo.clone();
                                    let _ = h.update(app, move |v, cx| v.add_scanned_repo(repo.clone(), cx));
                                }),
                            ),
                    );
                }
                body = body.child(list);
            }
            panel = panel.child(body);
            scroll = scroll.child(panel);
        }
        // 搜索栏
        scroll = scroll.child(
            h_flex()
                .id("git-search-bar")
                .gap_3()
                .items_center()
                .child(div().flex_1().min_w(px(200.)).child(Input::new(&self.query_input).w_full()))
                .child(div().text_xs().text_color(super::ui_style::muted_c()).child(format!("{} 个仓库", visible.len()))),
        );
        // 仓库卡片 / 空态
        if visible.is_empty() {
            let h_empty_add = handle.clone();
            scroll = scroll.child(
                v_flex()
                    .id("git-empty")
                    .py(px(48.))
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(super::icons::tabler_icon("git", 44.).text_color(super::ui_style::muted_c()))
                    .child(
                        div().text_base().text_color(super::ui_style::text_c())
                            .child(if !self.query.trim().is_empty() { "没有找到匹配的仓库" } else { "暂无 Git 仓库" }),
                    )
                    .child(
                        div().text_xs().text_color(super::ui_style::muted_c())
                            .child(if !self.query.trim().is_empty() { "尝试其他搜索词" } else { "点击下方按钮添加第一个仓库" }),
                    )
                    .when(self.query.trim().is_empty(), |q| {
                        q.child(
                            primary_btn("git-empty-add").label("+ 添加仓库")
                                .on_click(move |_, _, app| {
                                    let _ = h_empty_add.update(app, |v, cx| v.open_add(cx));
                                }),
                        )
                    }),
            );
        } else {
            let mut list = v_flex().id("git-repo-cards").gap_2();
            for (i, r) in visible.iter().enumerate() {
                let rid = r.id.clone();
                let open_row = r.clone();
                let edit_row = r.clone();
                let del_row = r.clone();
                let h_open = handle.clone();
                let h_open_dbl = handle.clone();
                let h_edit = handle.clone();
                let h_del = handle.clone();
                let open_dbl = r.clone();
                let mut card_el = card(ElementId::Name(format!("git-repo-card-{}", i).into()))
                    .px(px(16.))
                    .py(px(12.))
                    .flex()
                    .items_center()
                    .gap_4()
                    .cursor_pointer()
                    .hover(|s| s.border_color(tinted(tone_hex(PRIMARY), 0.45)).bg(tinted(tone_hex(PRIMARY), 0.04)))
                    .on_click(move |ev, _, app| {
                        if is_double_click(ev) {
                            let repo = open_dbl.clone();
                            let _ = h_open_dbl.update(app, move |v, cx| v.open_repo(repo.clone(), cx));
                        }
                    });
                let mut mid = v_flex().gap_1().min_w(px(160.)).max_w(px(240.));
                if !r.remote.is_empty() {
                    mid = mid.child(
                        h_flex().gap_1().items_center()
                            .child(Icon::new(IconName::Globe).size(px(11.)).text_color(super::ui_style::muted_c()))
                            .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                                .text_xs().text_color(super::ui_style::muted_c()).child(r.remote.clone())),
                    );
                }
                if !r.branch.is_empty() {
                    mid = mid.child(
                        h_flex().gap_1().items_center()
                            .child(super::icons::tabler_icon("git", 12.).text_color(super::ui_style::muted_c()))
                            .child(
                                div().px(px(6.)).py(px(1.)).rounded(px(3.)).bg(tinted(tone_hex(PRIMARY), 0.12))
                                    .text_xs().text_color(tone(PRIMARY)).child(r.branch.clone()),
                            ),
                    );
                }
                if !r.last_opened.is_empty() {
                    mid = mid.child(
                        h_flex().gap_1().items_center()
                            .child(div().text_xs().text_color(super::ui_style::muted_c()).child("◷"))
                            .child(div().text_xs().text_color(super::ui_style::muted_c()).child(format_repo_time(&r.last_opened))),
                    );
                }
                card_el = card_el
                    .child(
                        h_flex().flex_1().min_w(px(0.)).gap_3().items_center()
                            .child(super::icons::tabler_icon("git", 18.).text_color(tone(PRIMARY)))
                            .child(
                                v_flex().flex_1().min_w(px(0.)).gap_1()
                                    .child(
                                        h_flex().gap_2().items_center()
                                            .child(div().text_sm().text_color(super::ui_style::text_c()).child(r.name.clone())),
                                    )
                                    .child(
                                        h_flex().gap_1().items_center()
                                            .child(Icon::new(IconName::Folder).size(px(12.)).text_color(super::ui_style::muted_c()))
                                            .child(
                                                div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                                                    .font_family("monospace").text_xs().text_color(super::ui_style::muted_c())
                                                    .child(r.path.clone()),
                                            ),
                                    ),
                            ),
                    )
                    .child(mid)
                    .child(
                        h_flex().gap_1().flex_shrink_0()
                            .child(
                                primary_btn(ElementId::Name(format!("git-open-{}", i).into())).xsmall().label("打开")
                                    .on_click(move |_, _, app| {
                                        let repo = open_row.clone();
                                        let _ = h_open.update(app, move |v, cx| v.open_repo(repo.clone(), cx));
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("git-edit-{}", i).into())).ghost().xsmall().label("✎")
                                    .on_click(move |_, _, app| {
                                        let repo = edit_row.clone();
                                        let _ = h_edit.update(app, move |v, cx| v.open_edit(repo.clone(), cx));
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("git-del-{}", i).into())).ghost().xsmall().label("×")
                                    .on_click(move |_, _, app| {
                                        let repo = del_row.clone();
                                        let rid = rid.clone();
                                        let _ = h_del.update(app, move |v, cx| {
                                            let _ = &rid;
                                            v.confirm_delete_repo = Some(repo.clone());
                                            cx.notify();
                                        });
                                    }),
                            ),
                    );
                list = list.child(card_el);
            }
            scroll = scroll.child(list);
        }
        root = root.child(scroll);
        if !self.status.is_empty() {
            root = root.child(
                div()
                    .id("git-toast")
                    .absolute()
                    .bottom(px(16.))
                    .right(px(16.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::card_bg())
                    .text_xs()
                    .text_color(super::ui_style::text_c())
                    .child(self.status.clone()),
            );
        }
        for m in self.render_modals(handle, cx) {
            root = root.child(m);
        }
        root.into_any_element()
    }

    fn render_modals(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if self.active_repo.is_none() {
            // 添加/编辑仓库 Modal
            if self.form_open {
                let h_close = handle.clone();
                let h_cancel = handle.clone();
                let h_pick = handle.clone();
                let h_save = handle.clone();
                let editing = !self.form_id.is_empty();
                let mut dialog = card("git-repo-form").w(px(640.)).flex().flex_col().gap_3();
                dialog = dialog.child(
                    h_flex().justify_between().items_center()
                        .child(div().text_lg().text_color(super::ui_style::text_c()).child(if editing { "编辑仓库" } else { "添加仓库" }))
                        .child(
                            Button::new("git-form-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| v.close_form(cx));
                                }),
                        ),
                );
                // 本地路径
                let mut path_field = v_flex().gap_1()
                    .child(
                        h_flex().gap_1().items_center()
                            .child(div().text_xs().text_color(super::ui_style::text_c()).child("本地路径"))
                            .child(div().text_xs().text_color(tone(RED)).child("*")),
                    )
                    .child(
                        h_flex().gap_2().items_center()
                            .child(div().flex_1().child(Input::new(&self.form_path).w_full()))
                            .child(
                                secondary_btn("git-form-pick-dir").xsmall().label("选择")
                                    .on_click(move |_, _, app| {
                                        let _ = h_pick.update(app, |v, cx| v.pick_directory(cx));
                                    }),
                            ),
                    );
                if self.form_validating {
                    path_field = path_field.child(
                        div()
                            .id("git-form-path-status")
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .bg(tinted(tone_hex(YELLOW), 0.12))
                            .text_xs()
                            .text_color(tone(YELLOW))
                            .child("检查中..."),
                    );
                } else if let Some((ok, msg)) = &self.form_validation {
                    let (fg, bg) = if *ok {
                        (tone(GREEN), tinted(tone_hex(GREEN), 0.12))
                    } else {
                        (tone(RED), tinted(tone_hex(RED), 0.12))
                    };
                    path_field = path_field.child(
                        div()
                            .id("git-form-path-status")
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .bg(bg)
                            .text_xs()
                            .text_color(fg)
                            .child(msg.clone()),
                    );
                }
                path_field = path_field.child(
                    div().text_xs().text_color(super::ui_style::muted_c()).child("输入或选择一个 Git 仓库的本地路径"),
                );
                dialog = dialog.child(path_field);
                dialog = dialog
                    .child(
                        v_flex().gap_1()
                            .child(div().text_xs().text_color(super::ui_style::text_c()).child("仓库名称"))
                            .child(Input::new(&self.form_name).w_full()),
                    )
                    .child(
                        h_flex().gap_4()
                            .child(
                                v_flex().flex_1().gap_1()
                                    .child(div().text_xs().text_color(super::ui_style::text_c()).child("远程 URL"))
                                    .child(Input::new(&self.form_remote).w_full()),
                            )
                            .child(
                                v_flex().flex_1().gap_1()
                                    .child(div().text_xs().text_color(super::ui_style::text_c()).child("当前分支"))
                                    .child(Input::new(&self.form_branch).w_full()),
                            ),
                    )
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(
                                secondary_btn("git-form-cancel").label("取消")
                                    .on_click(move |_, _, app| {
                                        let _ = h_cancel.update(app, |v, cx| v.close_form(cx));
                                    }),
                            )
                            .child(
                                primary_btn("git-form-save").label(if editing { "保存" } else { "添加" })
                                    .disabled(self.form_saving)
                                    .on_click(move |_, _, app| {
                                        let _ = h_save.update(app, |v, cx| v.save_form(cx));
                                    }),
                            ),
                    );
                out.push(modal_overlay("git-form-overlay", dialog).into_any_element());
            }
            // 删除仓库确认
            if let Some(repo) = self.confirm_delete_repo.clone() {
                let h_no = handle.clone();
                let h_yes = handle.clone();
                let rid = repo.id.clone();
                let dialog = card("git-repo-delete-confirm").w(px(420.)).flex().flex_col().gap_3()
                    .child(div().text_lg().text_color(super::ui_style::text_c()).child("确认删除仓库"))
                    .child(div().text_sm().text_color(super::ui_style::text_c()).child(format!("确定要删除仓库「{}」吗？", repo.name)))
                    .child(div().text_xs().text_color(super::ui_style::muted_c()).child("此操作仅从列表中移除，不会删除本地仓库文件。"))
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(
                                danger_btn("git-repo-delete-yes").label("删除")
                                    .on_click(move |_, _, app| {
                                        let rid = rid.clone();
                                        let _ = h_yes.update(app, move |v, cx| v.perform_delete_repo(rid.clone(), cx));
                                    }),
                            )
                            .child(
                                secondary_btn("git-repo-delete-cancel").label("取消")
                                    .on_click(move |_, _, app| {
                                        let _ = h_no.update(app, |v, cx| { v.confirm_delete_repo = None; cx.notify(); });
                                    }),
                            ),
                    );
                out.push(modal_overlay("git-repo-delete-overlay", dialog).into_any_element());
            }
            return out;
        }
        // ===== 仓库管理弹层 =====
        out.extend(self.render_branch_modals(handle, cx));
        out.extend(self.render_action_modals(handle, cx));
        out
    }

    fn render_branch_modals(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let search = self.branch_search_input.read(cx).value().to_lowercase();
        // 分支管理弹窗
        if self.show_branches_popup {
            let h_close = handle.clone();
            let h_new = handle.clone();
            let h_merge = handle.clone();
            let mut dialog = card("git-branches-popup").w(px(480.)).max_h(px(590.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.))
                        .border_b_1().border_color(super::ui_style::border_c())
                        .child(
                            h_flex().gap_1().items_center()
                                .child(super::icons::tabler_icon("git", 12.).text_color(tone(PRIMARY)))
                                .child(div().text_base().text_color(super::ui_style::text_c()).child("分支"))
                                .child(div().text_xs().text_color(super::ui_style::muted_c()).child(self.current_branch.clone())),
                        )
                        .child(
                            Button::new("git-branches-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| { v.show_branches_popup = false; cx.notify(); });
                                }),
                        ),
                )
                .child(
                    div().px(px(14.)).pt(px(8.)).pb(px(4.)).child(Input::new(&self.branch_search_input).w_full()),
                )
                .child(
                    h_flex().gap_2().px(px(14.)).py(px(8.)).border_b_1().border_color(super::ui_style::border_c())
                        .child(
                            primary_btn("git-branch-popup-new").small().label("+ 新建分支")
                                .on_click(move |_, _, app| {
                                    let _ = h_new.update(app, |v, cx| v.open_create_branch(None, cx));
                                }),
                        )
                        .child(
                            secondary_btn("git-branch-popup-merge").small().label("合并分支...")
                                .on_click(move |_, _, app| {
                                    let _ = h_merge.update(app, |v, cx| v.open_merge_dialog(None, cx));
                                }),
                        ),
                );
            let mut content = v_flex().id("git-branches-content").flex_1().min_h(px(0.)).overflow_y_scrollbar().py(px(4.));
            let locals: Vec<BranchInfo> = self.branches.iter().filter(|b| !b.is_remote && (search.is_empty() || b.name.to_lowercase().contains(&search))).cloned().collect();
            let remotes: Vec<BranchInfo> = self.branches.iter().filter(|b| b.is_remote && (search.is_empty() || b.name.to_lowercase().contains(&search))).cloned().collect();
            content = content.child(
                div().px(px(16.)).py(px(4.)).text_xs().text_color(super::ui_style::muted_c()).child(format!("本地分支 ({})", locals.len())),
            );
            if locals.is_empty() {
                content = content.child(
                    div().px(px(16.)).py(px(6.)).text_xs().text_color(super::ui_style::muted_c())
                        .child(if search.is_empty() { "没有本地分支" } else { "没有匹配的分支" }),
                );
            }
            for b in &locals {
                let current = b.is_current;
                let h_row = handle.clone();
                let h_co = handle.clone();
                let h_newfrom = handle.clone();
                let h_merge_one = handle.clone();
                let h_rename = handle.clone();
                let h_del = handle.clone();
                let bname_row = b.name.clone();
                let bname_co = b.name.clone();
                let bname_new = b.name.clone();
                let bname_merge = b.name.clone();
                let bname_ren = b.name.clone();
                let bname_del = b.name.clone();
                let bid = b.name.clone();
                let mut row = h_flex()
                    .id(ElementId::Name(format!("git-popup-branch-{}", bid).into()))
                    .mx(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).gap_2().items_center()
                    .when(current, |q| q.bg(tinted(tone_hex(PRIMARY), 0.10)))
                    .hover(|s| s.bg(super::ui_style::page_bg()))
                    .on_click(move |_, _, app| {
                        if !current {
                            let b = bname_row.clone();
                            let _ = h_row.update(app, move |v, cx| v.checkout_branch(b.clone(), cx));
                        }
                    })
                    .child(super::icons::tabler_icon("git", 12.).text_color(if current { tone(PRIMARY) } else { super::ui_style::muted_c() }))
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                            .text_sm().text_color(super::ui_style::text_c()).child(b.name.clone()),
                    );
                if current {
                    row = row.child(div().px(px(5.)).rounded(px(3.)).bg(tone(PRIMARY)).text_color(super::ui_style::primary_content_c()).text_xs().child("当前"));
                } else {
                    row = row
                        .child(Button::new(ElementId::Name(format!("git-popup-co-{}", bid).into())).ghost().xsmall().label("签出")
                            .on_click(move |_, _, app| {
                                let b = bname_co.clone();
                                let _ = h_co.update(app, move |v, cx| { v.show_branches_popup = false; v.checkout_branch(b.clone(), cx); });
                            }))
                        .child(Button::new(ElementId::Name(format!("git-popup-newfrom-{}", bid).into())).ghost().xsmall().label("＋")
                            .on_click(move |_, _, app| {
                                let b = bname_new.clone();
                                let _ = h_newfrom.update(app, move |v, cx| v.open_create_branch(Some(b.clone()), cx));
                            }))
                        .child(Button::new(ElementId::Name(format!("git-popup-merge-{}", bid).into())).ghost().xsmall().label("合并")
                            .on_click(move |_, _, app| {
                                let b = bname_merge.clone();
                                let _ = h_merge_one.update(app, move |v, cx| {
                                    v.show_branches_popup = false;
                                    v.open_merge_dialog(Some(b.clone()), cx);
                                });
                            }))
                        .child(Button::new(ElementId::Name(format!("git-popup-ren-{}", bid).into())).ghost().xsmall().label("✎")
                            .on_click(move |_, _, app| {
                                let b = bname_ren.clone();
                                let _ = h_rename.update(app, move |v, cx| v.open_branch_rename(b.clone(), cx));
                            }))
                        .child(Button::new(ElementId::Name(format!("git-popup-del-{}", bid).into())).ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let b = bname_del.clone();
                                let _ = h_del.update(app, move |v, cx| {
                                    v.confirm_delete_branch = Some((b.clone(), false));
                                    cx.notify();
                                });
                            }));
                }
                content = content.child(row);
            }
            content = content.child(
                div().px(px(16.)).py(px(4.)).mt(px(4.)).border_t_1().border_color(tinted(0x8b99ad, 0.10))
                    .text_xs().text_color(super::ui_style::muted_c()).child(format!("远程分支 ({})", remotes.len())),
            );
            if remotes.is_empty() {
                content = content.child(
                    div().px(px(16.)).py(px(6.)).text_xs().text_color(super::ui_style::muted_c())
                        .child(if search.is_empty() { "没有远程分支" } else { "没有匹配的分支" }),
                );
            }
            for b in &remotes {
                let h_co = handle.clone();
                let h_del = handle.clone();
                let bname = b.name.clone();
                let bname_del = b.name.clone();
                let mut row = h_flex()
                    .id(ElementId::Name(format!("git-popup-remote-{}", b.name).into()))
                    .mx(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).gap_2().items_center()
                    .hover(|s| s.bg(super::ui_style::page_bg()))
                    .child(Icon::new(IconName::Globe).size(px(12.)).text_color(super::ui_style::muted_c()))
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                            .text_sm().text_color(super::ui_style::text_c()).child(b.name.clone()),
                    );
                row = row
                    .child(Button::new(ElementId::Name(format!("git-popup-rco-{}", b.name).into())).ghost().xsmall().label("检出")
                        .on_click(move |_, _, app| {
                            let b = bname.clone();
                            let _ = h_co.update(app, move |v, cx| { v.show_branches_popup = false; v.checkout_remote_branch(b.clone(), cx); });
                        }))
                    .child(Button::new(ElementId::Name(format!("git-popup-rdel-{}", b.name).into())).ghost().xsmall().label("×")
                        .on_click(move |_, _, app| {
                            let b = bname_del.clone();
                            let _ = h_del.update(app, move |v, cx| { v.confirm_delete_branch = Some((b.clone(), true)); cx.notify(); });
                        }));
                content = content.child(row);
            }
            dialog = dialog.child(content);
            out.push(modal_overlay("git-branches-overlay", dialog).into_any_element());
        }
        // 新建分支
        if self.show_create_branch {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_create = handle.clone();
            let can_create = !self.new_branch_name_input.read(cx).value().trim().is_empty();
            let dialog = card("git-create-branch-modal").w(px(460.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_lg().text_color(super::ui_style::text_c()).child("新建分支"))
                        .child(Button::new("git-create-branch-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_create_branch = false; cx.notify(); }); })),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("分支名称"))
                        .child(Input::new(&self.new_branch_name_input).w_full()),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("基于"))
                        .child(self.d_new_branch_from.element("git-new-branch-from", 420.)),
                )
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-create-branch-cancel").label("取消")
                            .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| { v.show_create_branch = false; cx.notify(); }); }))
                        .child(primary_btn("git-create-branch-ok").label("创建").disabled(!can_create)
                            .on_click(move |_, _, app| { let _ = h_create.update(app, |v, cx| v.do_create_branch(cx)); })),
                );
            out.push(modal_overlay("git-create-branch-overlay", dialog).into_any_element());
        }
        // 合并分支
        if self.show_merge_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_merge = handle.clone();
            let q = self.merge_search_input.read(cx).value().to_lowercase();
            let candidates: Vec<BranchInfo> = self.branches.iter().filter(|b| !b.is_remote && !b.is_current && (q.is_empty() || b.name.to_lowercase().contains(&q))).cloned().collect();
            let mut list = v_flex().id("git-merge-candidates").max_h(px(240.)).overflow_y_scrollbar().p(px(6.)).gap_1()
                .rounded(px(8.)).border_1().border_color(super::ui_style::border_c());
            if candidates.is_empty() {
                list = list.child(div().p_2().text_xs().text_color(super::ui_style::muted_c()).child("没有可合并的本地分支"));
            }
            for (i, b) in candidates.iter().enumerate() {
                let h = handle.clone();
                let bname = b.name.clone();
                let is_sel = self.merge_target.as_deref() == Some(b.name.as_str());
                list = list.child(
                    h_flex()
                        .id(ElementId::Name(format!("git-merge-item-{}", i).into()))
                        .px(px(8.)).py(px(5.)).rounded(px(6.)).gap_2().items_center()
                        .when(is_sel, |x| x.bg(tinted(tone_hex(PRIMARY), 0.12)))
                        .hover(|s| s.bg(super::ui_style::page_bg()))
                        .on_click(move |_, _, app| {
                            let b = bname.clone();
                            let _ = h.update(app, move |v, cx| { v.merge_target = Some(b.clone()); cx.notify(); });
                        })
                        .child(super::icons::tabler_icon("git", 12.).text_color(super::ui_style::muted_c()))
                        .child(div().flex_1().text_sm().text_color(super::ui_style::text_c()).child(b.name.clone()))
                        .child(
                            div().w(px(12.)).h(px(12.)).rounded_full()
                                .border_2().border_color(if is_sel { tone(PRIMARY) } else { super::ui_style::muted_c() }),
                        ),
                );
            }
            let dialog = card("git-merge-modal").w(px(460.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_base().text_color(super::ui_style::text_c()).child(format!("合并分支到 {}", self.current_branch)))
                        .child(Button::new("git-merge-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_merge_dialog = false; v.merge_target = None; cx.notify(); }); })),
                )
                .child(div().text_sm().text_color(super::ui_style::muted_c()).child("选择要合并到当前分支的分支："))
                .child(Input::new(&self.merge_search_input).w_full())
                .child(list)
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-merge-cancel").label("取消")
                            .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| { v.show_merge_dialog = false; v.merge_target = None; cx.notify(); }); }))
                        .child(primary_btn("git-merge-ok").label("合并").disabled(self.merge_target.is_none() || self.merging)
                            .on_click(move |_, _, app| { let _ = h_merge.update(app, |v, cx| v.do_merge(cx)); })),
                );
            out.push(modal_overlay("git-merge-overlay", dialog).into_any_element());
        }
        // 重命名分支
        if self.show_branch_rename {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let can_ok = !self.branch_rename_new_input.read(cx).value().trim().is_empty();
            let dialog = card("git-branch-rename-modal").w(px(460.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_lg().text_color(super::ui_style::text_c()).child("重命名分支"))
                        .child(Button::new("git-branch-rename-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_branch_rename = false; cx.notify(); }); })),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("当前名称"))
                        .child(div().px(px(8.)).py(px(6.)).rounded(px(4.)).border_1().border_color(super::ui_style::border_c())
                            .text_sm().text_color(super::ui_style::muted_c()).child(self.branch_rename_old.clone())),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("新名称"))
                        .child(Input::new(&self.branch_rename_new_input).w_full()),
                )
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-branch-rename-cancel").label("取消")
                            .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| { v.show_branch_rename = false; cx.notify(); }); }))
                        .child(primary_btn("git-branch-rename-ok").label("重命名").disabled(!can_ok)
                            .on_click(move |_, _, app| { let _ = h_ok.update(app, |v, cx| v.do_branch_rename(cx)); })),
                );
            out.push(modal_overlay("git-branch-rename-overlay", dialog).into_any_element());
        }
        // 删除分支确认
        if let Some((name, is_remote)) = self.confirm_delete_branch.clone() {
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let dialog = card("git-delete-branch-modal").w(px(420.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(super::ui_style::text_c()).child(if is_remote { "删除远程分支" } else { "删除分支" }))
                .child(div().text_sm().text_color(super::ui_style::text_c()).child(format!("确定删除分支 {} ?", name)))
                .when(is_remote, |q| q.child(div().text_xs().text_color(tone(RED)).child("此操作不可撤销！")))
                .child(
                    h_flex().justify_end().gap_2()
                        .child(danger_btn("git-delete-branch-yes").label("删除")
                            .on_click(move |_, _, app| {
                                let n = name.clone();
                                let _ = h_ok.update(app, move |v, cx| v.perform_delete_branch(n.clone(), is_remote, cx));
                            }))
                        .child(secondary_btn("git-delete-branch-cancel").label("取消")
                            .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| { v.confirm_delete_branch = None; cx.notify(); }); })),
                );
            out.push(modal_overlay("git-delete-branch-overlay", dialog).into_any_element());
        }
        // 比较分支
        if self.show_compare_branches {
            let h_close = handle.clone();
            let mut dialog = card("git-compare-branches-modal").w(px(400.)).flex().flex_col().gap_2()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_base().text_color(super::ui_style::text_c()).child("比较分支"))
                        .child(Button::new("git-compare-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_compare_branches = false; cx.notify(); }); })),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(div().min_w(px(80.)).text_xs().text_color(super::ui_style::muted_c()).child("当前分支"))
                        .child(div().font_family("monospace").text_sm().text_color(tone(PRIMARY)).child(self.current_branch.clone())),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("对比分支"))
                        .child(self.d_compare_branch.element("git-compare-target", 352.)),
                );
            if let Some(r) = &self.compare_result {
                dialog = dialog.child(
                    v_flex().gap_1().py(px(8.)).border_t_1().border_color(super::ui_style::border_c())
                        .child(
                            h_flex().gap_2().items_center()
                                .child(div().min_w(px(80.)).text_sm().text_color(super::ui_style::muted_c()).child("变更文件:"))
                                .child(div().text_sm().text_color(super::ui_style::text_c()).child(r.changed_files.to_string())),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(div().min_w(px(80.)).text_sm().text_color(super::ui_style::muted_c()).child("新增行数:"))
                                .child(div().text_sm().text_color(tone(GREEN)).child(r.insertions.to_string())),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(div().min_w(px(80.)).text_sm().text_color(super::ui_style::muted_c()).child("删除行数:"))
                                .child(div().text_sm().text_color(tone(RED)).child(r.deletions.to_string())),
                        ),
                );
            }
            let h_done = handle.clone();
            dialog = dialog.child(
                h_flex().justify_end().pt(px(8.))
                    .child(secondary_btn("git-compare-done").label("关闭")
                        .on_click(move |_, _, app| {
                            let _ = h_done.update(app, |v, cx| { v.show_compare_branches = false; cx.notify(); });
                        })),
            );
            out.push(modal_overlay("git-compare-overlay", dialog).into_any_element());
        }
        out
    }

    fn render_action_modals(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        out.extend(self.render_ctx_modals(handle, cx));
        out.extend(self.render_ops_modals(handle, cx));
        out
    }

    fn render_ctx_modals(&self, handle: &gpui_kit::Entity<GitView>, _cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let menu_bg = super::ui_style::card_bg();
        let border = super::ui_style::border_c();
        let text_c = super::ui_style::text_c();
        let item = |id: String, label: &str| -> gpui_kit::Stateful<gpui_kit::Div> {
            div()
                .id(ElementId::Name(id.into()))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(4.))
                .text_xs()
                .text_color(text_c)
                .hover(|s| s.bg(hover_bg()))
                .child(label.to_string())
        };
        // 点击空白处关闭右键菜单（对齐原版 document click 关闭）
        if self.file_ctx.is_some() || self.branch_ctx.is_some() || self.log_ctx.is_some() {
            let h_bg1 = handle.clone();
            let h_bg2 = handle.clone();
            out.push(
                div()
                    .id("git-ctx-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, move |_, _, app| {
                        let _ = h_bg1.update(app, |v, cx| {
                            v.file_ctx = None;
                            v.branch_ctx = None;
                            v.log_ctx = None;
                            cx.notify();
                        });
                    })
                    .on_mouse_down(MouseButton::Right, move |_, _, app| {
                        let _ = h_bg2.update(app, |v, cx| {
                            v.file_ctx = None;
                            v.branch_ctx = None;
                            v.log_ctx = None;
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
        }
        // ===== 文件右键菜单 =====
        if let Some(ctx) = self.file_ctx.clone() {
            let mut menu = div()
                .id("git-file-ctx")
                .occlude()
                .absolute()
                .left(px(330.))
                .top(px(90.))
                .w(px(210.))
                .p(px(4.))
                .flex()
                .flex_col()
                .gap_0p5()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(menu_bg);
            let items: Vec<(&str, &str)> = vec![
                ("diff", "查看差异"),
                ("history", "查看历史"),
                ("blame", "查看作者"),
                ("compareBranch", "与分支比较..."),
            ];
            for (act, label) in items {
                let h = handle.clone();
                let a = act.to_string();
                menu = menu.child(item(format!("git-file-ctx-{}", act), label).on_click(move |_, _, app| {
                    let a = a.clone();
                    let _ = h.update(app, move |v, cx| v.file_action(a.as_str(), cx));
                }));
            }
            menu = menu.child(div().h(px(1.)).bg(border).my(px(2.)));
            if ctx.file_type == "untracked" {
                let h = handle.clone();
                menu = menu.child(item("git-file-ctx-add".into(), "添加到版本控制").on_click(move |_, _, app| {
                    let _ = h.update(app, |v, cx| v.file_action("add", cx));
                }));
            } else {
                let h1 = handle.clone();
                let h2 = handle.clone();
                menu = menu
                    .child(item("git-file-ctx-discard".into(), "撤销更改").on_click(move |_, _, app| {
                        let _ = h1.update(app, |v, cx| v.file_action("discard", cx));
                    }))
                    .child(item("git-file-ctx-reset".into(), "从版本控制移除").on_click(move |_, _, app| {
                        let _ = h2.update(app, |v, cx| v.file_action("reset", cx));
                    }));
            }
            let h = handle.clone();
            menu = menu.child(div().h(px(1.)).bg(border).my(px(2.)).into_any_element()).child(
                item("git-file-ctx-gitignore".into(), "添加到 .gitignore").on_click(move |_, _, app| {
                    let _ = h.update(app, |v, cx| v.file_action("gitignore", cx));
                }),
            );
            out.push(menu.into_any_element());
        }
        // ===== 分支右键菜单 =====
        if let Some((name, is_remote)) = self.branch_ctx.clone() {
            let mut menu = div()
                .id("git-branch-ctx")
                .occlude()
                .absolute()
                .left(px(530.))
                .top(px(90.))
                .w(px(220.))
                .p(px(4.))
                .flex()
                .flex_col()
                .gap_0p5()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(menu_bg);
            if !is_remote {
                let actions: [(&str, &str); 8] = [
                    ("checkout", "签出"),
                    ("new-branch", "新建分支（基于此）"),
                    ("merge", "合并到当前分支"),
                    ("compare", "与当前分支比较"),
                    ("push", "推送"),
                    ("pull", "拉取"),
                    ("rename", "重命名"),
                    ("delete", "删除"),
                ];
                for (act, label) in actions {
                    let h = handle.clone();
                    let a = act.to_string();
                    let n = name.clone();
                    menu = menu.child(
                        item(format!("git-branch-ctx-{}", act), label)
                            .when(act == "delete", |q| q.text_color(tone(RED)))
                            .on_click(move |_, _, app| {
                                let a = a.clone();
                                let n = n.clone();
                                let _ = h.update(app, move |v, cx| {
                                    v.branch_ctx = None;
                                    match a.as_str() {
                                        "checkout" => {
                                            v.confirm_checkout = Some((n.clone(), false));
                                            cx.notify();
                                        }
                                        "new-branch" => v.open_create_branch(Some(n.clone()), cx),
                                        "merge" => v.open_merge_dialog(Some(n.clone()), cx),
                                        "compare" => v.open_compare_branches(Some(n.clone()), cx),
                                        "push" => v.open_push_dialog(cx),
                                        "pull" => v.open_pull_dialog(cx),
                                        "rename" => v.open_branch_rename(n.clone(), cx),
                                        "delete" => {
                                            v.confirm_delete_branch = Some((n.clone(), false));
                                            cx.notify();
                                        }
                                        _ => {}
                                    }
                                });
                            }),
                    );
                }
            } else {
                let h1 = handle.clone();
                let h2 = handle.clone();
                let n1 = name.clone();
                let n2 = name.clone();
                menu = menu
                    .child(item("git-branch-ctx-rco".into(), "检出为本地分支").on_click(move |_, _, app| {
                        let n = n1.clone();
                        let _ = h1.update(app, move |v, cx| {
                            v.branch_ctx = None;
                            v.show_branches_popup = false;
                            v.confirm_checkout = Some((n.clone(), true));
                            cx.notify();
                        });
                    }))
                    .child(div().h(px(1.)).bg(border).my(px(2.)))
                    .child(
                        item("git-branch-ctx-rdel".into(), "删除远程分支")
                            .text_color(tone(RED))
                            .on_click(move |_, _, app| {
                                let n = n2.clone();
                                let _ = h2.update(app, move |v, cx| {
                                    v.branch_ctx = None;
                                    v.confirm_delete_branch = Some((n.clone(), true));
                                    cx.notify();
                                });
                            }),
                    );
            }
            out.push(menu.into_any_element());
        }
        // ===== 日志右键菜单 =====
        if let Some(c) = self.log_ctx.clone() {
            let mut menu = div()
                .id("git-log-ctx")
                .occlude()
                .absolute()
                .left(px(740.))
                .top(px(110.))
                .w(px(220.))
                .p(px(4.))
                .flex()
                .flex_col()
                .gap_0p5()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(menu_bg);
            let actions: [(&str, &str); 13] = [
                ("view-detail", "查看详情"),
                ("copy-hash", "复制 hash"),
                ("", ""),
                ("cherry-pick", "拣选提交"),
                ("revert", "回退提交"),
                ("reset", "重置到该提交..."),
                ("", ""),
                ("create-tag", "创建标签..."),
                ("compare-commits", "与其他提交比较..."),
                ("get-file", "获取该版本文件..."),
                ("", ""),
                ("cherry-pick-multi", "批量拣选提交..."),
                ("compare-with", "与指定提交比较..."),
            ];
            for (act, label) in actions {
                if act.is_empty() {
                    menu = menu.child(div().h(px(1.)).bg(border).my(px(2.)));
                    continue;
                }
                let h = handle.clone();
                let a = act.to_string();
                menu = menu.child(item(format!("git-log-ctx-{}", act), label).on_click(move |_, _, app| {
                    let a = a.clone();
                    let _ = h.update(app, move |v, cx| v.log_action(a.as_str(), cx));
                }));
            }
            let _ = c;
            out.push(menu.into_any_element());
        }
        // ===== 拣选确认 =====
        if let Some(hash) = self.confirm_cherry.clone() {
            let h_no = handle.clone();
            let h_yes = handle.clone();
            let dialog = card("git-cherry-confirm").w(px(448.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(super::ui_style::text_c()).child("拣选提交"))
                .child(
                    h_flex().gap_1().items_center().text_sm().text_color(super::ui_style::text_c())
                        .child("将提交")
                        .child(div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.12)).font_family("monospace").text_xs().text_color(tone(PRIMARY)).child(short_hash(&hash)))
                        .child("应用到当前分支？"),
                )
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-cherry-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_no.update(app, |v, cx| { v.confirm_cherry = None; cx.notify(); });
                        }))
                        .child(primary_btn("git-cherry-ok").label("拣选提交").on_click(move |_, _, app| {
                            let _ = h_yes.update(app, |v, cx| v.do_cherry_pick(cx));
                        })),
                );
            out.push(modal_overlay("git-cherry-overlay", dialog).into_any_element());
        }
        // ===== 回退确认 =====
        if let Some(hash) = self.confirm_revert.clone() {
            let h_no = handle.clone();
            let h_yes = handle.clone();
            let dialog = card("git-revert-confirm").w(px(448.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(super::ui_style::text_c()).child("回退提交"))
                .child(
                    h_flex().gap_1().items_center().text_sm().text_color(super::ui_style::text_c())
                        .child("创建一个新的提交来撤销")
                        .child(div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.12)).font_family("monospace").text_xs().text_color(tone(PRIMARY)).child(short_hash(&hash)))
                        .child("的变更？"),
                )
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-revert-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_no.update(app, |v, cx| { v.confirm_revert = None; cx.notify(); });
                        }))
                        .child(primary_btn("git-revert-ok").label("回退").on_click(move |_, _, app| {
                            let _ = h_yes.update(app, |v, cx| v.do_revert(cx));
                        })),
                );
            out.push(modal_overlay("git-revert-overlay", dialog).into_any_element());
        }
        // ===== 文件右键写操作确认 =====
        if let Some((action, file)) = self.confirm_file_action.clone() {
            let h_no = handle.clone();
            let h_yes = handle.clone();
            let (title, body, ok_label, danger) = match action.as_str() {
                "discard" => (
                    "撤销文件更改",
                    format!("确定丢弃 {} 的未提交更改？此操作不可撤销。", file),
                    "撤销更改",
                    true,
                ),
                "reset" => (
                    "从版本控制移除",
                    format!("确定将 {} 从暂存区移除？(git reset HEAD -- {})", file, file),
                    "移除",
                    false,
                ),
                "add" => (
                    "添加到版本控制",
                    format!("确定将 {} 添加到暂存区？", file),
                    "添加",
                    false,
                ),
                _ => (
                    "添加到 .gitignore",
                    format!("确定将 {} 添加到 .gitignore？", file),
                    "添加",
                    false,
                ),
            };
            let act_cb = action.clone();
            let file_cb = file.clone();
            let cancel_btn = secondary_btn("git-file-confirm-cancel").label("取消").on_click(move |_, _, app| {
                let _ = h_no.update(app, |v, cx| {
                    v.confirm_file_action = None;
                    cx.notify();
                });
            });
            let ok_act = act_cb.clone();
            let ok_file = file_cb.clone();
            let ok_btn = if danger {
                danger_btn("git-file-confirm-ok").label(ok_label).on_click(move |_, _, app| {
                    let a = ok_act.clone();
                    let f = ok_file.clone();
                    let _ = h_yes.update(app, move |v, cx| {
                        v.confirm_file_action = None;
                        v.file_write_action(a.as_str(), f.clone(), cx);
                    });
                })
            } else {
                primary_btn("git-file-confirm-ok").label(ok_label).on_click(move |_, _, app| {
                    let a = ok_act.clone();
                    let f = ok_file.clone();
                    let _ = h_yes.update(app, move |v, cx| {
                        v.confirm_file_action = None;
                        v.file_write_action(a.as_str(), f.clone(), cx);
                    });
                })
            };
            let dialog = card("git-file-confirm-modal").w(px(448.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(text_c).child(title))
                .child(div().text_sm().text_color(text_c).child(body))
                .child(h_flex().justify_end().gap_2().child(cancel_btn).child(ok_btn));
            out.push(modal_overlay("git-file-confirm-overlay", dialog).into_any_element());
        }
        // ===== 分支签出确认 =====
        if let Some((name, is_remote)) = self.confirm_checkout.clone() {
            let h_no = handle.clone();
            let h_yes = handle.clone();
            let title = if is_remote { "检出远程分支" } else { "签出分支" };
            let body = if is_remote {
                format!("确定将远程分支 {} 检出为本地分支？", name)
            } else {
                format!("确定切换到分支 {}？未提交的本地更改可能阻止或带入切换。", name)
            };
            let ok_label = if is_remote { "检出" } else { "签出" };
            let n_cb = name.clone();
            let dialog = card("git-checkout-confirm-modal").w(px(448.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(text_c).child(title))
                .child(div().text_sm().text_color(text_c).child(body))
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-checkout-confirm-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_no.update(app, |v, cx| {
                                v.confirm_checkout = None;
                                cx.notify();
                            });
                        }))
                        .child(primary_btn("git-checkout-confirm-ok").label(ok_label).on_click(move |_, _, app| {
                            let n = n_cb.clone();
                            let _ = h_yes.update(app, move |v, cx| {
                                v.confirm_checkout = None;
                                if is_remote {
                                    v.checkout_remote_branch(n.clone(), cx);
                                } else {
                                    v.checkout_branch(n.clone(), cx);
                                }
                            });
                        })),
                );
            out.push(modal_overlay("git-checkout-confirm-overlay", dialog).into_any_element());
        }
        out
    }

    fn render_ops_modals(&self, handle: &gpui_kit::Entity<GitView>, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let text_c = super::ui_style::text_c();
        let muted_c = super::ui_style::muted_c();
        let border = super::ui_style::border_c();
        // ===== Stash 保存 =====
        if self.show_stash_save {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let h_check = handle.clone();
            let can = !self.stash_message_input.read(cx).value().trim().is_empty();
            let dialog = card("git-stash-save-modal").w(px(512.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_lg().text_color(text_c).child("保存暂存"))
                        .child(Button::new("git-stash-save-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_stash_save = false; cx.notify(); }); })),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(muted_c).child("描述"))
                        .child(Input::new(&self.stash_message_input).w_full()),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(Checkbox::new("git-stash-include-untracked").checked(self.stash_include_untracked).xsmall()
                            .on_click(move |_, _, app| { let _ = h_check.update(app, |v, cx| { v.stash_include_untracked = !v.stash_include_untracked; cx.notify(); }); }))
                        .child(div().text_xs().text_color(text_c).child("包含未跟踪文件")),
                )
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-stash-save-cancel").label("取消")
                            .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| { v.show_stash_save = false; cx.notify(); }); }))
                        .child(primary_btn("git-stash-save-ok").label("保存").disabled(!can)
                            .on_click(move |_, _, app| { let _ = h_ok.update(app, |v, cx| v.do_stash_save(cx)); })),
                );
            out.push(modal_overlay("git-stash-save-overlay", dialog).into_any_element());
        }
        // ===== Stash 列表 =====
        if self.show_stash_dialog {
            let h_close = handle.clone();
            let h_new = handle.clone();
            let mut dialog = card("git-stash-list-modal").w(px(560.)).max_h(px(580.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child("暂存列表"))
                        .child(Button::new("git-stash-list-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_stash_dialog = false; cx.notify(); }); })),
                )
                .child(
                    h_flex().gap_2().px(px(14.)).py(px(8.)).border_b_1().border_color(border)
                        .child(primary_btn("git-stash-list-new").small().label("+ 保存暂存...")
                            .on_click(move |_, _, app| { let _ = h_new.update(app, |v, cx| v.open_stash_save(false, cx)); })),
                );
            let mut list = v_flex().id("git-stash-rows").max_h(px(200.)).overflow_y_scrollbar().p(px(6.)).gap_1();
            if self.stashes.is_empty() {
                list = list.child(div().p_4().text_xs().text_color(muted_c).child("没有暂存记录"));
            }
            for (i, s) in self.stashes.iter().enumerate() {
                let h_row = handle.clone();
                let h_apply = handle.clone();
                let h_pop = handle.clone();
                let h_drop = handle.clone();
                let reference = s.reference.clone();
                let r1 = s.reference.clone();
                let r2 = s.reference.clone();
                let r3 = s.reference.clone();
                let sel = self.selected_stash.as_deref() == Some(s.reference.as_str());
                list = list.child(
                    h_flex()
                        .id(ElementId::Name(format!("git-stash-row-{}", i).into()))
                        .gap_2().items_center().px(px(8.)).py(px(6.)).rounded(px(6.))
                        .when(sel, |q| q.bg(tinted(tone_hex(PRIMARY), 0.10)))
                        .hover(|s| s.bg(super::ui_style::page_bg()))
                        .on_click(move |_, _, app| {
                            let r = reference.clone();
                            let _ = h_row.update(app, move |v, cx| v.select_stash(r.clone(), cx));
                        })
                        .child(div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.12)).font_family("monospace").text_xs().text_color(tone(PRIMARY)).child(s.reference.clone()))
                        .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(text_c).child(s.message.clone()))
                        .child(Button::new(ElementId::Name(format!("git-stash-apply-{}", i).into())).ghost().xsmall().label("应用")
                            .on_click(move |_, _, app| {
                                let r = r1.clone();
                                let _ = h_apply.update(app, move |v, cx| { v.selected_stash = Some(r.clone()); v.stash_action("apply", cx); });
                            }))
                        .child(Button::new(ElementId::Name(format!("git-stash-pop-{}", i).into())).ghost().xsmall().label("弹出")
                            .on_click(move |_, _, app| {
                                let r = r2.clone();
                                let _ = h_pop.update(app, move |v, cx| {
                                    v.selected_stash = Some(r.clone());
                                    v.confirm_stash_action = Some(("pop".to_string(), r.clone()));
                                    cx.notify();
                                });
                            }))
                        .child(Button::new(ElementId::Name(format!("git-stash-drop-{}", i).into())).ghost().xsmall().label("删除")
                            .on_click(move |_, _, app| {
                                let r = r3.clone();
                                let _ = h_drop.update(app, move |v, cx| {
                                    v.selected_stash = Some(r.clone());
                                    v.confirm_stash_action = Some(("drop".to_string(), r.clone()));
                                    cx.notify();
                                });
                            })),
                );
            }
            dialog = dialog.child(list);
            if !self.stash_preview.is_empty() {
                let mut pre = v_flex().id("git-stash-preview").max_h(px(220.)).overflow_y_scrollbar().p(px(10.)).gap_0()
                    .border_t_1().border_color(border).bg(super::ui_style::surface_alt_c());
                for line in self.stash_preview.lines() {
                    pre = pre.child(div().font_family("monospace").text_xs().text_color(super::ui_style::code_fg_c()).child(line.to_string()));
                }
                dialog = dialog.child(pre);
            }
            out.push(modal_overlay("git-stash-list-overlay", dialog).into_any_element());
        }
        // ===== 标签管理 =====
        if self.show_tags_dialog {
            let h_close = handle.clone();
            let h_new = handle.clone();
            let mut dialog = card("git-tags-modal").w(px(448.)).max_h(px(560.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child("标签管理"))
                        .child(Button::new("git-tags-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_tags_dialog = false; cx.notify(); }); })),
                )
                .child(
                    h_flex().gap_2().px(px(14.)).py(px(8.)).border_b_1().border_color(border)
                        .child(primary_btn("git-tag-new").small().label("+ 新建标签")
                            .on_click(move |_, _, app| { let _ = h_new.update(app, |v, cx| { v.show_tags_dialog = false; v.open_create_tag(None, cx); }); })),
                );
            let mut list = v_flex().id("git-tags-list").flex_1().min_h(px(0.)).overflow_y_scrollbar().p(px(8.)).gap_1();
            if self.tags.is_empty() {
                list = list.child(div().p_4().text_xs().text_color(muted_c).child("没有标签"));
            }
            for (i, t) in self.tags.iter().enumerate() {
                let h_del = handle.clone();
                let tname = t.name.clone();
                list = list.child(
                    h_flex()
                        .id(ElementId::Name(format!("git-tag-row-{}", i).into()))
                        .gap_2().items_center().px(px(8.)).py(px(6.)).rounded(px(6.))
                        .hover(|s| s.bg(super::ui_style::page_bg()))
                        .child(div().text_xs().text_color(muted_c).child("🏷"))
                        .child(div().flex_1().font_family("monospace").text_sm().text_color(text_c).child(t.name.clone()))
                        .child(Button::new(ElementId::Name(format!("git-tag-del-{}", i).into())).ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let n = tname.clone();
                                let _ = h_del.update(app, move |v, cx| { v.confirm_delete_tag = Some(n.clone()); cx.notify(); });
                            })),
                );
            }
            dialog = dialog.child(list);
            out.push(modal_overlay("git-tags-overlay", dialog).into_any_element());
        }
        if self.show_create_tag {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let can = !self.tag_name_input.read(cx).value().trim().is_empty();
            let dialog = card("git-create-tag-modal").w(px(512.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_lg().text_color(text_c).child("创建标签"))
                        .child(Button::new("git-create-tag-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_create_tag = false; cx.notify(); }); })),
                )
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("Tag 名称")).child(Input::new(&self.tag_name_input).w_full()))
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("指向提交")).child(Input::new(&self.tag_commit_input).w_full()))
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("消息 (可选)")).child(Input::new(&self.tag_message_input).w_full()))
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-create-tag-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_cancel.update(app, |v, cx| { v.show_create_tag = false; cx.notify(); });
                        }))
                        .child(primary_btn("git-create-tag-ok").label("创建").disabled(!can).on_click(move |_, _, app| {
                            let _ = h_ok.update(app, |v, cx| v.do_create_tag(cx));
                        })),
                );
            out.push(modal_overlay("git-create-tag-overlay", dialog).into_any_element());
        }
        if let Some(name) = self.confirm_delete_tag.clone() {
            let h_no = handle.clone();
            let h_yes = handle.clone();
            let dialog = card("git-delete-tag-modal").w(px(420.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(text_c).child("确认删除标签"))
                .child(div().text_sm().text_color(text_c).child(format!("确定删除标签 {} ?", name)))
                .child(
                    h_flex().justify_end().gap_2()
                        .child(danger_btn("git-delete-tag-yes").label("删除").on_click(move |_, _, app| {
                            let n = name.clone();
                            let _ = h_yes.update(app, move |v, cx| v.perform_delete_tag(n.clone(), cx));
                        }))
                        .child(secondary_btn("git-delete-tag-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_no.update(app, |v, cx| { v.confirm_delete_tag = None; cx.notify(); });
                        })),
                );
            out.push(modal_overlay("git-delete-tag-overlay", dialog).into_any_element());
        }
        // ===== 推送 =====
        if self.show_push_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let h_force = handle.clone();
            let h_up = handle.clone();
            let mut dialog = card("git-push-modal").w(px(448.)).max_h(px(560.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child("推送到远程"))
                        .child(Button::new("git-push-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_push_dialog = false; cx.notify(); }); })),
                );
            let mut body = v_flex().px(px(14.)).pt(px(10.)).pb(px(8.)).gap_2()
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("远程仓库")).child(self.d_push_remote.element("git-push-remote", 420.)))
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("目标分支")).child(Input::new(&self.push_branch_input).w_full()))
                .child(
                    h_flex().gap_2().items_center()
                        .child(Checkbox::new("git-push-force").checked(self.push_force).xsmall()
                            .on_click(move |_, _, app| { let _ = h_force.update(app, |v, cx| { v.push_force = !v.push_force; cx.notify(); }); }))
                        .child(div().text_xs().text_color(text_c).child("强制推送 (--force)")),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(Checkbox::new("git-push-upstream").checked(self.push_set_upstream).xsmall()
                            .on_click(move |_, _, app| { let _ = h_up.update(app, |v, cx| { v.push_set_upstream = !v.push_set_upstream; cx.notify(); }); }))
                        .child(div().text_xs().text_color(text_c).child("设置上游分支 (--set-upstream)")),
                );
            body = body.child(
                h_flex().justify_end().gap_2().pt(px(8.))
                    .child(secondary_btn("git-push-cancel").label("取消").on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| { v.show_push_dialog = false; cx.notify(); });
                    }))
                    .child(primary_btn("git-push-ok").label(if self.push_force { "强制推送" } else { "推送" }).disabled(self.pushing).on_click(move |_, _, app| {
                        let _ = h_ok.update(app, |v, cx| v.do_push_dialog(cx));
                    })),
            );
            dialog = dialog.child(body);
            if !self.push_unpushed.is_empty() {
                let mut list = v_flex().id("git-push-unpushed").max_h(px(180.)).overflow_y_scrollbar().border_t_1().border_color(border);
                list = list.child(
                    div().px(px(14.)).py(px(6.)).bg(tinted(0x8b99ad, 0.08)).text_xs().text_color(muted_c)
                        .child(format!("待推送提交 ({})", self.push_unpushed.len())),
                );
                for c in &self.push_unpushed {
                    list = list.child(
                        h_flex().px(px(14.)).py(px(4.)).gap_2().items_center()
                            .child(div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.12)).font_family("monospace").text_xs().text_color(tone(PRIMARY)).child(short_hash(&c.hash)))
                            .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(muted_c).child(c.message.clone())),
                    );
                }
                dialog = dialog.child(list);
            }
            out.push(modal_overlay("git-push-overlay", dialog).into_any_element());
        }
        // ===== 拉取 =====
        if self.show_pull_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let h_stash = handle.clone();
            let dialog = card("git-pull-modal").w(px(400.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child("从远程拉取"))
                        .child(Button::new("git-pull-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_pull_dialog = false; cx.notify(); }); })),
                )
                .child(
                    v_flex().px(px(14.)).pt(px(10.)).pb(px(8.)).gap_2()
                        .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("远程仓库")).child(self.d_pull_remote.element("git-pull-remote", 372.)))
                        .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("来源分支")).child(Input::new(&self.pull_branch_input).w_full()))
                        .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("拉取方式")).child(self.d_pull_mode.element("git-pull-mode", 372.)))
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Checkbox::new("git-pull-autostash").checked(self.pull_auto_stash).xsmall()
                                    .on_click(move |_, _, app| { let _ = h_stash.update(app, |v, cx| { v.pull_auto_stash = !v.pull_auto_stash; cx.notify(); }); }))
                                .child(div().text_xs().text_color(text_c).child("自动暂存未提交的变更")),
                        )
                        .child(
                            h_flex().justify_end().gap_2().pt(px(6.))
                                .child(secondary_btn("git-pull-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| { v.show_pull_dialog = false; cx.notify(); });
                                }))
                                .child(primary_btn("git-pull-ok").label(if self.pulling { "拉取…" } else { "拉取" }).disabled(self.pulling).on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.do_pull_dialog(cx));
                                })),
                        ),
                );
            out.push(modal_overlay("git-pull-overlay", dialog).into_any_element());
        }
        // ===== 变基 =====
        if self.show_rebase_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let h_abort = handle.clone();
            let h_cont = handle.clone();
            if self.rebase_in_progress {
                let dialog = card("git-rebase-modal").w(px(448.)).flex().flex_col().gap_3()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(div().text_lg().text_color(text_c).child("变基"))
                            .child(Button::new("git-rebase-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_rebase_dialog = false; cx.notify(); }); })),
                    )
                    .child(div().text_sm().text_color(text_c).child("Rebase 进行中，存在冲突。请解决冲突后选择："))
                    .child(
                        h_flex().justify_center().gap_2()
                            .child(secondary_btn("git-rebase-abort").label("中止变基").on_click(move |_, _, app| {
                                let _ = h_abort.update(app, |v, cx| v.do_rebase_abort(cx));
                            }))
                            .child(primary_btn("git-rebase-continue").label("继续").on_click(move |_, _, app| {
                                let _ = h_cont.update(app, |v, cx| v.do_rebase_continue(cx));
                            })),
                    );
                out.push(modal_overlay("git-rebase-overlay", dialog).into_any_element());
            } else {
                let can = !self.rebase_target.is_empty();
                let dialog = card("git-rebase-modal").w(px(448.)).flex().flex_col().gap_3()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(div().text_lg().text_color(text_c).child("变基"))
                            .child(Button::new("git-rebase-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_rebase_dialog = false; cx.notify(); }); })),
                    )
                    .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("变基到")).child(self.d_rebase_target.element("git-rebase-target", 420.)))
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(secondary_btn("git-rebase-cancel").label("取消").on_click(move |_, _, app| {
                                let _ = h_cancel.update(app, |v, cx| { v.show_rebase_dialog = false; cx.notify(); });
                            }))
                            .child(primary_btn("git-rebase-ok").label("开始变基").disabled(!can || self.rebasing).on_click(move |_, _, app| {
                                let _ = h_ok.update(app, |v, cx| v.do_rebase(cx));
                            })),
                    );
                out.push(modal_overlay("git-rebase-overlay", dialog).into_any_element());
            }
        }
        // ===== 修改上次提交 =====
        if self.show_amend_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let h_noedit = handle.clone();
            let dialog = card("git-amend-modal").w(px(400.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_lg().text_color(text_c).child("修改最后一次提交"))
                        .child(Button::new("git-amend-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_amend_dialog = false; cx.notify(); }); })),
                )
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("新的提交信息")).child(Textarea::new(&self.amend_message_input).h(px(96.)).w_full()))
                .child(
                    h_flex().gap_2().items_center()
                        .child(Checkbox::new("git-amend-noedit").checked(self.amend_no_edit).xsmall()
                            .on_click(move |_, _, app| { let _ = h_noedit.update(app, |v, cx| { v.amend_no_edit = !v.amend_no_edit; cx.notify(); }); }))
                        .child(div().text_xs().text_color(text_c).child("不修改提交信息 (仅添加变更)")),
                )
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-amend-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_cancel.update(app, |v, cx| { v.show_amend_dialog = false; cx.notify(); });
                        }))
                        .child(primary_btn("git-amend-ok").label("修改").disabled(self.amending).on_click(move |_, _, app| {
                            let _ = h_ok.update(app, |v, cx| v.do_amend(cx));
                        })),
                );
            out.push(modal_overlay("git-amend-overlay", dialog).into_any_element());
        }
        // ===== 重置到提交 =====
        if self.show_reset_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let can = !self.reset_target_input.read(cx).value().trim().is_empty() && !self.resetting;
            let mut dialog = card("git-reset-modal")
                .w(px(400.))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_lg().text_color(text_c).child("重置到提交"))
                        .child(Button::new("git-reset-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| {
                                    v.show_reset_dialog = false;
                                    cx.notify();
                                });
                            })),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(muted_c).child("提交 Hash / 引用"))
                        .child(Input::new(&self.reset_target_input).w_full()),
                )
                .child(
                    v_flex().gap_1()
                        .child(div().text_xs().text_color(muted_c).child("重置模式"))
                        .child(self.d_reset_mode.element("git-reset-mode", 352.)),
                );
            if self.reset_mode == "hard" {
                dialog = dialog.child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(tinted(tone_hex(RED), 0.35))
                        .bg(tinted(tone_hex(RED), 0.10))
                        .text_xs()
                        .text_color(tone(RED))
                        .child("⚠ Hard Reset 将丢弃所有未提交的变更，此操作不可撤销！"),
                );
            }
            dialog = dialog.child(
                h_flex().justify_end().gap_2()
                    .child(secondary_btn("git-reset-cancel").label("取消").on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| {
                            v.show_reset_dialog = false;
                            cx.notify();
                        });
                    }))
                    .child(primary_btn("git-reset-ok").label(if self.resetting { "重置…" } else { "Reset" }).disabled(!can)
                        .on_click(move |_, _, app| {
                            let _ = h_ok.update(app, |v, cx| v.do_reset_to_commit(cx));
                        })),
            );
            out.push(modal_overlay("git-reset-overlay", dialog).into_any_element());
        }
        // ===== 子模块 =====
        if self.show_submodules_dialog {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_init = handle.clone();
            let h_update = handle.clone();
            let h_refresh = handle.clone();
            let mut dialog = card("git-submodules-modal").w(px(512.)).max_h(px(560.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child("子模块管理"))
                        .child(Button::new("git-submodules-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_submodules_dialog = false; cx.notify(); }); })),
                )
                .child(
                    h_flex().gap_2().px(px(14.)).py(px(8.)).border_b_1().border_color(border)
                        .child(primary_btn("git-sm-init-all").small().label("全部初始化").disabled(self.sm_loading)
                            .on_click(move |_, _, app| { let _ = h_init.update(app, |v, cx| v.submodule_action("init_all", cx)); }))
                        .child(secondary_btn("git-sm-update-all").small().label("全部更新").disabled(self.sm_loading)
                            .on_click(move |_, _, app| { let _ = h_update.update(app, |v, cx| v.submodule_action("update_all", cx)); }))
                        .child(secondary_btn("git-sm-refresh").small().label("刷新").disabled(self.sm_loading)
                            .on_click(move |_, _, app| { let _ = h_refresh.update(app, |v, cx| v.submodule_action("refresh", cx)); })),
                );
            let mut list = v_flex().id("git-sm-list").max_h(px(280.)).overflow_y_scrollbar().p(px(6.)).gap_1();
            if self.submodules.is_empty() && !self.sm_loading {
                list = list.child(div().p_4().text_xs().text_color(muted_c).child(".gitmodules 中没有子模块定义"));
            }
            if self.sm_loading {
                list = list.child(div().p_4().text_xs().text_color(muted_c).child("加载中..."));
            }
            for (i, sm) in self.submodules.iter().enumerate() {
                list = list.child(
                    h_flex().id(ElementId::Name(format!("git-sm-row-{}", i).into())).gap_2().items_center().px(px(8.)).py(px(6.)).rounded(px(6.))
                        .child(div().text_xs().text_color(muted_c).child("▦"))
                        .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(text_c).child(sm.path.clone()))
                        .child(div().font_family("monospace").text_xs().text_color(muted_c).child(short_hash(&sm.hash))),
                );
            }
            dialog = dialog.child(list);
            let h_cancel2 = handle.clone();
            dialog = dialog.child(
                h_flex().justify_end().p(px(10.)).border_t_1().border_color(border)
                    .child(secondary_btn("git-submodules-done").label("关闭").on_click(move |_, _, app| {
                        let _ = h_cancel2.update(app, |v, cx| { v.show_submodules_dialog = false; cx.notify(); });
                    })),
            );
            let _ = h_cancel;
            out.push(modal_overlay("git-submodules-overlay", dialog).into_any_element());
        }
        // ===== 批量拣选 =====
        if self.show_cherry_multi {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let h_no = handle.clone();
            let selected: Vec<String> = self.selected_log_commits.iter().cloned().collect();
            let mut list = v_flex().id("git-cherry-multi-list").flex_1().min_h(px(0.)).overflow_y_scrollbar().p(px(6.)).gap_1();
            for h in &selected {
                let msg = self.commits.iter().find(|c| &c.hash == h).map(|c| c.message.clone()).unwrap_or_default();
                list = list.child(
                    h_flex().gap_2().items_center().px(px(8.)).py(px(4.))
                        .child(div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.12)).font_family("monospace").text_xs().text_color(tone(PRIMARY)).child(short_hash(h)))
                        .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(muted_c).child(msg)),
                );
            }
            let dialog = card("git-cherry-multi-modal").w(px(512.)).max_h(px(560.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child(format!("批量拣选提交 ({})", selected.len())))
                        .child(Button::new("git-cherry-multi-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_cherry_multi = false; cx.notify(); }); })),
                )
                .child(list)
                .child(
                    h_flex().gap_2().items_center().px(px(14.)).py(px(6.))
                        .child(Checkbox::new("git-cherry-multi-nocommit").checked(self.cherry_multi_no_commit).xsmall()
                            .on_click(move |_, _, app| { let _ = h_no.update(app, |v, cx| { v.cherry_multi_no_commit = !v.cherry_multi_no_commit; cx.notify(); }); }))
                        .child(div().text_xs().text_color(text_c).child("不自动提交 (--no-commit)")),
                )
                .child(
                    h_flex().justify_end().gap_2().p(px(10.)).border_t_1().border_color(border)
                        .child(secondary_btn("git-cherry-multi-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_cancel.update(app, |v, cx| { v.show_cherry_multi = false; cx.notify(); });
                        }))
                        .child(primary_btn("git-cherry-multi-ok").label("全部拣选").disabled(selected.is_empty()).on_click(move |_, _, app| {
                            let _ = h_ok.update(app, |v, cx| v.do_cherry_pick_multi(cx));
                        })),
                );
            out.push(modal_overlay("git-cherry-multi-overlay", dialog).into_any_element());
        }
        // ===== 比较提交 =====
        if self.show_compare_commits {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let can = !self.compare_commits_from_input.read(cx).value().trim().is_empty()
                && !self.compare_commits_to_input.read(cx).value().trim().is_empty();
            let mut dialog = card("git-compare-commits-modal").w(px(576.)).max_h(px(640.)).flex().flex_col().gap_2()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_base().text_color(text_c).child("比较两个提交"))
                        .child(Button::new("git-compare-commits-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_compare_commits = false; cx.notify(); }); })),
                )
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("源提交")).child(Input::new(&self.compare_commits_from_input).w_full()))
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("目标提交")).child(Input::new(&self.compare_commits_to_input).w_full()))
                .child(
                    h_flex().gap_2()
                        .child(secondary_btn("git-compare-commits-run").label("比较").disabled(!can)
                            .on_click(move |_, _, app| { let _ = h_ok.update(app, |v, cx| v.do_compare_commits(cx)); })),
                );
            if let Some(diff) = &self.compare_commits_diff {
                let files = parse_unified_diff(diff);
                let mut wrap = v_flex()
                    .id("git-compare-commits-diff")
                    .max_h(px(300.))
                    .overflow_y_scrollbar()
                    .p(px(6.))
                    .gap_1()
                    .border_t_1()
                    .border_color(border)
                    .bg(super::ui_style::page_bg());
                if files.is_empty() {
                    wrap = wrap.child(
                        div()
                            .p_2()
                            .text_xs()
                            .text_color(muted_c)
                            .child(if diff.trim().is_empty() || diff == "(无差异)" {
                                "(无差异)"
                            } else {
                                "(该差异为二进制或无可解析差异)"
                            }),
                    );
                } else {
                    for e in self.render_diff_sections(&files, "cc", handle) {
                        wrap = wrap.child(e);
                    }
                }
                dialog = dialog.child(wrap);
            }
            dialog = dialog.child(
                h_flex().justify_end().gap_2()
                    .child(secondary_btn("git-compare-commits-done").label("关闭").on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| { v.show_compare_commits = false; cx.notify(); });
                    })),
            );
            out.push(modal_overlay("git-compare-commits-overlay", dialog).into_any_element());
        }
        // ===== 获取指定版本文件 =====
        if self.show_get_file_revision {
            let h_close = handle.clone();
            let h_cancel = handle.clone();
            let h_ok = handle.clone();
            let can = !self.get_file_commit_input.read(cx).value().trim().is_empty()
                && !self.get_file_path_input.read(cx).value().trim().is_empty();
            let dialog = card("git-get-file-modal").w(px(512.)).flex().flex_col().gap_3()
                .child(
                    h_flex().justify_between().items_center()
                        .child(div().text_base().text_color(text_c).child("获取指定版本的文件"))
                        .child(Button::new("git-get-file-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_get_file_revision = false; cx.notify(); }); })),
                )
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("Commit")).child(Input::new(&self.get_file_commit_input).w_full()))
                .child(v_flex().gap_1().child(div().text_xs().text_color(muted_c).child("File Path")).child(Input::new(&self.get_file_path_input).w_full()))
                .child(
                    h_flex().justify_end().gap_2()
                        .child(secondary_btn("git-get-file-cancel").label("取消").on_click(move |_, _, app| {
                            let _ = h_cancel.update(app, |v, cx| { v.show_get_file_revision = false; cx.notify(); });
                        }))
                        .child(primary_btn("git-get-file-ok").label("预览文件").disabled(!can).on_click(move |_, _, app| {
                            let _ = h_ok.update(app, |v, cx| v.do_get_file_at_revision(cx));
                        })),
                );
            out.push(modal_overlay("git-get-file-overlay", dialog).into_any_element());
        }
        // ===== 文件预览 =====
        if let Some((name, content)) = self.show_file_preview.clone() {
            let h_close = handle.clone();
            let mut body = v_flex().id("git-file-preview-content").flex_1().min_h(px(0.)).overflow_y_scrollbar().p(px(12.)).gap_0()
                .bg(super::ui_style::surface_alt_c());
            for line in content.lines().take(1000) {
                body = body.child(div().font_family("monospace").text_xs().text_color(super::ui_style::code_fg_c()).child(line.to_string()));
            }
            let dialog = card("git-file-preview-modal").w(px(768.)).max_h(px(640.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child(format!("文件预览: {}", name)))
                        .child(Button::new("git-file-preview-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.show_file_preview = None; cx.notify(); }); })),
                )
                .child(body);
            out.push(modal_overlay("git-file-preview-overlay", dialog).into_any_element());
        }
        // ===== 文件历史 =====
        if let Some((file, rows)) = self.file_history.clone() {
            let h_close = handle.clone();
            let mut list = v_flex().id("git-file-history-list").flex_1().min_h(px(0.)).overflow_y_scrollbar().p(px(8.)).gap_1();
            if rows.is_empty() {
                list = list.child(div().p_4().text_xs().text_color(muted_c).child("没有历史记录"));
            }
            for (i, r) in rows.iter().enumerate() {
                list = list.child(
                    h_flex().id(ElementId::Name(format!("git-file-history-row-{}", i).into())).gap_2().items_center().px(px(8.)).py(px(6.)).rounded(px(6.))
                        .child(div().px(px(4.)).rounded(px(2.)).bg(tinted(tone_hex(PRIMARY), 0.12)).font_family("monospace").text_xs().text_color(tone(PRIMARY)).child(short_hash(&r.hash)))
                        .child(div().text_xs().text_color(muted_c).child(format_relative_date(&r.date)))
                        .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(text_c).child(r.message.clone())),
                );
            }
            let dialog = card("git-file-history-modal").w(px(576.)).max_h(px(560.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child(format!("文件历史: {}", file)))
                        .child(Button::new("git-file-history-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.file_history = None; cx.notify(); }); })),
                )
                .child(list);
            out.push(modal_overlay("git-file-history-overlay", dialog).into_any_element());
        }
        // ===== 作者信息 =====
        if let Some((file, text)) = self.blame_dialog.clone() {
            let h_close = handle.clone();
            let mut body = v_flex().id("git-blame-content").flex_1().min_h(px(0.)).overflow_y_scrollbar().p(px(10.)).gap_0()
                .bg(super::ui_style::surface_alt_c());
            for line in text.lines().take(500) {
                body = body.child(div().font_family("monospace").text_xs().text_color(super::ui_style::code_fg_c()).child(line.to_string()));
            }
            let dialog = card("git-blame-modal").w(px(672.)).max_h(px(640.)).flex().flex_col().gap_0().p_0().overflow_hidden()
                .child(
                    h_flex().justify_between().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(border)
                        .child(div().text_base().text_color(text_c).child(format!("作者信息: {}", file)))
                        .child(Button::new("git-blame-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.blame_dialog = None; cx.notify(); }); })),
                )
                .child(body);
            out.push(modal_overlay("git-blame-overlay", dialog).into_any_element());
        }
        // ===== Stash 弹出/删除确认 =====
        if let Some((action, reference)) = self.confirm_stash_action.clone() {
            let h_no = handle.clone();
            let h_yes = handle.clone();
            let is_drop = action == "drop";
            let title = if is_drop { "删除暂存" } else { "弹出暂存" };
            let body = if is_drop {
                format!("确定删除暂存 {}？此操作不可撤销。", reference)
            } else {
                format!("确定弹出暂存 {}？将应用变更并从暂存栈移除。", reference)
            };
            let ok_label = if is_drop { "删除" } else { "弹出" };
            let act_cb = action.clone();
            let ref_cb = reference.clone();
            let cancel_btn = secondary_btn("git-stash-confirm-cancel").label("取消").on_click(move |_, _, app| {
                let _ = h_no.update(app, |v, cx| {
                    v.confirm_stash_action = None;
                    cx.notify();
                });
            });
            let ok_btn = if is_drop {
                danger_btn("git-stash-confirm-ok").label(ok_label).on_click(move |_, _, app| {
                    let a = act_cb.clone();
                    let r = ref_cb.clone();
                    let _ = h_yes.update(app, move |v, cx| {
                        v.confirm_stash_action = None;
                        v.selected_stash = Some(r.clone());
                        v.stash_action(a.as_str(), cx);
                    });
                })
            } else {
                primary_btn("git-stash-confirm-ok").label(ok_label).on_click(move |_, _, app| {
                    let a = act_cb.clone();
                    let r = ref_cb.clone();
                    let _ = h_yes.update(app, move |v, cx| {
                        v.confirm_stash_action = None;
                        v.selected_stash = Some(r.clone());
                        v.stash_action(a.as_str(), cx);
                    });
                })
            };
            let dialog = card("git-stash-confirm-modal").w(px(448.)).flex().flex_col().gap_3()
                .child(div().text_lg().text_color(text_c).child(title))
                .child(div().text_sm().text_color(text_c).child(body))
                .child(h_flex().justify_end().gap_2().child(cancel_btn).child(ok_btn));
            out.push(modal_overlay("git-stash-confirm-overlay", dialog).into_any_element());
        }
        out
    }

}

impl FilePickerHost for GitView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let p = path.to_string_lossy().to_string();
        let path_input = self.form_path.clone();
        queue_input(&mut self.pending_inputs, &path_input, &p);
        self.form_validation = None;
        let editing = !self.form_id.is_empty();
        let name = self.form_name.read(cx).value().to_string();
        if !editing && name.trim().is_empty() {
            let auto = extract_name_from_path(&p);
            let name_input = self.form_name.clone();
            queue_input(&mut self.pending_inputs, &name_input, &auto);
        }
        self.schedule_form_validation(p, cx);
        cx.notify();
    }
}

impl Render for GitView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = window.window_handle();
        if !self.pending_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_inputs);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if !self.pending_textareas.is_empty() {
            let items = std::mem::take(&mut self.pending_textareas);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if self.needs_dropdown_sync {
            self.sync_dropdowns(window, cx);
        }
        let handle = cx.entity().clone();
        let content: AnyElement = if self.active_repo.is_some() {
            self.render_manager(&handle, cx).into_any_element()
        } else {
            self.render_list(&handle, cx).into_any_element()
        };
        let mut root = div().relative().size_full().child(content);
        if let Some(modal) = render_file_picker(&self.picker, cx) {
            root = root.child(modal);
        }
        root
    }
}

#[cfg(test)]
mod git_view_tests {
    use super::*;

    #[test]
    fn status_groups_and_conflict_classification() {
        let v = json!({"files":[
            {"path":"a.rs","type":"modified","status":" M"},
            {"path":"b.rs","type":"added","status":"A "},
            {"path":"c.rs","type":"deleted","status":" D"},
            {"path":"new.tmp","type":"untracked","status":"??"},
            {"path":"conf.rs","type":"untracked","status":"UU","isStaged":false}
        ]});
        let st = parse_status(&v);
        assert_eq!(st.modified, vec!["a.rs"]);
        assert_eq!(st.added, vec!["b.rs"]);
        assert_eq!(st.deleted, vec!["c.rs"]);
        assert_eq!(st.untracked, vec!["new.tmp"]);
        assert_eq!(st.conflicted, vec!["conf.rs"]);
        assert_eq!(st.total(), 5);
    }

    #[test]
    fn branch_remote_split_and_filters() {
        let remotes = vec![RemoteInfo { name: "origin".into(), url: "u".into() }];
        let v = json!({"branches":[
            {"name":"main","isCurrent":true,"ahead":2,"behind":1},
            {"name":"feat/x","isCurrent":false},
            {"name":"origin/main","isCurrent":false}
        ]});
        let bs = parse_git_branches(&v, &remotes, "main");
        assert_eq!(bs.iter().filter(|b| !b.is_remote).count(), 2);
        assert!(bs.iter().any(|b| b.is_remote && b.name == "origin/main"));
        assert!(bs.iter().find(|b| b.name == "main").unwrap().is_current);
        assert_eq!(bs.iter().find(|b| b.name == "main").unwrap().ahead, 2);
        assert_eq!(parse_remote_branch("origin/main", &remotes), ("origin".into(), "main".into()));
        assert_eq!(extract_name_from_path("/tmp/demo.git/"), "demo");
    }

    #[test]
    fn commit_filter_search_date_authors_and_refs() {
        let commits = vec![
            CommitRow { hash: "abcdef1234".into(), author: "Alice".into(), author_email: "".into(),
                date: "2026-12-30T10:00:00+08:00".into(), message: "feat: git".into(),
                parent_hashes: "".into(), refs: vec!["HEAD -> main".into()], file_count: Some(2) },
            CommitRow { hash: "1234567890".into(), author: "Bob".into(), author_email: "".into(),
                date: "2026-12-28T10:00:00+08:00".into(), message: "fix: logs".into(),
                parent_hashes: "".into(), refs: vec![], file_count: None },
        ];
        let mut authors = HashSet::new();
        authors.insert("Alice".to_string());
        assert_eq!(filter_commits(&commits, "git", "", "", &HashSet::new()).len(), 1);
        assert_eq!(filter_commits(&commits, "", "2026-12-29", "", &HashSet::new()).len(), 1);
        assert_eq!(filter_commits(&commits, "", "", "2026-12-29", &HashSet::new()).len(), 1);
        assert_eq!(filter_commits(&commits, "", "", "", &authors).len(), 1);
        let refs = parse_refs(&commits[0].refs);
        assert_eq!(refs, vec!["main"]);
        assert_eq!(commits[0].short(), "abcdef1");
    }

    #[test]
    fn compare_numstat_and_status_diff_parse() {
        let r = parse_numstat("12\t3\tREADME.md\n4\t0\tsrc/main.rs\n");
        assert_eq!(r.changed_files, 2);
        assert_eq!(r.insertions, 16);
        assert_eq!(r.deletions, 3);
        let diff = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,1 +1,1 @@\n-old\n+new\n";
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].added, 1);
        assert_eq!(files[0].removed, 1);
    }

    #[test]
    fn split_diff_rows_pair_old_new_with_colors_and_placeholders() {
        let diff = "diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n@@ -1,4 +1,4 @@\n ctx\n-old\n+new\n-  indented\n+    indented\n+only-new\n ctx2\n";
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 1);
        let rows = split_rows(&files[0]);
        assert!(matches!(&rows[0], SplitRow::Hunk(h) if h.starts_with("@@")));
        match &rows[1] {
            SplitRow::Pair { left, right } => {
                assert_eq!(left.kind, SplitKind::Context);
                assert_eq!(right.kind, SplitKind::Context);
                assert_eq!(left.num, Some(1));
                assert_eq!(right.num, Some(1));
            }
            _ => panic!("expected context pair"),
        }
        match &rows[2] {
            SplitRow::Pair { left, right } => {
                assert_eq!(left.kind, SplitKind::Del);
                assert_eq!(right.kind, SplitKind::Add);
                assert_eq!(left.text, "old");
                assert_eq!(right.text, "new");
                assert_eq!(left.num, Some(2));
                assert_eq!(right.num, Some(2));
            }
            _ => panic!("expected del/add pair"),
        }
        match &rows[3] {
            SplitRow::Pair { left, right } => {
                assert_eq!(left.kind, SplitKind::Whitespace);
                assert_eq!(right.kind, SplitKind::Whitespace);
            }
            _ => panic!("expected whitespace pair"),
        }
        match &rows[4] {
            SplitRow::Pair { left, right } => {
                assert_eq!(left.kind, SplitKind::Placeholder);
                assert_eq!(left.num, None);
                assert_eq!(right.kind, SplitKind::Add);
                assert_eq!(right.text, "only-new");
            }
            _ => panic!("expected placeholder/add pair"),
        }
        match &rows[5] {
            SplitRow::Pair { left, right } => {
                assert_eq!(left.kind, SplitKind::Context);
                assert_eq!(left.text, "ctx2");
                assert_eq!(right.text, "ctx2");
            }
            _ => panic!("expected trailing context pair"),
        }
    }

    #[test]
    fn repo_path_validation_errors_are_localized() {
        assert_eq!(localize_repo_path_error("Path does not exist"), "路径不存在");
        assert_eq!(localize_repo_path_error("Path is not a directory"), "路径不是文件夹");
        assert_eq!(
            localize_repo_path_error("Not a git repository (git rev-parse failed)"),
            "不是 Git 仓库"
        );
        assert_eq!(localize_repo_path_error(""), "无效的 Git 仓库路径");
    }
}
