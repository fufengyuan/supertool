//! W3 项目列表与详情：对齐 src/views/projects/ProjectList.vue 与 ProjectDetail.vue。
//! 新增/编辑/归档/删除/项目任务勾选/新增/删除/Git 提交详情（core 直连，隔离库）。

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::project_state::{
    ArchiveFilter, CATEGORIES, CommitRow, PRESET_COLORS, ProjectRow, ProjectStats, ProjectTodo,
    category_label, filter_projects, format_short_date, parse_git_commits, parse_project_todos,
    short_hash, split_project_todos, validate_project_form,
};
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailTab { Active, Completed, Git }

pub struct ProjectView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    rows: Vec<ProjectRow>,
    stats: std::collections::HashMap<String, ProjectStats>,
    search: String,
    archive_filter: ArchiveFilter,
    category_filter: Option<String>,
    status: String,
    loading: bool,
    search_input: gpui_kit::Entity<InputState>,

    // 列表新增/编辑表单
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_desc: gpui_kit::Entity<TextareaState>,
    form_color: String,
    form_category: String,
    form_repo1: gpui_kit::Entity<InputState>,
    form_repo2: gpui_kit::Entity<InputState>,
    form_url1: gpui_kit::Entity<InputState>,
    form_url2: gpui_kit::Entity<InputState>,
    form_branch1: gpui_kit::Entity<InputState>,
    form_branch2: gpui_kit::Entity<InputState>,
    form_error: String,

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
    confirm_delete: Option<String>,
    confirm_delete_task: Option<String>,
}

