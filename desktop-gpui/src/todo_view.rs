//! 「待办」真实数据页：新增/勾选/编辑/删除/筛选/子任务，全部经 CoreBridge 直连 core。

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::ui_style::card;
use super::todo_state::{
    RepeatRule, SubtaskItem, TodoFilter, TodoItem, TodoSort, apply_edit, apply_subtask_toggle, apply_toggle,
    completed_count, normalize_new_text, open_count, order_items_to_json, parse_subtasks, parse_tags,
    parse_todos, query_todos, reorder_todos, move_todo_by, todos_to_json, todos_to_markdown, TodoForm,
};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px,
};
use serde_json::json;

pub struct TodoView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    todos: Vec<TodoItem>,
    tags: Vec<String>,
    filter: TodoFilter,
    loading: bool,
    status: Option<String>,
    input: gpui_kit::Entity<InputState>,
    edit_title: gpui_kit::Entity<InputState>,
    edit_due: gpui_kit::Entity<InputState>,
    subtask_input: gpui_kit::Entity<InputState>,
    search_input: gpui_kit::Entity<InputState>,
    quick_priority: String,
    sort: TodoSort,
    selected: std::collections::HashSet<String>,
    export_status: String,
    confirm_action: Option<String>,
    m_open: bool,
    m_form: TodoForm,
    m_text: gpui_kit::Entity<InputState>,
    m_tag: gpui_kit::Entity<InputState>,
    m_desc: gpui_kit::Entity<TextareaState>,
    m_due: gpui_kit::Entity<InputState>,
    m_repeat_interval: gpui_kit::Entity<InputState>,
    m_repeat_end: gpui_kit::Entity<InputState>,
    m_repeat_rule: RepeatRule,
    m_error: String,
    editing: Option<String>,
    confirm_delete: Option<String>,
    expanded_subtasks: Option<String>,
    subtasks: Vec<SubtaskItem>,
    dragging: Option<String>,
}

