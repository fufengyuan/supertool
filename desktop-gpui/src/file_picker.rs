//! 应用内文件/目录选择器：不依赖桌面 portal，任何环境下都能真实浏览目录、
//! 按扩展名过滤并回填路径（对齐原版「选择文件 / 浏览」入口）。
//!
//! 纯逻辑（目录读取/过滤/路径确认）与 GPUI 渲染分离，便于单测与各页面复用。

use gpui_kit::component::{Disableable, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, ElementId, IntoElement, div, px};
use std::path::{Path, PathBuf};

use super::ui_style::{border_c, color, modal_card, modal_footer, modal_header, modal_overlay, modal_title, muted_c, secondary_btn, primary_btn, surface_alt_c, text_c, tinted};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct FilePickerState {
    pub open: bool,
    pub title: String,
    pub directories: bool,
    pub filters: Vec<String>,
    pub current_dir: PathBuf,
    pub entries: Vec<FileEntry>,
    pub selected: Option<PathBuf>,
    pub error: String,
    pub id_prefix: &'static str,
}

impl Default for FilePickerState {
    fn default() -> Self {
        Self {
            open: false,
            title: String::new(),
            directories: false,
            filters: Vec::new(),
            current_dir: PathBuf::from("/"),
            entries: Vec::new(),
            selected: None,
            error: String::new(),
            id_prefix: "fp",
        }
    }
}

impl FilePickerState {
    pub fn new(id_prefix: &'static str) -> Self {
        Self { id_prefix, ..Default::default() }
    }

    /// 打开选择器。`filters` 为扩展名（可带或不带点，如 `stbackup`/`.db`），空表示不过滤。
    pub fn open(
        &mut self,
        title: impl Into<String>,
        directories: bool,
        filters: &[&str],
        start: &str,
    ) {
        self.open = true;
        self.title = title.into();
        self.directories = directories;
        self.filters = normalize_filters(filters);
        self.selected = None;
        self.error.clear();
        let start_dir = picker_start_dir(start, directories);
        self.navigate(start_dir);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.selected = None;
    }

    pub fn navigate(&mut self, dir: PathBuf) {
        let dir = if dir.is_dir() {
            dir
        } else if let Some(parent) = dir.parent().filter(|p| p.is_dir()) {
            parent.to_path_buf()
        } else {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
        };
        match list_dir(&dir, self.directories, &self.filters) {
            Ok(entries) => {
                self.current_dir = dir;
                self.entries = entries;
                self.error.clear();
            }
            Err(e) => {
                self.error = e;
            }
        }
        self.selected = None;
    }

    pub fn go_up(&mut self) {
        if let Some(parent) = self.current_dir.parent() {
            self.navigate(parent.to_path_buf());
        }
    }

    pub fn go_home(&mut self) {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        self.navigate(home);
    }

    /// 点击条目：目录进入，文件选中。
    pub fn click_entry(&mut self, entry: &FileEntry) {
        if entry.is_dir {
            self.navigate(entry.path.clone());
        } else {
            self.selected = Some(entry.path.clone());
            self.error.clear();
        }
    }

    /// 确认选择：文件模式返回选中文件；目录模式返回当前目录。
    pub fn confirm(&self) -> Option<PathBuf> {
        if self.directories {
            Some(self.current_dir.clone())
        } else {
            self.selected.clone()
        }
    }
}

/// 供各页面实现：把选中的路径写回自己的输入框/目标槽位。
pub trait FilePickerHost: Sized + 'static {
    fn picker_mut(&mut self) -> &mut FilePickerState;
    fn apply_file_picked(&mut self, path: PathBuf, cx: &mut Context<Self>);
}

pub fn normalize_filters(filters: &[&str]) -> Vec<String> {
    filters
        .iter()
        .map(|f| f.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|f| !f.is_empty() && f != "*")
        .collect()
}

