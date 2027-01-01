//! F11 操作审计：对齐 `src/views/audit/AuditView.vue`。
//! 顶部筛选行（发起方 / 结果 / 来源标准下拉 + 起止日期 / 关键字输入 + 刷新 + 总数）、
//! 紧凑表格、行内详情展开（参数经 core 脱敏）、底部分页与脱敏 CSV 导出。

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{
    active_theme, border_c, card_bg, color, is_light_mode, muted_c as theme_muted_c, page_bg,
    secondary_btn, surface_alt_c, text_c, tinted,
};
use super::w4_state::{AuditRow, audit_to_csv, filter_audit, redact_field};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{Disableable, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyWindowHandle, AppContext, Context, ElementId, Hsla, IntoElement, Render, Window, div, px};
use serde_json::Value;

pub const ACTORS: [(&str, &str); 5] = [
    ("", "全部发起方"),
    ("cli", "CLI"),
    ("gui", "GUI"),
    ("ai", "AI"),
    ("user", "用户"),
];
pub const RESULTS: [(&str, &str); 4] = [
    ("", "全部结果"),
    ("success", "成功"),
    ("failed", "失败"),
    ("blocked", "被拦截"),
];
pub const SOURCES: [(&str, &str); 5] = [
    ("", "全部来源"),
    ("local", "本机"),
    ("lan", "局域网"),
    ("tunnel", "公网隧道"),
    ("self", "系统自动"),
];

pub const PAGE_SIZE: usize = 20;

// -------- 浅色主题对比度 / 表面色（仅操作审计页生效，不改共享 ui_style） --------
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

/// 语义色：浅色主题映射到 700 级深色，深色主题保持原亮色。
fn tone_hex(hex: u32) -> u32 {
    if !is_light_mode() { return hex; }
    match hex {
        0x10b981 => 0x047857, // success 绿
        0xf87171 | 0xdc2626 | 0xef4444 => 0xb91c1c, // error 红
        0xf59e0b => 0xb45309, // warning 琥珀
        0x5fc8f5 | 0x0ea5e9 => 0x0369a1, // 主色天蓝
        0x60a5fa | 0x3b82f6 => 0x1d4ed8, // 蓝
        0xa855f7 => 0x7e22ce, // 紫
        0x8b99ad => 0x475569, // 灰
        other => other,
    }
}

fn tone_fg(hex: u32) -> Hsla {
    color(tone_hex(hex))
}

fn muted_fg_c() -> Hsla {
    if is_light_mode() { color(0x475569) } else { theme_muted_c() }
}

fn accent_fg_c() -> Hsla {
    tone_fg(active_theme().primary)
}

/// 表格头/详情展开区底色：浅色按当前主题 base-200（不再使用与主题无关的硬编码暖灰块）。
fn alt_surface_c() -> Hsla {
    if is_light_mode() { color(active_theme().base_200) } else { surface_alt_c() }
}

/// 主按钮前景：按底色亮度选择白/深色，避免浅色 aurora 下白字浅青低对比。
fn best_button_fg(bg_hex: u32) -> Hsla {
    let white = contrast_ratio(bg_hex, 0xffffff);
    let dark = contrast_ratio(bg_hex, 0x0b1220);
    if white >= dark { color(0xffffff) } else { color(0x0b1220) }
}

fn primary_action_btn(id: impl Into<ElementId>) -> Button {
    let bg = active_theme().primary;
    Button::new(id).primary().text_color(best_button_fg(bg))
}

/// 审计页时间范围过滤：起始日期按 `>=`、截止日期按 `<=`（截止为纯日期时包含当天全天）。
/// 修复原先前缀 `starts_with` 只能命中同一天、无法形成日期区间的问题。
pub fn date_in_range(created_at: &str, from: &str, to: &str) -> bool {
    let from = from.trim();
    let to = to.trim();
    if !from.is_empty() && created_at < from {
        return false;
    }
    if !to.is_empty() {
        if to.len() <= 10 {
            let prefix = created_at.get(..to.len()).unwrap_or(created_at);
            if prefix > to {
                return false;
            }
        } else if created_at > to {
            return false;
        }
    }
    true
}

