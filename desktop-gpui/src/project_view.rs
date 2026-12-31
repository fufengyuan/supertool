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
    ARCHIVE_LABELS, ArchiveFilter, CATEGORY_FILTER_LABELS, CommitRow, FORM_CATEGORY_LABELS,
    FORM_CATEGORY_VALUES, PRESET_COLORS, ProjectRow, ProjectStats, ProjectTodo, archive_from_index,
    category_filter_value, category_label, completed_priority_color_hex, filter_projects,
    format_detail_date, format_full_date, format_progress, format_short_date, form_category_index,
    parse_branch_names, parse_git_commits, parse_project_todos, priority_color_hex, priority_label,
    repo_basename, short_hash, split_project_todos, validate_project_form,
};
use super::ui_style::{
    border_c, card, color, danger_btn, muted_c, page_bg, primary_btn, primary_c,
    primary_hex, secondary_btn, surface_alt_c, text_c, tinted,
};

const ICON_CALENDAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-calendar"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M4 7a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12z"/><path d="M16 3v4"/><path d="M8 3v4"/><path d="M4 11h16"/></svg>"#;
const ICON_PENCIL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-pencil"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4"/><path d="M13.5 6.5l4 4"/></svg>"#;
const ICON_CHEVRON_LEFT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-chevron-left"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M15 6l-6 6l6 6"/></svg>"#;
const ICON_CHEVRON_RIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-chevron-right"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M9 6l6 6l-6 6"/></svg>"#;
const ICON_GIT_COMMIT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-git-commit"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M12 12m-3 0a3 3 0 1 0 6 0a3 3 0 1 0 -6 0"/><path d="M12 3l0 6"/><path d="M12 15l0 6"/></svg>"#;
const ICON_GITHUB: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-brand-github"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M9 19c-4.3 1.4 -4.3 -2.5 -6 -3m12 5v-3.5c0 -1 .1 -1.4 -.5 -2c2.8 -.3 5.5 -1.4 5.5 -6a4.6 4.6 0 0 0 -1.3 -3.2a4.2 4.2 0 0 0 -.1 -3.2s-1.1 -.3 -3.5 1.3a12.3 12.3 0 0 0 -6.2 0c-2.4 -1.6 -3.5 -1.3 -3.5 -1.3a4.2 4.2 0 0 0 -.1 3.2a4.6 4.6 0 0 0 -1.3 3.2c0 4.6 2.7 5.7 5.5 6c-.6 .6 -.6 1.2 -.5 2v3.5"/></svg>"#;
const ICON_GIT_BRANCH: &[u8] = include_bytes!("../assets/icons/git-branch.svg");
const ICON_LINK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-link"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M9 15l6 -6"/><path d="M11 6l.463 -.536a5 5 0 0 1 7.071 7.072l-.534 .464"/><path d="M13 18l-.397 .534a5.068 5.068 0 0 1 -7.127 0a4.972 4.972 0 0 1 0 -7.071l.524 -.463"/></svg>"#;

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

    pub fn reload(&mut self, cx: &mut Context<Self>) {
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
        self.form_color = row.color.clone();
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
                            this.reload(cx);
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
                    this.reload(cx);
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
                    this.reload(cx);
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
            self.reload(cx);
            return;
        }
        self.detail_id = Some(id.clone());
        self.detail_tab = self.pending_detail_tab.take().unwrap_or(DetailTab::Active);
        self.expanded_commit = None;
        self.commit_detail.clear();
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
        self.reload(cx);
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
            cx.notify();
            return;
        }
        self.expanded_commit = Some(key);
        self.commit_detail = "正在加载提交详情…".into();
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
                    this.commit_detail = match res {
                        Ok(v) => {
                            let diff = v.get("diff").and_then(Value::as_str).unwrap_or_default();
                            let files = v.get("files").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                            let files = if files == 0 {
                                diff.lines().filter(|l| l.starts_with("diff --git")).count()
                            } else {
                                files
                            };
                            if diff.is_empty() {
                                "该提交无文本差异（可能为空提交或二进制变更）".into()
                            } else {
                                format!("{} 个文件变更\n{}", files, diff)
                            }
                        }
                        Err(e) => format!("加载提交详情失败: {}", e),
                    };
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
                        this.reload(cx);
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
                        this.reload(cx);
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
                        this.reload(cx);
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
                    .child(Label::new("项目").text_xs().text_color(muted_c()).id("project-eyebrow"))
                    .child(Label::new("项目列表").text_xl().text_color(text_c()).id("project-title"))
                    .child(Label::new("项目进度、任务与投入统计").text_sm().text_color(muted_c()).id("project-subtitle")),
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
                            .prefix(Icon::new(IconName::Search).size(px(16.)).text_color(muted_c())),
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
                empty = empty.child(Icon::new(IconName::Folder).size(px(56.)).text_color(tinted(0x8b99ad, 0.55)));
            }
            empty = empty
                .child(Label::new(filtered_empty_text).text_base().text_color(muted_c()).id("project-empty-text"))
                .child(Label::new(empty_subtext).text_xs().text_color(muted_c()).id("project-empty-sub"));
            if !self.loading && !has_search && category_all {
                empty = empty.child(
                    h_flex().gap_3().items_center().justify_center().mt(px(4.))
                        .child(
                            h_flex().gap(px(6.)).items_center()
                                .child(div().px(px(6.)).py(px(2.)).rounded(px(4.)).bg(surface_alt_c()).border_1().border_color(border_c())
                                    .child(Label::new("Enter").text_xs().text_color(muted_c()).id("project-hint-enter-key")))
                                .child(Label::new("创建项目").text_xs().text_color(muted_c()).id("project-hint-enter-text")),
                        )
                        .child(
                            h_flex().gap(px(6.)).items_center()
                                .child(div().px(px(6.)).py(px(2.)).rounded(px(4.)).bg(surface_alt_c()).border_1().border_color(border_c())
                                    .child(Label::new("Esc").text_xs().text_color(muted_c()).id("project-hint-esc-key")))
                                .child(Label::new("关闭弹窗").text_xs().text_color(muted_c()).id("project-hint-esc-text")),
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

        root.child(Label::new(status).text_xs().text_color(muted_c()).id("project-status"))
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
                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(primary_hex(), 0.14))
                    .child(Label::new(category_label(&p.category)).text_xs().text_color(primary_c()).id(ElementId::Name(format!("proj-cat-{}", i).into()))),
            ))
            .when(p.archived, |q| q.child(
                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(0xf59e0b, 0.16))
                    .child(Label::new("已归档").text_xs().text_color(color(0xf59e0b)).id(ElementId::Name(format!("proj-archived-{}", i).into()))),
            ));

        let meta = h_flex().gap_4().flex_wrap()
            .when(!p.created_at.is_empty(), |q| q.child(
                h_flex().gap(px(4.)).items_center()
                    .child(svg_icon(ICON_CALENDAR, 13., muted_c()))
                    .child(Label::new(format!("创建于 {}", format_short_date(&p.created_at))).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-created-{}", i).into()))),
            ))
            .when(!p.updated_at.is_empty(), |q| q.child(
                h_flex().gap(px(4.)).items_center()
                    .child(svg_icon(ICON_PENCIL, 12., muted_c()))
                    .child(Label::new(format!("更新于 {}", format_short_date(&p.updated_at))).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-updated-{}", i).into()))),
            ));

        let git_block = v_flex().gap(px(4.))
            .when(!p.repo_path.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Folder).size(px(13.)).text_color(muted_c()))
                    .child(Label::new(repo_basename(&p.repo_path)).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-repo1-name-{}", i).into())))
                    .when(!p.branch.is_empty(), |r| r.child(
                        div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(primary_hex(), 0.16))
                            .child(Label::new(p.branch.clone()).text_xs().text_color(primary_c())
                                .id(ElementId::Name(format!("proj-branch1-{}", i).into()))),
                    )),
            ))
            .when(!p.repo_path2.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Folder).size(px(13.)).text_color(muted_c()))
                    .child(Label::new(repo_basename(&p.repo_path2)).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-repo2-name-{}", i).into())))
                    .when(!p.branch2.is_empty(), |r| r.child(
                        div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(primary_hex(), 0.16))
                            .child(Label::new(p.branch2.clone()).text_xs().text_color(primary_c())
                                .id(ElementId::Name(format!("proj-branch2-{}", i).into()))),
                    )),
            ))
            .when(!p.git_url1.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Globe).size(px(13.)).text_color(muted_c()))
                    .child(Label::new(p.git_url1.clone()).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-url1-{}", i).into()))),
            ))
            .when(!p.git_url2.is_empty(), |q| q.child(
                h_flex().gap(px(6.)).items_center()
                    .child(Icon::new(IconName::Globe).size(px(13.)).text_color(muted_c()))
                    .child(Label::new(p.git_url2.clone()).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-url2-{}", i).into()))),
            ));

        let left = h_flex().flex_1().min_w(px(0.)).items_start().gap_3()
            .child(div().id(ElementId::Name(format!("proj-dot-{}", i).into())).w(px(12.)).h(px(12.)).mt(px(6.)).rounded_full().bg(pcolor))
            .child(
                v_flex().id(ElementId::Name(format!("proj-info-{}", i).into())).flex_1().min_w(px(0.)).gap_2()
                    .child(badges)
                    .when(!p.description.is_empty(), |q| q.child(
                        Label::new(p.description.clone()).text_sm().text_color(muted_c())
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
                    .child(Label::new(val).text_lg().text_color(color(c))
                        .id(ElementId::Name(format!("proj-rstat-val-{}-{}", i, j).into())))
                    .child(Label::new(lbl).text_xs().text_color(muted_c())
                        .id(ElementId::Name(format!("proj-rstat-lbl-{}-{}", i, j).into())))
            }));

        let right = v_flex().w(px(220.)).flex_shrink_0().flex().flex_col().gap_3().justify_between()
            .child(
                v_flex().w_full().gap_2()
                    .child(stats_block)
                    .child(
                        h_flex().gap_2().items_center().w_full()
                            .child(
                                div().flex_1().min_w(px(100.)).h(px(8.)).rounded_full().bg(tinted(0xffffff, 0.08))
                                    .child(div().h_full().w(relative(progress_frac)).rounded_full().bg(pcolor)),
                            )
                            .child(Label::new(format_progress(st.progress)).text_sm().text_color(text_c())
                                .id(ElementId::Name(format!("proj-progress-{}", i).into()))),
                    ),
            )
            .child(
                h_flex().id(ElementId::Name(format!("proj-actions-{}", i).into())).gap_1().items_center().justify_end().w_full()
                    .child(
                        Button::new(ElementId::Name(format!("proj-archive-{}", i).into()))
                            .ghost().xsmall().label(if p.archived { "取消归档" } else { "归档" })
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
                Button::new("proj-back").ghost().xsmall()
                    .icon(svg_icon(ICON_CHEVRON_LEFT, 16., primary_c()))
                    .label("项目")
                    .text_color(primary_c())
                    .on_click(cx.listener(|v, _, _, cx| v.back_to_list(cx))),
            )
            .child(Label::new("›").text_color(muted_c()).id("proj-crumb-sep"))
            .child(Label::new(project.name.clone()).text_color(muted_c()).id("proj-crumb-name"));

        let detail_header = card("proj-detail-header").flex().flex_col().gap_3()
            .child(
                h_flex().items_start().gap_3()
                    .child(div().id("proj-detail-dot").w(px(16.)).h(px(16.)).mt(px(4.)).rounded_full().bg(pcolor))
                    .child(
                        v_flex().flex_1().min_w(px(0.)).gap_2()
                            .child(Label::new(project.name.clone()).text_xl().text_color(text_c()).id("proj-detail-name"))
                            .when(!project.description.is_empty(), |q| q.child(
                                Label::new(project.description.clone()).text_sm().text_color(muted_c()).id("proj-detail-desc"),
                            ))
                            .child(
                                h_flex().gap_3().items_center()
                                    .when(!project.category.is_empty(), |q| q.child(
                                        div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(0xffffff, 0.06)).border_1().border_color(border_c())
                                            .child(Label::new(category_label(&project.category)).text_xs().text_color(muted_c()).id("proj-detail-cat")),
                                    ))
                                    .when(!project.created_at.is_empty(), |q| q.child(
                                        h_flex().gap_1().items_center()
                                            .child(svg_icon(ICON_CALENDAR, 14., muted_c()))
                                            .child(Label::new(format_detail_date(&project.created_at)).text_xs().text_color(muted_c())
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
                                    .child(Label::new(val).text_xl().text_color(color(c))
                                        .id(ElementId::Name(format!("proj-stat-val-{}", i).into())))
                                    .child(Label::new(label).text_xs().text_color(muted_c())
                                        .id(ElementId::Name(format!("proj-stat-lbl-{}", i).into())))
                            })),
                    )
                    .child(
                        h_flex().gap_3().items_center()
                            .child(
                                div().flex_1().h(px(12.)).rounded_full().bg(tinted(0xffffff, 0.08)).overflow_hidden()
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
        let mut tabs = h_flex().id("proj-detail-tabs").w_full().gap_1().p_1().rounded(px(10.)).bg(tinted(0xffffff, 0.04));
        for (i, (t, lbl)) in tab_types.into_iter().zip(tab_labels.into_iter()).enumerate() {
            let selected = tab == t;
            let id = ElementId::Name(format!("proj-tab-{}", i).into());
            let btn = match t {
                DetailTab::Active => Button::new(id).ghost().w_full().icon(Icon::new(IconName::File)).label(lbl),
                DetailTab::Completed => Button::new(id).ghost().w_full().icon(Icon::new(IconName::CircleCheck)).label(lbl),
                DetailTab::Git => Button::new(id).ghost().w_full().label(lbl),
            };
            let btn = if selected {
                btn.bg(tinted(primary_hex(), 0.18)).text_color(primary_c())
            } else {
                btn.text_color(muted_c())
            };
            tabs = tabs.child(
                div().flex_1().child(
                    btn.on_click(cx.listener(move |v, _, _, cx| {
                        v.detail_tab = t;
                        cx.notify();
                    })),
                ),
            );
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
                            .child(Icon::new(IconName::FileText).size(px(32.)).text_color(tinted(0x8b99ad, 0.55)))
                            .child(Label::new("暂无进行中的任务").text_sm().text_color(muted_c()).id("proj-task-active-empty-text")),
                    );
                } else {
                    let rows_el: Vec<AnyElement> = active.iter().enumerate().map(|(i, t)| {
                        let tid_toggle = t.id.clone();
                        let tid_del = t.id.clone();
                        let pc = priority_color_hex(&t.priority);
                        h_flex().id(ElementId::Name(format!("proj-task-row-{}", i).into()))
                            .gap_3().items_center().px_3().py_3().rounded(px(8.)).bg(tinted(0xffffff, 0.04))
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
                                    .child(svg_icon(ICON_CALENDAR, 13., muted_c()))
                                    .child(Label::new(format_full_date(&t.due_date)).text_xs().text_color(muted_c())
                                        .id(ElementId::Name(format!("proj-task-due-{}", i).into()))),
                            ))
                            .child(
                                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(pc, 0.12))
                                    .child(Label::new(priority_label(&t.priority)).text_xs().text_color(color(pc))
                                        .id(ElementId::Name(format!("proj-task-prio-{}", i).into()))),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("proj-task-del-{}", i).into()))
                                    .ghost().xsmall().label("删除").tooltip("删除任务")
                                    .text_color(tinted(0xf87171, 0.85))
                                    .on_click(cx.listener(move |v, _, _, cx| v.delete_project_todo(tid_del.clone(), cx))),
                            )
                            .into_any_element()
                    }).collect();
                    list = list.child(v_flex().id("proj-task-list").gap_2().children(rows_el));
                }
                if st.total > 0 {
                    list = list.child(
                        h_flex().id("proj-task-progress").gap_3().items_center().p_3().rounded(px(8.)).bg(tinted(0xffffff, 0.04))
                            .child(
                                div().flex_1().h(px(8.)).rounded_full().bg(tinted(0xffffff, 0.08)).overflow_hidden()
                                    .child(div().h_full().w(relative(progress_frac)).rounded_full().bg(pcolor)),
                            )
                            .child(Label::new(format!("{} / {} 任务完成", st.completed, st.total)).text_xs().text_color(muted_c())
                                .id("proj-task-progress-text")),
                    );
                }
                list.into_any_element()
            }
            DetailTab::Completed => {
                if completed.is_empty() {
                    v_flex().id("proj-detail-completed").flex_1().py(px(40.)).items_center().gap_2()
                        .child(Icon::new(IconName::Search).size(px(28.)).text_color(tinted(0x8b99ad, 0.45)))
                        .child(Label::new("暂无已完成任务").text_sm().text_color(muted_c()).id("proj-done-empty-text"))
                        .into_any_element()
                } else {
                    let rows_el: Vec<AnyElement> = completed.iter().enumerate().map(|(i, t)| {
                        let tid_toggle = t.id.clone();
                        let tid_restore = t.id.clone();
                        let pc = completed_priority_color_hex(&t.priority);
                        h_flex().id(ElementId::Name(format!("proj-done-row-{}", i).into()))
                            .gap_3().items_center().p_3().rounded(px(8.)).bg(tinted(0xffffff, 0.04))
                            .child(
                                Checkbox::new(ElementId::Name(format!("proj-done-check-{}", i).into()))
                                    .checked(true)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_toggle).cloned() {
                                            v.toggle_project_todo(t, cx);
                                        }
                                    })),
                            )
                            .child(Label::new(t.text.clone()).text_sm().text_color(muted_c()).line_through().flex_1()
                                .id(ElementId::Name(format!("proj-done-text-{}", i).into())))
                            .when(!t.completed_at.is_empty(), |q| q.child(
                                h_flex().gap_1().items_center()
                                    .child(Icon::new(IconName::CircleCheck).size(px(13.)).text_color(color(0x10b981)))
                                    .child(Label::new(format_detail_date(&t.completed_at)).text_xs().text_color(color(0x10b981))
                                        .id(ElementId::Name(format!("proj-done-time-{}", i).into()))),
                            ))
                            .child(
                                div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(pc, 0.12))
                                    .child(Label::new(priority_label(&t.priority)).text_xs().text_color(color(pc))
                                        .id(ElementId::Name(format!("proj-done-prio-{}", i).into()))),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("proj-done-restore-{}", i).into()))
                                    .ghost().xsmall().icon(Icon::new(IconName::Undo)).label("恢复")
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
                .bg(tinted(0x10b981, 0.16)).text_color(color(0x10b981)).border_1().border_color(tinted(0x10b981, 0.4))
        } else {
            Button::new("proj-detail-archive").label("归档项目")
                .bg(tinted(0xf59e0b, 0.14)).text_color(color(0xf59e0b)).border_1().border_color(tinted(0xf59e0b, 0.4))
        };

        let actions = h_flex().id("proj-detail-actions").gap_3().mt_1()
            .child(
                Button::new("proj-detail-back2").ghost()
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
            .child(Label::new(status).text_xs().text_color(muted_c()).id("proj-detail-status"));
        let _ = &mut root;
        root.into_any_element()
    }

    fn render_git_tab(&self, project: &ProjectRow, cx: &mut Context<Self>) -> AnyElement {
        if !project.has_git_repos() {
            return v_flex().id("proj-detail-git-empty").flex_1().py(px(40.)).items_center().gap_3()
                .child(Label::new("📜").text_xl().text_color(muted_c()).id("proj-git-empty-icon"))
                .child(Label::new("此项目未配置 Git 仓库").text_sm().text_color(muted_c()).id("proj-git-empty-text"))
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
                    .bg(tinted(0xffffff, 0.04)).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                h_flex().gap_1().items_center()
                                    .child(Icon::new(IconName::Folder).size(px(14.)).text_color(text_c()))
                                    .child(Label::new("本地仓库 1").text_xs().text_color(text_c()).id("proj-repo1-label")),
                            )
                            .when(!project.branch.is_empty(), |q| q.child(
                                div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(primary_hex(), 0.18))
                                    .child(Label::new(project.branch.clone()).text_xs().text_color(primary_c()).id("proj-repo1-branch")),
                            )),
                    )
                    .child(Label::new(project.repo_path.clone()).text_xs().text_color(muted_c()).id("proj-repo1-path")),
            );
        }
        if !project.repo_path2.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-repo2-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(tinted(0xffffff, 0.04)).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                h_flex().gap_1().items_center()
                                    .child(Icon::new(IconName::Folder).size(px(14.)).text_color(text_c()))
                                    .child(Label::new("本地仓库 2").text_xs().text_color(text_c()).id("proj-repo2-label")),
                            )
                            .when(!project.branch2.is_empty(), |q| q.child(
                                div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(primary_hex(), 0.18))
                                    .child(Label::new(project.branch2.clone()).text_xs().text_color(primary_c()).id("proj-repo2-branch")),
                            )),
                    )
                    .child(Label::new(project.repo_path2.clone()).text_xs().text_color(muted_c()).id("proj-repo2-path")),
            );
        }
        if !project.git_url1.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-remote1-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(tinted(0xffffff, 0.04)).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().gap_1().items_center()
                            .child(Icon::new(IconName::Globe).size(px(14.)).text_color(text_c()))
                            .child(Label::new("远程仓库 1").text_xs().text_color(text_c()).id("proj-remote1-label")),
                    )
                    .child(Label::new(project.git_url1.clone()).text_xs().text_color(muted_c()).id("proj-remote1-url")),
            );
        }
        if !project.git_url2.is_empty() {
            repo_cards = repo_cards.child(
                div().id("proj-remote2-card").min_w(px(250.)).flex_1().p_3().rounded(px(8.))
                    .bg(tinted(0xffffff, 0.04)).border_l_4().border_color(pcolor)
                    .flex().flex_col().gap_1()
                    .child(
                        h_flex().gap_1().items_center()
                            .child(Icon::new(IconName::Globe).size(px(14.)).text_color(text_c()))
                            .child(Label::new("远程仓库 2").text_xs().text_color(text_c()).id("proj-remote2-label")),
                    )
                    .child(Label::new(project.git_url2.clone()).text_xs().text_color(muted_c()).id("proj-remote2-url")),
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
                                Button::new("proj-git-refresh").ghost().xsmall()
                                    .icon(Icon::new(IconName::RefreshCw)).label("刷新")
                                    .tooltip("刷新")
                                    .on_click(cx.listener(|v, _, _, cx| v.load_commits(cx))),
                            ),
                    ),
            );

        if local_repos == 0 {
            panel = panel.child(
                v_flex().id("proj-git-no-local").py(px(24.)).items_center().gap_2()
                    .child(Icon::new(IconName::Folder).size(px(24.)).text_color(tinted(0x8b99ad, 0.55)))
                    .child(Label::new("项目未配置本地仓库路径，无法拉取 Git 提交记录").text_sm().text_color(muted_c())
                        .id("proj-git-no-local-text")),
            );
        } else if self.commits_loading {
            panel = panel.child(
                v_flex().id("proj-git-loading").py(px(24.)).items_center().gap_2()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(Icon::new(IconName::RefreshCw).size(px(14.)).text_color(muted_c()))
                            .child(Label::new("加载中...").text_sm().text_color(muted_c()).id("proj-git-loading-text")),
                    ),
            );
        } else if filtered.is_empty() {
            panel = panel.child(
                v_flex().id("proj-git-empty").py(px(24.)).items_center().gap_2()
                    .child(svg_icon(ICON_GIT_COMMIT, 24., tinted(0x8b99ad, 0.55)))
                    .child(Label::new("暂无提交记录").text_sm().text_color(muted_c()).id("proj-git-empty-text")),
            );
        } else {
            let commit_els: Vec<AnyElement> = filtered.iter().enumerate().map(|(ci, c)| {
                let commit = (*c).clone();
                let key = format!("{}-{}", c.repo_key, c.hash);
                let is_open = self.expanded_commit.as_deref() == Some(&key);
                let mut row = v_flex().id(ElementId::Name(format!("proj-commit-{}", ci).into()))
                    .gap_1().p_3().rounded(px(8.)).bg(tinted(0xffffff, 0.04))
                    .border_l_4().border_color(primary_c())
                    .child(
                        h_flex().justify_between().items_center().gap_2()
                            .child(
                                h_flex().gap_2().items_center().min_w(px(0.))
                                    .child(
                                        div().id(ElementId::Name(format!("proj-commit-chev-{}", ci).into())).w(px(14.)).flex().justify_center()
                                            .child(if is_open {
                                                Label::new("▾").text_xs().text_color(tinted(0x8b99ad, 0.8))
                                                    .id(ElementId::Name(format!("proj-commit-chev-open-{}", ci).into()))
                                            } else {
                                                Label::new("▸").text_xs().text_color(tinted(0x8b99ad, 0.8))
                                                    .id(ElementId::Name(format!("proj-commit-chev-closed-{}", ci).into()))
                                            }),
                                    )
                                    .child(
                                        div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(primary_hex(), 0.12))
                                            .child(Label::new(c.repo.clone()).text_xs().text_color(primary_c())
                                                .id(ElementId::Name(format!("proj-commit-repo-{}", ci).into()))),
                                    )
                                    .child(Label::new(short_hash(&c.hash)).text_xs().text_color(muted_c())
                                        .id(ElementId::Name(format!("proj-commit-hash-{}", ci).into()))),
                            )
                            .child(Label::new(format_detail_date(&c.date)).text_xs().text_color(muted_c())
                                .id(ElementId::Name(format!("proj-commit-date-{}", ci).into()))),
                    )
                    .child(Label::new(c.author.clone()).text_xs().text_color(primary_c())
                        .id(ElementId::Name(format!("proj-commit-author-{}", ci).into())))
                    .child(Label::new(c.message.clone()).text_sm().text_color(text_c())
                        .id(ElementId::Name(format!("proj-commit-msg-{}", ci).into())));
                if is_open {
                    let lines: Vec<AnyElement> = self.commit_detail.lines().enumerate().map(|(li, line)| {
                        let col = if line.starts_with('+') && !line.starts_with("+++") {
                            color(0x10b981)
                        } else if line.starts_with('-') && !line.starts_with("---") {
                            color(0xf87171)
                        } else if line.starts_with("@@") {
                            color(0x5fc8f5)
                        } else {
                            color(0x9aa4b2)
                        };
                        Label::new(line.to_string()).text_xs().text_color(col)
                            .id(ElementId::Name(format!("proj-diff-line-{}-{}", ci, li).into()))
                            .into_any_element()
                    }).collect();
                    row = row.child(
                        div().id("proj-commit-diff").mt_1().pt_2().border_t_1().border_color(border_c())
                            .max_h(px(300.)).overflow_y_scroll().p_2().rounded(px(4.)).bg(surface_alt_c())
                            .child(v_flex().gap(px(1.)).children(lines)),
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
                Button::new("proj-form-close").ghost().xsmall().label("×")
                    .on_click(move |_, _, app| {
                        let _ = h_close.update(app, |v, cx| {
                            v.form_open = false;
                            v.form_saving = false;
                            cx.notify();
                        });
                    }),
            );

        // 项目颜色：当前色块 + 十六进制 + 8 套预设可点色板（替代不可用的系统原生 color input）
        let mut palette = h_flex().gap(px(4.)).flex_wrap().w(px(140.));
        for (i, hex) in PRESET_COLORS.iter().enumerate() {
            let hx = hex.to_string();
            let selected = self.form_color.eq_ignore_ascii_case(hex);
            let mut sw = div()
                .id(ElementId::Name(format!("proj-color-{}", i).into()))
                .w(px(22.)).h(px(22.)).rounded(px(4.)).bg(color(parse_hex(hex)))
                .border_1().border_color(border_c());
            if selected {
                sw = sw.border_2().border_color(color(0xffffff));
            }
            let h_color_clone = h_color.clone();
            palette = palette.child(
                sw.on_click(move |_, _, app| {
                    let hx = hx.clone();
                    let _ = h_color_clone.update(app, |v, cx| {
                        v.form_color = hx.clone();
                        cx.notify();
                    });
                }),
            );
        }
        let color_picker = v_flex().w(px(140.)).flex_shrink_0().gap(px(6.))
            .child(Label::new("项目颜色").text_xs().text_color(muted_c()).id("project-form-color-label"))
            .child(
                h_flex().id("proj-color-current").gap_2().items_center().px_2().py_1().rounded(px(8.))
                    .border_1().border_color(border_c()).bg(tinted(0xffffff, 0.04))
                    .child(div().w(px(24.)).h(px(24.)).rounded(px(5.)).bg(color(parse_hex(&self.form_color))))
                    .child(Label::new(self.form_color.clone()).text_xs().text_color(muted_c()).id("proj-color-hex")),
            )
            .child(palette);

        let row_name_color = h_flex().gap_4().items_start()
            .child(
                v_flex().flex_1().gap(px(6.))
                    .child(Label::new("项目名称 *").text_xs().text_color(muted_c()).id("project-form-name-label"))
                    .child(Input::new(&self.form_name).id("project-form-name").w_full()),
            )
            .child(color_picker);

        let desc_field = v_flex().gap(px(6.))
            .child(Label::new("项目描述").text_xs().text_color(muted_c()).id("project-form-desc-label"))
            .child(
                div().id("project-form-desc-wrap").child(
                    Textarea::new(&self.form_desc).w_full().h(px(68.)),
                ),
            );

        let category_field = v_flex().gap(px(6.))
            .child(Label::new("项目分类").text_xs().text_color(muted_c()).id("project-form-category-label"))
            .child(self.d_form_category.element("project-form-category", 592.));

        let fieldset_bg = tinted(0xffffff, 0.04);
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
                            .child(Label::new("（仓库 1）").text_xs().text_color(muted_c()).id("project-form-repo1-subtitle")),
                    ),
            )
            .child(self.d_form_repo1.element("project-form-repo1", 560.))
            .when(self.managed_repos.is_empty(), |q| q.child(
                Label::new("暂无已管理的 Git 仓库，可先到「Git 仓库」页添加").text_xs().text_color(tinted(0x8b99ad, 0.8))
                    .id("project-form-repo1-hint"),
            ))
            .when(!self.form_repo_path.is_empty(), |q| q.child(
                h_flex().id("project-form-repo1-selected").gap_2().items_center().px_3().py_2().rounded(px(10.))
                    .bg(tinted(primary_hex(), 0.10)).border_1().border_color(primary_c())
                    .child(svg_icon(ICON_GITHUB, 14., primary_c()))
                    .child(Label::new(repo_basename(&self.form_repo_path)).text_sm().text_color(primary_c()).flex_1()
                        .id("project-form-repo1-name"))
                    .child(
                        Button::new("project-form-repo1-clear").ghost().xsmall().label("×").tooltip("移除")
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
                            .child(Label::new("（仓库 2 / 后端）").text_xs().text_color(muted_c()).id("project-form-repo2-subtitle")),
                    ),
            )
            .child(Label::new("可选 — 适用于前后端分离项目").text_xs().text_color(muted_c()).id("project-form-repo2-hint"))
            .child(self.d_form_repo2.element("project-form-repo2", 560.))
            .when(!self.form_repo_path2.is_empty(), |q| q.child(
                h_flex().id("project-form-repo2-selected").gap_2().items_center().px_3().py_2().rounded(px(10.))
                    .bg(tinted(primary_hex(), 0.10)).border_1().border_color(primary_c())
                    .child(svg_icon(ICON_GITHUB, 14., primary_c()))
                    .child(Label::new(repo_basename(&self.form_repo_path2)).text_sm().text_color(primary_c()).flex_1()
                        .id("project-form-repo2-name"))
                    .child(
                        Button::new("project-form-repo2-clear").ghost().xsmall().label("×").tooltip("移除")
                            .on_click(move |_, _, app| {
                                let _ = h_repo2_clear.update(app, |v, cx| v.clear_repo(2, cx));
                            }),
                    ),
            ));

        let branch1_field = v_flex().gap(px(6.))
            .child(
                h_flex().gap_1().items_center()
                    .child(svg_icon(ICON_GIT_BRANCH, 14., muted_c()))
                    .child(Label::new("选择分支（仓库 1）").text_xs().text_color(text_c()).id("project-form-branch1-label")),
            )
            .child(
                h_flex().gap_2().items_center()
                    .child(self.d_form_branch1.element("project-form-branch1", 480.))
                    .when(self.branches1_loading, |q| q.child(
                        Label::new("加载中...").text_xs().text_color(muted_c()).id("project-form-branch1-loading"),
                    )),
            );

        let branch2_field = v_flex().gap(px(6.))
            .child(
                h_flex().gap_1().items_center()
                    .child(svg_icon(ICON_GIT_BRANCH, 14., muted_c()))
                    .child(Label::new("选择分支（仓库 2）").text_xs().text_color(text_c()).id("project-form-branch2-label")),
            )
            .child(
                h_flex().gap_2().items_center()
                    .child(self.d_form_branch2.element("project-form-branch2", 480.))
                    .when(self.branches2_loading, |q| q.child(
                        Label::new("加载中...").text_xs().text_color(muted_c()).id("project-form-branch2-loading"),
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
                Label::new(self.form_error.clone()).text_xs().text_color(color(0xf87171)).id("project-form-error"),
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
                Button::new("proj-form-cancel").ghost().label("取消")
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
                        Button::new("proj-del-x").ghost().xsmall().label("×")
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
                    .child(Icon::new(IconName::TriangleAlert).size(px(20.)).text_color(color(0xf59e0b)))
                    .child(
                        Label::new(format!("确定要删除项目「{}」吗？此操作不可撤销。", name))
                            .text_sm().text_color(text_c()).id("proj-del-message"),
                    ),
            )
            .child(
                h_flex().w_full().justify_end().items_center().gap(px(12.))
                    .px(px(24.)).py(px(16.)).border_t_1().border_color(border_c())
                    .child(
                        Button::new("proj-del-cancel").ghost().label("取消")
                            .on_click(move |_, _, app| {
                                let _ = h_cancel.update(app, |v, cx| {
                                    v.confirm_delete = None;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("proj-del-confirm").danger().label("删除")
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
        row.updated_at = chrono::Utc::now().to_rfc3339();
        core.update_project(row.to_core_params()).await.unwrap();
        let projects = core.get_all_projects(false).await.unwrap();
        let saved = ProjectRow::from_value(&projects.as_array().unwrap()[0]);
        assert_eq!(saved.name, "F13 项目（已编辑）");
        assert_eq!(saved.category, "infrastructure");
        assert_eq!(saved.branch2, "release");
        assert_eq!(saved.git_repo_id2, "gr_two_new");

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
}
