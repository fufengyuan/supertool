//! 消息模块：局域网聊天（lanchat 协议）+ LocalSend 协议文件互传 + RustDesk 远程协助。
//!
//! 对齐原版 `src/lanchat/LanChatApp.vue` 的核心骨架，剔除游戏/模型/桌宠等附属功能：
//! - 局域网聊天：UDP 广播发现 + TCP 直连握手、局域网频道与设备单聊、历史记录、未读；
//! - LocalSend：UDP 组播发现 + HTTP 服务、发送/接收/设置三段、文件/文件夹/文本/剪贴板；
//! - RustDesk：复用 `librustdesk::tauri_embed`（与主工程同一引擎），被控端状态/临时密码/入站确认，
//!   发起远控后渲染真实远端画面并转发键鼠。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::Icon;
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AppContext, Bounds, ClipboardItem, Context, ElementId, Entity, FocusHandle,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Pixels, Point, Render, RenderImage, ScrollDelta, Window, canvas, div, img, px,
    relative,
};
use librustdesk::tauri_embed::{FrameBuffer, IncomingRequest, MouseButton as RdMouseButton, ServerInfo as RdServerInfo};

use super::bridge::resolve_lite_data_dir;
use super::file_picker::{FilePickerHost, FilePickerState, render_file_picker};
use super::messages_common::{MsgSignal, SignalTx};
use super::messages_lan::{
    Conversation, ConversationKind, DEFAULT_GROUP_ID, DEFAULT_LISTEN_PORT, GROUP_TITLE, LanService,
    Message, Peer, Profile, conversation_title, format_message_time,
};
use super::messages_localsend::{
    ClipboardContent, LocalSendRuntime, LocalSendStatus, LsSendKind, SendControl, TextMessage,
    is_text_message, read_clipboard, send_files_with_control, send_folder_with_control,
    send_text_message_with_control,
};
use supertool_core::logic::localsend::{KnownPeer, ReceivedFile};
use super::messages_remote::{
    self, HostPolicy, KeyAction, RdShared,
};
use super::ui_style::{
    border_c, card_bg, chip_btn, color, danger_btn, error_c, modal_card, modal_close_btn,
    modal_footer, modal_header, modal_overlay, modal_title, muted_c, page_bg, primary_btn,
    primary_c, primary_hex, secondary_btn, surface_alt_c, text_c, tinted,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgMainTab {
    Chat,
    Share,
    Devices,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LsPage {
    Send,
    Receive,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerPurpose {
    SendFile,
    SendFolder,
}

struct RemoteUi {
    peer_name: String,
    peer_address: String,
    shared: Option<Arc<RdShared>>,
    frame_seq: u64,
    frame: Option<Arc<RenderImage>>,
    frame_w: u32,
    frame_h: u32,
    displays: Vec<(i32, i32, i32, i32, i32)>,
    active_display: i32,
    connected: bool,
    closed: bool,
    last_message: String,
    start_error: String,
    show_password: bool,
    /// 用户点了密码弹窗「取消」：本次会话不再自动弹回密码框（引擎可能重复发 Password Required / 保留错误消息）。
    password_prompt_dismissed: bool,
    show_2fa: bool,
    password_input: Entity<InputState>,
    twofa_input: Entity<InputState>,
    quality: String,
    stage_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
}

pub struct MessagesView {
    bridge: super::bridge::CoreBridge,
    tx: SignalTx,
    lan: Arc<LanService>,
    localsend: Arc<LocalSendRuntime>,
    main_tab: MsgMainTab,
    // ---- 局域网聊天 ----
    profile: Profile,
    conversations: Vec<Conversation>,
    peers: Vec<Peer>,
    active_conversation: Option<String>,
    messages: Vec<Message>,
    unread: HashMap<String, u32>,
    chat_search: String,
    chat_search_input: Entity<InputState>,
    composer: Entity<InputState>,
    lan_status: String,
    device_search: String,
    device_search_input: Entity<InputState>,
    selected_device_id: Option<String>,
    manual_addr_input: Entity<InputState>,
    nickname_input: Entity<InputState>,
    profile_modal_open: bool,
    delete_conv_confirm: Option<String>,
    // ---- LocalSend ----
    ls_page: LsPage,
    ls_status: Option<LocalSendStatus>,
    ls_received: Vec<ReceivedFile>,
    ls_peers: Vec<KnownPeer>,
    ls_selected_fp: Option<String>,
    ls_alias_input: Entity<InputState>,
    ls_pin_input: Entity<InputState>,
    ls_text_input: Entity<InputState>,
    ls_text_modal_open: bool,
    ls_clip_pending: Option<ClipboardContent>,
    ls_clip_busy: bool,
    ls_view_text: Option<TextMessage>,
    ls_control: Option<Arc<SendControl>>,
    ls_sending_kind: Option<LsSendKind>,
    ls_result: String,
    ls_error: String,
    ls_alias_status: String,
    ls_pin_status: String,
    ls_starting: bool,
    picker: FilePickerState,
    picker_purpose: PickerPurpose,
    // ---- RustDesk ----
    rd_engine_err: String,
    rd_info: Option<RdServerInfo>,
    rd_policy: HostPolicy,
    rd_pending: Vec<IncomingRequest>,
    rd_perm_input: Entity<InputState>,
    rd_perm_status: String,
    rd_approve_status: String,
    remote_manual_addr: Entity<InputState>,
    remote_manual_password: Entity<InputState>,
    remote_focus: FocusHandle,
    remote_overlay: Option<RemoteUi>,
}


impl MessagesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: super::bridge::CoreBridge) -> Self {
        let data_dir = resolve_lite_data_dir().unwrap_or_else(|_| {
            std::env::temp_dir().join("supertool-lite-messages-fallback")
        });
        let _ = std::fs::create_dir_all(&data_dir);

        let (tx, rx): (SignalTx, tokio::sync::mpsc::UnboundedReceiver<MsgSignal>) =
            tokio::sync::mpsc::unbounded_channel();
        let rt = bridge.tokio_handle();

        // 局域网聊天：直接启动发现/监听（与主工程 lanchat 协议一致，数据落 lanchat.sqlite3）
        let lan = LanService::new(&data_dir, tx.clone(), rt.clone());
        let lan_start_err = lan.start().err().unwrap_or_default();
        let profile = lan.profile();
        let conversations = lan.conversations();
        let peers = lan.peers();
        let active_conversation = Some(DEFAULT_GROUP_ID.to_string());
        let messages = lan.messages(DEFAULT_GROUP_ID, None);

        // LocalSend：与主工程一致由页面挂载时启动（服务内部幂等）
        let localsend = LocalSendRuntime::new(&data_dir, tx.clone(), rt.clone());
        let ls_status = Some(localsend.status());
        let ls_received = localsend.received();
        let ls_peers = localsend.peers();
        let alias_initial = ls_status.as_ref().map(|s| s.alias.clone()).unwrap_or_default();

        // RustDesk：初始化引擎（仅一次，默认启动被控端；同机互测可用 env 覆盖端口/关闭自动启动）
        let rd_init = messages_remote::ensure_engine(tx.clone());
        let (rd_engine_err, rd_info, rd_policy) = match rd_init {
            Ok(()) => ("".to_string(), Some(messages_remote::server_info()), messages_remote::host_policy()),
            Err(e) => (e, None, HostPolicy {
                permanent_password_set: false,
                verification_method: String::new(),
                approve_mode: String::new(),
                temporary_enabled: false,
                click_accept_ready: false,
                pending_incoming: Vec::new(),
            }),
        };
        let rd_pending = messages_remote::pending_incoming_requests();

        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let chat_search_input = mk(window, cx, "搜索会话…");
        let composer = mk(window, cx, "输入消息，Enter 发送…");
        let device_search_input = mk(window, cx, "搜索设备昵称 / ID…");
        let manual_addr_input = mk(window, cx, "对端 IP（可带 :端口，默认 18145）");
        let nickname_input = mk(window, cx, "本机昵称");
        let ls_alias_input = mk(window, cx, "其他设备看到的名字");
        let ls_pin_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("访问 PIN（留空 = 不校验）"));
        let ls_text_input = mk(window, cx, "输入要发送的文本（包成 message.txt 与手机端一致）");
        let rd_perm_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("设置永久密码（保存后 .supertool-rd 配置生效）"));
        let remote_manual_addr = mk(window, cx, "对端地址（如 192.168.1.20 或 IP:29116）");
        let remote_manual_password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("远程密码（对方允许点击确认时可留空）"));
        ls_alias_input.update(cx, |s, cx| s.set_value(alias_initial.clone(), window, cx));
        nickname_input.update(cx, |s, cx| s.set_value(profile.nickname.clone(), window, cx));
        chat_search_input.update(cx, |s, cx| s.set_value("", window, cx));

        cx.subscribe_in(&composer, window, |this, _i, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.on_input_enter(window, cx);
            }
        }).detach();
        cx.subscribe_in(&manual_addr_input, window, |this, _i, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.on_input_enter(window, cx);
            }
        }).detach();
        cx.subscribe_in(&ls_text_input, window, |this, _i, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.confirm_ls_text(window, cx);
            }
        }).detach();

        cx.subscribe(&chat_search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.chat_search = this.chat_search_input.read(cx).value().to_string();
                cx.notify();
            }
        }).detach();
        cx.subscribe(&device_search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.device_search = this.device_search_input.read(cx).value().to_string();
                cx.notify();
            }
        }).detach();

        let mut view = Self {
            bridge,
            tx,
            lan,
            localsend,
            main_tab: MsgMainTab::Chat,
            profile,
            conversations,
            peers,
            active_conversation,
            messages,
            unread: HashMap::new(),
            chat_search: String::new(),
            chat_search_input,
            composer,
            lan_status: lan_start_err,
            device_search: String::new(),
            device_search_input,
            selected_device_id: None,
            manual_addr_input,
            nickname_input,
            profile_modal_open: false,
            delete_conv_confirm: None,
            ls_page: LsPage::Send,
            ls_status,
            ls_received,
            ls_peers,
            ls_selected_fp: None,
            ls_alias_input,
            ls_pin_input,
            ls_text_input,
            ls_text_modal_open: false,
            ls_clip_pending: None,
            ls_clip_busy: false,
            ls_view_text: None,
            ls_control: None,
            ls_sending_kind: None,
            ls_result: String::new(),
            ls_error: String::new(),
            ls_alias_status: String::new(),
            ls_pin_status: String::new(),
            ls_starting: false,
            picker: FilePickerState::new("msg-ls-picker"),
            picker_purpose: PickerPurpose::SendFile,
            rd_engine_err,
            rd_info,
            rd_policy,
            rd_pending,
            rd_perm_input,
            rd_perm_status: String::new(),
            rd_approve_status: String::new(),
            remote_manual_addr,
            remote_manual_password,
            remote_focus: cx.focus_handle(),
            remote_overlay: None,
        };
        view.begin_start_localsend(cx);
        view.start_signal_loop(rx, cx);
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.refresh_lan(cx);
        self.refresh_localsend(cx);
        self.refresh_rd_host(cx);
        cx.notify();
    }

    fn switch_main_tab(&mut self, tab: MsgMainTab, cx: &mut Context<Self>) {
        self.main_tab = tab;
        match tab {
            MsgMainTab::Chat => self.refresh_lan(cx),
            MsgMainTab::Share => self.refresh_localsend(cx),
            MsgMainTab::Devices => {
                self.refresh_lan(cx);
                if self.selected_device_id.is_none() {
                    self.selected_device_id = self.peers.first().map(|p| p.device_id.clone());
                }
            }
            MsgMainTab::Settings => {
                self.refresh_lan(cx);
                self.refresh_rd_host(cx);
            }
        }
        cx.notify();
    }

    fn select_device(&mut self, device_id: String, cx: &mut Context<Self>) {
        self.selected_device_id = Some(device_id);
        cx.notify();
    }

    fn open_chat_for_peer(&mut self, device_id: String, cx: &mut Context<Self>) {
        self.active_conversation = Some(device_id.clone());
        self.unread.remove(&device_id);
        self.main_tab = MsgMainTab::Chat;
        self.lan_status.clear();
        self.refresh_lan(cx);
        cx.notify();
    }

    fn open_group_chat(&mut self, cx: &mut Context<Self>) {
        self.active_conversation = Some(DEFAULT_GROUP_ID.to_string());
        self.unread.remove(DEFAULT_GROUP_ID);
        self.main_tab = MsgMainTab::Chat;
        self.lan_status.clear();
        self.refresh_lan(cx);
        cx.notify();
    }

    fn main_tab_item(
        &self,
        cx: &mut Context<Self>,
        tab: MsgMainTab,
        icon: IconName,
        label: &'static str,
        badge: u32,
        active: bool,
    ) -> AnyElement {
        let handle = cx.entity().clone();
        let badge_text = if badge > 99 { "99+".to_string() } else { badge.to_string() };
        h_flex()
            .id(ElementId::Name(format!("msg-nav-tab-{:?}", tab).into()))
            .h(px(34.))
            .px(px(12.))
            .gap(px(6.))
            .items_center()
            .cursor_pointer()
            .rounded(px(6.))
            .border_b_2()
            .border_color(if active { primary_c() } else { tinted(0x000000, 0.0) })
            .when(active, |s| s.bg(tinted(primary_hex(), 0.12)))
            .child(
                Icon::new(icon)
                    .size(px(16.))
                    .text_color(if active { primary_c() } else { muted_c() }),
            )
            .child(
                Label::new(label)
                    .text_sm()
                    .font_weight(if active { gpui_kit::FontWeight::SEMIBOLD } else { gpui_kit::FontWeight::NORMAL })
                    .text_color(if active { text_c() } else { muted_c() }),
            )
            .when(badge > 0, |s| {
                s.child(
                    div()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(4.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(error_c())
                        .child(Label::new(badge_text).text_xs().text_color(color(0xffffff))),
                )
            })
            .on_click(move |_, _, app| {
                let _ = handle.update(app, |this, cx| this.switch_main_tab(tab, cx));
            })
            .into_any_element()
    }

    fn on_input_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ls_text_modal_open {
            self.confirm_ls_text(window, cx);
            return;
        }
        // 手动连接输入框有内容时优先走连接（地址输入在「设备」页）
        let manual = self.manual_addr_input.read(cx).value().trim().to_string();
        if self.main_tab == MsgMainTab::Devices && !manual.is_empty() {
            self.connect_manual(window, cx);
            return;
        }
        self.send_message(window, cx);
    }

    fn start_signal_loop(
        &mut self,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<MsgSignal>,
        cx: &mut Context<Self>,
    ) {
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            while let Some(sig) = rx.recv().await {
                app.update(|cx| {
                    handle.update(cx, |this, cx| {
                        match sig {
                            MsgSignal::Incoming(conv) => {
                                let viewing = this.main_tab == MsgMainTab::Chat
                                    && this.active_conversation.as_deref() == Some(conv.as_str());
                                if !viewing {
                                    *this.unread.entry(conv).or_insert(0) += 1;
                                }
                                this.refresh_lan(cx);
                            }
                            MsgSignal::Changed => this.refresh_lan(cx),
                            MsgSignal::LocalSend => this.refresh_localsend(cx),
                            MsgSignal::RdIncoming => {
                                this.refresh_rd_host(cx);
                                this.pump_remote(cx);
                            }
                            MsgSignal::RdState => this.pump_remote(cx),
                            MsgSignal::RdFrame => this.pump_remote(cx),
                        }
                        cx.notify();
                    });
                });
            }
        }).detach();
    }

    fn run_async<T, Fut>(
        &self,
        cx: &mut Context<Self>,
        fut: Fut,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) where
        T: Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.bridge.tokio_handle().spawn(async move {
            let _ = tx.send(fut.await);
        });
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            let Ok(value) = rx.await else { return; };
            app.update(|cx| {
                handle.update(cx, |this, cx| {
                    done(this, value, cx);
                    cx.notify();
                });
            });
        }).detach();
    }

    /* ───────────────────────── LAN 数据/操作 ───────────────────────── */

    fn refresh_lan(&mut self, cx: &mut Context<Self>) {
        self.profile = self.lan.profile();
        self.conversations = self.lan.conversations();
        self.peers = self.lan.peers();
        let active = self.active_conversation.clone().unwrap_or_else(|| DEFAULT_GROUP_ID.to_string());
        if active != DEFAULT_GROUP_ID && !self.peers.iter().any(|p| p.device_id == active) {
            // 允许历史单聊保留；没有会话且没有该设备时回退到局域网频道
            if !self.conversations.iter().any(|c| c.id == active) {
                self.active_conversation = Some(DEFAULT_GROUP_ID.to_string());
            }
        }
        let active = self.active_conversation.clone().unwrap_or_else(|| DEFAULT_GROUP_ID.to_string());
        self.messages = self.lan.messages(&active, None);
        if self.main_tab == MsgMainTab::Chat {
            self.unread.remove(&active);
        }
        cx.notify();
    }

    fn select_conversation(&mut self, id: String, cx: &mut Context<Self>) {
        self.active_conversation = Some(id.clone());
        self.unread.remove(&id);
        self.lan_status.clear();
        self.refresh_lan(cx);
        cx.notify();
    }

    fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.composer.read(cx).value().trim().to_string();
        if content.is_empty() {
            self.lan_status = "请输入消息内容".to_string();
            cx.notify();
            return;
        }
        let conv = self.active_conversation.clone().unwrap_or_else(|| DEFAULT_GROUP_ID.to_string());
        match self.lan.send_text(&conv, &content) {
            Ok(()) => {
                self.composer.update(cx, |s, cx| s.set_value("", window, cx));
                self.lan_status.clear();
                self.refresh_lan(cx);
            }
            Err(e) => self.lan_status = format!("发送失败：{e}"),
        }
        cx.notify();
    }

    fn connect_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.manual_addr_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.lan_status = "请输入对端 IP 或 IP:端口".to_string();
            cx.notify();
            return;
        }
        let (addr, port) = match raw.rsplit_once(':') {
            Some((a, p)) if !a.is_empty() && !a.contains(':') => match p.parse::<u16>() {
                Ok(p) => (a.to_string(), p),
                Err(_) => (raw.clone(), DEFAULT_LISTEN_PORT),
            },
            _ => (raw.clone(), DEFAULT_LISTEN_PORT),
        };
        match self.lan.connect_manual(&addr, port) {
            Ok(()) => {
                self.manual_addr_input.update(cx, |s, cx| s.set_value("", window, cx));
                self.lan_status = format!("正在连接 {}:{}…", addr, port);
                self.refresh_lan(cx);
            }
            Err(e) => self.lan_status = format!("连接失败：{e}"),
        }
        cx.notify();
    }

    fn open_profile_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let nick = self.profile.nickname.clone();
        self.nickname_input.update(cx, |s, cx| s.set_value(nick, window, cx));
        self.profile_modal_open = true;
        cx.notify();
    }

    fn save_profile(&mut self, cx: &mut Context<Self>) {
        let nick = self.nickname_input.read(cx).value().trim().to_string();
        match self.lan.update_nickname(&nick) {
            Ok(()) => {
                self.profile_modal_open = false;
                self.lan_status.clear();
                self.lan.announce_now();
                self.refresh_lan(cx);
            }
            Err(e) => self.lan_status = format!("修改昵称失败：{e}"),
        }
        cx.notify();
    }

    fn confirm_delete_conversation(&mut self, id: String, cx: &mut Context<Self>) {
        let _ = self.lan.delete_conversation(&id);
        if self.active_conversation.as_deref() == Some(id.as_str()) {
            self.active_conversation = Some(DEFAULT_GROUP_ID.to_string());
        }
        self.delete_conv_confirm = None;
        self.refresh_lan(cx);
        cx.notify();
    }

    fn active_title(&self) -> String {
        let active = self.active_conversation.clone().unwrap_or_else(|| DEFAULT_GROUP_ID.to_string());
        if active == DEFAULT_GROUP_ID {
            return GROUP_TITLE.to_string();
        }
        if let Some(conv) = self.conversations.iter().find(|c| c.id == active) {
            return conversation_title(conv, &self.peers, &self.profile);
        }
        if let Some(peer) = self.peers.iter().find(|p| p.device_id == active) {
            return peer.nickname.clone();
        }
        active
    }

    fn active_peer(&self) -> Option<Peer> {
        let active = self.active_conversation.as_deref()?;
        if active == DEFAULT_GROUP_ID {
            return None;
        }
        self.peers.iter().find(|p| p.device_id == active).cloned()
    }

    /* ───────────────────────── LocalSend 操作 ───────────────────────── */

    fn refresh_localsend(&mut self, cx: &mut Context<Self>) {
        self.ls_status = Some(self.localsend.status());
        self.ls_received = self.localsend.received();
        self.ls_peers = self.localsend.peers();
        if let Some(sel) = &self.ls_selected_fp {
            if !self.ls_peers.iter().any(|p| p.fingerprint == *sel) {
                self.ls_selected_fp = None;
            }
        }
        cx.notify();
    }

    fn selected_peer(&self) -> Option<KnownPeer> {
        let fp = self.ls_selected_fp.as_deref()?;
        self.ls_peers.iter().find(|p| p.fingerprint == fp).cloned()
    }

    fn begin_start_localsend(&mut self, cx: &mut Context<Self>) {
        if self.ls_starting {
            return;
        }
        if self.ls_status.as_ref().map(|s| s.running).unwrap_or(false) {
            return;
        }
        self.ls_starting = true;
        self.ls_error.clear();
        let ls = self.localsend.clone();
        self.run_async(cx, async move { ls.start_service().await }, |this, res, cx| {
            this.ls_starting = false;
            match res {
                Ok(_port) => this.refresh_localsend(cx),
                Err(e) => {
                    this.ls_error = e.message();
                    this.refresh_localsend(cx);
                }
            }
        });
    }

    fn send_ls_paths(&mut self, paths: Vec<String>, kind: LsSendKind, is_folder: bool, cx: &mut Context<Self>) {
        if self.ls_sending_kind.is_some() {
            self.ls_error = "上一次发送还在进行中，请等待完成或先取消".to_string();
            cx.notify();
            return;
        }
        let Some(peer) = self.selected_peer() else {
            self.ls_error = "请先在「附近的设备」里选择一台设备".to_string();
            cx.notify();
            return;
        };
        self.ls_error.clear();
        self.ls_result.clear();
        self.ls_page = LsPage::Send;
        let ctrl = SendControl::new(self.tx.clone());
        ctrl.reset(0, "准备发送…".to_string());
        self.ls_control = Some(ctrl.clone());
        self.ls_sending_kind = Some(kind);
        let svc = self.localsend.service.clone();
        let ip = peer.ip.clone();
        let port = peer.port;
        let protocol = peer.protocol.clone();
        let ctrl_for_task = ctrl.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.bridge.tokio_handle().spawn(async move {
            let res = if is_folder {
                let dir = paths.first().cloned().unwrap_or_default();
                send_folder_with_control(&svc, &ip, port, Some(&protocol), &dir, Some(ctrl_for_task)).await
            } else {
                send_files_with_control(&svc, &ip, port, Some(&protocol), paths, Some(ctrl_for_task)).await
            };
            let _ = tx.send(res);
        });
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            let outcome = rx.await;
            app.update(|cx| {
                handle.update(cx, |this, cx| {
                    this.ls_sending_kind = None;
                    match outcome {
                        Ok(Ok(r)) => {
                            this.ls_result = r.message;
                        }
                        Ok(Err(e)) => {
                            this.ls_error = format!("发送失败：{e}");
                            if let Some(c) = &this.ls_control {
                                c.finish(false, false);
                            }
                        }
                        Err(_) => {
                            this.ls_error = "发送任务被取消或中断".to_string();
                        }
                    }
                    this.refresh_localsend(cx);
                    cx.notify();
                });
            });
        }).detach();
        cx.notify();
    }

    fn send_ls_text(&mut self, text: String, kind: LsSendKind, cx: &mut Context<Self>) {
        if self.ls_sending_kind.is_some() {
            self.ls_error = "上一次发送还在进行中，请等待完成或先取消".to_string();
            cx.notify();
            return;
        }
        let Some(peer) = self.selected_peer() else {
            self.ls_error = "请先在「附近的设备」里选择一台设备".to_string();
            cx.notify();
            return;
        };
        self.ls_error.clear();
        self.ls_result.clear();
        self.ls_page = LsPage::Send;
        let ctrl = SendControl::new(self.tx.clone());
        ctrl.reset(text.len() as u64, "准备发送文本…".to_string());
        self.ls_control = Some(ctrl.clone());
        self.ls_sending_kind = Some(kind);
        let svc = self.localsend.service.clone();
        let ip = peer.ip.clone();
        let port = peer.port;
        let protocol = peer.protocol.clone();
        let ctrl_for_task = ctrl.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.bridge.tokio_handle().spawn(async move {
            let res = send_text_message_with_control(&svc, &ip, port, Some(&protocol), &text, Some(ctrl_for_task)).await;
            let _ = tx.send(res);
        });
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            let outcome = rx.await;
            app.update(|cx| {
                handle.update(cx, |this, cx| {
                    this.ls_sending_kind = None;
                    match outcome {
                        Ok(Ok(r)) => this.ls_result = r.message,
                        Ok(Err(e)) => {
                            this.ls_error = format!("发送失败：{e}");
                            if let Some(c) = &this.ls_control {
                                c.finish(false, false);
                            }
                        }
                        Err(_) => this.ls_error = "发送任务被取消或中断".to_string(),
                    }
                    this.refresh_localsend(cx);
                    cx.notify();
                });
            });
        }).detach();
        cx.notify();
    }

    fn confirm_ls_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.ls_text_input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.ls_error = "文本内容为空".to_string();
            cx.notify();
            return;
        }
        self.ls_text_modal_open = false;
        self.ls_text_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.send_ls_text(text, LsSendKind::Text, cx);
    }

    fn detect_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.ls_clip_busy {
            return;
        }
        self.ls_clip_busy = true;
        self.ls_error.clear();
        self.run_async(cx, read_clipboard(), |this, res, cx| {
            this.ls_clip_busy = false;
            match res {
                Ok(content) => this.ls_clip_pending = Some(content),
                Err(e) => this.ls_error = e,
            }
            cx.notify();
        });
        cx.notify();
    }

    fn send_ls_clipboard(&mut self, content: ClipboardContent, cx: &mut Context<Self>) {
        self.ls_clip_pending = None;
        match content.kind.as_str() {
            "text" => self.send_ls_text(content.text, LsSendKind::Clipboard, cx),
            _ => self.send_ls_paths(vec![content.path], LsSendKind::Clipboard, false, cx),
        }
    }

    fn save_ls_alias(&mut self, cx: &mut Context<Self>) {
        let alias = self.ls_alias_input.read(cx).value().trim().to_string();
        match self.localsend.set_alias(&alias) {
            Ok(()) => {
                self.ls_alias_status = "设备名称已保存".to_string();
                self.ls_error.clear();
                self.refresh_localsend(cx);
            }
            Err(e) => {
                self.ls_alias_status = String::new();
                self.ls_error = e;
            }
        }
        cx.notify();
    }

    fn save_ls_pin(&mut self, cx: &mut Context<Self>) {
        let pin = self.ls_pin_input.read(cx).value().trim().to_string();
        self.localsend.set_pin(&pin);
        self.ls_pin_status = if pin.is_empty() {
            "已关闭 PIN 校验".to_string()
        } else {
            "已设置访问 PIN（对端发送时需要输入）".to_string()
        };
        cx.notify();
    }

    /* ───────────────────────── RustDesk 操作 ───────────────────────── */

    fn change_approve_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        if mode == "click" && !self.rd_policy.click_accept_ready {
            self.rd_approve_status =
                "无法启用「仅点击确认」：被控端点击确认通道未就绪（请先确认引擎监听正常，或选择「两者都行」）。"
                    .to_string();
            cx.notify();
            return;
        }
        match messages_remote::set_approve_mode(mode) {
            Ok(actual) => {
                let label = match actual.as_str() {
                    "password" => "仅密码",
                    "click" => "仅点击确认",
                    _ => "两者都行",
                };
                self.rd_approve_status = format!("允许方式已设为「{label}」");
                self.rd_perm_status.clear();
                self.refresh_rd_host(cx);
            }
            Err(e) => {
                self.rd_approve_status = format!("允许方式更新失败：{e}");
            }
        }
        cx.notify();
    }

    fn save_permanent_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pwd = self.rd_perm_input.read(cx).value().trim().to_string();
        if pwd.is_empty() {
            self.rd_perm_status = "请输入永久密码".to_string();
        } else if messages_remote::set_permanent_password(&pwd) {
            self.rd_perm_status = "永久密码已保存".to_string();
            self.rd_perm_input.update(cx, |s, cx| s.set_value("", window, cx));
            self.refresh_rd_host(cx);
        } else {
            self.rd_perm_status = "永久密码保存失败（引擎可能未就绪）".to_string();
        }
        cx.notify();
    }

    fn clear_permanent_password(&mut self, cx: &mut Context<Self>) {
        if messages_remote::set_permanent_password("") {
            self.rd_perm_status = "已清除永久密码".to_string();
            self.refresh_rd_host(cx);
        } else {
            self.rd_perm_status = "清除永久密码失败（引擎可能未就绪）".to_string();
        }
        cx.notify();
    }

    fn refresh_rd_host(&mut self, cx: &mut Context<Self>) {
        if self.rd_engine_err.is_empty() {
            self.rd_info = Some(messages_remote::server_info());
            self.rd_policy = messages_remote::host_policy();
            self.rd_pending = messages_remote::pending_incoming_requests();
        }
        cx.notify();
    }

    fn pump_remote(&mut self, cx: &mut Context<Self>) {
        let Some(remote) = self.remote_overlay.as_mut() else { return };
        let Some(shared) = remote.shared.clone() else { return };
        if shared.take_needs_password() && !remote.password_prompt_dismissed {
            remote.show_password = true;
        }
        if shared.take_needs_2fa() {
            remote.show_2fa = true;
        }
        remote.connected = shared.is_connected();
        remote.closed = shared.is_closed();
        let last_message = shared.last_message();
        let lower = last_message.to_ascii_lowercase();
        let auth_failure = lower.contains("wrong password")
            || lower.contains("password incorrect")
            || lower.contains("reset by the peer")
            || lower.contains("invalid password");
        let waiting_accept = lower.contains("wait for the remote side")
            || lower.contains("accept your session request")
            || lower.contains("waiting for the remote side");
        // 鉴权失败/被对端复位：重新弹出密码输入（提交时重建会话，避免旧会话 "Reset by the peer"）
        if auth_failure && !remote.password_prompt_dismissed {
            remote.show_password = true;
        }
        // 「仅点击确认 / 两者都行」无密码连入时引擎会先发等待确认提示，此时不应弹密码框挡住画面等待区
        if waiting_accept {
            remote.show_password = false;
        }
        // 被对方拒绝/关闭且不是密码错误时，收起密码弹窗（用户可点「输入密码」或「重新连接」）
        if remote.closed && !auth_failure {
            remote.show_password = false;
        }
        if remote.connected {
            remote.show_password = false;
            remote.show_2fa = false;
        }
        remote.last_message = last_message;
        let displays = shared.displays();
        if !displays.is_empty() {
            remote.displays = displays;
            if !remote.displays.iter().any(|d| d.0 == remote.active_display) {
                remote.active_display = remote.displays[0].0;
            }
        }
        if let Some((seq, frame)) = shared.take_frame_if_new(remote.frame_seq) {
            remote.frame_seq = seq;
            if let Some(img) = frame_to_render_image(&frame) {
                remote.frame_w = frame.width as u32;
                remote.frame_h = frame.height as u32;
                remote.frame = Some(img);
            }
        }
        cx.notify();
    }

    fn open_remote(
        &mut self,
        peer_name: String,
        address: String,
        password: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let password_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("远程密码"));
        let twofa_input = cx.new(|cx| InputState::new(window, cx).placeholder("两步验证码"));
        let start = messages_remote::start_session(self.tx.clone(), &address, &password);
        let (shared, start_error) = match start {
            Ok(s) => (Some(s), String::new()),
            Err(e) => (None, e),
        };
        let mut ui = RemoteUi {
            peer_name,
            peer_address: address,
            shared,
            frame_seq: 0,
            frame: None,
            frame_w: 0,
            frame_h: 0,
            displays: Vec::new(),
            active_display: 0,
            connected: false,
            closed: false,
            last_message: String::new(),
            start_error,
            show_password: false,
            password_prompt_dismissed: false,
            show_2fa: false,
            password_input,
            twofa_input,
            quality: "best".to_string(),
            stage_bounds: Arc::new(Mutex::new(None)),
        };
        let _ = &mut ui;
        self.remote_overlay = Some(ui);
        self.pump_remote(cx);
        window.focus(&self.remote_focus, cx);
        cx.notify();
    }

    /// 重建远端会话：旧会话可能因密码输错被对端 reset，必须换新会话再提交凭据。
    fn restart_remote_session(&mut self, password: &str, cx: &mut Context<Self>) {
        let Some(remote) = self.remote_overlay.as_mut() else { return };
        if let Some(old) = remote.shared.take() {
            std::thread::spawn(move || messages_remote::close_session(&old));
        }
        let addr = remote.peer_address.clone();
        match messages_remote::start_session(self.tx.clone(), &addr, password) {
            Ok(s) => {
                remote.shared = Some(s);
                remote.start_error.clear();
                remote.closed = false;
                remote.connected = false;
                remote.last_message.clear();
                remote.frame = None;
                remote.frame_w = 0;
                remote.frame_h = 0;
                remote.displays.clear();
                remote.frame_seq = 0;
                remote.active_display = 0;
                remote.show_2fa = false;
                remote.show_password = false;
                remote.password_prompt_dismissed = false;
            }
            Err(e) => remote.start_error = format!("重建远程会话失败：{e}"),
        }
        self.pump_remote(cx);
        cx.notify();
    }

    fn reconnect_remote(&mut self, cx: &mut Context<Self>) {
        let pwd = self
            .remote_overlay
            .as_ref()
            .map(|r| r.password_input.read(cx).value().to_string())
            .unwrap_or_default();
        self.restart_remote_session(&pwd, cx);
    }

    fn close_remote(&mut self, cx: &mut Context<Self>) {
        if let Some(remote) = self.remote_overlay.take() {
            if let Some(shared) = remote.shared {
                // close_session 内部等待引擎收尾，可能在断网时阻塞；放后台避免卡住 GPUI 主线程
                std::thread::spawn(move || messages_remote::close_session(&shared));
            }
        }
        cx.notify();
    }

    fn remote_submit_password(&mut self, cx: &mut Context<Self>) {
        let value = match self.remote_overlay.as_ref() {
            Some(r) => r.password_input.read(cx).value().to_string(),
            None => return,
        };
        if let Some(r) = self.remote_overlay.as_mut() {
            r.show_password = false;
        }
        // 输错密码后旧会话已被对端 reset，必须重建会话再带密码连接
        self.restart_remote_session(&value, cx);
    }

    fn remote_submit_2fa(&mut self, cx: &mut Context<Self>) {
        let value = match self.remote_overlay.as_ref() {
            Some(r) => r.twofa_input.read(cx).value().to_string(),
            None => return,
        };
        let shared = self.remote_overlay.as_ref().and_then(|r| r.shared.clone());
        if let Some(shared) = shared {
            messages_remote::send_2fa(&shared, &value);
        }
        if let Some(r) = self.remote_overlay.as_mut() {
            r.show_2fa = false;
        }
        cx.notify();
    }

    fn handle_remote_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(remote) = self.remote_overlay.as_ref() else { return };
        let Some(shared) = remote.shared.clone() else { return };
        if remote.show_password || remote.show_2fa {
            return;
        }
        let mods = &ev.keystroke.modifiers;
        let action = messages_remote::map_gpui_key(
            &ev.keystroke.key,
            ev.keystroke.key_char.as_deref(),
            mods.control,
            mods.shift,
            mods.alt,
            mods.platform,
        );
        match action {
            Some(KeyAction::Text(text)) => messages_remote::send_text(&shared, &text),
            Some(KeyAction::Key(name)) => {
                messages_remote::send_key(&shared, &name, true, true, mods.alt, mods.control, mods.shift, mods.platform);
            }
            None => {}
        }
        cx.notify();
    }

    fn remote_point(&self, pos: Point<Pixels>) -> Option<(Arc<RdShared>, i32, i32)> {
        let remote = self.remote_overlay.as_ref()?;
        let shared = remote.shared.clone()?;
        let bounds = *remote.stage_bounds.lock().ok()?.as_ref()?;
        let (x, y) = map_frame_point(&bounds, remote.frame_w, remote.frame_h, pos)?;
        Some((shared, x, y))
    }

    fn remote_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some((shared, x, y)) = self.remote_point(ev.position) {
            messages_remote::mouse_move(&shared, x, y);
        }
        cx.notify();
    }

    fn remote_mouse_down(&mut self, button: MouseButton, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.remote_focus, cx);
        let Some((shared, x, y)) = self.remote_point(ev.position) else { return };
        messages_remote::mouse_move(&shared, x, y);
        let rd_button = match button {
            MouseButton::Left => Some(RdMouseButton::Left),
            MouseButton::Right => Some(RdMouseButton::Right),
            _ => None,
        };
        if let Some(b) = rd_button {
            messages_remote::mouse_button(&shared, b, true, x, y);
        }
    }

    fn remote_mouse_up(&mut self, button: MouseButton, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some((shared, x, y)) = self.remote_point(ev.position) else { return };
        let rd_button = match button {
            MouseButton::Left => Some(RdMouseButton::Left),
            MouseButton::Right => Some(RdMouseButton::Right),
            _ => None,
        };
        if let Some(b) = rd_button {
            messages_remote::mouse_button(&shared, b, false, x, y);
        }
        cx.notify();
    }

    fn remote_scroll(&mut self, ev: &gpui_kit::ScrollEvent, cx: &mut Context<Self>) {
        let Some(remote) = self.remote_overlay.as_ref() else { return };
        let Some(shared) = remote.shared.clone() else { return };
        let (dx, dy) = match &ev.delta {
            ScrollDelta::Lines(l) => (l.x.round() as i32 * 60, l.y.round() as i32 * 60),
            ScrollDelta::Pixels(p) => (p.x.as_f32() as i32, p.y.as_f32() as i32),
        };
        if dy != 0 || dx != 0 {
            messages_remote::mouse_wheel(&shared, dx, dy);
        }
        cx.notify();
    }
}

