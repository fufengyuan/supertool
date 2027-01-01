//! Tauri embedding layer: the RustDesk remote-control engine without any GUI framework.
//!
//! This module is the counterpart of `src/flutter_ffi.rs` (3207 lines of Dart-facing shims) and
//! of the sciter UI in `src/ui/`. Both of those are far too heavy for a Tauri frontend: the
//! Flutter path needs Dart codegen (`src/bridge_generated.rs`, gitignored) and `StreamSink`
//! plumbing, and the sciter path drags in a whole UI toolkit and a blocking event loop.
//!
//! Instead this module exposes plain Rust functions on top of the same engine that both
//! frontends use: [`crate::ui_session_interface::Session`], [`crate::sessions`], and
//! `crate::client::io_loop`.
//!
//! # Design constraints (agreed with the architecture review)
//!
//! * **No tray.** `crate::tray::start_tray` spawns its own blocking `event_loop.run()` (tao 0.25).
//!   A Tauri 2 host already owns the main thread with tao 0.37; two event loops on one main
//!   thread crashes. The host provides its own tray.
//! * **No whiteboard.** `crate::whiteboard` re-launches the executable via
//!   `run_me(vec!["--whiteboard"])`, which would hit the *host* binary instead of RustDesk's
//!   `core_main`. Out of scope for the embedded engine.
//! * **No sciter UI.** `crate::ui` is not compiled under `tauri-embed` (see `src/lib.rs`).
//!
//! # What the feature had to neutralise in the engine
//!
//! Three places in the upstream engine assume the process *is* the product, and each one can kill
//! the host application. All three are `#[cfg(feature = "tauri-embed")]`-gated, so a build without
//! the feature behaves exactly as before:
//!
//! * `src/server.rs`: a failed `crate::ipc::start("")` used to end in `std::process::exit(-1)`
//!   after hunting down the "other instance" to kill. Embedded, `exit` ends the host. Now the
//!   failure is recorded by [`mark_ipc_failed`] and the server thread returns; the host reads
//!   [`get_ipc_status`] or [`get_server_info`].
//! * `src/server/input_service.rs`: `ctrlc::set_handler` installed a process-wide handler that
//!   calls `std::process::exit(0)`. Embedded, Ctrl-C belongs to the host. The 10-second stuck-key
//!   sweep is kept; only the handler is dropped.
//! * `src/ipc.rs`: the `Data::Close` arm removed the socket, relaunched `--no-server` or `open`ed
//!   the RustDesk `.app`, called `quit_gui` and then `exit(-1)`. Embedded there is no `.app` and
//!   the process is the host. Only `fix_key_down_timeout_at_exit()` is kept.
//!
//! # Frame contract (read this before touching the pixel path)
//!
//! Three invariants hold for every [`FrameBuffer`] this module emits. Each is enforced by the
//! engine today, but only *incidentally*: nothing in `tauri_embed` asserts them, so a change
//! elsewhere in the engine can silently break a host. The same three are documented for testers in
//! `examples/README.md`; they live here so that whoever edits the engine sees them too.
//!
//! 1. **Row alignment is 1: `raw.len() == w * h * 4`.**
//!    [`crate::ui_session_interface::InvokeUiSession::on_rgba`] clones `rgba.raw` verbatim and
//!    assumes a tightly packed buffer. It is packed only because
//!    `crate::get_dst_align_rgba()` returns 64 when `crate::ui_interface::use_texture_render()`
//!    is true, and on macOS that function is `cfg!(feature = "flutter") && <option>`: the feature
//!    gate short-circuits, and `tauri-embed` never enables `flutter`. Enable texture rendering
//!    without padding-aware copying and every row after the first shifts sideways.
//!    Note a packing check on byte length alone is not enough: a 1920px row is already a multiple
//!    of 64, so widths like 1366 are what would expose it first.
//! 2. **Channel order is B, G, R, A, not R, G, B, A.**
//!    `VideoHandler::new` picks `ImageFormat::ARGB` outside the Flutter path
//!    (`src/client.rs`, the `rgba_format` binding). libyuv's `ARGB` names a FourCC with
//!    alpha-first *byte* significance, so little-endian memory holds B, G, R, A; the sibling
//!    evidence is `libs/scrap/src/common/convert.rs`, where `Pixfmt::BGRA => ARGBToI420`. A
//!    frontend that feeds these bytes to a canvas as RGBA gets red and blue swapped.
//! 3. **The host's main thread must run a runloop.**
//!    On macOS the engine routes input injection through `input_service::QUEUE = Queue::main()`
//!    (`src/server/input_service.rs`), because synthesising events off the main thread crashes on
//!    10.15+. A main thread that only sleeps never drains that queue and remote mouse/keyboard
//!    events are dropped silently, with no error anywhere. A Tauri host runs a tao event loop for
//!    its own reasons and is fine; a headless harness must call `CFRunLoopRun()` itself.

use crate::sessions::{self, SessionRef};
use crate::ui_session_interface::{InvokeUiSession, Session};
use hbb_common::{
    config::Config, futures::StreamExt as _, log, rendezvous_proto::ConnType,
    tokio::sync::mpsc, SessionID,
};
// SuperTool fork (2026-12-08): the embed API is written in hbb_common types. Re-exporting the
// two a host must name — plus the crate itself, from lib.rs — lets the host depend on
// `librustdesk` alone instead of pinning the same hbb_common path dependency in its own
// manifest, which would be a second copy that silently diverges.
pub use hbb_common::{rendezvous_proto::ConnType as EmbedConnType, SessionID as EmbedSessionID};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc, RwLock,
    },
};

pub use crate::sessions::UiSessionState;
use crate::sessions::SessionUiHandler;

// ---------------------------------------------------------------------------------------------
// Process-level failure state (host-killer A1)
// ---------------------------------------------------------------------------------------------
//
// `crate::server::start_server` used to answer a failed IPC listener with `std::process::exit(-1)`.
// For a standalone RustDesk that is right: the process is the product, and a dead IPC socket means
// the GUI and the service can never find each other, so staying alive would only produce a zombie
// with no way to be controlled. Embedded in a host application it is catastrophic: `exit` kills
// the *host*, so the user's whole app vanishes when a socket path is taken.
//
// Under `tauri-embed` the failure is recorded here instead and the server keeps running. The host
// reads it through [`get_ipc_status`] / [`get_server_info`] and decides for itself (retry, show a
// warning, or restart the engine).
//
// Nothing here is fallible and nothing allocates on the fast path, so it is safe to touch from the
// server thread at any point in startup.

/// True once an IPC listener attempt has failed. Sticky: never reset, so the host can inspect it
/// long after the failure.
pub static IPC_FAILED: AtomicBool = AtomicBool::new(false);

/// The message from the first failure. First-wins: a later retry that also fails does not
/// overwrite it, because the first error is the one that explains the situation.
static IPC_ERROR: RwLock<Option<String>> = RwLock::new(None);

/// Record an IPC startup failure for the host instead of exiting the process.
///
/// Called from `crate::server::start_server` under `tauri-embed` only.
pub fn mark_ipc_failed(err: &str) {
    log::error!("tauri-embed: IPC listener failed: {err}");
    if let Ok(mut slot) = IPC_ERROR.write() {
        if slot.is_none() {
            *slot = Some(err.to_owned());
        }
    }
    IPC_FAILED.store(true, Ordering::SeqCst);
}

/// `(failed, first error message)`. `(false, None)` when the IPC listener came up.
pub fn get_ipc_status() -> (bool, Option<String>) {
    (
        IPC_FAILED.load(Ordering::SeqCst),
        IPC_ERROR.read().ok().and_then(|slot| slot.clone()),
    )
}


/// Point the engine at a different application name.
///
/// Everything that has to be unique per install derives from it: the config directory
/// (`~/Library/Preferences/<name>`), the IPC socket (`/tmp/<name>-<uid>`) and the default
/// rendezvous id. An embedded host normally sets this **before** [`global_init`] so it does not
/// collide with a RustDesk installation already present on the machine.
pub fn set_app_name(name: &str) {
    *hbb_common::config::APP_NAME.write().unwrap() = name.to_owned();
}