impl ProjectView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索项目（名称/描述/仓库/Git 地址）…"));
        cx.subscribe(&search_input, |this, _input, ev, cx| match ev {
            InputEvent::Change => {
                this.search = this.search_input.read(cx).value().to_string();
                cx.notify();
            }
            _ => {}
        }).detach();
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let view = Self {
            bridge, window: window.window_handle(),
            rows: Vec::new(), stats: std::collections::HashMap::new(),
            search: String::new(), archive_filter: ArchiveFilter::Active, category_filter: None,
            status: "正在加载项目数据…".into(), loading: true, search_input,
            form_open: false, form_id: String::new(),
            form_name: mk(window, cx, "项目名称（必填）"),
            form_desc: cx.new(|cx| TextareaState::new(window, cx)),
            form_color: "#6366f1".into(), form_category: String::new(),
            form_repo1: mk(window, cx, "本地仓库 1 路径（可选）"),
            form_repo2: mk(window, cx, "本地仓库 2 路径（可选）"),
            form_url1: mk(window, cx, "Git 远程仓库地址 1（可选）"),
            form_url2: mk(window, cx, "Git 远程仓库地址 2（可选）"),
            form_branch1: mk(window, cx, "仓库 1 分支（留空为 HEAD）"),
            form_branch2: mk(window, cx, "仓库 2 分支（留空为 HEAD）"),
            form_error: String::new(),
            detail_id: None, pending_detail: None, pending_detail_tab: None, detail_tab: DetailTab::Active,
            project_todos: Vec::new(), commits: Vec::new(), commits_loading: false,
            expanded_commit: None, commit_detail: String::new(),
            new_task_input: mk(window, cx, "添加任务到此项目…"),
            confirm_delete: None, confirm_delete_task: None,
        };
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let projects = core.get_all_projects(false).await?;
            let rows: Vec<ProjectRow> = projects.as_array().map(|a| a.iter().map(ProjectRow::from_value).collect()).unwrap_or_default();
            let mut stats = std::collections::HashMap::new();
            for p in &rows {
                if let Ok(v) = core.get_project_stats(&p.id).await {
                    stats.insert(p.id.clone(), ProjectStats::from_value(&v));
                }
            }
            Ok((rows, stats))
        }, move |res, app| {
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
                if let Some(pid) = this.pending_detail.take() {
                    this.detail_id = Some(pid.clone());
                    this.detail_tab = this.pending_detail_tab.take().unwrap_or(DetailTab::Active);
                    this.load_detail_data(&pid, cx);
                } else if let Some(pid) = this.detail_id.clone() {
                    this.load_detail_data(&pid, cx);
                }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        });
    }

    fn set_textarea(&self, input: &gpui_kit::Entity<TextareaState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        });
    }

    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        self.form_id.clear();
        self.form_color = "#6366f1".into();
        self.form_category.clear();
        self.form_error.clear();
        self.form_open = true;
        for i in [&self.form_name, &self.form_repo1, &self.form_repo2, &self.form_url1, &self.form_url2, &self.form_branch1, &self.form_branch2] {
            self.set_input(i, "", cx);
        }
        self.set_textarea(&self.form_desc, "", cx);
        cx.notify();
    }

    pub fn open_edit(&mut self, row: ProjectRow, cx: &mut Context<Self>) {
        self.form_id = row.id.clone();
        self.form_color = row.color.clone();
        self.form_category = row.category.clone();
        self.form_error.clear();
        self.form_open = true;
        self.set_input(&self.form_name, &row.name, cx);
        self.set_textarea(&self.form_desc, &row.description, cx);
        self.set_input(&self.form_repo1, &row.repo_path, cx);
        self.set_input(&self.form_repo2, &row.repo_path2, cx);
        self.set_input(&self.form_url1, &row.git_url1, cx);
        self.set_input(&self.form_url2, &row.git_url2, cx);
        self.set_input(&self.form_branch1, &row.branch, cx);
        self.set_input(&self.form_branch2, &row.branch2, cx);
        cx.notify();
    }

    fn collect_form(&mut self, cx: &mut Context<Self>) -> ProjectRow {
        let base = self.rows.iter().find(|r| r.id == self.form_id).cloned().unwrap_or_default();
        let now = chrono::Utc::now().to_rfc3339();
        ProjectRow {
            id: if self.form_id.is_empty() { format!("proj_{}", uuid::Uuid::new_v4().simple()) } else { self.form_id.clone() },
            name: self.form_name.read(cx).value().to_string(),
            description: self.form_desc.read(cx).value().to_string(),
            color: self.form_color.clone(),
            category: self.form_category.clone(),
            archived: base.archived,
            repo_path: self.form_repo1.read(cx).value().to_string(),
            repo_path2: self.form_repo2.read(cx).value().to_string(),
            branch: self.form_branch1.read(cx).value().to_string(),
            branch2: self.form_branch2.read(cx).value().to_string(),
            git_url1: self.form_url1.read(cx).value().to_string(),
            git_url2: self.form_url2.read(cx).value().to_string(),
            created_at: if base.created_at.is_empty() { now.clone() } else { base.created_at },
            updated_at: now,
        }
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let row = self.collect_form(cx);
        if let Err(e) = validate_project_form(&row.name, &row.color) {
            self.form_error = e;
            cx.notify();
            return;
        }
        let is_edit = !self.form_id.is_empty();
        let params = row.to_core_params();
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            if is_edit { core.update_project(params).await.map(|_| ()) } else { core.add_project(params).await.map(|_| ()) }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res {
                    Ok(_) => "项目已保存".into(),
                    Err(e) => format!("保存项目失败: {}", e),
                };
                this.reload(cx);
            });
        });
    }

    pub fn toggle_archive(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(mut row) = self.rows.iter().find(|r| r.id == id).cloned() else { return };
        row.archived = !row.archived;
        row.updated_at = chrono::Utc::now().to_rfc3339();
        let params = row.to_core_params();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.update_project(params).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => if row.archived { "项目已归档".into() } else { "项目已取消归档".into() }, Err(e) => format!("归档失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_project(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let id_del = id.clone();
        bridge.request(cx, move |core| async move { core.delete_project(&id).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "项目已删除（关联任务级联删除）".into(), Err(e) => format!("删除项目失败: {}", e) };
                if this.detail_id.as_deref() == Some(id_del.as_str()) { this.detail_id = None; }
                this.reload(cx);
            });
        });
    }

    pub fn open_detail(&mut self, id: String, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            self.pending_detail = Some(id.clone());
            self.detail_id = Some(id);
            self.reload(cx);
            return;
        }
        self.detail_id = Some(id.clone());
        self.detail_tab = DetailTab::Active;
        self.expanded_commit = None;
        self.commit_detail.clear();
        self.set_input(&self.new_task_input, "", cx);
        self.load_detail_data(&id, cx);
        cx.notify();
    }

    pub fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.detail_id = None;
        cx.notify();
    }

    fn load_detail_data(&mut self, id: &str, cx: &mut Context<Self>) {
        let pid = id.to_string();
        let pid_cb = pid.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            // 统计与任务列表是两个独立接口，任一失败不影响另一项（对齐 ProjectDetail.vue 的修复）
            let stats = core.get_project_stats(&pid).await.ok().map(|v| ProjectStats::from_value(&v)).unwrap_or_default();
            let todos = core.get_project_todos(&pid).await.unwrap_or(Value::Null);
            Ok((stats, parse_project_todos(&todos)))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((stats, todos)) => {
                        this.stats.insert(pid_cb.clone(), stats);
                        this.project_todos = todos;
                    }
                    Err(e) => this.status = format!("读取项目详情任务失败: {}", e),
                }
                cx.notify();
            });
        });
        self.load_commits(cx);
    }

    fn load_commits(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| Some(&r.id) == self.detail_id.as_ref()).cloned() else { return };
        let repos: Vec<(String, String, String)> = Vec::new();
        let mut targets = repos;
        if !row.repo_path.is_empty() { targets.push(("repo1".into(), "本地仓库 1".into(), row.repo_path.clone())); }
        if !row.repo_path2.is_empty() { targets.push(("repo2".into(), "本地仓库 2".into(), row.repo_path2.clone())); }
        self.commits_loading = !targets.is_empty();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let mut all = Vec::new();
            for (key, label, path) in targets {
                if let Ok(v) = supertool_core::logic::git::git_log(&path, Some(30)).await {
                    all.extend(parse_git_commits(&v, &label, &key));
                }
            }
            all.sort_by(|a, b| b.date.cmp(&a.date));
            Ok(all)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.commits_loading = false;
                this.commits = res.unwrap_or_default();
                cx.notify();
            });
        });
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
        let repo_path = self.rows.iter().find(|r| Some(&r.id) == self.detail_id.as_ref())
            .map(|r| if commit.repo_key == "repo2" { r.repo_path2.clone() } else { r.repo_path.clone() })
            .unwrap_or_default();
        let hash = commit.hash.clone();
        bridge.request(cx, move |_core| async move {
            supertool_core::logic::git::git_commit_diff(&repo_path, &hash).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.commit_detail = match res {
                    Ok(v) => {
                        let diff = v.get("diff").and_then(Value::as_str).unwrap_or_default();
                        let files = v.get("files").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                        if diff.is_empty() { "该提交无文本差异（可能为空提交或二进制变更）".into() } else { format!("{} 个文件变更\n\n{}", files, diff) }
                    }
                    Err(e) => format!("加载提交详情失败: {}", e),
                };
                cx.notify();
            });
        });
    }

    fn add_project_todo(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.detail_id.clone() else { return };
        let text = self.new_task_input.read(cx).value().trim().to_string();
        if text.is_empty() { return; }
        self.set_input(&self.new_task_input, "", cx);
        let params = json!({
            "text": text, "priority": "medium", "completed": false,
            "description": "", "tag": "默认", "projectId": pid,
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.add_todo(params).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "项目任务已添加".into(), Err(e) => format!("添加任务失败: {}", e) };
                if let Some(pid) = this.detail_id.clone() { this.load_detail_data(&pid, cx); }
            });
        });
    }

    fn toggle_project_todo(&mut self, todo: ProjectTodo, cx: &mut Context<Self>) {
        let params = json!({"id": todo.id, "completed": !todo.completed});
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.update_todo(params).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "任务状态已更新".into(), Err(e) => format!("更新任务失败: {}", e) };
                if let Some(pid) = this.detail_id.clone() { this.load_detail_data(&pid, cx); }
            });
        });
    }

    fn delete_project_todo(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete_task = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.delete_todo(&id).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "任务已删除".into(), Err(e) => format!("删除任务失败: {}", e) };
                if let Some(pid) = this.detail_id.clone() { this.load_detail_data(&pid, cx); }
            });
        });
    }
}

