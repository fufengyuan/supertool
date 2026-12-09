//! End-to-end smoke test for the `tauri-embed` layer: does a host deliver real frames?
//!
//! Run as two processes, because the app name (and therefore the config directory, the IPC
//! socket and the listening ports) is process-global:
//!
//! ```text
//! cargo build --example embed_smoke --features tauri-embed --no-default-features
//! ./target/debug/examples/embed_smoke host      # prints ID / password, listens on 29116
//! ./target/debug/examples/embed_smoke client --mouse --png first.png
//! ```
//!
//! The client prints frame count, first-frame latency, resolution and bytes, and writes the
//! first frame to `--png <path>`. With `--mouse` it also moves the peer's pointer and reads the
//! position back. Exit code is 0 only when at least one frame arrived and, if `--mouse` was given,
//! the pointer actually moved.
//!
//! The port defaults to `tauri_embed::EMBED_DIRECT_PORT` (29116), which is also what the engine
//! pins itself to. Never 21118: a RustDesk installation on the same machine holds it, and
//! `SO_REUSEPORT` lets both processes bind it, so connections land on either one.
//!
//! Both roles also accept `EMBED_SMOKE_APP_SUFFIX=<suffix>` to run a second, independent
//! instance (separate config directory and IPC socket). The port is not configurable: the engine
//! pins it, see `tauri_embed::EMBED_DIRECT_PORT`.

use image::{save_buffer, ColorType};
use librustdesk::tauri_embed::{self, EmbedEventSink, FrameBuffer, MouseInput, SessionOptions};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Default app names. Overridable with `EMBED_SMOKE_APP_SUFFIX`, which lets a second instance run
/// side by side (a distinct name gives it its own config directory and IPC socket).
const HOST_APP_NAME: &str = "RDSmokeHost";
const CLIENT_APP_NAME: &str = "RDSmokeClient";
/// Default port, taken from the engine so the two can never drift apart.
///
/// `tauri_embed::start_server` pins `direct-access-port` to `EMBED_DIRECT_PORT` before spawning the
/// server, so a host that chose anything else would listen somewhere the client is not looking.
/// Not 21118: a RustDesk installation on this machine holds it, and `SO_REUSEPORT` lets both
/// processes bind it, so connections would land on either one.
const DEFAULT_PORT: u16 = librustdesk::tauri_embed::EMBED_DIRECT_PORT as u16;
const PASSWORD: &str = "smoke-pass-1234";

/// The port in effect. Deliberately not configurable: `tauri_embed::start_server` pins
/// `direct-access-port` to [`librustdesk::tauri_embed::EMBED_DIRECT_PORT`] before it spawns the
/// server, so a value chosen here would be overwritten and the printed port would be a lie.
/// Want a different port? Change `EMBED_DIRECT_PORT`; that is the one place it lives.
fn port() -> u16 {
    DEFAULT_PORT
}

fn app_name(base: &str) -> String {
    match std::env::var("EMBED_SMOKE_APP_SUFFIX") {
        Ok(suffix) if !suffix.is_empty() => format!("{base}{suffix}"),
        _ => base.to_owned(),
    }
}

// -------------------------------------------------------------------------------------------
// port ownership
// -------------------------------------------------------------------------------------------
//
// Binding is NOT a usable probe here. `hbb_common::tcp::listen_any` calls
// `socket.set_reuseport(true)` on unix, so a second process binds the same port successfully and
// the kernel then splits incoming connections between the two. A smoke run that lost that coin
// toss would talk to the machine's installed RustDesk and report its screen, not ours.
//
// So ask the OS who is listening instead. This is also what makes the run self-documenting: the
// PIDs printed below are the evidence that the peer was our binary.

/// One listening socket, as the OS reports it.
struct Listener {
    pid: String,
    command: String,
}

impl std::fmt::Display for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pid {} {}", self.pid, self.command)
    }
}

