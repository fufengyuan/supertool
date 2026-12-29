//! M4 概览看板：通过 CoreBridge 聚合 core 真实数据，页面样式对齐原版综合看板。

use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::theme::nav_icon;
use chrono::Datelike;
use super::calendar::{WEEK_DAYS, build_year_calendar};
use super::ui_style::{card, color, icon_chip, primary_btn, secondary_btn};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct GotoNav {
    pub nav_id: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct OverviewStats {
    pub todo_total: usize,
    pub todo_open: usize,
    pub todo_completed: usize,
    pub todo_due_today_or_overdue: usize,
    pub server_count: usize,
    pub db_connection_count: usize,
}

pub fn parse_overview_stats(
    todos: &Value,
    servers: &Value,
    db_conn_count: usize,
    today: &str,
) -> Result<OverviewStats, String> {
    let items = super::todo_state::parse_todos(todos)?;
    let servers = servers
        .as_array()
        .ok_or_else(|| "get_all_servers 返回值不是数组".to_string())?;
    Ok(OverviewStats {
        todo_total: items.len(),
        todo_open: super::todo_state::open_count(&items),
        todo_completed: super::todo_state::completed_count(&items),
        todo_due_today_or_overdue: super::todo_state::due_today_or_overdue_count(&items, today),
        server_count: servers.len(),
        db_connection_count: db_conn_count,
    })
}

pub struct OverviewView {
    bridge: CoreBridge,
    stats: OverviewStats,
    recent_todos: Vec<super::todo_state::TodoItem>,
    status: String,
    cal_year: i32,
}

impl OverviewView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mut view = Self {
            bridge,
            stats: OverviewStats::default(),
            recent_todos: Vec::new(),
            status: "正在聚合 core 真实数据…".to_string(),
            cal_year: chrono::Local::now().year(),
        };
        view.refresh(cx);
        view
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.status = "正在聚合 core 真实数据…".to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let todos = core.get_all_todos().await?;
                let servers = core.get_all_servers().await?;
                let count = core.db_read(|conn| {
                    conn.query_row(
                        "SELECT COUNT(*) FROM db_connections",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|e| e.to_string())
                })?;
                let count = count?;
                Ok((todos, servers, count.max(0) as usize))
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok((todos, servers, count)) => {
                        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                        match parse_overview_stats(&todos, &servers, count, &today) {
                            Ok(stats) => {
                                this.stats = stats;
                                this.recent_todos = super::todo_state::parse_todos(&todos)
                                    .unwrap_or_default()
                                    .into_iter()
                                    .take(3)
                                    .collect();
                                this.status = format!("综合看板 · 下次刷新 / 数据来自隔离库 · 今日 {}", today);
                            }
                            Err(e) => this.status = format!("聚合失败: {}", e),
                        }
                        cx.notify();
                    }
                    Err(e) => {
                        this.status = format!("读取 core 数据失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    fn card(
        &self,
        title: &'static str,
        value: String,
        detail: impl Into<String>,
        view_id: &'static str,
        nav_id: u8,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let icon_color = super::theme::nav_icon_color(view_id);
        card(ElementId::Name(format!("overview-card-{}-{}", title, nav_id).into()))
            .flex_1()
            .min_w(px(210.))
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                h_flex()
                    .id(ElementId::Name(format!("ov-card-head-{}-{}", title, nav_id).into()))
                    .gap_2()
                    .items_center()
                    .child(icon_chip(
                        ElementId::Name(format!("ov-chip-{}-{}", title, nav_id).into()),
                        icon_color,
                        false,
                    ).child(div().text_color(color(icon_color)).child(nav_icon(view_id))))
                    .child(Label::new(title).text_sm().text_color(super::ui_style::muted_c()).id(
                        ElementId::Name(format!("ov-title-{}-{}", title, nav_id).into()),
                    )),
            )
            .child(
                Label::new(value)
                    .text_xl()
                    .text_color(super::ui_style::text_c())
                    .id(ElementId::Name(format!("ov-value-{}-{}", title, nav_id).into())),
            )
            .child(
                Label::new(detail.into())
                    .text_xs()
                    .text_color(super::ui_style::muted_c())
                    .id(ElementId::Name(format!("ov-detail-{}-{}", title, nav_id).into())),
            )
            .child(
                div().flex_1(),
            )
            .child(
                Button::new(ElementId::Name(format!("ov-nav-{}-{}", title, nav_id).into()))
                    .xsmall()
                    .label("查看")
                    .on_click(move |_, _, app| app.dispatch_action(&GotoNav { nav_id })),
            )
    }
}

