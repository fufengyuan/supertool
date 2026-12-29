//! W4 操作审计：对齐 AuditView.vue（发起方/结果/来源筛选、关键字与时间范围、脱敏详情、分页、CSV 导出）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, secondary_btn};
use super::w4_state::{AuditRow, audit_to_csv, filter_audit, redact_field};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::Value;

pub const ACTORS: [(&str, &str); 5] = [("", "全部发起方"), ("cli", "CLI"), ("gui", "GUI"), ("ai", "AI"), ("user", "用户")];
pub const RESULTS: [(&str, &str); 4] = [("", "全部结果"), ("success", "成功"), ("failed", "失败"), ("blocked", "被拦截")];
pub const SOURCES: [(&str, &str); 5] = [("", "全部来源"), ("local", "本机"), ("lan", "局域网"), ("tunnel", "公网隧道"), ("self", "系统自动")];

pub struct AuditView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    rows: Vec<AuditRow>,
    total: usize,
    actor: String,
    result: String,
    source: String,
    keyword: String,
    date_from: String,
    date_to: String,
    page: usize,
    page_size: usize,
    pub expanded: Option<i64>,
    status: String,
    keyword_input: gpui_kit::Entity<InputState>,
    from_input: gpui_kit::Entity<InputState>,
    to_input: gpui_kit::Entity<InputState>,
}

