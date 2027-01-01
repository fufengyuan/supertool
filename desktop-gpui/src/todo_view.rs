//! 「任务 /todo」页：对齐原版 TodoList.vue + TodoItem.vue 的紧凑分组列表与居中弹窗。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Sizable, h_flex, label::Label, v_flex};
use gpui_kit::gpui::relative;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, AppContext, Context, ElementId, FocusHandle, IntoElement, KeyDownEvent, Render, Window, div, px};
use serde_json::{Value, json};

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::todo_state::{
    ProjectOption, RepeatRule, StatusFilter, SubtaskItem, TodoFilter, TodoGroup, TodoItem, TodoSort,
    TodoForm, apply_subtask_toggle, apply_toggle, batch_complete_ids, batch_delete_ids,
    completed_count, format_due_label, group_todos_by_project, normalize_new_text, open_count,
    parse_markdown_descriptions, parse_projects, parse_subtasks, parse_tags, parse_todos,
    prune_selection, query_todos, todos_to_json_with_markdown, todos_to_markdown,
    todos_to_word_html, toggle_selected, valid_due_date,
};
use super::ui_style::{card, color, modal_overlay};

pub(crate) struct TodoDragGhost(pub(crate) String);

impl Render for TodoDragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(super::ui_style::color(0x5fc8f5))
            .text_color(super::ui_style::color(0x0b1220))
            .child(Label::new(self.0.clone()).text_xs())
    }
}

fn priority_color(p: &str) -> u32 {
    match p {
        "high" => 0xef4444,
        "low" => 0x10b981,
        _ => 0xf59e0b,
    }
}

fn priority_label(p: &str) -> &'static str {
    match p {
        "high" => "高",
        "low" => "低",
        _ => "中",
    }
}

fn parse_hex_color(s: &str) -> u32 {
    let t = s.trim().trim_start_matches('#');
    if t.len() == 6 {
        u32::from_str_radix(t, 16).unwrap_or(0x6366f1)
    } else {
        0x6366f1
    }
}

pub struct TodoView {
    bridge: CoreBridge,
    todos: Vec<TodoItem>,
    markdown_descriptions: std::collections::HashMap<String, String>,
    projects: Vec<ProjectOption>,
    tags: Vec<String>,
    filter: TodoFilter,
    sort: TodoSort,
    loading: bool,
    status: Option<String>,
    // 顶栏 / 快速输入
    input: gpui_kit::Entity<InputState>,
    search_input: gpui_kit::Entity<InputState>,
    quick_priority: String,
    quick_project_id: String,
    // 弹窗表单
    form_open: bool,
    form_id: Option<String>,
    f_text: gpui_kit::Entity<InputState>,
    f_due: gpui_kit::Entity<InputState>,
    f_custom_tag: gpui_kit::Entity<InputState>,
    f_desc: gpui_kit::Entity<TextareaState>,
    f_markdown: gpui_kit::Entity<TextareaState>,
    f_priority: String,
    f_tag: String,
    f_project_id: String,
    f_repeat: String,
    form_error: String,
    // 删除确认（单条）
    confirm_delete: Option<String>,
    // 批量删除确认
    confirm_batch_delete: bool,
    // 导出菜单
    export_menu_open: bool,
    // 键盘导航焦点与高亮索引
    focus_handle: FocusHandle,
    focus_initialized: bool,
    nav_index: Option<usize>,
    // 清空已完成确认
    confirm_clear_completed: bool,
    // 下一次 reload 成功时要保留显示的状态提示（如清空已完成结果）
    pending_reload_status: Option<String>,
    // 子任务展开
    expanded_subtasks: Option<String>,
    subtasks: Vec<SubtaskItem>,
    subtask_input: gpui_kit::Entity<InputState>,
    // 旧 hooks 兼容选择态
    selected: std::collections::HashSet<String>,
    // 下拉框
    d_status: Dropdown,
    d_sort: Dropdown,
    d_quick_project: Dropdown,
    d_form_priority: Dropdown,
    d_form_tag: Dropdown,
    d_form_project: Dropdown,
    d_form_repeat: Dropdown,
    needs_dropdown_sync: bool,
    show_completed: bool,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    pending_textareas: Vec<(gpui_kit::Entity<TextareaState>, String)>,
}