/// One-time process initialisation shared by every entry point.
///
/// Required before [`start_server`] / [`start_session`]: it loads the config, resolves the app
/// directory and installs the logger. Returns `false` when initialisation failed.
pub fn global_init() -> bool {
    crate::common::global_init()
}

/// One display's worth of RGBA pixels, ready to be uploaded as a texture or blitted to a canvas.
#[derive(Clone, Debug)]
pub struct FrameBuffer {
    pub display: usize,
    pub width: usize,
    pub height: usize,
    /// Tightly packed RGBA8, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// How the embed layer should deliver frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderKind {
    /// CPU copy into [`FrameBuffer::rgba`]. Start here.
    PixelBuffer,
    /// GPU texture handle, forwarded as an opaque id. Not wired up yet.
    Texture,
}

/// Callbacks the host (Tauri) supplies. Every method runs on an engine thread, never on the
/// host's main thread, so implementations must be cheap and non-blocking.
pub trait EmbedEventSink: Send + Sync + 'static {
    /// A decoded frame arrived.
    fn on_frame(&self, frame: FrameBuffer);
    /// Connected to the peer; safe to show the remote screen.
    fn on_connected(&self, conn_type: ConnType);
    /// The session ended (peer hung up, error, or local [`close_session`]).
    fn on_closed(&self, session_id: SessionID);
    /// Anything the user should see: login failures, permission prompts, clipboard, etc.
    fn on_message(&self, level: &str, text: &str);
    /// Peer display geometry changed: `(display_id, x, y, width, height)`.
    fn on_displays(&self, displays: Vec<(i32, i32, i32, i32, i32)>);
    /// Privacy mode state or permission changed; the host should re-query it.
    fn on_privacy_mode_changed(&self) {}
}

/// A sink that drops everything. Used for `Default`, so a `Session<TauriHandler>` can be built
/// with struct-update syntax before the real sink is attached.
pub struct NopSink;

impl EmbedEventSink for NopSink {
    fn on_frame(&self, _frame: FrameBuffer) {}
    fn on_connected(&self, _conn_type: ConnType) {}
    fn on_closed(&self, _session_id: SessionID) {}
    fn on_message(&self, _level: &str, _text: &str) {}
    fn on_displays(&self, _displays: Vec<(i32, i32, i32, i32, i32)>) {}
}

impl Default for TauriHandler {
    fn default() -> Self {
        Self {
            sessions: Default::default(),
            peer_version: Default::default(),
            sink: Arc::new(NopSink),
            sender: Default::default(),
            connected: Arc::new(AtomicBool::new(false)),
            privacy_mode_permission: Arc::new(AtomicBool::new(true)),
            render_kind: RenderKind::PixelBuffer,
        }
    }
}

/// Per-window state, mirroring `flutter::SessionHandler` without the Flutter renderer.
pub struct EmbedSession {
    displays: Vec<usize>,
    support_multi: bool,
}

impl Default for EmbedSession {
    fn default() -> Self {
        Self {
            displays: Vec::new(),
            support_multi: false,
        }
    }
}

impl UiSessionState for EmbedSession {
    fn displays(&self) -> Vec<usize> {
        self.displays.clone()
    }

    fn set_displays(&mut self, displays: Vec<usize>) {
        self.displays = displays;
    }

    fn rendered_displays(&self) -> Vec<usize> {
        // The Tauri side renders whatever it was last told about; reuse the display list.
        self.displays.clone()
    }

    fn set_support_multi_ui_session(&mut self, supported: bool) {
        self.support_multi = supported;
    }
}

/// The whole-UI handler for the embed layer.
#[derive(Clone)]
pub struct TauriHandler {
    sessions: Arc<RwLock<HashMap<SessionID, EmbedSession>>>,
    peer_version: Arc<RwLock<String>>,
    sink: Arc<dyn EmbedEventSink>,
    /// Outgoing protocol data, drained by the session's `io_loop`.
    sender: Arc<RwLock<Option<mpsc::UnboundedSender<crate::client::Data>>>>,
    connected: Arc<AtomicBool>,
    privacy_mode_permission: Arc<AtomicBool>,
    render_kind: RenderKind,
}

impl SessionUiHandler for TauriHandler {
    type UiSession = EmbedSession;

    fn ui_sessions(&self) -> &Arc<RwLock<HashMap<SessionID, EmbedSession>>> {
        &self.sessions
    }

    fn peer_version(&self) -> String {
        self.peer_version.read().unwrap().clone()
    }

    fn notify_close_connection(&self) {
        self.sink.on_message("info", "connection closed by user");
    }

    fn close_event_stream(&self, session_id: SessionID) {
        self.sink.on_closed(session_id);
    }

    fn push_event<V>(&self, name: &str, event: &[(&str, V)], excludes: &[&SessionID])
    where
        V: Sized + serde::Serialize + Clone,
    {
        self.push_event_(name, event, &[], excludes);
    }

    fn push_event_to<V>(&self, name: &str, event: &[(&str, V)], include: &[&SessionID])
    where
        V: Sized + serde::Serialize + Clone,
    {
        self.push_event_(name, event, include, &[]);
    }
}

impl TauriHandler {
    fn allow_privacy_mode(&self) -> bool {
        self.privacy_mode_permission.load(Ordering::SeqCst)
    }

