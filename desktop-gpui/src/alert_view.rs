//! W5 告警页：对齐 AlertView.vue（指标卡 + 服务探测/资源到期/邮件配置/告警记录 4 页签）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w5_state::{
    AlertHistoryRow, AlertResourceRow, AlertServiceRow, AlertStats, acknowledge_history,
    compute_alert_stats, filter_alert_history,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertTab { Services, Resources, Email, History }

pub struct AlertView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    pub tab: AlertTab,
    services: Vec<AlertServiceRow>,
    resources: Vec<AlertResourceRow>,
    history: Vec<AlertHistoryRow>,
    stats: AlertStats,
    search: String,
    search_input: gpui_kit::Entity<InputState>,
    history_level: String,
    only_open: bool,
    status: String,
    // 表单
    form_open: bool,
    form_kind: String, // service / resource
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_host: gpui_kit::Entity<InputState>,
    form_port: gpui_kit::Entity<InputState>,
    form_interval: gpui_kit::Entity<InputState>,
    form_expire: gpui_kit::Entity<InputState>,
    confirm_delete: Option<(String, String)>,
    email_mock_enabled: bool,
}

impl AlertView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let search_input = mk(window, cx, "搜索名称 / 主机 / 分类…");
        cx.subscribe(&search_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.search = this.search_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        Self {
            bridge, window: window.window_handle(), tab: AlertTab::Services,
            services: Vec::new(), resources: Vec::new(), history: Vec::new(), stats: AlertStats::default(),
            search: String::new(), search_input, history_level: String::new(), only_open: false,
            status: "正在加载告警数据…".into(),
            form_open: false, form_kind: String::new(), form_id: String::new(),
            form_name: mk(window, cx, "名称（必填）"), form_host: mk(window, cx, "主机 host"),
            form_port: mk(window, cx, "端口"), form_interval: mk(window, cx, "检查间隔秒"),
            form_expire: mk(window, cx, "到期日 YYYY-MM-DD"),
            confirm_delete: None, email_mock_enabled: false,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            core.db_read(|conn| {
                let _ = conn.execute("CREATE TABLE IF NOT EXISTS lite_alert_ack (id TEXT PRIMARY KEY)", []);
                let read = |sql: &str, f: &dyn Fn(&rusqlite::Row<'_>) -> rusqlite::Result<Value>| -> Result<Vec<Value>, String> {
                    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
                    let rows = stmt.query_map([], f).map_err(|e| e.to_string())?;
                    Ok(rows.filter_map(|r| r.ok()).collect())
                };
                let services = read("SELECT * FROM alert_services ORDER BY name", &|r| Ok(json!({
                    "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "host": r.get::<_, String>(2)?,
                    "port": r.get::<_, i64>(3)?, "checkInterval": r.get::<_, i64>(4)?, "timeoutSeconds": r.get::<_, i64>(5)?,
                    "maxRetries": r.get::<_, i64>(6)?, "enabled": r.get::<_, i64>(7)?,
                    "lastCheckAt": r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    "lastStatus": r.get::<_, Option<i64>>(9)?.unwrap_or(0).to_string(),
                })))?;
                let resources = read("SELECT * FROM alert_resources ORDER BY name", &|r| Ok(json!({
                    "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                    "category": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    "remark": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    "expireAt": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    "alertAdvanceDays": r.get::<_, i64>(5)?, "enabled": r.get::<_, i64>(6)?,
                })))?;
                let history = read("SELECT h.*, EXISTS(SELECT 1 FROM lite_alert_ack a WHERE a.id=h.id) AS ack FROM alert_history h ORDER BY sent_at DESC", &|r| Ok(json!({
                    "id": r.get::<_, String>(0)?, "alertType": r.get::<_, String>(1)?,
                    "refId": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    "refName": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    "message": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    "sentAt": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    "acknowledged": r.get::<_, i64>(6)?,
                })))?;
                Ok((services, resources, history))
            })?
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((svc, res, hist)) => {
                        this.services = svc.iter().map(AlertServiceRow::from_value).collect();
                        this.resources = res.iter().map(AlertResourceRow::from_value).collect();
                        this.history = hist.iter().map(AlertHistoryRow::from_value).collect();
                        this.stats = compute_alert_stats(&this.services, &this.resources, &this.history);
                        this.status = format!("服务 {} · 资源 {} · 告警记录 {}", this.services.len(), this.resources.len(), this.history.len());
                    }
                    Err(e) => this.status = format!("读取告警数据失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    pub fn open_service_form(&mut self, row: Option<AlertServiceRow>, cx: &mut Context<Self>) {
        self.form_kind = "service".into();
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_open = true;
        self.set_input(&self.form_name, row.as_ref().map(|r| r.name.as_str()).unwrap_or(""), cx);
        self.set_input(&self.form_host, row.as_ref().map(|r| r.host.as_str()).unwrap_or("127.0.0.1"), cx);
        let port = row.as_ref().map(|r| r.port.to_string()).unwrap_or_else(|| "8080".into());
        self.set_input(&self.form_port, &port, cx);
        self.set_input(&self.form_interval, "60", cx);
        cx.notify();
    }

    pub fn open_resource_form(&mut self, row: Option<AlertResourceRow>, cx: &mut Context<Self>) {
        self.form_kind = "resource".into();
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_open = true;
        self.set_input(&self.form_name, row.as_ref().map(|r| r.name.as_str()).unwrap_or(""), cx);
        self.set_input(&self.form_expire, row.as_ref().map(|r| r.expire_at.as_str()).unwrap_or(""), cx);
        cx.notify();
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let name = self.form_name.read(cx).value().trim().to_string();
        if name.is_empty() { self.status = "名称不能为空".into(); cx.notify(); return; }
        let id = if self.form_id.is_empty() { format!("a_{}", uuid::Uuid::new_v4().simple()) } else { self.form_id.clone() };
        let kind = self.form_kind.clone();
        let is_edit = !self.form_id.is_empty();
        let host = self.form_host.read(cx).value().trim().to_string();
        let port: i64 = self.form_port.read(cx).value().trim().parse().unwrap_or(80);
        let interval: i64 = self.form_interval.read(cx).value().trim().parse().unwrap_or(60);
        let expire = self.form_expire.read(cx).value().trim().to_string();
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                if kind == "service" {
                    if is_edit {
                        conn.execute("UPDATE alert_services SET name=?2, host=?3, port=?4, check_interval=?5 WHERE id=?1",
                            rusqlite::params![id, name, host, port, interval]).map_err(|e| e.to_string())?;
                    } else {
                        conn.execute("INSERT INTO alert_services (id,name,host,port,check_interval,timeout_seconds,max_retries,enabled,created_at) VALUES (?1,?2,?3,?4,?5,5,3,1,datetime('now'))",
                            rusqlite::params![id, name, host, port, interval]).map_err(|e| e.to_string())?;
                    }
                } else if is_edit {
                    conn.execute("UPDATE alert_resources SET name=?2, expire_at=?3 WHERE id=?1",
                        rusqlite::params![id, name, expire]).map_err(|e| e.to_string())?;
                } else {
                    conn.execute("INSERT INTO alert_resources (id,name,category,remark,expire_at,alert_advance_days,enabled,created_at) VALUES (?1,?2,'','',?3,30,1,datetime('now'))",
                        rusqlite::params![id, name, expire]).map_err(|e| e.to_string())?;
                }
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "告警配置已保存".into(), Err(e) => format!("保存失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_item(&mut self, kind: String, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                let table = if kind == "service" { "alert_services" } else { "alert_resources" };
                conn.execute(&format!("DELETE FROM {} WHERE id=?1", table), rusqlite::params![id]).map_err(|e| e.to_string())?;
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "已删除".into(), Err(e) => format!("删除失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    /// 本地模拟检查（绝不发真实通知/邮件/外链）。
    pub fn manual_check_local(&mut self, cx: &mut Context<Self>) {
        for s in &mut self.services {
            s.last_check_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            if s.last_status.is_empty() { s.last_status = "ok".into(); }
        }
        self.stats = compute_alert_stats(&self.services, &self.resources, &self.history);
        self.status = "本地模拟检查完成（未外发任何探测请求或通知）".into();
        cx.notify();
    }

    pub fn acknowledge(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(h) = self.history.iter_mut().find(|h| h.id == id) {
            if !acknowledge_history(h) { return; }
            let hid = id.clone();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                core.db_write_tx(move |conn| {
                    conn.execute("CREATE TABLE IF NOT EXISTS lite_alert_ack (id TEXT PRIMARY KEY)", []).map_err(|e| e.to_string())?;
                    conn.execute("INSERT OR IGNORE INTO lite_alert_ack (id) VALUES (?1)", rusqlite::params![hid]).map_err(|e| e.to_string())?;
                    Ok(())
                })??;
                Ok(())
            }, move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res { Ok(_) => "告警已确认".into(), Err(e) => format!("标记失败: {}", e) };
                    this.stats.unacknowledged = this.history.iter().filter(|h| !h.acknowledged).count();
                    cx.notify();
                });
            });
        }
    }
}

