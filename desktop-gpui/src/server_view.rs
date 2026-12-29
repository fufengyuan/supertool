//! 服务器管理页：对齐原版 ServerManager.vue 头部/工具栏/搜索/分组/CRUD/测试连接。

use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::server_state::{
    UNGROUPED_KEY, ServerForm, ServerGroupRow, ServerRow, build_group_tree, build_group_tree_chips,
    filter_servers, filter_servers_in_group_tree, parse_server_groups, parse_servers,
    validate_group_parent,
};
use super::shell::ConnectServer;
use super::ui_style::{MUTED, chip_btn, danger_btn, primary_btn, secondary_btn, card, color, icon_chip};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::time::Instant;

pub struct ServerView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    rows: Vec<ServerRow>,
    groups: Vec<(String, String)>,
    groups_full: Vec<ServerGroupRow>,
    group_filter: String,
    new_group_parent: Option<String>,
    group_status: String,
    search: String,
    status: String,
    search_input: gpui_kit::Entity<InputState>,
    form_name: gpui_kit::Entity<InputState>,
    form_host: gpui_kit::Entity<InputState>,
    form_port: gpui_kit::Entity<InputState>,
    form_user: gpui_kit::Entity<InputState>,
    form_password: gpui_kit::Entity<InputState>,
    form_key: gpui_kit::Entity<InputState>,
    form_desc: gpui_kit::Entity<InputState>,
    form_open: bool,
    form_state: ServerForm,
    confirm_delete: Option<String>,
    test_status: String,
    pub(crate) group_modal: bool,
    new_group_input: gpui_kit::Entity<InputState>,
    target_server_idx: usize,
}

impl ServerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称 / 主机 / 用户名…"));
        let new_group_input = cx.new(|cx| InputState::new(window, cx).placeholder("新分组名称"));
        let form_name = cx.new(|cx| InputState::new(window, cx).placeholder("服务器名称"));
        let form_host = cx.new(|cx| InputState::new(window, cx).placeholder("IP / 域名"));
        let form_port = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        let form_user = cx.new(|cx| InputState::new(window, cx).placeholder("SSH 用户名"));
        let form_password = cx.new(|cx| InputState::new(window, cx).placeholder("密码（仅提交给 core 加密存储）"));
        let form_key = cx.new(|cx| InputState::new(window, cx).placeholder("私钥路径"));
        let form_desc = cx.new(|cx| InputState::new(window, cx).placeholder("备注（可选）"));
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
            window: window.window_handle(),
            rows: Vec::new(),
            groups: Vec::new(),
            groups_full: Vec::new(),
            group_filter: String::new(),
            new_group_parent: None,
            group_status: String::new(),
            search: String::new(),
            status: "正在读取服务器列表…".to_string(),
            search_input,
            form_name,
            form_host,
            form_port,
            form_user,
            form_password,
            form_key,
            form_desc,
            form_open: false,
            form_state: ServerForm::default(),
            confirm_delete: None,
            test_status: String::new(),
            group_modal: false,
            new_group_input,
            target_server_idx: 0,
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
                        }
                        Err(e) => this.status = format!("读取失败: {}", e),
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
        self.form_state = ServerForm { port: 22, auth_type: "key".into(), ..Default::default() };
        self.fill_form(cx);
        self.form_open = true;
        self.confirm_delete = None;
        cx.notify();
    }

    pub fn open_edit(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id).cloned() else { return };
        // 密码/私钥不回显（core 不返回明文密码），编辑时留空表示保留旧凭据
        self.form_state = ServerForm {
            id: row.id,
            name: row.name,
            host: row.host,
            port: row.port.max(1) as u32,
            username: row.username,
            auth_type: "key".into(),
            password: String::new(),
            ssh_key_path: String::new(),
            group_id: row.group_id,
            description: row.description,
        };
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
        self.set_input(&self.form_key, "", cx);
        self.set_input(&self.form_desc, &f.description, cx);
    }

    fn collect_form(&mut self, cx: &mut Context<Self>) {
        self.form_state.name = self.input_value(&self.form_name, cx);
        self.form_state.host = self.input_value(&self.form_host, cx);
        self.form_state.port = self.input_value(&self.form_port, cx).trim().parse().unwrap_or(22);
        self.form_state.username = self.input_value(&self.form_user, cx);
        self.form_state.password = self.input_value(&self.form_password, cx);
        self.form_state.ssh_key_path = self.input_value(&self.form_key, cx);
        self.form_state.description = self.input_value(&self.form_desc, cx);
    }

    pub fn save_server(&mut self, cx: &mut Context<Self>) {
        self.collect_form(cx);
        if let Err(e) = self.form_state.validate() {
            self.status = format!("表单校验失败: {}", e);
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
                    this.form_open = false;
                    this.status = match res {
                        Ok(_) => "服务器已保存".to_string(),
                        Err(e) => format!("保存失败: {}", e),
                    };
                    this.reload(cx);
                });
            },
        );
    }

    pub fn delete_server(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        self.status = "正在删除服务器…".to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_server(&id).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "服务器已删除".to_string(),
                        Err(e) => format!("删除失败: {}", e),
                    };
                    this.reload(cx);
                });
            },
        );
    }

    pub fn test_connection(&mut self, id: String, cx: &mut Context<Self>) {
        self.test_status = format!("测试中… {}", id);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let start = Instant::now();
                let result = core.ssh_test_connection(json!({"serverId": id})).await;
                Ok((result, start.elapsed().as_millis()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.test_status = match res {
                        Ok((Ok(_), ms)) => format!("连接成功（{} ms）", ms),
                        Ok((Err(e), ms)) => format!("连接失败（{} ms）: {}", ms, e),
                        Err(e) => format!("测试失败: {}", e),
                    };
                    this.status = this.test_status.clone();
                    cx.notify();
                });
            },
        );
    }

    pub fn connect_terminal(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        cx.dispatch_action(&ConnectServer { server_id: id, server_name: name });
    }

    pub fn set_auth_type(&mut self, auth: &'static str, cx: &mut Context<Self>) {
        self.form_state.auth_type = auth.into();
        cx.notify();
    }
}