impl TodoView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("添加新任务，回车即可保存…")
        });
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索任务…"));
        let f_text = cx.new(|cx| InputState::new(window, cx).placeholder("输入任务内容…"));
        let f_due = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let f_custom_tag = cx.new(|cx| InputState::new(window, cx).placeholder("输入标签名称"));
        let f_desc = cx.new(|cx| TextareaState::new(window, cx));
        let f_markdown = cx.new(|cx| TextareaState::new(window, cx));
        let subtask_input = cx.new(|cx| InputState::new(window, cx).placeholder("子任务，回车添加"));

        cx.subscribe(&search_input, |this, _input, event, cx| {
            if let InputEvent::Change = event {
                this.filter.search = this.search_input.read(cx).value().to_string();
                this.nav_index = None;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&input, |this, _input, event, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.add_quick(cx),
            _ => {}
        })
        .detach();
        cx.subscribe(&subtask_input, |this, _input, event, cx| match event {
            InputEvent::PressEnter { .. } => {
                if let Some(todo_id) = this.expanded_subtasks.clone() {
                    this.add_subtask(todo_id, cx);
                }
            }
            _ => {}
        })
        .detach();

        let dummy = |window: &mut Window, cx: &mut Context<Self>, label: &str| {
            Dropdown::new(vec![label.to_string()], Some(0), window, cx)
        };
        let mut view = Self {
            bridge,
            todos: Vec::new(),
            markdown_descriptions: std::collections::HashMap::new(),
            projects: Vec::new(),
            tags: Vec::new(),
            filter: TodoFilter::default(),
            sort: TodoSort::Default,
            loading: false,
            status: None,
            input,
            search_input,
            quick_priority: "medium".into(),
            quick_project_id: String::new(),
            form_open: false,
            form_id: None,
            f_text,
            f_due,
            f_custom_tag,
            f_desc,
            f_markdown,
            f_priority: "medium".into(),
            f_tag: String::new(),
            f_project_id: String::new(),
            f_repeat: String::new(),
            form_error: String::new(),
            confirm_delete: None,
            confirm_batch_delete: false,
            export_menu_open: false,
            focus_handle: cx.focus_handle(),
            focus_initialized: false,
            nav_index: None,
            confirm_clear_completed: false,
            pending_reload_status: None,
            expanded_subtasks: None,
            subtasks: Vec::new(),
            subtask_input,
            selected: std::collections::HashSet::new(),
            d_status: dummy(window, cx, "全部"),
            d_sort: dummy(window, cx, "默认排序"),
            d_quick_project: dummy(window, cx, "无项目"),
            d_form_priority: dummy(window, cx, "中"),
            d_form_tag: dummy(window, cx, "无"),
            d_form_project: dummy(window, cx, "无"),
            d_form_repeat: dummy(window, cx, "不重复"),
            needs_dropdown_sync: true,
            show_completed: false,
            pending_inputs: Vec::new(),
            pending_textareas: Vec::new(),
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

    fn input_value(&self, input: &gpui_kit::Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn textarea_value(&self, input: &gpui_kit::Entity<TextareaState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = false;
        // 状态下拉（标准 Dropdown，替代旧的 chips）
        let status_opts = vec!["全部".to_string(), "进行中".to_string(), "已完成".to_string()];
        let status_sel = match self.filter.status {
            StatusFilter::All => 0,
            StatusFilter::Open => 1,
            StatusFilter::Completed => 2,
        };
        self.d_status = Dropdown::new(status_opts, Some(status_sel), window, cx);
        on_select_confirm(&self.d_status.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.filter.status = match label.as_str() {
                    "进行中" => StatusFilter::Open,
                    "已完成" => StatusFilter::Completed,
                    _ => StatusFilter::All,
                };
                v.nav_index = None;
                cx.notify();
            }
        });

        // 排序下拉
        let sort_opts = vec![
            "默认排序".to_string(),
            "按优先级".to_string(),
            "按截止日期".to_string(),
            "按创建时间".to_string(),
        ];
        let sort_sel = match self.sort {
            TodoSort::Default => 0,
            TodoSort::Priority => 1,
            TodoSort::DueDate => 2,
            TodoSort::CreatedAt => 3,
        };
        self.d_sort = Dropdown::new(sort_opts, Some(sort_sel), window, cx);
        on_select_confirm(&self.d_sort.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.sort = match label.as_str() {
                    "按优先级" => TodoSort::Priority,
                    "按截止日期" => TodoSort::DueDate,
                    "按创建时间" => TodoSort::CreatedAt,
                    _ => TodoSort::Default,
                };
                v.nav_index = None;
                cx.notify();
            }
        });

        // 快速输入项目下拉
        let mut quick_opts = vec!["无项目".to_string()];
        quick_opts.extend(self.projects.iter().map(|p| p.name.clone()));
        let quick_sel = if self.quick_project_id.is_empty() {
            0
        } else {
            self.projects.iter().position(|p| p.id == self.quick_project_id).map(|i| i + 1).unwrap_or(0)
        };
        self.d_quick_project = Dropdown::new(quick_opts, Some(quick_sel), window, cx);
        on_select_confirm(&self.d_quick_project.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.quick_project_id = if label == "无项目" {
                    String::new()
                } else {
                    v.projects.iter().find(|p| p.name == label).map(|p| p.id.clone()).unwrap_or_default()
                };
                cx.notify();
            }
        });

        // 弹窗：优先级
        let prio_opts = vec!["低".to_string(), "中".to_string(), "高".to_string()];
        let prio_sel = match self.f_priority.as_str() {
            "low" => 0,
            "high" => 2,
            _ => 1,
        };
        self.d_form_priority = Dropdown::new(prio_opts, Some(prio_sel), window, cx);
        on_select_confirm(&self.d_form_priority.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.f_priority = match label.as_str() {
                    "低" => "low",
                    "高" => "high",
                    _ => "medium",
                }
                .into();
                cx.notify();
            }
        });

        // 弹窗：标签
        let mut tag_opts = vec!["无".to_string()];
        tag_opts.extend(self.tags.iter().cloned());
        tag_opts.push("自定义".to_string());
        let tag_sel = if self.f_tag.is_empty() {
            0
        } else if self.f_tag == "__custom__" {
            tag_opts.len() - 1
        } else if let Some(pos) = self.tags.iter().position(|t| t == &self.f_tag) {
            pos + 1
        } else {
            tag_opts.len() - 1
        };
        self.d_form_tag = Dropdown::new(tag_opts, Some(tag_sel), window, cx);
        on_select_confirm(&self.d_form_tag.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if label == "无" {
                    v.f_tag.clear();
                } else if label == "自定义" {
                    v.f_tag = "__custom__".into();
                } else {
                    v.f_tag = label;
                }
                cx.notify();
            }
        });

        // 弹窗：项目
        let mut project_opts = vec!["无".to_string()];
        project_opts.extend(self.projects.iter().map(|p| p.name.clone()));
        let project_sel = if self.f_project_id.is_empty() {
            0
        } else {
            self.projects.iter().position(|p| p.id == self.f_project_id).map(|i| i + 1).unwrap_or(0)
        };
        self.d_form_project = Dropdown::new(project_opts, Some(project_sel), window, cx);
        on_select_confirm(&self.d_form_project.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.f_project_id = if label == "无" {
                    String::new()
                } else {
                    v.projects.iter().find(|p| p.name == label).map(|p| p.id.clone()).unwrap_or_default()
                };
                cx.notify();
            }
        });

        // 弹窗：重复
        let repeat_opts = vec![
            "不重复".to_string(),
            "每天".to_string(),
            "每周".to_string(),
            "每月".to_string(),
        ];
        let repeat_sel = match self.f_repeat.as_str() {
            "daily" => 1,
            "weekly" => 2,
            "monthly" => 3,
            _ => 0,
        };
        self.d_form_repeat = Dropdown::new(repeat_opts, Some(repeat_sel), window, cx);
        on_select_confirm(&self.d_form_repeat.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.f_repeat = match label.as_str() {
                    "每天" => "daily",
                    "每周" => "weekly",
                    "每月" => "monthly",
                    _ => "",
                }
                .into();
                cx.notify();
            }
        });
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let (todos, tags, projects) = tokio::join!(
                    core.get_all_todos(),
                    core.get_all_tags(),
                    core.get_all_projects(true)
                );
                Ok((todos?, tags?, projects?))
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.loading = false;
                    match result {
                        Ok((todos_value, tags_value, projects_value)) => {
                            let markdowns = parse_markdown_descriptions(&todos_value);
                            match parse_todos(&todos_value) {
                                Ok(todos) => {
                                    this.todos = todos;
                                    this.markdown_descriptions = markdowns;
                                    this.tags = parse_tags(&tags_value);
                                    this.projects = parse_projects(&projects_value);
                                    this.needs_dropdown_sync = true;
                                    prune_selection(&this.todos, &mut this.selected);
                                    this.status = this.pending_reload_status.take();
                                }
                                Err(e) => this.status = Some(format!("解析待办失败: {}", e)),
                            }
                        }
                        Err(e) => this.status = Some(e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn cycle_quick_priority(&mut self, cx: &mut Context<Self>) {
        self.quick_priority = match self.quick_priority.as_str() {
            "medium" => "high".into(),
            "high" => "low".into(),
            _ => "medium".into(),
        };
        cx.notify();
    }

    pub fn add_quick(&mut self, cx: &mut Context<Self>) {
        let raw = self.input.read(cx).value().to_string();
        let Some(text) = normalize_new_text(&raw) else { return };
        let priority = self.quick_priority.clone();
        let project_id = self.quick_project_id.trim().to_string();
        let inp = self.input.clone();
        self.queue_input(&inp, "");
        self.quick_priority = "medium".into();
        cx.notify();
        let mut params = json!({
            "text": text,
            "priority": priority,
            "tag": "未分类",
        });
        if !project_id.is_empty() {
            params["projectId"] = json!(project_id);
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.add_todo(params).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = result {
                        this.status = Some(format!("新增待办失败: {}", e));
                        cx.notify();
                    } else {
                        this.reload(cx);
                    }
                });
            },
        );
    }

    pub fn toggle_todo(&mut self, id: String, cx: &mut Context<Self>) {
        let item = self.todos.iter().find(|t| t.id == id).cloned();
        let Some(item) = item else { return };
        let completed = !item.completed;
        let repeat_type = item.repeat_type.clone();
        if !apply_toggle(&mut self.todos, &id) {
            return;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.update_todo(json!({"id": id, "completed": completed})).await?;
                if completed && !repeat_type.is_empty() {
                    core.create_repeat_instance(&id).await?;
                }
                Ok(())
            },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => this.reload(cx),
                    Err(e) => {
                        this.status = Some(format!("更新待办失败: {}", e));
                        this.reload(cx);
                    }
                });
            },
        );
    }

    pub fn open_add_modal(&mut self, cx: &mut Context<Self>) {
        self.form_id = None;
        self.form_open = true;
        self.export_menu_open = false;
        self.form_error.clear();
        self.f_priority = "medium".into();
        self.f_tag.clear();
        self.f_project_id.clear();
        self.f_repeat.clear();
        let e = self.f_text.clone();
        self.queue_input(&e, "");
        let e = self.f_due.clone();
        self.queue_input(&e, "");
        let e = self.f_custom_tag.clone();
        self.queue_input(&e, "");
        let e = self.f_desc.clone();
        self.queue_textarea(&e, "");
        let e = self.f_markdown.clone();
        self.queue_textarea(&e, "");
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn open_add_modal_for_demo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_add_modal(cx);
    }

    pub fn open_edit_modal_for(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(t) = self.todos.iter().find(|t| t.id == id).cloned() else { return };
        self.form_id = Some(t.id.clone());
        self.form_open = true;
        self.export_menu_open = false;
        self.form_error.clear();
        self.f_priority = match t.priority.as_str() {
            "high" | "low" => t.priority.clone(),
            _ => "medium".into(),
        };
        self.f_project_id = t.project_id.clone();
        self.f_repeat = t.repeat_type.clone();
        if t.tag.is_empty() {
            self.f_tag.clear();
            let e = self.f_custom_tag.clone();
            self.queue_input(&e, "");
        } else if self.tags.iter().any(|tag| tag == &t.tag) {
            self.f_tag = t.tag.clone();
            let e = self.f_custom_tag.clone();
            self.queue_input(&e, "");
        } else {
            self.f_tag = "__custom__".into();
            let e = self.f_custom_tag.clone();
            self.queue_input(&e, &t.tag);
        }
        let e = self.f_text.clone();
        self.queue_input(&e, &t.text);
        let e = self.f_due.clone();
        self.queue_input(&e, &t.due_date);
        let e = self.f_desc.clone();
        self.queue_textarea(&e, &t.description);
        let e = self.f_markdown.clone();
        let existing_md = self
            .markdown_descriptions
            .get(&t.id)
            .cloned()
            .unwrap_or_default();
        self.queue_textarea(&e, &existing_md);
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form_open = false;
        self.form_id = None;
        self.form_error.clear();
        cx.notify();
    }

    pub fn save_modal(&mut self, cx: &mut Context<Self>) {
        self.form_error.clear();
        let text = self.input_value(&self.f_text, cx).trim().to_string();
        if text.is_empty() {
            self.form_error = "请输入任务内容".into();
            cx.notify();
            return;
        }
        let priority = match self.f_priority.as_str() {
            "high" | "low" => self.f_priority.clone(),
            _ => "medium".into(),
        };
        let due_raw = self.input_value(&self.f_due, cx);
        let due = match valid_due_date(&due_raw) {
            Ok(v) => v,
            Err(e) => {
                self.form_error = e;
                cx.notify();
                return;
            }
        };
        let tag = if self.f_tag == "__custom__" {
            self.input_value(&self.f_custom_tag, cx).trim().to_string()
        } else if self.f_tag == "无" || self.f_tag == "__custom__" {
            String::new()
        } else {
            self.f_tag.trim().to_string()
        };
        let project_id = self.f_project_id.trim().to_string();
        let desc = self.textarea_value(&self.f_desc, cx);
        let markdown = self.textarea_value(&self.f_markdown, cx);
        let form = TodoForm {
            id: self.form_id.clone().unwrap_or_default(),
            text: text.clone(),
            priority,
            tag: tag.clone(),
            description: desc.clone(),
            due_date: due.clone(),
            project_id: project_id.clone(),
        };
        if let Err(e) = form.validate() {
            self.form_error = e;
            cx.notify();
            return;
        }
        let edit_id = self.form_id.clone();
        let repeat = self.f_repeat.clone();
        let params: Value = if let Some(id) = edit_id.clone() {
            json!({
                "id": id,
                "text": text,
                "priority": form.priority,
                "dueDate": due,
                "description": desc,
                "markdownDescription": markdown,
                "tag": tag,
                "projectId": project_id,
            })
        } else {
            let mut p = json!({
                "text": form.text.trim(),
                "priority": form.priority,
                "dueDate": due,
                "description": desc,
                "markdownDescription": if markdown.is_empty() { Value::Null } else { json!(markdown) },
                "tag": if tag.is_empty() { "未分类".to_string() } else { tag },
                "projectId": if project_id.is_empty() { Value::Null } else { json!(project_id) },
            });
            if !repeat.is_empty() {
                let rule = RepeatRule { repeat_type: repeat, interval: 1, end_date: String::new() };
                if let Err(e) = rule.validate() {
                    self.form_error = e;
                    cx.notify();
                    return;
                }
                if let Some(obj) = p.as_object_mut() {
                    for (k, v) in rule.to_add_params().as_object().cloned().unwrap_or_default() {
                        obj.insert(k, v);
                    }
                }
            }
            p
        };
        self.form_open = false;
        self.form_id = None;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if edit_id.is_some() {
                    core.update_todo(params).await.map(|_| ())
                } else {
                    core.add_todo(params).await.map(|_| ())
                }
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.status = Some(match result {
                        Ok(_) => "任务已保存".into(),
                        Err(e) => format!("保存任务失败: {}", e),
                    });
                    this.reload(cx);
                });
            },
        );
    }

    pub fn open_delete_confirm(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = Some(id);
        cx.notify();
    }

    pub fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        cx.notify();
    }

    pub fn open_clear_completed_confirm(&mut self, cx: &mut Context<Self>) {
        if completed_count(&self.todos) > 0 {
            self.confirm_clear_completed = true;
            cx.notify();
        }
    }

    pub fn cancel_clear_completed(&mut self, cx: &mut Context<Self>) {
        self.confirm_clear_completed = false;
        cx.notify();
    }

    pub fn clear_completed(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self
            .todos
            .iter()
            .filter(|t| t.completed)
            .map(|t| t.id.clone())
            .collect();
        self.confirm_clear_completed = false;
        if ids.is_empty() {
            cx.notify();
            return;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_todos_many(ids).await },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(v) => {
                        this.pending_reload_status = Some(format!(
                            "已清空 {} 条已完成任务",
                            v["deleted"].as_i64().unwrap_or(0)
                        ));
                        this.reload(cx);
                    }
                    Err(e) => {
                        this.status = Some(format!("清空已完成失败: {}", e));
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn delete_todo(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        if self.expanded_subtasks.as_deref() == Some(id.as_str()) {
            self.expanded_subtasks = None;
            self.subtasks.clear();
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_todo(&id).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = result {
                        this.status = Some(format!("删除失败: {}", e));
                    }
                    this.reload(cx);
                });
            },
        );
    }

    pub fn toggle_subtasks_panel(&mut self, id: String, cx: &mut Context<Self>) {
        if self.expanded_subtasks.as_deref() == Some(id.as_str()) {
            self.expanded_subtasks = None;
            self.subtasks.clear();
            cx.notify();
            return;
        }
        self.expanded_subtasks = Some(id.clone());
        self.subtasks.clear();
        let e = self.subtask_input.clone();
        self.queue_input(&e, "");
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.get_subtasks_for_todo(&id).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    match result {
                        Ok(value) => match parse_subtasks(&value) {
                            Ok(subtasks) => this.subtasks = subtasks,
                            Err(e) => this.status = Some(format!("解析子任务失败: {}", e)),
                        },
                        Err(e) => this.status = Some(format!("读取子任务失败: {}", e)),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn add_subtask(&mut self, todo_id: String, cx: &mut Context<Self>) {
        let raw = self.subtask_input.read(cx).value().to_string();
        let Some(text) = normalize_new_text(&raw) else { return };
        let e = self.subtask_input.clone();
        self.queue_input(&e, "");
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.add_subtask(json!({"todoId": todo_id, "text": text})).await?;
                core.update_todo_completion_based_on_subtasks(&todo_id).await
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = result {
                        this.status = Some(format!("新增子任务失败: {}", e));
                    }
                    this.reload_subtasks_and_todos(cx);
                });
            },
        );
    }

    pub fn toggle_subtask(&mut self, sub_id: String, cx: &mut Context<Self>) {
        let Some(todo_id) = self.expanded_subtasks.clone() else { return };
        if !apply_subtask_toggle(&mut self.subtasks, &sub_id) {
            return;
        }
        let completed = self
            .subtasks
            .iter()
            .find(|s| s.id == sub_id)
            .map(|s| s.completed)
            .unwrap_or(false);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.update_subtask(json!({"id": sub_id, "completed": completed})).await?;
                core.update_todo_completion_based_on_subtasks(&todo_id).await
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = result {
                        this.status = Some(format!("更新子任务失败: {}", e));
                    }
                    this.reload_subtasks_and_todos(cx);
                });
            },
        );
    }

    fn reload_subtasks_and_todos(&mut self, cx: &mut Context<Self>) {
        if let Some(todo_id) = self.expanded_subtasks.clone() {
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(
                cx,
                move |core| async move { core.get_subtasks_for_todo(&todo_id).await },
                move |result, app| {
                    handle.update(app, |this, cx| {
                        if let Ok(value) = result
                            && let Ok(subs) = parse_subtasks(&value)
                        {
                            this.subtasks = subs;
                        }
                        cx.notify();
                    });
                },
            );
        }
        self.reload(cx);
    }

    // ===== G12：批量多选 / 导出菜单 / 键盘导航 =====

    pub fn set_selected(&mut self, id: &str, checked: bool, cx: &mut Context<Self>) {
        if self.selected.contains(id) != checked {
            toggle_selected(&mut self.selected, id);
        }
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        cx.notify();
    }

    pub fn open_batch_delete_confirm(&mut self, cx: &mut Context<Self>) {
        if !batch_delete_ids(&self.todos, &self.selected).is_empty() {
            self.confirm_batch_delete = true;
            cx.notify();
        }
    }

    /// 取消批量删除：按原版语义清空当前多选并关闭弹窗。
    pub fn cancel_batch_delete(&mut self, cx: &mut Context<Self>) {
        self.confirm_batch_delete = false;
        self.selected.clear();
        cx.notify();
    }

    pub fn batch_complete(&mut self, cx: &mut Context<Self>) {
        let ids = batch_complete_ids(&self.todos, &self.selected);
        let repeat_ids: Vec<String> = self
            .todos
            .iter()
            .filter(|t| ids.iter().any(|id| id == &t.id) && !t.repeat_type.is_empty())
            .map(|t| t.id.clone())
            .collect();
        self.selected.clear();
        if ids.is_empty() {
            self.pending_reload_status = Some("没有需要完成的选中任务".into());
            self.reload(cx);
            return;
        }
        let count = ids.len();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                for id in &ids {
                    core.update_todo(json!({"id": id, "completed": true})).await?;
                }
                for id in &repeat_ids {
                    core.create_repeat_instance(id).await?;
                }
                Ok(count)
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.pending_reload_status = Some(match result {
                        Ok(n) => format!("已批量完成 {} 条任务", n),
                        Err(e) => format!("批量完成失败: {}", e),
                    });
                    this.reload(cx);
                });
            },
        );
    }

    pub fn batch_delete(&mut self, cx: &mut Context<Self>) {
        let ids = batch_delete_ids(&self.todos, &self.selected);
        self.confirm_batch_delete = false;
        self.selected.clear();
        if let Some(expanded) = self.expanded_subtasks.clone()
            && ids.iter().any(|id| id == &expanded)
        {
            self.expanded_subtasks = None;
            self.subtasks.clear();
        }
        if ids.is_empty() {
            cx.notify();
            return;
        }
        let count = ids.len();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_todos_many(ids).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.pending_reload_status = Some(match result {
                        Ok(v) => format!(
                            "已批量删除 {} 条任务",
                            v["deleted"].as_i64().unwrap_or(count as i64)
                        ),
                        Err(e) => format!("批量删除失败: {}", e),
                    });
                    this.reload(cx);
                });
            },
        );
    }

    pub fn toggle_export_menu(&mut self, cx: &mut Context<Self>) {
        self.export_menu_open = !self.export_menu_open;
        cx.notify();
    }

    pub fn close_export_menu(&mut self, cx: &mut Context<Self>) {
        if self.export_menu_open {
            self.export_menu_open = false;
            cx.notify();
        }
    }

    /// 导出全部任务为真实文件：写入隔离应用目录 `exports/`，不提示无产物成功。
    pub fn export_todos_as(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.export_menu_open = false;
        let (label, ext, content) = match kind {
            "json" => ("JSON", "json", todos_to_json_with_markdown(&self.todos, &self.markdown_descriptions)),
            "markdown" => ("Markdown", "md", todos_to_markdown(&self.todos)),
            "word" => ("Word", "doc", todos_to_word_html(&self.todos)),
            _ => {
                self.status = Some("未知导出格式".into());
                cx.notify();
                return;
            }
        };
        let bytes = content.len();
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        let dir = self.bridge.core().app_dir().join("exports");
        let path = dir.join(format!("todos_{}.{}", date, ext));
        let result = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, content.as_bytes()));
        self.status = Some(match result {
            Ok(()) => format!(
                "已导出 {} 条任务 {}（{} 字节）：{}",
                self.todos.len(),
                label,
                bytes,
                path.display()
            ),
            Err(e) => format!("导出 {} 失败: {}", label, e),
        });
        cx.notify();
    }

    fn active_flat_ids(&self) -> Vec<String> {
        let visible = query_todos(&self.todos, &self.filter, self.sort);
        let active: Vec<TodoItem> = visible.into_iter().filter(|t| !t.completed).collect();
        group_todos_by_project(&active, &self.projects)
            .into_iter()
            .flat_map(|g| g.todos.into_iter().map(|t| t.id))
            .collect()
    }

    fn set_priority(&mut self, id: String, priority: &'static str, cx: &mut Context<Self>) {
        let label = match priority {
            "high" => "高",
            "low" => "低",
            _ => "中",
        };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.update_todo(json!({"id": id, "priority": priority})).await
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.pending_reload_status = Some(match result {
                        Ok(_) => format!("优先级已设为 {}", label),
                        Err(e) => format!("更新优先级失败: {}", e),
                    });
                    this.reload(cx);
                });
            },
        );
    }

    pub fn handle_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        if self.form_open
            || self.confirm_delete.is_some()
            || self.confirm_clear_completed
            || self.confirm_batch_delete
        {
            return;
        }
        let k = &ev.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        let key = k.key.to_lowercase();
        if key == "escape" {
            if self.export_menu_open {
                self.export_menu_open = false;
                cx.stop_propagation();
                cx.notify();
            } else if self.nav_index.is_some() {
                self.nav_index = None;
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let ids = self.active_flat_ids();
        if ids.is_empty() {
            self.nav_index = None;
            return;
        }
        if key == "down" || key == "up" {
            let next = if key == "down" {
                match self.nav_index {
                    Some(i) if i + 1 < ids.len() => i + 1,
                    Some(i) => i.min(ids.len() - 1),
                    None => 0,
                }
            } else {
                match self.nav_index {
                    Some(i) if i > 0 => i - 1,
                    Some(i) => i.min(ids.len() - 1),
                    None => ids.len() - 1,
                }
            };
            self.nav_index = Some(next);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some(idx) = self.nav_index else { return };
        if idx >= ids.len() {
            self.nav_index = Some(ids.len() - 1);
            cx.notify();
            return;
        }
        let id = ids[idx].clone();
        match key.as_str() {
            "enter" => {
                self.toggle_subtasks_panel(id, cx);
                cx.stop_propagation();
            }
            "space" | " " => {
                self.toggle_todo(id, cx);
                cx.stop_propagation();
            }
            "delete" | "backspace" => {
                self.open_delete_confirm(id, cx);
                cx.stop_propagation();
            }
            "1" => {
                self.set_priority(id, "high", cx);
                cx.stop_propagation();
            }
            "2" => {
                self.set_priority(id, "medium", cx);
                cx.stop_propagation();
            }
            "3" => {
                self.set_priority(id, "low", cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    pub fn first_open_id(&self) -> Option<String> {
        self.todos
            .iter()
            .find(|t| !t.completed)
            .map(|t| t.id.clone())
            .or_else(|| self.todos.first().map(|t| t.id.clone()))
    }

    pub fn select_first_two_open(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        for t in self.todos.iter().filter(|t| !t.completed).take(2) {
            self.selected.insert(t.id.clone());
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn render_row(
        &self,
        todo: TodoItem,
        projects: &[ProjectOption],
        subtasks: &[SubtaskItem],
        expanded_subtasks: &Option<String>,
        subtask_input: &gpui_kit::Entity<InputState>,
        selected_ids: &std::collections::HashSet<String>,
        markdown_descriptions: &std::collections::HashMap<String, String>,
        kb_focused: Option<&str>,
        handle: gpui_kit::Entity<TodoView>,
    ) -> AnyElement {
        let id = todo.id.clone();
        let completed = todo.completed;
        let is_selected = selected_ids.contains(&id);
        let is_kb_focused = kb_focused == Some(id.as_str());
        let markdown_description = markdown_descriptions
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let today = chrono::Local::now().date_naive();
        let (due_label, overdue_date) = format_due_label(&todo.due_date, today);
        let project = if todo.project_id.trim().is_empty() {
            None
        } else {
            projects.iter().find(|p| p.id == todo.project_id)
        };
        let title_color = if completed {
            super::ui_style::muted_c()
        } else {
            super::ui_style::text_c()
        };
        let due_color = if overdue_date && !completed {
            color(0xf87171)
        } else {
            super::ui_style::muted_c()
        };
        let prio = todo.priority.clone();
        let p_color = priority_color(&prio);
        let is_expanded = expanded_subtasks.as_deref() == Some(id.as_str());

        let row_handle = handle.clone();
        let check_handle = handle.clone();
        let check_id = id.clone();
        let select_handle = handle.clone();
        let select_id = id.clone();
        let sub_handle = handle.clone();
        let sub_id = id.clone();
        let edit_handle = handle.clone();
        let edit_id = id.clone();
        let del_handle = handle.clone();
        let del_id = id.clone();
        let row_click_handle = handle.clone();
        let row_click_id = id.clone();
        let row_focus = self.focus_handle.clone();
        let detail_edit_handle = handle.clone();
        let detail_edit_id = id.clone();

        let mut meta = h_flex().gap_1().items_center().flex_shrink_0();
        if !due_label.is_empty() {
            meta = meta.child(
                Label::new(due_label)
                    .text_xs()
                    .text_color(due_color)
                    .id(ElementId::Name(format!("todo-due-{}-badge", id).into())),
            );
        }
        if !prio.is_empty() {
            meta = meta.child(
                div()
                    .id(ElementId::Name(format!("todo-priority-{}", id).into()))
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(3.))
                    .bg(super::ui_style::tinted(p_color, 0.16))
                    .child(Label::new(priority_label(&prio)).text_xs().text_color(color(p_color))),
            );
        }
        if !todo.tag.is_empty() {
            meta = meta.child(
                div()
                    .id(ElementId::Name(format!("todo-tag-{}-badge", id).into()))
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(3.))
                    .bg(super::ui_style::tinted(0x5fc8f5, 0.12))
                    .child(
                        Label::new(format!("#{}", todo.tag))
                            .text_xs()
                            .text_color(color(0x5fc8f5)),
                    ),
            );
        }
        if let Some(p) = project {
            let pc = parse_hex_color(&p.color);
            meta = meta.child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(3.))
                    .bg(color(pc))
                    .child(Label::new(p.name.clone()).text_xs().text_color(color(0xffffff))),
            );
        }
        meta = meta.child(
            h_flex().gap_0().items_center()
                .child(
                    Button::new(ElementId::Name(format!("todo-subtasks-btn-{}", id).into()))
                        .ghost()
                        .xsmall()
                        .label(if is_expanded { "▾" } else { "▸" })
                        .tooltip(if is_expanded { "收起详情" } else { "展开详情" })
                        .on_click(move |_, _, app| {
                            app.stop_propagation();
                            let _ = sub_handle.update(app, |v, cx| {
                                v.toggle_subtasks_panel(sub_id.clone(), cx)
                            });
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("todo-edit-btn-{}", id).into()))
                        .ghost()
                        .xsmall()
                        .label("✎")
                        .tooltip("编辑")
                        .on_click(move |_, _, app| {
                            app.stop_propagation();
                            let _ = edit_handle.update(app, |v, cx| {
                                v.open_edit_modal_for(edit_id.clone(), cx)
                            });
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("todo-delete-btn-{}", id).into()))
                        .ghost()
                        .xsmall()
                        .label("×")
                        .tooltip("删除")
                        .on_click(move |_, _, app| {
                            app.stop_propagation();
                            let _ = del_handle.update(app, |v, cx| {
                                v.open_delete_confirm(del_id.clone(), cx)
                            });
                        }),
                ),
        );

        let mut row_wrap = v_flex()
            .id(ElementId::Name(format!("todo-row-wrap-{}", id).into()))
            .flex_shrink_0()
            .w_full()
            .gap_0();
        let main = h_flex()
            .id(ElementId::Name(format!("todo-row-{}", id).into()))
            .h(px(44.))
            .w_full()
            .items_center()
            .gap_2()
            .px(px(12.))
            .border_b_1()
            .border_color(super::ui_style::border_c())
            .when(is_kb_focused, |d| {
                d.bg(super::ui_style::tinted(super::ui_style::primary_hex(), 0.10))
            })
            .when(!completed && !is_kb_focused, |d| {
                d.hover(|s| s.bg(super::ui_style::tinted(super::ui_style::primary_hex(), 0.05)))
            })
            .cursor_pointer()
            .on_click(move |_, window, app| {
                window.focus(&row_focus, app);
                let _ = row_click_handle.update(app, |v, cx| {
                    v.toggle_subtasks_panel(row_click_id.clone(), cx)
                });
            })
            .child(
                Checkbox::new(ElementId::Name(format!("todo-select-{}", id).into()))
                    .checked(is_selected)
                    .tooltip("选择任务（批量操作）")
                    .accessibility_label(format!("选择任务 {}", todo.text))
                    .on_click(move |checked, _, app| {
                        app.stop_propagation();
                        let _ = select_handle.update(app, |v, cx| {
                            v.set_selected(&select_id, *checked, cx)
                        });
                    }),
            )
            .child(
                Checkbox::new(ElementId::Name(format!("todo-check-{}", id).into()))
                    .checked(completed)
                    .tooltip("标记完成")
                    .accessibility_label(format!("完成 {}", todo.text))
                    .on_click(move |_, _, app| {
                        app.stop_propagation();
                        let _ = check_handle.update(app, |v, cx| v.toggle_todo(check_id.clone(), cx));
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .child(Label::new(todo.text.clone()).text_sm().text_color(title_color)),
            )
            .child(meta);
        row_wrap = row_wrap.child(main);
        if is_expanded {
            let mut panel = v_flex()
                .id(ElementId::Name(format!("todo-detail-panel-{}", id).into()))
                .w_full()
                .pl(px(44.))
                .pr(px(12.))
                .py(px(10.))
                .gap_2()
                .bg(super::ui_style::surface_alt_c())
                .border_b_1()
                .border_color(super::ui_style::border_c());
            // 原版 TodoItem 展开详情：简要描述（无 markdown 时） / Markdown 详细描述 / 标签元信息
            if !todo.description.trim().is_empty() {
                panel = panel.child(
                    v_flex()
                        .id(ElementId::Name(format!("todo-detail-desc-{}", id).into()))
                        .gap_1()
                        .child(
                            Label::new("描述")
                                .text_xs()
                                .text_color(super::ui_style::muted_c()),
                        )
                        .child(
                            Label::new(todo.description.clone())
                                .text_sm()
                                .text_color(super::ui_style::text_c()),
                        ),
                );
            }
            if !markdown_description.trim().is_empty() {
                panel = panel.child(
                    v_flex()
                        .id(ElementId::Name(format!("todo-detail-markdown-{}", id).into()))
                        .gap_1()
                        .child(
                            Label::new("详细描述")
                                .text_xs()
                                .text_color(super::ui_style::muted_c()),
                        )
                        .child(
                            div()
                                .w_full()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(super::ui_style::border_c())
                                .bg(super::ui_style::card_bg())
                                .px(px(8.))
                                .py(px(6.))
                                .child(
                                    Label::new(markdown_description.clone())
                                        .text_sm()
                                        .text_color(super::ui_style::text_c()),
                                ),
                        ),
                );
            }
            let mut detail_meta = h_flex()
                .id(ElementId::Name(format!("todo-detail-meta-{}", id).into()))
                .gap_2()
                .items_center()
                .flex_wrap();
            if !todo.tag.is_empty() {
                detail_meta = detail_meta.child(
                    Label::new(format!("标签 #{}", todo.tag))
                        .text_xs()
                        .text_color(super::ui_style::primary_c()),
                );
            }
            if !todo.due_date.is_empty() {
                detail_meta = detail_meta.child(
                    Label::new(format!("截止 {}", todo.due_date))
                        .text_xs()
                        .text_color(super::ui_style::muted_c()),
                );
            }
            if !todo.priority.is_empty() {
                detail_meta = detail_meta.child(
                    Label::new(format!("优先级 {}", priority_label(&todo.priority)))
                        .text_xs()
                        .text_color(super::ui_style::muted_c()),
                );
            }
            if !todo.project_id.is_empty() {
                let pname = project.map(|p| p.name.clone()).unwrap_or_else(|| todo.project_id.clone());
                detail_meta = detail_meta.child(
                    Label::new(format!("项目 {}", pname))
                        .text_xs()
                        .text_color(super::ui_style::muted_c()),
                );
            }
            let rule = RepeatRule {
                repeat_type: todo.repeat_type.clone(),
                interval: todo.repeat_interval,
                end_date: todo.repeat_end_date.clone(),
            };
            if rule.is_active() {
                detail_meta = detail_meta.child(
                    Label::new(format!("重复 {}", rule.label()))
                        .text_xs()
                        .text_color(super::ui_style::muted_c()),
                );
            }
            detail_meta = detail_meta.child(
                Button::new(ElementId::Name(format!("todo-detail-edit-{}", id).into()))
                    .outline()
                    .xsmall()
                    .label("编辑详情")
                    .on_click(move |_, _, app| {
                        let _ = detail_edit_handle.update(app, |v, cx| {
                            v.open_edit_modal_for(detail_edit_id.clone(), cx)
                        });
                    }),
            );
            panel = panel.child(detail_meta);
            panel = panel.child(
                Label::new("子任务")
                    .text_xs()
                    .text_color(super::ui_style::muted_c()),
            );
            for (sidx, sub) in subtasks.iter().enumerate() {
                let sh = row_handle.clone();
                let sid = sub.id.clone();
                let scid = sub.id.clone();
                panel = panel.child(
                    h_flex()
                        .id(ElementId::Name(format!("subtask-row-{}-{}", sidx, sid).into()))
                        .gap_2()
                        .items_center()
                        .child(
                            Checkbox::new(ElementId::Name(format!("subtask-check-{}", sid).into()))
                                .checked(sub.completed)
                                .on_click(move |_, _, app| {
                                    let _ = sh.update(app, |v, cx| v.toggle_subtask(scid.clone(), cx));
                                }),
                        )
                        .child(Label::new(sub.text.clone()).text_sm().text_color(super::ui_style::text_c())),
                );
            }
            let sh = row_handle.clone();
            let tid = id.clone();
            panel = panel.child(
                h_flex().gap_2().items_center()
                    .child(Input::new(subtask_input).flex_1())
                    .child(
                        Button::new(ElementId::Name(format!("subtask-add-btn-{}", tid).into()))
                            .xsmall()
                            .label("加子任务")
                            .on_click(move |_, _, app| {
                                let _ = sh.update(app, |v, cx| v.add_subtask(tid.clone(), cx));
                            }),
                    ),
            );
            row_wrap = row_wrap.child(panel);
        }
        row_wrap.into_any_element()
    }
}

impl Render for TodoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        if !self.focus_initialized {
            self.focus_initialized = true;
            cx.defer_in(window, |v, win, cx| {
                win.focus(&v.focus_handle, cx);
            });
        }

        let visible = query_todos(&self.todos, &self.filter, self.sort);
        let active_items: Vec<TodoItem> = visible.iter().filter(|t| !t.completed).cloned().collect();
        let done_items: Vec<TodoItem> = visible.iter().filter(|t| t.completed).cloned().collect();
        let active_groups = group_todos_by_project(&active_items, &self.projects);
        let done_groups = group_todos_by_project(&done_items, &self.projects);
        let total = self.todos.len();
        let completed = completed_count(&self.todos);
        let open = open_count(&self.todos);
        let percent = if total == 0 { 0.0 } else { completed as f32 * 100.0 / total as f32 };
        let primary = super::ui_style::color(0x5fc8f5);
        let this = cx.entity().clone();
        let subtasks = self.subtasks.clone();
        let expanded_subtasks = self.expanded_subtasks.clone();
        let projects = self.projects.clone();
        let subtask_input = self.subtask_input.clone();
        let selected_ids = self.selected.clone();
        let markdown_descriptions = self.markdown_descriptions.clone();
        let flat_active_ids: Vec<String> = active_groups
            .iter()
            .flat_map(|g| g.todos.iter().map(|t| t.id.clone()))
            .collect();
        let kb_focused_id = self
            .nav_index
            .and_then(|i| flat_active_ids.get(i).cloned());
        let has_kb_focus = kb_focused_id.is_some();

        // 列表分组渲染（活动 / 已完成分组；每行固定高度，彻底消除旧布局断层）
        let render_groups = |groups: Vec<TodoGroup>, prefix: &'static str| -> Vec<AnyElement> {
            let mut out: Vec<AnyElement> = Vec::new();
            for (gi, group) in groups.into_iter().enumerate() {
                let color_u32 = if group.has_project {
                    parse_hex_color(&group.project_color)
                } else {
                    0x8b99ad
                };
                let header = h_flex()
                    .id(ElementId::Name(format!("todo-{}-group-{}", prefix, gi).into()))
                    .h(px(34.))
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px(px(8.))
                    .border_b_1()
                    .border_color(super::ui_style::border_c())
                    .child(
                        div()
                            .w(px(3.))
                            .h(px(16.))
                            .rounded(px(2.))
                            .bg(if group.has_project { color(color_u32) } else { super::ui_style::border_c() }),
                    )
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(if group.has_project { color(color_u32) } else { color(0x6b7280) }),
                    )
                    .child(
                        Label::new(group.project_name.clone())
                            .text_sm()
                            .text_color(if group.has_project {
                                super::ui_style::text_c()
                            } else {
                                super::ui_style::muted_c()
                            }),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(8.))
                            .bg(super::ui_style::tinted(0x8b99ad, 0.14))
                            .child(
                                Label::new(group.todos.len().to_string())
                                    .text_xs()
                                    .text_color(super::ui_style::muted_c()),
                            ),
                    );
                out.push(header.into_any_element());
                for todo in group.todos {
                    out.push(self.render_row(
                        todo,
                        &projects,
                        &subtasks,
                        &expanded_subtasks,
                        &subtask_input,
                        &selected_ids,
                        &markdown_descriptions,
                        kb_focused_id.as_deref(),
                        this.clone(),
                    ));
                }
            }
            out
        };

        // ---------- 页头 / 快速输入 / 单行工具栏 ----------
        let quick_text = self.input.read(cx).value().to_string();
        let show_quick_controls = !quick_text.is_empty();
        let qp_prio = self.quick_priority.clone();
        let qp_color = priority_color(&qp_prio);
        let qp_label = priority_label(&qp_prio);

        let header = super::ui_style::page_header(
            "todo-page-header",
            "工作台", "todo-eyebrow",
            "任务", "todo-page-title",
            "今日待办与任务清单", "todo-page-subtitle",
            None,
            None,
        );

        let mut quick = h_flex()
            .id("todo-quick-add")
            .items_center()
            .gap_2()
            .px(px(16.))
            .py(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(super::ui_style::border_c())
            .bg(super::ui_style::card_bg())
            .child(Label::new("+").text_base().text_color(super::ui_style::muted_c()))
            .child(Input::new(&self.input).flex_1());
        if show_quick_controls {
            quick = quick
                .child(
                    Button::new("todo-quick-prio-cycle")
                        .ghost()
                        .xsmall()
                        .label(format!("● {}", qp_label))
                        .text_color(color(qp_color))
                        .on_click(cx.listener(|v, _, _, cx| v.cycle_quick_priority(cx))),
                )
                .child(
                    div()
                        .w(px(150.))
                        .flex_shrink_0()
                        .child(self.d_quick_project.element("todo-quick-project", 150.)),
                );
        }

        let toolbar = h_flex()
            .id("todo-toolbar")
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w(px(0.))
                    .child(div().w(px(300.)).max_w(px(520.)).flex_1().child(Input::new(&self.search_input)))
                    .child(
                        div()
                            .w(px(96.))
                            .flex_shrink_0()
                            .child(self.d_status.element("todo-status-filter", 96.)),
                    )
                    .child(
                        div()
                            .w(px(130.))
                            .flex_shrink_0()
                            .child(self.d_sort.element("todo-sort-select", 130.)),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(12.))
                            .bg(super::ui_style::tinted(0x8b99ad, 0.14))
                            .child(
                                Label::new(format!("{} 进行中", open))
                                    .text_xs()
                                    .text_color(super::ui_style::text_c())
                                    .id("todo-open-badge"),
                            ),
                    )
                    .child(
                        Button::new("todo-export-btn")
                            .outline()
                            .xsmall()
                            .label("导出 ▾")
                            .tooltip("导出任务")
                            .on_click(cx.listener(|v, _, _, cx| v.toggle_export_menu(cx))),
                    )
                    .child(
                        Button::new("todo-open-advanced")
                            .outline()
                            .xsmall()
                            .label("+ 更多")
                            .on_click(cx.listener(|v, _, _, cx| v.open_add_modal(cx))),
                    ),
            );

        let progress = (total > 0).then(|| {
            div()
                .id("todo-progress")
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(Label::new("今日进度").text_sm().text_color(super::ui_style::text_c()))
                        .child(
                            Label::new(format!("{}/{}", completed, total))
                                .text_xs()
                                .text_color(super::ui_style::muted_c()),
                        ),
                )
                .child(
                    div()
                        .h(px(8.))
                        .w_full()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(super::ui_style::border_c())
                        .child(
                            div()
                                .h_full()
                                .w(relative((percent / 100.0).clamp(0.0, 1.0)))
                                .rounded_full()
                                .bg(primary)
                                .id("todo-progress-fill"),
                        ),
                )
        });

        // ---------- 列表 ----------
        let mut list = v_flex()
            .id("todo-list")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .gap_0()
            .child(
                v_flex().id("todo-list-body").w_full().gap_0().flex_shrink_0()
                    .children(render_groups(active_groups, "active")),
            );

        let show_done = !done_items.is_empty()
            && self.filter.status != StatusFilter::Open
            && self.filter.search.trim().is_empty();
        if show_done {
            let expanded_done = self.show_completed || self.filter.status == StatusFilter::Completed;
            let done_toggle = Button::new("todo-toggle-completed")
                .ghost()
                .xsmall()
                .label(format!(
                    "{} 已完成 ({})",
                    if expanded_done { "∨" } else { ">" },
                    done_items.len()
                ))
                .on_click(cx.listener(|v, _, _, cx| { v.show_completed = !v.show_completed; cx.notify(); }))
                .into_any_element();
            let mut done_sec = v_flex()
                .id("todo-completed-section")
                .w_full()
                .flex_shrink_0()
                .gap_0()
                .child(h_flex().px(px(4.)).py(px(4.)).items_center().child(done_toggle));
            if expanded_done {
                done_sec = done_sec.child(
                    v_flex().id("todo-completed-body").w_full().gap_0().flex_shrink_0()
                        .children(render_groups(done_groups, "done")),
                );
            }
            list = list.child(done_sec);
        }

        let visible_empty = active_items.is_empty() && done_items.is_empty();
        if self.loading && self.todos.is_empty() {
            list = list.child(
                v_flex().id("todo-loading").py_8().items_center().gap_2()
                    .child(Label::new("正在读取任务…").text_sm().text_color(super::ui_style::muted_c())),
            );
        } else if visible_empty {
            if self.todos.is_empty() && self.filter.search.trim().is_empty() {
                list = list.child(
                    v_flex().id("todo-empty").py(px(64.)).items_center().justify_center().gap_2()
                        .child(Label::new("✓").text_xl().text_color(super::ui_style::muted_c()))
                        .child(Label::new("还没有任务").text_base().text_color(super::ui_style::text_c()))
                        .child(
                            Label::new("在上方输入框添加你的第一个任务")
                                .text_sm()
                                .text_color(super::ui_style::muted_c()),
                        ),
                );
            } else {
                list = list.child(
                    v_flex().id("todo-no-match").py(px(48.)).items_center().gap_1()
                        .child(
                            Label::new("没有找到匹配的任务，尝试调整筛选条件")
                                .text_sm()
                                .text_color(super::ui_style::muted_c()),
                        ),
                );
            }
        }

        let clear_btn = (completed > 0 && self.filter.status == StatusFilter::All).then(|| {
            Button::new("todo-clear-completed")
                .ghost()
                .xsmall()
                .label("清空已完成")
                .on_click(cx.listener(|v, _, _, cx| v.open_clear_completed_confirm(cx)))
        });

        let kb_hint = has_kb_focus.then(|| {
            h_flex()
                .id("todo-kbd-hint")
                .items_center()
                .gap_2()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(super::ui_style::tinted(0x8b99ad, 0.10))
                .child(
                    Label::new("↑↓ 浏览  Enter 展开  Space 完成  Del 删除  1/2/3 优先级")
                        .text_xs()
                        .text_color(super::ui_style::muted_c()),
                )
        });

        let selected_count = batch_delete_ids(&self.todos, &self.selected).len();
        let batch_bar = (selected_count > 0 || clear_btn.is_some()).then(|| {
            let mut bar = h_flex()
                .id("todo-batch-bar")
                .w_full()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap_3();
            if selected_count > 0 {
                bar = bar.child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("todo-batch-complete")
                                .success()
                                .small()
                                .label(format!("完成 ({})", selected_count))
                                .on_click(cx.listener(|v, _, _, cx| v.batch_complete(cx))),
                        )
                        .child(
                            Button::new("todo-batch-delete")
                                .danger()
                                .small()
                                .label(format!("删除 ({})", selected_count))
                                .on_click(cx.listener(|v, _, _, cx| v.open_batch_delete_confirm(cx))),
                        )
                        .child(
                            Button::new("todo-batch-cancel")
                                .ghost()
                                .xsmall()
                                .label("取消选择")
                                .on_click(cx.listener(|v, _, _, cx| v.clear_selection(cx))),
                        ),
                );
            } else {
                bar = bar.child(div());
            }
            if let Some(btn) = clear_btn {
                bar = bar.child(btn);
            }
            bar
        });

        let mut page = v_flex()
            .id("todo-root")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_3()
            .child(header)
            .child(quick)
            .child(toolbar)
            .when_some(progress, |q, p| q.child(p))
            .when_some(kb_hint, |q, h| q.child(h))
            .child(list)
            .when_some(batch_bar, |q, b| q.child(b));
        if let Some(status) = self.status.clone() {
            page = page.child(
                Label::new(status)
                    .text_xs()
                    .text_color(super::ui_style::muted_c())
                    .id("todo-status"),
            );
        }

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .min_h(px(0.))
            .overflow_hidden()
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|v, ev: &KeyDownEvent, window, cx| {
                v.handle_key_down(ev, window, cx)
            }))
            .child(page);

        // ---------- 导出菜单（根级浮层，避免被后续内容遮挡） ----------
        if self.export_menu_open {
            let h_bg = cx.entity().clone();
            root = root.child(
                div()
                    .id("todo-export-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(move |_, _, app| {
                        let _ = h_bg.update(app, |v, cx| v.close_export_menu(cx));
                    }),
            );
            let item = |id: &'static str, label: &'static str, kind: &'static str| {
                let h = cx.entity().clone();
                div()
                    .id(id)
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(super::ui_style::tinted(super::ui_style::primary_hex(), 0.12)))
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |v, cx| v.export_todos_as(kind, cx));
                    })
                    .child(Label::new(label).text_sm().text_color(super::ui_style::text_c()))
                    .into_any_element()
            };
            root = root.child(
                v_flex()
                    .id("todo-export-menu")
                    .occlude()
                    .absolute()
                    .top(px(176.))
                    .right(px(24.))
                    .w(px(210.))
                    .p_1()
                    .gap_0p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::card_bg())
                    .child(item("todo-export-json", "导出 JSON", "json"))
                    .child(item("todo-export-markdown", "导出 Markdown", "markdown"))
                    .child(item("todo-export-word", "导出 Word", "word")),
            );
        }

        // ---------- 添加/编辑任务居中 Modal ----------
        let form_modal = self.form_open.then(|| {
            let is_edit = self.form_id.is_some();
            let title = if is_edit { "编辑任务" } else { "添加任务" };
            let save_label = if is_edit { "保存" } else { "添加任务" };
            let modal = card("todo-task-modal")
                .w(px(520.))
                .flex()
                .flex_col()
                .gap_3()
                .px(px(24.))
                .py(px(20.))
                .child(
                    h_flex().justify_between().items_center()
                        .child(Label::new(title).text_lg().text_color(super::ui_style::text_c()).id("todo-modal-title"))
                        .child(
                            Button::new("todo-modal-close")
                                .ghost()
                                .xsmall()
                                .label("×")
                                .on_click(cx.listener(|v, _, _, cx| v.close_form(cx))),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(Label::new("任务内容 *").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Input::new(&self.f_text).id("todo-modal-text")),
                )
                .child(
                    h_flex().gap_3().items_start()
                        .child(
                            v_flex().w(px(146.)).gap_1()
                                .child(Label::new("优先级").text_xs().text_color(super::ui_style::muted_c()))
                                .child(self.d_form_priority.element("todo-modal-priority", 146.)),
                        )
                        .child(
                            v_flex().w(px(146.)).gap_1()
                                .child(Label::new("截止日期").text_xs().text_color(super::ui_style::muted_c()))
                                .child(Input::new(&self.f_due).id("todo-modal-due")),
                        )
                        .child(
                            v_flex().w(px(146.)).gap_1()
                                .child(Label::new("标签").text_xs().text_color(super::ui_style::muted_c()))
                                .child(self.d_form_tag.element("todo-modal-tag", 146.)),
                        ),
                )
                .when(self.f_tag == "__custom__", |m| m.child(
                    v_flex().gap_1()
                        .child(Label::new("自定义标签").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Input::new(&self.f_custom_tag).id("todo-modal-custom-tag")),
                ))
                .child(
                    h_flex().gap_3().items_start()
                        .child(
                            v_flex().w(px(226.)).gap_1()
                                .child(Label::new("项目").text_xs().text_color(super::ui_style::muted_c()))
                                .child(self.d_form_project.element("todo-modal-project", 226.)),
                        )
                        .child(
                            v_flex().w(px(226.)).gap_1()
                                .child(Label::new("重复").text_xs().text_color(super::ui_style::muted_c()))
                                .child(self.d_form_repeat.element("todo-modal-repeat", 226.)),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(Label::new("描述").text_xs().text_color(super::ui_style::muted_c()))
                        .child(div().id("todo-modal-desc").h(px(72.)).child(Textarea::new(&self.f_desc))),
                )
                .child(
                    v_flex().gap_1()
                        .child(Label::new("详细描述 (Markdown)").text_xs().text_color(super::ui_style::muted_c()))
                        .child(div().id("todo-modal-markdown").h(px(72.)).child(Textarea::new(&self.f_markdown))),
                )
                .when(!self.form_error.is_empty(), |m| m.child(
                    Label::new(self.form_error.clone())
                        .text_xs()
                        .text_color(color(0xf87171))
                        .id("todo-modal-error"),
                ))
                .child(
                    h_flex().justify_end().gap_2().pt_1()
                        .child(
                            Button::new("todo-modal-cancel")
                                .label("取消")
                                .on_click(cx.listener(|v, _, _, cx| v.close_form(cx))),
                        )
                        .child(
                            Button::new("todo-modal-save")
                                .primary()
                                .label(save_label)
                                .on_click(cx.listener(|v, _, _, cx| v.save_modal(cx))),
                        ),
                );
            modal_overlay("todo-form-overlay", modal).into_any_element()
        });

        // ---------- 删除确认居中 Modal ----------
        let delete_modal = self.confirm_delete.as_ref().and_then(|id| {
            let todo = self.todos.iter().find(|t| &t.id == id);
            let name = todo.map(|t| t.text.clone()).unwrap_or_default();
            let did = id.clone();
            Some(modal_overlay(
                "todo-delete-overlay",
                card("todo-delete-dialog")
                    .w(px(400.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                Label::new("确认删除")
                                    .text_lg()
                                    .text_color(super::ui_style::text_c())
                                    .id("todo-delete-title"),
                            )
                            .child(
                                super::ui_style::modal_close_btn("todo-delete-close")
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel_delete(cx))),
                            ),
                    )
                    .child(
                        Label::new(format!("确定删除任务「{}」？", name))
                            .text_sm()
                            .text_color(super::ui_style::text_c())
                            .id("todo-delete-text"),
                    )
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(
                                Button::new("todo-delete-cancel")
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel_delete(cx))),
                            )
                            .child(
                                Button::new("todo-delete-confirm")
                                    .danger()
                                    .label("确认删除")
                                    .on_click(cx.listener(move |v, _, _, cx| v.delete_todo(did.clone(), cx))),
                            ),
                    ),
            )
            .into_any_element())
        });

        // ---------- 清空已完成确认居中 Modal ----------
        let clear_modal = self.confirm_clear_completed.then(|| {
            let n = completed_count(&self.todos);
            modal_overlay(
                "todo-clear-overlay",
                card("todo-clear-dialog")
                    .w(px(420.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                Label::new("确认清空")
                                    .text_lg()
                                    .text_color(super::ui_style::text_c())
                                    .id("todo-clear-title"),
                            )
                            .child(
                                super::ui_style::modal_close_btn("todo-clear-close")
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel_clear_completed(cx))),
                            ),
                    )
                    .child(
                        Label::new(format!("确定清空 {} 条已完成任务吗？此操作不可撤销。", n))
                            .text_sm()
                            .text_color(super::ui_style::text_c())
                            .id("todo-clear-text"),
                    )
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(
                                Button::new("todo-clear-cancel")
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel_clear_completed(cx))),
                            )
                            .child(
                                Button::new("todo-clear-confirm")
                                    .danger()
                                    .label("确认清空")
                                    .on_click(cx.listener(|v, _, _, cx| v.clear_completed(cx))),
                            ),
                    ),
            )
            .into_any_element()
        });

        // ---------- 批量删除确认居中 Modal ----------
        let batch_delete_modal = self.confirm_batch_delete.then(|| {
            let n = batch_delete_ids(&self.todos, &self.selected).len();
            modal_overlay(
                "todo-batch-delete-overlay",
                card("todo-batch-delete-dialog")
                    .w(px(420.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                Label::new("确认删除")
                                    .text_lg()
                                    .text_color(super::ui_style::text_c())
                                    .id("todo-batch-delete-title"),
                            )
                            .child(
                                super::ui_style::modal_close_btn("todo-batch-delete-close")
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel_batch_delete(cx))),
                            ),
                    )
                    .child(
                        Label::new(format!("确定删除选中的 {} 条任务吗？此操作不可撤销。", n))
                            .text_sm()
                            .text_color(super::ui_style::text_c())
                            .id("todo-batch-delete-text"),
                    )
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(
                                Button::new("todo-batch-delete-cancel")
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel_batch_delete(cx))),
                            )
                            .child(
                                Button::new("todo-batch-delete-confirm")
                                    .danger()
                                    .label("确认删除")
                                    .on_click(cx.listener(|v, _, _, cx| v.batch_delete(cx))),
                            ),
                    ),
            )
            .into_any_element()
        });

        if let Some(ov) = form_modal {
            root.child(ov).into_any_element()
        } else if let Some(ov) = delete_modal {
            root.child(ov).into_any_element()
        } else if let Some(ov) = clear_modal {
            root.child(ov).into_any_element()
        } else if let Some(ov) = batch_delete_modal {
            root.child(ov).into_any_element()
        } else {
            root.into_any_element()
        }
    }
}