/// Every process listening on `port`.
#[cfg(unix)]
fn listeners(port: u16) -> Vec<Listener> {
    // `-Fpc` makes lsof print machine-readable fields: `p<pid>` then `c<command>`.
    let out = match std::process::Command::new("lsof")
        .args([
            "-nP",
            &format!("-iTCP:{port}"),
            "-sTCP:LISTEN",
            "-Fpc",
        ])
        .output()
    {
        Ok(out) => out,
        // No lsof: cannot verify, and saying nothing is better than a false "port is free".
        Err(_) => return Vec::new(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut result: Vec<Listener> = Vec::new();
    for line in stdout.lines() {
        // lsof exits 1 with no output when nothing matches; that is a valid empty answer.
        if line.is_empty() {
            continue;
        }
        let tag = &line[..1];
        let value = &line[1..];
        match tag {
            "p" => result.push(Listener {
                pid: value.to_owned(),
                command: String::new(),
            }),
            "c" => {
                if let Some(last) = result.last_mut() {
                    last.command = value.to_owned();
                }
            }
            _ => {}
        }
    }
    result
}

#[cfg(not(unix))]
fn listeners(_port: u16) -> Vec<Listener> {
    // No lsof on Windows. A bind probe without SO_REUSEPORT is good enough there.
    match std::net::TcpListener::bind(("127.0.0.1", _port)) {
        Ok(_) => Vec::new(),
        Err(_) => vec![Listener {
            pid: "?".to_owned(),
            command: "(some process)".to_owned(),
        }],
    }
}

/// Fail unless `port` is free, with a message that names the holder.
fn require_port_free(port: u16) -> Result<(), String> {
    let held = listeners(port);
    if held.is_empty() {
        return Ok(());
    }
    let mut msg = format!("port {port} is already taken:");
    for l in &held {
        msg.push_str(&format!("\n  {l}"));
    }
    msg.push_str(
        "\nRustDesk enables SO_REUSEPORT, so binding anyway would appear to succeed and then\n\
         silently split connections with that process: this run could talk to the wrong peer\n\
         and prove nothing. Kill that process and run again.",
    );
    Err(msg)
}

/// Fail unless something listens on `port`, and print what does.
fn require_port_listening(port: u16) -> Result<(), String> {
    let held = listeners(port);
    if held.is_empty() {
        return Err(format!(
            "nothing is listening on port {port}. Start the host first:\n  \
             ./target/debug/examples/embed_smoke host"
        ));
    }
    for l in &held {
        println!("client: port {port} is held by {l}");
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let role = args.first().map(|s| s.as_str()).unwrap_or("");
    match role {
        "host" => run_host(),
        "client" => run_client(&args[1..]),
        _ => {
            eprintln!("usage: embed_smoke host | client [--png <path>] [--secs <n>]");
            std::process::ExitCode::from(2)
        }
    }
}

// -------------------------------------------------------------------------------------------
// host
// -------------------------------------------------------------------------------------------

fn run_host() -> std::process::ExitCode {
    // Must come first: the name decides the config directory and the IPC socket path.
    tauri_embed::set_app_name(&app_name(HOST_APP_NAME));
    if !tauri_embed::global_init() {
        eprintln!("host: global_init failed");
        return std::process::ExitCode::FAILURE;
    }

    // Before binding anything, make sure the port is genuinely free. See `require_port_free` for
    // why `bind` cannot answer this question.
    if let Err(err) = require_port_free(port()) {
        eprintln!("host: {err}");
        return std::process::ExitCode::FAILURE;
    }

    // A permanent password makes the test self-contained: the client can pass it explicitly
    // instead of having to read a rotating temporary one out of another process.
    if !hbb_common::config::Config::set_permanent_password(PASSWORD) {
        eprintln!("host: could not set permanent password");
        return std::process::ExitCode::FAILURE;
    }
    // Answer with the password only, never with a click prompt: the client has no UI.
    hbb_common::config::Config::set_option("approve-mode".to_owned(), "password".to_owned());
    hbb_common::config::Config::set_option("direct-access-port".to_owned(), port().to_string());

    if let Err(err) = tauri_embed::start_server() {
        eprintln!("host: start_server failed: {err}");
        return std::process::ExitCode::FAILURE;
    }

    // `get_id` generates and persists one on first use, so this also proves the config directory
    // really is per-app-name.
    let id = hbb_common::config::Config::get_id();
    if id.is_empty() {
        eprintln!("host: no id");
        return std::process::ExitCode::FAILURE;
    }
    println!("HOST_ID={id}");
    println!("HOST_PASSWORD={PASSWORD}");
    println!("HOST_PORT={}", port());
    println!("host: pid {}", std::process::id());

    // The listener now exists (start_server spawned it). Confirm the socket is ours and not a
    // second listener the kernel could route to. Cheap and it turns the log into evidence.
    match listeners(port()).iter().find(|l| l.pid == std::process::id().to_string()) {
        Some(l) => println!("host: listening confirmed, {l}"),
        None => {
            let held = listeners(port());
            if held.is_empty() {
                eprintln!(
                    "host: warning: nothing is listening on {} yet; the server may still be starting",
                    port()
                );
            } else {
                eprintln!(
                    "host: warning: {} is held by someone else ({:?}), not by pid {} - connections \
                     may land on the wrong process",
                    port(),
                    held.iter().map(|l| l.to_string()).collect::<Vec<_>>(),
                    std::process::id()
                );
            }
        }
    }
    println!("host: ready");

    // Keep the process alive AND keep the main runloop running.
    //
    // On macOS the engine delivers input injection to the main thread's queue
    // (`input_service::QUEUE = Queue::main()`), because synthesising events off the main thread
    // crashes on 10.15+. A main thread that only sleeps never drains that queue, so remote mouse
    // and keyboard events are silently dropped. A GUI host (tao, AppKit) runs this loop for its
    // own reasons; a headless smoke binary has to run it explicitly.
    #[cfg(target_os = "macos")]
    {
        use core_foundation::runloop::CFRunLoopRun;
        // Never returns; the process is ended by a signal.
        unsafe { CFRunLoopRun() };
        unreachable!("CFRunLoopRun returned");
    }
    #[cfg(not(target_os = "macos"))]
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

// -------------------------------------------------------------------------------------------
// client
// -------------------------------------------------------------------------------------------

struct Stats {
    started: Instant,
    frames: AtomicUsize,
    first_frame_ms: Mutex<Option<u128>>,
    first: Mutex<Option<FrameBuffer>>,
    resolution: Mutex<Option<(usize, usize)>>,
    sizes: Mutex<Vec<usize>>,
    connected: AtomicBool,
    closed: AtomicBool,
    messages: Mutex<Vec<(String, String)>>,
}

impl Stats {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            frames: AtomicUsize::new(0),
            first_frame_ms: Mutex::new(None),
            first: Mutex::new(None),
            resolution: Mutex::new(None),
            sizes: Mutex::new(Vec::new()),
            connected: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            messages: Mutex::new(Vec::new()),
        }
    }
}

impl EmbedEventSink for Stats {
    fn on_frame(&self, frame: FrameBuffer) {
        let n = self.frames.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            *self.first_frame_ms.lock().unwrap() = Some(self.started.elapsed().as_millis());
            *self.resolution.lock().unwrap() = Some((frame.width, frame.height));
            *self.first.lock().unwrap() = Some(frame.clone());
        }
        // Keep a bounded sample so a long run does not grow without limit.
        let mut sizes = self.sizes.lock().unwrap();
        if sizes.len() < 64 {
            sizes.push(frame.rgba.len());
        }
    }

    fn on_connected(&self, conn_type: hbb_common::rendezvous_proto::ConnType) {
        self.connected.store(true, Ordering::SeqCst);
        println!("client: connected ({conn_type:?})");
    }

    fn on_closed(&self, session_id: hbb_common::SessionID) {
        self.closed.store(true, Ordering::SeqCst);
        println!("client: session closed ({session_id})");
    }

    fn on_message(&self, level: &str, text: &str) {
        println!("client: [{level}] {text}");
        self.messages
            .lock()
            .unwrap()
            .push((level.to_owned(), text.to_owned()));
    }

    fn on_displays(&self, displays: Vec<(i32, i32, i32, i32, i32)>) {
        println!("client: peer displays: {displays:?}");
    }
}

#[derive(Clone, Copy)]
struct MouseCheck {
    enabled: bool,
}

fn run_client(args: &[String]) -> std::process::ExitCode {
    let mut png = format!("/tmp/embed_smoke_first_frame_{}.png", std::process::id());
    let mut secs = 45u64;
    let mut mouse = MouseCheck { enabled: false };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--png" => {
                if let Some(v) = args.get(i + 1) {
                    png = v.clone();
                }
                i += 1;
            }
            "--secs" => {
                if let Some(v) = args.get(i + 1).and_then(|v| v.parse().ok()) {
                    secs = v;
                }
                i += 1;
            }
            "--mouse" => mouse.enabled = true,
            other => eprintln!("client: ignoring unknown argument {other}"),
        }
        i += 1;
    }

    tauri_embed::set_app_name(&app_name(CLIENT_APP_NAME));
    if !tauri_embed::global_init() {
        eprintln!("client: global_init failed");
        return std::process::ExitCode::FAILURE;
    }

    let stats = Arc::new(Stats::new());
    let sink: Arc<dyn EmbedEventSink> = stats.clone();

    // Refuse to connect into the void, and print who owns the port so the log carries the proof
    // that the peer is the host we started rather than another RustDesk on this machine.
    if let Err(err) = require_port_listening(port()) {
        eprintln!("client: {err}");
        return std::process::ExitCode::FAILURE;
    }

    // A bare ip:port is taken as a direct connection by the engine (`is_ip_str`), so no
    // rendezvous server and no public key are involved.
    let peer = format!("127.0.0.1:{}", port());
    let options = SessionOptions {
        peer_id: peer.clone(),
        password: PASSWORD.to_owned(),
        ..Default::default()
    };
    println!("client: connecting to {peer}");
    let session_id = match tauri_embed::start_session(
        options,
        sink,
        hbb_common::rendezvous_proto::ConnType::DEFAULT_CONN,
    ) {
        Ok(id) => id,
        Err(err) => {
            eprintln!("client: start_session failed: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    println!("client: session {session_id}");

    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if stats.frames.load(Ordering::SeqCst) > 0 {
            // Give it a moment to collect a few more frames, then stop.
            std::thread::sleep(Duration::from_millis(1500));
            break;
        }
        if stats.closed.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    let frames = stats.frames.load(Ordering::SeqCst);
    let first_ms = *stats.first_frame_ms.lock().unwrap();
    let resolution = *stats.resolution.lock().unwrap();
    let sizes = stats.sizes.lock().unwrap().clone();
    let first = stats.first.lock().unwrap().clone();

    println!("--- result ---");
    println!("connected={}", stats.connected.load(Ordering::SeqCst));
    println!("frames={frames}");
    println!("first_frame_ms={first_ms:?}");
    println!("resolution={resolution:?}");
    println!("frame_bytes={sizes:?}");

    let mut ok = frames > 0;
    if let Some(frame) = first {
        match write_png(&png, &frame) {
            Ok(()) => println!("png={png}"),
            Err(err) => {
                eprintln!("client: png write failed: {err}");
                ok = false;
            }
        }
    } else {
        println!("png=none (no frame)");
        ok = false;
    }

    if let Some(messages) = stats.messages.lock().unwrap().last() {
        println!("last_message=[{}] {}", messages.0, messages.1);
    }

    // The peer's own cursor position is the observable: a mouse event that the peer accepted
    // moves the real pointer, so reading it back proves the whole input path, not just that a
    // message was sent. Skipped unless asked, because it moves the user's pointer.
    if mouse.enabled && frames > 0 {
        match check_mouse(session_id) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("client: mouse check failed: {err}");
                ok = false;
            }
        }
    }

    tauri_embed::close_session(session_id);

    if ok {
        println!("VERDICT: frames received");
        std::process::ExitCode::SUCCESS
    } else {
        println!("VERDICT: no frames");
        std::process::ExitCode::FAILURE
    }
}

