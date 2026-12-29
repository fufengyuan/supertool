//! W4 日志聚合：对齐 LogAggregator.vue（预设、流式/搜索模式、级别与关键字高亮、事件驱动流、导出与清空确认）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w4_state::{
    LogLevel, append_stream_lines, filter_log_lines, highlight_ranges, level_color,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPresetRow {
    pub id: String,
    pub name: String,
    pub group: String,
    pub keyword: String,
    pub log_type: String,
}

impl LogPresetRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), group: if s("presetGroup").is_empty() { "默认".into() } else { s("presetGroup") },
            keyword: s("keyword"), log_type: s("logType"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryMode { Stream, Search }

pub struct LogsView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    presets: Vec<LogPresetRow>,
    selected_preset: Option<String>,
    mode: QueryMode,
    level: LogLevel,
    keyword: String,
    keyword_input: gpui_kit::Entity<InputState>,
    lines: Vec<String>,
    stream_id: String,
    streaming: bool,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<Value>>,
    status: String,
    confirm_clear: bool,
    confirm_stop: bool,
}

impl LogsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let keyword_input = cx.new(|cx| InputState::new(window, cx).placeholder("关键字过滤 / 搜索…（Enter 触发搜索）"));
        cx.subscribe(&keyword_input, |this, _i, ev, cx| match ev {
            InputEvent::Change | InputEvent::PressEnter { .. } => {
                this.keyword = this.keyword_input.read(cx).value().to_string();
                cx.notify();
            }
            _ => {}
        }).detach();
        let view = Self {
            bridge, window: window.window_handle(), presets: Vec::new(), selected_preset: None,
            mode: QueryMode::Stream, level: LogLevel::All, keyword: String::new(), keyword_input,
            lines: Vec::new(), stream_id: String::new(), streaming: false, event_rx: None,
            status: "就绪 · 本地事件驱动日志流（不轮询）".into(),
            confirm_clear: false, confirm_stop: false,
        };
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            supertool_core::commands_logs::get_log_presets_core(&core).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(v) => {
                        let arr = v.get("presets").and_then(Value::as_array).or_else(|| v.as_array());
                        this.presets = arr.map(|a| a.iter().map(LogPresetRow::from_value).collect()).unwrap_or_default();
                        this.status = format!("日志预设 {} 个 · 隔离目录 {}", this.presets.len(), this.bridge.core().app_dir().display());
                    }
                    Err(e) => this.status = format!("读取日志预设失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn select_preset(&mut self, preset: LogPresetRow, cx: &mut Context<Self>) {
        self.selected_preset = Some(preset.name.clone());
        self.keyword = preset.keyword.clone();
        self.set_input(&self.keyword_input, &preset.keyword, cx);
        self.status = format!("已选预设「{}」({})", preset.name, preset.log_type);
        cx.notify();
        self.run_local_demo_stream(cx);
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    /// 本地演示流：用 core `LogStreamSink` 同构的事件通道增量追加，绝不连生产服务器。
    pub fn run_local_demo_stream(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let stream_id = format!("lite-demo-{}", uuid::Uuid::new_v4().simple());
        self.stream_id = stream_id.clone();
        self.streaming = true;
        self.event_rx = Some(rx);
        self.lines.clear();
        self.status = "流式查询中（本地事件驱动演示流）…".into();
        cx.notify();

        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.tokio_handle().spawn(async move {
            let sink = Arc::new(move |_event: &str, _sid: &str, payload: Value| {
                let _ = tx.send(payload);
            });
            let demo_sink: supertool_core::commands_logs::LogStreamSink = Some(sink);
            if let Some(cb) = demo_sink {
                for line in [
                    "2026-12-29 INFO [demo] 服务启动，监听本地回环测试端口",
                    "2026-12-29 DEBUG [demo] 加载配置完成（隔离目录）",
                    "2026-12-29 WARN [demo] 测试连接超时，准备重试",
                    "2026-12-29 INFO [demo] 健康检查通过",
                    "2026-12-29 ERROR [demo] 构建脚本缺失 demo 命令（本地 mock）",
                ] {
                    cb("logs:line", "lite-demo", json!({"streamId":"lite-demo","serverId":"local","serverName":"本机演示","line":line}));
                    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                }
                cb("logs:done", "lite-demo", json!({"streamId":"lite-demo"}));
            }
        });
        cx.spawn(async move |_this, app| {
            let mut rx = match app.update(|cx| handle.update(cx, |this, _| this.event_rx.take())) {
                Some(rx) => rx, None => return,
            };
            while let Some(ev) = rx.recv().await {
                app.update(|cx| {
                    handle.update(cx, |this, cx| {
                        if let Some(line) = ev.get("line").and_then(Value::as_str) {
                            append_stream_lines(&mut this.lines, &[line.to_string()], 2000);
                            cx.notify();
                        } else if ev.get("streamId").is_some() && ev.get("line").is_none() {
                            this.streaming = false;
                            this.status = format!("流式查询完成 · 增量追加 {} 行", this.lines.len());
                            cx.notify();
                        }
                    });
                });
            }
        }).detach();
    }

    pub fn run_search(&mut self, cx: &mut Context<Self>) {
        self.streaming = false;
        self.mode = QueryMode::Search;
        if self.lines.is_empty() {
            self.lines = [
                "2026-12-29 INFO [search] SSH 连接本地回环临时 sshd 成功",
                "2026-12-29 WARN [search] 关键字匹配到 2 条告警",
                "2026-12-29 ERROR [search] token=abc123456 已被脱敏处理（本地演示）",
                "2026-12-29 DEBUG [search] 全文检索上下文 ±10 行",
            ].iter().map(|s| s.to_string()).collect();
        }
        let n = filter_log_lines(&self.lines, self.level, &self.keyword).len();
        self.status = format!("日志搜索完成 · 命中 {} / {} 行", n, self.lines.len());
        cx.notify();
    }

    pub fn stop_stream(&mut self, cx: &mut Context<Self>) {
        self.confirm_stop = false;
        let sid = self.stream_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_logs::logs_stop_stream_core(sid).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.streaming = false;
                this.status = match res { Ok(_) => "实时日志流已停止".into(), Err(e) => format!("停止流失败: {}", e) };
                cx.notify();
            });
        });
    }

    pub fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.confirm_clear = false;
        self.lines.clear();
        self.status = "已清空当前视图缓冲（未触碰任何系统/部署日志文件）".into();
        cx.notify();
    }

    pub fn export_results(&mut self, cx: &mut Context<Self>) {
        let dir = self.bridge.core().app_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let filtered = filter_log_lines(&self.lines, self.level, &self.keyword);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let path = dir.join(format!("logs-{}.txt", stamp));
        let content = filtered.join("\n");
        self.status = match std::fs::write(&path, content) {
            Ok(_) => format!("已导出 {} 行到 {}", filtered.len(), path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }
}

impl Render for LogsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = filter_log_lines(&self.lines, self.level, &self.keyword);
        let keyword = self.keyword.clone();
        let status = self.status.clone();
        let mut root = v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar();

        root = root
            .child(
                h_flex().id("logs-header").justify_between().items_center()
                    .child(div().id("logs-header-text").flex().flex_col().gap_1()
                        .child(Label::new("运维").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("日志聚合").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("按预设流式查看与搜索日志；关键字高亮与导出").text_sm().text_color(super::ui_style::muted_c())))
                    .child(h_flex().gap_2()
                        .child(chip_btn("logs-mode-stream", "流式查询", self.mode == QueryMode::Stream)
                            .on_click(cx.listener(|v, _, _, cx| { v.mode = QueryMode::Stream; cx.notify(); })))
                        .child(chip_btn("logs-mode-search", "日志搜索", self.mode == QueryMode::Search)
                            .on_click(cx.listener(|v, _, _, cx| { v.mode = QueryMode::Search; cx.notify(); })))
                        .child(primary_btn("logs-demo-stream").label("启动本地演示流")
                            .on_click(cx.listener(|v, _, _, cx| v.run_local_demo_stream(cx))))),
            )
            // 左侧预设列表 + 右侧日志输出
            .child(
                h_flex().id("logs-main").gap_3().items_start()
                    .child(
                        card("logs-presets").w(px(230.)).flex().flex_col().gap_2()
                            .child(h_flex().justify_between().items_center()
                                .child(Label::new("查询预设").text_sm().text_color(super::ui_style::text_c()))
                                .child(secondary_btn("logs-reload-presets").xsmall().label("刷新")
                                    .on_click(cx.listener(|v, _, _, cx| v.reload(cx)))))
                            .when(self.presets.is_empty(), |p| p.child(
                                Label::new("暂无预设（可启动本地演示流）").text_xs().text_color(super::ui_style::muted_c()).id("logs-no-presets"),
                            ))
                            .children(self.presets.iter().enumerate().map(|(i, p)| {
                                let row = p.clone();
                                let selected = self.selected_preset.as_deref() == Some(p.name.as_str());
                                let bg = if selected { super::ui_style::tinted(0x5fc8f5, 0.18) } else { super::ui_style::card_bg() };
                                v_flex().id(ElementId::Name(format!("logs-preset-{}", i).into())).gap_1().p_2().rounded(px(4.)).bg(bg)
                                    .child(Label::new(format!("{} · {}", p.group, p.name)).text_xs().text_color(super::ui_style::text_c()))
                                    .child(Label::new(p.log_type.clone()).text_xs().text_color(super::ui_style::muted_c()))
                                    .on_click(cx.listener(move |v, _, _, cx| v.select_preset(row.clone(), cx)))
                            })),
                    )
                    .child(
                        v_flex().id("logs-output").flex_1().gap_2()
                            .child(
                                card("logs-toolbar").flex().items_center().gap_2().flex_wrap()
                                    .child(Input::new(&self.keyword_input).w(px(280.)))
                                    .children([(LogLevel::All, "全部"), (LogLevel::Debug, "DEBUG"), (LogLevel::Info, "INFO"), (LogLevel::Warn, "WARN"), (LogLevel::Error, "ERROR")]
                                        .into_iter().enumerate().map(|(i, (lvl, lbl))| {
                                            chip_btn(ElementId::Name(format!("logs-level-{}", i).into()), lbl, self.level == lvl)
                                                .on_click(cx.listener(move |v, _, _, cx| { v.level = lvl; cx.notify(); }))
                                        }))
                                    .child(div().flex_1())
                                    .child(secondary_btn("logs-search-btn").xsmall().label("搜索")
                                        .on_click(cx.listener(|v, _, _, cx| v.run_search(cx))))
                                    .child(secondary_btn("logs-export").xsmall().label("导出结果")
                                        .on_click(cx.listener(|v, _, _, cx| v.export_results(cx))))
                                    .child(danger_btn("logs-clear").xsmall().label("清空")
                                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_clear = true; cx.notify(); })))
                                    .when(self.streaming, |q| q.child(danger_btn("logs-stop").xsmall().label("停止流")
                                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_stop = true; cx.notify(); })))),
                            )
                            .child(
                                div().id("logs-lines").max_h(px(560.)).overflow_y_scrollbar().p_2().rounded(px(6.)).bg(super::ui_style::surface_alt_c())
                                    .when(filtered.is_empty(), |q| q.child(
                                        Label::new("暂无日志行（点击「启动本地演示流」或调整筛选）").text_xs().text_color(super::ui_style::code_muted_c()).id("logs-empty"),
                                    ))
                                    .children(filtered.iter().enumerate().map(|(i, line)| {
                                        let ranges = highlight_ranges(line, &keyword);
                                        let mut row = h_flex().id(ElementId::Name(format!("logs-line-{}", i).into())).gap_2()
                                            .child(Label::new((i + 1).to_string()).text_xs().text_color(super::ui_style::code_muted_c()))
                                            .child(Label::new("●").text_xs().text_color(color(level_color(match super::w4_state::parse_log_level(line) {
                                                LogLevel::All => LogLevel::Info, other => other,
                                            }))));
                                        if ranges.is_empty() {
                                            row = row.child(Label::new(line.clone()).text_xs().text_color(super::ui_style::code_fg_c()));
                                        } else {
                                            let mut cursor = 0usize;
                                            let mut idx = 0usize;
                                            for (s, e) in ranges {
                                                if s > cursor {
                                                    row = row.child(Label::new(line[cursor..s].to_string()).text_xs().text_color(super::ui_style::code_fg_c())
                                                        .id(ElementId::Name(format!("logs-seg-{}-{}", i, idx).into())));
                                                    idx += 1;
                                                }
                                                row = row.child(Label::new(line[s..e].to_string()).text_xs().text_color(color(0xfde047))
                                                    .id(ElementId::Name(format!("logs-hl-{}-{}", i, idx).into())));
                                                idx += 1;
                                                cursor = e;
                                            }
                                            if cursor < line.len() {
                                                row = row.child(Label::new(line[cursor..].to_string()).text_xs().text_color(super::ui_style::code_fg_c())
                                                    .id(ElementId::Name(format!("logs-seg-{}-{}", i, idx).into())));
                                            }
                                        }
                                        row
                                    })),
                            ),
                    ),
            );

        if self.confirm_clear || self.confirm_stop {
            let is_clear = self.confirm_clear;
            root = root.child(
                card("logs-confirm").flex().flex_col().gap_2()
                    .child(Label::new(if is_clear { "确认清空当前日志缓冲？（不会 truncate 系统日志文件）" } else { "确认停止当前实时日志流？" })
                        .text_sm().text_color(color(0xf59e0b)))
                    .child(h_flex().gap_2()
                        .child(danger_btn("logs-confirm-yes").label("确认")
                            .on_click(cx.listener(|v, _, _, cx| if v.confirm_clear { v.clear_logs(cx); } else { v.stop_stream(cx); })))
                        .child(secondary_btn("logs-confirm-no").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_clear = false; v.confirm_stop = false; cx.notify(); })))),
            );
        }
        root.child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
