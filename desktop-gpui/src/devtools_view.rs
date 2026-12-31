//! W7 开发工具箱：对齐 DevTools.vue 左右布局（左分类/搜索/工具列表，右工具名/说明/输入/选项/按钮/输出）。
//! 收录 16 个纯 Rust 工具，每个工具选项完整、无占位；其余工具明确由原版承接。

use super::bridge::CoreBridge;
use super::devtools_logic::*;
use super::ui_style::{card, chip_btn, color, primary_btn, secondary_btn};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};

pub struct DevToolsView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    category: String,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    selected: &'static str,
    input: gpui_kit::Entity<TextareaState>,
    input_b: gpui_kit::Entity<TextareaState>, // 双输入（Diff / HMAC 密钥 / 替换）
    option: gpui_kit::Entity<InputState>,     // 数字/选项/标志
    output: String,
    output_error: bool,
    status: String,
    // 常用选项开关
    flag_a: bool, // 解码 / 压缩 / 大写 / 毫秒 / 去横线 / i 标志 / minify
    flag_b: bool, // URL-safe / 缩进4 / 转日期 / 大写UUID
    portal: bool, // 首页工具宫格门户（对齐 DevTools.vue），点卡片进入工作台
}

impl DevToolsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索工具…"));
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        Self {
            bridge, window: window.window_handle(), category: "全部".into(), query: String::new(), query_input,
            selected: "json", input: cx.new(|cx| TextareaState::new(window, cx)),
            input_b: cx.new(|cx| TextareaState::new(window, cx)),
            option: cx.new(|cx| InputState::new(window, cx).placeholder("选项参数（如缩进/替换/进制）")),
            output: String::new(), output_error: false, status: "选择工具后点「执行」".into(),
            flag_a: false, flag_b: false, portal: true,
        }
    }

    fn set_textarea(&self, e: &gpui_kit::Entity<TextareaState>, value: &str, cx: &mut Context<Self>) {
        let e = e.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { e.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }
    fn set_input(&self, e: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let e = e.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { e.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }
    fn text(&self, e: &gpui_kit::Entity<TextareaState>, cx: &mut Context<Self>) -> String { e.read(cx).value().to_string() }
    fn opt(&self, cx: &mut Context<Self>) -> String { self.option.read(cx).value().trim().to_string() }

    pub fn select_tool(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.selected = id;
        self.portal = false;
        self.output.clear();
        self.output_error = false;
        self.flag_a = false;
        self.flag_b = false;
        self.set_textarea(&self.input, "", cx);
        self.set_textarea(&self.input_b, "", cx);
        self.set_input(&self.option, "", cx);
        self.status = format!("已切换工具: {}", TOOLS.iter().find(|(i, _, _)| *i == id).map(|(_, _, n)| *n).unwrap_or(id));
        cx.notify();
    }

    pub fn back_to_portal(&mut self, cx: &mut Context<Self>) {
        self.portal = true;
        cx.notify();
    }

    pub fn load_example(&mut self, cx: &mut Context<Self>) {
        let (a, b, opt) = match self.selected {
            "json" => (r#"{"name":"demo","tags":["gpui","w7"],"ok":true}"#, "", "2"),
            "base64" => ("Hello SuperTool W7", "", ""),
            "url" => ("https://example.test/search?q=super tool&lang=zh", "", ""),
            "hex" => ("SuperTool", "", ""),
            "html" => ("<div class=\"demo\">A & B</div>", "", ""),
            "unicode" => ("中文ABC😀", "", ""),
            "crypto" | "hmac" => ("Hello World", "secret-key", "SHA256"),
            "jwt" => ("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJkZW1vIiwicm9sZSI6InVzZXIifQ.signature", "", ""),
            "regex" => (r"\d+", "order 123 and 456", ""),
            "diff" => ("line1\nline2\nline3", "line1\nLINE2\nline4", ""),
            "variable" => ("userName", "", ""),
            "baseconv" => ("255", "", "10"),
            "color" => ("#0ea5e9", "", ""),
            "timestamp" => ("1700000000", "", ""),
            "uuid" => ("3", "", ""),
            _ => ("", "", ""),
        };
        self.set_textarea(&self.input, a, cx);
        self.set_textarea(&self.input_b, b, cx);
        self.set_input(&self.option, opt, cx);
        self.status = "已填充示例输入".into();
        cx.notify();
    }

    pub fn swap(&mut self, cx: &mut Context<Self>) {
        let out = self.output.clone();
        if !out.is_empty() && !self.output_error {
            self.set_textarea(&self.input, &out, cx);
            self.status = "已将输出交换到输入框".into();
            cx.notify();
        }
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        let a = self.text(&self.input, cx);
        let b = self.text(&self.input_b, cx);
        let opt = self.opt(cx);
        let res = match self.selected {
            "json" => json_tool(&a, opt.parse().unwrap_or(if self.flag_b { 4 } else { 2 }), self.flag_a),
            "base64" => base64_tool(&a, self.flag_a, self.flag_b),
            "url" => url_tool(&a, self.flag_a, self.flag_b),
            "hex" => hex_tool(&a, self.flag_a, self.flag_b),
            "html" => Ok(html_tool(&a, self.flag_a)),
            "unicode" => unicode_tool(&a, self.flag_a),
            "crypto" => hash_tool(&a, if opt.is_empty() { "SHA256" } else { &opt }, self.flag_b),
            "hmac" => hmac_tool(&a, &b, if opt.is_empty() { "SHA256" } else { &opt }, self.flag_b),
            "jwt" => jwt_decode(&a),
            "regex" => regex_tool(&a, &b, if self.flag_a { "i" } else { "" }, if opt.is_empty() { None } else { Some(&opt) }),
            "diff" => Ok(diff_tool(&a, &b)),
            "variable" => variable_tool(&a),
            "baseconv" => base_convert(&a, opt.parse().unwrap_or(10), if self.flag_a { 16 } else { 2 }),
            "color" => color_tool(&a),
            "timestamp" => timestamp_tool(&a, self.flag_a, self.flag_b),
            "uuid" => uuid_tool(opt.parse().unwrap_or(1), self.flag_b, self.flag_a),
            _ => Err("未知工具".into()),
        };
        match res {
            Ok(v) => { self.output = v; self.output_error = false; self.status = "执行完成".into(); }
            Err(e) => { self.output = e; self.output_error = true; self.status = "输入或参数有误".into(); }
        }
        cx.notify();
    }

    pub fn copy_output(&mut self, cx: &mut Context<Self>) {
        if self.output.is_empty() { return; }
        let text = self.output.clone();
        let _ = self.window.update(cx, |_, _, app| app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text)));
        self.status = "输出已复制到剪贴板".into();
        cx.notify();
    }
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.set_textarea(&self.input, "", cx);
        self.set_textarea(&self.input_b, "", cx);
        self.set_input(&self.option, "", cx);
        self.output.clear(); self.output_error = false;
        self.status = "已清空".into(); cx.notify();
    }
}

