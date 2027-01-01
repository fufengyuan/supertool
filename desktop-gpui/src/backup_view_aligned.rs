//! 数据备份页：对齐 `src/views/backup/DataBackup.vue` + `DbAutoSnapshot.vue`
//! （数据导出 / 数据导入 / 自动备份 / 数据库自动快照 / 数据目录 / Git 数据同步 +
//! Lite 扩展的备份任务/历史；导出/导入/恢复/任务/删除确认统一居中 Modal，
//! 模式单选、路径/文件选择、风险提示、右对齐按钮）。
//!
//! 所有导出/导入/恢复均在 Lite 隔离数据目录与 `/tmp` 测试路径上真实执行，
//! 不触碰生产库 `~/.supertool/supertool.db` 与正式版 `~/.supertool_dir`。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::gpui::relative;
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use super::bridge::CoreBridge;
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{
    border_c, card, color, danger_btn, error_c, modal_card, modal_close_btn, modal_footer,
    modal_header, modal_overlay, modal_title, muted_c, page_bg, primary_btn,
    primary_c, secondary_btn, surface_alt_c, text_c, tinted,
};
use super::w5_state::{
    BackupHistoryRow, BackupTask, ProgressState, apply_backup_progress, format_bytes,
    validate_backup_paths,
};
use chrono::{Datelike, Local, Timelike, Weekday};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

const ICON_DOWNLOAD: &[u8] = include_bytes!("../assets/icons/download.svg");
const ICON_CLOCK: &[u8] = include_bytes!("../assets/icons/clock.svg");
const ICON_REFRESH: &[u8] = include_bytes!("../assets/icons/refresh.svg");
const ICON_UPLOAD: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-upload"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2 -2v-2"/><path d="M7 9l5 -5l5 5"/><path d="M12 4l0 12"/></svg>"#;
const ICON_SAVE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-device-floppy"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M6 4h10l4 4v10a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2"/><path d="M12 14m-2 0a2 2 0 1 0 4 0a2 2 0 1 0 -4 0"/><path d="M14 4l0 4l-6 0l0 -4"/></svg>"#;
const ICON_FOLDER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icon-tabler-folder"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M5 4h4l3 3h7a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-11a2 2 0 0 1 2 -2"/></svg>"#;
const ICON_DATABASE: &[u8] = include_bytes!("../assets/icons/database.svg");

const IMPORT_REPLACE_LABEL: &str = "覆盖（备份覆盖本地，推荐）";
const IMPORT_MERGE_LABEL: &str = "合并（保留本地，跳过重复）";
const IMPORT_MODE_LABELS: [&str; 2] = [IMPORT_REPLACE_LABEL, IMPORT_MERGE_LABEL];
const AUTO_FREQ_LABELS: [&str; 2] = ["每天", "每周"];

#[derive(Clone, Copy)]
enum InputTarget {
    ExportPath,
    ImportPath,
    RestoreFile,
    AutoPath,
    DataDir,
    TaskSource,
    TaskTarget,
}

#[derive(Default)]
struct LoadedBackupState {
    tasks: Vec<BackupTask>,
    history: Vec<BackupHistoryRow>,
    auto_enabled: bool,
    auto_freq: String,
    auto_time: String,
    auto_path: String,
    last_success: String,
    git: GitSyncLoaded,
}

#[derive(Default)]
struct GitSyncLoaded {
    enabled: bool,
    remote_url: String,
    branch: String,
    interval: u64,
    ssh_key: String,
    last_sync: Option<String>,
    status: String,
    error: Option<String>,
}

impl GitSyncLoaded {
    fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            remote_url: s("remote_url"),
            branch: {
                let b = s("branch");
                if b.is_empty() { "main".into() } else { b }
            },
            interval: v.get("interval").and_then(Value::as_u64).unwrap_or(5),
            ssh_key: s("ssh_key"),
            last_sync: v.get("last_sync").and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            status: s("status"),
            error: v.get("error").and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| s.to_string()),
        }
    }
}

struct SnapshotLoaded {
    disabled: bool,
    total_bytes: u64,
    snapshots: Vec<(String, u64)>,
}

fn snapshot_db_path(app_dir: &Path) -> PathBuf {
    app_dir.join("supertool.db")
}

fn load_snapshot_info(app_dir: &Path) -> SnapshotLoaded {
    let db = snapshot_db_path(app_dir);
    let snaps = supertool_core::db::list_auto_snapshots(&db);
    let total_bytes: u64 = snaps.iter().map(|(_, s)| *s).sum();
    SnapshotLoaded {
        disabled: supertool_core::db::auto_snapshot_disabled(&db),
        total_bytes,
        snapshots: snaps
            .into_iter()
            .map(|(p, s)| {
                (
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    s,
                )
            })
            .collect(),
    }
}

fn import_mode_index(mode: &str) -> usize {
    if mode == "merge" { 1 } else { 0 }
}

fn auto_freq_index(freq: &str) -> usize {
    if freq == "weekly" { 1 } else { 0 }
}

fn tone_hex(ty: &str) -> u32 {
    if super::ui_style::is_light_mode() {
        // 浅色主题使用深色语义前景，避免亮绿/亮红/亮黄在白底上对比度不足。
        match ty {
            "success" => 0x047857,
            "error" => 0xb91c1c,
            "warning" => 0xb45309,
            _ => 0x0369a1,
        }
    } else {
        match ty {
            "success" => 0x10b981,
            "error" => 0xf87171,
            "warning" => 0xf59e0b,
            _ => 0x5fc8f5,
        }
    }
}

fn muted_tone_hex() -> u32 {
    super::ui_style::active_theme().muted
}

fn status_banner(
    id: impl Into<ElementId>,
    ty: &str,
    msg: impl Into<gpui_kit::SharedString>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hex = tone_hex(ty);
    div()
        .id(id)
        .px_3()
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(tinted(hex, 0.30))
        .bg(tinted(hex, 0.10))
        .child(Label::new(msg).text_xs().text_color(color(hex)))
}

fn warning_panel(
    id: impl Into<ElementId>,
    msg: impl Into<gpui_kit::SharedString>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    status_banner(id, "warning", msg)
}

fn svg_icon(data: &'static [u8], size: f32, col: gpui_kit::Hsla) -> Icon {
    Icon::default().data(data).size(px(size)).text_color(col)
}

fn format_size_human(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, units[0])
    } else {
        format!("{:.1} {}", v, units[i])
    }
}

fn sanitize_backup_file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "backup".into() } else { s }
}

/// 校验导出/导入/恢复使用的 `.stbackup` 文件路径。
fn validate_backup_file_path(path: &str) -> Result<(), String> {
    let p = path.trim();
    if p.is_empty() {
        return Err("请填写备份文件路径".into());
    }
    if !p.ends_with(".stbackup") {
        return Err("备份文件扩展名必须为 .stbackup".into());
    }
    validate_backup_paths(p, p, None)
}

/// 校验 Lite 数据目录：禁止系统目录、`..` 穿越及原版生产目录 `~/.supertool`。
fn validate_lite_data_dir_path(path: &str) -> Result<(), String> {
    let p = path.trim();
    if p.is_empty() {
        return Ok(());
    }
    if p.contains("..") {
        return Err("安全拦截：路径禁止包含 .. 穿越".into());
    }
    if p.ends_with("/.supertool") || p == ".supertool" || p.contains("/.supertool/") {
        return Err("安全拦截：Lite 数据目录不能指向原版生产目录 .supertool".into());
    }
    if !Path::new(p).is_absolute() {
        return Err("路径必须是绝对路径".into());
    }
    for bad in ["/etc", "/usr", "/bin", "/var/lib"] {
        if p == bad || p.starts_with(&format!("{}/", bad)) {
            return Err(format!("安全拦截：禁止使用系统目录 {}", bad));
        }
    }
    Ok(())
}

/// 纯函数：应用数据目录保存/恢复默认（便于单测直接验证配置文件删除/写入）。
/// - `raw` 为空 ⇒ 删除 `~/.supertool-lite-dir` 并返回默认目录（恢复默认）；
/// - `raw` 非空 ⇒ 确保目录存在并写入配置文件（自定义目录）。
fn apply_lite_data_dir_save(
    raw: &str,
    default_dir: &str,
    cfg: &Path,
) -> Result<(String, bool, String), String> {
    let raw = raw.trim();
    if raw.is_empty() {
        if cfg.exists() {
            std::fs::remove_file(cfg).map_err(|e| format!("删除配置文件失败: {}", e))?;
        }
        return Ok((
            "已恢复默认数据目录，重启应用后生效".to_string(),
            false,
            default_dir.to_string(),
        ));
    }
    let target = PathBuf::from(raw);
    if !target.exists() {
        std::fs::create_dir_all(&target).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    std::fs::write(cfg, raw).map_err(|e| format!("写入配置文件失败: {}", e))?;
    Ok((
        "数据目录已更新，重启应用后生效".to_string(),
        true,
        raw.to_string(),
    ))
}

fn format_export_message(result: &Value) -> (String, String) {
    if result.get("success").and_then(Value::as_bool).unwrap_or(false) {
        let path = result.get("path").and_then(Value::as_str).unwrap_or("");
        let table_count = result.get("tableCount").and_then(Value::as_u64).unwrap_or(1);
        let total_items = result.get("totalItems").and_then(Value::as_u64).unwrap_or(0);
        let warnings: Vec<String> = result
            .get("warnings")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        if !warnings.is_empty() {
            let first: Vec<String> = warnings.iter().take(2).cloned().collect();
            let ellipsis = if warnings.len() > 2 { "..." } else { "" };
            let warn_part = format!(
                "（{} 张表导出失败：{}{}）",
                warnings.len(),
                first.join("、"),
                ellipsis
            );
            (
                "warning".into(),
                format!(
                    "完整备份已导出: {}（{} 个表，{} 条记录）{}",
                    path, table_count, total_items, warn_part
                ),
            )
        } else {
            (
                "success".into(),
                format!(
                    "完整备份已导出: {}（{} 个表，{} 条记录）",
                    path, table_count, total_items
                ),
            )
        }
    } else {
        let err = result
            .get("error")
            .and_then(Value::as_str)
            .or_else(|| result.get("message").and_then(Value::as_str))
            .unwrap_or("未知错误");
        ("error".into(), format!("导出失败: {}", err))
    }
}

fn format_import_message(result: &Value, mode: &str) -> (String, String) {
    let success = result.get("success").and_then(Value::as_bool).unwrap_or(false);
    let imported = result.get("importedCount").and_then(Value::as_u64).unwrap_or(0);
    let skipped = result.get("skippedCount").and_then(Value::as_u64).unwrap_or(0);
    let rewritten = result.get("pathRewritten").and_then(Value::as_u64).unwrap_or(0);
    let errors: Vec<String> = result
        .get("errors")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let skipped_part = if skipped > 0 {
        if mode == "merge" {
            format!("，跳过 {} 条重复数据", skipped)
        } else {
            format!("，跳过 {} 条", skipped)
        }
    } else {
        String::new()
    };
    let rewritten_part = if rewritten > 0 {
        format!("，跨机器路径改写 {} 处", rewritten)
    } else {
        String::new()
    };
    if success {
        (
            "success".into(),
            format!(
                "成功导入 {} 条记录{}{}",
                imported, skipped_part, rewritten_part
            ),
        )
    } else if imported > 0 {
        let err_summary = if !errors.is_empty() {
            let first: Vec<String> = errors.iter().take(2).cloned().collect();
            let ellipsis = if errors.len() > 2 { "..." } else { "" };
            format!("（{} 条错误：{}{}）", errors.len(), first.join("；"), ellipsis)
        } else {
            String::new()
        };
        (
            "warning".into(),
            format!(
                "部分导入成功：导入 {} 条{}{}{}",
                imported, skipped_part, rewritten_part, err_summary
            ),
        )
    } else {
        let detail = if !errors.is_empty() {
            errors.iter().take(3).cloned().collect::<Vec<_>>().join("；")
        } else {
            result
                .get("error")
                .and_then(Value::as_str)
                .or_else(|| result.get("message").and_then(Value::as_str))
                .unwrap_or("未知错误")
                .to_string()
        };
        ("error".into(), format!("导入失败: {}", detail))
    }
}

fn format_git_sync_time_at(iso: &str, now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::DateTime;
    match DateTime::parse_from_rfc3339(iso) {
        Ok(dt) => {
            let d = dt.with_timezone(&chrono::Local);
            let mins = now.signed_duration_since(d).num_minutes();
            if mins < 1 {
                "刚刚".into()
            } else if mins < 60 {
                format!("{} 分钟前", mins)
            } else if mins < 24 * 60 {
                format!("{} 小时前", mins / 60)
            } else {
                d.format("%Y/%m/%d").to_string()
            }
        }
        Err(_) => iso.to_string(),
    }
}

fn format_git_sync_time(iso: &str) -> String {
    format_git_sync_time_at(iso, chrono::Local::now())
}

fn git_status_ok(status: &str) -> bool {
    matches!(status, "ok" | "synced" | "initialized")
}

fn import_mode_warning(mode: &str) -> &'static str {
    if mode == "merge" {
        "合并导入仅补充本地缺失数据，本地已有的同 ID 记录会保留；建议导入前在「数据导出」保存当前数据备份。"
    } else {
        "覆盖导入会先清空备份中包含的数据表（含 settings）再写入备份内容，本地独有记录会被移除且不可撤销；建议先在「数据导出」保存当前数据备份。跨机器备份的路径会自动改写为本机目录。"
    }
}

fn format_auto_backup_last_success(raw: &str) -> Option<(String, String)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let text = match chrono::DateTime::parse_from_rfc3339(s) {
        Ok(dt) => dt
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string(),
        Err(_) => s.to_string(),
    };
    Some(("success".to_string(), format!("自动备份成功: {}", text)))
}

// ==================== 自动备份后台定时守护（Lite 本地真实实现） ====================
//
// 语义对齐原版 `tauri/src/auto_backup.rs`：每 10 分钟 tick，到点（本地 HH:MM >= 设定时间）
// 后静默执行 `core.run_auto_backup(path, 14)`；daily 每天一次，weekly 仅周一且本周一次；
// 失败清去重标记、下轮重试；成功后写 `auto_backup_last_success`。
// 额外约束：只读当前 Lite CoreService（隔离数据目录），空路径默认写入 `app_dir/backups`，
// 拒绝生产目录 `~/.supertool` / `~/.supertool_dir` 及系统目录，避免落入原版生产目录。