    /// Serialise the event once, then hand it to the sink for each matching window.
    ///
    /// The payload shape matches what the Flutter side emits (`{"name": ..., ...}`) so a host
    /// that already speaks the Flutter event vocabulary keeps working.
    fn push_event_<V>(
        &self,
        name: &str,
        event: &[(&str, V)],
        includes: &[&SessionID],
        excludes: &[&SessionID],
    ) where
        V: Sized + serde::Serialize + Clone,
    {
        let mut h: HashMap<&str, serde_json::Value> =
            event.iter().map(|(k, v)| (*k, serde_json::json!(*v))).collect();
        debug_assert!(h.get("name").is_none());
        h.insert("name", serde_json::json!(name));
        let out = serde_json::ser::to_string(&h).unwrap_or_default();
        for (sid, _session) in self.sessions.read().unwrap().iter() {
            let push = if includes.is_empty() {
                !excludes.contains(&sid)
            } else {
                includes.contains(&sid)
            };
            if push {
                self.sink.on_message("event", &out);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// InvokeUiSession: the engine -> UI direction.
// ---------------------------------------------------------------------------------------------

impl crate::ui_session_interface::InvokeUiSession for TauriHandler {
    fn on_rgba(&self, display: usize, rgba: &mut scrap::ImageRgb) {
        if self.render_kind != RenderKind::PixelBuffer {
            return;
        }
        // The engine hands us the live buffer; copy out before it is reused.
        self.sink.on_frame(FrameBuffer {
            display,
            width: rgba.w,
            height: rgba.h,
            rgba: rgba.raw.clone(),
        });
    }

    fn next_rgba(&self, _display: usize) {
        // Nothing is double-buffered on our side; frames are pushed as they arrive.
    }

    fn set_peer_info(&self, pi: &base::message_proto::PeerInfo) {
        *self.peer_version.write().unwrap() = pi.version.clone();
        let displays = pi
            .displays
            .iter()
            .enumerate()
            .map(|(i, d)| (i as i32, d.x, d.y, d.width, d.height))
            .collect();
        self.sink.on_displays(displays);
    }

    fn set_displays(&self, displays: &Vec<base::message_proto::DisplayInfo>) {
        let v = displays
            .iter()
            .enumerate()
            .map(|(i, d)| (i as i32, d.x, d.y, d.width, d.height))
            .collect();
        self.sink.on_displays(v);
    }

    fn on_connected(&self, conn_type: ConnType) {
        self.connected.store(true, Ordering::SeqCst);
        self.sink.on_connected(conn_type);
    }

    fn msgbox(&self, _msgtype: &str, title: &str, text: &str, _link: &str, _retry: bool) {
        self.sink.on_message("error", &format!("{title}: {text}"));
    }

    fn new_message(&self, msg: String) {
        self.sink.on_message("info", &msg);
    }

    // ---- methods with no meaning without a GUI toolkit -------------------------------
    fn set_cursor_data(&self, _cd: base::message_proto::CursorData) {}
    fn set_cursor_id(&self, _id: String) {}
    fn set_cursor_position(&self, _cp: base::message_proto::CursorPosition) {}
    fn set_display(&self, _x: i32, _y: i32, _w: i32, _h: i32, _c: bool, _s: f64) {}
    fn switch_display(&self, _d: &base::message_proto::SwitchDisplay) {}
    fn set_platform_additions(&self, _data: &str) {}
    fn update_privacy_mode(&self) {
        self.sink.on_privacy_mode_changed();
    }
    fn set_permission(&self, name: &str, value: bool) {
        if name == "privacy_mode" {
            self.privacy_mode_permission.store(value, Ordering::SeqCst);
            self.sink.on_privacy_mode_changed();
        }
    }
    fn close_success(&self) {}
    fn update_quality_status(&self, _qs: crate::client::QualityStatus) {}
    fn set_connection_type(&self, _s: bool, _d: bool, _t: &str) {}
    fn set_fingerprint(&self, _f: String) {}
    fn job_error(&self, _i: i32, _e: String, _n: i32) {}
    fn job_done(&self, _i: i32, _n: i32) {}
    fn clear_all_jobs(&self) {}
    fn update_transfer_list(&self) {}
    fn load_last_job(&self, _c: i32, _j: &str, _a: bool) {}
    fn update_folder_files(
        &self,
        _id: i32,
        _entries: &Vec<base::message_proto::FileEntry>,
        _path: String,
        _is_local: bool,
        _only_count: bool,
    ) {
    }
    fn confirm_delete_files(&self, _id: i32, _i: i32, _name: String) {}
    fn override_file_confirm(
        &self,
        _id: i32,
        _file_num: i32,
        _to: String,
        _is_upload: bool,
        _is_identical: bool,
    ) {
    }
    fn update_block_input_state(&self, _on: bool) {}
    fn job_progress(&self, _id: i32, _n: i32, _s: f64, _f: f64) {}
    fn adapt_size(&self) {}
    fn cancel_msgbox(&self, _tag: &str) {}
    fn switch_back(&self, _id: &str) {}
    fn portable_service_running(&self, _running: bool) {}
    fn on_voice_call_started(&self) {}
    fn on_voice_call_closed(&self, _r: &str) {}
    fn on_voice_call_waiting(&self) {}
    fn on_voice_call_incoming(&self) {}
    fn get_rgba(&self, _display: usize) -> *const u8 {
        std::ptr::null()
    }
    fn set_multiple_windows_session(&self, _s: Vec<base::message_proto::WindowsSession>) {}
    fn set_current_display(&self, _d: i32) {}
    fn update_record_status(&self, _start: bool) {}
    fn printer_request(&self, _id: i32, _path: String) {}
    fn handle_screenshot_resp(&self, _sid: String, _msg: String) {}
    fn handle_terminal_response(&self, _r: base::message_proto::TerminalResponse) {}
}

// ---------------------------------------------------------------------------------------------
// Public API: the host calls these.
// ---------------------------------------------------------------------------------------------

/// Start the host side so other machines can connect to this one.
/// Direct-access port the embedded engine always uses. `RENDEZVOUS_PORT` (21116) + 8000.
///
/// The stock port 21118 is unusable on a developer machine, and not just because something may
/// already be there: `hbb_common::tcp::listen_any` sets `SO_REUSEPORT` on unix
/// (`libs/hbb_common/src/tcp.rs:284`), so a locally installed RustDesk and this process can both
/// bind 21118 successfully and the kernel then splits incoming connections between them at
/// random. A client would sometimes reach the installed app instead of us, which presents as
/// "randomly cannot connect" and makes any test meaningless.
///
/// A fixed, unlikely number keeps the embedded host deterministic. Overriding it from outside is a
/// deliberate non-feature: the value is part of the contract the host UI reports.
pub const EMBED_DIRECT_PORT: i32 = 29116;

/// SuperTool Lite: optional per-process override of the direct-access port.
/// Defaults to [`EMBED_DIRECT_PORT`]; a non-zero override lets two embedded instances
/// run on the same machine without racing on SO_REUSEPORT (and keeps the main app's
/// constant behaviour untouched).
static DIRECT_PORT_OVERRIDE: AtomicI32 = AtomicI32::new(0);

pub fn set_direct_port(port: i32) {
    let value = if (1024..=65535).contains(&port) { port } else { 0 };
    DIRECT_PORT_OVERRIDE.store(value, Ordering::SeqCst);
}

pub fn direct_port() -> i32 {
    let value = DIRECT_PORT_OVERRIDE.load(Ordering::SeqCst);
    if value > 0 { value } else { EMBED_DIRECT_PORT }
}

/// Startup diagnostics for the host's UI.
///
/// Plain data only: the bridge serialises it and the frontend decides how to present it.
///
/// **Cheap and safe to poll.** Reading the screen-capture field below is one
/// `CGPreflightScreenCaptureAccess` call: no capturer is built, no system prompt appears. The
/// expensive "does it really work" question belongs to [`probe_screen_capture`], which the user
/// triggers explicitly.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    /// Application name currently in effect. Decides the config directory and IPC socket path, so
    /// it also tells you which instance of the engine is answering.
    pub app_name: String,
    /// Port the direct-access listener binds. See [`EMBED_DIRECT_PORT`].
    pub direct_port: i32,
    /// Whether the direct-access listener is enabled at all (`direct-server` option).
    pub direct_server: bool,
    /// False when the IPC listener failed. The engine keeps running either way under
    /// `tauri-embed`; a false here means the host should investigate rather than assume a crash.
    pub ipc_ok: bool,
    /// First IPC failure message, if any. Sticky: it is not cleared by a later attempt.
    pub ipc_error: Option<String>,
    /// Path of the IPC socket (a named pipe on Windows). Empty when it cannot be resolved.
    pub ipc_path: String,
    /// Whether something is actually listening on [`EMBED_DIRECT_PORT`] right now.
    pub listening: bool,
    /// Process id of the engine, so the host can log it and a test can compare it against whoever
    /// holds the listening socket.
    pub pid: u32,
    /// The one-time password the engine will accept right now.
    ///
    /// This is the value a controller has to type into the "Password Required" prompt. RustDesk
    /// keeps it in process memory only (`password_security::TEMPORARY_PASSWORD`), never on disk,
    /// and regenerates it on demand. An embedded host has no RustDesk window, so without this
    /// field the user has literally nowhere to read it — the password prompt on the controlling
    /// side would be unanswerable.
    pub temporary_password: String,
    /// Whether a permanent password is configured. When true the one-time password still works
    /// unless `verification_method` is `use-permanent-password`.
    pub permanent_password_set: bool,
    /// `accept-session`, `use-temporary-password`, `use-permanent-password` or `use-both-passwords`
    /// — decides which of the two passwords above will actually be accepted.
    pub verification_method: String,
    /// `both`, `password` or `click`: whether an incoming session is accepted with a password, by
    /// clicking in the peer's window, or either.
    pub approve_mode: String,
    /// Whether macOS has recorded a screen-recording grant for this binary.
    ///
    /// This is the *bookkeeping* answer, not the working one: `CGPreflightScreenCaptureAccess`
    /// (via [`crate::platform::macos::is_can_screen_recording`] with `prompt=false`) reports what
    /// the TCC database says. It flips to true as soon as the user moves the switch, before the
    /// process has actually proved it can capture anything. Always true off macOS.
    ///
    /// Cheap and side-effect free: this is the only permission field in this struct, so that
    /// reading the server info never builds a capturer. The expensive "does it really work"
    /// question is answered by [`probe_screen_capture`], on the user's explicit request.
    pub screen_capture_authorized: bool,
    /// Whether this platform gates screen capture behind a permission at all.
    ///
    /// True only on macOS. The host UI must gate the permission block on this, *not* on
    /// `screen_capture_authorized == false`: hiding the block when the answer is false would hide
    /// it in exactly the broken case the user needs to see.
    pub screen_capture_supported: bool,
}

// ---------------------------------------------------------------------------------------------
// Screen recording permission
// ---------------------------------------------------------------------------------------------
//
// Two separate questions, deliberately answered separately:
//
// * *Is it authorized?* The TCC database says yes or no. This is what the OS shows in System
//   Settings, and what `CGPreflightScreenCaptureAccess` returns. It can be true while capture
//   still fails.
// * *Does it work?* Actually build a capturer. Only this proves the pipeline is usable, because
//   an adhoc-signed binary whose CDHash changes on every packaging run can be granted permission
//   for a *stale* identity and still get a NULL display stream.
//
// Collapsing them into one boolean produces the worst outcome: the user flips the switch, the UI
// says "granted", and the screen stays black with no explanation.
//
// The two are therefore answered by two different functions, called at different moments:
// [`get_server_info`] answers only the cheap one (authorized + supported), and
// [`probe_screen_capture`] answers the expensive one when the user clicks "check again". Nothing
// in `get_server_info` builds a capturer, so opening the settings pane cannot stall the UI or
// surprise the user with a system prompt.

/// Result of a real capture probe.
///
/// `ok` means a display stream was created *and started*. It does **not** mean frames are flowing:
/// `test_create_capturer` returns as soon as `CGDisplayStreamStart` succeeds, without waiting for a
/// frame callback.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCaptureStatus {
    /// TCC bookkeeping answer, read at probe time.
    pub authorized: bool,
    /// Whether a display stream could be created and started.
    pub ok: bool,
    /// Why capture failed, empty on success.
    pub detail: String,
}

/// Really try to capture: build a capturer for display 0 and give it 1.5 s.
///
/// Expensive by design (it creates a capturer), so this is a separate call the user triggers with
/// "check again", never part of [`get_server_info`].
///
/// `test_create_capturer` retries in a loop with a 300 ms sleep until its timeout, so on failure
/// this takes the full 1.5 s. Measured: 180 ms when capture works, 1.7 s when it does not.
///
/// Never prompts: it only ever calls `is_can_screen_recording(false)`.
///
/// Known risk, accepted deliberately: the probe ends by dropping a live `scrap` capturer, and that
/// `Drop` waits for the stream's `Stopped` callback without a timeout
/// (`libs/scrap/src/quartz/capturer.rs:97`). In every case measured here the callback arrives and
/// the probe returns, but a stream that starts and then never reports `Stopped` would block this
/// call indefinitely. That is a vendored-dependency defect, not something to paper over here; the
/// caller is a user-triggered action, so a hang is visible rather than silent.
pub fn probe_screen_capture() -> ScreenCaptureStatus {
    #[cfg(target_os = "macos")]
    {
        let authorized = crate::platform::macos::is_can_screen_recording(false);
        let detail = crate::server::video_service::test_create_capturer(0, 0, 1500);
        ScreenCaptureStatus {
            authorized,
            ok: detail.is_empty(),
            detail,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // No TCC on other platforms; capture rights are not gated this way.
        ScreenCaptureStatus {
            authorized: true,
            ok: true,
            detail: String::new(),
        }
    }
}

/// Ask macOS to show its screen-recording prompt. Returns nothing, on purpose.
///
/// The engine's `is_can_screen_recording(true)` returns the value from *before* the request:
/// `src/platform/macos.mm:28-38` reads `res = CGPreflightScreenCaptureAccess()`, and only then
/// calls `CGRequestScreenCaptureAccess()`, returning `res`. So on a first call it is always false
/// even if the user goes on to allow it. Reporting that value would show a permanent "request
/// failed" in the UI.
///
/// The caller must treat this as fire-and-forget: after calling it the state is unknown until the
/// user comes back and a fresh [`probe_screen_capture`] is run.
pub fn request_screen_capture_access() {
    #[cfg(target_os = "macos")]
    {
        // prompt=true makes the system surface its dialog / add the app to the list. The return
        // value is intentionally discarded: see the doc comment.
        let _ = crate::platform::macos::is_can_screen_recording(true);
    }
}

/// Whether something accepts TCP connections on `port` at `127.0.0.1`.
///
/// A connect probe, not a bind probe: `listen_any` sets `SO_REUSEPORT`, so `bind` succeeds even
/// when another process holds the port and would answer "free" no matter what. Connecting tells
/// the truth about whether a peer is actually reachable.
fn is_listening_on_localhost(port: u16) -> bool {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

/// Collect [`ServerInfo`]. Never fails: fields degrade to their "unknown" form.
///
/// Cheap on purpose. The permission fields here are *only* the booking-keeping answer
/// (`CGPreflightScreenCaptureAccess`) plus the platform flag; nothing builds a capturer. The
/// expensive "does it really work" question belongs to [`probe_screen_capture`], which the user
/// triggers explicitly.
///
/// That split matters for more than latency: `probe_screen_capture` under a fresh identity returns
/// the failure that looks like "granted but not working", so probing it as a side effect of
/// opening the settings pane would put a red warning on screen before the user asked anything.
pub fn get_server_info() -> ServerInfo {
    let (ipc_failed, ipc_error) = get_ipc_status();
    ServerInfo {
        app_name: crate::get_app_name(),
        direct_port: direct_port(),
        direct_server: Config::get_bool_option(base::config::keys::OPTION_DIRECT_SERVER),
        ipc_ok: !ipc_failed,
        ipc_error,
        ipc_path: Config::ipc_path(""),
        listening: is_listening_on_localhost(direct_port() as u16),
        pid: std::process::id(),
        // The one-time password lives in `password_security`'s process-global lock, not in the
        // config file. Read it here so the host UI can show the exact value the server will
        // accept; reading it does not rotate it.
        temporary_password: hbb_common::password_security::temporary_password(),
        permanent_password_set: Config::has_permanent_password(),
        verification_method: Config::get_option("verification-method"),
        approve_mode: Config::get_option("approve-mode"),
        // prompt=false, so this never surfaces a system dialog and costs microseconds.
        screen_capture_authorized: {
            #[cfg(target_os = "macos")]
            {
                crate::platform::macos::is_can_screen_recording(false)
            }
            #[cfg(not(target_os = "macos"))]
            {
                true
            }
        },
        // The flag the UI gates the permission block on. Must not be derived from the value above:
        // a false authorization is the case that needs showing, not the case to hide.
        screen_capture_supported: cfg!(target_os = "macos"),
    }
}

///
/// Starts the same machinery `core_main` uses: the rendezvous mediator loop plus the LAN
/// listener. The direct-access TCP listener on [`EMBED_DIRECT_PORT`] is started from
/// inside that loop, gated on the `direct-server` option.
///
/// # Panics
/// Never blocks: `start_server` is `#[tokio::main]`, so it is spawned on its own thread.
pub fn start_server() -> hbb_common::ResultType<()> {
    // Pin the direct-access port before the server thread starts, because the listener reads this
    // option once when it comes up. Only write when the value actually differs: `set_option`
    // serialises the whole config to disk, and doing that on every launch is pointless churn.
    let want_port = direct_port().to_string();
    let current_port = Config::get_option(base::config::keys::OPTION_DIRECT_ACCESS_PORT);
    if current_port != want_port {
        Config::set_option(
            base::config::keys::OPTION_DIRECT_ACCESS_PORT.to_owned(),
            want_port.clone(),
        );
        log::info!(
            "tauri-embed: direct-access-port {current_port:?} -> {want_port} (avoids SO_REUSEPORT \
             collision with an installed RustDesk on 21118)"
        );
    }
    // The direct-access listener only comes up when this option is "Y"; LAN-only use needs it.
    if !Config::get_bool_option(base::config::keys::OPTION_DIRECT_SERVER) {
        Config::set_option(
            base::config::keys::OPTION_DIRECT_SERVER.to_owned(),
            "Y".to_owned(),
        );
        log::info!(
            "tauri-embed: enabled direct-server (LAN direct connections on {EMBED_DIRECT_PORT})"
        );
    }
    // 2026-12-14: 撤销此前的 "LAN-only rendezvous=127.0.0.1" 硬化。那会把后台探测、
    // NAT 测试、heartbeat 全指向本机不存在的服务，日志刷 connection refused，看起来像故障。
    // 若旧版本把该选项写成了 127.0.0.1，这里清掉恢复上游默认，消除那些报错。
    // 用户的 LAN 直连完全走 ip:29116 + direct-server，与 rendezvous 无关，不受影响。
    let current_rendezvous = Config::get_option("custom-rendezvous-server");
    if current_rendezvous == "127.0.0.1" {
        Config::set_option("custom-rendezvous-server".to_owned(), String::new());
        log::info!("tauri-embed: cleared stale custom-rendezvous-server=127.0.0.1 (restored upstream default)");
    }
    log::info!("tauri-embed: starting host server (rendezvous mediator + direct server)");
    // The `_cm` listener must exist before the server accepts anything. Otherwise an incoming
    // connection under `approve-mode=click` makes the server try to spawn a separate connection
    // manager (`connection.rs::try_start_cm_ipc` -> `run_me(["--cm"])`), which in an embedded host
    // relaunches this binary and leaves the peer waiting out the login grace.
    if let Err(err) = start_connection_manager() {
        log::error!(
            "tauri-embed: connection manager unavailable ({err}); click-to-accept will not work"
        );
    }
    // `crate::server::start_server` is the exact entry point `core_main` uses. It is
    // `#[tokio::main]`, i.e. it creates and blocks on its own runtime, so it must never be
    // called from inside an existing async context.
    std::thread::spawn(|| {
        crate::start_server(true, false);
    });
    Ok(())
}

/// Everything the host must supply to open a remote session.
#[derive(Clone, Debug, Default)]
pub struct SessionOptions {
    /// Id of the peer to control. May carry `id@server?key=...` like the Flutter UI.
    pub peer_id: String,
    /// Password to present to the peer, when already known.
    pub password: String,
    /// Treat `password` as a shared password rather than a preset one.
    pub is_shared_password: bool,
    /// Force the connection through the relay instead of a direct one.
    pub force_relay: bool,
    /// Switch the peer to a specific display/uuid, when resuming a tab.
    pub switch_uuid: Option<String>,
    /// Connection token from a previous session, to skip re-authentication.
    pub conn_token: Option<String>,
    /// Login method label (`password`, `token`, ...). Empty means password.
    pub login_method: String,
}

impl SessionOptions {
    /// Convenience constructor for the common "control this peer with this password" case.
    pub fn new(peer_id: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            peer_id: peer_id.into(),
            password: password.into(),
            ..Default::default()
        }
    }
}

/// Create a client session, then start its IO loop on a background thread.
///
/// Mirrors `flutter::session_add` + `flutter::session_start_`. The two steps are merged because
/// the embed layer has no separate "window opened" event: asking for a session *is* the intent
/// to display it.
pub fn start_session(
    options: SessionOptions,
    sink: Arc<dyn EmbedEventSink>,
    conn_type: ConnType,
) -> hbb_common::ResultType<SessionID> {
    if options.peer_id.is_empty() {
        return Err(hbb_common::anyhow::anyhow!("peer_id must not be empty"));
    }
    let session_id = SessionID::new_v4();
    let handler = TauriHandler {
        sessions: Default::default(),
        peer_version: Default::default(),
        sink,
        sender: Default::default(),
        connected: Arc::new(AtomicBool::new(false)),
        privacy_mode_permission: Arc::new(AtomicBool::new(true)),
        render_kind: RenderKind::PixelBuffer,
    };

    let (preset_password, shared_password) = if options.is_shared_password {
        (String::new(), Some(options.password.clone()))
    } else {
        (options.password.clone(), None)
    };

    // These three flags gate *inbound* capability negotiation, and `Session` derives `Default`,
    // so leaving them out means `false` — the peer is then told this client cannot do keyboard,
    // clipboard or file transfer, and silently stops sending those. Native UIs set all three
    // explicitly (see `flutter.rs` and `ui/remote.rs`); the embed layer did not, which is why
    // typing and copy/paste did nothing while mouse buttons worked.
    let session: Session<TauriHandler> = Session {
        password: preset_password,
        server_keyboard_enabled: Arc::new(RwLock::new(true)),
        server_file_transfer_enabled: Arc::new(RwLock::new(true)),
        server_clipboard_enabled: Arc::new(RwLock::new(true)),
        ui_handler: handler,
        ..Default::default()
    };

    // Without this the session has no id, so `get_id()` is empty and the peer is never dialled.
    session.lc.write().unwrap().initialize(
        options.peer_id.clone(),
        conn_type,
        options.switch_uuid.clone(),
        options.force_relay,
        // No GPU texture sharing in the embed layer, so no adapter LUID to pass.
        None,
        shared_password,
        options.conn_token.clone(),
        &options.login_method,
    );

    // 打开「文件复制粘贴」。这是**每位对端单独存**的偏好（PeerConfig，默认全是 N），
    // 不是全局开关，所以要在这里按 peer id 预置，否则下面这条链路全通也没用：
    //
    //   peer 支持 ≥1.3.8 → is_file_supported=true → 文件通道建立
    //   但 is_file_clipboard_required() 里还要 `enable_file_copy_paste.v == true`
    //   才肯把本地剪贴板里的文件发出去。默认 N，等于「我有这个能力但我不用」。
    //
    // 原生 GUI 让用户在设置里勾选；嵌入式层没有那个设置界面，直接预置。
    //
    // 注意顺序：`initialize` 已经把 PeerConfig 读进内存（`self.config`），只写盘的话
    // 本次会话仍用旧的内存值。两份都要改，且只在确实是关的时候动，避免每次连接重写配置。
    #[cfg(all(feature = "unix-file-copy-paste", not(any(target_os = "android", target_os = "ios"))))]
    {
        let mut lc = session.lc.write().unwrap();
        let mut cfg = lc.load_config();
        if !cfg.enable_file_copy_paste.v {
            cfg.enable_file_copy_paste.v = true;
            lc.save_config(cfg);
            log::info!("tauri-embed: 已为对端 {} 打开文件复制粘贴", options.peer_id);
        }
    }

    let session: SessionRef = Arc::new(session);
    sessions::insert_session(session_id, conn_type, session.clone());
    start_session_io_loop(session);
    Ok(session_id)
}

fn start_session_io_loop(session: SessionRef) {
    std::thread::spawn(move || {
        // `io_loop` takes an owned `Session<T>` (it is `#[tokio::main]`, so it blocks on its
        // own single-threaded runtime). Same shape as `flutter::session_start_`.
        let session = (*session).clone();
        let round = session.connection_round_state.lock().unwrap().new_round();
        crate::ui_session_interface::io_loop(session, round);
    });
}

/// Send a keyboard event to the peer.
///
/// `name` uses RustDesk's key vocabulary (`"KeyA"`, `"Enter"`, ...); pass `press = true` for a
/// tap, or `down` alone to hold a key.
pub fn send_key(
    session_id: SessionID,
    name: &str,
    down: bool,
    press: bool,
    alt: bool,
    ctrl: bool,
    shift: bool,
    command: bool,
) {
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        if press && !alt && !ctrl && !shift && !command && name.len() == 1 {
            if let Some(events) = mapped_ime_tap(&session.peer_platform(), name.as_bytes()[0]) {
                for event in events {
                    session.send_key_event(&event);
                }
                return;
            }
        }
        session.input_key(name, down, press, alt, ctrl, shift, command);
    }
}

fn mapped_ime_tap(peer: &str, key: u8) -> Option<[base::message_proto::KeyEvent; 2]> {
    use base::message_proto::{KeyEvent, KeyboardMode};

    let hid = match key {
        b'a'..=b'z' => key - b'a' + 4,
        b'1'..=b'9' => key - b'1' + 30,
        b'0' => 39,
        b' ' => 44,
        b'\'' => 52,
        _ => return None,
    };
    let code = match peer.to_ascii_lowercase().as_str() {
        "windows" => rdev::usb_hid_code_to_win_scancode(hid as _)? as u32,
        "mac os" | "macos" => rdev::usb_hid_code_to_macos_code(hid as _)? as u32,
        "linux" => rdev::usb_hid_code_to_linux_code(hid as _)? as u32,
        _ => return None,
    };
    Some([true, false].map(|down| {
        let mut event = KeyEvent::new();
        event.mode = KeyboardMode::Map.into();
        event.down = down;
        event.set_chr(code);
        event
    }))
}

/// Type a literal string to the peer.
pub fn send_text(session_id: SessionID, value: &str) {
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        session.input_string(value);
    }
}

/// What a mouse event does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    /// Absolute move to `(x, y)`.
    Move,
    /// Button press; pair with [`MouseAction::Up`].
    Down,
    /// Button release.
    Up,
    /// Scroll wheel.
    Wheel,
    /// Trackpad gesture.
    Trackpad,
    /// Relative move by `(x, y)`, for pointer-lock / gaming input.
    MoveRelative,
}

