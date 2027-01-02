//! GPUI 自绘 SSH 终端视图：事件驱动 PTY + alacritty 网格 + 自绘 canvas + 中文 IME。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use super::bridge::CoreBridge;
use super::server_view::ServerView;
use super::snippets::{Snippet, filter_snippets, load_snippets, save_snippets};
use super::monitor::{MonitorTracker, format_bytes, format_rate, format_uptime};
use super::ui_icons::icon as ui_icon;
use super::mx_style::{self as mx, border_c, card_bg, color, muted_c, primary_c, text_c, tinted};
use std::sync::atomic::{AtomicBool, Ordering};
use super::sftp_helper::SftpEntry;
use super::shell::CloseActiveTerminal;
use super::terminal_search::SearchMatch;
use super::terminal_emulator::{
    DEFAULT_COLS, DEFAULT_ROWS, StyledRow, TerminalEmulator, color_to_rgb, rgb_to_hsla,
};
use super::terminal_keys::{KeyMode, encode_keystroke, encode_paste, normalize_input_text};
use super::terminal_ime::{ImeState, KeyRoute, classify_key};
use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::Sizable;
use gpui_kit::component::{h_flex, v_flex, label::Label, progress::Progress};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, AnyWindowHandle, Bounds, ClipboardItem, Context, ElementId, FocusHandle,
    Font, FontFallbacks, FontStyle, FontWeight, InputHandler, MouseButton,
    IntoElement, KeyDownEvent, Pixels, Point as GpuiPoint, Render, Rgba, ScrollDelta, SharedString, Size,
    Styled, TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, px,
};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use supertool_core::logic::pty_stream::{PtyStreamEvent, PtyStreamHandle, spawn_pty_stream};
use unicode_width::UnicodeWidthChar;

const TERMINAL_FONT_SIZE: f32 = 13.0;
const TERMINAL_LINE_HEIGHT: f32 = 18.6;
const TERMINAL_CELL_WIDTH: f32 = 7.9;

fn terminal_font() -> Font {
    mx::mono_font()
}

#[derive(Debug)]
enum DemoStep {
    Type(String),
    ImeCommit(String),
    Resize { rows: usize, cols: usize },
    OpenSftp,
    SftpDownload(String, String),
    OpenSearch(String),
    OpenSnippets,
    FillSnippet(String),
}

/// 终端专用 InputHandler：只把 IME **最终上屏文本**写入 PTY，preedit 不发送。
struct TerminalInputHandler {
    view: gpui_kit::WeakEntity<TerminalView>,
    origin: Arc<Mutex<Bounds<Pixels>>>,
    ime: Arc<Mutex<ImeState>>,
    cursor: (usize, usize),
    cell_width: Pixels,
    line_height: Pixels,
    bracketed_paste: bool,
}

impl TerminalInputHandler {
    fn send(&self, bytes: &[u8], app: &mut App) {
        let bytes = bytes.to_vec();
        let _ = self.view.update(app, |view, cx| {
            view.write_local_bytes(&bytes, cx);
        });
    }

    fn caret_bounds(&self) -> Bounds<Pixels> {
        let origin = self.origin.lock().map(|b| *b).unwrap_or_default();
        let offset = self
            .ime
            .lock()
            .map(|ime| ime.candidate_column_offset())
            .unwrap_or(0);
        let (col, row) = self.cursor;
        Bounds {
            origin: GpuiPoint::new(
                origin.origin.x + self.cell_width * (col + offset) as f32,
                origin.origin.y + self.line_height * row as f32,
            ),
            size: Size {
                width: self.cell_width,
                height: self.line_height,
            },
        }
    }
}

impl InputHandler for TerminalInputHandler {
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut App) -> Option<UTF16Selection> {
        let len = self
            .ime
            .lock()
            .ok()
            .and_then(|ime| ime.marked_text_range().map(|r| r.end))
            .unwrap_or(0);
        Some(UTF16Selection {
            range: len..len,
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        self.ime
            .lock()
            .ok()
            .and_then(|ime| ime.marked_text_range())
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        let text = self
            .ime
            .lock()
            .map(|ime| ime.preedit.clone())
            .unwrap_or_default();
        let units: Vec<u16> = text.encode_utf16().collect();
        let end = range.end.min(units.len());
        let start = range.start.min(end);
        *adjusted_range = Some(start..end);
        Some(String::from_utf16_lossy(&units[start..end]))
    }

    /// 唯一文本插入入口：普通可打印字符、IME 最终上屏（含单字符 ASCII/标点/连续中文）
    /// 都走这里；先清本地 marked 状态，再写入最终 UTF-8 字节。
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        app: &mut App,
    ) {
        let final_text = self
            .ime
            .lock()
            .map(|mut ime| ime.commit(text))
            .unwrap_or_else(|_| text.to_string());
        if !final_text.is_empty() {
            let normalized = normalize_input_text(&final_text);
            self.send(normalized.as_bytes(), app);
        }
    }

    /// 本地 preedit：仅记录 composition 状态用于候选框定位，绝不写入远端 PTY。
    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
        if let Ok(mut ime) = self.ime.lock() {
            ime.set_preedit(new_text, range_utf16);
        }
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {
        if let Ok(mut ime) = self.ime.lock() {
            ime.unmark();
        }
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, app: &mut App) {
        if let Some(text) = item.text() {
            let encoded = encode_paste(&text, self.bracketed_paste);
            self.send(encoded.as_bytes(), app);
        }
    }

    /// 候选框跟随终端光标像素位置。
    fn bounds_for_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.caret_bounds())
    }

    fn character_index_for_point(
        &mut self,
        _: GpuiPoint<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        Some(0)
    }

    fn prefers_ime_for_printable_keys(&mut self, _: &mut Window, _: &mut App) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitDir {
    Horizontal,
    Vertical,
}

/// 一条终端会话对应的 GPUI Entity。
pub struct TerminalView {
    pub(super) window: AnyWindowHandle,
    pub(super) server_id: String,
    pub(super) server_name: String,
    pub(super) server_host: String,
    pub(super) server_port: u32,
    pub(super) server_environment: String,
    pub(super) tab_index: usize,
    pub(super) bridge: CoreBridge,
    handle: Arc<Mutex<Option<PtyStreamHandle>>>,
    pub(super) emulator: TerminalEmulator,
    pub(super) status: String,
    disconnected: bool,
    focus_handle: FocusHandle,
    font_size: Pixels,
    line_height: Pixels,
    cell_width: Pixels,
    origin: Arc<Mutex<Bounds<Pixels>>>,
    ime_state: Arc<Mutex<ImeState>>,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<PtyStreamEvent>>,
    size_tx: tokio::sync::mpsc::UnboundedSender<(usize, usize)>,
    size_rx: Option<tokio::sync::mpsc::UnboundedReceiver<(usize, usize)>>,
    // M6 面板状态
    pub(super) sftp_open: bool,
    pub(super) sftp_dir: String,
    pub(super) sftp_files: Vec<SftpEntry>,
    pub(super) sftp_lite_id: String,
    pub(super) sftp_status: String,
    pub(super) sftp_path_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) sftp_new_folder_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) sftp_rename_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) sftp_selected: Option<String>,
    pub(super) sftp_sort_key: u8,
    pub(super) sftp_sort_asc: bool,
    pub(super) sftp_show_hidden: bool,
    pub(super) sftp_loading: bool,
    pub(super) sftp_error: Option<String>,
    pub(super) sftp_path_editing: bool,
    pub(super) sftp_new_folder_open: bool,
    pub(super) sftp_rename_open: bool,
    pub(super) sftp_rename_target: Option<SftpEntry>,
    pub(super) sftp_delete_target: Option<SftpEntry>,
    pub(super) sftp_delete_count: Option<u64>,
    pub(super) sftp_delete_count_loading: bool,
    pub(super) sftp_upload_conflict: Option<(String, String, String)>,
    pub(super) sftp_upload_queue: Vec<(String, String, String)>,
    pub(super) sftp_uploading: bool,
    pub(super) pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    pub(super) sftp_seq: u64,
    pub(super) sftp_user: String,
    pub(super) search_open: bool,
    pub(super) search_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) search_matches: Vec<SearchMatch>,
    pub(super) search_index: Option<usize>,
    pub(super) snippets_open: bool,
    pub(super) snippets: Vec<Snippet>,
    pub(super) snippets_loaded: bool,
    pub(super) snippet_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) snippet_name_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) snippet_search_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) rename_open: bool,
    pub(super) close_confirm: bool,
    pub(super) rename_input: Option<gpui_kit::Entity<InputState>>,
    demo_mode: bool,
    demo_rx: Option<tokio::sync::mpsc::UnboundedReceiver<DemoStep>>,
    needs_focus: bool,
    // 对齐 MyXterm 的体验扩展
    pub(super) embedded: bool,
    parent: Option<gpui_kit::WeakEntity<TerminalView>>,
    server_view: Option<gpui_kit::Entity<ServerView>>,
    split_dir: Option<SplitDir>,
    split_panes: Vec<gpui_kit::Entity<TerminalView>>,
    pub(super) multi_input: bool,
    pub(super) monitor_open: bool,
    pub(super) monitor: MonitorTracker,
    pub(super) monitor_status: String,
    monitor_alias: String,
    monitor_started: bool,
    monitor_alive: Arc<AtomicBool>,
    monitor_active: Arc<AtomicBool>,
    monitor_rx: Option<tokio::sync::mpsc::UnboundedReceiver<()>>,
    connection_state: String,
    pub(super) reconnect_attempts: u32,
    pub(super) manual_close: bool,
    inputs_bound: bool,
}

