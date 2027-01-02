//! Rind 的 GPUI 页面与逻辑（从 ahjdzx/rind 0.2.5 复制并适配 SuperTool Lite：gpui-kit 1.1 + Linux）。
//! 原 `main.rs` 的独立窗口入口不再使用；由 desktop-gpui 的「磁盘清理」页面实例化 `RindApp`。
pub mod app;
pub mod app_assets;
pub mod apps_page;
pub mod cleanup_page;
pub mod demo;
pub mod history_page;
pub mod icons;
pub mod launch_page;
pub mod model;
pub mod orphans_page;
pub mod overview_page;
pub mod prefs;
pub mod services;
pub mod settings_page;
pub mod space_page;
pub mod store;
pub mod strings;
pub mod ui;

pub use app::RindApp;
pub use services::Services;