/// 审计页统一过滤入口：沿用 w4_state 的发起方/结果/来源/关键字口径，时间范围用本地正确区间实现。
pub fn filter_audit_view(
    rows: &[AuditRow],
    actor: &str,
    result: &str,
    source: &str,
    keyword: &str,
    date_from: &str,
    date_to: &str,
) -> Vec<AuditRow> {
    let base = filter_audit(rows, Some(actor), Some(result), Some(source), keyword, "", "");
    if date_from.trim().is_empty() && date_to.trim().is_empty() {
        return base;
    }
    base.into_iter()
        .filter(|r| date_in_range(&r.created_at, date_from, date_to))
        .collect()
}

fn options_of(table: &[(&str, &str)]) -> Vec<String> {
    table.iter().map(|(_, label)| (*label).to_string()).collect()
}

fn value_for_label(table: &[(&str, &str)], label: &str) -> String {
    table.iter()
        .find(|(_, l)| *l == label)
        .map(|(value, _)| (*value).to_string())
        .unwrap_or_default()
}

pub fn source_label(kind: &str) -> &'static str {
    match kind {
        "local" => "本机",
        "lan" => "局域网",
        "tunnel" => "公网",
        "self" => "系统",
        other => {
            // 未知来源原样展示；常用值走静态中文名。
            let _ = other;
            ""
        }
    }
}

fn source_badge_color(kind: &str) -> u32 {
    match kind {
        "tunnel" => 0xf59e0b,
        "lan" => 0x5fc8f5,
        _ => 0x8b99ad,
    }
}

fn actor_badge_color(actor: &str) -> u32 {
    match actor {
        "ai" => 0x5fc8f5,
        "cli" => 0x60a5fa,
        "gui" => 0x10b981,
        _ => 0x8b99ad,
    }
}

fn badge_bg(hex: u32) -> Hsla {
    // 浅色下用更淡的同色系底，深色维持原 16% 主色底。
    tinted(hex, if is_light_mode() { 0.12 } else { 0.16 })
}

fn result_icon(result: &str) -> &'static str {
    match result {
        "success" => "✓",
        "failed" => "✗",
        "blocked" => "⊘",
        _ => "•",
    }
}

fn result_color(result: &str) -> u32 {
    match result {
        "success" => 0x10b981,
        "failed" => 0xf87171,
        "blocked" => 0xf59e0b,
        _ => 0x8b99ad,
    }
}

fn result_label(result: &str) -> &'static str {
    match result {
        "success" => "成功",
        "failed" => "失败",
        "blocked" => "被拦截",
        _ => "未知",
    }
}

/// 底部页码计算：空列表也保留 1 页；传入非法页码自动夹回 `[1, total_pages]`。
pub fn page_bounds(total: usize, page: usize, page_size: usize) -> (usize, usize, usize) {
    let size = page_size.max(1);
    let pages = total.div_ceil(size).max(1);
    let current = page.clamp(1, pages);
    (current, pages, size)
}

pub struct AuditView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    rows: Vec<AuditRow>,
    actor: String,
    result: String,
    source: String,
    keyword: String,
    date_from: String,
    date_to: String,
    page: usize,
    pub expanded: Option<i64>,
    expand_first_on_load: bool,
    loading: bool,
    status: String,
    actor_dropdown: Dropdown,
    result_dropdown: Dropdown,
    source_dropdown: Dropdown,
    keyword_input: gpui_kit::Entity<InputState>,
    from_input: gpui_kit::Entity<InputState>,
    to_input: gpui_kit::Entity<InputState>,
}

