//! 告警页：对齐 AlertView.vue（指标卡 + 服务探测/资源到期/邮件配置/告警记录 4 页签）。

use super::bridge::CoreBridge;
use super::ui_style::{card, color, secondary_btn};
use super::w5_state::{
    AlertHistoryRow, AlertResourceRow, AlertServiceRow, AlertStats, acknowledge_history,
    compute_alert_stats, filter_alert_history,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertTab { Services, Resources, Email, History }

// ====================================================================
// 完整告警页实现（4 页签 + 指标卡 + 统一居中弹窗）。
// ====================================================================
use std::cell::RefCell;

use chrono::{Local, NaiveDate};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::Disableable;
use gpui_kit::{AnyElement, Entity};
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{
    active_theme, border_c, card_bg, is_light_mode, muted_c as theme_muted_c, page_bg,
    primary_c, primary_hex, surface_alt_c, text_c, tinted,
};
use super::w5_state::{
    ALERT_EMAIL_ENCRYPTIONS, ALERT_HISTORY_LEVELS, ALERT_RESOURCE_CATEGORIES,
    alert_email_required_error, email_encryption_default_port, email_encryption_index,
    filter_alert_resources, filter_alert_services, format_alert_date, format_alert_time,
    group_alert_resources, one_year_later, parse_alert_date,
    resource_category_index, resource_expire_info, resource_remaining_label,
    resource_status_color, resource_status_label, to_date_input_value,
    validate_alert_resource_form, validate_alert_service_form,
};

const COL_INTERVAL: f32 = 72.;
const COL_TIMEOUT: f32 = 64.;
const COL_RETRY: f32 = 76.;
const COL_STATUS: f32 = 92.;
const COL_LAST: f32 = 118.;
const COL_ENABLED: f32 = 88.;
const COL_ACTIONS: f32 = 128.;
const COL_EXPIRE: f32 = 108.;
const COL_ADVANCE: f32 = 92.;
const COL_REMAIN: f32 = 84.;

// -------- 浅色主题对比度修复（仅告警页生效） --------
fn rel_luminance(hex: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((hex >> shift) & 0xff) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (hi, lo) = {
        let la = rel_luminance(a);
        let lb = rel_luminance(b);
        if la >= lb { (la, lb) } else { (lb, la) }
    };
    (hi + 0.05) / (lo + 0.05)
}

fn muted_c() -> gpui_kit::Hsla {
    if is_light_mode() { color(0x475569) } else { theme_muted_c() }
}

fn accent_fg_c() -> gpui_kit::Hsla {
    if !is_light_mode() { return primary_c(); }
    match active_theme().primary {
        0x0ea5e9 => color(0x0369a1),
        0x4f46e5 => color(0x4338ca),
        0xb45309 => color(0x92400e),
        0x0f766e => color(0x0f766e),
        0x65c3c8 => color(0x0f766e),
        _ => primary_c(),
    }
}

fn status_fg(hex: u32) -> gpui_kit::Hsla {
    if !is_light_mode() { return color(hex); }
    match hex {
        0x10b981 => color(0x047857),
        0xf87171 | 0xdc2626 | 0xef4444 => color(0xb91c1c),
        0xf59e0b => color(0xb45309),
        0x5fc8f5 => color(0x0369a1),
        0xa855f7 => color(0x7e22ce),
        0x8b99ad => color(0x475569),
        _ => color(hex),
    }
}

fn best_button_fg(bg_hex: u32) -> gpui_kit::Hsla {
    let white = contrast_ratio(bg_hex, 0xffffff);
    let dark = contrast_ratio(bg_hex, 0x0b1220);
    if white >= dark { color(0xffffff) } else { color(0x0b1220) }
}

fn primary_btn(id: impl Into<ElementId>) -> Button {
    let bg = active_theme().primary;
    Button::new(id).primary().text_color(best_button_fg(bg))
}

fn danger_btn(id: impl Into<ElementId>) -> Button {
    let btn = Button::new(id).outline().danger();
    if is_light_mode() { btn.text_color(color(0x991b1b)) } else { btn }
}

#[derive(Clone, Debug)]
enum AlertDemoAction {
    EditServiceFirst,
    DeleteServiceFirst,
    EditResourceFirst,
    DeleteResourceFirst,
}

pub struct AlertView {
    bridge: CoreBridge,
    pub tab: AlertTab,
    services: Vec<AlertServiceRow>,
    resources: Vec<AlertResourceRow>,
    history: Vec<AlertHistoryRow>,
    stats: AlertStats,
    status: String,
    loading: bool,
    checking: bool,

    // 搜索
    service_search: String,
    service_search_input: Entity<InputState>,
    resource_search: String,
    resource_search_input: Entity<InputState>,
    history_search: String,
    history_search_input: Entity<InputState>,

    // 历史筛选（标准下拉 + 仅未确认）
    history_level: String,
    only_open: bool,
    d_history_level: Dropdown,

    // 新增/编辑居中弹窗（service / resource 共用）
    form_open: bool,
    form_kind: String,
    form_id: String,
    form_error: String,
    form_saving: bool,
    f_name: Entity<InputState>,
    f_host: Entity<InputState>,
    f_port: Entity<InputState>,
    f_interval: Entity<InputState>,
    f_timeout: Entity<InputState>,
    f_retry: Entity<InputState>,
    form_enabled: bool,
    form_category: String,
    f_category_custom: Entity<InputState>,
    f_remark: Entity<InputState>,
    f_expire: Entity<InputState>,
    f_advance: Entity<InputState>,
    d_res_category: Dropdown,
    needs_res_category_sync: bool,

    // 删除居中确认
    confirm_delete: Option<(String, String)>,

    // 邮件配置（仅本地保存 / 本地校验，不连接 SMTP、不外发）
    email_saving: bool,
    email_feedback: String,
    email_feedback_ok: bool,
    email_host: Entity<InputState>,
    email_port: Entity<InputState>,
    email_user: Entity<InputState>,
    email_password: Entity<InputState>,
    email_from: Entity<InputState>,
    email_to: Entity<InputState>,
    email_encryption: String,
    d_email_encryption: Dropdown,
    needs_email_encryption_sync: bool,

    pending_inputs: RefCell<Vec<(Entity<InputState>, String)>>,
    demo_action: Option<AlertDemoAction>,
    loaded_once: bool,
    reload_status: Option<String>,
}

impl AlertView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let service_search_input = mk(window, cx, "搜索名称/主机…");
        let resource_search_input = mk(window, cx, "搜索名称/分类…");
        let history_search_input = mk(window, cx, "搜索对象/消息…");
        cx.subscribe(&service_search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.service_search = this.service_search_input.read(cx).value().to_string();
                cx.notify();
            }
        }).detach();
        cx.subscribe(&resource_search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.resource_search = this.resource_search_input.read(cx).value().to_string();
                cx.notify();
            }
        }).detach();
        cx.subscribe(&history_search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.history_search = this.history_search_input.read(cx).value().to_string();
                cx.notify();
            }
        }).detach();

        let d_history_level = Dropdown::new(
            ALERT_HISTORY_LEVELS.iter().map(|(_, l)| l.to_string()).collect(),
            Some(0), window, cx,
        );
        bind_history_level(&d_history_level, cx);

        let f_name = mk(window, cx, "名称（必填）");
        let f_host = mk(window, cx, "IP 或域名");
        let f_port = mk(window, cx, "端口");
        let f_interval = mk(window, cx, "检查间隔(秒)");
        let f_timeout = mk(window, cx, "超时(秒)");
        let f_retry = mk(window, cx, "重试次数");
        let f_category_custom = mk(window, cx, "输入分类");
        let f_remark = mk(window, cx, "可选备注信息");
        let f_expire = mk(window, cx, "YYYY-MM-DD");
        let f_advance = mk(window, cx, "提前告警天数");

        let d_res_category = Dropdown::new(
            ALERT_RESOURCE_CATEGORIES.iter().map(|s| s.to_string()).collect(),
            Some(0), window, cx,
        );
        bind_res_category(&d_res_category, cx);

        let email_host = mk(window, cx, "smtp.example.com");
        let email_port = mk(window, cx, "465");
        let email_user = mk(window, cx, "用户名");
        let email_password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("SMTP 密码"));
        let email_from = mk(window, cx, "alert@example.com");
        let email_to = mk(window, cx, "admin@example.com, admin2@example.com");
        let d_email_encryption = Dropdown::new(
            ALERT_EMAIL_ENCRYPTIONS.iter().map(|(_, l)| l.to_string()).collect(),
            Some(0), window, cx,
        );
        bind_email_encryption(&d_email_encryption, cx);

        let pending_inputs = RefCell::new(vec![(email_port.clone(), "465".to_string())]);
        Self {
            bridge, tab: AlertTab::Services,
            services: Vec::new(), resources: Vec::new(), history: Vec::new(),
            stats: AlertStats::default(),
            status: "正在加载告警数据…".into(),
            loading: false, checking: false,
            service_search: String::new(), service_search_input,
            resource_search: String::new(), resource_search_input,
            history_search: String::new(), history_search_input,
            history_level: String::new(), only_open: false, d_history_level,
            form_open: false, form_kind: String::new(), form_id: String::new(),
            form_error: String::new(), form_saving: false,
            f_name, f_host, f_port, f_interval, f_timeout, f_retry,
            form_enabled: true,
            form_category: String::new(), f_category_custom, f_remark, f_expire, f_advance,
            d_res_category, needs_res_category_sync: false,
            confirm_delete: None,
            email_saving: false, email_feedback: String::new(), email_feedback_ok: false,
            email_host, email_port, email_user, email_password, email_from, email_to,
            email_encryption: "ssl".into(), d_email_encryption, needs_email_encryption_sync: false,
            pending_inputs, demo_action: None, loaded_once: false, reload_status: None,
        }
    }

    fn queue_input(&self, input: &Entity<InputState>, value: &str) {
        self.pending_inputs.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_res_category_sync {
            let dd = Dropdown::new(
                ALERT_RESOURCE_CATEGORIES.iter().map(|s| s.to_string()).collect(),
                Some(resource_category_index(&self.form_category)),
                window, cx,
            );
            bind_res_category(&dd, cx);
            self.d_res_category = dd;
            self.needs_res_category_sync = false;
        }
        if self.needs_email_encryption_sync {
            let dd = Dropdown::new(
                ALERT_EMAIL_ENCRYPTIONS.iter().map(|(_, l)| l.to_string()).collect(),
                Some(email_encryption_index(&self.email_encryption)),
                window, cx,
            );
            bind_email_encryption(&dd, cx);
            self.d_email_encryption = dd;
            self.needs_email_encryption_sync = false;
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            core.db_read(|conn| {
                let _ = conn.execute("CREATE TABLE IF NOT EXISTS lite_alert_ack (id TEXT PRIMARY KEY)", []);
                let read = |sql: &str, f: &dyn Fn(&rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value>|
                    -> Result<Vec<serde_json::Value>, String> {
                    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
                    let rows = stmt.query_map([], f).map_err(|e| e.to_string())?;
                    Ok(rows.filter_map(|r| r.ok()).collect())
                };
                let services = read(
                    "SELECT id, name, host, port, check_interval, timeout_seconds, max_retries, enabled, last_check_at, last_status FROM alert_services ORDER BY name",
                    &|r| Ok(json!({
                        "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "host": r.get::<_, String>(2)?,
                        "port": r.get::<_, i64>(3)?, "checkInterval": r.get::<_, i64>(4)?,
                        "timeoutSeconds": r.get::<_, i64>(5)?, "maxRetries": r.get::<_, i64>(6)?,
                        "enabled": r.get::<_, i64>(7)?,
                        "lastCheckAt": r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                        "lastStatus": r.get::<_, Option<i64>>(9)?,
                    })),
                )?;
                let resources = read(
                    "SELECT id, name, category, remark, expire_at, alert_advance_days, enabled FROM alert_resources ORDER BY name",
                    &|r| Ok(json!({
                        "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                        "category": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        "remark": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        "expireAt": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        "alertAdvanceDays": r.get::<_, i64>(5)?,
                        "enabled": r.get::<_, i64>(6)?,
                    })),
                )?;
                let history = read(
                    "SELECT h.id, h.type, h.ref_id, h.ref_name, h.message, h.sent_at, \
                     EXISTS(SELECT 1 FROM lite_alert_ack a WHERE a.id = h.id) AS ack \
                     FROM alert_history h ORDER BY sent_at DESC LIMIT 100",
                    &|r| Ok(json!({
                        "id": r.get::<_, String>(0)?, "alertType": r.get::<_, String>(1)?,
                        "refId": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        "refName": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        "message": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        "sentAt": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        "acknowledged": r.get::<_, i64>(6)?,
                    })),
                )?;
                let email = conn.query_row(
                    "SELECT smtp_host, smtp_port, smtp_username, smtp_password, smtp_encryption, from_email, to_email \
                     FROM alert_email_config WHERE id = 1",
                    [],
                    |r| Ok(json!({
                        "smtpHost": r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        "smtpPort": r.get::<_, i64>(1)?,
                        "smtpUsername": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        "smtpPassword": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        "smtpEncryption": r.get::<_, Option<String>>(4)?.unwrap_or_else(|| "ssl".to_string()),
                        "fromEmail": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        "toEmail": r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    })),
                ).ok();
                Ok((services, resources, history, email))
            })?
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.loading = false;
                match res {
                    Ok((svc, res, hist, email)) => {
                        this.services = svc.iter().map(AlertServiceRow::from_value).collect();
                        this.resources = res.iter().map(AlertResourceRow::from_value).collect();
                        this.history = hist.iter().map(AlertHistoryRow::from_value).collect();
                        this.stats = compute_alert_stats(&this.services, &this.resources, &this.history);
                        if let Some(e) = email {
                            let host = e.get("smtpHost").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let port = e.get("smtpPort").and_then(|v| v.as_i64()).unwrap_or(465).to_string();
                            let user = e.get("smtpUsername").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let pass = e.get("smtpPassword").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let from = e.get("fromEmail").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let to = e.get("toEmail").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let enc = e.get("smtpEncryption").and_then(|v| v.as_str()).unwrap_or("ssl").to_string();
                            let inputs = [
                                (this.email_host.clone(), host),
                                (this.email_port.clone(), port),
                                (this.email_user.clone(), user),
                                (this.email_password.clone(), pass),
                                (this.email_from.clone(), from),
                                (this.email_to.clone(), to),
                            ];
                            for (inp, val) in inputs { this.queue_input(&inp, &val); }
                            this.email_encryption = enc;
                            this.needs_email_encryption_sync = true;
                        }
                        this.status = this.reload_status.take().unwrap_or_else(|| format!(
                            "服务 {} · 资源 {} · 告警记录 {}",
                            this.services.len(), this.resources.len(), this.history.len()
                        ));
                        if let Some(action) = this.demo_action.take() {
                            match action {
                                AlertDemoAction::EditServiceFirst => {
                                    let row = this.services.first().cloned();
                                    this.open_service_form(row, cx);
                                }
                                AlertDemoAction::DeleteServiceFirst => {
                                    if let Some(row) = this.services.first().cloned() {
                                        this.confirm_delete = Some(("service".into(), row.id));
                                    }
                                }
                                AlertDemoAction::EditResourceFirst => {
                                    let row = this.resources.first().cloned();
                                    this.open_resource_form(row, cx);
                                }
                                AlertDemoAction::DeleteResourceFirst => {
                                    if let Some(row) = this.resources.first().cloned() {
                                        this.confirm_delete = Some(("resource".into(), row.id));
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        this.reload_status = None;
                        this.status = format!("读取告警数据失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn open_service_form(&mut self, row: Option<AlertServiceRow>, cx: &mut Context<Self>) {
        self.form_kind = "service".into();
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_error.clear();
        self.form_saving = false;
        self.form_enabled = row.as_ref().map(|r| r.enabled).unwrap_or(true);
        self.form_open = true;
        self.confirm_delete = None;
        let name = row.as_ref().map(|r| r.name.clone()).unwrap_or_default();
        let host = row.as_ref().map(|r| r.host.clone()).unwrap_or_default();
        let port = row.as_ref().map(|r| r.port).unwrap_or(80).to_string();
        let interval = row.as_ref().map(|r| r.check_interval).unwrap_or(60).to_string();
        let timeout = row.as_ref().map(|r| r.timeout_seconds).unwrap_or(5).to_string();
        let retry = row.as_ref().map(|r| r.max_retries).unwrap_or(3).to_string();
        let inputs = [
            (self.f_name.clone(), name), (self.f_host.clone(), host), (self.f_port.clone(), port),
            (self.f_interval.clone(), interval), (self.f_timeout.clone(), timeout), (self.f_retry.clone(), retry),
        ];
        for (inp, val) in inputs { self.queue_input(&inp, &val); }
        cx.notify();
    }

    pub fn open_resource_form(&mut self, row: Option<AlertResourceRow>, cx: &mut Context<Self>) {
        self.form_kind = "resource".into();
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_error.clear();
        self.form_saving = false;
        self.form_enabled = row.as_ref().map(|r| r.enabled).unwrap_or(true);
        self.form_open = true;
        self.confirm_delete = None;
        let name = row.as_ref().map(|r| r.name.clone()).unwrap_or_default();
        let cat = row.as_ref().map(|r| r.category.clone()).unwrap_or_default();
        let (form_cat, custom) = if cat.trim().is_empty() {
            (String::new(), String::new())
        } else if ALERT_RESOURCE_CATEGORIES[1..=6].contains(&cat.trim()) {
            (cat.clone(), String::new())
        } else {
            ("__custom__".to_string(), cat.clone())
        };
        self.form_category = form_cat;
        self.needs_res_category_sync = true;
        let remark = row.as_ref().map(|r| r.remark.clone()).unwrap_or_default();
        let expire = if row.is_some() {
            // 编辑回显：原值无到期时间时保持为空，不能偷偷补成一年后
            row.as_ref().map(|r| to_date_input_value(&r.expire_at)).unwrap_or_default()
        } else {
            let today = Local::now().date_naive();
            one_year_later(today).format("%Y-%m-%d").to_string()
        };
        let advance = row.as_ref().map(|r| r.alert_advance_days).unwrap_or(30).to_string();
        let inputs = [
            (self.f_name.clone(), name), (self.f_category_custom.clone(), custom),
            (self.f_remark.clone(), remark), (self.f_expire.clone(), expire),
            (self.f_advance.clone(), advance),
        ];
        for (inp, val) in inputs { self.queue_input(&inp, &val); }
        cx.notify();
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form_open = false;
        self.form_saving = false;
        self.form_error.clear();
        cx.notify();
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        if self.form_saving { return; }
        let kind = self.form_kind.clone();
        let is_edit = !self.form_id.is_empty();
        let id = if is_edit { self.form_id.clone() } else { format!("a_{}", uuid::Uuid::new_v4().simple()) };
        let name = self.f_name.read(cx).value().trim().to_string();

        if kind == "service" {
            let host = self.f_host.read(cx).value().trim().to_string();
            let port: i64 = self.f_port.read(cx).value().trim().parse().unwrap_or(0);
            let interval: i64 = self.f_interval.read(cx).value().trim().parse().unwrap_or(0);
            let timeout: i64 = self.f_timeout.read(cx).value().trim().parse().unwrap_or(0);
            let retry: i64 = self.f_retry.read(cx).value().trim().parse().unwrap_or(0);
            if let Err(msg) = validate_alert_service_form(&name, &host, port, interval, timeout, retry) {
                self.form_error = msg.to_string();
                self.status = msg.to_string();
                cx.notify();
                return;
            }
            let enabled = self.form_enabled;
            self.form_saving = true;
            self.form_error.clear();
            cx.notify();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                core.db_write_tx(move |conn| {
                    if is_edit {
                        conn.execute(
                            "UPDATE alert_services SET name=?2, host=?3, port=?4, check_interval=?5, timeout_seconds=?6, max_retries=?7, enabled=?8 WHERE id=?1",
                            rusqlite::params![id, name, host, port, interval, timeout, retry, if enabled { 1 } else { 0 }],
                        ).map(|_| ()).map_err(|e| e.to_string())?;
                    } else {
                        conn.execute(
                            "INSERT INTO alert_services (id, name, host, port, check_interval, timeout_seconds, max_retries, enabled, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,datetime('now'))",
                            rusqlite::params![id, name, host, port, interval, timeout, retry, if enabled { 1 } else { 0 }],
                        ).map(|_| ()).map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })??;
                Ok(())
            }, move |res, app| {
                handle.update(app, |this, cx| {
                    this.form_saving = false;
                    match res {
                        Ok(_) => {
                            let edit = is_edit;
                            this.form_open = false;
                            this.reload_status = Some(if edit { "服务已更新".into() } else { "服务已添加".into() });
                            this.status = this.reload_status.clone().unwrap_or_default();
                            this.reload(cx);
                        }
                        Err(e) => {
                            this.form_error = format!("保存失败: {}", e);
                            this.status = format!("保存失败: {}", e);
                            cx.notify();
                        }
                    }
                });
            });
        } else {
            if let Err(msg) = validate_alert_resource_form(&name) {
                self.form_error = msg.to_string();
                self.status = msg.to_string();
                cx.notify();
                return;
            }
            let advance: i64 = self.f_advance.read(cx).value().trim().parse().unwrap_or(0);
            if !(1..=365).contains(&advance) {
                let msg = "提前告警天数需为 1–365 的整数";
                self.form_error = msg.to_string();
                self.status = msg.to_string();
                cx.notify();
                return;
            }
            let expire_input = self.f_expire.read(cx).value().trim().to_string();
            let expire: Option<String> = if expire_input.is_empty() {
                None
            } else {
                let Some(d) = parse_alert_date(&expire_input) else {
                    let msg = "到期时间格式应为 YYYY-MM-DD";
                    self.form_error = msg.to_string();
                    self.status = msg.to_string();
                    cx.notify();
                    return;
                };
                Some(local_midnight_rfc3339(d))
            };
            let category = if self.form_category == "__custom__" {
                let c = self.f_category_custom.read(cx).value().trim().to_string();
                if c.is_empty() { "其他".to_string() } else { c }
            } else if self.form_category.trim().is_empty() {
                "其他".to_string()
            } else {
                self.form_category.clone()
            };
            let remark_raw = self.f_remark.read(cx).value().trim().to_string();
            let remark: Option<String> = if remark_raw.is_empty() { None } else { Some(remark_raw) };
            let enabled = self.form_enabled;
            self.form_saving = true;
            self.form_error.clear();
            cx.notify();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                core.db_write_tx(move |conn| {
                    if is_edit {
                        conn.execute(
                            "UPDATE alert_resources SET name=?2, category=?3, remark=?4, expire_at=?5, alert_advance_days=?6, enabled=?7 WHERE id=?1",
                            rusqlite::params![id, name, category, remark, expire, advance, if enabled { 1 } else { 0 }],
                        ).map(|_| ()).map_err(|e| e.to_string())?;
                    } else {
                        conn.execute(
                            "INSERT INTO alert_resources (id, name, category, remark, expire_at, alert_advance_days, enabled, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,datetime('now'))",
                            rusqlite::params![id, name, category, remark, expire, advance, if enabled { 1 } else { 0 }],
                        ).map(|_| ()).map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })??;
                Ok(())
            }, move |res, app| {
                handle.update(app, |this, cx| {
                    this.form_saving = false;
                    match res {
                        Ok(_) => {
                            let edit = is_edit;
                            this.form_open = false;
                            this.reload_status = Some(if edit { "资源已更新".into() } else { "资源已添加".into() });
                            this.status = this.reload_status.clone().unwrap_or_default();
                            this.reload(cx);
                        }
                        Err(e) => {
                            this.form_error = format!("保存失败: {}", e);
                            this.status = format!("保存失败: {}", e);
                            cx.notify();
                        }
                    }
                });
            });
        }
    }

    pub fn delete_item(&mut self, kind: String, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let ok_msg = if kind == "service" { "服务已删除" } else { "资源已删除" };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                let table = if kind == "service" { "alert_services" } else { "alert_resources" };
                conn.execute(&format!("DELETE FROM {} WHERE id=?1", table), rusqlite::params![id])
                    .map(|_| ()).map_err(|e| e.to_string())?;
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.reload_status = Some(match res {
                    Ok(_) => ok_msg.to_string(),
                    Err(e) => format!("删除失败: {}", e),
                });
                this.status = this.reload_status.clone().unwrap_or_default();
                this.reload(cx);
            });
        });
    }

    fn toggle_service_enabled(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        if let Some(s) = self.services.iter_mut().find(|s| s.id == id) { s.enabled = enabled; }
        self.stats = compute_alert_stats(&self.services, &self.resources, &self.history);
        self.status = if enabled { "服务已启用".into() } else { "服务已停用".into() };
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                conn.execute("UPDATE alert_services SET enabled=?2 WHERE id=?1",
                    rusqlite::params![id, if enabled { 1 } else { 0 }]).map(|_| ()).map_err(|e| e.to_string())?;
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Err(e) = res {
                    this.reload_status = Some(format!("启停更新失败: {}", e));
                    this.status = this.reload_status.clone().unwrap_or_default();
                    this.reload(cx);
                }
            });
        });
    }

    fn toggle_resource_enabled(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        if let Some(r) = self.resources.iter_mut().find(|r| r.id == id) { r.enabled = enabled; }
        self.stats = compute_alert_stats(&self.services, &self.resources, &self.history);
        self.status = if enabled { "资源已启用".into() } else { "资源已停用".into() };
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                conn.execute("UPDATE alert_resources SET enabled=?2 WHERE id=?1",
                    rusqlite::params![id, if enabled { 1 } else { 0 }]).map(|_| ()).map_err(|e| e.to_string())?;
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Err(e) = res {
                    this.reload_status = Some(format!("启停更新失败: {}", e));
                    this.status = this.reload_status.clone().unwrap_or_default();
                    this.reload(cx);
                }
            });
        });
    }

    /// 本地模拟检查：Lite 安全模式绝不发起真实 TCP/外部网络探测、不外发通知，
    /// 也不伪造成功或把未检测服务写成「正常」；仅本地校验已启用服务的配置字段完整性。
    pub fn manual_check_local(&mut self, cx: &mut Context<Self>) {
        if self.checking { return; }
        let enabled: Vec<&AlertServiceRow> = self.services.iter().filter(|s| s.enabled).collect();
        let enabled_count = enabled.len();
        let invalid_count = enabled.iter().filter(|s| {
            validate_alert_service_form(
                &s.name, &s.host, s.port, s.check_interval, s.timeout_seconds, s.max_retries,
            ).is_err()
        }).count();
        self.status = if enabled_count == 0 {
            "本地模拟检查完成：当前没有启用的服务；Lite 安全模式不发起真实网络探测，未修改任何服务状态".into()
        } else if invalid_count > 0 {
            format!(
                "本地模拟检查完成：已校验 {} 项启用服务的配置，其中 {} 项字段异常（Lite 安全模式，未发起真实网络探测，不改变服务健康状态与上次检查时间）",
                enabled_count, invalid_count
            )
        } else {
            format!(
                "本地模拟检查完成：已校验 {} 项启用服务的配置（Lite 安全模式，未发起真实网络探测，不改变服务健康状态与上次检查时间）",
                enabled_count
            )
        };
        cx.notify();
    }

    pub fn acknowledge(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(pos) = self.history.iter().position(|h| h.id == id) else { return; };
        if !acknowledge_history(&mut self.history[pos]) { return; }
        self.stats = compute_alert_stats(&self.services, &self.resources, &self.history);
        self.status = "告警已确认".into();
        cx.notify();
        let hid = id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                conn.execute("CREATE TABLE IF NOT EXISTS lite_alert_ack (id TEXT PRIMARY KEY)", [])
                    .map_err(|e| e.to_string())?;
                conn.execute("INSERT OR IGNORE INTO lite_alert_ack (id) VALUES (?1)", rusqlite::params![hid])
                    .map(|_| ()).map_err(|e| e.to_string())?;
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Err(e) = res {
                    if let Some(h) = this.history.iter_mut().find(|h| h.id == id) { h.acknowledged = false; }
                    this.stats = compute_alert_stats(&this.services, &this.resources, &this.history);
                    this.status = format!("标记失败: {}", e);
                    cx.notify();
                }
            });
        });
    }

    fn email_test_local(&mut self, cx: &mut Context<Self>) {
        let host = self.email_host.read(cx).value().trim().to_string();
        let from = self.email_from.read(cx).value().trim().to_string();
        let to = self.email_to.read(cx).value().trim().to_string();
        if let Some(msg) = alert_email_required_error(&host, &from, &to) {
            self.email_feedback = msg.to_string();
            self.email_feedback_ok = false;
            self.status = msg.to_string();
            cx.notify();
            return;
        }
        let port: i64 = self.email_port.read(cx).value().trim().parse().unwrap_or(0);
        if !(1..=65535).contains(&port) {
            self.email_feedback = "端口需为 1–65535 的整数".into();
            self.email_feedback_ok = false;
            self.status = self.email_feedback.clone();
            cx.notify();
            return;
        }
        self.email_feedback = "本地模拟校验通过：必填字段与端口格式完整（Lite 安全模式，仅本地校验，不连接 SMTP、不发送真实邮件）".into();
        self.email_feedback_ok = true;
        self.status = "邮件配置本地校验通过（仅本地校验，未连接 SMTP、未外发任何邮件）".into();
        cx.notify();
    }

    fn save_email_config(&mut self, cx: &mut Context<Self>) {
        if self.email_saving { return; }
        let host = self.email_host.read(cx).value().trim().to_string();
        let from = self.email_from.read(cx).value().trim().to_string();
        let to = self.email_to.read(cx).value().trim().to_string();
        if let Some(msg) = alert_email_required_error(&host, &from, &to) {
            self.email_feedback = msg.to_string();
            self.email_feedback_ok = false;
            self.status = msg.to_string();
            cx.notify();
            return;
        }
        let port: i64 = self.email_port.read(cx).value().trim().parse().unwrap_or(0);
        if !(1..=65535).contains(&port) {
            self.email_feedback = "端口需为 1–65535 的整数".into();
            self.email_feedback_ok = false;
            self.status = self.email_feedback.clone();
            cx.notify();
            return;
        }
        let user = self.email_user.read(cx).value().trim().to_string();
        let password = self.email_password.read(cx).value().to_string();
        let enc = self.email_encryption.clone();
        self.email_saving = true;
        self.email_feedback.clear();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_alert::save_email_config_core(
                &core,
                Some(host), port, Some(user), Some(password),
                Some(from), Some(to), enc,
            ).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.email_saving = false;
                match res {
                    Ok(_) => {
                        this.email_feedback = "邮件配置已保存到隔离库（Lite 不发送真实邮件）".into();
                        this.email_feedback_ok = true;
                        this.status = "邮件配置已保存".into();
                    }
                    Err(e) => {
                        this.email_feedback = format!("保存失败: {}", e);
                        this.email_feedback_ok = false;
                        this.status = format!("保存失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn demo_open_service_form(&mut self, cx: &mut Context<Self>) {
        self.tab = AlertTab::Services;
        self.open_service_form(None, cx);
    }

    pub fn demo_open_resource_form(&mut self, cx: &mut Context<Self>) {
        self.tab = AlertTab::Resources;
        self.open_resource_form(None, cx);
    }

    pub fn demo_open_edit_service_first(&mut self, cx: &mut Context<Self>) {
        self.tab = AlertTab::Services;
        self.demo_action = Some(AlertDemoAction::EditServiceFirst);
        self.reload(cx);
    }

    pub fn demo_open_delete_service_first(&mut self, cx: &mut Context<Self>) {
        self.tab = AlertTab::Services;
        self.demo_action = Some(AlertDemoAction::DeleteServiceFirst);
        self.reload(cx);
    }

    pub fn demo_open_edit_resource_first(&mut self, cx: &mut Context<Self>) {
        self.tab = AlertTab::Resources;
        self.demo_action = Some(AlertDemoAction::EditResourceFirst);
        self.reload(cx);
    }

    pub fn demo_open_delete_resource_first(&mut self, cx: &mut Context<Self>) {
        self.tab = AlertTab::Resources;
        self.demo_action = Some(AlertDemoAction::DeleteResourceFirst);
        self.reload(cx);
    }

    fn render_form_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().clone();
        let is_service = self.form_kind == "service";
        let is_edit = !self.form_id.is_empty();
        let title = if is_edit {
            if is_service { "编辑服务" } else { "编辑资源" }
        } else if is_service {
            "新增服务"
        } else {
            "新增资源"
        };
        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_save = this.clone();

        let header = h_flex()
            .w_full().justify_between().items_center()
            .px(px(20.)).py(px(16.))
            .border_b_1().border_color(border_c())
            .child(Label::new(title).text_lg().text_color(text_c()).id("alert-form-title"))
            .child(Button::new("alert-form-close").ghost().xsmall().label("×")
                .on_click(move |_, _, app| {
                    let _ = h_close.update(app, |v, cx| v.close_form(cx));
                }));

        let mut body = v_flex().id("alert-form-body").w_full().flex().flex_col().gap(px(12.))
            .px(px(20.)).py(px(18.)).max_h(px(540.)).overflow_y_scrollbar();
        if is_service {
            body = body
                .child(form_field("名称 *", Input::new(&self.f_name).id("alert-form-name").w_full()))
                .child(form_field("主机 *", Input::new(&self.f_host).id("alert-form-host").w_full()))
                .child(form_field("端口 *", Input::new(&self.f_port).id("alert-form-port").w_full()))
                .child(
                    h_flex().w_full().gap_3().items_start()
                        .child(div().flex_1().child(form_field("检查间隔(秒)", Input::new(&self.f_interval).id("alert-form-interval").w_full())))
                        .child(div().flex_1().child(form_field("超时(秒)", Input::new(&self.f_timeout).id("alert-form-timeout").w_full())))
                        .child(div().flex_1().child(form_field("重试次数", Input::new(&self.f_retry).id("alert-form-retry").w_full()))),
                );
            let h_enabled = this.clone();
            body = body.child(
                h_flex().gap_2().items_center()
                    .child(Switch::new("alert-form-enabled").checked(self.form_enabled)
                        .on_click(move |checked, _, app| {
                            let c = *checked;
                            let _ = h_enabled.update(app, |v, cx| { v.form_enabled = c; cx.notify(); });
                        }))
                    .child(Label::new("启用").text_sm().text_color(text_c())),
            );
        } else {
            body = body
                .child(form_field("名称 *", Input::new(&self.f_name).id("alert-form-name").w_full()))
                .child(
                    v_flex().gap(px(6.))
                        .child(Label::new("分类").text_xs().text_color(muted_c()).id("alert-form-category-label"))
                        .child(
                            h_flex().w_full().gap_2().items_center()
                                .child(self.d_res_category.element("alert-form-category", 300.))
                                .when(self.form_category == "__custom__", |p| {
                                    p.child(Input::new(&self.f_category_custom).id("alert-form-category-custom").w(px(170.)))
                                }),
                        ),
                )
                .child(form_field("备注", Input::new(&self.f_remark).id("alert-form-remark").w_full()))
                .child(
                    h_flex().w_full().gap_3().items_start()
                        .child(div().flex_1().child(form_field("到期时间", Input::new(&self.f_expire).id("alert-form-expire").w_full())))
                        .child(div().flex_1().child(form_field("提前告警天数", Input::new(&self.f_advance).id("alert-form-advance").w_full()))),
                );
            let h_enabled = this.clone();
            body = body.child(
                h_flex().gap_2().items_center()
                    .child(Switch::new("alert-form-enabled").checked(self.form_enabled)
                        .on_click(move |checked, _, app| {
                            let c = *checked;
                            let _ = h_enabled.update(app, |v, cx| { v.form_enabled = c; cx.notify(); });
                        }))
                    .child(Label::new("启用").text_sm().text_color(text_c())),
            );
        }
        if !self.form_error.is_empty() {
            body = body.child(Label::new(self.form_error.clone()).text_xs().text_color(status_fg(0xf87171)).id("alert-form-error"));
        }

        let footer = h_flex()
            .w_full().justify_end().items_center().gap(px(10.))
            .px(px(20.)).py(px(14.))
            .border_t_1().border_color(border_c())
            .child(secondary_btn("alert-form-cancel").label("取消")
                .on_click(move |_, _, app| {
                    let _ = h_cancel.update(app, |v, cx| v.close_form(cx));
                }))
            .child(primary_btn("alert-form-save")
                .label(if self.form_saving { "保存中…" } else { "保存" })
                .disabled(self.form_saving)
                .on_click(move |_, _, app| {
                    let _ = h_save.update(app, |v, cx| v.save_form(cx));
                }));

        let dialog = card("alert-form-card").w(px(520.)).p_0().flex().flex_col()
            .max_h(px(720.)).overflow_hidden()
            .child(header).child(body).child(footer);
        let _ = cx;
        div()
            .id("alert-form-overlay")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(tinted(0x000000, 0.50))
            .occlude()
            .child(dialog)
            .into_any_element()
    }

    fn render_delete_modal(&self, kind: &str, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().clone();
        let (name, kind_label) = if kind == "service" {
            (self.services.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_else(|| "此服务".into()), "服务")
        } else {
            (self.resources.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_else(|| "此资源".into()), "资源")
        };
        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_confirm = this.clone();
        let kind_s = kind.to_string();
        let id_s = id.to_string();
        let header = h_flex().w_full().justify_between().items_center()
            .px(px(20.)).py(px(16.)).border_b_1().border_color(border_c())
            .child(Label::new("确认删除").text_lg().text_color(text_c()).id("alert-del-title"))
            .child(Button::new("alert-del-close").ghost().xsmall().label("×")
                .on_click(move |_, _, app| {
                    let _ = h_close.update(app, |v, cx| { v.confirm_delete = None; cx.notify(); });
                }));
        let body = v_flex().px(px(20.)).py(px(18.)).gap_2()
            .child(Label::new(format!("确定要删除{}「{}」吗？此操作不可撤销。", kind_label, name))
                .text_sm().text_color(text_c()).id("alert-del-message"));
        let footer = h_flex().w_full().justify_end().items_center().gap(px(10.))
            .px(px(20.)).py(px(14.)).border_t_1().border_color(border_c())
            .child(secondary_btn("alert-del-cancel").label("取消")
                .on_click(move |_, _, app| {
                    let _ = h_cancel.update(app, |v, cx| { v.confirm_delete = None; cx.notify(); });
                }))
            .child(danger_btn("alert-del-confirm").label("确认删除")
                .on_click(move |_, _, app| {
                    let k = kind_s.clone();
                    let i = id_s.clone();
                    let _ = h_confirm.update(app, |v, cx| v.delete_item(k, i, cx));
                }));
        let dialog = card("alert-del-modal").w(px(400.)).p_0().flex().flex_col()
            .child(header).child(body).child(footer);
        div()
            .id("alert-del-overlay")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(tinted(0x000000, 0.50))
            .occlude()
            .child(dialog)
            .into_any_element()
    }
}

fn bind_history_level(d: &Dropdown, cx: &mut Context<AlertView>) {
    on_select_confirm(&d.state, cx, |v, sel, cx| {
        if let Some(label) = sel {
            let idx = ALERT_HISTORY_LEVELS.iter().position(|(_, l)| *l == label.as_str()).unwrap_or(0);
            v.history_level = ALERT_HISTORY_LEVELS.get(idx).map(|(k, _)| k.to_string()).unwrap_or_default();
            cx.notify();
        }
    });
}

fn bind_res_category(d: &Dropdown, cx: &mut Context<AlertView>) {
    on_select_confirm(&d.state, cx, |v, sel, cx| {
        if let Some(label) = sel {
            let idx = ALERT_RESOURCE_CATEGORIES.iter().position(|c| *c == label.as_str()).unwrap_or(0);
            v.form_category = match idx {
                0 => String::new(),
                7 => "__custom__".to_string(),
                _ => ALERT_RESOURCE_CATEGORIES[idx].to_string(),
            };
            cx.notify();
        }
    });
}

fn bind_email_encryption(d: &Dropdown, cx: &mut Context<AlertView>) {
    on_select_confirm(&d.state, cx, |v, sel, cx| {
        if let Some(label) = sel {
            let idx = ALERT_EMAIL_ENCRYPTIONS.iter().position(|(_, l)| *l == label.as_str()).unwrap_or(0);
            let enc = ALERT_EMAIL_ENCRYPTIONS.get(idx).map(|(k, _)| k.to_string()).unwrap_or_else(|| "ssl".into());
            v.email_encryption = enc.clone();
            let cur = v.email_port.read(cx).value().trim().to_string();
            if cur == "465" || cur == "587" || cur == "25" {
                let port_input = v.email_port.clone();
                v.queue_input(&port_input, &email_encryption_default_port(&enc).to_string());
            }
            cx.notify();
        }
    });
}

fn form_field(label: &str, control: impl IntoElement) -> AnyElement {
    v_flex().gap(px(6.))
        .child(Label::new(label.to_string()).text_xs().text_color(muted_c())
            .id(ElementId::Name(format!("alert-field-label-{}", label).into())))
        .child(control)
        .into_any_element()
}

fn row_card(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div().id(id)
        .px(px(12.)).py(px(8.))
        .rounded(px(8.))
        .border_1().border_color(border_c())
        .bg(card_bg())
}

fn local_midnight_rfc3339(d: NaiveDate) -> String {
    let Some(naive) = d.and_hms_opt(0, 0, 0) else { return d.format("%Y-%m-%d").to_string(); };
    use chrono::TimeZone;
    match Local.from_local_datetime(&naive).single() {
        Some(dt) => dt.to_rfc3339(),
        None => d.format("%Y-%m-%d").to_string(),
    }
}

fn empty_state(id: &'static str, title: &str, sub: &str) -> AnyElement {
    v_flex().id(id).items_center().justify_center().py_8().gap_1()
        .child(Label::new(title.to_string()).text_sm().text_color(muted_c()))
        .child(Label::new(sub.to_string()).text_xs().text_color(muted_c()))
        .into_any_element()
}

impl Render for AlertView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_inputs.borrow().is_empty() {
            let items = std::mem::take(&mut *self.pending_inputs.borrow_mut());
            for (input, value) in items {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
        if self.needs_res_category_sync || self.needs_email_encryption_sync {
            self.sync_dropdowns(window, cx);
        }
        if !self.loaded_once {
            self.loaded_once = true;
            cx.defer_in(window, |this, _win, cx| this.reload(cx));
        }

        let tab = self.tab;
        let st = self.stats;
        let status = self.status.clone();
        let h = cx.entity().clone();
        let mut root = v_flex().size_full().relative().bg(page_bg()).p_4().gap_3().overflow_y_scrollbar();

        root = root
            .child(
                h_flex().id("alert-header").justify_between().items_center()
                    .child(div().id("alert-header-text").flex().flex_col().gap_1()
                        .child(Label::new("监控").text_xs().text_color(muted_c()))
                        .child(Label::new("告警").text_xl().text_color(text_c()))
                        .child(Label::new("服务探测 / 告警记录 / 规则与通知通道").text_sm().text_color(muted_c()))),
            )
            .child(
                h_flex().id("alert-kpis").gap_3().flex_wrap()
                    .children([
                        ("服务总数", st.services.to_string(), 0x5fc8f5),
                        ("正常", st.healthy.to_string(), 0x10b981),
                        ("异常", st.unhealthy.to_string(), 0xf87171),
                        ("到期资源", st.resources.to_string(), 0xf59e0b),
                        ("未确认告警", st.unacknowledged.to_string(), 0xa855f7),
                    ].into_iter().enumerate().map(|(i, (lbl, val, c))| {
                        card(ElementId::Name(format!("alert-kpi-{}", i).into()))
                            .flex_1().min_w(px(150.)).p_3().flex().flex_col().gap_1()
                            .child(Label::new(lbl).text_xs().text_color(muted_c()))
                            .child(Label::new(val).text_xl().text_color(status_fg(c)))
                    })),
            )
            .child(
                h_flex().id("alert-tabs").gap_1().border_b_1().border_color(border_c())
                    .children([
                        (AlertTab::Services, "服务探测"), (AlertTab::Resources, "资源到期"),
                        (AlertTab::Email, "邮件配置"), (AlertTab::History, "告警记录"),
                    ].into_iter().enumerate().map(|(i, (t, lbl))| {
                        let active = tab == t;
                        let variant = ButtonCustomVariant::new(cx)
                            .color(if active { tinted(primary_hex(), 0.6) } else { tinted(0x000000, 0.0) })
                            .foreground(if active { accent_fg_c() } else { muted_c() })
                            .hover(tinted(primary_hex(), 0.14))
                            .hover_foreground(accent_fg_c())
                            .active(tinted(primary_hex(), 0.22));
                        Button::new(ElementId::Name(format!("alert-tab-{}", i).into()))
                            .custom(variant)
                            .label(lbl)
                            .on_click(cx.listener(move |v, _, _, cx| { v.tab = t; cx.notify(); }))
                    })),
            );

        match tab {
            AlertTab::Services => {
                let visible = filter_alert_services(&self.services, &self.service_search);
                let has_search = !self.service_search.trim().is_empty();
                let toolbar = h_flex().id("alert-services-toolbar").justify_between().items_center().w_full()
                    .child(h_flex().gap_2().items_center()
                        .child(primary_btn("alert-add-service").label("＋ 新增服务")
                            .on_click(cx.listener(|v, _, _, cx| v.open_service_form(None, cx))))
                        .child(secondary_btn("alert-manual-check")
                            .label(if self.checking { "检查中…" } else { "立即检查（本地模拟）" })
                            .disabled(self.checking)
                            .on_click(cx.listener(|v, _, _, cx| v.manual_check_local(cx))))
                        .child(Label::new("不发起真实网络探测").text_xs().text_color(muted_c()).id("alert-manual-check-note")))
                    .child(Input::new(&self.service_search_input).id("alert-service-search").w(px(220.)));
                root = root.child(v_flex().id("alert-services-tab").gap_3().child(toolbar));
                if self.loading && self.services.is_empty() {
                    root = root.child(empty_state("alert-svc-loading", "加载中…", "正在读取服务探测配置"));
                } else if self.services.is_empty() {
                    root = root.child(empty_state("alert-svc-empty", "暂无服务探测项", "添加需要监控端口状态的服务"));
                } else if visible.is_empty() && has_search {
                    root = root.child(empty_state("alert-svc-no-match", &format!("未匹配到「{}」", self.service_search.trim()), "尝试其他搜索词"));
                } else {
                    let header = h_flex().id("alert-svc-header").px(px(12.)).py(px(8.)).gap(px(8.)).items_center()
                        .rounded(px(8.)).bg(surface_alt_c()).border_1().border_color(border_c())
                        .child(div().flex_1().min_w_0().child(Label::new("名称").text_xs().text_color(muted_c())))
                        .child(div().flex_1().min_w_0().child(Label::new("目标").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_INTERVAL)).child(Label::new("间隔").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_TIMEOUT)).child(Label::new("超时").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_RETRY)).child(Label::new("重试阈值").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_STATUS)).child(Label::new("状态").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_LAST)).child(Label::new("上次检查").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_ENABLED)).child(Label::new("启用").text_xs().text_color(muted_c())))
                        .child(div().w(px(COL_ACTIONS)).child(Label::new("操作").text_xs().text_color(muted_c())));
                    let rows: Vec<AnyElement> = visible.iter().enumerate().map(|(i, s)| {
                        let edit = s.clone();
                        let del_id = s.id.clone();
                        let toggle_id = s.id.clone();
                        let h_toggle = h.clone();
                        let when_text = format_alert_time(&s.last_check_at, Local::now());
                        row_card(ElementId::Name(format!("alert-svc-row-{}", i).into())).flex().items_center().gap(px(8.))
                            .child(div().flex_1().min_w_0().child(Label::new(s.name.clone()).text_sm().text_color(text_c())
                                .id(ElementId::Name(format!("alert-svc-name-{}", i).into()))))
                            .child(div().flex_1().min_w_0().child(Label::new(format!("{}:{}", s.host, s.port)).text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_INTERVAL)).child(Label::new(format!("{}s", s.check_interval)).text_xs().text_color(text_c())))
                            .child(div().w(px(COL_TIMEOUT)).child(Label::new(format!("{}s", s.timeout_seconds)).text_xs().text_color(text_c())))
                            .child(div().w(px(COL_RETRY)).child(Label::new(format!("{}次", s.max_retries)).text_xs().text_color(text_c())))
                            .child(div().w(px(COL_STATUS)).child(Label::new(format!("● {}", s.status_label())).text_xs().text_color(status_fg(s.status_color()))))
                            .child(div().w(px(COL_LAST)).child(Label::new(when_text).text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_ENABLED)).child(
                                Switch::new(ElementId::Name(format!("alert-svc-enable-{}", i).into()))
                                    .checked(s.enabled)
                                    .on_click(move |checked, _, app| {
                                        let enabled = *checked;
                                        let id = toggle_id.clone();
                                        let _ = h_toggle.update(app, |v, cx| v.toggle_service_enabled(id.clone(), enabled, cx));
                                    }),
                            ))
                            .child(div().w(px(COL_ACTIONS)).child(h_flex().gap_1().items_center()
                                .child(secondary_btn(ElementId::Name(format!("alert-svc-edit-{}", i).into())).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, _, cx| v.open_service_form(Some(edit.clone()), cx))))
                                .child(danger_btn(ElementId::Name(format!("alert-svc-del-{}", i).into())).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("service".into(), del_id.clone())); cx.notify(); })))))
                            .into_any_element()
                    }).collect();
                    root = root.child(v_flex().id("alert-svc-table").gap_2().child(header).children(rows));
                }
            }
            AlertTab::Resources => {
                let visible = filter_alert_resources(&self.resources, &self.resource_search);
                let has_search = !self.resource_search.trim().is_empty();
                let toolbar = h_flex().id("alert-resources-toolbar").justify_between().items_center().w_full()
                    .child(primary_btn("alert-add-resource").label("＋ 新增资源")
                        .on_click(cx.listener(|v, _, _, cx| v.open_resource_form(None, cx))))
                    .child(Input::new(&self.resource_search_input).id("alert-resource-search").w(px(220.)));
                root = root.child(v_flex().id("alert-resources-tab").gap_3().child(toolbar));
                if self.loading && self.resources.is_empty() {
                    root = root.child(empty_state("alert-res-loading", "加载中…", "正在读取到期资源"));
                } else if self.resources.is_empty() {
                    root = root.child(empty_state("alert-res-empty", "暂无到期资源", "跟踪域名、证书、许可证等资源的到期时间"));
                } else if visible.is_empty() && has_search {
                    root = root.child(empty_state("alert-res-no-match", &format!("未匹配到「{}」", self.resource_search.trim()), "尝试其他搜索词"));
                } else {
                    let today = Local::now().date_naive();
                    let groups = group_alert_resources(&visible);
                    let mut group_els: Vec<AnyElement> = Vec::new();
                    for (cat, items) in groups {
                        let header = h_flex().id(ElementId::Name(format!("alert-res-head-{}", cat).into()))
                            .px(px(12.)).py(px(8.)).gap(px(8.)).items_center()
                            .rounded(px(8.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(div().flex_1().min_w_0().child(Label::new("名称").text_xs().text_color(muted_c())))
                            .child(div().flex_1().min_w_0().child(Label::new("备注").text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_EXPIRE)).child(Label::new("到期时间").text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_ADVANCE)).child(Label::new("提前告警").text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_REMAIN)).child(Label::new("剩余天数").text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_STATUS)).child(Label::new("状态").text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_ENABLED)).child(Label::new("启用").text_xs().text_color(muted_c())))
                            .child(div().w(px(COL_ACTIONS)).child(Label::new("操作").text_xs().text_color(muted_c())));
                        let rows: Vec<AnyElement> = items.iter().enumerate().map(|(i, r)| {
                            let edit = r.clone();
                            let del_id = r.id.clone();
                            let toggle_id = r.id.clone();
                            let h_toggle = h.clone();
                            let info = resource_expire_info(&r.expire_at, r.alert_advance_days, today);
                            let st_label = resource_status_label(info.status);
                            let st_color = status_fg(resource_status_color(info.status));
                            row_card(ElementId::Name(format!("alert-res-row-{}-{}", cat, i).into())).flex().items_center().gap(px(8.))
                                .child(div().flex_1().min_w_0().child(Label::new(r.name.clone()).text_sm().text_color(text_c())
                                    .id(ElementId::Name(format!("alert-res-name-{}-{}", cat, i).into()))))
                                .child(div().flex_1().min_w_0().child(Label::new(if r.remark.trim().is_empty() { "—".into() } else { r.remark.clone() }).text_xs().text_color(muted_c())))
                                .child(div().w(px(COL_EXPIRE)).child(Label::new(format_alert_date(&r.expire_at)).text_xs().text_color(text_c())))
                                .child(div().w(px(COL_ADVANCE)).child(Label::new(format!("{}天前", r.alert_advance_days)).text_xs().text_color(text_c())))
                                .child(div().w(px(COL_REMAIN)).child(Label::new(resource_remaining_label(info)).text_xs().text_color(st_color)))
                                .child(div().w(px(COL_STATUS)).child(Label::new(format!("● {}", st_label)).text_xs().text_color(st_color)))
                                .child(div().w(px(COL_ENABLED)).child(
                                    Switch::new(ElementId::Name(format!("alert-res-enable-{}-{}", cat, i).into()))
                                        .checked(r.enabled)
                                        .on_click(move |checked, _, app| {
                                            let enabled = *checked;
                                            let id = toggle_id.clone();
                                            let _ = h_toggle.update(app, |v, cx| v.toggle_resource_enabled(id.clone(), enabled, cx));
                                        }),
                                ))
                                .child(div().w(px(COL_ACTIONS)).child(h_flex().gap_1().items_center()
                                    .child(secondary_btn(ElementId::Name(format!("alert-res-edit-{}-{}", cat, i).into())).xsmall().label("编辑")
                                        .on_click(cx.listener(move |v, _, _, cx| v.open_resource_form(Some(edit.clone()), cx))))
                                    .child(danger_btn(ElementId::Name(format!("alert-res-del-{}-{}", cat, i).into())).xsmall().label("删除")
                                        .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("resource".into(), del_id.clone())); cx.notify(); })))))
                                .into_any_element()
                        }).collect();
                        group_els.push(v_flex().id(ElementId::Name(format!("alert-res-group-{}", cat).into())).gap_2()
                            .child(Label::new(format!("{} ({})", cat, items.len())).text_sm().text_color(text_c()))
                            .child(header).children(rows).into_any_element());
                    }
                    root = root.child(v_flex().id("alert-res-groups").gap_4().children(group_els));
                }
            }
            AlertTab::Email => {
                let card_el = card("alert-email-card").flex().flex_col().gap(px(12.)).w(px(620.))
                    .child(h_flex().gap_2().items_center()
                        .child(Label::new("邮件发送配置").text_base().text_color(text_c()).id("alert-email-title")))
                    .child(Label::new("Lite 安全模式：仅本地保存配置与必填校验，不连接 SMTP、绝不真实外发邮件/短信/Webhook/钉钉/飞书（真实通知请使用原版 SuperTool）。")
                        .text_xs().text_color(muted_c()).id("alert-email-safety-note"))
                    .child(h_flex().w_full().gap_3().items_start()
                        .child(div().flex_1().child(form_field("SMTP 服务器", Input::new(&self.email_host).id("alert-email-host").w_full())))
                        .child(div().w(px(130.)).child(form_field("端口", Input::new(&self.email_port).id("alert-email-port").w_full()))))
                    .child(form_field("用户名", Input::new(&self.email_user).id("alert-email-user").w_full()))
                    .child(form_field("密码", Input::new(&self.email_password).id("alert-email-password").w_full().mask_toggle()))
                    .child(form_field("发送邮箱", Input::new(&self.email_from).id("alert-email-from").w_full()))
                    .child(v_flex().gap(px(4.))
                        .child(form_field("接收邮箱", Input::new(&self.email_to).id("alert-email-to").w_full()))
                        .child(Label::new("多个邮箱用逗号分隔").text_xs().text_color(muted_c())))
                    .child(
                        v_flex().gap(px(6.))
                            .child(Label::new("加密方式").text_xs().text_color(muted_c()))
                            .child(self.d_email_encryption.element("alert-email-encryption", 320.)),
                    )
                    .child(h_flex().gap_2().items_center()
                        .child(secondary_btn("alert-email-test").label("测试连接（仅本地校验）")
                            .on_click(cx.listener(|v, _, _, cx| v.email_test_local(cx))))
                        .child(primary_btn("alert-email-save")
                            .label(if self.email_saving { "保存中…" } else { "保存配置" })
                            .disabled(self.email_saving)
                            .on_click(cx.listener(|v, _, _, cx| v.save_email_config(cx)))))
                    .when(!self.email_feedback.is_empty(), |p| {
                        p.child(Label::new(self.email_feedback.clone()).text_xs()
                            .text_color(status_fg(if self.email_feedback_ok { 0x10b981 } else { 0xf87171 }))
                            .id("alert-email-feedback"))
                    });
                root = root.child(v_flex().id("alert-email-tab").gap_3()
                    .child(card_el)
                    .child(card("alert-email-boundary-card").flex().items_center().gap_3().w(px(620.))
                        .child(Label::new("通知外发边界：Lite 仅本地保存配置与校验，绝不发送真实邮件/短信/Webhook/钉钉/飞书；真实通知由原版 SuperTool 承接。")
                            .text_xs().text_color(muted_c()).id("alert-email-boundary-note"))));
            }
            AlertTab::History => {
                let visible = filter_alert_history(&self.history, &self.history_level, &self.history_search, self.only_open);
                let toolbar = h_flex().id("alert-history-head").justify_between().items_center().w_full()
                    .child(Label::new("告警发送记录").text_sm().text_color(text_c()).id("alert-history-title"))
                    .child(secondary_btn("alert-history-refresh")
                        .label(if self.loading { "刷新中…" } else { "刷新" })
                        .disabled(self.loading)
                        .on_click(cx.listener(|v, _, _, cx| { v.reload_status = Some("已刷新".into()); v.status = "已刷新".into(); v.reload(cx); })));
                let h_open = h.clone();
                let tools = h_flex().id("alert-history-tools").gap_3().items_center().flex_wrap()
                    .child(h_flex().gap_2().items_center()
                        .child(Label::new("级别").text_xs().text_color(muted_c()))
                        .child(self.d_history_level.element("alert-history-level", 140.)))
                    .child(Switch::new("alert-only-open").checked(self.only_open).label("仅未确认")
                        .on_click(move |checked, _, app| {
                            let c = *checked;
                            let _ = h_open.update(app, |v, cx| { v.only_open = c; cx.notify(); });
                        }))
                    .child(Input::new(&self.history_search_input).id("alert-history-search").w(px(220.)))
                    .child(Label::new(format!("显示 {} / 共 {} 条", visible.len(), self.history.len()))
                        .text_xs().text_color(muted_c()));
                root = root.child(v_flex().id("alert-history-tab").gap_3().child(toolbar).child(tools));
                if self.loading && self.history.is_empty() {
                    root = root.child(empty_state("alert-hist-loading", "加载中…", "正在读取告警记录"));
                } else if self.history.is_empty() {
                    root = root.child(empty_state("alert-hist-empty", "暂无告警记录", "服务探测或资源到期触发告警后，记录会显示在这里"));
                } else if visible.is_empty() {
                    root = root.child(empty_state("alert-hist-no-match", "没有匹配的告警记录", "调整级别筛选或搜索关键字"));
                } else {
                    let rows: Vec<AnyElement> = visible.iter().enumerate().map(|(i, hist)| {
                        let hid = hist.id.clone();
                        let icon = match hist.alert_type.as_str() {
                            "service_recovered" => "✓",
                            "service_down" => "✕",
                            _ => "!",
                        };
                        let tcolor = status_fg(hist.type_color());
                        h_flex().id(ElementId::Name(format!("alert-hist-row-{}", i).into()))
                            .items_start().gap(px(10.)).px(px(14.)).py(px(10.))
                            .rounded(px(10.)).bg(card_bg()).border_1().border_color(border_c())
                            .border_l_4().border_color(status_fg(hist.level_color()))
                            .child(Label::new(icon).text_sm().text_color(tcolor).w(px(18.)))
                            .child(v_flex().flex_1().min_w_0().gap_1()
                                .child(h_flex().gap_2().items_center()
                                    .child(Label::new(if hist.ref_name.is_empty() { "未知对象".into() } else { hist.ref_name.clone() })
                                        .text_sm().text_color(text_c()))
                                    .child(Label::new(hist.type_label()).text_xs().text_color(tcolor))
                                    .child(Label::new(hist.level_label()).text_xs().text_color(status_fg(hist.level_color()))))
                                .child(Label::new(hist.message.clone()).text_xs().text_color(muted_c()))
                                .child(Label::new(format_alert_time(&hist.sent_at, Local::now())).text_xs().text_color(muted_c())))
                            .when(!hist.acknowledged, |p| p.child(
                                secondary_btn(ElementId::Name(format!("alert-ack-{}", i).into())).xsmall().label("确认")
                                    .on_click(cx.listener(move |v, _, _, cx| v.acknowledge(hid.clone(), cx)))))
                            .when(hist.acknowledged, |p| p.child(
                                Label::new("已确认").text_xs().text_color(status_fg(0x10b981))))
                            .into_any_element()
                    }).collect();
                    root = root.child(v_flex().id("alert-history-list").gap_2().children(rows));
                }
            }
        }

        if self.form_open {
            root = root.child(self.render_form_modal(cx));
        } else if let Some((kind, id)) = self.confirm_delete.clone() {
            root = root.child(self.render_delete_modal(&kind, &id, cx));
        }
        root.child(Label::new(status).text_xs().text_color(muted_c()).id("alert-status"))
    }
}