/// Which button a press/release targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Wheel,
    Back,
    Forward,
}

/// A mouse event, in absolute peer-screen coordinates.
///
/// Keyboard modifiers are fields rather than a separate argument list because a remote-control
/// UI always has them available and the engine needs them on every event.
#[derive(Clone, Copy, Debug, Default)]
pub struct MouseInput {
    pub action: Option<MouseAction>,
    pub button: Option<MouseButton>,
    pub x: i32,
    pub y: i32,
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    /// Cmd on macOS, Win key on Windows.
    pub command: bool,
}

impl MouseInput {
    /// Absolute pointer move.
    pub fn moved_to(x: i32, y: i32) -> Self {
        Self { action: Some(MouseAction::Move), x, y, ..Default::default() }
    }

    /// A button press/release pair target, e.g. `MouseInput::button(MouseButton::Left, true)`.
    pub fn button(button: MouseButton, down: bool) -> Self {
        Self {
            action: Some(if down { MouseAction::Down } else { MouseAction::Up }),
            button: Some(button),
            ..Default::default()
        }
    }

    /// Scroll by `(dx, dy)`.
    pub fn scrolled(x: i32, y: i32) -> Self {
        Self { action: Some(MouseAction::Wheel), button: Some(MouseButton::Wheel), x, y, ..Default::default() }
    }

