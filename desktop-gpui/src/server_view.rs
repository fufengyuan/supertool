//! 服务器管理页：对齐原版 ServerManager.vue / ServerItem.vue / ServerForm.vue /
//! ServerGroupNode.vue 的页头、筛选项、卡片/列表视图、表单弹窗与分组树弹窗。

use gpui_kit::component::button::{Button, ButtonVariants, Toggle, ToggleGroup};
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

use super::bridge::CoreBridge;
use super::dropdown::Dropdown;
use super::server_state::{
    ServerForm, ServerGroupRow, ServerRow, ServerSection, build_group_tree,
    build_server_sections, card_status_label, group_path, online_count, parse_hex_color,
    parse_server_groups, parse_servers, parse_tags_input, root_group_filters, status_color_hex,
    status_text, validate_group_parent,
};
use super::ui_style::{
    PRIMARY_HEX, border_c, card, card_bg, color, danger_btn, muted_c, page_bg,
    primary_btn, secondary_btn, text_c, tinted,
};

const LOCK_SVG: &[u8] = include_bytes!("../assets/icons/lock.svg");
const SHIELD_SVG: &[u8] = include_bytes!("../assets/icons/shield-lock.svg");
const GROUP_COLORS: [&str; 6] = ["#6c63ff", "#5fc8f5", "#10b981", "#f59e0b", "#ec4899", "#94a3b8"];
const DEFAULT_GROUP_COLOR: &str = "#6c63ff";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerViewMode { Card, List }

pub struct ServerView {
    bridge: CoreBridge,
    rows: Vec<ServerRow>,
    groups: Vec<(String, String)>,
    groups_full: Vec<ServerGroupRow>,
    group_filter: String,
    group_modal: bool,
    group_status: String,
    group_status_err: bool,
    view_mode: ServerViewMode,
    connection_status: std::collections::HashMap<String, String>,
    form_approval: bool,
    form_test_status: String,
    form_test_ok: bool,
    search: String,
    status: String,
    search_input: gpui_kit::Entity<InputState>,
    form_name: gpui_kit::Entity<InputState>,
    form_host: gpui_kit::Entity<InputState>,
    form_port: gpui_kit::Entity<InputState>,
    form_user: gpui_kit::Entity<InputState>,
    form_password: gpui_kit::Entity<InputState>,
    form_key: gpui_kit::Entity<InputState>,
    form_tags: gpui_kit::Entity<InputState>,
    form_desc: gpui_kit::Entity<TextareaState>,
    pending_terminal: std::cell::RefCell<Option<(String, String, bool)>>,
    pending_inputs: std::cell::RefCell<Vec<(gpui_kit::Entity<InputState>, String)>>,
    pending_textareas: std::cell::RefCell<Vec<(gpui_kit::Entity<TextareaState>, String)>>,
    form_open: bool,
    form_state: ServerForm,
    d_form_group: Dropdown,
    form_group_ids: Vec<String>,
    needs_form_group_sync: bool,
    new_group_input: gpui_kit::Entity<InputState>,
    new_group_color: String,
    editing_group_id: Option<String>,
    adding_child_to: Option<String>,
    d_group_parent: Dropdown,
    group_parent_ids: Vec<Option<String>>,
    group_parent_pending_index: Option<usize>,
    needs_group_parent_sync: bool,
}