pub fn picker_start_dir(existing: &str, directories: bool) -> PathBuf {
    let s = existing.trim();
    if !s.is_empty() {
        let p = PathBuf::from(s);
        if directories {
            if p.is_dir() {
                return p;
            }
            if let Some(parent) = p.parent().filter(|p| p.is_dir()) {
                return parent.to_path_buf();
            }
        } else {
            if p.is_file() {
                if let Some(parent) = p.parent() {
                    return parent.to_path_buf();
                }
            } else if p.is_dir() {
                return p;
            } else if let Some(parent) = p.parent().filter(|p| p.is_dir()) {
                return parent.to_path_buf();
            }
        }
    }
    dirs::home_dir().filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn extension_matches(name: &str, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    let lower = name.to_lowercase();
    filters.iter().any(|ext| {
        let dot = format!(".{}", ext);
        lower.ends_with(&dot)
    })
}

/// 读取目录并排序（目录在前、文件在后，各自按名称不区分大小写排序）。
pub fn list_dir(dir: &Path, directories_only: bool, filters: &[String]) -> Result<Vec<FileEntry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("无法读取目录 {}: {}", dir.display(), e))?;
    let mut dirs: Vec<FileEntry> = Vec::new();
    let mut files: Vec<FileEntry> = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().to_string();
        if name == "." || name == ".." {
            continue;
        }
        let path = item.path();
        let is_dir = path.is_dir();
        if is_dir {
            dirs.push(FileEntry { name, path, is_dir: true });
        } else if !directories_only && extension_matches(&name, filters) {
            files.push(FileEntry { name, path, is_dir: false });
        }
    }
    let cmp = |a: &FileEntry, b: &FileEntry| a.name.to_lowercase().cmp(&b.name.to_lowercase());
    dirs.sort_by(cmp);
    files.sort_by(cmp);
    dirs.extend(files);
    Ok(dirs)
}

/// 渲染统一居中文件选择 Modal；未打开时返回 None。
pub fn render_file_picker<V: FilePickerHost>(state: &FilePickerState, cx: &mut Context<V>) -> Option<AnyElement> {
    if !state.open {
        return None;
    }
    let snap = state.clone();
    let prefix = snap.id_prefix;
    let dir_label = if snap.directories { "选择目录" } else { "选择文件" };
    let filters_label = if snap.filters.is_empty() {
        "全部文件".to_string()
    } else {
        format!("仅显示 {}", snap.filters.iter().map(|e| format!("*.{}", e)).collect::<Vec<_>>().join(" / "))
    };
    let count = snap.entries.len();

    let close = secondary_btn(ElementId::Name(format!("{}-close", prefix).into()))
        .xsmall()
        .label("×")
        .on_click(cx.listener(|v, _, _, cx| {
            v.picker_mut().close();
            cx.notify();
        }));

    let list = div()
        .id(ElementId::Name(format!("{}-list", prefix).into()))
        .w_full()
        .h(px(340.))
        .overflow_y_scrollbar()
        .rounded(px(8.))
        .border_1()
        .border_color(border_c())
        .bg(surface_alt_c())
        .children(if snap.entries.is_empty() {
            vec![
                div()
                    .p_4()
                    .child(
                        Label::new(if snap.directories {
                            "此目录下没有子目录"
                        } else {
                            "此目录下没有匹配的文件"
                        })
                        .text_xs()
                        .text_color(muted_c()),
                    )
                    .into_any_element(),
            ]
        } else {
            snap.entries
                .iter()
                .enumerate()
                .map(|(i, entry)| {
                    let e = entry.clone();
                    let selected = snap.selected.as_ref() == Some(&entry.path);
                    let bg = if selected {
                        tinted(0x5fc8f5, 0.22)
                    } else {
                        tinted(0x000000, 0.0)
                    };
                    div()
                        .id(ElementId::Name(format!("{}-entry-{}", prefix, i).into()))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(12.))
                        .py(px(7.))
                        .cursor_pointer()
                        .bg(bg)
                        .hover(|s| s.bg(tinted(0x5fc8f5, 0.10)))
                        .child(
                            Label::new(if entry.is_dir { "📁" } else { "📄" })
                                .text_xs()
                                .text_color(muted_c()),
                        )
                        .child(
                            Label::new(entry.name.clone())
                                .text_xs()
                                .text_color(text_c()),
                        )
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.picker_mut().click_entry(&e);
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect()
        });

    let selected_label = match &snap.selected {
        Some(p) if !snap.directories => format!("已选: {}", p.display()),
        _ if snap.directories => format!("将选择目录: {}", snap.current_dir.display()),
        _ => "点击文件选中，再点「选择文件」".to_string(),
    };

    let body = v_flex()
        .w_full()
        .gap_2()
        .px(px(20.))
        .py(px(14.))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(
                    Label::new(format!("当前目录: {}", snap.current_dir.display()))
                        .text_xs()
                        .text_color(text_c()),
                )
                .child(
                    Label::new(format!("· {} 项 · {}", count, filters_label))
                        .text_xs()
                        .text_color(muted_c()),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    secondary_btn(ElementId::Name(format!("{}-up", prefix).into()))
                        .xsmall()
                        .label("↑ 上级目录")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.picker_mut().go_up();
                            cx.notify();
                        })),
                )
                .child(
                    secondary_btn(ElementId::Name(format!("{}-home", prefix).into()))
                        .xsmall()
                        .label("主目录")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.picker_mut().go_home();
                            cx.notify();
                        })),
                ),
        )
        .child(list)
        .when(!snap.error.is_empty(), |p| {
            p.child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(tinted(0xf87171, 0.12))
                    .child(Label::new(snap.error.clone()).text_xs().text_color(color(0xf87171))),
            )
        })
        .child(
            Label::new(selected_label)
                .text_xs()
                .text_color(muted_c()),
        );

    let confirm_disabled = !snap.directories && snap.selected.is_none();
    let confirm = primary_btn(ElementId::Name(format!("{}-confirm", prefix).into()))
        .xsmall()
        .label(dir_label)
        .disabled(confirm_disabled)
        .on_click(cx.listener(|v, _, _, cx| {
            let picked = v.picker_mut().confirm();
            if let Some(path) = picked {
                v.picker_mut().close();
                v.apply_file_picked(path, cx);
                cx.notify();
            }
        }));

    let modal = modal_card(ElementId::Name(format!("{}-modal", prefix).into()))
        .w(px(640.))
        .max_w(px(720.))
        .child(modal_header(
            modal_title(snap.title.clone()).id(ElementId::Name(format!("{}-title", prefix).into())),
            close,
        ))
        .child(body)
        .child(modal_footer(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    secondary_btn(ElementId::Name(format!("{}-cancel", prefix).into()))
                        .xsmall()
                        .label("取消")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.picker_mut().close();
                            cx.notify();
                        })),
                )
                .child(confirm),
        ));

    Some(modal_overlay(ElementId::Name(format!("{}-overlay", prefix).into()), modal).into_any_element())
}

