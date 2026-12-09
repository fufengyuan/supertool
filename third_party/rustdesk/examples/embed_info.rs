//! Print [`librustdesk::tauri_embed::get_server_info`] once and exit.
//!
//! Exists for two reasons: it proves the diagnostics accessor works (the bridge will expose it to
//! the frontend), and it lets a test see the recorded IPC state from a *separate* process, which
//! is what makes the "second instance does not kill the host" case checkable rather than inferred
//! from exit codes alone.
//!
//! ```text
//! cargo build --example embed_info --features tauri-embed --no-default-features
//! RUSTDESK_EMBED_APP_NAME=RDHostA1 ./target/debug/examples/embed_info --serve
//! RUSTDESK_EMBED_APP_NAME=RDHostA1 ./target/debug/examples/embed_info        # report only
//! ```
//!
//! Without `--serve` it starts nothing: it initialises config under that app name and prints what
//! the engine currently believes. With `--serve` it starts the host server (which is what makes an
//! IPC collision happen when another instance already holds the socket), waits briefly for the
//! state to settle, then prints the same report.

use librustdesk::tauri_embed;

fn main() -> std::process::ExitCode {
    let serve = std::env::args().any(|a| a == "--serve");
    let app_name = std::env::var("RUSTDESK_EMBED_APP_NAME")
        .unwrap_or_else(|_| "RustDeskTauriEmbed".to_owned());

    tauri_embed::set_app_name(&app_name);
    if !tauri_embed::global_init() {
        eprintln!("global_init failed");
        return std::process::ExitCode::FAILURE;
    }

    if serve {
        if let Err(err) = tauri_embed::start_server() {
            eprintln!("start_server failed: {err}");
            return std::process::ExitCode::FAILURE;
        }
        // The IPC listener is spawned on its own thread inside the server thread; give it enough
        // time to either bind or fail before reading the result.
        std::thread::sleep(std::time::Duration::from_secs(4));
    }

    let info = tauri_embed::get_server_info();
    match serde_json::to_string_pretty(&info) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("serialize failed: {err}");
            return std::process::ExitCode::FAILURE;
        }
    }

    // Report via exit code too, so a shell test does not have to parse JSON.
    if serve && !info.ipc_ok {
        // Expected when another instance holds the socket: the point is that we are still running.
        println!("note: ipc failed but this process is alive (that is the fix working)");
    }
    std::process::ExitCode::SUCCESS
}