    fn to_mask(&self) -> i32 {
        use crate::common::input::*;
        let typ = match self.action {
            Some(MouseAction::Move) | None => MOUSE_TYPE_MOVE,
            Some(MouseAction::Down) => MOUSE_TYPE_DOWN,
            Some(MouseAction::Up) => MOUSE_TYPE_UP,
            Some(MouseAction::Wheel) => MOUSE_TYPE_WHEEL,
            Some(MouseAction::Trackpad) => MOUSE_TYPE_TRACKPAD,
            Some(MouseAction::MoveRelative) => MOUSE_TYPE_MOVE_RELATIVE,
        };
        let btn = match self.button {
            None => 0,
            Some(MouseButton::Left) => MOUSE_BUTTON_LEFT,
            Some(MouseButton::Right) => MOUSE_BUTTON_RIGHT,
            Some(MouseButton::Wheel) => MOUSE_BUTTON_WHEEL,
            Some(MouseButton::Back) => MOUSE_BUTTON_BACK,
            Some(MouseButton::Forward) => MOUSE_BUTTON_FORWARD,
        };
        typ | (btn << 3)
    }
}

/// Send a mouse event to the peer.
pub fn send_mouse(session_id: SessionID, input: MouseInput) {
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        session.send_mouse(
            input.to_mask(),
            input.x,
            input.y,
            input.alt,
            input.ctrl,
            input.shift,
            input.command,
        );
    }
}