fn frame_to_render_image(frame: &FrameBuffer) -> Option<Arc<RenderImage>> {
    let (w, h) = (frame.width, frame.height);
    if w == 0 || h == 0 {
        return None;
    }
    let expected = w.checked_mul(h)?.checked_mul(4)?;
    if frame.rgba.len() < expected {
        return None;
    }
    // 引擎帧是 BGRA 紧排字节，gpui RenderImage 也按 BGRA 上传；保持原字节不做通道交换。
    let buf = frame.rgba[..expected].to_vec();
    let img = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w as u32, h as u32, buf)?;
    let mut frames: smallvec::SmallVec<[image::Frame; 1]> = smallvec::SmallVec::new();
    frames.push(image::Frame::new(img));
    Some(Arc::new(RenderImage::new(frames)))
}

fn map_frame_point(bounds: &Bounds<Pixels>, frame_w: u32, frame_h: u32, pos: Point<Pixels>) -> Option<(i32, i32)> {
    if frame_w == 0 || frame_h == 0 {
        return None;
    }
    let bw = bounds.size.width.as_f32();
    let bh = bounds.size.height.as_f32();
    let fw = frame_w as f32;
    let fh = frame_h as f32;
    if bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let scale = (bw / fw).min(bh / fh);
    let disp_w = fw * scale;
    let disp_h = fh * scale;
    let ox = bounds.origin.x.as_f32() + (bw - disp_w) / 2.0;
    let oy = bounds.origin.y.as_f32() + (bh - disp_h) / 2.0;
    let px_ = (pos.x.as_f32() - ox) / scale;
    let py_ = (pos.y.as_f32() - oy) / scale;
    if px_ < 0.0 || py_ < 0.0 || px_ >= fw || py_ >= fh {
        return None;
    }
    Some((px_ as i32, py_ as i32))
}

fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 {
        return format!("{kb:.1} KB");
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{mb:.1} MB");
    }
    format!("{:.2} GB", mb / 1024.0)
}

fn format_unix_time(secs: u64) -> String {
    if secs == 0 {
        return "—".to_string();
    }
    let now = super::messages_common::now_secs();
    if now >= secs {
        let diff = now - secs;
        if diff < 60 {
            return "刚刚".to_string();
        }
        if diff < 3600 {
            return format!("{} 分钟前", diff / 60);
        }
        if diff < 86400 {
            return format!("{} 小时前", diff / 3600);
        }
        return format!("{} 天前", diff / 86400);
    }
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(secs as i64, 0).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M").to_string(),
        None => "—".to_string(),
    }
}

impl MessagesView {
    fn conversation_rows(&self) -> Vec<(String, String, bool, i64)> {
        let mut rows: Vec<(String, String, bool, i64)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        rows.push((DEFAULT_GROUP_ID.to_string(), GROUP_TITLE.to_string(), true, i64::MAX));
        seen.insert(DEFAULT_GROUP_ID.to_string());
        for conv in &self.conversations {
            if conv.id == DEFAULT_GROUP_ID || seen.contains(&conv.id) {
                continue;
            }
            let title = if matches!(conv.kind, ConversationKind::Direct) {
                conversation_title(conv, &self.peers, &self.profile)
            } else {
                conv.title.clone()
            };
            seen.insert(conv.id.clone());
            rows.push((conv.id.clone(), title, false, conv.updated_at));
        }
        for peer in &self.peers {
            if peer.device_id == DEFAULT_GROUP_ID || seen.contains(&peer.device_id) {
                continue;
            }
            seen.insert(peer.device_id.clone());
            rows.push((peer.device_id.clone(), peer.nickname.clone(), false, peer.last_seen_at));
        }
        if rows.len() > 1 {
            let tail = rows.split_off(1);
            let mut tail = tail;
            tail.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
            rows.extend(tail);
        }
        rows
    }

