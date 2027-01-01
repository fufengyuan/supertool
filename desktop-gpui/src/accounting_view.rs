//! 记账页（F06）：对齐原版 `src/views/accounting/AccountingBook.vue`（企业记账）。
//! 6 张 KPI 卡 + 统计周期、分类占比、预算预警、12 月收支趋势图、筛选栏、16 列表格、
//! 居中凭证弹窗（类型/付款/分类/状态均为标准中文下拉）、预算/分类/模板管理面板与附件拖拽上传。

use std::path::{Path, PathBuf};

use super::bridge::CoreBridge;
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{card, color, danger_btn, modal_overlay, primary_btn, secondary_btn, tinted};
use super::w6_state::{
    AccountingCategory, AccountingQuery, AccountingRow, AccountingStats, AttachmentInfo,
    BudgetAlert, BudgetItem, CategoryShare, PendingFile, TrendPoint, TemplateItem, PAYMENT_METHODS,
    accounting_period_range, accounting_previous_range, categories_for_kind, effective_categories,
    format_date, format_file_size, format_money, kind_from_label, kind_label, mom_label,
    parse_accounting_categories, parse_accounting_stats, parse_accounting_trend, parse_budget_alerts,
    parse_budgets, parse_tax_amount, parse_templates, pending_file_from_path, status_from_label,
    status_label, store_attachment, template_tax_amount, template_tax_rate, top_expense_categories,
    trend_bar_height, trend_grid_lines, trend_max, trend_value_y, validate_voucher_form,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Sizable, h_flex, label::Label, v_flex};
use gpui_kit::gpui::relative;
use gpui_kit::base::StyledExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, ElementId, ExternalPaths,
    IntoElement, ObjectFit, PathBuilder, PathPromptOptions, Render, Window, canvas, div, fill, img,
    point, px, size,
};
use serde_json::{Value, json};

const SUCCESS: u32 = 0x10b981;
const DANGER: u32 = 0xf87171;
const WARNING: u32 = 0xf59e0b;
const PRIMARY: u32 = 0x5fc8f5;

/// 语义色随主题适配：浅色主题改用高对比的深色前景，避免亮色文字在白底上发灰。
fn tone(hex: u32) -> gpui_kit::Hsla {
    if super::ui_style::is_light_mode() {
        match hex {
            SUCCESS => super::ui_style::color(0x047857),
            DANGER => super::ui_style::color(0xdc2626),
            WARNING => super::ui_style::color(0xb45309),
            PRIMARY => super::ui_style::color(0x0369a1),
            super::ui_style::MUTED => super::ui_style::muted_c(),
            other => super::ui_style::color(other),
        }
    } else {
        color(hex)
    }
}

#[derive(Clone)]
enum FormAttachment {
    Existing(AttachmentInfo),
    Pending(PendingFile),
}

impl FormAttachment {
    fn name(&self) -> &str {
        match self {
            FormAttachment::Existing(a) => &a.name,
            FormAttachment::Pending(p) => &p.name,
        }
    }
    fn file_type(&self) -> &str {
        match self {
            FormAttachment::Existing(a) => &a.file_type,
            FormAttachment::Pending(p) => &p.file_type,
        }
    }
    fn size(&self) -> u64 {
        match self {
            FormAttachment::Existing(a) => a.size,
            FormAttachment::Pending(p) => p.size,
        }
    }
    fn preview_path(&self) -> String {
        match self {
            FormAttachment::Existing(a) => a.path.clone(),
            FormAttachment::Pending(p) => p.source_path.clone(),
        }
    }
    fn is_image(&self) -> bool {
        self.file_type() == "image"
    }
}

#[derive(Clone)]
struct PreviewState {
    items: Vec<AttachmentInfo>,
    index: usize,
}

#[derive(Clone)]
enum ConfirmKind {
    DeleteRecord { id: String, message: String },
    DeleteBudget { id: String, message: String },
    DeleteCategory { id: String, message: String },
    DeleteTemplate { id: String, message: String },
}

impl ConfirmKind {
    fn message(&self) -> String {
        match self {
            ConfirmKind::DeleteRecord { message, .. }
            | ConfirmKind::DeleteBudget { message, .. }
            | ConfirmKind::DeleteCategory { message, .. }
            | ConfirmKind::DeleteTemplate { message, .. } => message.clone(),
        }
    }
}

fn today_str() -> String { chrono::Local::now().format("%Y-%m-%d").to_string() }
fn first_day_of_month_str() -> String { chrono::Local::now().format("%Y-%m-01").to_string() }

fn modal_card(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .rounded(px(12.))
        .border_1()
        .border_color(super::ui_style::border_c())
        .bg(super::ui_style::card_bg())
}

/// 记账弹窗专用遮罩：occlude 拦截底部页面点击，避免事件穿透触发底层筛选下拉。
fn acc_modal_overlay(id: impl Into<ElementId>, content: impl IntoElement) -> gpui_kit::Stateful<gpui_kit::Div> {
    modal_overlay(id, content).occlude()
}

fn field_label(text: impl Into<gpui_kit::SharedString>, width: f32, right: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    let text: gpui_kit::SharedString = text.into();
    let d = div().id(ElementId::Name(format!("acc-fl-{}", text).into())).w(px(width)).flex_shrink_0().flex().items_center();
    let d = if right { d.justify_end() } else { d };
    d.child(Label::new(text).text_sm().text_color(super::ui_style::muted_c()))
}

fn status_color(status: &str) -> u32 {
    match status {
        "pending" => WARNING,
        "approved" | "confirmed" => SUCCESS,
        "rejected" => DANGER,
        "reimbursed" => PRIMARY,
        _ => super::ui_style::MUTED,
    }
}

fn kpi_card(id: &'static str, label: &str, value: String, col: u32, sub: Option<(String, u32)>) -> AnyElement {
    let mut c = div()
        .id(id)
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(8.))
        .border_1()
        .border_color(super::ui_style::border_c())
        .bg(super::ui_style::card_bg())
        .child(Label::new(label.to_string()).text_xs().text_color(super::ui_style::muted_c()))
        .child(Label::new(value).text_xl().text_color(tone(col)).font_bold());
    if let Some((text, sc)) = sub {
        c = c.child(Label::new(text).text_xs().text_color(tone(sc)));
    }
    c.into_any_element()
}

fn truncate_name(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub struct AccountingView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    records: Vec<AccountingRow>,
    categories: Vec<AccountingCategory>,
    total_records: usize,
    page: usize,
    page_size: usize,
    loading: bool,
    status: String,
    stats: AccountingStats,
    period: String,
    custom_start: String,
    custom_end: String,
    kind_filter: String,
    category_filter: String,
    status_filter: String,
    payment_filter: String,
    entity_filter: String,
    project_filter: String,
    search_filter: String,
    f_entity_filter: gpui_kit::Entity<InputState>,
    f_project_filter: gpui_kit::Entity<InputState>,
    f_search_filter: gpui_kit::Entity<InputState>,
    f_custom_start: gpui_kit::Entity<InputState>,
    f_custom_end: gpui_kit::Entity<InputState>,
    trend: Vec<TrendPoint>,
    trend_loading: bool,
    budgets: Vec<BudgetItem>,
    budget_alerts: Vec<BudgetAlert>,
    templates: Vec<TemplateItem>,
    form_open: bool,
    form_more_open: bool,
    form_id: String,
    form_voucher_number: String,
    form_kind: String,
    form_category: String,
    form_payment: String,
    form_status: String,
    form_attachments: Vec<FormAttachment>,
    form_error: String,
    form_saving: bool,
    f_date: gpui_kit::Entity<InputState>,
    f_amount: gpui_kit::Entity<InputState>,
    f_supplier: gpui_kit::Entity<InputState>,
    f_desc: gpui_kit::Entity<InputState>,
    f_entity: gpui_kit::Entity<InputState>,
    f_project: gpui_kit::Entity<InputState>,
    f_invoice: gpui_kit::Entity<InputState>,
    f_tax: gpui_kit::Entity<InputState>,
    f_approver: gpui_kit::Entity<InputState>,
    preview: Option<PreviewState>,
    budget_open: bool,
    budget_category: String,
    f_budget_amount: gpui_kit::Entity<InputState>,
    category_open: bool,
    new_cat_kind: String,
    f_cat_name: gpui_kit::Entity<InputState>,
    f_cat_icon: gpui_kit::Entity<InputState>,
    templates_open: bool,
    template_editor_open: bool,
    editing_template_id: String,
    tpl_kind: String,
    tpl_category: String,
    tpl_payment: String,
    tpl_entity: String,
    tpl_project: String,
    tpl_error: String,
    f_tpl_name: gpui_kit::Entity<InputState>,
    f_tpl_amount: gpui_kit::Entity<InputState>,
    f_tpl_supplier: gpui_kit::Entity<InputState>,
    f_tpl_tax: gpui_kit::Entity<InputState>,
    f_tpl_desc: gpui_kit::Entity<InputState>,
    confirm: Option<ConfirmKind>,
    d_period: Dropdown,
    d_category_filter: Dropdown,
    d_status_filter: Dropdown,
    d_payment_filter: Dropdown,
    d_form_type: Dropdown,
    d_form_category: Dropdown,
    d_form_payment: Dropdown,
    d_form_status: Dropdown,
    d_budget_category: Dropdown,
    d_cat_type: Dropdown,
    d_tpl_type: Dropdown,
    d_tpl_category: Dropdown,
    d_tpl_payment: Dropdown,
    needs_dropdown_sync: bool,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    records_gen: u64,
    picker: FilePickerState,
}