const AUTO_BACKUP_MARKER_KEY: &str = "auto_backup_last_run_date";
const AUTO_BACKUP_KEEP: usize = 14;
const AUTO_BACKUP_TICK_SECS: u64 = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
struct AutoBackupSettings {
    enabled: bool,
    frequency: String,
    time: String,
    path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoBackupDecision {
    Disabled,
    NotDue,
    NotMonday,
    AlreadyRan,
    Run,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutoBackupTickResult {
    Skipped(AutoBackupDecision),
    Ran { path: String },
}

fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let t = s.trim();
    let (h, m) = t.split_once(':')?;
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some((h, m))
}

fn auto_backup_target_minutes(time: &str) -> u32 {
    parse_hhmm(time)
        .map(|(h, m)| h * 60 + m)
        .unwrap_or(2 * 60)
}

/// 纯函数：根据设置、当前本地时间与去重标记判断本轮是否应执行自动备份。
fn auto_backup_decision(
    settings: &AutoBackupSettings,
    now: chrono::DateTime<Local>,
    marker: &str,
) -> AutoBackupDecision {
    if !settings.enabled {
        return AutoBackupDecision::Disabled;
    }
    let now_min = now.hour() * 60 + now.minute();
    if now_min < auto_backup_target_minutes(&settings.time) {
        return AutoBackupDecision::NotDue;
    }
    if settings.frequency == "weekly" && now.weekday() != Weekday::Mon {
        return AutoBackupDecision::NotMonday;
    }
    let today = now.format("%Y-%m-%d").to_string();
    if !marker.trim().is_empty() && marker.trim() == today {
        return AutoBackupDecision::AlreadyRan;
    }
    AutoBackupDecision::Run
}

/// 校验自动备份输出目录：禁止系统目录、`..` 穿越以及原版生产数据目录。
fn validate_auto_backup_dir(raw: &str) -> Result<(), String> {
    let p = raw.trim();
    if p.is_empty() {
        return Ok(());
    }
    if p.contains("..") {
        return Err("安全拦截：自动备份路径禁止包含 .. 穿越".into());
    }
    for comp in p.split(['/', '\\']) {
        if comp == ".supertool" || comp == ".supertool_dir" {
            return Err("安全拦截：自动备份路径不能指向原版生产数据目录".into());
        }
    }
    for bad in ["/etc", "/usr", "/bin", "/var/lib"] {
        if p == bad || p.starts_with(&format!("{}/", bad)) {
            return Err(format!("安全拦截：禁止使用系统目录 {}", bad));
        }
    }
    validate_backup_paths(p, p, None)?;
    Ok(())
}

/// 解析实际输出目录：空路径必须落到当前 Lite 隔离数据目录，绝不落到原版生产目录。
fn resolve_auto_backup_dir(app_dir: &Path, raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Ok(app_dir.join("backups").to_string_lossy().to_string());
    }
    validate_auto_backup_dir(raw)?;
    Ok(raw.trim().to_string())
}

async fn get_setting_str(core: &supertool_core::logic::CoreService, key: &str) -> Result<String, String> {
    let v = core.get_setting(key).await?;
    Ok(v.as_str().unwrap_or("").to_string())
}

async fn load_auto_backup_settings(
    core: &supertool_core::logic::CoreService,
) -> Result<AutoBackupSettings, String> {
    let enabled = matches!(
        get_setting_str(core, "auto_backup_enabled").await?.as_str(),
        "true" | "1"
    );
    let frequency = {
        let s = get_setting_str(core, "auto_backup_frequency").await?;
        if s.trim().is_empty() { "daily".to_string() } else { s.trim().to_string() }
    };
    let time = {
        let s = get_setting_str(core, "auto_backup_time").await?;
        if s.trim().is_empty() { "02:00".to_string() } else { s.trim().to_string() }
    };
    let path = get_setting_str(core, "auto_backup_path").await?.trim().to_string();
    Ok(AutoBackupSettings { enabled, frequency, time, path })
}

/// 可注入当前时间的一次 tick（供后台循环与单测复用）。
async fn auto_backup_tick_at(
    core: &supertool_core::logic::CoreService,
    app_dir: &Path,
    now: chrono::DateTime<Local>,
) -> Result<AutoBackupTickResult, String> {
    let settings = load_auto_backup_settings(core).await?;
    let marker = get_setting_str(core, AUTO_BACKUP_MARKER_KEY).await?;
    let decision = auto_backup_decision(&settings, now, &marker);
    if decision != AutoBackupDecision::Run {
        return Ok(AutoBackupTickResult::Skipped(decision));
    }
    let dir = resolve_auto_backup_dir(app_dir, &settings.path)?;
    let today = now.format("%Y-%m-%d").to_string();
    // 先占位去重标记，失败时清除，下一轮（10 分钟后）可重试。
    core.set_setting(AUTO_BACKUP_MARKER_KEY, &today)
        .await
        .map_err(|e| format!("写入自动备份去重标记失败: {}", e))?;
    match core.run_auto_backup(&dir, AUTO_BACKUP_KEEP).await {
        Ok(path) => {
            core.set_setting("auto_backup_last_success", &now.to_rfc3339())
                .await
                .map_err(|e| format!("写入自动备份成功时间失败: {}", e))?;
            Ok(AutoBackupTickResult::Ran { path })
        }
        Err(e) => {
            let _ = core.set_setting(AUTO_BACKUP_MARKER_KEY, "").await;
            Err(format!("自动备份失败: {}", e))
        }
    }
}

struct AutoBackupControl {
    wake: Notify,
    cancel: Notify,
    stopped: AtomicBool,
}

impl AutoBackupControl {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            wake: Notify::new(),
            cancel: Notify::new(),
            stopped: AtomicBool::new(false),
        })
    }
    fn wake(&self) {
        self.wake.notify_one();
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.cancel.notify_one();
    }
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

static AUTO_BACKUP_LOOP_STARTED: AtomicBool = AtomicBool::new(false);
static AUTO_BACKUP_CONTROL: std::sync::OnceLock<Arc<AutoBackupControl>> = std::sync::OnceLock::new();

/// 在应用启动时（`BackupView::new`）后台启动一次定时守护：立即 tick 一次（启动时
/// 已到点的任务无需再等 10 分钟），之后每 10 分钟一次；设置保存时也会唤醒立即 tick。
/// 同一进程只启动一次；退出时由 `BackupView::drop` 置停止标记并唤醒退出。
fn start_auto_backup_scheduler(bridge: &CoreBridge) -> Option<Arc<AutoBackupControl>> {
    if AUTO_BACKUP_LOOP_STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        let control = AutoBackupControl::new();
        let _ = AUTO_BACKUP_CONTROL.set(control.clone());
        let core = bridge.core().clone();
        let app_dir = core.app_dir().to_path_buf();
        let ctl = control.clone();
        bridge.tokio_handle().spawn(async move {
            loop {
                if ctl.is_stopped() {
                    break;
                }
                match auto_backup_tick_at(&core, &app_dir, Local::now()).await {
                    Ok(AutoBackupTickResult::Ran { path }) => {
                        eprintln!("[AutoBackup] 自动备份完成: {}", path);
                    }
                    Ok(AutoBackupTickResult::Skipped(_)) => {}
                    Err(e) => {
                        eprintln!("[AutoBackup] {}", e);
                    }
                }
                tokio::select! {
                    _ = ctl.cancel.notified() => break,
                    _ = ctl.wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(AUTO_BACKUP_TICK_SECS)) => {}
                }
            }
        });
    }
    Some(
        AUTO_BACKUP_CONTROL
            .get()
            .cloned()
            .unwrap_or_else(AutoBackupControl::new),
    )
}

pub struct BackupView {
    bridge: CoreBridge,
    pending_inputs: std::cell::RefCell<Vec<(gpui_kit::Entity<InputState>, String)>>,
    tasks: Vec<BackupTask>,
    history: Vec<BackupHistoryRow>,

    // 页面：导入模式 / 自动备份
    import_mode: String,
    d_import_mode: Dropdown,
    d_auto_freq: Dropdown,
    needs_dropdown_sync: bool,
    auto_enabled: bool,
    auto_freq: String,
    auto_time_input: gpui_kit::Entity<InputState>,
    auto_path_input: gpui_kit::Entity<InputState>,
    last_backup_status: Option<(String, String)>,

    // 消息条
    message: String,
    message_type: String,

    // 导出 Modal
    export_open: bool,
    export_path_input: gpui_kit::Entity<InputState>,
    exporting: bool,

    // 导入 Modal
    import_open: bool,
    import_ask_open: bool,
    import_path_input: gpui_kit::Entity<InputState>,
    importing: bool,

    // 恢复 Modal
    restore_open: bool,
    restore_file_input: gpui_kit::Entity<InputState>,
    restore_source_name: String,
    restore_mode: String,
    restoring: bool,

    // 数据库自动快照
    snap_loaded: bool,
    snap_disabled: bool,
    snap_total_bytes: u64,
    snap_snapshots: Vec<(String, u64)>,
    snap_clearing: bool,
    snap_last_msg: String,
    snap_error: String,

    // 数据目录
    data_dir_current: String,
    data_dir_default: String,
    data_dir_edit_input: gpui_kit::Entity<InputState>,
    data_dir_is_custom: bool,
    data_dir_saving: bool,
    data_dir_need_restart: bool,

    // Git 数据同步
    git_enabled: bool,
    git_remote_input: gpui_kit::Entity<InputState>,
    git_branch_input: gpui_kit::Entity<InputState>,
    git_interval_input: gpui_kit::Entity<InputState>,
    git_ssh_input: gpui_kit::Entity<InputState>,
    git_status: String,
    git_last_sync: Option<String>,
    git_error: Option<String>,
    git_syncing: bool,

    // Lite 扩展：备份任务 / 进度 / 历史
    pub progress: ProgressState,
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_source: gpui_kit::Entity<InputState>,
    form_target: gpui_kit::Entity<InputState>,
    form_freq: String,
    d_form_freq: Dropdown,
    form_time_input: gpui_kit::Entity<InputState>,
    delete_confirm: Option<String>,
    picker: FilePickerState,
    picker_target: Option<InputTarget>,
    auto_backup_control: Option<Arc<AutoBackupControl>>,
}

impl Drop for BackupView {
    fn drop(&mut self) {
        if let Some(control) = &self.auto_backup_control {
            control.stop();
        }
    }
}