    fn render_conversation_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.chat_search.trim().to_lowercase();
        let rows: Vec<(String, String, bool, i64)> = self
            .conversation_rows()
            .into_iter()
            .filter(|(_, title, _, _)| q.is_empty() || title.to_lowercase().contains(&q))
            .collect();
        let items: Vec<AnyElement> = rows
            .into_iter()
            .map(|(id, title, is_group, _updated)| {
                let active = self.active_conversation.as_deref() == Some(id.as_str());
                let unread = self.unread.get(&id).copied().unwrap_or(0);
                let id_click = id.clone();
                let id_del = id.clone();
                let mut row = h_flex()
                    .id(ElementId::Name(format!("msg-conv-{}", id).into()))
                    .w_full()
                    .gap_2()
                    .items_center()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(active, |s| {
                        s.bg(tinted(primary_hex(), 0.18)).border_1().border_color(tinted(primary_hex(), 0.4))
                    })
                    .hover(|s| s.bg(tinted(primary_hex(), 0.10)))
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if is_group { primary_c() } else { muted_c() }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_0p5()
                            .child(Label::new(title).text_sm().text_color(text_c()))
                            .child(
                                Label::new(if is_group { "局域网频道" } else { "单聊" })
                                    .text_xs()
                                    .text_color(muted_c()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_conversation(id_click.clone(), cx)));
                if !is_group {
                    row = row.child(
                        Button::new(ElementId::Name(format!("msg-conv-del-{}", id).into()))
                            .ghost()
                            .xsmall()
                            .label("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_conv_confirm = Some(id_del.clone());
                                cx.notify();
                            })),
                    );
                }
                if unread > 0 {
                    row = row.child(
                        div()
                            .rounded_full()
                            .px(px(6.))
                            .py(px(1.))
                            .bg(primary_c())
                            .child(Label::new(unread.to_string()).text_xs().text_color(color(0x0b1220))),
                    );
                }
                row.into_any_element()
            })
            .collect();
        let mut empty_hint: Vec<AnyElement> = Vec::new();
        if items.is_empty() {
            empty_hint.push(
                div()
                    .p_3()
                    .child(Label::new("没有匹配的会话").text_xs().text_color(muted_c()))
                    .into_any_element(),
            );
        }
        v_flex()
            .id("msg-conv-col")
            .w(px(260.))
            .flex_shrink_0()
            .h_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(Label::new("会话").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(Input::new(&self.chat_search_input).w_full())
            .child(div().flex_1().min_h_0().overflow_y_scrollbar().flex().flex_col().gap_1().children(items).children(empty_hint))
            .into_any_element()
    }

    fn render_chat_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let title = self.active_title();
        let peer = self.active_peer();
        let now = super::messages_common::now_ms();
        let mut header = h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .gap_2()
            .child(
                v_flex()
                    .min_w(px(0.))
                    .gap_0p5()
                    .child(Label::new(title).text_lg().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                    .child(
                        Label::new(if peer.is_some() { "单聊 · 局域网直连" } else { "局域网公共频道 · 广播给所有在线设备" })
                            .text_xs()
                            .text_color(muted_c()),
                    ),
            );
        if let Some(peer) = &peer {
            let online = peer.online;
            let name = peer.nickname.clone();
            let addr = peer.address.clone();
            header = header.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Label::new(if online { "在线" } else { "离线" })
                            .text_xs()
                            .text_color(if online { color(0x22c55e) } else { muted_c() }),
                    )
                    .child(
                        primary_btn("msg-chat-remote")
                            .xsmall()
                            .label("远程控制")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if online {
                                    this.open_remote(name.clone(), addr.clone(), String::new(), window, cx);
                                } else {
                                    this.lan_status = "设备离线，无法发起远程控制".to_string();
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        let is_empty = self.messages.is_empty();
        let msgs: Vec<AnyElement> = self
            .messages
            .iter()
            .enumerate()
            .map(|(idx, m)| {
                let own = m.sender_device_id == self.profile.device_id;
                let sender = if own {
                    "我".to_string()
                } else if let Some(p) = self.peers.iter().find(|p| p.device_id == m.sender_device_id) {
                    p.nickname.clone()
                } else {
                    m.sender_device_id.chars().take(8).collect::<String>()
                };
                let status = match m.status.as_str() {
                    "sending" => "发送中…",
                    "sent" => "已发送",
                    "delivered" => "已送达",
                    "failed" => "发送失败",
                    "received" => "",
                    other => other,
                };
                h_flex()
                    .id(ElementId::Name(format!("msg-bubble-{}", idx).into()))
                    .w_full()
                    .when(own, |s| s.justify_end())
                    .child(
                        v_flex()
                            .max_w(px(540.))
                            .gap_1()
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(border_c())
                            .bg(if own { tinted(primary_hex(), 0.16) } else { surface_alt_c() })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Label::new(sender).text_xs().text_color(muted_c()))
                                    .child(Label::new(format_message_time(m.created_at, now)).text_xs().text_color(muted_c()))
                                    .when(!status.is_empty(), |s| {
                                        s.child(
                                            Label::new(status.to_string())
                                                .text_xs()
                                                .text_color(if m.status == "failed" { error_c() } else { muted_c() }),
                                        )
                                    }),
                            )
                            .child(Label::new(m.content.clone()).text_sm().text_color(text_c())),
                    )
                    .into_any_element()
            })
            .collect();
        let mut msg_area = div()
            .id("msg-messages-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_2()
            .p_2();
        if is_empty {
            msg_area = msg_area.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Label::new("还没有消息，发出第一条吧").text_xs().text_color(muted_c())),
            );
        } else {
            msg_area = msg_area.children(msgs);
        }
        let mut composer_col = v_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w(px(0.)).child(Input::new(&self.composer).w_full()))
                    .child(
                        primary_btn("msg-send")
                            .label("发送")
                            .on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx))),
                    ),
            );
        if !self.lan_status.is_empty() {
            composer_col = composer_col.child(Label::new(self.lan_status.clone()).text_xs().text_color(error_c()));
        }
        v_flex()
            .id("msg-chat-pane")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(header)
            .child(div().h(px(1.)).w_full().bg(border_c()))
            .child(msg_area)
            .child(composer_col)
            .into_any_element()
    }

    fn render_devices_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.device_search.trim().to_lowercase();
        let peers: Vec<(String, String, bool, String, u16, String)> = self
            .peers
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.nickname.to_lowercase().contains(&q)
                    || p.device_id.to_lowercase().contains(&q)
                    || p.address.to_lowercase().contains(&q)
            })
            .map(|p| {
                (
                    p.device_id.clone(),
                    p.nickname.clone(),
                    p.online,
                    p.address.clone(),
                    p.port,
                    p.device_id.chars().take(8).collect::<String>(),
                )
            })
            .collect();
        let selected_id = self.selected_device_id.clone();
        let selected_peer = selected_id
            .as_deref()
            .and_then(|id| self.peers.iter().find(|p| p.device_id == id))
            .cloned();
        let group_unread = self.unread.get(DEFAULT_GROUP_ID).copied().unwrap_or(0);

        let channel_row = h_flex()
            .id("msg-device-channel-row")
            .w_full()
            .gap_2()
            .items_center()
            .p_2()
            .rounded(px(8.))
            .cursor_pointer()
            .border_1()
            .border_color(border_c())
            .bg(surface_alt_c())
            .hover(|s| s.bg(tinted(primary_hex(), 0.08)))
            .child(
                div()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(tinted(primary_hex(), 0.14))
                    .child(Icon::new(IconName::Users).size(px(16.)).text_color(primary_c())),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_0p5()
                    .child(Label::new(GROUP_TITLE).text_sm().text_color(text_c()))
                    .child(Label::new("公共频道 · 广播给所有在线设备").text_xs().text_color(muted_c())),
            )
            .when(group_unread > 0, |s| {
                s.child(
                    div()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(4.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(error_c())
                        .child(Label::new(group_unread.to_string()).text_xs().text_color(color(0xffffff))),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| this.open_group_chat(cx)))
            .into_any_element();

        let peer_rows: Vec<AnyElement> = peers
            .into_iter()
            .map(|(device_id, nickname, online, address, port, short_id)| {
                let selected = selected_id.as_deref() == Some(device_id.as_str());
                let select_id = device_id.clone();
                let rd_id = device_id.clone();
                let rd_name = nickname.clone();
                let rd_addr = address.clone();
                h_flex()
                    .id(ElementId::Name(format!("msg-device-row-{}", device_id).into()))
                    .w_full()
                    .gap_2()
                    .items_center()
                    .p_2()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected { primary_c() } else { border_c() })
                    .bg(if selected { tinted(primary_hex(), 0.10) } else { surface_alt_c() })
                    .hover(|s| s.bg(tinted(primary_hex(), 0.08)))
                    .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if online { color(0x22c55e) } else { muted_c() }))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_0p5()
                            .child(Label::new(nickname).text_sm().text_color(text_c()))
                            .child(
                                Label::new(format!("{} · {}:{} · {}", short_id, address, port, if online { "在线" } else { "离线" }))
                                    .text_xs()
                                    .text_color(muted_c()),
                            ),
                    )
                    .child(
                        primary_btn(ElementId::Name(format!("msg-device-rd-{}", rd_id).into()))
                            .xsmall()
                            .label("远程控制")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.selected_device_id = Some(rd_id.clone());
                                if online {
                                    this.open_remote(rd_name.clone(), rd_addr.clone(), String::new(), window, cx);
                                } else {
                                    this.lan_status = "设备离线，无法发起远程控制".to_string();
                                    cx.notify();
                                }
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_device(select_id.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let mut peer_list = div()
            .id("msg-device-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_1();
        if peer_rows.is_empty() {
            peer_list = peer_list.child(
                div()
                    .p_2()
                    .child(Label::new("还没有发现设备。确认另一端已启动 SuperTool Lite 且在同一 WiFi，或在下方手动连接。").text_xs().text_color(muted_c())),
            );
        } else {
            peer_list = peer_list.children(peer_rows);
        }
        let nick = self.profile.nickname.clone();
        let short_id = self.profile.device_id.chars().take(8).collect::<String>();
        let port = self.profile.listen_port;

        let left = v_flex()
            .id("msg-device-left")
            .w(px(360.))
            .flex_shrink_0()
            .h_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(Label::new("设备").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                    .child(
                        secondary_btn("msg-device-refresh")
                            .xsmall()
                            .label("刷新")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lan.announce_now();
                                this.refresh_lan(cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(Input::new(&self.device_search_input).w_full())
            .child(Label::new("频道").text_xs().text_color(muted_c()))
            .child(channel_row)
            .child(
                Label::new(format!("已发现设备（{}）", self.peers.len()))
                    .text_xs()
                    .text_color(muted_c()),
            )
            .child(peer_list)
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .p_2()
                    .rounded(px(8.))
                    .bg(surface_alt_c())
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(Input::new(&self.manual_addr_input).flex_1())
                            .child(
                                secondary_btn("msg-manual-connect")
                                    .xsmall()
                                    .label("手动连接")
                                    .on_click(cx.listener(|this, _, window, cx| this.connect_manual(window, cx))),
                            ),
                    )
                    .child(Label::new("手动连接：对端 IP 或 IP:端口（默认 18145）").text_xs().text_color(muted_c())),
            )
            .child(
                h_flex()
                    .id("msg-device-local-row")
                    .w_full()
                    .gap_2()
                    .items_center()
                    .p_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border_c())
                    .cursor_pointer()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_0p5()
                            .child(Label::new(format!("本机：{nick}")).text_sm().text_color(text_c()))
                            .child(Label::new(format!("ID {short_id} · 监听端口 {port}")).text_xs().text_color(muted_c())),
                    )
                    .child(Label::new("个人资料 / 设置").text_xs().text_color(primary_c()))
                    .on_click(cx.listener(|this, _, _, cx| this.switch_main_tab(MsgMainTab::Settings, cx))),
            );

        let right_body: AnyElement = if let Some(p) = selected_peer {
            let online = p.online;
            let name = p.nickname.clone();
            let id = p.device_id.clone();
            let addr = p.address.clone();
            let p_port = p.port;
            let chat_id = id.clone();
            let rd_id = id.clone();
            let rd_name = name.clone();
            let rd_addr = addr.clone();
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(Label::new(name.clone()).text_lg().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                                .child(Label::new(format!("ID {id}")).text_xs().text_color(muted_c())),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if online { color(0x22c55e) } else { muted_c() }))
                                .child(
                                    Label::new(if online { "在线" } else { "离线" })
                                        .text_xs()
                                        .text_color(if online { color(0x22c55e) } else { muted_c() }),
                                ),
                        ),
                )
                .child(div().h(px(1.)).w_full().bg(border_c()))
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .flex_wrap()
                        .child(info_cell("局域网地址", format!("{addr}:{p_port}")))
                        .child(info_cell("监听端口", p_port.to_string()))
                        .child(info_cell("发现方式", "局域网自动发现".to_string()))
                        .child(info_cell("可用能力", "聊天 · 文件互传 · 远程控制".to_string())),
                )
                .child(
                    Label::new("同一局域网内可直接发起单聊或远程控制；远程控制由本机 RustDesk 引擎与被控端协商密码/点击确认。")
                        .text_xs()
                        .text_color(muted_c()),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            primary_btn("msg-device-detail-chat")
                                .label("打开聊天")
                                .on_click(cx.listener(move |this, _, _, cx| this.open_chat_for_peer(chat_id.clone(), cx))),
                        )
                        .child(
                            secondary_btn(ElementId::Name(format!("msg-device-detail-rd-{}", rd_id).into()))
                                .label("远程控制")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if online {
                                        this.open_remote(rd_name.clone(), rd_addr.clone(), String::new(), window, cx);
                                    } else {
                                        this.lan_status = "设备离线，无法发起远程控制".to_string();
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .h(px(200.))
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(IconName::Monitor).size(px(32.)).text_color(muted_c()))
                .child(Label::new("在左侧选择一台设备查看详情").text_sm().text_color(text_c()))
                .child(Label::new("选中后可打开单聊，或直接发起远程控制。").text_xs().text_color(muted_c()))
                .into_any_element()
        };

        let manual_remote = v_flex()
            .flex_shrink_0()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(surface_alt_c())
            .child(Label::new("手动发起远程控制").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(
                Label::new("不在局域网发现列表中的设备，可输入对端直连地址（IP 或 IP:端口）与远程密码（对方允许点击确认时可留空）。")
                    .text_xs()
                    .text_color(muted_c()),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_end()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(Label::new("对端地址").text_xs().text_color(muted_c()))
                            .child(Input::new(&self.remote_manual_addr).w_full()),
                    )
                    .child(
                        v_flex()
                            .w(px(240.))
                            .flex_shrink_0()
                            .gap_1()
                            .child(Label::new("远程密码（可选）").text_xs().text_color(muted_c()))
                            .child(Input::new(&self.remote_manual_password).w_full()),
                    )
                    .child(
                        primary_btn("rd-manual-start")
                            .label("发起远控")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let addr = this.remote_manual_addr.read(cx).value().trim().to_string();
                                let pwd = this.remote_manual_password.read(cx).value().trim().to_string();
                                if addr.is_empty() {
                                    this.lan_status = "请输入对端地址".to_string();
                                    cx.notify();
                                    return;
                                }
                                this.open_remote("手动连接".to_string(), addr, pwd, window, cx);
                            })),
                    ),
            );

        let right = v_flex()
            .id("msg-device-right")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(Label::new("设备详情").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                    .when(!self.lan_status.is_empty(), |s| {
                        s.child(Label::new(self.lan_status.clone()).text_xs().text_color(error_c()))
                    }),
            )
            .child(right_body)
            .child(manual_remote);

        h_flex()
            .id("msg-devices-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn render_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .id("msg-chat-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(self.render_conversation_sidebar(cx))
            .child(self.render_chat_pane(cx))
            .into_any_element()
    }
}

