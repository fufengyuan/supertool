//! F11 操作审计：对齐 `src/views/audit/AuditView.vue`。
//! 顶部筛选行（发起方 / 结果 / 来源标准下拉 + 起止日期 / 关键字输入 + 刷新 + 总数）、
//! 紧凑表格、行内详情展开（参数经 core 脱敏）、底部分页与脱敏 CSV 导出。

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{border_c, card_bg, color, muted_c, page_bg, primary_btn, primary_c, secondary_btn, surface_alt_c, text_c, tinted};
use super::w4_state::{AuditRow, audit_to_csv, filter_audit, redact_field};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{Disableable, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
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
            InputState::new(window, cx).placeholder("关键字（命令 / 目标 / 操作人）…")
        });
        let from_input = cx.new(|cx| InputState::new(window, cx).placeholder("起始日期"));
        let to_input = cx.new(|cx| InputState::new(window, cx).placeholder("截止日期"));
        cx.subscribe(&keyword_input, |this, _i, ev, cx| match ev {
            InputEvent::Change | InputEvent::PressEnter { .. } => {
                this.keyword = this.keyword_input.read(cx).value().to_string();
                this.page = 1;
                cx.notify();
            }
            _ => {}
        }).detach();
        cx.subscribe(&from_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => {
                this.date_from = this.from_input.read(cx).value().to_string();
                this.page = 1;
                cx.notify();
            }
            _ => {}
        }).detach();
        cx.subscribe(&to_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => {
                this.date_to = this.to_input.read(cx).value().to_string();
                this.page = 1;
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
                        this.status = format!("审计记录 {} 条（敏感参数已脱敏）", this.rows.len());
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

    pub fn export_csv(&mut self, cx: &mut Context<Self>) {
        let filtered = filter_audit(
            &self.rows,
            Some(&self.actor),
            Some(&self.result),
            Some(&self.source),
            &self.keyword,
            &self.date_from,
            &self.date_to,
        );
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
                    .child(super::icons::tabler_icon("log-aggregator", 16.).text_color(primary_c()))
                    .child(Label::new("操作审计").text_sm().text_color(text_c()).font_semibold().id("audit-title-label")),
            )
            .child(
                h_flex().id("audit-filter-row").gap_2().items_center().flex_1().min_w_0().flex_wrap()
                    .child(div().w(px(104.)).flex_shrink_0().child(self.actor_dropdown.element("audit-actor-select", 104.)))
                    .child(div().w(px(92.)).flex_shrink_0().child(self.result_dropdown.element("audit-result-select", 92.)))
                    .child(div().w(px(104.)).flex_shrink_0().child(self.source_dropdown.element("audit-source-select", 104.)))
                    .child(Input::new(&self.from_input).w(px(108.)).id("audit-from-input"))
                    .child(Input::new(&self.to_input).w(px(108.)).id("audit-to-input"))
                    .child(Input::new(&self.keyword_input).w(px(170.)).id("audit-keyword-input"))
                    .child(secondary_btn("audit-refresh").xsmall().label("刷新")
                        .on_click(cx.listener(|v, _, _, cx| v.reload(cx)))),
            )
            .child(
                Label::new(format!("{} 条记录", filtered_count))
                    .text_xs()
                    .text_color(muted_c())
                    .id("audit-count"),
            )
            .into_any_element()
    }
}

