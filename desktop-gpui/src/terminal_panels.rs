//! M6 终端运维深化：SFTP 浏览/上传/下载、回滚搜索、命令片段、会话重连、标签重命名。

use gpui_kit::component::button::Button;
use super::sftp_helper::{format_permissions, format_size, parent_dir, parse_sftp_files, safe_download_path};
use super::shell::RenameTerminalTab;
use super::terminal_search::{find_matches, next_index};
use super::terminal_view::TerminalView;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, IntoElement, Window, div, px};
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

impl TerminalView {
    pub fn set_input(&self, input: &Option<gpui_kit::Entity<InputState>>, value: &str, cx: &mut Context<Self>) {
        let Some(input) = input.as_ref() else { return };
        self.pending_inputs.borrow_mut().push((input.clone(), value.to_string()));
        cx.notify();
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
        self.connect(cx);
    }

    // ============ SFTP ============

    pub fn toggle_sftp(&mut self, cx: &mut Context<Self>) {
        self.sftp_open = !self.sftp_open;
        self.search_open = false;
        self.snippets_open = false;
        if self.sftp_open {
            self.set_input(&self.sftp_path_input, &self.sftp_dir, cx);
            self.sftp_list(cx);
        } else {
            self.request_focus(cx);
        }
        cx.notify();
    }

    pub fn sftp_list(&mut self, cx: &mut Context<Self>) {
        let dir = self.sftp_dir.clone();
        self.set_input(&self.sftp_path_input, &dir, cx);
        self.sftp_status = format!("正在读取 SFTP 目录 {}…", dir);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        bridge.request(
            cx,
            move |core| async move {
                // 凭据在 core 内部读取并解密，不进入 UI 层；连接使用 Lite 专属 id，不触碰 Tauri 连接池键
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
                let (name, host, port, username, raw_pw, key_path) = cred?;
                let password = raw_pw
                    .as_deref()
                    .filter(|p| !p.is_empty())
                    .map(|p| supertool_core::encryption::try_decrypt_password(p));
                let key_path = key_path.filter(|p| !p.trim().is_empty());
                let auth_type = if key_path.is_some() { "key" } else { "password" };
                let conn_id = lite_sid.clone();
                let params = json!({
                    "id": conn_id, "name": name, "host": host, "port": port, "username": username,
                    "password": password, "sshKeyPath": key_path, "authType": auth_type,
                });
                core.ssh_connect(params).await?;
                let dir = dir.clone();
                let files = core.sftp_list_dir(&lite_sid, &dir).await?;
                Ok(files)
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    match result {
                        Ok(value) => match parse_sftp_files(&value, &this.sftp_dir) {
                            Ok(files) => {
                                this.sftp_status = format!("{} · {} 项", this.sftp_dir, files.len());
                                this.sftp_files = files;
                            }
                            Err(e) => this.sftp_status = format!("解析目录失败: {}", e),
                        },
                        Err(e) => this.sftp_status = format!("SFTP 失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn sftp_goto(&mut self, cx: &mut Context<Self>) {
        let dir = self.sftp_path_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let dir = dir.trim();
        if dir.is_empty() {
            return;
        }
        self.sftp_dir = dir.to_string();
        self.sftp_list(cx);
    }

    pub fn sftp_up(&mut self, cx: &mut Context<Self>) {
        self.sftp_dir = parent_dir(&self.sftp_dir);
        self.sftp_list(cx);
    }

    pub fn sftp_enter(&mut self, path: String, is_dir: bool, cx: &mut Context<Self>) {
        if is_dir {
            self.sftp_dir = path;
            self.sftp_list(cx);
        }
    }

    pub fn sftp_download(&mut self, path: String, name: String, cx: &mut Context<Self>) {
        let download_dir = self
            .bridge
            .core()
            .app_dir()
            .join("sftp_downloads");
        let _ = std::fs::create_dir_all(&download_dir);
        let local = safe_download_path(&download_dir, &path, &name);
        let local_str = local.to_string_lossy().to_string();
        self.sftp_status = format!("正在下载 {} …", name);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.sftp_download_to_local(&lite_sid, &path, &local_str).await
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.sftp_status = match result {
                        Ok(_) => format!("已下载到 {}", local.display()),
                        Err(e) => format!("下载失败: {}", e),
                    };
                    cx.notify();
                });
            },
        );
    }

    pub fn pick_sftp_upload(&mut self, cx: &mut Context<Self>) {
        let existing = self.sftp_upload_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        self.picker_for_dir = false;
        self.picker.open("选择本地上传文件", false, &[], &existing);
        cx.notify();
    }

    pub fn pick_sftp_upload_dir(&mut self, cx: &mut Context<Self>) {
        let existing = self.sftp_upload_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        self.picker_for_dir = true;
        self.picker.open("选择要上传的本地目录（自动打包传输并解压）", true, &[], &existing);
        cx.notify();
    }