impl ServerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称 / 主机 / 用户…"));
        let new_group_input = cx.new(|cx| InputState::new(window, cx).placeholder("分组名称"));
        let form_name = cx.new(|cx| InputState::new(window, cx).placeholder("生产服务器"));
        let form_host = cx.new(|cx| InputState::new(window, cx).placeholder("192.168.1.100"));
        let form_port = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        let form_user = cx.new(|cx| InputState::new(window, cx).placeholder("root"));
        let form_password = cx.new(|cx| InputState::new(window, cx).placeholder("输入 SSH 登录密码").masked(true));
        let form_key = cx.new(|cx| InputState::new(window, cx).placeholder("~/.ssh/id_rsa"));
        let form_tags = cx.new(|cx| InputState::new(window, cx).placeholder("生产, Web, API"));
        let form_desc = cx.new(|cx| TextareaState::new(window, cx));
        let d_group_parent = Dropdown::new(Vec::new(), None, window, cx);
        let d_form_group = Dropdown::new(Vec::new(), None, window, cx);
        cx.subscribe(&search_input, |this, _input, event, cx| match event {
            InputEvent::Change => {
                let q = this.search_input.read(cx).value().to_string();
                this.search = q;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let mut view = Self {
            bridge,
            rows: Vec::new(),
            groups: Vec::new(),
            groups_full: Vec::new(),
            group_filter: String::new(),
            group_modal: false,
            group_status: String::new(),
            group_status_err: false,
            view_mode: ServerViewMode::Card,
            connection_status: std::collections::HashMap::new(),
            form_approval: false,
            form_test_status: String::new(),
            form_test_ok: false,
            search: String::new(),
            status: "正在读取服务器列表…".to_string(),
            search_input,
            form_name,
            form_host,
            form_port,
            form_user,
            form_password,
            form_key,
            form_tags,
            form_desc,
            pending_terminal: std::cell::RefCell::new(None),
            pending_inputs: std::cell::RefCell::new(Vec::new()),
            pending_textareas: std::cell::RefCell::new(Vec::new()),
            form_open: false,
            form_state: ServerForm::default(),
            d_form_group,
            form_group_ids: Vec::new(),
            needs_form_group_sync: true,
            new_group_input,
            new_group_color: DEFAULT_GROUP_COLOR.into(),
            editing_group_id: None,
            adding_child_to: None,
            d_group_parent,
            group_parent_ids: Vec::new(),
            group_parent_pending_index: None,
            needs_group_parent_sync: true,
        };
        view.reload(cx);
        view
    }

    pub fn set_view_mode(&mut self, mode: ServerViewMode, cx: &mut Context<Self>) {
        self.view_mode = mode;
        cx.notify();
    }

    pub fn toggle_view_mode(&mut self, cx: &mut Context<Self>) {
        self.view_mode = match self.view_mode {
            ServerViewMode::Card => ServerViewMode::List,
            ServerViewMode::List => ServerViewMode::Card,
        };
        cx.notify();
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, _cx: &mut Context<Self>) {
        self.pending_inputs.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn set_textarea(&self, input: &gpui_kit::Entity<TextareaState>, value: &str, _cx: &mut Context<Self>) {
        self.pending_textareas.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn input_value(&self, input: &gpui_kit::Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.status = "正在读取服务器列表…".to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let servers = core.get_all_servers().await?;
                let groups = core.get_all_server_groups().await?;
                Ok((servers, groups))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((servers, groups_json)) => {
                            this.rows = parse_servers(&servers).unwrap_or_default();
                            this.groups_full = parse_server_groups(&groups_json);
                            this.groups = this.groups_full.iter().map(|g| (g.id.clone(), g.name.clone())).collect();
                            this.status = format!("服务器 {} 台 · 分组 {} 个（支持多级树）", this.rows.len(), this.groups.len());
                            this.needs_group_parent_sync = true;
                            this.needs_form_group_sync = true;
                        }
                        Err(e) => {
                            this.status = format!("读取失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn open_add_form_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_add(cx);
    }

    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        self.form_state = ServerForm { port: 22, auth_type: "password".into(), ..Default::default() };
        self.form_approval = false;
        self.form_test_status.clear();
        self.form_test_ok = false;
        self.needs_form_group_sync = true;
        self.group_modal = false;
        self.fill_form(cx);
        self.form_open = true;
        cx.notify();
    }

    pub fn open_edit(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id).cloned() else { return };
        // 密码/私钥不回显（core 不返回明文密码），编辑时留空表示保留旧凭据；密钥路径可回显。
        let auth_type = if !row.ssh_key_path.trim().is_empty() { "key" } else { "password" };
        self.form_state = ServerForm {
            id: row.id,
            name: row.name,
            host: row.host,
            port: row.port.max(1) as u32,
            username: row.username,
            auth_type: auth_type.into(),
            password: String::new(),
            ssh_key_path: row.ssh_key_path,
            group_id: row.group_id,
            tags: row.tags,
            description: row.description,
            requires_approval: row.requires_approval,
        };
        self.form_approval = row.requires_approval;
        self.form_test_status.clear();
        self.form_test_ok = false;
        self.needs_form_group_sync = true;
        self.group_modal = false;
        self.fill_form(cx);
        self.form_open = true;
        cx.notify();
    }

    fn fill_form(&mut self, cx: &mut Context<Self>) {
        let f = self.form_state.clone();
        self.set_input(&self.form_name, &f.name, cx);
        self.set_input(&self.form_host, &f.host, cx);
        self.set_input(&self.form_port, &f.port.to_string(), cx);
        self.set_input(&self.form_user, &f.username, cx);
        self.set_input(&self.form_password, "", cx);
        self.set_input(&self.form_key, &f.ssh_key_path, cx);
        self.set_input(&self.form_tags, &f.tags.join(", "), cx);
        self.set_textarea(&self.form_desc, &f.description, cx);
    }

    fn collect_form(&mut self, cx: &mut Context<Self>) {
        self.form_state.name = self.input_value(&self.form_name, cx);
        self.form_state.host = self.input_value(&self.form_host, cx);
        self.form_state.port = self.input_value(&self.form_port, cx).trim().parse().unwrap_or(0);
        self.form_state.username = self.input_value(&self.form_user, cx);
        self.form_state.password = self.input_value(&self.form_password, cx);
        self.form_state.ssh_key_path = self.input_value(&self.form_key, cx);
        self.form_state.tags = parse_tags_input(&self.input_value(&self.form_tags, cx));
        self.form_state.description = self.form_desc.read(cx).value().to_string();
        self.form_state.requires_approval = self.form_approval;
        let row = self.d_form_group.state.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
        self.form_state.group_id = self.form_group_ids.get(row).cloned().unwrap_or_default();
    }

    pub fn set_auth_type(&mut self, auth: &'static str, cx: &mut Context<Self>) {
        if self.form_state.auth_type == auth {
            return;
        }
        self.form_state.auth_type = auth.into();
        if auth == "password" {
            self.form_state.ssh_key_path.clear();
            self.set_input(&self.form_key, "", cx);
        } else {
            self.form_state.password.clear();
            self.set_input(&self.form_password, "", cx);
        }
        cx.notify();
    }

    pub fn test_form_connection(&mut self, cx: &mut Context<Self>) {
        self.collect_form(cx);
        if let Err(e) = self.form_state.validate() {
            self.form_test_status = format!("校验失败: {}", e);
            self.form_test_ok = false;
            cx.notify();
            return;
        }
        let form = self.form_state.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        self.form_test_status = "测试中…".into();
        self.form_test_ok = false;
        cx.notify();
        bridge.request(cx, move |core| async move {
            core.ssh_test_connection(json!({
                "host": form.host, "port": form.port, "username": form.username,
                "password": if form.auth_type == "password" { Value::String(form.password) } else { Value::Null },
                "sshKeyPath": if form.auth_type == "key" { Value::String(form.ssh_key_path) } else { Value::Null },
                "authType": form.auth_type,
            })).await
        }, move |res, app| {
            handle.update(app, |v, cx| {
                match res {
                    Ok(_) => {
                        v.form_test_status = "连接成功！".into();
                        v.form_test_ok = true;
                        if !v.form_state.id.is_empty() {
                            v.connection_status.insert(v.form_state.id.clone(), "online".into());
                        }
                    }
                    Err(e) => {
                        v.form_test_status = format!("连接失败: {}", e);
                        v.form_test_ok = false;
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn save_server(&mut self, cx: &mut Context<Self>) {
        self.collect_form(cx);
        if let Err(e) = self.form_state.validate() {
            let msg = format!("校验失败: {}", e);
            self.status = format!("表单{}", msg);
            self.form_test_status = msg;
            self.form_test_ok = false;
            cx.notify();
            return;
        }
        let params = self.form_state.to_params();
        let is_edit = !self.form_state.id.is_empty();
        self.status = if is_edit { "正在保存修改…" } else { "正在添加服务器…" }.to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if is_edit { core.update_server(params).await } else { core.add_server(params).await }
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.form_open = false;
                            this.form_test_status.clear();
                            this.status = if is_edit { "服务器已更新" } else { "服务器已添加" }.to_string();
                            this.reload(cx);
                        }
                        Err(e) => {
                            this.status = format!("保存失败: {}", e);
                            this.form_test_status = format!("保存失败: {}", e);
                            this.form_test_ok = false;
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    pub fn delete_server(&mut self, id: String, cx: &mut Context<Self>) {
        self.status = "正在删除服务器…".to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let id_cb = id.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_server(&id).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.connection_status.remove(&id_cb);
                            this.status = "服务器已删除".to_string();
                            this.reload(cx);
                        }
                        Err(e) => {
                            this.status = format!("删除失败: {}", e);
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    pub fn take_pending_terminal(&self) -> Option<(String, String, bool)> {
        self.pending_terminal.borrow_mut().take()
    }

    pub fn connect_terminal(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.connection_status.insert(id.clone(), "online".into());
        *self.pending_terminal.borrow_mut() = Some((id, name, false));
        cx.notify();
    }

    pub fn open_sftp(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.connection_status.insert(id.clone(), "online".into());
        *self.pending_terminal.borrow_mut() = Some((id, name, true));
        cx.notify();
    }

    // ============ 管理分组 ============

    pub fn open_group_modal_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_group_modal(cx);
    }

    pub fn open_group_modal(&mut self, cx: &mut Context<Self>) {
        self.form_open = false;
        self.group_modal = true;
        self.editing_group_id = None;
        self.adding_child_to = None;
        self.new_group_color = DEFAULT_GROUP_COLOR.into();
        self.group_status.clear();
        self.group_status_err = false;
        self.set_input(&self.new_group_input, "", cx);
        self.group_parent_pending_index = Some(0);
        self.needs_group_parent_sync = true;
        cx.notify();
    }

    fn close_group_modal(&mut self, cx: &mut Context<Self>) {
        self.group_modal = false;
        self.editing_group_id = None;
        self.adding_child_to = None;
        self.group_status.clear();
        cx.notify();
    }

    fn begin_add_child(&mut self, parent_id: String, cx: &mut Context<Self>) {
        self.editing_group_id = None;
        self.adding_child_to = Some(parent_id);
        self.new_group_color = DEFAULT_GROUP_COLOR.into();
        self.group_status.clear();
        self.group_status_err = false;
        self.set_input(&self.new_group_input, "", cx);
        self.needs_group_parent_sync = true;
        cx.notify();
    }

    fn begin_edit_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let Some(g) = self.groups_full.iter().find(|g| g.id == group_id).cloned() else { return };
        self.editing_group_id = Some(group_id);
        self.adding_child_to = None;
        self.new_group_color = if g.color.trim().is_empty() { DEFAULT_GROUP_COLOR.into() } else { g.color.clone() };
        self.group_status.clear();
        self.group_status_err = false;
        self.set_input(&self.new_group_input, &g.name, cx);
        self.group_parent_pending_index = Some(0);
        self.needs_group_parent_sync = true;
        cx.notify();
    }

    fn cancel_group_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_group_id = None;
        self.adding_child_to = None;
        self.new_group_color = DEFAULT_GROUP_COLOR.into();
        self.group_status.clear();
        self.group_status_err = false;
        self.set_input(&self.new_group_input, "", cx);
        self.group_parent_pending_index = Some(0);
        self.needs_group_parent_sync = true;
        cx.notify();
    }

    fn cycle_group_color(&mut self, cx: &mut Context<Self>) {
        let idx = GROUP_COLORS.iter().position(|c| c.eq_ignore_ascii_case(&self.new_group_color)).unwrap_or(0);
        self.new_group_color = GROUP_COLORS[(idx + 1) % GROUP_COLORS.len()].into();
        cx.notify();
    }

    fn save_group(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.new_group_input, cx).trim().to_string();
        if name.is_empty() {
            self.group_status = "分组名称不能为空".into();
            self.group_status_err = true;
            cx.notify();
            return;
        }
        let color = if self.new_group_color.trim().is_empty() {
            DEFAULT_GROUP_COLOR.to_string()
        } else {
            self.new_group_color.clone()
        };
        let editing = self.editing_group_id.clone();
        let adding = self.adding_child_to.clone();
        let now = chrono::Utc::now().to_rfc3339();

        if let Some(edit_id) = editing.clone() {
            let Some(g) = self.groups_full.iter().find(|g| g.id == edit_id).cloned() else { return };
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            let gid = edit_id.clone();
            bridge.request(cx, move |core| async move {
                core.update_server_group(&gid, json!({
                    "name": name,
                    "description": g.description,
                    "parentId": g.parent_id,
                    "color": color,
                })).await?;
                Ok(())
            }, move |res, app| {
                handle.update(app, |v, cx| {
                    match res {
                        Ok(()) => {
                            v.group_status = "分组已更新".into();
                            v.group_status_err = false;
                            v.editing_group_id = None;
                            v.adding_child_to = None;
                            v.new_group_color = DEFAULT_GROUP_COLOR.into();
                            v.set_input(&v.new_group_input.clone(), "", cx);
                            v.group_parent_pending_index = Some(0);
                            v.needs_group_parent_sync = true;
                            v.reload(cx);
                        }
                        Err(e) => {
                            v.group_status = format!("更新分组失败: {}", e);
                            v.group_status_err = true;
                            cx.notify();
                        }
                    }
                });
            });
        } else {
            let parent_id = if adding.is_some() {
                adding.clone()
            } else {
                let row = self.d_group_parent.state.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
                self.group_parent_ids.get(row).cloned().flatten()
            };
            if let Err(e) = validate_group_parent(&self.groups_full, "", parent_id.as_deref()) {
                self.group_status = e;
                self.group_status_err = true;
                cx.notify();
                return;
            }
            let gid = uuid::Uuid::new_v4().to_string();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                core.add_server_group(json!({
                    "id": gid, "name": name, "description": "", "parentId": parent_id,
                    "color": color, "createdAt": now, "updatedAt": now
                })).await?;
                Ok(())
            }, move |res, app| {
                handle.update(app, |v, cx| {
                    match res {
                        Ok(()) => {
                            v.group_status = "分组已添加".into();
                            v.group_status_err = false;
                            v.editing_group_id = None;
                            v.adding_child_to = None;
                            v.new_group_color = DEFAULT_GROUP_COLOR.into();
                            v.set_input(&v.new_group_input.clone(), "", cx);
                            v.group_parent_pending_index = Some(0);
                            v.needs_group_parent_sync = true;
                            v.reload(cx);
                        }
                        Err(e) => {
                            v.group_status = format!("新建分组失败: {}", e);
                            v.group_status_err = true;
                            cx.notify();
                        }
                    }
                });
            });
        }
    }

    fn delete_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let Some(g) = self.groups_full.iter().find(|g| g.id == group_id).cloned() else { return };
        if self.editing_group_id.as_deref() == Some(group_id.as_str()) {
            self.editing_group_id = None;
        }
        if self.adding_child_to.as_deref() == Some(group_id.as_str()) {
            self.adding_child_to = None;
        }
        if self.group_filter == group_id {
            self.group_filter.clear();
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.delete_server_group(&group_id).await },
        move |res, app| {
            handle.update(app, |v, cx| {
                match res {
                    Ok(_) => {
                        v.group_status = format!("已删除分组「{}」及其子分组（服务器改为未分组）", g.name);
                        v.group_status_err = false;
                        v.needs_group_parent_sync = true;
                        v.reload(cx);
                    }
                    Err(e) => {
                        v.group_status = format!("删除分组失败: {}", e);
                        v.group_status_err = true;
                        cx.notify();
                    }
                }
            });
        });
    }

    fn sync_form_group_dropdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tree = build_group_tree(&self.groups_full);
        let mut options = vec!["无分组".to_string()];
        let mut ids = vec![String::new()];
        for (g, depth) in &tree {
            let prefix = if *depth == 0 { String::new() } else { format!("{}└ ", "　".repeat(*depth)) };
            options.push(format!("{}{}", prefix, g.name));
            ids.push(g.id.clone());
        }
        let old_row = self.d_form_group.state.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
        let desired_id = self.form_state.group_id.clone();
        let selected = ids
            .iter()
            .position(|x| x == &desired_id)
            .or_else(|| if ids.len() == self.form_group_ids.len() { Some(old_row) } else { None })
            .unwrap_or(0);
        let selected = if selected < options.len() { selected } else { 0 };
        self.d_form_group = Dropdown::new(options, Some(selected), window, cx);
        self.form_group_ids = ids;
    }

    fn sync_group_parent_dropdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tree = build_group_tree(&self.groups_full);
        let mut options = vec!["无父分组（顶级）".to_string()];
        let mut ids: Vec<Option<String>> = vec![None];
        for (g, depth) in &tree {
            let prefix = if *depth == 0 { String::new() } else { format!("{}└ ", "　".repeat(*depth)) };
            options.push(format!("{}{}", prefix, g.name));
            ids.push(Some(g.id.clone()));
        }
        let old_row = self.d_group_parent.state.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
        let desired = if let Some(pid) = &self.adding_child_to {
            ids.iter().position(|x| x.as_deref() == Some(pid.as_str())).unwrap_or(0)
        } else if self.editing_group_id.is_some() {
            0
        } else {
            self.group_parent_pending_index.take().unwrap_or(old_row)
        };
        let selected = if desired < options.len() { Some(desired) } else { Some(0) };
        self.d_group_parent = Dropdown::new(options, selected, window, cx);
        self.group_parent_ids = ids;
    }

    pub fn has_server_modal(&self) -> bool {
        self.form_open || self.group_modal
    }

    pub fn render_server_modals(&self, this: gpui_kit::Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        if self.form_open {
            self.render_form_modal(&this, cx)
        } else if self.group_modal {
            self.render_group_modal(&this, cx)
        } else {
            div().into_any_element()
        }
    }

    fn render_card(&self, s: &ServerRow, idx: usize, this: &gpui_kit::Entity<Self>) -> gpui_kit::AnyElement {
        let status = self.connection_status.get(&s.id).map(String::as_str);
        let status_hex = status_color_hex(status);
        let online = status == Some("online");
        let border = if online { tinted(0x10b981, 0.40) } else { border_c() };
        let top_bar = match status {
            Some("online") => color(0x10b981),
            Some("connecting") => color(0xf59e0b),
            Some("heartbeat_failed") => color(0xf87171),
            _ => tinted(0xdce3ec, 0.12),
        };
        let (label, fg, bg) = (card_status_label(status), color(status_hex), tinted(status_hex, 0.15));
        let h_term = this.clone();
        let h_sftp = this.clone();
        let h_edit = this.clone();
        let h_del = this.clone();
        let (tid, tname) = (s.id.clone(), s.name.clone());
        let (sid, sname) = (s.id.clone(), s.name.clone());
        let eid = s.id.clone();
        let did = s.id.clone();

        let mut card = div()
            .id(ElementId::Name(format!("server-card-{}", idx).into()))
            .w(px(224.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(card_bg())
            .overflow_hidden()
            .child(div().h(px(2.)).w_full().bg(top_bar))
            .child(
                v_flex().p(px(8.)).gap(px(6.))
                    .child(
                        h_flex().justify_between().items_center().gap_1()
                            .child(
                                h_flex().gap(px(4.)).items_center().min_w(px(0.))
                                    .when(s.requires_approval, |row| {
                                        row.child(Icon::default().data(LOCK_SVG).size(px(12.)).text_color(color(0xf59e0b)))
                                    })
                                    .child(Label::new(s.name.clone()).text_sm().text_color(text_c())),
                            )
                            .child(
                                h_flex().gap(px(4.)).items_center().px(px(6.)).py(px(2.))
                                    .rounded(px(8.)).bg(bg)
                                    .child(div().w(px(4.)).h(px(4.)).rounded_full().bg(fg))
                                    .child(Label::new(label).text_xs().text_color(fg)),
                            ),
                    )
                    .child(
                        v_flex().gap(px(2.))
                            .child(
                                h_flex().gap(px(4.)).items_center()
                                    .child(Icon::new(IconName::Globe).size(px(12.)).text_color(tinted(0x8b99ad, 0.85)))
                                    .child(Label::new(format!("{}:{}", s.host, s.port)).text_xs().text_color(muted_c())),
                            )
                            .child(
                                h_flex().gap(px(4.)).items_center()
                                    .child(Icon::new(IconName::User).size(px(12.)).text_color(tinted(0x8b99ad, 0.85)))
                                    .child(Label::new(s.username.clone()).text_xs().text_color(muted_c())),
                            ),
                    )
                    .when(!s.tags.is_empty(), |c| c.child(
                        h_flex().gap(px(4.)).flex_wrap().children(s.tags.iter().enumerate().map(|(ti, t)| {
                            div().px(px(4.)).py(px(1.)).rounded(px(4.))
                                .bg(tinted(0xffffff, 0.06)).border_1().border_color(border_c())
                                .child(
                                    Label::new(t.clone()).text_xs().text_color(muted_c())
                                        .id(ElementId::Name(format!("server-tag-{}-{}", idx, ti).into())),
                                )
                        })),
                    ))
                    .child(
                        h_flex().gap(px(0.)).items_center()
                            .child(
                                Button::new(ElementId::Name(format!("srv-term-{}", idx).into()))
                                    .ghost().xsmall().w(px(28.)).h(px(28.))
                                    .icon(Icon::new(IconName::SquareTerminal)).tooltip("终端")
                                    .on_click(move |_, _, app| {
                                        let (id, name) = (tid.clone(), tname.clone());
                                        let _ = h_term.update(app, |v, cx| v.connect_terminal(id.clone(), name.clone(), cx));
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("srv-sftp-{}", idx).into()))
                                    .ghost().xsmall().w(px(28.)).h(px(28.)).label("⇅").tooltip("SFTP")
                                    .on_click(move |_, _, app| {
                                        let (id, name) = (sid.clone(), sname.clone());
                                        let _ = h_sftp.update(app, |v, cx| v.open_sftp(id.clone(), name.clone(), cx));
                                    }),
                            )
                            .child(div().w(px(1.)).h(px(14.)).bg(border_c()).mx(px(2.)))
                            .child(
                                Button::new(ElementId::Name(format!("srv-edit-{}", idx).into()))
                                    .ghost().xsmall().w(px(28.)).h(px(28.)).label("✎").tooltip("编辑")
                                    .on_click(move |_, _, app| {
                                        let id = eid.clone();
                                        let _ = h_edit.update(app, |v, cx| v.open_edit(id.clone(), cx));
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("srv-del-{}", idx).into()))
                                    .ghost().xsmall().w(px(28.)).h(px(28.)).label("×").tooltip("删除")
                                    .on_click(move |_, _, app| {
                                        let id = did.clone();
                                        let _ = h_del.update(app, |v, cx| v.delete_server(id.clone(), cx));
                                    }),
                            ),
                    ),
            );
        let _ = &mut card;
        card.into_any_element()
    }

    fn render_list_row(&self, s: &ServerRow, idx: usize, this: &gpui_kit::Entity<Self>) -> gpui_kit::AnyElement {
        let status = self.connection_status.get(&s.id).map(String::as_str);
        let status_hex = status_color_hex(status);
        let label = status_text(status);
        let gpath = group_path(&self.groups_full, &s.group_id);
        let h_term = this.clone();
        let h_sftp = this.clone();
        let h_edit = this.clone();
        let h_del = this.clone();
        let (tid, tname) = (s.id.clone(), s.name.clone());
        let (sid, sname) = (s.id.clone(), s.name.clone());
        let eid = s.id.clone();
        let did = s.id.clone();
        h_flex()
            .id(ElementId::Name(format!("server-row-{}", idx).into()))
            .w_full().px(px(12.)).py(px(8.)).gap(px(12.)).items_center()
            .border_t_1().border_color(tinted(0xffffff, 0.04))
            .child(
                h_flex().w(px(180.)).gap(px(4.)).items_center()
                    .when(s.requires_approval, |r| {
                        r.child(Icon::default().data(LOCK_SVG).size(px(11.)).text_color(color(0xf59e0b)))
                    })
                    .child(Label::new(s.name.clone()).text_xs().text_color(text_c())),
            )
            .child(Label::new(format!("{}:{}", s.host, s.port)).text_xs().text_color(muted_c()).w(px(180.)))
            .child(Label::new(s.username.clone()).text_xs().text_color(muted_c()).w(px(120.)))
            .child(Label::new(gpath).text_xs().text_color(muted_c()).flex_1())
            .child(
                div().w(px(88.)).flex().justify_start()
                    .child(
                        h_flex().gap(px(4.)).items_center().px(px(6.)).py(px(2.)).rounded(px(8.))
                            .bg(tinted(status_hex, 0.15))
                            .child(Label::new(label).text_xs().text_color(color(status_hex))),
                    ),
            )
            .child(
                h_flex().w(px(200.)).gap(px(2.)).items_center().justify_end()
                    .child(
                        Button::new(ElementId::Name(format!("srv-term-{}", idx).into()))
                            .ghost().xsmall().label("终端")
                            .on_click(move |_, _, app| {
                                let (id, name) = (tid.clone(), tname.clone());
                                let _ = h_term.update(app, |v, cx| v.connect_terminal(id.clone(), name.clone(), cx));
                            }),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("srv-sftp-{}", idx).into()))
                            .ghost().xsmall().label("SFTP")
                            .on_click(move |_, _, app| {
                                let (id, name) = (sid.clone(), sname.clone());
                                let _ = h_sftp.update(app, |v, cx| v.open_sftp(id.clone(), name.clone(), cx));
                            }),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("srv-edit-{}", idx).into()))
                            .ghost().xsmall().label("✎").tooltip("编辑")
                            .on_click(move |_, _, app| {
                                let id = eid.clone();
                                let _ = h_edit.update(app, |v, cx| v.open_edit(id.clone(), cx));
                            }),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("srv-del-{}", idx).into()))
                            .ghost().xsmall().label("×").tooltip("删除")
                            .on_click(move |_, _, app| {
                                let id = did.clone();
                                let _ = h_del.update(app, |v, cx| v.delete_server(id.clone(), cx));
                            }),
                    ),
            )
            .into_any_element()
    }

    fn env_filter_button(&self, id: impl Into<ElementId>, label: String, dot: Option<u32>, active: bool) -> Button {
        let fg = if active { color(PRIMARY_HEX) } else { text_c() };
        let mut b = Button::new(id).ghost().xsmall().px(px(10.)).py(px(4.)).rounded(px(6.));
        if active {
            b = b.bg(tinted(PRIMARY_HEX, 0.18));
        }
        match dot {
            Some(hex) => b
                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(color(hex)))
                .child(Label::new(label).text_xs().text_color(fg)),
            None => b.child(Label::new(label).text_xs().text_color(fg)),
        }
    }

    fn render_form_modal(&self, this: &gpui_kit::Entity<Self>, _cx: &App) -> gpui_kit::AnyElement {
        let is_edit = !self.form_state.id.is_empty();
        let title = if is_edit { "编辑服务器" } else { "添加服务器" };

        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_save = this.clone();
        let h_test = this.clone();
        let h_auth = this.clone();
        let h_approval = this.clone();

        let header = h_flex()
            .w_full().justify_between().items_center()
            .px(px(24.)).py(px(20.))
            .border_b_1().border_color(border_c())
            .child(Label::new(title).text_lg().text_color(text_c()).id("server-form-title"))
            .child(
                Button::new("server-form-x").ghost().xsmall().label("×")
                    .on_click(move |_, _, app| {
                        let _ = h_close.update(app, |v, cx| {
                            v.form_open = false;
                            v.form_test_status.clear();
                            cx.notify();
                        });
                    }),
            );

        let row_name_port = h_flex().gap(px(16.)).items_start()
            .child(
                v_flex().flex_1().gap(px(6.))
                    .child(Label::new("服务器名称 *").text_xs().text_color(muted_c()))
                    .child(Input::new(&self.form_name).id("server-form-name").w_full()),
            )
            .child(
                v_flex().flex_1().gap(px(6.))
                    .child(Label::new("端口").text_xs().text_color(muted_c()))
                    .child(Input::new(&self.form_port).id("server-form-port").w_full()),
            );

        let row_host = v_flex().gap(px(6.))
            .child(Label::new("主机地址").text_xs().text_color(muted_c()))
            .child(Input::new(&self.form_host).id("server-form-host").w_full());

        let row_user = v_flex().gap(px(6.))
            .child(Label::new("用户名").text_xs().text_color(muted_c()))
            .child(Input::new(&self.form_user).id("server-form-user").w_full());

        let is_password = self.form_state.auth_type != "key";
        let fieldset_bg = tinted(0xffffff, 0.04);
        let auth_body = if is_password {
            v_flex().gap(px(6.))
                .child(Label::new("密码").text_xs().text_color(muted_c()))
                .child(
                    Input::new(&self.form_password)
                        .id("server-form-password")
                        .w_full()
                        .content_type(InputContentType::Password)
                        .mask_toggle(),
                )
                .child(
                    Label::new(if is_edit {
                        "选用密码认证后密钥路径会被清空；出于安全考虑，原密码不会回显，留空即保持原密码不变。"
                    } else {
                        "选用密码认证后，密钥路径会被清空"
                    })
                    .text_xs()
                    .text_color(tinted(0x8b99ad, 0.8)),
                )
        } else {
            v_flex().gap(px(6.))
                .child(Label::new("SSH Key 路径 *").text_xs().text_color(muted_c()))
                .child(Input::new(&self.form_key).id("server-form-key").w_full())
                .child(
                    Label::new("选用密钥认证后，已保存的密码会被清除")
                        .text_xs()
                        .text_color(tinted(0x8b99ad, 0.8)),
                )
        };
        let auth_fieldset = v_flex()
            .w_full().gap(px(12.)).p(px(16.))
            .rounded(px(12.)).border_1().border_color(border_c()).bg(fieldset_bg)
            .child(Label::new("认证方式").text_sm().text_color(text_c()))
            .child(
                div().w_full().child(
                    ToggleGroup::new("server-form-auth")
                        .segmented().single()
                        .rounded(px(8.)).border_1().border_color(border_c())
                        .child(
                            Toggle::new("server-auth-password").label("密码")
                                .checked(is_password).w(px(276.)),
                        )
                        .child(
                            Toggle::new("server-auth-key").label("SSH 密钥")
                                .checked(!is_password).w(px(276.)),
                        )
                        .on_click(move |states: &Vec<bool>, _, app| {
                            let next = if states.first().copied().unwrap_or(false) {
                                "password"
                            } else if states.get(1).copied().unwrap_or(false) {
                                "key"
                            } else {
                                return;
                            };
                            let _ = h_auth.update(app, |v, cx| v.set_auth_type(next, cx));
                        }),
                ),
            )
            .child(auth_body);

        let group_field = v_flex().gap(px(6.))
            .child(Label::new("分组").text_xs().text_color(muted_c()))
            .child(self.d_form_group.element("server-form-group-select", 592.));

        let tags_field = v_flex().gap(px(6.))
            .child(Label::new("标签（逗号分隔）").text_xs().text_color(muted_c()))
            .child(Input::new(&self.form_tags).id("server-form-tags").w_full());

        let desc_field = v_flex().gap(px(6.))
            .child(Label::new("描述").text_xs().text_color(muted_c()))
            .child(div().id("server-form-desc").child(Textarea::new(&self.form_desc).w_full().h(px(64.))));

        let security_fieldset = v_flex()
            .w_full().gap(px(12.)).p(px(16.))
            .rounded(px(12.)).border_1().border_color(tinted(0xf59e0b, 0.35))
            .bg(tinted(0xf59e0b, 0.06))
            .child(
                h_flex().gap(px(8.)).items_center()
                    .child(Icon::default().data(SHIELD_SVG).size(px(16.)).text_color(text_c()))
                    .child(Label::new("安全管控").text_sm().text_color(text_c())),
            )
            .child(
                h_flex().justify_between().items_center().gap(px(12.))
                    .child(
                        v_flex().flex_1().gap(px(4.))
                            .child(
                                h_flex().gap(px(6.)).items_center()
                                    .child(Icon::default().data(LOCK_SVG).size(px(14.)).text_color(color(0xf59e0b)))
                                    .child(Label::new("执行审核").text_sm().text_color(color(0xf59e0b))),
                            )
                            .child(
                                Label::new("开启后，CLI 无法在此服务器执行命令，GUI 执行需人工确认")
                                    .text_xs().text_color(muted_c()),
                            ),
                    )
                    .child(
                        Switch::new("server-form-approval")
                            .checked(self.form_approval)
                            .on_click(move |checked, _, app| {
                                let checked = *checked;
                                let _ = h_approval.update(app, |v, cx| {
                                    v.form_approval = checked;
                                    cx.notify();
                                });
                            }),
                    ),
            );

        let body = div()
            .id("server-form-body")
            .flex().flex_col().gap(px(16.))
            .px(px(24.)).py(px(24.))
            .max_h(px(500.)).overflow_y_scrollbar()
            .child(row_name_port)
            .child(row_host)
            .child(row_user)
            .child(auth_fieldset)
            .child(group_field)
            .child(tags_field)
            .child(desc_field)
            .child(security_fieldset);

        let footer = h_flex()
            .w_full().justify_end().items_center().gap(px(12.))
            .px(px(24.)).py(px(16.))
            .border_t_1().border_color(border_c())
            .child(
                Button::new("server-form-test").ghost().label("测试连接")
                    .on_click(move |_, _, app| {
                        let _ = h_test.update(app, |v, cx| v.test_form_connection(cx));
                    }),
            )
            .child(
                Button::new("server-form-cancel").ghost().label("取消")
                    .on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| {
                            v.form_open = false;
                            v.form_test_status.clear();
                            cx.notify();
                        });
                    }),
            )
            .child(
                primary_btn("server-form-save").label("保存")
                    .on_click(move |_, _, app| {
                        let _ = h_save.update(app, |v, cx| v.save_server(cx));
                    }),
            );

        let result_bar = if self.form_test_status.is_empty() {
            None
        } else {
            let (fg, bg) = if self.form_test_status == "测试中…" {
                (color(PRIMARY_HEX), tinted(PRIMARY_HEX, 0.12))
            } else if self.form_test_ok {
                (color(0x10b981), tinted(0x10b981, 0.15))
            } else {
                (color(0xf87171), tinted(0xf87171, 0.15))
            };
            Some(
                div()
                    .id("server-form-test-result")
                    .mx(px(24.)).mb(px(20.)).p(px(12.)).rounded(px(8.)).bg(bg)
                    .child(Label::new(self.form_test_status.clone()).text_sm().text_color(fg)),
            )
        };

        let dialog = card("server-form")
            .w(px(640.))
            .p_0()
            .flex().flex_col()
            .max_h(px(720.))
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer)
            .children(result_bar);

        div()
            .id("server-form-overlay")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(tinted(0x000000, 0.50))
            .child(dialog)
            .into_any_element()
    }

    fn render_group_modal(&self, this: &gpui_kit::Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let tree = build_group_tree(&self.groups_full);
        let h_close = this.clone();
        let h_save = this.clone();
        let h_cancel = this.clone();
        let h_color = this.clone();

        let mut group_rows: Vec<gpui_kit::AnyElement> = Vec::new();
        for (g, depth) in &tree {
            let count = self.rows.iter().filter(|r| r.group_id == g.id).count();
            let h_add = this.clone();
            let h_edit = this.clone();
            let h_del = this.clone();
            let gid_add = g.id.clone();
            let gid_edit = g.id.clone();
            let gid_del = g.id.clone();
            let mut row = h_flex()
                .id(ElementId::Name(format!("group-row-{}", g.id).into()))
                .w_full().gap(px(10.)).items_center().py(px(10.)).pr(px(12.))
                .pl(px(12. + *depth as f32 * 20.))
                .rounded(px(8.)).bg(tinted(0xffffff, 0.05));
            if g.parent_id.is_some() {
                row = row.child(Label::new("└").text_xs().text_color(muted_c()));
            }
            row = row
                .child(div().w(px(12.)).h(px(12.)).rounded_full().bg(color(parse_hex_color(&g.color))))
                .child(Label::new(g.name.clone()).text_sm().text_color(text_c()).flex_1())
                .child(Label::new(format!("{} 台", count)).text_xs().text_color(muted_c()))
                .child(
                    Button::new(ElementId::Name(format!("group-add-child-{}", g.id).into()))
                        .ghost().xsmall().label("+").tooltip("添加子分组")
                        .on_click(move |_, _, app| {
                            let id = gid_add.clone();
                            let _ = h_add.update(app, |v, cx| v.begin_add_child(id.clone(), cx));
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("group-edit-{}", g.id).into()))
                        .ghost().xsmall().label("✎").tooltip("编辑")
                        .on_click(move |_, _, app| {
                            let id = gid_edit.clone();
                            let _ = h_edit.update(app, |v, cx| v.begin_edit_group(id.clone(), cx));
                        }),
                )
                .child(
                    danger_btn(ElementId::Name(format!("group-del-{}", g.id).into()))
                        .xsmall().label("×").tooltip("删除")
                        .on_click(move |_, _, app| {
                            let id = gid_del.clone();
                            let _ = h_del.update(app, |v, cx| v.delete_group(id.clone(), cx));
                        }),
                );
            group_rows.push(row.into_any_element());
        }
        if group_rows.is_empty() {
            group_rows.push(
                div().w_full().py(px(20.)).flex().justify_center()
                    .child(Label::new("暂无分组").text_sm().text_color(muted_c()))
                    .into_any_element(),
            );
        }

        let heading = if self.editing_group_id.is_some() {
            "编辑分组"
        } else if self.adding_child_to.is_some() {
            "添加子分组"
        } else {
            "添加新分组"
        };
        let name_empty = self.new_group_input.read(cx).value().trim().is_empty();
        let save_label = if self.editing_group_id.is_some() { "保存" } else { "添加" };

        let mut form_panel = v_flex()
            .w_full().gap(px(10.)).pt(px(16.))
            .border_t_1().border_color(border_c())
            .child(Label::new(heading).text_sm().text_color(text_c()))
            .child(
                h_flex().gap(px(10.)).items_center()
                    .child(div().flex_1().child(Input::new(&self.new_group_input).id("group-name-input").w_full()))
                    .child(
                        div()
                            .id("group-color-swatch")
                            .w(px(40.)).h(px(36.)).rounded(px(6.)).border_1().border_color(border_c())
                            .bg(color(parse_hex_color(&self.new_group_color)))
                            .on_click(move |_, _, app| {
                                let _ = h_color.update(app, |v, cx| v.cycle_group_color(cx));
                            }),
                    ),
            );
        if self.editing_group_id.is_none() {
            form_panel = form_panel.child(
                v_flex().gap(px(6.))
                    .child(Label::new("父分组").text_xs().text_color(muted_c()))
                    .child(self.d_group_parent.element("group-parent-select", 460.)),
            );
        }
        let save_btn = if name_empty {
            Button::new("group-save-btn").secondary().label(save_label).text_color(muted_c())
        } else {
            Button::new("group-save-btn").primary().label(save_label)
        };
        let mut footer = h_flex().w_full().gap(px(10.)).items_center().justify_end();
        if self.editing_group_id.is_some() || self.adding_child_to.is_some() {
            footer = footer.child(
                Button::new("group-cancel-btn").ghost().label("取消")
                    .on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| v.cancel_group_edit(cx));
                    }),
            );
        }
        footer = footer.child(
            save_btn.on_click(move |_, _, app| {
                let _ = h_save.update(app, |v, cx| v.save_group(cx));
            }),
        );
        form_panel = form_panel.child(footer);
        if !self.group_status.is_empty() {
            let fg = if self.group_status_err { color(0xf87171) } else { color(PRIMARY_HEX) };
            form_panel = form_panel.child(
                Label::new(self.group_status.clone()).text_xs().text_color(fg).id("group-status-text"),
            );
        }

        let dialog = card("group-manage-modal")
            .w(px(520.))
            .flex().flex_col().gap(px(12.))
            .child(
                h_flex().justify_between().items_center()
                    .child(Label::new("管理分组").text_lg().text_color(text_c()).id("group-modal-title"))
                    .child(
                        Button::new("group-modal-close").ghost().xsmall().label("×")
                            .on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| v.close_group_modal(cx));
                            }),
                    ),
            )
            .child(
                v_flex().w_full().gap(px(8.)).max_h(px(240.)).overflow_y_scrollbar()
                    .children(group_rows),
            )
            .child(form_panel);

        div()
            .id("group-manage-overlay")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(tinted(0x000000, 0.50))
            .child(dialog)
            .into_any_element()
    }
}