impl AuditView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let keyword_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("关键字（命令/目标/操作人）")
        });
        let from_input = cx.new(|cx| InputState::new(window, cx).placeholder("起始日期"));
        let to_input = cx.new(|cx| InputState::new(window, cx).placeholder("截止日期"));
        cx.subscribe(&keyword_input, |this, _i, ev, cx| match ev {
            InputEvent::Change | InputEvent::PressEnter { .. } => {
                this.keyword = this.keyword_input.read(cx).value().to_string();
                this.page = 1;
                this.reset_local_filter_status();
                cx.notify();
            }
            _ => {}
        }).detach();
        cx.subscribe(&from_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => {
                this.date_from = this.from_input.read(cx).value().to_string();
                this.page = 1;
                this.reset_local_filter_status();
                cx.notify();
            }
            _ => {}
        }).detach();
        cx.subscribe(&to_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => {
                this.date_to = this.to_input.read(cx).value().to_string();
                this.page = 1;
                this.reset_local_filter_status();
                cx.notify();
            }
            _ => {}
        }).detach();

        let actor_dropdown = Dropdown::new(options_of(&ACTORS), Some(0), window, cx);
        let result_dropdown = Dropdown::new(options_of(&RESULTS), Some(0), window, cx);
        let source_dropdown = Dropdown::new(options_of(&SOURCES), Some(0), window, cx);
        let mut view = Self {
            bridge,
            window: window.window_handle(),
            rows: Vec::new(),
            actor: String::new(),
            result: String::new(),
            source: String::new(),
            keyword: String::new(),
            date_from: String::new(),
            date_to: String::new(),
            page: 1,
            expanded: None,
            expand_first_on_load: false,
            loading: false,
            status: "正在加载审计记录…".into(),
            actor_dropdown,
            result_dropdown,
            source_dropdown,
            keyword_input,
            from_input,
            to_input,
        };
        on_select_confirm(&view.actor_dropdown.state, cx, |this, sel, cx| {
            this.actor = value_for_label(&ACTORS, sel.as_deref().unwrap_or("全部发起方"));
            this.page = 1;
            this.reload(cx);
        });
        on_select_confirm(&view.result_dropdown.state, cx, |this, sel, cx| {
            this.result = value_for_label(&RESULTS, sel.as_deref().unwrap_or("全部结果"));
            this.page = 1;
            this.reload(cx);
        });
        on_select_confirm(&view.source_dropdown.state, cx, |this, sel, cx| {
            this.source = value_for_label(&SOURCES, sel.as_deref().unwrap_or("全部来源"));
            this.page = 1;
            this.reset_local_filter_status();
            cx.notify();
        });
        // 实体常驻：首次创建即加载一次，保证从侧栏/标签进入操作审计页时不是空白。
        view.reload(cx);
        view
    }

    /// 干净进程 Demo 钩子：打开页面后自动展开当前第一条记录详情。
    pub fn demo_open_first_detail(&mut self, cx: &mut Context<Self>) {
        self.expand_first_on_load = true;
        self.reload(cx);
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let actor = self.actor.clone();
        let result = self.result.clone();
        self.loading = true;
        self.status = "正在加载审计记录…".into();
        cx.notify();
        bridge.request(cx, move |core| async move {
            let v = core.list_audit_with_source(
                if actor.is_empty() { None } else { Some(actor.as_str()) },
                if result.is_empty() { None } else { Some(result.as_str()) },
                // 来源与原版 AuditView.vue 一样只在前端做本地筛选，不在重载时收窄数据集，
                // 否则切回「全部来源」会看不到被后端裁掉的记录。
                None,
                1000, 0,
            )?;
            Ok(v)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.loading = false;
                match res {
                    Ok(v) => {
                        let arr = v.get("entries").and_then(Value::as_array).or_else(|| v.as_array());
                        this.rows = arr
                            .map(|a| a.iter().map(AuditRow::from_value).collect())
                            .unwrap_or_default();
                        if this.expand_first_on_load {
                            this.expanded = this.rows.first().map(|r| r.id);
                            this.expand_first_on_load = false;
                        }
                        this.status = format!("已加载审计记录 {} 条（敏感参数已脱敏）", this.rows.len());
                    }
                    Err(e) => {
                        this.rows.clear();
                        this.expanded = None;
                        this.status = format!("读取审计失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
    }

    fn filtered_rows(&self) -> Vec<AuditRow> {
        filter_audit_view(
            &self.rows,
            &self.actor,
            &self.result,
            &self.source,
            &self.keyword,
            &self.date_from,
            &self.date_to,
        )
    }

    /// 本地筛选（来源/关键字/起止日期）变化后，将导出等操作反馈恢复为加载状态摘要，
    /// 避免界面显示旧的导出条数而当前筛选已不同。
    fn reset_local_filter_status(&mut self) {
        if !self.loading {
            self.status = format!("已加载审计记录 {} 条（敏感参数已脱敏）", self.rows.len());
        }
    }

    pub fn export_csv(&mut self, cx: &mut Context<Self>) {
        let filtered = self.filtered_rows();
        let dir = self.bridge.core().app_dir().join("exports");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status = format!("导出失败: 无法创建导出目录 {}（{}）", dir.display(), e);
            cx.notify();
            return;
        }
        let now = chrono::Local::now();
        let stamp = now.format("%Y%m%d-%H%M%S-%3f").to_string();
        let mut path = dir.join(format!("audit-{}.csv", stamp));
        // 极端情况下同一毫秒内重复导出，追加序号避免覆盖上一份真实文件。
        let mut seq = 1usize;
        while path.exists() {
            path = dir.join(format!("audit-{}-{}.csv", stamp, seq));
            seq += 1;
        }
        self.status = match std::fs::write(&path, audit_to_csv(&filtered)) {
            Ok(_) => format!("已导出 {} 条脱敏审计记录到 {}", filtered.len(), path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }

    fn render_filter_header(&self, cx: &mut Context<Self>, filtered_count: usize) -> AnyElement {
        h_flex()
            .id("audit-header")
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .items_center()
            .flex_wrap()
            .border_b_1()
            .border_color(border_c())
            .child(
                h_flex().id("audit-title").gap_1().items_center().flex_shrink_0()
                    .child(super::icons::tabler_icon("log-aggregator", 16.).text_color(accent_fg_c()))
                    .child(Label::new("操作审计").text_sm().text_color(text_c()).font_semibold().id("audit-title-label")),
            )
            .child(
                h_flex().id("audit-filter-row").gap_2().items_center().flex_1().min_w_0().flex_wrap()
                    .child(div().w(px(104.)).flex_shrink_0().child(self.actor_dropdown.element("audit-actor-select", 104.)))
                    .child(div().w(px(92.)).flex_shrink_0().child(self.result_dropdown.element("audit-result-select", 92.)))
                    .child(div().w(px(104.)).flex_shrink_0().child(self.source_dropdown.element("audit-source-select", 104.)))
                    .child(Input::new(&self.from_input).w(px(108.)).id("audit-from-input"))
                    .child(Input::new(&self.to_input).w(px(108.)).id("audit-to-input"))
                    .child(Input::new(&self.keyword_input).w(px(190.)).id("audit-keyword-input"))
                    .child(secondary_btn("audit-refresh").xsmall().label("刷新")
                        .on_click(cx.listener(|v, _, _, cx| v.reload(cx)))),
            )
            .child(
                Label::new(format!("{} 条记录", filtered_count))
                    .text_xs()
                    .text_color(muted_fg_c())
                    .id("audit-count"),
            )
            .into_any_element()
    }
}

impl Render for AuditView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = self.filtered_rows();
        let (page, total_pages, page_size) = page_bounds(filtered.len(), self.page, PAGE_SIZE);
        if page != self.page {
            self.page = page;
        }
        let page_rows: Vec<AuditRow> = filtered
            .iter()
            .skip((page - 1) * page_size)
            .take(page_size)
            .cloned()
            .collect();
        let expanded = self.expanded;
        let loading = self.loading;
        let raw_status = self.status.clone();
        let status = if raw_status.starts_with("已加载审计记录") {
            if filtered.len() == self.rows.len() {
                format!("已加载审计记录 {} 条（敏感参数已脱敏）", self.rows.len())
            } else {
                format!(
                    "已加载 {} 条审计记录 · 当前筛选 {} 条（敏感参数已脱敏）",
                    self.rows.len(), filtered.len()
                )
            }
        } else {
            raw_status
        };

        let header = self.render_filter_header(cx, filtered.len());

        // ---------- 紧凑表格表头 ----------
        let table_header = h_flex()
            .id("audit-table-head")
            .w_full()
            .px_4()
            .py_1()
            .gap_2()
            .items_center()
            .bg(alt_surface_c())
            .border_b_1()
            .border_color(border_c())
            .child(div().w(px(52.)).flex_shrink_0().child(Label::new("结果").text_xs().text_color(muted_fg_c()).id("audit-col-result")))
            .child(div().w(px(146.)).flex_shrink_0().child(Label::new("时间").text_xs().text_color(muted_fg_c()).id("audit-col-time")))
            .child(div().w(px(64.)).flex_shrink_0().child(Label::new("发起方").text_xs().text_color(muted_fg_c()).id("audit-col-actor")))
            .child(div().w(px(104.)).flex_shrink_0().child(Label::new("来源").text_xs().text_color(muted_fg_c()).id("audit-col-source")))
            .child(div().flex_1().min_w(px(0.)).child(Label::new("命令").text_xs().text_color(muted_fg_c()).id("audit-col-command")))
            .child(div().w(px(60.)).flex_shrink_0().child(Label::new("耗时").text_xs().text_color(muted_fg_c()).id("audit-col-duration")))
            .child(div().w(px(48.)).flex_shrink_0().child(Label::new("操作").text_xs().text_color(muted_fg_c()).id("audit-col-action")));

        let mut table_body = v_flex().id("audit-table-body").w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar();
        if page_rows.is_empty() {
            let empty_text = if loading {
                "加载中..."
            } else {
                "暂无审计记录（CLI 写操作会自动记录）"
            };
            table_body = table_body.child(
                div().id("audit-empty").w_full().py_12().flex().justify_center()
                    .child(Label::new(empty_text).text_sm().text_color(muted_fg_c()).id("audit-empty-text")),
            );
        } else {
            for (i, e) in page_rows.iter().enumerate() {
                let eid = e.id;
                let is_open = expanded == Some(eid);
                let source_text = if e.source_kind.is_empty() {
                    "—".to_string()
                } else {
                    let lbl = source_label(&e.source_kind);
                    if lbl.is_empty() { e.source_kind.clone() } else { lbl.to_string() }
                };
                let source_col = tone_hex(source_badge_color(&e.source_kind));
                let actor_col = tone_hex(actor_badge_color(&e.actor_type));
                let rcol = tone_hex(result_color(&e.result));
                let rlbl = result_label(&e.result);
                let actor_display = e.actor_type.clone();

                let mut row_el = v_flex()
                    .id(ElementId::Name(format!("audit-row-wrap-{}", i).into()))
                    .w_full()
                    .border_b_1()
                    .border_color(tinted(0x8b99ad, 0.12))
                    .child(
                        h_flex()
                            .id(ElementId::Name(format!("audit-row-{}", i).into()))
                            .w_full()
                            .min_h(px(32.))
                            .px_4()
                            .py_1()
                            .gap_2()
                            .items_center()
                            .child(
                                div().w(px(52.)).flex_shrink_0().flex().items_center().gap_1()
                                    .child(Label::new(result_icon(&e.result)).text_xs().text_color(tone_fg(result_color(&e.result)))
                                        .id(ElementId::Name(format!("audit-status-icon-{}", i).into())))
                                    .child(Label::new(rlbl).text_xs().text_color(tone_fg(result_color(&e.result)))
                                        .id(ElementId::Name(format!("audit-status-label-{}", i).into()))),
                            )
                            .child(
                                div().w(px(146.)).flex_shrink_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                                    .child(Label::new(e.created_at.chars().take(19).collect::<String>())
                                        .text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("audit-time-{}", i).into()))),
                            )
                            .child(
                                div().w(px(64.)).flex_shrink_0().flex().items_center()
                                    .child(
                                        div().px(px(6.)).py(px(1.)).rounded(px(10.)).bg(badge_bg(actor_col))
                                            .child(Label::new(actor_display).text_xs().text_color(color(actor_col))
                                                .id(ElementId::Name(format!("audit-actor-{}", i).into()))),
                                    ),
                            )
                            .child(
                                div().w(px(104.)).flex_shrink_0().flex().items_center().gap_1()
                                    .when(!e.source_kind.is_empty(), |q| {
                                        q.child(
                                            div().px(px(6.)).py(px(1.)).rounded(px(10.)).bg(badge_bg(source_col))
                                                .child(Label::new(source_text.clone()).text_xs().text_color(color(source_col))
                                                    .id(ElementId::Name(format!("audit-source-{}", i).into()))),
                                        )
                                    })
                                    .when(e.source_kind == "tunnel" && !e.source_ip.is_empty(), |q| {
                                        q.child(Label::new(e.source_ip.clone()).text_xs().text_color(tone_fg(0xf59e0b))
                                            .id(ElementId::Name(format!("audit-source-ip-{}", i).into())))
                                    }),
                            )
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                                    .child(Label::new(e.command.clone()).text_xs().text_color(text_c())
                                        .id(ElementId::Name(format!("audit-command-{}", i).into()))),
                            )
                            .child(
                                div().w(px(60.)).flex_shrink_0()
                                    .child(Label::new(format!("{}ms", e.duration_ms)).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("audit-duration-{}", i).into()))),
                            )
                            .child(
                                div().w(px(48.)).flex_shrink_0().flex().justify_end()
                                    .child(secondary_btn(ElementId::Name(format!("audit-toggle-{}", i).into())).xsmall()
                                        .label(if is_open { "收起" } else { "详情" })
                                        .on_click(cx.listener(move |v, _, _, cx| {
                                            v.expanded = if v.expanded == Some(eid) { None } else { Some(eid) };
                                            cx.notify();
                                        }))),
                            ),
                    );

                if is_open {
                    let args = redact_field(&e.args_json);
                    let source_detail = match (e.source_kind.is_empty(), e.source_ip.is_empty()) {
                        (true, true) => "—".to_string(),
                        (false, true) => source_text.clone(),
                        (true, false) => e.source_ip.clone(),
                        (false, false) => format!("{} · {}", source_text, e.source_ip),
                    };
                    row_el = row_el.child(
                        v_flex()
                            .id(ElementId::Name(format!("audit-detail-{}", i).into()))
                            .w_full()
                            .px_4()
                            .py_2()
                            .gap_1()
                            .bg(alt_surface_c())
                            .border_t_1()
                            .border_color(tinted(0x8b99ad, 0.08))
                            .child(
                                h_flex().id(ElementId::Name(format!("audit-detail-meta-{}", i).into()))
                                    .gap_3().items_center().flex_wrap()
                                    .child(Label::new(format!("操作人: {}", e.actor_name)).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("audit-detail-actor-{}", i).into())))
                                    .child(Label::new(format!("目标: {}", e.target)).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("audit-detail-target-{}", i).into())))
                                    .child(Label::new(format!("结果: {} ({})", rlbl, e.result)).text_xs().text_color(color(rcol))
                                        .id(ElementId::Name(format!("audit-detail-result-{}", i).into())))
                                    .child(Label::new(format!("来源: {}", source_detail)).text_xs().text_color(muted_fg_c())
                                        .id(ElementId::Name(format!("audit-detail-source-{}", i).into()))),
                            )
                            .child(Label::new("参数（敏感字段已自动脱敏）").text_xs().text_color(muted_fg_c())
                                .id(ElementId::Name(format!("audit-detail-redact-hint-{}", i).into())))
                            .child(Label::new(if args.is_empty() { "（无参数）".into() } else { args })
                                .text_xs().text_color(if is_light_mode() { color(0x334155) } else { super::ui_style::code_fg_c() })
                                .id(ElementId::Name(format!("audit-detail-args-{}", i).into()))),
                    );
                }
                table_body = table_body.child(row_el);
            }
        }

        // ---------- 底部固定分页 + 导出 CSV ----------
        let footer = h_flex()
            .id("audit-footer")
            .w_full()
            .px_4()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .bg(card_bg())
            .border_t_1()
            .border_color(border_c())
            .flex_shrink_0()
            .child(
                Label::new(format!("共 {} 条记录 · 第 {} / {} 页", filtered.len(), page, total_pages))
                    .text_xs().text_color(muted_fg_c())
                    .id("audit-page-info"),
            )
            .child(
                h_flex().id("audit-pagination").gap_2().items_center()
                    .child(secondary_btn("audit-prev").xsmall().label("上一页")
                        .disabled(page <= 1)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            let _ = (page_size, total_pages);
                            if v.page > 1 { v.page -= 1; }
                            cx.notify();
                        })))
                    .child(Label::new(format!("{} / {}", page, total_pages)).text_xs().text_color(text_c()).id("audit-page-current"))
                    .child(secondary_btn("audit-next").xsmall().label("下一页")
                        .disabled(page >= total_pages)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            let total = v.filtered_rows().len();
                            let (_, pages, _) = page_bounds(total, v.page, PAGE_SIZE);
                            if v.page < pages { v.page += 1; }
                            cx.notify();
                        }))),
            )
            .child(
                primary_action_btn("audit-export").xsmall().label("导出 CSV")
                    .on_click(cx.listener(|v, _, _, cx| v.export_csv(cx))),
            );

        let status_color = if status.starts_with("导出失败") || status.starts_with("读取审计失败") {
            tone_fg(0xf87171)
        } else if status.starts_with("已导出") {
            tone_fg(0x10b981)
        } else {
            muted_fg_c()
        };
        let status_bar = h_flex()
            .id("audit-status-bar")
            .w_full()
            .px_4()
            .pb_2()
            .bg(card_bg())
            .flex_shrink_0()
            .child(Label::new(status).text_xs().text_color(status_color).id("audit-status"));

        let panel = div()
            .id("audit-panel")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .overflow_hidden()
            .child(header)
            .child(table_header)
            .child(table_body)
            .child(footer)
            .child(status_bar);

        div()
            .id("audit-root")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .flex()
            .flex_col()
            .bg(page_bg())
            .p_4()
            .child(panel)
    }
}

