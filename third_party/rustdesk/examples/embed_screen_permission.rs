//! Report the screen-recording permission state, and optionally ask for it.
//!
//! Exists so the three states can be distinguished from a shell, without the Tauri app: whether
//! macOS has recorded a grant, whether capture actually works right now, and why it does not.
//!
//! ```text
//! cargo build --example embed_screen_permission --features tauri-embed --no-default-features
//! ./target/debug/examples/embed_screen_permission            # report only, never prompts
//! ./target/debug/examples/embed_screen_permission --request   # trigger the system prompt
//! ./target/debug/examples/embed_screen_permission --info      # full ServerInfo as JSON
//! ```
//!
//! The distinction it demonstrates is the point:
//!
//! * `authorized` is what the TCC database says. It can be true while capture still fails, which
//!   is exactly the case for an adhoc-signed binary whose CDHash changes on every packaging run:
//!   the grant is recorded for a stale identity.
//! * `ok` is whether a display stream could be created and started.

use librustdesk::tauri_embed;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let request = args.iter().any(|a| a == "--request");
    let info = args.iter().any(|a| a == "--info");
    let app_name = std::env::var("RUSTDESK_EMBED_APP_NAME")
        .unwrap_or_else(|_| "RustDeskTauriEmbed".to_owned());

    tauri_embed::set_app_name(&app_name);
    if !tauri_embed::global_init() {
        eprintln!("global_init failed");
        return std::process::ExitCode::FAILURE;
    }

    if request {
        // Fire and forget: the engine's prompt call returns the state from *before* the request,
        // so its value is meaningless. Re-read the state below instead.
        tauri_embed::request_screen_capture_access();
        println!("requested: the system prompt (if any) has been triggered.");
        println!("(the state below was read again, not taken from the request)");
    }

    let probed = tauri_embed::probe_screen_capture();
    let (authorized, ok, detail) = (probed.authorized, probed.ok, probed.detail);
    println!("app_name        = {app_name}");
    println!("authorized      = {authorized}   (TCC bookkeeping; CGPreflightScreenCaptureAccess)");
    println!("ok              = {ok}   (display stream created and started)");
    println!("detail          = {:?}", detail.as_str());
    println!();
    println!("state           = {}", describe(authorized, ok));

    if info {
        println!();
        match serde_json::to_string_pretty(&tauri_embed::get_server_info()) {
            Ok(json) => println!("{json}"),
            Err(err) => eprintln!("serialize failed: {err}"),
        }
    }

    // Exit 0 whenever the probe ran. A false result is information, not a failure of this binary.
    std::process::ExitCode::SUCCESS
}

/// Name the combination, so the log is readable without memorising the truth table.
///
/// Careful with the wording: `ok` means a display stream was created *and started*. It
/// does **not** mean frames are flowing — `test_create_capturer` returns as soon as `start`
/// succeeds, without waiting for a frame callback. So "stream opened", not "capturing".
fn describe(authorized: bool, ok: bool) -> &'static str {
    match (authorized, ok) {
        (true, true) => "OK: authorized and the display stream opened",
        (false, false) => "NOT AUTHORIZED: user must enable in System Settings",
        (true, false) => {
            "AUTHORIZED BUT STREAM FAILED: signature problem (adhoc CDHash), not a switch problem"
        }
        (false, true) => "STREAM OPENED WITHOUT GRANT: unexpected, report this",
    }
}
