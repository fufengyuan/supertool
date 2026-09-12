//! data_backup 命令层下沉：export_all_data / export_data / import_json /
//! import_all_data / get_app_path / export_csv。
//!
//! 自 `tauri/src/commands/data_backup.rs` 整体下沉。桌面端 IPC 契约（命令名 /
//! 参数名 / 参数序 / 返回值）逐字节不变。
//!
//! ## 与桌面端的差异（GUI 对话框保留在薄壳）
//! export_all_data / export_data / import_json 依赖 `app.dialog()` 弹系统文件选择框，
//! 属 GUI 专用交互，无法下沉。core 侧提供无对话框的等价实现：
//! - `export_all_data_core(app_dir)`：直接导出并写 ZIP 到指定路径；
//! - `import_json_core(path, mode)`：从指定 .stbackup 路径导入。
//! tauri 薄壳保留原对话框逻辑，对话框选完路径后调用 core 实现完成实际工作。

use serde_json::json;

use crate::logic::CoreService;

/// 导出的备份文件名前缀（桌面端对话框默认名与 Web 端导出共用）
pub fn backup_default_name() -> String {
    format!(
        "supertool-backup-{}.stbackup",
        chrono::Local::now().format("%Y-%m-%d")
    )
}

/// 打包全量备份到指定路径（无对话框版）。
/// 与 tauri 版 export_all_data 的对话框之后逻辑逐字一致。
pub async fn export_all_data_core(
    core: &CoreService,
    path_str: &str,
) -> Result<serde_json::Value, String> {
    let data = core.export_all_tables().await?;
    let data_json =
        serde_json::to_string_pretty(&data).map_err(|e| format!("序列化失败: {}", e))?;

    // Compute stats for user feedback
    let table_count = data.as_object().map(|o| o.len()).unwrap_or(0);
    let total_items: usize = data
        .as_object()
        .map(|o| {
            o.values()
                .filter_map(|v| v.as_array().map(|a| a.len()))
                .sum()
        })
        .unwrap_or(0);

    // 提取导出错误作为警告（不计入 table_count）
    let warnings: Vec<String> = data
        .get("_exportErrors")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    // 打包 all-data.json + receipts/，统一走 core（曾内联一份相同 ZIP 逻辑）
    crate::logic::backup::write_backup_zip(&data_json, std::path::Path::new(path_str))?;

    Ok(json!({ "success": true, "path": path_str, "tableCount": table_count, "totalItems": total_items, "warnings": warnings }))
}

/// 从指定 .stbackup 路径导入（无对话框版）。
/// 与 tauri 版 import_json 的对话框之后逻辑逐字一致。
pub async fn import_json_core(
    core: &CoreService,
    path_str: &str,
    import_mode: Option<String>,
) -> Result<serde_json::Value, String> {
    let mode = import_mode.unwrap_or_else(|| "merge".to_string());
    log::info!("[Tauri CMD] import_mode = {}", mode);

    log::info!("[Backup] Importing from: {}", path_str);

    let zip_data = std::fs::read(path_str).map_err(|e| format!("读取文件失败: {}", e))?;
    log::info!("[Backup] ZIP file size: {} bytes", zip_data.len());
    log::info!("[Backup] Import mode: {}", mode);

    // 解包 all-data.json + receipts/，统一走 core 的 read_backup_zip
    let (all_data_json, receipts) =
        crate::logic::backup::read_backup_zip(&zip_data)
            .map_err(|e| format!("ZIP解析失败: {}", e))?;
    log::info!("[Backup] ZIP decode ok, receipts: {}", receipts.len());

    let data: serde_json::Value =
        serde_json::from_str(&all_data_json).map_err(|e| format!("JSON解析失败: {}", e))?;

    // Extract receipt files
    let data_dir = crate::logic::data_dir::resolve_data_dir();
    let receipt_dir = data_dir.join("accounting-receipts");
    for (name, content) in receipts {
        let filename = std::path::Path::new(&name)
            .file_name()
            .ok_or("无效的收据文件路径")?;
        if !receipt_dir.exists() {
            std::fs::create_dir_all(&receipt_dir)
                .map_err(|e| format!("创建收据目录失败: {}", e))?;
        }
        std::fs::write(receipt_dir.join(filename), content)
            .map_err(|e| format!("写入收据文件失败: {}", e))?;
    }

    let (imported, skipped, import_errors, path_rewritten) =
        core.import_all_tables(data, &mode).await?;

    log::info!(
        "[Backup] Import complete: imported={}, skipped={}, pathRewritten={}",
        imported,
        skipped,
        path_rewritten
    );
    if !import_errors.is_empty() {
        log::warn!(
            "[Backup] Import completed with {} errors:",
            import_errors.len()
        );
        for e in &import_errors {
            log::warn!("  - {}", e);
        }
    }
    Ok(json!({
        "success": import_errors.is_empty(),
        "importedCount": imported,
        "skippedCount": skipped,
        "errors": import_errors,
        "pathRewritten": path_rewritten,
    }))
}

pub async fn import_all_data_core(
    core: &CoreService,
    data: serde_json::Value,
    mode: String,
) -> Result<serde_json::Value, String> {
    let (imported, skipped, import_errors, path_rewritten) = core.import_all_tables(data, &mode).await?;
    Ok(json!({
        "success": import_errors.is_empty(),
        "importedCount": imported,
        "skippedCount": skipped,
        "errors": import_errors,
        "pathRewritten": path_rewritten,
    }))
}

pub async fn get_app_path_core(core: &CoreService) -> Result<serde_json::Value, String> {
    let result = core.get_app_path().await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

pub async fn export_csv_core(core: &CoreService) -> Result<serde_json::Value, String> {
    // 统一走 core 的 export_todos_csv（GUI/CLI 曾各写一份相同的待办 CSV 拼接逻辑）
    let csv = core.export_todos_csv().await?;
    Ok(json!({ "success": true, "csv": csv }))
}
