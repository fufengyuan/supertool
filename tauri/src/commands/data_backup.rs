//! data_backup 命令的 tauri 薄壳：业务实现已下沉 `supertool_core::commands_data_backup`。
//! 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值）逐字节不变。
//!
//! ## 对话框保留在薄壳
//! export_all_data / export_data / import_json 依赖 `app.dialog()` 弹系统文件选择框
//! （GUI 专用交互，core 不依赖 tauri）。薄壳保留原对话框逻辑，对话框选完路径后
//! 调用 core 的 `*_core` 实现完成实际工作。

use supertool_core::commands_data_backup as core_backup;
use tauri_plugin_dialog::DialogExt;

#[tauri::command(rename_all = "camelCase")]
pub async fn export_all_data(
    app: tauri::AppHandle,
    core: tauri::State<'_, supertool_core::logic::CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] export_all_data() called");

    let default_name = supertool_core::commands_data_backup::backup_default_name();

    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_title("导出完整备份")
        .set_file_name(&default_name)
        .add_filter("SuperTool Backup", &["stbackup"])
        .save_file(move |file_path: Option<tauri_plugin_dialog::FilePath>| {
            let _ = tx.send(file_path);
        });

    let file_path = rx.recv().map_err(|e| format!("Dialog error: {}", e))?;
    let file_path = file_path.ok_or("用户取消了导出")?;
    let path_str = file_path
        .as_path()
        .ok_or("无法获取文件路径")?
        .to_string_lossy()
        .to_string();

    core_backup::export_all_data_core(&core, &path_str).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn export_data(
    app: tauri::AppHandle,
    core: tauri::State<'_, supertool_core::logic::CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] export_data() called");
    export_all_data(app, core).await
}

#[tauri::command]
pub async fn import_json(
    app: tauri::AppHandle,
    core: tauri::State<'_, supertool_core::logic::CoreService>,
    import_mode: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] import_json() called");

    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .add_filter("SuperTool Backup", &["stbackup"])
        .pick_file(move |file_path: Option<tauri_plugin_dialog::FilePath>| {
            let _ = tx.send(file_path);
        });

    let file_path = rx.recv().map_err(|e| format!("Dialog error: {}", e))?;
    let file_path = file_path.ok_or("用户取消了导入")?;
    let path_str = file_path
        .as_path()
        .ok_or("无法获取文件路径")?
        .to_string_lossy()
        .to_string();

    core_backup::import_json_core(&core, &path_str, import_mode).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn import_all_data(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
    data: serde_json::Value,
    mode: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] import_all_data() called");
    core_backup::import_all_data_core(&core, data, mode).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_app_path(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_app_path() called");
    core_backup::get_app_path_core(&core).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn export_csv(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] export_csv() called");
    core_backup::export_csv_core(&core).await
}