impl AccountingView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str, dv: &str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(dv.to_string()))
        };
        let f_entity_filter = mk(window, cx, "企业主体/部门", "");
        let f_project_filter = mk(window, cx, "所属项目", "");
        let f_search_filter = mk(window, cx, "搜索备注/发票号/供应商...", "");
        let custom_start = first_day_of_month_str();
        let custom_end = today_str();
        let f_custom_start = mk(window, cx, "开始日期", &custom_start);
        let f_custom_end = mk(window, cx, "结束日期", &custom_end);
        let f_date = mk(window, cx, "YYYY-MM-DD", "");
        let f_amount = mk(window, cx, "0.00", "");
        let f_supplier = mk(window, cx, "供应商/对方（可输入新的）", "");
        let f_desc = mk(window, cx, "备注说明", "");
        let f_entity = mk(window, cx, "企业主体/部门", "");
        let f_project = mk(window, cx, "所属项目", "");
        let f_invoice = mk(window, cx, "发票号码", "");
        let f_tax = mk(window, cx, "0.00", "");
        let f_approver = mk(window, cx, "审批人", "");
        let f_budget_amount = mk(window, cx, "预算金额", "");
        let f_cat_name = mk(window, cx, "分类名称", "");
        let f_cat_icon = mk(window, cx, "📌", "📌");
        let f_tpl_name = mk(window, cx, "如：月租服务器", "");
        let f_tpl_amount = mk(window, cx, "0.00", "");
        let f_tpl_supplier = mk(window, cx, "供应商", "");
        let f_tpl_tax = mk(window, cx, "0", "");
        let f_tpl_desc = mk(window, cx, "说明", "");

        let dummy = |window: &mut Window, cx: &mut Context<Self>, label: &str| {
            Dropdown::new(vec![label.to_string()], Some(0), window, cx)
        };

        let mut view = Self {
            bridge,
            window: window.window_handle(),
            records: Vec::new(),
            categories: Vec::new(),
            total_records: 0,
            page: 1,
            page_size: 50,
            loading: false,
            status: "正在加载账目…".into(),
            stats: AccountingStats::default(),
            period: "month".into(),
            custom_start,
            custom_end,
            kind_filter: "all".into(),
            category_filter: String::new(),
            status_filter: String::new(),
            payment_filter: String::new(),
            entity_filter: String::new(),
            project_filter: String::new(),
            search_filter: String::new(),
            f_entity_filter,
            f_project_filter,
            f_search_filter,
            f_custom_start,
            f_custom_end,
            trend: Vec::new(),
            trend_loading: false,
            budgets: Vec::new(),
            budget_alerts: Vec::new(),
            templates: Vec::new(),
            form_open: false,
            form_more_open: false,
            form_id: String::new(),
            form_voucher_number: String::new(),
            form_kind: "expense".into(),
            form_category: String::new(),
            form_payment: String::new(),
            form_status: "pending".into(),
            form_attachments: Vec::new(),
            form_error: String::new(),
            form_saving: false,
            f_date,
            f_amount,
            f_supplier,
            f_desc,
            f_entity,
            f_project,
            f_invoice,
            f_tax,
            f_approver,
            preview: None,
            budget_open: false,
            budget_category: String::new(),
            f_budget_amount,
            category_open: false,
            new_cat_kind: "expense".into(),
            f_cat_name,
            f_cat_icon,
            templates_open: false,
            template_editor_open: false,
            editing_template_id: String::new(),
            tpl_kind: "expense".into(),
            tpl_category: String::new(),
            tpl_payment: String::new(),
            tpl_entity: String::new(),
            tpl_project: String::new(),
            tpl_error: String::new(),
            f_tpl_name,
            f_tpl_amount,
            f_tpl_supplier,
            f_tpl_tax,
            f_tpl_desc,
            confirm: None,
            d_period: dummy(window, cx, "本月"),
            d_category_filter: dummy(window, cx, "全部分类"),
            d_status_filter: dummy(window, cx, "全部状态"),
            d_payment_filter: dummy(window, cx, "全部付款方式"),
            d_form_type: dummy(window, cx, "支出"),
            d_form_category: dummy(window, cx, "选择分类"),
            d_form_payment: dummy(window, cx, "选择付款方式"),
            d_form_status: dummy(window, cx, "待审批"),
            d_budget_category: dummy(window, cx, "选择分类"),
            d_cat_type: dummy(window, cx, "支出"),
            d_tpl_type: dummy(window, cx, "支出"),
            d_tpl_category: dummy(window, cx, "选择分类"),
            d_tpl_payment: dummy(window, cx, "选择"),
            needs_dropdown_sync: true,
            pending_inputs: Vec::new(),
            records_gen: 0,
            picker: FilePickerState::new("acc-fp"),
        };

        // 筛选输入（防抖由 records_gen 保证最后一次生效）
        cx.subscribe(&view.f_search_filter, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_filter = this.f_search_filter.read(cx).value().to_string();
                this.page = 1;
                this.reload_records(cx);
            }
        }).detach();
        cx.subscribe(&view.f_entity_filter, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.entity_filter = this.f_entity_filter.read(cx).value().to_string();
                this.page = 1;
                this.reload_records(cx);
            }
        }).detach();
        cx.subscribe(&view.f_project_filter, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.project_filter = this.f_project_filter.read(cx).value().to_string();
                this.page = 1;
                this.reload_records(cx);
            }
        }).detach();
        cx.subscribe(&view.f_custom_start, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.custom_start = this.f_custom_start.read(cx).value().to_string();
                if this.period == "custom" { this.page = 1; this.reload_data(cx); }
            }
        }).detach();
        cx.subscribe(&view.f_custom_end, |this, _i, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.custom_end = this.f_custom_end.read(cx).value().to_string();
                if this.period == "custom" { this.page = 1; this.reload_data(cx); }
            }
        }).detach();

        view.sync_dropdowns(window, cx);
        view.reload(cx);
        view
    }

    fn queue_input(&mut self, input: &gpui_kit::Entity<InputState>, value: &str) {
        self.pending_inputs.push((input.clone(), value.to_string()));
    }

    fn input_value(&self, input: &gpui_kit::Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn effective_categories(&self) -> Vec<AccountingCategory> {
        effective_categories(&self.categories)
    }

    fn filtered_effective_categories(&self) -> Vec<AccountingCategory> {
        let eff = self.effective_categories();
        if self.kind_filter == "all" || self.kind_filter.is_empty() { eff } else { categories_for_kind(&eff, &self.kind_filter) }
    }

    fn total_pages(&self) -> usize {
        ((self.total_records + self.page_size.saturating_sub(1)) / self.page_size.max(1)).max(1)
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = false;

        // 统计周期
        let period_opts: Vec<String> = ["本月", "上月", "本季度", "本年", "自定义"].iter().map(|s| s.to_string()).collect();
        let period_sel = match self.period.as_str() {
            "lastMonth" => 1, "quarter" => 2, "year" => 3, "custom" => 4, _ => 0,
        };
        self.d_period = Dropdown::new(period_opts, Some(period_sel), window, cx);
        on_select_confirm(&self.d_period.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.period = match label.as_str() {
                    "上月" => "lastMonth", "本季度" => "quarter", "本年" => "year", "自定义" => "custom", _ => "month",
                }.into();
                v.page = 1;
                v.reload_data(cx);
            }
        });

        // 分类筛选（随收支类型联动）
        let eff = effective_categories(&self.categories);
        let cat_src = if self.kind_filter == "all" || self.kind_filter.is_empty() { eff.clone() } else { categories_for_kind(&eff, &self.kind_filter) };
        if !self.category_filter.is_empty() && !cat_src.iter().any(|c| c.name == self.category_filter) {
            self.category_filter.clear();
        }
        let mut cat_opts = vec!["全部分类".to_string()];
        cat_opts.extend(cat_src.iter().map(|c| c.name.clone()));
        let cat_sel = if self.category_filter.is_empty() { 0 } else { cat_src.iter().position(|c| c.name == self.category_filter).map(|i| i + 1).unwrap_or(0) };
        self.d_category_filter = Dropdown::new(cat_opts, Some(cat_sel), window, cx);
        on_select_confirm(&self.d_category_filter.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.category_filter = if label == "全部分类" { String::new() } else { label };
                v.page = 1;
                v.reload_records(cx);
            }
        });

        // 审批状态筛选
        let status_opts: Vec<String> = ["全部状态", "待审批", "已审批", "已驳回", "已报销"].iter().map(|s| s.to_string()).collect();
        let status_sel = match self.status_filter.as_str() { "pending" => 1, "approved" => 2, "rejected" => 3, "reimbursed" => 4, _ => 0 };
        self.d_status_filter = Dropdown::new(status_opts, Some(status_sel), window, cx);
        on_select_confirm(&self.d_status_filter.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.status_filter = match label.as_str() {
                    "待审批" => "pending", "已审批" => "approved", "已驳回" => "rejected", "已报销" => "reimbursed", _ => "",
                }.into();
                v.page = 1;
                v.reload_records(cx);
            }
        });

        // 付款方式筛选
        let mut pay_opts = vec!["全部付款方式".to_string()];
        pay_opts.extend(PAYMENT_METHODS.iter().map(|m| m.to_string()));
        let pay_sel = if self.payment_filter.is_empty() { 0 } else { PAYMENT_METHODS.iter().position(|m| *m == self.payment_filter).map(|i| i + 1).unwrap_or(0) };
        self.d_payment_filter = Dropdown::new(pay_opts, Some(pay_sel), window, cx);
        on_select_confirm(&self.d_payment_filter.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.payment_filter = if label == "全部付款方式" { String::new() } else { label };
                v.page = 1;
                v.reload_records(cx);
            }
        });

        // 凭证表单：类型（中文标签标准下拉）
        self.d_form_type = Dropdown::new(vec!["支出".into(), "收入".into()], Some(if self.form_kind == "income" { 1 } else { 0 }), window, cx);
        on_select_confirm(&self.d_form_type.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let k = kind_from_label(&label);
                if v.form_kind != k {
                    v.form_kind = k.to_string();
                    v.form_category.clear();
                    v.needs_dropdown_sync = true;
                }
                cx.notify();
            }
        });

        // 表单分类（按类型联动；编辑时保留库内旧值即使不在内置列表）
        let form_cat_src = categories_for_kind(&eff, &self.form_kind);
        let mut form_cat_opts = vec!["选择分类".to_string()];
        form_cat_opts.extend(form_cat_src.iter().map(|c| c.name.clone()));
        if !self.form_category.is_empty() && !form_cat_opts.iter().any(|n| n == &self.form_category) {
            form_cat_opts.push(self.form_category.clone());
        }
        let form_cat_sel = if self.form_category.is_empty() { 0 } else { form_cat_opts.iter().position(|n| n == &self.form_category).unwrap_or(0) };
        self.d_form_category = Dropdown::new(form_cat_opts, Some(form_cat_sel), window, cx);
        on_select_confirm(&self.d_form_category.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.form_category = if label == "选择分类" { String::new() } else { label };
                cx.notify();
            }
        });

        // 表单付款方式
        let mut form_pay_opts = vec!["选择付款方式".to_string()];
        form_pay_opts.extend(PAYMENT_METHODS.iter().map(|m| m.to_string()));
        let form_pay_sel = if self.form_payment.is_empty() { 0 } else { PAYMENT_METHODS.iter().position(|m| *m == self.form_payment).map(|i| i + 1).unwrap_or(0) };
        self.d_form_payment = Dropdown::new(form_pay_opts, Some(form_pay_sel), window, cx);
        on_select_confirm(&self.d_form_payment.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.form_payment = if label == "选择付款方式" { String::new() } else { label };
                cx.notify();
            }
        });

        // 表单审批状态
        let form_status_opts: Vec<String> = ["待审批", "已审批", "已驳回", "已报销"].iter().map(|s| s.to_string()).collect();
        let form_status_sel = match self.form_status.as_str() { "approved" => 1, "rejected" => 2, "reimbursed" => 3, _ => 0 };
        self.d_form_status = Dropdown::new(form_status_opts, Some(form_status_sel), window, cx);
        on_select_confirm(&self.d_form_status.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.form_status = status_from_label(&label).to_string();
                cx.notify();
            }
        });

        // 预算分类（支出分类）
        let expense_names: Vec<String> = categories_for_kind(&eff, "expense").iter().map(|c| c.name.clone()).collect();
        if !self.budget_category.is_empty() && !expense_names.iter().any(|n| n == &self.budget_category) {
            self.budget_category.clear();
        }
        let mut budget_opts = vec!["选择分类".to_string()];
        budget_opts.extend(expense_names.iter().cloned());
        let budget_sel = if self.budget_category.is_empty() { 0 } else { expense_names.iter().position(|n| n == &self.budget_category).map(|i| i + 1).unwrap_or(0) };
        self.d_budget_category = Dropdown::new(budget_opts, Some(budget_sel), window, cx);
        on_select_confirm(&self.d_budget_category.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.budget_category = if label == "选择分类" { String::new() } else { label };
                cx.notify();
            }
        });

        // 分类管理：类型下拉
        self.d_cat_type = Dropdown::new(vec!["支出".into(), "收入".into()], Some(if self.new_cat_kind == "income" { 1 } else { 0 }), window, cx);
        on_select_confirm(&self.d_cat_type.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.new_cat_kind = kind_from_label(&label).to_string();
                cx.notify();
            }
        });

        // 模板编辑器：类型 / 分类 / 付款方式
        self.d_tpl_type = Dropdown::new(vec!["支出".into(), "收入".into()], Some(if self.tpl_kind == "income" { 1 } else { 0 }), window, cx);
        on_select_confirm(&self.d_tpl_type.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let k = kind_from_label(&label);
                if v.tpl_kind != k {
                    v.tpl_kind = k.to_string();
                    v.tpl_category.clear();
                    v.needs_dropdown_sync = true;
                }
                cx.notify();
            }
        });
        let tpl_cat_src = categories_for_kind(&eff, &self.tpl_kind);
        let mut tpl_cat_opts = vec!["选择分类".to_string()];
        tpl_cat_opts.extend(tpl_cat_src.iter().map(|c| c.name.clone()));
        if !self.tpl_category.is_empty() && !tpl_cat_opts.iter().any(|n| n == &self.tpl_category) {
            tpl_cat_opts.push(self.tpl_category.clone());
        }
        let tpl_cat_sel = if self.tpl_category.is_empty() { 0 } else { tpl_cat_opts.iter().position(|n| n == &self.tpl_category).unwrap_or(0) };
        self.d_tpl_category = Dropdown::new(tpl_cat_opts, Some(tpl_cat_sel), window, cx);
        on_select_confirm(&self.d_tpl_category.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.tpl_category = if label == "选择分类" { String::new() } else { label };
                cx.notify();
            }
        });
        let mut tpl_pay_opts = vec!["选择".to_string()];
        tpl_pay_opts.extend(PAYMENT_METHODS.iter().map(|m| m.to_string()));
        let tpl_pay_sel = if self.tpl_payment.is_empty() { 0 } else { PAYMENT_METHODS.iter().position(|m| *m == self.tpl_payment).map(|i| i + 1).unwrap_or(0) };
        self.d_tpl_payment = Dropdown::new(tpl_pay_opts, Some(tpl_pay_sel), window, cx);
        on_select_confirm(&self.d_tpl_payment.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.tpl_payment = if label == "选择" { String::new() } else { label };
                cx.notify();
            }
        });
    }

    fn build_query(&self) -> AccountingQuery {
        let today = chrono::Local::now().date_naive();
        let (start_date, end_date) = accounting_period_range(&self.period, &self.custom_start, &self.custom_end, today);
        AccountingQuery {
            start_date,
            end_date,
            page: self.page,
            page_size: self.page_size,
            kind: self.kind_filter.clone(),
            category: self.category_filter.clone(),
            status: self.status_filter.clone(),
            payment_method: self.payment_filter.clone(),
            entity: self.entity_filter.trim().to_string(),
            project: self.project_filter.trim().to_string(),
            search: self.search_filter.trim().to_string(),
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_categories(cx);
        self.reload_records(cx);
        self.reload_stats(cx);
        self.reload_trend(cx);
        self.reload_budgets(cx);
        self.reload_templates(cx);
    }

    fn reload_data(&mut self, cx: &mut Context<Self>) {
        self.reload_records(cx);
        self.reload_stats(cx);
    }

    fn reload_records(&mut self, cx: &mut Context<Self>) {
        let seq = self.records_gen.wrapping_add(1);
        self.records_gen = seq;
        self.loading = true;
        cx.notify();
        let params = self.build_query().to_params();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.get_accounting_records(params).await }, move |res, app| {
            handle.update(app, |this, cx| {
                if this.records_gen != seq { return; }
                this.loading = false;
                match res {
                    Ok(v) => {
                        let arr = v.get("records").and_then(Value::as_array).cloned().unwrap_or_default();
                        this.records = arr.iter().map(AccountingRow::from_value).collect();
                        this.total_records = v.get("total").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(this.records.len());
                        this.status = format!("账目 {} 条 · 分类 {} 个", this.total_records, effective_categories(&this.categories).len());
                    }
                    Err(e) => this.status = format!("读取账目失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn reload_stats(&mut self, cx: &mut Context<Self>) {
        let today = chrono::Local::now().date_naive();
        let cur_range = accounting_period_range(&self.period, &self.custom_start, &self.custom_end, today);
        let prev_range = accounting_previous_range(&self.period, today);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let cur = core.get_accounting_stats(json!({"startDate": cur_range.0, "endDate": cur_range.1})).await?;
            let prev = match prev_range {
                Some((s, e)) => Some(core.get_accounting_stats(json!({"startDate": s, "endDate": e})).await?),
                None => None,
            };
            Ok((cur, prev, cur_range.0, cur_range.1))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((cur, prev, start, end)) => {
                        this.stats = parse_accounting_stats(&cur, prev.as_ref(), &start, &end);
                    }
                    Err(e) => this.status = format!("加载统计失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn reload_categories(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move { core.get_accounting_categories().await }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(v) => {
                        this.categories = parse_accounting_categories(&v);
                        this.needs_dropdown_sync = true;
                    }
                    Err(e) => this.status = format!("加载分类失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn reload_trend(&mut self, cx: &mut Context<Self>) {
        self.trend_loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move { core.get_accounting_trend(12).await }, move |res, app| {
            handle.update(app, |this, cx| {
                this.trend_loading = false;
                match res {
                    Ok(v) => this.trend = parse_accounting_trend(&v),
                    Err(e) => this.status = format!("加载趋势失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn reload_budgets(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let (b, a) = tokio::join!(core.get_budgets(), core.check_budget_alerts());
            Ok((b?, a?))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((b, a)) => {
                        this.budgets = parse_budgets(&b);
                        this.budget_alerts = parse_budget_alerts(&a);
                    }
                    Err(e) => this.status = format!("加载预算失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn reload_templates(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move { core.get_templates().await }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(v) => this.templates = parse_templates(&v),
                    Err(e) => this.status = format!("加载模板失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn open_form(&mut self, row: Option<AccountingRow>, cx: &mut Context<Self>) {
        self.form_error.clear();
        self.form_saving = false;
        self.form_more_open = false;
        self.form_attachments.clear();
        let (id, date, kind, category, amount, desc, status, entity, project, supplier, invoice, tax, payment, approver, voucher, attachments) = match row {
            Some(r) => {
                let tax_str = match r.tax_amount { Some(v) if v > 0.0 => format_money(v), _ => String::new() };
                (r.id, r.date, r.kind, r.category, if r.amount > 0.0 { format_money(r.amount) } else { String::new() }, r.description, r.status, r.entity, r.project, r.supplier, r.invoice_number, tax_str, r.payment_method, r.approver, r.voucher_number, r.attachments)
            }
            None => (
                String::new(), today_str(), "expense".into(), String::new(), String::new(), String::new(), "pending".into(),
                String::new(), String::new(), String::new(), String::new(), String::new(), String::new(), String::new(), String::new(), Vec::new(),
            ),
        };
        self.form_id = id;
        self.form_voucher_number = voucher;
        let normalized_status = match status.as_str() {
            "approved" | "rejected" | "reimbursed" | "pending" => status.clone(),
            _ => "pending".into(),
        };
        self.form_kind = if kind == "income" { "income".into() } else { "expense".into() };
        self.form_category = category;
        self.form_payment = payment;
        self.form_status = normalized_status;
        self.form_attachments = attachments.into_iter().map(FormAttachment::Existing).collect();

        let inp = self.f_date.clone(); self.queue_input(&inp, &date);
        let inp = self.f_amount.clone(); self.queue_input(&inp, &amount);
        let inp = self.f_supplier.clone(); self.queue_input(&inp, &supplier);
        let inp = self.f_desc.clone(); self.queue_input(&inp, &desc);
        let inp = self.f_entity.clone(); self.queue_input(&inp, &entity);
        let inp = self.f_project.clone(); self.queue_input(&inp, &project);
        let inp = self.f_invoice.clone(); self.queue_input(&inp, &invoice);
        let inp = self.f_tax.clone(); self.queue_input(&inp, &tax);
        let inp = self.f_approver.clone(); self.queue_input(&inp, &approver);

        self.form_open = true;
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn open_form_with_more(&mut self, cx: &mut Context<Self>) {
        self.open_form(None, cx);
        self.form_more_open = true;
        cx.notify();
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form_open = false;
        self.form_id.clear();
        self.form_error.clear();
        self.form_saving = false;
        self.form_attachments.clear();
        cx.notify();
    }

    pub fn add_attachment_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            match pending_file_from_path(&path) {
                Ok(pf) => self.form_attachments.push(FormAttachment::Pending(pf)),
                Err(e) => self.form_error = e,
            }
        }
        cx.notify();
    }

    pub fn pick_attachments(&mut self, cx: &mut Context<Self>) {
        self.picker.open("选择凭证附件", false, &["jpg", "jpeg", "png", "gif", "webp", "pdf"], "");
        cx.notify();
    }

    fn remove_attachment(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx < self.form_attachments.len() {
            self.form_attachments.remove(idx);
            cx.notify();
        }
    }

    fn save_template_from_form(&mut self, cx: &mut Context<Self>) {
        let date = self.input_value(&self.f_date, cx);
        let amount_raw = self.input_value(&self.f_amount, cx);
        if let Err(e) = validate_voucher_form(&date, &self.form_category, &amount_raw) {
            self.form_error = e;
            cx.notify();
            return;
        }
        let amount = validate_voucher_form(&date, &self.form_category, &amount_raw).unwrap_or(0.0);
        let tax = parse_tax_amount(&self.input_value(&self.f_tax, cx)).ok().flatten();
        let rate = template_tax_rate(tax, amount);
        self.editing_template_id.clear();
        self.tpl_kind = self.form_kind.clone();
        self.tpl_category = self.form_category.clone();
        self.tpl_payment = self.form_payment.clone();
        self.tpl_entity = self.input_value(&self.f_entity, cx);
        self.tpl_project = self.input_value(&self.f_project, cx);
        self.tpl_error.clear();
        let name = self.form_category.clone();
        let supplier = self.input_value(&self.f_supplier, cx);
        let desc = self.input_value(&self.f_desc, cx);
        let amount_str = format_money(amount);
        let rate_str = if rate > 0.0 { format!("{}", rate as i64) } else { String::new() };
        let inp = self.f_tpl_name.clone(); self.queue_input(&inp, &name);
        let inp = self.f_tpl_amount.clone(); self.queue_input(&inp, &amount_str);
        let inp = self.f_tpl_supplier.clone(); self.queue_input(&inp, &supplier);
        let inp = self.f_tpl_tax.clone(); self.queue_input(&inp, &rate_str);
        let inp = self.f_tpl_desc.clone(); self.queue_input(&inp, &desc);
        self.template_editor_open = true;
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn save_form(&mut self, cx: &mut Context<Self>) {
        if self.form_saving { return; }
        let date = self.input_value(&self.f_date, cx).trim().to_string();
        let amount_raw = self.input_value(&self.f_amount, cx);
        let amount = match validate_voucher_form(&date, &self.form_category, &amount_raw) {
            Ok(v) => v,
            Err(e) => { self.form_error = e; cx.notify(); return; }
        };
        let tax_amount = match parse_tax_amount(&self.input_value(&self.f_tax, cx)) {
            Ok(v) => v,
            Err(e) => { self.form_error = format!("税额错误: {}", e); cx.notify(); return; }
        };
        let attachments_src = self.form_attachments.clone();
        let mut attachments: Vec<AttachmentInfo> = Vec::new();
        for att in attachments_src {
            match att {
                FormAttachment::Existing(a) => attachments.push(a),
                FormAttachment::Pending(pf) => {
                    match store_attachment(self.bridge.core().app_dir(), Path::new(&pf.source_path), &pf.name) {
                        Ok(info) => attachments.push(info),
                        Err(e) => {
                            self.form_error = format!("附件保存失败: {}", e);
                            cx.notify();
                            return;
                        }
                    }
                }
            }
        }
        let is_edit = !self.form_id.is_empty();
        let id = if is_edit { self.form_id.clone() } else { format!("acc_{}", uuid::Uuid::new_v4().simple()) };
        let row = AccountingRow {
            id: id.clone(),
            date,
            kind: self.form_kind.clone(),
            category: self.form_category.trim().to_string(),
            amount,
            description: self.input_value(&self.f_desc, cx).trim().to_string(),
            status: if self.form_status.is_empty() { "pending".into() } else { self.form_status.clone() },
            voucher_number: self.form_voucher_number.clone(),
            entity: self.input_value(&self.f_entity, cx).trim().to_string(),
            project: self.input_value(&self.f_project, cx).trim().to_string(),
            supplier: self.input_value(&self.f_supplier, cx).trim().to_string(),
            invoice_number: self.input_value(&self.f_invoice, cx).trim().to_string(),
            tax_amount,
            payment_method: self.form_payment.clone(),
            approver: self.input_value(&self.f_approver, cx).trim().to_string(),
            attachments,
            ..Default::default()
        };
        let params = row.to_core_params();
        self.form_saving = true;
        self.form_error.clear();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let id_for_update = id.clone();
        bridge.request(cx, move |core| async move {
            if is_edit {
                core.update_accounting_record(&id_for_update, params).await.map(|_| ())
            } else {
                core.add_accounting_record(params).await.map(|_| ())
            }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.form_saving = false;
                match res {
                    Ok(_) => {
                        this.status = if is_edit { "凭证已更新".into() } else { "凭证已添加".into() };
                        this.form_open = false;
                        this.form_id.clear();
                        this.form_error.clear();
                        this.form_attachments.clear();
                        this.needs_dropdown_sync = true;
                        this.reload(cx);
                    }
                    Err(e) => this.form_error = format!("保存失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn approve_record(&mut self, id: String, new_status: &'static str, cx: &mut Context<Self>) {
        let label = status_label(new_status);
        self.status = format!("正在更新状态为 {}…", label);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.update_accounting_record(&id, json!({"status": new_status})).await.map(|_| ())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res {
                    Ok(_) => format!("状态已更新为: {}", label),
                    Err(e) => format!("状态更新失败: {}", e),
                };
                this.reload(cx);
            });
        });
    }

    fn request_delete_record(&mut self, row: &AccountingRow, cx: &mut Context<Self>) {
        let message = format!("确定删除 {} 的 {} ¥{} 记录？", row.date, row.category, format_money(row.amount));
        self.confirm = Some(ConfirmKind::DeleteRecord { id: row.id.clone(), message });
        cx.notify();
    }

    fn execute_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.take() else { return; };
        let handle = cx.entity().clone();
        match c {
            ConfirmKind::DeleteRecord { id, .. } => {
                self.status = "正在删除账目…".into();
                cx.notify();
                let bridge = self.bridge.clone();
                bridge.request(cx, move |core| async move { core.delete_accounting_record(&id).await.map(|_| ()) }, move |res, app| {
                    handle.update(app, |this, cx| {
                        this.status = match res { Ok(_) => "记录已删除".into(), Err(e) => format!("删除失败: {}", e) };
                        this.reload(cx);
                    });
                });
            }
            ConfirmKind::DeleteBudget { id, .. } => {
                let bridge = self.bridge.clone();
                bridge.request(cx, move |core| async move { core.delete_budget(&id).await.map(|_| ()) }, move |res, app| {
                    handle.update(app, |this, cx| {
                        this.status = match res { Ok(_) => "预算已删除".into(), Err(e) => format!("删除失败: {}", e) };
                        this.reload_budgets(cx);
                        cx.notify();
                    });
                });
            }
            ConfirmKind::DeleteCategory { id, .. } => {
                let bridge = self.bridge.clone();
                bridge.request(cx, move |core| async move { core.delete_accounting_category(&id).await.map(|_| ()) }, move |res, app| {
                    handle.update(app, |this, cx| {
                        this.status = match res { Ok(_) => "分类已删除".into(), Err(e) => format!("删除失败: {}", e) };
                        this.reload_categories(cx);
                        cx.notify();
                    });
                });
            }
            ConfirmKind::DeleteTemplate { id, .. } => {
                let bridge = self.bridge.clone();
                bridge.request(cx, move |core| async move { core.delete_template(&id).await.map(|_| ()) }, move |res, app| {
                    handle.update(app, |this, cx| {
                        this.status = match res { Ok(_) => "模板已删除".into(), Err(e) => format!("删除失败: {}", e) };
                        this.reload_templates(cx);
                        cx.notify();
                    });
                });
            }
        }
    }

    fn add_budget(&mut self, cx: &mut Context<Self>) {
        let category = self.budget_category.trim().to_string();
        let amount_raw = self.input_value(&self.f_budget_amount, cx);
        let amount = match crate::w6_state::validate_amount(&amount_raw) {
            Ok(v) if v > 0.0 && !category.is_empty() => v,
            _ => { self.status = "请选择分类并填写大于 0 的预算金额".into(); cx.notify(); return; }
        };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.add_budget(json!({"category": category, "amount": amount, "period": "monthly"})).await.map(|_| ())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(_) => {
                        this.status = "预算已添加".into();
                        this.budget_category.clear();
                        let inp = this.f_budget_amount.clone();
                        this.queue_input(&inp, "");
                        this.needs_dropdown_sync = true;
                    }
                    Err(e) => this.status = format!("添加失败: {}", e),
                }
                this.reload_budgets(cx);
                cx.notify();
            });
        });
    }

    fn add_category(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.f_cat_name, cx).trim().to_string();
        if name.is_empty() { return; }
        let icon_raw = self.input_value(&self.f_cat_icon, cx).trim().to_string();
        let icon = if icon_raw.is_empty() { "📌".to_string() } else { icon_raw };
        let kind = self.new_cat_kind.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.add_accounting_category(json!({"name": name, "type": kind, "icon": icon, "sortOrder": 99})).await.map(|_| ())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(_) => {
                        this.status = "分类已添加".into();
                        let inp = this.f_cat_name.clone();
                        this.queue_input(&inp, "");
                        this.needs_dropdown_sync = true;
                    }
                    Err(e) => this.status = format!("添加失败: {}", e),
                }
                this.reload_categories(cx);
                cx.notify();
            });
        });
    }

    fn use_template(&mut self, tpl: TemplateItem, cx: &mut Context<Self>) {
        self.templates_open = false;
        self.form_error.clear();
        self.form_saving = false;
        self.form_more_open = false;
        self.form_attachments.clear();
        self.form_id.clear();
        self.form_voucher_number.clear();
        self.form_kind = tpl.kind.clone();
        self.form_category = tpl.category.clone();
        self.form_payment = tpl.payment_method.clone();
        self.form_status = "pending".into();
        let date = today_str();
        let amount_str = if tpl.amount > 0.0 { format_money(tpl.amount) } else { String::new() };
        let tax_amt = template_tax_amount(tpl.amount, tpl.tax_rate);
        let tax_str = if tax_amt > 0.0 { format_money(tax_amt) } else { String::new() };
        let inp = self.f_date.clone(); self.queue_input(&inp, &date);
        let inp = self.f_amount.clone(); self.queue_input(&inp, &amount_str);
        let inp = self.f_supplier.clone(); self.queue_input(&inp, &tpl.supplier);
        let inp = self.f_desc.clone(); self.queue_input(&inp, &tpl.description);
        let inp = self.f_entity.clone(); self.queue_input(&inp, &tpl.entity);
        let inp = self.f_project.clone(); self.queue_input(&inp, &tpl.project);
        let inp = self.f_invoice.clone(); self.queue_input(&inp, "");
        let inp = self.f_tax.clone(); self.queue_input(&inp, &tax_str);
        let inp = self.f_approver.clone(); self.queue_input(&inp, "");
        self.form_open = true;
        self.needs_dropdown_sync = true;
        cx.notify();
        let id = tpl.id.clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.use_template(&id).await.map(|_| ()) }, |_, _| {});
    }

    fn edit_template(&mut self, tpl: TemplateItem, cx: &mut Context<Self>) {
        self.editing_template_id = tpl.id.clone();
        self.tpl_kind = tpl.kind.clone();
        self.tpl_category = tpl.category.clone();
        self.tpl_payment = tpl.payment_method.clone();
        self.tpl_entity = tpl.entity.clone();
        self.tpl_project = tpl.project.clone();
        self.tpl_error.clear();
        let amount_str = if tpl.amount > 0.0 { format_money(tpl.amount) } else { String::new() };
        let rate_str = if tpl.tax_rate > 0.0 { format!("{}", tpl.tax_rate) } else { String::new() };
        let inp = self.f_tpl_name.clone(); self.queue_input(&inp, &tpl.name);
        let inp = self.f_tpl_amount.clone(); self.queue_input(&inp, &amount_str);
        let inp = self.f_tpl_supplier.clone(); self.queue_input(&inp, &tpl.supplier);
        let inp = self.f_tpl_tax.clone(); self.queue_input(&inp, &rate_str);
        let inp = self.f_tpl_desc.clone(); self.queue_input(&inp, &tpl.description);
        self.template_editor_open = true;
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn save_template(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.f_tpl_name, cx).trim().to_string();
        let amount_raw = self.input_value(&self.f_tpl_amount, cx);
        let amount = match crate::w6_state::validate_amount(&amount_raw) {
            Ok(v) if v > 0.0 => v,
            _ => { self.tpl_error = "请填写模板名称、分类和金额".into(); cx.notify(); return; }
        };
        if name.is_empty() || self.tpl_category.trim().is_empty() {
            self.tpl_error = "请填写模板名称、分类和金额".into();
            cx.notify();
            return;
        }
        let rate_raw = self.input_value(&self.f_tpl_tax, cx);
        let tax_rate = if rate_raw.trim().is_empty() { 0.0 } else {
            match rate_raw.trim().parse::<f64>() {
                Ok(v) if v.is_finite() && (0.0..=100.0).contains(&v) => v,
                _ => { self.tpl_error = "税率(%) 应为 0-100 的数字".into(); cx.notify(); return; }
            }
        };
        let payload = json!({
            "name": name,
            "content": "",
            "type": self.tpl_kind,
            "category": self.tpl_category,
            "amount": amount,
            "description": self.input_value(&self.f_tpl_desc, cx).trim().to_string(),
            "entity": self.tpl_entity,
            "project": self.tpl_project,
            "supplier": self.input_value(&self.f_tpl_supplier, cx).trim().to_string(),
            "payment_method": self.tpl_payment,
            "tax_rate": tax_rate,
        });
        let editing_id = if self.editing_template_id.is_empty() { None } else { Some(self.editing_template_id.clone()) };
        let is_edit = editing_id.is_some();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        self.tpl_error.clear();
        bridge.request(cx, move |core| async move {
            match editing_id {
                Some(id) => core.update_template(&id, payload).await.map(|_| ()),
                None => core.add_template(payload).await.map(|_| ()),
            }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(_) => {
                        this.status = if is_edit { "模板已更新".into() } else { "模板已保存".into() };
                        this.template_editor_open = false;
                        this.editing_template_id.clear();
                        this.reload_templates(cx);
                    }
                    Err(e) => this.tpl_error = format!("保存失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn export_csv(&mut self, cx: &mut Context<Self>) {
        let today = chrono::Local::now().date_naive();
        let (start_date, end_date) = accounting_period_range(&self.period, &self.custom_start, &self.custom_end, today);
        let params = AccountingQuery {
            start_date: start_date.clone(), end_date: end_date.clone(), page: 1, page_size: 99999,
            kind: self.kind_filter.clone(), category: self.category_filter.clone(),
            status: self.status_filter.clone(), payment_method: self.payment_filter.clone(),
            entity: self.entity_filter.trim().to_string(), project: self.project_filter.trim().to_string(),
            search: self.search_filter.trim().to_string(),
        }.to_params();
        self.status = "正在导出账本…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let app_dir = self.bridge.core().app_dir().to_path_buf();
        bridge.request(cx, move |core| async move { core.export_accounting_csv(params).await }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(Value::String(csv)) => {
                        if csv.trim().is_empty() || csv.lines().count() <= 1 {
                            this.status = "没有可导出的数据".into();
                        } else {
                            let dir = app_dir.join("exports");
                            let _ = std::fs::create_dir_all(&dir);
                            let path = dir.join(format!("账本_{}_{}.csv", start_date, end_date));
                            let mut content = String::from("\u{feff}");
                            content.push_str(&csv);
                            this.status = match std::fs::write(&path, content) {
                                Ok(_) => format!("账本已导出: {}", path.display()),
                                Err(e) => format!("导出失败: {}", e),
                            };
                        }
                    }
                    Ok(_) => this.status = "没有可导出的数据".into(),
                    Err(e) => this.status = format!("导出失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn open_preview(&mut self, att: AttachmentInfo, gallery: Vec<AttachmentInfo>, index: usize, cx: &mut Context<Self>) {
        let items = if gallery.is_empty() { vec![att] } else { gallery };
        let idx = index.min(items.len().saturating_sub(1));
        self.preview = Some(PreviewState { items, index: idx });
        cx.notify();
    }

    fn close_preview(&mut self, cx: &mut Context<Self>) {
        self.preview = None;
        cx.notify();
    }

    fn preview_step(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(p) = self.preview.as_mut() {
            let max = p.items.len().saturating_sub(1) as i32;
            p.index = (p.index as i32 + delta).clamp(0, max) as usize;
            cx.notify();
        }
    }

    // ---- demo 钩子辅助（shell.rs 延迟调用） ----
    pub fn demo_open_budget(&mut self, cx: &mut Context<Self>) {
        self.reload_budgets(cx);
        self.budget_open = true;
        cx.notify();
    }

    pub fn demo_open_category(&mut self, cx: &mut Context<Self>) {
        self.reload_categories(cx);
        self.category_open = true;
        cx.notify();
    }

    pub fn demo_open_templates(&mut self, cx: &mut Context<Self>) {
        self.reload_templates(cx);
        self.templates_open = true;
        cx.notify();
    }

    pub fn demo_open_edit_first(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.records.first().cloned() {
            self.open_form(Some(r), cx);
        } else {
            self.open_form(None, cx);
        }
    }

    pub fn demo_open_delete_confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.records.first().cloned() {
            self.request_delete_record(&r, cx);
        }
    }

    pub fn demo_open_preview_first(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.records.first().cloned() {
            if let Some(att) = r.attachments.first().cloned() {
                let gallery = r.attachments.clone();
                self.open_preview(att, gallery, 0, cx);
            }
        }
    }
}

impl Render for AccountingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_inputs);
            for (input, value) in items {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
        if self.needs_dropdown_sync {
            self.sync_dropdowns(window, cx);
        }

        let status = self.status.clone();
        let top_cats: Vec<CategoryShare> = top_expense_categories(&self.stats);
        let total_records = self.total_records;
        let page = self.page;
        let total_pages = self.total_pages();
        let page_size = self.page_size;
        let kind_filter = self.kind_filter.clone();
        let form_valid = !self.form_category.is_empty()
            && !self.input_value(&self.f_date, cx).trim().is_empty()
            && self.input_value(&self.f_amount, cx).trim().parse::<f64>().map(|v| v > 0.0).unwrap_or(false);
        let form_saving = self.form_saving;
        let form_error = self.form_error.clone();
        let trend_loading = self.trend_loading;
        let trend = self.trend.clone();
        let budget_alerts = self.budget_alerts.clone();
        let budgets = self.budgets.clone();
        let templates = self.templates.clone();
        let categories_all = self.effective_categories();
        let form_attachments = self.form_attachments.clone();

        // ---------- Header ----------
        let header = super::ui_style::page_header(
            "acc-header",
            "财务", "acc-eyebrow",
            "企业记账", "acc-title",
            "凭证、报表与预算管理", "acc-subtitle",
            None,
            Some(
                h_flex().gap_2().items_center()
                    .child(
                        secondary_btn("acc-btn-templates").xsmall().label("快捷记账")
                            .on_click(cx.listener(|v, _, _, cx| { v.templates_open = true; cx.notify(); })),
                    )
                    .child(
                        primary_btn("acc-add").xsmall().label("新增凭证")
                            .on_click(cx.listener(|v, _, _, cx| v.open_form(None, cx))),
                    )
                    .child(
                        secondary_btn("acc-export").xsmall().label("导出账本")
                            .on_click(cx.listener(|v, _, _, cx| v.export_csv(cx))),
                    )
                    .child(
                        secondary_btn("acc-btn-budget").xsmall().label("预算")
                            .on_click(cx.listener(|v, _, _, cx| { v.budget_open = true; cx.notify(); })),
                    )
                    .child(
                        secondary_btn("acc-btn-category").xsmall().label("分类管理")
                            .on_click(cx.listener(|v, _, _, cx| { v.category_open = true; cx.notify(); })),
                    )
                    .into_any_element(),
            ),
        );

        // ---------- 6 KPI + 统计周期 ----------
        let income_sub = mom_label(self.stats.income_mom, true)
            .map(|t| (t, if self.stats.income_mom >= 0 { DANGER } else { SUCCESS }));
        let expense_sub = mom_label(self.stats.expense_mom, false)
            .map(|t| (t, if self.stats.expense_mom >= 0 { DANGER } else { SUCCESS }));
        let balance_col = if self.stats.balance >= 0.0 { PRIMARY } else { DANGER };
        let kpis = h_flex()
            .id("acc-kpis")
            .gap_3()
            .w_full()
            .flex_shrink_0()
            .items_stretch()
            .child(div().flex_1().min_w(px(0.)).child(kpi_card("acc-kpi-income", "总收入", format!("¥{}", format_money(self.stats.total_income)), SUCCESS, income_sub)))
            .child(div().flex_1().min_w(px(0.)).child(kpi_card("acc-kpi-expense", "总支出", format!("¥{}", format_money(self.stats.total_expense)), DANGER, expense_sub)))
            .child(div().flex_1().min_w(px(0.)).child(kpi_card("acc-kpi-balance", "结余", format!("¥{}", format_money(self.stats.balance)), balance_col, None)))
            .child(div().flex_1().min_w(px(0.)).child(kpi_card("acc-kpi-daily", "日均支出", format!("¥{}", format_money(self.stats.daily_avg)), WARNING, None)))
            .child(div().flex_1().min_w(px(0.)).child(kpi_card("acc-kpi-pending", "待审批金额", format!("¥{}", format_money(self.stats.pending_amount)), WARNING, None)))
            .child(div().flex_1().min_w(px(0.)).child(kpi_card("acc-kpi-reimbursed", "已报销金额", format!("¥{}", format_money(self.stats.reimbursed_amount)), SUCCESS, None)))
            .child(
                div()
                    .id("acc-kpi-period")
                    .flex_1()
                    .min_w(px(190.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .bg(super::ui_style::card_bg())
                    .child(Label::new("统计周期").text_xs().text_color(super::ui_style::muted_c()))
                    .child(
                        h_flex().gap_1().items_center().flex_wrap()
                            .child(div().w(px(104.)).flex_shrink_0().child(self.d_period.element("acc-d-period", 104.)))
                            .when(self.period == "custom", |p| {
                                p.child(Input::new(&self.f_custom_start).id("acc-custom-start").w(px(92.)))
                                 .child(Label::new("至").text_xs().text_color(super::ui_style::muted_c()))
                                 .child(Input::new(&self.f_custom_end).id("acc-custom-end").w(px(92.)))
                            }),
                    ),
            );

        // ---------- 支出分类占比 ----------
        let category_card: Option<AnyElement> = if top_cats.is_empty() {
            None
        } else {
            Some(
                card("acc-chart").flex().flex_col().gap_2().flex_shrink_0()
                    .child(Label::new("支出分类占比").text_xs().text_color(super::ui_style::muted_c()).font_semibold())
                    .child(
                        v_flex().gap_1().children(top_cats.iter().enumerate().map(|(i, share)| {
                            let share = share.clone();
                            h_flex()
                                .id(ElementId::Name(format!("acc-bar-{}", i).into()))
                                .gap_2()
                                .items_center()
                                .child(div().w(px(78.)).flex_shrink_0().child(Label::new(truncate_name(&share.category, 8)).text_xs().text_color(super::ui_style::text_c())))
                                .child(
                                    div().flex_1().h(px(8.)).rounded(px(4.)).bg(tinted(0x8b99ad, 0.18)).overflow_hidden()
                                        .child(div().h_full().w(relative((share.percent.clamp(0, 100) as f32) / 100.0)).rounded(px(4.)).bg(tinted(DANGER, 0.7))),
                                )
                                .child(div().w(px(86.)).flex_shrink_0().flex().justify_end().child(Label::new(format!("¥{}", format_money(share.amount))).text_xs().text_color(super::ui_style::muted_c())))
                        })),
                    ).into_any_element(),
            )
        };

        // ---------- 预算预警 ----------
        let budget_card: Option<AnyElement> = if budget_alerts.is_empty() {
            None
        } else {
            Some(
                card("acc-budget-alerts").flex().flex_col().gap_2().flex_shrink_0().border_color(tone(WARNING))
                    .child(
                        h_flex().justify_between().items_center()
                            .child(Label::new("⚠ 预算预警").text_xs().text_color(tone(WARNING)).font_semibold())
                            .child(
                                Button::new("acc-budget-alerts-refresh").ghost().xsmall().label("刷新")
                                    .on_click(cx.listener(|v, _, _, cx| v.reload_budgets(cx))),
                            ),
                    )
                    .child(
                        v_flex().gap_1().children(budget_alerts.iter().enumerate().map(|(i, alert)| {
                            let alert = alert.clone();
                            let pct = alert.percent.clamp(0.0, 100.0) as f32 / 100.0;
                            let col = if alert.over { DANGER } else { WARNING };
                            h_flex()
                                .id(ElementId::Name(format!("acc-budget-alert-{}", i).into()))
                                .gap_2()
                                .items_center()
                                .px(px(4.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .when(alert.over, |d| d.bg(tinted(DANGER, 0.08)))
                                .child(div().w(px(78.)).flex_shrink_0().child(Label::new(truncate_name(&alert.category, 8)).text_xs().text_color(super::ui_style::text_c())))
                                .child(
                                    div().flex_1().h(px(8.)).rounded(px(4.)).bg(tinted(0x8b99ad, 0.18)).overflow_hidden()
                                        .child(div().h_full().w(relative(pct)).rounded(px(4.)).bg(tone(col))),
                                )
                                .child(div().w(px(42.)).flex_shrink_0().flex().justify_end().child(Label::new(format!("{}%", alert.percent_round())).text_xs().text_color(tone(col)).font_semibold()))
                                .child(div().w(px(130.)).flex_shrink_0().flex().justify_end().child(Label::new(format!("¥{} / ¥{}", format_money(alert.spent), format_money(alert.budget))).text_xs().text_color(super::ui_style::muted_c())))
                        })),
                    ).into_any_element(),
            )
        };

        // ---------- 12 个月收支趋势图 ----------
        let trend_body: AnyElement = if trend_loading {
            v_flex().id("acc-trend-loading").py_8().items_center().gap_2()
                .child(Label::new("加载趋势数据...").text_sm().text_color(super::ui_style::muted_c()))
                .into_any_element()
        } else if trend.is_empty() {
            v_flex().id("acc-trend-empty").py_8().items_center().gap_1()
                .child(Label::new("↗").text_xl().text_color(super::ui_style::muted_c()))
                .child(Label::new("暂无足够数据生成趋势图").text_sm().text_color(super::ui_style::muted_c()))
                .child(Label::new("需要至少 2 个月的数据").text_xs().text_color(super::ui_style::muted_c()))
                .into_any_element()
        } else {
            let maxv = trend_max(&trend);
            let grid = trend_grid_lines(maxv);
            let plot_pts = trend.clone();
            let canvas_pts = plot_pts.clone();
            let n = plot_pts.len();
            let chart = div()
                .id("acc-trend-chart")
                .w_full()
                .h(px(216.))
                .relative()
                .children(grid.iter().enumerate().map(|(i, (y, label))| {
                    let y = *y;
                    let label = label.clone();
                    div()
                        .id(ElementId::Name(format!("acc-trend-grid-{}", i).into()))
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .top(px(y))
                        .h(px(1.))
                        .child(div().absolute().left(px(0.)).top(px(-7.)).w(px(44.)).flex().justify_end().child(Label::new(label).text_xs().text_color(super::ui_style::muted_c())))
                        .child(div().absolute().left(px(48.)).right(px(4.)).top_0().h(px(1.)).bg(tinted(0x8b99ad, 0.18)))
                }))
                .child(
                    div()
                        .absolute()
                        .left(px(52.))
                        .right(px(8.))
                        .top_0()
                        .h(px(200.))
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _cx| {
                                    let ox = bounds.origin.x.as_f32();
                                    let oy = bounds.origin.y.as_f32();
                                    let w = bounds.size.width.as_f32();
                                    let x_of = |i: usize| -> f32 {
                                        if n <= 1 { w / 2.0 } else { (i as f32 / (n - 1) as f32) * w }
                                    };
                                    // 支出柱状（红色 30% 透明度）
                                    for (i, p) in canvas_pts.iter().enumerate() {
                                        let bh = trend_bar_height(p.expense, maxv);
                                        if bh > 0.5 {
                                            let x = x_of(i) - 8.0;
                                            let b = Bounds {
                                                origin: point(px(ox + x), px(oy + 170.0 - bh)),
                                                size: size(px(16.), px(bh)),
                                            };
                                            window.paint_quad(fill(b, tinted(DANGER, 0.3)).corner_radii(px(2.)));
                                        }
                                    }
                                    // 收入 / 支出折线
                                    if n >= 2 {
                                        for (is_income, col) in [(true, SUCCESS), (false, DANGER)] {
                                            let mut pb = PathBuilder::stroke(px(2.));
                                            for (i, p) in canvas_pts.iter().enumerate() {
                                                let val = if is_income { p.income } else { p.expense };
                                                let y = trend_value_y(val, maxv);
                                                let pt = point(px(ox + x_of(i)), px(oy + y));
                                                if i == 0 { pb.move_to(pt); } else { pb.line_to(pt); }
                                            }
                                            if let Ok(path) = pb.build() {
                                                window.paint_path(path, tone(col));
                                            }
                                        }
                                    }
                                    // 圆点
                                    for (i, p) in canvas_pts.iter().enumerate() {
                                        for (val, col) in [(p.income, SUCCESS), (p.expense, DANGER)] {
                                            let x = x_of(i);
                                            let y = trend_value_y(val, maxv);
                                            let b = Bounds {
                                                origin: point(px(ox + x - 3.0), px(oy + y - 3.0)),
                                                size: size(px(6.), px(6.)),
                                            };
                                            window.paint_quad(fill(b, tone(col)).corner_radii(px(3.)));
                                        }
                                    }
                                },
                            ).absolute().top_0().left_0().size_full(),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(52.))
                        .right(px(8.))
                        .top(px(178.))
                        .h(px(18.))
                        .children(plot_pts.iter().enumerate().map(|(i, p)| {
                            let frac = if n <= 1 { 0.5 } else { i as f32 / (n - 1) as f32 };
                            let label = p.month.chars().skip(2).collect::<String>();
                            div()
                                .id(ElementId::Name(format!("acc-trend-x-{}", i).into()))
                                .absolute()
                                .top_0()
                                .left(relative(frac))
                                .ml(px(-20.))
                                .w(px(40.))
                                .flex()
                                .justify_center()
                                .child(Label::new(label).text_xs().text_color(super::ui_style::muted_c()))
                        })),
                );
            let legend = h_flex().justify_center().gap_4().pt_1()
                .child(h_flex().gap_1().items_center()
                    .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(tone(SUCCESS)))
                    .child(Label::new("收入").text_xs().text_color(super::ui_style::muted_c())))
                .child(h_flex().gap_1().items_center()
                    .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(tone(DANGER)))
                    .child(Label::new("支出").text_xs().text_color(super::ui_style::muted_c())))
                .child(h_flex().gap_1().items_center()
                    .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(tinted(DANGER, 0.3)))
                    .child(Label::new("支出柱状").text_xs().text_color(super::ui_style::muted_c())));
            v_flex().id("acc-trend-body").gap_1().child(chart).child(legend).into_any_element()
        };
        let trend_card = card("acc-trend").flex().flex_col().gap_2().flex_shrink_0()
            .child(Label::new("月度趋势（12个月）").text_xs().text_color(super::ui_style::muted_c()).font_semibold())
            .child(trend_body);

        // ---------- 筛选栏（两行：类型/分类/状态/付款方式 + 主体/项目/搜索） ----------
        let filter_bar = v_flex()
            .id("acc-filters")
            .gap_2()
            .w_full()
            .flex_shrink_0()
            .child(
                h_flex().w_full().gap_2().items_center()
                    .child(
                        h_flex().gap_1().items_center().flex_shrink_0()
                            .children([("all", "全部"), ("income", "收入"), ("expense", "支出")].into_iter().map(|(key, label)| {
                                let key_owned = key.to_string();
                                let selected = kind_filter == key;
                                super::ui_style::chip_btn(ElementId::Name(format!("acc-kind-{}", key).into()), label, selected)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.kind_filter = key_owned.clone();
                                        if v.kind_filter != "all" {
                                            let eff = v.effective_categories();
                                            let compatible = categories_for_kind(&eff, &v.kind_filter).iter().any(|c| c.name == v.category_filter);
                                            if !compatible { v.category_filter.clear(); }
                                        }
                                        v.page = 1;
                                        v.needs_dropdown_sync = true;
                                        v.reload_records(cx);
                                    }))
                            })),
                    )
                    .child(div().w(px(132.)).flex_shrink_0().child(self.d_category_filter.element("acc-cat-filter", 132.)))
                    .child(div().w(px(118.)).flex_shrink_0().child(self.d_status_filter.element("acc-status-filter", 118.)))
                    .child(div().w(px(136.)).flex_shrink_0().child(self.d_payment_filter.element("acc-payment-filter", 136.))),
            )
            .child(
                h_flex().w_full().gap_2().items_center()
                    .child(Input::new(&self.f_entity_filter).id("acc-entity-filter").w(px(150.)))
                    .child(Input::new(&self.f_project_filter).id("acc-project-filter").w(px(140.)))
                    .child(div().flex_1().min_w(px(150.)).child(Input::new(&self.f_search_filter).id("acc-search").w_full())),
            );

        // ---------- 16 列表格（紧凑列宽，默认 1280 窗口内完整呈现含操作列） ----------
        let th = |label: &'static str, w: f32| -> AnyElement {
            div().id(ElementId::Name(format!("acc-th-{}", label).into())).w(px(w)).flex_shrink_0().px(px(1.)).overflow_hidden()
                .child(Label::new(label).text_xs().text_color(super::ui_style::muted_c()).font_semibold())
                .into_any_element()
        };
        let header_row = h_flex()
            .id("acc-table-head")
            .w_full()
            .px(px(8.))
            .py(px(8.))
            .bg(tinted(0x8b99ad, 0.12))
            .child(th("凭证号", 56.))
            .child(th("日期", 68.))
            .child(th("凭证", 82.))
            .child(th("类型", 38.))
            .child(th("分类", 54.))
            .child(th("企业主体", 58.))
            .child(th("项目", 52.))
            .child(th("供应商", 56.))
            .child(th("发票号", 62.))
            .child(th("金额", 74.))
            .child(th("税额", 42.))
            .child(th("付款方式", 54.))
            .child(th("审批人", 40.))
            .child(th("审批状态", 58.))
            .child(th("备注", 44.))
            .child(th("操作", 150.));

        let cell = |w: f32, child: AnyElement| -> AnyElement {
            div().w(px(w)).flex_shrink_0().px(px(1.)).overflow_hidden().child(child).into_any_element()
        };
        let mut table_inner = v_flex().id("acc-table").min_w(px(988.)).w_full().flex().flex_col().child(header_row);
        for (i, r) in self.records.iter().enumerate() {
            let r = r.clone();
            let type_col = if r.kind == "income" { SUCCESS } else { DANGER };
            let st_col = status_color(&r.status);
            let gallery = r.attachments.clone();
            let mut att_cell = h_flex().gap_1().items_center();
            if r.attachments.is_empty() {
                att_cell = att_cell.child(Label::new("—").text_xs().text_color(super::ui_style::muted_c()));
            } else {
                for (j, att) in r.attachments.iter().take(3).enumerate() {
                    let att_c = att.clone();
                    let gal_c = gallery.clone();
                    let thumb = div()
                        .id(ElementId::Name(format!("acc-att-{}-{}", i, j).into()))
                        .w(px(22.)).h(px(22.)).rounded(px(3.)).border_1().border_color(super::ui_style::border_c())
                        .bg(tinted(0x8b99ad, 0.12)).overflow_hidden().flex().items_center().justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(move |v, _, _, cx| v.open_preview(att_c.clone(), gal_c.clone(), j, cx)));
                    let thumb = if att.is_image() && !att.path.is_empty() {
                        thumb.child(img(PathBuf::from(&att.path)).w(px(22.)).h(px(22.)).object_fit(ObjectFit::Cover))
                    } else {
                        thumb.child(Label::new("PDF").text_xs().text_color(tone(DANGER)))
                    };
                    att_cell = att_cell.child(thumb);
                }
                if r.attachments.len() > 3 {
                    att_cell = att_cell.child(Label::new(format!("+{}", r.attachments.len() - 3)).text_xs().text_color(super::ui_style::muted_c()));
                }
            }

            let edit_row = r.clone();
            let del_row = r.clone();
            let approve_id = r.id.clone();
            let reject_id = r.id.clone();
            let reimburse_id = r.id.clone();
            let mut actions = h_flex().gap_0().items_center()
                .child(Button::new(ElementId::Name(format!("acc-edit-{}", i).into())).ghost().xsmall().label("✎")
                    .on_click(cx.listener(move |v, _, _, cx| v.open_form(Some(edit_row.clone()), cx))));
            if r.can_approve() {
                actions = actions
                    .child(Button::new(ElementId::Name(format!("acc-approve-{}", i).into())).ghost().xsmall().label("✓").text_color(tone(SUCCESS))
                        .on_click(cx.listener(move |v, _, _, cx| v.approve_record(approve_id.clone(), "approved", cx))))
                    .child(Button::new(ElementId::Name(format!("acc-reject-{}", i).into())).ghost().xsmall().label("✕").text_color(tone(DANGER))
                        .on_click(cx.listener(move |v, _, _, cx| v.approve_record(reject_id.clone(), "rejected", cx))));
            }
            if r.can_reimburse() {
                actions = actions.child(Button::new(ElementId::Name(format!("acc-reimburse-{}", i).into())).ghost().xsmall().label("¥").text_color(tone(PRIMARY))
                    .on_click(cx.listener(move |v, _, _, cx| v.approve_record(reimburse_id.clone(), "reimbursed", cx))));
            }
            actions = actions.child(Button::new(ElementId::Name(format!("acc-del-{}", i).into())).ghost().xsmall().label("×").text_color(tone(DANGER))
                .on_click(cx.listener(move |v, _, _, cx| v.request_delete_record(&del_row, cx))));

            let row_el = h_flex()
                .id(ElementId::Name(format!("acc-row-{}", i).into()))
                .w_full()
                .px(px(8.))
                .py(px(7.))
                .items_center()
                .border_b_1()
                .border_color(super::ui_style::border_c())
                .child(cell(56., Label::new(if r.voucher_number.is_empty() { "—".to_string() } else { truncate_name(&r.voucher_number, 6) }).text_xs().text_color(super::ui_style::muted_c()).into_any_element()))
                .child(cell(68., Label::new(format_date(&r.date)).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(82., att_cell.into_any_element()))
                .child(cell(38., div().px(px(4.)).py(px(1.)).rounded(px(8.)).bg(tinted(type_col, 0.15)).child(Label::new(kind_label(&r.kind)).text_xs().text_color(tone(type_col))).into_any_element()))
                .child(cell(54., Label::new(if r.category.is_empty() { "—".into() } else { truncate_name(&r.category, 4) }).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(58., Label::new(if r.entity.is_empty() { "—".into() } else { truncate_name(&r.entity, 4) }).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(52., Label::new(if r.project.is_empty() { "—".into() } else { truncate_name(&r.project, 4) }).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(56., Label::new(if r.supplier.is_empty() { "—".into() } else { truncate_name(&r.supplier, 4) }).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(62., Label::new(if r.invoice_number.is_empty() { "—".into() } else { truncate_name(&r.invoice_number, 8) }).text_xs().text_color(super::ui_style::muted_c()).into_any_element()))
                .child(cell(74., Label::new(format!("{}¥{}", if r.kind == "income" { "+" } else { "-" }, format_money(r.amount))).text_xs().text_color(tone(type_col)).font_semibold().into_any_element()))
                .child(cell(42., Label::new(r.tax_display()).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(54., Label::new(if r.payment_method.is_empty() { "—".into() } else { r.payment_method.clone() }).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(40., Label::new(if r.approver.is_empty() { "—".into() } else { truncate_name(&r.approver, 3) }).text_xs().text_color(super::ui_style::text_c()).into_any_element()))
                .child(cell(58., div().px(px(4.)).py(px(1.)).rounded(px(4.)).bg(tinted(st_col, 0.15)).child(Label::new(status_label(&r.status)).text_xs().text_color(tone(st_col))).into_any_element()))
                .child(cell(44., Label::new(if r.description.is_empty() { "—".into() } else { truncate_name(&r.description, 4) }).text_xs().text_color(super::ui_style::muted_c()).into_any_element()))
                .child(cell(150., actions.into_any_element()));
            table_inner = table_inner.child(row_el);
        }
        if self.records.is_empty() && self.loading {
            table_inner = table_inner.child(h_flex().id("acc-loading").w_full().py_10().justify_center().child(Label::new("加载中...").text_sm().text_color(super::ui_style::muted_c())));
        } else if self.records.is_empty() {
            table_inner = table_inner.child(
                v_flex().id("acc-empty").w_full().py_10().items_center().gap_2()
                    .child(Label::new("暂无记录").text_sm().text_color(super::ui_style::muted_c()))
                    .child(primary_btn("acc-empty-add").xsmall().label("新增第一笔").on_click(cx.listener(|v, _, _, cx| v.open_form(None, cx)))),
            );
        }
        let table_block = div()
            .id("acc-list")
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(super::ui_style::border_c())
            .bg(super::ui_style::card_bg())
            .overflow_hidden()
            .child(div().id("acc-table-scroll").w_full().overflow_x_scroll().child(table_inner));

        let pagination: Option<AnyElement> = if total_records > page_size {
            Some(
                h_flex().id("acc-pagination").justify_center().items_center().gap_4().py_2().flex_shrink_0()
                    .child(secondary_btn("acc-prev").xsmall().label("‹ 上一页")
                        .on_click(cx.listener(|v, _, _, cx| { if v.page > 1 { v.page -= 1; v.reload_records(cx); } })))
                    .child(Label::new(format!("第 {} / {} 页，共 {} 条", page, total_pages, total_records)).text_xs().text_color(super::ui_style::muted_c()))
                    .child(secondary_btn("acc-next").xsmall().label("下一页 ›")
                        .on_click(cx.listener(|v, _, _, cx| { if v.page < v.total_pages() { v.page += 1; v.reload_records(cx); } })))
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut page_el = v_flex()
            .id("acc-root")
            .size_full()
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            .child(header)
            .child(kpis)
            .when_some(category_card, |p, c| p.child(c))
            .when_some(budget_card, |p, c| p.child(c))
            .child(trend_card)
            .child(filter_bar)
            .child(table_block);
        if let Some(pag) = pagination {
            page_el = page_el.child(pag);
        }
        if !status.is_empty() {
            page_el = page_el.child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()).id("acc-status"));
        }
        let root = div().size_full().relative().child(page_el);

        // ---------- 新增/编辑凭证居中弹窗 ----------
        let form_modal: Option<AnyElement> = if self.form_open {
            let mut body = v_flex().w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar().px(px(20.)).py(px(16.)).gap_3();
            if !self.form_voucher_number.is_empty() {
                body = body.child(
                    v_flex().gap_1()
                        .child(Label::new("凭证号").text_sm().text_color(super::ui_style::muted_c()))
                        .child(div().w_full().p_2().rounded(px(8.)).bg(tinted(PRIMARY, 0.1)).child(Label::new(self.form_voucher_number.clone()).text_sm().text_color(tone(PRIMARY)))),
                );
            }
            body = body.child(
                h_flex().w_full().gap_3().items_center()
                    .child(field_label("类型", 70., false))
                    .child(self.d_form_type.element("acc-form-type", 240.)),
            );
            body = body.child(
                h_flex().w_full().gap_3().items_center()
                    .child(field_label("日期", 70., false))
                    .child(div().flex_1().child(Input::new(&self.f_date).id("acc-form-date").w_full()))
                    .child(field_label("金额", 60., true))
                    .child(div().flex_1().child(Input::new(&self.f_amount).id("acc-form-amount").w_full())),
            );
            body = body.child(
                h_flex().w_full().gap_3().items_center()
                    .child(field_label("分类", 70., false))
                    .child(self.d_form_category.element("acc-form-category", 250.))
                    .child(field_label("付款", 60., true))
                    .child(self.d_form_payment.element("acc-form-payment", 250.)),
            );
            body = body.child(
                h_flex().w_full().gap_3().items_center()
                    .child(field_label("对方", 70., false))
                    .child(div().flex_1().child(Input::new(&self.f_supplier).id("acc-form-supplier").w_full()))
                    .child(field_label("备注", 60., true))
                    .child(div().flex_1().child(Input::new(&self.f_desc).id("acc-form-desc").w_full())),
            );
            body = body.child(
                div()
                    .id("acc-form-more-toggle")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(super::ui_style::border_c())
                    .cursor_pointer()
                    .on_click(cx.listener(|v, _, _, cx| { v.form_more_open = !v.form_more_open; cx.notify(); }))
                    .child(Label::new("更多字段（主体/项目/发票/税额/状态/审批人）").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(if self.form_more_open { "▾" } else { "▸" }).text_xs().text_color(super::ui_style::muted_c())),
            );
            if self.form_more_open {
                body = body.child(
                    v_flex()
                        .id("acc-form-more-body")
                        .w_full()
                        .gap_3()
                        .px(px(12.))
                        .py(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(super::ui_style::border_c())
                        .bg(tinted(0x8b99ad, 0.05))
                        .child(
                            h_flex().w_full().gap_3().items_center()
                                .child(field_label("企业主体", 70., false))
                                .child(div().flex_1().child(Input::new(&self.f_entity).id("acc-form-entity").w_full()))
                                .child(field_label("所属项目", 60., true))
                                .child(div().flex_1().child(Input::new(&self.f_project).id("acc-form-project").w_full())),
                        )
                        .child(
                            h_flex().w_full().gap_3().items_center()
                                .child(field_label("发票号", 70., false))
                                .child(div().flex_1().child(Input::new(&self.f_invoice).id("acc-form-invoice").w_full()))
                                .child(field_label("税额", 60., true))
                                .child(div().flex_1().child(Input::new(&self.f_tax).id("acc-form-tax").w_full())),
                        )
                        .child(
                            h_flex().w_full().gap_3().items_center()
                                .child(field_label("审批人", 70., false))
                                .child(div().w(px(250.)).flex_shrink_0().child(Input::new(&self.f_approver).id("acc-form-approver").w_full()))
                                .child(field_label("审批状态", 60., true))
                                .child(self.d_form_status.element("acc-form-status", 250.)),
                        ),
                );
            }

            // 凭证附件拖拽上传区
            let mut dropzone = div()
                .id("acc-form-dropzone")
                .w_full()
                .p_4()
                .rounded(px(12.))
                .border_2()
                .border_color(super::ui_style::border_c())
                .border_dashed()
                .bg(tinted(0x8b99ad, 0.04))
                .flex()
                .flex_col()
                .gap_2()
                .on_drop::<ExternalPaths>(cx.listener(|v, paths: &ExternalPaths, _, cx| {
                    v.add_attachment_paths(paths.paths().to_vec(), cx);
                }));
            if form_attachments.is_empty() {
                dropzone = dropzone.child(
                    v_flex()
                        .id("acc-upload-empty")
                        .items_center()
                        .gap_2()
                        .py_2()
                        .cursor_pointer()
                        .on_click(cx.listener(|v, _, _, cx| v.pick_attachments(cx)))
                        .child(Label::new("⬆").text_xl().text_color(super::ui_style::muted_c()))
                        .child(Label::new("拖拽文件到此处，或点击选择").text_sm().text_color(super::ui_style::text_c()))
                        .child(Label::new("支持 PDF、PNG、JPG、GIF 格式").text_xs().text_color(super::ui_style::muted_c())),
                );
            } else {
                let mut grid = h_flex().gap_3().flex_wrap().items_start();
                for (i, att) in form_attachments.iter().enumerate() {
                    let name = truncate_name(att.name(), 16);
                    let size = format_file_size(att.size());
                    let is_img = att.is_image();
                    let ftype = att.file_type().to_string();
                    let path = att.preview_path();
                    let mut thumb = div().w(px(64.)).h(px(64.)).rounded(px(8.)).bg(tinted(0x8b99ad, 0.12)).overflow_hidden().flex().items_center().justify_center();
                    if is_img && !path.is_empty() {
                        thumb = thumb.child(img(PathBuf::from(&path)).w(px(64.)).h(px(64.)).object_fit(ObjectFit::Cover));
                    } else if ftype == "pdf" {
                        thumb = thumb.child(Label::new("PDF").text_sm().text_color(tone(DANGER)));
                    } else {
                        thumb = thumb.child(Label::new("IMG").text_sm().text_color(super::ui_style::muted_c()));
                    }
                    let tile = div()
                        .id(ElementId::Name(format!("acc-att-tile-{}", i).into()))
                        .w(px(148.))
                        .p_2()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(super::ui_style::border_c())
                        .bg(super::ui_style::card_bg())
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(thumb)
                        .child(Label::new(name).text_xs().text_color(super::ui_style::text_c()))
                        .child(Label::new(size).text_xs().text_color(super::ui_style::muted_c()))
                        .child(
                            Button::new(ElementId::Name(format!("acc-att-remove-{}", i).into())).ghost().xsmall().label("移除")
                                .on_click(cx.listener(move |v, _, _, cx| v.remove_attachment(i, cx))),
                        );
                    grid = grid.child(tile);
                }
                grid = grid.child(
                    div()
                        .id("acc-att-more")
                        .w(px(148.)).h(px(112.)).flex().items_center().justify_center().rounded(px(8.))
                        .border_2().border_color(super::ui_style::border_c()).border_dashed()
                        .cursor_pointer()
                        .on_click(cx.listener(|v, _, _, cx| v.pick_attachments(cx)))
                        .child(Label::new("+ 添加更多").text_sm().text_color(super::ui_style::muted_c())),
                );
                dropzone = dropzone.child(grid);
            }
            body = body
                .child(Label::new("凭证附件").text_sm().text_color(super::ui_style::muted_c()))
                .child(dropzone);
            if !form_error.is_empty() {
                body = body.child(Label::new(form_error.clone()).text_xs().text_color(tone(DANGER)).id("acc-form-error"));
            }

            let form_header = h_flex().justify_between().items_center().px(px(20.)).py(px(16.)).flex_shrink_0()
                .border_b_1().border_color(super::ui_style::border_c())
                .child(Label::new(if self.form_id.is_empty() { "新增凭证" } else { "编辑凭证" }).text_lg().text_color(super::ui_style::text_c()).font_semibold().id("acc-form-title"))
                .child(Button::new("acc-form-close").ghost().xsmall().label("×").on_click(cx.listener(|v, _, _, cx| v.close_form(cx))));
            let form_footer = h_flex().justify_end().gap_2().px(px(20.)).py(px(12.)).flex_shrink_0()
                .border_t_1().border_color(super::ui_style::border_c())
                .child(secondary_btn("acc-form-cancel").label("取消").on_click(cx.listener(|v, _, _, cx| v.close_form(cx))))
                .when(form_valid, |p| p.child(
                    secondary_btn("acc-form-save-tpl").label("存模板").on_click(cx.listener(|v, _, _, cx| v.save_template_from_form(cx))),
                ))
                .child(primary_btn("acc-form-save").label(if form_saving { "保存中…" } else { "保存" }).on_click(cx.listener(|v, _, _, cx| v.save_form(cx))));
            let modal = modal_card("acc-form").w(px(720.)).max_h(px(700.)).child(form_header).child(body).child(form_footer);
            Some(acc_modal_overlay("acc-form-overlay", modal).into_any_element())
        } else {
            None
        };

        // ---------- 凭证预览弹窗 ----------
        let preview_modal: Option<AnyElement> = self.preview.as_ref().map(|pv| {
            let items = pv.items.clone();
            let idx = pv.index.min(items.len().saturating_sub(1));
            let item = items.get(idx).cloned().unwrap_or(AttachmentInfo { path: String::new(), name: "附件".into(), file_type: "pdf".into(), size: 0 });
            let mut header_mid = h_flex().gap_2().items_center();
            if items.len() > 1 {
                header_mid = header_mid
                    .child(Button::new("acc-preview-prev").secondary().xsmall().label("‹").on_click(cx.listener(|v, _, _, cx| v.preview_step(-1, cx))))
                    .child(Label::new(format!("{} / {}", idx + 1, items.len())).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Button::new("acc-preview-next").secondary().xsmall().label("›").on_click(cx.listener(|v, _, _, cx| v.preview_step(1, cx))));
            }
            let preview_header = h_flex().justify_between().items_center().px(px(20.)).py(px(14.)).flex_shrink_0()
                .border_b_1().border_color(super::ui_style::border_c())
                .child(Label::new(truncate_name(&item.name, 32)).text_sm().text_color(super::ui_style::text_c()).font_semibold())
                .child(header_mid)
                .child(Button::new("acc-preview-close").ghost().xsmall().label("×").on_click(cx.listener(|v, _, _, cx| v.close_preview(cx))));
            let body: AnyElement = if item.is_image() && !item.path.is_empty() {
                div().w_full().h(px(460.)).flex().items_center().justify_center()
                    .child(img(PathBuf::from(&item.path)).w(px(820.)).h(px(450.)).object_fit(ObjectFit::Contain))
                    .into_any_element()
            } else {
                v_flex().py_8().items_center().gap_2()
                    .child(Label::new("PDF").text_xl().text_color(tone(DANGER)).font_bold())
                    .child(Label::new(format!("{}  ·  {}", item.name, format_file_size(item.size))).text_sm().text_color(super::ui_style::text_c()))
                    .child(Label::new("PDF 凭证已存档（Lite 内置预览仅显示图片，PDF 请用系统查看器打开）").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(item.path.clone()).text_xs().text_color(super::ui_style::muted_c()))
                    .into_any_element()
            };
            let modal = modal_card("acc-preview").w(px(900.)).max_h(px(620.)).child(preview_header)
                .child(div().p_4().flex().items_center().justify_center().min_h(px(300.)).child(body));
            acc_modal_overlay("acc-preview-overlay", modal).into_any_element()
        });

        // ---------- 分类管理弹窗 ----------
        let category_modal: Option<AnyElement> = if self.category_open {
            let mut sections = v_flex().w_full().gap_4();
            for (title, kind) in [("收入分类", "income"), ("支出分类", "expense")] {
                let mut list = h_flex().w_full().gap_1().flex_wrap().items_center();
                for cat in categories_all.iter().filter(|c| c.kind == kind) {
                    let cat_id = cat.id.clone();
                    let mut cat_item_id = format!("acc-cat-item-{}", cat_id);
                    if cat_item_id.is_empty() { cat_item_id = "acc-cat-item".into(); }
                    let builtin = cat.builtin;
                    let icon = if cat.icon.is_empty() { "📌".to_string() } else { cat.icon.clone() };
                    let mut item = h_flex().id(ElementId::Name(cat_item_id.into())).gap_1().items_center().px(px(10.)).py(px(6.))
                        .rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(tinted(0x8b99ad, 0.08))
                        .child(Label::new(icon).text_sm())
                        .child(Label::new(cat.name.clone()).text_sm().text_color(super::ui_style::text_c()));
                    if !builtin {
                        item = item.child(
                            Button::new(ElementId::Name(format!("acc-cat-del-{}", cat_id).into())).ghost().xsmall().label("×")
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.confirm = Some(ConfirmKind::DeleteCategory { id: cat_id.clone(), message: "确定删除此分类？".into() });
                                    cx.notify();
                                })),
                        );
                    }
                    list = list.child(item);
                }
                sections = sections.child(
                    v_flex().id(ElementId::Name(format!("acc-cat-section-{}", kind).into())).gap_2()
                        .child(Label::new(title).text_sm().text_color(super::ui_style::text_c()).font_semibold())
                        .child(list),
                );
            }
            let add_row = h_flex().w_full().gap_2().items_center().pt_3().border_t_1().border_color(super::ui_style::border_c())
                .child(div().w(px(88.)).flex_shrink_0().child(self.d_cat_type.element("acc-cat-type", 88.)))
                .child(div().flex_1().min_w(px(0.)).child(Input::new(&self.f_cat_name).id("acc-cat-name").w_full()))
                .child(div().w(px(58.)).flex_shrink_0().child(Input::new(&self.f_cat_icon).id("acc-cat-icon").w_full()))
                .child(primary_btn("acc-cat-add").xsmall().label("添加").on_click(cx.listener(|v, _, _, cx| v.add_category(cx))));
            let cat_header = h_flex().justify_between().items_center().px(px(20.)).py(px(16.)).flex_shrink_0()
                .border_b_1().border_color(super::ui_style::border_c())
                .child(Label::new("分类管理").text_lg().text_color(super::ui_style::text_c()).font_semibold().id("acc-category-title"))
                .child(Button::new("acc-category-close").ghost().xsmall().label("×").on_click(cx.listener(|v, _, _, cx| { v.category_open = false; cx.notify(); })));
            let modal = modal_card("acc-category-modal").w(px(560.)).max_h(px(620.))
                .child(cat_header)
                .child(v_flex().w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar().px(px(20.)).py(px(16.)).gap_4().child(sections).child(add_row));
            Some(acc_modal_overlay("acc-category-overlay", modal).into_any_element())
        } else {
            None
        };

        // ---------- 快捷记账模板弹窗 ----------
        let templates_modal: Option<AnyElement> = if self.templates_open {
            let mut body = v_flex().w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar().px(px(20.)).py(px(16.)).gap_2();
            if templates.is_empty() {
                body = body.child(
                    v_flex().py_8().items_center().gap_1()
                        .child(Label::new("暂无模板，在新增凭证时可保存为模板").text_sm().text_color(super::ui_style::muted_c())),
                );
            } else {
                for (i, tpl) in templates.iter().enumerate() {
                    let use_tpl = tpl.clone();
                    let edit_tpl = tpl.clone();
                    let del_tpl = tpl.clone();
                    let type_col = if tpl.kind == "income" { SUCCESS } else { DANGER };
                    let mut meta = h_flex().gap_2().items_center().flex_1().min_w(px(0.))
                        .child(div().px(px(8.)).py(px(2.)).rounded(px(10.)).bg(tinted(type_col, 0.12)).child(Label::new(kind_label(&tpl.kind)).text_xs().text_color(tone(type_col))))
                        .child(Label::new(tpl.name.clone()).text_sm().text_color(super::ui_style::text_c()).font_semibold())
                        .child(Label::new(tpl.category.clone()).text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new(format!("¥{}", format_money(tpl.amount))).text_sm().text_color(super::ui_style::text_c()).font_semibold());
                    if tpl.use_count > 0 {
                        meta = meta.child(Label::new(format!("已用 {} 次", tpl.use_count)).text_xs().text_color(super::ui_style::muted_c()));
                    }
                    let row = h_flex().id(ElementId::Name(format!("acc-tpl-row-{}", i).into())).w_full().justify_between().items_center().gap_2()
                        .px(px(12.)).py(px(8.)).rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(tinted(0x8b99ad, 0.06))
                        .child(meta)
                        .child(h_flex().gap_1().items_center()
                            .child(primary_btn(ElementId::Name(format!("acc-tpl-use-{}", i).into())).xsmall().label("使用").on_click(cx.listener(move |v, _, _, cx| v.use_template(use_tpl.clone(), cx))))
                            .child(secondary_btn(ElementId::Name(format!("acc-tpl-edit-{}", i).into())).xsmall().label("编辑").on_click(cx.listener(move |v, _, _, cx| v.edit_template(edit_tpl.clone(), cx))))
                            .child(Button::new(ElementId::Name(format!("acc-tpl-del-{}", i).into())).ghost().xsmall().label("删除").text_color(tone(DANGER))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    let name = del_tpl.name.clone();
                                    v.confirm = Some(ConfirmKind::DeleteTemplate { id: del_tpl.id.clone(), message: format!("确定删除模板\"{}\"？", name) });
                                    cx.notify();
                                }))));
                    body = body.child(row);
                }
            }
            let tpl_header = h_flex().justify_between().items_center().px(px(20.)).py(px(16.)).flex_shrink_0()
                .border_b_1().border_color(super::ui_style::border_c())
                .child(Label::new("快捷记账模板").text_lg().text_color(super::ui_style::text_c()).font_semibold().id("acc-templates-title"))
                .child(Button::new("acc-templates-close").ghost().xsmall().label("×").on_click(cx.listener(|v, _, _, cx| { v.templates_open = false; cx.notify(); })));
            let modal = modal_card("acc-templates-modal").w(px(560.)).max_h(px(620.)).child(tpl_header).child(body);
            Some(acc_modal_overlay("acc-templates-overlay", modal).into_any_element())
        } else {
            None
        };

        // ---------- 模板编辑器弹窗 ----------
        let template_editor_modal: Option<AnyElement> = if self.template_editor_open {
            let editor_body = v_flex().w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar().px(px(20.)).py(px(16.)).gap_3()
                .child(
                    h_flex().w_full().gap_3().items_center()
                        .child(field_label("模板名称", 76., false))
                        .child(div().flex_1().child(Input::new(&self.f_tpl_name).id("acc-tpl-name").w_full())),
                )
                .child(
                    h_flex().w_full().gap_3().items_center()
                        .child(field_label("类型", 76., false))
                        .child(div().w(px(174.)).flex_shrink_0().child(self.d_tpl_type.element("acc-tpl-type", 174.)))
                        .child(field_label("分类", 60., true))
                        .child(div().w(px(174.)).flex_shrink_0().child(self.d_tpl_category.element("acc-tpl-category", 174.))),
                )
                .child(
                    h_flex().w_full().gap_3().items_center()
                        .child(field_label("金额", 76., false))
                        .child(div().flex_1().child(Input::new(&self.f_tpl_amount).id("acc-tpl-amount").w_full())),
                )
                .child(
                    h_flex().w_full().gap_3().items_center()
                        .child(field_label("供应商", 76., false))
                        .child(div().flex_1().min_w(px(0.)).child(Input::new(&self.f_tpl_supplier).id("acc-tpl-supplier").w_full()))
                        .child(field_label("付款方式", 60., true))
                        .child(div().w(px(174.)).flex_shrink_0().child(self.d_tpl_payment.element("acc-tpl-payment", 174.))),
                )
                .child(
                    h_flex().w_full().gap_3().items_center()
                        .child(field_label("税率(%)", 76., false))
                        .child(div().flex_1().child(Input::new(&self.f_tpl_tax).id("acc-tpl-tax").w_full())),
                )
                .child(
                    v_flex().gap_1()
                        .child(Label::new("备注").text_sm().text_color(super::ui_style::muted_c()))
                        .child(Input::new(&self.f_tpl_desc).id("acc-tpl-desc").w_full()),
                )
                .when(!self.tpl_error.is_empty(), |p| p.child(Label::new(self.tpl_error.clone()).text_xs().text_color(tone(DANGER)).id("acc-tpl-error")));
            let editor_header = h_flex().justify_between().items_center().px(px(20.)).py(px(16.)).flex_shrink_0()
                .border_b_1().border_color(super::ui_style::border_c())
                .child(Label::new(if self.editing_template_id.is_empty() { "保存为模板" } else { "编辑模板" }).text_lg().text_color(super::ui_style::text_c()).font_semibold().id("acc-tpl-editor-title"))
                .child(Button::new("acc-tpl-editor-close").ghost().xsmall().label("×").on_click(cx.listener(|v, _, _, cx| { v.template_editor_open = false; cx.notify(); })));
            let editor_footer = h_flex().justify_end().gap_2().px(px(20.)).py(px(12.)).flex_shrink_0()
                .border_t_1().border_color(super::ui_style::border_c())
                .child(secondary_btn("acc-tpl-cancel").label("取消").on_click(cx.listener(|v, _, _, cx| { v.template_editor_open = false; cx.notify(); })))
                .child(primary_btn("acc-tpl-save").label("保存").on_click(cx.listener(|v, _, _, cx| v.save_template(cx))));
            let modal = modal_card("acc-tpl-editor").w(px(560.)).max_h(px(620.)).child(editor_header).child(editor_body).child(editor_footer);
            Some(acc_modal_overlay("acc-tpl-editor-overlay", modal).into_any_element())
        } else {
            None
        };

        // ---------- 预算管理弹窗 ----------
        let budget_modal: Option<AnyElement> = if self.budget_open {
            let mut list = v_flex().w_full().gap_1p5();
            if budgets.is_empty() {
                list = list.child(
                    v_flex().py_8().items_center().gap_1()
                        .child(Label::new("暂无预算，添加分类预算后将自动监控超支情况").text_sm().text_color(super::ui_style::muted_c())),
                );
            } else {
                for (i, b) in budgets.iter().enumerate() {
                    let bid = b.id.clone();
                    let bcat = b.category.clone();
                    list = list.child(
                        h_flex().id(ElementId::Name(format!("acc-budget-row-{}", i).into())).w_full().items_center().gap_3()
                            .px(px(12.)).py(px(8.)).rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(tinted(0x8b99ad, 0.06))
                            .child(Label::new(b.category.clone()).text_sm().text_color(super::ui_style::text_c()).flex_1())
                            .child(Label::new(format!("¥{}", format_money(b.amount))).text_sm().text_color(super::ui_style::text_c()).font_semibold())
                            .child(Label::new(b.period_label()).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Button::new(ElementId::Name(format!("acc-budget-del-{}", i).into())).ghost().xsmall().label("删除").text_color(tone(DANGER))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.confirm = Some(ConfirmKind::DeleteBudget { id: bid.clone(), message: format!("确定删除 {} 的预算？", bcat) });
                                    cx.notify();
                                }))),
                    );
                }
            }
            let budget_add = h_flex().w_full().gap_2().items_center()
                .child(div().w(px(150.)).flex_shrink_0().child(self.d_budget_category.element("acc-budget-category", 150.)))
                .child(div().w(px(268.)).flex_shrink_0().child(Input::new(&self.f_budget_amount).id("acc-budget-amount").w_full()))
                .child(primary_btn("acc-budget-add").xsmall().label("添加预算").on_click(cx.listener(|v, _, _, cx| v.add_budget(cx))));
            let budget_header = h_flex().justify_between().items_center().px(px(20.)).py(px(16.)).flex_shrink_0()
                .border_b_1().border_color(super::ui_style::border_c())
                .child(Label::new("预算管理").text_lg().text_color(super::ui_style::text_c()).font_semibold().id("acc-budget-title"))
                .child(Button::new("acc-budget-close").ghost().xsmall().label("×").on_click(cx.listener(|v, _, _, cx| { v.budget_open = false; cx.notify(); })));
            let modal = modal_card("acc-budget-modal").w(px(560.)).max_h(px(620.))
                .child(budget_header)
                .child(v_flex().w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar().px(px(20.)).py(px(16.)).gap_3().child(budget_add).child(list));
            Some(acc_modal_overlay("acc-budget-overlay", modal).into_any_element())
        } else {
            None
        };

        // ---------- 通用确认弹窗 ----------
        let confirm_modal: Option<AnyElement> = self.confirm.as_ref().map(|c| {
            let msg = c.message();
            let modal = super::ui_style::modal_card("acc-del-confirm").w(px(400.))
                .child(super::ui_style::modal_header(
                    super::ui_style::modal_title("确认操作").id("acc-confirm-title"),
                    super::ui_style::modal_close_btn("acc-confirm-close")
                        .on_click(cx.listener(|v, _, _, cx| { v.confirm = None; cx.notify(); })),
                ))
                .child(div().px(px(24.)).py(px(18.))
                    .child(Label::new(msg).text_sm().text_color(super::ui_style::muted_c()).id("acc-confirm-message")))
                .child(super::ui_style::modal_footer(
                    h_flex().justify_end().gap(px(8.))
                        .child(secondary_btn("acc-confirm-cancel").xsmall().label("取消").on_click(cx.listener(|v, _, _, cx| { v.confirm = None; cx.notify(); })))
                        .child(danger_btn("acc-confirm-ok").xsmall().label("确认").on_click(cx.listener(|v, _, _, cx| v.execute_confirm(cx)))),
                ));
            acc_modal_overlay("acc-del-overlay", modal).into_any_element()
        });

        let mut root = root;
        if let Some(ov) = form_modal { root = root.child(ov); }
        if let Some(ov) = preview_modal { root = root.child(ov); }
        if let Some(ov) = category_modal { root = root.child(ov); }
        if let Some(ov) = templates_modal { root = root.child(ov); }
        if let Some(ov) = template_editor_modal { root = root.child(ov); }
        if let Some(ov) = budget_modal { root = root.child(ov); }
        if let Some(ov) = confirm_modal { root = root.child(ov); }
        if let Some(ov) = render_file_picker(&self.picker, cx) { root = root.child(ov); }
        root
    }
}

impl FilePickerHost for AccountingView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.add_attachment_paths(vec![path], cx);
    }
}
