//! W6 笔记页：对齐 NoteManager.vue（分组、搜索、新建/编辑/重命名/删除确认、置顶、编辑/预览 Markdown）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w6_state::MdLine;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRow {
    pub id: String, pub title: String, pub content: String,
    pub group_id: String, pub group_name: String, pub pinned: bool, pub updated_at: String,
}

impl NoteRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), title: s("title"), content: s("content"),
            group_id: s("groupId"), group_name: s("groupName"),
            pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false)
                || v.get("pinned").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
            updated_at: s("updatedAt"),
        }
    }
}

pub struct NotesView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    notes: Vec<NoteRow>,
    groups: Vec<(String, String)>,
    group_filter: String,
    query: String,
    search_input: gpui_kit::Entity<InputState>,
    status: String,
    selected_id: Option<String>,
    edit_mode: bool,
    editor_title: gpui_kit::Entity<InputState>,
    editor_content: gpui_kit::Entity<TextareaState>,
    group_name_input: gpui_kit::Entity<InputState>,
    confirm_delete: Option<String>,
}

impl NotesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let search_input = mk(window, cx, "搜索笔记标题 / 正文…");
        cx.subscribe(&search_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.search_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        Self {
            bridge, window: window.window_handle(), notes: Vec::new(), groups: Vec::new(),
            group_filter: String::new(), query: String::new(), search_input,
            status: "正在加载笔记…".into(), selected_id: None, edit_mode: true,
            editor_title: mk(window, cx, "笔记标题"),
            editor_content: cx.new(|cx| TextareaState::new(window, cx)),
            group_name_input: mk(window, cx, "新分组名称"),
            confirm_delete: None,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let notes = core.get_all_notes(None, None).await?;
            let groups = core.get_all_note_groups().await?;
            Ok((notes, groups))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((notes, groups)) => {
                        let notes_arr = notes.get("notes").and_then(Value::as_array).or_else(|| notes.as_array());
                        let groups_arr = groups.get("groups").and_then(Value::as_array).or_else(|| groups.as_array());
                        this.notes = notes_arr.map(|a| a.iter().map(NoteRow::from_value).collect()).unwrap_or_default();
                        this.groups = groups_arr.map(|a| a.iter().filter_map(|g| {
                            Some((g.get("id")?.as_str()?.to_string(), g.get("name")?.as_str().unwrap_or("").to_string()))
                        }).collect()).unwrap_or_default();
                        if this.selected_id.is_none() {
                            this.selected_id = this.notes.first().map(|n| n.id.clone());
                            this.fill_editor(cx);
                        }
                        this.status = format!("笔记 {} 篇 · 分组 {} 个", this.notes.len(), this.groups.len());
                    }
                    Err(e) => this.status = format!("读取笔记失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }
    fn set_textarea(&self, value: &str, cx: &mut Context<Self>) {
        let input = self.editor_content.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    fn fill_editor(&mut self, cx: &mut Context<Self>) {
        let note = self.notes.iter().find(|n| Some(&n.id) == self.selected_id.as_ref()).cloned();
        self.set_input(&self.editor_title, note.as_ref().map(|n| n.title.as_str()).unwrap_or(""), cx);
        self.set_textarea(note.as_ref().map(|n| n.content.as_str()).unwrap_or(""), cx);
    }

    pub fn select_note(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected_id = Some(id);
        self.edit_mode = true;
        self.fill_editor(cx);
        cx.notify();
    }

    pub fn new_note(&mut self, cx: &mut Context<Self>) {
        self.selected_id = Some(String::new());
        self.edit_mode = true;
        self.set_input(&self.editor_title, "", cx);
        self.set_textarea("", cx);
        cx.notify();
    }

    pub fn save_note(&mut self, cx: &mut Context<Self>) {
        let title = self.editor_title.read(cx).value().trim().to_string();
        let content = self.editor_content.read(cx).value().to_string();
        if title.is_empty() { self.status = "笔记标题不能为空".into(); cx.notify(); return; }
        let id = self.selected_id.clone().unwrap_or_default();
        let is_edit = !id.is_empty();
        let group_id = if self.group_filter.is_empty() { Value::Null } else { json!(self.group_filter) };
        let params = json!({"title": title, "content": content, "groupId": group_id});
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            if is_edit { core.update_note(&id, params).await.map(|_| ()) } else { core.add_note(params).await.map(|_| ()) }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "笔记已保存".into(), Err(e) => format!("保存失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn toggle_pin(&mut self, id: String, pinned: bool, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.update_note(&id, json!({"pinned": !pinned})).await.map(|_| ())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "置顶状态已更新".into(), Err(e) => format!("更新失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_note(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        if id.is_empty() { self.selected_id = None; self.fill_editor(cx); cx.notify(); return; }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.delete_note(&id).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "笔记已删除".into(), Err(e) => format!("删除失败: {}", e) };
                this.selected_id = None;
                this.reload(cx);
            });
        });
    }

    pub fn add_group(&mut self, cx: &mut Context<Self>) {
        let name = self.group_name_input.read(cx).value().trim().to_string();
        if name.is_empty() { self.status = "分组名不能为空".into(); cx.notify(); return; }
        self.set_input(&self.group_name_input, "", cx);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.add_note_group(json!({"name": name})).await.map(|_| ()) }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "分组已创建".into(), Err(e) => format!("创建分组失败: {}", e) };
                this.reload(cx);
            });
        });
    }
}