impl MessagesView {
    fn render_share(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.ls_status.as_ref().map(|s| s.running).unwrap_or(false);
        let port = self.ls_status.as_ref().map(|s| s.http_port).unwrap_or(0);
        let mut page_nav = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(chip_btn("ls-page-send", "发送", self.ls_page == LsPage::Send).on_click(cx.listener(|this, _, _, cx| {
                this.ls_page = LsPage::Send;
                this.refresh_localsend(cx);
                cx.notify();
            })))
            .child(chip_btn("ls-page-receive", "接收", self.ls_page == LsPage::Receive).on_click(cx.listener(|this, _, _, cx| {
                this.ls_page = LsPage::Receive;
                this.refresh_localsend(cx);
                cx.notify();
            })))
            .child(chip_btn("ls-page-settings", "设置", self.ls_page == LsPage::Settings).on_click(cx.listener(|this, _, _, cx| {
                this.ls_page = LsPage::Settings;
                this.refresh_localsend(cx);
                cx.notify();
            })))
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if running { color(0x22c55e) } else { muted_c() }))
                    .child(
                        Label::new(if running {
                            format!("LocalSend 运行中 · HTTP {port}")
                        } else if self.ls_starting {
                            "正在启动 LocalSend 服务…".to_string()
                        } else {
                            "LocalSend 未启动".to_string()
                        })
                        .text_xs()
                        .text_color(muted_c()),
                    ),
            );
        if !running && !self.ls_starting {
            page_nav = page_nav.child(
                secondary_btn("ls-start-service")
                    .xsmall()
                    .label("启动服务")
                    .on_click(cx.listener(|this, _, _, cx| this.begin_start_localsend(cx))),
            );
        }
        let mut body = v_flex().w_full().flex_1().min_h_0().gap_3();
        if !self.ls_error.is_empty() {
            body = body.child(
                div()
                    .w_full()
                    .p_2()
                    .rounded(px(8.))
                    .bg(tinted(0xb91c1c, 0.18))
                    .child(Label::new(self.ls_error.clone()).text_xs().text_color(error_c())),
            );
        }
        if !self.ls_result.is_empty() && self.ls_error.is_empty() {
            body = body.child(
                div()
                    .w_full()
                    .p_2()
                    .rounded(px(8.))
                    .bg(tinted(0x22c55e, 0.12))
                    .child(Label::new(self.ls_result.clone()).text_xs().text_color(text_c())),
            );
        }
        body = body.child(match self.ls_page {
            LsPage::Send => self.render_ls_send(cx),
            LsPage::Receive => self.render_ls_receive(cx),
            LsPage::Settings => self.render_ls_settings(cx),
        });
        v_flex()
            .id("msg-share-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(page_nav)
            .child(body)
            .into_any_element()
    }

    fn render_ls_send(&self, cx: &mut Context<Self>) -> AnyElement {
        let sending = self.ls_sending_kind.is_some();
        let card = |id: &'static str, title: &'static str, desc: &'static str| {
            v_flex()
                .id(id)
                .w(px(160.))
                .gap_1()
                .items_center()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .bg(surface_alt_c())
                .cursor_pointer()
                .hover(|s| s.bg(tinted(primary_hex(), 0.12)))
                .child(Label::new(title).text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                .child(Label::new(desc).text_xs().text_color(muted_c()))
        };
        let cards = h_flex()
            .w_full()
            .gap_3()
            .when(sending, |s| s.opacity(0.55))
            .child(card("ls-send-file", "文件", "系统文件选择器").on_click(cx.listener(|this, _, _, cx| {
                if this.ls_sending_kind.is_some() { return; }
                this.picker_purpose = PickerPurpose::SendFile;
                this.picker.open("选择要发送的文件", false, &[], "");
                cx.notify();
            })))
            .child(card("ls-send-folder", "文件夹", "递归发送普通文件").on_click(cx.listener(|this, _, _, cx| {
                if this.ls_sending_kind.is_some() { return; }
                this.picker_purpose = PickerPurpose::SendFolder;
                this.picker.open("选择要发送的文件夹", true, &[], "");
                cx.notify();
            })))
            .child(card("ls-send-text", "文本", "包成 message.txt").on_click(cx.listener(|this, _, _, cx| {
                if this.ls_sending_kind.is_some() { return; }
                this.ls_text_modal_open = true;
                cx.notify();
            })))
            .child(card("ls-send-clip", "剪贴板", if self.ls_clip_busy { "读取中…" } else { "文本 / 图片" }).on_click(cx.listener(|this, _, _, cx| {
                if this.ls_sending_kind.is_some() { return; }
                this.detect_clipboard(cx);
            })));
        let mut col = v_flex().w_full().gap_3();
        col = col.child(Label::new("选择发送内容").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()));
        col = col.child(cards);
        if let Some(ctrl) = &self.ls_control {
            let snap = ctrl.snapshot();
            let ratio = if snap.total_bytes > 0 {
                (snap.sent_bytes as f32 / snap.total_bytes as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut prog = v_flex()
                .w_full()
                .gap_2()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .bg(surface_alt_c())
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            Label::new(if snap.label.is_empty() { "准备发送…".to_string() } else { snap.label.clone() })
                                .text_sm()
                                .text_color(text_c()),
                        )
                        .child(
                            Label::new(if snap.done {
                                if snap.success { "已完成" } else if snap.cancelled { "已取消" } else { "已结束（有失败）" }
                            } else {
                                "发送中…"
                            })
                            .text_xs()
                            .text_color(if snap.success && snap.done { color(0x22c55e) } else { muted_c() }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(8.))
                        .rounded(px(4.))
                        .bg(surface_alt_c())
                        .border_1()
                        .border_color(border_c())
                        .overflow_hidden()
                        .child(div().h_full().w(relative(ratio)).bg(primary_c())),
                )
                .child(
                    Label::new(if snap.total_bytes > 0 {
                        format!("{} / {}（{:.0}%）", human_size(snap.sent_bytes), human_size(snap.total_bytes), ratio * 100.0)
                    } else {
                        "等待对端响应 / 确认…".to_string()
                    })
                    .text_xs()
                    .text_color(muted_c()),
                );
            if sending {
                prog = prog.child(
                    danger_btn("ls-cancel-send")
                        .xsmall()
                        .label("取消发送")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(c) = &this.ls_control {
                                c.cancel();
                            }
                            cx.notify();
                        })),
                );
            }
            col = col.child(prog);
        }
        let selected = self.selected_peer();
        if let Some(p) = &selected {
            col = col.child(
                Label::new(format!("已选择目标：{} · {}:{} · {}", p.alias, p.ip, p.port, p.protocol.to_uppercase()))
                    .text_xs()
                    .text_color(primary_c()),
            );
        } else {
            col = col.child(
                Label::new("先在下方「附近的设备」选择一台设备，再点上方发送类型。")
                    .text_xs()
                    .text_color(muted_c()),
            );
        }
        let peers_title = h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .child(Label::new("附近的设备").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(
                secondary_btn("ls-refresh-peers")
                    .xsmall()
                    .label("刷新")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh_localsend(cx);
                        cx.notify();
                    })),
            );
        col = col.child(peers_title);
        let peers: Vec<AnyElement> = self
            .ls_peers
            .iter()
            .map(|p| {
                let fp = p.fingerprint.clone();
                let fp_click = fp.clone();
                let selected = self.ls_selected_fp.as_deref() == Some(fp.as_str());
                h_flex()
                    .id(ElementId::Name(format!("ls-peer-{}", fp).into()))
                    .w_full()
                    .gap_2()
                    .items_center()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if selected { tinted(primary_hex(), 0.55) } else { border_c() })
                    .bg(if selected { tinted(primary_hex(), 0.12) } else { card_bg() })
                    .cursor_pointer()
                    .hover(|s| s.bg(tinted(primary_hex(), 0.10)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ls_selected_fp = Some(fp_click.clone());
                        cx.notify();
                    }))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_0p5()
                            .child(Label::new(p.alias.clone()).text_sm().text_color(text_c()))
                            .child(
                                Label::new(format!("{} · {}:{} · {} · 最后出现 {}", p.protocol.to_uppercase(), p.ip, p.port, p.device_type, format_unix_time(p.last_seen)))
                                    .text_xs()
                                    .text_color(muted_c()),
                            ),
                    )
                    .when(selected, |s| s.child(Label::new("已选择").text_xs().text_color(primary_c())))
                    .into_any_element()
            })
            .collect();
        let mut peer_list = div().w_full().flex().flex_col().gap_2();
        if peers.is_empty() {
            peer_list = peer_list.child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_1()
                    .p_5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border_c())
                    .child(Label::new("暂无设备").text_sm().text_color(text_c()))
                    .child(Label::new("确认手机与电脑连同一 Wi-Fi 且对端 LocalSend 已打开（组播 224.0.0.167:53317）").text_xs().text_color(muted_c())),
            );
        } else {
            peer_list = peer_list.children(peers);
        }
        col.child(peer_list).into_any_element()
    }

    fn render_ls_receive(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = self.ls_status.clone();
        let info = h_flex()
            .w_full()
            .gap_3()
            .flex_wrap()
            .child(info_cell("本机名称", status.as_ref().map(|s| s.alias.clone()).unwrap_or_else(|| "—".into())))
            .child(info_cell("HTTP 端口", status.as_ref().map(|s| s.http_port.to_string()).unwrap_or_else(|| "—".into())))
            .child(info_cell("已接收", format!("{} 个", self.ls_received.len())))
            .child(info_cell("接收目录", status.as_ref().map(|s| s.receive_dir.clone()).unwrap_or_else(|| "—".into())));
        let files: Vec<AnyElement> = self
            .ls_received
            .iter()
            .enumerate()
            .map(|(idx, f)| {
                let textish = is_text_message(&f.file_name, &f.file_type, f.size);
                let id_view = f.id.clone();
                let path_open = f.path.clone();
                let path_reveal = f.path.clone();
                let mut actions = h_flex().gap_2();
                if textish {
                    actions = actions.child(
                        Button::new(ElementId::Name(format!("ls-recv-view-{}", idx).into()))
                            .secondary()
                            .xsmall()
                            .label("查看")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                match this.localsend.read_text(&id_view) {
                                    Ok(t) => {
                                        this.ls_error.clear();
                                        this.ls_view_text = Some(t);
                                    }
                                    Err(e) => this.ls_error = e,
                                }
                                cx.notify();
                            })),
                    );
                } else {
                    actions = actions
                        .child(
                            Button::new(ElementId::Name(format!("ls-recv-open-{}", idx).into()))
                                .secondary()
                                .xsmall()
                                .label("打开")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(e) = this.localsend.open_received_file(&path_open) {
                                        this.ls_error = e;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("ls-recv-reveal-{}", idx).into()))
                                .secondary()
                                .xsmall()
                                .label("定位")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(e) = this.localsend.reveal_received_file(&path_reveal) {
                                        this.ls_error = e;
                                    }
                                    cx.notify();
                                })),
                        );
                }
                h_flex()
                    .id(ElementId::Name(format!("ls-recv-row-{}", idx).into()))
                    .w_full()
                    .gap_2()
                    .items_center()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border_c())
                    .bg(card_bg())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_0p5()
                            .child(Label::new(if textish { "文本消息".to_string() } else { f.file_name.clone() }).text_sm().text_color(text_c()))
                            .child(
                                Label::new(format!(
                                    "{} · 来自 {} · {}",
                                    human_size(f.size),
                                    if f.sender_alias.is_empty() { f.sender_ip.clone() } else { f.sender_alias.clone() },
                                    format_unix_time(f.received_at)
                                ))
                                .text_xs()
                                .text_color(muted_c()),
                            ),
                    )
                    .child(actions)
                    .into_any_element()
            })
            .collect();
        let mut list = v_flex().w_full().gap_2();
        if files.is_empty() {
            list = list.child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_1()
                    .p_5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border_c())
                    .child(Label::new("还没有收到文件").text_sm().text_color(text_c()))
                    .child(Label::new("手机或其它 LocalSend 客户端发来后会出现在这里，并保存到接收目录").text_xs().text_color(muted_c())),
            );
        } else {
            list = list.children(files);
        }
        v_flex()
            .w_full()
            .gap_3()
            .child(info)
            .child(Label::new("已接收文件").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(list)
            .into_any_element()
    }

    fn render_ls_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = self.ls_status.clone();
        let short_fp: String = status
            .as_ref()
            .map(|s| s.fingerprint.chars().take(16).collect())
            .unwrap_or_default();
        v_flex()
            .w_full()
            .gap_3()
            .child(Label::new("设备信息").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(Input::new(&self.ls_alias_input).flex_1())
                    .child(
                        primary_btn("ls-save-alias")
                            .xsmall()
                            .label("保存")
                            .on_click(cx.listener(|this, _, _, cx| this.save_ls_alias(cx))),
                    ),
            )
            .when(!self.ls_alias_status.is_empty(), |s| {
                s.child(Label::new(self.ls_alias_status.clone()).text_xs().text_color(muted_c()))
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(Input::new(&self.ls_pin_input).flex_1())
                    .child(
                        secondary_btn("ls-save-pin")
                            .xsmall()
                            .label("设置")
                            .on_click(cx.listener(|this, _, _, cx| this.save_ls_pin(cx))),
                    ),
            )
            .when(!self.ls_pin_status.is_empty(), |s| {
                s.child(Label::new(self.ls_pin_status.clone()).text_xs().text_color(muted_c()))
            })
            .child(
                Label::new("设置 PIN 后，其它设备发送文件时必须输入该 PIN；仅建议在公共网络下使用。")
                    .text_xs()
                    .text_color(muted_c()),
            )
            .child(Label::new("网络信息").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .flex_wrap()
                    .child(info_cell("HTTP 端口", status.as_ref().map(|s| s.http_port.to_string()).unwrap_or_else(|| "—".into())))
                    .child(info_cell("协议版本", "2.0".to_string()))
                    .child(info_cell("接收目录", status.as_ref().map(|s| s.receive_dir.clone()).unwrap_or_else(|| "—".into())))
                    .child(info_cell("指纹", if short_fp.is_empty() { "—".to_string() } else { short_fp })),
            )
            .into_any_element()
    }
}

