//! 项目列表 / 详情 / 表单：对齐原版 `src/views/projects/`
//! （ProjectList.vue / ProjectItem.vue / ProjectDetail.vue / ProjectForm.vue /
//! ProjectGitPanel.vue / ProjectTodoList.vue / ColorPicker.vue）。
//!
//! 所有新增/编辑/归档/删除/任务勾选/新增/删除与 Git 提交详情均为 core 直连真实落库。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::gpui::relative;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, AppContext, Context, ElementId, Hsla, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::project_state::{
    ARCHIVE_LABELS, ArchiveFilter, CATEGORY_FILTER_LABELS, CommitRow, DiffCell, DiffCellKind,
    DiffFileStatus, FileDiff, FORM_CATEGORY_LABELS, FORM_CATEGORY_VALUES, PRESET_COLORS,
    ProjectRow, ProjectStats, ProjectTodo, archive_from_index, category_filter_value,
    category_label, completed_priority_color_hex, filter_projects, format_detail_date,
    format_full_date, format_progress, format_short_date, form_category_index,
    normalize_hex_color, parse_branch_names, parse_git_commits, parse_hex_opt,
    parse_project_todos, parse_split_diff, priority_color_hex, priority_label, repo_basename,
    short_hash, split_project_todos, validate_project_form,
};
use super::ui_style::{
    active_theme, border_c, card, code_fg_c, code_muted_c, color, diff_add_c, diff_context_c,
    diff_del_c, is_light_mode, muted_c, page_bg, primary_c, primary_hex, secondary_btn,
    surface_alt_c, text_c, tinted,
};

const ICON_CALENDAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-calendar"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M4 7a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12z"/><path d="M16 3v4"/><path d="M8 3v4"/><path d="M4 11h16"/></svg>"#;
const ICON_PENCIL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-pencil"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4"/><path d="M13.5 6.5l4 4"/></svg>"#;
const ICON_CHEVRON_LEFT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-chevron-left"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M15 6l-6 6l6 6"/></svg>"#;
const ICON_CHEVRON_RIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-chevron-right"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M9 6l6 6l-6 6"/></svg>"#;
const ICON_GIT_COMMIT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-git-commit"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M12 12m-3 0a3 3 0 1 0 6 0a3 3 0 1 0 -6 0"/><path d="M12 3l0 6"/><path d="M12 15l0 6"/></svg>"#;
const ICON_GITHUB: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-brand-github"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M9 19c-4.3 1.4 -4.3 -2.5 -6 -3m12 5v-3.5c0 -1 .1 -1.4 -.5 -2c2.8 -.3 5.5 -1.4 5.5 -6a4.6 4.6 0 0 0 -1.3 -3.2a4.2 4.2 0 0 0 -.1 -3.2s-1.1 -.3 -3.5 1.3a12.3 12.3 0 0 0 -6.2 0c-2.4 -1.6 -3.5 -1.3 -3.5 -1.3a4.2 4.2 0 0 0 -.1 3.2a4.6 4.6 0 0 0 -1.3 3.2c0 4.6 2.7 5.7 5.5 6c-.6 .6 -.6 1.2 -.5 2v3.5"/></svg>"#;
const ICON_GIT_BRANCH: &[u8] = include_bytes!("../assets/icons/git-branch.svg");
const ICON_LINK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-link"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M9 15l6 -6"/><path d="M11 6l.463 -.536a5 5 0 0 1 7.071 7.072l-.534 .464"/><path d="M13 18l-.397 .534a5.068 5.068 0 0 1 -7.127 0a4.972 4.972 0 0 1 0 -7.071l.524 -.463"/></svg>"#;

/* ─────────────────────────── 本页主题对比度辅助（浅色/深色共用） ─────────────────────────── */

fn rel_luminance(hex: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((hex >> shift) & 0xff) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let la = rel_luminance(a);
    let lb = rel_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// 主色上的高对比前景：浅色主题（如 aurora #0ea5e9）白字对比不足时改用深色字。
fn on_primary_fg() -> Hsla {
    let bg = active_theme().primary;
    if contrast_ratio(bg, 0x0b1220) > contrast_ratio(bg, active_theme().primary_content) {
        color(0x0b1220)
    } else {
        color(active_theme().primary_content)
    }
}

fn primary_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).primary().text_color(on_primary_fg())
}

fn danger_btn(id: impl Into<ElementId>) -> Button {
    if is_light_mode() {
        Button::new(id).outline().danger().text_color(color(0xb91c1c))
    } else {
        Button::new(id).outline().danger()
    }
}

/// 轻量 ghost 按钮：基于 secondary 变体（悬停用主题柔和背景，避免 gpui ghost 在浅色下整块主题紫）。
fn ghost_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).secondary().bg(tinted(0x000000, 0.0))
}

/// 实心危险确认按钮：浅色主题默认 danger 样式为浅粉底红字（对比不足），改为红底白字高对比。
fn danger_solid_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).secondary().bg(color(0xdc2626)).text_color(color(0xffffff))
}

/// 语义色（完成绿/警告黄/错误红/信息蓝）随主题适配：浅色用高对比深色。
fn sem_hex(hex: u32) -> u32 {
    if !is_light_mode() {
        return hex;
    }
    match hex {
        0x10b981 => 0x047857,
        0xf59e0b => 0xb45309,
        0xf87171 => 0xb91c1c,
        0xdc2626 => 0xb91c1c,
        0x5fc8f5 => 0x0369a1,
        _ => hex,
    }
}

fn sem_c(hex: u32) -> Hsla {
    color(sem_hex(hex))
}

/// 统计数字前景色：原硬编码亮灰 0xdce3ec 在浅色下白底白字，改为主题正文色。
fn stat_fg_c(hex: u32) -> Hsla {
    if hex == 0xdce3ec { text_c() } else { sem_c(hex) }
}

fn accent_fg_c() -> Hsla {
    if is_light_mode() { color(0x0369a1) } else { color(0x5fc8f5) }
}

/// 浅色主题弱化文本改用更深的中性色，避免浅底对比不足。
fn muted_fg_c() -> Hsla {
    if is_light_mode() { color(0x475569) } else { muted_c() }
}

/// 卡片内部的浅色区块背景（浅色主题用 base-200；深色主题沿用半透明白）。
fn soft_bg_c() -> Hsla {
    if is_light_mode() { color(active_theme().base_200) } else { tinted(0xffffff, 0.04) }
}

/// 进度条轨道 / 空态图标背景。
fn track_bg_c() -> Hsla {
    if is_light_mode() { tinted(active_theme().base_300, 0.85) } else { tinted(0xffffff, 0.08) }
}

fn faint_icon_c() -> Hsla {
    if is_light_mode() { color(0x94a3b8) } else { color(0x8b99ad) }
}