impl ServerView {
    fn create_group(&mut self, cx: &mut Context<Self>) {
        let name = self.new_group_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.group_status = "分组名称不能为空".to_string();
            cx.notify();
            return;
        }
        let parent_id = self.new_group_parent.clone();
        if let Err(e) = validate_group_parent(&self.groups_full, "", parent_id.as_deref()) {
            self.group_status = e;
            cx.notify();
            return;
        }
        let now = chrono::Utc::now().to_rfc3339();
        let gid = uuid::Uuid::new_v4().to_string();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.add_server_group(json!({
                "id": gid, "name": name, "description": "", "parentId": parent_id,
                "color": "#5fc8f5", "createdAt": now, "updatedAt": now
            })).await?;
            Ok(())
        }, move |res, app| {
            handle.update(app, |v, cx| {
                match res {
                    Ok(()) => {
                        v.group_status = "分组已创建（可继续在树中选择上级，或点服务器「编辑」选择分组）".into();
                        v.new_group_parent = None;
                        v.reload(cx);
                    }
                    Err(e) => v.group_status = format!("新建分组失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn reparent_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let Some(g) = self.groups_full.iter().find(|g| g.id == group_id).cloned() else { return };
        let new_parent = self.new_group_parent.clone();
        if let Err(e) = validate_group_parent(&self.groups_full, &group_id, new_parent.as_deref()) {
            self.group_status = e;
            cx.notify();
            return;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.update_server_group(&group_id, json!({
                "name": g.name,
                "description": "",
                "parentId": new_parent,
                "color": "#5fc8f5",
            })).await
        }, move |res, app| {
            handle.update(app, |v, cx| {
                v.group_status = match res {
                    Ok(_) => "分组层级已更新".into(),
                    Err(e) => format!("调整层级失败: {}", e),
                };
                v.reload(cx);
            });
        });
    }

    fn delete_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let Some(g) = self.groups_full.iter().find(|g| g.id == group_id).cloned() else { return };
        if self.new_group_parent.as_deref() == Some(group_id.as_str()) {
            self.new_group_parent = None;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.delete_server_group(&group_id).await },
        move |res, app| {
            handle.update(app, |v, cx| {
                v.group_status = match res {
                    Ok(_) => format!("已删除分组「{}」及其子分组（服务器改为未分组）", g.name),
                    Err(e) => format!("删除分组失败: {}", e),
                };
                v.reload(cx);
            });
        });
    }

    fn move_target_server(&mut self, group_id: Option<String>, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            self.test_status = "当前没有服务器可移动".into();
            cx.notify();
            return;
        }
        let idx = self.target_server_idx % self.rows.len();
        let sid = self.rows[idx].id.clone();
        let sname = self.rows[idx].name.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let gid_param = group_id.clone().unwrap_or_default();
            let res = core.db_write_tx(move |conn| {
                let n = conn.execute("UPDATE servers SET groupId = NULLIF(?1, '') WHERE id = ?2", rusqlite::params![gid_param, sid]).map_err(|e| e.to_string())?;
                Ok(n)
            }).map_err(|e| e)?;
            res.map(|_| ())
        }, move |res, app| {
            handle.update(app, |v, cx| {
                v.test_status = match res {
                    Ok(_) => format!("已将「{}」更新分组", sname),
                    Err(e) => format!("移动分组失败: {}", e),
                };
                v.reload(cx);
            });
        });
    }

}