/// 供页面在根容器附加选择器 Modal（避免每个页面重复写 Option 拼接）。
pub fn attach_file_picker<V: FilePickerHost>(
    root: impl IntoElement,
    state: &FilePickerState,
    cx: &mut Context<V>,
) -> AnyElement
where
    V: Render,
{
    let modal = render_file_picker(state, cx);
    let mut container = div().relative().size_full().child(root);
    if let Some(modal) = modal {
        container = container.child(modal);
    }
    container.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("supertool-fp-{}-{}-{}", tag, std::process::id(), nanos));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn filters_extensions_and_lists_dirs_first() {
        let dir = tmp_dir("filter");
        std::fs::write(dir.join("a.stbackup"), b"x").unwrap();
        std::fs::write(dir.join("b.db"), b"x").unwrap();
        std::fs::write(dir.join("c.sqlite"), b"x").unwrap();
        std::fs::write(dir.join("d.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();

        let f = normalize_filters(&["stbackup", ".db", "sqlite"]);
        let entries = list_dir(&dir, false, &f).unwrap();
        assert_eq!(entries[0].name, "sub");
        assert!(entries[0].is_dir);
        let names: Vec<&str> = entries.iter().filter(|e| !e.is_dir).map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["a.stbackup", "b.db", "c.sqlite"]);

        let dirs_only = list_dir(&dir, true, &[]).unwrap();
        assert_eq!(dirs_only.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn picker_navigation_select_and_confirm() {
        let dir = tmp_dir("nav");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("backup.stbackup");
        std::fs::write(&file, b"x").unwrap();

        let mut st = FilePickerState::new("t");
        st.open("选择备份", false, &["stbackup"], dir.to_str().unwrap());
        assert!(st.open);
        assert_eq!(st.current_dir, dir);
        st.click_entry(&FileEntry { name: "sub".into(), path: sub.clone(), is_dir: true });
        assert_eq!(st.current_dir, sub);
        assert!(st.confirm().is_none());
        st.click_entry(&FileEntry { name: "backup.stbackup".into(), path: file.clone(), is_dir: false });
        assert_eq!(st.confirm(), Some(file.clone()));
        st.go_up();
        assert_eq!(st.current_dir, dir);

        // 目录模式：确认当前目录
        let mut d = FilePickerState::new("d");
        d.open("选择目录", true, &[], dir.to_str().unwrap());
        assert_eq!(d.confirm(), Some(dir.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