impl BackupView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let app_dir = bridge.core().app_dir().to_path_buf();
        let default_dir = dirs::home_dir()
            .map(|h| h.join(".supertool-lite").to_string_lossy().to_string())
            .unwrap_or_default();
        let current_dir = app_dir.to_string_lossy().to_string();
        let is_custom = current_dir != default_dir;

        let auto_time_input = mk(window, cx, "02:00");
        let auto_path_input = mk(window, cx, "默认为应用数据目录");
        let export_path_input = mk(window, cx, "/path/to/supertool-backup.stbackup");
        let import_path_input = mk(window, cx, "/path/to/backup.stbackup");
        let restore_file_input = mk(window, cx, "/path/to/backup.stbackup");
        let data_dir_edit_input = mk(window, cx, "默认为应用数据目录");
        let git_remote_input = mk(window, cx, "git@github.com:user/repo.git");
        let git_branch_input = mk(window, cx, "main");
        let git_interval_input = mk(window, cx, "5");
        let git_ssh_input = mk(window, cx, "~/.ssh/id_rsa");
        let form_name = mk(window, cx, "任务名称（必填）");
        let form_source = mk(window, cx, "备份源路径（隔离库或 /tmp 测试目录）");
        let form_target = mk(window, cx, "备份输出目录（隔离目录或 /tmp）");
        let form_time_input = mk(window, cx, "03:00");
        let d_form_freq = Dropdown::new(
            AUTO_FREQ_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(0),
            window,
            cx,
        );
        on_select_confirm(&d_form_freq.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let f = if label == "每周" { "weekly" } else { "daily" };
                if v.form_freq != f {
                    v.form_freq = f.to_string();
                    cx.notify();
                }
            }
        });
        let auto_backup_control = start_auto_backup_scheduler(&bridge);

        // 后台守护每次成功写入 `auto_backup_last_success` 后，通过 Tokio 通道推送给页面
        // 实时刷新「最近执行状态」，不阻塞 UI、不重置正在编辑的输入框；View 释放即自动停止。
        let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let status_core = bridge.core().clone();
        bridge.tokio_handle().spawn(async move {
            let mut last_sent = get_setting_str(&status_core, "auto_backup_last_success")
                .await
                .unwrap_or_default();
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let val = get_setting_str(&status_core, "auto_backup_last_success")
                    .await
                    .unwrap_or_default();
                if val != last_sent {
                    last_sent = val.clone();
                    if status_tx.send(val).is_err() {
                        break;
                    }
                }
            }
        });
        let status_handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            while let Some(val) = status_rx.recv().await {
                app.update(|cx| {
                    status_handle.update(cx, |this, cx| {
                        this.last_backup_status = format_auto_backup_last_success(&val);
                        cx.notify();
                    });
                });
            }
        })
        .detach();

        // 页面导入模式（标准下拉，非 chips）
        let d_import_mode = Dropdown::new(
            IMPORT_MODE_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(0),
            window,
            cx,
        );
        on_select_confirm(&d_import_mode.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let mode = if label.contains("合并") { "merge" } else { "replace" };
                if v.import_mode != mode {
                    v.import_mode = mode.to_string();
                    cx.notify();
                }
            }
        });
        // 页面自动备份频率（标准下拉）
        let d_auto_freq = Dropdown::new(
            AUTO_FREQ_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(0),
            window,
            cx,
        );
        on_select_confirm(&d_auto_freq.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let f = if label == "每周" { "weekly" } else { "daily" };
                if v.auto_freq != f {
                    v.auto_freq = f.to_string();
                    v.save_auto_backup_settings(cx);
                    cx.notify();
                }
            }
        });

        // 输入失焦/回车保存自动备份设置
        cx.subscribe(&auto_time_input, |this, _i, ev, cx| match ev {
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_auto_backup_settings(cx),
            _ => {}
        })
        .detach();
        cx.subscribe(&auto_path_input, |this, _i, ev, cx| match ev {
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_auto_backup_settings(cx),
            _ => {}
        })
        .detach();
        // Git 同步配置字段失焦/回车保存
        for input in [&git_remote_input, &git_branch_input, &git_interval_input, &git_ssh_input] {
            cx.subscribe(input, |this, _i, ev, cx| match ev {
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_git_sync_config(cx),
                _ => {}
            })
            .detach();
        }

        Self {
            bridge,
            pending_inputs: std::cell::RefCell::new(Vec::new()),
            tasks: Vec::new(),
            history: Vec::new(),
            import_mode: "replace".into(),
            d_import_mode,
            d_auto_freq,
            needs_dropdown_sync: false,
            auto_enabled: false,
            auto_freq: "daily".into(),
            auto_time_input,
            auto_path_input,
            last_backup_status: None,
            message: String::new(),
            message_type: "info".into(),
            export_open: false,
            export_path_input,
            exporting: false,
            import_open: false,
            import_ask_open: false,
            import_path_input,
            importing: false,
            restore_open: false,
            restore_file_input,
            restore_source_name: String::new(),
            restore_mode: "replace".into(),
            restoring: false,
            snap_loaded: false,
            snap_disabled: true,
            snap_total_bytes: 0,
            snap_snapshots: Vec::new(),
            snap_clearing: false,
            snap_last_msg: String::new(),
            snap_error: String::new(),
            data_dir_current: current_dir,
            data_dir_default: default_dir,
            data_dir_edit_input,
            data_dir_is_custom: is_custom,
            data_dir_saving: false,
            data_dir_need_restart: false,
            git_enabled: false,
            git_remote_input,
            git_branch_input,
            git_interval_input,
            git_ssh_input,
            git_status: String::new(),
            git_last_sync: None,
            git_error: None,
            git_syncing: false,
            progress: ProgressState::default(),
            form_open: false,
            form_id: String::new(),
            form_name,
            form_source,
            form_target,
            form_freq: "daily".into(),
            d_form_freq,
            form_time_input,
            delete_confirm: None,
            picker: FilePickerState::new("backup-fp"),
            picker_target: None,
            auto_backup_control,
        }
    }

    fn set_input(
        &self,
        input: &gpui_kit::Entity<InputState>,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.pending_inputs
            .borrow_mut()
            .push((input.clone(), value.to_string()));
        cx.notify();
    }

    fn input_value(&self, input: &gpui_kit::Entity<InputState>, cx: &Context<Self>) -> String {
        input.read(cx).value().trim().to_string()
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.d_import_mode = Dropdown::new(
            IMPORT_MODE_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(import_mode_index(&self.import_mode)),
            window,
            cx,
        );
        on_select_confirm(&self.d_import_mode.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let mode = if label.contains("合并") { "merge" } else { "replace" };
                if v.import_mode != mode {
                    v.import_mode = mode.to_string();
                    cx.notify();
                }
            }
        });
        self.d_auto_freq = Dropdown::new(
            AUTO_FREQ_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(auto_freq_index(&self.auto_freq)),
            window,
            cx,
        );
        on_select_confirm(&self.d_auto_freq.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let f = if label == "每周" { "weekly" } else { "daily" };
                if v.auto_freq != f {
                    v.auto_freq = f.to_string();
                    v.save_auto_backup_settings(cx);
                    cx.notify();
                }
            }
        });
        self.d_form_freq = Dropdown::new(
            AUTO_FREQ_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(auto_freq_index(&self.form_freq)),
            window,
            cx,
        );
        on_select_confirm(&self.d_form_freq.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let f = if label == "每周" { "weekly" } else { "daily" };
                if v.form_freq != f {
                    v.form_freq = f.to_string();
                    cx.notify();
                }
            }
        });
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let app_dir = self.bridge.core().app_dir().to_path_buf();
        let current_dir = app_dir.to_string_lossy().to_string();
        let default_dir = self.data_dir_default.clone();
        let snap = load_snapshot_info(&app_dir);
        self.snap_loaded = true;
        self.snap_disabled = snap.disabled;
        self.snap_total_bytes = snap.total_bytes;
        self.snap_snapshots = snap.snapshots;
        self.data_dir_current = current_dir.clone();
        self.data_dir_is_custom = current_dir != default_dir;
        self.set_input(&self.data_dir_edit_input, &current_dir, cx);

        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let rows_res = core.db_read(|conn| -> Result<(Vec<BackupTask>, Vec<BackupHistoryRow>), String> {
                    let _ = conn.execute(
                        "CREATE TABLE IF NOT EXISTS lite_backup_tasks (id TEXT PRIMARY KEY, name TEXT, source TEXT, target TEXT, kind TEXT, frequency TEXT, time TEXT, enabled INTEGER)",
                        [],
                    );
                    let _ = conn.execute(
                        "CREATE TABLE IF NOT EXISTS lite_backup_history (id TEXT PRIMARY KEY, name TEXT, file_path TEXT, size INTEGER, created_at TEXT, status TEXT)",
                        [],
                    );
                    let mut s = conn
                        .prepare("SELECT id,name,source,target,kind,frequency,time,enabled FROM lite_backup_tasks ORDER BY name")
                        .map_err(|e| e.to_string())?;
                    let tasks: Vec<BackupTask> = s
                        .query_map([], |r| {
                            Ok(BackupTask {
                                id: r.get(0)?,
                                name: r.get(1)?,
                                source: r.get(2)?,
                                target: r.get(3)?,
                                kind: r.get(4)?,
                                frequency: r.get(5)?,
                                time: r.get(6)?,
                                enabled: r.get::<_, i64>(7)? != 0,
                            })
                        })
                        .map_err(|e| e.to_string())?
                        .filter_map(|r| r.ok())
                        .collect();
                    let mut h = conn
                        .prepare("SELECT id,name,file_path,size,created_at,status FROM lite_backup_history ORDER BY created_at DESC LIMIT 50")
                        .map_err(|e| e.to_string())?;
                    let history: Vec<BackupHistoryRow> = h
                        .query_map([], |r| {
                            Ok(BackupHistoryRow {
                                id: r.get(0)?,
                                name: r.get(1)?,
                                file_path: r.get(2)?,
                                size: r.get::<_, i64>(3)? as u64,
                                created_at: r.get(4)?,
                                status: r.get(5)?,
                            })
                        })
                        .map_err(|e| e.to_string())?
                        .filter_map(|r| r.ok())
                        .collect();
                    Ok((tasks, history))
                })?;
                let (tasks, history) = rows_res?;

                let get_s = |v: Value| v.as_str().unwrap_or("").to_string();
                let auto_enabled = matches!(
                    get_s(core.get_setting("auto_backup_enabled").await.unwrap_or(Value::Null)).as_str(),
                    "true" | "1"
                );
                let auto_freq = {
                    let s = get_s(core.get_setting("auto_backup_frequency").await.unwrap_or(Value::Null));
                    if s.is_empty() { "daily".to_string() } else { s }
                };
                let auto_time = {
                    let s = get_s(core.get_setting("auto_backup_time").await.unwrap_or(Value::Null));
                    if s.is_empty() { "02:00".to_string() } else { s }
                };
                let auto_path = get_s(core.get_setting("auto_backup_path").await.unwrap_or(Value::Null));
                let last_success = get_s(core.get_setting("auto_backup_last_success").await.unwrap_or(Value::Null));
                let git_val = supertool_core::commands_git_sync::git_sync_status_core(&core)
                    .await
                    .unwrap_or_else(|_| json!({}));
                Ok(LoadedBackupState {
                    tasks,
                    history,
                    auto_enabled,
                    auto_freq,
                    auto_time,
                    auto_path,
                    last_success,
                    git: GitSyncLoaded::from_value(&git_val),
                })
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(loaded) => {
                            let LoadedBackupState {
                                tasks,
                                history,
                                auto_enabled,
                                auto_freq,
                                auto_time,
                                auto_path,
                                last_success,
                                git,
                            } = loaded;
                            this.tasks = tasks;
                            this.history = history;
                            this.auto_enabled = auto_enabled;
                            this.auto_freq = auto_freq;
                            this.set_input(&this.auto_time_input, &auto_time, cx);
                            this.set_input(&this.auto_path_input, &auto_path, cx);
                            this.last_backup_status = format_auto_backup_last_success(&last_success);
                            this.git_enabled = git.enabled;
                            this.git_status = git.status;
                            this.git_last_sync = git.last_sync;
                            this.git_error = git.error;
                            this.set_input(&this.git_remote_input, &git.remote_url, cx);
                            this.set_input(&this.git_branch_input, &git.branch, cx);
                            this.set_input(&this.git_interval_input, &git.interval.to_string(), cx);
                            this.set_input(&this.git_ssh_input, &git.ssh_key, cx);
                            this.needs_dropdown_sync = true;
                            cx.notify();
                        }
                        Err(e) => {
                            this.message = format!("读取备份数据失败: {}", e);
                            this.message_type = "error".into();
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    fn save_auto_backup_settings(&mut self, cx: &mut Context<Self>) {
        let enabled = if self.auto_enabled { "true" } else { "false" }.to_string();
        let freq = self.auto_freq.clone();
        let time = self.input_value(&self.auto_time_input, cx);
        let path = self.input_value(&self.auto_path_input, cx);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let control = self.auto_backup_control.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.set_setting("auto_backup_enabled", &enabled).await?;
                core.set_setting("auto_backup_frequency", &freq).await?;
                core.set_setting("auto_backup_time", &time).await?;
                core.set_setting("auto_backup_path", &path).await?;
                if let Some(c) = &control {
                    c.wake();
                }
                // 等待立即唤醒的 tick 执行完成后，回读最近成功时间刷新页面状态。
                tokio::time::sleep(Duration::from_millis(2500)).await;
                let last = get_setting_str(&core, "auto_backup_last_success").await?;
                Ok(last)
            },
            move |res, app| {
                match res {
                    Ok(last) => {
                        handle.update(app, |this, cx| {
                            if let Some(st) = format_auto_backup_last_success(&last) {
                                this.last_backup_status = Some(st);
                            }
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        handle.update(app, |this, cx| {
                            this.message = format!("保存自动备份设置失败: {}", e);
                            this.message_type = "error".into();
                            cx.notify();
                        });
                    }
                }
            },
        );
    }

    fn pick_path(
        &mut self,
        target: InputTarget,
        directories: bool,
        prompt: &'static str,
        cx: &mut Context<Self>,
    ) {
        let existing = {
            let input = match target {
                InputTarget::ExportPath => &self.export_path_input,
                InputTarget::ImportPath => &self.import_path_input,
                InputTarget::RestoreFile => &self.restore_file_input,
                InputTarget::AutoPath => &self.auto_path_input,
                InputTarget::DataDir => &self.data_dir_edit_input,
                InputTarget::TaskSource => &self.form_source,
                InputTarget::TaskTarget => &self.form_target,
            };
            input.read(cx).value().to_string()
        };
        let filters: &[&str] = match target {
            InputTarget::ImportPath | InputTarget::RestoreFile => &["stbackup"],
            _ => &[],
        };
        self.picker_target = Some(target);
        self.picker.open(prompt, directories, filters, &existing);
        cx.notify();
    }

    fn apply_picked_path(&mut self, target: InputTarget, path: String, cx: &mut Context<Self>) {
        match target {
            InputTarget::ExportPath => {
                let p = PathBuf::from(&path);
                let final_path = if p.is_dir() {
                    p.join(supertool_core::commands_data_backup::backup_default_name())
                        .to_string_lossy()
                        .to_string()
                } else {
                    path
                };
                self.set_input(&self.export_path_input, &final_path, cx);
            }
            InputTarget::ImportPath => self.set_input(&self.import_path_input, &path, cx),
            InputTarget::RestoreFile => self.set_input(&self.restore_file_input, &path, cx),
            InputTarget::AutoPath => {
                self.set_input(&self.auto_path_input, &path, cx);
                self.save_auto_backup_settings(cx);
            }
            InputTarget::DataDir => self.set_input(&self.data_dir_edit_input, &path, cx),
            InputTarget::TaskSource => self.set_input(&self.form_source, &path, cx),
            InputTarget::TaskTarget => self.set_input(&self.form_target, &path, cx),
        }
        cx.notify();
    }

    // ==================== 导出 Modal ====================

    pub fn open_export_modal(&mut self, cx: &mut Context<Self>) {
        let dir = self.bridge.core().app_dir().join("exports");
        let path = dir.join(supertool_core::commands_data_backup::backup_default_name());
        self.set_input(&self.export_path_input, &path.to_string_lossy(), cx);
        self.export_open = true;
        cx.notify();
    }

    fn confirm_export(&mut self, cx: &mut Context<Self>) {
        let path = self.input_value(&self.export_path_input, cx);
        if let Err(e) = validate_backup_file_path(&path) {
            self.message = e;
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        self.export_open = false;
        self.exporting = true;
        self.message.clear();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if let Some(parent) = Path::new(&path).parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent)
                            .map_err(|e| format!("创建导出目录失败: {}", e))?;
                    }
                }
                supertool_core::commands_data_backup::export_all_data_core(&core, &path).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.exporting = false;
                    let (ty, msg) = match res {
                        Ok(v) => format_export_message(&v),
                        Err(e) => ("error".to_string(), format!("导出失败: {}", e)),
                    };
                    this.message_type = ty;
                    this.message = msg;
                    cx.notify();
                });
            },
        );
    }

    // ==================== 导入 Modal ====================

    pub fn open_import_modal(&mut self, cx: &mut Context<Self>) {
        self.import_open = true;
        cx.notify();
    }

    fn confirm_import(&mut self, cx: &mut Context<Self>) {
        let path = self.input_value(&self.import_path_input, cx);
        let mode = self.import_mode.clone();
        if mode == "replace" {
            if let Err(e) = validate_backup_file_path(&path) {
                self.message = e;
                self.message_type = "error".into();
                cx.notify();
                return;
            }
            if !Path::new(&path).is_file() {
                self.message = format!("备份文件不存在: {}", path);
                self.message_type = "error".into();
                cx.notify();
                return;
            }
            self.import_open = false;
            self.import_ask_open = true;
            cx.notify();
            return;
        }
        self.run_import_from(path, mode, true, cx);
    }

    // ==================== 恢复 Modal ====================

    pub fn open_restore_modal(
        &mut self,
        row: Option<&BackupHistoryRow>,
        cx: &mut Context<Self>,
    ) {
        self.restore_source_name = row
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "选择备份文件".to_string());
        let path = row.map(|r| r.file_path.clone()).unwrap_or_default();
        self.set_input(&self.restore_file_input, &path, cx);
        self.restore_mode = "replace".into();
        self.restore_open = true;
        cx.notify();
    }

    pub fn demo_open_restore(&mut self, cx: &mut Context<Self>) {
        let row = self.history.first().cloned();
        self.open_restore_modal(row.as_ref(), cx);
    }

    fn confirm_restore(&mut self, cx: &mut Context<Self>) {
        let path = self.input_value(&self.restore_file_input, cx);
        let mode = self.restore_mode.clone();
        self.run_import_from(path, mode, false, cx);
    }

    fn run_import_from(
        &mut self,
        path: String,
        mode: String,
        is_import: bool,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = validate_backup_file_path(&path) {
            self.message = e;
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        if !Path::new(&path).is_file() {
            self.message = format!("备份文件不存在: {}", path);
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        if is_import {
            self.import_open = false;
            self.importing = true;
        } else {
            self.restore_open = false;
            self.restoring = true;
        }
        self.message.clear();
        cx.notify();
        let dir = self.bridge.core().app_dir().to_path_buf();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let mode_for_msg = mode.clone();
        bridge.request(
            cx,
            move |core| async move {
                let zip = std::fs::read(&path).map_err(|e| format!("读取备份失败: {}", e))?;
                let (json_str, receipts) =
                    supertool_core::logic::backup::read_backup_zip(&zip)?;
                let data: Value = serde_json::from_str(&json_str)
                    .map_err(|e| format!("解析备份失败: {}", e))?;
                if !receipts.is_empty() {
                    let receipt_dir = dir.join("accounting-receipts");
                    let _ = std::fs::create_dir_all(&receipt_dir);
                    for (name, content) in receipts {
                        if let Some(fname) = Path::new(&name).file_name() {
                            let _ = std::fs::write(receipt_dir.join(fname), content);
                        }
                    }
                }
                let (imported, skipped, errors, rewritten) =
                    core.import_all_tables(data, &mode).await?;
                Ok(json!({
                    "success": errors.is_empty(),
                    "importedCount": imported,
                    "skippedCount": skipped,
                    "errors": errors,
                    "pathRewritten": rewritten,
                }))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if is_import {
                        this.importing = false;
                    } else {
                        this.restoring = false;
                    }
                    let (ty, msg) = match res {
                        Ok(v) => format_import_message(&v, &mode_for_msg),
                        Err(e) => ("error".to_string(), format!("导入失败: {}", e)),
                    };
                    this.message_type = ty;
                    this.message = msg;
                    this.reload(cx);
                    cx.notify();
                });
            },
        );
    }

    // ==================== 数据库自动快照 ====================

    fn snapshot_refresh(&mut self, cx: &mut Context<Self>) {
        let app_dir = self.bridge.core().app_dir().to_path_buf();
        let snap = load_snapshot_info(&app_dir);
        self.snap_loaded = true;
        self.snap_disabled = snap.disabled;
        self.snap_total_bytes = snap.total_bytes;
        self.snap_snapshots = snap.snapshots;
        cx.notify();
    }

    fn snapshot_toggle(&mut self, cx: &mut Context<Self>) {
        let app_dir = self.bridge.core().app_dir().to_path_buf();
        let db = snapshot_db_path(&app_dir);
        let was_disabled = self.snap_disabled;
        let new_disabled = !was_disabled;
        match supertool_core::db::set_auto_snapshot_disabled(&db, new_disabled) {
            Ok(_) => {
                self.snap_last_msg = if was_disabled { "已开启".into() } else { "已关闭".into() };
                self.snap_error.clear();
            }
            Err(e) => self.snap_error = e,
        }
        self.snapshot_refresh(cx);
    }

    fn snapshot_clear(&mut self, cx: &mut Context<Self>) {
        let app_dir = self.bridge.core().app_dir().to_path_buf();
        let db = snapshot_db_path(&app_dir);
        self.snap_clearing = true;
        cx.notify();
        let (freed, removed) = supertool_core::db::clear_auto_snapshots(&db);
        self.snap_last_msg = format!("已清理 {} 份，释放 {}", removed, format_size_human(freed));
        self.snap_clearing = false;
        self.snap_error.clear();
        self.snapshot_refresh(cx);
    }

    // ==================== 数据目录 ====================

    fn save_data_dir(&mut self, cx: &mut Context<Self>) {
        let raw = self.input_value(&self.data_dir_edit_input, cx);
        self.apply_data_dir_save(raw, cx);
    }

    fn reset_data_dir(&mut self, cx: &mut Context<Self>) {
        // 不依赖 InputState 的异步回填：直接把“空路径”交给保存逻辑，删除 Lite 配置文件并恢复默认目录。
        self.apply_data_dir_save(String::new(), cx);
    }

    fn apply_data_dir_save(&mut self, raw: String, cx: &mut Context<Self>) {
        if let Err(e) = validate_lite_data_dir_path(&raw) {
            self.message = e;
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        self.data_dir_saving = true;
        cx.notify();
        let default_dir = self.data_dir_default.clone();
        let res: Result<(String, bool, String), String> = super::bridge::lite_data_dir_config_path()
            .ok_or_else(|| "无法解析用户主目录".to_string())
            .and_then(|cfg| apply_lite_data_dir_save(&raw, &default_dir, &cfg));
        self.data_dir_saving = false;
        match res {
            Ok((msg, custom, path)) => {
                self.data_dir_need_restart = true;
                self.data_dir_is_custom = custom;
                self.data_dir_current = path.clone();
                self.set_input(&self.data_dir_edit_input, &path, cx);
                self.message = msg;
                self.message_type = "success".into();
            }
            Err(e) => {
                self.message = format!("保存失败: {}", e);
                self.message_type = "error".into();
            }
        }
        cx.notify();
    }

    // ==================== Git 数据同步 ====================

    fn apply_git_status(&mut self, status: &Value) {
        let g = GitSyncLoaded::from_value(status);
        self.git_status = g.status;
        self.git_last_sync = g.last_sync;
        self.git_error = g.error;
    }

    fn save_git_sync_config(&mut self, cx: &mut Context<Self>) {
        let remote = self.input_value(&self.git_remote_input, cx);
        let branch = self.input_value(&self.git_branch_input, cx);
        let interval = self
            .input_value(&self.git_interval_input, cx)
            .parse::<u64>()
            .unwrap_or(5)
            .clamp(1, 60);
        let ssh = self.input_value(&self.git_ssh_input, cx);
        let enabled = self.git_enabled;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let params = json!({
                    "enabled": enabled,
                    "remote_url": remote,
                    "branch": branch,
                    "interval": interval,
                    "ssh_key": ssh,
                });
                supertool_core::commands_git_sync::git_sync_configure_core(&core, params).await?;
                let status = supertool_core::commands_git_sync::git_sync_status_core(&core)
                    .await
                    .unwrap_or_else(|_| json!({}));
                Ok(status)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(status) => this.apply_git_status(&status),
                        Err(e) => {
                            this.message = format!("保存Git同步配置失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn git_init(&mut self, cx: &mut Context<Self>) {
        let remote = self.input_value(&self.git_remote_input, cx);
        if remote.is_empty() {
            self.message = "请先输入远程仓库地址".into();
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        let branch = self.input_value(&self.git_branch_input, cx);
        let interval = self
            .input_value(&self.git_interval_input, cx)
            .parse::<u64>()
            .unwrap_or(5)
            .clamp(1, 60);
        let ssh = self.input_value(&self.git_ssh_input, cx);
        self.git_syncing = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let params = json!({
                    "enabled": true,
                    "remote_url": remote,
                    "branch": branch,
                    "interval": interval,
                    "ssh_key": ssh,
                });
                supertool_core::commands_git_sync::git_sync_configure_core(&core, params).await?;
                let res =
                    supertool_core::commands_git_sync::git_sync_init_core(&core).await?;
                let status = supertool_core::commands_git_sync::git_sync_status_core(&core)
                    .await
                    .unwrap_or_else(|_| json!({}));
                Ok((res, status))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.git_syncing = false;
                    match res {
                        Ok((r, status)) => {
                            let ok = r.get("success").and_then(Value::as_bool).unwrap_or(false);
                            if ok {
                                this.message = "Git 同步初始化成功".into();
                                this.message_type = "success".into();
                            } else {
                                let m = r
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("未知错误");
                                this.message = format!("初始化失败: {}", m);
                                this.message_type = "error".into();
                            }
                            this.apply_git_status(&status);
                        }
                        Err(e) => {
                            this.message = format!("初始化失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn git_pull(&mut self, cx: &mut Context<Self>) {
        self.git_syncing = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let res =
                    supertool_core::commands_git_sync::git_sync_pull_core(&core).await?;
                let status = supertool_core::commands_git_sync::git_sync_status_core(&core)
                    .await
                    .unwrap_or_else(|_| json!({}));
                Ok((res, status))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.git_syncing = false;
                    match res {
                        Ok((r, status)) => {
                            let ok = r.get("success").and_then(Value::as_bool).unwrap_or(false);
                            if ok {
                                let imported = r.get("importedCount").and_then(Value::as_u64);
                                let skipped = r.get("skippedCount").and_then(Value::as_u64);
                                this.message = match (imported, skipped) {
                                    (Some(i), Some(s)) => {
                                        format!("拉取成功，导入 {} 条，跳过 {} 条", i, s)
                                    }
                                    _ => "拉取成功".into(),
                                };
                                this.message_type = "success".into();
                            } else {
                                this.message = format!(
                                    "拉取失败: {}",
                                    r.get("message").and_then(Value::as_str).unwrap_or("未知错误")
                                );
                                this.message_type = "error".into();
                            }
                            this.apply_git_status(&status);
                        }
                        Err(e) => {
                            this.message = format!("拉取失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn git_push(&mut self, cx: &mut Context<Self>) {
        self.git_syncing = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let res =
                    supertool_core::commands_git_sync::git_sync_push_core(&core).await?;
                let status = supertool_core::commands_git_sync::git_sync_status_core(&core)
                    .await
                    .unwrap_or_else(|_| json!({}));
                Ok((res, status))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.git_syncing = false;
                    match res {
                        Ok((r, status)) => {
                            let ok = r.get("success").and_then(Value::as_bool).unwrap_or(false);
                            if ok {
                                this.message = "推送成功".into();
                                this.message_type = "success".into();
                            } else {
                                this.message = format!(
                                    "推送失败: {}",
                                    r.get("message").and_then(Value::as_str).unwrap_or("未知错误")
                                );
                                this.message_type = "error".into();
                            }
                            this.apply_git_status(&status);
                        }
                        Err(e) => {
                            this.message = format!("推送失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    // ==================== Lite 扩展：备份任务 / 历史 ====================

    pub fn open_form(&mut self, row: Option<BackupTask>, cx: &mut Context<Self>) {
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_open = true;
        self.form_freq = row
            .as_ref()
            .map(|r| if r.frequency == "weekly" { "weekly" } else { "daily" })
            .unwrap_or("daily")
            .to_string();
        self.needs_dropdown_sync = true;
        self.set_input(
            &self.form_name,
            row.as_ref().map(|r| r.name.as_str()).unwrap_or(""),
            cx,
        );
        self.set_input(
            &self.form_source,
            row.as_ref()
                .map(|r| r.source.as_str())
                .unwrap_or("/tmp/backup-w5-test-src"),
            cx,
        );
        self.set_input(
            &self.form_target,
            row.as_ref()
                .map(|r| r.target.as_str())
                .unwrap_or("/tmp/backup-w5-test-out"),
            cx,
        );
        self.set_input(
            &self.form_time_input,
            row.as_ref()
                .map(|r| r.time.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("03:00"),
            cx,
        );
        cx.notify();
    }

    pub fn open_task_form_demo(&mut self, cx: &mut Context<Self>) {
        self.open_form(None, cx);
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.form_name, cx);
        let source = self.input_value(&self.form_source, cx);
        let target = self.input_value(&self.form_target, cx);
        let frequency = self.form_freq.clone();
        let time_raw = self.input_value(&self.form_time_input, cx);
        let time = match parse_hhmm(&time_raw) {
            Some((h, m)) => format!("{:02}:{:02}", h, m),
            None => {
                self.message = "备份时间格式应为 HH:MM（如 03:00）".into();
                self.message_type = "error".into();
                cx.notify();
                return;
            }
        };
        if name.is_empty() {
            self.message = "任务名称不能为空".into();
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        if let Err(e) = validate_backup_paths(&source, &target, None) {
            self.message = e;
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        let id = if self.form_id.is_empty() {
            format!("bk_{}", uuid::Uuid::new_v4().simple())
        } else {
            self.form_id.clone()
        };
        let is_edit = !self.form_id.is_empty();
        let kind = if source.contains(".db") || source.contains("sqlite") {
            "SQLite"
        } else {
            "文件"
        };
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.db_write_tx(move |conn| {
                    if is_edit {
                        conn.execute(
                            "UPDATE lite_backup_tasks SET name=?2, source=?3, target=?4, kind=?5, frequency=?6, time=?7 WHERE id=?1",
                            rusqlite::params![id, name, source, target, kind, frequency, time],
                        )
                        .map_err(|e| e.to_string())?;
                    } else {
                        conn.execute(
                            "INSERT INTO lite_backup_tasks (id,name,source,target,kind,frequency,time,enabled) VALUES (?1,?2,?3,?4,?5,?6,?7,1)",
                            rusqlite::params![id, name, source, target, kind, frequency, time],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })??;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.message = "备份任务已保存".into();
                            this.message_type = "success".into();
                        }
                        Err(e) => {
                            this.message = format!("保存失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    this.reload(cx);
                    cx.notify();
                });
            },
        );
    }

    pub fn delete_task(&mut self, id: String, cx: &mut Context<Self>) {
        self.delete_confirm = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.db_write_tx(move |conn| {
                    conn.execute(
                        "DELETE FROM lite_backup_tasks WHERE id=?1",
                        rusqlite::params![id],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })??;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.message = "备份任务已删除".into();
                            this.message_type = "success".into();
                        }
                        Err(e) => {
                            this.message = format!("删除失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    this.reload(cx);
                    cx.notify();
                });
            },
        );
    }

    /// 立即备份：仅对隔离目录或 /tmp 测试路径执行，真实生成 `.stbackup` 并记入备份历史。
    pub fn run_backup(&mut self, task: BackupTask, cx: &mut Context<Self>) {
        if let Err(e) = validate_backup_paths(&task.source, &task.target, None) {
            self.message = e;
            self.message_type = "error".into();
            cx.notify();
            return;
        }
        self.progress = ProgressState {
            running: true,
            percent: 0,
            stage: "准备中",
            done: false,
            failed: false,
        };
        self.message = format!("正在备份「{}」…", task.name);
        self.message_type = "info".into();
        cx.notify();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(i64, String)>();
        let handle = cx.entity().clone();
        let handle_prog = handle.clone();
        let bridge = self.bridge.clone();
        let task_c = task.clone();
        bridge.request(
            cx,
            move |core| async move {
                let _ = tx.send((10, "准备".to_string()));
                std::fs::create_dir_all(&task_c.target).map_err(|e| e.to_string())?;
                let dest = Path::new(&task_c.target).join(format!(
                    "{}-{}.stbackup",
                    sanitize_backup_file_stem(&task_c.name),
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                ));
                let dest_str = dest.to_string_lossy().to_string();
                let result = supertool_core::commands_data_backup::export_all_data_core(
                    &core, &dest_str,
                )
                .await?;
                let _ = tx.send((85, "压缩".to_string()));
                let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                let now = chrono::Local::now().to_rfc3339();
                let name = task_c.name.clone();
                let dest_for_db = dest_str.clone();
                core.db_write_tx(move |conn| {
                    conn.execute(
                        "INSERT INTO lite_backup_history (id,name,file_path,size,created_at,status) VALUES (?1,?2,?3,?4,?5,'success')",
                        rusqlite::params![
                            format!("bh_{}", uuid::Uuid::new_v4().simple()),
                            name,
                            dest_for_db,
                            size as i64,
                            now
                        ],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })??;
                let _ = tx.send((100, "完成".to_string()));
                let (ty, msg) = format_export_message(&result);
                Ok((ty, msg, dest_str, size))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((ty, msg, path, size)) => {
                            apply_backup_progress(&mut this.progress, 100, "done");
                            this.message_type = ty;
                            this.message = format!(
                                "备份任务完成: {}（{}）· {}",
                                path,
                                format_bytes(size),
                                msg
                            );
                        }
                        Err(e) => {
                            this.progress.failed = true;
                            this.progress.running = false;
                            this.message = format!("备份失败: {}", e);
                            this.message_type = "error".into();
                        }
                    }
                    this.reload(cx);
                    cx.notify();
                });
            },
        );
        cx.spawn(async move |_this, app| {
            while let Some((pct, stage)) = rx.recv().await {
                app.update(|cx| {
                    handle_prog.update(cx, |this, cx| {
                        apply_backup_progress(&mut this.progress, pct, &stage);
                        cx.notify();
                    });
                });
            }
        })
        .detach();
    }
}

impl Render for BackupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pending: Vec<(gpui_kit::Entity<InputState>, String)> =
            self.pending_inputs.borrow_mut().drain(..).collect();
        for (input, value) in pending {
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        if self.needs_dropdown_sync {
            self.sync_dropdowns(window, cx);
            self.needs_dropdown_sync = false;
        }
        let this = cx.entity().clone();

        let header = h_flex()
            .id("backup-header")
            .items_center()
            .justify_between()
            .child(
                h_flex().gap_3().items_center()
                    .child(
                        div()
                            .id("backup-header-icon")
                            .size(px(36.))
                            .rounded(px(8.))
                            .bg(tinted(super::ui_style::primary_hex(), 0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg_icon(ICON_DOWNLOAD, 18., primary_c())),
                    )
                    .child(
                        v_flex().gap(px(4.))
                            .child(Label::new("数据").text_xs().text_color(muted_c()).id("backup-eyebrow"))
                            .child(Label::new("数据备份").text_xl().text_color(text_c()).id("backup-title"))
                            .child(
                                Label::new("导出 / 导入 / 自动备份记录")
                                    .text_sm().text_color(muted_c()).id("backup-subtitle"),
                            ),
                    ),
            );

        let export_card = card("backup-export-card")
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_UPLOAD, 14., text_c()))
                    .child(
                        Label::new("数据导出")
                            .text_sm().text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("backup-export-title"),
                    ),
            )
            .child(
                Label::new("导出所有模块数据为压缩包，包含：待办、项目、笔记、服务器（含密码密文）、CI/CD、MFA、周报等全部数据表。")
                    .w_full().text_sm().text_color(muted_c()).id("backup-export-desc"),
            )
            .child(
                primary_btn("backup-export-open")
                    .label(if self.exporting { "导出中..." } else { "完整备份 (.stbackup)" })
                    .disabled(self.exporting)
                    .on_click(cx.listener(|v, _, _, cx| v.open_export_modal(cx))),
            );

        let import_card = card("backup-import-card")
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_DOWNLOAD, 14., text_c()))
                    .child(
                        Label::new("数据导入")
                            .text_sm().text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("backup-import-title"),
                    ),
            )
            .child(
                Label::new("支持从完整备份 (.stbackup) 恢复数据。同 ID 记录按所选模式处理；跨机器备份的路径（如 /Users/其他人/workspace）会自动改写为本机目录。")
                    .w_full().text_sm().text_color(muted_c()).id("backup-import-desc"),
            )
            .child(
                v_flex().gap_1()
                    .child(
                        Label::new("导入模式")
                            .text_xs().text_color(muted_c()).id("backup-import-mode-label"),
                    )
                    .child(self.d_import_mode.element("backup-import-mode", 240.)),
            )
            .child(
                h_flex().child(
                    primary_btn("backup-import-open")
                        .label(if self.importing { "导入中..." } else { "导入备份" })
                        .disabled(self.importing)
                        .on_click(cx.listener(|v, _, _, cx| v.open_import_modal(cx))),
                ),
            );

        let h_auto_sw = this.clone();
        let mut auto_card = card("backup-auto-card")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_CLOCK, 14., text_c()))
                    .child(
                        Label::new("自动备份")
                            .text_sm().text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("backup-auto-title"),
                    ),
            )
            .child(
                h_flex().w_full().justify_between().items_center()
                    .child(
                        Label::new("启用自动备份")
                            .text_sm().text_color(text_c()).id("backup-auto-enabled-label"),
                    )
                    .child(
                        Switch::new("backup-auto-enabled")
                            .checked(self.auto_enabled)
                            .on_click(move |c, _, app| {
                                let c = *c;
                                let _ = h_auto_sw.update(app, |v, cx| {
                                    v.auto_enabled = c;
                                    v.save_auto_backup_settings(cx);
                                    cx.notify();
                                });
                            }),
                    ),
            );
        if self.auto_enabled {
            auto_card = auto_card
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("备份频率")
                                .text_xs().text_color(muted_c()).w(px(80.))
                                .id("backup-auto-freq-label"),
                        )
                        .child(self.d_auto_freq.element("backup-auto-freq", 140.)),
                )
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("备份时间")
                                .text_xs().text_color(muted_c()).w(px(80.))
                                .id("backup-auto-time-label"),
                        )
                        .child(Input::new(&self.auto_time_input).id("backup-auto-time").w(px(120.))),
                )
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("备份路径")
                                .text_xs().text_color(muted_c()).w(px(80.))
                                .id("backup-auto-path-label"),
                        )
                        .child(Input::new(&self.auto_path_input).id("backup-auto-path").flex_1())
                        .child(
                            secondary_btn("backup-auto-path-pick")
                                .xsmall()
                                .label("选择")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.pick_path(InputTarget::AutoPath, true, "选择自动备份目录", cx)
                                })),
                        ),
                );
            if let Some((ty, msg)) = self.last_backup_status.clone() {
                auto_card = auto_card.child(status_banner("backup-last-status", &ty, msg));
            }
        }

        let mut snap_card = card("backup-snapshot-card")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex().w_full().justify_between().items_start()
                    .child(
                        v_flex().gap_1().flex_1()
                            .child(
                                h_flex().gap_2().items_center()
                                    .child(
                                        Label::new("数据库自动快照")
                                            .text_sm().text_color(text_c())
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .id("backup-snapshot-title"),
                                    )
                                    .child(
                                        div()
                                            .px_2().py(px(1.)).rounded(px(999.))
                                            .bg(tinted(0x8b99ad, 0.18))
                                            .child(
                                                Label::new("与上方的「自动备份」不是同一个功能")
                                                    .text_xs().text_color(muted_c())
                                                    .id("backup-snapshot-badge"),
                                            ),
                                    ),
                            )
                            .child(
                                Label::new("每次打开数据库时自动复制一份 supertool.db 作为快照，用于升级/迁移失败时回退。它与按时间触发的「自动备份」相互独立。")
                                    .text_xs().text_color(muted_c()).id("backup-snapshot-desc"),
                            ),
                    )
                    .child(
                        secondary_btn("backup-snapshot-refresh")
                            .xsmall()
                            .label("刷新")
                            .on_click(cx.listener(|v, _, _, cx| v.snapshot_refresh(cx))),
                    ),
            );
        if self.snap_loaded {
            let state_text = if self.snap_disabled { "已关闭" } else { "已开启" };
            let state_hex = if self.snap_disabled { muted_tone_hex() } else { tone_hex("success") };
            let total_hex = if self.snap_total_bytes > 0 { tone_hex("warning") } else { muted_tone_hex() };
            snap_card = snap_card.child(
                h_flex().w_full().gap_4().flex_wrap().items_center()
                    .px_3().py(px(10.)).rounded(px(8.))
                    .bg(surface_alt_c()).border_1().border_color(border_c())
                    .child(
                        h_flex().gap_2().items_center()
                            .child(Label::new("状态").text_xs().text_color(muted_c()))
                            .child(
                                Label::new(state_text).text_xs().text_color(color(state_hex))
                                    .id("backup-snapshot-state"),
                            ),
                    )
                    .child(
                        h_flex().gap_2().items_center()
                            .child(Label::new("占用").text_xs().text_color(muted_c()))
                            .child(
                                Label::new(format!(
                                    "{}（{} 份）",
                                    format_size_human(self.snap_total_bytes),
                                    self.snap_snapshots.len()
                                ))
                                .text_xs().text_color(color(total_hex))
                                .id("backup-snapshot-total"),
                            ),
                    )
                    .child(
                        Label::new(format!(
                            "仅在库 < {} 时快照，最多保留 {} 份",
                            format_size_human(supertool_core::db::MAX_SNAPSHOT_BYTES),
                            supertool_core::db::MAX_SNAPSHOT_KEEP
                        ))
                        .text_xs().text_color(muted_c())
                        .id("backup-snapshot-limit"),
                    ),
            );
            if !self.snap_snapshots.is_empty() {
                let rows: Vec<(String, u64)> = self.snap_snapshots.clone();
                snap_card = snap_card.child(
                    v_flex().id("backup-snapshot-list").gap_1().max_h(px(160.)).overflow_y_scrollbar()
                        .children(rows.into_iter().enumerate().map(|(i, (name, size))| {
                            h_flex()
                                .id(ElementId::Name(format!("backup-snapshot-row-{}", i).into()))
                                .gap_2().items_center().px_2().py(px(6.)).rounded(px(4.))
                                .bg(surface_alt_c())
                                .child(svg_icon(ICON_DATABASE, 12., muted_c()))
                                .child(Label::new(name).text_xs().text_color(text_c()).flex_1())
                                .child(
                                    Label::new(format_size_human(size))
                                        .text_xs().text_color(muted_c()),
                                )
                        })),
                );
            } else {
                snap_card = snap_card.child(
                    Label::new("暂无快照。").text_xs().text_color(muted_c()).id("backup-snapshot-empty"),
                );
            }
            let toggle_label = if self.snap_disabled { "开启自动快照" } else { "关闭自动快照" };
            let mut actions = h_flex().gap_2().items_center().flex_wrap();
            actions = if self.snap_disabled {
                actions.child(
                    primary_btn("backup-snapshot-toggle")
                        .xsmall().label(toggle_label)
                        .on_click(cx.listener(|v, _, _, cx| v.snapshot_toggle(cx))),
                )
            } else {
                actions.child(
                    secondary_btn("backup-snapshot-toggle")
                        .xsmall().label(toggle_label)
                        .on_click(cx.listener(|v, _, _, cx| v.snapshot_toggle(cx))),
                )
            };
            if !self.snap_snapshots.is_empty() {
                actions = actions.child(
                    danger_btn("backup-snapshot-clear")
                        .xsmall()
                        .label(if self.snap_clearing {
                            "清理中…".to_string()
                        } else {
                            format!("清理全部快照（释放 {}）", format_size_human(self.snap_total_bytes))
                        })
                        .disabled(self.snap_clearing)
                        .on_click(cx.listener(|v, _, _, cx| v.snapshot_clear(cx))),
                );
            }
            if !self.snap_last_msg.is_empty() {
                actions = actions.child(
                    Label::new(self.snap_last_msg.clone())
                        .text_xs().text_color(color(tone_hex("success")))
                        .id("backup-snapshot-last-msg"),
                );
            }
            snap_card = snap_card.child(actions);
            if !self.snap_error.is_empty() {
                snap_card = snap_card.child(
                    Label::new(self.snap_error.clone())
                        .text_xs().text_color(error_c())
                        .id("backup-snapshot-error"),
                );
            }
        }

        let mut page = v_flex()
            .id("backup-root")
            .size_full()
            .relative()
            .bg(page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            .child(header)
            .child(
                h_flex().id("backup-cards-row").w_full().gap_3().items_start()
                    .child(export_card)
                    .child(import_card),
            )
            .child(auto_card)
            .child(snap_card);

        if !self.message.is_empty() {
            page = page.child(status_banner(
                "backup-message",
                &self.message_type,
                self.message.clone(),
            ));
        }

        // 数据目录
        let data_dir_badge = if self.data_dir_is_custom {
            ("自定义", tone_hex("info"))
        } else {
            ("默认", muted_tone_hex())
        };
        let mut dir_card = card("backup-data-dir-card")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_FOLDER, 14., text_c()))
                    .child(
                        Label::new("数据目录")
                            .text_sm().text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("backup-data-dir-title"),
                    )
                    .child(
                        div()
                            .px_2().py(px(1.)).rounded(px(999.))
                            .bg(tinted(data_dir_badge.1, 0.18))
                            .child(
                                Label::new(data_dir_badge.0)
                                    .text_xs().text_color(color(data_dir_badge.1))
                                    .id("backup-data-dir-badge"),
                            ),
                    ),
            )
            .child(
                h_flex().gap_3().items_center()
                    .child(
                        Label::new("当前路径")
                            .text_xs().text_color(muted_c()).w(px(80.))
                            .id("backup-data-dir-current-label"),
                    )
                    .child(Input::new(&self.data_dir_edit_input).id("backup-data-dir-input").flex_1())
                    .child(
                        secondary_btn("backup-data-dir-pick")
                            .xsmall().label("选择")
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.pick_path(InputTarget::DataDir, true, "选择 Lite 数据目录", cx)
                            })),
                    ),
            )
            .child(
                h_flex().gap_3().items_center()
                    .child(
                        Label::new("默认路径")
                            .text_xs().text_color(muted_c()).w(px(80.))
                            .id("backup-data-dir-default-label"),
                    )
                    .child(
                        Label::new(self.data_dir_default.clone())
                            .text_xs().text_color(muted_c())
                            .id("backup-data-dir-default"),
                    ),
            )
            .child(
                h_flex().w_full().justify_end().items_center().gap_3()
                    .child(
                        primary_btn("backup-data-dir-save")
                            .label(if self.data_dir_saving { "保存中..." } else { "💾 保存" })
                            .disabled(self.data_dir_saving)
                            .on_click(cx.listener(|v, _, _, cx| v.save_data_dir(cx))),
                    )
                    .when(self.data_dir_is_custom, |p| {
                        p.child(
                            secondary_btn("backup-data-dir-reset")
                                .label("恢复默认")
                                .on_click(cx.listener(|v, _, _, cx| v.reset_data_dir(cx))),
                        )
                    }),
            );
        if self.data_dir_need_restart {
            dir_card = dir_card.child(status_banner(
                "backup-data-dir-restart",
                "warning",
                "⚠️ 数据目录已更新，需要重启应用才能生效",
            ));
        }

        // Git 数据同步
        let git_enabled_flag = self.git_enabled;
        let git_ok = git_status_ok(&self.git_status);
        let git_tone = if git_ok { tone_hex("success") } else { tone_hex("error") };
        let mut git_card = card("backup-git-card")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_REFRESH, 14., text_c()))
                    .child(
                        Label::new("Git 数据同步")
                            .text_sm().text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("backup-git-title"),
                    )
                    .when(git_enabled_flag, |p| {
                        p.child(
                            div()
                                .px_2().py(px(1.)).rounded(px(999.))
                                .bg(tinted(git_tone, 0.18))
                                .child(
                                    Label::new(if git_ok { "✓ 正常" } else { "✗ 错误" })
                                        .text_xs()
                                        .text_color(color(git_tone))
                                        .id("backup-git-badge"),
                                ),
                        )
                    }),
            )
            .child(
                h_flex().w_full().justify_between().items_center()
                    .child(
                        Label::new("启用 Git 同步")
                            .text_sm().text_color(text_c()).id("backup-git-enabled-label"),
                    )
                    .child(Switch::new("backup-git-enabled").checked(self.git_enabled).on_click({
                        let h = this.clone();
                        move |c, _, app| {
                            let c = *c;
                            let _ = h.update(app, |v, cx| {
                                v.git_enabled = c;
                                v.save_git_sync_config(cx);
                                cx.notify();
                            });
                        }
                    })),
            );
        if self.git_enabled {
            let syncing = self.git_syncing;
            git_card = git_card
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("远程仓库地址")
                                .text_xs().text_color(muted_c()).w(px(120.))
                                .id("backup-git-remote-label"),
                        )
                        .child(Input::new(&self.git_remote_input).id("backup-git-remote").flex_1())
                        .child(
                            secondary_btn("backup-git-init")
                                .xsmall()
                                .label(if syncing { "初始化中..." } else { "初始化" })
                                .disabled(syncing)
                                .on_click(cx.listener(|v, _, _, cx| v.git_init(cx))),
                        ),
                )
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("同步分支")
                                .text_xs().text_color(muted_c()).w(px(120.))
                                .id("backup-git-branch-label"),
                        )
                        .child(Input::new(&self.git_branch_input).id("backup-git-branch").w(px(120.))),
                )
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("同步间隔（分钟）")
                                .text_xs().text_color(muted_c()).w(px(120.))
                                .id("backup-git-interval-label"),
                        )
                        .child(Input::new(&self.git_interval_input).id("backup-git-interval").w(px(80.))),
                )
                .child(
                    h_flex().gap_3().items_center()
                        .child(
                            Label::new("SSH 私钥路径（可选）")
                                .text_xs().text_color(muted_c()).w(px(120.))
                                .id("backup-git-ssh-label"),
                        )
                        .child(Input::new(&self.git_ssh_input).id("backup-git-ssh").flex_1()),
                )
                .child(
                    h_flex().w_full().justify_end().items_center().gap_3()
                        .child(
                            secondary_btn("backup-git-pull")
                                .label(if syncing { "同步中..." } else { "⬇️ 拉取" })
                                .disabled(syncing)
                                .on_click(cx.listener(|v, _, _, cx| v.git_pull(cx))),
                        )
                        .child(
                            primary_btn("backup-git-push")
                                .label(if syncing { "同步中..." } else { "⬆️ 推送" })
                                .disabled(syncing)
                                .on_click(cx.listener(|v, _, _, cx| v.git_push(cx))),
                        ),
                );
            if let Some(last) = self.git_last_sync.clone() {
                git_card = git_card.child(status_banner(
                    "backup-git-last-sync",
                    "info",
                    format!("上次同步: {}", format_git_sync_time(&last)),
                ));
            }
            if let Some(err) = self.git_error.clone() {
                git_card = git_card.child(status_banner("backup-git-error", "error", err));
            }
        }

        page = page.child(dir_card).child(git_card);

        // 进度条（事件驱动）
        if self.progress.running || self.progress.done || self.progress.failed {
            let pct = self.progress.percent.clamp(0, 100);
            let bar_hex = if self.progress.failed { tone_hex("error") } else { tone_hex("info") };
            page = page.child(
                card("backup-progress-card").w_full().flex().flex_col().gap_2()
                    .child(
                        h_flex().w_full().justify_between().items_center()
                            .child(
                                Label::new(format!("备份进度 · {}", self.progress.stage))
                                    .text_sm().text_color(color(tone_hex("info")))
                                    .id("backup-progress-stage"),
                            )
                            .child(
                                Label::new(format!("{}%", self.progress.percent))
                                    .text_sm().text_color(text_c())
                                    .id("backup-progress-percent"),
                            ),
                    )
                    .child(
                        div().w_full().h(px(10.)).rounded(px(5.)).bg(border_c())
                            .child(
                                div().h_full()
                                    .w(relative(pct as f32 / 100.0))
                                    .rounded(px(5.))
                                    .bg(color(bar_hex)),
                            ),
                    ),
            );
        }

        // 备份任务（Lite 扩展）
        let mut tasks_card = card("backup-tasks")
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                h_flex().w_full().justify_between().items_center()
                    .child(
                        Label::new(format!("备份任务 ({})", self.tasks.len()))
                            .text_base().text_color(text_c())
                            .id("backup-tasks-title"),
                    )
                    .child(
                        primary_btn("backup-add-task")
                            .xsmall().label("+ 新增任务")
                            .on_click(cx.listener(|v, _, _, cx| v.open_form(None, cx))),
                    ),
            );
        if self.tasks.is_empty() {
            tasks_card = tasks_card.child(
                Label::new("暂无备份任务（新增任务仅允许隔离目录 / /tmp 测试路径）")
                    .text_xs().text_color(muted_c()).id("backup-no-tasks"),
            );
        } else {
            let tasks = self.tasks.clone();
            tasks_card = tasks_card.child(
                v_flex().id("backup-task-list").gap_2().children(
                    tasks.into_iter().enumerate().map(|(i, t)| {
                        let run = t.clone();
                        let edit = t.clone();
                        let tid = t.id.clone();
                        let h_del = this.clone();
                        h_flex()
                            .id(ElementId::Name(format!("backup-task-{}", i).into()))
                            .gap_3().items_center().px_3().py_2().rounded(px(6.))
                            .bg(surface_alt_c())
                            .child(
                                div()
                                    .id(ElementId::Name(format!("backup-task-info-{}", i).into()))
                                    .flex_1().flex().flex_col().gap_1()
                                    .child(Label::new(t.name.clone()).text_sm().text_color(text_c()))
                                    .child(
                                        Label::new(format!(
                                            "[{}] 源: {} → 目标: {} · {} {}",
                                            t.kind,
                                            t.source,
                                            t.target,
                                            if t.frequency == "weekly" { "每周" } else { "每天" },
                                            t.time
                                        ))
                                        .text_xs().text_color(muted_c()),
                                    ),
                            )
                            .child(
                                primary_btn(ElementId::Name(format!("backup-run-{}", i).into()))
                                    .xsmall().label("立即备份")
                                    .on_click(cx.listener(move |v, _, _, cx| v.run_backup(run.clone(), cx))),
                            )
                            .child(
                                secondary_btn(ElementId::Name(format!("backup-edit-{}", i).into()))
                                    .xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, _, cx| v.open_form(Some(edit.clone()), cx))),
                            )
                            .child(
                                danger_btn(ElementId::Name(format!("backup-del-{}", i).into()))
                                    .xsmall().label("删除")
                                    .on_click(move |_, _, app| {
                                        let tid = tid.clone();
                                        let _ = h_del.update(app, |v, cx| {
                                            v.delete_confirm = Some(tid);
                                            cx.notify();
                                        });
                                    }),
                            )
                    }),
                ),
            );
        }

        // 备份历史（Lite 扩展）
        let mut history_card = card("backup-history")
            .w_full().flex().flex_col().gap_2()
            .child(
                Label::new(format!("备份历史 ({})", self.history.len()))
                    .text_base().text_color(text_c()).id("backup-history-title"),
            );
        if self.history.is_empty() {
            history_card = history_card.child(
                Label::new("暂无备份历史").text_xs().text_color(muted_c()).id("backup-no-history"),
            );
        } else {
            let rows = self.history.clone();
            history_card = history_card.child(
                v_flex().id("backup-history-list").gap_2().children(
                    rows.into_iter().enumerate().map(|(i, h)| {
                        let row = h.clone();
                        let ok = h.status == "success";
                        h_flex()
                            .id(ElementId::Name(format!("backup-hist-{}", i).into()))
                            .gap_3().items_center().px_3().py_2().rounded(px(6.))
                            .bg(surface_alt_c())
                            .child(
                                Label::new(if ok { "✓" } else { "✗" })
                                    .text_sm().text_color(color(if ok { tone_hex("success") } else { tone_hex("error") })),
                            )
                            .child(Label::new(h.name.clone()).text_xs().text_color(text_c()))
                            .child(Label::new(format_bytes(h.size)).text_xs().text_color(muted_c()))
                            .child(
                                Label::new(h.created_at.chars().take(19).collect::<String>())
                                    .text_xs().text_color(muted_c()),
                            )
                            .child(
                                Label::new(h.file_path.clone())
                                    .text_xs().text_color(muted_c()).flex_1(),
                            )
                            .child(
                                danger_btn(ElementId::Name(format!("backup-restore-{}", i).into()))
                                    .xsmall().label("恢复…")
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.open_restore_modal(Some(&row), cx)
                                    })),
                            )
                    }),
                ),
            );
        }
        page = page.child(tasks_card).child(history_card);

        // 模态层必须放在滚动容器之外：否则页面滚动后 absolute().top_0() 会相对
        // 滚动内容顶部定位，导致弹窗被顶出可视区/标题被裁剪。
        let mut root = div().id("backup-viewport").relative().size_full().child(page);

        // ==================== 导出 Modal ====================
        if self.export_open {
            let h_close = this.clone();
            let h_cancel = this.clone();
            let modal = card("backup-export-modal").w(px(560.)).flex().flex_col().gap_3()
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(
                            h_flex().gap_2().items_center()
                                .child(svg_icon(ICON_SAVE, 16., text_c()))
                                .child(
                                    Label::new("导出完整备份").text_lg().text_color(text_c())
                                        .id("backup-export-modal-title"),
                                ),
                        )
                        .child(
                            Button::new("backup-export-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| {
                                        v.export_open = false;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("保存路径（.stbackup）").text_xs().text_color(muted_c())
                                .id("backup-export-path-label"),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Input::new(&self.export_path_input).id("backup-export-path").flex_1())
                                .child(
                                    secondary_btn("backup-export-pick").xsmall().label("选择")
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.pick_path(InputTarget::ExportPath, true, "选择导出目录", cx)
                                        })),
                                ),
                        ),
                )
                .child(warning_panel(
                    "backup-export-warning",
                    "导出包含全部模块数据（服务器密码以密文随备份导出），请妥善保管备份文件。跨机器导入时路径会自动改写为本机目录。",
                ))
                .child(
                    h_flex().w_full().justify_end().items_center().gap_2()
                        .child(
                            Button::new("backup-export-cancel").ghost().label("取消")
                                .on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| {
                                        v.export_open = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            primary_btn("backup-export-confirm")
                                .label(if self.exporting { "导出中..." } else { "导出" })
                                .disabled(self.exporting)
                                .on_click(cx.listener(|v, _, _, cx| v.confirm_export(cx))),
                        ),
                );
            root = root.child(modal_overlay("backup-export-overlay", modal).occlude());
        }

        // ==================== 导入 Modal ====================
        if self.import_open {
            let h_close = this.clone();
            let h_cancel = this.clone();
            let mode = self.import_mode.clone();
            let mut modes = v_flex().id("backup-import-modes").gap_2();
            for (val, label) in [("replace", IMPORT_REPLACE_LABEL), ("merge", IMPORT_MERGE_LABEL)] {
                let checked = mode == val;
                let h_mode = this.clone();
                let val_s = val.to_string();
                modes = modes.child(
                    h_flex().gap_2().items_center()
                        .child(
                            Radio::new(ElementId::Name(format!("backup-import-mode-radio-{}", val).into()))
                                .checked(checked)
                                .on_click(move |_, _, app| {
                                    let val_s = val_s.clone();
                                    let _ = h_mode.update(app, |v, cx| {
                                        v.import_mode = val_s.clone();
                                        v.needs_dropdown_sync = true;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Label::new(label).text_sm().text_color(text_c())
                                .id(ElementId::Name(format!("backup-import-mode-label-{}", val).into())),
                        ),
                );
            }
            let modal = card("backup-import-modal").w(px(560.)).flex().flex_col().gap_3()
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(
                            Label::new("导入备份").text_lg().text_color(text_c())
                                .id("backup-import-modal-title"),
                        )
                        .child(
                            Button::new("backup-import-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| {
                                        v.import_open = false;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("备份文件路径（.stbackup）").text_xs().text_color(muted_c())
                                .id("backup-import-path-label"),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Input::new(&self.import_path_input).id("backup-import-path").flex_1())
                                .child(
                                    secondary_btn("backup-import-pick").xsmall().label("选择文件")
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.pick_path(InputTarget::ImportPath, false, "选择备份文件 (.stbackup)", cx)
                                        })),
                                ),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("导入模式").text_xs().text_color(muted_c())
                                .id("backup-import-mode-modal-label"),
                        )
                        .child(modes),
                )
                .child(warning_panel("backup-import-warning", import_mode_warning(&mode)))
                .child(
                    h_flex().w_full().justify_end().items_center().gap_2()
                        .child(
                            Button::new("backup-import-cancel").ghost().label("取消")
                                .on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| {
                                        v.import_open = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            primary_btn("backup-import-confirm")
                                .label(if self.importing { "导入中..." } else { "开始导入" })
                                .disabled(self.importing)
                                .on_click(cx.listener(|v, _, _, cx| v.confirm_import(cx))),
                        ),
                );
            root = root.child(modal_overlay("backup-import-overlay", modal).occlude());
        }

        // ==================== 恢复 Modal ====================
        if self.restore_open {
            let h_close = this.clone();
            let h_cancel = this.clone();
            let mode = self.restore_mode.clone();
            let mut modes = v_flex().id("backup-restore-modes").gap_2();
            for (val, label) in [("replace", IMPORT_REPLACE_LABEL), ("merge", IMPORT_MERGE_LABEL)] {
                let checked = mode == val;
                let h_mode = this.clone();
                let val_s = val.to_string();
                modes = modes.child(
                    h_flex().gap_2().items_center()
                        .child(
                            Radio::new(ElementId::Name(format!("backup-restore-mode-radio-{}", val).into()))
                                .checked(checked)
                                .on_click(move |_, _, app| {
                                    let val_s = val_s.clone();
                                    let _ = h_mode.update(app, |v, cx| {
                                        v.restore_mode = val_s.clone();
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Label::new(label).text_sm().text_color(text_c())
                                .id(ElementId::Name(format!("backup-restore-mode-label-{}", val).into())),
                        ),
                );
            }
            let warning = if mode == "merge" {
                format!(
                    "合并恢复仅补充本地缺失数据，本地已有同 ID 记录保留；恢复写入 Lite 隔离数据目录（{}），不会触碰生产库。",
                    self.data_dir_current
                )
            } else {
                format!(
                    "覆盖恢复会用备份覆盖 Lite 隔离数据目录（{}）中的同 ID 数据，此操作不可撤销；请先导出当前数据备份。不会触碰生产库 ~/.supertool/supertool.db。",
                    self.data_dir_current
                )
            };
            let modal = card("backup-restore-modal").w(px(580.)).flex().flex_col().gap_3()
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(
                            Label::new("恢复备份").text_lg().text_color(text_c())
                                .id("backup-restore-modal-title"),
                        )
                        .child(
                            Button::new("backup-restore-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| {
                                        v.restore_open = false;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .when(!self.restore_source_name.is_empty(), |p| {
                    p.child(
                        Label::new(format!("来源: {}", self.restore_source_name))
                            .text_xs().text_color(muted_c())
                            .id("backup-restore-source"),
                    )
                })
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("备份文件路径（.stbackup）").text_xs().text_color(muted_c())
                                .id("backup-restore-path-label"),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Input::new(&self.restore_file_input).id("backup-restore-path").flex_1())
                                .child(
                                    secondary_btn("backup-restore-pick").xsmall().label("选择文件")
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.pick_path(InputTarget::RestoreFile, false, "选择要恢复的备份文件 (.stbackup)", cx)
                                        })),
                                ),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("恢复模式").text_xs().text_color(muted_c())
                                .id("backup-restore-mode-modal-label"),
                        )
                        .child(modes),
                )
                .child(warning_panel("backup-restore-warning", warning))
                .child(
                    h_flex().w_full().justify_end().items_center().gap_2()
                        .child(
                            Button::new("backup-restore-cancel").ghost().label("取消")
                                .on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| {
                                        v.restore_open = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            danger_btn("backup-restore-confirm")
                                .label(if self.restoring { "恢复中..." } else { "确认恢复" })
                                .disabled(self.restoring)
                                .on_click(cx.listener(|v, _, _, cx| v.confirm_restore(cx))),
                        ),
                );
            root = root.child(modal_overlay("backup-restore-overlay", modal).occlude());
        }

        // ==================== 任务表单 Modal ====================
        if self.form_open {
            let h_close = this.clone();
            let h_cancel = this.clone();
            let modal = card("backup-form").w(px(560.)).flex().flex_col().gap_3()
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(
                            Label::new("新增/编辑备份任务").text_lg().text_color(text_c())
                                .id("backup-form-title"),
                        )
                        .child(
                            Button::new("backup-form-close").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| {
                                        v.form_open = false;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("任务名称 *").text_xs().text_color(muted_c())
                                .id("backup-form-name-label"),
                        )
                        .child(Input::new(&self.form_name).id("backup-form-name").w_full()),
                )
                .child(
                    h_flex().w_full().gap_3().items_start()
                        .child(
                            v_flex().gap_1().flex_1()
                                .child(
                                    Label::new("备份频率").text_xs().text_color(muted_c())
                                        .id("backup-form-freq-label"),
                                )
                                .child(self.d_form_freq.element("backup-form-freq", 180.)),
                        )
                        .child(
                            v_flex().gap_1()
                                .child(
                                    Label::new("备份时间（HH:MM）").text_xs().text_color(muted_c())
                                        .id("backup-form-time-label"),
                                )
                                .child(Input::new(&self.form_time_input).id("backup-form-time").w(px(120.))),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("备份源路径").text_xs().text_color(muted_c())
                                .id("backup-form-source-label"),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Input::new(&self.form_source).id("backup-form-source").flex_1())
                                .child(
                                    secondary_btn("backup-form-source-pick").xsmall().label("选择")
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.pick_path(InputTarget::TaskSource, true, "选择备份源目录", cx)
                                        })),
                                ),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Label::new("备份输出目录").text_xs().text_color(muted_c())
                                .id("backup-form-target-label"),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Input::new(&self.form_target).id("backup-form-target").flex_1())
                                .child(
                                    secondary_btn("backup-form-target-pick").xsmall().label("选择")
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.pick_path(InputTarget::TaskTarget, true, "选择备份输出目录", cx)
                                        })),
                                ),
                        ),
                )
                .child(warning_panel(
                    "backup-form-warning",
                    "安全校验：禁止填写 ~/.supertool/supertool.db、/etc 等生产/系统路径或 .. 穿越。备份产物为 .stbackup，可在「备份历史」中恢复（仅作用于隔离数据目录 / /tmp 测试路径）。",
                ))
                .child(
                    h_flex().w_full().justify_end().items_center().gap_2()
                        .child(
                            Button::new("backup-form-cancel").ghost().label("取消")
                                .on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| {
                                        v.form_open = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            primary_btn("backup-form-save").label("保存")
                                .on_click(cx.listener(|v, _, _, cx| v.save_form(cx))),
                        ),
                );
            root = root.child(modal_overlay("backup-form-overlay", modal).occlude());
        }

        // ==================== 删除任务确认 Modal ====================
        if let Some(id) = self.delete_confirm.clone() {
            let name = self
                .tasks
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| id.clone());
            let h_close = this.clone();
            let h_cancel = this.clone();
            let modal = card("backup-delete-modal").w(px(420.)).flex().flex_col().gap_3()
                .child(
                    h_flex().w_full().justify_between().items_center()
                        .child(
                            Label::new("确认").text_lg().text_color(text_c())
                                .id("backup-delete-title"),
                        )
                        .child(
                            Button::new("backup-delete-x").ghost().xsmall().label("×")
                                .on_click(move |_, _, app| {
                                    let _ = h_close.update(app, |v, cx| {
                                        v.delete_confirm = None;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    h_flex().gap_3().items_start()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .size(px(20.)).text_color(color(tone_hex("warning"))),
                        )
                        .child(
                            Label::new(format!(
                                "确认删除备份任务「{}」？此操作不可撤销。",
                                name
                            ))
                            .text_sm().text_color(text_c())
                            .id("backup-delete-message"),
                        ),
                )
                .child(
                    h_flex().w_full().justify_end().items_center().gap_2()
                        .child(
                            Button::new("backup-delete-cancel").ghost().label("取消")
                                .on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| {
                                        v.delete_confirm = None;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            danger_btn("backup-delete-confirm").label("删除")
                                .on_click(cx.listener(move |v, _, _, cx| v.delete_task(id.clone(), cx))),
                        ),
                );
            root = root.child(modal_overlay("backup-delete-overlay", modal).occlude());
        }

        // ==================== 覆盖导入二次确认 Modal（backup-import-ask / backup-confirm-*） ====================
        if self.import_ask_open {
            let h_close = this.clone();
            let path = self.input_value(&self.import_path_input, cx);
            let mode = self.import_mode.clone();
            let modal = modal_card("backup-import-ask")
                .w(px(480.))
                .child(modal_header(
                    modal_title("确认覆盖导入备份").id("backup-confirm-title"),
                    modal_close_btn("backup-confirm-close").on_click(move |_, _, app| {
                        let _ = h_close.update(app, |v, cx| {
                            v.import_ask_open = false;
                            v.import_open = true;
                            cx.notify();
                        });
                    }),
                ))
                .child(
                    v_flex().px(px(24.)).py(px(18.)).gap_2()
                        .child(
                            Label::new("覆盖模式会先清空备份中包含的数据表再写入备份内容，本地独有记录将被删除且不可撤销。")
                                .text_sm().text_color(text_c()).id("backup-confirm-msg"),
                        )
                        .child(
                            Label::new(format!("备份文件：{}", path))
                                .text_xs().text_color(muted_c()).id("backup-confirm-file"),
                        )
                        .child(warning_panel(
                            "backup-confirm-warning",
                            "确认继续执行覆盖导入？仅作用于当前 Lite 隔离数据目录。",
                        )),
                )
                .child(modal_footer(
                    h_flex().gap_2().items_center()
                        .child(
                            secondary_btn("backup-confirm-no").label("取消")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.import_ask_open = false;
                                    v.import_open = true;
                                    cx.notify();
                                })),
                        )
                        .child(
                            danger_btn("backup-confirm-yes").label("确认覆盖导入")
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.import_ask_open = false;
                                    let path = v.input_value(&v.import_path_input, cx);
                                    let mode = mode.clone();
                                    v.run_import_from(path, mode, true, cx);
                                })),
                        ),
                ));
            root = root.child(modal_overlay("backup-confirm-overlay", modal).occlude());
        }

        if let Some(modal) = render_file_picker(&self.picker, cx) {
            root = root.child(modal);
        }
        root
    }
}