fn info_cell(label: &str, value: String) -> AnyElement {
    v_flex()
        .min_w(px(150.))
        .max_w(px(420.))
        .gap_0p5()
        .p_2()
        .rounded(px(8.))
        .border_1()
        .border_color(border_c())
        .bg(card_bg())
        .child(Label::new(label.to_string()).text_xs().text_color(muted_c()))
        .child(Label::new(value).text_sm().text_color(text_c()))
        .into_any_element()
}

impl MessagesView {
    fn render_settings_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut col = v_flex()
            .id("msg-settings-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .overflow_y_scrollbar();

        // ── 个人资料（对齐原版设置页「本机资料」卡片） ──
        let nick = self.profile.nickname.clone();
        let short_id = self.profile.device_id.chars().take(8).collect::<String>();
        let mut profile_card = v_flex()
            .flex_shrink_0()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(Label::new("个人资料").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .flex_wrap()
                    .child(info_cell("设备标识", format!("{short_id}（{}）", self.profile.device_id)))
                    .child(info_cell("当前昵称", if nick.is_empty() { "（未设置）".to_string() } else { nick }))
                    .child(info_cell("监听端口", self.profile.listen_port.to_string())),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(Input::new(&self.nickname_input).flex_1().max_w(px(320.)))
                    .child(
                        secondary_btn("msg-settings-save-profile")
                            .xsmall()
                            .label("保存昵称")
                            .on_click(cx.listener(|this, _, _, cx| this.save_profile(cx))),
                    ),
            )
            .child(Label::new("昵称用于局域网聊天与其他设备识别；保存后会立即向在线设备广播。").text_xs().text_color(muted_c()));
        if !self.lan_status.is_empty() {
            profile_card = profile_card.child(Label::new(self.lan_status.clone()).text_xs().text_color(error_c()));
        }
        col = col.child(profile_card);

        // ── 远程被控端 ──
        if !self.rd_engine_err.is_empty() {
            col = col.child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .p_3()
                    .rounded(px(8.))
                    .bg(tinted(0xb91c1c, 0.18))
                    .child(Label::new(format!("RustDesk 引擎初始化失败：{}", self.rd_engine_err)).text_xs().text_color(error_c())),
            );
        }