impl Render for ServerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pending_inputs = std::mem::take(&mut *self.pending_inputs.borrow_mut());
        if !pending_inputs.is_empty() {
            cx.defer_in(window, move |_v, win, app| {
                for (input, value) in pending_inputs {
                    input.update(app, |state, cx| state.set_value(value.clone(), win, cx));
                }
            });
        }
        let pending_textareas = std::mem::take(&mut *self.pending_textareas.borrow_mut());
        if !pending_textareas.is_empty() {
            cx.defer_in(window, move |_v, win, app| {
                for (input, value) in pending_textareas {
                    input.update(app, |state, cx| state.set_value(value.clone(), win, cx));
                }
            });
        }
        if self.group_modal && (self.needs_group_parent_sync || self.group_parent_ids.len() != self.groups_full.len() + 1) {
            self.needs_group_parent_sync = false;
            self.sync_group_parent_dropdown(window, cx);
        }
        if self.form_open && (self.needs_form_group_sync || self.form_group_ids.len() != self.groups_full.len() + 1) {
            self.needs_form_group_sync = false;
            self.sync_form_group_dropdown(window, cx);
        }

        let sections = build_server_sections(&self.rows, &self.groups_full, &self.group_filter, &self.search);
        let root_filters = root_group_filters(&self.rows, &self.groups_full);
        let visible_rows: Vec<ServerRow> = sections.iter().flat_map(|s| s.servers.iter().cloned()).collect();
        let view_mode = self.view_mode;
        let this = cx.entity().clone();

        // ---------- PageHeader ----------
        let header = super::ui_style::page_header(
            "server-page-header",
            "基础设施", "server-breadcrumb",
            "服务器管理", "server-title",
            "服务器、分组与环境筛选；终端 / SFTP / 部署直达", "server-subtitle",
            None,
            Some(
                h_flex().id("server-header-actions").items_center().gap(px(8.))
                    .child(primary_btn("server-add").label("+ 添加服务器")
                        .on_click(cx.listener(|view, _, _, cx| view.open_add(cx))))
                    .child(secondary_btn("server-refresh").label("刷新")
                        .on_click(cx.listener(|view, _, _, cx| view.reload(cx))))
                    .child(secondary_btn("manage-groups-btn").label("管理分组")
                        .on_click(cx.listener(|v, _, _, cx| v.open_group_modal(cx))))
                    .child(div().w(px(1.)).h(px(20.)).bg(border_c()).mx(px(2.)))
                    .child(
                        secondary_btn("server-toggle-view")
                            .label(if view_mode == ServerViewMode::Card { "列表视图" } else { "卡片视图" })
                            .tooltip(if view_mode == ServerViewMode::Card { "切换为列表（更密）" } else { "切换为卡片" })
                            .on_click(cx.listener(|v, _, _, cx| v.toggle_view_mode(cx))),
                    )
                    .into_any_element(),
            ),
        );

        // ---------- 环境筛选（顶层分组）+ 搜索 ----------
        let mut filter_row = h_flex().id("server-filter-row").items_center().gap(px(12.)).flex_wrap()
            .child(
                h_flex().id("server-env-seg").items_center().gap(px(4.)).flex_wrap()
                    .child(self.env_filter_button(
                        "server-env-all",
                        format!("全部 {}", self.rows.len()),
                        None,
                        self.group_filter.is_empty(),
                    ).on_click(cx.listener(|v, _, _, cx| { v.group_filter.clear(); cx.notify(); })))
                    .children(root_filters.iter().map(|f| {
                        let fid = f.id.clone();
                        self.env_filter_button(
                            ElementId::Name(format!("server-env-{}", f.id).into()),
                            format!("{} {}", f.name, f.count),
                            Some(parse_hex_color(&f.color)),
                            self.group_filter == f.id,
                        )
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.group_filter = fid.clone();
                            cx.notify();
                        }))
                    })),
            );
        filter_row = filter_row.child(
            h_flex().flex_1().min_w(px(220.)).items_center().gap(px(8.))
                .child(Icon::new(IconName::Search).size(px(14.)).text_color(muted_c()))
                .child(div().flex_1().child(Input::new(&self.search_input).w_full())),
        );
        if !self.status.is_empty() {
            filter_row = filter_row.child(
                Label::new(self.status.clone()).text_xs().text_color(muted_c()).id("server-status"),
            );
        }

        // ---------- 主体：卡片网格 / 列表视图 / 空态 ----------
        let body: gpui_kit::AnyElement = if visible_rows.is_empty() {
            let truly_empty = self.rows.is_empty() && self.search.trim().is_empty() && self.group_filter.is_empty();
            if truly_empty {
                div().id("server-empty").flex_1().flex().items_center().justify_center().child(
                    card("server-empty-card").w(px(420.)).flex().flex_col().items_center().justify_center().gap(px(10.)).py(px(32.))
                        .child(Label::new("暂无服务器").text_base().text_color(text_c()))
                        .child(Label::new("点击上方「+ 添加服务器」按钮，管理你的远程服务器").text_sm().text_color(muted_c()))
                        .child(primary_btn("server-empty-add").label("+ 添加第一个服务器")
                            .on_click(cx.listener(|v, _, _, cx| v.open_add(cx)))),
                ).into_any_element()
            } else {
                let msg = if !self.search.trim().is_empty() {
                    "没有找到匹配的服务器"
                } else {
                    "暂无服务器，点击上方按钮添加"
                };
                div().id("server-empty").flex_1().flex().items_center().justify_center().child(
                    card("server-empty-card").w(px(420.)).flex().items_center().justify_center().py(px(32.))
                        .child(Label::new(msg).text_sm().text_color(muted_c())),
                ).into_any_element()
            }
        } else if view_mode == ServerViewMode::List {
            let idx_of = |id: &str| visible_rows.iter().position(|s| s.id == id).unwrap_or(0);
            let rows = visible_rows.iter().map(|s| {
                let idx = idx_of(&s.id);
                self.render_list_row(s, idx, &this)
            }).collect::<Vec<_>>();
            v_flex().id("server-list").flex_1().min_h(px(0.)).gap(px(0.))
                .border_1().border_color(border_c()).rounded(px(12.)).bg(card_bg())
                .overflow_hidden()
                .child(
                    h_flex().w_full().px(px(12.)).py(px(8.)).gap(px(12.)).items_center()
                        .bg(tinted(0xffffff, 0.04))
                        .child(Label::new("名称").text_xs().text_color(muted_c()).w(px(180.)))
                        .child(Label::new("主机").text_xs().text_color(muted_c()).w(px(180.)))
                        .child(Label::new("用户").text_xs().text_color(muted_c()).w(px(120.)))
                        .child(Label::new("分组").text_xs().text_color(muted_c()).flex_1())
                        .child(Label::new("状态").text_xs().text_color(muted_c()).w(px(88.)))
                        .child(Label::new("操作").text_xs().text_color(muted_c()).w(px(200.))),
                )
                .child(
                    div().id("server-list-body").flex().flex_col().flex_1().min_h(px(0.)).overflow_y_scrollbar()
                        .children(rows),
                )
                .into_any_element()
        } else {
            let idx_of = |id: &str| visible_rows.iter().position(|s| s.id == id).unwrap_or(0);
            let sections_view = sections.iter().map(|sec: &ServerSection| {
                let online = online_count(&sec.servers, &self.connection_status);
                let cards = sec.servers.iter().map(|s| {
                    let idx = idx_of(&s.id);
                    self.render_card(s, idx, &this)
                }).collect::<Vec<_>>();
                v_flex()
                    .id(ElementId::Name(format!("server-section-{}", sec.key).into()))
                    .w_full().gap(px(8.))
                    .child(
                        h_flex().gap(px(8.)).items_center()
                            .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(color(parse_hex_color(&sec.color))))
                            .child(Label::new(sec.name.clone()).text_sm().text_color(text_c()))
                            .child(
                                div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(0xffffff, 0.06))
                                    .child(Label::new(format!("{}", sec.servers.len())).text_xs().text_color(muted_c())),
                            )
                            .when(!sec.env_name.is_empty() && sec.env_name != sec.name, |r| {
                                r.child(Label::new(sec.env_name.clone()).text_xs().text_color(muted_c()))
                            })
                            .when(online > 0, |r| {
                                r.child(
                                    h_flex().gap(px(4.)).items_center()
                                        .child(div().w(px(4.)).h(px(4.)).rounded_full().bg(color(0x10b981)))
                                        .child(Label::new(format!("{} 在线", online)).text_xs().text_color(color(0x10b981))),
                                )
                            }),
                    )
                    .child(
                        h_flex().w_full().flex_wrap().gap(px(8.)).items_start().children(cards),
                    )
                    .into_any_element()
            }).collect::<Vec<_>>();
            div().id("server-cards").flex_1().min_h(px(0.)).overflow_y_scrollbar()
                .child(v_flex().w_full().gap(px(16.)).children(sections_view))
                .into_any_element()
        };

        let root = div().size_full().relative().child(
            v_flex().size_full().bg(page_bg()).p(px(16.)).gap(px(12.)).min_h(px(0.))
                .child(header)
                .child(filter_row)
                .child(body),
        );
        root
    }
}
