//! GPUI 自绘 SSH 终端视图：事件驱动 PTY + alacritty 网格 + 自绘 canvas + 中文 IME。

use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::file_picker::FilePickerState;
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
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::Sizable;
use gpui_kit::component::{h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, AnyWindowHandle, Bounds, ClipboardItem, Context, FocusHandle,
    Font, FontFallbacks, FontStyle, FontWeight, InputHandler, MouseButton,
    IntoElement, KeyDownEvent, Pixels, Point as GpuiPoint, Render, Rgba, ScrollDelta, SharedString, Size,
    Styled, TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, px,
};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use supertool_core::logic::pty_stream::{PtyStreamEvent, PtyStreamHandle, spawn_pty_stream};
use unicode_width::UnicodeWidthChar;

const TERMINAL_FONT_SIZE: f32 = 14.0;
const TERMINAL_LINE_HEIGHT: f32 = 20.0;
const TERMINAL_CELL_WIDTH: f32 = 8.5;

fn terminal_font() -> Font {
    let mut f = gpui_kit::font("DejaVu Sans Mono");
    f.weight = FontWeight::default();
    f.style = FontStyle::Normal;
    f.fallbacks = Some(FontFallbacks::from_fonts(vec![
        "Noto Sans CJK SC".into(),
        "WenQuanYi Micro Hei Mono".into(),
    ]));
    f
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
    sender: Arc<Mutex<Option<PtyStreamHandle>>>,
    origin: Arc<Mutex<Bounds<Pixels>>>,
    ime: Arc<Mutex<ImeState>>,
    cursor: (usize, usize),
    cell_width: Pixels,
    line_height: Pixels,
    bracketed_paste: bool,
}

impl TerminalInputHandler {
    fn send(&self, bytes: &[u8]) {
        if let Ok(guard) = self.sender.lock()
            && let Some(handle) = guard.as_ref()
            && let Err(e) = handle.write(bytes)
        {
            eprintln!("[desktop-gpui] PTY 写入失败: {}", e);
        }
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
        _: &mut App,
    ) {
        let final_text = self
            .ime
            .lock()
            .map(|mut ime| ime.commit(text))
            .unwrap_or_else(|_| text.to_string());
        if !final_text.is_empty() {
            let normalized = normalize_input_text(&final_text);
            self.send(normalized.as_bytes());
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

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, _: &mut App) {
        if let Some(text) = item.text() {
            let encoded = encode_paste(&text, self.bracketed_paste);
            self.send(encoded.as_bytes());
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

/// 一条终端会话对应的 GPUI Entity。
pub struct TerminalView {
    pub(super) window: AnyWindowHandle,
    pub(super) server_id: String,
    pub(super) server_name: String,
    pub(super) server_host: String,
    pub(super) server_port: u32,
    pub(super) tab_index: usize,
    pub(super) bridge: CoreBridge,
    handle: Arc<Mutex<Option<PtyStreamHandle>>>,
    pub(super) emulator: TerminalEmulator,
    status: String,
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
    pub(super) sftp_upload_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) search_open: bool,
    pub(super) search_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) search_matches: Vec<SearchMatch>,
    pub(super) search_index: Option<usize>,
    pub(super) snippets_open: bool,
    pub(super) snippet_input: Option<gpui_kit::Entity<InputState>>,
    pub(super) rename_open: bool,
    pub(super) rename_input: Option<gpui_kit::Entity<InputState>>,
    demo_mode: bool,
    demo_rx: Option<tokio::sync::mpsc::UnboundedReceiver<DemoStep>>,
    needs_focus: bool,
    pub(super) picker: FilePickerState,
    pub(super) picker_for_dir: bool,
    pub(super) pending_inputs: std::cell::RefCell<Vec<(gpui_kit::Entity<InputState>, String)>>,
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
        let focus_handle = cx.focus_handle();
        let prefs = super::theme::load_prefs(bridge.core().app_dir());
        let term_font = prefs.terminal_font_size.clamp(10.0, 24.0);
        let (size_tx, size_rx) = tokio::sync::mpsc::unbounded_channel();
        let sftp_lite_id = format!("lite-sftp-{}", server_id);
        let make_input = |_placeholder: &'static str| -> Option<gpui_kit::Entity<InputState>> {
            None
        };
        let mut view = Self {
            window,
            server_id,
            server_name,
            server_host,
            server_port,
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
            sftp_dir: "/".to_string(),
            sftp_files: Vec::new(),
            sftp_lite_id,
            sftp_status: "SFTP 未连接".to_string(),
            sftp_path_input: make_input("远程目录（如 /home）"),
            sftp_upload_input: make_input("本地文件路径（上传到当前远程目录）"),
            search_open: false,
            search_input: make_input("搜索回滚内容…"),
            search_matches: Vec::new(),
            search_index: None,
            snippets_open: false,
            snippet_input: make_input("自定义命令片段"),
            rename_open: false,
            rename_input: make_input("终端标签名称"),
            demo_mode: std::env::var("SUPERTOOL_LITE_M2_DEMO").is_ok()
                || std::env::var("SUPERTOOL_LITE_M6_DEMO").is_ok(),
            demo_rx: None,
            needs_focus: true,
            picker: FilePickerState::new("term-fp"),
            picker_for_dir: false,
            pending_inputs: std::cell::RefCell::new(Vec::new()),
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
        self.status = "正在连接 SSH PTY…".to_string();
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
                        view.status = format!("已连接 {} · UTF-8 / 事件驱动 PTY", view.server_name);
                        cx.notify();
                        view.spawn_reader(cx);
                        if view.demo_mode {
                            view.start_demo(cx);
                        }
                    }
                    Err(e) => {
                        view.status = format!("连接失败: {}", e);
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
                    self.status = format!("已断开：{} · 点击「重连」恢复", reason);
                    *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
                                view.set_input(&view.search_input, &q, cx);
                                view.update_search(cx);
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
            self.send_bytes(encoded.as_bytes());
        }
    }