/// Switch which display of the peer this session renders.
pub fn switch_display(session_id: SessionID, display: i32) {
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        session.switch_display(display);
        session.next_rgba(display as usize);
    }
}

/// Log in to a peer that is showing a password / 2FA prompt.
pub fn login(session_id: SessionID, password: &str, remember: bool) {
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        session.login(String::new(), String::new(), password.to_owned(), remember);
    }
}

/// Answer a two-factor prompt.
pub fn send_2fa(session_id: SessionID, code: &str, trust_this_device: bool) {
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        session.send2fa(code.to_owned(), trust_this_device);
    }
}

/// Close a session started by [`start_session`].
pub fn close_session(session_id: SessionID) {
    if let Some(session) = sessions::remove_session_by_session_id(&session_id) {
        sessions::close_other_connections_on_remote_desktop_window_close(&session);
        crate::keyboard::shortcuts::clear_session_state(&session_id);
        session.ui_handler.close_event_stream(session_id);
        session.close();
    }
}

/// Current privacy-mode capability, permission and active implementation for a session.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyModeStatus {
    pub supported: bool,
    pub enabled: bool,
    pub allowed: bool,
    pub impl_key: Option<String>,
}

fn peer_privacy_mode_impls(session: &SessionRef) -> Vec<String> {
    let lc = session.lc.read().unwrap();
    let Some(pi) = lc.peer_info.as_ref() else {
        return Vec::new();
    };
    let Ok(additions) =
        serde_json::from_str::<HashMap<String, serde_json::Value>>(&pi.platform_additions)
    else {
        return Vec::new();
    };
    additions
        .get("supported_privacy_mode_impl")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_array()?.first()?.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Query whether this session can toggle the controlled device's screen blackout.
pub fn get_privacy_mode_status(
    session_id: SessionID,
) -> hbb_common::ResultType<PrivacyModeStatus> {
    let session = sessions::get_session_by_session_id(&session_id)
        .ok_or_else(|| hbb_common::anyhow::anyhow!("session {session_id} not found"))?;
    let impl_keys = peer_privacy_mode_impls(&session);
    let supported = session.is_privacy_mode_supported() || !impl_keys.is_empty();
    let enabled = session.get_toggle_option("privacy-mode".to_owned());
    let stored = session.get_option("privacy-mode-impl-key".to_owned());
    let impl_key = if !supported {
        None
    } else if enabled && !stored.is_empty() {
        Some(stored)
    } else if let Some(first) = impl_keys.first() {
        Some(first.clone())
    } else if !stored.is_empty() {
        Some(stored)
    } else {
        Some("privacy_mode_impl_mag".to_owned())
    };
    Ok(PrivacyModeStatus {
        supported,
        enabled,
        allowed: session.ui_handler.allow_privacy_mode(),
        impl_key,
    })
}

/// Ask the controlled device to black out its local display (`on = true`) or restore it.
pub fn set_privacy_mode(session_id: SessionID, on: bool) -> hbb_common::ResultType<()> {
    let session = sessions::get_session_by_session_id(&session_id)
        .ok_or_else(|| hbb_common::anyhow::anyhow!("session {session_id} not found"))?;
    let status = get_privacy_mode_status(session_id)?;
    if on && !status.supported {
        return Err(hbb_common::anyhow::anyhow!(
            "对端不支持隐私模式（仅 Windows / macOS 被控端支持）"
        ));
    }
    if on && !status.allowed {
        return Err(hbb_common::anyhow::anyhow!("对方未允许隐私模式"));
    }
    if status.enabled == on {
        return Ok(());
    }
    session.toggle_privacy_mode(status.impl_key.unwrap_or_default(), on);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Image quality
// ---------------------------------------------------------------------------------------------
//
// Why this exists at all: the engine's per-peer `PeerConfig::image_quality` defaults to
// `balanced`, which maps to `BR_BALANCED = 0.67` (libs/scrap/src/common/codec.rs). At 1920x1080
// that is a bitrate the encoder cannot spend on detail, so the picture is blocky and the user
// reports it as "too blurry" and assumes the *resolution* is capped. It is not: the capture is
// full resolution (the frame header says 1920x1080), the quality tier is simply low.
//
// Three tiers are enough for a host UI:
//   * `best`     — `ImageQuality::Best`, i.e. `BR_BEST = 1.5`.
//   * `balanced` — the engine default (`BR_BALANCED = 0.67`).
//   * `low`      — `BR_SPEED = 0.5`, for a weak link.
// Plus `custom`, an explicit 0..=4095 tier the engine forwards as `custom_image_quality`.
// Anything unrecognised is rejected rather than silently downgrading to the default, because a
// typo'd tier that "works" but looks the same is worse than an error the caller can see.

/// The quality tiers this embed layer accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageQualityTier {
    Best,
    Balanced,
    Low,
    /// A raw engine tier in `0..=4095`. Engine treats it as an encoder budget, not a percentage.
    Custom(i32),
}

impl ImageQualityTier {
    /// Parse the host's string form: `"best"`, `"balanced"`, `"low"`, or `"custom:<n>"`.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        match value {
            "best" => Some(Self::Best),
            "balanced" => Some(Self::Balanced),
            "low" => Some(Self::Low),
            _ => value
                .strip_prefix("custom:")
                .and_then(|n| n.trim().parse::<i32>().ok())
                .filter(|n| (0..=4095).contains(n))
                .map(Self::Custom),
        }
    }

    /// Stable string form, used by the host to round-trip the current selection.
    pub fn as_str(self) -> String {
        match self {
            Self::Best => "best".to_owned(),
            Self::Balanced => "balanced".to_owned(),
            Self::Low => "low".to_owned(),
            Self::Custom(n) => format!("custom:{n}"),
        }
    }
}