impl Render for ServerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = if self.group_filter.is_empty() || self.group_filter == UNGROUPED_KEY {
            filter_servers(&self.rows, &self.search, &self.group_filter)
        } else {
            filter_servers_in_group_tree(&filter_servers(&self.rows, &self.search, ""), &self.groups_full, &self.group_filter)
        };
        let status = self.status.clone();
        let test_status = self.test_status.clone();
        let group_status = self.group_status.clone();
        let this = cx.entity().clone();
        let chips = build_group_tree_chips(&self.rows, &self.groups_full);
        let tree = build_group_tree(&self.groups_full);

        v_flex()
            .size_full()
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_3()
            // 页面头部：标题 + 副标题 + 主次操作
            .child(
                h_flex()
                    .id("server-page-header")
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div().id("server-header-text").flex().flex_col().gap_1()
                            .child(Label::new("基础设施").text_xs().text_color(super::ui_style::muted_c()).id("server-breadcrumb"))
                            .child(Label::new("服务器管理").text_xl().text_color(super::ui_style::text_c()).id("server-title"))
                            .child(Label::new("服务器、分组与环境筛选；终端 / SFTP / 测试连接直达").text_sm().text_color(super::ui_style::muted_c()).id("server-subtitle")),
                    )
                    .child(
                        h_flex().id("server-header-actions").gap_2()
                            .child(primary_btn("server-add").label("+ 添加服务器")
                                .on_click(cx.listener(|view, _, _, cx| view.open_add(cx))))
                            .child(secondary_btn("server-refresh").label("刷新")
                                .on_click(cx.listener(|view, _, _, cx| view.reload(cx)))),
                    ),
            )
            // 工具栏：分组 chips + 搜索
            .child(
                card("server-toolbar")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        h_flex().id("server-filter-row").gap_2().items_center().flex_wrap()
                            .children(chips.iter().enumerate().map(|(i, (key, label, _cnt))| {
                                let handle = this.clone();
                                let active = self.group_filter == *key;
                                let key_val = key.clone();
                                chip_btn(ElementId::Name(format!("server-group-{}", i).into()), label.clone(), active)
                                    .xsmall()
                                    .on_click(move |_, _, app| {
                                        let key = key_val.clone();
                                        handle.update(app, |view, cx| { view.group_filter = key; cx.notify(); });
                                    })
                            }))
                            .child(secondary_btn("manage-groups-btn").xsmall().label("管理分组")
                                .on_click(cx.listener(|v, _, _, cx| { v.group_modal = !v.group_modal; cx.notify(); })))
                            .child(div().flex_1())
                            .child(Input::new(&self.search_input).w(px(280.)))
                            .child(Label::new(format!("{} 台", filtered.len())).text_xs().text_color(super::ui_style::muted_c()).id("server-count")),
                    )
                    .when(!test_status.is_empty(), |this| {
                        this.child(Label::new(test_status.clone()).text_xs().text_color(super::ui_style::text_c()).id("server-test-status"))
                    })
                    .when(!group_status.is_empty(), |this| {
                        this.child(Label::new(group_status.clone()).text_xs().text_color(super::ui_style::color(0x5fc8f5)).id("server-group-status"))
                    }),
            )
            .when(self.group_modal, |panel| {
                let target_name = self.rows.get(self.target_server_idx % self.rows.len().max(1)).map(|r| r.name.clone()).unwrap_or_else(|| "无服务器".into());
                let parent_label = self.new_group_parent.as_deref()
                    .and_then(|id| self.groups_full.iter().find(|g| g.id == id).map(|g| g.name.as_str()))
                    .unwrap_or("无上级（根分组）");
                let tree_rows = tree.iter().map(|(g, depth)| {
                    let gid = g.id.clone();
                    let gname = g.name.clone();
                    let indent = "　".repeat(*depth);
                    let prefix = if *depth > 0 { "└ " } else { "" };
                    let h_reparent = this.clone();
                    let h_delete = this.clone();
                    h_flex().gap_2().items_center().id(ElementId::Name(format!("g-tree-{}", g.id).into()))
                        .child(Label::new(format!("{}{}{}", indent, prefix, gname)).text_xs().text_color(super::ui_style::text_c()).id(ElementId::Name(format!("g-tree-lbl-{}", g.id).into())))
                        .child(div().flex_1())
                        .child(secondary_btn(ElementId::Name(format!("g-move-{}", g.id).into())).xsmall().label("移入目标服务器")
                            .on_click(cx.listener({
                                let id = gid.clone();
                                move |v, _, _, cx| v.move_target_server(Some(id.clone()), cx)
                            })))
                        .child(secondary_btn(ElementId::Name(format!("g-parent-select-{}", g.id).into())).xsmall().label("设为新分组上级")
                            .on_click(cx.listener({
                                let id = gid.clone();
                                move |v, _, _, cx| { v.new_group_parent = Some(id.clone()); cx.notify(); }
                            })))
                        .child(secondary_btn(ElementId::Name(format!("g-reparent-{}", g.id).into())).xsmall().label("挂到当前上级")
                            .on_click({
                                let id = gid.clone();
                                move |_, _, app| { let _ = h_reparent.update(app, |v, cx| v.reparent_group(id.clone(), cx)); }
                            }))
                        .child(danger_btn(ElementId::Name(format!("g-del-{}", g.id).into())).xsmall().label("删除")
                            .on_click({
                                let id = gid.clone();
                                move |_, _, app| { let _ = h_delete.update(app, |v, cx| v.delete_group(id.clone(), cx)); }
                            }))
                });
                panel.child(
                    card("group-manage-modal")
                        .flex().flex_col().gap_2()
                        .child(
                            h_flex().justify_between().items_center()
                                .child(Label::new("多级分组树（core server_groups.parentId，支持父子层级与包含子分组筛选）").text_sm().text_color(super::ui_style::text_c()).id("group-modal-title"))
                                .child(secondary_btn("group-modal-close").xsmall().label("关闭")
                                    .on_click(cx.listener(|v, _, _, cx| { v.group_modal = false; cx.notify(); }))),
                        )
                        .child(
                            h_flex().gap_2().items_center().flex_wrap()
                                .child(Input::new(&self.new_group_input).w(px(220.)))
                                .child(chip_btn("group-parent-none", "无上级", self.new_group_parent.is_none()).xsmall()
                                    .on_click(cx.listener(|v, _, _, cx| { v.new_group_parent = None; cx.notify(); })))
                                .child(Label::new(format!("当前上级: {}", parent_label)).text_xs().text_color(super::ui_style::color(0x5fc8f5)).id("group-parent-current"))
                                .child(primary_btn("group-create-btn").xsmall().label("新建分组")
                                    .on_click(cx.listener(|v, _, _, cx| v.create_group(cx))))
                                .child(secondary_btn("group-cycle-target").xsmall().label(format!("目标服务器: {}（点击切换）", target_name))
                                    .on_click(cx.listener(|v, _, _, cx| { if !v.rows.is_empty() { v.target_server_idx = (v.target_server_idx + 1) % v.rows.len(); } cx.notify(); })))
                                .child(secondary_btn("group-ungroup-btn").xsmall().label("目标服务器改为未分组")
                                    .on_click(cx.listener(|v, _, _, cx| v.move_target_server(None, cx)))),
                        )
                        .children(tree_rows)
                )
            })
            .when(self.form_open, |this| {
                this.child(
                    card("server-form").flex().flex_col().gap_2()
                        .child(Label::new(if self.form_state.id.is_empty() { "添加服务器" } else { "编辑服务器" }).text_sm().text_color(super::ui_style::text_c()).id("server-form-title"))
                        .child(
                            h_flex().id("server-form-row1").gap_2()
                                .child(Input::new(&self.form_name).w(px(220.)))
                                .child(Input::new(&self.form_host).w(px(220.)))
                                .child(Input::new(&self.form_port).w(px(80.)))
                                .child(Input::new(&self.form_user).w(px(160.))),
                        )
                        .child(
                            h_flex().id("server-form-row2").gap_2().items_center()
                                .child(Button::new("auth-password").xsmall().when(self.form_state.auth_type == "password", |b| b.primary()).label("密码认证")
                                    .on_click(cx.listener(|v, _, _, cx| v.set_auth_type("password", cx))))
                                .child(Button::new("auth-key").xsmall().when(self.form_state.auth_type == "key", |b| b.primary()).label("私钥认证")
                                    .on_click(cx.listener(|v, _, _, cx| v.set_auth_type("key", cx))))
                                .when(self.form_state.auth_type == "password", |this| {
                                    this.child(Input::new(&self.form_password).content_type(InputContentType::Password).mask_toggle().w(px(280.)))
                                })
                                .when(self.form_state.auth_type == "key", |this| {
                                    this.child(Input::new(&self.form_key).w(px(320.)))
                                })
                                .child(Input::new(&self.form_desc).flex_1()),
                        )
                        .child(
                            h_flex().id("server-form-group-row").gap_2().items_center()
                                .child(Label::new("分组:").text_xs().text_color(super::ui_style::muted_c()))
                                .child(chip_btn("form-group-none", "无分组", self.form_state.group_id.is_empty()).xsmall()
                                    .on_click(cx.listener(|v, _, _, cx| { v.form_state.group_id.clear(); cx.notify(); })))
                                .children(tree.iter().map(|(g, depth)| {
                                    let gsel = g.id.clone();
                                    chip_btn(ElementId::Name(format!("form-group-{}", g.id).into()), format!("{}{}", "　".repeat(*depth), g.name), self.form_state.group_id == g.id)
                                        .xsmall()
                                        .on_click(cx.listener(move |v, _, _, cx| { v.form_state.group_id = gsel.clone(); cx.notify(); }))
                                })),
                        )
                        .child(
                            h_flex().id("server-form-actions").gap_2()
                                .child(primary_btn("server-form-save").label("保存")
                                    .on_click(cx.listener(|v, _, _, cx| v.save_server(cx))))
                                .child(secondary_btn("server-form-cancel").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); }))),
                        ),
                )
            })
            // 服务器卡片网格（对齐原版默认「卡片视图」）
            .child(
                div()
                    .id("server-cards")
                .flex_1()
                .flex()
                .flex_wrap()
                .content_start()
                .gap_3()
                .when(filtered.is_empty(), |panel| {
                    panel.child(
                        card("server-empty-card").w_full().flex().flex_col().items_center().justify_center().gap_2()
                            .py_8()
                            .child(icon_chip("server-empty-icon", 0x06b6d4, false).child(div().text_color(color(0x06b6d4)).child("SRV")))
                            .child(Label::new("暂无服务器").text_sm().text_color(super::ui_style::text_c()))
                            .child(Label::new("点击上方「+ 添加服务器」录入本地或远程服务器").text_xs().text_color(super::ui_style::muted_c())),
                    )
                })
                .children(filtered.into_iter().enumerate().map(|(i, s)| {
                    let id = s.id.clone();
                    let name = s.name.clone();
                    let edit_id = id.clone();
                    let del_id = id.clone();
                    let test_id = id.clone();
                    let term_id = id.clone();
                    let term_name = name.clone();
                    let h_term = this.clone();
                    let h_test = this.clone();
                    let h_edit = this.clone();
                    let h_del = this.clone();
                    card(ElementId::Name(format!("server-card-{}", i).into()))
                        .w(px(360.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            h_flex().id(ElementId::Name(format!("srv-card-head-{}", i).into())).items_center().justify_between()
                                .child(Label::new(s.name).text_sm().text_color(super::ui_style::text_c()).id(ElementId::Name(format!("srv-name-{}", i).into())))
                                .child(Label::new(if s.group_id.is_empty() { "未分组".to_string() } else { self.groups.iter().find(|(id, _)| id == &s.group_id).map(|(_, n)| n.clone()).unwrap_or_else(|| s.group_id.clone()) }).text_xs().text_color(super::ui_style::muted_c()).id(ElementId::Name(format!("srv-grp-{}", i).into()))),
                        )
                        .child(Label::new(format!("{}:{} · {}", s.host, s.port, s.username)).text_xs().text_color(super::ui_style::muted_c()).id(ElementId::Name(format!("srv-addr-{}", i).into())))
                        .child(Label::new(if s.description.is_empty() { "暂无备注".to_string() } else { s.description }).text_xs().text_color(super::ui_style::muted_c()).id(ElementId::Name(format!("srv-desc-{}", i).into())))
                        .child(
                            h_flex().id(ElementId::Name(format!("srv-ops-{}", i).into())).gap_1()
                                .child(primary_btn(ElementId::Name(format!("srv-term-{}", i).into())).xsmall().label("终端")
                                    .on_click(move |_, _, app| { let _ = h_term.update(app, |v, cx| v.connect_terminal(term_id.clone(), term_name.clone(), cx)); }))
                                .child(secondary_btn(ElementId::Name(format!("srv-test-{}", i).into())).xsmall().label("测试连接")
                                    .on_click(move |_, _, app| { let _ = h_test.update(app, |v, cx| v.test_connection(test_id.clone(), cx)); }))
                                .child(secondary_btn(ElementId::Name(format!("srv-edit-{}", i).into())).xsmall().label("编辑")
                                    .on_click(move |_, _, app| { let _ = h_edit.update(app, |v, cx| v.open_edit(edit_id.clone(), cx)); }))
                                .child(danger_btn(ElementId::Name(format!("srv-del-{}", i).into())).xsmall().label("删除")
                                    .on_click(move |_, _, app| { let _ = h_del.update(app, |v, cx| { v.confirm_delete = Some(del_id.clone()); cx.notify(); }); })),
                        )
                })),
            )
            .when(self.confirm_delete.is_some(), |panel| {
                let did = self.confirm_delete.clone().unwrap_or_default();
                let handle = this.clone();
                panel.child(
                    card("server-delete-confirm").flex().items_center().gap_3()
                        .child(Label::new(format!("确认删除服务器 {}？此操作不可撤销。", did)).text_sm().text_color(super::ui_style::text_c()).id("del-confirm-text"))
                        .child(Button::new("del-confirm-yes").danger().xsmall().label("确认删除")
                            .on_click(move |_, _, app| { let d = did.clone(); let h = handle.clone(); let _ = h.update(app, |v, cx| v.delete_server(d, cx)); }))
                        .child(Button::new("del-confirm-no").xsmall().label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); }))),
                )
            })
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()).id("server-status"))
    }
}
