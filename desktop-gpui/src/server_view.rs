//! 服务器管理页：对齐 MyXterm 的 Sessions 树 + Hosts 主机页体验。
//!
//! 骨架：左侧可筛选的服务器/分组树（收藏、分组文件夹、未分组、选中服务器详情）
//! + 右侧主机页（标题与搜索、卡片/列表视图切换、收藏/最近连接/分组区块、新建/批量执行）。
//! 组件细节使用 Fluent 2 / IBM Carbon 控件（Input / Select / ToggleGroup / Switch / Checkbox / 居中弹窗）。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Icon, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::component::Disableable;
use gpui_kit::prelude::*;
use gpui_kit::FontWeight;
use gpui_kit::{
    App, AppContext, ClickEvent, ClipboardItem, Context, ElementId, Entity, IntoElement, Render,
    Window, div, px,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

use super::bridge::CoreBridge;
use super::dropdown::Dropdown;
use super::server_state::{
    HostSection, ServerForm, ServerGroupRow, ServerRow, build_group_tree, env_color_hex,
    env_counts, env_label, favorite_servers, group_matches_search, group_path, group_tree_count,
    host_sections, is_prod_env, normalize_env, parse_hex_color, parse_server_groups,
    parse_servers, parse_tags_input, search_hosts, server_matches_search, validate_group_parent,
};
use super::ui_icons::icon as ui_icon;
use super::mx_style::{
    self as mx, border_c, card_bg, color, danger_btn, is_light_mode, modal_card, modal_close_btn,
    modal_footer, modal_header, modal_overlay, modal_title, muted_c, page_bg, primary_btn, primary_c,
    secondary_btn, text_c, tinted,
};

const LOCK_SVG: &[u8] = include_bytes!("../assets/icons/lock.svg");
const SHIELD_SVG: &[u8] = include_bytes!("../assets/icons/shield-lock.svg");
const GROUP_COLORS: [&str; 1] = ["#8793AE"];
const DEFAULT_GROUP_COLOR: &str = "#8793AE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerViewMode {
    Card,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DeleteTarget {
    Server { id: String, name: String },
    Group { id: String, name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BatchResultRow {
    server_id: String,
    name: String,
    environment: String,
    success: bool,
    output: String,
    error: String,
    truncated: bool,
}

pub struct ServerView {
    bridge: CoreBridge,
    rows: Vec<ServerRow>,
    groups_full: Vec<ServerGroupRow>,
    tree_query: String,
    host_query: String,
    tree_query_input: Entity<InputState>,
    host_query_input: Entity<InputState>,
    collapsed_groups: HashSet<String>,
    selected_group: String,
    selected_server: Option<String>,
    view_mode: ServerViewMode,
    connection_status: HashMap<String, String>,
    status: String,
    // 表单弹窗
    form_open: bool,
    form_tab: usize,
    form_state: ServerForm,
    form_approval: bool,
    form_test_status: String,
    form_test_ok: bool,
    form_connect_after_save: bool,
    form_name: Entity<InputState>,
    form_host: Entity<InputState>,
    form_port: Entity<InputState>,
    form_user: Entity<InputState>,
    form_password: Entity<InputState>,
    form_key: Entity<InputState>,
    form_tags: Entity<InputState>,
    form_desc: Entity<TextareaState>,
    d_form_group: Dropdown,
    form_group_ids: Vec<String>,
    needs_form_group_sync: bool,
    // 分组管理弹窗
    group_modal: bool,
    group_status: String,
    group_status_err: bool,
    new_group_input: Entity<InputState>,
    new_group_color: String,
    editing_group_id: Option<String>,
    adding_child_to: Option<String>,
    d_group_parent: Dropdown,
    group_parent_ids: Vec<Option<String>>,
    group_parent_pending_index: Option<usize>,
    needs_group_parent_sync: bool,
    // 删除确认弹窗
    delete_target: Option<DeleteTarget>,
    // 批量执行弹窗
    batch_open: bool,
    batch_command_input: Entity<InputState>,
    batch_targets: HashSet<String>,
    batch_results: Vec<BatchResultRow>,
    batch_running: bool,
    batch_status: String,
    // 交给 shell 打开终端 / 文件面板
    pending_terminal: std::cell::RefCell<Option<(String, String, bool)>>,
    pending_inputs: std::cell::RefCell<Vec<(Entity<InputState>, String)>>,
    pending_textareas: std::cell::RefCell<Vec<(Entity<TextareaState>, String)>>,
}

impl ServerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let tree_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("筛选此树…"));
        let host_query_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索主机（如 env:prod）")
        });
        let batch_command_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入要在选中主机上执行的命令，如 hostname"));
        let new_group_input = cx.new(|cx| InputState::new(window, cx).placeholder("分组名称"));
        let form_name = cx.new(|cx| InputState::new(window, cx).placeholder("生产服务器"));
        let form_host = cx.new(|cx| InputState::new(window, cx).placeholder("192.0.2.10"));
        let form_port = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        let form_user = cx.new(|cx| InputState::new(window, cx).placeholder("root"));
        let form_password = cx.new(|cx| InputState::new(window, cx).placeholder("输入 SSH 登录密码").masked(true));
        let form_key = cx.new(|cx| InputState::new(window, cx).placeholder("~/.ssh/id_ed25519"));
        let form_tags = cx.new(|cx| InputState::new(window, cx).placeholder("生产, Web, API"));
        let form_desc = cx.new(|cx| TextareaState::new(window, cx));
        let d_group_parent = Dropdown::new(Vec::new(), None, window, cx);
        let d_form_group = Dropdown::new(Vec::new(), None, window, cx);
        cx.subscribe(&tree_query_input, |this, _input, event, cx| {
            if let InputEvent::Change = event {
                this.tree_query = this.tree_query_input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&host_query_input, |this, _input, event, cx| {
            if let InputEvent::Change = event {
                this.host_query = this.host_query_input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        let mut view = Self {
            bridge,
            rows: Vec::new(),
            groups_full: Vec::new(),
            tree_query: String::new(),
            host_query: String::new(),
            tree_query_input,
            host_query_input,
            collapsed_groups: HashSet::new(),
            selected_group: String::new(),
            selected_server: None,
            view_mode: ServerViewMode::Card,
            connection_status: HashMap::new(),
            status: "正在读取服务器列表…".to_string(),
            form_open: false,
            form_tab: 0,
            form_state: ServerForm::default(),
            form_approval: false,
            form_test_status: String::new(),
            form_test_ok: false,
            form_connect_after_save: false,
            form_name,
            form_host,
            form_port,
            form_user,
            form_password,
            form_key,
            form_tags,
            form_desc,
            d_form_group,
            form_group_ids: Vec::new(),
            needs_form_group_sync: true,
            group_modal: false,
            group_status: String::new(),
            group_status_err: false,
            new_group_input,
            new_group_color: DEFAULT_GROUP_COLOR.into(),
            editing_group_id: None,
            adding_child_to: None,
            d_group_parent,
            group_parent_ids: Vec::new(),
            group_parent_pending_index: None,
            needs_group_parent_sync: true,
            delete_target: None,
            batch_open: false,
            batch_command_input,
            batch_targets: HashSet::new(),
            batch_results: Vec::new(),
            batch_running: false,
            batch_status: String::new(),
            pending_terminal: std::cell::RefCell::new(None),
            pending_inputs: std::cell::RefCell::new(Vec::new()),
            pending_textareas: std::cell::RefCell::new(Vec::new()),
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

    fn set_input(&self, input: &Entity<InputState>, value: &str, _cx: &mut Context<Self>) {
        self.pending_inputs.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn set_textarea(&self, input: &Entity<TextareaState>, value: &str, _cx: &mut Context<Self>) {
        self.pending_textareas.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn input_value(&self, input: &Entity<InputState>, cx: &App) -> String {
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
                            this.status = format!("共 {} 台服务器 · {} 个分组", this.rows.len(), this.groups_full.len());
                            if let Some(sel) = this.selected_server.clone()
                                && !this.rows.iter().any(|r| r.id == sel)
                            {
                                this.selected_server = None;
                            }
                            if !this.selected_group.is_empty()
                                && !this.groups_full.iter().any(|g| g.id == this.selected_group)
                            {
                                this.selected_group.clear();
                            }
                            this.needs_group_parent_sync = true;
                            this.needs_form_group_sync = true;
                        }
                        Err(e) => this.status = format!("读取失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    /// 由 shell 在终端连接状态变化时调用（真实连接状态，而非点击即在线）。
    pub fn on_terminal_state(&mut self, id: &str, state: &str, cx: &mut Context<Self>) {
        let prev = self.connection_status.get(id).cloned();
        self.connection_status.insert(id.to_string(), state.to_string());
        if state == "online" && prev.as_deref() != Some("online") {
            let now = chrono::Utc::now().to_rfc3339();
            if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
                row.last_connected_at = now;
            }
            let sid = id.to_string();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(
                cx,
                move |core| async move {
                    let _ = core.touch_server_last_connected(&sid).await;
                    Ok(())
                },
                move |_res, app| {
                    handle.update(app, |_this, cx| cx.notify());
                },
            );
        }
        cx.notify();
    }

    pub fn take_pending_terminal(&self) -> Option<(String, String, bool)> {
        self.pending_terminal.borrow_mut().take()
    }

    pub fn connect_terminal(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        *self.pending_terminal.borrow_mut() = Some((id, name, false));
        cx.notify();
    }

    pub fn open_sftp(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        *self.pending_terminal.borrow_mut() = Some((id, name, true));
        cx.notify();
    }

    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        self.open_add_in_group(String::new(), cx);
    }

    pub fn open_add_in_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.form_state = ServerForm {
            port: 22,
            auth_type: "password".into(),
            group_id,
            environment: String::new(),
            ..Default::default()
        };
        self.form_tab = 0;
        self.form_approval = false;
        self.form_test_status.clear();
        self.form_test_ok = false;
        self.form_connect_after_save = false;
        self.needs_form_group_sync = true;
        self.group_modal = false;
        self.delete_target = None;
        self.fill_form(cx);
        self.form_open = true;
        cx.notify();
    }

    pub fn open_add_form_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_add(cx);
    }

    pub fn open_edit(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id).cloned() else { return };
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
            environment: row.environment,
            favorite: row.favorite,
            last_connected_at: row.last_connected_at,
        };
        self.form_tab = 0;
        self.form_approval = row.requires_approval;
        self.form_test_status.clear();
        self.form_test_ok = false;
        self.form_connect_after_save = false;
        self.needs_form_group_sync = true;
        self.group_modal = false;
        self.delete_target = None;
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
        if !self.form_group_ids.is_empty() {
            let row = self.d_form_group.state.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
            self.form_state.group_id = self.form_group_ids.get(row).cloned().unwrap_or_default();
        }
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

    pub fn set_form_env(&mut self, env: &'static str, cx: &mut Context<Self>) {
        self.form_state.environment = normalize_env(env);
        cx.notify();
    }

    pub fn set_form_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.form_tab = tab;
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
        let has_new_creds = match form.auth_type.as_str() {
            "password" => !form.password.is_empty(),
            _ => !form.ssh_key_path.trim().is_empty(),
        };
        bridge.request(
            cx,
            move |core| async move {
                let mut params = json!({
                    "host": form.host, "port": form.port, "username": form.username,
                    "password": if form.auth_type == "password" { Value::String(form.password.clone()) } else { Value::Null },
                    "sshKeyPath": if form.auth_type == "key" { Value::String(form.ssh_key_path.clone()) } else { Value::Null },
                    "authType": form.auth_type,
                });
                // 编辑时留空密码：交给后端从库中读取旧凭据（凭据不经过 UI 明文回显）
                if !form.id.is_empty() && !has_new_creds {
                    params["serverId"] = json!(form.id);
                    params["password"] = Value::Null;
                    params["sshKeyPath"] = Value::Null;
                }
                core.ssh_test_connection(params).await
            },
            move |res, app| {
                handle.update(app, |v, cx| {
                    match res {
                        Ok(_) => {
                            v.form_test_status = "连接成功".into();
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
            },
        );
    }

    fn save_server_impl(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        self.collect_form(cx);
        if let Err(e) = self.form_state.validate() {
            self.form_test_status = format!("校验失败: {}", e);
            self.form_test_ok = false;
            cx.notify();
            return;
        }
        let params = self.form_state.to_params();
        let is_edit = !self.form_state.id.is_empty();
        let name = self.form_state.name.trim().to_string();
        let sid = self.form_state.id.clone();
        self.form_connect_after_save = connect_after;
        self.status = if is_edit { "正在保存修改…" } else { "正在添加服务器…" }.to_string();
        self.form_test_status = "保存中…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let res = if is_edit { core.update_server(params).await } else { core.add_server(params).await }?;
                let id = res["id"].as_str().map(str::to_string).unwrap_or(sid);
                Ok((id, is_edit, name))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((id, is_edit, name)) => {
                            this.form_open = false;
                            this.form_test_status.clear();
                            this.form_test_ok = false;
                            this.selected_server = Some(id.clone());
                            this.status = if is_edit { "服务器已更新" } else { "服务器已添加" }.to_string();
                            let connect = this.form_connect_after_save;
                            this.form_connect_after_save = false;
                            if connect {
                                *this.pending_terminal.borrow_mut() = Some((id, name, false));
                            }
                            this.reload(cx);
                        }
                        Err(e) => {
                            this.form_test_status = format!("保存失败: {}", e);
                            this.form_test_ok = false;
                            this.status = format!("保存失败: {}", e);
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    pub fn save_server(&mut self, cx: &mut Context<Self>) {
        self.save_server_impl(false, cx);
    }

    pub fn save_server_and_connect(&mut self, cx: &mut Context<Self>) {
        self.save_server_impl(true, cx);
    }

    fn toggle_favorite(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id).cloned() else { return };
        let next = !row.favorite;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let sid = id.clone();
        self.status = if next { "正在收藏…" } else { "正在取消收藏…" }.to_string();
        cx.notify();
        bridge.request(
            cx,
            move |core| async move {
                core.set_server_favorite(&sid, next).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(()) => {
                            if let Some(r) = this.rows.iter_mut().find(|r| r.id == id) {
                                r.favorite = next;
                            }
                            this.status = if next { "已收藏" } else { "已取消收藏" }.to_string();
                        }
                        Err(e) => this.status = format!("操作失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn request_delete_server(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.delete_target = Some(DeleteTarget::Server { id, name });
        cx.notify();
    }

    fn request_delete_group(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.delete_target = Some(DeleteTarget::Group { id, name });
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.delete_target = None;
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.delete_target.take() else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        match target {
            DeleteTarget::Server { id, name } => {
                let del_id = id.clone();
                bridge.request(
                    cx,
                    move |core| async move {
                        core.delete_server(&del_id).await?;
                        Ok(())
                    },
                    move |res, app| {
                        handle.update(app, |this, cx| {
                            match res {
                                Ok(()) => {
                                    this.connection_status.remove(&id);
                                    if this.selected_server.as_deref() == Some(id.as_str()) {
                                        this.selected_server = None;
                                    }
                                    this.status = format!("服务器「{}」已删除", name);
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
            DeleteTarget::Group { id, name } => {
                let gid = id.clone();
                bridge.request(
                    cx,
                    move |core| async move {
                        core.delete_server_group(&gid).await?;
                        Ok(())
                    },
                    move |res, app| {
                        handle.update(app, |this, cx| {
                            match res {
                                Ok(()) => {
                                    if this.selected_group == id {
                                        this.selected_group.clear();
                                    }
                                    if this.editing_group_id.as_deref() == Some(id.as_str()) {
                                        this.editing_group_id = None;
                                    }
                                    if this.adding_child_to.as_deref() == Some(id.as_str()) {
                                        this.adding_child_to = None;
                                    }
                                    this.group_status = format!("已删除分组「{}」及其子分组（服务器改为未分组）", name);
                                    this.group_status_err = false;
                                    this.needs_group_parent_sync = true;
                                    this.reload(cx);
                                }
                                Err(e) => {
                                    this.status = format!("删除分组失败: {}", e);
                                    cx.notify();
                                }
                            }
                        });
                    },
                );
            }
        }
    }

    // ============ 批量执行 ============

    pub fn open_batch_with_command(&mut self, command: String, cx: &mut Context<Self>) {
        self.open_batch_modal(Some(command), cx);
    }

    pub fn open_batch_modal(&mut self, prefill: Option<String>, cx: &mut Context<Self>) {
        self.batch_open = true;
        self.batch_results.clear();
        self.batch_running = false;
        self.batch_status.clear();
        // 默认选中：当前选中的服务器；否则当前筛选范围内的服务器
        let targets: HashSet<String> = if let Some(sel) = self.selected_server.clone() {
            self.rows.iter().filter(|r| r.id == sel).map(|r| r.id.clone()).collect()
        } else if !self.selected_group.is_empty() || !self.host_query.trim().is_empty() {
            search_hosts(&self.rows, &self.groups_full, &self.host_query, &self.selected_group)
                .into_iter()
                .map(|r| r.id)
                .collect()
        } else {
            HashSet::new()
        };
        self.batch_targets = targets;
        if let Some(cmd) = prefill {
            self.set_input(&self.batch_command_input, &cmd, cx);
        }
        cx.notify();
    }

    fn toggle_batch_target(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.batch_targets.remove(&id) {
            self.batch_targets.insert(id);
        }
        cx.notify();
    }

    fn batch_select_all(&mut self, cx: &mut Context<Self>) {
        self.batch_targets = self.rows.iter().map(|r| r.id.clone()).collect();
        cx.notify();
    }

    fn batch_clear_targets(&mut self, cx: &mut Context<Self>) {
        self.batch_targets.clear();
        cx.notify();
    }

    fn run_batch(&mut self, cx: &mut Context<Self>) {
        if self.batch_running {
            return;
        }
        let command = self.input_value(&self.batch_command_input, cx).trim().to_string();
        if command.is_empty() {
            self.batch_status = "请输入要执行的命令".into();
            cx.notify();
            return;
        }
        let targets: Vec<(String, String, String)> = self
            .rows
            .iter()
            .filter(|r| self.batch_targets.contains(&r.id))
            .map(|r| (r.id.clone(), r.name.clone(), r.environment.clone()))
            .collect();
        if targets.is_empty() {
            self.batch_status = "请至少选择一台目标主机".into();
            cx.notify();
            return;
        }
        self.batch_running = true;
        self.batch_results.clear();
        self.batch_status = format!("正在 {} 台主机上执行…", targets.len());
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let cmd = command.clone();
        bridge.request(
            cx,
            move |core| async move {
                let mut results = Vec::new();
                for (id, name, env) in targets {
                    let res = core.exec_ssh_commands_for_server(&id, vec![cmd.clone()]).await;
                    match res {
                        Ok(v) => {
                            let entry = v
                                .get("results")
                                .and_then(|r| r.get(&cmd));
                            let success = entry.and_then(|e| e.get("success")).and_then(Value::as_bool).unwrap_or(false);
                            let output = entry.and_then(|e| e.get("output")).and_then(Value::as_str).unwrap_or("").to_string();
                            let err = entry.and_then(|e| e.get("errorOutput")).and_then(Value::as_str).unwrap_or("").to_string();
                            let truncated = entry.and_then(|e| e.get("truncated")).and_then(Value::as_bool).unwrap_or(false);
                            results.push(BatchResultRow {
                                server_id: id,
                                name,
                                environment: env,
                                success,
                                output,
                                error: err,
                                truncated,
                            });
                        }
                        Err(e) => results.push(BatchResultRow {
                            server_id: id,
                            name,
                            environment: env,
                            success: false,
                            output: String::new(),
                            error: e,
                            truncated: false,
                        }),
                    }
                }
                Ok(results)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.batch_running = false;
                    match res {
                        Ok(rows) => {
                            let ok = rows.iter().filter(|r| r.success).count();
                            let fail = rows.len().saturating_sub(ok);
                            this.batch_status = format!("执行完成：{} 成功 / {} 失败", ok, fail);
                            this.batch_results = rows;
                        }
                        Err(e) => {
                            this.batch_status = format!("批量执行失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    // ============ 分组管理 ============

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
        self.delete_target = None;
        cx.notify();
    }

    pub fn open_group_modal_for_demo(&mut self, cx: &mut Context<Self>) {
        self.open_group_modal(cx);
    }

    pub fn open_add_child_group(&mut self, parent_id: String, cx: &mut Context<Self>) {
        self.form_open = false;
        self.group_modal = true;
        self.editing_group_id = None;
        self.adding_child_to = Some(parent_id);
        self.new_group_color = DEFAULT_GROUP_COLOR.into();
        self.group_status.clear();
        self.group_status_err = false;
        self.set_input(&self.new_group_input, "", cx);
        self.needs_group_parent_sync = true;
        self.delete_target = None;
        cx.notify();
    }

    pub fn open_edit_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let Some(g) = self.groups_full.iter().find(|g| g.id == group_id).cloned() else { return };
        self.form_open = false;
        self.group_modal = true;
        self.editing_group_id = Some(group_id);
        self.adding_child_to = None;
        self.new_group_color = if g.color.trim().is_empty() { DEFAULT_GROUP_COLOR.into() } else { g.color.clone() };
        self.group_status.clear();
        self.group_status_err = false;
        self.set_input(&self.new_group_input, &g.name, cx);
        self.group_parent_pending_index = Some(0);
        self.needs_group_parent_sync = true;
        self.delete_target = None;
        cx.notify();
    }

    fn close_group_modal(&mut self, cx: &mut Context<Self>) {
        self.group_modal = false;
        self.editing_group_id = None;
        self.adding_child_to = None;
        self.group_status.clear();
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
            bridge.request(
                cx,
                move |core| async move {
                    core.update_server_group(&gid, json!({
                        "name": name, "description": g.description,
                        "parentId": g.parent_id, "color": color,
                    })).await?;
                    Ok(())
                },
                move |res, app| {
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
                },
            );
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
            bridge.request(
                cx,
                move |core| async move {
                    core.add_server_group(json!({
                        "id": gid, "name": name, "description": "", "parentId": parent_id,
                        "color": color, "createdAt": now, "updatedAt": now
                    })).await?;
                    Ok(())
                },
                move |res, app| {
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
                },
            );
        }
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
        self.form_open || self.group_modal || self.delete_target.is_some() || self.batch_open
    }

    pub fn render_server_modals(&self, this: Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let mut layers: Vec<gpui_kit::AnyElement> = Vec::new();
        if self.form_open {
            layers.push(self.render_form_modal(&this, cx));
        } else if self.group_modal {
            layers.push(self.render_group_modal(&this, cx));
        }
        if self.batch_open {
            layers.push(self.render_batch_modal(&this, cx));
        }
        if let Some(target) = &self.delete_target {
            layers.push(self.render_delete_confirm(&this, target.clone(), cx));
        }
        if layers.is_empty() {
            return div().into_any_element();
        }
        let mut root = div().id("server-modal-layer").absolute().top_0().left_0().size_full();
        for layer in layers {
            root = root.child(layer);
        }
        root.into_any_element()
    }

    // ============ 视觉辅助 ============

    fn env_marker(env: &str) -> gpui_kit::AnyElement {
        mx::env_marker(env)
            .map(|d| d.into_any_element())
            .unwrap_or_else(|| div().into_any_element())
    }

    fn env_summary(rows: &[ServerRow], scope: &str) -> gpui_kit::AnyElement {
        let counts = env_counts(rows);
        let items = [
            (counts[0], mx::color::PROD_MARK, "prod"),
            (counts[1], mx::color::STG_MARK, "staging"),
            (counts[2], mx::color::LAB_MARK, "lab"),
        ];
        h_flex()
            .gap(px(10.))
            .items_center()
            .children(items.into_iter().filter(|(n, _, _)| *n > 0).map(|(n, role, label)| {
                h_flex()
                    .id(ElementId::Name(format!("env-summary-{}-{}", scope, label).into()))
                    .gap(px(5.))
                    .items_center()
                    .child(div().w(px(6.)).h(px(6.)).rounded(px(1.)).bg(mx::c(role)))
                    .child(
                        Label::new(format!("{} {}", n, label))
                            .text_size(px(mx::size::UI_SECONDARY))
                            .text_color(mx::c(mx::color::TEXT_SECONDARY)),
                    )
                    .into_any_element()
            }))
            .into_any_element()
    }

    fn status_label(state: Option<&str>) -> (&'static str, u32) {
        match state {
            Some("online") => ("已连接", mx::color::OK),
            Some("connecting") => ("连接中", mx::color::WARN),
            Some("disconnected") => ("已断开", mx::color::ERROR),
            Some("heartbeat_failed") => ("已断开", mx::color::ERROR),
            _ => ("未连接", mx::color::TEXT_TERTIARY),
        }
    }

    // ============ 左侧（会话/服务器树） ============

    fn render_tree_row_server(&self, row: &ServerRow, location: &str, this: &Entity<Self>, depth: usize) -> gpui_kit::AnyElement {
        let name_label = row.name.clone();
        let name_click = row.name.clone();
        let selected = self.selected_server.as_deref() == Some(row.id.as_str());
        let (st_label, st_role) = Self::status_label(self.connection_status.get(&row.id).map(String::as_str));
        let has_conn = self.connection_status.get(&row.id).is_some();
        let h_click = this.clone();
        let id_click = row.id.clone();
        let el_id = ElementId::Name(format!("tree-srv-{}-{}", location, row.id).into());
        let menu = server_context_menu(this.clone(), row.clone());
        h_flex()
            .id(el_id.clone())
            .w_full()
            .h(px(24.))
            .gap(px(6.))
            .items_center()
            .pl(px(8. + depth as f32 * 12.))
            .pr(px(6.))
            .rounded(px(mx::size::R_SM))
            .cursor_pointer()
            .when(selected, |s| s.bg(mx::c(mx::color::SELECTED)))
            .hover(|s| s.bg(mx::c(mx::color::HOVER)))
            .child(ui_icon("terminal", 14.).text_color(if selected { mx::c(mx::color::TEXT_SECONDARY) } else { muted_c() }))
            .child(
                Label::new(name_label)
                    .text_size(px(mx::size::UI_SECONDARY))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text_c())
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
            .when(has_conn, |s| {
                s.child(
                    div()
                        .w(px(6.))
                        .h(px(6.))
                        .flex_none()
                        .rounded_full()
                        .bg(mx::c(st_role)),
                )
            })
            .child(Self::env_marker(&row.environment))
            .on_click(move |event: &ClickEvent, _, app| {
                let dbl = matches!(event, ClickEvent::Mouse(e) if e.down.click_count >= 2);
                let _ = h_click.update(app, |v, cx| {
                    v.selected_server = Some(id_click.clone());
                    v.selected_group.clear();
                    if dbl {
                        v.connect_terminal(id_click.clone(), name_click.clone(), cx);
                    } else {
                        cx.notify();
                    }
                });
            })
            .context_menu(menu)
            .into_any_element()
    }

    fn render_tree(&self, this: &Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let tree_q = self.tree_query.trim();
        let total = self.rows.len();
        let favs: Vec<ServerRow> = favorite_servers(&self.rows)
            .into_iter()
            .filter(|r| server_matches_search(r, &self.groups_full, tree_q))
            .collect();
        let tree = build_group_tree(&self.groups_full);
        // 计算折叠祖先：任一祖先被折叠则该节点隐藏
        let parent_map: HashMap<&str, Option<&str>> = self
            .groups_full
            .iter()
            .map(|g| (g.id.as_str(), g.parent_id.as_deref()))
            .collect();
        let is_hidden = |gid: &str| -> bool {
            let mut cur = parent_map.get(gid).copied().flatten();
            let mut guard = 0;
            while let Some(pid) = cur {
                if self.collapsed_groups.contains(pid) {
                    return true;
                }
                cur = parent_map.get(pid).copied().flatten();
                guard += 1;
                if guard > 64 {
                    break;
                }
            }
            false
        };
        let mut group_rows: Vec<gpui_kit::AnyElement> = Vec::new();
        for (g, depth) in &tree {
            if is_hidden(&g.id) || !group_matches_search(g, &self.rows, &self.groups_full, tree_q) {
                continue;
            }
            let gid = g.id.clone();
            let gname = g.name.clone();
            let count = group_tree_count(&self.rows, &self.groups_full, &g.id, tree_q);
            let active = self.selected_group == g.id;
            let collapsed = self.collapsed_groups.contains(&g.id);
            let has_children = self.groups_full.iter().any(|x| x.parent_id.as_deref() == Some(g.id.as_str()));
            let h_toggle = this.clone();
            let gid_t = gid.clone();
            let h_click = this.clone();
            let gid_c = gid.clone();
            let menu = group_context_menu(this.clone(), g.clone());
            let mut row = h_flex()
                .id(ElementId::Name(format!("tree-group-{}", g.id).into()))
                .w_full()
                .gap(px(4.))
                .items_center()
                .h(px(24.))
                .pl(px(4. + *depth as f32 * 12.))
                .pr(px(6.))
                .rounded(px(mx::size::R_SM))
                .cursor_pointer()
                .when(active, |s| s.bg(mx::c(mx::color::SELECTED)))
                .hover(|s| s.bg(mx::c(mx::color::HOVER)));
            if has_children {
                row = row.child(
                    Button::new(ElementId::Name(format!("tree-group-toggle-{}", g.id).into()))
                        .custom(mx::ghost_variant(cx))
                        .xsmall()
                        .w(px(18.))
                        .h(px(18.))
                        .p_0()
                        .child(ui_icon(if collapsed { "chevron-right" } else { "chevron-down" }, 12.).text_color(muted_c()))
                        .on_click(move |_, _, app| {
                            let gid = gid_t.clone();
                            let _ = h_toggle.update(app, |v, cx| {
                                if !v.collapsed_groups.remove(&gid) {
                                    v.collapsed_groups.insert(gid);
                                }
                                cx.notify();
                            });
                        }),
                );
            } else {
                row = row.child(div().w(px(18.)));
            }
            let row = row
                .child(ui_icon("folder", 14.).text_color(mx::c(mx::color::FOLDER)))
                .child(
                    Label::new(gname)
                        .text_size(px(mx::size::UI_SECONDARY))
                        .text_color(if active { text_c() } else { mx::c(mx::color::TEXT_SECONDARY) })
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis(),
                )
                .child(
                    Label::new(format!("{}", count))
                        .text_size(px(mx::size::TAG))
                        .font_family(mx::MONO_FONT)
                        .text_color(muted_c()),
                )
                .on_click(move |_, _, app| {
                    let gid = gid_c.clone();
                    let _ = h_click.update(app, |v, cx| {
                        v.selected_group = gid;
                        v.selected_server = None;
                        cx.notify();
                    });
                })
                .context_menu(menu);
            group_rows.push(row.into_any_element());
            if !collapsed {
                let direct: Vec<&ServerRow> = self
                    .rows
                    .iter()
                    .filter(|r| r.group_id == g.id && server_matches_search(r, &self.groups_full, tree_q))
                    .collect();
                for r in direct {
                    group_rows.push(self.render_tree_row_server(r, "grp", this, *depth + 1));
                }
            }
        }
        // 未分组
        let known: HashSet<&str> = self.groups_full.iter().map(|g| g.id.as_str()).collect();
        let ungrouped: Vec<&ServerRow> = self
            .rows
            .iter()
            .filter(|r| {
                (r.group_id.is_empty() || !known.contains(r.group_id.as_str()))
                    && server_matches_search(r, &self.groups_full, tree_q)
            })
            .collect();
        let ungrouped_view: Vec<gpui_kit::AnyElement> = ungrouped
            .iter()
            .map(|r| self.render_tree_row_server(r, "ungrouped", this, 0))
            .collect();

        let details = self.selected_server.as_ref().and_then(|id| {
            self.rows.iter().find(|r| r.id == *id).map(|r| {
                let rid = r.id.clone();
                let rname = r.name.clone();
                let h_term = this.clone();
                let h_sftp = this.clone();
                let h_edit = this.clone();
                v_flex()
                    .id("tree-server-details")
                    .w_full()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .px(px(12.))
                    .py(px(10.))
                    .bg(mx::c(mx::color::RAISED))
                    .border_t_1()
                    .border_color(mx::c(mx::color::SEPARATOR))
                    .child(
                        h_flex().gap(px(6.)).items_center()
                            .child(Label::new(r.name.clone()).text_size(px(12.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()).flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis())
                            .child(Self::env_marker(&r.environment)),
                    )
                    .child(Label::new(format!("{}@{}:{}", r.username, r.host, r.port)).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_TERTIARY)).id("tree-server-address"))
                    .when(!r.description.trim().is_empty(), |d| d.child(Label::new(r.description.clone()).text_size(px(10.)).text_color(muted_c()).max_h(px(30.)).overflow_hidden()))
                    .child(
                        h_flex().gap(px(6.)).items_center().mt(px(2.))
                            .child(primary_btn(ElementId::Name(format!("tree-detail-connect-{}", rid).into()),cx).xsmall().label("连接")
                                .on_click(move |_, _, app| { let (id, name) = (rid.clone(), rname.clone()); let _ = h_term.update(app, |v, cx| v.connect_terminal(id, name, cx)); }))
                            .child(secondary_btn(ElementId::Name(format!("tree-detail-files-{}", r.id).into()),cx).xsmall().label("文件")
                                .on_click({
                                    let h = h_sftp.clone(); let id = r.id.clone(); let name = r.name.clone();
                                    move |_, _, app| { let (id, name) = (id.clone(), name.clone()); let _ = h.update(app, |v, cx| v.open_sftp(id, name, cx)); }
                                }))
                            .child(Button::new(ElementId::Name(format!("tree-detail-edit-{}", r.id).into())).custom(mx::ghost_variant(cx)).xsmall().label("编辑")
                                .on_click({
                                    let h = h_edit.clone(); let id = r.id.clone();
                                    move |_, _, app| { let id = id.clone(); let _ = h.update(app, |v, cx| v.open_edit(id, cx)); }
                                })),
                    )
            })
        });

        let h_manage = this.clone();
        let h_add = this.clone();
        let h_all = this.clone();
        let h_fav_clear = this.clone();
        v_flex()
            .id("server-tree")
            .w(px(236.))
            .h_full()
            .flex_shrink_0()
            .bg(mx::c(mx::color::SURFACE))
            .border_r_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(
                h_flex()
                    .w_full()
                    .h(px(mx::size::TAB_BAR))
                    .px(px(12.))
                    .gap(px(6.))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(mx::c(mx::color::SEPARATOR))
                    .child(
                        h_flex().gap(px(6.)).items_baseline()
                            .child(Label::new("服务器").text_size(px(mx::size::UI_TEXT)).font_weight(FontWeight::SEMIBOLD).text_color(text_c()))
                            .child(Label::new(format!("{}", total)).text_size(px(mx::size::UI_SECONDARY)).font_family(mx::MONO_FONT).text_color(muted_c())),
                    )
                    .child(
                        h_flex().gap(px(2.)).items_center()
                            .child(Button::new("manage-groups-btn").custom(mx::ghost_variant(cx)).xsmall().w(px(24.)).h(px(24.)).p_0().rounded(px(mx::size::R_SM)).icon(ui_icon("folder-plus", 16.).text_color(mx::c(mx::color::TEXT_SECONDARY))).tooltip("管理 / 新建分组")
                                .on_click(move |_, _, app| { let _ = h_manage.update(app, |v, cx| v.open_group_modal(cx)); }))
                            .child(Button::new("server-add-tree").custom(mx::ghost_variant(cx)).xsmall().w(px(24.)).h(px(24.)).p_0().rounded(px(mx::size::R_SM)).icon(ui_icon("plus", 16.).text_color(mx::c(mx::color::TEXT_SECONDARY))).tooltip("新建服务器")
                                .on_click(move |_, _, app| { let _ = h_add.update(app, |v, cx| v.open_add(cx)); })),
                    ),
            )
            .child(
                div().w_full().px(px(12.)).pt(px(10.)).pb(px(8.)).child(
                    mx::styled_input(Input::new(&self.tree_query_input)).id("tree-filter-input").w_full().h(px(28.))
                        .prefix(ui_icon("search", 14.).text_color(muted_c())),
                ),
            )
            .child(
                div()
                    .id("server-tree-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scrollbar()
                    .px(px(4.))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        h_flex()
                            .id("tree-all")
                            .w_full()
                            .h(px(24.))
                            .gap(px(6.))
                            .items_center()
                            .px(px(8.))
                            .rounded(px(mx::size::R_SM))
                            .cursor_pointer()
                            .when(self.selected_group.is_empty() && self.selected_server.is_none(), |s| s.bg(mx::c(mx::color::SELECTED)))
                            .hover(|s| s.bg(mx::c(mx::color::HOVER)))
                            .child(ui_icon("server", 14.).text_color(muted_c()))
                            .child(Label::new("全部服务器").text_size(px(12.)).text_color(text_c()).flex_1())
                            .child(Label::new(format!("{}", total)).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c()))
                            .on_click(move |_, _, app| {
                                let _ = h_all.update(app, |v, cx| {
                                    v.selected_group.clear();
                                    v.selected_server = None;
                                    cx.notify();
                                });
                            }),
                    )
                    .when(!favs.is_empty(), |c| {
                        c.child(
                            v_flex().w_full().mt(px(6.)).gap(px(1.))
                                .child(
                                    h_flex().px(px(8.)).py(px(4.)).items_center().justify_between()
                                        .child(Label::new("收藏").text_size(px(mx::size::TAG)).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()))
                                        .child(Label::new(format!("{}", favs.len())).text_size(px(mx::size::TAG)).font_family(mx::MONO_FONT).text_color(muted_c())),
                                )
                                .children(favs.iter().map(|r| self.render_tree_row_server(r, "fav", this, 0))),
                        )
                    })
                    .when(!self.groups_full.is_empty() || !self.rows.is_empty(), |c| {
                        c.child(
                            h_flex().w_full().mt(px(8.)).px(px(8.)).py(px(4.)).items_center().justify_between()
                                .child(Label::new("已保存").text_size(px(mx::size::TAG)).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()))
                                .when(self.selected_group.is_empty(), |h| h)
                                .when(!self.selected_group.is_empty(), |h| {
                                    h.child(Button::new("tree-clear-group-filter").custom(mx::ghost_variant(cx)).xsmall().px(px(4.)).label("全部").on_click(move |_, _, app| {
                                        let _ = h_fav_clear.update(app, |v, cx| { v.selected_group.clear(); cx.notify(); });
                                    }))
                                }),
                        )
                    })
                    .children(group_rows)
                    .when(!ungrouped_view.is_empty(), |c| {
                        c.child(
                            v_flex().w_full().mt(px(4.)).gap(px(1.))
                                .child(Label::new("未分组").text_size(px(mx::size::TAG)).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).px(px(8.)).py(px(4.)))
                                .children(ungrouped_view),
                        )
                    })
                    .when(tree.is_empty() && self.rows.is_empty() && self.groups_full.is_empty(), |c| {
                        c.child(
                            v_flex().items_center().justify_center().py(px(24.)).gap(px(4.))
                                .child(Label::new("还没有服务器").text_size(px(12.)).text_color(muted_c()))
                                .child(Label::new("点击右上角 + 新建").text_size(px(10.)).text_color(muted_c())),
                        )
                    }),
            )
            .when_some(details, |col, d| col.child(d))
            .into_any_element()
    }

    // ============ 右侧（主机页） ============

    fn render_card(
        &self,
        s: &ServerRow,
        prefix: &str,
        idx: usize,
        idx_global: usize,
        this: &Entity<Self>,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let state = self.connection_status.get(&s.id).map(String::as_str);
        let (st_label, st_role) = Self::status_label(state);
        let selected = self.selected_server.as_deref() == Some(s.id.as_str());
        let edge = mx::card_edge(&s.environment);
        let light = mx::is_light_mode();

        let h_term = this.clone();
        let h_sftp = this.clone();
        let h_edit = this.clone();
        let h_del = this.clone();
        let (tid, tname) = (s.id.clone(), s.name.clone());
        let (sid, sname) = (s.id.clone(), s.name.clone());
        let eid = s.id.clone();
        let (did, dname) = (s.id.clone(), s.name.clone());
        let h_click = this.clone();
        let cid = s.id.clone();
        let cname = s.name.clone();
        let menu = server_context_menu(this.clone(), s.clone());
        let action_btn = |id: ElementId, icon_name: &str, tip: &'static str| {
            Button::new(id)
                .custom(mx::ghost_variant(cx))
                .xsmall()
                .w(px(20.))
                .h(px(20.))
                .p_0()
                .rounded(px(mx::size::R_SM))
                .icon(ui_icon(icon_name, 12.).text_color(mx::c(mx::color::TEXT_TERTIARY)))
                .tooltip(tip)
        };

        let actions = h_flex()
            .gap(px(0.))
            .items_center()
            .child(
                action_btn(ElementId::Name(format!("srv-term-{}", prefix).into()), "terminal", "打开终端")
                    .on_click(move |_, _, app| { let (id, name) = (tid.clone(), tname.clone()); let _ = h_term.update(app, |v, cx| v.connect_terminal(id, name, cx)); }),
            )
            .child(
                action_btn(ElementId::Name(format!("srv-sftp-{}", prefix).into()), "folder", "打开文件 (SFTP)")
                    .on_click(move |_, _, app| { let (id, name) = (sid.clone(), sname.clone()); let _ = h_sftp.update(app, |v, cx| v.open_sftp(id, name, cx)); }),
            )
            .child(
                action_btn(ElementId::Name(format!("srv-edit-{}", prefix).into()), "edit", "编辑配置")
                    .on_click(move |_, _, app| { let id = eid.clone(); let _ = h_edit.update(app, |v, cx| v.open_edit(id, cx)); }),
            )
            .child(
                action_btn(ElementId::Name(format!("srv-del-{}", prefix).into()), "trash", "删除…")
                    .on_click(move |_, _, app| { let (id, name) = (did.clone(), dname.clone()); let _ = h_del.update(app, |v, cx| v.request_delete_server(id, name, cx)); }),
            );

        let border_col = if selected {
            mx::c(mx::color::ACCENT)
        } else if light {
            let mut h = mx::c(mx::color::BORDER);
            h.a = 0.0;
            h
        } else {
            mx::c(mx::color::BORDER)
        };
        let base_bg = if selected {
            mx::c(mx::color::SELECTED)
        } else if light {
            mx::c(mx::color::RAISED)
        } else {
            mx::c(mx::color::SURFACE)
        };
        let mut card = h_flex()
            .id(ElementId::Name(format!("server-card-{}", prefix).into()))
            .w(px(344.))
            .h(px(68.))
            .items_center()
            .rounded(px(mx::size::R_LG))
            .border_1()
            .border_color(border_col)
            .bg(base_bg)
            .when(selected, |c| c.bg(mx::c(mx::color::SELECTED)))
            .when(!selected && light, |c| c.shadow(mx::card_shadow()))
            .when(!selected && !light, |c| c.hover(|h| h.bg(mx::c(mx::color::RAISED))))
            .when(!selected && light, |c| c.hover(|h| h.bg(mx::c(mx::color::RAISED)).shadow(mx::card_hover_shadow())))
            .overflow_hidden()
            .cursor_pointer()
            .on_click(move |event: &ClickEvent, _, app| {
                let dbl = matches!(event, ClickEvent::Mouse(e) if e.down.click_count >= 2);
                let _ = h_click.update(app, |v, cx| {
                    v.selected_server = Some(cid.clone());
                    v.selected_group.clear();
                    if dbl {
                        v.connect_terminal(cid.clone(), cname.clone(), cx);
                    } else {
                        cx.notify();
                    }
                });
            })
            .child(div().w(px(mx::size::BAND)).h_full().flex_shrink_0().when_some(edge, |d, role| d.bg(mx::c(role))))
            .context_menu(menu);
        card = card.child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .px(px(9.))
                .py(px(8.))
                .child(
                    h_flex().gap(px(8.)).items_center()
                        .child(
                            Label::new(s.name.clone())
                                .text_size(px(mx::size::UI_TEXT))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_c())
                                .flex_1()
                                .overflow_hidden().whitespace_nowrap().text_ellipsis(),
                        )
                        .when(s.requires_approval, |r| {
                            r.child(Icon::default().data(LOCK_SVG).size(px(12.)).text_color(mx::c(mx::color::WARN)))
                        })
                        .child(Self::env_marker(&s.environment)),
                )
                .child(
                    h_flex().gap(px(4.)).items_center().min_w(px(0.))
                        .child(
                            Label::new(format!("{}@{}:{}", s.username, s.host, s.port))
                                .text_size(px(mx::size::UI_SECONDARY))
                                .font_family(mx::MONO_FONT)
                                .text_color(mx::c(mx::color::TEXT_TERTIARY))
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden().whitespace_nowrap().text_ellipsis()
                                .id(ElementId::Name(format!("server-card-addr-{}", prefix).into())),
                        )
                        .child(
                            h_flex().flex_shrink_0().gap(px(3.)).items_center()
                                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(mx::c(st_role)))
                                .child(
                                    Label::new(st_label)
                                        .text_size(px(10.))
                                        .text_color(mx::c(st_role)),
                                ),
                        )
                        .child(actions),
                ),
        );
        let _ = idx_global;
        card.into_any_element()
    }

    fn render_list_row(
        &self,
        s: &ServerRow,
        prefix: &str,
        this: &Entity<Self>,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let state = self.connection_status.get(&s.id).map(String::as_str);
        let (st_label, st_role) = Self::status_label(state);
        let selected = self.selected_server.as_deref() == Some(s.id.as_str());
        let gpath = group_path(&self.groups_full, &s.group_id);
        let edge = mx::card_edge(&s.environment);
        let h_term = this.clone();
        let h_sftp = this.clone();
        let h_edit = this.clone();
        let h_del = this.clone();
        let h_click = this.clone();
        let (tid, tname) = (s.id.clone(), s.name.clone());
        let (sid, sname) = (s.id.clone(), s.name.clone());
        let eid = s.id.clone();
        let (did, dname) = (s.id.clone(), s.name.clone());
        let cid = s.id.clone();
        let cname = s.name.clone();
        let menu = server_context_menu(this.clone(), s.clone());
        let action_btn = |id: ElementId, icon_name: &str, tip: &'static str| {
            Button::new(id)
                .custom(mx::ghost_variant(cx))
                .xsmall()
                .w(px(24.))
                .h(px(24.))
                .p_0()
                .rounded(px(mx::size::R_SM))
                .icon(ui_icon(icon_name, 14.).text_color(mx::c(mx::color::TEXT_TERTIARY)))
                .tooltip(tip)
        };
        h_flex()
            .id(ElementId::Name(format!("server-row-{}", prefix).into()))
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .gap(px(10.))
            .items_center()
            .border_t_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .when(selected, |r| r.bg(mx::c(mx::color::SELECTED)))
            .when(!selected, |r| r.hover(|s| s.bg(mx::c(mx::color::HOVER))))
            .cursor_pointer()
            .on_click(move |event: &ClickEvent, _, app| {
                let dbl = matches!(event, ClickEvent::Mouse(e) if e.down.click_count >= 2);
                let _ = h_click.update(app, |v, cx| {
                    v.selected_server = Some(cid.clone());
                    v.selected_group.clear();
                    if dbl {
                        v.connect_terminal(cid.clone(), cname.clone(), cx);
                    } else {
                        cx.notify();
                    }
                });
            })
            .context_menu(menu)
            .child(div().w(px(mx::size::BAND)).h(px(20.)).flex_none().rounded(px(1.)).when_some(edge, |d, role| d.bg(mx::c(role))))
            .child(
                h_flex().w(px(210.)).gap(px(6.)).items_center().min_w(px(0.))
                    .child(ui_icon("terminal", 14.).text_color(muted_c()))
                    .when(s.requires_approval, |r| r.child(Icon::default().data(LOCK_SVG).size(px(11.)).text_color(mx::c(mx::color::WARN))))
                    .child(Label::new(s.name.clone()).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(text_c()).overflow_hidden().whitespace_nowrap().text_ellipsis()),
            )
            .child(div().w(px(64.)).child(Self::env_marker(&s.environment)))
            .child(Label::new(format!("{}:{}", s.host, s.port)).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_SECONDARY)).w(px(170.)).overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(Label::new(s.username.clone()).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c()).w(px(90.)).overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(Label::new(gpath).text_size(px(11.)).text_color(muted_c()).flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(
                h_flex().w(px(76.)).gap(px(4.)).items_center()
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(mx::c(st_role)))
                    .child(Label::new(st_label).text_size(px(10.)).text_color(mx::c(st_role))),
            )
            .child(
                h_flex().gap(px(1.)).items_center()
                    .child(action_btn(ElementId::Name(format!("srv-term-{}", prefix).into()), "terminal", "打开终端")
                        .on_click(move |_, _, app| { let (id, name) = (tid.clone(), tname.clone()); let _ = h_term.update(app, |v, cx| v.connect_terminal(id, name, cx)); }))
                    .child(action_btn(ElementId::Name(format!("srv-sftp-{}", prefix).into()), "folder", "打开文件 (SFTP)")
                        .on_click(move |_, _, app| { let (id, name) = (sid.clone(), sname.clone()); let _ = h_sftp.update(app, |v, cx| v.open_sftp(id, name, cx)); }))
                    .child(action_btn(ElementId::Name(format!("srv-edit-{}", prefix).into()), "edit", "编辑配置")
                        .on_click(move |_, _, app| { let id = eid.clone(); let _ = h_edit.update(app, |v, cx| v.open_edit(id, cx)); }))
                    .child(action_btn(ElementId::Name(format!("srv-del-{}", prefix).into()), "trash", "删除…")
                        .on_click(move |_, _, app| { let (id, name) = (did.clone(), dname.clone()); let _ = h_del.update(app, |v, cx| v.request_delete_server(id, name, cx)); })),
            )
            .into_any_element()
    }

    fn render_section(
        &self,
        sec: &HostSection,
        this: &Entity<Self>,
        idx_counter: &mut usize,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let mut cards: Vec<gpui_kit::AnyElement> = Vec::new();
        let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
        for (i, s) in sec.servers.iter().enumerate() {
            let prefix = format!("{}-{}", sec.key, i);
            let idx = *idx_counter;
            *idx_counter += 1;
            if self.view_mode == ServerViewMode::List {
                rows.push(self.render_list_row(s, &prefix, this, cx));
            } else {
                cards.push(self.render_card(s, &prefix, i, idx, this, cx));
            }
        }
        let body = if self.view_mode == ServerViewMode::List {
            v_flex()
                .w_full().gap(px(0.))
                .border_1()
                .border_color({
                    let mut b = mx::c(mx::color::BORDER);
                    if mx::is_light_mode() { b.a = 0.0; }
                    b
                })
                .rounded(px(mx::size::R_LG))
                .bg(mx::c(if mx::is_light_mode() { mx::color::RAISED } else { mx::color::SURFACE }))
                .when(mx::is_light_mode(), |d| d.shadow(mx::card_shadow()))
                .overflow_hidden()
                .child(
                    h_flex().w_full().h(px(28.)).px(px(10.)).gap(px(10.)).items_center().bg(mx::c(mx::color::APP)).border_b_1().border_color(mx::c(mx::color::SEPARATOR))
                        .child(div().w(px(3.)))
                        .child(Label::new("名称").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).w(px(210.)))
                        .child(Label::new("环境").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).w(px(64.)))
                        .child(Label::new("主机").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).w(px(170.)))
                        .child(Label::new("用户").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).w(px(90.)))
                        .child(Label::new("分组").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).flex_1())
                        .child(Label::new("状态").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).w(px(76.)))
                        .child(Label::new("操作").text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).w(px(100.))),
                )
                .children(rows)
                .into_any_element()
        } else {
            h_flex().w_full().flex_wrap().gap(px(16.)).items_start().children(cards).into_any_element()
        };
        v_flex()
            .id(ElementId::Name(format!("server-section-{}", sec.key).into()))
            .w_full()
            .gap(px(10.))
            .child(
                h_flex().w_full().gap(px(8.)).items_center()
                    .child(Label::new(sec.title.clone()).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(text_c()))
                    .child(Label::new(format!("{}", sec.servers.len())).text_size(px(12.)).font_family(mx::MONO_FONT).text_color(muted_c()))
                    .child(div().flex_1())
                    .child(Self::env_summary(&sec.servers, &sec.key)),
            )
            .child(body)
            .into_any_element()
    }

    fn render_hosts(&self, this: &Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let sections = host_sections(&self.rows, &self.groups_full, &self.host_query, &self.selected_group);
        let visible_count: usize = sections.iter().map(|s| s.servers.len()).sum();
        let h_add = this.clone();
        let h_refresh = this.clone();
        let h_batch = this.clone();
        let h_view_card = this.clone();
        let h_view_list = this.clone();
        let h_clear_group = this.clone();
        let h_clear_query = this.clone();

        let seg_btn = |id: &'static str, icon_name: &'static str, on: bool, h: Entity<Self>, to_list: bool| {
            div()
                .id(id)
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(mx::size::R_MD))
                .cursor_pointer()
                .when(on, |d| d.bg(mx::c(mx::color::RAISED)))
                .when(!on, |d| d.hover(|s| s.bg(mx::c(mx::color::HOVER))))
                .child(ui_icon(icon_name, 16.).text_color(if on { mx::c(mx::color::ACCENT) } else { mx::c(mx::color::TEXT_SECONDARY) }))
                .on_click(move |_, _, app| {
                    let mode = if to_list { ServerViewMode::List } else { ServerViewMode::Card };
                    let _ = h.update(app, |v, cx| v.set_view_mode(mode, cx));
                })
        };
        let view_toggle = div()
            .id("server-view-toggle")
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(mx::size::R_LG))
            .bg(mx::c(mx::color::APP))
            .child(seg_btn("server-view-card", "grid", self.view_mode == ServerViewMode::Card, h_view_card, false))
            .child(seg_btn("server-view-list", "list", self.view_mode == ServerViewMode::List, h_view_list, true));

        let selected_group_title = if self.selected_group.is_empty() {
            None
        } else if self.selected_group == super::server_state::UNGROUPED_KEY {
            Some("未分组".to_string())
        } else {
            self.groups_full.iter().find(|g| g.id == self.selected_group).map(|g| group_path(&self.groups_full, &g.id))
        };

        let mut content_children: Vec<gpui_kit::AnyElement> = Vec::new();
        let mut idx_counter = 0usize;
        if sections.is_empty() {
            let truly_empty = self.rows.is_empty() && self.host_query.trim().is_empty() && self.selected_group.is_empty();
            let msg = if truly_empty { "还没有服务器" } else { "没有匹配的服务器" };
            let hint = if truly_empty { "点击「新建服务器」添加第一条 SSH 连接" } else { "调整搜索条件，或清除分组筛选" };
            content_children.push(
                div().id("server-empty").w_full().flex().items_center().justify_center().py(px(64.))
                    .child(
                        v_flex().items_center().gap(px(8.)).p(px(24.))
                            .child(ui_icon("server", 32.).text_color(muted_c()))
                            .child(Label::new(msg).text_size(px(14.)).text_color(text_c()))
                            .child(Label::new(hint).text_size(px(12.)).text_color(muted_c()))
                            .when(truly_empty, |c| c.child(primary_btn("server-empty-add",cx).label("+ 新建服务器")
                                .on_click({
                                    let h = h_add.clone();
                                    move |_, _, app| { let _ = h.update(app, |v, cx| v.open_add(cx)); }
                                }))),
                    )
                    .into_any_element(),
            );
        } else {
            for sec in &sections {
                content_children.push(self.render_section(sec, this, &mut idx_counter, cx));
            }
        }

        v_flex()
            .id("server-hosts")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .bg(page_bg())
            .child(
                h_flex()
                    .id("server-hosts-header")
                    .w_full()
                    .min_h(px(56.))
                    .flex_shrink_0()
                    .px(px(24.))
                    .py(px(10.))
                    .gap(px(12.))
                    .items_center()
                    .flex_wrap()
                    .child(
                        h_flex().gap(px(8.)).items_baseline()
                            .child(Label::new("主机").text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(text_c()).id("server-title"))
                            .child(Label::new(format!("{}", self.rows.len())).text_size(px(mx::size::UI_TEXT)).font_family(mx::MONO_FONT).text_color(muted_c()).id("server-count")),
                    )
                    .child(
                        div().min_w(px(232.)).max_w(px(420.)).flex_1().child(
                            mx::styled_input(Input::new(&self.host_query_input)).id("server-search-input").w_full().h(px(32.))
                                .prefix(ui_icon("search", 16.).text_color(muted_c())),
                        ),
                    )
                    .child(div().flex_1())
                    .child(view_toggle)
                    .child(
                        Button::new("server-refresh").custom(mx::ghost_variant(cx)).xsmall().w(px(28.)).h(px(28.)).p_0().rounded(px(mx::size::R_MD)).icon(ui_icon("refresh", 16.).text_color(mx::c(mx::color::TEXT_SECONDARY))).tooltip("刷新列表")
                            .on_click(move |_, _, app| { let _ = h_refresh.update(app, |v, cx| v.reload(cx)); }),
                    )
                    .child(
                        Button::new("server-batch-run").custom(mx::ghost_variant(cx)).small().h(px(28.)).px(px(8.)).rounded(px(mx::size::R_MD))
                            .label("批量执行").icon(ui_icon("layers", 16.).text_color(mx::c(mx::color::TEXT_SECONDARY)))
                            .text_color(mx::c(mx::color::TEXT_SECONDARY)).tooltip("在选中的多台主机上运行命令")
                            .on_click(move |_, _, app| { let _ = h_batch.update(app, |v, cx| v.open_batch_modal(None, cx)); }),
                    )
                    .child(
                        primary_btn("server-add",cx).small().h(px(28.)).px(px(12.)).label("+ 新建服务器")
                            .on_click(move |_, _, app| { let _ = h_add.update(app, |v, cx| v.open_add(cx)); }),
                    ),
            )
            .when(!self.status.is_empty() || selected_group_title.is_some() || !self.host_query.trim().is_empty(), |p| {
                p.child(
                    h_flex().w_full().px(px(24.)).pb(px(8.)).gap(px(8.)).items_center().flex_wrap()
                        .when_some(selected_group_title, |r, title| {
                            r.child(Label::new(format!("分组：{}", title)).text_size(px(11.)).text_color(primary_c()).id("server-group-filter-label"))
                        })
                        .when(!self.host_query.trim().is_empty(), |r| {
                            let h = h_clear_query.clone();
                            r.child(Button::new("server-clear-search").custom(mx::ghost_variant(cx)).xsmall().label("清除搜索").on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| { v.set_input(&v.host_query_input.clone(), "", cx); v.host_query.clear(); cx.notify(); });
                            }))
                        })
                        .when(!self.selected_group.is_empty(), |r| {
                            let h = h_clear_group.clone();
                            r.child(Button::new("server-clear-group").custom(mx::ghost_variant(cx)).xsmall().label("显示全部").on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| { v.selected_group.clear(); cx.notify(); });
                            }))
                        })
                        .when(visible_count > 0 && (!sections.is_empty()), |r| {
                            r.child(Label::new(format!("显示 {} 台", visible_count)).text_size(px(11.)).text_color(muted_c()))
                        })
                        .child(Label::new(self.status.clone()).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c()).id("server-status")),
                )
            })
            .child(
                div()
                    .id("server-hosts-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scrollbar()
                    .px(px(24.))
                    .pb(px(24.))
                    .child(v_flex().w_full().gap(px(18.)).children(content_children)),
            )
            .into_any_element()
    }

    fn render_form_modal(&self, this: &Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let is_edit = !self.form_state.id.is_empty();
        let title = if is_edit { "编辑服务器" } else { "新建服务器" };
        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_save = this.clone();
        let h_save_connect = this.clone();
        let h_test = this.clone();
        let h_auth = this.clone();
        let h_env = this.clone();
        let h_approval = this.clone();
        let h_fav = this.clone();
        let h_tab = this.clone();
        let env = normalize_env(&self.form_state.environment).to_string();

        let header = modal_header(
            modal_title(title).id("server-form-title"),
            modal_close_btn("server-form-x",cx).on_click(move |_, _, app| {
                let _ = h_close.update(app, |v, cx| {
                    v.form_open = false;
                    v.form_test_status.clear();
                    cx.notify();
                });
            }),
        );

        let row_host = h_flex().w_full().gap(px(12.)).items_start()
            .child(
                v_flex().flex_1().min_w(px(240.)).gap(px(5.))
                    .child(Label::new("主机地址 *").text_size(px(11.)).text_color(muted_c()))
                    .child(mx::styled_input(Input::new(&self.form_host)).id("server-form-host").w_full()),
            )
            .child(
                v_flex().w(px(150.)).gap(px(5.))
                    .child(Label::new("用户名").text_size(px(11.)).text_color(muted_c()))
                    .child(mx::styled_input(Input::new(&self.form_user)).id("server-form-user").w_full()),
            )
            .child(
                v_flex().w(px(84.)).gap(px(5.))
                    .child(Label::new("端口").text_size(px(11.)).text_color(muted_c()))
                    .child(mx::styled_input(Input::new(&self.form_port)).id("server-form-port").w_full()),
            );

        let segment_toggle = |id: &'static str, label: &'static str, checked: bool, width: f32, tint: Option<u32>| -> gpui_kit::Stateful<gpui_kit::Div> {
            let selected_text = match tint {
                Some(role) if role == mx::color::PROD => mx::c(mx::color::PROD_TEXT),
                Some(role) => mx::c(role),
                None => primary_c(),
            };
            div()
                .id(id)
                .h(px(24.))
                .w(px(width))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(mx::size::R_SM))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .when(checked, |d| {
                    d.bg(mx::c(mx::color::RAISED))
                        .border_1()
                        .border_color(mx::c(mx::color::BORDER))
                        .text_color(selected_text)
                })
                .when(!checked, |d| {
                    d.text_color(mx::c(mx::color::TEXT_SECONDARY))
                        .hover(|s| s.bg(mx::c(mx::color::HOVER)).text_color(mx::c(mx::color::TEXT)))
                })
                .child(label)
        };
        let is_password = self.form_state.auth_type != "key";
        let auth_body = if is_password {
            v_flex().gap(px(5.))
                .child(Label::new(if is_edit && self.form_state.auth_type == "password" && self.form_state.password.is_empty() {
                    "密码（留空则保留原密码）"
                } else {
                    "密码 *"
                }).text_size(px(11.)).text_color(muted_c()))
                .child(
                    mx::styled_input(Input::new(&self.form_password))
                        .id("server-form-password")
                        .w_full()
                        .content_type(InputContentType::Password)
                        .mask_toggle(),
                )
                .child(Label::new("凭据由 core 加密存储，不写入日志、不回显明文").text_size(px(10.)).text_color(muted_c()))
        } else {
            v_flex().gap(px(5.))
                .child(Label::new("私钥路径 *").text_size(px(11.)).text_color(muted_c()))
                .child(mx::styled_input(Input::new(&self.form_key)).id("server-form-key").w_full())
                .child(Label::new("支持 ~/.ssh/id_ed25519、id_rsa 等 OpenSSH 私钥路径").text_size(px(10.)).text_color(muted_c()))
        };

        let auth_card = v_flex()
            .w_full().gap(px(10.)).p(px(12.))
            .rounded(px(8.)).border_1().border_color(border_c()).bg(mx::c(mx::color::APP))
            .child(
                h_flex().w_full().justify_between().items_center().gap(px(8.))
                    .child(Label::new("登录方式").text_size(px(12.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                    .child(
                        h_flex()
                            .id("server-form-auth")
                            .gap(px(2.))
                            .p(px(2.))
                            .rounded(px(mx::size::R_MD))
                            .bg(mx::c(mx::color::APP))
                            .border_1()
                            .border_color(mx::c(mx::color::SEPARATOR))
                            .child(segment_toggle("server-auth-password", "密码", is_password, 84., None)
                                .on_click({
                                    let h = h_auth.clone();
                                    move |_, _, app| { let _ = h.update(app, |v, cx| v.set_auth_type("password", cx)); }
                                }))
                            .child(segment_toggle("server-auth-key", "SSH 密钥", !is_password, 96., None)
                                .on_click({
                                    let h = h_auth.clone();
                                    move |_, _, app| { let _ = h.update(app, |v, cx| v.set_auth_type("key", cx)); }
                                })),
                    ),
            )
            .child(auth_body);

        let seg_env = |id: &'static str, label: &'static str, checked: bool, width: f32, val: &'static str| {
            let h = h_env.clone();
            let tint = mx::env_role(val);
            segment_toggle(id, label, checked, width, tint).on_click(move |_, _, app| {
                let _ = h.update(app, |view, cx| view.set_form_env(val, cx));
            })
        };
        let env_toggle = h_flex()
            .id("server-form-env")
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(mx::size::R_MD))
            .bg(mx::c(mx::color::APP))
            .border_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(seg_env("server-env-none", "无", env.is_empty(), 54., ""))
            .child(seg_env("server-env-prod", "PROD", env == "prod", 68., "prod"))
            .child(seg_env("server-env-stg", "STG", env == "stg", 60., "stg"))
            .child(seg_env("server-env-lab", "LAB", env == "lab", 60., "lab"));

        let row_name_env = h_flex().w_full().gap(px(12.)).items_end()
            .child(
                v_flex().flex_1().min_w(px(200.)).gap(px(5.))
                    .child(Label::new("会话名称").text_size(px(11.)).text_color(muted_c()))
                    .child(mx::styled_input(Input::new(&self.form_name)).id("server-form-name").w_full()),
            )
            .child(
                v_flex().gap(px(5.))
                    .child(Label::new("环境").text_size(px(11.)).text_color(muted_c()))
                    .child(env_toggle),
            );

        let group_field = h_flex().w_full().gap(px(12.)).items_end()
            .child(
                v_flex().w(px(320.)).gap(px(5.))
                    .child(Label::new("文件夹 / 分组").text_size(px(11.)).text_color(muted_c()))
                    .child(self.d_form_group.element("server-form-group-select", 312.)),
            );

        let tabs = TabBar::new("server-form-tabs")
            .underline()
            .w_full()
            .selected_index(self.form_tab)
            .child(Tab::new().label("高级设置").on_click({
                let h = h_tab.clone();
                move |_, _, app| { let _ = h.update(app, |v, cx| v.set_form_tab(0, cx)); }
            }))
            .child(Tab::new().label("备注").on_click(move |_, _, app| {
                let _ = h_tab.update(app, |v, cx| v.set_form_tab(1, cx));
            }));

        let tab_content: gpui_kit::AnyElement = if self.form_tab == 0 {
            v_flex().w_full().gap(px(12.))
                .child(
                    v_flex().w_full().gap(px(5.))
                        .child(Label::new("标签（逗号分隔）").text_size(px(11.)).text_color(muted_c()))
                        .child(mx::styled_input(Input::new(&self.form_tags)).id("server-form-tags").w_full()),
                )
                .child(
                    h_flex().w_full().gap(px(8.)).items_center()
                        .child(Checkbox::new("server-form-favorite").checked(self.form_state.favorite)
                            .on_click(move |_, _, app| {
                                let _ = h_fav.update(app, |v, cx| {
                                    v.form_state.favorite = !v.form_state.favorite;
                                    cx.notify();
                                });
                            }))
                        .child(Label::new("收藏此服务器（显示在「收藏」分组）").text_size(px(12.)).text_color(text_c())),
                )
                .child(
                    v_flex().w_full().gap(px(8.)).p(px(12.)).rounded(px(8.))
                        .border_1().border_color(mx::c(mx::color::WARN).opacity(0.45)).bg(mx::c(mx::color::APP))
                        .child(
                            h_flex().gap(px(8.)).items_center()
                                .child(Icon::default().data(SHIELD_SVG).size(px(15.)).text_color(text_c()))
                                .child(Label::new("安全管控").text_size(px(12.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c())),
                        )
                        .child(
                            h_flex().w_full().justify_between().items_center().gap(px(10.))
                                .child(
                                    v_flex().flex_1().gap(px(2.))
                                        .child(
                                            h_flex().gap(px(6.)).items_center()
                                                .child(Icon::default().data(LOCK_SVG).size(px(12.)).text_color(mx::c(mx::color::WARN)))
                                                .child(Label::new("执行审核").text_size(px(12.)).text_color(text_c())),
                                        )
                                        .child(Label::new("开启后，CLI 无法在此服务器执行命令；GUI 操作需人工确认").text_size(px(10.)).text_color(muted_c())),
                                )
                                .child(
                                    Switch::new("server-form-approval").checked(self.form_approval)
                                        .on_click(move |checked, _, app| {
                                            let checked = *checked;
                                            let _ = h_approval.update(app, |v, cx| {
                                                v.form_approval = checked;
                                                cx.notify();
                                            });
                                        }),
                                ),
                        ),
                )
                .into_any_element()
        } else {
            v_flex().w_full().gap(px(5.))
                .child(Label::new("描述 / 备注").text_size(px(11.)).text_color(muted_c()))
                .child(div().id("server-form-desc").child(Textarea::new(&self.form_desc).w_full().h(px(96.))))
                .into_any_element()
        };

        let body = div()
            .id("server-form-body")
            .flex().flex_col().gap(px(12.))
            .px(px(16.)).py(px(14.))
            .max_h(px(660.)).overflow_y_scrollbar()
            .child(row_host)
            .child(auth_card)
            .child(row_name_env)
            .child(
                Label::new("PROD 环境会在标签页、窗格标识条和状态栏以红色 PROD 标记提示").text_size(px(10.)).text_color(muted_c()),
            )
            .child(group_field)
            .child(tabs)
            .child(tab_content);

        let test_color = if self.form_test_status == "测试中…" || self.form_test_status == "保存中…" {
            primary_c()
        } else if self.form_test_ok {
            mx::c(mx::color::OK)
        } else {
            mx::c(mx::color::ERROR)
        };
        let result_label = if self.form_test_status.is_empty() {
            div().into_any_element()
        } else {
            Label::new(self.form_test_status.clone())
                .text_size(px(11.))
                .text_color(test_color)
                .id("server-form-test-result")
                .max_w(px(280.))
                .into_any_element()
        };

        let footer_left = h_flex().gap(px(8.)).items_center().flex_1().min_w(px(0.))
            .child(
                Button::new("server-form-test").custom(mx::ghost_variant(cx)).small().label("测试连接")
                    .on_click(move |_, _, app| { let _ = h_test.update(app, |v, cx| v.test_form_connection(cx)); }),
            )
            .child(result_label);
        let footer_buttons = h_flex().gap(px(8.)).items_center()
            .child(
                Button::new("server-form-cancel").custom(mx::ghost_variant(cx)).label("取消").text_color(mx::c(mx::color::TEXT_SECONDARY))
                    .on_click(move |_, _, app| {
                        let _ = h_cancel.update(app, |v, cx| {
                            v.form_open = false;
                            v.form_test_status.clear();
                            cx.notify();
                        });
                    }),
            )
            .child(
                secondary_btn("server-form-save",cx).label("保存")
                    .on_click(move |_, _, app| { let _ = h_save.update(app, |v, cx| v.save_server(cx)); }),
            )
            .child(
                primary_btn("server-form-save-connect",cx).label(if is_edit { "保存并连接" } else { "保存并连接" })
                    .on_click(move |_, _, app| { let _ = h_save_connect.update(app, |v, cx| v.save_server_and_connect(cx)); }),
            );
        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(16.)).py(px(14.))
            .border_t_1().border_color(border_c())
            .child(footer_left)
            .child(footer_buttons);

        let dialog = modal_card("server-form")
            .w(px(720.))
            .max_w(gpui_kit::relative(0.92))
            .flex().flex_col()
            .child(header)
            .child(body)
            .child(footer);

        modal_overlay("server-form-overlay", dialog).into_any_element()
    }

    // ============ 分组管理弹窗 ============

    fn render_group_modal(&self, this: &Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let tree = build_group_tree(&self.groups_full);
        let h_close = this.clone();
        let h_save = this.clone();
        let h_cancel = this.clone();
        let h_add_child = this.clone();
        let h_edit = this.clone();

        let mut group_rows: Vec<gpui_kit::AnyElement> = Vec::new();
        for (g, depth) in &tree {
            let ids = super::server_state::descendant_group_ids(&self.groups_full, &g.id);
            let count = self.rows.iter().filter(|r| ids.contains(&r.group_id)).count();
            let h_addc = h_add_child.clone();
            let h_ed = h_edit.clone();
            let h_del = this.clone();
            let gid_add = g.id.clone();
            let gid_edit = g.id.clone();
            let (gid_del, gname_del) = (g.id.clone(), g.name.clone());
            let row = h_flex()
                .id(ElementId::Name(format!("group-row-{}", g.id).into()))
                .w_full().gap(px(8.)).items_center().py(px(8.)).pr(px(8.))
                .pl(px(8. + *depth as f32 * 18.))
                .rounded(px(6.)).bg(mx::c(mx::color::RAISED))
                .child(ui_icon("folder", 13.).text_color(muted_c()))
                .child(Label::new(g.name.clone()).text_size(px(12.)).text_color(text_c()).flex_1())
                .child(Label::new(format!("{} 台", count)).text_size(px(10.)).text_color(muted_c()))
                .child(Button::new(ElementId::Name(format!("group-add-child-{}", g.id).into())).custom(mx::ghost_variant(cx)).xsmall().w(px(26.)).h(px(24.)).p_0().icon(ui_icon("plus", 12.)).tooltip("添加子分组")
                    .on_click(move |_, _, app| { let id = gid_add.clone(); let _ = h_addc.update(app, |v, cx| v.open_add_child_group(id.clone(), cx)); }))
                .child(Button::new(ElementId::Name(format!("group-edit-{}", g.id).into())).custom(mx::ghost_variant(cx)).xsmall().w(px(26.)).h(px(24.)).p_0().icon(ui_icon("edit", 12.)).tooltip("编辑分组")
                    .on_click(move |_, _, app| { let id = gid_edit.clone(); let _ = h_ed.update(app, |v, cx| v.open_edit_group(id.clone(), cx)); }))
                .child(danger_btn(ElementId::Name(format!("group-del-{}", g.id).into()),cx).xsmall().w(px(26.)).h(px(24.)).p_0().icon(ui_icon("trash", 12.)).tooltip("删除分组")
                    .on_click(move |_, _, app| { let (id, name) = (gid_del.clone(), gname_del.clone()); let _ = h_del.update(app, |v, cx| v.request_delete_group(id, name, cx)); }));
            group_rows.push(row.into_any_element());
        }
        if group_rows.is_empty() {
            group_rows.push(
                div().w_full().py(px(16.)).flex().justify_center()
                    .child(Label::new("暂无分组").text_size(px(12.)).text_color(muted_c()))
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
            .w_full().gap(px(10.)).pt(px(14.))
            .border_t_1().border_color(border_c())
            .child(Label::new(heading).text_size(px(12.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(
                h_flex().gap(px(10.)).items_center()
                    .child(div().flex_1().child(mx::styled_input(Input::new(&self.new_group_input)).id("group-name-input").w_full())),
            );
        if self.editing_group_id.is_none() {
            form_panel = form_panel.child(
                v_flex().gap(px(5.))
                    .child(Label::new("父分组").text_size(px(11.)).text_color(muted_c()))
                    .child(self.d_group_parent.element("group-parent-select", 460.)),
            );
        }
        let save_btn = if name_empty {
            Button::new("group-save-btn")
                .custom(mx::outline_variant(cx, mx::c(mx::color::TEXT)))
                .outline()
                .bg(mx::c(mx::color::RAISED))
                .text_color(mx::c(mx::color::TEXT))
                .border_color(mx::c(mx::color::BORDER))
                .label(save_label)
                .disabled(true)
        } else {
            Button::new("group-save-btn")
                .custom(mx::primary_variant(cx))
                .bg(mx::c(mx::color::ACCENT_FILL))
                .text_color(mx::c(mx::color::ON_ACCENT))
                .label(save_label)
        };
        let mut footer = h_flex().w_full().gap(px(8.)).items_center().justify_end();
        if self.editing_group_id.is_some() || self.adding_child_to.is_some() {
            footer = footer.child(
                Button::new("group-cancel-btn").custom(mx::ghost_variant(cx)).label("取消")
                    .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| v.cancel_group_edit(cx)); }),
            );
        }
        footer = footer.child(save_btn.on_click(move |_, _, app| { let _ = h_save.update(app, |v, cx| v.save_group(cx)); }));
        form_panel = form_panel.child(footer);
        if !self.group_status.is_empty() {
            let fg = if self.group_status_err { mx::c(mx::color::ERROR) } else { primary_c() };
            form_panel = form_panel.child(Label::new(self.group_status.clone()).text_size(px(11.)).text_color(fg).id("group-status-text"));
        }

        let dialog = modal_card("group-manage-modal")
            .w(px(520.)).max_w(gpui_kit::relative(0.90))
            .p(px(20.))
            .gap(px(10.))
            .child(
                h_flex().w_full().justify_between().items_center()
                    .child(modal_title("管理分组").id("group-modal-title"))
                    .child(modal_close_btn("group-modal-close",cx).on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| v.close_group_modal(cx)); })),
            )
            .child(
                v_flex().w_full().gap(px(6.)).max_h(px(220.)).overflow_y_scrollbar()
                    .children(group_rows),
            )
            .child(form_panel);

        modal_overlay("group-manage-overlay", dialog).into_any_element()
    }

    // ============ 删除确认弹窗 ============

    fn render_delete_confirm(&self, this: &Entity<Self>, target: DeleteTarget, cx: &App) -> gpui_kit::AnyElement {
        let (title, detail) = match &target {
            DeleteTarget::Server { name, .. } => (
                "删除服务器？".to_string(),
                format!("将删除「{}」的服务器配置与保存的凭据，此操作不可撤销。", name),
            ),
            DeleteTarget::Group { name, .. } => (
                "删除分组？".to_string(),
                format!("将删除分组「{}」及其子分组，组内服务器改为未分组；此操作不可撤销。", name),
            ),
        };
        let h_cancel = this.clone();
        let h_ok = this.clone();
        let dialog = modal_card("server-delete-confirm")
            .w(px(420.)).max_w(gpui_kit::relative(0.90))
            .p(px(16.))
            .gap(px(12.))
            .child(modal_title(title).id("server-delete-confirm-title"))
            .child(Label::new(detail).text_size(px(12.)).text_color(muted_c()))
            .child(
                h_flex().w_full().justify_end().gap(px(8.))
                    .child(Button::new("server-delete-cancel").custom(mx::ghost_variant(cx)).label("取消").text_color(mx::c(mx::color::TEXT_SECONDARY))
                        .on_click(move |_, _, app| { let _ = h_cancel.update(app, |v, cx| v.cancel_delete(cx)); }))
                    .child(danger_btn("server-delete-ok",cx).label("删除")
                        .on_click(move |_, _, app| { let _ = h_ok.update(app, |v, cx| v.confirm_delete(cx)); })),
            );
        modal_overlay("server-delete-overlay", dialog).into_any_element()
    }

    // ============ 批量执行弹窗 ============

    fn render_batch_modal(&self, this: &Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let h_close = this.clone();
        let h_run = this.clone();
        let h_all = this.clone();
        let h_clear = this.clone();
        let command = self.batch_command_input.read(cx).value().trim().to_string();
        let selected_count = self.batch_targets.len();
        let any_prod = self
            .rows
            .iter()
            .any(|r| self.batch_targets.contains(&r.id) && is_prod_env(&r.environment));
        let can_run = !self.batch_running && !command.is_empty() && selected_count > 0;

        let mut target_rows: Vec<gpui_kit::AnyElement> = Vec::new();
        let mut sorted: Vec<ServerRow> = self.rows.clone();
        sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        for s in &sorted {
            let checked = self.batch_targets.contains(&s.id);
            let h = this.clone();
            let sid = s.id.clone();
            target_rows.push(
                h_flex()
                    .id(ElementId::Name(format!("batch-target-row-{}", s.id).into()))
                    .w_full().gap(px(8.)).items_center().px(px(6.)).py(px(4.))
                    .rounded(px(4.)).hover(|r| r.bg(mx::c(mx::color::RAISED)))
                    .child(Checkbox::new(ElementId::Name(format!("batch-target-{}", s.id).into()))
                        .checked(checked)
                        .on_click(move |_, _, app| { let id = sid.clone(); let _ = h.update(app, |v, cx| v.toggle_batch_target(id, cx)); }))
                    .child(Self::env_marker(&s.environment))
                    .child(Label::new(s.name.clone()).text_size(px(12.)).text_color(text_c()))
                    .child(Label::new(format!("{}@{}", s.username, s.host)).text_size(px(10.)).text_color(muted_c()))
                    .into_any_element(),
            );
        }

        let results_view = if self.batch_results.is_empty() {
            div().into_any_element()
        } else {
            let ok = self.batch_results.iter().filter(|r| r.success).count();
            let fail = self.batch_results.len().saturating_sub(ok);
            v_flex().w_full().gap(px(6.))
                .child(
                    h_flex().gap(px(8.)).items_center()
                        .child(Label::new("执行结果").text_size(px(12.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                        .child(Label::new(format!("{} 成功 / {} 失败", ok, fail)).text_size(px(11.)).text_color(if fail == 0 { mx::c(mx::color::OK) } else { mx::c(mx::color::ERROR) })),
                )
                .child(
                    v_flex().w_full().gap(px(6.)).max_h(px(180.)).overflow_y_scrollbar()
                        .children(self.batch_results.iter().map(|r| {
                            let fg = if r.success { mx::c(mx::color::OK) } else { mx::c(mx::color::ERROR) };
                            let body = if !r.output.trim().is_empty() {
                                r.output.trim().to_string()
                            } else if !r.error.trim().is_empty() {
                                r.error.trim().to_string()
                            } else {
                                "(无输出)".to_string()
                            };
                            v_flex()
                                .id(ElementId::Name(format!("batch-result-{}", r.server_id).into()))
                                .w_full().gap(px(3.)).p(px(8.)).rounded(px(6.))
                                .border_1().border_color(border_c()).bg(mx::c(mx::color::APP))
                                .child(
                                    h_flex().gap(px(6.)).items_center()
                                        .child(Self::env_marker(&r.environment))
                                        .child(Label::new(r.name.clone()).text_size(px(12.)).text_color(text_c()))
                                        .child(Label::new(if r.success { "成功" } else { "失败" }).text_size(px(11.)).text_color(fg))
                                        .when(r.truncated, |h| h.child(Label::new("输出已截断").text_size(px(10.)).text_color(mx::c(mx::color::WARN)))),
                                )
                                .child(
                                    Label::new(body)
                                        .text_size(px(11.))
                                        .text_color(muted_c()),
                                )
                                .into_any_element()
                        })),
                )
                .into_any_element()
        };

        let run_label = if self.batch_running { "执行中…" } else { "执行" };
        let dialog = modal_card("server-batch-modal")
            .w(px(680.)).max_w(gpui_kit::relative(0.92))
            .flex().flex_col()
            .child(
                modal_header(
                    v_flex().gap(px(2.))
                        .child(modal_title("在主机上运行命令").id("batch-modal-title"))
                        .child(Label::new("先在预览中确认目标与命令；点击执行前不会向任何主机下发内容").text_size(px(11.)).text_color(muted_c())),
                    modal_close_btn("batch-close-x",cx).on_click(move |_, _, app| {
                        let _ = h_close.update(app, |v, cx| { v.batch_open = false; cx.notify(); });
                    }),
                ),
            )
            .child(
                v_flex().px(px(16.)).py(px(14.)).gap(px(12.)).max_h(px(520.)).overflow_y_scrollbar()
                    .child(
                        v_flex().w_full().gap(px(5.))
                            .child(Label::new("命令 *").text_size(px(11.)).text_color(muted_c()))
                            .child(mx::styled_input(Input::new(&self.batch_command_input)).id("batch-command-input").w_full()),
                    )
                    .child(
                        h_flex().w_full().gap(px(8.)).items_center()
                            .child(Label::new(format!("目标主机 · 已选 {} / {}", selected_count, self.rows.len())).text_size(px(12.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                            .child(div().flex_1())
                            .child(Button::new("batch-select-all").custom(mx::ghost_variant(cx)).xsmall().label("全选")
                                .on_click(move |_, _, app| { let _ = h_all.update(app, |v, cx| v.batch_select_all(cx)); }))
                            .child(Button::new("batch-clear-targets").custom(mx::ghost_variant(cx)).xsmall().label("清空")
                                .on_click(move |_, _, app| { let _ = h_clear.update(app, |v, cx| v.batch_clear_targets(cx)); })),
                    )
                    .child(
                        v_flex().w_full().gap(px(1.)).max_h(px(170.)).overflow_y_scrollbar()
                            .children(target_rows),
                    )
                    .child(
                        v_flex().w_full().gap(px(4.)).p(px(10.)).rounded(px(8.))
                            .border_1().border_color(if any_prod { mx::c(mx::color::PROD).opacity(0.5) } else { border_c() })
                            .bg(if any_prod { mx::tint(mx::color::PROD) } else { mx::c(mx::color::APP) })
                            .child(Label::new(format!("预览：将在 {} 台主机上执行命令：{}", selected_count, if command.is_empty() { "（尚未输入）" } else { command.as_str() })).text_size(px(11.)).text_color(text_c()).id("batch-preview"))
                            .when(any_prod, |p| p.child(Label::new("包含 PROD 生产主机，请确认后再执行").text_size(px(11.)).text_color(mx::c(mx::color::PROD)))),
                    )
                    .child(results_view),
            )
            .child(
                modal_footer(
                    h_flex().w_full().items_center().justify_between().gap(px(12.))
                        .child(Label::new(self.batch_status.clone()).text_size(px(11.)).text_color(muted_c()).id("batch-status"))
                        .child(
                            h_flex().gap(px(8.)).items_center()
                                .child(Button::new("batch-close").custom(mx::ghost_variant(cx)).label("关闭")
                                    .on_click({
                                        let h = this.clone();
                                        move |_, _, app| { let _ = h.update(app, |v, cx| { v.batch_open = false; cx.notify(); }); }
                                    }))
                                .child(primary_btn("batch-run",cx).label(run_label).disabled(!can_run)
                                    .on_click(move |_, _, app| { let _ = h_run.update(app, |v, cx| v.run_batch(cx)); })),
                        ),
                ),
            );
        modal_overlay("server-batch-overlay", dialog).into_any_element()
    }
}

fn server_context_menu(
    handle: Entity<ServerView>,
    row: ServerRow,
) -> impl Fn(PopupMenu, &mut Window, &mut gpui_kit::Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        let (h1, id1, name1) = (handle.clone(), row.id.clone(), row.name.clone());
        let (h2, id2, name2) = (handle.clone(), row.id.clone(), row.name.clone());
        let (h3, id3) = (handle.clone(), row.id.clone());
        let (h4, id4, fav) = (handle.clone(), row.id.clone(), row.favorite);
        let (h5, addr) = (handle.clone(), format!("{}@{}:{}", row.username, row.host, row.port));
        let (h6, id6, name6) = (handle.clone(), row.id.clone(), row.name.clone());
        menu.item(
            PopupMenuItem::new("打开终端").on_click(move |_, _, app| {
                let (id, name) = (id1.clone(), name1.clone());
                let _ = h1.update(app, |v, cx| v.connect_terminal(id, name, cx));
            }),
        )
        .item(
            PopupMenuItem::new("打开文件 (SFTP)").on_click(move |_, _, app| {
                let (id, name) = (id2.clone(), name2.clone());
                let _ = h2.update(app, |v, cx| v.open_sftp(id, name, cx));
            }),
        )
        .item(
            PopupMenuItem::new("编辑配置").on_click(move |_, _, app| {
                let id = id3.clone();
                let _ = h3.update(app, |v, cx| v.open_edit(id, cx));
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new(if fav { "取消收藏" } else { "收藏" }).on_click(move |_, _, app| {
                let id = id4.clone();
                let _ = h4.update(app, |v, cx| v.toggle_favorite(id, cx));
            }),
        )
        .item(
            PopupMenuItem::new("复制连接地址").on_click(move |_, _, app| {
                app.write_to_clipboard(ClipboardItem::new_string(addr.clone()));
                let _ = h5.update(app, |v, cx| {
                    v.status = format!("已复制 {}", addr);
                    cx.notify();
                });
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new("删除…").danger().on_click(move |_, _, app| {
                let (id, name) = (id6.clone(), name6.clone());
                let _ = h6.update(app, |v, cx| v.request_delete_server(id, name, cx));
            }),
        )
    }
}

fn group_context_menu(
    handle: Entity<ServerView>,
    group: ServerGroupRow,
) -> impl Fn(PopupMenu, &mut Window, &mut gpui_kit::Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        let (h1, gid1) = (handle.clone(), group.id.clone());
        let (h2, gid2) = (handle.clone(), group.id.clone());
        let (h3, gid3) = (handle.clone(), group.id.clone());
        let (h4, gid4, gname4) = (handle.clone(), group.id.clone(), group.name.clone());
        menu.item(
            PopupMenuItem::new("在此分组新建服务器").on_click(move |_, _, app| {
                let gid = gid1.clone();
                let _ = h1.update(app, |v, cx| v.open_add_in_group(gid, cx));
            }),
        )
        .item(
            PopupMenuItem::new("新建子分组").on_click(move |_, _, app| {
                let gid = gid2.clone();
                let _ = h2.update(app, |v, cx| v.open_add_child_group(gid, cx));
            }),
        )
        .item(
            PopupMenuItem::new("编辑分组").on_click(move |_, _, app| {
                let gid = gid3.clone();
                let _ = h3.update(app, |v, cx| v.open_edit_group(gid, cx));
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new("删除分组…").danger().on_click(move |_, _, app| {
                let (gid, name) = (gid4.clone(), gname4.clone());
                let _ = h4.update(app, |v, cx| v.request_delete_group(gid, name, cx));
            }),
        )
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

        let this = cx.entity().clone();
        div()
            .id("servers-view-root")
            .size_full()
            .flex()
            .flex_row()
            .min_h(px(0.))
            .bg(page_bg())
            .child(self.render_tree(&this, cx))
            .child(self.render_hosts(&this, cx))
            .into_any_element()
    }
}
