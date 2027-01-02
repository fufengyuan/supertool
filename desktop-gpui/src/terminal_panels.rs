//! 终端侧面板：SFTP 文件管理（对齐 MyXterm Files dock）、回滚搜索、命令片段。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{ClickEvent, ClipboardItem, Context, ElementId, FontWeight, IntoElement, MouseButton, Window, div, px};
use super::sftp_helper::{
    crumbs, format_modified, format_permissions, format_size, join_remote, parent_dir,
    parse_sftp_files, perms_short, response_path, safe_download_path, sort_entries,
    upload_items_from_paths, validate_entry_name, SftpEntry,
};
use super::terminal_view::TerminalView;
use super::ui_icons::icon as ui_icon;
use super::mx_style::{
    self as mx, border_c, card_bg, color, danger_btn, is_light_mode, modal_card, modal_overlay, modal_title,
    muted_c, primary_c, secondary_c, text_c, tinted,
};
use serde_json::json;

/// 填入命令片段：只发送命令文本本身，绝不带末尾 \r/\n，由用户按 Enter 执行。
pub fn snippet_bytes(cmd: &str) -> String {
    cmd.trim().trim_end_matches(['\r', '\n']).trim().to_string()
}

const SNIPPETS: [(&str, &str); 6] = [
    ("ls -la", "ls -la"),
    ("pwd", "pwd"),
    ("df -h", "df -h"),
    ("top 快照", "top -b -n 1 | head -20"),
    ("磁盘占用", "du -sh ./* 2>/dev/null | sort -h | tail -20"),
    ("清屏", "clear"),
];

fn hover_bg() -> gpui_kit::Hsla {
    mx::c(mx::color::HOVER)
}

fn subtle_bg() -> gpui_kit::Hsla {
    mx::c(mx::color::APP)
}

fn primary_tint(alpha: f32) -> gpui_kit::Hsla {
    let mut c = mx::c(mx::color::ACCENT);
    c.a = alpha;
    c
}

fn error_fg() -> gpui_kit::Hsla {
    mx::c(mx::color::ERROR)
}

fn error_text() -> gpui_kit::Hsla {
    mx::c(mx::color::PROD_TEXT)
}

impl TerminalView {
    /// 异步/无窗口回调里写 InputState：排队到渲染后用 defer_in 真正写入（避免旧实现
    /// `self.window.update` 在点击回调里静默失败，导致重命名不预填/残留旧值）。
    pub fn set_input(&mut self, input: Option<gpui_kit::Entity<InputState>>, value: &str, cx: &mut Context<Self>) {
        if let Some(input) = input {
            self.pending_inputs.push((input, value.to_string()));
            cx.notify();
        }
    }

    /// 点击回调里已有合法 window：同步写入 InputState，立即生效。
    fn set_input_now(input: &Option<gpui_kit::Entity<InputState>>, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = input.clone() {
            input.update(cx, |state, cx| state.set_value(value.to_string(), window, cx));
        }
    }