        // 等待确认的入站连接放在最前：对方正卡在这里等待，用户必须第一眼看到。
        let pending_count = self.rd_pending.len();
        let mut pending_card = v_flex()
            .flex_shrink_0()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(if pending_count > 0 { color(0xf59e0b) } else { border_c() })
            .bg(if pending_count > 0 { tinted(0xf59e0b, 0.12) } else { card_bg() })
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        Label::new(if pending_count > 0 {
                            format!("有设备请求控制这台电脑（{}）", pending_count)
                        } else {
                            "待确认的入站连接（0）".to_string()
                        })
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(text_c()),
                    )
                    .when(pending_count > 0, |s| {
                        s.child(Label::new("请先接受或拒绝，对方正在等待").text_xs().text_color(color(0xf59e0b)))
                    }),
            );
        if self.rd_pending.is_empty() {
            pending_card = pending_card.child(
                Label::new("当前没有等待确认的连接请求。当允许方式为「仅点击确认」或「两者都行」且对方未用密码连入时，会出现在这里。")
                    .text_xs()
                    .text_color(muted_c()),
            );
        } else {
            for req in &self.rd_pending {
                let conn_id = req.conn_id;
                let label = if req.name.is_empty() && req.peer_id.is_empty() {
                    format!("连接 #{}", conn_id)
                } else if req.name.is_empty() {
                    format!("{} · 连接 #{}", req.peer_id, conn_id)
                } else {
                    format!("{}（{}）· 连接 #{}", req.name, req.peer_id, conn_id)
                };
                pending_card = pending_card.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .p_2()
                        .rounded(px(8.))
                        .bg(surface_alt_c())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .gap_0p5()
                                .child(Label::new(label).text_sm().text_color(text_c()))
                                .child(
                                    Label::new(if req.is_file_transfer { "请求传文件" } else { "请求远程控制这台设备" })
                                        .text_xs()
                                        .text_color(muted_c()),
                                ),
                        )
                        .child(
                            primary_btn(ElementId::Name(format!("rd-accept-{}", conn_id).into()))
                                .xsmall()
                                .label("接受")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let ok = messages_remote::answer_incoming(conn_id, true);
                                    this.rd_perm_status = if ok {
                                        "已接受入站连接".to_string()
                                    } else {
                                        "接受失败（连接可能已关闭）".to_string()
                                    };
                                    this.refresh_rd_host(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            danger_btn(ElementId::Name(format!("rd-reject-{}", conn_id).into()))
                                .xsmall()
                                .label("拒绝")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let ok = messages_remote::answer_incoming(conn_id, false);
                                    this.rd_perm_status = if ok {
                                        "已拒绝入站连接".to_string()
                                    } else {
                                        "拒绝失败（连接可能已关闭）".to_string()
                                    };
                                    this.refresh_rd_host(cx);
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        col = col.child(pending_card);

        if let Some(info) = &self.rd_info {
            let pw = info.temporary_password.clone();
            let verification_raw = if !info.verification_method.trim().is_empty() {
                info.verification_method.trim().to_string()
            } else if !self.rd_policy.verification_method.trim().is_empty() {
                self.rd_policy.verification_method.trim().to_string()
            } else {
                String::new()
            };
            let verification = if verification_raw.is_empty() {
                "默认（两种密码都收）".to_string()
            } else {
                verification_raw
            };
            let current_mode = match self.rd_policy.approve_mode.as_str() {
                "password" => "password",
                "click" => "click",
                "both" => "both",
                _ => "both",
            };
            let approve_label = match current_mode {
                "password" => "仅密码",
                "click" => "仅点击确认",
                _ => "两者都行",
            };
            let perm_set = self.rd_policy.permanent_password_set;
            let mut perm_block = v_flex()
                .w_full()
                .gap_1()
                .p_2()
                .rounded(px(8.))
                .bg(surface_alt_c())
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(Label::new("永久密码").text_sm().text_color(text_c()))
                        .child(
                            Label::new(if perm_set { "已设置" } else { "未设置" })
                                .text_xs()
                                .text_color(if perm_set { color(0x22c55e) } else { muted_c() }),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(Input::new(&self.rd_perm_input).flex_1())
                        .child(
                            secondary_btn("rd-save-perm")
                                .xsmall()
                                .label("保存永久密码")
                                .on_click(cx.listener(|this, _, window, cx| this.save_permanent_password(window, cx))),
                        )
                        .when(perm_set, |s| {
                            s.child(
                                danger_btn("rd-clear-perm")
                                    .xsmall()
                                    .label("清除永久密码")
                                    .on_click(cx.listener(|this, _, _, cx| this.clear_permanent_password(cx))),
                            )
                        }),
                )
                .child(
                    Label::new("永久密码持久化到本机 .supertool-rd 配置；清除后仅保留一次性临时密码。").text_xs().text_color(muted_c()),
                );
            if !self.rd_perm_status.is_empty() {
                perm_block = perm_block.child(Label::new(self.rd_perm_status.clone()).text_xs().text_color(muted_c()));
            }

            // 允许方式单选组 + 验证方式展示
            let mut group = v_flex().gap_1().w_full();
            for (val, label, hint) in [
                ("password", "仅密码", "对方必须输入正确的临时密码或永久密码才能接入，不需要本机点击确认。"),
                ("click", "仅点击确认", "对方连入时会在上方弹出待确认请求，由本机点击「接受」或「拒绝」。"),
                ("both", "两者都行", "密码正确可直接连入；未用密码时再由本机点击确认。"),
            ] {
                let checked = current_mode == val;
                let handle = cx.entity().clone();
                let val_s = val.to_string();
                group = group.child(
                    v_flex()
                        .gap_0p5()
                        .w_full()
                        .child(
                            h_flex()
                                .id(ElementId::Name(format!("rd-approve-row-{}", val).into()))
                                .gap_2()
                                .items_center()
                                .child(
                                    Radio::new(ElementId::Name(format!("rd-approve-radio-{}", val).into()))
                                        .checked(checked)
                                        .on_click(move |_, _, app| {
                                            let val_s = val_s.clone();
                                            let _ = handle.update(app, |this, cx| {
                                                this.change_approve_mode(&val_s, cx);
                                            });
                                        }),
                                )
                                .child(
                                    Label::new(label)
                                        .text_sm()
                                        .text_color(text_c())
                                        .id(ElementId::Name(format!("rd-approve-label-{}", val).into())),
                                ),
                        )
                        .child(Label::new(hint).text_xs().text_color(muted_c()).ml(px(24.))),
                );
            }
            let mut policy_block = v_flex()
                .w_full()
                .gap_2()
                .p_2()
                .rounded(px(8.))
                .bg(surface_alt_c())
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(Label::new("允许方式").text_sm().text_color(text_c()))
                        .child(
                            Label::new(format!(
                                "验证方式：{verification} · 当前：{approve_label}"
                            ))
                            .text_xs()
                            .text_color(muted_c()),
                        ),
                )
                .child(group);
            if !self.rd_policy.click_accept_ready {
                policy_block = policy_block.child(
                    Label::new("点击确认通道尚未就绪：选择「仅点击确认」将无法弹出接受/拒绝请求，请先确认被控端已启动或改选「两者都行」。")
                        .text_xs()
                        .text_color(color(0xf59e0b)),
                );
            }
            if !self.rd_approve_status.is_empty() {
                let is_err = self.rd_approve_status.contains("无法") || self.rd_approve_status.contains("失败");
                policy_block = policy_block.child(
                    Label::new(self.rd_approve_status.clone())
                        .text_xs()
                        .text_color(if is_err { error_c() } else { muted_c() }),
                );
            }

            let mut host_card = v_flex()
                .flex_shrink_0()
                .w_full()
                .gap_2()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(border_c())
                .bg(card_bg())
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(Label::new("远程控制（被控端 · RustDesk 引擎）").text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c()))
                                .child(Label::new("管理一次性临时密码、永久密码、验证方式与允许方式；所有远控由本机引擎真实监听与鉴权。").text_xs().text_color(muted_c())),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    secondary_btn("rd-refresh-host")
                                        .xsmall()
                                        .label("刷新状态")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_rd_host(cx);
                                            cx.notify();
                                        })),
                                )
                                .when(!info.listening || !info.direct_server, |s| {
                                    s.child(
                                        primary_btn("rd-start-host")
                                            .xsmall()
                                            .label("启动被控端")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                match messages_remote::start_host_server() {
                                                    Ok(()) => this.rd_engine_err.clear(),
                                                    Err(e) => this.rd_engine_err = e,
                                                }
                                                this.refresh_rd_host(cx);
                                                cx.notify();
                                            })),
                                    )
                                }),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .flex_wrap()
                        .child(info_cell("应用名", info.app_name.clone()))
                        .child(info_cell("直连端口", info.direct_port.to_string()))
                        .child(info_cell("监听状态", if info.listening { "已监听" } else { "未监听" }.to_string()))
                        .child(info_cell("IPC", if info.ipc_ok { "正常" } else { "异常" }.to_string()))
                        .child(info_cell("验证方式", verification))
                        .child(info_cell("允许方式", approve_label.to_string()))
                        .child(info_cell("永久密码", if perm_set { "已设置" } else { "未设置" }.to_string()))
                        .when(info.screen_capture_supported, |s| {
                            s.child(info_cell("屏幕录制授权", if info.screen_capture_authorized { "已授权" } else { "未授权" }.to_string()))
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_0p5()
                                .child(Label::new("一次性临时密码（对方在密码弹窗中输入）").text_xs().text_color(muted_c()))
                                .child(
                                    Label::new(if pw.is_empty() { "（引擎未就绪）".to_string() } else { pw.clone() })
                                        .text_lg()
                                        .text_color(if pw.is_empty() { muted_c() } else { primary_c() }),
                                ),
                        )
                        .when(!pw.is_empty(), |s| {
                            let pw_copy = pw.clone();
                            s.child(
                                primary_btn("rd-copy-pw")
                                    .xsmall()
                                    .label("复制")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(pw_copy.clone()));
                                        this.rd_perm_status = "临时密码已复制到剪贴板".to_string();
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .child(perm_block)
                .child(policy_block);
            if !info.ipc_ok {
                if let Some(err) = &info.ipc_error {
                    host_card = host_card.child(Label::new(format!("IPC 错误：{err}")).text_xs().text_color(error_c()));
                }
            }
            col = col.child(host_card);
        }

        col.into_any_element()
    }

    fn render_remote(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.remote_overlay.as_ref() else {
            return div().into_any_element();
        };
        let status_text = if r.closed {
            "会话已断开".to_string()
        } else if r.connected {
            "已连接".to_string()
        } else {
            "连接中 / 等待对方确认…".to_string()
        };
        let displays = r.displays.clone();
        let active_display = r.active_display;
        let quality = r.quality.clone();
        let toolbar = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(200.))
                    .gap_0p5()
                    .child(
                        Label::new(format!("远程控制 · {}（{}）", r.peer_name, r.peer_address))
                            .text_lg()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(text_c()),
                    )
                    .child(Label::new(status_text).text_xs().text_color(if r.connected { color(0x22c55e) } else { muted_c() })),
            )
            .children(displays.into_iter().enumerate().map(|(idx, d)| {
                let disp_id = d.0;
                let selected = disp_id == active_display;
                let btn = if selected {
                    Button::new(ElementId::Name(format!("rd-display-{}", idx).into()))
                        .xsmall()
                        .primary()
                        .label(format!("屏幕 {}", idx + 1))
                } else {
                    Button::new(ElementId::Name(format!("rd-display-{}", idx).into()))
                        .xsmall()
                        .secondary()
                        .label(format!("屏幕 {}", idx + 1))
                };
                btn.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(remote) = this.remote_overlay.as_mut() {
                        remote.active_display = disp_id;
                        if let Some(shared) = &remote.shared {
                            messages_remote::switch_display(shared, disp_id);
                        }
                    }
                    cx.notify();
                }))
            }))
            .child(
                chip_btn("rd-quality-best", "最佳画质", quality == "best").on_click(cx.listener(|this, _, _, cx| {
                    this.set_remote_quality("best", cx);
                })),
            )
            .child(
                chip_btn("rd-quality-balanced", "均衡", quality == "balanced").on_click(cx.listener(|this, _, _, cx| {
                    this.set_remote_quality("balanced", cx);
                })),
            )
            .child(
                chip_btn("rd-quality-low", "流畅", quality == "low").on_click(cx.listener(|this, _, _, cx| {
                    this.set_remote_quality("low", cx);
                })),
            )
            .child(
                secondary_btn("rd-show-pw")
                    .xsmall()
                    .label("输入密码")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(remote) = this.remote_overlay.as_mut() {
                            remote.show_password = true;
                            remote.password_prompt_dismissed = false;
                        }
                        cx.notify();
                    })),
            )
            .child(
                secondary_btn("rd-reconnect")
                    .xsmall()
                    .label("重新连接")
                    .on_click(cx.listener(|this, _, _, cx| this.reconnect_remote(cx))),
            )
            .child(
                danger_btn("rd-close-session")
                    .xsmall()
                    .label("断开并返回")
                    .on_click(cx.listener(|this, _, _, cx| this.close_remote(cx))),
            );
        let alert_text = if !r.start_error.is_empty() {
            r.start_error.clone()
        } else {
            r.last_message.clone()
        };
        let frame = r.frame.clone();
        let media: AnyElement = match &frame {
            Some(f) => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(img(f.clone()).w_full().h_full().object_fit(ObjectFit::Contain))
                .into_any_element(),
            None => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Label::new(if r.closed { "会话已断开，可点「重新连接」" } else { "等待远端桌面画面…（对方确认/输入密码后出现）" })
                        .text_sm()
                        .text_color(muted_c()),
                )
                .into_any_element(),
        };
        let slot = r.stage_bounds.clone();
        let bounds_canvas = canvas(
            move |bounds, _window, _cx| {
                if let Ok(mut g) = slot.lock() {
                    *g = Some(bounds);
                }
            },
            |_bounds, _, _, _| {},
        );
        let stage = div()
            .id("msg-remote-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(color(0x0b0e14))
            .track_focus(&self.remote_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.handle_remote_key(ev, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.remote_mouse_move(ev, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| this.remote_mouse_down(MouseButton::Left, ev, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, window, cx| this.remote_mouse_down(MouseButton::Right, ev, window, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.remote_mouse_up(MouseButton::Left, ev, cx)))
            .on_mouse_up(MouseButton::Right, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.remote_mouse_up(MouseButton::Right, ev, cx)))
            .on_scroll(cx.listener(|this, ev: &gpui_kit::ScrollEvent, _, cx| this.remote_scroll(ev, cx)))
            .child(media)
            .child(bounds_canvas.absolute().top_0().left_0().size_full());
        let mut root = v_flex()
            .id("msg-remote")
            .relative()
            .size_full()
            .gap_2()
            .p_3()
            .bg(page_bg())
            .child(toolbar);
        if !alert_text.is_empty() {
            root = root.child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(surface_alt_c())
                    .child(Label::new(alert_text).text_xs().text_color(text_c())),
            );
        }
        root = root.child(stage);
        if r.show_password {
            let lower = r.last_message.to_ascii_lowercase();
            let auth_err = if lower.contains("wrong password")
                || lower.contains("password incorrect")
                || lower.contains("reset by the peer")
                || lower.contains("invalid password")
            {
                Some(r.last_message.clone())
            } else {
                None
            };
            let mut pw_prompt = modal_card("msg-rd-pw-card")
                .w(px(440.))
                .child(
                    v_flex()
                        .gap_3()
                        .p_4()
                        .child(modal_title("需要远程密码"))
                        .child(
                            Label::new("输入对端屏幕显示的临时密码或永久密码；点击登录会用该密码重建会话再连接，输错后可直接重新输入。")
                                .text_xs()
                                .text_color(muted_c()),
                        )
                        .when(auth_err.is_some(), |s| {
                            s.child(
                                Label::new(format!("上次鉴权失败：{}", auth_err.unwrap_or_default()))
                                    .text_xs()
                                    .text_color(error_c()),
                            )
                        })
                        .child(Input::new(&r.password_input).w_full())
                        .child(
                            h_flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    secondary_btn("rd-pw-cancel")
                                        .xsmall()
                                        .label("取消")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(remote) = this.remote_overlay.as_mut() {
                                                remote.show_password = false;
                                                remote.password_prompt_dismissed = true;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    primary_btn("rd-pw-login")
                                        .xsmall()
                                        .label("登录并重连")
                                        .on_click(cx.listener(|this, _, _, cx| this.remote_submit_password(cx))),
                                ),
                        ),
                );
            root = root.child(modal_overlay("msg-rd-pw-overlay", pw_prompt));
        }
        if r.show_2fa {
            let fa_prompt = modal_card("msg-rd-2fa-card")
                .w(px(420.))
                .child(
                    v_flex()
                        .gap_3()
                        .p_4()
                        .child(modal_title("两步验证"))
                        .child(Label::new("输入验证器中的验证码").text_xs().text_color(muted_c()))
                        .child(Input::new(&r.twofa_input).w_full())
                        .child(
                            h_flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    secondary_btn("rd-2fa-cancel")
                                        .xsmall()
                                        .label("取消")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(remote) = this.remote_overlay.as_mut() {
                                                remote.show_2fa = false;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    primary_btn("rd-2fa-send")
                                        .xsmall()
                                        .label("提交")
                                        .on_click(cx.listener(|this, _, _, cx| this.remote_submit_2fa(cx))),
                                ),
                        ),
                );
            root = root.child(modal_overlay("msg-rd-2fa-overlay", fa_prompt));
        }
        root.into_any_element()
    }

    fn set_remote_quality(&mut self, tier: &str, cx: &mut Context<Self>) {
        let shared = self.remote_overlay.as_ref().and_then(|r| r.shared.clone());
        let Some(shared) = shared else { return };
        match messages_remote::set_image_quality(&shared, tier) {
            Ok(applied) => {
                if let Some(remote) = self.remote_overlay.as_mut() {
                    remote.quality = applied;
                }
            }
            Err(e) => {
                if let Some(remote) = self.remote_overlay.as_mut() {
                    remote.last_message = format!("画质切换失败：{e}");
                }
            }
        }
        cx.notify();
    }

    fn render_modals(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut modals: Vec<AnyElement> = Vec::new();
        if self.profile_modal_open {
            let short_id = self.profile.device_id.chars().take(12).collect::<String>();
            let port = self.profile.listen_port;
            let modal = modal_card("msg-profile-card")
                .w(px(440.))
                .child(modal_header(
                    modal_title("本机资料"),
                    modal_close_btn("msg-profile-close").on_click(cx.listener(|this, _, _, cx| {
                        this.profile_modal_open = false;
                        cx.notify();
                    })),
                ))
                .child(
                    v_flex()
                        .gap_3()
                        .p_4()
                        .child(Label::new(format!("设备 ID：{short_id} · 监听端口 {port}")).text_xs().text_color(muted_c()))
                        .child(Label::new("昵称（同一局域网内展示给其它设备）").text_xs().text_color(muted_c()))
                        .child(Input::new(&self.nickname_input).w_full())
                        .when(!self.lan_status.is_empty(), |s| {
                            s.child(Label::new(self.lan_status.clone()).text_xs().text_color(error_c()))
                        }),
                )
                .child(modal_footer(
                    h_flex()
                        .gap_2()
                        .child(
                            secondary_btn("msg-profile-cancel")
                                .xsmall()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.profile_modal_open = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            primary_btn("msg-profile-save")
                                .xsmall()
                                .label("保存")
                                .on_click(cx.listener(|this, _, _, cx| this.save_profile(cx))),
                        ),
                ));
            modals.push(modal_overlay("msg-profile-overlay", modal).into_any_element());
        }
        if let Some(id) = &self.delete_conv_confirm {
            let title = self
                .conversation_rows()
                .into_iter()
                .find(|(cid, _, _, _)| cid == id)
                .map(|(_, t, _, _)| t)
                .unwrap_or_else(|| id.clone());
            let id_confirm = id.clone();
            let modal = modal_card("msg-del-conv-card")
                .w(px(420.))
                .child(modal_header(
                    modal_title("删除单聊会话"),
                    modal_close_btn("msg-del-conv-close").on_click(cx.listener(|this, _, _, cx| {
                        this.delete_conv_confirm = None;
                        cx.notify();
                    })),
                ))
                .child(
                    v_flex()
                        .gap_2()
                        .p_4()
                        .child(Label::new(format!("确定删除与「{title}」的聊天记录？删除后本地历史不可恢复。")).text_sm().text_color(text_c())),
                )
                .child(modal_footer(
                    h_flex()
                        .gap_2()
                        .child(
                            secondary_btn("msg-del-conv-cancel")
                                .xsmall()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.delete_conv_confirm = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            danger_btn("msg-del-conv-confirm")
                                .xsmall()
                                .label("删除")
                                .on_click(cx.listener(move |this, _, _, cx| this.confirm_delete_conversation(id_confirm.clone(), cx))),
                        ),
                ));
            modals.push(modal_overlay("msg-del-conv-overlay", modal).into_any_element());
        }
        if self.ls_text_modal_open {
            let modal = modal_card("ls-text-card")
                .w(px(520.))
                .child(modal_header(
                    modal_title("发送文本"),
                    modal_close_btn("ls-text-close").on_click(cx.listener(|this, _, _, cx| {
                        this.ls_text_modal_open = false;
                        cx.notify();
                    })),
                ))
                .child(
                    v_flex()
                        .gap_2()
                        .p_4()
                        .child(Label::new("文本将包成 message.txt（text/plain）传给对端，与手机端一致。").text_xs().text_color(muted_c()))
                        .child(Input::new(&self.ls_text_input).w_full()),
                )
                .child(modal_footer(
                    h_flex()
                        .gap_2()
                        .child(
                            secondary_btn("ls-text-cancel")
                                .xsmall()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ls_text_modal_open = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            primary_btn("ls-text-send")
                                .xsmall()
                                .label("发送文本")
                                .on_click(cx.listener(|this, _, window, cx| this.confirm_ls_text(window, cx))),
                        ),
                ));
            modals.push(modal_overlay("ls-text-overlay", modal).into_any_element());
        }
        if let Some(content) = &self.ls_clip_pending {
            let is_image = content.kind == "image";
            let preview = if is_image {
                format!("剪贴板图片：{}（{}）\n{}", content.file_name, human_size(content.size), content.path)
            } else {
                content.text.chars().take(1200).collect::<String>()
            };
            let content_send = content.clone();
            let modal = modal_card("ls-clip-card")
                .w(px(520.))
                .child(modal_header(
                    modal_title(if is_image { "检测到剪贴板图片" } else { "检测到剪贴板文本" }),
                    modal_close_btn("ls-clip-close").on_click(cx.listener(|this, _, _, cx| {
                        this.ls_clip_pending = None;
                        cx.notify();
                    })),
                ))
                .child(
                    div()
                        .p_4()
                        .child(
                            div()
                                .w_full()
                                .max_h(px(220.))
                                .overflow_y_scrollbar()
                                .p_2()
                                .rounded(px(8.))
                                .bg(surface_alt_c())
                                .child(Label::new(preview).text_xs().text_color(text_c())),
                        ),
                )
                .child(modal_footer(
                    h_flex()
                        .gap_2()
                        .child(
                            secondary_btn("ls-clip-cancel")
                                .xsmall()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ls_clip_pending = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            primary_btn("ls-clip-send")
                                .xsmall()
                                .label("确认发送")
                                .on_click(cx.listener(move |this, _, _, cx| this.send_ls_clipboard(content_send.clone(), cx))),
                        ),
                ));
            modals.push(modal_overlay("ls-clip-overlay", modal).into_any_element());
        }
        if let Some(msg) = &self.ls_view_text {
            let meta = format!("来自 {} · {} · {}", msg.sender_ip, format_unix_time(msg.received_at), msg.path);
            let modal = modal_card("ls-viewtext-card")
                .w(px(560.))
                .child(modal_header(
                    modal_title("收到的文本消息"),
                    modal_close_btn("ls-viewtext-close").on_click(cx.listener(|this, _, _, cx| {
                        this.ls_view_text = None;
                        cx.notify();
                    })),
                ))
                .child(
                    v_flex()
                        .gap_2()
                        .p_4()
                        .child(Label::new(meta).text_xs().text_color(muted_c()))
                        .child(
                            div()
                                .w_full()
                                .max_h(px(300.))
                                .overflow_y_scrollbar()
                                .p_3()
                                .rounded(px(8.))
                                .bg(surface_alt_c())
                                .child(Label::new(msg.content.clone()).text_sm().text_color(text_c())),
                        ),
                )
                .child(modal_footer(
                    secondary_btn("ls-viewtext-ok")
                        .xsmall()
                        .label("关闭")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ls_view_text = None;
                            cx.notify();
                        })),
                ));
            modals.push(modal_overlay("ls-viewtext-overlay", modal).into_any_element());
        }
        if let Some(modal) = render_file_picker(&self.picker, cx) {
            modals.push(modal);
        }
        modals
    }
}