impl Render for AlertView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let q = self.search.to_lowercase();
        let tab = self.tab;
        let st = self.stats;
        let mut root = v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar();

        root = root
            .child(
                h_flex().id("alert-header").justify_between().items_center()
                    .child(div().id("alert-header-text").flex().flex_col().gap_1()
                        .child(Label::new("监控").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("告警").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("服务探测 / 告警记录 / 规则与通知通道").text_sm().text_color(super::ui_style::muted_c())))
                    .child(primary_btn("alert-manual-check").label("立即检查（本地模拟）")
                        .on_click(cx.listener(|v, _, _, cx| v.manual_check_local(cx)))),
            )
            // 概览指标卡
            .child(
                h_flex().id("alert-kpis").gap_3().flex_wrap()
                    .children([
                        ("服务总数", st.services.to_string(), 0x5fc8f5),
                        ("正常", st.healthy.to_string(), 0x10b981),
                        ("异常", st.unhealthy.to_string(), 0xf87171),
                        ("到期资源", st.resources.to_string(), 0xf59e0b),
                        ("未确认告警", st.unacknowledged.to_string(), 0xa855f7),
                    ].into_iter().enumerate().map(|(i, (lbl, val, c))| {
                        card(ElementId::Name(format!("alert-kpi-{}", i).into())).flex_1().min_w(px(150.)).p_3().flex().flex_col().gap_1()
                            .child(Label::new(lbl).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Label::new(val).text_xl().text_color(color(c)))
                    })),
            )
            // 4 页签
            .child(
                h_flex().id("alert-tabs").gap_2()
                    .children([
                        (AlertTab::Services, "服务探测"), (AlertTab::Resources, "资源到期"),
                        (AlertTab::Email, "邮件配置"), (AlertTab::History, "告警记录"),
                    ].into_iter().enumerate().map(|(i, (t, lbl))| {
                        chip_btn(ElementId::Name(format!("alert-tab-{}", i).into()), lbl, tab == t)
                            .on_click(cx.listener(move |v, _, _, cx| { v.tab = t; cx.notify(); }))
                    })),
            );

        match tab {
            AlertTab::Services => {
                let visible: Vec<AlertServiceRow> = self.services.iter().filter(|s| q.is_empty()
                    || s.name.to_lowercase().contains(&q) || s.host.to_lowercase().contains(&q)).cloned().collect();
                root = root
                    .child(h_flex().gap_2().items_center()
                        .child(primary_btn("alert-add-service").label("+ 新增服务")
                            .on_click(cx.listener(|v, _, _, cx| v.open_service_form(None, cx))))
                        .child(Input::new(&self.search_input).w(px(240.))))
                    .when(visible.is_empty(), |p| p.child(card("alert-svc-empty").py_8().flex().justify_center()
                        .child(Label::new("暂无服务探测项").text_sm().text_color(super::ui_style::muted_c()))))
                    .children(visible.iter().enumerate().map(|(i, s)| {
                        let sid = s.id.clone();
                        let edit = s.clone();
                        let ok = s.last_status.is_empty() || s.last_status == "ok" || s.last_status == "healthy";
                        let row = card(ElementId::Name(format!("alert-svc-row-{}", i).into())).flex().items_center().gap_4()
                            .child(div().id(ElementId::Name(format!("alert-svc-main-{}", i).into())).flex_1().flex().flex_col().gap_1()
                                .child(Label::new(s.name.clone()).text_sm().text_color(super::ui_style::text_c()))
                                .child(Label::new(format!("{}:{} · 间隔 {}s · 超时 {}s · 重试 {}次", s.host, s.port, s.check_interval, s.timeout_seconds, s.max_retries))
                                    .text_xs().text_color(super::ui_style::muted_c()))
                                .child(Label::new(format!("上次检查: {}", s.last_check_at)).text_xs().text_color(super::ui_style::muted_c())))
                            .child(Label::new(if ok { "● 正常" } else { "● 异常" }).text_xs().text_color(color(if ok { 0x10b981 } else { 0xf87171 })))
                            .child(secondary_btn(ElementId::Name(format!("alert-svc-edit-{}", i).into())).xsmall().label("编辑")
                                .on_click(cx.listener(move |v, _, _, cx| v.open_service_form(Some(edit.clone()), cx))))
                            .child(danger_btn(ElementId::Name(format!("alert-svc-del-{}", i).into())).xsmall().label("删除")
                                .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete = Some(("service".into(), sid.clone())))));
                        if self.confirm_delete.as_ref().map(|(k, id)| k == "service" && id == &s.id).unwrap_or(false) {
                            let did = s.id.clone();
                            row.child(h_flex().gap_2().items_center()
                                .child(Label::new("确认删除服务？").text_xs().text_color(color(0xf87171)))
                                .child(danger_btn(ElementId::Name(format!("alert-svc-yes-{}", i).into())).xsmall().label("确认")
                                    .on_click(cx.listener(move |v, _, _, cx| v.delete_item("service".into(), did.clone(), cx))))
                                .child(secondary_btn(ElementId::Name(format!("alert-svc-no-{}", i).into())).xsmall().label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = None))))
                        } else { row }
                    }));
            }
            AlertTab::Resources => {
                let visible: Vec<AlertResourceRow> = self.resources.iter().filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.category.to_lowercase().contains(&q)).cloned().collect();
                root = root
                    .child(h_flex().gap_2().items_center()
                        .child(primary_btn("alert-add-resource").label("+ 新增资源")
                            .on_click(cx.listener(|v, _, _, cx| v.open_resource_form(None, cx))))
                        .child(Input::new(&self.search_input).w(px(240.))))
                    .when(visible.is_empty(), |p| p.child(card("alert-res-empty").py_8().flex().justify_center()
                        .child(Label::new("暂无到期资源").text_sm().text_color(super::ui_style::muted_c()))))
                    .children(visible.iter().enumerate().map(|(i, r)| {
                        let rid = r.id.clone();
                        let edit = r.clone();
                        let row = card(ElementId::Name(format!("alert-res-row-{}", i).into())).flex().items_center().gap_4()
                            .child(div().id(ElementId::Name(format!("alert-res-main-{}", i).into())).flex_1().flex().flex_col().gap_1()
                                .child(Label::new(r.name.clone()).text_sm().text_color(super::ui_style::text_c()))
                                .child(Label::new(format!("分类: {} · 到期: {} · 提前 {} 天 · {}", r.category, r.expire_at, r.alert_advance_days, r.remark))
                                    .text_xs().text_color(super::ui_style::muted_c())))
                            .child(secondary_btn(ElementId::Name(format!("alert-res-edit-{}", i).into())).xsmall().label("编辑")
                                .on_click(cx.listener(move |v, _, _, cx| v.open_resource_form(Some(edit.clone()), cx))))
                            .child(danger_btn(ElementId::Name(format!("alert-res-del-{}", i).into())).xsmall().label("删除")
                                .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete = Some(("resource".into(), rid.clone())))));
                        if self.confirm_delete.as_ref().map(|(k, id)| k == "resource" && id == &r.id).unwrap_or(false) {
                            let did = r.id.clone();
                            row.child(h_flex().gap_2().items_center()
                                .child(Label::new("确认删除资源？").text_xs().text_color(color(0xf87171)))
                                .child(danger_btn(ElementId::Name(format!("alert-res-yes-{}", i).into())).xsmall().label("确认")
                                    .on_click(cx.listener(move |v, _, _, cx| v.delete_item("resource".into(), did.clone(), cx))))
                                .child(secondary_btn(ElementId::Name(format!("alert-res-no-{}", i).into())).xsmall().label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = None))))
                        } else { row }
                    }));
            }
            AlertTab::Email => {
                root = root.child(
                    card("alert-email-card").flex().flex_col().gap_2()
                        .child(Label::new("邮件通知配置（仅展示 / 本地 mock，绝不真实外发）").text_base().text_color(super::ui_style::text_c()))
                        .child(Label::new("Lite 安全红线禁止自动化外发邮件/短信/Webhook/钉钉/飞书；真实通知发送请使用原版 SuperTool。").text_sm().text_color(super::ui_style::muted_c()))
                        .child(h_flex().gap_2().items_center()
                            .child(Label::new("本地 mock 通知开关:").text_xs().text_color(super::ui_style::text_c()))
                            .child(secondary_btn("alert-email-mock").xsmall().label(if self.email_mock_enabled { "已开启（仅记录）" } else { "关闭" })
                                .on_click(cx.listener(|v, _, _, cx| { v.email_mock_enabled = !v.email_mock_enabled; cx.notify(); })))),
                );
            }
            AlertTab::History => {
                let visible = filter_alert_history(&self.history, &self.history_level, &self.search, self.only_open);
                root = root
                    .child(h_flex().id("alert-history-tools").gap_2().flex_wrap().items_center()
                        .children([("", "全部级别"), ("critical", "严重"), ("warning", "警告"), ("info", "信息")]
                            .into_iter().enumerate().map(|(i, (k, lbl))| {
                                let key = k.to_string();
                                chip_btn(ElementId::Name(format!("alert-level-{}", i).into()), lbl, self.history_level == *k)
                                    .on_click(cx.listener(move |v, _, _, cx| { v.history_level = key.clone(); cx.notify(); }))
                            }))
                        .child(chip_btn("alert-only-open", "仅未确认", self.only_open)
                            .on_click(cx.listener(|v, _, _, cx| { v.only_open = !v.only_open; cx.notify(); })))
                        .child(Input::new(&self.search_input).w(px(220.))))
                    .when(visible.is_empty(), |p| p.child(card("alert-hist-empty").py_8().flex().justify_center()
                        .child(Label::new("暂无告警记录").text_sm().text_color(super::ui_style::muted_c()))))
                    .children(visible.iter().enumerate().map(|(i, h)| {
                        let hid = h.id.clone();
                        h_flex().id(ElementId::Name(format!("alert-hist-row-{}", i).into())).gap_3().items_center()
                            .px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                            .border_l_4().border_color(color(h.level_color()))
                            .child(Label::new(h.sent_at.chars().take(19).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Label::new(format!("[{}]", h.alert_type)).text_xs().text_color(color(h.level_color())))
                            .child(Label::new(h.ref_name.clone()).text_xs().text_color(color(0x5fc8f5)))
                            .child(Label::new(h.message.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                            .when(!h.acknowledged, |q| q.child(secondary_btn(ElementId::Name(format!("alert-ack-{}", i).into())).xsmall().label("确认")
                                .on_click(cx.listener(move |v, _, _, cx| v.acknowledge(hid.clone(), cx)))))
                            .when(h.acknowledged, |q| q.child(Label::new("已确认").text_xs().text_color(color(0x10b981))))
                    }));
            }
        }

        if self.form_open {
            root = root.child(
                card("alert-form-card").flex().flex_col().gap_2()
                    .child(Label::new(if self.form_kind == "service" { "新增/编辑服务探测" } else { "新增/编辑到期资源" })
                        .text_base().text_color(super::ui_style::text_c()))
                    .child(Input::new(&self.form_name))
                    .when(self.form_kind == "service", |p| p.child(
                        h_flex().gap_2()
                            .child(Input::new(&self.form_host).w(px(240.)))
                            .child(Input::new(&self.form_port).w(px(100.)))
                            .child(Input::new(&self.form_interval).w(px(120.))),
                    ))
                    .when(self.form_kind == "resource", |p| p.child(Input::new(&self.form_expire).w(px(220.))))
                    .child(h_flex().gap_2()
                        .child(primary_btn("alert-form-save").label("保存").on_click(cx.listener(|v, _, _, cx| v.save_form(cx))))
                        .child(secondary_btn("alert-form-cancel").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })))),
            );
        }
        root.child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