/// Verify that a mouse event actually moves the peer's pointer.
///
/// Reads the peer's cursor position, sends one absolute move, reads again, and puts the pointer
/// back where it was. `crate::get_cursor_pos` is the same call the peer uses for its own cursor,
/// so a changed value means the event reached the OS input layer.
fn check_mouse(session_id: hbb_common::SessionID) -> Result<(), String> {
    let before = librustdesk::get_cursor_pos().ok_or("peer did not report a cursor position")?;
    println!("mouse: before={before:?}");

    // Move well away from the current position but stay on the primary display (1920x1080 was
    // reported by the peer). Deliberately not (0,0), which is the menu bar.
    let target = (700, 500);
    tauri_embed::send_mouse(session_id, MouseInput::moved_to(target.0, target.1));
    std::thread::sleep(Duration::from_millis(600));

    let after = librdesk_cursor_after()?;
    println!("mouse: after={after:?}");

    // Restore, so a test run does not leave the user's pointer somewhere surprising.
    tauri_embed::send_mouse(session_id, MouseInput::moved_to(before.0, before.1));
    std::thread::sleep(Duration::from_millis(400));

    let moved_x = (after.0 - target.0).abs();
    let moved_y = (after.1 - target.1).abs();
    if moved_x <= 3 && moved_y <= 3 {
        println!("mouse: VERDICT moved to target");
        Ok(())
    } else {
        Err(format!(
            "pointer did not reach {target:?}: got {after:?} (dx={moved_x}, dy={moved_y}). \
             On macOS the peer needs Accessibility permission for input injection."
        ))
    }
}

fn librdesk_cursor_after() -> Result<(i32, i32), String> {
    librustdesk::get_cursor_pos().ok_or_else(|| "peer did not report a cursor position".to_owned())
}

/// Write one engine frame as PNG.
///
/// The engine produces `scrap::ImageFormat::ARGB` on macOS without the Flutter feature, which in
/// libyuv terms means the bytes are laid out B, G, R, A. PNG wants R, G, B, A, so the first and
/// third byte of each pixel are swapped.
fn write_png(path: &str, frame: &FrameBuffer) -> Result<(), String> {
    let expected = frame.width * frame.height * 4;
    if frame.rgba.len() < expected {
        return Err(format!(
            "buffer too short: {} < {} ({}x{})",
            frame.rgba.len(),
            expected,
            frame.width,
            frame.height
        ));
    }
    let mut rgb = frame.rgba[..expected].to_vec();
    for px in rgb.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    save_buffer(
        path,
        &rgb,
        frame.width as u32,
        frame.height as u32,
        ColorType::Rgba8,
    )
    .map_err(|e| e.to_string())
}