    pub fn sftp_upload_folder(&mut self, local_dir: String, cx: &mut Context<Self>) {
        let local = local_dir.trim().to_string();
        if local.is_empty() || !std::path::Path::new(&local).is_dir() {
            self.sftp_status = format!("上传失败：不是有效目录 {}", local);
            cx.notify();
            return;
        }
        let folder = std::path::Path::new(&local)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "upload".into());
        let remote = if self.sftp_dir == "/" {
            format!("/{}", folder)
        } else {
            format!("{}/{}", self.sftp_dir.trim_end_matches('/'), folder)
        };
        let remote_msg = remote.clone();
        self.sftp_status = format!("正在打包并上传目录 {} → {} …", local, remote);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        bridge.request(
            cx,
            move |core| async move { core.sftp_upload_dir_as_zip(&lite_sid, &local, &remote).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.sftp_status = match result {
                        Ok(_) => format!("文件夹上传成功: {} → {}", folder, remote_msg),
                        Err(e) => format!("文件夹上传失败: {}", e),
                    };
                    cx.notify();
                    this.sftp_list(cx);
                });
            },
        );
    }

    pub fn sftp_upload(&mut self, cx: &mut Context<Self>) {
        let local = self.sftp_upload_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        self.sftp_upload_local(local, cx);
    }

    pub fn sftp_upload_local(&mut self, local: String, cx: &mut Context<Self>) {
        let local = local.trim().to_string();
        if local.is_empty() {
            return;
        }
        let file_name = std::path::Path::new(&local)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if file_name.is_empty() {
            self.sftp_status = "上传失败：无法解析本地文件名".to_string();
            cx.notify();
            return;
        }
        let remote = if self.sftp_dir == "/" {
            format!("/{}", file_name)
        } else {
            format!("{}/{}", self.sftp_dir.trim_end_matches('/'), file_name)
        };
        let remote_msg = remote.clone();
        self.sftp_status = format!("正在上传 {} → {} …", local, remote);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let lite_sid = self.sftp_lite_id.clone();
        bridge.request(
            cx,
            move |core| async move { core.sftp_upload_to_remote(&lite_sid, &local, &remote).await },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.sftp_status = match result {
                        Ok(_) => format!("上传成功: {}", remote_msg),
                        Err(e) => format!("上传失败: {}", e),
                    };
                    cx.notify();
                    this.sftp_list(cx);
                });
            },
        );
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
        self.search_matches = find_matches(&lines, &query);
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
        self.search_index = next_index(self.search_index, count, step);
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
            // all_lines 最旧→最新；display_offset 越大越往旧行看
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
        if !self.snippets_open {
            self.request_focus(cx);
        }
        cx.notify();
    }

    pub fn toggle_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rename_open = !self.rename_open;
        if self.rename_open {
            // 点击回调期间窗口正被借用，不能用保存的 window handle 嵌套 update；
            // 直接用当前 Window 预填一次当前标签名。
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
            window.dispatch_action(Box::new(RenameTerminalTab {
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
                        .bg(cx.theme().background)
                        .child(Label::new("搜索:").text_xs())
                        .child(Input::new(self.search_input.as_ref().expect("init in render")).w(px(300.)))
                        .child(
                            Button::new("search-go")
                                .xsmall()
                                .label("查找")
                                .on_click(cx.listener(|view, _, _, cx| view.update_search(cx))),
                        )
                        .child(
                            Button::new("search-prev")
                                .xsmall()
                                .label("上一个")
                                .on_click(cx.listener(|view, _, _, cx| view.search_step(-1, cx))),
                        )
                        .child(
                            Button::new("search-next")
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
                this.child(
                    h_flex()
                        .id("terminal-snippets-bar")
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .px_2()
                        .py_1()
                        .bg(cx.theme().background)
                        .child(Label::new("片段:").text_xs())
                        .children(SNIPPETS.iter().enumerate().map(|(i, (label, cmd))| {
                            let handle = cx.entity().clone();
                            let command = cmd.to_string();
                            Button::new(ElementId::Name(format!("snippet-{}", i).into()))
                                .xsmall()
                                .label(*label)
                                .on_click(move |_, _, app| {
                                    let _ = handle.update(app, |view, cx| {
                                        view.send_command(&command, cx)
                                    });
                                })
                        }))
                        .child(Input::new(self.snippet_input.as_ref().expect("init in render")).w(px(260.)))
                        .child({
                            let handle = cx.entity().clone();
                            Button::new("snippet-custom-send")
                                .xsmall()
                                .label("填入自定义")
                                .on_click(move |_, _, app| {
                                    let _ = handle.update(app, |view, cx| {
                                        let cmd = view.snippet_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
                                        view.send_command(&cmd, cx);
                                        view.set_input(&view.snippet_input, "", cx);
                                    });
                                })
                        }),
                )
            })
            .when(self.snippets_open, |this| {
                this.child(
                    Label::new("点击片段仅填入命令，按回车执行")
                        .text_xs()
                        .id("snippet-hint"),
                )
            })
            .child(self.render_sftp_panel(cx))
    }

    pub fn render_sftp_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.sftp_open {
            return div().id("terminal-sftp-hidden").into_any_element();
        }
        let this_handle = cx.entity().clone();
        v_flex()
            .id("terminal-sftp-panel")
            .flex_shrink_0()
            .h(px(250.))
            .gap_1()
                        .p_2()
                        .bg(cx.theme().background)
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            h_flex()
                                .id("sftp-toolbar")
                                .gap_2()
                                .items_center()
                                .child(Label::new("SFTP:").text_xs())
                                .child(Input::new(self.sftp_path_input.as_ref().expect("init in render")).flex_1())
                                .child(
                                    Button::new("sftp-goto")
                                        .xsmall()
                                        .label("进入")
                                        .on_click(cx.listener(|view, _, _, cx| view.sftp_goto(cx))),
                                )
                                .child(
                                    Button::new("sftp-up")
                                        .xsmall()
                                        .label("上一级")
                                        .on_click(cx.listener(|view, _, _, cx| view.sftp_up(cx))),
                                )
                                .child(
                                    Button::new("sftp-refresh")
                                        .xsmall()
                                        .label("刷新")
                                        .on_click(cx.listener(|view, _, _, cx| view.sftp_list(cx))),
                                )
                                .child(Input::new(self.sftp_upload_input.as_ref().expect("init in render")).w(px(220.)))
                                .child(
                                    Button::new("sftp-pick-upload")
                                        .xsmall()
                                        .label("选择文件…")
                                        .on_click(cx.listener(|view, _, _, cx| view.pick_sftp_upload(cx))),
                                )
                                .child(
                                    Button::new("sftp-pick-dir")
                                        .xsmall()
                                        .label("选择目录…")
                                        .on_click(cx.listener(|view, _, _, cx| view.pick_sftp_upload_dir(cx))),
                                )
                                .child(
                                    Button::new("sftp-upload")
                                        .xsmall()
                                        .label("上传")
                                        .on_click(cx.listener(|view, _, _, cx| view.sftp_upload(cx))),
                                ),
                        )
                        .child(Label::new(self.sftp_status.clone()).text_xs().id("sftp-status"))
                        .child(
                            v_flex()
                                .id("sftp-file-list")
                                .flex_1()
                                .overflow_y_scroll()
                                .gap_0()
                                .children(self.sftp_files.iter().enumerate().map(|(i, f)| {
                                    let p = f.path.clone();
                                    let p_dl = p.clone();
                                    let name = f.name.clone();
                                    let is_dir = f.file_type == "directory";
                                    let handle = this_handle.clone();
                                    h_flex()
                                        .id(ElementId::Name(format!("sftp-row-{}", i).into()))
                                        .gap_2()
                                        .items_center()
                                        .px_2()
                                        .py_0p5()
                                        .hover(|s| s.bg(cx.theme().accent))
                                        .child(
                                            Label::new(if is_dir { "📁" } else { "📄" })
                                                .id(ElementId::Name(format!("sftp-icon-{}", i).into()))
                                                .text_xs(),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(format!("sftp-name-{}", i).into()))
                                                .xsmall()
                                                .label(f.name.clone())
                                                .on_click(move |_, _, app| {
                                                    let _ = handle.update(app, |view, cx| {
                                                        view.sftp_enter(p.clone(), is_dir, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Label::new(if is_dir {
                                                "DIR".to_string()
                                            } else {
                                                format_size(f.size)
                                            })
                                            .id(ElementId::Name(format!("sftp-size-{}", i).into()))
                                            .text_xs()
                                            .w(px(85.)),
                                        )
                                        .child(
                                            Label::new(format_permissions(&f.permissions))
                                                .id(ElementId::Name(format!("sftp-perm-{}", i).into()))
                                                .text_xs()
                                                .w(px(90.)),
                                        )
                                        .child(div().flex_1())
                                        .when(!is_dir, |this| {
                                            let handle = this_handle.clone();
                                            this.child(
                                                Button::new(ElementId::Name(format!("sftp-dl-{}", i).into()))
                                                    .xsmall()
                                                    .label("下载")
                                                    .on_click(move |_, _, app| {
                                                        let _ = handle.update(app, |view, cx| {
                                                            view.sftp_download(p_dl.clone(), name.clone(), cx)
                                                        });
                                                    })
                                        )
                                    })
                                })
                        )
                )
            .into_any_element()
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


impl super::file_picker::FilePickerHost for TerminalView {
    fn picker_mut(&mut self) -> &mut super::file_picker::FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let p = path.to_string_lossy().to_string();
        if self.picker_for_dir {
            self.picker_for_dir = false;
            self.set_input(&self.sftp_upload_input, &p, cx);
            self.sftp_upload_folder(p, cx);
        } else {
            self.set_input(&self.sftp_upload_input, &p, cx);
            self.sftp_upload_local(p, cx);
        }
    }
}