/// Change the image quality of a live session.
///
/// Returns the tier now in effect. The engine applies it immediately: `save_image_quality` both
/// stores the tier in the peer config and sends a `Misc.option` message to the peer, so the next
/// encoded frame already uses the new budget. No reconnect is needed.
pub fn set_image_quality(
    session_id: SessionID,
    tier: ImageQualityTier,
) -> hbb_common::ResultType<ImageQualityTier> {
    let session = sessions::get_session_by_session_id(&session_id)
        .ok_or_else(|| hbb_common::anyhow::anyhow!("session {session_id} not found"))?;
    match tier {
        ImageQualityTier::Custom(n) => {
            // `save_custom_image_quality` writes the "custom" mode itself and sends the message;
            // calling `save_image_quality("custom")` as well would be a second, redundant write.
            session.save_custom_image_quality(n);
        }
        other => {
            session.save_image_quality(other.as_str());
        }
    }
    Ok(tier)
}

/// The tier currently stored for this session's peer config.
pub fn get_image_quality(session_id: SessionID) -> Option<String> {
    let session = sessions::get_session_by_session_id(&session_id)?;
    let lc = session.lc.read().unwrap();
    let configured = lc.image_quality.clone();
    if configured == "custom" {
        let n = lc.custom_image_quality.first().copied().unwrap_or(50);
        Some(format!("custom:{n}"))
    } else if configured.is_empty() {
        // Empty means "not set", which the engine reads as `balanced`.
        Some("balanced".to_owned())
    } else {
        Some(configured)
    }
}

// ---------------------------------------------------------------------------------------------
// Permanent password / approval mode (host settings)
// ---------------------------------------------------------------------------------------------
//
// The engine keeps these in the process-global config, and because the server runs *in this
// process* (see `start_server`), a plain `Config` write here takes effect for the next incoming
// connection with no IPC round-trip. That is why no `ipc::set_permanent_password_with_ack` is
// used: that path exists to reach a separate service process on Windows, and it would fail on a
// host that has no daemon.

/// Set (or clear, with an empty string) the permanent password.
///
/// Returns whether the engine accepted it. `false` means either changing the password is locked by
/// a builtin policy (`disable-change-permanent-password`) or the storage could not be prepared;
/// both are configuration problems, not transient ones, so the caller should surface the failure
/// instead of retrying.
pub fn set_permanent_password(password: &str) -> bool {
    let ok = Config::set_permanent_password(password);
    log::info!(
        "tauri-embed: permanent password {} (length={})",
        if ok { "updated" } else { "rejected" },
        password.len()
    );
    ok
}

/// Which credentials the peer may present.
///
/// Mirrors `password_security::VerificationMethod` but is a public, serialisable enum because that
/// one is private to the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerificationMethod {
    /// One-time password only.
    Temporary,
    /// Permanent password only.
    Permanent,
    /// Either (engine default).
    Both,
}

impl VerificationMethod {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "use-temporary-password" => Some(Self::Temporary),
            "use-permanent-password" => Some(Self::Permanent),
            "use-both-passwords" | "" => Some(Self::Both),
            _ => None,
        }
    }

    pub fn as_option_value(self) -> &'static str {
        match self {
            Self::Temporary => "use-temporary-password",
            Self::Permanent => "use-permanent-password",
            Self::Both => "use-both-passwords",
        }
    }
}

/// How an incoming session is accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApproveMode {
    /// A valid password is enough.
    Password,
    /// The user must click "accept" here.
    Click,
    /// Either (engine default).
    Both,
}

impl ApproveMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "password" => Some(Self::Password),
            "click" => Some(Self::Click),
            "both" | "" => Some(Self::Both),
            _ => None,
        }
    }

    pub fn as_option_value(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Click => "click",
            Self::Both => "both",
        }
    }
}

/// Persist the credential policy. Returns the value now in effect.
pub fn set_verification_method(method: VerificationMethod) -> VerificationMethod {
    Config::set_option(
        "verification-method".to_owned(),
        method.as_option_value().to_owned(),
    );
    method
}

/// Persist the approval policy. Returns the value now in effect.
///
/// Setting `Click` is only useful together with the in-process connection manager
/// ([`start_connection_manager`]); without it the peer would sit at "waiting for accept" until the
/// login grace expires. The host UI must offer the two together.
pub fn set_approve_mode(mode: ApproveMode) -> ApproveMode {
    Config::set_option("approve-mode".to_owned(), mode.as_option_value().to_owned());
    mode
}

/// Enable/disable LAN direct access. The listener reads this once per start, so a change needs an
/// engine restart to take effect; this function does not restart anything.
pub fn set_direct_access(enabled: bool) -> bool {
    Config::set_option(
        base::config::keys::OPTION_DIRECT_SERVER.to_owned(),
        if enabled { "Y" } else { "N" }.to_owned(),
    );
    enabled
}

// ---------------------------------------------------------------------------------------------
// In-process connection manager (click-to-accept)
// ---------------------------------------------------------------------------------------------
//
// Without a connection manager, `approve-mode=click` is a trap: `server/connection.rs` puts the
// peer in "waiting for accept" and then tries to reach a `_cm` IPC endpoint that does not exist in
// an embedded host. It fails, calls `run_me(["--cm"])` — which would launch *this* binary again —
// and the peer hangs until the 180 s login grace expires.
//
// So the host owns a `_cm` listener itself. The protocol is deliberately narrow: the server sends
// one `Data::Login` per incoming connection, and the answer is either `Data::Authorize` or
// `Data::Close`. Everything else the server may emit (chat, clipboard, file jobs, switch-permission
// echoes) is dropped, because an embedded host has no separate connection-manager window to render
// them in.
//
// Ordering matters: this listener must be up *before* the server accepts anything, otherwise the
// server's `try_start_cm_ipc` takes the "spawn --cm" path above. `start_connection_manager` is
// therefore called from [`start_server`] before the server thread is spawned, and it is idempotent.

/// One incoming session the user has to accept or reject.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IncomingRequest {
    /// Connection id the engine assigned. Not stable across reconnects.
    pub conn_id: i32,
    /// Peer's device id.
    pub peer_id: String,
    /// Peer's display name, as the engine received it.
    pub name: String,
    /// Whether the peer asked for file transfer rather than screen control.
    pub is_file_transfer: bool,
    /// Whether this `Login` was already authorized by a password (then no click is needed).
    pub authorized: bool,
}

/// Senders for the live `_cm` connections, keyed by connection id.
///
/// The reader task owns the socket; the host only gets this channel to answer on. Keeping the
/// socket in one place means authorization cannot race with the reader loop.
static CM_REQUESTS: RwLock<Option<HashMap<i32, mpsc::UnboundedSender<crate::ipc::Data>>>> =
    RwLock::new(None);

fn cm_requests() -> &'static RwLock<Option<HashMap<i32, mpsc::UnboundedSender<crate::ipc::Data>>>> {
    &CM_REQUESTS
}

/// Answer a pending incoming request.
///
/// `accept = false` closes the peer's connection without authorizing it; `true` lets it proceed.
/// Returns `false` when the id is unknown, which normally means the peer already gave up (the
/// engine drops the request on timeout) and the UI's card is stale.
pub fn answer_incoming(conn_id: i32, accept: bool) -> bool {
    let sender = cm_requests()
        .read()
        .unwrap()
        .as_ref()
        .and_then(|map| map.get(&conn_id).cloned());
    let Some(sender) = sender else {
        return false;
    };
    let data = if accept {
        crate::ipc::Data::Authorize
    } else {
        crate::ipc::Data::Close
    };
    if sender.send(data).is_ok() {
        // 立刻从待确认列表里摘掉。不摘的话，前端答完再拉一次策略（`pending_incoming`）
        // 会看到它还在，卡片又冒出来——用户点了「接受」，一秒后又被问一次。
        // 连接本身由引擎继续持有，这里只清宿主侧的那张卡。
        if let Some(map) = cm_requests().write().unwrap().as_mut() {
            map.remove(&conn_id);
        }
        log::info!("tauri-embed: incoming conn {conn_id} {}", if accept { "accepted" } else { "rejected" });
        true
    } else {
        false
    }
}

