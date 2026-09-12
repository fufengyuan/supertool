//! git_sync 命令的 tauri 薄壳：业务实现已全部下沉 `supertool_core::commands_git_sync`。
//! 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值）逐字节不变。

use supertool_core::commands_git_sync as core_git_sync;
use supertool_core::logic::CoreService;
use tauri::State;

/// Get current git sync status and configuration
#[tauri::command(rename_all = "camelCase")]
pub async fn git_sync_status(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] git_sync_status() called");
    core_git_sync::git_sync_status_core(&core).await
}

/// Save git sync configuration
#[tauri::command(rename_all = "camelCase")]
pub async fn git_sync_configure(
    core: State<'_, CoreService>,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] git_sync_configure() called");
    core_git_sync::git_sync_configure_core(&core, params).await
}

/// Initialize a git repo in the app data directory and set the remote
#[tauri::command(rename_all = "camelCase")]
pub async fn git_sync_init(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] git_sync_init() called");
    core_git_sync::git_sync_init_core(&core).await
}

/// Perform git pull from remote
#[tauri::command(rename_all = "camelCase")]
pub async fn git_sync_pull(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] git_sync_pull() called");
    core_git_sync::git_sync_pull_core(&core).await
}

/// Perform git add, commit, and push
#[tauri::command(rename_all = "camelCase")]
pub async fn git_sync_push(core: State<'_, CoreService>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] git_sync_push() called");
    core_git_sync::git_sync_push_core(&core).await
}