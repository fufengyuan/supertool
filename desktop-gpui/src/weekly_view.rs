//! W6 周报/报表：对齐 WeeklyReport.vue + TodoReport.vue（周期选择、真实隔离库数据聚合、Markdown 预览、复制与导出）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, primary_btn, secondary_btn};
use super::w6_state::{WeeklyDigest, generate_weekly_markdown, markdown_lines, week_range};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportKind { Weekly, TodoReport }

pub struct WeeklyView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    kind: ReportKind,
    offset_weeks: i64,
    digest: WeeklyDigest,
    status: String,
}

impl WeeklyView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let today = chrono::Local::now().date_naive();
        let (week_start, week_end) = week_range(0, today);
        let view = Self {
            bridge, window: window.window_handle(), kind: ReportKind::Weekly, offset_weeks: 0,
            digest: WeeklyDigest { week_start, week_end, ..Default::default() },
            status: "正在聚合隔离库真实数据…".into(),
        };
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let today = chrono::Local::now().date_naive();
        let (start, end) = week_range(self.offset_weeks, today);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let todos = core.get_all_todos().await?;
            let projects = core.get_all_projects(true).await?;
            let notes = core.get_all_notes(None, None).await?;
            let alerts = core.get_alert_history().await?;
            let arr = |v: &Value| v.as_array().map(|a| a.len()).unwrap_or_else(|| v.get("data").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0));
            let todos_arr = todos.as_array().cloned().unwrap_or_default();
            let done = todos_arr.iter().filter(|t| t.get("completed").and_then(Value::as_bool).unwrap_or(false)
                || t.get("completed").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false)).count();
            let _ = (start.clone(), end.clone());
            Ok(WeeklyDigest {
                week_start: start, week_end: end,
                todos_total: arr(&todos), todos_done: done,
                projects: arr(&projects), notes: arr(&notes), alerts: alerts.len(),
                backups: core.db_read(|conn| conn.query_row("SELECT COUNT(*) FROM lite_backup_history", [], |r| r.get::<_, i64>(0)).unwrap_or(0))? as usize,
            })
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(d) => {
                        this.digest = d;
                        this.status = format!("周期 {} ~ {} · 数据来自隔离库真实记录", this.digest.week_start, this.digest.week_end);
                    }
                    Err(e) => this.status = format!("聚合失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn set_offset(&mut self, delta: i64, cx: &mut Context<Self>) {
        self.offset_weeks = (self.offset_weeks + delta).clamp(-52, 0);
        self.reload(cx);
    }

    pub fn copy_markdown(&mut self, cx: &mut Context<Self>) {
        let md = generate_weekly_markdown(&self.digest);
        let _ = self.window.update(cx, |_, _, app| {
            app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(md));
        });
        self.status = "Markdown 已复制到剪贴板".into();
        cx.notify();
    }

    pub fn export_markdown(&mut self, cx: &mut Context<Self>) {
        let dir = self.bridge.core().app_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("weekly-report-{}.md", self.digest.week_start));
        let md = generate_weekly_markdown(&self.digest);
        self.status = match std::fs::write(&path, md) {
            Ok(_) => format!("已导出 Markdown 到 {}", path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }
}

impl Render for WeeklyView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let md = generate_weekly_markdown(&self.digest);
        let lines = markdown_lines(&md);

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(
                h_flex().id("weekly-header").justify_between().items_center()
                    .child(div().id("weekly-header-text").flex().flex_col().gap_1()
                        .child(Label::new("业务").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new(if self.kind == ReportKind::Weekly { "周报" } else { "任务报告" }).text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("基于隔离库真实任务/项目/告警/备份数据聚合").text_sm().text_color(super::ui_style::muted_c())))
                    .child(h_flex().gap_2()
                        .child(secondary_btn("weekly-copy").label("复制 Markdown")
                            .on_click(cx.listener(|v, _, _, cx| v.copy_markdown(cx))))
                        .child(primary_btn("weekly-export").label("导出 .md")
                            .on_click(cx.listener(|v, _, _, cx| v.export_markdown(cx))))),
            )
            .child(
                card("weekly-toolbar").flex().items_center().gap_2().flex_wrap()
                    .child(chip_btn("weekly-mode-weekly", "周报", self.kind == ReportKind::Weekly)
                        .on_click(cx.listener(|v, _, _, cx| { v.kind = ReportKind::Weekly; cx.notify(); })))
                    .child(chip_btn("weekly-mode-report", "任务报告", self.kind == ReportKind::TodoReport)
                        .on_click(cx.listener(|v, _, _, cx| { v.kind = ReportKind::TodoReport; cx.notify(); })))
                    .child(secondary_btn("weekly-prev").xsmall().label("‹ 上周")
                        .on_click(cx.listener(|v, _, _, cx| v.set_offset(-1, cx))))
                    .child(Label::new(format!("{} ~ {}", self.digest.week_start, self.digest.week_end))
                        .text_sm().text_color(color(0x5fc8f5)))
                    .child(secondary_btn("weekly-next").xsmall().label("本周 ›")
                        .on_click(cx.listener(|v, _, _, cx| v.set_offset(1, cx)))),
            )
            .child(
                card("weekly-preview").flex().flex_col().gap_1().max_h(px(520.)).overflow_y_scrollbar()
                    .child(Label::new("Markdown 预览").text_sm().text_color(super::ui_style::text_c()))
                    .children(lines.iter().enumerate().map(|(i, l)| {
                        let (text, col) = match l {
                            super::w6_state::MdLine::Heading(h) => (format!("## {}", h), 0x5fc8f5),
                            super::w6_state::MdLine::Bullet(b) => (format!("• {}", b), 0xdce3ec),
                            super::w6_state::MdLine::Code(c) => (c.clone(), 0x86efac),
                            super::w6_state::MdLine::Quote(q) => (format!("> {}", q), 0x8b99ad),
                            super::w6_state::MdLine::Text(t) => (t.clone(), 0xdce3ec),
                        };
                        div().id(ElementId::Name(format!("weekly-md-{}", i).into()))
                            .child(Label::new(text).text_sm().text_color(color(col)))
                    })),
            )
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