impl Render for ProjectView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().clone();
        let status = self.status.clone();
        let visible = filter_projects(&self.rows, &self.search, self.archive_filter, self.category_filter.as_deref());

        let root = v_flex()
            .size_full()
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar();

        // 详情视图
        if let Some(pid) = self.detail_id.clone() {
            let project = self.rows.iter().find(|r| r.id == pid).cloned().unwrap_or_default();
            let st = self.stats.get(&pid).copied().unwrap_or_default();
            let (active, completed) = split_project_todos(&self.project_todos);
            let tab = self.detail_tab;
            let detail_body = match tab {
                DetailTab::Active => v_flex().id("proj-detail-active").gap_2()
                    .child(
                        h_flex().id("proj-task-add").gap_2()
                            .child(Input::new(&self.new_task_input).flex_1())
                            .child(primary_btn("proj-task-add-btn").label("添加")
                                .on_click(cx.listener(|v, _, _, cx| v.add_project_todo(cx)))),
                    )
                    .when(active.is_empty(), |p| p.child(
                        div().id("proj-task-active-empty").py_8().flex().justify_center()
                            .child(Label::new("暂无进行中的任务").text_sm().text_color(super::ui_style::muted_c())),
                    ))
                    .children(active.iter().enumerate().map(|(i, t)| {
                        let tid = t.id.clone();
                        let tid_a = tid.clone();
                        let tid_d = tid.clone();
                        h_flex().id(ElementId::Name(format!("proj-task-row-{}", i).into()))
                            .gap_2().items_center().px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                            .child(Checkbox::new(ElementId::Name(format!("proj-task-check-{}", i).into()))
                                .checked(false)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_a).cloned() { v.toggle_project_todo(t, cx); }
                                })))
                            .child(Label::new(t.text.clone()).text_sm().text_color(super::ui_style::text_c()))
                            .child(div().flex_1())
                            .when(!t.due_date.is_empty(), |p| p.child(Label::new(format_short_date(&t.due_date)).text_xs().text_color(super::ui_style::muted_c())))
                            .child(Label::new(format!("[{}]", t.priority)).text_xs().text_color(super::ui_style::color(match t.priority.as_str() {
                                "high" => 0xf87171, "low" => 0x10b981, _ => 0xf59e0b,
                            })))
                            .child(danger_btn(ElementId::Name(format!("proj-task-del-{}", i).into())).xsmall().label("删除")
                                .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete_task = Some(tid_d.clone()))))
                    }))
                    .when(st.total > 0, |p| p.child(
                        h_flex().id("proj-task-progress").gap_2().items_center().p_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                            .child(div().flex_1().h(px(8.)).rounded(px(4.)).bg(super::ui_style::border_c())
                                .child(div().h_full().w(px((st.progress / 100.0 * 220.0).max(0.) as f32)).rounded(px(4.)).bg(color(parse_hex(&project.color)))))
                            .child(Label::new(format!("{} / {} 任务完成", st.completed, st.total)).text_xs().text_color(super::ui_style::muted_c())),
                    )).into_any_element(),
                DetailTab::Completed => v_flex().id("proj-detail-completed").gap_2()
                    .when(completed.is_empty(), |p| p.child(
                        div().id("proj-task-completed-empty").py_8().flex().justify_center()
                            .child(Label::new("暂无已完成任务").text_sm().text_color(super::ui_style::muted_c())),
                    ))
                    .children(completed.iter().enumerate().map(|(i, t)| {
                        let tid = t.id.clone();
                        let tid_a = tid.clone();
                        let tid_b = tid.clone();
                        h_flex().id(ElementId::Name(format!("proj-done-row-{}", i).into()))
                            .gap_2().items_center().px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                            .child(Checkbox::new(ElementId::Name(format!("proj-done-check-{}", i).into()))
                                .checked(true)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_a).cloned() { v.toggle_project_todo(t, cx); }
                                })))
                            .child(Label::new(t.text.clone()).text_sm().text_color(super::ui_style::muted_c()))
                            .child(div().flex_1())
                            .child(Label::new(format_short_date(&t.completed_at)).text_xs().text_color(super::ui_style::color(0x10b981)))
                            .child(Label::new(format!("[{}]", t.priority)).text_xs().text_color(super::ui_style::muted_c()))
                            .child(secondary_btn(ElementId::Name(format!("proj-done-restore-{}", i).into())).xsmall().label("恢复")
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if let Some(t) = v.project_todos.iter().find(|t| t.id == tid_b).cloned() { v.toggle_project_todo(t, cx); }
                                })))
                    })).into_any_element(),
                DetailTab::Git => v_flex().id("proj-detail-git").gap_2()
                    .when(!project.repo_path.is_empty() || !project.repo_path2.is_empty(), |p| p.child(
                        h_flex().id("proj-repo-cards").gap_3().flex_wrap()
                            .when(!project.repo_path.is_empty(), |q| q.child(
                                card("proj-repo1-card").p_2().flex().flex_col().gap_1()
                                    .child(Label::new(format!("本地仓库 1 · {}", project.branch.clone())).text_xs().text_color(super::ui_style::text_c()))
                                    .child(Label::new(project.repo_path.clone()).text_xs().text_color(super::ui_style::muted_c()))))
                            .when(!project.repo_path2.is_empty(), |q| q.child(
                                card("proj-repo2-card").p_2().flex().flex_col().gap_1()
                                    .child(Label::new(format!("本地仓库 2 · {}", project.branch2.clone())).text_xs().text_color(super::ui_style::text_c()))
                                    .child(Label::new(project.repo_path2.clone()).text_xs().text_color(super::ui_style::muted_c()))))
                            .when(!project.git_url1.is_empty(), |q| q.child(Label::new(format!("远程仓库 1: {}", project.git_url1)).text_xs().text_color(super::ui_style::muted_c())))
                            .when(!project.git_url2.is_empty(), |q| q.child(Label::new(format!("远程仓库 2: {}", project.git_url2)).text_xs().text_color(super::ui_style::muted_c()))),
                    ))
                    .child(
                        h_flex().id("proj-git-head").justify_between().items_center()
                            .child(Label::new(format!("提交记录 ({})", self.commits.len())).text_base().text_color(super::ui_style::text_c()))
                            .child(secondary_btn("proj-git-refresh").xsmall().label("刷新")
                                .on_click(cx.listener(|v, _, _, cx| v.load_commits(cx)))),
                    )
                    .when(self.commits_loading, |p| p.child(Label::new("加载中…").text_xs().text_color(super::ui_style::muted_c())))
                    .when(!self.commits_loading && self.commits.is_empty(), |p| p.child(
                        div().id("proj-git-empty").py_8().flex().justify_center()
                            .child(Label::new(if project.has_git_repos() { "暂无提交记录" } else { "项目未配置本地仓库路径，无法拉取 Git 提交记录" })
                                .text_sm().text_color(super::ui_style::muted_c())),
                    ))
                    .children(self.commits.iter().enumerate().map(|(i, c)| {
                        let commit = c.clone();
                        let key = format!("{}-{}", c.repo_key, c.hash);
                        let is_open = self.expanded_commit.as_deref() == Some(&key);
                        v_flex().id(ElementId::Name(format!("proj-commit-{}", i).into()))
                            .gap_1().p_3().rounded(px(6.)).bg(super::ui_style::card_bg())
                            .child(
                                h_flex().id(ElementId::Name(format!("proj-commit-head-{}", i).into())).gap_2().items_center()
                                    .child(Label::new(short_hash(&c.hash)).text_xs().text_color(super::ui_style::color(0x5fc8f5)))
                                    .child(Label::new(c.repo.clone()).text_xs().text_color(super::ui_style::muted_c()))
                                    .child(Label::new(c.author.clone()).text_xs().text_color(super::ui_style::muted_c()))
                                    .child(div().flex_1())
                                    .child(Label::new(format_short_date(&c.date)).text_xs().text_color(super::ui_style::muted_c())),
                            )
                            .child(Label::new(c.message.clone()).text_sm().text_color(super::ui_style::text_c()))
                            .when(is_open && !self.commit_detail.is_empty(), |p| p.child(
                                div().id("proj-commit-diff").max_h(px(260.)).overflow_y_scroll().p_2()
                                    .rounded(px(4.)).bg(super::ui_style::surface_alt_c())
                                    .child(Label::new(self.commit_detail.clone()).text_xs().text_color(super::ui_style::color(0xd4d4d4))),
                            ))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                let c = commit.clone();
                                v.expand_commit(c, cx);
                            }))
                    })).into_any_element(),
            };

            return root
                .child(
                    h_flex().id("proj-detail-breadcrumb").gap_2().items_center()
                        .child(secondary_btn("proj-back").xsmall().label("‹ 项目")
                            .on_click(cx.listener(|v, _, _, cx| v.back_to_list(cx))))
                        .child(Label::new("›").text_color(super::ui_style::muted_c()).id("proj-crumb-sep"))
                        .child(Label::new(project.name.clone()).text_color(super::ui_style::muted_c()).id("proj-crumb-name")),
                )
                .child(
                    card("proj-detail-header").flex().flex_col().gap_2()
                        .child(h_flex().gap_2().items_center()
                            .child(div().id("proj-detail-dot").w(px(14.)).h(px(14.)).rounded_full().bg(color(parse_hex(&project.color))))
                            .child(Label::new(project.name.clone()).text_xl().text_color(super::ui_style::text_c()).id("proj-detail-name"))
                            .when(!project.category.is_empty(), |p| p.child(Label::new(category_label(&project.category)).text_xs().text_color(super::ui_style::color(0x5fc8f5))))
                            .when(project.archived, |p| p.child(Label::new("已归档").text_xs().text_color(super::ui_style::color(0xf59e0b)))))
                        .when(!project.description.is_empty(), |p| p.child(Label::new(project.description.clone()).text_sm().text_color(super::ui_style::muted_c()).id("proj-detail-desc")))
                        .child(h_flex().id("proj-detail-stats").gap_6()
                            .children([
                                ("总任务", st.total.to_string(), 0xdce3ec),
                                ("已完成", st.completed.to_string(), 0x10b981),
                                ("进行中", st.open().to_string(), 0xf59e0b),
                                ("完成率", format!("{:.0}%", st.progress), 0x5fc8f5),
                            ].into_iter().enumerate().map(|(i, (label, val, c))| {
                                v_flex().id(ElementId::Name(format!("proj-stat-{}", i).into())).items_center().gap_1()
                                    .child(Label::new(val).text_lg().text_color(color(c)))
                                    .child(Label::new(label).text_xs().text_color(super::ui_style::muted_c()))
                            }))),
                )
                .child(
                    h_flex().id("proj-detail-tabs").gap_2()
                        .children([(DetailTab::Active, format!("进行中 ({})", active.len())), (DetailTab::Completed, format!("已完成 ({})", completed.len())), (DetailTab::Git, "Git 提交".into())]
                            .into_iter().enumerate().map(|(i, (t, lbl))| {
                                chip_btn(ElementId::Name(format!("proj-tab-{}", i).into()), lbl, tab == t)
                                    .on_click(cx.listener(move |v, _, _, cx| { v.detail_tab = t; cx.notify(); }))
                            })),
                )
                .child(detail_body)
                .child(
                    h_flex().id("proj-detail-actions").gap_2()
                        .child(secondary_btn("proj-detail-back2").label("返回列表").on_click(cx.listener(|v, _, _, cx| v.back_to_list(cx))))
                        .child(primary_btn("proj-detail-edit").label("编辑项目")
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(r) = v.rows.iter().find(|r| r.id == v.detail_id.clone().unwrap_or_default()).cloned() { v.open_edit(r, cx); }
                            })))
                        .child(secondary_btn("proj-detail-archive").label(if project.archived { "取消归档" } else { "归档项目" })
                            .on_click(cx.listener(|v, _, _, cx| { let id = v.detail_id.clone().unwrap_or_default(); v.toggle_archive(id, cx); }))),
                )
                .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
                .into_any_element();
        }

        // 列表视图
        root
            .child(
                h_flex().id("project-header").items_center().justify_between()
                    .child(div().id("project-header-text").flex().flex_col().gap_1()
                        .child(Label::new("项目").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("项目列表").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("项目进度、任务与投入统计").text_sm().text_color(super::ui_style::muted_c())))
                    .child(primary_btn("project-add").label("+ 新增项目")
                        .on_click(cx.listener(|v, _, _, cx| v.open_add(cx)))),
            )
            .child(
                card("project-toolbar").flex().flex_col().gap_2()
                    .child(
                        h_flex().id("project-filter-row").gap_2().items_center().flex_wrap()
                            .child(Input::new(&self.search_input).w(px(320.)))
                            .children([(ArchiveFilter::Active, "进行中"), (ArchiveFilter::Archived, "已归档"), (ArchiveFilter::All, "全部")]
                                .into_iter().enumerate().map(|(i, (f, lbl))| {
                                    chip_btn(ElementId::Name(format!("proj-archive-{}", i).into()), lbl, self.archive_filter == f)
                                        .on_click(cx.listener(move |v, _, _, cx| { v.archive_filter = f; cx.notify(); }))
                                }))
                            .children(CATEGORIES.iter().enumerate().map(|(i, (key, lbl))| {
                                let k = key.to_string();
                                chip_btn(ElementId::Name(format!("proj-cat-{}", i).into()), *lbl, self.category_filter.as_deref() == Some(*key))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.category_filter = if v.category_filter.as_deref() == Some(k.as_str()) { None } else { Some(k.clone()) };
                                        cx.notify();
                                    }))
                            })),
                    ),
            )
            .when(self.form_open, |p| {
                p.child(
                    card("project-form-card").flex().flex_col().gap_2()
                        .child(h_flex().justify_between().items_center()
                            .child(Label::new(if self.form_id.is_empty() { "新增项目" } else { "编辑项目" }).text_base().text_color(super::ui_style::text_c()))
                            .child(secondary_btn("proj-form-close").xsmall().label("关闭")
                                .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); }))))
                        .child(h_flex().id("proj-form-name-row").gap_2().items_center()
                            .child(Input::new(&self.form_name).flex_1())
                            .children(PRESET_COLORS.iter().enumerate().map(|(i, hex)| {
                                let hx = hex.to_string();
                                Button::new(ElementId::Name(format!("proj-color-{}", i).into()))
                                    .bg(color(parse_hex(hex))).w(px(22.)).h(px(22.)).rounded(px(4.))
                                    .border_1().when(self.form_color == hx, |b| b.border_2().border_color(color(0xffffff)))
                                    .on_click(cx.listener(move |v, _, _, cx| { v.form_color = hx.clone(); cx.notify(); }))
                            })))
                        .child(div().h(px(56.)).child(Textarea::new(&self.form_desc)))
                        .child(Input::new(&self.form_url1))
                        .child(Input::new(&self.form_url2))
                        .child(h_flex().gap_2().items_center()
                            .child(Input::new(&self.form_repo1).flex_1())
                            .child(Input::new(&self.form_branch1).w(px(160.))))
                        .child(h_flex().gap_2().items_center()
                            .child(Input::new(&self.form_repo2).flex_1())
                            .child(Input::new(&self.form_branch2).w(px(160.))))
                        .when(!self.form_error.is_empty(), |q| q.child(Label::new(self.form_error.clone()).text_xs().text_color(color(0xf87171))))
                        .child(h_flex().gap_2()
                            .child(primary_btn("proj-form-save").label(if self.form_id.is_empty() { "创建项目" } else { "保存修改" })
                                .on_click(cx.listener(|v, _, _, cx| v.save_form(cx))))
                            .child(secondary_btn("proj-form-cancel").label("取消")
                                .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })))),
                )
            })
            .when(visible.is_empty(), |p| p.child(
                card("project-empty").py_10().flex().flex_col().items_center().gap_2()
                    .child(Label::new(if self.loading { "加载中…" } else if !self.search.is_empty() || self.category_filter.is_some() { "没有找到匹配的项目" } else { "暂无项目" })
                        .text_base().text_color(super::ui_style::muted_c()))
                    .child(Label::new("Enter 创建项目 · Esc 关闭弹窗").text_xs().text_color(super::ui_style::muted_c()))
                    .child(primary_btn("project-empty-add").label("+ 新增项目").on_click(cx.listener(|v, _, _, cx| v.open_add(cx)))),
            ))
            .children(visible.iter().enumerate().map(|(i, p)| {
                let pid = p.id.clone();
                let pid_arch = pid.clone();
                let pid_del = pid.clone();
                let pid_open = pid.clone();
                let pid_row = pid.clone();
                let edit_row = p.clone();
                let st = self.stats.get(&p.id).copied().unwrap_or_default();
                let pcolor = color(parse_hex(&p.color));
                let handle = this.clone();
                let is_confirm = self.confirm_delete.as_deref() == Some(p.id.as_str());
                let row = card(ElementId::Name(format!("project-row-{}", i).into()))
                    .border_l_4().border_color(pcolor)
                    .flex().items_stretch().gap_4()
                    .child(
                        div().id(ElementId::Name(format!("proj-dot-{}", i).into())).flex_1().flex().flex_col().gap_1()
                            .child(h_flex().gap_2().items_center()
                                .child(Label::new(p.name.clone()).text_lg().text_color(super::ui_style::text_c()))
                                .when(!p.category.is_empty(), |q| q.child(Label::new(category_label(&p.category)).text_xs().text_color(color(0x5fc8f5))))
                                .when(p.archived, |q| q.child(Label::new("已归档").text_xs().text_color(color(0xf59e0b)))))
                            .when(!p.description.is_empty(), |q| q.child(Label::new(p.description.clone()).text_sm().text_color(super::ui_style::muted_c())))
                            .child(Label::new(format!("创建于 {} · 更新于 {}", format_short_date(&p.created_at), format_short_date(&p.updated_at)))
                                .text_xs().text_color(super::ui_style::muted_c()))
                            .when(p.has_git_repos(), |q| q.child(
                                v_flex().gap_0()
                                    .when(!p.repo_path.is_empty(), |r| r.child(Label::new(format!("本地仓库 1: {} [{}]", p.repo_path, p.branch)).text_xs().text_color(super::ui_style::muted_c())))
                                    .when(!p.repo_path2.is_empty(), |r| r.child(Label::new(format!("本地仓库 2: {} [{}]", p.repo_path2, p.branch2)).text_xs().text_color(super::ui_style::muted_c())))
                                    .when(!p.git_url1.is_empty(), |r| r.child(Label::new(format!("远程仓库 1: {}", p.git_url1)).text_xs().text_color(super::ui_style::muted_c())))
                                    .when(!p.git_url2.is_empty(), |r| r.child(Label::new(format!("远程仓库 2: {}", p.git_url2)).text_xs().text_color(super::ui_style::muted_c()))),
                            )),
                    )
                    .child(
                        div().id(ElementId::Name(format!("proj-right-{}", i).into())).w(px(220.)).flex().flex_col().gap_2()
                            .child(h_flex().gap_4()
                                .children([("总任务", st.total.to_string(), 0xdce3ec), ("已完成", st.completed.to_string(), 0x10b981), ("进行中", st.open().to_string(), 0xf59e0b)]
                                    .into_iter().enumerate().map(|(j, (lbl, val, c))| {
                                        v_flex().id(ElementId::Name(format!("proj-rstat-{}-{}", i, j).into())).items_center()
                                            .child(Label::new(val).text_lg().text_color(color(c)))
                                            .child(Label::new(lbl).text_xs().text_color(super::ui_style::muted_c()))
                                    })))
                            .child(h_flex().gap_2().items_center()
                                .child(div().flex_1().h(px(8.)).rounded(px(4.)).bg(super::ui_style::border_c())
                                    .child(div().h_full().w(px((st.progress / 100.0 * 140.0).max(0.) as f32)).rounded(px(4.)).bg(pcolor)))
                                .child(Label::new(format!("{:.0}%", st.progress)).text_xs().text_color(super::ui_style::text_c()))),
                    )
                    .child(
                        h_flex().id(ElementId::Name(format!("proj-actions-{}", i).into())).gap_1().items_end()
                            .child(secondary_btn(ElementId::Name(format!("proj-archive-{}", i).into())).xsmall().label(if p.archived { "取消归档" } else { "归档" })
                                .on_click(cx.listener(move |v, _, _, cx| { let _ = &handle; v.toggle_archive(pid_arch.clone(), cx); })))
                            .child(danger_btn(ElementId::Name(format!("proj-del-{}", i).into())).xsmall().label("删除")
                                .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete = Some(pid_del.clone()))))
                            .child(primary_btn(ElementId::Name(format!("proj-edit-{}", i).into())).xsmall().label("编辑")
                                .on_click(cx.listener(move |v, _, _, cx| v.open_edit(edit_row.clone(), cx))))
                            .child(secondary_btn(ElementId::Name(format!("proj-open-{}", i).into())).xsmall().label("详情 →")
                                .on_click(cx.listener(move |v, _, _, cx| v.open_detail(pid.clone(), cx)))),
                    );
                let row = if is_confirm {
                    let pid2 = p.id.clone();
                    row.child(h_flex().id(ElementId::Name(format!("proj-del-confirm-{}", i).into())).gap_2().items_center().mt_2()
                        .child(Label::new(format!("确定删除项目「{}」？此操作不可撤销。", p.name)).text_xs().text_color(color(0xf87171)))
                        .child(danger_btn(ElementId::Name(format!("proj-del-yes-{}", i).into())).xsmall().label("确认删除")
                            .on_click(cx.listener(move |v, _, _, cx| v.delete_project(pid2.clone(), cx))))
                        .child(secondary_btn(ElementId::Name(format!("proj-del-no-{}", i).into())).xsmall().label("取消")
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = None))))
                } else { row };
                row.on_click(cx.listener(move |v, _, _, cx| v.open_detail(pid_row.clone(), cx)))
            }))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
            .into_any_element()
    }
}

pub fn parse_hex(hex: &str) -> u32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 { u32::from_str_radix(s, 16).unwrap_or(0x6366f1) } else { 0x6366f1 }
}
