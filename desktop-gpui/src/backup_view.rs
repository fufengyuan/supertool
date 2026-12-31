//! W5 数据备份页：对齐 DataBackup.vue + DbAutoSnapshot.vue（导出/导入/自动备份/任务/进度/历史/恢复）。

use gpui_kit::component::checkbox::Checkbox;
use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w5_state::{
    BackupHistoryRow, BackupTask, ProgressState, apply_backup_progress, format_bytes,
    validate_backup_paths,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::sync::Arc;

pub struct BackupView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    tasks: Vec<BackupTask>,
    history: Vec<BackupHistoryRow>,
    auto_enabled: bool,
    auto_freq: String,
    auto_time: String,
    auto_path: String,
    import_mode: String,
    status: String,
    pub progress: ProgressState,
    confirm_action: Option<(String, String)>, // (restore/delete/import, id)
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_source: gpui_kit::Entity<InputState>,
    form_target: gpui_kit::Entity<InputState>,
}

impl BackupView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let dir = bridge.core().app_dir().to_string_lossy().to_string();
        Self {
            bridge, window: window.window_handle(), tasks: Vec::new(), history: Vec::new(),
            auto_enabled: false, auto_freq: "daily".into(), auto_time: "03:00".into(), auto_path: dir,
            import_mode: "replace".into(), status: "就绪 · 仅操作隔离目录与 /tmp 测试路径".into(),
            progress: ProgressState::default(), confirm_action: None, form_open: false, form_id: String::new(),
            form_name: mk(window, cx, "任务名称（必填）"),
            form_source: mk(window, cx, "备份源路径（隔离库或 /tmp 测试目录）"),
            form_target: mk(window, cx, "备份输出目录（隔离目录或 /tmp）"),
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            core.db_read(|conn| {
                let _ = conn.execute("CREATE TABLE IF NOT EXISTS lite_backup_tasks (id TEXT PRIMARY KEY, name TEXT, source TEXT, target TEXT, kind TEXT, frequency TEXT, time TEXT, enabled INTEGER)", []);
                let _ = conn.execute("CREATE TABLE IF NOT EXISTS lite_backup_history (id TEXT PRIMARY KEY, name TEXT, file_path TEXT, size INTEGER, created_at TEXT, status TEXT)", []);
                let mut s = conn.prepare("SELECT * FROM lite_backup_tasks ORDER BY name").map_err(|e| e.to_string())?;
                let tasks: Vec<Value> = s.query_map([], |r| Ok(json!({
                    "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                    "source": r.get::<_, String>(2)?, "target": r.get::<_, String>(3)?,
                    "kind": r.get::<_, String>(4)?, "frequency": r.get::<_, String>(5)?,
                    "time": r.get::<_, String>(6)?, "enabled": r.get::<_, i64>(7)?,
                }))).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
                let mut h = conn.prepare("SELECT * FROM lite_backup_history ORDER BY created_at DESC LIMIT 50").map_err(|e| e.to_string())?;
                let history: Vec<Value> = h.query_map([], |r| Ok(json!({
                    "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                    "file_path": r.get::<_, String>(2)?, "size": r.get::<_, i64>(3)? as u64,
                    "created_at": r.get::<_, String>(4)?, "status": r.get::<_, String>(5)?,
                }))).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
                Ok((tasks, history))
            })?
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((tasks, history)) => {
                        this.tasks = tasks.iter().map(BackupTask::from_value).collect();
                        this.history = history.iter().map(|h| BackupHistoryRow {
                            id: h["id"].as_str().unwrap_or("").into(), name: h["name"].as_str().unwrap_or("").into(),
                            file_path: h["file_path"].as_str().unwrap_or("").into(),
                            size: h["size"].as_u64().unwrap_or(0),
                            created_at: h["created_at"].as_str().unwrap_or("").into(),
                            status: h["status"].as_str().unwrap_or("").into(),
                        }).collect();
                        this.status = format!("备份任务 {} 个 · 历史 {} 条", this.tasks.len(), this.history.len());
                    }
                    Err(e) => this.status = format!("读取备份数据失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    pub fn open_form(&mut self, row: Option<BackupTask>, cx: &mut Context<Self>) {
        self.form_id = row.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        self.form_open = true;
        self.set_input(&self.form_name, row.as_ref().map(|r| r.name.as_str()).unwrap_or(""), cx);
        self.set_input(&self.form_source, row.as_ref().map(|r| r.source.as_str()).unwrap_or("/tmp/backup-w5-test-src"), cx);
        self.set_input(&self.form_target, row.as_ref().map(|r| r.target.as_str()).unwrap_or("/tmp/backup-w5-test-out"), cx);
        cx.notify();
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let name = self.form_name.read(cx).value().trim().to_string();
        let source = self.form_source.read(cx).value().trim().to_string();
        let target = self.form_target.read(cx).value().trim().to_string();
        if name.is_empty() { self.status = "任务名称不能为空".into(); cx.notify(); return; }
        if let Err(e) = validate_backup_paths(&source, &target, None) {
            self.status = e; cx.notify(); return;
        }
        let id = if self.form_id.is_empty() { format!("bk_{}", uuid::Uuid::new_v4().simple()) } else { self.form_id.clone() };
        let is_edit = !self.form_id.is_empty();
        let kind = if source.contains(".db") || source.contains("sqlite") { "SQLite" } else { "文件" };
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                if is_edit {
                    conn.execute("UPDATE lite_backup_tasks SET name=?2, source=?3, target=?4, kind=?5 WHERE id=?1",
                        rusqlite::params![id, name, source, target, kind]).map_err(|e| e.to_string())?;
                } else {
                    conn.execute("INSERT INTO lite_backup_tasks (id,name,source,target,kind,frequency,time,enabled) VALUES (?1,?2,?3,?4,?5,'daily','03:00',1)",
                        rusqlite::params![id, name, source, target, kind]).map_err(|e| e.to_string())?;
                }
                Ok(())
            })??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "备份任务已保存".into(), Err(e) => format!("保存失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_task(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_action = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| conn.execute("DELETE FROM lite_backup_tasks WHERE id=?1", rusqlite::params![id]).map_err(|e| e.to_string()))??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "备份任务已删除".into(), Err(e) => format!("删除失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    /// 立即备份：仅对隔离目录或 /tmp 测试源执行，事件驱动进度回调（core `ProgressSink` 同构语义）。
    pub fn run_backup(&mut self, task: BackupTask, cx: &mut Context<Self>) {
        if let Err(e) = validate_backup_paths(&task.source, &task.target, None) {
            self.status = e; cx.notify(); return;
        }
        self.progress = ProgressState { running: true, percent: 0, stage: "准备中", done: false, failed: false };
        self.status = format!("正在备份「{}」…", task.name);
        cx.notify();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(i64, String)>();
        let handle = cx.entity().clone();
        let handle_prog = handle.clone();
        let bridge = self.bridge.clone();
        let tid = task.id.clone();
        bridge.request(cx, move |core| async move {
            let sink: Arc<dyn Fn(i64, &str) + Send + Sync> = Arc::new(move |pct: i64, stage: &str| {
                let _ = tx.send((pct, stage.to_string()));
            });
            std::fs::create_dir_all(&task.target).map_err(|e| e.to_string())?;
            let src = std::path::PathBuf::from(&task.source);
            let dest = std::path::PathBuf::from(&task.target).join(format!("{}-{}.bak", task.name, chrono::Local::now().format("%Y%m%d-%H%M%S")));
            let _ = core;
            apply_backup_step(&src, &dest, sink.as_ref())?;
            let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
            let dest_str = dest.to_string_lossy().to_string();
            let now = chrono::Local::now().to_rfc3339();
            core.db_write_tx(move |conn| {
                conn.execute("INSERT INTO lite_backup_history (id,name,file_path,size,created_at,status) VALUES (?1,?2,?3,?4,?5,'success')",
                    rusqlite::params![format!("bh_{}", uuid::Uuid::new_v4().simple()), task.name, dest_str, size as i64, now])
                    .map_err(|e| e.to_string())?;
                Ok(())
            })??;
            Ok((tid, dest.to_string_lossy().to_string(), size))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((_tid, path, size)) => {
                        apply_backup_progress(&mut this.progress, 100, "done");
                        this.status = format!("备份完成: {}（{}）", path, format_bytes(size));
                    }
                    Err(e) => {
                        this.progress.failed = true; this.progress.running = false;
                        this.status = format!("备份失败: {}", e);
                    }
                }
                this.reload(cx);
            });
        });
        // 事件驱动消费进度（只更新进度状态，不 200ms 轮询）
        cx.spawn(async move |_this, app| {
            while let Some((pct, stage)) = rx.recv().await {
                app.update(|cx| {
                    handle_prog.update(cx, |this, cx| {
                        apply_backup_progress(&mut this.progress, pct, &stage);
                        cx.notify();
                    });
                });
            }
        }).detach();
    }

    pub fn restore(&mut self, row: BackupHistoryRow, cx: &mut Context<Self>) {
        self.confirm_action = None;
        if let Err(e) = validate_backup_paths(&row.file_path, &row.file_path, Some(&row.file_path)) {
            self.status = e; cx.notify(); return;
        }
        // Lite 恢复只做隔离校验与状态记录，绝不写入生产目录；真实恢复由原版桌面端执行。
        self.status = format!("恢复校验通过：{}（Lite 不覆盖生产库，真实恢复请用原版 SuperTool）", row.file_path);
        cx.notify();
    }

    pub fn export_data(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let dir = self.bridge.core().app_dir().join("exports");
        bridge.request(cx, move |core| async move {
            let _ = std::fs::create_dir_all(&dir);
            let out = dir.join(format!("lite-backup-{}.stbackup", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            supertool_core::commands_data_backup::export_all_data_core(&core, out.to_str().unwrap_or("")).await?;
            Ok(dir)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res {
                    Ok(dir) => format!("core 数据导出完成（产物见隔离目录 {}，未覆盖生产目录）", dir.display()),
                    Err(e) => format!("导出失败: {}", e),
                };
                cx.notify();
            });
        });
    }
}