impl TerminalView {
    pub fn new(
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
        bridge: CoreBridge,
        server_id: String,
        server_name: String,
        server_host: String,
        server_port: u32,
        tab_index: usize,
    ) -> Self {
        Self::new_full(window, cx, bridge, server_id, server_name, server_host, server_port, tab_index, false, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_full(
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
        bridge: CoreBridge,
        server_id: String,
        server_name: String,
        server_host: String,
        server_port: u32,
        tab_index: usize,
        embedded: bool,
        parent: Option<gpui_kit::WeakEntity<TerminalView>>,
        server_view: Option<gpui_kit::Entity<ServerView>>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let prefs = super::theme::load_prefs(bridge.core().app_dir());
        let term_font = prefs.terminal_font_size.clamp(10.0, 24.0);
        let (size_tx, size_rx) = tokio::sync::mpsc::unbounded_channel();
        let sftp_lite_id = format!("lite-sftp-{}", server_id);
        let monitor_alias = format!("lite-monitor-{}", server_id);
        let make_input = |_placeholder: &'static str| -> Option<gpui_kit::Entity<InputState>> {
            None
        };
        let mut view = Self {
            window,
            server_id,
            server_name,
            server_host,
            server_port,
            server_environment: String::new(),
            tab_index,
            bridge,
            handle: Arc::new(Mutex::new(None)),
            emulator: TerminalEmulator::new(DEFAULT_ROWS, DEFAULT_COLS),
            status: "正在连接 SSH PTY…".to_string(),
            disconnected: false,
            focus_handle: focus_handle.clone(),
            font_size: px(term_font),
            line_height: px(term_font * 20.0 / TERMINAL_FONT_SIZE),
            cell_width: px(term_font * TERMINAL_CELL_WIDTH / TERMINAL_FONT_SIZE),
            origin: Arc::new(Mutex::new(Bounds::default())),
            ime_state: Arc::new(Mutex::new(ImeState::new())),
            event_rx: None,
            size_tx,
            size_rx: Some(size_rx),
            sftp_open: false,
            sftp_dir: "~".to_string(),
            sftp_files: Vec::new(),
            sftp_lite_id,
            sftp_status: "SFTP 未连接".to_string(),
            sftp_path_input: make_input("输入远端路径，如 /var/www"),
            sftp_new_folder_input: None,
            sftp_rename_input: None,
            sftp_selected: None,
            sftp_sort_key: 0,
            sftp_sort_asc: true,
            sftp_show_hidden: false,
            sftp_loading: false,
            sftp_error: None,
            sftp_path_editing: false,
            sftp_new_folder_open: false,
            sftp_rename_open: false,
            sftp_rename_target: None,
            sftp_delete_target: None,
            sftp_delete_count: None,
            sftp_delete_count_loading: false,
            sftp_upload_conflict: None,
            sftp_upload_queue: Vec::new(),
            sftp_uploading: false,
            pending_inputs: Vec::new(),
            sftp_seq: 0,
            sftp_user: String::new(),
            search_open: false,
            search_input: make_input("搜索回滚内容…"),
            search_matches: Vec::new(),
            search_index: None,
            snippets_open: false,
            snippets: Vec::new(),
            snippets_loaded: false,
            snippet_input: make_input("自定义命令片段"),
            snippet_name_input: make_input("片段名称"),
            snippet_search_input: make_input("搜索片段…"),
            rename_open: false,
            close_confirm: false,
            rename_input: make_input("终端标签名称"),
            demo_mode: std::env::var("SUPERTOOL_LITE_M2_DEMO").is_ok()
                || std::env::var("SUPERTOOL_LITE_M6_DEMO").is_ok(),
            demo_rx: None,
            needs_focus: !embedded,
            embedded,
            parent,
            server_view,
            split_dir: None,
            split_panes: Vec::new(),
            multi_input: false,
            monitor_open: false,
            monitor: MonitorTracker::default(),
            monitor_status: String::new(),
            monitor_alias,
            monitor_started: false,
            monitor_alive: Arc::new(AtomicBool::new(true)),
            monitor_active: Arc::new(AtomicBool::new(false)),
            monitor_rx: None,
            connection_state: "connecting".to_string(),
            reconnect_attempts: 0,
            manual_close: false,
            inputs_bound: false,
        };
        view.connect(cx);
        // 尺寸变更任务：canvas prepaint 发送新行列，下一帧统一应用，避免 prepaint 重入
        let handle = cx.entity().clone();
        App::spawn(cx, async move |app| {
            let rx = app.update(|cx| handle.update(cx, |this, _| this.size_rx.take()));
            let Some(mut rx) = rx else { return };
            while let Some((rows, cols)) = rx.recv().await {
                if rows == 0 || cols == 0 {
                    break;
                }
                app.update(|cx| {
                    let _ = handle.update(cx, |view, cx| view.apply_size(rows, cols, cx));
                });
            }
        })
        .detach();
        // 首次渲染后在下一帧聚焦终端，避免创建阶段窗口/焦点树尚未就绪。
        view
    }

    pub fn connect(&mut self, cx: &mut Context<Self>) {
        self.disconnected = false;
        self.manual_close = false;
        self.status = "正在连接 SSH PTY…".to_string();
        self.report_connection_state("connecting", cx);
        cx.notify();
        let (ev_tx, ev_rx) = tokio::sync::mpsc::unbounded_channel();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let sid = self.server_id.clone();
        let rows = self.emulator.rows() as u32;
        let cols = self.emulator.cols() as u32;

        bridge.request(
            cx,
            move |core| async move {
                let cfg = tokio::task::spawn_blocking(move || core.ssh_stream_config(&sid))
                    .await
                    .map_err(|e| format!("读取服务器配置失败: {}", e))??;
                let mut cfg = cfg;
                cfg.rows = rows;
                cfg.cols = cols;
                tokio::task::spawn_blocking(move || {
                    spawn_pty_stream(cfg, move |ev| {
                        let _ = ev_tx.send(ev);
                    })
                })
                .await
                .map_err(|e| format!("启动 PTY 失败: {}", e))?
            },
            move |result, app| {
                handle.update(app, |view, cx| match result {
                    Ok(pty) => {
                        *view.handle.lock().unwrap_or_else(|e| e.into_inner()) = Some(pty);
                        view.event_rx = Some(ev_rx);
                        view.reconnect_attempts = 0;
                        view.status = format!("已连接 {} · UTF-8 / 事件驱动 PTY", view.server_name);
                        view.report_connection_state("online", cx);
                        cx.notify();
                        view.spawn_reader(cx);
                        if view.demo_mode {
                            view.start_demo(cx);
                        }
                    }
                    Err(e) => {
                        view.status = format!("连接失败: {}", e);
                        view.report_connection_state("disconnected", cx);
                        cx.notify();
                    }
                });
            },
        );
    }

    fn spawn_reader(&mut self, cx: &mut Context<Self>) {
        let Some(mut rx) = self.event_rx.take() else { return };
        let handle = cx.entity().clone();
        App::spawn(cx, async move |app| {
            while let Some(first) = rx.recv().await {
                let mut batch = vec![first];
                // 攒批：一次 GPUI notify 处理多块 PTY 字节，防事件风暴
                while batch.len() < 128 {
                    match rx.try_recv() {
                        Ok(ev) => batch.push(ev),
                        Err(_) => break,
                    }
                }
                app.update(|cx| {
                    let _ = handle.update(cx, |view, cx| view.on_pty_batch(batch, cx));
                });
            }
        })
        .detach();
    }

    fn on_pty_batch(&mut self, batch: Vec<PtyStreamEvent>, cx: &mut Context<Self>) {
        for ev in batch {
            match ev {
                PtyStreamEvent::Data(bytes) => self.emulator.feed(&bytes),
                PtyStreamEvent::Closed(reason) => {
                    self.disconnected = true;
                    *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    self.report_connection_state("disconnected", cx);
                    if !self.manual_close && self.reconnect_attempts < 2 {
                        self.reconnect_attempts += 1;
                        let attempt = self.reconnect_attempts;
                        let delay_ms = 1500 * attempt as u64;
                        self.status = format!(
                            "已断开：{} · {} 秒后自动重连 ({}/2)",
                            reason,
                            delay_ms as f64 / 1000.0,
                            attempt
                        );
                        self.schedule_reconnect(delay_ms, cx);
                    } else {
                        self.status = format!("已断开：{} · 点击「重连」恢复", reason);
                    }
                }
            }
        }
        // alacritty 可能要求向 PTY 写回响应（如 OSC/DSR）
        for event in self.emulator.drain_events() {
            if let TermEvent::PtyWrite(text) = event {
                self.send_bytes(text.as_bytes());
            }
        }
        cx.notify();
    }

    pub(super) fn send_bytes(&self, bytes: &[u8]) {
        if let Ok(guard) = self.handle.lock()
            && let Some(handle) = guard.as_ref()
            && let Err(e) = handle.write(bytes)
        {
            eprintln!("[desktop-gpui] PTY 写入失败: {}", e);
        }
    }

    fn key_mode(&self) -> KeyMode {
        let mode = self.emulator.mode();
        KeyMode {
            application_cursor: mode.contains(alacritty_terminal::term::TermMode::APP_CURSOR),
            application_keypad: mode.contains(alacritty_terminal::term::TermMode::APP_KEYPAD),
            bracketed_paste: mode.contains(alacritty_terminal::term::TermMode::BRACKETED_PASTE),
        }
    }

    fn apply_size(&mut self, rows: usize, cols: usize, cx: &mut Context<Self>) {
        if rows == self.emulator.rows() && cols == self.emulator.cols() {
            return;
        }
        self.emulator.resize(rows, cols);
        if let Ok(guard) = self.handle.lock()
            && let Some(handle) = guard.as_ref()
            && let Err(e) = handle.resize(rows as u32, cols as u32)
        {
            self.status = format!("调整 PTY 尺寸失败: {}", e);
        }
        cx.notify();
    }

    /// 仅用于本机验收的脚本化演示（需设置 `SUPERTOOL_LITE_M2_DEMO`）。
    /// 模拟真实按键字节流、中文 IME 最终上屏与窗口尺寸变化，不触碰生产服务器。
    fn start_demo(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.demo_rx = Some(rx);
        std::thread::Builder::new()
            .name("supertool-lite-m2-demo".into())
            .spawn(move || {
                use std::time::Duration;
                let mut steps: Vec<(u64, DemoStep)> = vec![];
                if let Ok(m6) = std::env::var("SUPERTOOL_LITE_M6_DEMO") {
                    match m6.as_str() {
                        "sftp" => steps = vec![
                            (1200, DemoStep::OpenSftp),
                            (2000, DemoStep::SftpDownload("/tmp/gpui-m6-sftp-demo.txt".into(), "gpui-m6-sftp-demo.txt".into())),
                        ],
                        "search" => steps = vec![
                            (600, DemoStep::Type("ls --color\r".into())),
                            (800, DemoStep::Type("echo GPUI_SEARCH_DEMO 中文搜索\r".into())),
                            (800, DemoStep::OpenSearch("GPUI".into())),
                        ],
                        "snippets" => steps = vec![(1500, DemoStep::OpenSnippets)],
                        "snippets-fill" => steps = vec![
                            (1200, DemoStep::OpenSnippets),
                            (1000, DemoStep::FillSnippet("ls -la".into())),
                        ],
                        _ => {}
                    }
                } else {
                    steps = vec![
                        (600, DemoStep::Type("ls --color\r".into())),
                        (1200, DemoStep::Type("printf '\\033[31mRED\\033[32mGREEN\\033[36mCYAN\\033[0m\\r\\n'\r".into())),
                        (1200, DemoStep::Type("vim --clean /tmp/gpui-m2-demo.txt\r".into())),
                        (1800, DemoStep::Type("\x1b:q!\r".into())),
                        (1200, DemoStep::ImeCommit("中文输入法上屏测试 GPUI".into())),
                        (600, DemoStep::Type("\r".into())),
                        (800, DemoStep::Type("echo 中文上屏验证\r".into())),
                        (800, DemoStep::Type("top -b -n 1 | head -18\r".into())),
                        (1500, DemoStep::Resize { rows: 24, cols: 90 }),
                        (1000, DemoStep::Resize { rows: 36, cols: 110 }),
                    ];
                }
                for (delay, step) in steps {
                    std::thread::sleep(Duration::from_millis(delay));
                    if tx.send(step).is_err() {
                        break;
                    }
                }
            })
            .ok();
        let handle = cx.entity().clone();
        App::spawn(cx, async move |app| {
            let rx = app.update(|cx| handle.update(cx, |view, _| view.demo_rx.take()));
            let Some(mut rx) = rx else { return };
            while let Some(step) = rx.recv().await {
                app.update(|cx| {
                    let _ = handle.update(cx, |view, cx| {
                        match step {
                            DemoStep::Type(s) => view.send_bytes(s.as_bytes()),
                            DemoStep::ImeCommit(s) => view.simulate_ime_commit(&s),
                            DemoStep::Resize { rows, cols } => view.apply_size(rows, cols, cx),
                            DemoStep::OpenSftp => view.toggle_sftp(cx),
                            DemoStep::SftpDownload(p, n) => view.sftp_download(p, n, cx),
                            DemoStep::OpenSearch(q) => {
                                view.toggle_search(cx);
                                view.set_search_query(&q, cx);
                            }
                            DemoStep::OpenSnippets => view.toggle_snippets(cx),
                            DemoStep::FillSnippet(cmd) => view.send_command(&cmd, cx),
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// 请求下一帧把键盘焦点交还终端（打开标签/关闭面板/点击片段后使用）。
    pub fn request_focus(&mut self, cx: &mut Context<Self>) {
        self.needs_focus = true;
        cx.notify();
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let encoded = encode_paste(&text, self.key_mode().bracketed_paste);
            self.write_local_bytes(encoded.as_bytes(), cx);
        }
    }

    /// 终端键盘分发：只处理物理序列（Enter/Backspace/方向键/Ctrl 组合/F 键/
    /// 粘贴快捷键），普通可打印文本继续交给平台 InputHandler::replace_text_in_range，
    /// 这样键盘布局、死键和中文 IME 都走同一条文本路径（参考 MyXterm `keys::route`）。
    fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let ctrl = k.modifiers.control;
        let shift = k.modifiers.shift;
        let platform = k.modifiers.platform;
        let paste = (ctrl && shift && k.key.eq_ignore_ascii_case("v"))
            || (shift && k.key.eq_ignore_ascii_case("insert"))
            || (platform && k.key.eq_ignore_ascii_case("v"));
        if paste {
            self.paste_clipboard(cx);
            cx.stop_propagation();
            return;
        }
        // SFTP 文件坞快捷键：F5 刷新；Ctrl+L 编辑路径（与工具栏提示一致）
        if self.sftp_open {
            if k.key.eq_ignore_ascii_case("f5") {
                self.sftp_list(cx);
                cx.stop_propagation();
                return;
            }
            if ctrl && !shift && !platform && k.key.eq_ignore_ascii_case("l") {
                self.sftp_begin_path_edit(window, cx);
                cx.stop_propagation();
                return;
            }
        }
        // 对齐 MyXterm 的全局快捷键
        if ctrl && shift {
            let key = k.key.to_lowercase();
            match key.as_str() {
                "f" => { self.toggle_search(cx); cx.stop_propagation(); return; }
                "d" => { self.split(SplitDir::Horizontal, cx); cx.stop_propagation(); return; }
                "e" => { self.split(SplitDir::Vertical, cx); cx.stop_propagation(); return; }
                "i" => { self.toggle_multi_input(cx); cx.stop_propagation(); return; }
                "m" => { self.toggle_monitor(cx); cx.stop_propagation(); return; }
                "s" => { self.toggle_snippets(cx); cx.stop_propagation(); return; }
                "c" => { self.copy_screen(cx); cx.stop_propagation(); return; }
                "l" => { self.clear_screen(cx); cx.stop_propagation(); return; }
                _ => {}
            }
        }
        if classify_key(k) != KeyRoute::PtySequence {
            return;
        }
        let mode = self.key_mode();
        if let Some(seq) = encode_keystroke(k, mode) {
            self.write_local_bytes(seq.as_bytes(), cx);
            cx.stop_propagation();
        } else {
            // 例如未知修饰键组合：仍需阻止默认快捷键处理
            cx.stop_propagation();
        }
    }

    pub fn close_session(&mut self) {
        self.manual_close = true;
        self.monitor_alive.store(false, Ordering::Relaxed);
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(mut handle) = guard.take() {
                handle.close();
            }
        }
        self.status = "会话已关闭".to_string();
    }

    pub fn close_session_with_state(&mut self, cx: &mut Context<Self>) {
        self.close_session();
        if !self.embedded {
            self.report_connection_state("disconnected", cx);
        }
        cx.notify();
    }

    pub fn close_all_sessions(&mut self, cx: &mut Context<Self>) {
        let panes = self.split_panes.clone();
        for child in panes {
            child.update(cx, |c, cx| {
                c.monitor_alive.store(false, Ordering::Relaxed);
                c.close_session();
                cx.notify();
            });
        }
        self.split_panes.clear();
        self.split_dir = None;
        self.monitor_active.store(false, Ordering::Relaxed);
        self.close_session_with_state(cx);
    }

    /// 供无头测试/人工复测模拟 IME 最终上屏（等价于 InputHandler::replace_text_in_range）。
    pub fn simulate_ime_commit(&mut self, text: &str) {
        if !text.is_empty() {
            self.send_bytes(text.as_bytes());
        }
    }

    fn report_connection_state(&mut self, state: &str, cx: &mut Context<Self>) {
        self.connection_state = state.to_string();
        if let Some(sv) = self.server_view.clone() {
            let sid = self.server_id.clone();
            let st = state.to_string();
            sv.update(cx, |view, cx| view.on_terminal_state(&sid, &st, cx));
        }
    }

    fn schedule_reconnect(&mut self, delay_ms: u64, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        bridge.tokio_handle().spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let _ = tx.send(());
        });
        cx.spawn(async move |_this, app| {
            let _ = rx.await;
            let _ = handle.update(app, |view, cx| {
                if view.disconnected && !view.manual_close {
                    view.connect(cx);
                }
            });
        })
        .detach();
    }

    /// 本地写入 + 多输入模式时向同组分屏的所有窗格广播。
    pub(super) fn write_local_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.send_bytes(bytes);
        if !self.multi_input {
            return;
        }
        if let Some(parent) = self.parent.as_ref().and_then(|p| p.upgrade()) {
            let me = cx.entity().entity_id();
            parent.update(cx, |p, cx| p.broadcast_except(me, bytes, cx));
        } else if !self.embedded {
            let panes = self.split_panes.clone();
            for child in panes {
                child.update(cx, |c, _| c.send_bytes(bytes));
            }
        }
    }

    fn broadcast_except(&mut self, sender: gpui_kit::EntityId, bytes: &[u8], cx: &mut Context<Self>) {
        if !self.multi_input {
            return;
        }
        if cx.entity().entity_id() != sender {
            self.send_bytes(bytes);
        }
        let panes = self.split_panes.clone();
        for child in panes {
            if child.entity_id() != sender {
                child.update(cx, |c, _| c.send_bytes(bytes));
            }
        }
    }

    pub fn split(&mut self, dir: SplitDir, cx: &mut Context<Self>) {
        if self.embedded {
            if let Some(parent) = self.parent.as_ref().and_then(|p| p.upgrade()) {
                parent.update(cx, |p, cx| p.split(dir, cx));
            }
            return;
        }
        if self.split_panes.len() >= 2 {
            self.status = "最多支持 3 个分屏窗格".to_string();
            cx.notify();
            return;
        }
        self.split_dir = Some(dir);
        let window = self.window;
        let bridge = self.bridge.clone();
        let server_id = self.server_id.clone();
        let server_name = self.server_name.clone();
        let server_host = self.server_host.clone();
        let server_port = self.server_port;
        let tab_index = self.tab_index;
        let server_view = self.server_view.clone();
        let parent = cx.entity().downgrade();
        let multi = self.multi_input;
        let child = cx.new(|cx| {
            TerminalView::new_full(
                window,
                cx,
                bridge,
                server_id,
                server_name,
                server_host,
                server_port,
                tab_index,
                true,
                Some(parent),
                server_view,
            )
        });
        child.update(cx, |c, _| c.multi_input = multi);
        self.split_panes.push(child);
        self.status = format!("已分屏（{} 个窗格）", self.split_panes.len() + 1);
        cx.notify();
    }

    pub fn close_pane_by_id(&mut self, id: gpui_kit::EntityId, cx: &mut Context<Self>) {
        if let Some(pos) = self.split_panes.iter().position(|c| c.entity_id() == id) {
            let child = self.split_panes.remove(pos);
            child.update(cx, |c, cx| {
                c.monitor_alive.store(false, Ordering::Relaxed);
                c.close_session();
                cx.notify();
            });
            if self.split_panes.is_empty() {
                self.split_dir = None;
            }
            cx.notify();
        }
    }

    pub(super) fn toggle_multi_input(&mut self, cx: &mut Context<Self>) {
        if self.embedded {
            if let Some(parent) = self.parent.as_ref().and_then(|p| p.upgrade()) {
                parent.update(cx, |p, cx| p.toggle_multi_input(cx));
            }
            return;
        }
        self.multi_input = !self.multi_input;
        let multi = self.multi_input;
        let panes = self.split_panes.clone();
        for child in panes {
            child.update(cx, |c, _| c.multi_input = multi);
        }
        self.status = if multi { "多输入已开启".into() } else { "多输入已关闭".into() };
        self.request_focus(cx);
        cx.notify();
    }

    pub fn toggle_monitor(&mut self, cx: &mut Context<Self>) {
        if self.embedded {
            if let Some(parent) = self.parent.as_ref().and_then(|p| p.upgrade()) {
                parent.update(cx, |p, cx| p.toggle_monitor(cx));
            }
            return;
        }
        self.monitor_open = !self.monitor_open;
        self.monitor_active.store(self.monitor_open, Ordering::Relaxed);
        if self.monitor_open {
            if !self.monitor_started {
                self.start_monitor_poll(cx);
            }
            self.fetch_monitor(cx);
        }
        self.request_focus(cx);
        cx.notify();
    }

    fn start_monitor_poll(&mut self, cx: &mut Context<Self>) {
        self.monitor_started = true;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.monitor_rx = Some(rx);
        let alive = self.monitor_alive.clone();
        let active = self.monitor_active.clone();
        self.bridge.tokio_handle().spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                if !alive.load(Ordering::Relaxed) {
                    break;
                }
                if active.load(Ordering::Relaxed) && tx.send(()).is_err() {
                    break;
                }
            }
        });
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            let rx = app.update(|cx| handle.update(cx, |v, _| v.monitor_rx.take()));
            let Some(mut rx) = rx else { return };
            while rx.recv().await.is_some() {
                let _ = handle.update(app, |v, cx| {
                    if v.monitor_open {
                        v.fetch_monitor(cx);
                    }
                });
            }
        })
        .detach();
    }

    fn fetch_monitor(&mut self, cx: &mut Context<Self>) {
        if !self.monitor_open {
            return;
        }
        let alias = self.monitor_alias.clone();
        let sid = self.server_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        if self.monitor.snapshot.has_values() {
            self.monitor_status = "正在采样…".into();
        } else {
            self.monitor_status = "正在连接并采集主机指标…".into();
        }
        cx.notify();
        bridge.request(
            cx,
            move |core| async move {
                core.exec_ssh_command_with_alias(&alias, &sid, super::monitor::MONITOR_COMMAND).await
            },
            move |res, app| {
                handle.update(app, |view, cx| {
                    if !view.monitor_open {
                        return;
                    }
                    match res {
                        Ok(v) => {
                            let output = v.get("output").and_then(|x| x.as_str()).unwrap_or("");
                            let truncated = v.get("truncated").and_then(|x| x.as_bool()).unwrap_or(false);
                            let success = v.get("success").and_then(|x| x.as_bool()).unwrap_or(false);
                            let err = v.get("errorOutput").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                            let parsed = view.monitor.apply(output);
                            if parsed {
                                let now = chrono::Local::now().format("%H:%M:%S").to_string();
                                if truncated {
                                    view.monitor_status = "采样输出被截断，指标可能不完整".into();
                                } else if !success && !err.is_empty() {
                                    view.monitor_status = format!("采样部分失败（{}）· {}", now, err.lines().next().unwrap_or(""));
                                } else {
                                    view.monitor_status = format!("最近采样 {}", now);
                                }
                            } else {
                                view.monitor_status = view.monitor.snapshot.error.clone().unwrap_or_else(|| "无法解析主机监视输出".into());
                            }
                        }
                        Err(e) => {
                            view.monitor.set_error(e.clone());
                            view.monitor_status = format!("监视失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub(super) fn copy_screen(&mut self, cx: &mut Context<Self>) {
        let text = self.emulator.snapshot().rows.iter().map(|r| r.text.trim_end().to_string()).collect::<Vec<_>>().join("\n");
        let text = text.trim_end().to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.status = "已复制当前屏幕内容".into();
        cx.notify();
    }

    pub(super) fn copy_all(&mut self, cx: &mut Context<Self>) {
        let text = self.emulator.all_lines().join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.status = "已复制全部回滚内容".into();
        cx.notify();
    }

    pub(super) fn clear_screen(&mut self, cx: &mut Context<Self>) {
        self.send_bytes(b"\x0c");
        self.status = "已发送清屏".into();
        cx.notify();
    }

    pub(super) fn close_self_pane(&mut self, cx: &mut Context<Self>) {
        if self.embedded {
            if let Some(parent) = self.parent.as_ref().and_then(|p| p.upgrade()) {
                let me = cx.entity().entity_id();
                parent.update(cx, |p, cx| p.close_pane_by_id(me, cx));
            }
        } else {
            self.close_session_with_state(cx);
        }
    }

    /// 构造当前可见区每行的 styled snapshot，避免 paint 闭包持有 Entity 引用。
    fn snapshot_rows(&self) -> Vec<StyledRow> {
        self.emulator.snapshot().rows
    }
}

impl TerminalView {
    fn pane_chrome(
        id: &str,
        title: String,
        env: &str,
        content: gpui_kit::AnyElement,
        close_button: Button,
        active: bool,
    ) -> gpui_kit::AnyElement {
        let has_env = !super::server_state::env_label(env).is_empty();
        v_flex()
            .id(ElementId::Name(format!("term-pane-{}", id).into()))
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .h_full()
            .overflow_hidden()
            .bg(mx::c(mx::color::TERMINAL))
            .border_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(
                h_flex()
                    .id(ElementId::Name(format!("term-pane-header-{}", id).into()))
                    .w_full()
                    .h(px(mx::size::IDENTITY_STRIP))
                    .flex_shrink_0()
                    .px(px(8.))
                    .gap(px(6.))
                    .items_center()
                    .justify_between()
                    .bg(mx::c(if active {
                        mx::color::RAISED
                    } else {
                        mx::color::APP
                    }))
                    .border_b_1()
                    .border_color(mx::c(mx::color::SEPARATOR))
                    .relative()
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right(px(0.))
                                .h(px(2.))
                                .bg(mx::c(mx::color::ACCENT)),
                        )
                    })
                    .child(
                        h_flex().gap(px(6.)).items_center().min_w(px(0.))
                            .when(has_env, |h| h.child(mx::env_plate(env, true)))
                            .child(
                                Label::new(title)
                                    .text_size(px(12.))
                                    .font_family(mx::MONO_FONT)
                                    .text_color(mx::c(if active {
                                        mx::color::TEXT
                                    } else {
                                        mx::color::TEXT_TERTIARY
                                    }))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis(),
                            ),
                    )
                    .child(
                        h_flex().gap(px(4.)).items_center()
                            .child(
                                Label::new("PTY")
                                    .text_size(px(10.))
                                    .font_family(mx::MONO_FONT)
                                    .text_color(mx::c(mx::color::TEXT_TERTIARY)),
                            )
                            .child(close_button),
                    ),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("term-pane-body-{}", id).into()))
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .w_full()
                    .overflow_hidden()
                    .child(content),
            )
            .into_any_element()
    }

    fn render_split_area(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let me = cx.entity().clone();
        let self_title = format!("会话 1 · {}@{}", self.server_name, self.server_host);
        let h_self_close = me.clone();
        let self_close = Button::new("term-pane-close-self")
            .custom(mx::ghost_variant(cx))
            .xsmall()
            .w(px(18.))
            .h(px(18.))
            .p_0()
            .child(ui_icon("x", 11.))
            .on_click(move |_, window, app| {
                let _ = h_self_close.update(app, |v, cx| v.request_close_active(window, cx));
            });
        let self_pane = Self::pane_chrome(
            "self",
            self_title,
            &self.server_environment,
            self.render_grid(cx),
            self_close,
            self.split_panes.is_empty(),
        );
        if self.split_panes.is_empty() {
            return div()
                .id("term-split-single")
                .size_full()
                .child(self_pane)
                .into_any_element();
        }
        let mut panes: Vec<gpui_kit::AnyElement> = vec![self_pane];
        for (i, child) in self.split_panes.iter().enumerate() {
            let (name, host, env) = {
                let c = child.read(cx);
                (c.server_name.clone(), c.server_host.clone(), c.server_environment.clone())
            };
            let title = format!("会话 {} · {}@{}", i + 2, name, host);
            let h = me.clone();
            let cid = child.entity_id();
            let close = Button::new(ElementId::Name(format!("term-pane-close-{}", i).into()))
                .custom(mx::ghost_variant(cx))
                .xsmall()
                .w(px(18.))
                .h(px(18.))
                .p_0()
                .child(ui_icon("x", 11.))
                .on_click(move |_, _, app| {
                    let _ = h.update(app, |v, cx| v.close_pane_by_id(cid, cx));
                });
            panes.push(Self::pane_chrome(
                &format!("child-{}", i),
                title,
                &env,
                child.clone().into_any_element(),
                close,
                false,
            ));
        }
        let dir = self.split_dir.unwrap_or(SplitDir::Horizontal);
        if dir == SplitDir::Horizontal {
            h_flex()
                .id("term-split-h")
                .w_full()
                .h_full()
                .gap(px(2.))
                .bg(mx::c(mx::color::SEPARATOR))
                .items_stretch()
                .children(panes)
                .into_any_element()
        } else {
            v_flex()
                .id("term-split-v")
                .w_full()
                .h_full()
                .gap(px(2.))
                .bg(mx::c(mx::color::SEPARATOR))
                .children(panes)
                .into_any_element()
        }
    }

    fn render_monitor_panel(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let snap = &self.monitor.snapshot;
        let mut col = v_flex()
            .id("term-monitor-panel")
            .w(px(286.))
            .h_full()
            .flex_shrink_0()
            .gap(px(10.))
            .p(px(10.))
            .border_l_1()
            .border_color(border_c())
            .bg(card_bg())
            .overflow_y_scrollbar()
            .child(
                h_flex().w_full().justify_between().items_center()
                    .child(
                        h_flex().gap(px(6.)).items_center()
                            .child(ui_icon("monitor", 14.).text_color(primary_c()))
                            .child(Label::new("主机监视").text_size(px(13.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(text_c())),
                    )
                    .child(
                        Button::new("monitor-close-btn").custom(mx::ghost_variant(cx)).xsmall().w(px(22.)).h(px(22.)).p_0()
                            .child(ui_icon("x", 12.).text_color(muted_c()))
                            .on_click(cx.listener(|v, _, _, cx| v.toggle_monitor(cx))),
                    ),
            )
            .child(
                Label::new(format!("{}@{}", self.server_name, self.server_host))
                    .text_size(px(10.))
                    .text_color(muted_c())
                    .id("monitor-host-label"),
            );

        if let Some(err) = &snap.error {
            col = col.child(
                v_flex().w_full().gap(px(3.)).p(px(8.)).rounded(px(6.))
                    .border_1().border_color(tinted(mx::color::ERROR, 0.45)).bg(tinted(mx::color::ERROR, 0.08))
                    .child(Label::new("监视数据不可用").text_size(px(11.)).text_color(mx::c(mx::color::ERROR)))
                    .child(Label::new(err.clone()).text_size(px(10.)).text_color(muted_c())),
            );
        }

        if snap.has_values() {
            let cpu = snap.cpu_percent;
            let mem_pct = snap.mem_percent();
            let cpu_hex: u32 = mx::color::ACCENT;
            let mut cpu_card = v_flex()
                .id("monitor-cpu-card")
                .w_full().gap(px(4.)).p(px(8.)).rounded(px(6.))
                .border_1().border_color(border_c()).bg(mx::c(mx::color::LOCAL).opacity(0.12))
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(Label::new("CPU").text_size(px(11.)).text_color(muted_c()))
                        .child(Label::new(match snap.cpu_percent {
                            Some(v) => format!("{:.0}%", v),
                            None => "采样中…".to_string(),
                        }).text_size(px(15.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).text_color(mx::c(cpu_hex)).id("monitor-cpu-value")),
                );
            if let Some(v) = cpu {
                cpu_card = cpu_card.child(Progress::new("monitor-cpu-progress").value(v).color(mx::c(mx::color::ACCENT)).h(px(4.)));
            }
            cpu_card = cpu_card.child(
                h_flex()
                    .id("monitor-cpu-history")
                    .w_full().h(px(26.)).items_end().gap(px(1.))
                    .children(self.monitor.history.iter().map(|p| {
                        let h = p.map(|v| 3.0 + v.clamp(0.0, 100.0) / 100.0 * 22.0).unwrap_or(2.0);
                        let bg = p.map(|_| mx::c(cpu_hex)).unwrap_or_else(|| tinted(mx::color::TEXT_TERTIARY, 0.4));
                        div().w(px(3.)).h(px(h)).rounded_t(px(1.)).bg(bg).into_any_element()
                    })),
            );
            col = col.child(cpu_card);

            // 内存 / Swap
            let mem_used = snap.mem_used.unwrap_or(0) as f64;
            let mem_total = snap.mem_total.unwrap_or(0) as f64;
            let mut mem_card = v_flex()
                .id("monitor-mem-card")
                .w_full().gap(px(4.)).p(px(8.)).rounded(px(6.))
                .border_1().border_color(border_c()).bg(mx::c(mx::color::LOCAL).opacity(0.12))
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(Label::new("内存").text_size(px(11.)).text_color(muted_c()))
                        .child(Label::new(format!("{:.0}% · {} / {}", mem_pct.unwrap_or(0.0), format_bytes(mem_used), format_bytes(mem_total)))
                            .text_size(px(11.)).text_color(text_c()).id("monitor-mem-value")),
                );
            if let Some(v) = mem_pct {
                mem_card = mem_card.child(Progress::new("monitor-mem-progress").value(v).color(mx::c(mx::color::ACCENT)).h(px(4.)));
            }
            let swap_pct = if snap.swap_total > 0 { snap.swap_used as f32 / snap.swap_total as f32 * 100.0 } else { 0.0 };
            mem_card = mem_card.child(
                h_flex().w_full().justify_between().items_center()
                    .child(Label::new("Swap").text_size(px(10.)).text_color(muted_c()))
                    .child(Label::new(format!("{:.0}% · {} / {}", swap_pct, format_bytes(snap.swap_used as f64), format_bytes(snap.swap_total as f64)))
                        .text_size(px(10.)).text_color(text_c()).id("monitor-swap-value")),
            );
            if snap.swap_total > 0 {
                mem_card = mem_card.child(Progress::new("monitor-swap-progress").value(swap_pct).color(mx::c(mx::color::WARN)).h(px(3.)));
            }
            col = col.child(mem_card);

            // 网络 / 负载 / 运行时长
            let net_text = match (snap.net_rx_bps, snap.net_tx_bps) {
                (Some(rx), Some(tx)) => format!("↓ {}  ↑ {}", format_rate(rx), format_rate(tx)),
                _ => "采样中…".to_string(),
            };
            let load_text = snap.load.map(|l| format!("{:.2} {:.2} {:.2}", l[0], l[1], l[2])).unwrap_or_else(|| "—".into());
            let up_text = snap.uptime_secs.map(format_uptime).unwrap_or_else(|| "—".into());
            col = col.child(
                v_flex()
                    .id("monitor-net-card")
                    .w_full().gap(px(4.)).p(px(8.)).rounded(px(6.))
                    .border_1().border_color(border_c()).bg(mx::c(mx::color::LOCAL).opacity(0.12))
                    .child(
                        h_flex().w_full().justify_between().items_center()
                            .child(Label::new("网络").text_size(px(11.)).text_color(muted_c()))
                            .child(Label::new(net_text).text_size(px(11.)).text_color(mx::c(mx::color::OK)).id("monitor-net-value")),
                    )
                    .child(
                        h_flex().w_full().justify_between().items_center()
                            .child(Label::new("负载").text_size(px(10.)).text_color(muted_c()))
                            .child(Label::new(load_text).text_size(px(10.)).text_color(text_c()).id("monitor-load-value")),
                    )
                    .child(
                        h_flex().w_full().justify_between().items_center()
                            .child(Label::new("运行时长").text_size(px(10.)).text_color(muted_c()))
                            .child(Label::new(up_text).text_size(px(10.)).text_color(text_c()).id("monitor-uptime-value")),
                    ),
            );

            // 磁盘
            if !snap.disks.is_empty() {
                let mut disks = v_flex()
                    .id("monitor-disks-card")
                    .w_full().gap(px(5.)).p(px(8.)).rounded(px(6.))
                    .border_1().border_color(border_c()).bg(mx::c(mx::color::LOCAL).opacity(0.12))
                    .child(Label::new("磁盘").text_size(px(11.)).text_color(muted_c()));
                for d in &snap.disks {
                    let pct_color = if d.percent >= 90 { mx::color::ERROR } else if d.percent >= 75 { mx::color::WARN } else { mx::color::OK };
                    disks = disks.child(
                        v_flex().id(ElementId::Name(format!("monitor-disk-row-{}", d.mount).into())).w_full().gap(px(2.))
                            .child(
                                h_flex().w_full().justify_between().items_center()
                                    .child(Label::new(d.mount.clone()).text_size(px(10.)).text_color(text_c()).overflow_hidden().whitespace_nowrap().text_ellipsis())
                                    .child(Label::new(format!("{}% · {}", d.percent, format_bytes(d.used_kb as f64 * 1024.0)))
                                        .text_size(px(10.)).text_color(mx::c(pct_color))),
                            )
                            .child(Progress::new(ElementId::Name(format!("monitor-disk-{}", d.mount).into())).value(d.percent as f32).color(mx::c(pct_color)).h(px(3.))),
                    );
                }
                col = col.child(disks);
            }

            // 进程
            if !snap.processes.is_empty() {
                let mut ps = v_flex()
                    .id("monitor-proc-card")
                    .w_full().gap(px(3.)).p(px(8.)).rounded(px(6.))
                    .border_1().border_color(border_c()).bg(mx::c(mx::color::LOCAL).opacity(0.12))
                    .child(
                        h_flex().w_full().justify_between()
                            .child(Label::new("进程 TOP").text_size(px(11.)).text_color(muted_c()))
                            .child(Label::new("CPU% / MEM%").text_size(px(9.)).text_color(muted_c())),
                    );
                for p in &snap.processes {
                    ps = ps.child(
                        h_flex().id(ElementId::Name(format!("monitor-proc-row-{}", p.pid).into())).w_full().gap(px(6.)).items_center()
                            .child(Label::new(format!("{}", p.pid)).text_size(px(9.)).text_color(muted_c()).w(px(54.)).whitespace_nowrap().overflow_hidden())
                            .child(Label::new(format!("{:.1}/{:.1}", p.cpu_percent, p.mem_percent)).text_size(px(9.)).text_color(primary_c()).w(px(68.)).whitespace_nowrap().overflow_hidden())
                            .child(Label::new(p.command.clone()).text_size(px(10.)).text_color(text_c()).flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis()),
                    );
                }
                col = col.child(ps);
            }
        } else if snap.error.is_none() {
            col = col.child(
                Label::new("等待首次采样…").text_size(px(11.)).text_color(muted_c()).id("monitor-waiting"),
            );
        }

        col.child(
            Label::new(self.monitor_status.clone())
                .text_size(px(10.))
                .text_color(muted_c())
                .id("monitor-status"),
        )
        .into_any_element()
    }

    /// PROD 环境关闭会话需要确认（避免误关生产会话/全部分屏）。
    fn request_close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if super::server_state::normalize_env(&self.server_environment) == "prod" {
            self.close_confirm = true;
            cx.notify();
            return;
        }
        window.dispatch_action(Box::new(CloseActiveTerminal), cx);
    }

    fn render_close_confirm_modal(&self, this: &gpui_kit::Entity<Self>, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
        let h_cancel = this.clone();
        let h_close = this.clone();
        let h_ok = this.clone();
        let env = super::server_state::env_label(&self.server_environment);
        let target = format!("{}@{} · {}", self.server_name, self.server_host, env);
        mx::modal_overlay(
            "term-close-confirm-overlay",
            mx::modal_card("term-close-confirm-card")
                .w(px(400.))
                .child(mx::modal_header(
                    mx::modal_title("关闭会话？").id("term-close-confirm-title"),
                    mx::modal_close_btn("term-close-confirm-x", cx).on_click(move |_, _, app| {
                        let _ = h_close.update(app, |v, cx| {
                            v.close_confirm = false;
                            cx.notify();
                        });
                    }),
                ))
                .child(
                    v_flex().w_full().px(px(16.)).py(px(14.)).gap(px(8.))
                        .child(Label::new(target).text_size(px(12.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::PROD_TEXT)))
                        .child(
                            Label::new("当前会话连接 PROD 环境。关闭后该会话的终端与全部分屏将终止，且不会自动重连。")
                                .text_size(px(12.))
                                .text_color(mx::c(mx::color::TEXT_SECONDARY)),
                        ),
                )
                .child(mx::modal_footer(
                    h_flex().gap(px(8.)).items_center()
                        .child(mx::secondary_btn("term-close-cancel", cx).label("取消").on_click(move |_, _, app| {
                            let _ = h_cancel.update(app, |v, cx| {
                                v.close_confirm = false;
                                cx.notify();
                            });
                        }))
                        .child(mx::danger_btn("term-close-ok", cx).label("关闭会话").on_click(move |_, window, app| {
                            let _ = h_ok.update(app, |v, cx| {
                                v.close_confirm = false;
                                cx.notify();
                            });
                            window.dispatch_action(Box::new(CloseActiveTerminal), app);
                        })),
                )),
        )
        .into_any_element()
    }

    pub fn has_terminal_modal(&self) -> bool {
        self.close_confirm || self.sftp_delete_target.is_some() || self.sftp_upload_conflict.is_some()
    }

    /// 终端/文件坞弹窗统一由 Shell 根层渲染（整个窗口居中，与服务管理弹窗一致）。
    pub fn render_terminal_modals(&self, this: gpui_kit::Entity<Self>, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
        let mut layers: Vec<gpui_kit::AnyElement> = Vec::new();
        if self.close_confirm {
            layers.push(self.render_close_confirm_modal(&this, cx));
        }
        if self.sftp_delete_target.is_some() {
            layers.push(self.render_sftp_delete_modal(&this, cx));
        }
        if self.sftp_upload_conflict.is_some() {
            layers.push(self.render_sftp_upload_conflict_modal(&this, cx));
        }
        if layers.is_empty() {
            return div().into_any_element();
        }
        let mut layer = div().id("terminal-modal-layer").absolute().top_0().left_0().size_full();
        for l in layers {
            layer = layer.child(l);
        }
        layer.into_any_element()
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let (state_label, state_role) = match self.connection_state.as_str() {
            "online" => ("已连接", mx::color::OK),
            "connecting" => ("连接中", mx::color::WARN),
            _ => ("已断开", mx::color::ERROR),
        };
        let snap = &self.monitor.snapshot;
        let mut metrics: Vec<gpui_kit::AnyElement> = Vec::new();
        if snap.has_values() {
            if let Some(cpu) = snap.cpu_percent {
                metrics.push(Label::new(format!("CPU {:.0}%", cpu)).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::OK)).id("status-cpu").into_any_element());
            }
            if let (Some(used), Some(total)) = (snap.mem_used, snap.mem_total) {
                metrics.push(Label::new(format!("RAM {}", format_bytes(used as f64).replace(' ', ""))).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::ACCENT)).id("status-mem").into_any_element());
                let _ = total;
            }
            if let (Some(rx), Some(tx)) = (snap.net_rx_bps, snap.net_tx_bps) {
                metrics.push(Label::new(format!("↓{} ↑{}", format_rate(rx).replace(' ', ""), format_rate(tx).replace(' ', ""))).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_SECONDARY)).id("status-net").into_any_element());
            }
            if let Some(l) = snap.load {
                metrics.push(Label::new(format!("Load {:.2}", l[0])).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_TERTIARY)).id("status-load").into_any_element());
            }
        }
        let close_self = !self.embedded;
        let _ = cx;
        let has_env = !super::server_state::env_label(&self.server_environment).is_empty();
        h_flex()
            .id("terminal-status-bar")
            .w_full()
            .h(px(mx::size::STATUS_BAR))
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(10.))
            .items_center()
            .bg(mx::c(mx::color::APP))
            .border_t_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .text_size(px(11.))
            .when(has_env, |h| h.child(mx::env_plate(&self.server_environment, true)))
            .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(mx::c(state_role)))
            .child(Label::new(state_label).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(state_role)).id("status-conn"))
            .child(Label::new(format!("{}@{}:{}", self.server_name, self.server_host, self.server_port)).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_SECONDARY)).id("status-host"))
            .when(self.split_panes.len() > 0, |h| {
                h.child(Label::new(format!("分屏 {} 窗格", self.split_panes.len() + 1)).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_TERTIARY)).id("status-split"))
            })
            .when(self.multi_input, |h| {
                h.child(Label::new("多输入 ON").text_size(px(11.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::BROADCAST)).id("status-multi"))
            })
            .children(metrics)
            .child(div().flex_1())
            .when(close_self, |h| {
                h.child(Label::new("Ctrl+Shift+F 搜索 · D 右分屏 · E 下分屏 · I 多输入 · M 监视").text_size(px(10.)).font_family(mx::MONO_FONT).text_color(mx::c(mx::color::TEXT_TERTIARY)))
            })
            .into_any_element()
    }

    fn render_grid(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let snapshot = self.emulator.snapshot();
        let rows = snapshot.rows;
        let cursor = snapshot.cursor;
        let cursor_visible = snapshot.cursor_visible && snapshot.display_offset == 0;
        let highlight = self
            .search_index
            .and_then(|i| self.search_matches.get(i).cloned());
        let focus_handle = self.focus_handle.clone();
        let origin = self.origin.clone();
        let ime_state = self.ime_state.clone();
        let origin_prepaint = origin.clone();
        let key_mode = self.key_mode();
        let cell_width = self.cell_width;
        let line_height = self.line_height;
        let font_size = self.font_size;
        let top_visible = self.emulator.top_visible_line_index();
        let highlight_display = highlight.map(|m| {
            (
                m.line.saturating_sub(top_visible),
                m.col,
                m.len,
            )
        });
        let size_tx = self.size_tx.clone();
        let view_handle = cx.entity().downgrade();

        let grid = div()
            .id("terminal-grid-container")
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                view.handle_key_down(event, window, cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|view, _, window, cx| {
                window.focus(&view.focus_handle, cx);
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener(|view, _, window, cx| {
                window.focus(&view.focus_handle, cx);
                view.paste_clipboard(cx);
            }))
            .on_scroll(cx.listener(|view, event: &gpui_kit::ScrollEvent, _, cx| {
                let delta = match &event.delta {
                    ScrollDelta::Pixels(p) => (p.y / view.line_height) as i32,
                    ScrollDelta::Lines(l) => l.y as i32,
                };
                if delta != 0 {
                    view.emulator.scroll(delta);
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        let new_cols = ((bounds.size.width / cell_width).floor() as usize).max(20);
                        let new_rows = ((bounds.size.height / line_height).floor() as usize).max(5);
                        let _ = size_tx.send((new_rows, new_cols));
                        *origin_prepaint.lock().unwrap_or_else(|e| e.into_inner()) = bounds;
                    },
                    move |bounds, _, window, cx| {
                        let bg = mx::c(mx::color::TERMINAL);
                        window.paint_quad(fill(bounds, bg));

                        let input_mode = key_mode;
                        window.handle_input(
                            &focus_handle,
                            TerminalInputHandler {
                                view: view_handle.clone(),
                                origin: origin.clone(),
                                ime: ime_state.clone(),
                                cursor: cursor.unwrap_or((0, 0)),
                                cell_width,
                                line_height,
                                bracketed_paste: input_mode.bracketed_paste,
                            },
                            cx,
                        );

                        let font = terminal_font();
                        let default_bg = color_to_rgb(Color::Named(NamedColor::Background), false);
                        let focused = focus_handle.is_focused(window);
                        for (row_idx, row) in rows.iter().enumerate() {
                            let origin_y = bounds.origin.y + line_height * row_idx as f32;
                            if origin_y + line_height > bounds.origin.y + bounds.size.height {
                                break;
                            }
                            for run in &row.runs {
                                if run.bg == default_bg {
                                    continue;
                                }
                                let width = cell_width
                                    * run.col_end.saturating_sub(run.col_start) as f32;
                                if width <= px(0.) {
                                    continue;
                                }
                                window.paint_quad(fill(
                                    Bounds {
                                        origin: GpuiPoint::new(
                                            bounds.origin.x + cell_width * run.col_start as f32,
                                            origin_y,
                                        ),
                                        size: Size {
                                            width,
                                            height: line_height,
                                        },
                                    },
                                    rgb_to_hsla(run.bg),
                                ));
                            }
                            if !row.text.is_empty() {
                                paint_styled_row(
                                    row,
                                    &font,
                                    font_size,
                                    bounds.origin.x,
                                    origin_y,
                                    cell_width,
                                    line_height,
                                    window,
                                    cx,
                                );
                            }
                            if let Some((hrow, hcol, hlen)) = highlight_display
                                && hrow == row_idx
                            {
                                window.paint_quad(fill(
                                    Bounds {
                                        origin: GpuiPoint::new(
                                            bounds.origin.x + cell_width * hcol as f32,
                                            origin_y,
                                        ),
                                        size: Size {
                                            width: cell_width * hlen as f32,
                                            height: line_height,
                                        },
                                    },
                                    Rgba { r: 0.91, g: 0.64, b: 0.24, a: 0.35 },
                                ));
                            }
                        }
                        if cursor_visible && let Some((col, row)) = cursor {
                            let origin_y = bounds.origin.y + line_height * row as f32;
                            window.paint_quad(
                                fill(
                                    Bounds {
                                        origin: GpuiPoint::new(
                                            bounds.origin.x + cell_width * col as f32,
                                            origin_y,
                                        ),
                                        size: Size {
                                            width: cell_width,
                                            height: line_height,
                                        },
                                    },
                                    mx::c(mx::color::ACCENT).opacity(if focused { 0.85 } else { 0.30 }),
                                ),
                            );
                        }
                    },
                )
                .size_full(),
            );

        let embedded = self.embedded;
        let menu_handle = cx.entity().clone();
        div()
            .size_full()
            .child(grid)
            .context_menu(move |menu, _, _| {
                let h = menu_handle.clone();
                let mut m = menu.item(
                    PopupMenuItem::new("复制屏幕 (Ctrl+Shift+C)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.copy_screen(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("复制全部回滚").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.copy_all(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("粘贴 (Ctrl+Shift+V)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.paste_clipboard(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("清屏 (Ctrl+Shift+L)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.clear_screen(cx));
                        }
                    }),
                );
                m = m.separator();
                m = m.item(
                    PopupMenuItem::new("搜索 (Ctrl+Shift+F)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.toggle_search(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("向右分屏 (Ctrl+Shift+D)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.split(SplitDir::Horizontal, cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("向下分屏 (Ctrl+Shift+E)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.split(SplitDir::Vertical, cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("多输入模式 (Ctrl+Shift+I)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.toggle_multi_input(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("主机监视 (Ctrl+Shift+M)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.toggle_monitor(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("命令片段 (Ctrl+Shift+S)").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.toggle_snippets(cx));
                        }
                    }),
                );
                m = m.item(
                    PopupMenuItem::new("重连").on_click({
                        let h = h.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.reconnect(cx));
                        }
                    }),
                );
                if embedded {
                    m = m.separator().item(
                        PopupMenuItem::new("关闭此窗格").danger().on_click({
                            let h = h.clone();
                            move |_, _, app| {
                                let _ = h.update(app, |v, cx| v.close_self_pane(cx));
                            }
                        }),
                    );
                } else {
                    let h_close = h.clone();
                    m = m.separator().item(
                        PopupMenuItem::new("关闭会话").danger().on_click(move |_, window, app| {
                            let _ = h_close.update(app, |v, cx| v.request_close_active(window, cx));
                        }),
                    );
                }
                m
            })
            .into_any_element()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut init = |slot: &mut Option<gpui_kit::Entity<InputState>>,
                    placeholder: &'static str,
                    cx: &mut Context<Self>| {
            if slot.is_none() {
                *slot = Some(cx.new(|cx| InputState::new(window, cx).placeholder(placeholder)));
            }
        };
        init(&mut self.sftp_path_input, "输入远端路径，如 /var/www", cx);
        init(&mut self.sftp_new_folder_input, "文件夹名称", cx);
        init(&mut self.sftp_rename_input, "新名称", cx);
        init(&mut self.search_input, "搜索回滚内容…", cx);
        init(&mut self.snippet_input, "命令片段（如 df -h）", cx);
        init(&mut self.snippet_name_input, "片段名称", cx);
        init(&mut self.snippet_search_input, "搜索片段…", cx);
        init(&mut self.rename_input, "终端标签名称", cx);
        if !self.pending_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_inputs);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if !self.inputs_bound {
            self.inputs_bound = true;
            if let Some(input) = self.sftp_path_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.sftp_goto(cx);
                    }
                }).detach();
            }
            if let Some(input) = self.sftp_new_folder_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.sftp_submit_new_folder(cx);
                    }
                }).detach();
            }
            if let Some(input) = self.sftp_rename_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.sftp_submit_rename(cx);
                    }
                }).detach();
            }
            if let Some(input) = self.search_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| match event {
                    InputEvent::Change => this.update_search(cx),
                    InputEvent::PressEnter { .. } => this.search_step(1, cx),
                    _ => {}
                }).detach();
            }
            if let Some(input) = self.snippet_search_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| {
                    if let InputEvent::Change = event {
                        cx.notify();
                    }
                }).detach();
            }
            if let Some(input) = self.snippet_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.add_snippet(cx);
                    }
                }).detach();
            }
            if let Some(input) = self.snippet_name_input.clone() {
                cx.subscribe(&input, |this, _, event, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.add_snippet(cx);
                    }
                }).detach();
            }
        }
        if self.needs_focus {
            self.needs_focus = false;
            cx.defer_in(window, |this, window, cx| {
                window.focus(&this.focus_handle, cx);
            });
        }
        if self.snippets_open && !self.snippets_loaded {
            self.snippets = load_snippets(self.bridge.core().app_dir());
            self.snippets_loaded = true;
        }

        if self.embedded {
            return div()
                .id("term-embedded-root")
                .size_full()
                .min_w(px(0.))
                .min_h(px(0.))
                .bg(mx::c(mx::color::TERMINAL))
                .child(self.render_grid(cx))
                .into_any_element();
        }

        let disconnected = self.disconnected;
        let status = self.status.clone();
        let rename_open = self.rename_open;
        let monitor_on = self.monitor_open;
        let sftp_open = self.sftp_open;
        let multi = self.multi_input;
        let split_area = self.render_split_area(cx);

        let search_open = self.search_open;
        let snippets_open = self.snippets_open;
        let h_close_session = cx.entity();
        let toolbar = div()
            .id("terminal-toolbar-row")
            .h(px(mx::size::COMMAND_BAR))
            .px(px(8.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .bg(mx::c(mx::color::APP))
            .border_b_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(
                h_flex().flex_1().min_w(px(0.)).gap(px(8.)).items_center().overflow_hidden()
                    .child(
                        Label::new(if status.starts_with("已连接") {
                            "SSH · 已连接".to_string()
                        } else {
                            format!("SSH · {}", status)
                        })
                            .text_size(px(12.))
                            .font_family(mx::MONO_FONT)
                            .text_color(mx::c(mx::color::TEXT_SECONDARY))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .id("term-status-label"),
                    )
                    .when(multi, |h| {
                        h.child(mx::plate("多输入", mx::color::BROADCAST, false))
                    }),
            )
            .child(
                h_flex()
                    .id("term-toolbar")
                    .flex_shrink_0()
                    .gap(px(2.))
                    .items_center()
                    .when(disconnected, |this| {
                        this.child(
                            mx::bar_button("term-reconnect", "重连", false,cx)
                                .bg(mx::c(mx::color::ACCENT_FILL))
                                .text_color(mx::c(mx::color::ON_ACCENT))
                                .on_click(cx.listener(|view, _, _, cx| view.reconnect(cx))),
                        )
                    })
                    .child(
                        mx::bar_button("term-sftp", "SFTP", sftp_open,cx)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_sftp(cx))),
                    )
                    .child(
                        mx::bar_button("term-search", "搜索", search_open,cx)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_search(cx))),
                    )
                    .child(
                        mx::bar_button("term-snippets", "片段", snippets_open,cx)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_snippets(cx))),
                    )
                    .child(
                        mx::bar_button("term-monitor", "监视", monitor_on,cx)
                            .tooltip("主机监视面板：CPU/内存/磁盘/网络/进程 (Ctrl+Shift+M)")
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_monitor(cx))),
                    )
                    .child(div().w(px(1.)).h(px(14.)).mx(px(4.)).bg(mx::c(mx::color::SEPARATOR)))
                    .child(
                        mx::bar_button("term-split-h", "右分屏", false,cx)
                            .tooltip("向右分屏 (Ctrl+Shift+D)")
                            .on_click(cx.listener(|view, _, _, cx| view.split(SplitDir::Horizontal, cx))),
                    )
                    .child(
                        mx::bar_button("term-split-v", "下分屏", false,cx)
                            .tooltip("向下分屏 (Ctrl+Shift+E)")
                            .on_click(cx.listener(|view, _, _, cx| view.split(SplitDir::Vertical, cx))),
                    )
                    .child(
                        mx::bar_button("term-multi-input", "多输入", multi,cx)
                            .tooltip("多输入模式：键盘输入广播到所有分屏窗格 (Ctrl+Shift+I)")
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_multi_input(cx))),
                    )
                    .child(
                        mx::bar_button("term-rename", "重命名", false,cx)
                            .on_click(cx.listener(|view, _, window, cx| view.toggle_rename(window, cx))),
                    )
                    .child(
                        mx::bar_button("terminal-close-session", "关闭会话", false, cx)
                            .on_click(move |_, window, app| {
                                let _ = h_close_session.update(app, |v, cx| v.request_close_active(window, cx));
                            }),
                    ),
            );

        div()
            .size_full()
            .min_h(px(0.))
            .min_w(px(0.))
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(mx::c(mx::color::TERMINAL))
            .child(toolbar)
            .when(rename_open, |this| {
                this.child(
                    h_flex()
                        .id("term-rename-bar")
                        .gap_2()
                        .px_2()
                        .py_1()
                        .bg(mx::c(mx::color::RAISED))
                        .border_b_1()
                        .border_color(mx::c(mx::color::SEPARATOR))
                        .child(mx::styled_input(Input::new(self.rename_input.as_ref().expect("init in render"))))
                        .child(
                            Button::new("term-rename-ok")
                                .custom(mx::outline_variant(cx, mx::c(mx::color::TEXT)))
                                .bg(mx::c(mx::color::RAISED))
                                .border_1()
                                .border_color(mx::c(mx::color::BORDER))
                                .text_color(mx::c(mx::color::TEXT))
                                .rounded(px(mx::size::R_MD))
                                .xsmall()
                                .label("保存标签名")
                                .on_click(cx.listener(|view, _, window, cx| view.submit_rename(window, cx))),
                        ),
                )
            })
            .child(self.render_panels(cx))
            .child(
                h_flex()
                    .id("term-main")
                    .w_full()
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .items_stretch()
                    .child(
                        div()
                            .id("term-split-host")
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .child(split_area),
                    )
                    .when(monitor_on && !sftp_open, |h| h.child(self.render_monitor_panel(cx)))
                    .when(sftp_open, |h| h.child(self.render_sftp_panel(cx))),
            )
            .child(self.render_status_bar(cx))
            .into_any_element()
    }
}

