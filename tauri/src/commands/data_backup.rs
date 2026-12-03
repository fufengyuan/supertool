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
// =================== 数据库自动快照（不是「自动备份」功能）===================

/// 列出 `supertool.db.auto-bak-*` 快照。
///
/// ⚠️ 与「自动备份」(`auto_backup_*`) 是**两个独立机制**：
/// 快照由 `Database::new()` 在打开库时触发（升级/迁移保护），
/// 老用户曾被它悄悄复制出 4GB 而界面上关掉的却是另一个开关。
#[tauri::command(rename_all = "camelCase")]
pub fn db_auto_snapshot_list() -> Result<serde_json::Value, String> {
    let db = supertool_core::logic::data_dir::resolve_data_dir().join("supertool.db");
    let snaps = supertool_core::db::list_auto_snapshots(&db);
    let total: u64 = snaps.iter().map(|(_, s)| *s).sum();
    Ok(serde_json::json!({
        "disabled": supertool_core::db::auto_snapshot_disabled(&db),
        "maxBytes": supertool_core::db::MAX_SNAPSHOT_BYTES,
        "keep": supertool_core::db::MAX_SNAPSHOT_KEEP,
        "totalBytes": total,
        "totalText": format_bytes(total),
        "snapshots": snaps.iter().map(|(p, s)| serde_json::json!({
            "path": p.to_string_lossy(),
            "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "sizeBytes": s,
            "sizeText": format_bytes(*s),
        })).collect::<Vec<_>>(),
    }))
}

/// 开启/关闭数据库自动快照（写 `.no-auto-bak` 标记文件）。
#[tauri::command(rename_all = "camelCase")]
pub fn db_auto_snapshot_set_disabled(disabled: bool) -> Result<serde_json::Value, String> {
    let db = supertool_core::logic::data_dir::resolve_data_dir().join("supertool.db");
    supertool_core::db::set_auto_snapshot_disabled(&db, disabled)?;
    log::info!("[Database] 自动快照已{}", if disabled { "关闭" } else { "开启" });
    Ok(serde_json::json!({ "success": true, "disabled": disabled }))
}

/// 删除所有自动快照，返回释放空间。
#[tauri::command(rename_all = "camelCase")]
pub fn db_auto_snapshot_clear() -> Result<serde_json::Value, String> {
    let db = supertool_core::logic::data_dir::resolve_data_dir().join("supertool.db");
    let (freed, count) = supertool_core::db::clear_auto_snapshots(&db);
    log::info!("[Database] 已清理 {} 份自动快照，释放 {}", count, format_bytes(freed));
    Ok(serde_json::json!({
        "success": true,
        "removed": count,
        "freedBytes": freed,
        "freedText": format_bytes(freed),
    }))
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}