    fn focus_input(input: &Option<gpui_kit::Entity<InputState>>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = input.clone() {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    fn clear_sftp_error_if_any(&mut self) {
        if self.sftp_error.is_some() {
            self.sftp_error = None;
            self.sftp_status = String::new();
        }
    }

    pub fn send_command(&mut self, cmd: &str, cx: &mut Context<Self>) {
        let text = super::terminal_panels::snippet_bytes(cmd);
        if !text.is_empty() {
            self.send_bytes(text.as_bytes());
        }
        // 片段只填入不执行，焦点交还终端方便直接按 Enter
        self.request_focus(cx);
    }

    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.manual_close = false;
        self.reconnect_attempts = 0;
        self.connect(cx);
    }

    // ============ SFTP 文件管理 ============

    fn sftp_close_forms(&mut self) {
        self.sftp_new_folder_open = false;
        self.sftp_rename_open = false;
        self.sftp_rename_target = None;
        self.sftp_path_editing = false;
    }

    pub fn toggle_sftp(&mut self, cx: &mut Context<Self>) {
        self.sftp_open = !self.sftp_open;
        self.search_open = false;
        self.snippets_open = false;
        self.sftp_delete_target = None;
        if self.sftp_open {
            self.sftp_close_forms();
            if self.sftp_dir.trim().is_empty() {
                self.sftp_dir = "~".to_string();
            }
            let dir = self.sftp_dir.clone();
            self.set_input(self.sftp_path_input.clone(), &dir, cx);
            self.sftp_list(cx);
        } else {
            self.sftp_close_forms();
            self.request_focus(cx);
        }
        cx.notify();
    }

    pub fn sftp_list(&mut self, cx: &mut Context<Self>) {
        let dir = self.sftp_dir.clone();
        self.sftp_load_dir(dir, cx);
    }

    /// 从指定路径读取并展示目录；成功才更新 `sftp_dir`，失败时保留上一个有效路径，
    /// 且加载期间清空旧行/旧选中，避免在无效面包屑下误点旧目录行。
    fn sftp_load_dir(&mut self, dir: String, cx: &mut Context<Self>) {
        let dir = dir.trim().to_string();
        if dir.is_empty() {
            return;
        }
        self.sftp_seq = self.sftp_seq.wrapping_add(1);
        let seq = self.sftp_seq;
        let prev_files = self.sftp_files.clone();
        let prev_selected = self.sftp_selected.clone();
        self.sftp_loading = true;
        self.sftp_error = None;
        self.sftp_files.clear();
        self.sftp_selected = None;
        self.sftp_status = format!("正在读取 {} …", dir);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        let dir_cb = dir.clone();
        bridge.request(
            cx,
            move |core| async move {
                // 凭据在 core 内部读取并解密，不进入 UI 层；连接使用 Lite 专属 id，不触碰 Tauri 连接池键
                let mut username = String::new();
                if !core.ssh().is_connected(&lite_sid) {
                    let cred = core.db_read(|conn| {
                        conn.query_row(
                            "SELECT name, host, port, username, password, sshKeyPath FROM servers WHERE id = ?1",
                            rusqlite::params![lite_sid.trim_start_matches("lite-sftp-")],
                            |row| {
                                Ok((
                                    row.get::<_, String>("name")?,
                                    row.get::<_, String>("host")?,
                                    row.get::<_, i64>("port")?,
                                    row.get::<_, String>("username")?,
                                    row.get::<_, Option<String>>("password")?,
                                    row.get::<_, Option<String>>("sshKeyPath")?,
                                ))
                            },
                        )
                        .map_err(|e| e.to_string())
                    })?;
                    let (name, host, port, user, raw_pw, key_path) = cred?;
                    username = user.clone();
                    let password = raw_pw
                        .as_deref()
                        .filter(|p| !p.is_empty())
                        .map(|p| supertool_core::encryption::try_decrypt_password(p));
                    let key_path = key_path.filter(|p| !p.trim().is_empty());
                    let auth_type = if key_path.is_some() { "key" } else { "password" };
                    let params = json!({
                        "id": lite_sid.clone(), "name": name, "host": host, "port": port, "username": user,
                        "password": password, "sshKeyPath": key_path, "authType": auth_type,
                    });
                    core.ssh_connect(params).await?;
                }
                let files = core.sftp_list_dir(&lite_sid, &dir).await?;
                Ok((files, username))
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    if this.sftp_seq != seq {
                        return;
                    }
                    this.sftp_loading = false;
                    match result {
                        Ok((value, username)) => {
                            let resolved = response_path(&value, &dir_cb);
                            match parse_sftp_files(&value, &resolved) {
                                Ok(files) => {
                                    this.sftp_dir = resolved.clone();
                                    if !username.is_empty() {
                                        this.sftp_user = username;
                                    }
                                    this.sftp_files = files;
                                    this.sftp_error = None;
                                    this.sftp_status = String::new();
                                    this.set_input(this.sftp_path_input.clone(), &resolved, cx);
                                }
                                Err(e) => {
                                    this.sftp_error = Some(e.clone());
                                    this.sftp_status = format!("解析目录失败: {}", e);
                                }
                            }
                        }
                        Err(e) => {
                            // 加载失败：面包屑仍停留在上一个有效目录，恢复该目录的旧行/选中，
                            // 避免在有效面包屑下误显示“空目录”或残留无效路径的行。
                            this.sftp_files = prev_files;
                            this.sftp_selected = prev_selected;
                            this.sftp_error = Some(e.clone());
                            this.sftp_status = format!("SFTP 失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn sftp_navigate(&mut self, path: String, cx: &mut Context<Self>) {
        let path = path.trim().to_string();
        if path.is_empty() {
            return;
        }
        self.sftp_selected = None;
        self.sftp_close_forms();
        self.sftp_load_dir(path, cx);
    }

    pub fn sftp_begin_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sftp_new_folder_open = false;
        self.sftp_rename_open = false;
        self.sftp_path_editing = true;
        self.clear_sftp_error_if_any();
        let dir = self.sftp_dir.clone();
        Self::set_input_now(&self.sftp_path_input, &dir, window, cx);
        Self::focus_input(&self.sftp_path_input, window, cx);
        cx.notify();
    }

    pub fn sftp_cancel_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sftp_path_editing = false;
        self.clear_sftp_error_if_any();
        let dir = self.sftp_dir.clone();
        Self::set_input_now(&self.sftp_path_input, &dir, window, cx);
        cx.notify();
    }

    pub fn sftp_goto(&mut self, cx: &mut Context<Self>) {
        let dir = self.sftp_path_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let dir = dir.trim().to_string();
        if dir.is_empty() {
            return;
        }
        self.sftp_path_editing = false;
        self.sftp_navigate(dir, cx);
    }

    pub fn sftp_up(&mut self, cx: &mut Context<Self>) {
        if self.sftp_dir == "/" || self.sftp_dir.is_empty() {
            return;
        }
        let up = parent_dir(&self.sftp_dir);
        self.sftp_navigate(up, cx);
    }

    pub fn sftp_enter(&mut self, path: String, is_dir: bool, cx: &mut Context<Self>) {
        if is_dir {
            self.sftp_navigate(path, cx);
        } else {
            self.sftp_selected = Some(path);
            cx.notify();
        }
    }

    fn sftp_selected_entry(&self) -> Option<SftpEntry> {
        let sel = self.sftp_selected.as_ref()?;
        self.sftp_files.iter().find(|e| &e.path == sel).cloned()
    }

    pub fn sftp_begin_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sftp_close_forms();
        self.sftp_new_folder_open = true;
        self.clear_sftp_error_if_any();
        Self::set_input_now(&self.sftp_new_folder_input, "", window, cx);
        Self::focus_input(&self.sftp_new_folder_input, window, cx);
        cx.notify();
    }

    pub fn sftp_cancel_new_folder(&mut self, cx: &mut Context<Self>) {
        self.sftp_new_folder_open = false;
        self.clear_sftp_error_if_any();
        cx.notify();
    }

    pub fn sftp_submit_new_folder(&mut self, cx: &mut Context<Self>) {
        let name = self.sftp_new_folder_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let name = match validate_entry_name(&name) {
            Ok(n) => n,
            Err(e) => {
                self.sftp_error = Some(e);
                cx.notify();
                return;
            }
        };
        let remote = join_remote(&self.sftp_dir, &name);
        let remote_cb = remote.clone();
        let lite_sid = self.sftp_lite_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        self.sftp_error = None;
        self.sftp_status = format!("正在创建文件夹 {} …", remote);
        cx.notify();
        bridge.request(
            cx,
            move |core| async move { core.sftp_create_dir(&lite_sid, &remote).await },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => {
                        this.sftp_new_folder_open = false;
                        this.sftp_selected = Some(remote_cb.clone());
                        this.sftp_status = format!("已创建文件夹 {}", remote_cb);
                        this.sftp_list(cx);
                    }
                    Err(e) => {
                        this.sftp_error = Some(format!("创建文件夹失败: {}", e));
                        this.sftp_status = format!("创建文件夹失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn sftp_begin_rename(&mut self, entry: SftpEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.sftp_close_forms();
        self.sftp_rename_open = true;
        self.clear_sftp_error_if_any();
        let name = entry.name.clone();
        self.sftp_rename_target = Some(entry);
        Self::set_input_now(&self.sftp_rename_input, &name, window, cx);
        Self::focus_input(&self.sftp_rename_input, window, cx);
        cx.notify();
    }

    pub fn sftp_cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.sftp_rename_open = false;
        self.sftp_rename_target = None;
        self.clear_sftp_error_if_any();
        cx.notify();
    }

    pub fn sftp_submit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.sftp_rename_target.clone() else { return };
        let raw = self.sftp_rename_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let new_name = match validate_entry_name(&raw) {
            Ok(n) => n,
            Err(e) => {
                self.sftp_error = Some(e);
                cx.notify();
                return;
            }
        };
        if new_name == entry.name {
            self.sftp_rename_open = false;
            self.sftp_rename_target = None;
            self.request_focus(cx);
            return;
        }
        let dest = join_remote(&parent_dir(&entry.path), &new_name);
        let from = entry.path.clone();
        let dest_cb = dest.clone();
        let lite_sid = self.sftp_lite_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        self.sftp_error = None;
        self.sftp_status = format!("正在重命名 {} → {} …", entry.name, new_name);
        cx.notify();
        bridge.request(
            cx,
            move |core| async move { core.sftp_rename(&lite_sid, &from, &dest).await },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => {
                        this.sftp_rename_open = false;
                        this.sftp_rename_target = None;
                        this.sftp_selected = Some(dest_cb.clone());
                        this.sftp_status = format!("已重命名为 {}", dest_cb);
                        this.sftp_list(cx);
                    }
                    Err(e) => {
                        this.sftp_error = Some(format!("重命名失败: {}", e));
                        this.sftp_status = format!("重命名失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn sftp_begin_delete(&mut self, entry: SftpEntry, cx: &mut Context<Self>) {
        self.sftp_close_forms();
        self.clear_sftp_error_if_any();
        let real_dir = entry.is_dir() && !entry.is_symlink;
        self.sftp_delete_count = None;
        self.sftp_delete_count_loading = real_dir;
        let target_path = entry.path.clone();
        self.sftp_delete_target = Some(entry);
        cx.notify();
        if real_dir {
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            let lite_sid = self.sftp_lite_id.clone();
            let path = target_path.clone();
            bridge.request(
                cx,
                move |core| async move { core.sftp_count_tree(&lite_sid, &path).await },
                move |result, app| {
                    handle.update(app, |this, cx| {
                        let matches = this
                            .sftp_delete_target
                            .as_ref()
                            .is_some_and(|t| t.path == target_path);
                        if !matches {
                            return;
                        }
                        this.sftp_delete_count_loading = false;
                        if let Ok(value) = result {
                            this.sftp_delete_count =
                                value.get("count").and_then(|v| v.as_u64());
                        }
                        cx.notify();
                    });
                },
            );
        }
    }

    pub fn sftp_cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.sftp_delete_target = None;
        self.sftp_delete_count = None;
        self.sftp_delete_count_loading = false;
        self.clear_sftp_error_if_any();
        cx.notify();
    }

    pub fn sftp_confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.sftp_delete_target.take() else { return };
        self.sftp_delete_count = None;
        self.sftp_delete_count_loading = false;
        let lite_sid = self.sftp_lite_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let path = entry.path.clone();
        // 符号链接一律非递归 unlink（即使它指向目录）
        let is_dir = entry.is_dir() && !entry.is_symlink;
        let name = entry.name.clone();
        self.sftp_error = None;
        self.sftp_status = format!("正在删除 {} …", name);
        cx.notify();
        bridge.request(
            cx,
            move |core| async move { core.sftp_delete_path(&lite_sid, &path, is_dir).await },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(_) => {
                        if this.sftp_selected.as_deref() == Some(entry.path.as_str()) {
                            this.sftp_selected = None;
                        }
                        this.sftp_status = format!("已删除 {}", name);
                        this.sftp_list(cx);
                    }
                    Err(e) => {
                        this.sftp_error = Some(format!("删除失败: {}", e));
                        this.sftp_status = format!("删除失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn sftp_copy_path(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.sftp_selected_entry() {
            cx.write_to_clipboard(ClipboardItem::new_string(entry.path.clone()));
            self.sftp_status = format!("已复制路径 {}", entry.path);
            cx.notify();
        }
    }

    pub fn sftp_toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.sftp_show_hidden = !self.sftp_show_hidden;
        cx.notify();
    }

    pub fn sftp_sort_by(&mut self, key: u8, cx: &mut Context<Self>) {
        if self.sftp_sort_key == key {
            self.sftp_sort_asc = !self.sftp_sort_asc;
        } else {
            self.sftp_sort_key = key;
            self.sftp_sort_asc = true;
        }
        cx.notify();
    }

    pub fn sftp_download(&mut self, path: String, name: String, cx: &mut Context<Self>) {
        let entry = self.sftp_files.iter().find(|e| e.path == path).cloned();
        if entry.as_ref().is_some_and(|e| e.is_symlink) {
            let msg = "符号链接不支持下载（避免跟随目标内容）".to_string();
            self.sftp_error = Some(msg.clone());
            self.sftp_status = msg;
            cx.notify();
            return;
        }
        let is_dir = entry.as_ref().is_some_and(|e| e.is_real_dir());
        let download_dir = self
            .bridge
            .core()
            .app_dir()
            .join("sftp_downloads");
        let _ = std::fs::create_dir_all(&download_dir);
        let local = safe_download_path(&download_dir, &path, &name);
        let local_str = local.to_string_lossy().to_string();
        let local_disp = local.clone();
        let name_cb = name.clone();
        self.sftp_error = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        if is_dir {
            self.sftp_status = format!("正在下载文件夹 {} …", name);
            cx.notify();
            bridge.request(
                cx,
                move |core| async move {
                    core.sftp_download_dir(&lite_sid, &path, &local_str).await
                },
                move |result, app| {
                    handle.update(app, |this, cx| {
                        match result {
                            Ok(value) => {
                                let bytes = value
                                    .pointer("/data/bytesDownloaded")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                let files = value
                                    .pointer("/data/filesDownloaded")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                this.sftp_status = format!(
                                    "已下载文件夹 {}（{} 个文件，{}）到 {}",
                                    name_cb,
                                    files,
                                    format_size(bytes),
                                    local_disp.display()
                                );
                                this.sftp_error = None;
                            }
                            Err(e) => {
                                this.sftp_error = Some(format!("下载文件夹失败: {}", e));
                                this.sftp_status = format!("下载文件夹失败: {}", e);
                            }
                        }
                        cx.notify();
                    });
                },
            );
        } else {
            self.sftp_status = format!("正在下载 {} …", name);
            cx.notify();
            bridge.request(
                cx,
                move |core| async move {
                    core.sftp_download_to_local(&lite_sid, &path, &local_str).await
                },
                move |result, app| {
                    handle.update(app, |this, cx| {
                        match result {
                            Ok(_) => {
                                this.sftp_status = format!("已下载到 {}", local_disp.display());
                                this.sftp_error = None;
                            }
                            Err(e) => {
                                this.sftp_error = Some(format!("下载失败: {}", e));
                                this.sftp_status = format!("下载失败: {}", e);
                            }
                        }
                        cx.notify();
                    });
                },
            );
        }
    }

    pub fn sftp_choose_upload_files(&mut self, cx: &mut Context<Self>) {
        if self.sftp_uploading {
            return;
        }
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择要上传的文件".into()),
        });
        let remote_dir = self.sftp_dir.clone();
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            match rx.await {
                Ok(Ok(Some(paths))) => {
                    let items = upload_items_from_paths(paths, &remote_dir);
                    if !items.is_empty() {
                        let _ = handle.update(app, |view, cx| view.start_upload_queue(items, cx));
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => {
                    let msg = format!("打开文件选择器失败: {}", e);
                    let _ = handle.update(app, |view, cx| {
                        view.sftp_error = Some(msg.clone());
                        view.sftp_status = msg;
                        cx.notify();
                    });
                }
                Err(_) => {
                    let msg = "文件选择器已关闭或不可用".to_string();
                    let _ = handle.update(app, |view, cx| {
                        view.sftp_error = Some(msg.clone());
                        view.sftp_status = msg;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub fn sftp_choose_upload_dir(&mut self, cx: &mut Context<Self>) {
        if self.sftp_uploading {
            return;
        }
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择要上传的文件夹".into()),
        });
        let remote_dir = self.sftp_dir.clone();
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            match rx.await {
                Ok(Ok(Some(paths))) => {
                    let items = upload_items_from_paths(paths, &remote_dir);
                    if !items.is_empty() {
                        let _ = handle.update(app, |view, cx| view.start_upload_queue(items, cx));
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => {
                    let msg = format!("打开文件夹选择器失败: {}", e);
                    let _ = handle.update(app, |view, cx| {
                        view.sftp_error = Some(msg.clone());
                        view.sftp_status = msg;
                        cx.notify();
                    });
                }
                Err(_) => {
                    let msg = "文件夹选择器已关闭或不可用".to_string();
                    let _ = handle.update(app, |view, cx| {
                        view.sftp_error = Some(msg.clone());
                        view.sftp_status = msg;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn start_upload_queue(&mut self, items: Vec<(String, String, String)>, cx: &mut Context<Self>) {
        if items.is_empty() {
            return;
        }
        self.sftp_close_forms();
        self.sftp_error = None;
        self.sftp_upload_conflict = None;
        self.sftp_upload_queue = items;
        self.sftp_uploading = true;
        cx.notify();
        self.pump_upload(cx);
    }

    fn pump_upload(&mut self, cx: &mut Context<Self>) {
        if self.sftp_upload_conflict.is_some() {
            return;
        }
        if self.sftp_upload_queue.is_empty() {
            if self.sftp_uploading {
                self.sftp_uploading = false;
                cx.notify();
                self.sftp_list(cx);
            }
            return;
        }
        let (local, name, remote) = self.sftp_upload_queue.remove(0);
        // 目标同名项目已存在：不静默覆盖，先弹确认卡片（对齐 MyXterm 冲突确认）
        if self.sftp_files.iter().any(|e| e.name == name) {
            self.sftp_upload_conflict = Some((local, name, remote));
            cx.notify();
            return;
        }
        self.upload_item(local, name, remote, cx);
    }

    fn upload_item(&mut self, local: String, name: String, remote: String, cx: &mut Context<Self>) {
        let remote_msg = remote.clone();
        self.sftp_error = None;
        self.sftp_status = format!("正在上传 {} → {} …", name, remote);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        bridge.request(
            cx,
            move |core| async move { core.sftp_upload_to_remote(&lite_sid, &local, &remote).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    match result {
                        Ok(_) => {
                            this.sftp_status = format!("已上传 {} → {}", name, remote_msg);
                            this.sftp_error = None;
                            cx.notify();
                            this.pump_upload(cx);
                        }
                        Err(e) => {
                            this.sftp_uploading = false;
                            this.sftp_upload_queue.clear();
                            this.sftp_upload_conflict = None;
                            this.sftp_error = Some(format!("上传失败: {}", e));
                            this.sftp_status = format!("上传失败: {}", e);
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    pub fn sftp_cancel_upload_conflict(&mut self, cx: &mut Context<Self>) {
        let Some((_local, name, _remote)) = self.sftp_upload_conflict.take() else {
            return;
        };
        self.clear_sftp_error_if_any();
        self.sftp_status = format!("已跳过 {}", name);
        cx.notify();
        self.pump_upload(cx);
    }

    pub fn sftp_confirm_upload_conflict(&mut self, cx: &mut Context<Self>) {
        let Some((local, name, remote)) = self.sftp_upload_conflict.take() else {
            return;
        };
        self.sftp_error = None;
        self.upload_item(local, name, remote, cx);
    }

    // ============ 回滚搜索 ============

    pub fn toggle_search(&mut self, cx: &mut Context<Self>) {
        self.search_open = !self.search_open;
        self.sftp_open = false;
        self.snippets_open = false;
        if self.search_open {
            self.update_search(cx);
        } else {
            self.request_focus(cx);
        }
        cx.notify();
    }

    pub fn update_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let lines = self.emulator.all_lines();
        self.search_matches = super::terminal_search::find_matches(&lines, &query);
        self.search_index = if self.search_matches.is_empty() {
            None
        } else {
            Some(0)
        };
        self.jump_to_current_match();
        cx.notify();
    }

    pub fn set_search_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.set_input(self.search_input.clone(), query, cx);
        let lines = self.emulator.all_lines();
        self.search_matches = super::terminal_search::find_matches(&lines, query);
        self.search_index = if self.search_matches.is_empty() {
            None
        } else {
            Some(0)
        };
        self.jump_to_current_match();
        cx.notify();
    }

    pub fn search_step(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.search_matches.len();
        self.search_index = super::terminal_search::next_index(self.search_index, count, step);
        self.jump_to_current_match();
        cx.notify();
    }

    fn jump_to_current_match(&mut self) {
        if let Some(idx) = self.search_index
            && let Some(m) = self.search_matches.get(idx)
        {
            let total = self.emulator.all_lines().len();
            let top_visible = self.emulator.top_visible_line_index();
            let visible_rows = self.emulator.rows();
            let target_top = m
                .line
                .saturating_sub(visible_rows / 2)
                .min(total.saturating_sub(visible_rows));
            let offset = total.saturating_sub(visible_rows).saturating_sub(target_top);
            let _ = top_visible;
            self.emulator.set_display_offset(offset);
        }
    }

    // ============ 命令片段与标签重命名 ============

    pub fn toggle_snippets(&mut self, cx: &mut Context<Self>) {
        self.snippets_open = !self.snippets_open;
        self.sftp_open = false;
        self.search_open = false;
        if self.snippets_open {
            if !self.snippets_loaded {
                self.snippets = super::snippets::load_snippets(self.bridge.core().app_dir());
                self.snippets_loaded = true;
            }
            self.set_input(self.snippet_search_input.clone(), "", cx);
            self.set_input(self.snippet_name_input.clone(), "", cx);
            self.set_input(self.snippet_input.clone(), "", cx);
        } else {
            self.request_focus(cx);
        }
        cx.notify();
    }

    pub fn add_snippet(&mut self, cx: &mut Context<Self>) {
        let name = self.snippet_name_input.as_ref().map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
        let command = self.snippet_input.as_ref().map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
        if command.is_empty() {
            self.status = "片段命令不能为空".into();
            cx.notify();
            return;
        }
        let name = if name.is_empty() { command.clone() } else { name };
        let id = format!("user-{}", chrono::Utc::now().timestamp_millis());
        self.snippets.push(super::snippets::Snippet { id, name, command });
        let dir = self.bridge.core().app_dir().to_path_buf();
        let _ = super::snippets::save_snippets(&dir, &self.snippets);
        self.snippets_loaded = true;
        self.set_input(self.snippet_name_input.clone(), "", cx);
        self.set_input(self.snippet_input.clone(), "", cx);
        self.status = "命令片段已保存".into();
        cx.notify();
    }

    pub fn delete_snippet(&mut self, id: String, cx: &mut Context<Self>) {
        self.snippets.retain(|s| s.id != id);
        let dir = self.bridge.core().app_dir().to_path_buf();
        let _ = super::snippets::save_snippets(&dir, &self.snippets);
        self.status = "命令片段已删除".into();
        cx.notify();
    }

    pub fn toggle_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rename_open = !self.rename_open;
        if self.rename_open {
            let current = self.server_name.clone();
            if let Some(input) = self.rename_input.clone() {
                input.update(cx, |state, cx| state.set_value(current, window, cx));
            }
        }
        cx.notify();
    }

    pub fn submit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.rename_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let title = title.trim().to_string();
        if !title.is_empty() {
            window.dispatch_action(Box::new(super::shell::RenameTerminalTab {
                tab_index: self.tab_index,
                title,
            }), cx);
        }
        self.rename_open = false;
        self.request_focus(cx);
        cx.notify();
    }

    // ============ 面板渲染 ============

    pub fn render_panels(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("terminal-panels")
            .gap_1()
            .when(self.search_open, |this| {
                this.child(
                    h_flex()
                        .id("terminal-search-bar")
                        .gap_2()
                        .items_center()
                        .px_2()
                        .py_1()
                        .bg(mx::c(mx::color::APP))
                        .child(Label::new("搜索:").text_xs())
                        .child(mx::styled_input(Input::new(self.search_input.as_ref().expect("init in render"))).w(px(300.)))
                        .child(
                            Button::new("search-go")
                                .custom(mx::ghost_variant(cx))
                                .xsmall()
                                .label("查找")
                                .on_click(cx.listener(|view, _, _, cx| view.update_search(cx))),
                        )
                        .child(
                            Button::new("search-prev")
                                .custom(mx::ghost_variant(cx))
                                .xsmall()
                                .label("上一个")
                                .on_click(cx.listener(|view, _, _, cx| view.search_step(-1, cx))),
                        )
                        .child(
                            Button::new("search-next")
                                .custom(mx::ghost_variant(cx))
                                .xsmall()
                                .label("下一个")
                                .on_click(cx.listener(|view, _, _, cx| view.search_step(1, cx))),
                        )
                        .child(
                            Label::new(if self.search_matches.is_empty() {
                                "无匹配".to_string()
                            } else {
                                format!(
                                    "{}/{} 匹配",
                                    self.search_index.unwrap_or(0) + 1,
                                    self.search_matches.len()
                                )
                            })
                            .text_xs()
                            .id("search-count"),
                        ),
                )
            })
            .when(self.snippets_open, |this| {
                let query = self
                    .snippet_search_input
                    .as_ref()
                    .map(|i| i.read(cx).value().to_string())
                    .unwrap_or_default();
                let filtered = super::snippets::filter_snippets(&self.snippets, &query);
                this.child(
                    v_flex()
                        .id("terminal-snippets-panel")
                        .gap_1()
                        .px_2()
                        .py_1()
                        .bg(mx::c(mx::color::APP))
                        .border_b_1()
                        .border_color(mx::c(mx::color::SEPARATOR))
                        .child(
                            h_flex()
                                .id("terminal-snippets-bar")
                                .gap_1()
                                .items_center()
                                .flex_wrap()
                                .child(Label::new("命令片段").text_xs())
                                .child(mx::styled_input(Input::new(self.snippet_search_input.as_ref().expect("init in render"))).w(px(150.)))
                                .child(mx::styled_input(Input::new(self.snippet_name_input.as_ref().expect("init in render"))).w(px(120.)))
                                .child(mx::styled_input(Input::new(self.snippet_input.as_ref().expect("init in render"))).w(px(230.)))
                                .child(
                                    Button::new("snippet-add")
                                        .custom(mx::ghost_variant(cx))
                                        .xsmall()
                                        .label("添加")
                                        .on_click(cx.listener(|view, _, _, cx| view.add_snippet(cx))),
                                ),
                        )
                        .child(
                            h_flex()
                                .id("terminal-snippets-list")
                                .gap_1()
                                .flex_wrap()
                                .items_center()
                                .when(filtered.is_empty(), |h| {
                                    h.child(Label::new("没有匹配的命令片段").text_xs())
                                })
                                .children(filtered.into_iter().enumerate().map(|(i, s)| {
                                    let handle = cx.entity().clone();
                                    let del_handle = cx.entity().clone();
                                    let command = s.command.clone();
                                    let snippet_id = s.id.clone();
                                    h_flex()
                                        .id(ElementId::Name(format!("snippet-item-{}", i).into()))
                                        .gap_0()
                                        .items_center()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(mx::c(mx::color::SEPARATOR))
                                        .child(
                                            Button::new(ElementId::Name(format!("snippet-{}", i).into()))
                                                .xsmall()
                                                .custom(mx::ghost_variant(cx))
                                                .label(s.name.clone())
                                                .on_click(move |_, _, app| {
                                                    let _ = handle.update(app, |view, cx| {
                                                        view.send_command(&command, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(format!("snippet-del-{}", i).into()))
                                                .xsmall()
                                                .custom(mx::ghost_variant(cx))
                                                .label("×")
                                                .on_click(move |_, _, app| {
                                                    let id = snippet_id.clone();
                                                    let _ = del_handle.update(app, |view, cx| {
                                                        view.delete_snippet(id, cx)
                                                    });
                                                }),
                                        )
                                        .into_any_element()
                                })),
                        )
                        .child(
                            Label::new("点击片段仅填入命令，按回车执行；命令片段保存在 Lite 数据目录（可增删）")
                                .text_xs()
                                .text_color(muted_c())
                                .id("snippet-hint"),
                        ),
                )
            })
    }

    fn sftp_tool_button(id: &'static str, icon_name: &'static str, tip: &'static str, enabled: bool, cx: &gpui_kit::App) -> Button {
        let mut btn = Button::new(id)
            .custom(mx::ghost_variant(cx))
            .xsmall()
            .w(px(24.))
            .h(px(24.))
            .p_0()
            .rounded(px(mx::size::R_SM))
            .icon(ui_icon(icon_name, 16.).text_color(if enabled { secondary_c() } else { muted_c() }))
            .tooltip(tip);
        if !enabled {
            btn = btn.disabled(true);
        }
        btn
    }

    pub fn render_sftp_panel(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if !self.sftp_open {
            return div().id("terminal-sftp-hidden").into_any_element();
        }
        let entity = cx.entity().clone();
        let entries = sort_entries(&self.sftp_files, self.sftp_sort_key, self.sftp_sort_asc, self.sftp_show_hidden);
        let hidden_count = self.sftp_files.iter().filter(|e| e.name.starts_with('.')).count();
        let selected = self.sftp_selected_entry();
        let selected_path = self.sftp_selected.clone();
        let has_sel = selected.is_some();
        let sel_is_dir = selected.as_ref().is_some_and(|e| e.is_dir());
        let sel_is_symlink = selected.as_ref().is_some_and(|e| e.is_symlink);
        let can_up = !self.sftp_dir.is_empty() && self.sftp_dir != "/";
        let now_secs = chrono::Utc::now().timestamp();

        // 标题栏（对齐 MyXterm binding header）
        let host_label = if self.sftp_user.is_empty() {
            format!("sftp@{}", self.server_host)
        } else {
            format!("{}@{}", self.sftp_user, self.server_host)
        };
        let env_label = super::server_state::env_label(&self.server_environment);
        let header = h_flex()
            .id("sftp-header")
            .w_full()
            .h(px(36.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(8.))
            .items_center()
            .border_b_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .bg(mx::c(mx::color::SURFACE))
            .child(ui_icon("server", 16.).text_color(mx::c(mx::color::TEXT_SECONDARY)))
            .child(
                Label::new(host_label.clone())
                    .text_size(px(mx::size::UI_TEXT))
                    .font_family(mx::MONO_FONT)
                    .text_color(text_c())
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .id("sftp-title"),
            )
            .when(!env_label.is_empty(), |h| h.child(mx::env_plate(&self.server_environment, true)))
            .child(div().flex_1())
            .child(mx::plate("SFTP", mx::color::LOCAL, false))
            .child(
                Button::new("sftp-close")
                    .custom(mx::ghost_variant(cx))
                    .xsmall()
                    .w(px(24.))
                    .h(px(24.))
                    .p_0()
                    .rounded(px(mx::size::R_SM))
                    .icon(ui_icon("x", 15.).text_color(muted_c()))
                    .tooltip("关闭文件管理")
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_sftp(cx))),
            );

        // 工具栏图标按钮（对齐 MyXterm files toolbar）
        let hidden_btn = if self.sftp_show_hidden {
            Button::new("sftp-hidden")
                .custom(mx::ghost_variant(cx))
                .xsmall()
                .w(px(24.))
                .h(px(24.))
                .p_0()
                .rounded(px(mx::size::R_SM))
                .bg(mx::c(mx::color::HOVER))
                .icon(ui_icon("eye", 16.).text_color(text_c()))
                .tooltip("隐藏以 . 开头的文件")
        } else {
            Button::new("sftp-hidden")
                .custom(mx::ghost_variant(cx))
                .xsmall()
                .w(px(24.))
                .h(px(24.))
                .p_0()
                .rounded(px(mx::size::R_SM))
                .icon(ui_icon("eye", 16.).text_color(mx::c(mx::color::TEXT_SECONDARY)))
                .tooltip("显示以 . 开头的隐藏文件")
        };
        let toolbar = h_flex()
            .id("sftp-toolbar")
            .w_full()
            .h(px(28.))
            .flex_shrink_0()
            .px(px(6.))
            .gap(px(1.))
            .items_center()
            .bg(mx::c(mx::color::SURFACE))
            .border_b_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(
                Self::sftp_tool_button("sftp-up", "arrow-up", "上一级", can_up,cx)
                    .on_click(cx.listener(|view, _, _, cx| view.sftp_up(cx))),
            )
            .child(
                Self::sftp_tool_button("sftp-refresh", "refresh", "刷新 (F5)", !self.sftp_loading,cx)
                    .on_click(cx.listener(|view, _, _, cx| view.sftp_list(cx))),
            )
            .child(div().w(px(1.)).h(px(14.)).mx(px(4.)).bg(mx::c(mx::color::SEPARATOR)))
            .child(
                Self::sftp_tool_button("sftp-new-folder", "folder-plus", "新建文件夹", !self.sftp_loading,cx)
                    .on_click(cx.listener(|view, _, window, cx| view.sftp_begin_new_folder(window, cx))),
            )
            .child(
                Self::sftp_tool_button(
                    "sftp-upload-files",
                    "upload",
                    if self.sftp_uploading { "正在上传…" } else { "上传文件…（原生选择器，可多选）" },
                    !self.sftp_uploading,
                cx)
                .on_click(cx.listener(|view, _, _, cx| view.sftp_choose_upload_files(cx))),
            )
            .child(
                Self::sftp_tool_button(
                    "sftp-upload-dir",
                    "folder",
                    if self.sftp_uploading { "正在上传…" } else { "上传文件夹…（原生选择器）" },
                    !self.sftp_uploading,
                cx)
                .on_click(cx.listener(|view, _, _, cx| view.sftp_choose_upload_dir(cx))),
            )
            .child(
                Self::sftp_tool_button(
                    "sftp-download-selected",
                    "download",
                    if sel_is_symlink {
                        "符号链接不下载（避免跟随目标）"
                    } else if sel_is_dir {
                        "递归下载选中的文件夹"
                    } else {
                        "下载选中的文件"
                    },
                    has_sel && !sel_is_symlink,
                cx)
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(e) = view.sftp_selected_entry() {
                        view.sftp_download(e.path, e.name, cx);
                    }
                })),
            )
            .child(
                Self::sftp_tool_button("sftp-rename-selected", "edit", "重命名选中项", has_sel,cx)
                    .on_click(cx.listener(|view, _, window, cx| {
                        if let Some(e) = view.sftp_selected_entry() {
                            view.sftp_begin_rename(e, window, cx);
                        }
                    })),
            )
            .child(
                Self::sftp_tool_button("sftp-delete-selected", "trash", "删除选中项…", has_sel,cx)
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(e) = view.sftp_selected_entry() {
                            view.sftp_begin_delete(e, cx);
                        }
                    })),
            )
            .child(
                Self::sftp_tool_button("sftp-copy-path", "copy", "复制选中项路径", has_sel,cx)
                    .on_click(cx.listener(|view, _, _, cx| view.sftp_copy_path(cx))),
            )
            .child(div().w(px(1.)).h(px(14.)).mx(px(4.)).bg(mx::c(mx::color::SEPARATOR)))
            .child(
                hidden_btn.on_click(cx.listener(|view, _, _, cx| view.sftp_toggle_hidden(cx))),
            );

        // 路径行：面包屑（点击跳转）或编辑输入框
        let path_row: gpui_kit::AnyElement = if self.sftp_path_editing {
            h_flex()
                .id("sftp-path-row")
                .w_full()
                .h(px(28.))
                .flex_shrink_0()
                .px(px(8.))
                .gap(px(4.))
                .items_center()
                .border_b_1()
                .border_color(mx::c(mx::color::SEPARATOR))
                .child(mx::styled_input(Input::new(self.sftp_path_input.as_ref().expect("init in render"))).flex_1())
                .child(
                    Button::new("sftp-path-goto")
                        .xsmall()
                        .custom(mx::primary_variant(cx)).bg(mx::c(mx::color::ACCENT_FILL)).text_color(mx::c(mx::color::ON_ACCENT))
                        .label("进入")
                        .on_click(cx.listener(|view, _, _, cx| view.sftp_goto(cx))),
                )
                .child(
                    Button::new("sftp-path-cancel")
                        .xsmall()
                        .custom(mx::ghost_variant(cx))
                        .label("取消")
                        .on_click(cx.listener(|view, _, window, cx| view.sftp_cancel_path_edit(window, cx))),
                )
                .into_any_element()
        } else {
            let all = crumbs(&self.sftp_dir);
            let last_idx = all.len().saturating_sub(1);
            let mut row = h_flex()
                .id("sftp-path-row")
                .w_full()
                .h(px(28.))
                .flex_shrink_0()
                .px(px(8.))
                .gap(px(2.))
                .items_center()
                .font_family(mx::MONO_FONT)
                .border_b_1()
                .border_color(mx::c(mx::color::SEPARATOR))
                .child(ui_icon("folder", 14.).text_color(muted_c()));
            for (i, (label, target)) in all.into_iter().enumerate() {
                if i > 0 {
                    row = row.child(ui_icon("chevron-right", 10.).text_color(muted_c()));
                }
                let is_last = i == last_idx;
                let h = entity.clone();
                let target_click = target.clone();
                row = row.child(
                    div()
                        .id(ElementId::Name(format!("sftp-crumb-{}", i).into()))
                        .px(px(4.))
                        .py(px(2.))
                        .rounded(px(mx::size::R_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(hover_bg()))
                        .child(
                            Label::new(label)
                                .text_size(px(12.))
                                .font_family(mx::MONO_FONT)
                                .font_weight(if is_last { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(if is_last { text_c() } else { muted_c() })
                                .whitespace_nowrap(),
                        )
                        .on_click(move |_, _, app| {
                            let target = target_click.clone();
                            let _ = h.update(app, |view, cx| view.sftp_navigate(target, cx));
                        }),
                );
            }
            row.child(div().flex_1())
                .child(
                    Button::new("sftp-edit-path")
                        .custom(mx::ghost_variant(cx))
                        .xsmall()
                        .w(px(22.))
                        .h(px(22.))
                        .p_0()
                        .icon(ui_icon("edit", 12.).text_color(muted_c()))
                        .tooltip("编辑路径 (Ctrl+L)")
                        .on_click(cx.listener(|view, _, window, cx| view.sftp_begin_path_edit(window, cx))),
                )
                .into_any_element()
        };

        // 内联表单行（新建文件夹 / 重命名 / 上传）
        let new_folder_row = if self.sftp_new_folder_open {
            Some(
                h_flex()
                    .id("sftp-new-folder-row")
                    .w_full()
                    .px(px(8.))
                    .py(px(6.))
                    .gap(px(6.))
                    .items_center()
                    .bg(primary_tint(0.08))
                    .border_b_1()
                    .border_color(border_c())
                    .child(Label::new("新建文件夹").text_size(px(11.)).text_color(text_c()))
                    .child(mx::styled_input(Input::new(self.sftp_new_folder_input.as_ref().expect("init in render"))).flex_1())
                    .child(
                        Button::new("sftp-new-folder-ok")
                            .xsmall()
                            .custom(mx::primary_variant(cx)).bg(mx::c(mx::color::ACCENT_FILL)).text_color(mx::c(mx::color::ON_ACCENT))
                            .label("创建")
                            .on_click(cx.listener(|view, _, _, cx| view.sftp_submit_new_folder(cx))),
                    )
                    .child(
                        Button::new("sftp-new-folder-cancel")
                            .xsmall()
                            .custom(mx::ghost_variant(cx))
                            .label("取消")
                            .on_click(cx.listener(|view, _, _, cx| view.sftp_cancel_new_folder(cx))),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };
        let rename_row = if self.sftp_rename_open {
            let target_name = self.sftp_rename_target.as_ref().map(|e| e.name.clone()).unwrap_or_default();
            Some(
                h_flex()
                    .id("sftp-rename-row")
                    .w_full()
                    .px(px(8.))
                    .py(px(6.))
                    .gap(px(6.))
                    .items_center()
                    .bg(primary_tint(0.08))
                    .border_b_1()
                    .border_color(border_c())
                    .child(Label::new(format!("重命名 {}", target_name)).text_size(px(11.)).text_color(text_c()).max_w(px(110.)).overflow_hidden().whitespace_nowrap().text_ellipsis())
                    .child(mx::styled_input(Input::new(self.sftp_rename_input.as_ref().expect("init in render"))).flex_1())
                    .child(
                        Button::new("sftp-rename-ok")
                            .xsmall()
                            .custom(mx::primary_variant(cx)).bg(mx::c(mx::color::ACCENT_FILL)).text_color(mx::c(mx::color::ON_ACCENT))
                            .label("保存")
                            .on_click(cx.listener(|view, _, _, cx| view.sftp_submit_rename(cx))),
                    )
                    .child(
                        Button::new("sftp-rename-cancel")
                            .xsmall()
                            .custom(mx::ghost_variant(cx))
                            .label("取消")
                            .on_click(cx.listener(|view, _, _, cx| view.sftp_cancel_rename(cx))),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };
        let error_row = self.sftp_error.as_ref().map(|err| {
            h_flex()
                .id("sftp-error")
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .gap(px(6.))
                .items_start()
                .bg(tinted(0xf87171, 0.12))
                .border_b_1()
                .border_color(tinted(0xf87171, 0.35))
                .child(ui_icon("info", 13.).text_color(error_fg()))
                .child(Label::new(err.clone()).text_size(px(11.)).text_color(error_text()).flex_1())
                .into_any_element()
        });

        // 列头
        let marker = |key: u8| -> &'static str {
            if self.sftp_sort_key == key {
                if self.sftp_sort_asc { " ▲" } else { " ▼" }
            } else {
                ""
            }
        };
        // 列头需要用实体更新排序；逐个构造带 on_click 的 div
        let name_arrow = marker(0);
        let size_arrow = marker(1);
        let mod_arrow = marker(2);
        let perms_arrow = marker(3);
        let columns_row = h_flex()
            .id("sftp-columns")
            .w_full()
            .h(px(24.))
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(8.))
            .items_center()
            .border_b_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .bg(mx::c(mx::color::SURFACE))
            .child({
                let h = entity.clone();
                div()
                    .id("sftp-sort-name")
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(px(2.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_bg()))
                    .child(Label::new(format!("名称{}", name_arrow)).text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()))
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |view, cx| view.sftp_sort_by(0, cx));
                    })
            })
            .child({
                let h = entity.clone();
                div()
                    .id("sftp-sort-size")
                    .flex()
                    .w(px(56.))
                    .justify_end()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_bg()))
                    .child(Label::new(format!("大小{}", size_arrow)).text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).whitespace_nowrap())
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |view, cx| view.sftp_sort_by(1, cx));
                    })
            })
            .child({
                let h = entity.clone();
                div()
                    .id("sftp-sort-modified")
                    .flex()
                    .w(px(88.))
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_bg()))
                    .child(Label::new(format!("修改时间{}", mod_arrow)).text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).whitespace_nowrap())
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |view, cx| view.sftp_sort_by(2, cx));
                    })
            })
            .child({
                let h = entity.clone();
                div()
                    .id("sftp-sort-perms")
                    .flex()
                    .w(px(68.))
                    .justify_end()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_bg()))
                    .child(Label::new(format!("权限{}", perms_arrow)).text_size(px(11.)).font_family(mx::MONO_FONT).font_weight(FontWeight::SEMIBOLD).text_color(muted_c()).whitespace_nowrap())
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |view, cx| view.sftp_sort_by(3, cx));
                    })
            });

        // 文件行
        let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
        if self.sftp_dir != "/" && !self.sftp_dir.is_empty() && self.sftp_error.is_none() {
            let h = entity.clone();
            rows.push(
                h_flex()
                    .id("sftp-parent-row")
                    .w_full()
                    .h(px(24.))
                    .px(px(8.))
                    .gap(px(8.))
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_bg()))
                    .child(ui_icon("arrow-up", 14.).text_color(muted_c()))
                    .child(Label::new("..").text_size(px(12.)).text_color(text_c()).flex_1())
                    .child(div().w(px(56.)).flex().justify_end().child(Label::new("—").text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c())))
                    .child(div().w(px(88.)).child(Label::new("—").text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c())))
                    .child(div().w(px(68.)).flex().justify_end().child(Label::new("—").text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c())))
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |view, cx| view.sftp_up(cx));
                    })
                    .into_any_element(),
            );
        }
        for (i, entry) in entries.iter().enumerate() {
            let is_sel = selected_path.as_deref() == Some(entry.path.as_str());
            let h_click = entity.clone();
            let e_click = entry.clone();
            let h_sel = entity.clone();
            let e_sel = entry.clone();
            let h_open = entity.clone();
            let e_open = entry.clone();
            let h_copy = entity.clone();
            let path_copy = entry.path.clone();
            let h_ren = entity.clone();
            let e_ren = entry.clone();
            let h_del = entity.clone();
            let e_del = entry.clone();

            let icon = if entry.is_symlink {
                ui_icon("file", 15.).text_color(muted_c())
            } else if entry.is_dir() {
                ui_icon("folder", 15.).text_color(secondary_c())
            } else {
                ui_icon("file", 15.).text_color(muted_c())
            };
            let name_label = if entry.is_symlink {
                let suffix = entry
                    .link_target
                    .as_ref()
                    .map(|t| format!("  → {}", t))
                    .unwrap_or_default();
                Label::new(format!("{}{}", entry.name, suffix))
                    .text_size(px(12.))
                    .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(text_c())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
            } else {
                Label::new(entry.name.clone())
                    .text_size(px(12.))
                    .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(text_c())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
            };
            let size_text = if entry.is_dir() { "—".to_string() } else { format_size(entry.size) };
            let modified = format_modified(&entry.modify_time, now_secs);
            let perms = if entry.permissions.trim().is_empty() { "—".to_string() } else { perms_short(&entry.permissions) };
            let row = h_flex()
                .id(ElementId::Name(format!("sftp-row-{}", i).into()))
                .relative()
                .w_full()
                .h(px(24.))
                .px(px(8.))
                .gap(px(8.))
                .items_center()
                .cursor_pointer()
                .when(is_sel, |r| r.bg(mx::c(mx::color::SELECTED)))
                .when(!is_sel, |r| r.hover(|r| r.bg(hover_bg())))
                .when(is_sel, |r| r.child(
                    div().absolute().left_0().top(px(4.)).bottom(px(4.)).w(px(2.)).rounded(px(1.)).bg(mx::c(mx::color::ACCENT))
                ))
                .child(div().w(px(15.)).flex().justify_center().child(icon))
                .child(div().flex_1().min_w(px(0.)).child(name_label))
                .child(
                    div().w(px(56.)).flex().justify_end().child(
                        Label::new(size_text).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c()).whitespace_nowrap(),
                    ),
                )
                .child(
                    div().w(px(88.)).child(
                        Label::new(modified).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c()).whitespace_nowrap(),
                    ),
                )
                .child(
                    div().w(px(68.)).flex().justify_end().child(
                        Label::new(perms).text_size(px(11.)).font_family(mx::MONO_FONT).text_color(muted_c()).whitespace_nowrap(),
                    ),
                )
                .on_click(move |event: &ClickEvent, _, app| {
                    let dbl = matches!(event, ClickEvent::Mouse(e) if e.down.click_count >= 2);
                    let _ = h_click.update(app, |view, cx| {
                        view.sftp_selected = Some(e_click.path.clone());
                        if dbl {
                            if e_click.is_symlink {
                                view.sftp_status = "符号链接仅支持复制路径、重命名、删除（不跟随打开或下载）".to_string();
                                cx.notify();
                            } else if e_click.is_dir() {
                                view.sftp_navigate(e_click.path.clone(), cx);
                            } else {
                                view.sftp_download(e_click.path.clone(), e_click.name.clone(), cx);
                            }
                        } else {
                            cx.notify();
                        }
                    });
                })
                .on_mouse_down(MouseButton::Right, move |_, _, app| {
                    let _ = h_sel.update(app, |view, cx| {
                        if view.sftp_selected.as_deref() != Some(e_sel.path.as_str()) {
                            view.sftp_selected = Some(e_sel.path.clone());
                            cx.notify();
                        }
                    });
                })
                .context_menu(move |menu, _, _| {
                    let e_is_dir = e_open.is_dir();
                    let e_is_symlink = e_open.is_symlink;
                    let mut m = menu;
                    if e_is_dir && !e_is_symlink {
                        let h = h_open.clone();
                        let e = e_open.clone();
                        m = m.item(PopupMenuItem::new("打开").on_click(move |_, _, app| {
                            let _ = h.update(app, |view, cx| view.sftp_navigate(e.path.clone(), cx));
                        }));
                        let h = h_open.clone();
                        let e = e_open.clone();
                        m = m.item(PopupMenuItem::new("下载文件夹").on_click(move |_, _, app| {
                            let _ = h.update(app, |view, cx| view.sftp_download(e.path.clone(), e.name.clone(), cx));
                        }));
                    } else if !e_is_dir && !e_is_symlink {
                        let h = h_open.clone();
                        let e = e_open.clone();
                        m = m.item(PopupMenuItem::new("下载").on_click(move |_, _, app| {
                            let _ = h.update(app, |view, cx| view.sftp_download(e.path.clone(), e.name.clone(), cx));
                        }));
                    }
                    m = m.item(PopupMenuItem::new("复制路径").on_click({
                        let h = h_copy.clone();
                        let p = path_copy.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |view, cx| {
                                view.sftp_selected = Some(p.clone());
                                view.sftp_copy_path(cx);
                            });
                        }
                    }));
                    m = m.separator();
                    m = m.item(PopupMenuItem::new("重命名…").on_click({
                        let h = h_ren.clone();
                        let e = e_ren.clone();
                        move |_, window, app| {
                            let _ = h.update(app, |view, cx| view.sftp_begin_rename(e.clone(), window, cx));
                        }
                    }));
                    m = m.item(PopupMenuItem::new("删除…").danger().on_click({
                        let h = h_del.clone();
                        let e = e_del.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |view, cx| view.sftp_begin_delete(e.clone(), cx));
                        }
                    }));
                    m
                });
            rows.push(row.into_any_element());
        }

        let empty_row = if !self.sftp_loading && entries.is_empty() && self.sftp_error.is_none() {
            Some(
                v_flex()
                    .id("sftp-empty")
                    .w_full()
                    .py(px(28.))
                    .items_center()
                    .gap(px(6.))
                    .child(ui_icon("folder", 24.).text_color(muted_c()))
                    .child(Label::new("此文件夹为空").text_size(px(12.)).text_color(muted_c()))
                    .into_any_element(),
            )
        } else if self.sftp_loading {
            Some(
                v_flex()
                    .id("sftp-loading")
                    .w_full()
                    .py(px(20.))
                    .items_center()
                    .child(Label::new("正在读取目录…").text_size(px(11.)).text_color(muted_c()))
                    .into_any_element(),
            )
        } else {
            None
        };

        let h_empty_new = entity.clone();
        let h_empty_upload = entity.clone();
        let h_empty_upload_dir = entity.clone();
        let h_empty_refresh = entity.clone();
        let h_empty_hidden = entity.clone();
        let list_area = div()
            .id("sftp-file-list")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .id("sftp-file-list-inner")
                    .w_full()
                    .when_some(empty_row, |c, e| c.child(e))
                    .children(rows),
            )
            .context_menu(move |menu, _, _| {
                let h_new = h_empty_new.clone();
                let h_upload = h_empty_upload.clone();
                let h_upload_dir = h_empty_upload_dir.clone();
                let h_refresh = h_empty_refresh.clone();
                let h_hidden = h_empty_hidden.clone();
                let mut m = menu.item(PopupMenuItem::new("新建文件夹…").on_click(move |_, window, app| {
                    let _ = h_new.update(app, |view, cx| view.sftp_begin_new_folder(window, cx));
                }));
                m = m.item(PopupMenuItem::new("上传文件…").on_click(move |_, _, app| {
                    let _ = h_upload.update(app, |view, cx| view.sftp_choose_upload_files(cx));
                }));
                m = m.item(PopupMenuItem::new("上传文件夹…").on_click(move |_, _, app| {
                    let _ = h_upload_dir.update(app, |view, cx| view.sftp_choose_upload_dir(cx));
                }));
                m = m.item(PopupMenuItem::new("刷新").on_click(move |_, _, app| {
                    let _ = h_refresh.update(app, |view, cx| view.sftp_list(cx));
                }));
                m = m.item(PopupMenuItem::new("显示 / 隐藏隐藏文件").on_click(move |_, _, app| {
                    let _ = h_hidden.update(app, |view, cx| view.sftp_toggle_hidden(cx));
                }));
                m
            });

        let footer = h_flex()
            .id("sftp-footer")
            .w_full()
            .h(px(24.))
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(8.))
            .items_center()
            .bg(mx::c(mx::color::APP))
            .border_t_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(
                Label::new(format!("{} 项", entries.len()))
                    .text_size(px(10.))
                    .text_color(muted_c())
                    .id("sftp-count"),
            )
            .when(hidden_count > 0 && !self.sftp_show_hidden, |h| {
                h.child(Label::new(format!("隐藏 {} 项", hidden_count)).text_size(px(10.)).text_color(muted_c()))
            })
            .when_some(selected.clone(), |h, entry| {
                h.child(
                    Label::new(if entry.is_symlink {
                        "已选 1 个符号链接".to_string()
                    } else if entry.is_dir() {
                        "已选 1 个文件夹".to_string()
                    } else {
                        format!("已选 {}", format_size(entry.size))
                    })
                        .text_size(px(10.))
                        .text_color(primary_c()),
                )
            })
            .when(self.sftp_uploading, |h| {
                h.child(Label::new("上传中…").text_size(px(10.)).text_color(primary_c()))
            })
            .child(div().flex_1())
            .when(self.sftp_loading, |h| {
                h.child(Label::new("读取中…").text_size(px(10.)).text_color(muted_c()))
            })
            .child(
                Label::new(self.sftp_status.clone())
                    .text_size(px(10.))
                    .text_color(if self.sftp_error.is_some() { error_fg() } else { muted_c() })
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .id("sftp-status"),
            );

        v_flex()
            .id("terminal-sftp-dock")
            .w(px(400.))
            .h_full()
            .min_h(px(0.))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(mx::c(mx::color::SURFACE))
            .border_l_1()
            .border_color(mx::c(mx::color::SEPARATOR))
            .child(header)
            .child(toolbar)
            .child(path_row)
            .when_some(new_folder_row, |p, r| p.child(r))
            .when_some(rename_row, |p, r| p.child(r))
            .when_some(error_row, |p, r| p.child(r))
            .child(columns_row)
            .child(list_area)
            .child(footer)
            .into_any_element()
    }

    pub fn render_sftp_delete_modal(&self, this: &gpui_kit::Entity<Self>, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
        let Some(target) = &self.sftp_delete_target else {
            return div().into_any_element();
        };
        let is_symlink = target.is_symlink;
        let is_dir = target.is_dir() && !is_symlink;
        let target_name = target.name.clone();
        let target_path = target.path.clone();
        let host_label = if self.sftp_user.is_empty() {
            format!("sftp@{}", self.server_host)
        } else {
            format!("{}@{}", self.sftp_user, self.server_host)
        };
        let detail = if is_symlink {
            format!("将删除符号链接「{}」，仅删除链接本身，不会触碰链接目标。", target_name)
        } else if is_dir {
            format!("将递归删除远端文件夹「{}」及其全部内容，此操作不可撤销。", target_name)
        } else {
            format!("将删除远端文件「{}」，此操作不可撤销。", target_name)
        };
        let count_line = if is_dir {
            Some(if self.sftp_delete_count_loading {
                "递归范围：正在统计项目数…".to_string()
            } else if let Some(n) = self.sftp_delete_count {
                format!("递归范围：共 {} 项（含全部子目录与文件）", n)
            } else {
                "递归范围：包含全部子项与目录".to_string()
            })
        } else {
            None
        };
        let delete_label: &'static str = if is_symlink {
            "删除链接"
        } else if is_dir {
            "递归删除"
        } else {
            "删除"
        };
        let h_cancel = this.clone();
        let h_ok = this.clone();
        let dialog = modal_card("sftp-delete-modal")
            .w(px(440.))
            .p(px(16.))
            .gap(px(10.))
            .child(modal_title("删除远端项目？").id("sftp-delete-title"))
            .child(Label::new(detail).text_size(px(12.)).text_color(text_c()).w_full())
            .child(
                v_flex()
                    .gap_1()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(mx::c(mx::color::SEPARATOR))
                    .bg(mx::c(mx::color::APP))
                    .child(Label::new(format!("主机：{}", host_label)).text_size(px(11.)).text_color(muted_c()))
                    .child(Label::new(format!("路径：{}", target_path)).text_size(px(11.)).text_color(text_c()).w_full())
                    .when_some(count_line, |f, line| {
                        f.child(Label::new(line).text_size(px(11.)).text_color(muted_c()).w_full())
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("sftp-delete-cancel")
                            .custom(mx::ghost_variant(cx))
                            .label("取消")
                            .text_color(mx::c(mx::color::TEXT_SECONDARY))
                            .on_click(move |_, _, app| {
                                let _ = h_cancel.update(app, |view, cx| view.sftp_cancel_delete(cx));
                            }),
                    )
                    .child(
                        danger_btn("sftp-delete-ok", cx).label(delete_label).on_click(move |_, _, app| {
                            let _ = h_ok.update(app, |view, cx| view.sftp_confirm_delete(cx));
                        }),
                    ),
            );
        modal_overlay("sftp-delete-overlay", dialog).into_any_element()
    }

    pub fn render_sftp_upload_conflict_modal(&self, this: &gpui_kit::Entity<Self>, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
        let Some((local, name, remote)) = &self.sftp_upload_conflict else {
            return div().into_any_element();
        };
        let local = local.clone();
        let name = name.clone();
        let remote = remote.clone();
        let host_label = if self.sftp_user.is_empty() {
            format!("sftp@{}", self.server_host)
        } else {
            format!("{}@{}", self.sftp_user, self.server_host)
        };
        let existing = self.sftp_files.iter().find(|e| e.name == name).cloned();
        let existing_is_dir = existing.as_ref().is_some_and(|e| e.is_real_dir());
        let detail = if existing_is_dir {
            format!("同名文件夹「{}」已存在，继续将合并并覆盖其中同名文件，此操作不可撤销。", name)
        } else {
            format!("同名文件「{}」已存在，继续上传将覆盖远端原文件，此操作不可撤销。", name)
        };
        let existing_meta = existing.as_ref().map(|e| {
            if e.is_dir() {
                "远端已有项目：文件夹".to_string()
            } else {
                format!(
                    "远端已有文件：{} · 修改于 {}",
                    format_size(e.size),
                    format_modified(&e.modify_time, chrono::Utc::now().timestamp())
                )
            }
        });
        let h_cancel = this.clone();
        let h_ok = this.clone();
        let dialog = modal_card("sftp-upload-conflict-modal")
            .w(px(460.))
            .p(px(16.))
            .gap(px(10.))
            .child(modal_title("覆盖远端项目？").id("sftp-upload-conflict-title"))
            .child(Label::new(detail).text_size(px(12.)).text_color(text_c()).w_full())
            .child(
                v_flex()
                    .gap_1()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(mx::c(mx::color::SEPARATOR))
                    .bg(mx::c(mx::color::APP))
                    .child(Label::new(format!("主机：{}", host_label)).text_size(px(11.)).text_color(muted_c()))
                    .child(Label::new(format!("远端路径：{}", remote)).text_size(px(11.)).text_color(text_c()).w_full())
                    .child(Label::new(format!("本地来源：{}", local)).text_size(px(11.)).text_color(muted_c()).w_full())
                    .when_some(existing_meta, |f, meta| {
                        f.child(Label::new(meta).text_size(px(11.)).text_color(muted_c()).w_full())
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("sftp-upload-conflict-cancel")
                            .custom(mx::ghost_variant(cx))
                            .label("取消")
                            .text_color(mx::c(mx::color::TEXT_SECONDARY))
                            .on_click(move |_, _, app| {
                                let _ = h_cancel.update(app, |view, cx| view.sftp_cancel_upload_conflict(cx));
                            }),
                    )
                    .child(
                        danger_btn("sftp-upload-conflict-ok", cx)
                            .label(if existing_is_dir { "继续上传" } else { "覆盖上传" })
                            .on_click(move |_, _, app| {
                                let _ = h_ok.update(app, |view, cx| view.sftp_confirm_upload_conflict(cx));
                            }),
                    ),
            );
        modal_overlay("sftp-upload-conflict-overlay", dialog).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_never_contains_newline_or_carriage_return() {
        assert_eq!(snippet_bytes("ls -la"), "ls -la");
        assert_eq!(snippet_bytes("ls -la\r"), "ls -la");
        assert_eq!(snippet_bytes("  echo hi \n\r "), "echo hi");
        for (_, cmd) in SNIPPETS {
            let filled = snippet_bytes(cmd);
            assert!(!filled.contains('\r') && !filled.contains('\n'));
        }
    }
}