impl FilePickerHost for BackupView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(target) = self.picker_target.take() {
            self.apply_picked_path(target, path.to_string_lossy().to_string(), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn export_import_messages_match_original_copy() {
        let ok = json!({
            "success": true,
            "path": "/tmp/f15/a.stbackup",
            "tableCount": 12,
            "totalItems": 345,
            "warnings": []
        });
        assert_eq!(
            format_export_message(&ok),
            (
                "success".to_string(),
                "完整备份已导出: /tmp/f15/a.stbackup（12 个表，345 条记录）".to_string()
            )
        );
        let warn = json!({
            "success": true,
            "path": "/tmp/f15/a.stbackup",
            "tableCount": 12,
            "totalItems": 345,
            "warnings": ["t1 failed", "t2 failed", "t3 failed"]
        });
        let (ty, msg) = format_export_message(&warn);
        assert_eq!(ty, "warning");
        assert!(msg.ends_with("（3 张表导出失败：t1 failed、t2 failed...）"), "{}", msg);
        let fail = json!({"success": false, "error": "disk full"});
        assert_eq!(
            format_export_message(&fail),
            ("error".to_string(), "导出失败: disk full".to_string())
        );

        let imp_ok = json!({
            "success": true,
            "importedCount": 42,
            "skippedCount": 3,
            "pathRewritten": 2,
            "errors": []
        });
        assert_eq!(
            format_import_message(&imp_ok, "merge"),
            (
                "success".to_string(),
                "成功导入 42 条记录，跳过 3 条重复数据，跨机器路径改写 2 处".to_string()
            )
        );
        assert_eq!(
            format_import_message(&imp_ok, "replace").1,
            "成功导入 42 条记录，跳过 3 条，跨机器路径改写 2 处"
        );
        let partial = json!({
            "success": false,
            "importedCount": 5,
            "skippedCount": 0,
            "pathRewritten": 0,
            "errors": ["e1", "e2", "e3"]
        });
        let (ty, msg) = format_import_message(&partial, "replace");
        assert_eq!(ty, "warning");
        assert_eq!(msg, "部分导入成功：导入 5 条（3 条错误：e1；e2...）");
        let fail = json!({"success": false, "importedCount": 0, "errors": ["boom", "x"]});
        assert_eq!(
            format_import_message(&fail, "replace"),
            ("error".to_string(), "导入失败: boom；x".to_string())
        );
    }

    #[test]
    fn git_time_size_and_path_guards() {
        use chrono::{Local, NaiveDate, TimeZone};
        let now = Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(2026, 12, 31)
                    .unwrap()
                    .and_hms_opt(12, 0, 0)
                    .unwrap(),
            )
            .single()
            .unwrap();
        assert_eq!(
            format_git_sync_time_at(&(now - chrono::Duration::minutes(2)).to_rfc3339(), now),
            "2 分钟前"
        );
        assert_eq!(
            format_git_sync_time_at(&(now - chrono::Duration::minutes(10)).to_rfc3339(), now),
            "10 分钟前"
        );
        assert_eq!(
            format_git_sync_time_at(&(now - chrono::Duration::minutes(120)).to_rfc3339(), now),
            "2 小时前"
        );
        assert_eq!(
            format_git_sync_time_at(&(now - chrono::Duration::days(3)).to_rfc3339(), now),
            "2026/12/28"
        );
        assert_eq!(format_git_sync_time_at("not-a-date", now), "not-a-date");
        assert!(git_status_ok("synced"));
        assert!(git_status_ok("initialized"));
        assert!(!git_status_ok("configured"));

        assert!(validate_backup_file_path("/tmp/f15/backup.stbackup").is_ok());
        assert!(validate_backup_file_path("/tmp/f15/backup.zip").is_err());
        assert!(validate_backup_file_path("").is_err());
        assert!(validate_lite_data_dir_path("/tmp/f15/new-data").is_ok());
        assert!(validate_lite_data_dir_path("relative/path").is_err());
        assert!(validate_lite_data_dir_path("/home/u/.supertool").is_err());
        assert!(validate_lite_data_dir_path("/tmp/../etc").is_err());
        assert!(validate_lite_data_dir_path("/etc/foo").is_err());

        assert_eq!(format_size_human(0), "0 B");
        assert_eq!(format_size_human(2048), "2.0 KB");
        assert_eq!(format_size_human(1_048_576), "1.0 MB");
        assert_eq!(sanitize_backup_file_stem("F15 Backup / 测试"), "F15_Backup___测试");
        assert_eq!(sanitize_backup_file_stem("///"), "backup");
    }