impl Render for AuditView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = filter_audit(
            &self.rows,
            Some(&self.actor),
            Some(&self.result),
            Some(&self.source),
            &self.keyword,
            &self.date_from,
            &self.date_to,
        );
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
        let status = self.status.clone();

        let header = self.render_filter_header(cx, filtered.len());

        // ---------- 紧凑表格表头 ----------
        let table_header = h_flex()
            .id("audit-table-head")
            .w_full()
            .px_4()
            .py_1()
            .gap_2()
            .items_center()
            .bg(super::ui_style::surface_alt_c())
            .border_b_1()
            .border_color(border_c())
            .child(div().w(px(52.)).flex_shrink_0().child(Label::new("结果").text_xs().text_color(muted_c()).id("audit-col-result")))
            .child(div().w(px(146.)).flex_shrink_0().child(Label::new("时间").text_xs().text_color(muted_c()).id("audit-col-time")))
            .child(div().w(px(64.)).flex_shrink_0().child(Label::new("发起方").text_xs().text_color(muted_c()).id("audit-col-actor")))
            .child(div().w(px(104.)).flex_shrink_0().child(Label::new("来源").text_xs().text_color(muted_c()).id("audit-col-source")))
            .child(div().flex_1().min_w(px(0.)).child(Label::new("命令").text_xs().text_color(muted_c()).id("audit-col-command")))
            .child(div().w(px(60.)).flex_shrink_0().child(Label::new("耗时").text_xs().text_color(muted_c()).id("audit-col-duration")))
            .child(div().w(px(48.)).flex_shrink_0().child(Label::new("操作").text_xs().text_color(muted_c()).id("audit-col-action")));

        let mut table_body = v_flex().id("audit-table-body").w_full().flex_1().min_h(px(0.)).overflow_y_scrollbar();
        if page_rows.is_empty() {
            let empty_text = if loading {
                "加载中..."
            } else {
                "暂无审计记录（CLI 写操作会自动记录）"
            };
            table_body = table_body.child(
                div().id("audit-empty").w_full().py_12().flex().justify_center()
                    .child(Label::new(empty_text).text_sm().text_color(muted_c()).id("audit-empty-text")),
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
                let source_col = source_badge_color(&e.source_kind);
                let actor_col = actor_badge_color(&e.actor_type);
                let rcol = result_color(&e.result);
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
                                    .child(Label::new(result_icon(&e.result)).text_xs().text_color(color(rcol))
                                        .id(ElementId::Name(format!("audit-status-icon-{}", i).into())))
                                    .child(Label::new(rlbl).text_xs().text_color(color(rcol))
                                        .id(ElementId::Name(format!("audit-status-label-{}", i).into()))),
                            )
                            .child(
                                div().w(px(146.)).flex_shrink_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                                    .child(Label::new(e.created_at.chars().take(19).collect::<String>())
                                        .text_xs().text_color(muted_c())
                                        .id(ElementId::Name(format!("audit-time-{}", i).into()))),
                            )
                            .child(
                                div().w(px(64.)).flex_shrink_0().flex().items_center()
                                    .child(
                                        div().px(px(6.)).py(px(1.)).rounded(px(10.)).bg(tinted(actor_col, 0.16))
                                            .child(Label::new(actor_display).text_xs().text_color(color(actor_col))
                                                .id(ElementId::Name(format!("audit-actor-{}", i).into()))),
                                    ),
                            )
                            .child(
                                div().w(px(104.)).flex_shrink_0().flex().items_center().gap_1()
                                    .when(!e.source_kind.is_empty(), |q| {
                                        q.child(
                                            div().px(px(6.)).py(px(1.)).rounded(px(10.)).bg(tinted(source_col, 0.16))
                                                .child(Label::new(source_text.clone()).text_xs().text_color(color(source_col))
                                                    .id(ElementId::Name(format!("audit-source-{}", i).into()))),
                                        )
                                    })
                                    .when(e.source_kind == "tunnel" && !e.source_ip.is_empty(), |q| {
                                        q.child(Label::new(e.source_ip.clone()).text_xs().text_color(color(0xf59e0b))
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
                                    .child(Label::new(format!("{}ms", e.duration_ms)).text_xs().text_color(muted_c())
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
                            .bg(surface_alt_c())
                            .border_t_1()
                            .border_color(tinted(0x8b99ad, 0.08))
                            .child(
                                h_flex().id(ElementId::Name(format!("audit-detail-meta-{}", i).into()))
                                    .gap_3().items_center().flex_wrap()
                                    .child(Label::new(format!("操作人: {}", e.actor_name)).text_xs().text_color(super::ui_style::code_muted_c())
                                        .id(ElementId::Name(format!("audit-detail-actor-{}", i).into())))
                                    .child(Label::new(format!("目标: {}", e.target)).text_xs().text_color(super::ui_style::code_muted_c())
                                        .id(ElementId::Name(format!("audit-detail-target-{}", i).into())))
                                    .child(Label::new(format!("结果: {} ({})", rlbl, e.result)).text_xs().text_color(color(rcol))
                                        .id(ElementId::Name(format!("audit-detail-result-{}", i).into())))
                                    .child(Label::new(format!("来源: {}", source_detail)).text_xs().text_color(super::ui_style::code_muted_c())
                                        .id(ElementId::Name(format!("audit-detail-source-{}", i).into()))),
                            )
                            .child(Label::new("参数（敏感字段已自动脱敏）").text_xs().text_color(muted_c())
                                .id(ElementId::Name(format!("audit-detail-redact-hint-{}", i).into())))
                            .child(Label::new(if args.is_empty() { "（无参数）".into() } else { args })
                                .text_xs().text_color(super::ui_style::code_fg_c())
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
                    .text_xs().text_color(muted_c())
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
                            let total = filter_audit(&v.rows, Some(&v.actor), Some(&v.result), Some(&v.source),
                                &v.keyword, &v.date_from, &v.date_to).len();
                            let (_, pages, _) = page_bounds(total, v.page, PAGE_SIZE);
                            if v.page < pages { v.page += 1; }
                            cx.notify();
                        }))),
            )
            .child(
                primary_btn("audit-export").xsmall().label("导出 CSV")
                    .on_click(cx.listener(|v, _, _, cx| v.export_csv(cx))),
            );

        let status_bar = h_flex()
            .id("audit-status-bar")
            .w_full()
            .px_4()
            .pb_2()
            .bg(card_bg())
            .flex_shrink_0()
            .child(Label::new(status).text_xs().text_color(muted_c()).id("audit-status"));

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
            .size_full()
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
}