    /// 终端键盘分发：只处理物理序列（Enter/Backspace/方向键/Ctrl 组合/F 键/
    /// 粘贴快捷键），普通可打印文本继续交给平台 InputHandler::replace_text_in_range，
    /// 这样键盘布局、死键和中文 IME 都走同一条文本路径（参考 MyXterm `keys::route`）。
    fn handle_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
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
        if classify_key(k) != KeyRoute::PtySequence {
            return;
        }
        let mode = self.key_mode();
        if let Some(seq) = encode_keystroke(k, mode) {
            self.send_bytes(seq.as_bytes());
            cx.stop_propagation();
        } else {
            // 例如未知修饰键组合：仍需阻止默认快捷键处理
            cx.stop_propagation();
        }
    }

    pub fn close_session(&mut self) {
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(mut handle) = guard.take() {
                handle.close();
            }
        }
        self.status = "会话已关闭".to_string();
    }

    /// 供无头测试/人工复测模拟 IME 最终上屏（等价于 InputHandler::replace_text_in_range）。
    pub fn simulate_ime_commit(&mut self, text: &str) {
        if !text.is_empty() {
            self.send_bytes(text.as_bytes());
        }
    }

    /// 构造当前可见区每行的 styled snapshot，避免 paint 闭包持有 Entity 引用。
    fn snapshot_rows(&self) -> Vec<StyledRow> {
        self.emulator.snapshot().rows
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 窗口首次 paint 时才创建 InputState（open_window 的 build 阶段 window handle 尚未注册）
        let mut init = |slot: &mut Option<gpui_kit::Entity<InputState>>,
                    placeholder: &'static str,
                    cx: &mut Context<Self>| {
            if slot.is_none() {
                *slot = Some(cx.new(|cx| InputState::new(window, cx).placeholder(placeholder)));
            }
        };
        init(&mut self.sftp_path_input, "远程目录（如 /home）", cx);
        init(&mut self.sftp_upload_input, "本地文件路径（上传到当前远程目录）", cx);
        init(&mut self.search_input, "搜索回滚内容…", cx);
        init(&mut self.snippet_input, "自定义命令片段", cx);
        init(&mut self.rename_input, "终端标签名称", cx);
        if !self.pending_inputs.borrow().is_empty() {
            let pairs = std::mem::take(&mut *self.pending_inputs.borrow_mut());
            cx.defer_in(window, move |_v, win, app| {
                for (e, val) in pairs {
                    e.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if self.needs_focus {
            self.needs_focus = false;
            cx.defer_in(window, |this, window, cx| {
                window.focus(&this.focus_handle, cx);
            });
        }
        let snapshot = self.emulator.snapshot();
        let rows = snapshot.rows;
        let cursor = snapshot.cursor;
        let cursor_visible = snapshot.cursor_visible && snapshot.display_offset == 0;
        let highlight = self
            .search_index
            .and_then(|i| self.search_matches.get(i).cloned());
        let status = self.status.clone();
        let disconnected = self.disconnected;
        let host_info = format!("{}:{} · {}", self.server_host, self.server_port, self.server_name);
        let rename_open = self.rename_open;
        let focus_handle = self.focus_handle.clone();
        let sender = self.handle.clone();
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
        let _view_handle = cx.entity().clone();

        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui_kit::rgb(0x141418))
            .child(
                div()
                    .px_2()
                    .py_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(gpui_kit::rgb(0xaaaaaa))
                    .child(format!("SSH {} · {}", host_info, status))
                    .child(
                        h_flex()
                            .id("term-toolbar")
                            .gap_1()
                            .when(disconnected, |this| {
                                this.child(
                                    Button::new("term-reconnect")
                                        .xsmall()
                                        .label("重连")
                                        .on_click(cx.listener(|view, _, _, cx| view.reconnect(cx))),
                                )
                            })
                            .child(
                                Button::new("term-sftp")
                                    .xsmall()
                                    .label("SFTP")
                                    .on_click(cx.listener(|view, _, _, cx| view.toggle_sftp(cx))),
                            )
                            .child(
                                Button::new("term-search")
                                    .xsmall()
                                    .label("搜索")
                                    .on_click(cx.listener(|view, _, _, cx| view.toggle_search(cx))),
                            )
                            .child(
                                Button::new("term-snippets")
                                    .xsmall()
                                    .label("片段")
                                    .on_click(cx.listener(|view, _, _, cx| view.toggle_snippets(cx))),
                            )
                            .child(
                                Button::new("term-rename")
                                    .xsmall()
                                    .label("重命名")
                                    .on_click(cx.listener(|view, _, window, cx| view.toggle_rename(window, cx))),
                            )
                            .child(
                                Button::new("terminal-close-session")
                                    .xsmall()
                                    .label("关闭会话")
                                    .on_click(|_, window, app| {
                                        window.dispatch_action(Box::new(CloseActiveTerminal), app);
                                    }),
                            ),
                    ),
            )
            .when(rename_open, |this| {
                this.child(
                    h_flex()
                        .id("term-rename-bar")
                        .gap_2()
                        .px_2()
                        .py_1()
                        .bg(gpui_kit::rgb(0x1c1c22))
                        .child(Input::new(self.rename_input.as_ref().expect("init in render")))
                        .child(
                            Button::new("term-rename-ok")
                                .xsmall()
                                .label("保存标签名")
                                .on_click(cx.listener(|view, _, window, cx| view.submit_rename(window, cx))),
                        ),
                )
            })
            .child(self.render_panels(cx))
            .child(
                div()
                    .id("terminal-grid-container")
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                        view.handle_key_down(event, window, cx);
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(|view, _, window, cx| {
                        window.focus(&view.focus_handle, cx);
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(|view, _, window, cx| {
                        window.focus(&view.focus_handle, cx);
                        view.paste_clipboard(cx);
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
                                // 通知尺寸变化（canvas bounds 即终端实际可用区域）
                                let new_cols = ((bounds.size.width / cell_width).floor() as usize).max(20);
                                let new_rows = ((bounds.size.height / line_height).floor() as usize).max(5);
                                let _ = size_tx.send((new_rows, new_cols));
                                *origin_prepaint.lock().unwrap_or_else(|e| e.into_inner()) = bounds;
                            },
                            move |bounds, _, window, cx| {
                                let bg = gpui_kit::rgb(0x141418);
                                window.paint_quad(fill(bounds, bg));

                                // IME / 文本输入 handler 必须在 paint 阶段注册
                                let input_mode = key_mode;
                                window.handle_input(
                                    &focus_handle,
                                    TerminalInputHandler {
                                        sender: sender.clone(),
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
                                    // 单元格背景（非默认背景才画 quad）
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
                                    // 按行 shape 文本（含 CJK 字体回退），统一定宽到单元格宽度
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
                                    // 搜索匹配高亮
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
                                            Rgba { r: 0.95, g: 0.8, b: 0.2, a: 0.35 },
                                        ));
                                    }
                                }
                                // 光标块（聚焦实心，失焦半透明）
                                if cursor_visible && let Some((col, row)) = cursor {
                                    let origin_y = bounds.origin.y + line_height * row as f32;
                                    window.paint_quad(
                                        fill(
                                            Bounds {
                                                origin: GpuiPoint::new(
                                                    bounds.origin.x + cell_width * col as f32,
                                                    origin_y + px(2.),
                                                ),
                                                size: Size {
                                                    width: cell_width,
                                                    height: line_height - px(4.),
                                                },
                                            },
                                            Rgba {
                                                r: 0.8,
                                                g: 0.8,
                                                b: 0.9,
                                                a: if focused { 0.55 } else { 0.22 },
                                            },
                                        ),
                                    );
                                }
                            },
                        )
                        .size_full(),
                    ),
            );
        let mut root = root;
        if let Some(modal) = super::file_picker::render_file_picker(&self.picker, cx) {
            root = root.child(modal);
        }
        root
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
        self.close_session();
        let core = self.bridge.core().clone();
        let sid = self.sftp_lite_id.clone();
        let _ = self.bridge.runtime_handle().spawn_blocking(move || {
            core.ssh().disconnect(&sid);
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