impl Render for MessagesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.remote_overlay.is_some() {
            return self.render_remote(cx);
        }
        // 顶部导航对齐原版 LanChatApp.vue：品牌 + 带图标/未读 badge 的「消息 / 文件互传 / 设备」tab，
        // 右侧「个人资料」入口进入设置（内含远程被控端配置），不再用页头右侧胶囊当主导航。
        let unread_total: u32 = self.unread.values().sum();
        let active_tab = self.main_tab;
        let nav = h_flex()
            .id("msg-top-nav")
            .w_full()
            .h(px(48.))
            .px(px(12.))
            .gap_2()
            .items_center()
            .rounded(px(8.))
            .border_1()
            .border_color(border_c())
            .bg(card_bg())
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .mr_2()
                    .child(
                        div()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(tinted(primary_hex(), 0.18))
                            .child(
                                Label::new("L")
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                    .text_color(primary_c()),
                            ),
                    )
                    .child(
                        Label::new("局域网")
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(text_c()),
                    ),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(border_c()).mr_1())
            .child(self.main_tab_item(
                cx,
                MsgMainTab::Chat,
                IconName::MessageSquare,
                "消息",
                unread_total,
                active_tab == MsgMainTab::Chat,
            ))
            .child(self.main_tab_item(
                cx,
                MsgMainTab::Share,
                IconName::Wifi,
                "文件互传",
                0,
                active_tab == MsgMainTab::Share,
            ))
            .child(self.main_tab_item(
                cx,
                MsgMainTab::Devices,
                IconName::Monitor,
                "设备",
                0,
                active_tab == MsgMainTab::Devices,
            ))
            .child(div().flex_1())
            .child(self.main_tab_item(
                cx,
                MsgMainTab::Settings,
                IconName::CircleUser,
                "个人资料",
                0,
                active_tab == MsgMainTab::Settings,
            ));
        let body = match self.main_tab {
            MsgMainTab::Chat => self.render_chat(cx),
            MsgMainTab::Share => self.render_share(cx),
            MsgMainTab::Devices => self.render_devices_page(cx),
            MsgMainTab::Settings => self.render_settings_page(cx),
        };
        let mut root = v_flex()
            .id("messages-root")
            .relative()
            .size_full()
            .gap_3()
            .p_4()
            .bg(page_bg())
            .child(nav)
            .child(body);
        for modal in self.render_modals(cx) {
            root = root.child(modal);
        }
        root.into_any_element()
    }
}

impl FilePickerHost for MessagesView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.picker.close();
        let path_str = path.to_string_lossy().to_string();
        match self.picker_purpose {
            PickerPurpose::SendFile => self.send_ls_paths(vec![path_str], LsSendKind::File, false, cx),
            PickerPurpose::SendFolder => self.send_ls_paths(vec![path_str], LsSendKind::Folder, true, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: Point::new(px(x), px(y)), size: gpui_kit::Size { width: px(w), height: px(h) } }
    }

    #[test]
    fn frame_point_accounts_for_contain_letterbox() {
        let b = bounds(0., 0., 800., 600.);
        // 1600x900 按 contain 缩放 0.5 → 800x450，垂直居中 y 偏移 75
        assert_eq!(map_frame_point(&b, 1600, 900, Point::new(px(400.), px(300.))), Some((800, 450)));
        assert_eq!(map_frame_point(&b, 1600, 900, Point::new(px(0.), px(10.))), None);
        assert_eq!(map_frame_point(&b, 1600, 900, Point::new(px(0.), px(75.))), Some((0, 0)));
        assert_eq!(map_frame_point(&b, 0, 0, Point::new(px(1.), px(1.))), None);
    }

    #[test]
    fn frame_conversion_validates_dimensions() {
        let bad = FrameBuffer { display: 0, width: 2, height: 2, rgba: vec![0; 3] };
        assert!(frame_to_render_image(&bad).is_none());
        // 4 字节 BGRA 的有效 1x1 帧能转成纹理（具体颜色由引擎输出）
        let good = FrameBuffer { display: 0, width: 1, height: 1, rgba: vec![1, 2, 3, 255] };
        assert!(frame_to_render_image(&good).is_some());
    }
}
