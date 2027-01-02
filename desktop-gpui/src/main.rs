#![recursion_limit = "256"]

//! SuperTool Lite (M1) — GPUI 独立验证壳。
//!
//! 与现有 Tauri 桌面端 / Vue Web 端完全并行，共享 `supertool-core`，
//! 使用隔离数据目录 `~/.supertool-lite`（可用 `SUPERTOOL_LITE_DATA_DIR` 覆盖）。

mod ai_sessions;
mod lunar;
mod icons;
mod ai_state;
mod ai_tools;
mod ai_view;
mod bridge;
mod calendar;
mod cicd_state;
mod cicd_wizard;
mod cicd_view;
mod w4_state;
mod git_view;
mod logs_view;
mod audit_view;
mod w5_state;
mod alert_view;
mod messages_common;
mod messages_lan;
mod messages_localsend;
mod messages_remote;
mod messages_view;
mod backup_view;
mod backup_view_aligned;
mod nginx_view;
mod w6_state;
mod devtools_logic;
mod devtools_extra;
mod dropdown;
mod file_picker;
mod w7_state;
mod vpn_view;
mod disk_cleaner_view;
mod devtools_view;
mod notes_view;
mod monitor;
mod mx_style;
mod ui_icons;
mod snippets;
mod mfa_view;
mod accounting_view;
mod weekly_view;
mod more_hub_view;
mod project_state;
mod project_view;
#[cfg(test)]
mod crud_tests;
mod db_bench;
mod db_conn_state;
mod db_history;
mod db_sql;
mod db_state;
mod db_table;
mod db_view;
mod mock_sse;
mod overview_view;
mod server_view;
mod server_state;
mod settings_view;
mod sftp_helper;
mod shell;
mod tab_state;
mod terminal_emulator;
mod terminal_ime;
mod terminal_keys;
mod terminal_panels;
mod terminal_search;
mod terminal_view;
mod theme;
mod todo_state;
mod todo_view;
mod ui_style;

use bridge::CoreBridge;
use gpui_kit::{
    AppContext, Bounds, Point, Size, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px,
};
use shell::LiteShell;

/// 集成冒烟模式：守卫以 `SUPERTOOL_LITE_P4_DEMO=""` 且隔离数据目录
/// `/tmp/integrate-smoke-<feature>` 启动，只验证 CoreService 初始化并期望
/// 进程干净退出；正常启动、QA 隔离环境和所有 demo 钩子均不命中该分支。
fn integration_smoke_mode(p4_demo: Option<&str>, data_dir: Option<&str>) -> bool {
    matches!(p4_demo, Some(""))
        && data_dir
            .and_then(|d| std::path::Path::new(d).file_name())
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with("integrate-smoke-"))
            .unwrap_or(false)
}

fn main() {
    let bridge = match CoreBridge::isolated() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("[desktop-gpui] 初始化 CoreBridge 失败: {}", e);
            std::process::exit(1);
        }
    };
    eprintln!(
        "[desktop-gpui] CoreService 就绪，隔离数据目录: {}",
        bridge.core().app_dir().display()
    );
    let p4_demo = std::env::var("SUPERTOOL_LITE_P4_DEMO").ok();
    let data_dir = std::env::var("SUPERTOOL_LITE_DATA_DIR").ok();
    if integration_smoke_mode(p4_demo.as_deref(), data_dir.as_deref()) {
        eprintln!("[desktop-gpui] 集成冒烟自检通过，干净退出");
        return;
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            // 内嵌 MyXterm 同款 JetBrains Mono 字体（终端与等宽界面文本）。
            let _ = cx.text_system().add_fonts(vec![
                std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
                std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf")),
                std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf")),
            ]);
            gpui_kit::init(cx);
            let prefs = theme::load_prefs(bridge.core().app_dir());
            theme::apply_theme_with_prefs(cx, &prefs);
            let bridge = bridge.clone();
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::new(px(80.), px(60.)),
                        size: Size {
                            width: px(1280.),
                            height: px(820.),
                        },
                    })),
                    titlebar: Some(TitlebarOptions {
                        title: Some("SuperTool Lite (GPUI)".into()),
                        appears_transparent: false,
                        traffic_light_position: None,
                    }),
                    window_min_size: Some(Size {
                        width: px(900.),
                        height: px(600.),
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| LiteShell::new(window, cx, bridge.clone())),
            )
            .detach_and_log_err(cx);
        });
}

#[cfg(test)]
mod tests {
    use super::integration_smoke_mode;

    #[test]
    fn integration_smoke_requires_empty_hook_and_smoke_data_dir() {
        assert!(integration_smoke_mode(Some(""), Some("/tmp/integrate-smoke-F04-database")));
        assert!(!integration_smoke_mode(Some("db-form"), Some("/tmp/integrate-smoke-F04-database")));
        assert!(!integration_smoke_mode(None, Some("/tmp/integrate-smoke-F04-database")));
        assert!(!integration_smoke_mode(Some(""), Some("/tmp/lite-F04-database/data")));
        assert!(!integration_smoke_mode(Some(""), None));
    }
}