#[cfg(test)]
mod audit_view_tests {
    use super::*;

    #[test]
    fn dropdown_labels_map_to_core_values() {
        assert_eq!(value_for_label(&ACTORS, "CLI"), "cli");
        assert_eq!(value_for_label(&ACTORS, "全部发起方"), "");
        assert_eq!(value_for_label(&RESULTS, "被拦截"), "blocked");
        assert_eq!(value_for_label(&SOURCES, "公网隧道"), "tunnel");
        assert_eq!(value_for_label(&SOURCES, "系统自动"), "self");
    }

    #[test]
    fn pagination_bounds_clamp_and_keep_one_page_when_empty() {
        assert_eq!(page_bounds(0, 9, 20), (1, 1, 20));
        assert_eq!(page_bounds(45, 0, 20), (1, 3, 20));
        assert_eq!(page_bounds(45, 2, 20), (2, 3, 20));
        assert_eq!(page_bounds(45, 99, 20), (3, 3, 20));
        assert_eq!(page_bounds(21, 2, 20), (2, 2, 20));
    }

    #[test]
    fn source_and_result_display_labels_match_original() {
        assert_eq!(source_label("local"), "本机");
        assert_eq!(source_label("lan"), "局域网");
        assert_eq!(source_label("tunnel"), "公网");
        assert_eq!(source_label("self"), "系统");
        assert_eq!(result_label("success"), "成功");
        assert_eq!(result_label("failed"), "失败");
        assert_eq!(result_label("blocked"), "被拦截");
        assert_eq!(result_icon("blocked"), "⊘");
    }