    #[test]
    fn auto_snapshot_toggle_and_clear_only_touches_given_dir() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "lite-f15-snap-test-{}-{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&base).unwrap();
        let db = base.join("supertool.db");
        std::fs::write(&db, b"db").unwrap();
        let snap = base.join("supertool.db.auto-bak-20260101-000000");
        std::fs::write(&snap, b"hello").unwrap();
        let info = load_snapshot_info(&base);
        assert_eq!(info.snapshots.len(), 1);
        assert_eq!(info.total_bytes, 5);
        assert!(!info.disabled);
        assert!(supertool_core::db::set_auto_snapshot_disabled(&db, true).is_ok());
        assert!(supertool_core::db::auto_snapshot_disabled(&db));
        assert!(supertool_core::db::set_auto_snapshot_disabled(&db, false).is_ok());
        assert!(!supertool_core::db::auto_snapshot_disabled(&db));
        let (freed, removed) = supertool_core::db::clear_auto_snapshots(&db);
        assert_eq!(removed, 1);
        assert_eq!(freed, 5);
        assert!(load_snapshot_info(&base).snapshots.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn backup_export_import_restore_roundtrip_in_tmp() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "lite-f15-backup-test-{}-{}",
            std::process::id(),
            nanos
        ));
        let data_dir = base.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::write(data_dir.join(".no-auto-bak"), b"test\n").unwrap();
        let core = supertool_core::logic::CoreService::new(
            supertool_core::db::Database::new(&data_dir.join("supertool.db")).unwrap(),
            data_dir.clone(),
        );
        let created = core
            .add_todo(json!({"text": "F15 恢复回归待办", "priority": "high"}))
            .await
            .unwrap();
        let tid = created["id"].as_str().unwrap().to_string();

        let backup_path = base.join("roundtrip.stbackup");
        let res = supertool_core::commands_data_backup::export_all_data_core(
            &core,
            backup_path.to_str().unwrap(),
        )
        .await
        .unwrap();
        let (ty, msg) = format_export_message(&res);
        assert_eq!(ty, "success", "{}", msg);
        assert!(msg.contains("完整备份已导出"), "{}", msg);

        // 清空隔离库后从 .stbackup 恢复（replace 模式）——只操作 /tmp 临时目录
        core.db_write(|conn| {
            conn.execute("DELETE FROM todos WHERE id = ?1", rusqlite::params![tid])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap()
        .unwrap();
        assert_eq!(core.get_all_todos().await.unwrap().as_array().unwrap().len(), 0);

        let zip = std::fs::read(&backup_path).unwrap();
        let (json_str, receipts) = supertool_core::logic::backup::read_backup_zip(&zip).unwrap();
        assert!(receipts.is_empty());
        let data: Value = serde_json::from_str(&json_str).unwrap();
        let (imported, skipped, errors, rewritten) =
            core.import_all_tables(data, "replace").await.unwrap();
        assert!(imported > 0, "应导入至少一条记录，实际 {}", imported);
        assert!(errors.is_empty(), "导入错误: {:?}", errors);
        let todos = core.get_all_todos().await.unwrap();
        let restored = todos
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["text"].as_str() == Some("F15 恢复回归待办"));
        assert!(restored, "恢复后待办应存在: {}", todos);
        let import_json = json!({
            "success": errors.is_empty(),
            "importedCount": imported,
            "skippedCount": skipped,
            "pathRewritten": rewritten,
            "errors": errors
        });
        let (ity, imsg) = format_import_message(&import_json, "replace");
        assert_eq!(ity, "success");
        assert!(imsg.starts_with("成功导入 "), "{}", imsg);

        drop(core);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn data_dir_reset_default_removes_config_and_restores_default_path() {
        let base = std::env::temp_dir().join(format!(
            "f15-datadir-reset-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let cfg = base.join(".supertool-lite-dir");
        let default_dir = base.join("home/.supertool-lite");
        let custom_dir = base.join("custom-data");
        std::fs::create_dir_all(&custom_dir).unwrap();
        let default_s = default_dir.to_string_lossy().to_string();
        let custom_s = custom_dir.to_string_lossy().to_string();

        // 保存自定义目录：写配置文件并标记为自定义
        let (msg, custom, path) =
            apply_lite_data_dir_save(&custom_s, &default_s, &cfg).unwrap();
        assert!(msg.contains("数据目录已更新"));
        assert!(custom);
        assert_eq!(path, custom_s);
        assert_eq!(std::fs::read_to_string(&cfg).unwrap().trim(), custom_s);

        // 恢复默认：必须删除配置文件并返回默认路径/默认 badge
        let (msg, custom, path) = apply_lite_data_dir_save("", &default_s, &cfg).unwrap();
        assert!(msg.contains("已恢复默认数据目录"));
        assert!(!custom);
        assert_eq!(path, default_s);
        assert!(!cfg.exists(), "恢复默认后配置文件应被删除");

        // 配置文件已不存在时再次恢复默认仍应幂等成功
        let (msg2, custom2, path2) = apply_lite_data_dir_save("  ", &default_s, &cfg).unwrap();
        assert!(msg2.contains("已恢复默认数据目录"));
        assert!(!custom2);
        assert_eq!(path2, default_s);
        assert!(!cfg.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    // ==================== G02：自动备份后台调度/轮转单测 ====================

    fn auto_test_core(tag: &str) -> (supertool_core::logic::CoreService, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "lite-g02-auto-{}-{}",
            tag,
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"test\n").unwrap();
        let core = supertool_core::logic::CoreService::new(
            supertool_core::db::Database::new(&dir.join("supertool.db")).unwrap(),
            dir.clone(),
        );
        (core, dir)
    }

    fn auto_hm_time(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).single().unwrap()
    }

    #[test]
    fn auto_backup_decision_covers_due_dedupe_weekly_and_validation() {
        let daily = AutoBackupSettings {
            enabled: true,
            frequency: "daily".into(),
            time: "02:00".into(),
            path: String::new(),
        };
        // 2027-01-04 周一，2027-01-05 周二
        let before = auto_hm_time(2027, 1, 4, 1, 59);
        let due = auto_hm_time(2027, 1, 4, 2, 0);
        assert_eq!(auto_backup_decision(&daily, before, ""), AutoBackupDecision::NotDue);
        assert_eq!(auto_backup_decision(&daily, due, ""), AutoBackupDecision::Run);
        assert_eq!(
            auto_backup_decision(&daily, due, "2027-01-04"),
            AutoBackupDecision::AlreadyRan,
            "daily 同日去重"
        );
        assert_eq!(
            auto_backup_decision(&daily, auto_hm_time(2027, 1, 5, 2, 0), "2027-01-04"),
            AutoBackupDecision::Run,
            "daily 次日应再次执行"
        );

        let weekly = AutoBackupSettings {
            frequency: "weekly".into(),
            ..daily.clone()
        };
        let tuesday = auto_hm_time(2027, 1, 5, 12, 0);
        assert_eq!(
            auto_backup_decision(&weekly, tuesday, ""),
            AutoBackupDecision::NotMonday,
            "weekly 非周一不跑"
        );
        let monday = auto_hm_time(2027, 1, 4, 9, 30);
        assert_eq!(auto_backup_decision(&weekly, monday, ""), AutoBackupDecision::Run);
        assert_eq!(
            auto_backup_decision(&weekly, monday, "2027-01-04"),
            AutoBackupDecision::AlreadyRan,
            "weekly 本周一已跑后不重复"
        );

        let disabled = AutoBackupSettings { enabled: false, ..daily.clone() };
        assert_eq!(
            auto_backup_decision(&disabled, due, ""),
            AutoBackupDecision::Disabled
        );

        assert_eq!(format_auto_backup_last_success(""), None);
        assert_eq!(
            format_auto_backup_last_success("2027-01-01T05:22:57.39+08:00").unwrap().1,
            "自动备份成功: 2027-01-01 05:22:57"
        );
        assert!(import_mode_warning("replace").contains("清空备份中包含的数据表"));
        assert_eq!(parse_hhmm("23:59"), Some((23, 59)));
        assert_eq!(parse_hhmm("2:05"), Some((2, 5)));
        assert!(parse_hhmm("24:00").is_none());
        assert!(parse_hhmm("12:60").is_none());
        assert_eq!(auto_backup_target_minutes("非法"), 120, "非法时间回退 02:00");

        // 安全校验：拒绝生产目录 / 系统目录 / 路径穿越
        assert!(validate_auto_backup_dir("/tmp/lite-G02-backup/auto").is_ok());
        assert!(validate_auto_backup_dir("/tmp/lite-G02-backup/home/.supertool/backups").is_err());
        assert!(validate_auto_backup_dir("/tmp/x/../etc").is_err());
        assert!(validate_auto_backup_dir("/etc/backup").is_err());
        assert_eq!(
            resolve_auto_backup_dir(Path::new("/tmp/lite-data"), "   ").unwrap(),
            "/tmp/lite-data/backups"
        );
    }

    #[tokio::test]
    async fn auto_backup_tick_runs_once_per_day_and_defaults_to_isolated_dir() {
        let (core, dir) = auto_test_core("daily");
        core.set_setting("auto_backup_enabled", "true").await.unwrap();
        core.set_setting("auto_backup_frequency", "daily").await.unwrap();
        core.set_setting("auto_backup_time", "02:00").await.unwrap();
        core.set_setting("auto_backup_path", "").await.unwrap();

        let early = auto_hm_time(2027, 1, 4, 1, 0);
        assert_eq!(
            auto_backup_tick_at(&core, &dir, early).await.unwrap(),
            AutoBackupTickResult::Skipped(AutoBackupDecision::NotDue)
        );

        let now = auto_hm_time(2027, 1, 4, 12, 0);
        let ran = auto_backup_tick_at(&core, &dir, now).await.unwrap();
        let backup_path = match ran {
            AutoBackupTickResult::Ran { path } => path,
            other => panic!("应执行自动备份，实际 {:?}", other),
        };
        // 空路径必须落到当前隔离数据目录的 backups/，而不是原版生产目录。
        assert!(
            backup_path.starts_with(dir.join("backups").to_string_lossy().as_ref()),
            "空路径默认应写入隔离目录: {}",
            backup_path
        );
        assert!(Path::new(&backup_path).is_file(), "应真实生成 .stbackup 文件");
        assert!(backup_path.ends_with(".stbackup"));
        assert_eq!(
            get_setting_str(&core, AUTO_BACKUP_MARKER_KEY).await.unwrap(),
            "2027-01-04"
        );
        let success = get_setting_str(&core, "auto_backup_last_success").await.unwrap();
        assert!(!success.trim().is_empty(), "成功应写入 auto_backup_last_success");
        assert!(success.starts_with("2027-01-04T12:00:00"), "{}", success);

        assert_eq!(
            auto_backup_tick_at(&core, &dir, now).await.unwrap(),
            AutoBackupTickResult::Skipped(AutoBackupDecision::AlreadyRan),
            "daily 同日不重复"
        );
        // 次日应再次执行
        let next_day = auto_hm_time(2027, 1, 5, 12, 0);
        assert!(matches!(
            auto_backup_tick_at(&core, &dir, next_day).await.unwrap(),
            AutoBackupTickResult::Ran { .. }
        ));

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn auto_backup_weekly_skips_non_monday_and_failure_clears_marker_for_retry() {
        let (core, dir) = auto_test_core("weekly");
        let out_dir = dir.join("auto-out");
        core.set_setting("auto_backup_enabled", "true").await.unwrap();
        core.set_setting("auto_backup_frequency", "weekly").await.unwrap();
        core.set_setting("auto_backup_time", "02:00").await.unwrap();
        core.set_setting("auto_backup_path", out_dir.to_str().unwrap()).await.unwrap();

        // 周二不跑
        let tuesday = auto_hm_time(2027, 1, 5, 12, 0);
        assert_eq!(
            auto_backup_tick_at(&core, &dir, tuesday).await.unwrap(),
            AutoBackupTickResult::Skipped(AutoBackupDecision::NotMonday)
        );
        assert!(!out_dir.exists(), "非周一不应创建备份产物");

        // 周一：先设置一个不可用目录（普通文件）触发失败 → 清去重标记
        let bad_path = dir.join("not-a-dir");
        std::fs::write(&bad_path, b"x").unwrap();
        core.set_setting("auto_backup_path", bad_path.to_str().unwrap()).await.unwrap();
        let monday = auto_hm_time(2027, 1, 4, 12, 0);
        let err = auto_backup_tick_at(&core, &dir, monday).await.unwrap_err();
        assert!(err.contains("自动备份失败"), "{}", err);
        assert_eq!(
            get_setting_str(&core, AUTO_BACKUP_MARKER_KEY).await.unwrap(),
            "",
            "失败后应清除去重标记，允许下一轮重试"
        );

        // 修正路径后同一轮/下一次 tick 重试成功
        core.set_setting("auto_backup_path", out_dir.to_str().unwrap()).await.unwrap();
        let ran = auto_backup_tick_at(&core, &dir, monday).await.unwrap();
        let backup_path = match ran {
            AutoBackupTickResult::Ran { path } => path,
            other => panic!("失败重试应成功，实际 {:?}", other),
        };
        assert!(Path::new(&backup_path).is_file());
        assert_eq!(
            get_setting_str(&core, AUTO_BACKUP_MARKER_KEY).await.unwrap(),
            "2027-01-04"
        );
        assert!(!get_setting_str(&core, "auto_backup_last_success").await.unwrap().is_empty());
        assert_eq!(
            auto_backup_tick_at(&core, &dir, monday).await.unwrap(),
            AutoBackupTickResult::Skipped(AutoBackupDecision::AlreadyRan),
            "weekly 同一周一成功后不重复"
        );

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn auto_backup_rotation_keeps_latest_14() {
        let (core, dir) = auto_test_core("rotate");
        let out_dir = dir.join("auto-out");
        std::fs::create_dir_all(&out_dir).unwrap();
        for i in 0..16 {
            let name = format!("supertool-auto-2020-01-{:02}.stbackup", i + 1);
            std::fs::write(out_dir.join(&name), b"old backup").unwrap();
            std::thread::sleep(Duration::from_millis(6));
        }
        core.set_setting("auto_backup_enabled", "true").await.unwrap();
        core.set_setting("auto_backup_frequency", "daily").await.unwrap();
        core.set_setting("auto_backup_time", "00:00").await.unwrap();
        core.set_setting("auto_backup_path", out_dir.to_str().unwrap()).await.unwrap();

        let now = auto_hm_time(2027, 6, 15, 12, 0);
        assert!(matches!(
            auto_backup_tick_at(&core, &dir, now).await.unwrap(),
            AutoBackupTickResult::Ran { .. }
        ));
        let mut files: Vec<String> = std::fs::read_dir(&out_dir)
            .unwrap()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_string_lossy().into_owned()))
            .filter(|n| n.starts_with("supertool-auto-") && n.ends_with(".stbackup"))
            .collect();
        files.sort();
        assert_eq!(files.len(), 14, "预置 16 份 + 新增 1 份后应轮转只保留最近 14 份: {:?}", files);
        for oldest in ["supertool-auto-2020-01-01.stbackup", "supertool-auto-2020-01-02.stbackup", "supertool-auto-2020-01-03.stbackup"] {
            assert!(!files.iter().any(|f| f == oldest), "最旧 3 份应被删除: {}", oldest);
        }
        assert!(files.iter().any(|f| f == "supertool-auto-2020-01-16.stbackup"));

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