impl AuditView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let keyword_input = cx.new(|cx| InputState::new(window, cx).placeholder("关键字（命令 / 目标 / 操作人）…"));
        let from_input = cx.new(|cx| InputState::new(window, cx).placeholder("起始 YYYY-MM-DD"));
        let to_input = cx.new(|cx| InputState::new(window, cx).placeholder("截止 YYYY-MM-DD"));
        cx.subscribe(&keyword_input, |this, _i, ev, cx| match ev {
            InputEvent::Change | InputEvent::PressEnter { .. } => {
                this.keyword = this.keyword_input.read(cx).value().to_string();
                cx.notify();
            }
            _ => {}
        }).detach();
        cx.subscribe(&from_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.date_from = this.from_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        cx.subscribe(&to_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.date_to = this.to_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let view = Self {
            bridge, window: window.window_handle(), rows: Vec::new(), total: 0,
            actor: String::new(), result: String::new(), source: String::new(),
            keyword: String::new(), date_from: String::new(), date_to: String::new(),
            page: 1, page_size: 20, expanded: None,
            status: "正在加载审计记录…".into(), keyword_input, from_input, to_input,
        };
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let actor = self.actor.clone();
        let result = self.result.clone();
        let source = self.source.clone();
        bridge.request(cx, move |core| async move {
            let v = core.list_audit_with_source(
                if actor.is_empty() { None } else { Some(actor.as_str()) },
                if result.is_empty() { None } else { Some(result.as_str()) },
                if source.is_empty() { None } else { Some(source.as_str()) },
                500, 0,
            )?;
            Ok(v)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(v) => {
                        let arr = v.get("entries").and_then(Value::as_array).or_else(|| v.as_array());
                        this.rows = arr.map(|a| a.iter().map(AuditRow::from_value).collect()).unwrap_or_default();
                        this.total = v.get("total").and_then(Value::as_i64).unwrap_or(this.rows.len() as i64) as usize;
                        this.status = format!("审计记录 {} 条（已脱敏）", this.rows.len());
                    }
                    Err(e) => this.status = format!("读取审计失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn export_csv(&mut self, cx: &mut Context<Self>) {
        let filtered = filter_audit(&self.rows, Some(&self.actor), Some(&self.result), Some(&self.source),
            &self.keyword, &self.date_from, &self.date_to);
        let dir = self.bridge.core().app_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let path = dir.join(format!("audit-{}.csv", stamp));
        self.status = match std::fs::write(&path, audit_to_csv(&filtered)) {
            Ok(_) => format!("已导出 {} 条脱敏审计记录到 {}", filtered.len(), path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }
}

impl Render for AuditView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = filter_audit(&self.rows, Some(&self.actor), Some(&self.result), Some(&self.source),
            &self.keyword, &self.date_from, &self.date_to);
        let page_rows: Vec<AuditRow> = filtered.iter()
            .skip((self.page - 1) * self.page_size).take(self.page_size).cloned().collect();
        let status = self.status.clone();
        let expanded = self.expanded;

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(
                h_flex().id("audit-header").justify_between().items_center().flex_wrap()
                    .child(div().id("audit-header-text").flex().flex_col().gap_1()
                        .child(Label::new("安全").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("操作审计").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("记录 CLI / GUI / AI 写操作；详情参数自动脱敏").text_sm().text_color(super::ui_style::muted_c())))
                    .child(h_flex().gap_2()
                        .child(secondary_btn("audit-refresh").label("刷新").on_click(cx.listener(|v, _, _, cx| v.reload(cx))))
                        .child(secondary_btn("audit-export").label("导出 CSV").on_click(cx.listener(|v, _, _, cx| v.export_csv(cx))))),
            )
            .child(
                card("audit-filters").flex().flex_col().gap_2()
                    .child(h_flex().id("audit-filter-chips").gap_1().flex_wrap()
                        .children(ACTORS.iter().enumerate().map(|(i, (val, lbl))| {
                            let v = val.to_string();
                            chip_btn(ElementId::Name(format!("audit-actor-{}", i).into()), *lbl, self.actor == *val)
                                .on_click(cx.listener(move |this, _, _, cx| { this.actor = v.clone(); this.page = 1; cx.notify(); }))
                        }))
                        .children(RESULTS.iter().enumerate().map(|(i, (val, lbl))| {
                            let v = val.to_string();
                            chip_btn(ElementId::Name(format!("audit-result-{}", i).into()), *lbl, self.result == *val)
                                .on_click(cx.listener(move |this, _, _, cx| { this.result = v.clone(); this.page = 1; cx.notify(); }))
                        }))
                        .children(SOURCES.iter().enumerate().map(|(i, (val, lbl))| {
                            let v = val.to_string();
                            chip_btn(ElementId::Name(format!("audit-source-{}", i).into()), *lbl, self.source == *val)
                                .on_click(cx.listener(move |this, _, _, cx| { this.source = v.clone(); this.page = 1; cx.notify(); }))
                        })),
                    )
                    .child(h_flex().id("audit-text-filters").gap_2().flex_wrap()
                        .child(Input::new(&self.keyword_input).w(px(280.)))
                        .child(Input::new(&self.from_input).w(px(160.)))
                        .child(Input::new(&self.to_input).w(px(160.)))),
            )
            .child(
                card("audit-list").flex().flex_col().gap_1()
                    .child(h_flex().justify_between()
                        .child(Label::new(format!("筛选结果 {} 条 · 显示 {}/{} 页", filtered.len(), self.page, (filtered.len() / self.page_size).max(1)))
                            .text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("密钥/令牌字段已脱敏").text_xs().text_color(color(0x10b981))))
                    .when(page_rows.is_empty(), |p| p.child(
                        div().id("audit-empty").py_10().flex().justify_center()
                            .child(Label::new("暂无审计记录（CLI 写操作会自动记录）").text_sm().text_color(super::ui_style::muted_c())),
                    ))
                    .children(page_rows.iter().enumerate().map(|(i, e)| {
                        let eid = e.id;
                        let status_col = match e.result.as_str() { "success" => 0x10b981, "failed" => 0xf87171, "blocked" => 0xf59e0b, _ => 0x8b99ad };
                        let icon = match e.result.as_str() { "success" => "✓", "failed" => "✗", "blocked" => "⊘", _ => "•" };
                        let source_col = if e.source_kind == "tunnel" { 0xf59e0b } else { 0x8b99ad };
                        let is_open = expanded == Some(eid);
                        let mut node = v_flex().id(ElementId::Name(format!("audit-row-{}", i).into()))
                            .gap_1().p_2().rounded(px(4.)).bg(super::ui_style::card_bg())
                            .child(h_flex().id(ElementId::Name(format!("audit-head-{}", i).into())).gap_2().items_center().flex_wrap()
                                .child(Label::new(icon).text_xs().text_color(color(status_col)))
                                .child(Label::new(e.created_at.chars().take(19).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                                .child(Label::new(e.actor_type.clone()).text_xs().text_color(color(0x5fc8f5)))
                                .when(!e.source_kind.is_empty(), |q| q.child(Label::new(e.source_kind.clone()).text_xs().text_color(color(source_col))))
                                .child(Label::new(format!("{}ms", e.duration_ms)).text_xs().text_color(super::ui_style::muted_c()))
                                .child(Label::new(e.command.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                .child(secondary_btn(ElementId::Name(format!("audit-toggle-{}", i).into())).xsmall()
                                    .label(if is_open { "收起详情" } else { "详情" })
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.expanded = if v.expanded == Some(eid) { None } else { Some(eid) };
                                        cx.notify();
                                    }))))
                            .child(Label::new(format!("目标: {}", e.target)).text_xs().text_color(super::ui_style::muted_c()));
                        if is_open {
                            let args = redact_field(&e.args_json);
                            node = node.child(
                                v_flex().id(ElementId::Name(format!("audit-detail-{}", i).into())).gap_1().p_2()
                                    .rounded(px(4.)).bg(super::ui_style::surface_alt_c())
                                    .child(Label::new(format!("操作人: {} · 结果: {} · 来源: {}", e.actor_name, e.result, e.source_ip))
                                        .text_xs().text_color(super::ui_style::code_muted_c()))
                                    .child(Label::new(if args.is_empty() { "（无参数）".into() } else { args })
                                        .text_xs().text_color(super::ui_style::code_fg_c())),
                            );
                        }
                        node
                    }))
                    .when(filtered.len() > self.page_size, |p| p.child(
                        h_flex().gap_2().justify_center()
                            .child(secondary_btn("audit-prev").xsmall().label("上一页")
                                .on_click(cx.listener(|v, _, _, cx| { v.page = v.page.saturating_sub(1).max(1); cx.notify(); })))
                            .child(secondary_btn("audit-next").xsmall().label("下一页")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    let max = (v.rows.len() / v.page_size).max(1);
                                    v.page = (v.page + 1).min(max);
                                    cx.notify();
                                }))),
                    )),
            )
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