impl TodoView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入新待办，回车或点添加")
        });
        let edit_title = cx.new(|cx| InputState::new(window, cx).placeholder("标题"));
        let edit_due = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let subtask_input = cx.new(|cx| InputState::new(window, cx).placeholder("新子任务，回车添加"));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索标题/描述…"));
        let m_text = cx.new(|cx| InputState::new(window, cx).placeholder("任务标题（必填）"));
        let m_tag = cx.new(|cx| InputState::new(window, cx).placeholder("标签 tag，如 ops / release"));
        let m_desc = cx.new(|cx| TextareaState::new(window, cx));
        let m_due = cx.new(|cx| InputState::new(window, cx).placeholder("截止日期 YYYY-MM-DD，可留空"));
        let m_repeat_interval = cx.new(|cx| InputState::new(window, cx).placeholder("间隔天数/周数"));
        let m_repeat_end = cx.new(|cx| InputState::new(window, cx).placeholder("结束日期 YYYY-MM-DD，可留空"));
        cx.subscribe(&search_input, |this, _input, event, cx| match event {
            InputEvent::Change => {
                this.filter.search = this.search_input.read(cx).value().to_string();
                cx.notify();
            }
            _ => {}
        }).detach();
        cx.subscribe(&input, |this, _input, event, cx| match event {
            InputEvent::PressEnter { .. } => this.add_todo(cx),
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
        let mut view = Self {
            bridge,
            window: window.window_handle(),
            todos: Vec::new(),
            tags: Vec::new(),
            filter: TodoFilter::default(),
            loading: false,
            status: None,
            input,
            edit_title,
            edit_due,
            subtask_input,
            search_input,
            quick_priority: "medium".into(),
            sort: TodoSort::Default,
            selected: std::collections::HashSet::new(),
            confirm_action: None,
            export_status: String::new(),
            m_open: false,
            m_form: TodoForm::default(),
            m_text, m_tag, m_desc, m_due,
            m_repeat_interval, m_repeat_end,
            m_repeat_rule: RepeatRule::default(),
            m_error: String::new(),
            editing: None,
            confirm_delete: None,
            expanded_subtasks: None,
            subtasks: Vec::new(),
            dragging: None,
        };
        view.reload(cx);
        view
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        });
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.status = None;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let (todos, tags) = tokio::join!(core.get_all_todos(), core.get_all_tags());
                Ok((todos?, tags?))
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.loading = false;
                    match result {
                        Ok((todos_value, tags_value)) => match parse_todos(&todos_value) {
                            Ok(todos) => {
                                this.todos = todos;
                                this.tags = parse_tags(&tags_value);
                                this.status = None;
                                if std::env::var("SUPERTOOL_LITE_M4_DEMO").as_deref() == Ok("todos")
                                    && this.expanded_subtasks.is_none()
                                    && let Some(first) = this.todos.first().cloned()
                                {
                                    this.toggle_subtasks_panel(first.id, cx);
                                }
                            }
                            Err(e) => this.status = Some(format!("解析待办失败: {}", e)),
                        },
                        Err(e) => this.status = Some(e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn add_todo(&mut self, cx: &mut Context<Self>) {
        let raw = self.input.read(cx).value().to_string();
        let Some(text) = normalize_new_text(&raw) else {
            return;
        };
        let priority = self.quick_priority.clone();
        self.set_input(&self.input, "", cx);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.add_todo(json!({"text": text, "priority": priority})).await },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => this.reload(cx),
                    Err(e) => {
                        this.status = Some(format!("新增待办失败: {}", e));
                        cx.notify();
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
                // 循环待办：完成时由 core 计算下一期 dueDate 并生成新实例（尊重 repeatEndDate）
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

    /// 拖拽落点或上移/下移后调用 core `update_todos_order` 持久化排序。
    pub fn apply_order(&mut self, order: Vec<(String, i64)>, cx: &mut Context<Self>) {
        let items = order_items_to_json(&order);
        self.dragging = None;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.update_todos_order(items).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = res {
                        this.status = Some(format!("排序保存失败: {}", e));
                    }
                    this.reload(cx);
                });
            },
        );
    }

    pub fn reorder_drop(&mut self, src: String, target: String, insert_after: bool, cx: &mut Context<Self>) {
        if src == target {
            self.dragging = None;
            cx.notify();
            return;
        }
        let order = reorder_todos(&self.todos, &src, &target, insert_after);
        self.apply_order(order, cx);
    }

    pub fn move_row(&mut self, id: String, delta: isize, cx: &mut Context<Self>) {
        if let Some(order) = move_todo_by(&self.todos, &id, delta) {
            self.apply_order(order, cx);
        }
    }

    pub fn begin_edit(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(item) = self.todos.iter().find(|t| t.id == id).cloned() {
            self.editing = Some(id.clone());
            self.confirm_delete = None;
            self.set_input(&self.edit_title, &item.text, cx);
            self.set_input(&self.edit_due, &item.due_date, cx);
            cx.notify();
        }
    }

    pub fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing.clone() else { return };
        let title = self.edit_title.read(cx).value().to_string();
        let due = self.edit_due.read(cx).value().to_string();
        // 从当前编辑区优先级按钮保存；默认取当前待办优先级
        let priority = self
            .todos
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.priority.clone())
            .unwrap_or_else(|| "medium".into());
        if let Err(e) = apply_edit(&mut self.todos, &id, &title, &priority, &due) {
            self.status = Some(format!("编辑校验失败: {}", e));
            cx.notify();
            return;
        }
        self.editing = None;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.update_todo(json!({"id": id, "text": title, "priority": priority, "dueDate": due})).await
            },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => this.reload(cx),
                    Err(e) => {
                        this.status = Some(format!("保存待办失败: {}", e));
                        this.reload(cx);
                    }
                });
            },
        );
    }

    pub fn set_edit_priority(&mut self, priority: &str, cx: &mut Context<Self>) {
        if let Some(id) = self.editing.clone()
            && let Some(item) = self.todos.iter_mut().find(|t| t.id == id)
        {
            item.priority = priority.to_string();
            cx.notify();
        }
    }

    pub fn delete_todo(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        if self.expanded_subtasks.as_deref() == Some(id.as_str()) {
            self.expanded_subtasks = None;
            self.subtasks.clear();
        }
        self.todos.retain(|t| t.id != id);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_todo(&id).await },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => this.reload(cx),
                    Err(e) => {
                        this.status = Some(format!("删除失败: {}", e));
                        this.reload(cx);
                    }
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
        self.set_input(&self.subtask_input, "", cx);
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
        self.set_input(&self.subtask_input, "", cx);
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

    pub fn demo_select_some(&mut self, cx: &mut Context<Self>) {
        for t in self.todos.iter().filter(|t| !t.completed).take(2) {
            self.selected.insert(t.id.clone());
        }
        cx.notify();
    }

    pub fn cycle_quick_priority(&mut self, cx: &mut Context<Self>) {
        self.quick_priority = match self.quick_priority.as_str() {
            "medium" => "high".into(),
            "high" => "low".into(),
            _ => "medium".into(),
        };
        cx.notify();
    }

    pub fn set_sort(&mut self, sort: TodoSort, cx: &mut Context<Self>) {
        self.sort = sort;
        cx.notify();
    }

    fn set_textarea(&self, input: &gpui_kit::Entity<TextareaState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        });
    }

    pub fn toggle_select(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.contains(&id) { self.selected.remove(&id); } else { self.selected.insert(id); }
        self.confirm_action = None;
        cx.notify();
    }

    pub fn select_all_filtered(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = query_todos(&self.todos, &self.filter, self.sort).into_iter().map(|t| t.id).collect();
        if !ids.is_empty() && ids.iter().all(|id| self.selected.contains(id)) {
            for id in &ids { self.selected.remove(id); }
        } else {
            for id in ids { self.selected.insert(id); }
        }
        self.confirm_action = None;
        cx.notify();
    }

    pub fn open_add_modal(&mut self, cx: &mut Context<Self>) {
        self.m_form = TodoForm { priority: self.quick_priority.clone(), ..Default::default() };
        self.m_repeat_rule = RepeatRule { interval: 1, ..Default::default() };
        self.m_error.clear();
        self.m_open = true;
        self.set_input(&self.m_text, "", cx);
        self.set_input(&self.m_tag, "", cx);
        self.set_textarea(&self.m_desc, "", cx);
        self.set_input(&self.m_due, "", cx);
        self.set_input(&self.m_repeat_interval, "1", cx);
        self.set_input(&self.m_repeat_end, "", cx);
        cx.notify();
    }

    pub fn open_add_modal_for_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.m_form = TodoForm { id: String::new(), text: "年末发布前全链路健康巡检".into(), priority: "high".into(), tag: "release".into(), description: "核对 12 个微服务实例健康检查与证书有效期（演示草稿）".into(), due_date: "2026-12-31".into() };
        self.m_error.clear();
        self.m_open = true;
        let (txt, tag, desc, due) = (self.m_form.text.clone(), self.m_form.tag.clone(), self.m_form.description.clone(), self.m_form.due_date.clone());
        self.m_text.update(cx, |s, cx| s.set_value(txt, window, cx));
        self.m_tag.update(cx, |s, cx| s.set_value(tag, window, cx));
        self.m_desc.update(cx, |s, cx| s.set_value(desc, window, cx));
        self.m_due.update(cx, |s, cx| s.set_value(due, window, cx));
        cx.notify();
    }

    pub fn select_first_two_open(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        for t in self.todos.iter().filter(|t| !t.completed).take(2) {
            self.selected.insert(t.id.clone());
        }
        cx.notify();
    }

    pub fn open_edit_modal_for(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(t) = self.todos.iter().find(|t| t.id == id).cloned() else { return };
        self.m_form = TodoForm { id: t.id, text: t.text, priority: t.priority, tag: t.tag, description: t.description, due_date: t.due_date };
        self.m_repeat_rule = RepeatRule { repeat_type: t.repeat_type, interval: t.repeat_interval.max(1), end_date: t.repeat_end_date };
        self.m_error.clear();
        self.m_open = true;
        self.set_input(&self.m_text, &self.m_form.text.clone(), cx);
        self.set_input(&self.m_tag, &self.m_form.tag.clone(), cx);
        self.set_textarea(&self.m_desc, &self.m_form.description.clone(), cx);
        self.set_input(&self.m_due, &self.m_form.due_date.clone(), cx);
        self.set_input(&self.m_repeat_interval, &self.m_repeat_rule.interval.to_string(), cx);
        self.set_input(&self.m_repeat_end, &self.m_repeat_rule.end_date.clone(), cx);
        cx.notify();
    }

    pub fn set_repeat_type(&mut self, repeat_type: &str, cx: &mut Context<Self>) {
        self.m_repeat_rule.repeat_type = repeat_type.to_string();
        cx.notify();
    }

    pub fn save_modal_form(&mut self, cx: &mut Context<Self>) {
        self.m_form.text = self.m_text.read(cx).value().to_string();
        self.m_form.tag = self.m_tag.read(cx).value().to_string();
        self.m_form.description = self.m_desc.read(cx).value().to_string();
        self.m_form.due_date = self.m_due.read(cx).value().to_string();
        if let Err(e) = self.m_form.validate() {
            self.m_error = e;
            cx.notify();
            return;
        }
        self.m_repeat_rule.interval = self.m_repeat_interval.read(cx).value().trim().parse().unwrap_or(1);
        self.m_repeat_rule.end_date = self.m_repeat_end.read(cx).value().trim().to_string();
        let is_edit = !self.m_form.id.is_empty();
        if !is_edit {
            if let Err(e) = self.m_repeat_rule.validate() {
                self.m_error = e;
                cx.notify();
                return;
            }
        }
        let mut params = if is_edit { self.m_form.to_update_params() } else { self.m_form.to_add_params() };
        let mut params = match params { Ok(p) => p, Err(e) => { self.m_error = e; cx.notify(); return; } };
        if !is_edit {
            for (k, v) in self.m_repeat_rule.to_add_params().as_object().cloned().unwrap_or_default() {
                params[k] = v;
            }
        }
        self.m_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            if is_edit { core.update_todo(params).await.map(|_| ()) } else { core.add_todo(params).await.map(|_| ()) }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = Some(match res { Ok(_) => "任务已保存".into(), Err(e) => format!("保存任务失败: {}", e) });
                this.reload(cx);
            });
        });
    }

    pub fn batch_complete(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.selected.iter().cloned().collect();
        if ids.is_empty() { return; }
        self.selected.clear();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            for id in ids { core.update_todo(json!({"id": id, "completed": true})).await?; }
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = Some(match res { Ok(_) => "批量完成已保存".into(), Err(e) => format!("批量完成失败: {}", e) });
                this.reload(cx);
            });
        });
    }

    pub fn batch_delete(&mut self, cx: &mut Context<Self>) {
        self.confirm_action = None;
        let ids: Vec<String> = self.selected.iter().cloned().collect();
        self.selected.clear();
        self.run_delete_ids(ids, cx);
    }

    pub fn clear_completed(&mut self, cx: &mut Context<Self>) {
        self.confirm_action = None;
        let ids: Vec<String> = self.todos.iter().filter(|t| t.completed).map(|t| t.id.clone()).collect();
        self.run_delete_ids(ids, cx);
    }

    fn run_delete_ids(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if ids.is_empty() { return; }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.delete_todos_many(ids).await.map(|_| ())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = Some(match res { Ok(_) => "删除完成".into(), Err(e) => format!("批量删除失败: {}", e) });
                this.reload(cx);
            });
        });
    }

    pub fn export_json_or_md(&mut self, markdown: bool, cx: &mut Context<Self>) {
        let items = query_todos(&self.todos, &self.filter, self.sort);
        let dir = self.bridge.core().app_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let (ext, content) = if markdown { ("md", todos_to_markdown(&items)) } else { ("json", todos_to_json(&items)) };
        let path = dir.join(format!("todos-{}.{}", stamp, ext));
        self.export_status = match std::fs::write(&path, content) {
            Ok(_) => format!("已导出筛选结果 {} 条到 {}", items.len(), path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }

    pub fn export_csv_all(&mut self, cx: &mut Context<Self>) {
        self.export_status = "正在通过 core 导出全部任务 CSV…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let dir = self.bridge.core().app_dir().join("exports");
        bridge.request(cx, move |core| async move {
            let csv = core.export_todos_csv().await?;
            Ok((csv, dir))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((csv, dir)) => {
                        let _ = std::fs::create_dir_all(&dir);
                        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
                        let path = dir.join(format!("todos-all-{}.csv", stamp));
                        this.export_status = match std::fs::write(&path, csv) {
                            Ok(_) => format!("已通过 core 导出全部任务 CSV 到 {}", path.display()),
                            Err(e) => format!("CSV 写入失败: {}", e),
                        };
                    }
                    Err(e) => this.export_status = format!("导出 CSV 失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn status_text(&self) -> String {
        if let Some(err) = &self.status {
            return err.clone();
        }
        if self.loading {
            "正在读取 SQLite 待办…".to_string()
        } else {
            let shown = query_todos(&self.todos, &self.filter, self.sort);
            format!(
                "待办 {} 条 · 未完成 {} · 已完成 {} · 当前筛选显示 {} 条",
                self.todos.len(),
                open_count(&self.todos),
                completed_count(&self.todos),
                shown.len()
            )
        }
    }
}

struct TodoDragGhost(String);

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

impl Render for TodoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = query_todos(&self.todos, &self.filter, self.sort);
        let status = self.status_text();
        let this = cx.entity().clone();
        let filter = self.filter.clone();
        let tags = self.tags.clone();
        let editing = self.editing.clone();
        let confirm_delete = self.confirm_delete.clone();
        let expanded = self.expanded_subtasks.clone();
        let subtasks = self.subtasks.clone();
        let total = self.todos.len();
        let completed = completed_count(&self.todos);
        let open = open_count(&self.todos);
        let percent = if total == 0 { 0 } else { (completed * 100) / total };
        let primary = super::ui_style::color(0x5fc8f5);

        let confirm_kind = self.confirm_action.clone();
        let confirm_modal = confirm_kind.clone().map(|kind| {
            let title = if kind == "batch_delete" { format!("确认批量删除选中的 {} 条任务？", self.selected.len()) } else { format!("确认清空全部 {} 条已完成任务？", completed) };
            div().id("todo-confirm-overlay").absolute().top_0().left_0().size_full().flex().items_center().justify_center()
                .bg(super::ui_style::tinted(0x000000, 0.45))
                .child(
                    card("todo-confirm-dialog").w(px(440.)).flex().flex_col().gap_3()
                        .child(Label::new(title).text_base().text_color(super::ui_style::text_c()).id("todo-confirm-title"))
                        .child(Label::new("删除操作通过 core 执行，确认后立即刷新列表。").text_xs().text_color(super::ui_style::muted_c()).id("todo-confirm-desc"))
                        .child(
                            h_flex().gap_2().justify_end()
                                .child(Button::new("todo-confirm-cancel").label("取消").on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })))
                                .child(Button::new("todo-confirm-ok").danger().label("确认执行").on_click(cx.listener(move |v, _, _, cx| {
                                    if kind == "batch_delete" { v.batch_delete(cx); } else { v.clear_completed(cx); }
                                }))),
                        ),
                )
        });

        let root = div().size_full().relative().child(
        v_flex()
            .size_full()
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_3()
            // 对齐原版 PageHeader：eyebrow 工作台 / 标题 任务 / 副标题
            .child(
                h_flex()
                    .id("todo-page-header")
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div().id("todo-header-text").flex().flex_col().gap_1()
                            .child(Label::new("工作台").text_xs().text_color(super::ui_style::muted_c()).id("todo-eyebrow"))
                            .child(Label::new("任务").text_xl().text_color(super::ui_style::text_c()).id("todo-page-title"))
                            .child(Label::new("今日待办与任务清单").text_sm().text_color(super::ui_style::muted_c()).id("todo-page-subtitle")),
                    )
                    .child(
                        h_flex().id("todo-header-actions").gap_2().flex_wrap()
                            .child(Button::new("todo-export-csv").xsmall().label("导出全部 CSV")
                                .on_click(cx.listener(|this, _, _, cx| this.export_csv_all(cx))))
                            .child(Button::new("todo-export-json").xsmall().label("导出筛选 JSON")
                                .on_click(cx.listener(|this, _, _, cx| this.export_json_or_md(false, cx))))
                            .child(Button::new("todo-export-md").xsmall().label("导出筛选 Markdown")
                                .on_click(cx.listener(|this, _, _, cx| this.export_json_or_md(true, cx))))
                            .child(Button::new("todo-reload").xsmall().label("刷新")
                                .on_click(cx.listener(|this, _, _, cx| this.reload(cx)))),
                    ),
            )
            // 快速输入框卡片：对齐原版 TodoList.vue 的独立输入框，四周留白
            .child(
                card("todo-quick-add")
                    .flex().items_center().gap_3().flex_wrap()
                    .child(Label::new("+").text_base().text_color(super::ui_style::muted_c()).id("todo-quick-plus"))
                    .child(Input::new(&self.input).flex_1().w(px(260.)))
                    .child(
                        h_flex().id("todo-quick-prio-group").gap_1()
                            .children([("high", "高"), ("medium", "中"), ("low", "低")].into_iter().map(|(val, lbl)| {
                                Button::new(ElementId::Name(format!("todo-quick-prio-{}", val).into()))
                                    .xsmall()
                                    .when(self.quick_priority == val, |b| b.primary())
                                    .label(lbl)
                                    .on_click(cx.listener(move |view, _, _, cx| { view.quick_priority = val.to_string(); cx.notify(); }))
                            })),
                    )
                    .child(Button::new("todo-open-advanced").xsmall().label("更多字段")
                        .on_click(cx.listener(|this, _, _, cx| this.open_add_modal(cx))))
                    .child(Button::new("todo-add").primary().label("添加")
                        .on_click(cx.listener(|this, _, _, cx| this.add_todo(cx)))),
            )
            // 工具栏第一行：搜索 + 状态 + 排序 + 进行中计数（对齐原版分组排布）
            .child(
                h_flex().id("todo-toolbar").gap_2().items_center().flex_wrap()
                    .child(Input::new(&self.search_input).w(px(260.)))
                    .child(Label::new("状态:").text_xs().text_color(super::ui_style::muted_c()))
                    .child(
                        h_flex().id("todo-status-filter-group").gap_1()
                            .child(Button::new("filter-status-all").xsmall()
                                .when(filter.status == super::todo_state::StatusFilter::All, |b| b.primary())
                                .label("全部")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter.status = super::todo_state::StatusFilter::All;
                                    cx.notify();
                                })))
                            .child(Button::new("filter-status-open").xsmall()
                                .when(filter.status == super::todo_state::StatusFilter::Open, |b| b.primary())
                                .label("进行中")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter.status = super::todo_state::StatusFilter::Open;
                                    cx.notify();
                                })))
                            .child(Button::new("filter-status-done").xsmall()
                                .when(filter.status == super::todo_state::StatusFilter::Completed, |b| b.primary())
                                .label("已完成")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter.status = super::todo_state::StatusFilter::Completed;
                                    cx.notify();
                                }))),
                    )
                    .child(Label::new("排序:").text_xs().text_color(super::ui_style::muted_c()))
                    .child(
                        h_flex().id("todo-sort-bar").gap_1()
                            .children([(TodoSort::Default, "默认"), (TodoSort::Priority, "优先级"), (TodoSort::DueDate, "截止日期"), (TodoSort::CreatedAt, "创建时间")].into_iter().enumerate().map(|(i, (sort, label))| {
                                Button::new(ElementId::Name(format!("todo-sort-{}", i).into()))
                                    .xsmall()
                                    .when(self.sort == sort, |b| b.primary())
                                    .label(label)
                                    .on_click(cx.listener(move |view, _, _, cx| view.set_sort(sort, cx)))
                            })),
                    )
                    .child(div().flex_1())
                    .child(Label::new(format!("{} 进行中", open)).text_xs().text_color(super::ui_style::muted_c()).id("todo-open-badge")),
            )
            // 工具栏第二行：优先级 / 标签筛选（与首行分开，按钮不拥挤）
            .child(
                h_flex().id("todo-filter-bar").gap_2().items_center().flex_wrap()
                    .child(Label::new("优先级:").text_xs().text_color(super::ui_style::muted_c()))
                    .children(["high", "medium", "low"].into_iter().enumerate().map(|(i, p)| {
                        let handle = this.clone();
                        let active = filter.priority.as_deref() == Some(p);
                        Button::new(ElementId::Name(format!("filter-prio-{}", i).into()))
                            .xsmall()
                            .when(active, |b| b.primary())
                            .label(p)
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| {
                                    view.filter.priority = if active { None } else { Some(p.into()) };
                                    cx.notify();
                                });
                            })
                    }))
                    .child(Label::new("标签:").text_xs().text_color(super::ui_style::muted_c()).pl_2())
                    .child({
                        let handle = this.clone();
                        let active = filter.tag.is_none();
                        Button::new("filter-tag-all")
                            .xsmall()
                            .when(active, |b| b.primary())
                            .label("全部")
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| {
                                    view.filter.tag = None;
                                    cx.notify();
                                });
                            })
                    })
                    .children(tags.into_iter().enumerate().map(|(i, tag)| {
                        let handle = this.clone();
                        let active = filter.tag.as_deref() == Some(tag.as_str());
                        Button::new(ElementId::Name(format!("filter-tag-{}", i).into()))
                            .xsmall()
                            .when(active, |b| b.primary())
                            .label(tag.clone())
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| {
                                    view.filter.tag = if active { None } else { Some(tag.clone()) };
                                    cx.notify();
                                });
                            })
                    }))
                    .child(div().flex_1())
                    .child(
                        if self.export_status.is_empty() {
                            Label::new("").text_xs().id("todo-export-status")
                        } else {
                            Label::new(self.export_status.clone()).text_xs().id("todo-export-status")
                        },
                    ),
            )
            // 今日进度条（对齐原版 TodoList.vue）
            .when(total > 0, |panel| {
                panel.child(
                    div().id("todo-progress").flex().flex_col().gap_1().px_1()
                        .child(
                            h_flex().justify_between().items_center()
                                .child(Label::new("今日进度").text_sm().text_color(super::ui_style::muted_c()).id("todo-progress-label"))
                                .child(Label::new(format!("{}/{} · {}%", completed, total, percent)).text_xs().text_color(super::ui_style::muted_c()).id("todo-progress-count")),
                        )
                        .child(
                            div().h(px(8.)).w_full().rounded_full().overflow_hidden().bg(super::ui_style::border_c())
                                .child(div().h_full().rounded_full().w(px(percent as f32 * 9.6)).bg(primary).id("todo-progress-fill")),
                        ),
                )
            })
            .when(!self.selected.is_empty() || completed > 0, |panel| {
                panel.child(
                    h_flex().id("todo-batch-bar").gap_2().items_center().flex_wrap().p_2().rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                        .child(Label::new(format!("已选 {} 项", self.selected.len())).text_xs().id("batch-sel-count"))
                        .child(Button::new("batch-complete").xsmall().primary().label(format!("批量完成 ({})", self.selected.len()))
                            .on_click(cx.listener(|view, _, _, cx| view.batch_complete(cx))))
                        .child(Button::new("batch-delete").xsmall().danger().label(format!("批量删除 ({})", self.selected.len()))
                            .on_click(cx.listener(|view, _, _, cx| { view.confirm_action = Some("batch_delete".into()); cx.notify(); })))
                        .child(Button::new("batch-clear-done").xsmall().label("清空已完成")
                            .on_click(cx.listener(|view, _, _, cx| { view.confirm_action = Some("clear_completed".into()); cx.notify(); })))
                        .child(Button::new("batch-cancel-sel").xsmall().label("取消选择")
                            .on_click(cx.listener(|view, _, _, cx| { view.selected.clear(); view.confirm_action = None; cx.notify(); }))),
                )
            })
            .when(self.m_open, |panel| {
                let is_edit = !self.m_form.id.is_empty();
                panel.child(
                    card("todo-advanced-form")
                        .flex().flex_col().gap_3()
                        .child(
                            h_flex().justify_between().items_center()
                                .child(Label::new(if is_edit { "编辑任务" } else { "新增任务" }).text_base().text_color(super::ui_style::text_c()).id("todo-modal-title"))
                                .child(Button::new("todo-modal-close").xsmall().label("关闭")
                                    .on_click(cx.listener(|v, _, _, cx| { v.m_open = false; cx.notify(); }))),
                        )
                        .child(Input::new(&self.m_text))
                        .child(
                            h_flex().gap_3().items_center().flex_wrap()
                                .child(Label::new("优先级:").text_xs().text_color(super::ui_style::muted_c()))
                                .children([("high", "高 (high)"), ("medium", "中 (medium)"), ("low", "低 (low)")].into_iter().map(|(val, lbl)| {
                                    let pval = val.to_string();
                                    Button::new(ElementId::Name(format!("modal-prio-{}", val).into()))
                                        .xsmall()
                                        .when(self.m_form.priority == val, |b| b.primary())
                                        .label(lbl)
                                        .on_click(cx.listener(move |v, _, _, cx| { v.m_form.priority = pval.clone(); cx.notify(); }))
                                }))
                                .child(Label::new("截止日期:").text_xs().text_color(super::ui_style::muted_c()))
                                .child(Input::new(&self.m_due).w(px(200.))),
                        )
                        .child(Input::new(&self.m_tag))
                        .child(div().h(px(76.)).child(Textarea::new(&self.m_desc)))
                        // 循环待办规则（仅新建时可设；core add_todo 支持，完成自动调用 create_repeat_instance）
                        .child(
                            v_flex().id("todo-repeat-editor").gap_2()
                                .child(Label::new(if is_edit {
                                    format!("循环规则（创建时设定，当前：{}）", if self.m_repeat_rule.is_active() { self.m_repeat_rule.label() } else { "不重复".to_string() })
                                } else {
                                    "循环待办（完成后自动生成下一期）".into()
                                }).text_xs().text_color(super::ui_style::muted_c()))
                                .when(!is_edit, |p| p.child(
                                    h_flex().gap_2().items_center().flex_wrap()
                                        .children([("", "不重复"), ("daily", "每天"), ("weekly", "每周"), ("monthly", "每月"), ("yearly", "每年")].into_iter().enumerate().map(|(i, (val, lbl))| {
                                            let rt = val.to_string();
                                            Button::new(ElementId::Name(format!("todo-repeat-{}", i).into()))
                                                .xsmall()
                                                .when(self.m_repeat_rule.repeat_type == val, |b| b.primary())
                                                .label(lbl)
                                                .on_click(cx.listener(move |v, _, _, cx| v.set_repeat_type(&rt, cx)))
                                        }))
                                        .child(Input::new(&self.m_repeat_interval).w(px(80.)))
                                        .child(Label::new("结束日期:").text_xs().text_color(super::ui_style::muted_c()))
                                        .child(Input::new(&self.m_repeat_end).w(px(170.))),
                                )),
                        )
                        .when(!self.m_error.is_empty(), |p| p.child(Label::new(self.m_error.clone()).text_xs().text_color(gpui_kit::rgb(0xf87171)).id("todo-modal-error")))
                        .child(
                            h_flex().gap_2()
                                .child(Button::new("todo-modal-save").primary().label(if is_edit { "保存修改" } else { "创建任务" })
                                    .on_click(cx.listener(|v, _, _, cx| v.save_modal_form(cx))))
                                .child(Button::new("todo-modal-cancel").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.m_open = false; cx.notify(); }))),
                        ),
                )
            })
            .child(
                h_flex().id("todo-select-all-bar").gap_2().items_center().h(px(24.))
                    .child(
                        Checkbox::new("todo-select-all")
                            .checked(!visible.is_empty() && visible.iter().all(|t| self.selected.contains(&t.id)))
                            .on_click(cx.listener(|view, _, _, cx| view.select_all_filtered(cx))),
                    )
                    .child(Label::new(format!("全选当前筛选（当前筛选 {} 条，总计 {} 条）", visible.len(), total)).text_xs().text_color(super::ui_style::muted_c()).id("todo-select-all-label"))
                    .child(div().flex_1())
                    .child(Label::new("拖拽 ⠿ 或用 ↑↓ 调整顺序（保存到 orderNum）").text_xs().text_color(super::ui_style::muted_c())),
            )
            .child(
                v_flex()
                    .id("todo-list")
                    .flex_1()
                    .gap_2()
                    .overflow_y_scroll()
                    .children(visible.into_iter().map(|todo| {
                        let id = todo.id.clone();
                        let click_id = id.clone();
                        let edit_id = id.clone();
                        let delete_id = id.clone();
                        let sub_id = id.clone();
                        let up_id = id.clone();
                        let down_id = id.clone();
                        let row_handle = this.clone();
                        let is_editing = editing.as_deref() == Some(id.as_str());
                        let is_confirming = confirm_delete.as_deref() == Some(id.as_str());
                        let is_expanded = expanded.as_deref() == Some(id.as_str());
                        let repeat_label = RepeatRule {
                            repeat_type: todo.repeat_type.clone(),
                            interval: todo.repeat_interval,
                            end_date: todo.repeat_end_date.clone(),
                        }.label();
                        let row = v_flex()
                            .id(ElementId::Name(format!("todo-row-{}", id).into()))
                            .gap_2()
                            .p_3()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(super::ui_style::border_c())
                            .bg(super::ui_style::card_bg())
                            .hover(|s| s.bg(super::ui_style::tinted(0x5fc8f5, 0.06)))
                            .on_drop::<String>({
                                let drop_handle = row_handle.clone();
                                let target_id = click_id.clone();
                                move |dragged, _, app| {
                                    let src = dragged.clone();
                                    let target = target_id.clone();
                                    let _ = drop_handle.update(app, |view, cx| view.reorder_drop(src, target, false, cx));
                                }
                            })
                            .drag_over::<String>(|s, _, _, _| s.bg(super::ui_style::tinted(0x5fc8f5, 0.16)).border_color(super::ui_style::color(0x5fc8f5)))
                            .child(
                                h_flex()
                                    .id(ElementId::Name(format!("todo-main-{}", id).into()))
                                    .items_center()
                                    .gap_3()
                                    .child({
                                        let dh = this.clone();
                                        let drag_id = id.clone();
                                        let ghost_text = format!("拖动排序：{}", todo.text.chars().take(18).collect::<String>());
                                        div()
                                            .id(ElementId::Name(format!("todo-drag-{}", id).into()))
                                            .px_1()
                                            .text_color(super::ui_style::muted_c())
                                            .child(Label::new("⠿").text_sm().id(ElementId::Name(format!("todo-drag-handle-{}", id).into())))
                                            .on_drag(drag_id.clone(), move |_, _, _, cx| {
                                                cx.new(|_| TodoDragGhost(ghost_text.clone()))
                                            })
                                            .on_drag_move(move |_ev: &gpui_kit::gpui::DragMoveEvent<String>, _, app| {
                                                let d = drag_id.clone();
                                                let _ = dh.update(app, |v, cx| { v.dragging = Some(d); cx.notify(); });
                                            })
                                    })
                                    .child({
                                        let sel_h = row_handle.clone();
                                        let sel_tid = id.clone();
                                        Checkbox::new(ElementId::Name(format!("todo-sel-check-{}", id).into()))
                                            .checked(self.selected.contains(&id))
                                            .on_click(move |_, _, app| {
                                                sel_h.update(app, |view, cx| view.toggle_select(sel_tid.clone(), cx));
                                            })
                                    })
                                    .child(
                                        Checkbox::new(ElementId::Name(format!("todo-check-{}", id).into()))
                                            .checked(todo.completed)
                                            .on_click(move |_, _, app| {
                                                row_handle.update(app, |view, cx| {
                                                    view.toggle_todo(click_id.clone(), cx)
                                                });
                                            }),
                                    )
                                    .child(
                                        Label::new(todo.text)
                                            .id(ElementId::Name(format!("todo-text-{}", id).into())),
                                    )
                                    .when(!todo.tag.is_empty(), |this| {
                                        this.child(
                                            Label::new(format!("#{}", todo.tag))
                                                .id(ElementId::Name(format!("todo-tag-{}-badge", id).into()))
                                                .text_xs()
                                                .text_color(super::ui_style::muted_c()),
                                        )
                                    })
                                    .when(!todo.due_date.is_empty(), |this| {
                                        this.child(
                                            Label::new(todo.due_date)
                                                .id(ElementId::Name(format!("todo-due-{}-badge", id).into()))
                                                .text_xs()
                                                .text_color(super::ui_style::muted_c()),
                                        )
                                    })
                                    .when(!repeat_label.is_empty(), |this| {
                                        this.child(
                                            Label::new(format!("↻ {}", repeat_label))
                                                .id(ElementId::Name(format!("todo-repeat-{}-badge", id).into()))
                                                .text_xs()
                                                .text_color(super::ui_style::color(0x10b981)),
                                        )
                                    })
                                    .child(div().flex_1())
                                    .child(
                                        Label::new(format!("[{}]", todo.priority))
                                            .id(ElementId::Name(format!("todo-priority-{}", id).into()))
                                            .text_xs()
                                            .text_color(super::ui_style::muted_c()),
                                    )
                                    .child(
                                        h_flex().id(ElementId::Name(format!("todo-row-actions-{}", id).into())).gap_1()
                                            .child({
                                                let handle = this.clone();
                                                let uid = up_id.clone();
                                                Button::new(ElementId::Name(format!("todo-up-{}", id).into()))
                                                    .xsmall().label("↑")
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| view.move_row(uid.clone(), -1, cx));
                                                    })
                                            })
                                            .child({
                                                let handle = this.clone();
                                                let did = down_id.clone();
                                                Button::new(ElementId::Name(format!("todo-down-{}", id).into()))
                                                    .xsmall().label("↓")
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| view.move_row(did.clone(), 1, cx));
                                                    })
                                            })
                                            .child({
                                                let handle = this.clone();
                                                let sid = id.clone();
                                                Button::new(ElementId::Name(format!("todo-subtasks-btn-{}", id).into()))
                                                    .xsmall()
                                                    .label(if is_expanded { "收起子任务" } else { "子任务" })
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| {
                                                            view.toggle_subtasks_panel(sid.clone(), cx)
                                                        });
                                                    })
                                            })
                                            .child({
                                                let handle = this.clone();
                                                let eid = edit_id.clone();
                                                Button::new(ElementId::Name(format!("todo-edit-btn-{}", id).into()))
                                                    .xsmall()
                                                    .label("编辑")
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| view.open_edit_modal_for(eid.clone(), cx));
                                                    })
                                            })
                                            .child({
                                                let handle = this.clone();
                                                let did = delete_id.clone();
                                                Button::new(ElementId::Name(format!("todo-delete-btn-{}", id).into()))
                                                    .xsmall()
                                                    .label("删除")
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| {
                                                            view.confirm_delete = Some(did.clone());
                                                            cx.notify();
                                                        });
                                                    })
                                            }),
                                    ),
                            );
                        let row = if is_confirming {
                            row.child(
                                h_flex()
                                    .id(ElementId::Name(format!("todo-confirm-{}", delete_id).into()))
                                    .gap_2()
                                    .child(
                                        Label::new("确认删除这条待办？")
                                            .id(ElementId::Name(format!("todo-confirm-label-{}", delete_id).into()))
                                            .text_xs(),
                                    )
                                    .child({
                                        let handle = this.clone();
                                        let did = delete_id.clone();
                                        Button::new(ElementId::Name(format!("todo-confirm-yes-{}", did).into()))
                                            .danger()
                                            .xsmall()
                                            .label("确认删除")
                                            .on_click(move |_, _, app| {
                                                handle.update(app, |view, cx| view.delete_todo(did.clone(), cx));
                                            })
                                    })
                                    .child({
                                        let handle = this.clone();
                                        Button::new(ElementId::Name(format!("todo-confirm-no-{}", delete_id).into()))
                                            .xsmall()
                                            .label("取消")
                                            .on_click(move |_, _, app| {
                                                handle.update(app, |view, cx| {
                                                    view.confirm_delete = None;
                                                    cx.notify();
                                                });
                                            })
                                    }),
                            )
                        } else {
                            row
                        };
                        let row = if is_editing {
                            row.child(
                                h_flex()
                                    .id(ElementId::Name(format!("todo-edit-panel-{}", edit_id).into()))
                                    .gap_2()
                                    .flex_wrap()
                                    .child(Input::new(&self.edit_title))
                                    .children(["high", "medium", "low"].into_iter().enumerate().map(|(i, p)| {
                                        let handle = this.clone();
                                        let prio = p.to_string();
                                        Button::new(ElementId::Name(format!("edit-prio-{}-{}", edit_id, i).into()))
                                            .xsmall()
                                            .when(todo.priority == p, |b| b.primary())
                                            .label(p)
                                            .on_click(move |_, _, app| {
                                                handle.update(app, |view, cx| view.set_edit_priority(&prio, cx));
                                            })
                                    }))
                                    .child(Input::new(&self.edit_due).w(px(130.)))
                                    .child({
                                        let handle = this.clone();
                                        Button::new(ElementId::Name(format!("edit-save-{}", edit_id).into()))
                                            .primary().xsmall().label("保存")
                                            .on_click(move |_, _, app| {
                                                handle.update(app, |view, cx| view.save_edit(cx));
                                            })
                                    })
                                    .child({
                                        let handle = this.clone();
                                        Button::new(ElementId::Name(format!("edit-cancel-{}", edit_id).into()))
                                            .xsmall().label("取消")
                                            .on_click(move |_, _, app| {
                                                handle.update(app, |view, cx| {
                                                    view.editing = None;
                                                    cx.notify();
                                                });
                                            })
                                    }),
                            )
                        } else {
                            row
                        };
                        if is_expanded {
                            row.child(
                                v_flex()
                                    .id(ElementId::Name(format!("todo-subtasks-panel-{}", sub_id).into()))
                                    .pl_6()
                                    .gap_1()
                                    .children(subtasks.iter().enumerate().map(|(idx, sub)| {
                                        let sid = sub.id.clone();
                                        let click_sid = sid.clone();
                                        let handle = this.clone();
                                        h_flex()
                                            .id(ElementId::Name(format!("subtask-row-{}-{}", idx, sid).into()))
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Checkbox::new(ElementId::Name(format!("subtask-check-{}", sid).into()))
                                                    .checked(sub.completed)
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| view.toggle_subtask(click_sid.clone(), cx));
                                                    }),
                                            )
                                            .child(
                                                Label::new(sub.text.clone())
                                                    .id(ElementId::Name(format!("subtask-text-{}", sid).into()))
                                                    .text_sm(),
                                            )
                                    }))
                                    .child(
                                        h_flex()
                                            .id(ElementId::Name(format!("subtask-add-row-{}", sub_id).into()))
                                            .gap_2()
                                            .child(Input::new(&self.subtask_input))
                                            .child({
                                                let handle = this.clone();
                                                let tid = sub_id.clone();
                                                Button::new(ElementId::Name(format!("subtask-add-btn-{}", tid).into()))
                                                    .xsmall().label("加子任务")
                                                    .on_click(move |_, _, app| {
                                                        handle.update(app, |view, cx| view.add_subtask(tid.clone(), cx));
                                                    })
                                            }),
                                    ),
                            )
                        } else {
                            row
                        }
                    })),
            )
            .child(Label::new(status).text_sm().id("todo-status"))
        );
        if let Some(ov) = confirm_modal { root.child(ov).into_any_element() } else { root.into_any_element() }
    }
}
