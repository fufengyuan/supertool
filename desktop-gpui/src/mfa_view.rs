//! W6 MFA 动态口令：对齐 MfaManager.vue（列表/搜索/分组、手动新增与 otpauth URI、编辑/删除确认、TOTP 倒计时与复制）。
//! 安全：只展示隔离库中的令牌；演示只使用 RFC 6238 标准测试密钥，绝不读取生产库。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w6_state::{MfaRow, filter_mfa, format_clipboard_text, issuers_of, totp_countdown, validate_base32_secret};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

pub struct MfaView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    rows: Vec<MfaRow>,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    issuer_filter: String,
    status: String,
    now_secs: u64,
    codes: std::collections::HashMap<String, String>,
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_issuer: gpui_kit::Entity<InputState>,
    form_account: gpui_kit::Entity<InputState>,
    form_secret: gpui_kit::Entity<InputState>,
    form_uri: gpui_kit::Entity<InputState>,
    form_error: String,
    confirm_delete: Option<String>,
}

impl MfaView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let query_input = mk(window, cx, "搜索名称 / issuer / 账号…");
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let mut view = Self {
            bridge, window: window.window_handle(), rows: Vec::new(), query: String::new(), query_input,
            issuer_filter: String::new(), status: "正在加载隔离库令牌…".into(),
            now_secs: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
            codes: std::collections::HashMap::new(),
            form_open: false, form_id: String::new(), form_error: String::new(),
            form_name: mk(window, cx, "名称（必填）"),
            form_issuer: mk(window, cx, "issuer，如 Example"),
            form_account: mk(window, cx, "账号，如 demo@example.test"),
            form_secret: mk(window, cx, "Base32 密钥（仅用 RFC 测试密钥演示）"),
            form_uri: mk(window, cx, "或粘贴 otpauth:// 链接导入"),
            confirm_delete: None,
        };
        view.start_tick_timer(cx);
        view
    }

    /// 本地每秒 timer 驱动倒计时（不轮询后端）。
    fn start_tick_timer(&mut self, cx: &mut Context<Self>) {
        let bridge = self.bridge.clone();
        // 用 cx.spawn + channel 每秒推送（sender 在 Tokio runtime 上）
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<u64>();
        bridge.tokio_handle().spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                interval.tick().await;
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                if tx.send(now).is_err() { break; }
            }
        });
        let h = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            while let Some(now) = rx.recv().await {
                app.update(|cx| {
                    h.update(cx, |this, cx| {
                        this.now_secs = now;
                        cx.notify();
                    });
                });
            }
        }).detach();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move { core.get_all_mfa_secrets().await }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(v) => {
                        let arr = v.get("secrets").and_then(Value::as_array).or_else(|| v.as_array());
                        this.rows = arr.map(|a| a.iter().map(MfaRow::from_value).collect()).unwrap_or_default();
                        this.status = format!("隔离库令牌 {} 个（仅 RFC 测试密钥演示，绝不读生产库）", this.rows.len());
                        this.refresh_codes(cx);
                    }
                    Err(e) => this.status = format!("读取令牌失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn refresh_codes(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let rows = self.rows.clone();
        bridge.request(cx, move |core| async move {
            let mut out = std::collections::HashMap::new();
            for r in rows {
                if let Ok(v) = core.generate_totp(&r.secret, r.digits, r.period, &r.algorithm).await {
                    if let Some(code) = v.get("code").and_then(Value::as_str) {
                        out.insert(r.id, code.to_string());
                    }
                }
            }
            Ok(out)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Ok(codes) = res { this.codes = codes; }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    pub fn open_form(&mut self, row: Option<MfaRow>, cx: &mut Context<Self>) {
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_error.clear();
        self.form_open = true;
        self.set_input(&self.form_name, row.as_ref().map(|r| r.name.as_str()).unwrap_or(""), cx);
        self.set_input(&self.form_issuer, row.as_ref().map(|r| r.issuer.as_str()).unwrap_or("Example"), cx);
        self.set_input(&self.form_account, row.as_ref().map(|r| r.account.as_str()).unwrap_or(""), cx);
        self.set_input(&self.form_secret, row.as_ref().map(|r| r.secret.as_str()).unwrap_or(""), cx);
        self.set_input(&self.form_uri, "", cx);
        cx.notify();
    }

    pub fn parse_uri(&mut self, cx: &mut Context<Self>) {
        let uri = self.form_uri.read(cx).value().to_string();
        match supertool_core::logic::mfa::parse_otp_auth_uri(&uri) {
            Ok(v) => {
                self.set_input(&self.form_secret, v.get("secret").and_then(Value::as_str).unwrap_or(""), cx);
                self.set_input(&self.form_issuer, v.get("issuer").and_then(Value::as_str).unwrap_or(""), cx);
                self.set_input(&self.form_account, v.get("account").and_then(Value::as_str).unwrap_or(""), cx);
                if self.form_name.read(cx).value().trim().is_empty() {
                    self.set_input(&self.form_name, v.get("issuer").and_then(Value::as_str).unwrap_or("otpauth 导入"), cx);
                }
                self.form_error.clear();
            }
            Err(e) => self.form_error = format!("URI 解析失败: {}", e),
        }
        cx.notify();
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let name = self.form_name.read(cx).value().trim().to_string();
        let secret = match validate_base32_secret(&self.form_secret.read(cx).value()) {
            Ok(s) => s, Err(e) => { self.form_error = e; cx.notify(); return; }
        };
        if name.is_empty() { self.form_error = "名称不能为空".into(); cx.notify(); return; }
        let id = if self.form_id.is_empty() { format!("mfa_{}", uuid::Uuid::new_v4().simple()) } else { self.form_id.clone() };
        let is_edit = !self.form_id.is_empty();
        let params = json!({
            "id": id, "name": name,
            "issuer": self.form_issuer.read(cx).value().trim(),
            "account": self.form_account.read(cx).value().trim(),
            "secret": secret, "digits": 6, "period": 30, "algorithm": "SHA1",
            "createdAt": chrono::Utc::now().to_rfc3339(), "updatedAt": chrono::Utc::now().to_rfc3339(),
        });
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            if is_edit { core.update_mfa_secret(&id, params).await.map(|_| ()) } else { core.add_mfa_secret(params).await.map(|_| ()) }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "令牌已保存（隔离库）".into(), Err(e) => format!("保存失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_item(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.delete_mfa_secret(&id).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "令牌已删除".into(), Err(e) => format!("删除失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn copy_code(&mut self, code: String, name: String, cx: &mut Context<Self>) {
        let text = format_clipboard_text(&code, &name);
        let _ = self.window.update(cx, |_, _, app| {
            app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
        });
        self.status = format!("已复制到剪贴板: {}（只复制 6 位动态码，不复制密钥）", text);
        cx.notify();
    }
}

impl Render for MfaView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let (remaining, progress) = totp_countdown(self.now_secs, 30);
        let visible = filter_mfa(&self.rows, &self.query, &self.issuer_filter);
        let issuers = issuers_of(&self.rows);
        let bar_w = (progress * 300.0).max(0.0) as f32;

        let root = v_flex().size_full().relative().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "mfa-header",
                "安全", "mfa-eyebrow",
                "MFA 动态口令", "mfa-title",
                "TOTP 实时 6 位码与 30 秒倒计时（本地计算，绝不外传密钥）", "mfa-subtitle",
                None,
                Some(
                    h_flex().items_center()
                        .child(primary_btn("mfa-add").label("+ 添加账户")
                            .on_click(cx.listener(|v, _, _, cx| v.open_form(None, cx))))
                        .into_any_element(),
                ),
            ))
            .child(
                card("mfa-countdown-bar").flex().items_center().gap_3()
                    .child(Label::new(format!("当前 TOTP 周期剩余 {} 秒", remaining)).text_sm().text_color(color(0x5fc8f5)))
                    .child(div().w(px(300.)).h(px(8.)).rounded(px(4.)).bg(super::ui_style::border_c())
                        .child(div().h_full().w(px(bar_w)).rounded(px(4.)).bg(color(if remaining <= 5 { 0xf87171 } else { 0x5fc8f5 }))))
                    .child(Label::new("SHA1 · 6 位 · 30s").text_xs().text_color(super::ui_style::muted_c())),
            )
            .child(
                card("mfa-filters").flex().items_center().gap_2().flex_wrap()
                    .child(Input::new(&self.query_input).w(px(260.)))
                    .child(chip_btn("mfa-issuer-all", "全部 issuer", self.issuer_filter.is_empty())
                        .on_click(cx.listener(|v, _, _, cx| { v.issuer_filter.clear(); cx.notify(); })))
                    .children(issuers.iter().enumerate().map(|(i, iss)| {
                        let k = iss.clone();
                        chip_btn(ElementId::Name(format!("mfa-issuer-{}", i).into()), iss.clone(), self.issuer_filter == *iss)
                            .on_click(cx.listener(move |v, _, _, cx| { v.issuer_filter = k.clone(); cx.notify(); }))
                    })),
            )
            .when(visible.is_empty(), |p| p.child(card("mfa-empty").py_8().flex().justify_center()
                .child(Label::new("暂无匹配令牌").text_sm().text_color(super::ui_style::muted_c()))))
            .children(visible.iter().enumerate().map(|(i, r)| {
                let rid = r.id.clone();
                let code = self.codes.get(&r.id).cloned().unwrap_or_else(|| "------".into());
                let cp_code = code.clone();
                let cp_name = r.display_label();
                let edit = r.clone();
                h_flex().id(ElementId::Name(format!("mfa-row-{}", i).into())).gap_4().items_center()
                    .px_4().py_3().rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                    .child(v_flex().gap_1().flex_1()
                        .child(Label::new(r.display_label()).text_base().text_color(super::ui_style::text_c())
                            .id(ElementId::Name(format!("mfa-name-{}", i).into())))
                        .child(Label::new(format!("{} · {}", r.issuer, r.account)).text_xs().text_color(super::ui_style::muted_c())
                            .id(ElementId::Name(format!("mfa-meta-{}", i).into()))))
                    .child(Label::new(code.chars().take(3).collect::<String>() + " " + &code.chars().skip(3).collect::<String>())
                        .text_xl().text_color(color(0x5fc8f5))
                        .id(ElementId::Name(format!("mfa-code-{}", i).into())))
                    .child(primary_btn(ElementId::Name(format!("mfa-copy-{}", i).into())).xsmall().label("复制动态码")
                        .on_click(cx.listener(move |v, _, _, cx| v.copy_code(cp_code.clone(), cp_name.clone(), cx))))
                    .child(secondary_btn(ElementId::Name(format!("mfa-edit-{}", i).into())).xsmall().label("编辑")
                        .on_click(cx.listener(move |v, _, _, cx| v.open_form(Some(edit.clone()), cx))))
                    .child(danger_btn(ElementId::Name(format!("mfa-del-{}", i).into())).xsmall().label("删除")
                        .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete = Some(rid.clone()))))
                }))
            .when(self.form_open, |p| p.child(
                super::ui_style::modal_overlay(
                    "mfa-form-overlay",
                    super::ui_style::modal_card("mfa-form").w(px(520.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("新增/编辑 MFA 令牌（默认 SHA1 / 6 位 / 30s）"),
                            super::ui_style::modal_close_btn("mfa-form-close")
                                .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })),
                        ))
                        .child(v_flex().w_full().px(px(24.)).py(px(18.)).gap(px(10.))
                            .child(Input::new(&self.form_uri).w_full())
                            .child(secondary_btn("mfa-parse-uri").xsmall().label("解析 otpauth:// URI")
                                .on_click(cx.listener(|v, _, _, cx| v.parse_uri(cx))))
                            .child(h_flex().gap_2()
                                .child(Input::new(&self.form_name).w(px(220.)))
                                .child(Input::new(&self.form_issuer).w(px(180.)))
                                .child(Input::new(&self.form_account).w(px(220.))))
                            .child(Input::new(&self.form_secret).w_full())
                            .when(!self.form_error.is_empty(), |q| q.child(Label::new(self.form_error.clone()).text_xs().text_color(color(0xf87171)))))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).items_center()
                                .child(secondary_btn("mfa-form-cancel").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })))
                                .child(primary_btn("mfa-form-save").label("保存")
                                    .on_click(cx.listener(|v, _, _, cx| v.save_form(cx)))),
                        )),
                ),
            ))
            .when_some(self.confirm_delete.clone(), |p, did| p.child(
                super::ui_style::modal_overlay(
                    "mfa-delete-overlay",
                    super::ui_style::modal_card("mfa-delete-confirm").w(px(420.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("确认删除").id("mfa-delete-title"),
                            super::ui_style::modal_close_btn("mfa-delete-close")
                                .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); })),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new("确认删除此 MFA 令牌？").text_sm().text_color(color(0xf59e0b)).id("mfa-delete-msg")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).items_center()
                                .child(secondary_btn("mfa-del-no").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); })))
                                .child(danger_btn("mfa-del-yes").label("确认删除")
                                    .on_click(cx.listener(move |v, _, _, cx| v.delete_item(did.clone(), cx)))),
                        )),
                ),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()));
        root
    }
}