    fn row(id: i64, actor: &str, result: &str, source: &str, command: &str, target: &str, date: &str) -> AuditRow {
        AuditRow {
            id,
            actor_type: actor.into(),
            actor_name: "ops".into(),
            command: command.into(),
            args_json: r#"{"password":"secret-xyz","safe":"ok"}"#.into(),
            target: target.into(),
            result: result.into(),
            duration_ms: 12,
            created_at: format!("{} 10:00:00", date),
            source_ip: String::new(),
            source_kind: source.into(),
        }
    }

    #[test]
    fn date_range_is_inclusive_interval_not_exact_day_prefix() {
        let rows = vec![
            row(1, "cli", "success", "local", "deploy", "svc-a", "2026-12-28"),
            row(2, "cli", "success", "local", "deploy", "svc-b", "2026-12-29"),
            row(3, "cli", "success", "local", "deploy", "svc-c", "2026-12-30"),
            row(4, "cli", "success", "local", "deploy", "svc-d", "2027-01-02"),
        ];
        // 起始早于所有记录、截止晚于所有记录 → 全部命中（原前缀实现会返回 0 条）
        assert_eq!(filter_audit_view(&rows, "", "", "", "", "2026-12-01", "2027-01-31").len(), 4);
        // 纯起始日期 >= 当天
        assert_eq!(filter_audit_view(&rows, "", "", "", "", "2026-12-29", "").len(), 3);
        // 纯截止日期 <= 当天（包含当天全天）
        assert_eq!(filter_audit_view(&rows, "", "", "", "", "", "2026-12-29").len(), 2);
        // 区间内
        let mid = filter_audit_view(&rows, "", "", "", "", "2026-12-29", "2026-12-30");
        assert_eq!(mid.iter().map(|r| r.id).collect::<Vec<_>>(), vec![2, 3]);
        // 区间外
        assert!(filter_audit_view(&rows, "", "", "", "", "2027-01-01", "2027-01-01").is_empty());
        // 日期起点晚于终点时不命中
        assert!(filter_audit_view(&rows, "", "", "", "", "2026-12-30", "2026-12-29").is_empty());
    }

    #[test]
    fn combined_filters_match_db_semantics_and_redact_detail() {
        let rows = vec![
            row(1, "cli", "success", "local", "deploy-web", "svc-a", "2026-12-29"),
            row(2, "ai", "blocked", "tunnel", "delete-db", "svc-b", "2026-12-29"),
            row(3, "cli", "failed", "lan", "restart", "svc-b", "2026-12-30"),
        ];
        let got = filter_audit_view(&rows, "cli", "", "", "svc-b", "2026-12-29", "2026-12-30");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, 3);
        let portal = filter_audit_view(&rows, "", "blocked", "tunnel", "delete", "", "");
        assert_eq!(portal.len(), 1);
        assert_eq!(portal[0].id, 2);
        let detail = redact_field(&rows[0].args_json);
        assert!(!detail.contains("secret-xyz"));
        assert!(detail.contains("[已隐藏]"));
        assert!(detail.contains("ok"));
    }
}
