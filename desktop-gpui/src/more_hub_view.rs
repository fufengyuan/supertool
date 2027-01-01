//! W6 原生「更多功能」入口网格：对齐 MoreToolsHub.vue 分组风格，已转原生点击进入具名 Tab，未转明确承接说明。

use super::ui_style::{card, color, primary_btn};
use super::w6_state::{HubTarget, filter_hub_entries};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, IntoElement, Render, Window, div, px};

pub struct MoreHubView {
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    shell: gpui_kit::Entity<super::shell::LiteShell>,
    status: String,
}

impl MoreHubView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, shell: gpui_kit::Entity<super::shell::LiteShell>) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索功能入口…"));
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        Self { query: String::new(), query_input, shell, status: "原生已实现模块可直接进入；未转模块显示承接说明".into() }
    }
}

impl Render for MoreHubView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = filter_hub_entries(&self.query);
        let groups: Vec<&str> = ["财务", "系统", "业务", "运维", "数据", "开发", "安全"]
            .into_iter().filter(|g| entries.iter().any(|e| e.group == *g)).collect();

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "hub-header",
                "工具箱", "hub-eyebrow",
                "更多功能", "hub-title",
                "低频使用的工具与开关，从菜单收进来集中跳转", "hub-subtitle",
                None,
                Some(
                    h_flex().items_center().gap_2()
                        .child(primary_btn("hub-back-home").xsmall().label("← 返回综合看板")
                            .on_click({
                                let h = self.shell.clone();
                                move |_, _, app| {
                                    let _ = h.update(app, |shell, cx| shell.open_nav(super::shell::NavId::Overview, cx));
                                }
                            }))
                        .child(Input::new(&self.query_input).w(px(260.)))
                        .into_any_element(),
                ),
            ))
            .children(groups.iter().enumerate().map(|(gi, group)| {
                let items: Vec<_> = entries.iter().filter(|e| e.group == *group).copied().collect();
                v_flex().id(ElementId::Name(format!("hub-group-{}", gi).into())).gap_2()
                    .child(Label::new(*group).text_sm().text_color(color(0x5fc8f5)))
                    .child(
                        h_flex().gap_3().flex_wrap()
                            .children(items.iter().enumerate().map(|(i, e)| {
                                let native = matches!(e.target, HubTarget::Native(_));
                                let mut c = card(ElementId::Name(format!("hub-card-{}-{}", gi, i).into()))
                                    .w(px(280.)).flex().flex_col().gap_2()
                                    .child(Label::new(e.label).text_base().text_color(super::ui_style::text_c()))
                                    .child(Label::new(e.desc).text_xs().text_color(super::ui_style::muted_c()));
                                if let HubTarget::Native(nav) = e.target {
                                    let shell_handle = self.shell.clone();
                                    c = c.child(primary_btn(ElementId::Name(format!("hub-open-{}-{}", gi, i).into())).xsmall().label("进入原生页面 →")
                                        .on_click(move |_, _, app| {
                                            if let Some(nav_id) = super::shell::NavId::from_u8(nav) {
                                                let _ = shell_handle.update(app, |shell, cx| shell.open_nav_from_hub(nav_id, cx));
                                            }
                                        }));
                                } else {
                                    c = c.child(Label::new("由原版 SuperTool / Web 承接").text_xs().text_color(color(0xf59e0b)));
                                }
                                c
                            })),
                    )
            }))
            .child(Label::new(self.status.clone()).text_xs().text_color(super::ui_style::muted_c()))
    }
}
