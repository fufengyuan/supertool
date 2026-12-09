#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use librustdesk::*;

#[cfg(any(target_os = "android", target_os = "ios", feature = "flutter"))]
fn main() {
    if !common::global_init() {
        eprintln!("Global initialization failed.");
        return;
    }
    common::test_rendezvous_server();
    common::test_nat_type();
    common::global_clean();
}

// Headless embedding (`tauri-embed`): no sciter UI to start, and no tray (the Tauri host owns
// the main thread and its own event loop). The interesting entry points live in
// `librustdesk::tauri_embed`; this binary only exists because Cargo always builds `src/main.rs`.
#[cfg(all(
    not(any(target_os = "android", target_os = "ios", feature = "flutter")),
    feature = "tauri-embed"
))]
fn main() -> std::process::ExitCode {
    // The binary is a standalone smoke test: it must not share config, IPC or ports with a
    // RustDesk installation on the same machine. The app name drives all three.
    let app_name = std::env::var("RUSTDESK_EMBED_APP_NAME")
        .unwrap_or_else(|_| "RustDeskTauriEmbed".to_owned());
    // Must run before `common::global_init()`: the name selects the config directory and the
    // IPC socket path, both of which are resolved during initialisation.
    librustdesk::tauri_embed::set_app_name(&app_name);
    if !common::global_init() {
        eprintln!("Global initialization failed.");
        return std::process::ExitCode::FAILURE;
    }
    common::test_rendezvous_server();
    common::test_nat_type();
    if let Err(err) = librustdesk::tauri_embed::start_server() {
        eprintln!("Failed to start host server: {err}");
        return std::process::ExitCode::FAILURE;
    }
    // Park forever: the server runs on its own thread, and the real frontend is the Tauri app
    // that links this crate rather than this binary.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

#[cfg(all(
    not(any(target_os = "android", target_os = "ios", feature = "flutter")),
    not(feature = "tauri-embed")
))]
fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    if let Some(exit_code) = platform::handle_service_control() {
        return exit_code;
    }
    #[cfg(all(windows, not(feature = "inline")))]
    unsafe {
        winapi::um::shellscalingapi::SetProcessDpiAwareness(2);
    }
    // Preserve command failures, notably verified macOS offline update failures,
    // as a non-zero process exit status for CLI callers.
    let exit_code = match crate::core_main::core_main() {
        Some(crate::core_main::CoreMainAction::StartUi(mut args)) => {
            ui::start(&mut args);
            std::process::ExitCode::SUCCESS
        }
        Some(crate::core_main::CoreMainAction::ExitFailure(err)) => {
            eprintln!("Command failed: {err}");
            hbb_common::log::error!("Command failed: {err}");
            std::process::ExitCode::FAILURE
        }
        None => std::process::ExitCode::SUCCESS,
    };
    common::global_clean();
    exit_code
}