/// 绘制一行终端文本：窄字符按单元格定宽（MyXterm 同款 shape_line force_width），
/// 宽字符（CJK 等）不强制定宽并在两列槽位居中，避免后续列逐字偏移。
fn paint_styled_row(
    row: &StyledRow,
    font: &Font,
    font_size: Pixels,
    x0: Pixels,
    y: Pixels,
    cell_width: Pixels,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    for run in &row.runs {
        if run.start >= run.end || run.end > row.text.len() {
            continue;
        }
        let text = &row.text[run.start..run.end];
        let mut segments: Vec<(usize, usize, usize, Option<Pixels>, usize)> = Vec::new();
        let mut seg_start = 0usize;
        let mut seg_col = run.col_start;
        let mut col = run.col_start;
        let mut idx = 0usize;
        while idx < text.len() {
            let ch = text[idx..].chars().next().unwrap();
            let width = UnicodeWidthChar::width(ch).unwrap_or(1);
            if width == 2 {
                if idx > seg_start {
                    segments.push((seg_start, idx, seg_col, Some(cell_width), 0));
                }
                let mut end = idx + ch.len_utf8();
                while end < text.len() {
                    let next_ch = text[end..].chars().next().unwrap();
                    if UnicodeWidthChar::width(next_ch).unwrap_or(1) == 0 {
                        end += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                segments.push((idx, end, col, None, 2));
                col += 2;
                idx = end;
                seg_start = idx;
                seg_col = col;
            } else {
                idx += ch.len_utf8();
                if width > 0 {
                    col += width as usize;
                }
            }
        }
        if seg_start < text.len() {
            segments.push((seg_start, text.len(), seg_col, Some(cell_width), 0));
        }
        let mut run_font = font.clone();
        if run.bold {
            run_font.weight = FontWeight::BOLD;
        }
        if run.italic {
            run_font.style = FontStyle::Italic;
        }
        for (start, end, col_start, force_width, center_cells) in segments {
            if start >= end {
                continue;
            }
            let segment = &text[start..end];
            let text_run = TextRun {
                len: end - start,
                font: run_font.clone(),
                color: rgb_to_hsla(run.fg),
                background_color: None,
                underline: if run.underline {
                    Some(gpui_kit::UnderlineStyle {
                        thickness: px(1.),
                        color: None,
                        wavy: false,
                    })
                } else {
                    None
                },
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(segment.to_string()),
                font_size,
                &[text_run],
                force_width,
            );
            let mut x = x0 + cell_width * col_start as f32;
            if center_cells > 0 {
                let slot = cell_width * center_cells as f32;
                if shaped.width < slot {
                    x = x + (slot - shaped.width) / 2.0;
                }
            }
            let _ = shaped.paint(
                GpuiPoint::new(x, y),
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        self.monitor_alive.store(false, Ordering::Relaxed);
        self.close_session();
        let core = self.bridge.core().clone();
        let sid = self.sftp_lite_id.clone();
        let mid = self.monitor_alias.clone();
        let _ = self.bridge.runtime_handle().spawn_blocking(move || {
            core.ssh().disconnect(&sid);
            core.ssh().disconnect(&mid);
        });
    }
}

impl TerminalView {
    /// 实时应用新字号：重算字符像素宽高与行高，下一次 prepaint 自动触发 cols/rows 计算和 PTY resize。
    pub fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let (f, lh, cw) = super::theme::terminal_metrics(size);
        self.font_size = px(f);
        self.line_height = px(lh);
        self.cell_width = px(cw);
        cx.notify();
    }
}
