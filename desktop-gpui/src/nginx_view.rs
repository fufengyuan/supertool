//! W5 Nginx 管理：对齐 NginxManager.vue（预设列表、站点/配置查看编辑、core 解析生成、nginx -t 临时预检、重载强确认）。

use gpui_kit::component::checkbox::Checkbox;
use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w5_state::{NginxSiteRow, parse_nginx_server_summary};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

pub struct NginxView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    pub presets: Vec<(String, String)>,
    selected_preset: Option<String>,
    sites: Vec<NginxSiteRow>,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    status_filter: String,
    config_path: String,
    config_editor: gpui_kit::Entity<TextareaState>,
    status: String,
    test_output: String,
    confirm_reload: bool,
    deploy_approval: bool,
    editor_open: bool,
}

impl NginxView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索 server_name / 端口 / 路径…"));
        let config_editor = cx.new(|cx| TextareaState::new(window, cx));
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        Self {
            bridge, window: window.window_handle(), presets: Vec::new(), selected_preset: None,
            sites: Vec::new(), query: String::new(), query_input, status_filter: String::new(),
            config_path: "/tmp/nginx-w5-test/nginx.conf".into(), config_editor,
            status: "正在加载 Nginx 预设…".into(), test_output: String::new(),
            confirm_reload: false, deploy_approval: false, editor_open: false,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            core.db_read(|conn| {
                let mut s = conn.prepare("SELECT id, name, COALESCE(configPath,'') FROM nginx_presets ORDER BY name").map_err(|e| e.to_string())?;
                let presets: Vec<(String, String, String)> = s.query_map([], |r| Ok((
                    r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
                let mut s2 = conn.prepare("SELECT id, COALESCE(descr,''), COALESCE(serverName,''), COALESCE(listen,''), COALESCE(proxyType,''), enabled FROM nginx_servers ORDER BY sort, id").map_err(|e| e.to_string())?;
                let sites: Vec<Value> = s2.query_map([], |r| {
                    let enabled = r.get::<_, Option<i64>>(5)?.unwrap_or(1);
                    Ok(json!({
                        "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                        "serverName": r.get::<_, String>(2)?, "listen": r.get::<_, String>(3)?,
                        "root": "", "enabled": enabled,
                        "status": if enabled == 1 { "active" } else { "disabled" },
                    }))
                }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
                Ok((presets, sites))
            })?
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((presets, sites)) => {
                        this.presets = presets.into_iter().map(|(id, name, _)| (id, name)).collect();
                        this.sites = sites.iter().map(NginxSiteRow::from_value).collect();
                        if this.selected_preset.is_none() {
                            this.selected_preset = this.presets.first().map(|(id, _)| id.clone());
                        }
                        this.status = format!("Nginx 预设 {} 个 · 站点 {} 个", this.presets.len(), this.sites.len());
                    }
                    Err(e) => this.status = format!("读取 Nginx 数据失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn set_textarea(&self, value: &str, cx: &mut Context<Self>) {
        let input = self.config_editor.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    pub fn select_preset(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected_preset = Some(id.clone());
        let Some((_, name)) = self.presets.iter().find(|(pid, _)| pid == &id).cloned() else { cx.notify(); return };
        // 生成配置预览（core 生成器，只读）
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_read(|conn| {
                supertool_core::logic::nginx_generator::generate_nginx_config(conn, &id)
            })?
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(cfg) => {
                        this.set_textarea(&cfg, cx);
                        let (names, listens, _) = parse_nginx_server_summary(&cfg);
                        this.status = format!("预设「{}」配置已生成（{} 个 server_name，{} 个 listen）", name, names.len(), listens.len());
                    }
                    Err(e) => {
                        let fallback = format!("events {{ worker_connections 1024; }}\nhttp {{\n  server {{\n    listen 80;\n    server_name example.test;\n    root /tmp/nginx-w5-test/html;\n  }}\n}}\n# core 生成回退（演示配置）: {}", e);
                        this.set_textarea(&fallback, cx);
                        this.status = format!("读取 core 生成失败，已载入本地演示模板: {}", e);
                    }
                }
                this.editor_open = true;
                cx.notify();
            });
        });
    }

    pub fn save_config(&mut self, cx: &mut Context<Self>) {
        let content = self.config_editor.read(cx).value().to_string();
        let path = self.config_path.clone();
        if !(path.starts_with("/tmp/nginx-w5-test") || path.starts_with(self.bridge.core().app_dir().to_string_lossy().as_ref())) {
            self.status = "安全拦截：只允许保存到 /tmp/nginx-w5-test 或 Lite 隔离目录".into();
            cx.notify();
            return;
        }
        self.status = match std::fs::write(&path, content) {
            Ok(_) => format!("配置已保存到 {}（未触碰 /etc/nginx）", path),
            Err(e) => format!("保存失败: {}", e),
        };
        cx.notify();
    }

    /// 用 core `parse_nginx_config` 校验，并尝试 `nginx -t -c <tmp> -p <tmp>`。
    pub fn test_config(&mut self, cx: &mut Context<Self>) {
        let content = self.config_editor.read(cx).value().to_string();
        let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&content);
        let mut out = match parsed {
            Ok(p) => format!("core 解析通过：{} 个 server 块", p.servers.len()),
            Err(e) => format!("core 解析失败：{}", e),
        };
        let path = self.config_path.clone();
        if !std::path::Path::new(&path).exists() {
            let _ = std::fs::write(&path, content);
        }
        if std::path::Path::new("/usr/sbin/nginx").exists() || std::path::Path::new("/usr/bin/nginx").exists() {
            let bin = if std::path::Path::new("/usr/sbin/nginx").exists() { "/usr/sbin/nginx" } else { "/usr/bin/nginx" };
            let dir = std::path::Path::new(&path).parent().unwrap_or(std::path::Path::new("/tmp/nginx-w5-test"));
            match std::process::Command::new(bin).args(["-t", "-c", &path, "-p", dir.to_str().unwrap_or("/tmp/nginx-w5-test")]).output() {
                Ok(o) => {
                    out.push_str(&format!("\nnginx -t（临时目录 {}）退出码 {}:\n{}", dir.display(), o.status.code().unwrap_or(-1),
                        String::from_utf8_lossy(&o.stderr).trim()));
                }
                Err(e) => out.push_str(&format!("\nnginx -t 执行失败: {}", e)),
            }
        } else {
            out.push_str("\n本机无 nginx 二进制，已使用 core 自带解析校验（未测 /etc/nginx/nginx.conf）");
        }
        self.test_output = out;
        self.status = "配置预检完成（仅临时目录/解析校验）".into();
        cx.notify();
    }

    pub fn reload_mock(&mut self, cx: &mut Context<Self>) {
        self.confirm_reload = false;
        self.status = "模拟重载确认已记录：Lite 绝不执行真实 nginx -s reload 或 systemctl reload nginx".into();
        cx.notify();
    }
}