impl Render for OverviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.stats.clone();
        let recent = self.recent_todos.clone();
        let status = self.status.clone();

        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("ov-header-text")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Label::new("综合看板").text_xl().text_color(super::ui_style::text_c()).id("ov-title-main"))
                            .child(Label::new("下午好 · Lite 验证版实时概览").text_sm().text_color(super::ui_style::muted_c()).id("ov-sub")),
                    )
                    .child(
                        Button::new("overview-refresh")
                            .label("刷新")
                            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .child(self.card("待办事项", format!("{} 进行中", s.todo_open), format!("共 {} 条 · 已完成 {} · 今日/已到期 {}", s.todo_total, s.todo_completed, s.todo_due_today_or_overdue), "todo", 1, cx))
                    .child(self.card("服务器", format!("{} 已配置", s.server_count), "服务器列表（不含密码）", "servers", 2, cx))
                    .child(self.card("数据库连接", format!("{} 已登记", s.db_connection_count), "隔离库 db_connections", "database", 3, cx))
                    .child(self.card("今日到期", format!("{} 条", s.todo_due_today_or_overdue), "未完成且今日或已过期", "todo", 1, cx)),
            )
            .child(
                card("ov-quick-actions")
                    .p_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Label::new("⚡ 快速操作").text_sm().text_color(super::ui_style::text_c()).id("ov-quick-title"))
                    .child(
                        h_flex()
                            .id("ov-quick-buttons")
                            .gap_2()
                            .flex_wrap()
                            .child(
                                primary_btn("ov-go-todos").xsmall().label("+ 任务")
                                    .on_click(|_, _, app| app.dispatch_action(&GotoNav { nav_id: 1 })),
                            )
                            .child(
                                secondary_btn("ov-go-servers").xsmall().label("服务器")
                                    .on_click(|_, _, app| app.dispatch_action(&GotoNav { nav_id: 2 })),
                            )
                            .child(
                                secondary_btn("ov-go-database").xsmall().label("数据库")
                                    .on_click(|_, _, app| app.dispatch_action(&GotoNav { nav_id: 3 })),
                            )
                            .child(
                                secondary_btn("ov-go-ai").xsmall().label("AI 助手")
                                    .on_click(|_, _, app| app.dispatch_action(&GotoNav { nav_id: 6 })),
                            )
                            .child(
                                secondary_btn("ov-go-projects").xsmall().label("项目")
                                    .on_click(|_, _, app| app.dispatch_action(&GotoNav { nav_id: 8 })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .id("ov-lower-panels")
                    .gap_4()
                    .items_start()
                    .child(
                        card("ov-recent-todos")
                            .p_3()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                h_flex()
                                    .id("ov-recent-head")
                                    .items_center()
                                    .justify_between()
                                    .child(Label::new("最近待办").text_sm().text_color(super::ui_style::text_c()).id("ov-recent-title"))
                                    .child(Button::new("ov-recent-all").xsmall().label("查看全部")
                                        .on_click(|_, _, app| app.dispatch_action(&GotoNav { nav_id: 1 }))),
                            )
                            .when(recent.is_empty(), |this| {
                                this.child(
                                    div().id("ov-recent-empty").py_6().flex().items_center().justify_center()
                                        .child(Label::new("暂无待办").text_sm().text_color(super::ui_style::muted_c())),
                                )
                            })
                            .children(recent.into_iter().enumerate().map(|(i, t)| {
                                h_flex()
                                    .id(ElementId::Name(format!("ov-recent-row-{}", i).into()))
                                    .gap_2()
                                    .items_center()
                                    .text_sm()
                                    .child(Label::new(if t.completed { "✓" } else { "○" }).id(ElementId::Name(format!("ov-recent-check-{}", i).into())))
                                    .child(Label::new(t.text).id(ElementId::Name(format!("ov-recent-text-{}", i).into())))
                                    .child(div().flex_1())
                                    .child(Label::new(t.priority).text_xs().text_color(super::ui_style::muted_c()).id(ElementId::Name(format!("ov-recent-prio-{}", i).into())))
                            })),
                    )
                    .child(
                        card("ov-deploy-handoff")
                            .p_3()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(Label::new("最近部署").text_sm().text_color(super::ui_style::text_c()).id("ov-deploy-title"))
                            .child(
                                div().id("ov-deploy-empty").py_2().flex().flex_col().items_center().justify_center().gap_2()
                                    .child(Label::new("部署记录由 CI/CD 模块承接").text_sm().text_color(super::ui_style::muted_c()))
                                    .child(Label::new("Lite 验证版不伪造部署数据，请通过原版 SuperTool 查看").text_xs().text_color(super::ui_style::muted_c())),
                            ),
                    ),
            )
            .child({
                let today = chrono::Local::now().date_naive();
                let months = build_year_calendar(self.cal_year, today);
                let header = h_flex().id("ov-cal-header").items_center().justify_between().mb_2()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(icon_chip("ov-cal-chip", 0x5fc8f5, false).child(div().text_color(color(0x5fc8f5)).child(nav_icon("dashboard"))))
                            .child(Label::new("万年历").text_sm().text_color(super::ui_style::text_c()).id("ov-cal-title")),
                    )
                    .child(
                        h_flex().id("ov-cal-year-btns").items_center().gap_1()
                            .child(secondary_btn("cal-prev-year").xsmall().label("‹")
                                .on_click(cx.listener(|v, _, _, cx| { v.cal_year -= 1; cx.notify(); })))
                            .child(Button::new("cal-year-label").ghost().xsmall().label(format!("{} 年", self.cal_year)))
                            .child(secondary_btn("cal-next-year").xsmall().label("›")
                                .on_click(cx.listener(|v, _, _, cx| { v.cal_year += 1; cx.notify(); })))
                            .child(secondary_btn("cal-this-year").xsmall().label("今年")
                                .on_click(cx.listener(move |v, _, _, cx| { v.cal_year = chrono::Local::now().year(); cx.notify(); }))),
                    );
                let mut rows = v_flex().id("ov-cal-grid").gap_2();
                for r in 0..3 {
                    let mut row = h_flex().gap_3().id(ElementId::Name(format!("ov-cal-row-{}", r).into()));
                    for c in 0..4 {
                        let mc = &months[r * 4 + c];
                        let border_col = if mc.is_current_month { super::ui_style::tinted(0x5fc8f5, 0.5) } else { super::ui_style::border_c() };
                        let mut mc_card = div().flex_1().rounded(px(6.)).border_1().border_color(border_col).bg(super::ui_style::card_bg()).p_2().flex().flex_col().gap_1()
                            .child(Label::new(mc.label.clone()).text_xs().text_color(super::ui_style::text_c()).id(ElementId::Name(format!("cal-mtitle-{}-{}", self.cal_year, mc.month).into())));
                        let mut wrow = h_flex().gap_0();
                        for (wi, wname) in WEEK_DAYS.iter().enumerate() {
                            let col = if wi == 0 || wi == 6 { color(0xfb7185) } else { super::ui_style::muted_c() };
                            wrow = wrow.child(div().flex_1().flex().justify_center().text_xs().text_color(col).child(*wname));
                        }
                        mc_card = mc_card.child(wrow);
                        for (week_i, chunk) in mc.cells.chunks(7).enumerate() {
                            let mut wk = h_flex().gap_0().id(ElementId::Name(format!("cal-wk-{}-{}-{}", self.cal_year, mc.month, week_i).into()));
                            for cell in chunk {
                                let cv: gpui_kit::AnyElement = match cell {
                                        Some(dc) => {
                                            let bg_col = if dc.is_today { super::ui_style::color(0x0ea5e9) } else { super::ui_style::card_bg() };
                                            let txt_col: gpui_kit::Hsla = if dc.is_today { super::ui_style::color(0xffffff) } else if dc.is_weekend { color(0xfb7185) } else { super::ui_style::text_c() };
                                            div().flex_1().h(px(17.)).rounded(px(3.)).bg(bg_col).flex().items_center().justify_center()
                                                .text_xs().text_color(txt_col).child(dc.day.to_string()).into_any_element()
                                        }
                                        None => div().flex_1().h(px(17.)).into_any_element(),
                                    };
                                wk = wk.child(cv);
                            }
                            mc_card = mc_card.child(wk);
                        }
                        row = row.child(mc_card);
                    }
                    rows = rows.child(row);
                }
                card("ov-calendar-card").p_3().flex().flex_col().child(header).child(rows)
            })
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()).id("overview-status"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aggregates_real_core_shapes() {
        let todos = json!([
            {"id": "1", "text": "a", "completed": false, "priority": "high", "dueDate": "2026-12-28", "tag": "dev"},
            {"id": "2", "text": "b", "completed": true, "priority": "medium", "dueDate": "", "tag": ""},
            {"id": "3", "text": "c", "completed": false, "priority": "low", "dueDate": "2027-01-01", "tag": ""}
        ]);
        let servers = json!([{"id": "s1", "name": "local"}]);
        let stats = parse_overview_stats(&todos, &servers, 2, "2026-12-28").unwrap();
        assert_eq!(stats.todo_total, 3);
        assert_eq!(stats.todo_open, 2);
        assert_eq!(stats.todo_completed, 1);
        assert_eq!(stats.todo_due_today_or_overdue, 1);
        assert_eq!(stats.server_count, 1);
        assert_eq!(stats.db_connection_count, 2);
        assert!(parse_overview_stats(&json!({}), &servers, 0, "2026-12-28").is_err());
    }
}
