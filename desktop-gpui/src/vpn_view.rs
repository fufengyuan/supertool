//! W7 VPN 管理：对齐 VPNManager.vue（WireGuard 隧道/Peer 列表、脱敏配置只读、启停确认与 mock 状态）。
//! 安全：绝不执行 wg-quick / ip link / 修改 /etc/wireguard；所有数据为隔离/mock。

use super::bridge::CoreBridge;
use super::ui_style::{card, color, danger_btn, primary_btn, secondary_btn};
use super::w7_state::{VpnPeerRow, redact_vpn_config};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

pub struct VpnView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    peers: Vec<VpnPeerRow>,
    configs: Vec<(String, String, String)>, // (id, name, redacted_conf)
    selected: Option<String>,
    query: String,
    status: String,
    confirm_action: Option<(String, String)>,
}

impl VpnView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        Self {
            bridge, window: window.window_handle(), peers: Vec::new(), configs: Vec::new(),
            selected: None, query: String::new(),
            status: "隔离/mock 状态：绝不操作真实 WireGuard 接口".into(), confirm_action: None,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            core.db_read(|conn| {
                let mut s = conn.prepare("SELECT id, name, configContent FROM lite_vpn_configs ORDER BY name").ok();
                let (peers, configs) = if let Some(ref mut stmt) = s {
                    let configs: Vec<(String, String, String)> = stmt.query_map([], |r| Ok((
                        r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ))).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
                    let peers = configs.iter().map(|(id, name, conf)| {
                        let endpoint = conf.lines().find_map(|l| l.strip_prefix("Endpoint = ")).unwrap_or("").to_string();
                        let iface = conf.lines().find_map(|l| l.strip_prefix("Address = ")).unwrap_or("-").to_string();
                        json!({"id": id, "name": name, "interface": iface, "endpoint": endpoint, "status": "disconnected"})
                    }).collect::<Vec<Value>>();
                    (peers, configs)
                } else { (Vec::new(), Vec::new()) };
                Ok((peers, configs))
            })?
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((peers, configs)) => {
                        this.peers = peers.iter().map(VpnPeerRow::from_value).collect();
                        this.configs = configs.into_iter().map(|(id, name, conf)| (id, name, redact_vpn_config(&conf))).collect();
                        if this.selected.is_none() { this.selected = this.peers.first().map(|p| p.id.clone()); }
                        this.status = format!("隔离/mock 隧道 {} 个（配置 PrivateKey 已脱敏）", this.peers.len());
                    }
                    Err(e) => this.status = format!("读取 mock VPN 状态失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn toggle_connection(&mut self, id: String, connect: bool, cx: &mut Context<Self>) {
        self.confirm_action = None;
        for p in &mut self.peers {
            if p.id == id { p.status = if connect { "connected" } else { "disconnected" }.into(); }
        }
        self.status = if connect {
            "模拟连接已记录（Lite 绝不执行 wg-quick up / ip link 或修改 /etc/wireguard）".into()
        } else {
            "模拟断开已记录（未触碰系统网络接口）".into()
        };
        cx.notify();
    }
}