/// 逐阶段事件驱动备份（不阻塞 GPUI 线程；仅操作调用方已校验的隔离路径）。
fn apply_backup_step(
    src: &std::path::Path, dest: &std::path::Path,
    sink: &(dyn Fn(i64, &str) + Send + Sync),
) -> Result<(), String> {
    sink(10, "准备");
    let bytes = if src.is_dir() {
        let mut buf = Vec::new();
        for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
            if let Ok(e) = entry {
                if e.path().is_file() {
                    buf.extend_from_slice(&std::fs::read(e.path()).map_err(|e| e.to_string())?);
                }
            }
        }
        buf
    } else {
        std::fs::read(src).map_err(|e| e.to_string())?
    };
    sink(55, "copy");
    std::fs::write(dest, &bytes).map_err(|e| e.to_string())?;
    sink(90, "压缩");
    sink(100, "完成");
    Ok(())
}

impl Render for BackupView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let mut root = v_flex().size_full().relative().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar();

        root = root
            .child(super::ui_style::page_header(
                "backup-header",
                "数据", "backup-eyebrow",
                "数据备份", "backup-title",
                "导出 / 导入 / 自动备份记录", "backup-subtitle",
                Some(super::icons::tabler_icon("data-backup", 18.)),
                Some(
                    h_flex().gap_2().items_center()
                        .child(secondary_btn("backup-export").label("完整备份 (.stbackup)")
                            .on_click(cx.listener(|v, _, _, cx| v.export_data(cx))))
                        .child(primary_btn("backup-add-task").label("+ 新增任务")
                            .on_click(cx.listener(|v, _, _, cx| v.open_form(None, cx))))
                        .into_any_element(),
                ),
            ))
            // 导入/导出 + 自动备份 + 数据库自动快照（对齐 DataBackup.vue 三卡）
            .child(
                h_flex().id("backup-cards").gap_3().items_start()
                    .child(card("backup-export-card").flex_1().flex().flex_col().gap_2()
                        .child(Label::new("数据导出 / 导入").text_sm().text_color(super::ui_style::text_c()))
                        .child(Label::new("导出所有模块数据为压缩包（服务器密码以密文随备份导出）；导入支持覆盖/合并。").text_xs().text_color(super::ui_style::muted_c()))
                        .child(h_flex().gap_1()
                            .child(chip_btn("backup-mode-replace", "覆盖 replace", self.import_mode == "replace")
                                .on_click(cx.listener(|v, _, _, cx| { v.import_mode = "replace".into(); cx.notify(); })))
                            .child(chip_btn("backup-mode-merge", "合并 merge", self.import_mode == "merge")
                                .on_click(cx.listener(|v, _, _, cx| { v.import_mode = "merge".into(); cx.notify(); }))))
                        .child(secondary_btn("backup-import-ask").xsmall().label("导入备份…")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = Some(("import".into(), v.import_mode.clone())); cx.notify(); }))))
                    .child(card("backup-auto-card").flex_1().flex().flex_col().gap_2()
                        .child(Label::new("自动备份设置（展示/编辑，Lite 不启动定时守护）").text_sm().text_color(super::ui_style::text_c()))
                        .child(h_flex().gap_2().items_center()
                            .child(Checkbox::new("backup-auto-enabled").checked(self.auto_enabled)
                                .on_click(cx.listener(|v, _, _, cx| { v.auto_enabled = !v.auto_enabled; cx.notify(); })))
                            .child(Label::new("启用自动备份").text_xs().text_color(super::ui_style::text_c())))
                        .child(h_flex().gap_2()
                            .child(chip_btn("backup-freq-daily", "每天", self.auto_freq == "daily")
                                .on_click(cx.listener(|v, _, _, cx| { v.auto_freq = "daily".into(); cx.notify(); })))
                            .child(chip_btn("backup-freq-weekly", "每周", self.auto_freq == "weekly")
                                .on_click(cx.listener(|v, _, _, cx| { v.auto_freq = "weekly".into(); cx.notify(); })))
                            .child(Label::new(format!("时间 {}", self.auto_time)).text_xs().text_color(super::ui_style::muted_c())))
                        .child(Label::new(format!("目录: {}", self.auto_path)).text_xs().text_color(super::ui_style::muted_c())))
                    .child(card("backup-snapshot-card").flex_1().flex().flex_col().gap_2()
                        .child(Label::new("数据库自动快照（独立机制）").text_sm().text_color(super::ui_style::text_c()))
                        .child(Label::new("原版「打开库即复制快照」与上方定时备份是两套独立机制；Lite 使用 .no-auto-bak 标记避免自动复制大库。").text_xs().text_color(super::ui_style::muted_c()))),
            )
            // 进度条（事件驱动）
            .when(self.progress.running || self.progress.done || self.progress.failed, |p| p.child(
                card("backup-progress-card").flex().flex_col().gap_2()
                    .child(h_flex().justify_between()
                        .child(Label::new(format!("备份进度 · {}", self.progress.stage)).text_sm().text_color(color(0x5fc8f5)))
                        .child(Label::new(format!("{}%", self.progress.percent)).text_sm().text_color(super::ui_style::text_c())))
                    .child(div().h(px(10.)).w_full().rounded(px(5.)).bg(super::ui_style::border_c())
                        .child(div().h_full().w(px((self.progress.percent as f32 / 100.0 * 1200.0).max(0.))).rounded(px(5.)).bg(color(if self.progress.failed { 0xf87171 } else { 0x5fc8f5 })))),
            ))
            // 备份任务列表
            .child(card("backup-tasks").flex().flex_col().gap_2()
                .child(Label::new(format!("备份任务 ({})", self.tasks.len())).text_base().text_color(super::ui_style::text_c()))
                .when(self.tasks.is_empty(), |p| p.child(
                    Label::new("暂无备份任务（新增任务仅允许隔离目录 / /tmp 测试路径）").text_xs().text_color(super::ui_style::muted_c()).id("backup-no-tasks"),
                ))
                .children(self.tasks.iter().enumerate().map(|(i, t)| {
                    let tid = t.id.clone();
                    let run = t.clone();
                    let edit = t.clone();
                    h_flex().id(ElementId::Name(format!("backup-task-{}", i).into())).gap_3().items_center()
                        .px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                        .child(div().id(ElementId::Name(format!("backup-task-info-{}", i).into())).flex_1().flex().flex_col().gap_1()
                            .child(Label::new(t.name.clone()).text_sm().text_color(super::ui_style::text_c()))
                            .child(Label::new(format!("[{}] 源: {} → 目标: {} · {}/{}", t.kind, t.source, t.target, t.frequency, t.time))
                                .text_xs().text_color(super::ui_style::muted_c())))
                        .child(primary_btn(ElementId::Name(format!("backup-run-{}", i).into())).xsmall().label("立即备份")
                            .on_click(cx.listener(move |v, _, _, cx| v.run_backup(run.clone(), cx))))
                        .child(secondary_btn(ElementId::Name(format!("backup-edit-{}", i).into())).xsmall().label("编辑")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_form(Some(edit.clone()), cx))))
                        .child(danger_btn(ElementId::Name(format!("backup-del-{}", i).into())).xsmall().label("删除")
                            .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("delete".into(), tid.clone())))))
                })),
            )
            // 备份历史
            .child(card("backup-history").flex().flex_col().gap_2()
                .child(Label::new(format!("备份历史 ({})", self.history.len())).text_base().text_color(super::ui_style::text_c()))
                .when(self.history.is_empty(), |p| p.child(
                    Label::new("暂无备份历史").text_xs().text_color(super::ui_style::muted_c()).id("backup-no-history"),
                ))
                .children(self.history.iter().enumerate().map(|(i, h)| {
                    let hid = h.id.clone();
                    let restore = h.clone();
                    h_flex().id(ElementId::Name(format!("backup-hist-{}", i).into())).gap_3().items_center()
                        .px_3().py_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                        .child(Label::new(if h.status == "success" { "✓" } else { "✗" }).text_sm().text_color(color(0x10b981)))
                        .child(Label::new(h.name.clone()).text_xs().text_color(super::ui_style::text_c()))
                        .child(Label::new(format_bytes(h.size)).text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new(h.created_at.chars().take(19).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new(h.file_path.clone()).text_xs().text_color(super::ui_style::muted_c()).flex_1())
                        .child(danger_btn(ElementId::Name(format!("backup-restore-{}", i).into())).xsmall().label("恢复…")
                            .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("restore".into(), hid.clone())))))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            let _ = &restore;
                        }))
                })),
            );

        if self.form_open {
            root = root.child(
                super::ui_style::modal_overlay(
                    "backup-form-overlay",
                    super::ui_style::modal_card("backup-form").w(px(520.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("新增/编辑备份任务"),
                            super::ui_style::modal_close_btn("backup-form-close")
                                .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })),
                        ))
                        .child(v_flex().w_full().px(px(24.)).py(px(18.)).gap(px(10.))
                            .child(Input::new(&self.form_name))
                            .child(Input::new(&self.form_source))
                            .child(Input::new(&self.form_target))
                            .child(Label::new("安全校验：禁止填写 ~/.supertool/supertool.db、/etc 等生产/系统路径或 .. 穿越").text_xs().text_color(color(0xf59e0b))))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).items_center()
                                .child(secondary_btn("backup-form-cancel").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })))
                                .child(primary_btn("backup-form-save").label("保存")
                                    .on_click(cx.listener(|v, _, _, cx| v.save_form(cx)))),
                        )),
                ),
            );
        }
        if let Some((action, id)) = self.confirm_action.clone() {
            let title = match action.as_str() {
                "restore" => format!("强确认：恢复备份「{}」会覆盖目标数据；Lite 仅执行隔离路径校验，真实恢复请用原版 SuperTool。", id),
                "delete" => format!("确认删除备份任务 {}？", id),
                _ => format!("确认以「{}」模式导入备份？真实导入请由原版桌面端执行。", id),
            };
            let a = action.clone();
            let i = id.clone();
            root = root.child(super::ui_style::modal_overlay(
                "backup-confirm-overlay",
                super::ui_style::modal_card("backup-confirm").w(px(480.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title("确认操作"),
                        super::ui_style::modal_close_btn("backup-confirm-close")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })),
                    ))
                    .child(div().px(px(24.)).py(px(18.))
                        .child(Label::new(title).text_sm().text_color(color(0xf59e0b)).id("backup-confirm-msg")))
                    .child(super::ui_style::modal_footer(
                        h_flex().gap(px(8.)).items_center()
                            .child(secondary_btn("backup-confirm-no").label("取消")
                                .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })))
                            .child(danger_btn("backup-confirm-yes").label("确认执行")
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if a == "delete" { v.delete_task(i.clone(), cx); }
                                    else if a == "restore" {
                                        if let Some(h) = v.history.iter().find(|h| h.id == i).cloned() { v.restore(h, cx); }
                                    } else {
                                        v.confirm_action = None;
                                        v.status = "导入需原版桌面端执行（Lite 安全模式未开放真实覆盖导入）".into();
                                        cx.notify();
                                    }
                                }))),
                    )),
            ));
        }
        root.child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