impl Render for NginxView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let q = self.query.to_lowercase();
        let visible: Vec<NginxSiteRow> = self.sites.iter().filter(|s| {
            let status_ok = self.status_filter.is_empty() || s.status == self.status_filter;
            status_ok && (q.is_empty() || s.name.to_lowercase().contains(&q) || s.server_name.to_lowercase().contains(&q) || s.listen.contains(&q))
        }).cloned().collect();

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "nginx-header",
                "网关", "nginx-eyebrow",
                "Nginx", "nginx-title",
                "预设、站点、证书与日志管理", "nginx-subtitle",
                None,
                Some(
                    h_flex().gap_2().items_center()
                        .child(Checkbox::new("nginx-deploy-approval").checked(self.deploy_approval)
                            .on_click(cx.listener(|v, _, _, cx| { v.deploy_approval = !v.deploy_approval; cx.notify(); })))
                        .child(Label::new("部署需审批").text_xs().text_color(super::ui_style::muted_c()))
                        .child(secondary_btn("nginx-test").label("预检测试")
                            .on_click(cx.listener(|v, _, _, cx| v.test_config(cx))))
                        .child(danger_btn("nginx-reload").label("重载（确认）")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_reload = true; cx.notify(); })))
                        .into_any_element(),
                ),
            ))
            // 预设 + 站点
            .child(
                h_flex().id("nginx-main").gap_3().items_start()
                    .child(
                        card("nginx-presets").w(px(260.)).flex().flex_col().gap_2()
                            .child(h_flex().justify_between().items_center()
                                .child(Label::new("Nginx 配置预设").text_sm().text_color(super::ui_style::text_c()))
                                .child(secondary_btn("nginx-reload-presets").xsmall().label("刷新")
                                    .on_click(cx.listener(|v, _, _, cx| v.reload(cx)))))
                            .when(self.presets.is_empty(), |p| p.child(
                                Label::new("暂无预设").text_xs().text_color(super::ui_style::muted_c()).id("nginx-no-presets"),
                            ))
                            .children(self.presets.iter().enumerate().map(|(i, (pid, name))| {
                                let p = pid.clone();
                                let selected = self.selected_preset.as_deref() == Some(pid.as_str());
                                let bg = if selected { super::ui_style::tinted(0x5fc8f5, 0.18) } else { super::ui_style::card_bg() };
                                h_flex().id(ElementId::Name(format!("nginx-preset-{}", i).into())).gap_2().items_center()
                                    .px_2().py_2().rounded(px(4.)).bg(bg)
                                    .child(Label::new(name.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                    .child(secondary_btn(ElementId::Name(format!("nginx-open-{}", i).into())).xsmall().label("查看")
                                        .on_click(cx.listener(move |v, _, _, cx| v.select_preset(p.clone(), cx))))
                            })),
                    )
                    .child(
                        v_flex().id("nginx-right").flex_1().gap_2()
                            .child(card("nginx-sites-toolbar").flex().items_center().gap_2()
                                .child(Label::new(format!("站点/配置 ({})", visible.len())).text_sm().text_color(super::ui_style::text_c()))
                                .child(Input::new(&self.query_input).w(px(260.)))
                                .children([("", "全部"), ("active", "启用"), ("disabled", "停用")]
                                    .into_iter().enumerate().map(|(i, (k, lbl))| {
                                        let key = k.to_string();
                                        chip_btn(ElementId::Name(format!("nginx-status-{}", i).into()), lbl, self.status_filter == *k)
                                            .on_click(cx.listener(move |v, _, _, cx| { v.status_filter = key.clone(); cx.notify(); }))
                                    })))
                            .when(visible.is_empty(), |p| p.child(card("nginx-sites-empty").py_8().flex().justify_center()
                                .child(Label::new("暂无匹配的站点配置").text_sm().text_color(super::ui_style::muted_c()))))
                            .children(visible.iter().enumerate().map(|(i, s)| {
                                h_flex().id(ElementId::Name(format!("nginx-site-{}", i).into())).gap_3().items_center()
                                    .px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                                    .border_l_4().border_color(color(s.status_color()))
                                    .child(Label::new(if s.enabled { "● 启用" } else { "○ 停用" }).text_xs().text_color(color(s.status_color())))
                                    .child(Label::new(s.name.clone()).text_sm().text_color(super::ui_style::text_c()))
                                    .child(Label::new(format!("server_name: {} · listen: {} · root: {}", s.server_name, s.listen, s.root))
                                        .text_xs().text_color(super::ui_style::muted_c()).flex_1())
                            })),
                    ),
            )
            // 配置文件多行编辑器（带行号 + 路径展示）
            .when(self.editor_open, |p| p.child(
                card("nginx-editor-card").flex().flex_col().gap_2()
                    .child(h_flex().justify_between().items_center()
                        .child(Label::new("配置文件查看与编辑（等宽多行 + 行号）").text_sm().text_color(super::ui_style::text_c()))
                        .child(Label::new(self.config_path.clone()).text_xs().text_color(super::ui_style::muted_c())))
                    .child(h_flex().gap_2().items_start()
                        .child(
                            div().id("nginx-line-numbers").flex().flex_col().px_2().py_2().rounded(px(4.)).bg(color(0x1a2030))
                                .children((1..=18usize).map(|n| Label::new(n.to_string()).text_xs().text_color(super::ui_style::code_muted_c())
                                    .id(ElementId::Name(format!("nginx-ln-{}", n).into())))),
                        )
                        .child(div().flex_1().h(px(300.)).overflow_y_scrollbar().child(Textarea::new(&self.config_editor).h(px(300.)))),
                    )
                    .child(h_flex().gap_2()
                        .child(primary_btn("nginx-save").label("保存到临时路径")
                            .on_click(cx.listener(|v, _, _, cx| v.save_config(cx))))
                        .child(secondary_btn("nginx-editor-close").label("关闭")
                            .on_click(cx.listener(|v, _, _, cx| { v.editor_open = false; cx.notify(); })))),
            ))
            .when(!self.test_output.is_empty(), |p| p.child(
                card("nginx-test-output").flex().flex_col().gap_1()
                    .child(Label::new("预检输出").text_xs().text_color(color(0x5fc8f5)))
                    .child(Label::new(self.test_output.clone()).text_xs().text_color(super::ui_style::text_c())),
            ))
            .when(self.confirm_reload, |p| p.child(
                super::ui_style::modal_overlay(
                    "nginx-reload-overlay",
                    super::ui_style::modal_card("nginx-reload-confirm").w(px(480.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("重载确认").id("nginx-reload-title"),
                            super::ui_style::modal_close_btn("nginx-reload-close")
                                .on_click(cx.listener(|v, _, _, cx| { v.confirm_reload = false; cx.notify(); })),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new("二次确认：重载 Nginx 会将当前配置应用于生产网关。Lite 验证版仅记录 mock/dry-run，绝不执行真实 nginx -s reload 或 systemctl reload nginx；请通过原版 SuperTool 执行真实发布。")
                                .text_sm().text_color(color(0xf59e0b)).id("nginx-reload-msg")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).items_center()
                                .child(secondary_btn("nginx-reload-cancel").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.confirm_reload = false; cx.notify(); })))
                                .child(danger_btn("nginx-reload-yes").label("确认（仅 mock）")
                                    .on_click(cx.listener(|v, _, _, cx| v.reload_mock(cx)))),
                        )),
                ),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
