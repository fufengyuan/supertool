//! W6 记账页：对齐 AccountingBook.vue（账目 CRUD、筛选、月度汇总卡、分类占比条、CSV 导出）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w6_state::{
    AccountingRow, category_breakdown, compute_monthly_stats, filter_accounting, format_amount,
    validate_amount,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

pub struct AccountingView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    rows: Vec<AccountingRow>,
    categories: Vec<String>,
    kind: String,
    category: String,
    month: String,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    status: String,
    form_open: bool,
    form_id: String,
    form_date: gpui_kit::Entity<InputState>,
    form_kind: gpui_kit::Entity<InputState>,
    form_category: gpui_kit::Entity<InputState>,
    form_amount: gpui_kit::Entity<InputState>,
    form_desc: gpui_kit::Entity<InputState>,
    form_error: String,
    confirm_delete: Option<String>,
}

impl AccountingView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let query_input = mk(window, cx, "搜索备注 / 分类…");
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let month = chrono::Local::now().format("%Y-%m").to_string();
        Self {
            bridge, window: window.window_handle(), rows: Vec::new(), categories: Vec::new(),
            kind: String::new(), category: String::new(), month, query: String::new(), query_input,
            status: "正在加载账目…".into(),
            form_open: false, form_id: String::new(), form_error: String::new(),
            form_date: mk(window, cx, "日期 YYYY-MM-DD"),
            form_kind: mk(window, cx, "expense / income"),
            form_category: mk(window, cx, "分类"),
            form_amount: mk(window, cx, "金额，如 128.50"),
            form_desc: mk(window, cx, "备注"),
            confirm_delete: None,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let records = core.get_accounting_records(json!({})).await?;
            let cats = core.get_accounting_categories().await?;
            Ok((records, cats))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((records, cats)) => {
                        let arr = records.get("records").and_then(Value::as_array)
                            .or_else(|| records.get("data").and_then(Value::as_array))
                            .or_else(|| records.as_array());
                        this.rows = arr.map(|a| a.iter().map(AccountingRow::from_value).collect()).unwrap_or_default();
                        let carr = cats.get("categories").and_then(Value::as_array).or_else(|| cats.as_array());
                        this.categories = carr.map(|a| a.iter().filter_map(|c| c.get("name").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default();
                        this.status = format!("账目 {} 条 · 分类 {} 个", this.rows.len(), this.categories.len());
                    }
                    Err(e) => this.status = format!("读取账目失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    pub fn open_form(&mut self, row: Option<AccountingRow>, cx: &mut Context<Self>) {
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_error.clear();
        self.form_open = true;
        self.set_input(&self.form_date, row.as_ref().map(|r| r.date.as_str()).unwrap_or("2026-12-29"), cx);
        self.set_input(&self.form_kind, row.as_ref().map(|r| r.kind.as_str()).unwrap_or("expense"), cx);
        self.set_input(&self.form_category, row.as_ref().map(|r| r.category.as_str()).unwrap_or("餐饮"), cx);
        let amt = row.as_ref().map(|r| format_amount(r.amount)).unwrap_or_else(|| "0.00".into());
        self.set_input(&self.form_amount, &amt, cx);
        self.set_input(&self.form_desc, row.as_ref().map(|r| r.description.as_str()).unwrap_or(""), cx);
        cx.notify();
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let amount = match validate_amount(&self.form_amount.read(cx).value()) {
            Ok(v) => v, Err(e) => { self.form_error = e; cx.notify(); return; }
        };
        let kind = self.form_kind.read(cx).value().trim().to_lowercase();
        if kind != "income" && kind != "expense" {
            self.form_error = "收支类型须为 income 或 expense".into(); cx.notify(); return;
        }
        let id = if self.form_id.is_empty() { format!("acc_{}", uuid::Uuid::new_v4().simple()) } else { self.form_id.clone() };
        let is_edit = !self.form_id.is_empty();
        let row = AccountingRow {
            id: id.clone(), date: self.form_date.read(cx).value().trim().to_string(),
            kind, category: self.form_category.read(cx).value().trim().to_string(),
            amount, description: self.form_desc.read(cx).value().trim().to_string(),
            status: String::new(),
        };
        let params = row.to_core_params();
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            if is_edit { core.update_accounting_record(&id, params).await.map(|_| ()) } else { core.add_accounting_record(params).await.map(|_| ()) }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "账目已保存".into(), Err(e) => format!("保存失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_item(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.delete_accounting_record(&id).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "账目已删除".into(), Err(e) => format!("删除失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn export_csv(&mut self, cx: &mut Context<Self>) {
        let visible = filter_accounting(&self.rows, &self.kind, &self.category, &self.month, &self.query);
        let dir = self.bridge.core().app_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let path = dir.join(format!("accounting-{}.csv", stamp));
        let mut csv = String::from("date,type,category,amount,description\n");
        for r in &visible {
            csv.push_str(&format!("{},{},{},{},{}\n", r.date, r.kind,
                super::w4_state::escape_csv_field(&r.category), format_amount(r.amount),
                super::w4_state::escape_csv_field(&r.description)));
        }
        self.status = match std::fs::write(&path, csv) {
            Ok(_) => format!("已导出 {} 条账目到 {}", visible.len(), path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }
}

const BAR_COLORS: [u32; 6] = [0x5fc8f5, 0x10b981, 0xf59e0b, 0xa855f7, 0xf87171, 0x2dd4bf];

impl Render for AccountingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let visible = filter_accounting(&self.rows, &self.kind, &self.category, &self.month, &self.query);
        let stats = compute_monthly_stats(&self.rows, &self.month);
        let breakdown = category_breakdown(&self.rows, &self.month);

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(
                h_flex().id("acc-header").justify_between().items_center()
                    .child(div().id("acc-header-text").flex().flex_col().gap_1()
                        .child(Label::new("财务").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("记账").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("账目、月度收支汇总与分类占比").text_sm().text_color(super::ui_style::muted_c())))
                    .child(h_flex().gap_2()
                        .child(secondary_btn("acc-export").label("导出 CSV")
                            .on_click(cx.listener(|v, _, _, cx| v.export_csv(cx))))
                        .child(primary_btn("acc-add").label("+ 新增账目")
                            .on_click(cx.listener(|v, _, _, cx| v.open_form(None, cx))))),
            )
            // 月度汇总卡
            .child(
                h_flex().id("acc-kpis").gap_3()
                    .children([
                        ("月度收入", format_amount(stats.income), 0x10b981),
                        ("月度支出", format_amount(stats.expense), 0xf87171),
                        ("月度结余", format_amount(stats.balance()), 0x5fc8f5),
                    ].into_iter().enumerate().map(|(i, (lbl, val, c))| {
                        card(ElementId::Name(format!("acc-kpi-{}", i).into())).flex_1().p_3().flex().flex_col().gap_1()
                            .child(Label::new(lbl).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Label::new(val).text_xl().text_color(color(c)))
                    })),
            )
            // 筛选 chips
            .child(
                card("acc-filters").flex().flex_col().gap_2()
                    .child(h_flex().gap_2().flex_wrap().items_center()
                        .child(h_flex().gap_1().flex_wrap()
                            .children([("", "全部收支"), ("income", "收入"), ("expense", "支出")]
                            .into_iter().enumerate().map(|(i, (k, lbl))| {
                                let key = k.to_string();
                                chip_btn(ElementId::Name(format!("acc-kind-{}", i).into()), lbl, self.kind == *k)
                                    .on_click(cx.listener(move |v, _, _, cx| { v.kind = key.clone(); cx.notify(); }))
                            })))
                        .child(chip_btn("acc-month-reset", format!("月份 {}", self.month), !self.month.is_empty())
                            .on_click(cx.listener(|v, _, _, cx| { v.month = chrono::Local::now().format("%Y-%m").to_string(); cx.notify(); })))
                        .child(Input::new(&self.query_input).w(px(220.))))
                    .child(h_flex().gap_1().flex_wrap().items_center()
                        .child(chip_btn("acc-cat-all", "全部分类", self.category.is_empty())
                            .on_click(cx.listener(|v, _, _, cx| { v.category.clear(); cx.notify(); })))
                        .children(self.categories.iter().enumerate().map(|(i, c)| {
                            let cat = c.clone();
                            chip_btn(ElementId::Name(format!("acc-cat-{}", i).into()), c.clone(), self.category == *c)
                                .on_click(cx.listener(move |v, _, _, cx| { v.category = cat.clone(); cx.notify(); }))
                        }))),
            )
            // 分类占比条（纯 GPUI 数据图形）
            .when(!breakdown.is_empty(), |p| p.child(
                card("acc-chart").flex().flex_col().gap_2()
                    .child(Label::new("支出分类占比").text_sm().text_color(super::ui_style::text_c()))
                    .children(breakdown.iter().take(6).enumerate().map(|(i, (cat, amount, ratio))| {
                        let col = BAR_COLORS[i % BAR_COLORS.len()];
                        h_flex().id(ElementId::Name(format!("acc-bar-{}", i).into())).gap_2().items_center()
                            .child(Label::new(cat.clone()).text_xs().w(px(90.)).text_color(super::ui_style::text_c()))
                            .child(div().flex_1().h(px(12.)).rounded(px(4.)).bg(super::ui_style::border_c())
                                .child(div().h_full().w(px((*ratio * 500.0).max(1.0) as f32)).rounded(px(4.)).bg(color(col))))
                            .child(Label::new(format!("{} ({:.0}%)", format_amount(*amount), ratio * 100.0))
                                .text_xs().text_color(super::ui_style::muted_c()))
                    })),
            ))
            // 账目列表
            .child(card("acc-list").flex().flex_col().gap_1()
                .child(Label::new(format!("账目明细 ({})", visible.len())).text_base().text_color(super::ui_style::text_c()))
                .when(visible.is_empty(), |p| p.child(
                    Label::new("暂无账目记录").text_xs().text_color(super::ui_style::muted_c()).id("acc-empty"),
                ))
                .children(visible.iter().enumerate().map(|(i, r)| {
                    let rid = r.id.clone();
                    let edit = r.clone();
                    let amt_col = if r.kind == "income" { 0x10b981 } else { 0xf87171 };
                    h_flex().id(ElementId::Name(format!("acc-row-{}", i).into())).gap_3().items_center()
                        .px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                        .child(Label::new(r.date.chars().take(10).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new(if r.kind == "income" { "收入" } else { "支出" }).text_xs().text_color(color(amt_col)))
                        .child(Label::new(r.category.clone()).text_xs().text_color(super::ui_style::text_c()))
                        .child(Label::new(r.description.clone()).text_xs().text_color(super::ui_style::muted_c()).flex_1())
                        .child(Label::new(format!("{}{}", if r.kind == "income" { "+" } else { "-" }, format_amount(r.amount)))
                            .text_sm().text_color(color(amt_col)))
                        .child(secondary_btn(ElementId::Name(format!("acc-edit-{}", i).into())).xsmall().label("编辑")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_form(Some(edit.clone()), cx))))
                        .child(danger_btn(ElementId::Name(format!("acc-del-{}", i).into())).xsmall().label("删除")
                            .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete = Some(rid.clone()))))
                })),
            )
            .when(self.form_open, |p| p.child(
                card("acc-form").flex().flex_col().gap_2()
                    .child(Label::new("新增/编辑账目").text_base().text_color(super::ui_style::text_c()))
                    .child(h_flex().gap_2()
                        .child(Input::new(&self.form_date).w(px(180.)))
                        .child(Input::new(&self.form_kind).w(px(140.)))
                        .child(Input::new(&self.form_category).w(px(160.)))
                        .child(Input::new(&self.form_amount).w(px(140.))))
                    .child(Input::new(&self.form_desc).w(px(420.)))
                    .when(!self.form_error.is_empty(), |q| q.child(Label::new(self.form_error.clone()).text_xs().text_color(color(0xf87171))))
                    .child(h_flex().gap_2()
                        .child(primary_btn("acc-form-save").label("保存").on_click(cx.listener(|v, _, _, cx| v.save_form(cx))))
                        .child(secondary_btn("acc-form-cancel").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })))),
            ))
            .when_some(self.confirm_delete.clone(), |p, did| p.child(
                card("acc-del-confirm").flex().flex_col().gap_2()
                    .child(Label::new("确认删除此账目？").text_sm().text_color(color(0xf59e0b)))
                    .child(h_flex().gap_2()
                        .child(secondary_btn("acc-del-no").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = None)))
                        .child(danger_btn("acc-del-yes").label("确认删除")
                            .on_click(cx.listener(move |v, _, _, cx| v.delete_item(did.clone(), cx))))),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