fn primary_tint(alpha: f32) -> Hsla {
    tinted(primary_hex(), if is_light_mode() { alpha.min(0.16) } else { alpha })
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailTab { Active, Completed, Git }

#[derive(Clone, Debug)]
struct ManagedRepo { id: String, name: String, path: String }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DemoAction {
    Add,
    EditFirst,
    DeleteFirst,
    DetailFirst(DetailTab),
}

pub struct ProjectView {
    bridge: CoreBridge,
    rows: Vec<ProjectRow>,
    stats: std::collections::HashMap<String, ProjectStats>,
    search: String,
    archive_filter: ArchiveFilter,
    category_filter: Option<String>,
    status: String,
    loading: bool,
    search_input: gpui_kit::Entity<InputState>,
    d_archive: Dropdown,
    d_category: Dropdown,

    // 列表/详情共用的新增/编辑表单
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_desc: gpui_kit::Entity<TextareaState>,
    form_url1: gpui_kit::Entity<InputState>,
    form_url2: gpui_kit::Entity<InputState>,
    form_color: String,
    form_color_error: String,
    form_color_input: gpui_kit::Entity<InputState>,
    form_category: String,
    form_repo_path: String,
    form_repo_path2: String,
    form_branch: String,
    form_branch2: String,
    form_git_repo_id: String,
    form_git_repo_id2: String,
    form_error: String,
    form_saving: bool,
    form_from_detail: bool,
    managed_repos: Vec<ManagedRepo>,
    repo1_opt_labels: Vec<String>,
    repo1_opt_paths: Vec<String>,
    repo2_opt_labels: Vec<String>,
    repo2_opt_paths: Vec<String>,
    branches1: Vec<String>,
    branches2: Vec<String>,
    branches1_loading: bool,
    branches2_loading: bool,
    needs_dropdown_sync: bool,
    d_form_category: Dropdown,
    d_form_repo1: Dropdown,
    d_form_repo2: Dropdown,
    d_form_branch1: Dropdown,
    d_form_branch2: Dropdown,
    pending_inputs: std::cell::RefCell<Vec<(gpui_kit::Entity<InputState>, String)>>,
    pending_textareas: std::cell::RefCell<Vec<(gpui_kit::Entity<TextareaState>, String)>>,

    // 详情
    detail_id: Option<String>,
    pending_detail: Option<String>,
    pub pending_detail_tab: Option<DetailTab>,
    pub detail_tab: DetailTab,
    project_todos: Vec<ProjectTodo>,
    commits: Vec<CommitRow>,
    commits_loading: bool,
    expanded_commit: Option<String>,
    commit_detail: String,
    commit_files: Vec<FileDiff>,
    selected_diff_file: usize,
    new_task_input: gpui_kit::Entity<InputState>,
    commit_repo_filter: String,
    d_commit_repo: Dropdown,
    needs_commit_filter_sync: bool,
    confirm_delete: Option<String>,
    demo_action: Option<DemoAction>,
}

impl ProjectView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索项目名称..."));
        let new_task_input = cx.new(|cx| InputState::new(window, cx).placeholder("添加任务到此项目..."));
        let form_name = cx.new(|cx| InputState::new(window, cx).placeholder("项目名称"));
        let form_desc = cx.new(|cx| TextareaState::new(window, cx).placeholder("简要描述项目用途、技术栈等信息..."));
        let form_url1 = cx.new(|cx| InputState::new(window, cx).placeholder("Git 远程仓库地址 1（可选）"));
        let form_url2 = cx.new(|cx| InputState::new(window, cx).placeholder("Git 远程仓库地址 2（可选）"));
        let form_color_input = cx.new(|cx| InputState::new(window, cx).placeholder("#RRGGBB"));

        cx.subscribe(&search_input, |this, _input, ev, cx| {
            if let InputEvent::Change = ev {
                this.search = this.search_input.read(cx).value().to_string();
                cx.notify();
            }
        }).detach();
        cx.subscribe(&new_task_input, |this, _input, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.add_project_todo(cx);
            }
        }).detach();
        cx.subscribe(&form_color_input, |this, _input, ev, cx| {
            if let InputEvent::Change = ev {
                let raw = this.form_color_input.read(cx).value().to_string();
                this.apply_color_input(&raw);
                cx.notify();
            }
        }).detach();

        let d_archive = Dropdown::new(
            ARCHIVE_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(0),
            window,
            cx,
        );
        on_select_confirm(&d_archive.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let idx = ARCHIVE_LABELS.iter().position(|x| *x == label).unwrap_or(0);
                v.archive_filter = archive_from_index(idx);
                cx.notify();
            }
        });
        let d_category = Dropdown::new(
            CATEGORY_FILTER_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(0),
            window,
            cx,
        );
        on_select_confirm(&d_category.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let idx = CATEGORY_FILTER_LABELS.iter().position(|x| *x == label).unwrap_or(0);
                v.category_filter = category_filter_value(idx).map(|s| s.to_string());
                cx.notify();
            }
        });

        let dummy = |window: &mut Window, cx: &mut Context<Self>, ph: &str| {
            Dropdown::new(vec![ph.to_string()], Some(0), window, cx)
        };
        let d_form_category = dummy(window, cx, "未分类");
        let d_form_repo1 = dummy(window, cx, "— 从 Git 仓库管理中选择 —");
        let d_form_repo2 = dummy(window, cx, "— 从 Git 仓库管理中选择 —");
        let d_form_branch1 = dummy(window, cx, "默认分支 (HEAD)");
        let d_form_branch2 = dummy(window, cx, "默认分支 (HEAD)");
        let d_commit_repo = Dropdown::new(
            vec!["全部仓库".to_string(), "本地仓库 1".to_string(), "本地仓库 2".to_string()],
            Some(0),
            window,
            cx,
        );
        on_select_confirm(&d_commit_repo.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.commit_repo_filter = match label.as_str() {
                    "本地仓库 1" => "repo1".into(),
                    "本地仓库 2" => "repo2".into(),
                    _ => "all".into(),
                };
                cx.notify();
            }
        });

        Self {
            bridge,
            rows: Vec::new(),
            stats: std::collections::HashMap::new(),
            search: String::new(),
            archive_filter: ArchiveFilter::Active,
            category_filter: Some("all".into()),
            status: "正在加载项目数据…".into(),
            loading: true,
            search_input,
            d_archive,
            d_category,
            form_open: false,
            form_id: String::new(),
            form_name,
            form_desc,
            form_url1,
            form_url2,
            form_color: "#6366f1".into(),
            form_color_error: String::new(),
            form_color_input,
            form_category: String::new(),
            form_repo_path: String::new(),
            form_repo_path2: String::new(),
            form_branch: String::new(),
            form_branch2: String::new(),
            form_git_repo_id: String::new(),
            form_git_repo_id2: String::new(),
            form_error: String::new(),
            form_saving: false,
            form_from_detail: false,
            managed_repos: Vec::new(),
            repo1_opt_labels: Vec::new(),
            repo1_opt_paths: Vec::new(),
            repo2_opt_labels: Vec::new(),
            repo2_opt_paths: Vec::new(),
            branches1: Vec::new(),
            branches2: Vec::new(),
            branches1_loading: false,
            branches2_loading: false,
            needs_dropdown_sync: false,
            d_form_category,
            d_form_repo1,
            d_form_repo2,
            d_form_branch1,
            d_form_branch2,
            pending_inputs: std::cell::RefCell::new(Vec::new()),
            pending_textareas: std::cell::RefCell::new(Vec::new()),
            detail_id: None,
            pending_detail: None,
            pending_detail_tab: None,
            detail_tab: DetailTab::Active,
            project_todos: Vec::new(),
            commits: Vec::new(),
            commits_loading: false,
            expanded_commit: None,
            commit_detail: String::new(),
            commit_files: Vec::new(),
            selected_diff_file: 0,
            new_task_input,
            commit_repo_filter: "all".into(),
            d_commit_repo,
            needs_commit_filter_sync: false,
            confirm_delete: None,
            demo_action: None,
        }
    }

    fn queue_input(&self, input: &gpui_kit::Entity<InputState>, value: &str) {
        self.pending_inputs.borrow_mut().push((input.clone(), value.to_string()));
    }

    /// 任意色 ColorPicker 实时输入：合法 hex 规范化为 `#RRGGBB` 并即时预览；非法值显示校验错误。
    fn apply_color_input(&mut self, raw: &str) {
        let text = raw.trim();
        if let Some(norm) = normalize_hex_color(text) {
            self.form_color = norm;
            self.form_color_error.clear();
        } else {
            self.form_color = text.to_string();
            self.form_color_error = if text.is_empty() {
                "请输入颜色，例如 #12AB34".into()
            } else {
                "颜色格式须为 #RRGGBB（6 位十六进制）".into()
            };
        }
    }

    fn set_color_from_picker(&mut self, hex: &str, cx: &mut Context<Self>) {
        let hex = hex.trim().to_string();
        self.form_color = hex.clone();
        self.form_color_error.clear();
        self.queue_input(&self.form_color_input, &hex);
        cx.notify();
    }

    fn queue_textarea(&self, input: &gpui_kit::Entity<TextareaState>, value: &str) {
        self.pending_textareas.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn refresh_managed_repos(&mut self) {
        self.managed_repos = self
            .bridge
            .core()
            .get_all_git_repos()
            .ok()
            .and_then(|r| r.data)
            .unwrap_or_default()
            .into_iter()
            .map(|r| ManagedRepo { id: r.id, name: r.name, path: r.path })
            .collect();
    }

    /// 模块/侧栏导航进入项目页：回到项目列表（保留搜索、归档/分类筛选状态）并重新拉取数据。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.detail_id = None;
        self.pending_detail = None;
        self.expanded_commit = None;
        self.commit_detail.clear();
        self.commit_files.clear();
        self.selected_diff_file = 0;
        self.reload_data(cx);
    }

    /// 页内数据刷新：保留当前详情页状态（保存/归档/任务变更/返回列表后刷新使用）。
    fn reload_data(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let projects = core.get_all_projects(false).await?;
                let rows: Vec<ProjectRow> = projects
                    .as_array()
                    .map(|a| a.iter().map(ProjectRow::from_value).collect())
                    .unwrap_or_default();
                let mut stats = std::collections::HashMap::new();
                for p in &rows {
                    if let Ok(v) = core.get_project_stats(&p.id).await {
                        stats.insert(p.id.clone(), ProjectStats::from_value(&v));
                    }
                }
                Ok((rows, stats))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.loading = false;
                    match res {
                        Ok((rows, stats)) => {
                            this.rows = rows;
                            this.stats = stats;
                            this.status = format!("项目 {} 个 · 核心接口直连", this.rows.len());
                        }
                        Err(e) => this.status = format!("读取项目失败: {}", e),
                    }
                    if let Some(action) = this.demo_action.take() {
                        match action {
                            DemoAction::Add => this.open_add(cx),
                            DemoAction::EditFirst => {
                                if let Some(row) = this.rows.first().cloned() {
                                    this.open_edit(row, cx);
                                }
                            }
                            DemoAction::DeleteFirst => {
                                if let Some(row) = this.rows.first().cloned() {
                                    this.confirm_delete = Some(row.id);
                                    cx.notify();
                                }
                            }
                            DemoAction::DetailFirst(tab) => {
                                let env_id = std::env::var("SUPERTOOL_LITE_W3_PROJECT_ID")
                                    .or_else(|_| std::env::var("SUPERTOOL_LITE_P4_PROJECT_ID"))
                                    .unwrap_or_default();
                                let target = if env_id.trim().is_empty() {
                                    this.rows.first().map(|r| r.id.clone()).unwrap_or_default()
                                } else {
                                    env_id
                                };
                                if !target.is_empty() {
                                    this.pending_detail_tab = Some(tab);
                                    this.open_detail(target, cx);
                                }
                            }
                        }
                    }
                    if let Some(pid) = this.pending_detail.take() {
                        this.detail_id = Some(pid.clone());
                        this.detail_tab = this.pending_detail_tab.take().unwrap_or(DetailTab::Active);
                        this.load_detail_data(&pid, cx);
                    } else if let Some(pid) = this.detail_id.clone() {
                        this.load_detail_data(&pid, cx);
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        self.refresh_managed_repos();
        self.form_id.clear();
        self.form_color = "#6366f1".into();
        self.form_color_error.clear();
        self.queue_input(&self.form_color_input, "#6366f1");
        self.form_category.clear();
        self.form_repo_path.clear();
        self.form_repo_path2.clear();
        self.form_branch.clear();
        self.form_branch2.clear();
        self.form_git_repo_id.clear();
        self.form_git_repo_id2.clear();
        self.branches1.clear();
        self.branches2.clear();
        self.branches1_loading = false;
        self.branches2_loading = false;
        self.form_error.clear();
        self.form_saving = false;
        self.form_from_detail = false;
        self.confirm_delete = None;
        self.form_open = true;
        self.needs_dropdown_sync = true;
        self.queue_input(&self.form_name, "");
        self.queue_textarea(&self.form_desc, "");
        self.queue_input(&self.form_url1, "");
        self.queue_input(&self.form_url2, "");
        cx.notify();
    }

    pub fn open_edit(&mut self, row: ProjectRow, cx: &mut Context<Self>) {
        self.refresh_managed_repos();
        self.form_id = row.id.clone();
        let edit_color = if row.color.trim().is_empty() { "#6366f1".to_string() } else { row.color.clone() };
        self.form_color = edit_color.clone();
        self.form_color_error.clear();
        self.queue_input(&self.form_color_input, &edit_color);
        self.form_category = row.category.clone();
        self.form_repo_path = row.repo_path.clone();
        self.form_repo_path2 = row.repo_path2.clone();
        self.form_branch = row.branch.clone();
        self.form_branch2 = row.branch2.clone();
        self.form_git_repo_id = row.git_repo_id.clone();
        self.form_git_repo_id2 = row.git_repo_id2.clone();
        self.branches1.clear();
        self.branches2.clear();
        self.branches1_loading = false;
        self.branches2_loading = false;
        self.form_error.clear();
        self.form_saving = false;
        self.form_from_detail = false;
        self.confirm_delete = None;
        self.form_open = true;
        self.needs_dropdown_sync = true;
        self.queue_input(&self.form_name, &row.name);
        self.queue_textarea(&self.form_desc, &row.description);
        self.queue_input(&self.form_url1, &row.git_url1);
        self.queue_input(&self.form_url2, &row.git_url2);
        if !row.repo_path.trim().is_empty() {
            self.load_branches(1, row.repo_path.clone(), cx);
        }
        if !row.repo_path2.trim().is_empty() {
            self.load_branches(2, row.repo_path2.clone(), cx);
        }
        cx.notify();
    }

    fn open_edit_from_detail(&mut self, row: ProjectRow, cx: &mut Context<Self>) {
        self.open_edit(row, cx);
        self.form_from_detail = true;
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn load_branches(&mut self, which: u8, path: String, cx: &mut Context<Self>) {
        if which == 1 {
            self.branches1_loading = true;
        } else {
            self.branches2_loading = true;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_branches_for_path(&path).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let names = res.map(|v| parse_branch_names(&v)).unwrap_or_default();
                    if which == 1 {
                        this.branches1 = names;
                        this.branches1_loading = false;
                    } else {
                        this.branches2 = names;
                        this.branches2_loading = false;
                    }
                    this.needs_dropdown_sync = true;
                    cx.notify();
                });
            },
        );
    }

    fn clear_repo(&mut self, which: u8, cx: &mut Context<Self>) {
        if which == 1 {
            self.form_repo_path.clear();
            self.form_branch.clear();
            self.form_git_repo_id.clear();
            self.branches1.clear();
            self.branches1_loading = false;
        } else {
            self.form_repo_path2.clear();
            self.form_branch2.clear();
            self.form_git_repo_id2.clear();
            self.branches2.clear();
            self.branches2_loading = false;
        }
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn sync_form_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form_open {
            self.needs_dropdown_sync = false;
            return;
        }
        // 项目分类（标准下拉，未分类/前端/后端/基础设施/其他）
        let cat_opts: Vec<String> = FORM_CATEGORY_LABELS.iter().map(|s| s.to_string()).collect();
        let cat_sel = form_category_index(&self.form_category);
        self.d_form_category = Dropdown::new(cat_opts, Some(cat_sel), window, cx);
        on_select_confirm(&self.d_form_category.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let idx = FORM_CATEGORY_LABELS.iter().position(|x| *x == label).unwrap_or(0);
                v.form_category = FORM_CATEGORY_VALUES.get(idx).unwrap_or(&"").to_string();
                cx.notify();
            }
        });

        // 仓库 1 下拉
        let (l1, p1, s1) = repo_options(&self.managed_repos, &self.form_repo_path);
        self.repo1_opt_labels = l1.clone();
        self.repo1_opt_paths = p1;
        self.d_form_repo1 = Dropdown::new(l1, Some(s1), window, cx);
        on_select_confirm(&self.d_form_repo1.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let idx = v.repo1_opt_labels.iter().position(|l| *l == label).unwrap_or(0);
                let new_path = v.repo1_opt_paths.get(idx).cloned().unwrap_or_default();
                if v.form_repo_path != new_path {
                    v.form_repo_path = new_path.clone();
                    v.form_branch.clear();
                    v.branches1.clear();
                    v.branches1_loading = false;
                    v.form_git_repo_id = v
                        .managed_repos
                        .iter()
                        .find(|r| r.path == new_path)
                        .map(|r| r.id.clone())
                        .unwrap_or_default();
                    v.needs_dropdown_sync = true;
                    if !new_path.trim().is_empty() {
                        v.load_branches(1, new_path, cx);
                    }
                }
                cx.notify();
            }
        });

        // 仓库 2 下拉
        let (l2, p2, s2) = repo_options(&self.managed_repos, &self.form_repo_path2);
        self.repo2_opt_labels = l2.clone();
        self.repo2_opt_paths = p2;
        self.d_form_repo2 = Dropdown::new(l2, Some(s2), window, cx);
        on_select_confirm(&self.d_form_repo2.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let idx = v.repo2_opt_labels.iter().position(|l| *l == label).unwrap_or(0);
                let new_path = v.repo2_opt_paths.get(idx).cloned().unwrap_or_default();
                if v.form_repo_path2 != new_path {
                    v.form_repo_path2 = new_path.clone();
                    v.form_branch2.clear();
                    v.branches2.clear();
                    v.branches2_loading = false;
                    v.form_git_repo_id2 = v
                        .managed_repos
                        .iter()
                        .find(|r| r.path == new_path)
                        .map(|r| r.id.clone())
                        .unwrap_or_default();
                    v.needs_dropdown_sync = true;
                    if !new_path.trim().is_empty() {
                        v.load_branches(2, new_path, cx);
                    }
                }
                cx.notify();
            }
        });

        // 分支 1 下拉
        if !self.form_repo_path.trim().is_empty() {
            let mut opts = vec!["默认分支 (HEAD)".to_string()];
            opts.extend(self.branches1.iter().cloned());
            if !self.form_branch.is_empty() && !opts.iter().any(|x| x == &self.form_branch) {
                opts.push(self.form_branch.clone());
            }
            let sel = opts.iter().position(|x| x == &self.form_branch).unwrap_or(0);
            self.d_form_branch1 = Dropdown::new(opts, Some(sel), window, cx);
            on_select_confirm(&self.d_form_branch1.state, cx, |v, sel, cx| {
                if let Some(label) = sel {
                    v.form_branch = if label == "默认分支 (HEAD)" { String::new() } else { label };
                    cx.notify();
                }
            });
        }
        // 分支 2 下拉
        if !self.form_repo_path2.trim().is_empty() {
            let mut opts = vec!["默认分支 (HEAD)".to_string()];
            opts.extend(self.branches2.iter().cloned());
            if !self.form_branch2.is_empty() && !opts.iter().any(|x| x == &self.form_branch2) {
                opts.push(self.form_branch2.clone());
            }
            let sel = opts.iter().position(|x| x == &self.form_branch2).unwrap_or(0);
            self.d_form_branch2 = Dropdown::new(opts, Some(sel), window, cx);
            on_select_confirm(&self.d_form_branch2.state, cx, |v, sel, cx| {
                if let Some(label) = sel {
                    v.form_branch2 = if label == "默认分支 (HEAD)" { String::new() } else { label };
                    cx.notify();
                }
            });
        }
        self.needs_dropdown_sync = false;
    }

    fn sync_commit_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sel = match self.commit_repo_filter.as_str() {
            "repo1" => 1,
            "repo2" => 2,
            _ => 0,
        };
        let opts = vec!["全部仓库".to_string(), "本地仓库 1".to_string(), "本地仓库 2".to_string()];
        self.d_commit_repo = Dropdown::new(opts, Some(sel), window, cx);
        on_select_confirm(&self.d_commit_repo.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.commit_repo_filter = match label.as_str() {
                    "本地仓库 1" => "repo1".into(),
                    "本地仓库 2" => "repo2".into(),
                    _ => "all".into(),
                };
                cx.notify();
            }
        });
        self.needs_commit_filter_sync = false;
    }

    fn collect_form(&mut self, cx: &mut Context<Self>) -> ProjectRow {
        let base = self.rows.iter().find(|r| r.id == self.form_id).cloned().unwrap_or_default();
        let now = chrono::Utc::now().to_rfc3339();
        ProjectRow {
            id: if self.form_id.is_empty() {
                format!("proj_{}", uuid::Uuid::new_v4().simple())
            } else {
                self.form_id.clone()
            },
            name: self.form_name.read(cx).value().to_string(),
            description: self.form_desc.read(cx).value().to_string(),
            color: self.form_color.clone(),
            category: self.form_category.clone(),
            archived: base.archived,
            repo_path: self.form_repo_path.clone(),
            repo_path2: self.form_repo_path2.clone(),
            branch: self.form_branch.clone(),
            branch2: self.form_branch2.clone(),
            git_url1: self.form_url1.read(cx).value().to_string(),
            git_url2: self.form_url2.read(cx).value().to_string(),
            git_repo_id: self.form_git_repo_id.clone(),
            git_repo_id2: self.form_git_repo_id2.clone(),
            created_at: if base.created_at.is_empty() { now.clone() } else { base.created_at },
            updated_at: now,
        }
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        if self.form_saving {
            return;
        }
        let row = self.collect_form(cx);
        if let Err(e) = validate_project_form(&row.name, &row.color) {
            self.form_error = e;
            cx.notify();
            return;
        }
        let is_edit = !self.form_id.is_empty();
        let params = row.to_core_params();
        self.form_error.clear();
        self.form_saving = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if is_edit {
                    core.update_project(params).await.map(|_| ())
                } else {
                    core.add_project(params).await.map(|_| ())
                }
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.form_saving = false;
                    match res {
                        Ok(_) => {
                            this.form_open = false;
                            this.form_from_detail = false;
                            this.status = if is_edit { "项目已保存".into() } else { "项目已创建".into() };
                            this.reload_data(cx);
                        }
                        Err(e) => {
                            this.form_error = format!("保存项目失败: {}", e);
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    pub fn toggle_archive(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(mut row) = self.rows.iter().find(|r| r.id == id).cloned() else { return };
        row.archived = !row.archived;
        row.updated_at = chrono::Utc::now().to_rfc3339();
        let archived = row.archived;
        let params = row.to_core_params();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.update_project(params).await.map(|_| ()) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => if archived { "项目已归档".into() } else { "项目已取消归档".into() },
                        Err(e) => format!("归档失败: {}", e),
                    };
                    this.reload_data(cx);
                });
            },
        );
    }

    pub fn delete_project(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let id_del = id.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_project(&id).await.map(|_| ()) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "项目已删除（关联任务级联删除）".into(),
                        Err(e) => format!("删除项目失败: {}", e),
                    };
                    if this.detail_id.as_deref() == Some(id_del.as_str()) {
                        this.detail_id = None;
                    }
                    this.reload_data(cx);
                });
            },
        );
    }

    pub fn open_detail(&mut self, id: String, cx: &mut Context<Self>) {
        let id = if id.trim().is_empty() {
            self.pending_detail.clone().unwrap_or_else(|| self.rows.first().map(|r| r.id.clone()).unwrap_or_default())
        } else {
            id
        };
        if id.trim().is_empty() {
            return;
        }
        if self.rows.is_empty() {
            self.pending_detail = Some(id.clone());
            self.detail_id = Some(id);
            self.reload_data(cx);
            return;
        }
        self.detail_id = Some(id.clone());
        self.detail_tab = self.pending_detail_tab.take().unwrap_or(DetailTab::Active);
        self.expanded_commit = None;
        self.commit_detail.clear();
        self.commit_files.clear();
        self.selected_diff_file = 0;
        self.commit_repo_filter = "all".into();
        self.needs_commit_filter_sync = true;
        self.project_todos.clear();
        self.commits.clear();
        self.commits_loading = false;
        self.queue_input(&self.new_task_input, "");
        self.load_detail_data(&id, cx);
        cx.notify();
    }

    pub fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.detail_id = None;
        self.pending_detail = None;
        self.expanded_commit = None;
        self.commit_detail.clear();
        self.commit_files.clear();
        self.selected_diff_file = 0;
        self.reload_data(cx);
        cx.notify();
    }

    fn load_detail_data(&mut self, id: &str, cx: &mut Context<Self>) {
        let pid = id.to_string();
        let pid_cb = pid.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                // 统计与任务列表是两个独立接口，任一失败不影响另一项（对齐 ProjectDetail.vue 的修复）
                let stats = core.get_project_stats(&pid).await.ok().map(|v| ProjectStats::from_value(&v)).unwrap_or_default();
                let todos = core.get_project_todos(&pid).await.unwrap_or(Value::Null);
                Ok((stats, parse_project_todos(&todos)))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((stats, todos)) => {
                            this.stats.insert(pid_cb.clone(), stats);
                            if this.detail_id.as_deref() == Some(pid_cb.as_str()) {
                                this.project_todos = todos;
                            }
                        }
                        Err(e) => this.status = format!("读取项目详情任务失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
        self.load_commits(cx);
    }

    fn load_commits(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| Some(&r.id) == self.detail_id.as_ref()).cloned() else { return };
        let mut targets: Vec<(String, String, String)> = Vec::new();
        if !row.repo_path.is_empty() {
            targets.push(("repo1".into(), "本地仓库 1".into(), row.repo_path.clone()));
        }
        if !row.repo_path2.is_empty() {
            targets.push(("repo2".into(), "本地仓库 2".into(), row.repo_path2.clone()));
        }
        self.commits_loading = !targets.is_empty();
        if targets.is_empty() {
            self.commits.clear();
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let mut all = Vec::new();
                for (key, label, path) in targets {
                    if let Ok(v) = supertool_core::logic::git::git_log(&path, Some(30)).await {
                        all.extend(parse_git_commits(&v, &label, &key));
                    }
                }
                all.sort_by(|a, b| b.date.cmp(&a.date));
                Ok(all)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.commits_loading = false;
                    this.commits = res.unwrap_or_default();
                    cx.notify();
                });
            },
        );
    }

    fn expand_commit(&mut self, commit: CommitRow, cx: &mut Context<Self>) {
        let key = format!("{}-{}", commit.repo_key, commit.hash);
        if self.expanded_commit.as_deref() == Some(&key) {
            self.expanded_commit = None;
            self.commit_detail.clear();
            self.commit_files.clear();
            self.selected_diff_file = 0;
            cx.notify();
            return;
        }
        self.expanded_commit = Some(key);
        self.commit_detail = "正在加载提交详情…".into();
        self.commit_files.clear();
        self.selected_diff_file = 0;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let repo_path = self
            .rows
            .iter()
            .find(|r| Some(&r.id) == self.detail_id.as_ref())
            .map(|r| if commit.repo_key == "repo2" { r.repo_path2.clone() } else { r.repo_path.clone() })
            .unwrap_or_default();
        let hash = commit.hash.clone();
        bridge.request(
            cx,
            move |_core| async move {
                supertool_core::logic::git::git_commit_diff(&repo_path, &hash).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let diff = v.get("diff").and_then(Value::as_str).unwrap_or_default();
                            let parsed = parse_split_diff(diff);
                            if parsed.is_empty() {
                                this.commit_files.clear();
                                this.commit_detail = if diff.trim().is_empty() {
                                    "该提交无文本差异（可能为空提交）".into()
                                } else {
                                    "该提交无文本差异（可能为空提交或二进制变更）".into()
                                };
                            } else {
                                this.commit_detail.clear();
                                this.commit_files = parsed;
                                this.selected_diff_file = 0;
                            }
                        }
                        Err(e) => {
                            this.commit_files.clear();
                            this.commit_detail = format!("加载提交详情失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn add_project_todo(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.detail_id.clone() else { return };
        let text = self.new_task_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.queue_input(&self.new_task_input, "");
        let params = json!({
            "text": text, "priority": "medium", "completed": false,
            "description": "", "tag": "默认", "projectId": pid,
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.add_todo(params).await.map(|_| ()) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "项目任务已添加".into(),
                        Err(e) => format!("添加任务失败: {}", e),
                    };
                    if let Some(pid) = this.detail_id.clone() {
                        this.load_detail_data(&pid, cx);
                        this.reload_data(cx);
                    }
                });
            },
        );
    }

    fn toggle_project_todo(&mut self, todo: ProjectTodo, cx: &mut Context<Self>) {
        let params = json!({"id": todo.id, "completed": !todo.completed});
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.update_todo(params).await.map(|_| ()) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "任务状态已更新".into(),
                        Err(e) => format!("更新任务失败: {}", e),
                    };
                    if let Some(pid) = this.detail_id.clone() {
                        this.load_detail_data(&pid, cx);
                        this.reload_data(cx);
                    }
                });
            },
        );
    }

    fn delete_project_todo(&mut self, id: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_todo(&id).await.map(|_| ()) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "任务已删除".into(),
                        Err(e) => format!("删除任务失败: {}", e),
                    };
                    if let Some(pid) = this.detail_id.clone() {
                        this.load_detail_data(&pid, cx);
                        this.reload_data(cx);
                    }
                });
            },
        );
    }

    fn request_demo(&mut self, action: DemoAction, cx: &mut Context<Self>) {
        self.demo_action = Some(action);
        self.reload(cx);
    }

    pub fn demo_open_add(&mut self, cx: &mut Context<Self>) {
        self.request_demo(DemoAction::Add, cx);
    }

    pub fn demo_open_edit_first(&mut self, cx: &mut Context<Self>) {
        self.request_demo(DemoAction::EditFirst, cx);
    }

    pub fn demo_open_delete_first(&mut self, cx: &mut Context<Self>) {
        self.request_demo(DemoAction::DeleteFirst, cx);
    }

    pub fn demo_open_detail_first(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        self.request_demo(DemoAction::DetailFirst(tab), cx);
    }

    pub fn has_project_modal(&self) -> bool {
        self.form_open || self.confirm_delete.is_some()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = self.status.clone();
        let visible = filter_projects(&self.rows, &self.search, self.archive_filter, self.category_filter.as_deref());
        let has_search = !self.search.trim().is_empty();
        let category_all = matches!(self.category_filter.as_deref(), None | Some("all"));
        let filtered_empty_text = if self.loading {
            "加载中…".to_string()
        } else if has_search || !category_all {
            "没有找到匹配的项目".to_string()
        } else {
            "暂无项目".to_string()
        };
        let empty_subtext = if has_search { "尝试其他搜索词" } else { "点击上方按钮创建你的第一个项目" };

        let header = h_flex()
            .id("project-header")
            .items_center()
            .justify_between()
            .child(
                v_flex().id("project-header-text").gap(px(4.))
                    .child(Label::new("项目").text_xs().text_color(muted_fg_c()).id("project-eyebrow"))
                    .child(Label::new("项目列表").text_xl().text_color(text_c()).id("project-title"))
                    .child(Label::new("项目进度、任务与投入统计").text_sm().text_color(muted_fg_c()).id("project-subtitle")),
            )
            .child(
                primary_btn("project-add").label("+ 添加项目")
                    .on_click(cx.listener(|v, _, _, cx| v.open_add(cx))),
            );

        let toolbar = card("project-toolbar").flex().flex_col().gap_2().child(
            h_flex().id("project-filter-row").w_full().gap_3().items_center()
                .child(
                    div().id("project-search-wrap").flex_1().min_w(px(200.)).child(
                        Input::new(&self.search_input)
                            .id("project-search")
                            .w_full()
                            .prefix(Icon::new(IconName::Search).size(px(16.)).text_color(muted_fg_c())),
                    ),
                )
                .child(div().w(px(130.)).flex_shrink_0().child(self.d_archive.element("proj-filter-archive", 130.)))
                .child(div().w(px(150.)).flex_shrink_0().child(self.d_category.element("proj-filter-category", 150.))),
        );

        let mut root = v_flex()
            .id("project-list-root")
            .size_full()
            .relative()
            .bg(page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            .child(header)
            .child(toolbar);

        if visible.is_empty() {
            let mut empty = v_flex().id("project-empty").py(px(44.)).items_center().gap(px(8.));
            if !self.loading && !has_search && category_all {
                empty = empty.child(Icon::new(IconName::Folder).size(px(56.)).text_color(faint_icon_c()));
            }
            empty = empty
                .child(Label::new(filtered_empty_text).text_base().text_color(muted_fg_c()).id("project-empty-text"))
                .child(Label::new(empty_subtext).text_xs().text_color(muted_fg_c()).id("project-empty-sub"));
            if !self.loading && !has_search && category_all {
                empty = empty.child(
                    h_flex().gap_3().items_center().justify_center().mt(px(4.))
                        .child(
                            h_flex().gap(px(6.)).items_center()
                                .child(div().px(px(6.)).py(px(2.)).rounded(px(4.)).bg(surface_alt_c()).border_1().border_color(border_c())
                                    .child(Label::new("Enter").text_xs().text_color(muted_fg_c()).id("project-hint-enter-key")))
                                .child(Label::new("创建项目").text_xs().text_color(muted_fg_c()).id("project-hint-enter-text")),
                        )
                        .child(
                            h_flex().gap(px(6.)).items_center()
                                .child(div().px(px(6.)).py(px(2.)).rounded(px(4.)).bg(surface_alt_c()).border_1().border_color(border_c())
                                    .child(Label::new("Esc").text_xs().text_color(muted_fg_c()).id("project-hint-esc-key")))
                                .child(Label::new("关闭弹窗").text_xs().text_color(muted_fg_c()).id("project-hint-esc-text")),
                        ),
                );
            }
            root = root.child(card("project-empty-card").p_0().border_0().bg(tinted(0x000000, 0.0)).child(empty));
        } else {
            let rows_el: Vec<AnyElement> = visible
                .iter()
                .enumerate()
                .map(|(i, p)| self.render_project_row(i, p, cx))
                .collect();
            root = root.child(v_flex().id("project-list").gap_4().children(rows_el));
        }

        root.child(Label::new(status).text_xs().text_color(muted_fg_c()).id("project-status"))
            .into_any_element()
    }

    fn render_project_row(&self, i: usize, p: &ProjectRow, cx: &mut Context<Self>) -> AnyElement {
        let pid = p.id.clone();
        let pid_arch = pid.clone();
        let pid_del = pid.clone();
        let pid_open = pid.clone();
        let edit_row = p.clone();
        let st = self.stats.get(&p.id).copied().unwrap_or_default();
        let pcolor = color(parse_hex(&p.color));
        let progress_frac = (st.progress / 100.0).clamp(0.0, 1.0) as f32;

        let badges = h_flex().gap_2().items_center().flex_wrap()
            .child(Label::new(p.name.clone()).text_lg().text_color(text_c()).id(ElementId::Name(format!("proj-name-{}", i).into())))
            .when(!p.category.is_empty(), |q| q.child(
                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(primary_tint(0.14))
                    .child(Label::new(category_label(&p.category)).text_xs().text_color(accent_fg_c()).id(ElementId::Name(format!("proj-cat-{}", i).into()))),
            ))
            .when(p.archived, |q| q.child(
                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(sem_hex(0xf59e0b), 0.16))
                    .child(Label::new("已归档").text_xs().text_color(sem_c(0xf59e0b)).id(ElementId::Name(format!("proj-archived-{}", i).into()))),
            ));

        let meta = h_flex().gap_4().flex_wrap()
            .when(!p.created_at.is_empty(), |q| q.child(
                h_flex().gap(px(4.)).items_center()
                    .child(svg_icon(ICON_CALENDAR, 13., muted_fg_c()))
                    .child(Label::new(format!("创建于 {}", format_short_date(&p.created_at))).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-created-{}", i).into()))),
            ))
            .when(!p.updated_at.is_empty(), |q| q.child(
                h_flex().gap(px(4.)).items_center()
                    .child(svg_icon(ICON_PENCIL, 12., muted_fg_c()))
                    .child(Label::new(format!("更新于 {}", format_short_date(&p.updated_at))).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-updated-{}", i).into()))),
            ));

        let git_block = v_flex().gap(px(4.))
            .when(!p.repo_path.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Folder).size(px(13.)).text_color(muted_fg_c()))
                    .child(Label::new(repo_basename(&p.repo_path)).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-repo1-name-{}", i).into())))
                    .when(!p.branch.is_empty(), |r| r.child(
                        div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(primary_tint(0.16))
                            .child(Label::new(p.branch.clone()).text_xs().text_color(accent_fg_c())
                                .id(ElementId::Name(format!("proj-branch1-{}", i).into()))),
                    )),
            ))
            .when(!p.repo_path2.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Folder).size(px(13.)).text_color(muted_fg_c()))
                    .child(Label::new(repo_basename(&p.repo_path2)).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-repo2-name-{}", i).into())))
                    .when(!p.branch2.is_empty(), |r| r.child(
                        div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(primary_tint(0.16))
                            .child(Label::new(p.branch2.clone()).text_xs().text_color(accent_fg_c())
                                .id(ElementId::Name(format!("proj-branch2-{}", i).into()))),
                    )),
            ))
            .when(!p.git_url1.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Globe).size(px(13.)).text_color(muted_fg_c()))
                    .child(Label::new(p.git_url1.clone()).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-url1-{}", i).into()))),
            ))
            .when(!p.git_url2.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Globe).size(px(13.)).text_color(muted_fg_c()))
                    .child(Label::new(p.git_url2.clone()).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-url2-{}", i).into()))),
            ));

        let left = h_flex().flex_1().min_w(px(0.)).items_start().gap_3()
            .child(div().id(ElementId::Name(format!("proj-dot-{}", i).into())).w(px(12.)).h(px(12.)).mt(px(6.)).rounded_full().bg(pcolor))
            .child(
                v_flex().id(ElementId::Name(format!("proj-info-{}", i).into())).flex_1().min_w(px(0.)).gap_2()
                    .child(badges)
                    .when(!p.description.is_empty(), |q| q.child(
                        Label::new(p.description.clone()).text_sm().text_color(muted_fg_c())
                            .id(ElementId::Name(format!("proj-desc-{}", i).into())),
                    ))
                    .child(meta)
                    .when(p.has_git_repos(), |q| q.child(git_block)),
            );

        let stats_block = h_flex().gap_4()
            .children([
                ("总任务", st.total.to_string(), 0xdce3ec),
                ("已完成", st.completed.to_string(), 0x10b981),
                ("进行中", st.open().to_string(), 0xf59e0b),
            ].into_iter().enumerate().map(|(j, (lbl, val, c))| {
                v_flex().items_center().gap(px(2.))
                    .child(Label::new(val).text_lg().text_color(stat_fg_c(c))
                        .id(ElementId::Name(format!("proj-rstat-val-{}-{}", i, j).into())))
                    .child(Label::new(lbl).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-rstat-lbl-{}-{}", i, j).into())))
            }));

        let right = v_flex().w(px(220.)).flex_shrink_0().flex().flex_col().gap_3().justify_between()
            .child(
                v_flex().w_full().gap_2()
                    .child(stats_block)
                    .child(
                        h_flex().gap_2().items_center().w_full()
                            .child(
                                div().flex_1().min_w(px(100.)).h(px(8.)).rounded_full().bg(track_bg_c())
                                    .child(div().h_full().w(relative(progress_frac)).rounded_full().bg(pcolor)),
                            )
                            .child(Label::new(format_progress(st.progress)).text_sm().text_color(text_c())
                                .id(ElementId::Name(format!("proj-progress-{}", i).into()))),
                    ),
            )
            .child(
                h_flex().id(ElementId::Name(format!("proj-actions-{}", i).into())).gap_1().items_center().justify_end().w_full()
                    .child(
                        ghost_btn(ElementId::Name(format!("proj-archive-{}", i).into())).xsmall().label(if p.archived { "取消归档" } else { "归档" })
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                v.toggle_archive(pid_arch.clone(), cx);
                            })),
                    )
                    .child(
                        danger_btn(ElementId::Name(format!("proj-del-{}", i).into())).xsmall().label("删除")
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                v.confirm_delete = Some(pid_del.clone());
                                cx.notify();
                            })),
                    )
                    .child(
                        primary_btn(ElementId::Name(format!("proj-edit-{}", i).into())).xsmall().label("编辑")
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                v.open_edit(edit_row.clone(), cx);
                            })),
                    )
                    .child(
                        secondary_btn(ElementId::Name(format!("proj-open-{}", i).into())).xsmall().label("详情 →")
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                v.open_detail(pid_open.clone(), cx);
                            })),
                    ),
            );

        card(ElementId::Name(format!("project-row-{}", i).into()))
            .p_0()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_stretch()
            .child(div().w(px(4.)).flex_shrink_0().bg(pcolor))
            .child(
                div().flex_1().min_w(px(0.)).p_4().flex().flex_row().items_stretch().gap_4()
                    .child(left)
                    .child(right),
            )
            .on_click(cx.listener(move |v, _, _, cx| v.open_detail(pid.clone(), cx)))
            .into_any_element()
    }

    fn render_detail(&self, project: ProjectRow, cx: &mut Context<Self>) -> AnyElement {
        let st = self.stats.get(&project.id).copied().unwrap_or_default();
        let (active, completed) = split_project_todos(&self.project_todos);
        let tab = self.detail_tab;
        let pcolor = color(parse_hex(&project.color));
        let progress_frac = (st.progress / 100.0).clamp(0.0, 1.0) as f32;

        let breadcrumb = h_flex().id("proj-detail-breadcrumb").gap_2().items_center()
            .child(
                ghost_btn("proj-back").xsmall()
                    .icon(svg_icon(ICON_CHEVRON_LEFT, 16., accent_fg_c()))
                    .label("项目")
                    .text_color(accent_fg_c())
                    .on_click(cx.listener(|v, _, _, cx| v.back_to_list(cx))),
            )
            .child(Label::new("›").text_color(muted_fg_c()).id("proj-crumb-sep"))
            .child(Label::new(project.name.clone()).text_color(muted_fg_c()).id("proj-crumb-name"));

        let detail_header = card("proj-detail-header").flex().flex_col().gap_3()
            .child(
                h_flex().items_start().gap_3()
                    .child(div().id("proj-detail-dot").w(px(16.)).h(px(16.)).mt(px(4.)).rounded_full().bg(pcolor))
                    .child(
                        v_flex().flex_1().min_w(px(0.)).gap_2()
                            .child(Label::new(project.name.clone()).text_xl().text_color(text_c()).id("proj-detail-name"))
                            .when(!project.description.is_empty(), |q| q.child(
                                Label::new(project.description.clone()).text_sm().text_color(muted_fg_c()).id("proj-detail-desc"),
                            ))
                            .child(
                                h_flex().gap_3().items_center()
                                    .when(!project.category.is_empty(), |q| q.child(
                                        div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(soft_bg_c()).border_1().border_color(border_c())
                                            .child(Label::new(category_label(&project.category)).text_xs().text_color(muted_fg_c()).id("proj-detail-cat")),
                                    ))
                                    .when(!project.created_at.is_empty(), |q| q.child(
                                        h_flex().gap_1().items_center()
                                            .child(svg_icon(ICON_CALENDAR, 14., muted_fg_c()))
                                            .child(Label::new(format_detail_date(&project.created_at)).text_xs().text_color(muted_fg_c())
                                                .id("proj-detail-created")),
                                    )),
                            ),
                    ),
            )
            .child(
                v_flex().gap_3()
                    .child(
                        h_flex().gap_6()
                            .children([
                                ("总任务", st.total.to_string(), 0xdce3ec),
                                ("已完成", st.completed.to_string(), 0x10b981),
                                ("进行中", st.open().to_string(), 0xf59e0b),
                                ("完成率", format_progress(st.progress), 0xdce3ec),
                            ].into_iter().enumerate().map(|(i, (label, val, c))| {
                                v_flex().items_center().gap(px(2.))
                                    .child(Label::new(val).text_xl().text_color(stat_fg_c(c))
                                        .id(ElementId::Name(format!("proj-stat-val-{}", i).into())))
                                    .child(Label::new(label).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("proj-stat-lbl-{}", i).into())))
                            })),
                    )
                    .child(
                        h_flex().gap_3().items_center()
                            .child(
                                div().flex_1().h(px(12.)).rounded_full().bg(track_bg_c()).overflow_hidden()
                                    .child(div().h_full().w(relative(progress_frac)).rounded_full().bg(pcolor)),
                            )
                            .child(Label::new(format_progress(st.progress)).text_sm().text_color(text_c()).id("proj-detail-progress-text")),
                    ),
            );

        let tab_labels = [
            format!("进行中 ({})", active.len()),
            format!("已完成 ({})", completed.len()),
            "📜 Git 提交".to_string(),
        ];
        let tab_types = [DetailTab::Active, DetailTab::Completed, DetailTab::Git];
        let mut tabs = h_flex().id("proj-detail-tabs").w_full().gap_1().p_1().rounded(px(10.)).bg(soft_bg_c());
        for (i, (t, lbl)) in tab_types.into_iter().zip(tab_labels.into_iter()).enumerate() {
            let selected = tab == t;
            let fg = if selected { accent_fg_c() } else { muted_fg_c() };
            let mut inner = h_flex().gap(px(6.)).items_center().justify_center().w_full().h_full();
            match t {
                DetailTab::Active => {
                    inner = inner.child(Icon::new(IconName::File).size(px(14.)).text_color(fg));
                }
                DetailTab::Completed => {
                    inner = inner.child(Icon::new(IconName::CircleCheck).size(px(14.)).text_color(fg));
                }
                DetailTab::Git => {}
            }
            let tab_el = div()
                .id(ElementId::Name(format!("proj-tab-{}", i).into()))
                .flex_1().h(px(32.)).rounded(px(8.)).cursor_pointer()
                .flex().items_center()
                .when(selected, |s| s.bg(primary_tint(0.18)).border_1().border_color(primary_c()))
                .hover(move |s| {
                    if selected {
                        s.bg(primary_tint(0.22))
                    } else {
                        s.bg(tinted(active_theme().base_content, 0.06))
                    }
                })
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.detail_tab = t;
                    cx.notify();
                }))
                .child(inner.child(Label::new(lbl).text_sm().text_color(fg)
                    .id(ElementId::Name(format!("proj-tab-label-{}", i).into()))));
            tabs = tabs.child(tab_el);
        }

        let body: AnyElement = match tab {
            DetailTab::Active => {
                let mut list = v_flex().id("proj-detail-active").flex_1().gap_3()
                    .child(
                        h_flex().id("proj-task-add").gap_3()
                            .child(Input::new(&self.new_task_input).id("proj-task-input").flex_1())
                            .child(primary_btn("proj-task-add-btn").label("添加")
                                .on_click(cx.listener(|v, _, _, cx| v.add_project_todo(cx)))),
                    );
                if active.is_empty() {
                    list = list.child(
                        v_flex().id("proj-task-active-empty").py(px(40.)).items_center().gap_2()
                            .child(Icon::new(IconName::FileText).size(px(32.)).text_color(faint_icon_c()))
                            .child(Label::new("暂无进行中的任务").text_sm().text_color(muted_fg_c()).id("proj-task-active-empty-text")),
                    );
                } else {
                    let rows_el: Vec<AnyElement> = active.iter().enumerate().map(|(i, t)| {
                        let tid_toggle = t.id.clone();
                        let tid_del = t.id.clone();
                        let pc = priority_color_hex(&t.priority);
                        h_flex().id(ElementId::Name(format!("proj-task-row-{}", i).into()))
                            .gap_3().items_center().px_3().py_3().rounded(px(8.)).bg(soft_bg_c())
                            .child(
                                Checkbox::new(ElementId::Name(format!("proj-task-check-{}", i).into()))
                                    .checked(false)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_toggle).cloned() {
                                            v.toggle_project_todo(t, cx);
                                        }
                                    })),
                            )
                            .child(Label::new(t.text.clone()).text_sm().text_color(text_c()).flex_1()
                                .id(ElementId::Name(format!("proj-task-text-{}", i).into())))
                            .when(!t.due_date.is_empty(), |q| q.child(
                                h_flex().gap_1().items_center()
                                    .child(svg_icon(ICON_CALENDAR, 13., muted_fg_c()))
                                    .child(Label::new(format_full_date(&t.due_date)).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("proj-task-due-{}", i).into()))),
                            ))
                            .child(
                                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(pc, 0.12))
                                    .child(Label::new(priority_label(&t.priority)).text_xs().text_color(color(pc))
                                        .id(ElementId::Name(format!("proj-task-prio-{}", i).into()))),
                            )
                            .child(
                                ghost_btn(ElementId::Name(format!("proj-task-del-{}", i).into())).xsmall().label("删除").tooltip("删除任务")
                                    .text_color(sem_c(0xf87171))
                                    .on_click(cx.listener(move |v, _, _, cx| v.delete_project_todo(tid_del.clone(), cx))),
                            )
                            .into_any_element()
                    }).collect();
                    list = list.child(v_flex().id("proj-task-list").gap_2().children(rows_el));
                }
                if st.total > 0 {
                    list = list.child(
                        h_flex().id("proj-task-progress").gap_3().items_center().p_3().rounded(px(8.)).bg(soft_bg_c())
                            .child(
                                div().flex_1().h(px(8.)).rounded_full().bg(track_bg_c()).overflow_hidden()
                                    .child(div().h_full().w(relative(progress_frac)).rounded_full().bg(pcolor)),
                            )
                            .child(Label::new(format!("{} / {} 任务完成", st.completed, st.total)).text_xs().text_color(muted_fg_c())
                                .id("proj-task-progress-text")),
                    );
                }
                list.into_any_element()
            }
            DetailTab::Completed => {
                if completed.is_empty() {
                    v_flex().id("proj-detail-completed").flex_1().py(px(40.)).items_center().gap_2()
                        .child(Icon::new(IconName::Search).size(px(28.)).text_color(faint_icon_c()))
                        .child(Label::new("暂无已完成任务").text_sm().text_color(muted_fg_c()).id("proj-done-empty-text"))
                        .into_any_element()
                } else {
                    let rows_el: Vec<AnyElement> = completed.iter().enumerate().map(|(i, t)| {
                        let tid_toggle = t.id.clone();
                        let tid_restore = t.id.clone();
                        let pc = completed_priority_color_hex(&t.priority);
                        h_flex().id(ElementId::Name(format!("proj-done-row-{}", i).into()))
                            .gap_3().items_center().p_3().rounded(px(8.)).bg(soft_bg_c())
                            .child(
                                Checkbox::new(ElementId::Name(format!("proj-done-check-{}", i).into()))
                                    .checked(true)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_toggle).cloned() {
                                            v.toggle_project_todo(t, cx);
                                        }
                                    })),
                            )
                            .child(Label::new(t.text.clone()).text_sm().text_color(muted_fg_c()).line_through().flex_1()
                                .id(ElementId::Name(format!("proj-done-text-{}", i).into())))
                            .when(!t.completed_at.is_empty(), |q| q.child(
                                h_flex().gap_1().items_center()
                                    .child(Icon::new(IconName::CircleCheck).size(px(13.)).text_color(sem_c(0x10b981)))
                                    .child(Label::new(format_detail_date(&t.completed_at)).text_xs().text_color(sem_c(0x10b981))
                                        .id(ElementId::Name(format!("proj-done-time-{}", i).into()))),
                            ))
                            .child(
                                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(pc, 0.12))
                                    .child(Label::new(priority_label(&t.priority)).text_xs().text_color(color(pc))
                                        .id(ElementId::Name(format!("proj-done-prio-{}", i).into()))),
                            )
                            .child(
                                ghost_btn(ElementId::Name(format!("proj-done-restore-{}", i).into())).xsmall().icon(Icon::new(IconName::Undo)).label("恢复")
                                    .tooltip("恢复为未完成")
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_restore).cloned() {
                                            v.toggle_project_todo(t, cx);
                                        }
                                    })),
                            )
                            .into_any_element()
                    }).collect();
                    v_flex().id("proj-detail-completed").flex_1().gap_2().children(rows_el).into_any_element()
                }
            }
            DetailTab::Git => self.render_git_tab(&project, cx),
        };

        let archived = project.archived;
        let archive_btn = if archived {
            Button::new("proj-detail-archive").label("取消归档")
                .bg(tinted(sem_hex(0x10b981), 0.16)).text_color(sem_c(0x10b981)).border_1().border_color(tinted(sem_hex(0x10b981), 0.4))
        } else {
            Button::new("proj-detail-archive").label("归档项目")
                .bg(tinted(sem_hex(0xf59e0b), 0.14)).text_color(sem_c(0xf59e0b)).border_1().border_color(tinted(sem_hex(0xf59e0b), 0.4))
        };

        let actions = h_flex().id("proj-detail-actions").gap_3().mt_1()
            .child(
                ghost_btn("proj-detail-back2")
                    .icon(svg_icon(ICON_CHEVRON_LEFT, 16., text_c()))
                    .label("返回列表")
                    .on_click(cx.listener(|v, _, _, cx| v.back_to_list(cx))),
            )
            .child(
                primary_btn("proj-detail-edit").label("编辑项目")
                    .on_click(cx.listener(|v, _, _, cx| {
                        if let Some(r) = v.rows.iter().find(|r| Some(&r.id) == v.detail_id.as_ref()).cloned() {
                            v.open_edit_from_detail(r, cx);
                        }
                    })),
            )
            .child(
                archive_btn.on_click(cx.listener(|v, _, _, cx| {
                    let id = v.detail_id.clone().unwrap_or_default();
                    v.toggle_archive(id, cx);
                })),
            );

        let status = self.status.clone();
        let mut root = v_flex()
            .id("proj-detail-root")
            .size_full()
            .relative()
            .bg(page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            .child(breadcrumb)
            .child(detail_header)
            .child(tabs)
            .child(body)
            .child(actions)
            .child(Label::new(status).text_xs().text_color(muted_fg_c()).id("proj-detail-status"));
        let _ = &mut root;
        root.into_any_element()
    }

    fn render_git_tab(&self, project: &ProjectRow, cx: &mut Context<Self>) -> AnyElement {
        if !project.has_git_repos() {
            return v_flex().id("proj-detail-git-empty").flex_1().py(px(40.)).items_center().gap_3()
                .child(Label::new("📜").text_xl().text_color(muted_fg_c()).id("proj-git-empty-icon"))
                .child(Label::new("此项目未配置 Git 仓库").text_sm().text_color(muted_fg_c()).id("proj-git-empty-text"))
                .child(
                    secondary_btn("proj-git-edit-config").icon(Icon::new(IconName::Settings)).label("编辑项目配置")
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(r) = v.rows.iter().find(|r| Some(&r.id) == v.detail_id.as_ref()).cloned() {
                                v.open_edit_from_detail(r, cx);
                            }
                        })),
                )
                .into_any_element();
        }

        let pcolor = primary_c();
        let mut repo_cards = h_flex().id("proj-repo-cards").gap_3().flex_wrap().w_full();
        if !project.repo_path.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-repo1-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(soft_bg_c()).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                h_flex().gap_1().items_center()
                                    .child(Icon::new(IconName::Folder).size(px(14.)).text_color(text_c()))
                                    .child(Label::new("本地仓库 1").text_xs().text_color(text_c()).id("proj-repo1-label")),
                            )
                            .when(!project.branch.is_empty(), |q| q.child(
                                div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(primary_tint(0.18))
                                    .child(Label::new(project.branch.clone()).text_xs().text_color(accent_fg_c()).id("proj-repo1-branch")),
                            )),
                    )
                    .child(Label::new(project.repo_path.clone()).text_xs().text_color(muted_fg_c()).id("proj-repo1-path")),
            );
        }
        if !project.repo_path2.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-repo2-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(soft_bg_c()).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                h_flex().gap_1().items_center()
                                    .child(Icon::new(IconName::Folder).size(px(14.)).text_color(text_c()))
                                    .child(Label::new("本地仓库 2").text_xs().text_color(text_c()).id("proj-repo2-label")),
                            )
                            .when(!project.branch2.is_empty(), |q| q.child(
                                div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(primary_tint(0.18))
                                    .child(Label::new(project.branch2.clone()).text_xs().text_color(accent_fg_c()).id("proj-repo2-branch")),
                            )),
                    )
                    .child(Label::new(project.repo_path2.clone()).text_xs().text_color(muted_fg_c()).id("proj-repo2-path")),
            );
        }
        if !project.git_url1.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-remote1-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(soft_bg_c()).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().gap_1().items_center()
                            .child(Icon::new(IconName::Globe).size(px(14.)).text_color(text_c()))
                            .child(Label::new("远程仓库 1").text_xs().text_color(text_c()).id("proj-remote1-label")),
                    )
                    .child(Label::new(project.git_url1.clone()).text_xs().text_color(muted_fg_c()).id("proj-remote1-url")),
            );
        }
        if !project.git_url2.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-remote2-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(soft_bg_c()).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().gap_1().items_center()
                            .child(Icon::new(IconName::Globe).size(px(14.)).text_color(text_c()))
                            .child(Label::new("远程仓库 2").text_xs().text_color(text_c()).id("proj-remote2-label")),
                    )
                    .child(Label::new(project.git_url2.clone()).text_xs().text_color(muted_fg_c()).id("proj-remote2-url")),
            );
        }

        let local_repos = project.local_repo_count();
        let filtered: Vec<&CommitRow> = self
            .commits
            .iter()
            .filter(|c| self.commit_repo_filter == "all" || local_repos <= 1 || c.repo_key == self.commit_repo_filter)
            .collect();

        let mut panel = card("proj-commits-panel").flex().flex_col().gap_3().min_h(px(320.))
            .child(
                h_flex().justify_between().items_center()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(svg_icon(ICON_GIT_COMMIT, 18., text_c()))
                            .child(Label::new("提交记录").text_lg().text_color(text_c()).id("proj-commits-title")),
                    )
                    .child(
                        h_flex().gap_2().items_center()
                            .when(local_repos > 1, |q| q.child(self.d_commit_repo.element("proj-commit-repo-filter", 140.)))
                            .child(
                                ghost_btn("proj-git-refresh").xsmall()
                                    .icon(Icon::new(IconName::RefreshCw)).label("刷新")
                                    .tooltip("刷新")
                                    .on_click(cx.listener(|v, _, _, cx| v.load_commits(cx))),
                            ),
                    ),
            );

        if local_repos == 0 {
            panel = panel.child(
                v_flex().id("proj-git-no-local").py(px(24.)).items_center().gap_2()
                    .child(Icon::new(IconName::Folder).size(px(24.)).text_color(faint_icon_c()))
                    .child(Label::new("项目未配置本地仓库路径，无法拉取 Git 提交记录").text_sm().text_color(muted_fg_c())
                        .id("proj-git-no-local-text")),
            );
        } else if self.commits_loading {
            panel = panel.child(
                v_flex().id("proj-git-loading").py(px(24.)).items_center().gap_2()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(Icon::new(IconName::RefreshCw).size(px(14.)).text_color(muted_fg_c()))
                            .child(Label::new("加载中...").text_sm().text_color(muted_fg_c()).id("proj-git-loading-text")),
                    ),
            );
        } else if filtered.is_empty() {
            panel = panel.child(
                v_flex().id("proj-git-empty").py(px(24.)).items_center().gap_2()
                    .child(svg_icon(ICON_GIT_COMMIT, 24., faint_icon_c()))
                    .child(Label::new("暂无提交记录").text_sm().text_color(muted_fg_c()).id("proj-git-empty-text")),
            );
        } else {
            let commit_els: Vec<AnyElement> = filtered.iter().enumerate().map(|(ci, c)| {
                let commit = (*c).clone();
                let key = format!("{}-{}", c.repo_key, c.hash);
                let is_open = self.expanded_commit.as_deref() == Some(&key);
                let mut row = v_flex().id(ElementId::Name(format!("proj-commit-{}", ci).into()))
                    .gap_1().p_3().rounded(px(8.)).bg(soft_bg_c())
                    .border_l_4().border_color(primary_c())
                    .child(
                        h_flex().justify_between().items_center().gap_2()
                            .child(
                                h_flex().gap_2().items_center().min_w(px(0.))
                                    .child(
                                        div().id(ElementId::Name(format!("proj-commit-chev-{}", ci).into())).w(px(14.)).flex().justify_center()
                                            .child(if is_open {
                                                Label::new("▾").text_xs().text_color(muted_fg_c())
                                                    .id(ElementId::Name(format!("proj-commit-chev-open-{}", ci).into()))
                                            } else {
                                                Label::new("▸").text_xs().text_color(muted_fg_c())
                                                    .id(ElementId::Name(format!("proj-commit-chev-closed-{}", ci).into()))
                                            }),
                                    )
                                    .child(
                                        div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(primary_tint(0.12))
                                            .child(Label::new(c.repo.clone()).text_xs().text_color(accent_fg_c())
                                                .id(ElementId::Name(format!("proj-commit-repo-{}", ci).into()))),
                                    )
                                    .child(Label::new(short_hash(&c.hash)).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("proj-commit-hash-{}", ci).into()))),
                            )
                            .child(Label::new(format_detail_date(&c.date)).text_xs().text_color(muted_fg_c())
                                .id(ElementId::Name(format!("proj-commit-date-{}", ci).into()))),
                    )
                    .child(Label::new(c.author.clone()).text_xs().text_color(accent_fg_c())
                        .id(ElementId::Name(format!("proj-commit-author-{}", ci).into())))
                    .child(Label::new(c.message.clone()).text_sm().text_color(text_c())
                        .id(ElementId::Name(format!("proj-commit-msg-{}", ci).into())));
                if is_open {
                    let detail: AnyElement = if self.commit_files.is_empty() {
                        let msg = if self.commit_detail.is_empty() {
                            "该提交无文本差异（可能为空提交或二进制变更）".to_string()
                        } else {
                            self.commit_detail.clone()
                        };
                        v_flex()
                            .id(ElementId::Name(format!("proj-diff-status-wrap-{}", ci).into()))
                            .w_full().py(px(18.)).items_center().justify_center()
                            .child(Label::new(msg).text_xs().text_color(muted_fg_c())
                                .id(ElementId::Name(format!("proj-diff-status-{}", ci).into())))
                            .into_any_element()
                    } else {
                        self.render_split_diff(ci, cx)
                    };
                    row = row.child(
                        div().id(ElementId::Name(format!("proj-commit-diff-{}", ci).into()))
                            .w_full().mt_1().pt_2().border_t_1().border_color(border_c())
                            .child(detail)
                            .on_click(cx.listener(|_, _, _, cx| { cx.stop_propagation(); })),
                    );
                }
                row.on_click(cx.listener(move |v, _, _, cx| {
                    let c2 = commit.clone();
                    v.expand_commit(c2, cx);
                })).into_any_element()
            }).collect();
            panel = panel.child(v_flex().id("proj-commit-list").gap_2().children(commit_els));
        }

        let mut wrap = v_flex().id("proj-detail-git").flex_1().gap_3().child(repo_cards).child(panel);
        let _ = &mut wrap;
        wrap.into_any_element()
    }

    /// 原版 `SplitDiffViewer` 样式：按文件分组的文件列表 + 左旧右新双栏行对齐（增绿/删红）。
    fn render_split_diff(&self, ci: usize, cx: &mut Context<Self>) -> AnyElement {
        let files = &self.commit_files;
        if files.is_empty() {
            return div().into_any_element();
        }
        let sel = self.selected_diff_file.min(files.len() - 1);
        let count = files.len();

        let mut file_rows: Vec<AnyElement> = Vec::new();
        for (fi, f) in files.iter().enumerate() {
            let selected = fi == sel;
            let st_hex = match f.status {
                DiffFileStatus::Added => 0x10b981,
                DiffFileStatus::Deleted => 0xf87171,
                DiffFileStatus::Modified => 0xf59e0b,
            };
            let summary = f.changes_summary();
            let fname = f.basename();
            let row = h_flex()
                .id(ElementId::Name(format!("proj-diff-file-{}-{}", ci, fi).into()))
                .w_full().gap_2().items_center().px_2().py_1().rounded(px(4.)).cursor_pointer()
                .hover(|s| s.bg(tinted(active_theme().base_content, 0.05)))
                .when(selected, |s| s.bg(primary_tint(0.12)))
                .child(
                    div().w(px(20.)).h(px(20.)).flex_shrink_0().rounded(px(4.))
                        .flex().items_center().justify_center()
                        .bg(tinted(sem_hex(st_hex), if is_light_mode() { 0.16 } else { 0.20 }))
                        .child(Label::new(f.status.label()).text_xs().text_color(sem_c(st_hex))
                            .id(ElementId::Name(format!("proj-diff-file-status-{}-{}", ci, fi).into()))),
                )
                .child(Label::new(fname).text_xs().text_color(text_c()).flex_1()
                    .id(ElementId::Name(format!("proj-diff-file-name-{}-{}", ci, fi).into())))
                .child(Label::new(summary).text_xs().text_color(muted_fg_c())
                    .id(ElementId::Name(format!("proj-diff-file-changes-{}-{}", ci, fi).into())))
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.selected_diff_file = fi;
                    cx.notify();
                }));
            file_rows.push(row.into_any_element());
        }

        let file_list = v_flex()
            .id(ElementId::Name(format!("proj-diff-files-{}", ci).into()))
            .w_full().rounded(px(8.)).border_1().border_color(border_c()).bg(soft_bg_c()).overflow_hidden()
            .child(
                h_flex().w_full().justify_between().items_center().px_3().py_2()
                    .border_b_1().border_color(border_c())
                    .child(Label::new("变更文件").text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c())
                        .id(ElementId::Name(format!("proj-diff-files-title-{}", ci).into())))
                    .child(Label::new(format!("{} 个文件", count)).text_xs().text_color(muted_fg_c())
                        .id(ElementId::Name(format!("proj-diff-files-count-{}", ci).into()))),
            )
            .child(
                div().p_1().max_h(px(112.)).overflow_y_scrollbar()
                    .child(v_flex().gap(px(2.)).children(file_rows)),
            );

        let selected_file = &files[sel];
        let split_content: AnyElement = if selected_file.rows.is_empty() {
            v_flex().id(ElementId::Name(format!("proj-diff-binary-{}", ci).into()))
                .w_full().h(px(120.)).items_center().justify_center()
                .child(Label::new("该文件无文本差异（二进制变更或空变更）").text_sm().text_color(muted_fg_c())
                    .id(ElementId::Name(format!("proj-diff-binary-text-{}", ci).into())))
                .into_any_element()
        } else {
            let old_content = selected_file.old_content.clone();
            let new_content = selected_file.new_content.clone();
            let mut left_rows = Vec::new();
            let mut right_rows = Vec::new();
            for (ri, r) in selected_file.rows.iter().enumerate() {
                left_rows.push(diff_cell_el(ci, sel, "old", ri, &r.old));
                right_rows.push(diff_cell_el(ci, sel, "new", ri, &r.new));
            }
            let old_header = h_flex()
                .w_full().justify_between().items_center().gap_2().px_3().py_2()
                .bg(soft_bg_c()).border_b_1().border_color(border_c())
                .child(
                    h_flex().gap_2().items_center().min_w(px(0.))
                        .child(Label::new("旧版本").text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c())
                            .id(ElementId::Name(format!("proj-diff-old-title-{}", ci).into())))
                        .child(Label::new(selected_file.old_name.clone()).text_xs().text_color(muted_fg_c())
                            .id(ElementId::Name(format!("proj-diff-old-name-{}", ci).into()))),
                )
                .child(
                    ghost_btn(ElementId::Name(format!("proj-diff-copy-old-{}", ci).into())).xsmall().label("复制").tooltip("复制旧版本内容")
                        .on_click(cx.listener(move |v, _, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(old_content.clone()));
                            v.status = "已复制旧版本内容".into();
                            cx.notify();
                        })),
                );
            let new_header = h_flex()
                .w_full().justify_between().items_center().gap_2().px_3().py_2()
                .bg(soft_bg_c()).border_b_1().border_color(border_c())
                .child(
                    h_flex().gap_2().items_center().min_w(px(0.))
                        .child(Label::new("新版本").text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c())
                            .id(ElementId::Name(format!("proj-diff-new-title-{}", ci).into())))
                        .child(Label::new(selected_file.new_name.clone()).text_xs().text_color(muted_fg_c())
                            .id(ElementId::Name(format!("proj-diff-new-name-{}", ci).into()))),
                )
                .child(
                    ghost_btn(ElementId::Name(format!("proj-diff-copy-new-{}", ci).into())).xsmall().label("复制").tooltip("复制新版本内容")
                        .on_click(cx.listener(move |v, _, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(new_content.clone()));
                            v.status = "已复制新版本内容".into();
                            cx.notify();
                        })),
                );
            h_flex()
                .id(ElementId::Name(format!("proj-split-panes-{}", ci).into()))
                .w_full().h(px(380.)).rounded(px(8.))
                .border_1().border_color(border_c()).bg(diff_context_c()).overflow_hidden()
                .child(
                    div().id(ElementId::Name(format!("proj-diff-left-{}", ci).into()))
                        .flex_1().min_w(px(0.)).h_full().flex().flex_col()
                        .border_r_1().border_color(border_c())
                        .child(old_header)
                        .child(div().id(ElementId::Name(format!("proj-diff-old-lines-{}", ci).into()))
                            .flex_1().min_h(px(0.)).overflow_y_scrollbar().children(left_rows)),
                )
                .child(
                    div().id(ElementId::Name(format!("proj-diff-right-{}", ci).into()))
                        .flex_1().min_w(px(0.)).h_full().flex().flex_col()
                        .child(new_header)
                        .child(div().id(ElementId::Name(format!("proj-diff-new-lines-{}", ci).into()))
                            .flex_1().min_h(px(0.)).overflow_y_scrollbar().children(right_rows)),
                )
                .into_any_element()
        };

        v_flex()
            .id(ElementId::Name(format!("proj-split-diff-{}", ci).into()))
            .w_full().gap_2()
            .child(file_list)
            .child(split_content)
            .into_any_element()
    }

    pub fn render_project_modals(&self, this: gpui_kit::Entity<Self>, cx: &App) -> AnyElement {
        if self.form_open {
            self.render_form_modal(&this, cx)
        } else if let Some(id) = self.confirm_delete.clone() {
            self.render_delete_modal(&id, &this)
        } else {
            div().into_any_element()
        }
    }

    fn render_form_modal(&self, this: &gpui_kit::Entity<Self>, cx: &App) -> AnyElement {
        let is_edit = !self.form_id.is_empty();
        let title = if is_edit && self.form_from_detail {
            "✏️ 编辑项目"
        } else if is_edit {
            "编辑项目"
        } else {
            "添加项目"
        };

        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_save = this.clone();
        let h_repo1_clear = this.clone();
        let h_repo2_clear = this.clone();
        let h_color = this.clone();

        let header = h_flex()
            .w_full().justify_between().items_center()
            .px(px(24.)).py(px(20.))
            .border_b_1().border_color(border_c())
            .child(Label::new(title).text_lg().text_color(text_c()).id("project-form-title"))
            .child(
                ghost_btn("proj-form-close").xsmall().label("×")
                    .on_click(move |_, _, app| {
                        let _ = h_close.update(app, |v, cx| {
                            v.form_open = false;
                            v.form_saving = false;
                            cx.notify();
                        });
                    }),
            );

        // 任意色 ColorPicker：实时预览色块 + 任意 #RRGGBB 手输 + 8 套预设色块
        // （对齐原版 ColorPicker.vue 行为；手输非法值实时提示并阻止保存）
        let preview_hex = parse_hex_opt(&self.form_color);
        let mut preview_sw = div()
            .id("proj-color-preview-swatch")
            .w(px(26.)).h(px(26.)).flex_shrink_0().rounded(px(6.))
            .border_1().border_color(if self.form_color_error.is_empty() { border_c() } else { sem_c(0xf87171) });
        if let Some(hx) = preview_hex {
            preview_sw = preview_sw.bg(color(hx));
        } else {
            preview_sw = preview_sw.bg(soft_bg_c());
        }

        let mut palette = h_flex().gap(px(4.)).flex_wrap().w_full();
        for (i, hex) in PRESET_COLORS.iter().enumerate() {
            let hx = hex.to_string();
            let selected = normalize_hex_color(&self.form_color)
                .map(|c| c.eq_ignore_ascii_case(hex))
                .unwrap_or(false);
            let mut sw = div()
                .id(ElementId::Name(format!("proj-color-{}", i).into()))
                .w(px(22.)).h(px(22.)).rounded(px(4.)).bg(color(parse_hex(hex)))
                .border_1().border_color(border_c());
            if selected {
                sw = sw.border_2().border_color(primary_c());
            }
            let h_color_clone = h_color.clone();
            palette = palette.child(
                sw.on_click(move |_, _, app| {
                    let hx = hx.clone();
                    let _ = h_color_clone.update(app, |v, cx| v.set_color_from_picker(&hx, cx));
                }),
            );
        }
        let color_valid = self.form_color_error.is_empty();
        let color_text = if color_valid {
            format!("当前颜色 {}", normalize_hex_color(&self.form_color).unwrap_or_else(|| self.form_color.clone()))
        } else {
            self.form_color_error.clone()
        };
        let color_picker = v_flex().w(px(176.)).flex_shrink_0().gap(px(6.))
            .child(Label::new("项目颜色").text_xs().text_color(text_c()).id("project-form-color-label"))
            .child(
                h_flex().id("proj-color-current").gap_2().items_center().px_2().py_1().rounded(px(8.))
                    .border_1().border_color(if color_valid { border_c() } else { sem_c(0xf87171) })
                    .bg(soft_bg_c())
                    .child(preview_sw)
                    .child(Input::new(&self.form_color_input).id("proj-color-hex-input").w(px(112.))),
            )
            .child(
                Label::new(color_text).text_xs()
                    .text_color(if color_valid { muted_fg_c() } else { sem_c(0xf87171) })
                    .id(if color_valid { "project-form-color-preview" } else { "project-form-color-error" }),
            )
            .child(palette);

        let row_name_color = h_flex().gap_4().items_start()
            .child(
                v_flex().flex_1().gap(px(6.))
                    .child(Label::new("项目名称 *").text_xs().text_color(muted_fg_c()).id("project-form-name-label"))
                    .child(Input::new(&self.form_name).id("project-form-name").w_full()),
            )
            .child(color_picker);

        let desc_field = v_flex().gap(px(6.))
            .child(Label::new("项目描述").text_xs().text_color(muted_fg_c()).id("project-form-desc-label"))
            .child(
                div().id("project-form-desc-wrap").child(
                    Textarea::new(&self.form_desc).w_full().h(px(68.)),
                ),
            );

        let category_field = v_flex().gap(px(6.))
            .child(Label::new("项目分类").text_xs().text_color(muted_fg_c()).id("project-form-category-label"))
            .child(self.d_form_category.element("project-form-category", 592.));

        let fieldset_bg = soft_bg_c();
        let git_urls_panel = v_flex()
            .w_full().gap(px(12.)).p(px(16.)).rounded(px(12.))
            .border_1().border_color(border_c()).bg(fieldset_bg)
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_LINK, 16., text_c()))
                    .child(Label::new("Git 远程仓库地址").text_sm().text_color(text_c()).id("project-form-giturls-title")),
            )
            .child(Input::new(&self.form_url1).id("project-form-url1").w_full())
            .child(Input::new(&self.form_url2).id("project-form-url2").w_full());

        let repo1_panel = v_flex()
            .w_full().gap(px(10.)).p(px(16.)).rounded(px(12.))
            .border_1().border_color(border_c()).bg(fieldset_bg)
            .child(
                h_flex().gap_2().items_center()
                    .child(Icon::new(IconName::Folder).size(px(16.)).text_color(text_c()))
                    .child(
                        h_flex().gap_1().items_baseline()
                            .child(Label::new("关联本地 Git 仓库").text_sm().text_color(text_c()).id("project-form-repo1-title"))
                            .child(Label::new("（仓库 1）").text_xs().text_color(muted_fg_c()).id("project-form-repo1-subtitle")),
                    ),
            )
            .child(self.d_form_repo1.element("project-form-repo1", 560.))
            .when(self.managed_repos.is_empty(), |q| q.child(
                Label::new("暂无已管理的 Git 仓库，可先到「Git 仓库」页添加").text_xs().text_color(muted_fg_c())
                    .id("project-form-repo1-hint"),
            ))
            .when(!self.form_repo_path.is_empty(), |q| q.child(
                h_flex().id("project-form-repo1-selected").gap_2().items_center().px_3().py_2().rounded(px(10.))
                    .bg(primary_tint(0.10)).border_1().border_color(primary_c())
                    .child(svg_icon(ICON_GITHUB, 14., accent_fg_c()))
                    .child(Label::new(repo_basename(&self.form_repo_path)).text_sm().text_color(accent_fg_c()).flex_1()
                        .id("project-form-repo1-name"))
                    .child(
                        ghost_btn("project-form-repo1-clear").xsmall().label("×").tooltip("移除")
                            .on_click(move |_, _, app| {
                                let _ = h_repo1_clear.update(app, |v, cx| v.clear_repo(1, cx));
                            }),
                    ),
            ));

        let repo2_panel = v_flex()
            .w_full().gap(px(10.)).p(px(16.)).rounded(px(12.))
            .border_1().border_color(tinted(primary_hex(), 0.25)).bg(fieldset_bg)
            .child(
                h_flex().gap_2().items_center()
                    .child(Icon::new(IconName::Folder).size(px(16.)).text_color(text_c()))
                    .child(
                        h_flex().gap_1().items_baseline()
                            .child(Label::new("关联本地 Git 仓库").text_sm().text_color(text_c()).id("project-form-repo2-title"))
                            .child(Label::new("（仓库 2 / 后端）").text_xs().text_color(muted_fg_c()).id("project-form-repo2-subtitle")),
                    ),
            )
            .child(Label::new("可选 — 适用于前后端分离项目").text_xs().text_color(muted_fg_c()).id("project-form-repo2-hint"))
            .child(self.d_form_repo2.element("project-form-repo2", 560.))
            .when(!self.form_repo_path2.is_empty(), |q| q.child(
                h_flex().id("project-form-repo2-selected").gap_2().items_center().px_3().py_2().rounded(px(10.))
                    .bg(primary_tint(0.10)).border_1().border_color(primary_c())
                    .child(svg_icon(ICON_GITHUB, 14., accent_fg_c()))
                    .child(Label::new(repo_basename(&self.form_repo_path2)).text_sm().text_color(accent_fg_c()).flex_1()
                        .id("project-form-repo2-name"))
                    .child(
                        ghost_btn("project-form-repo2-clear").xsmall().label("×").tooltip("移除")
                            .on_click(move |_, _, app| {
                                let _ = h_repo2_clear.update(app, |v, cx| v.clear_repo(2, cx));
                            }),
                    ),
            ));

        let branch1_field = v_flex().gap(px(6.))
            .child(
                h_flex().gap_1().items_center()
                    .child(svg_icon(ICON_GIT_BRANCH, 14., muted_fg_c()))
                    .child(Label::new("选择分支（仓库 1）").text_xs().text_color(text_c()).id("project-form-branch1-label")),
            )
            .child(
                h_flex().gap_2().items_center()
                    .child(self.d_form_branch1.element("project-form-branch1", 480.))
                    .when(self.branches1_loading, |q| q.child(
                        Label::new("加载中...").text_xs().text_color(muted_fg_c()).id("project-form-branch1-loading"),
                    )),
            );

        let branch2_field = v_flex().gap(px(6.))
            .child(
                h_flex().gap_1().items_center()
                    .child(svg_icon(ICON_GIT_BRANCH, 14., muted_fg_c()))
                    .child(Label::new("选择分支（仓库 2）").text_xs().text_color(text_c()).id("project-form-branch2-label")),
            )
            .child(
                h_flex().gap_2().items_center()
                    .child(self.d_form_branch2.element("project-form-branch2", 480.))
                    .when(self.branches2_loading, |q| q.child(
                        Label::new("加载中...").text_xs().text_color(muted_fg_c()).id("project-form-branch2-loading"),
                    )),
            );

        let mut body = div()
            .id("project-form-body")
            .flex().flex_col().gap(px(16.))
            .px(px(24.)).py(px(24.))
            .max_h(px(540.)).overflow_y_scrollbar()
            .child(row_name_color)
            .child(desc_field)
            .child(category_field)
            .child(git_urls_panel)
            .child(repo1_panel)
            .when(!self.form_repo_path.trim().is_empty(), |q| q.child(branch1_field))
            .child(repo2_panel);
        if !self.form_repo_path2.trim().is_empty() {
            body = body.child(branch2_field);
        }
        if !self.form_error.is_empty() {
            body = body.child(
                Label::new(self.form_error.clone()).text_xs().text_color(sem_c(0xf87171)).id("project-form-error"),
            );
        }

        let save_label = if self.form_saving {
            "保存中…"
        } else if is_edit {
            "保存修改"
        } else {
            "创建项目"
        };
        let footer = h_flex()
            .w_full().justify_end().items_center().gap(px(12.))
            .px(px(24.)).py(px(16.))
            .border_t_1().border_color(border_c())
            .child(
                ghost_btn("proj-form-cancel").label("取消")
                    .on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| {
                            v.form_open = false;
                            v.form_saving = false;
                            cx.notify();
                        });
                    }),
            )
            .child(
                primary_btn("proj-form-save").label(save_label).disabled(self.form_saving)
                    .on_click(move |_, _, app| {
                        let _ = h_save.update(app, |v, cx| v.save_form(cx));
                    }),
            );

        let dialog = card("project-form-card")
            .w(px(640.))
            .p_0()
            .flex().flex_col()
            .max_h(px(760.))
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer);

        let _ = cx;
        div()
            .id("project-form-overlay")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(tinted(0x000000, 0.50))
            .occlude()
            .child(dialog)
            .into_any_element()
    }

    fn render_delete_modal(&self, id: &str, this: &gpui_kit::Entity<Self>) -> AnyElement {
        let name = self
            .rows
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "此项目".into());
        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_confirm = this.clone();
        let delete_id = id.to_string();

        let dialog = card("proj-del-modal")
            .w(px(420.))
            .p_0()
            .flex().flex_col()
            .overflow_hidden()
            .child(
                h_flex().w_full().justify_between().items_center().px(px(24.)).py(px(20.))
                    .border_b_1().border_color(border_c())
                    .child(Label::new("确认").text_lg().text_color(text_c()).id("proj-del-title"))
                    .child(
                        ghost_btn("proj-del-x").xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| {
                                    v.confirm_delete = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                h_flex().gap_3().items_start().px(px(24.)).py(px(24.))
                    .child(Icon::new(IconName::TriangleAlert).size(px(20.)).text_color(sem_c(0xf59e0b)))
                    .child(
                        Label::new(format!("确定要删除项目「{}」吗？此操作不可撤销。", name))
                            .text_sm().text_color(text_c()).id("proj-del-message"),
                    ),
            )
            .child(
                h_flex().w_full().justify_end().items_center().gap(px(12.))
                    .px(px(24.)).py(px(16.)).border_t_1().border_color(border_c())
                    .child(
                        ghost_btn("proj-del-cancel").label("取消")
                            .on_click(move |_, _, app| {
                                let _ = h_cancel.update(app, |v, cx| {
                                    v.confirm_delete = None;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        danger_solid_btn("proj-del-confirm").label("删除")
                            .on_click(move |_, _, app| {
                                let id = delete_id.clone();
                                let _ = h_confirm.update(app, |v, cx| v.delete_project(id.clone(), cx));
                            }),
                    ),
            );

        div()
            .id("proj-del-overlay")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(tinted(0x000000, 0.50))
            .occlude()
            .child(dialog)
            .into_any_element()
    }
}

fn diff_cell_el(ci: usize, sel: usize, side: &str, ri: usize, cell: &DiffCell) -> AnyElement {
    let (bg, fg) = match cell.kind {
        DiffCellKind::Context => (tinted(0x000000, 0.0), code_fg_c()),
        DiffCellKind::Remove => diff_del_c(),
        DiffCellKind::Add => diff_add_c(),
        DiffCellKind::Whitespace => (soft_bg_c(), code_muted_c()),
        DiffCellKind::Placeholder => {
            let bg = if is_light_mode() {
                tinted(active_theme().base_300, 0.35)
            } else {
                tinted(0xffffff, 0.02)
            };
            (bg, code_muted_c())
        }
    };
    let num = cell.line_num.map(|n| n.to_string()).unwrap_or_default();
    h_flex()
        .id(ElementId::Name(format!("proj-diff-{}-row-{}-{}-{}", side, ci, sel, ri).into()))
        .w_full().h(px(20.)).flex_shrink_0()
        .when(cell.kind != DiffCellKind::Context, |s| s.bg(bg))
        .child(
            div().w(px(40.)).h_full().flex_shrink_0().flex().items_center().justify_end().pr_1()
                .bg(soft_bg_c()).border_r_1().border_color(border_c())
                .child(Label::new(num).text_xs().text_color(code_muted_c())
                    .id(ElementId::Name(format!("proj-diff-{}-num-{}-{}-{}", side, ci, sel, ri).into()))),
        )
        .child(
            div().flex_1().min_w(px(0.)).h_full().flex().items_center().pl_2().overflow_hidden()
                .child(Label::new(cell.content.clone()).text_xs().text_color(fg).whitespace_nowrap()
                    .id(ElementId::Name(format!("proj-diff-{}-txt-{}-{}-{}", side, ci, sel, ri).into()))),
        )
        .into_any_element()
}

fn svg_icon(data: &'static [u8], size: f32, col: Hsla) -> Icon {
    Icon::default().data(data).size(px(size)).text_color(col)
}

fn repo_options(repos: &[ManagedRepo], current: &str) -> (Vec<String>, Vec<String>, usize) {
    let mut labels = vec!["— 从 Git 仓库管理中选择 —".to_string()];
    let mut paths = vec![String::new()];
    for r in repos {
        labels.push(format!("{} — {}", r.name, r.path));
        paths.push(r.path.clone());
    }
    if !current.trim().is_empty() && !paths.iter().any(|p| p == current) {
        labels.push(format!("当前仓库 — {}", current));
        paths.push(current.to_string());
    }
    let sel = paths.iter().position(|p| p == current).unwrap_or(0);
    (labels, paths, sel)
}

impl Render for ProjectView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_inputs.borrow().is_empty() {
            let items = std::mem::take(&mut *self.pending_inputs.borrow_mut());
            for (input, value) in items {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
        if !self.pending_textareas.borrow().is_empty() {
            let items = std::mem::take(&mut *self.pending_textareas.borrow_mut());
            for (input, value) in items {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
        if self.needs_dropdown_sync {
            self.sync_form_dropdowns(window, cx);
        }
        if self.needs_commit_filter_sync {
            self.sync_commit_filter(window, cx);
        }

        if let Some(pid) = self.detail_id.clone() {
            let project = self.rows.iter().find(|r| r.id == pid).cloned().unwrap_or_default();
            self.render_detail(project, cx)
        } else {
            self.render_list(cx)
        }
    }
}

pub fn parse_hex(hex: &str) -> u32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        u32::from_str_radix(s, 16).unwrap_or(0x6366f1)
    } else {
        0x6366f1
    }
}

#[cfg(test)]
mod project_crud_tests {
    use super::*;

    #[tokio::test]
    async fn project_and_todo_crud_persist_on_isolated_db() {
        use supertool_core::db::Database;
        use supertool_core::logic::CoreService;

        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lite-project-crud-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());

        let now = chrono::Utc::now().to_rfc3339();
        let mut row = ProjectRow {
            id: "proj_test_f13".into(),
            name: "F13 项目".into(),
            description: "对齐原版项目模块".into(),
            color: "#0ea5e9".into(),
            category: "backend".into(),
            archived: false,
            repo_path: "/tmp/repo-one".into(),
            repo_path2: "/tmp/repo-two".into(),
            branch: "main".into(),
            branch2: "dev".into(),
            git_url1: "https://example.test/one.git".into(),
            git_url2: "https://example.test/two.git".into(),
            git_repo_id: "gr_one".into(),
            git_repo_id2: "gr_two".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        // 新增（真实 core 落库，包含 gitRepoId / gitRepoId2 / 分类 / 两套仓库与分支）
        core.add_project(row.to_core_params()).await.unwrap();
        let projects = core.get_all_projects(false).await.unwrap();
        let saved = ProjectRow::from_value(&projects.as_array().unwrap()[0]);
        assert_eq!(saved.name, "F13 项目");
        assert_eq!(saved.category, "backend");
        assert_eq!(saved.color, "#0ea5e9");
        assert_eq!(saved.repo_path, "/tmp/repo-one");
        assert_eq!(saved.repo_path2, "/tmp/repo-two");
        assert_eq!(saved.branch, "main");
        assert_eq!(saved.branch2, "dev");
        assert_eq!(saved.git_repo_id, "gr_one");
        assert_eq!(saved.git_repo_id2, "gr_two");
        assert_eq!(saved.git_url1, "https://example.test/one.git");
        assert_eq!(saved.git_url2, "https://example.test/two.git");

        // 编辑
        row.name = "F13 项目（已编辑）".into();
        row.category = "infrastructure".into();
        row.branch2 = "release".into();
        row.git_repo_id2 = "gr_two_new".into();
        row.color = "#12AB34".into();
        row.updated_at = chrono::Utc::now().to_rfc3339();
        core.update_project(row.to_core_params()).await.unwrap();
        let projects = core.get_all_projects(false).await.unwrap();
        let saved = ProjectRow::from_value(&projects.as_array().unwrap()[0]);
        assert_eq!(saved.name, "F13 项目（已编辑）");
        assert_eq!(saved.category, "infrastructure");
        assert_eq!(saved.branch2, "release");
        assert_eq!(saved.git_repo_id2, "gr_two_new");
        // 任意色 ColorPicker 保存：真实写入 projects.color 并回读一致
        assert_eq!(saved.color, "#12AB34");

        // 归档
        row.archived = true;
        row.updated_at = chrono::Utc::now().to_rfc3339();
        core.update_project(row.to_core_params()).await.unwrap();
        assert_eq!(core.get_all_projects(true).await.unwrap().as_array().unwrap().len(), 0);
        assert_eq!(core.get_all_projects(false).await.unwrap().as_array().unwrap()[0]["archived"], true);
        row.archived = false;
        row.updated_at = chrono::Utc::now().to_rfc3339();
        core.update_project(row.to_core_params()).await.unwrap();
        assert_eq!(core.get_all_projects(true).await.unwrap().as_array().unwrap().len(), 1);

        // 项目任务新增/完成/恢复/删除 + 详情接口返回 dueDate/completedAt
        let todo = core.add_todo(json!({
            "text": "项目详情任务", "priority": "high", "completed": false,
            "dueDate": "2026-12-31", "description": "", "tag": "默认", "projectId": row.id,
        })).await.unwrap();
        let tid = todo["id"].as_str().unwrap().to_string();
        let todos = core.get_project_todos(&row.id).await.unwrap();
        let arr = todos.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["dueDate"], "2026-12-31");
        let st = core.get_project_stats(&row.id).await.unwrap();
        assert_eq!(st["total"], 1);
        assert_eq!(st["completed"], 0);
        core.update_todo(json!({"id": tid, "completed": true})).await.unwrap();
        let todos = core.get_project_todos(&row.id).await.unwrap();
        assert_eq!(todos.as_array().unwrap()[0]["completed"], true);
        assert!(todos.as_array().unwrap()[0]["completedAt"].as_str().map(|s| !s.is_empty()).unwrap_or(false));
        let st = core.get_project_stats(&row.id).await.unwrap();
        assert_eq!(st["completed"], 1);
        core.delete_todo(&tid).await.unwrap();
        assert_eq!(core.get_project_todos(&row.id).await.unwrap().as_array().unwrap().len(), 0);

        // 删除项目级联删除任务
        core.add_todo(json!({"text": "级联任务", "projectId": row.id})).await.unwrap();
        core.delete_project(&row.id).await.unwrap();
        assert_eq!(core.get_all_projects(false).await.unwrap().as_array().unwrap().len(), 0);
        assert_eq!(core.get_all_todos().await.unwrap().as_array().unwrap().len(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn git_cmd(dir: &std::path::Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("spawn git");
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
    }

    #[tokio::test]
    async fn project_git_split_diff_parses_real_temp_repo_commit() {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let repo = std::env::temp_dir().join(format!("lite-project-git-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&repo).unwrap();
        git_cmd(&repo, &["init", "-q"]);
        git_cmd(&repo, &["config", "user.name", "G10 Tester"]);
        git_cmd(&repo, &["config", "user.email", "g10@example.test"]);
        git_cmd(&repo, &["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.join("app.txt"), "line one\nold line two\nline three\n").unwrap();
        git_cmd(&repo, &["add", "app.txt"]);
        git_cmd(&repo, &["commit", "-q", "-m", "initial commit"]);
        std::fs::write(repo.join("app.txt"), "line one\nnew line two\nline three\nadded line four\n").unwrap();
        std::fs::write(repo.join("notes.md"), "hello diff\n").unwrap();
        git_cmd(&repo, &["add", "app.txt", "notes.md"]);
        git_cmd(&repo, &["commit", "-q", "-m", "change app and add notes"]);

        let detail = supertool_core::logic::git::git_commit_diff(
            repo.to_str().unwrap(),
            "HEAD",
        )
        .await
        .unwrap();
        let diff = detail.get("diff").and_then(|v| v.as_str()).unwrap_or_default();
        let files = parse_split_diff(diff);
        assert_eq!(files.len(), 2, "真实提交应按文件分组为 2 个文件");
        let app = files.iter().find(|f| f.path == "app.txt").expect("app.txt diff");
        assert_eq!(app.status, DiffFileStatus::Modified);
        assert_eq!(app.additions, 2);
        assert_eq!(app.deletions, 1);
        assert_eq!(app.old_content, "line one\nold line two\nline three");
        assert_eq!(app.new_content, "line one\nnew line two\nline three\nadded line four");
        assert!(app.rows.iter().any(|r| r.old.kind == DiffCellKind::Remove && r.old.content == "old line two"));
        assert!(app.rows.iter().any(|r| r.new.kind == DiffCellKind::Add && r.new.content == "new line two"));
        assert!(app.rows.iter().any(|r| r.new.kind == DiffCellKind::Add && r.new.content == "added line four"));
        let notes = files.iter().find(|f| f.path == "notes.md").expect("notes.md diff");
        assert_eq!(notes.status, DiffFileStatus::Added);
        assert_eq!(notes.additions, 1);
        assert_eq!(notes.old_name, "/dev/null");
        assert!(notes.rows.iter().any(|r| r.new.kind == DiffCellKind::Add && r.new.content == "hello diff"));
        let _ = std::fs::remove_dir_all(&repo);
    }
}