impl Render for VpnView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let q = self.query.to_lowercase();
        let visible: Vec<VpnPeerRow> = self.peers.iter().filter(|p| q.is_empty()
            || p.name.to_lowercase().contains(&q) || p.endpoint.to_lowercase().contains(&q)).cloned().collect();
        let selected_conf = self.configs.iter().find(|(id, _, _)| Some(id) == self.selected.as_ref()).map(|(_, _, c)| c.clone()).unwrap_or_default();

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "vpn-header",
                "网络", "vpn-eyebrow",
                "VPN 管理", "vpn-title",
                "WireGuard 隧道连接与状态（隔离/mock，绝不操作真实网络接口）", "vpn-subtitle",
                None,
                Some(
                    h_flex().items_center()
                        .child(secondary_btn("vpn-refresh").label("刷新 mock 状态")
                            .on_click(cx.listener(|v, _, _, cx| v.reload(cx))))
                        .into_any_element(),
                ),
            ))
            .child(card("vpn-mock-notice").p_2().flex().items_center().gap_2()
                .child(Label::new("● 安全模式").text_xs().text_color(color(0xf59e0b)))
                .child(Label::new("本页仅读取 Lite 隔离库 mock 配置；流量统计无真实来源时显示「-」，不编造数字；PrivateKey / PresharedKey 一律显示为 ***。")
                    .text_xs().text_color(super::ui_style::muted_c())))
            .child(
                h_flex().id("vpn-main").gap_3().items_start()
                    .child(
                        v_flex().id("vpn-list").w(px(480.)).gap_2()
                            .child(card("vpn-list-head").flex().flex_col().gap_2()
                                .child(Label::new(format!("隧道 / Peer ({})", visible.len())).text_sm().text_color(super::ui_style::text_c()))
                                .when(visible.is_empty(), |p| p.child(Label::new("暂无 mock 隧道").text_xs().text_color(super::ui_style::muted_c()).id("vpn-empty")))
                                .children(visible.iter().enumerate().map(|(i, p)| {
                                    let pid = p.id.clone();
                                    let pid_d = pid.clone();
                                    let pid_c = pid.clone();
                                    let pid_s = pid.clone();
                                    let is_conn = p.status == "connected";
                                    let sel = self.selected.as_deref() == Some(p.id.as_str());
                                    let bg = if sel { super::ui_style::tinted(0x5fc8f5, 0.16) } else { super::ui_style::card_bg() };
                                    v_flex().id(ElementId::Name(format!("vpn-peer-{}", i).into())).gap_1().p_3().rounded(px(6.)).bg(bg)
                                        .border_l_4().border_color(color(p.status_color()))
                                        .child(h_flex().gap_2().items_center()
                                            .child(Label::new(p.name.clone()).text_sm().text_color(super::ui_style::text_c()).flex_1())
                                            .child(Label::new(if is_conn { "● 已连接" } else { "○ 未连接" }).text_xs().text_color(color(p.status_color()))))
                                        .child(Label::new(format!("接口: {} · 端点: {}", p.interface, if p.endpoint.is_empty() { "-" } else { &p.endpoint }))
                                            .text_xs().text_color(super::ui_style::muted_c()))
                                        .child(Label::new(format!("收发: {} · 最近握手: {}", p.traffic_text(),
                                            if p.latest_handshake.is_empty() { "-" } else { &p.latest_handshake }))
                                            .text_xs().text_color(super::ui_style::muted_c()))
                                        .child(h_flex().gap_2().mt_1()
                                            .when(is_conn, |q| q.child(danger_btn(ElementId::Name(format!("vpn-disconnect-{}", i).into())).xsmall().label("断开（确认）")
                                                .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("disconnect".into(), pid_d.clone()))))))
                                            .when(!is_conn, |q| q.child(primary_btn(ElementId::Name(format!("vpn-connect-{}", i).into())).xsmall().label("连接（确认）")
                                                .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("connect".into(), pid_c.clone()))))))
                                            .child(secondary_btn(ElementId::Name(format!("vpn-detail-{}", i).into())).xsmall().label("配置详情")
                                                .on_click(cx.listener(move |v, _, _, cx| { v.selected = Some(pid_s.clone()); cx.notify(); }))))
                                })),
                            )
                    )
                    .child(
                        v_flex().id("vpn-detail").flex_1().gap_2()
                            .child(card("vpn-config-detail").flex().flex_col().gap_2()
                                .child(Label::new("隧道配置只读详情（私钥已脱敏）").text_sm().text_color(super::ui_style::text_c()))
                                .when(selected_conf.is_empty(), |p| p.child(
                                    Label::new("请选择左侧隧道查看配置").text_xs().text_color(super::ui_style::muted_c()).id("vpn-no-conf"),
                                ))
                                .when(!selected_conf.is_empty(), |p| p.child(
                                    div().id("vpn-conf-text").max_h(px(420.)).overflow_y_scrollbar().p_2().rounded(px(4.)).bg(super::ui_style::surface_alt_c())
                                        .child(Label::new(selected_conf).text_xs().text_color(super::ui_style::code_fg_c())),
                                ))),
                    ),
            )
            .when_some(self.confirm_action.clone(), |p, (act, id)| p.child(
                super::ui_style::modal_overlay(
                    "vpn-confirm-overlay",
                    super::ui_style::modal_card("vpn-confirm").w(px(480.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("确认操作").id("vpn-confirm-title"),
                            super::ui_style::modal_close_btn("vpn-confirm-close")
                                .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new(format!("确认{}隧道「{}」？自动化仅在 mock 状态记录，绝不操作真实系统网络接口。", if act == "connect" { "连接" } else { "断开" }, id))
                                .text_sm().text_color(color(0xf59e0b)).id("vpn-confirm-msg")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).items_center()
                                .child(secondary_btn("vpn-confirm-no").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })))
                                .child(danger_btn("vpn-confirm-yes").label("确认（仅 mock）")
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        let (a, i) = (act.clone(), id.clone());
                                        v.toggle_connection(i, a == "connect", cx);
                                    }))),
                        )),
                ),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