impl Render for NotesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let q = self.query.to_lowercase();
        let visible: Vec<NoteRow> = self.notes.iter().filter(|n| {
            (self.group_filter.is_empty() || n.group_id == self.group_filter)
                && (q.is_empty() || n.title.to_lowercase().contains(&q) || n.content.to_lowercase().contains(&q))
        }).cloned().collect();
        let selected = self.notes.iter().find(|n| Some(&n.id) == self.selected_id.as_ref()).cloned();
        let preview = if !self.edit_mode {
            supertool_core::logic::assistant_llm::llm::ChatMessage::text("user", self.editor_content.read(cx).value().to_string()).content.clone()
        } else { String::new() };
        let md_lines = if !self.edit_mode { super::w6_state::markdown_lines(&preview) } else { Vec::new() };

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(
                h_flex().id("notes-header").justify_between().items_center()
                    .child(div().id("notes-header-text").flex().flex_col().gap_1()
                        .child(Label::new("开发").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("笔记").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("分组、置顶、Markdown 编辑与预览").text_sm().text_color(super::ui_style::muted_c())))
                    .child(primary_btn("notes-new").label("+ 新建笔记")
                        .on_click(cx.listener(|v, _, _, cx| v.new_note(cx)))),
            )
            .child(
                h_flex().id("notes-main").gap_3().items_start()
                    // 左侧分组 + 笔记列表
                    .child(
                        v_flex().id("notes-left").w(px(320.)).gap_2()
                            .child(card("notes-groups").flex().flex_col().gap_2()
                                .child(Label::new("笔记本分组").text_sm().text_color(super::ui_style::text_c()))
                                .child(h_flex().gap_2()
                                    .child(chip_btn("notes-group-all", "全部", self.group_filter.is_empty())
                                        .on_click(cx.listener(|v, _, _, cx| { v.group_filter.clear(); cx.notify(); })))
                                    .children(self.groups.iter().enumerate().map(|(i, (gid, gname))| {
                                        let g = gid.clone();
                                        chip_btn(ElementId::Name(format!("notes-group-{}", i).into()), gname.clone(), self.group_filter == *gid)
                                            .on_click(cx.listener(move |v, _, _, cx| { v.group_filter = g.clone(); cx.notify(); }))
                                    })))
                                .child(h_flex().gap_2()
                                    .child(Input::new(&self.group_name_input).w(px(150.)))
                                    .child(secondary_btn("notes-add-group").xsmall().label("新建分组")
                                        .on_click(cx.listener(|v, _, _, cx| v.add_group(cx))))),
                            )
                            .child(Input::new(&self.search_input))
                            .child(
                                card("notes-list").flex().flex_col().gap_1().max_h(px(480.)).overflow_y_scrollbar()
                                    .when(visible.is_empty(), |p| p.child(
                                        Label::new("暂无匹配笔记").text_xs().text_color(super::ui_style::muted_c()).id("notes-empty"),
                                    ))
                                    .children(visible.iter().enumerate().map(|(i, n)| {
                                        let nid = n.id.clone();
                                        let is_sel = self.selected_id.as_deref() == Some(n.id.as_str());
                                        let bg = if is_sel { super::ui_style::tinted(0x5fc8f5, 0.16) } else { super::ui_style::card_bg() };
                                        h_flex().id(ElementId::Name(format!("notes-row-{}", i).into())).gap_2().items_center()
                                            .px_2().py_2().rounded(px(4.)).bg(bg)
                                            .child(Label::new(if n.pinned { "★" } else { "·" }).text_xs().text_color(color(if n.pinned { 0xfbbf24 } else { 0x8b99ad })))
                                            .child(v_flex().gap_0().flex_1()
                                                .child(Label::new(n.title.clone()).text_xs().text_color(super::ui_style::text_c())
                                                    .id(ElementId::Name(format!("notes-title-{}", i).into())))
                                                .child(Label::new(n.updated_at.chars().take(10).collect::<String>()).text_xs().text_color(super::ui_style::muted_c())
                                                    .id(ElementId::Name(format!("notes-date-{}", i).into()))))
                                            .on_click(cx.listener(move |v, _, _, cx| v.select_note(nid.clone(), cx)))
                                    })),
                            ),
                    )
                    // 右侧编辑/预览
                    .child(
                        v_flex().id("notes-editor").flex_1().min_w(px(400.)).gap_2()
                            .child(h_flex().gap_2().items_center()
                                .child(chip_btn("notes-mode-edit", "编辑", self.edit_mode)
                                    .on_click(cx.listener(|v, _, _, cx| { v.edit_mode = true; cx.notify(); })))
                                .child(chip_btn("notes-mode-preview", "Markdown 预览", !self.edit_mode)
                                    .on_click(cx.listener(|v, _, _, cx| { v.edit_mode = false; cx.notify(); })))
                                .child(div().flex_1())
                                .when_some(selected.clone(), |p, n| p.child(
                                    secondary_btn("notes-pin").xsmall().label(if n.pinned { "取消置顶" } else { "置顶" })
                                        .on_click(cx.listener(move |v, _, _, cx| {
                                            let id = n.id.clone(); let pinned = n.pinned;
                                            v.toggle_pin(id, pinned, cx);
                                        }))))
                                .child(primary_btn("notes-save").label("保存")
                                    .on_click(cx.listener(|v, _, _, cx| v.save_note(cx))))
                                .child(danger_btn("notes-delete").label("删除")
                                    .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = Some(v.selected_id.clone().unwrap_or_default()))))),
                            )
                            .when(self.edit_mode, |p| p.child(
                                card("notes-editor-card").flex().flex_col().items_stretch().w_full().gap_2()
                                    .child(Input::new(&self.editor_title).w_full())
                                    .child(div().w_full().h(px(360.)).overflow_y_scrollbar().child(Textarea::new(&self.editor_content).h(px(360.)).w_full())),
                            ))
                            .when(!self.edit_mode, |p| p.child(
                                card("notes-preview-card").flex().flex_col().gap_1().max_h(px(420.)).overflow_y_scrollbar()
                                    .child(Label::new(self.editor_title.read(cx).value().to_string())
                                        .text_lg().text_color(super::ui_style::text_c()).id("notes-preview-title"))
                                    .children(md_lines.iter().enumerate().map(|(i, l)| {
                                        let (text, col) = match l {
                                            MdLine::Heading(h) => (format!("## {}", h), 0x5fc8f5),
                                            MdLine::Bullet(b) => (format!("• {}", b), 0xdce3ec),
                                            MdLine::Code(c) => (format!("    {}", c), 0x86efac),
                                            MdLine::Quote(q) => (format!("> {}", q), 0x8b99ad),
                                            MdLine::Text(t) => (t.clone(), 0xdce3ec),
                                        };
                                        div().id(ElementId::Name(format!("notes-md-{}", i).into()))
                                            .child(Label::new(text).text_sm().text_color(color(col)))
                                    })),
                            )),
                    )
            .when(self.confirm_delete.is_some(), |p| p.child(
                card("notes-delete-confirm").flex().flex_col().gap_2()
                    .child(Label::new("确认删除此笔记？此操作不可撤销。").text_sm().text_color(color(0xf59e0b)))
                    .child(h_flex().gap_2()
                        .child(secondary_btn("notes-del-no").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = None)))
                        .child(danger_btn("notes-del-yes").label("确认删除")
                            .on_click(cx.listener(|v, _, _, cx| {
                                let id = v.confirm_delete.clone().unwrap_or_default();
                                v.delete_note(id, cx);
                            })))),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