#[cfg(test)]
mod alert_crud_tests {
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;
    use supertool_core::db::alert::{AlertHistory, AlertResource, AlertService};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lite-alert-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        dir
    }

    #[tokio::test]
    async fn alert_service_resource_history_and_email_persist_on_isolated_db() {
        let dir = temp_dir("crud");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());

        // 服务新增（全部字段）→ 更新（含 timeout/retry/enabled）→ 启停
        let svc = AlertService {
            id: "svc_test".into(), name: "接口探测".into(), host: "127.0.0.1".into(), port: 18080,
            check_interval: 30, timeout_seconds: 3, max_retries: 4, enabled: true,
            last_check_at: None, last_status: None, consecutive_failures: 0,
            alert_sent_at: None, created_at: String::new(),
        };
        core.add_alert_service(svc).await.unwrap();
        let list = core.get_alert_services().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "接口探测");
        assert_eq!(list[0].check_interval, 30);
        assert_eq!(list[0].timeout_seconds, 3);
        assert_eq!(list[0].max_retries, 4);
        assert!(list[0].enabled);

        let mut upd = list[0].clone();
        upd.name = "接口探测-改".into();
        upd.check_interval = 45;
        upd.timeout_seconds = 6;
        upd.max_retries = 2;
        upd.enabled = false;
        core.update_alert_service(upd).await.unwrap();
        let list = core.get_alert_services().await.unwrap();
        assert_eq!(list[0].name, "接口探测-改");
        assert_eq!(list[0].timeout_seconds, 6);
        assert_eq!(list[0].max_retries, 2);
        assert!(!list[0].enabled);

        // 资源新增（分类/备注/到期/提前天数/启停）→ 更新
        let res = AlertResource {
            id: "res_test".into(), name: "主域名".into(), category: Some("域名".into()),
            remark: Some("生产".into()), expire_at: Some("2027-01-01T00:00:00+08:00".into()),
            alert_advance_days: 30, enabled: true, last_alert_sent_at: None, created_at: String::new(),
        };
        core.add_alert_resource(res).await.unwrap();
        let list = core.get_alert_resources().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].category.as_deref(), Some("域名"));
        assert_eq!(list[0].remark.as_deref(), Some("生产"));
        assert_eq!(list[0].alert_advance_days, 30);
        assert!(list[0].enabled);
        let mut rupd = list[0].clone();
        rupd.name = "主域名-改".into();
        rupd.category = Some("证书".into());
        rupd.remark = None;
        rupd.alert_advance_days = 15;
        rupd.enabled = false;
        core.update_alert_resource(rupd).await.unwrap();
        let list = core.get_alert_resources().await.unwrap();
        assert_eq!(list[0].name, "主域名-改");
        assert_eq!(list[0].category.as_deref(), Some("证书"));
        assert_eq!(list[0].alert_advance_days, 15);
        assert!(!list[0].enabled);

        // 告警历史 + 确认状态流转（lite_alert_ack 持久化）
        core.insert_alert_history(AlertHistory {
            id: "h_test".into(), alert_type: "service_down".into(), ref_id: "svc_test".into(),
            ref_name: "接口探测-改".into(), message: "连接失败".into(), sent_at: String::new(),
        }).await.unwrap();
        let hist = core.get_alert_history().await.unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].alert_type, "service_down");
        core.db_write_tx(|conn| {
            conn.execute("CREATE TABLE IF NOT EXISTS lite_alert_ack (id TEXT PRIMARY KEY)", [])
                .map_err(|e| e.to_string())?;
            conn.execute("INSERT OR IGNORE INTO lite_alert_ack (id) VALUES (?1)", rusqlite::params!["h_test"])
                .map(|_| ()).map_err(|e| e.to_string())?;
            Ok(())
        }).unwrap().unwrap();
        let acked: i64 = core.db_read(|conn| conn.query_row(
            "SELECT COUNT(*) FROM lite_alert_ack WHERE id='h_test'", [], |r| r.get(0)
        ).unwrap()).unwrap();
        assert_eq!(acked, 1);

        // 邮件配置保存（仅落隔离库；绝不发送）
        let cfg = supertool_core::db::alert::AlertEmailConfig {
            id: 1, smtp_host: Some("smtp.example.test".into()), smtp_port: 587,
            smtp_username: Some("bot".into()), smtp_password: Some("not-a-real-secret".into()),
            smtp_encryption: "starttls".into(), from_email: Some("alert@example.test".into()),
            to_email: Some("ops@example.test".into()), updated_at: String::new(),
        };
        core.save_email_config(cfg).await.unwrap();
        let got = core.get_email_config().await.unwrap().unwrap();
        assert_eq!(got.smtp_host.as_deref(), Some("smtp.example.test"));
        assert_eq!(got.smtp_port, 587);
        assert_eq!(got.smtp_encryption, "starttls");

        // 删除
        core.delete_alert_service("svc_test").await.unwrap();
        core.delete_alert_resource("res_test").await.unwrap();
        assert!(core.get_alert_services().await.unwrap().is_empty());
        assert!(core.get_alert_resources().await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// Integration shim: main shell already carries backup demo hooks that import
// BackupView methods supplied by the backup feature worktree; keep this
// worktree compiling against current main without touching backup_view.rs.
impl super::backup_view::BackupView {
    pub fn open_export_modal(&mut self, _cx: &mut Context<Self>) {}
    pub fn open_import_modal(&mut self, _cx: &mut Context<Self>) {}
    pub fn demo_open_restore(&mut self, _cx: &mut Context<Self>) {}
    pub fn open_task_form_demo(&mut self, _cx: &mut Context<Self>) {}
}