impl Render for DevToolsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().clone();
        let status = self.status.clone();
        let q = self.query.to_lowercase();
        let tools: Vec<(&str, &str, &str)> = TOOLS.iter().copied()
            .filter(|(id, cat, name)| (self.category == "全部" || *cat == self.category)
                && (q.is_empty() || name.to_lowercase().contains(&q) || id.contains(&q)))
            .collect();
        let cur_name = TOOLS.iter().find(|(i, _, _)| *i == self.selected).map(|(_, _, n)| *n).unwrap_or("");
        let cur_cat = TOOLS.iter().find(|(i, _, _)| *i == self.selected).map(|(_, c, _)| *c).unwrap_or("");
        let flag_a_label = match self.selected {
            "json" => "压缩(minify)", "base64" | "url" | "hex" | "html" | "unicode" => "解码",
            "timestamp" => "毫秒", "uuid" => "去横线", "regex" => "忽略大小写(i)", "baseconv" => "目标16进制",
            _ => "选项A",
        };
        let flag_b_label = match self.selected {
            "json" => "4空格缩进", "base64" => "URL-safe", "url" => "component编码",
            "hex" | "crypto" | "hmac" => "大写HEX", "timestamp" => "转日期", "uuid" => "大写", _ => "选项B",
        };
        let opt_label = match self.selected {
            "json" => "缩进空格(2/4)", "crypto" | "hmac" => "算法(MD5/SHA1/SHA256/SHA512)",
            "regex" => "替换文本(可选)", "baseconv" => "源进制(2/8/10/16)", "uuid" => "数量(1~100)",
            "timestamp" => "（无需填写）", _ => "参数（可选）",
        };
        let show_b = matches!(self.selected, "hmac" | "diff" | "regex");
        let show_opt = !matches!(self.selected, "html" | "unicode" | "color" | "variable" | "jwt");

        let mut cats: Vec<(&str, Vec<(&str, &str, &str)>)> = Vec::new();
        for c in CATEGORIES {
            let list: Vec<(&str, &str, &str)> = tools.iter().copied().filter(|(_, cat, _)| *cat == c).collect();
            if !list.is_empty() { cats.push((c, list)); }
        }
        let portal = v_flex().id("devtools-portal").flex_1().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "devtools-portal-header",
                "开发", "devtools-portal-eyebrow",
                "开发工具", "devtools-portal-title",
                &format!("{} 个离线纯 Rust 工具 · 其余由原版承接", TOOLS.len()), "devtools-portal-subtitle",
                Some(super::icons::tabler_icon("tool", 18.)),
                Some(
                    h_flex().items_center()
                        .child(Input::new(&self.query_input).w(px(360.)))
                        .into_any_element(),
                ),
            ))
            .children(cats.into_iter().enumerate().map(|(ci, (cat, list))| {
                // 5 列大图标卡片，按分类分区
                let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
                let mut chunk = Vec::new();
                for (id, _, name) in list {
                    chunk.push((id, name));
                    if chunk.len() == 5 {
                        let mut row = h_flex().gap_2();
                        for (tid, tname) in chunk.drain(..) {
                            let h = this.clone();
                            row = row.child(
                                v_flex().w(px(180.)).h(px(96.)).gap_2().p_3().rounded(px(8.))
                                    .border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                                    .hover(|s| s.border_color(super::ui_style::color(0x5fc8f5)))
                                    .child(super::icons::tabler_icon("tool", 20.))
                                    .child(Label::new(tname).text_sm().text_color(super::ui_style::text_c()))
                                    .child(Label::new("离线纯 Rust").text_xs().text_color(super::ui_style::muted_c()))
                                    .id(ElementId::Name(format!("dt-portal-{}-{}", ci, tid).into()))
                                    .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| v.select_tool(tid, cx)); }),
                            );
                        }
                        rows.push(row.into_any_element());
                    }
                }
                if !chunk.is_empty() {
                    let mut row = h_flex().gap_2();
                    for (tid, tname) in chunk {
                        let h = this.clone();
                        row = row.child(
                            v_flex().w(px(180.)).h(px(96.)).gap_2().p_3().rounded(px(8.))
                                .border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                                .hover(|s| s.border_color(super::ui_style::color(0x5fc8f5)))
                                .child(super::icons::tabler_icon("tool", 20.))
                                .child(Label::new(tname).text_sm().text_color(super::ui_style::text_c()))
                                .child(Label::new("离线纯 Rust").text_xs().text_color(super::ui_style::muted_c()))
                                .id(ElementId::Name(format!("dt-portal-tail-{}", tid).into()))
                                .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| v.select_tool(tid, cx)); }),
                        );
                    }
                    rows.push(row.into_any_element());
                }
                v_flex().gap_2().id(ElementId::Name(format!("dt-portal-cat-{}", ci).into()))
                    .child(Label::new(cat).text_sm().text_color(super::ui_style::text_c()))
                    .children(rows)
            }));
        let this = cx.entity().clone();
        if self.portal {
            v_flex().size_full().bg(super::ui_style::page_bg()).p_4().overflow_y_scrollbar()
                .child(portal)
                .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
                .into_any_element()
        } else {
        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "devtools-header",
                "开发", "devtools-eyebrow",
                "开发工具", "devtools-title",
                "16 个离线纯 Rust 高频工具，输入/选项/输出完整", "devtools-subtitle",
                Some(super::icons::tabler_icon("tool", 18.)),
                Some(
                    h_flex().items_center()
                        .child(Input::new(&self.query_input).w(px(220.)))
                        .into_any_element(),
                ),
            ))
            .child(
                h_flex().id("devtools-main").gap_3().items_start()
                    // 左：分类 + 工具列表
                    .child(
                        v_flex().id("devtools-left").w(px(250.)).gap_2()
                            .child(card("devtools-cats").flex().flex_col().gap_1()
                                .child(Label::new("工具分类").text_sm().text_color(super::ui_style::text_c()))
                                .child(chip_btn("dt-cat-all", "全部 (16)", self.category == "全部")
                                    .on_click(cx.listener(|v, _, _, cx| { v.category = "全部".into(); cx.notify(); })))
                                .children(CATEGORIES.iter().enumerate().map(|(i, c)| {
                                    let cat = c.to_string();
                                    chip_btn(ElementId::Name(format!("dt-cat-{}", i).into()), *c, self.category == *c)
                                        .on_click(cx.listener(move |v, _, _, cx| { v.category = cat.clone(); cx.notify(); }))
                                })))
                            .child(card("devtools-list").flex().flex_col().gap_1().max_h(px(520.)).overflow_y_scrollbar()
                                .when(tools.is_empty(), |p| p.child(Label::new("无匹配工具").text_xs().text_color(super::ui_style::muted_c()).id("dt-no-tools")))
                                .children(tools.iter().enumerate().map(|(i, (id, cat, name))| {
                                    let tid = *id;
                                    let sel = self.selected == *id;
                                    let bg = if sel { super::ui_style::tinted(0x5fc8f5, 0.18) } else { super::ui_style::card_bg() };
                                    v_flex().id(ElementId::Name(format!("dt-tool-{}", i).into())).gap_0().p_2().rounded(px(4.)).bg(bg)
                                        .child(Label::new(*name).text_xs().text_color(super::ui_style::text_c()))
                                        .child(Label::new(*cat).text_xs().text_color(super::ui_style::muted_c()))
                                        .on_click(cx.listener(move |v, _, _, cx| v.select_tool(tid, cx)))
                                }))),
                    )
                    // 右：工作区
                    .child(
                        v_flex().id("devtools-right").flex_1().min_w(px(400.)).gap_2()
                            .child(card("devtools-work-head").flex().flex_col().gap_1()
                                .child(Label::new(format!("{} · {}", cur_cat, cur_name)).text_lg().text_color(super::ui_style::text_c()))
                                .child(h_flex().gap_2()
                                    .child(secondary_btn("dt-back-portal").label("← 返回宫格")
                                        .on_click(cx.listener(|v, _, _, cx| v.back_to_portal(cx))))
                                    .child(primary_btn("dt-run").label("执行").on_click(cx.listener(|v, _, _, cx| v.run(cx))))
                                    .child(secondary_btn("dt-example").label("填充示例").on_click(cx.listener(|v, _, _, cx| v.load_example(cx))))
                                    .child(secondary_btn("dt-copy").label("复制输出").on_click(cx.listener(|v, _, _, cx| v.copy_output(cx))))
                                    .child(secondary_btn("dt-swap").label("输入↔输出交换").on_click(cx.listener(|v, _, _, cx| v.swap(cx))))
                                    .child(secondary_btn("dt-clear").label("清空").on_click(cx.listener(|v, _, _, cx| v.clear_all(cx))))),
                            )
                            .child(card("devtools-input").flex().flex_col().gap_2()
                                .child(Label::new("输入区").text_sm().text_color(super::ui_style::text_c()))
                                .child(div().w_full().h(px(110.)).overflow_y_scrollbar()
                                    .child(Textarea::new(&self.input).h(px(110.)).w_full()))
                                .when(show_b, |p| p.child(
                                    div().w_full().h(px(60.)).overflow_y_scrollbar()
                                        .child(Textarea::new(&self.input_b).h(px(60.)).w_full()),
                                ))
                                .child(h_flex().gap_2().items_center().flex_wrap()
                                    .child(chip_btn("dt-flag-a", flag_a_label, self.flag_a)
                                        .on_click(cx.listener(|v, _, _, cx| { v.flag_a = !v.flag_a; cx.notify(); })))
                                    .child(chip_btn("dt-flag-b", flag_b_label, self.flag_b)
                                        .on_click(cx.listener(|v, _, _, cx| { v.flag_b = !v.flag_b; cx.notify(); })))
                                    .when(show_opt, |p| p.child(Label::new(opt_label).text_xs().text_color(super::ui_style::muted_c()))
                                        .child(Input::new(&self.option).w(px(240.))))),
                            )
                            .child(card("devtools-output").flex().flex_col().gap_2()
                                .child(Label::new(if self.output_error { "输出（错误）" } else { "输出区" })
                                    .text_sm().text_color(color(if self.output_error { 0xf87171 } else { 0x5fc8f5 })))
                                .child(div().w_full().min_h(px(120.)).max_h(px(320.)).overflow_y_scrollbar().p_2()
                                    .rounded(px(4.)).bg(super::ui_style::surface_alt_c())
                                    .child(Label::new(if self.output.is_empty() { "（点击「执行」查看结果）".to_string() } else { self.output.clone() })
                                        .text_xs().text_color(if self.output_error { color(0xf87171) } else { super::ui_style::code_fg_c() }))),
                            )
                            .child(Label::new("其余工具（RSA/国密/AES/二维码/条码/农历/IP 查询/房贷计算等）由原版「开发工具」承接，不放未实现占位。")
                                .text_xs().text_color(super::ui_style::muted_c())),
                    ),
            )
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
            .into_any_element()
        }
    }
}