/// Ids of the requests still waiting for an answer. Used to repaint the host UI after a reload.
pub fn pending_incoming() -> Vec<i32> {
    cm_requests()
        .read()
        .unwrap()
        .as_ref()
        .map(|map| map.keys().copied().collect())
        .unwrap_or_default()
}

/// Whether the `_cm` listener came up. When false, `approve-mode=click` leaves peers hanging.
pub fn click_accept_ready() -> bool {
    CM_LISTENING.load(Ordering::SeqCst)
}

/// Set once `new_listener("_cm")` succeeded. Read by [`click_accept_ready`].
static CM_LISTENING: AtomicBool = AtomicBool::new(false);

/// Start the `_cm` listener once. Safe to call repeatedly.
///
/// Returns `Ok(())` when the listener is (or was already) running. The listener is a plain thread
/// with its own single-threaded runtime, exactly like [`start_server`], because it must not block
/// the caller and must keep running for the life of the process.
pub fn start_connection_manager() -> hbb_common::ResultType<()> {
    use std::sync::atomic::AtomicBool;
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    // `new_listener` is async and touches the filesystem (socket path, permissions). Do it on the
    // listener's own runtime so a failure is reported, not swallowed by a detached thread.
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::spawn(move || {
        let rt = match hbb_common::tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(err) => {
                let _ = ready_tx.send(Err(format!("tokio runtime: {err}")));
                return;
            }
        };
        rt.block_on(async move {
            match crate::ipc::new_listener("_cm").await {
                Ok(mut incoming) => {
                    log::info!("tauri-embed: connection manager listening on _cm");
                    CM_LISTENING.store(true, Ordering::SeqCst);
                    let _ = ready_tx.send(Ok(()));
                    while let Some(result) = incoming.next().await {
                        match result {
                            Ok(stream) => {
                                hbb_common::tokio::spawn(handle_cm_connection(
                                    crate::ipc::Connection::new(stream),
                                ));
                            }
                            Err(err) => {
                                log::error!("tauri-embed: _cm accept failed: {err}");
                            }
                        }
                    }
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err.to_string()));
                }
            }
        });
    });
    match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
        Ok(Ok(())) => {
            cm_requests().write().unwrap().get_or_insert_with(HashMap::new);
            Ok(())
        }
        Ok(Err(err)) => {
            STARTED.store(false, Ordering::SeqCst);
            Err(hbb_common::anyhow::anyhow!("_cm listener: {err}"))
        }
        Err(err) => {
            // The thread is still starting; it will register itself when it gets there. Treat this
            // as success because the common reason is a slow filesystem, not a broken socket.
            log::warn!("tauri-embed: _cm listener not ready within 3s: {err}");
            cm_requests().write().unwrap().get_or_insert_with(HashMap::new);
            Ok(())
        }
    }
}

/// One `_cm` connection: read `Login`, register the request, then relay host answers.
async fn handle_cm_connection(mut stream: crate::ipc::Connection) {
    let (tx, mut rx) = mpsc::unbounded_channel::<crate::ipc::Data>();
    let mut registered: Option<i32> = None;
    loop {
        hbb_common::tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Ok(Some(crate::ipc::Data::Login {
                        id,
                        is_file_transfer,
                        peer_id,
                        name,
                        authorized,
                        ..
                    })) => {
                        log::info!(
                            "tauri-embed: _cm login conn={id} peer={peer_id:?} authorized={authorized}"
                        );
                        // 引擎对**每一次**登录都会开一条 CM 连接，包括密码已经验证通过的
                        // （`connection.rs` 在密码分支里也调 `try_start_cm(.., authorized=true)`）。
                        // 那种情况不需要人点确认，登记下来只会让设置页反复弹「有人请求控制」——
                        // 所以只登记真正等待授权的。
                        if !authorized {
                            cm_requests()
                                .write()
                                .unwrap()
                                .get_or_insert_with(HashMap::new)
                                .insert(id, tx.clone());
                            registered = Some(id);
                            if let Some(cb) = incoming_hook() {
                                cb(IncomingRequest {
                                    conn_id: id,
                                    peer_id,
                                    name,
                                    is_file_transfer,
                                    authorized,
                                });
                            }
                        }
                    }
                    // Everything else is a message meant for a GUI connection-manager window that
                    // an embedded host does not have. Two exceptions are worth answering:
                    // `ClickTime` is a double-click interval probe the server expects a reply to.
                    Ok(Some(crate::ipc::Data::ClickTime(_))) => {
                        let t = crate::server::CLICK_TIME.load(Ordering::SeqCst);
                        let _ = stream.send(&crate::ipc::Data::ClickTime(t)).await;
                    }
                    Ok(Some(_)) => {}
                    // A deserialisation miss (`Ok(None)`) is not a reason to drop the stream, but a
                    // closed pipe is.
                    Ok(None) => {}
                    Err(err) => {
                        log::debug!("tauri-embed: _cm closed: {err}");
                        break;
                    }
                }
            }
            answer = rx.recv() => {
                let Some(data) = answer else { break };
                if let Err(err) = stream.send(&data).await {
                    log::warn!("tauri-embed: _cm answer failed: {err}");
                    break;
                }
            }
        }
    }
    if let Some(id) = registered {
        if let Some(map) = cm_requests().write().unwrap().as_mut() {
            // Only drop the entry if it is still ours: a reconnect may have replaced it.
            if map.get(&id).map(|s| s.same_channel(&tx)).unwrap_or(false) {
                map.remove(&id);
            }
        }
        if let Some(cb) = resolved_hook() {
            cb(id);
        }
    }
}

// The host callback is process-global because `handle_cm_connection` is spawned as a bare task.
// Only one host exists per process, and the last registration wins, which makes hot reload of the
// host's sink safe.
type IncomingHook = Arc<dyn Fn(IncomingRequest) + Send + Sync>;
type ResolvedHook = Arc<dyn Fn(i32) + Send + Sync>;

static INCOMING_HOOK: RwLock<Option<IncomingHook>> = RwLock::new(None);
static RESOLVED_HOOK: RwLock<Option<ResolvedHook>> = RwLock::new(None);

fn incoming_hook() -> Option<IncomingHook> {
    INCOMING_HOOK.read().ok().and_then(|slot| slot.clone())
}

fn resolved_hook() -> Option<ResolvedHook> {
    RESOLVED_HOOK.read().ok().and_then(|slot| slot.clone())
}

/// Register the callbacks the host wants for incoming-request notifications.
///
/// Called once from the host's setup, after [`start_connection_manager`]. Kept separate from
/// [`set_app_name`]-style init because it is host UI plumbing, not engine configuration.
pub fn set_incoming_hooks(
    on_request: Arc<dyn Fn(IncomingRequest) + Send + Sync>,
    on_resolved: Arc<dyn Fn(i32) + Send + Sync>,
) {
    *INCOMING_HOOK.write().unwrap() = Some(on_request);
    *RESOLVED_HOOK.write().unwrap() = Some(on_resolved);
}

/// Whether the engine's temporary password is enabled under the current verification method.
pub fn temporary_password_enabled() -> bool {
    hbb_common::password_security::temporary_enabled()
}

/// The one-time password the engine will accept right now.
pub fn temporary_password() -> String {
    hbb_common::password_security::temporary_password()
}

/// Whether a usable permanent password is stored.
pub fn has_permanent_password() -> bool {
    Config::has_permanent_password()
}

/// Current credential policy, in the engine's own vocabulary.
pub fn verification_method_raw() -> String {
    Config::get_option("verification-method")
}

/// Current approval policy, in the engine's own vocabulary.
pub fn approve_mode_raw() -> String {
    Config::get_option("approve-mode")
}
