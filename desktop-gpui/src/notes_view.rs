//! F10 笔记页：完全对齐原版 `src/views/notes/NoteManager.vue` 骨架。
//! 顶部 PageHeader（知识库/笔记/副标题 + 搜索框 + 新建笔记）、分组筛选 Tab 条
//! （全部/未分组/分组计数/新建分组/行内重命名/删除分组）、左侧 288px 笔记卡片列表、
//! 右侧 Markdown 工具栏（B/I/U/S、H1-H3、列表/引用/代码块/链接、撤销/重做、源码⇄富文本、
//! 置顶、移动分组下拉、删除）、标题输入、富文本预览/源码编辑切换、居中删除确认弹窗。

use std::ops::Range;

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{
    active_theme, border_c, card_bg, color, error_c, is_light_mode, modal_overlay, muted_c, page_bg,
    primary_c, text_c, tinted,
};
use chrono::{DateTime, Datelike, FixedOffset, Local};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{
    Disableable, Icon, IconName, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyWindowHandle, AppContext, Context, ElementId, Hsla, IntoElement, KeyDownEvent,
    Render, Window, div, px,
};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRow {
    pub id: String,
    pub title: String,
    pub content: String,
    pub group_id: String,
    pub group_name: String,
    pub pinned: bool,
    pub updated_at: String,
}

impl NoteRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"),
            title: s("title"),
            content: s("content"),
            group_id: s("groupId"),
            group_name: s("groupName"),
            pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false)
                || v.get("pinned").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
            updated_at: s("updatedAt"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteGroupRow {
    pub id: String,
    pub name: String,
}

impl NoteGroupRow {
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            id: v.get("id")?.as_str()?.to_string(),
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteTarget {
    Note { id: String, title: String },
    Group { id: String, name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdCmd {
    Bold,
    Italic,
    Underline,
    Strike,
    H1,
    H2,
    H3,
    BulletList,
    OrderedList,
    Quote,
    CodeBlock,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    H1(String),
    H2(String),
    H3(String),
    Bullet(String),
    Ordered(String),
    Quote(String),
    Code(Vec<String>),
    Text(String),
}

/* ─────────────────────────── 纯逻辑（可单测） ─────────────────────────── */

/// 对齐原版 `getPreview`：剥掉 Markdown 符号、折叠空白、截 64 字符加省略号；空内容显示「空笔记」。
pub fn note_preview(content: &str) -> String {
    if content.is_empty() {
        return "空笔记".into();
    }
    let content = content.replace("<u>", "").replace("</u>", "");
    let cleaned: String = content
        .chars()
        .map(|c| match c {
            '#' | '*' | '`' | '>' | '[' | ']' | '(' | ')' | ',' | '!' | '_' | '-' => ' ',
            other => other,
        })
        .collect();
    let plain = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.chars().count() > 64 {
        format!("{}…", plain.chars().take(64).collect::<String>())
    } else {
        plain
    }
}

/// 对齐原版 `formatDate`：刚刚 / N 分钟前 / N 小时前 / N 天前 / M月D日。
pub fn format_note_date(iso: &str) -> String {
    format_note_date_at(iso, Local::now().fixed_offset())
}

pub fn format_note_date_at(iso: &str, now: DateTime<FixedOffset>) -> String {
    if iso.is_empty() {
        return String::new();
    }
    let d = match DateTime::parse_from_rfc3339(iso) {
        Ok(d) => d,
        Err(_) => return String::new(),
    };
    let mins = now.signed_duration_since(d).num_minutes();
    if mins < 1 {
        return "刚刚".into();
    }
    if mins < 60 {
        return format!("{} 分钟前", mins);
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{} 小时前", hours);
    }
    if hours < 24 * 7 {
        return format!("{} 天前", hours / 24);
    }
    format!("{}月{}日", d.month(), d.day())
}

/// 对齐原版 `filteredNotes`：分组筛选（all/__ungrouped__/具体 id）+ 全文搜索 +
/// 置顶优先、更新时间倒序。
pub fn filtered_sorted_notes(notes: &[NoteRow], group_filter: &str, query: &str) -> Vec<NoteRow> {
    let q = query.trim().to_lowercase();
    let mut list: Vec<NoteRow> = notes
        .iter()
        .filter(|n| {
            if group_filter == "__ungrouped__" {
                n.group_id.is_empty()
            } else if group_filter.is_empty() || group_filter == "all" {
                true
            } else {
                n.group_id == group_filter
            }
        })
        .filter(|n| {
            q.is_empty()
                || n.title.to_lowercase().contains(&q)
                || n.content.to_lowercase().contains(&q)
        })
        .cloned()
        .collect();
    list.sort_by(|a, b| {
        let pa = if a.pinned { 1 } else { 0 };
        let pb = if b.pinned { 1 } else { 0 };
        if pa != pb {
            return pb.cmp(&pa);
        }
        b.updated_at.cmp(&a.updated_at)
    });
    list
}

pub fn group_note_count(notes: &[NoteRow], group_id: &str) -> usize {
    notes.iter().filter(|n| n.group_id == group_id).count()
}

fn clamp_boundary(text: &str, mut idx: usize) -> usize {
    idx = idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// 对齐原版工具栏（B/I/U/S、H1-H3、列表/引用/代码块/链接）——直接修改 Markdown 源码。
/// 返回 (新文本, 新选区字节范围)。空选区时把光标放到可继续输入的位置。
pub fn apply_md_cmd(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    cmd: MdCmd,
    url: Option<&str>,
) -> (String, Range<usize>) {
    let mut s = clamp_boundary(text, sel_start);
    let mut e = clamp_boundary(text, sel_end);
    if s > e {
        std::mem::swap(&mut s, &mut e);
    }
    let sel = &text[s..e];

    let wrap = |left: &str, right: &str, placeholder: &str| -> (String, Range<usize>) {
        let inner = if sel.is_empty() { placeholder } else { sel };
        let mut out = String::with_capacity(text.len() + left.len() + right.len() + inner.len());
        out.push_str(&text[..s]);
        out.push_str(left);
        let inner_start = out.len();
        out.push_str(inner);
        let inner_end = out.len();
        out.push_str(right);
        out.push_str(&text[e..]);
        let range = if sel.is_empty() {
            inner_start..inner_start
        } else {
            inner_start..inner_end
        };
        (out, range)
    };

    match cmd {
        MdCmd::Bold => wrap("**", "**", ""),
        MdCmd::Italic => wrap("*", "*", ""),
        MdCmd::Underline => wrap("<u>", "</u>", ""),
        MdCmd::Strike => wrap("~~", "~~", ""),
        MdCmd::Link => {
            let url = url.unwrap_or("").trim();
            if url.is_empty() {
                return (text.to_string(), s..e);
            }
            let inner = if sel.is_empty() { "" } else { sel };
            let mut out = String::with_capacity(text.len() + url.len() + 4);
            out.push_str(&text[..s]);
            out.push('[');
            let inner_start = out.len();
            out.push_str(inner);
            let inner_end = out.len();
            out.push_str("](");
            out.push_str(url);
            out.push(')');
            out.push_str(&text[e..]);
            let range = if sel.is_empty() {
                inner_start..inner_end
            } else {
                inner_start..inner_end
            };
            (out, range)
        }
        MdCmd::H1 | MdCmd::H2 | MdCmd::H3 | MdCmd::Quote | MdCmd::BulletList | MdCmd::OrderedList => {
            let line_start = text[..s].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line_end = text[e..].find('\n').map(|i| e + i).unwrap_or(text.len());
            let block = &text[line_start..line_end];
            let lines: Vec<&str> = block.split('\n').collect();
            let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
            for (i, line) in lines.iter().enumerate() {
                out_lines.push(match cmd {
                    MdCmd::H1 => prefix_heading(line, "# "),
                    MdCmd::H2 => prefix_heading(line, "## "),
                    MdCmd::H3 => prefix_heading(line, "### "),
                    MdCmd::Quote => toggle_prefix(line, "> "),
                    MdCmd::BulletList => toggle_list_prefix(line, "- "),
                    MdCmd::OrderedList => toggle_ordered_prefix(line, i + 1),
                    _ => (*line).to_string(),
                });
            }
            let new_block = out_lines.join("\n");
            let mut out = String::with_capacity(text.len() + new_block.len());
            out.push_str(&text[..line_start]);
            out.push_str(&new_block);
            let new_end = out.len();
            out.push_str(&text[line_end..]);
            (out, line_start..new_end)
        }
        MdCmd::CodeBlock => {
            let inner = if sel.is_empty() { "code" } else { sel };
            let mut out = String::with_capacity(text.len() + inner.len() + 8);
            out.push_str(&text[..s]);
            let prefix = if s > 0 && !text[..s].ends_with('\n') { "\n" } else { "" };
            out.push_str(prefix);
            out.push_str("```\n");
            let inner_start = out.len();
            out.push_str(inner);
            let inner_end = out.len();
            out.push_str("\n```\n");
            out.push_str(&text[e..]);
            (out, inner_start..inner_end)
        }
    }
}

fn strip_heading_prefix(line: &str) -> &str {
    let trimmed = line.trim_start_matches('#');
    if trimmed.len() != line.len() && trimmed.starts_with(' ') {
        &trimmed[1..]
    } else {
        line
    }
}

fn prefix_heading(line: &str, prefix: &str) -> String {
    let body = strip_heading_prefix(line);
    format!("{}{}", prefix, body)
}

fn toggle_prefix(line: &str, prefix: &str) -> String {
    if let Some(rest) = line.strip_prefix(prefix) {
        rest.to_string()
    } else {
        format!("{}{}", prefix, line)
    }
}

fn toggle_list_prefix(line: &str, prefix: &str) -> String {
    if let Some(rest) = line.strip_prefix(prefix) {
        rest.to_string()
    } else if let Some(rest) = line.strip_prefix("* ") {
        rest.to_string()
    } else {
        format!("{}{}", prefix, line)
    }
}

fn toggle_ordered_prefix(line: &str, number: usize) -> String {
    // 已有 "N. " 前缀则移除（等价于取消有序列表）
    let mut digits = 0;
    for c in line.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else {
            break;
        }
    }
    if digits > 0 {
        let rest = &line[digits..];
        if let Some(body) = rest.strip_prefix(". ") {
            return body.to_string();
        }
    }
    format!("{}. {}", number, line)
}

fn strip_inline_markdown(input: &str) -> String {
    let mut s = input.to_string();
    s = s.replace("**", "").replace("__", "").replace("~~", "").replace('`', "");
    s = s.replace("<u>", "").replace("</u>", "");
    // 链接 [text](url) -> text
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            let mut label = String::new();
            let mut closed = false;
            let mut tmp = chars.clone();
            while let Some(nc) = tmp.next() {
                if nc == ']' {
                    closed = true;
                    break;
                }
                label.push(nc);
            }
            if closed {
                // consume until ']' plus following "(url)"
                let mut consumed = 0;
                while let Some(nc) = chars.next() {
                    consumed += 1;
                    if nc == ']' {
                        break;
                    }
                }
                if consumed > 0 {
                    let mut rest = chars.clone();
                    let mut url_len = 0usize;
                    let mut url_text = String::new();
                    let mut saw = false;
                    if rest.next() == Some('(') {
                        saw = true;
                        url_len = 1;
                        while let Some(uc) = rest.next() {
                            url_len += 1;
                            if uc == ')' {
                                break;
                            }
                            url_text.push(uc);
                        }
                    }
                    if saw {
                        for _ in 0..url_len {
                            chars.next();
                        }
                        // 空标签链接 [](url)：预览回退显示 URL 文本，避免插入链接后富文本区完全不可见
                        if label.is_empty() {
                            out.push_str(&url_text);
                        } else {
                            out.push_str(&label);
                        }
                        continue;
                    }
                }
                out.push('[');
                out.push_str(&label);
                out.push(']');
            } else {
                out.push('[');
            }
        } else {
            out.push(c);
        }
    }
    // 去除单星号/下划线斜体标记与 <u> 下划线标签，避免富文本预览直接显示 * / _ / <u> 字面量
    let chars: Vec<char> = out.chars().collect();
    let mut cleaned = String::with_capacity(out.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '*' {
            continue;
        }
        if c == '_' {
            let prev_alnum = i > 0 && chars[i - 1].is_alphanumeric();
            let next_alnum = i + 1 < chars.len() && chars[i + 1].is_alphanumeric();
            if !(prev_alnum && next_alnum) {
                continue;
            }
        }
        cleaned.push(c);
    }
    cleaned
}

pub fn parse_md_blocks(md: &str) -> Vec<MdBlock> {
    let mut out = Vec::new();
    let mut code_lines: Vec<String> = Vec::new();
    let mut in_code = false;
    for line in md.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                out.push(MdBlock::Code(std::mem::take(&mut code_lines)));
                in_code = false;
            } else {
                in_code = true;
                code_lines.clear();
            }
            continue;
        }
        if in_code {
            code_lines.push(line.to_string());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            out.push(MdBlock::H3(strip_inline_markdown(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            out.push(MdBlock::H2(strip_inline_markdown(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            out.push(MdBlock::H1(strip_inline_markdown(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            out.push(MdBlock::Bullet(strip_inline_markdown(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            out.push(MdBlock::Quote(strip_inline_markdown(rest)));
        } else {
            // 有序列表 N. text
            let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 {
                let rest = &trimmed[digits..];
                if let Some(body) = rest.strip_prefix(". ") {
                    out.push(MdBlock::Ordered(format!(
                        "{}. {}",
                        &trimmed[..digits],
                        strip_inline_markdown(body)
                    )));
                    continue;
                }
            }
            out.push(MdBlock::Text(strip_inline_markdown(line)));
        }
    }
    if in_code && !code_lines.is_empty() {
        out.push(MdBlock::Code(code_lines));
    }
    out
}

/* ─────────────────────────── UI 辅助 ─────────────────────────── */

const STAR_YELLOW: u32 = 0xfbbf24;

fn rel_luminance(hex: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((hex >> shift) & 0xff) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (hi, lo) = {
        let la = rel_luminance(a);
        let lb = rel_luminance(b);
        if la >= lb { (la, lb) } else { (lb, la) }
    };
    (hi + 0.05) / (lo + 0.05)
}

fn primary_uses_dark_fg() -> bool {
    let bg = active_theme().primary;
    contrast_ratio(bg, 0x0b1220) > contrast_ratio(bg, active_theme().primary_content)
}

/// 主色上的高对比前景：浅色主题（如 aurora #0ea5e9）上白字对比不足时改用深色字。
fn on_primary_fg() -> Hsla {
    if primary_uses_dark_fg() {
        color(0x0b1220)
    } else {
        color(active_theme().primary_content)
    }
}

fn primary_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).primary().text_color(on_primary_fg())
}

fn danger_btn(id: impl Into<ElementId>) -> Button {
    let b = Button::new(id).danger();
    if is_light_mode() { b.text_color(color(0xb91c1c)) } else { b }
}

/// 语义弱化前景：浅色主题提升低透明度文字/图标对比度，避免白底发灰。
fn soft_fg(alpha: f32) -> Hsla {
    if is_light_mode() {
        if alpha <= 0.55 { color(0x5b6b80) }
        else if alpha <= 0.7 { color(0x475569) }
        else { tinted(active_theme().base_content, alpha.max(0.75)) }
    } else {
        tinted(active_theme().base_content, alpha)
    }
}

fn accent_fg_c() -> Hsla {
    if !is_light_mode() { return primary_c(); }
    match active_theme().primary {
        0x0ea5e9 => color(0x0369a1),
        0x4f46e5 => color(0x4338ca),
        0xb45309 => color(0x92400e),
        0x0f766e => color(0x0f766e),
        0x65c3c8 => color(0x0f766e),
        _ => primary_c(),
    }
}

fn star_c() -> Hsla {
    if is_light_mode() { color(0xb45309) } else { color(STAR_YELLOW) }
}

fn error_fg() -> Hsla {
    if is_light_mode() { color(0xb91c1c) } else { error_c() }
}

const ICON_PENCIL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4"/><path d="M13.5 6.5l4 4"/></svg>"##;
const ICON_TRASH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7l16 0"/><path d="M10 11l0 6"/><path d="M14 11l0 6"/><path d="M5 7l1 12a2 2 0 0 0 2 2h8a2 2 0 0 0 2 -2l1 -12"/><path d="M9 7v-3a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v3"/></svg>"##;
const ICON_FOLDER_PLUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19h-7a2 2 0 0 1 -2 -2v-11a2 2 0 0 1 2 -2h4l3 3h7a2 2 0 0 1 2 2v3.5"/><path d="M16 19h6"/><path d="M19 16v6"/></svg>"##;
const ICON_LIST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l11 0"/><path d="M9 12l11 0"/><path d="M9 18l11 0"/><path d="M5 6l0 .01"/><path d="M5 12l0 .01"/><path d="M5 18l0 .01"/></svg>"##;
const ICON_LIST_ORDERED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 6h9"/><path d="M11 12h9"/><path d="M11 18h9"/><path d="M4 16a2 2 0 1 1 4 0c0 .591 -.417 1.318 -1 1.636l-3 2.159v.205"/><path d="M5 10h1v-4l-1 1"/></svg>"##;
const ICON_CODE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M7 8l-4 4l4 4"/><path d="M17 8l4 4l-4 4"/><path d="M14 4l-4 16"/></svg>"##;
const ICON_LINK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 15l6 -6"/><path d="M11 6l.463 -.536a5 5 0 0 1 7.071 7.072l-.534 .464"/><path d="M13 18l-.397 .534a5.068 5.068 0 0 1 -7.127 0a4.972 4.972 0 0 1 0 -7.071l.524 -.463"/></svg>"##;

fn svg_icon(data: &'static [u8], size: f32, col: Hsla) -> Icon {
    Icon::default().data(data).size(px(size)).text_color(col)
}

fn toolbar_btn(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .min_w(px(28.))
        .h(px(26.))
        .px(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(tinted(active_theme().base_content, 0.08)))
}

fn toolbar_divider() -> gpui_kit::Div {
    div()
        .w(px(1.))
        .h(px(16.))
        .mx(px(6.))
        .flex_shrink_0()
        .bg(tinted(active_theme().base_content, 0.12))
}

fn tab_shell(id: impl Into<ElementId>, active: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    let border = if active {
        primary_c()
    } else {
        tinted(active_theme().base_content, 0.10)
    };
    let bg = if active { primary_c() } else { tinted(0x000000, 0.0) };
    let d = div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(12.))
        .py(px(4.))
        .rounded(px(9999.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .flex_shrink_0()
        .cursor_pointer();
    if active {
        d
    } else {
        d.hover(|s| s.bg(tinted(active_theme().base_content, 0.07)))
    }
}

fn tab_fg(active: bool) -> Hsla {
    if active {
        on_primary_fg()
    } else {
        soft_fg(0.72)
    }
}

fn tab_count_pill(count: usize, active: bool) -> gpui_kit::Div {
    let bg = if active {
        if primary_uses_dark_fg() {
            tinted(0xffffff, 0.35)
        } else {
            tinted(0x000000, 0.22)
        }
    } else {
        tinted(active_theme().base_content, 0.12)
    };
    div()
        .px(px(6.))
        .rounded(px(9999.))
        .bg(bg)
        .child(
            Label::new(count.to_string())
                .text_size(px(10.))
                .text_color(tab_fg(active)),
        )
}

fn tiny_icon_btn(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .p(px(2.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(tinted(active_theme().base_content, 0.12)))
}

fn notes_modal_overlay(id: impl Into<ElementId>, content: impl IntoElement) -> gpui_kit::Stateful<gpui_kit::Div> {
    modal_overlay(id, content).occlude()
}

/* ─────────────────────────── 视图状态 ─────────────────────────── */

pub struct NotesView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    notes: Vec<NoteRow>,
    groups: Vec<NoteGroupRow>,
    group_filter: String,
    query: String,
    search_input: gpui_kit::Entity<InputState>,

    selected_id: Option<String>,
    show_raw_md: bool,
    editor_title: gpui_kit::Entity<InputState>,
    editor_content: gpui_kit::Entity<TextareaState>,
    link_input_visible: bool,
    link_input: gpui_kit::Entity<InputState>,

    creating_group: bool,
    group_name_input: gpui_kit::Entity<InputState>,
    rename_group_id: Option<String>,
    rename_group_input: gpui_kit::Entity<InputState>,
    delete_target: Option<DeleteTarget>,

    move_group: Dropdown,
    needs_move_sync: bool,

    // 渲染期应用（回调里没有 Window 时的输入回填 / 聚焦）
    pending_editor_title: Option<String>,
    pending_editor_content: Option<String>,
    pending_create_group: Option<String>,
    pending_rename_group: Option<String>,
    pending_link_input: Option<String>,
    pending_focus_editor: bool,
    pending_focus_link: bool,
    pending_focus_create: bool,
    pending_focus_rename: bool,
    pending_apply_link: bool,

    // 自动保存（500ms 防抖）与撤销/重做
    save_dirty: bool,
    save_generation: u64,
    undo_stack: Vec<String>,
    redo_stack: Vec<String>,
    last_content: String,

    error: String,
    loaded: bool,
    loading: bool,
}

impl NotesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };

        let search_input = mk(window, cx, "搜索标题或内容...");
        cx.subscribe(&search_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.query = this.search_input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();

        let editor_title = mk(window, cx, "输入标题...");
        cx.subscribe(&editor_title, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                this.schedule_save(cx);
                cx.notify();
            }
        })
        .detach();

        let editor_content = cx.new(|cx| TextareaState::new(window, cx).placeholder("Markdown 源码..."));
        cx.subscribe(&editor_content, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                let new_value = this.editor_content.read(cx).value().to_string();
                if new_value != this.last_content {
                    if !this.last_content.is_empty() || !new_value.is_empty() {
                        this.undo_stack.push(this.last_content.clone());
                        if this.undo_stack.len() > 100 {
                            this.undo_stack.remove(0);
                        }
                    }
                    this.redo_stack.clear();
                    this.last_content = new_value;
                }
                this.schedule_save(cx);
                cx.notify();
            }
        })
        .detach();

        let link_input = mk(window, cx, "输入链接地址，回车应用，Esc 取消");
        cx.subscribe(&link_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.pending_apply_link = true;
                cx.notify();
            }
        })
        .detach();

        let group_name_input = mk(window, cx, "分组名称");
        cx.subscribe(&group_name_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.save_create_group(cx);
            }
        })
        .detach();

        let rename_group_input = mk(window, cx, "分组名称");
        cx.subscribe(&rename_group_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.save_rename_group(cx);
            }
        })
        .detach();

        let move_group = Dropdown::new(vec!["未分组".into()], Some(0), window, cx);

        Self {
            bridge,
            window: window.window_handle(),
            notes: Vec::new(),
            groups: Vec::new(),
            group_filter: "all".into(),
            query: String::new(),
            search_input,
            selected_id: None,
            show_raw_md: false,
            editor_title,
            editor_content,
            link_input_visible: false,
            link_input,
            creating_group: false,
            group_name_input,
            rename_group_id: None,
            rename_group_input,
            delete_target: None,
            move_group,
            needs_move_sync: true,
            pending_editor_title: None,
            pending_editor_content: None,
            pending_create_group: None,
            pending_rename_group: None,
            pending_link_input: None,
            pending_focus_editor: false,
            pending_focus_link: false,
            pending_focus_create: false,
            pending_focus_rename: false,
            pending_apply_link: false,
            save_dirty: false,
            save_generation: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_content: String::new(),
            error: String::new(),
            loaded: false,
            loading: false,
        }
    }

    fn selected_note(&self) -> Option<NoteRow> {
        let sid = self.selected_id.as_ref()?;
        self.notes.iter().find(|n| &n.id == sid).cloned()
    }

    fn upsert_note(&mut self, row: NoteRow) {
        if let Some(existing) = self.notes.iter_mut().find(|n| n.id == row.id) {
            *existing = row;
        } else {
            self.notes.insert(0, row);
        }
        self.needs_move_sync = true;
    }

    /* ───────────── 加载 ───────────── */

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.loaded = false;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let notes = core.get_all_notes(None, None).await?;
                let groups = core.get_all_note_groups().await?;
                Ok((notes, groups))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((notes, groups)) => {
                            let notes_arr = notes
                                .get("notes")
                                .and_then(Value::as_array)
                                .or_else(|| notes.as_array());
                            let groups_arr = groups
                                .get("groups")
                                .and_then(Value::as_array)
                                .or_else(|| groups.as_array());
                            this.notes = notes_arr
                                .map(|a| a.iter().map(NoteRow::from_value).collect())
                                .unwrap_or_default();
                            this.groups = groups_arr
                                .map(|a| a.iter().filter_map(NoteGroupRow::from_value).collect())
                                .unwrap_or_default();
                            // 分组被删/不再存在时回到全部
                            if this.group_filter != "all"
                                && this.group_filter != "__ungrouped__"
                                && !this.groups.iter().any(|g| g.id == this.group_filter)
                            {
                                this.group_filter = "all".into();
                            }
                            // 当前选中笔记若已不存在则回到空态
                            if let Some(sid) = this.selected_id.clone() {
                                if !this.notes.iter().any(|n| n.id == sid) {
                                    this.selected_id = None;
                                    this.clear_editor_state();
                                }
                            }
                            this.error.clear();
                            this.needs_move_sync = true;
                        }
                        Err(e) => {
                            this.error = format!("读取笔记失败: {}", e);
                        }
                    }
                    this.loading = false;
                    this.loaded = true;
                    cx.notify();
                });
            },
        );
    }

    fn clear_editor_state(&mut self) {
        self.pending_editor_title = Some(String::new());
        self.pending_editor_content = Some(String::new());
        self.last_content.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.save_dirty = false;
        self.save_generation = self.save_generation.wrapping_add(1);
        self.show_raw_md = false;
        self.link_input_visible = false;
    }

    /* ───────────── 选中 / 新建 / 保存 ───────────── */

    fn fill_editor_from_selected(&mut self) {
        let note = self.selected_note();
        let title = note.as_ref().map(|n| n.title.clone()).unwrap_or_default();
        let content = note.as_ref().map(|n| n.content.clone()).unwrap_or_default();
        self.pending_editor_title = Some(title);
        self.pending_editor_content = Some(content.clone());
        self.last_content = content;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.save_dirty = false;
        self.save_generation = self.save_generation.wrapping_add(1);
        self.needs_move_sync = true;
    }

    pub fn select_note(&mut self, id: String, cx: &mut Context<Self>) {
        self.flush_save(cx);
        self.selected_id = Some(id);
        self.show_raw_md = false;
        self.link_input_visible = false;
        self.error.clear();
        self.fill_editor_from_selected();
        cx.notify();
    }

    pub fn create_new_note(&mut self, cx: &mut Context<Self>) {
        self.flush_save(cx);
        let gid: Option<String> = if self.group_filter != "all"
            && self.group_filter != "__ungrouped__"
            && !self.group_filter.is_empty()
        {
            Some(self.group_filter.clone())
        } else {
            None
        };
        let params = json!({"title": "", "content": "", "pinned": false, "groupId": gid});
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.add_note(params).await },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(v) => {
                        let row = NoteRow::from_value(&v);
                        let new_id = row.id.clone();
                        this.notes.insert(0, row);
                        this.selected_id = Some(new_id);
                        this.show_raw_md = false;
                        this.link_input_visible = false;
                        this.error.clear();
                        this.fill_editor_from_selected();
                        cx.notify();
                    }
                    Err(e) => {
                        this.error = format!("创建失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if self.selected_id.is_none() {
            return;
        }
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        self.save_dirty = true;
        let handle = cx.entity().clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        self.bridge.tokio_handle().spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let _ = tx.send(());
        });
        cx.spawn(async move |_this, app| {
            let _ = rx.await;
            let _ = handle.update(app, |this, cx| {
                if this.save_generation == generation && this.save_dirty {
                    this.save_now(cx);
                }
            });
        })
        .detach();
    }

    fn save_now(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        if !self.save_dirty {
            return;
        }
        let title = self.editor_title.read(cx).value().to_string();
        let content = self.editor_content.read(cx).value().to_string();
        self.save_dirty = false;
        let generation = self.save_generation;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.update_note(&id, json!({"title": title, "content": content}))
                    .await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let row = NoteRow::from_value(&v);
                            this.upsert_note(row);
                            if this.save_generation == generation {
                                this.error.clear();
                            }
                        }
                        Err(e) => {
                            this.error = format!("保存失败: {}", e);
                            if this.save_generation == generation {
                                this.save_dirty = true;
                            }
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn flush_save(&mut self, cx: &mut Context<Self>) {
        if !self.save_dirty {
            return;
        }
        let Some(id) = self.selected_id.clone() else {
            self.save_dirty = false;
            return;
        };
        let title = self.editor_title.read(cx).value().to_string();
        let content = self.editor_content.read(cx).value().to_string();
        self.save_dirty = false;
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.update_note(&id, json!({"title": title, "content": content}))
                    .await
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(v) => {
                        let row = NoteRow::from_value(&v);
                        this.upsert_note(row);
                        if this.save_generation == generation {
                            this.error.clear();
                        }
                        cx.notify();
                    }
                    Err(e) => {
                        this.error = format!("保存失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    /* ───────────── 工具栏格式化 / 撤销重做 ───────────── */

    fn apply_format(&mut self, cmd: MdCmd, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_id.is_none() {
            return;
        }
        let current = self.editor_content.read(cx).value().to_string();
        let sel = self.editor_content.read(cx).selected_range();
        let (new_value, new_range) = apply_md_cmd(&current, sel.start, sel.end, cmd, None);
        if new_value == current {
            cx.notify();
            return;
        }
        if !current.is_empty() {
            self.undo_stack.push(current);
            if self.undo_stack.len() > 100 {
                self.undo_stack.remove(0);
            }
        }
        self.redo_stack.clear();
        self.last_content = new_value.clone();
        self.editor_content.update(cx, |s, cx| {
            s.set_value(new_value.clone(), window, cx);
            s.set_selected_range(new_range, cx);
        });
        self.schedule_save(cx);
        cx.notify();
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prev) = self.undo_stack.pop() else {
            return;
        };
        let current = self.editor_content.read(cx).value().to_string();
        self.redo_stack.push(current);
        self.last_content = prev.clone();
        let end = prev.len();
        self.editor_content.update(cx, |s, cx| {
            s.set_value(prev.clone(), window, cx);
            s.set_selected_range(end..end, cx);
        });
        self.schedule_save(cx);
        cx.notify();
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.redo_stack.pop() else {
            return;
        };
        let current = self.editor_content.read(cx).value().to_string();
        self.undo_stack.push(current);
        self.last_content = next.clone();
        let end = next.len();
        self.editor_content.update(cx, |s, cx| {
            s.set_value(next.clone(), window, cx);
            s.set_selected_range(end..end, cx);
        });
        self.schedule_save(cx);
        cx.notify();
    }

    fn toggle_raw_md(&mut self, cx: &mut Context<Self>) {
        self.show_raw_md = !self.show_raw_md;
        self.link_input_visible = false;
        if self.show_raw_md {
            self.pending_focus_editor = true;
        }
        cx.notify();
    }

    fn open_link_input(&mut self, cx: &mut Context<Self>) {
        self.link_input_visible = true;
        self.link_input_url_reset();
        self.pending_focus_link = true;
        cx.notify();
    }

    fn link_input_url_reset(&mut self) {
        self.pending_link_input = Some(String::new());
    }

    fn apply_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.link_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.link_input_visible = false;
            cx.notify();
            return;
        }
        if self.selected_id.is_some() {
            let current = self.editor_content.read(cx).value().to_string();
            let sel = self.editor_content.read(cx).selected_range();
            let (new_value, new_range) =
                apply_md_cmd(&current, sel.start, sel.end, MdCmd::Link, Some(&url));
            if !current.is_empty() {
                self.undo_stack.push(current);
                if self.undo_stack.len() > 100 {
                    self.undo_stack.remove(0);
                }
            }
            self.redo_stack.clear();
            self.last_content = new_value.clone();
            self.editor_content.update(cx, |s, cx| {
                s.set_value(new_value.clone(), window, cx);
                s.set_selected_range(new_range, cx);
            });
            self.schedule_save(cx);
        }
        self.link_input_visible = false;
        self.pending_link_input = Some(String::new());
        cx.notify();
    }

    /* ───────────── 置顶 / 移动分组 ───────────── */

    pub fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        let Some(note) = self.selected_note() else {
            return;
        };
        let id = note.id.clone();
        let params = json!({"pinned": !note.pinned});
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.update_note(&id, params).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.upsert_note(NoteRow::from_value(&v));
                            this.error.clear();
                        }
                        Err(e) => this.error = format!("操作失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn assign_group_by_label(&mut self, label: &str, cx: &mut Context<Self>) {
        let group_id = if label == "未分组" || label.is_empty() {
            None
        } else {
            self.groups
                .iter()
                .find(|g| g.name == label)
                .map(|g| g.id.clone())
        };
        self.assign_group(group_id, cx);
    }

    fn assign_group(&mut self, group_id: Option<String>, cx: &mut Context<Self>) {
        let Some(note) = self.selected_note() else {
            return;
        };
        let id = note.id.clone();
        let params = json!({"groupId": group_id});
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.update_note(&id, params).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.upsert_note(NoteRow::from_value(&v));
                            this.error.clear();
                        }
                        Err(e) => this.error = format!("设置分组失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    /* ───────────── 分组管理 ───────────── */

    pub fn open_create_group(&mut self, cx: &mut Context<Self>) {
        self.creating_group = true;
        self.pending_create_group = Some(String::new());
        self.pending_focus_create = true;
        cx.notify();
    }

    pub fn save_create_group(&mut self, cx: &mut Context<Self>) {
        let name = self.group_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.add_note_group(json!({"name": name, "icon": "📁"})).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            if let Some(g) = NoteGroupRow::from_value(&v) {
                                let gid = g.id.clone();
                                this.groups.push(g);
                                this.group_filter = gid;
                                this.needs_move_sync = true;
                                this.error.clear();
                            }
                        }
                        Err(e) => this.error = format!("创建分组失败: {}", e),
                    }
                    this.creating_group = false;
                    this.pending_create_group = Some(String::new());
                    this.needs_move_sync = true;
                    cx.notify();
                });
            },
        );
    }

    pub fn start_rename_group(&mut self, group_id: String, name: String, cx: &mut Context<Self>) {
        self.rename_group_id = Some(group_id);
        self.pending_rename_group = Some(name);
        self.pending_focus_rename = true;
        cx.notify();
    }

    pub fn save_rename_group(&mut self, cx: &mut Context<Self>) {
        let name = self.rename_group_input.read(cx).value().trim().to_string();
        let Some(gid) = self.rename_group_id.clone() else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let gid_for_req = gid.clone();
        bridge.request(
            cx,
            move |core| async move { core.update_note_group(&gid_for_req, json!({"name": name})).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let new_name = v
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if let Some(g) = this.groups.iter_mut().find(|g| g.id == gid) {
                                g.name = new_name.clone();
                            }
                            for n in this.notes.iter_mut() {
                                if n.group_id == gid {
                                    n.group_name = new_name.clone();
                                }
                            }
                            this.needs_move_sync = true;
                            this.error.clear();
                        }
                        Err(e) => this.error = format!("重命名失败: {}", e),
                    }
                    this.rename_group_id = None;
                    cx.notify();
                });
            },
        );
    }

    pub fn confirm_delete_note(&mut self, id: String, title: String, cx: &mut Context<Self>) {
        self.delete_target = Some(DeleteTarget::Note { id, title });
        cx.notify();
    }

    pub fn confirm_delete_group(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.delete_target = Some(DeleteTarget::Group { id, name });
        cx.notify();
    }

    pub fn execute_delete(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.delete_target.take() else {
            return;
        };
        match target {
            DeleteTarget::Note { id, .. } => {
                let handle = cx.entity().clone();
                let bridge = self.bridge.clone();
                let req_id = id.clone();
                bridge.request(
                    cx,
                    move |core| async move { core.delete_note(&req_id).await },
                    move |res, app| {
                        handle.update(app, |this, cx| {
                            match res {
                                Ok(_) => {
                                    this.notes.retain(|n| n.id != id);
                                    if this.selected_id.as_deref() == Some(id.as_str()) {
                                        this.selected_id = None;
                                        this.clear_editor_state();
                                    }
                                    this.needs_move_sync = true;
                                    this.error.clear();
                                }
                                Err(e) => this.error = format!("删除失败: {}", e),
                            }
                            cx.notify();
                        });
                    },
                );
            }
            DeleteTarget::Group { id, .. } => {
                let note_ids: Vec<String> = self
                    .notes
                    .iter()
                    .filter(|n| n.group_id == id)
                    .map(|n| n.id.clone())
                    .collect();
                let handle = cx.entity().clone();
                let bridge = self.bridge.clone();
                let gid = id.clone();
                bridge.request(
                    cx,
                    move |core| async move {
                        core.delete_note_group(&gid).await?;
                        for nid in note_ids {
                            core.update_note(&nid, json!({"groupId": null})).await?;
                        }
                        Ok(())
                    },
                    move |res, app| {
                        handle.update(app, |this, cx| {
                            match res {
                                Ok(_) => {
                                    this.groups.retain(|g| g.id != id);
                                    for n in this.notes.iter_mut() {
                                        if n.group_id == id {
                                            n.group_id.clear();
                                            n.group_name.clear();
                                        }
                                    }
                                    if this.group_filter == id {
                                        this.group_filter = "all".into();
                                    }
                                    this.needs_move_sync = true;
                                    this.error.clear();
                                    // 重新拉取一次，确保 updatedAt 等与落库一致
                                    this.reload(cx);
                                }
                                Err(_) => {
                                    this.error = "分组删除不完整，已刷新数据".into();
                                    this.reload(cx);
                                }
                            }
                            cx.notify();
                        });
                    },
                );
            }
        }
    }

    /* ───────────── 移动分组下拉 ───────────── */

    fn sync_move_dropdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_move_sync = false;
        let mut opts: Vec<String> = vec!["未分组".into()];
        opts.extend(self.groups.iter().map(|g| g.name.clone()));
        let selected_gid = self.selected_note().map(|n| n.group_id).unwrap_or_default();
        let sel_idx = if selected_gid.is_empty() {
            Some(0)
        } else {
            self.groups
                .iter()
                .position(|g| g.id == selected_gid)
                .map(|i| i + 1)
                .or(Some(0))
        };
        let dd = Dropdown::new(opts, sel_idx, window, cx);
        on_select_confirm(&dd.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.assign_group_by_label(&label, cx);
            }
        });
        self.move_group = dd;
    }

    /* ───────────── 演示/调试钩子 ───────────── */

    pub fn demo_delete_first_note(&mut self, cx: &mut Context<Self>) {
        if let Some(n) = self.notes.first().cloned() {
            self.delete_target = Some(DeleteTarget::Note { id: n.id, title: n.title });
            cx.notify();
        }
    }

    pub fn demo_delete_first_group(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.groups.first().cloned() {
            self.delete_target = Some(DeleteTarget::Group { id: g.id, name: g.name });
            cx.notify();
        }
    }

    pub fn demo_select_first(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.notes.first().map(|n| n.id.clone()) {
            self.select_note(id, cx);
        }
    }

    pub fn demo_open_rename_first_group(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.groups.first().cloned() {
            self.start_rename_group(g.id, g.name, cx);
        }
    }
}

impl Render for NotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 渲染期应用回调里排队的输入回填 / 聚焦
        if let Some(v) = self.pending_editor_title.take() {
            let input = self.editor_title.clone();
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if let Some(v) = self.pending_editor_content.take() {
            let input = self.editor_content.clone();
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if let Some(v) = self.pending_create_group.take() {
            let input = self.group_name_input.clone();
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if let Some(v) = self.pending_rename_group.take() {
            let input = self.rename_group_input.clone();
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if let Some(v) = self.pending_link_input.take() {
            let input = self.link_input.clone();
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if self.pending_focus_editor {
            self.pending_focus_editor = false;
            let input = self.editor_content.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        if self.pending_focus_link {
            self.pending_focus_link = false;
            let input = self.link_input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        if self.pending_focus_create {
            self.pending_focus_create = false;
            let input = self.group_name_input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        if self.pending_focus_rename {
            self.pending_focus_rename = false;
            let input = self.rename_group_input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        if self.pending_apply_link {
            self.pending_apply_link = false;
            self.apply_link(window, cx);
        }
        if self.needs_move_sync {
            self.sync_move_dropdown(window, cx);
        }

        let notes_all = self.notes.clone();
        let groups = self.groups.clone();
        let loading_now = (self.loading || !self.loaded) && notes_all.is_empty() && self.error.is_empty();
        let visible = filtered_sorted_notes(&notes_all, &self.group_filter, &self.query);
        let ungrouped_count = notes_all.iter().filter(|n| n.group_id.is_empty()).count();
        let selected = self.selected_note();

        let subtitle = format!("{} 篇笔记 · 按分组筛选 / 全文搜索", visible.len());
        let base_content_hex = active_theme().base_content;

        /* ── 顶部栏 ── */
        let header = v_flex()
            .id("notes-header")
            .flex_shrink_0()
            .w_full()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(8.))
            .border_b_1()
            .border_color(tinted(base_content_hex, 0.10))
            .bg(card_bg())
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        v_flex()
                            .id("notes-header-text")
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(1.))
                            .child(
                                Label::new("知识库")
                                    .text_size(px(11.))
                                    .text_color(muted_c())
                                    .id("notes-eyebrow"),
                            )
                            .child(
                                Label::new("笔记")
                                    .text_size(px(20.))
                                    .font_bold()
                                    .text_color(text_c())
                                    .id("notes-title"),
                            )
                            .child(
                                Label::new(subtitle)
                                    .text_size(px(11.))
                                    .text_color(muted_c())
                                    .id("notes-subtitle"),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_shrink_0()
                            .child(
                                Input::new(&self.search_input)
                                    .id("notes-search")
                                    .w(px(224.))
                                    .prefix(
                                        Icon::new(IconName::Search)
                                            .size(px(13.))
                                            .text_color(soft_fg(0.4)),
                                    )
                                    .cleanable(true),
                            )
                            .child(
                                primary_btn("notes-new")
                                    .label("新建笔记")
                                    .icon(Icon::new(IconName::Plus).size(px(13.)))
                                    .on_click(cx.listener(|v, _, _, cx| v.create_new_note(cx))),
                            ),
                    ),
            );

        /* ── 分组 Tab 条 ── */
        let mut group_bar = h_flex()
            .id("notes-group-bar")
            .flex_shrink_0()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(tinted(base_content_hex, 0.10))
            .bg(card_bg());

        let all_active = self.group_filter == "all";
        group_bar = group_bar.child(
            tab_shell("notes-group-all", all_active)
                .on_click(cx.listener(|v, _, _, cx| {
                    v.group_filter = "all".into();
                    cx.notify();
                }))
                .child(
                    Label::new("全部")
                        .text_size(px(12.))
                        .text_color(tab_fg(all_active)),
                )
                .child(tab_count_pill(notes_all.len(), all_active)),
        );

        let ungrouped_active = self.group_filter == "__ungrouped__";
        group_bar = group_bar.child(
            tab_shell("notes-group-ungrouped", ungrouped_active)
                .on_click(cx.listener(|v, _, _, cx| {
                    v.group_filter = "__ungrouped__".into();
                    cx.notify();
                }))
                .child(
                    Icon::new(IconName::Inbox)
                        .size(px(12.))
                        .text_color(tab_fg(ungrouped_active)),
                )
                .child(
                    Label::new("未分组")
                        .text_size(px(12.))
                        .text_color(tab_fg(ungrouped_active)),
                )
                .child(tab_count_pill(ungrouped_count, ungrouped_active)),
        );

        for (i, g) in groups.iter().enumerate() {
            if self.rename_group_id.as_deref() == Some(g.id.as_str()) {
                let rename_wrap = h_flex()
                    .id(ElementId::Name(format!("notes-group-rename-row-{}", i).into()))
                    .items_center()
                    .gap(px(4.))
                    .rounded(px(9999.))
                    .bg(color(active_theme().base_200))
                    .border_1()
                    .border_color(primary_c())
                    .pl(px(8.))
                    .pr(px(4.))
                    .py(px(2.))
                    .on_key_down(cx.listener(|v, ev: &KeyDownEvent, _, cx| {
                        if ev.keystroke.key == "escape" {
                            v.rename_group_id = None;
                            cx.notify();
                        }
                    }))
                    .child(
                        Input::new(&self.rename_group_input)
                            .id("notes-group-rename-input")
                            .w(px(112.))
                            .xsmall(),
                    )
                    .child(
                        primary_btn("notes-group-rename-save")
                            .xsmall()
                            .label("保存")
                            .on_click(cx.listener(|v, _, _, cx| v.save_rename_group(cx))),
                    )
                    .child(
                        Button::new("notes-group-rename-cancel")
                            .secondary()
                            .xsmall()
                            .label("取消")
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.rename_group_id = None;
                                cx.notify();
                            })),
                    );
                group_bar = group_bar.child(rename_wrap);
                continue;
            }
            let active = self.group_filter == g.id;
            let fg = tab_fg(active);
            let gid_click = g.id.clone();
            let gid_rename = g.id.clone();
            let gname_rename = g.name.clone();
            let gid_del = g.id.clone();
            let gname_del = g.name.clone();
            let truncated: String = if g.name.chars().count() > 8 {
                format!("{}…", g.name.chars().take(8).collect::<String>())
            } else {
                g.name.clone()
            };
            let tab = tab_shell(ElementId::Name(format!("notes-group-{}", i).into()), active)
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("notes-group-main-{}", i).into()))
                        .items_center()
                        .gap(px(5.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.group_filter = gid_click.clone();
                            cx.notify();
                        }))
                        .child(Label::new("📁").text_size(px(12.)).text_color(fg))
                        .child(Label::new(truncated).text_size(px(12.)).text_color(fg))
                        .child(tab_count_pill(group_note_count(&notes_all, &g.id), active)),
                )
                .child(
                    tiny_icon_btn(ElementId::Name(format!("notes-group-rename-{}", i).into()))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.start_rename_group(gid_rename.clone(), gname_rename.clone(), cx);
                        }))
                        .child(
                            svg_icon(ICON_PENCIL, 10., fg),
                        ),
                )
                .child(
                    tiny_icon_btn(ElementId::Name(format!("notes-group-delete-{}", i).into()))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.confirm_delete_group(gid_del.clone(), gname_del.clone(), cx);
                        }))
                        .child(
                            svg_icon(ICON_TRASH, 10., fg),
                        ),
                );
            group_bar = group_bar.child(tab);
        }

        if self.creating_group {
            let create_name = self.group_name_input.read(cx).value().to_string();
            let create_disabled = create_name.trim().is_empty();
            let create_wrap = h_flex()
                .id("notes-group-create-row")
                .items_center()
                .gap(px(4.))
                .rounded(px(9999.))
                .bg(color(active_theme().base_200))
                .border_1()
                .border_color(primary_c())
                .pl(px(8.))
                .pr(px(4.))
                .py(px(2.))
                .on_key_down(cx.listener(|v, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        v.creating_group = false;
                        cx.notify();
                    }
                }))
                .child(
                    Input::new(&self.group_name_input)
                        .id("notes-group-create-input")
                        .w(px(112.))
                        .xsmall(),
                )
                .child(
                    primary_btn("notes-group-create-save")
                        .xsmall()
                        .label("创建")
                        .disabled(create_disabled)
                        .on_click(cx.listener(|v, _, _, cx| v.save_create_group(cx))),
                )
                .child(
                    Button::new("notes-group-create-cancel")
                        .secondary()
                        .xsmall()
                        .label("取消")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.creating_group = false;
                            cx.notify();
                        })),
                );
            group_bar = group_bar.child(create_wrap);
        } else {
            group_bar = group_bar.child(
                tab_shell("notes-group-new", false)
                    .on_click(cx.listener(|v, _, _, cx| v.open_create_group(cx)))
                    .child(
                        svg_icon(ICON_FOLDER_PLUS, 12., muted_c()),
                    )
                    .child(
                        Label::new("新建分组")
                            .text_size(px(12.))
                            .text_color(muted_c()),
                    ),
            );
        }
        group_bar = group_bar.child(div().flex_1());

        /* ── 左侧笔记列表 ── */
        let mut list = v_flex()
            .id("notes-list")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scrollbar()
            .p(px(8.))
            .gap(px(6.));

        if visible.is_empty() {
            let empty_text = if loading_now {
                "加载中…"
            } else if !self.error.is_empty() && notes_all.is_empty() {
                "加载失败，请重试"
            } else if !self.query.is_empty() {
                "没有匹配的笔记"
            } else if notes_all.is_empty() {
                "点击「新建笔记」开始记录"
            } else {
                "该分组下暂无笔记"
            };
            let empty_color = if !self.error.is_empty() && notes_all.is_empty() && !loading_now {
                error_fg()
            } else {
                soft_fg(0.5)
            };
            list = list.child(
                v_flex()
                    .id(if loading_now { "notes-loading" } else { "notes-empty" })
                    .items_center()
                    .justify_center()
                    .w_full()
                    .py(px(64.))
                    .gap(px(8.))
                    .child(
                        Icon::new(IconName::File)
                            .size(px(36.))
                            .text_color(soft_fg(0.35)),
                    )
                    .child(
                        Label::new(empty_text)
                            .text_size(px(12.))
                            .text_color(empty_color)
                            .id(if loading_now { "notes-loading-text" } else { "notes-empty-text" }),
                    ),
            );
        } else {
            for (i, n) in visible.iter().enumerate() {
                let is_sel = self.selected_id.as_deref() == Some(n.id.as_str());
                let nid_select = n.id.clone();
                let nid_del = n.id.clone();
                let title_del = n.title.clone();
                let preview = note_preview(&n.content);
                let date = format_note_date(&n.updated_at);
                let title = if n.title.is_empty() {
                    "无标题".to_string()
                } else {
                    n.title.clone()
                };
                let border = if is_sel {
                    tinted(active_theme().primary, 0.6)
                } else {
                    tinted(base_content_hex, 0.10)
                };
                let bg = if is_sel {
                    tinted(active_theme().primary, 0.05)
                } else {
                    card_bg()
                };
                let card = v_flex()
                    .id(ElementId::Name(format!("notes-row-{}", i).into()))
                    .w_full()
                    .h(px(78.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .cursor_pointer()
                    .hover(|s| s.border_color(tinted(active_theme().primary, 0.4)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.select_note(nid_select.clone(), cx);
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .items_center()
                                    .gap(px(6.))
                                    .when(n.pinned, |p| {
                                        p.child(
                                            Icon::new(IconName::Star)
                                                .size(px(11.))
                                                .text_color(star_c()),
                                        )
                                    })
                                    .child(
                                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                            Label::new(title)
                                                .text_size(px(13.))
                                                .text_color(text_c())
                                                .id(ElementId::Name(format!("notes-title-{}", i).into())),
                                        ),
                                    )
                                    .child(
                                        Label::new(date)
                                            .text_size(px(10.))
                                            .text_color(soft_fg(0.4))
                                            .id(ElementId::Name(format!("notes-date-{}", i).into())),
                                    ),
                            )
                            .child(
                                tiny_icon_btn(ElementId::Name(format!("notes-card-del-{}", i).into()))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        cx.stop_propagation();
                                        v.confirm_delete_note(
                                            nid_del.clone(),
                                            title_del.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(
                                        svg_icon(ICON_TRASH, 11., soft_fg(0.4)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .max_h(px(30.))
                            .overflow_hidden()
                            .child(
                                Label::new(preview)
                                    .text_size(px(11.))
                                    .text_color(soft_fg(0.5))
                                    .id(ElementId::Name(format!("notes-preview-{}", i).into())),
                            ),
                    );
                list = list.child(card);
            }
        }

        let aside = v_flex()
            .id("notes-aside")
            .w(px(288.))
            .min_w(px(220.))
            .max_w(px(320.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(tinted(base_content_hex, 0.10))
            .bg(card_bg())
            .child(list);

        /* ── 右侧编辑区 ── */
        let mut main = v_flex()
            .id("notes-main")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .bg(card_bg());

        if let Some(sel) = selected {
            let pinned = sel.pinned;
            let group_name = {
                let gid = sel.group_id.clone();
                if gid.is_empty() {
                    String::new()
                } else {
                    groups
                        .iter()
                        .find(|g| g.id == gid)
                        .map(|g| g.name.clone())
                        .unwrap_or_default()
                }
            };
            let group_label = if group_name.is_empty() {
                "未分组".to_string()
            } else {
                group_name
            };

            /* 工具栏 */
            let mut toolbar = h_flex()
                .id("notes-toolbar")
                .flex_shrink_0()
                .w_full()
                .items_center()
                .gap(px(2.))
                .px(px(12.))
                .py(px(6.))
                .flex_wrap()
                .border_b_1()
                .border_color(tinted(base_content_hex, 0.10));

            if !self.show_raw_md {
                toolbar = toolbar
                    .child(
                        toolbar_btn("notes-fmt-bold")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::Bold, window, cx)
                            }))
                            .child(
                                Label::new("B")
                                    .text_size(px(12.))
                                    .font_bold()
                                    .text_color(text_c()),
                            ),
                    )
                    .child(
                        toolbar_btn("notes-fmt-italic")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::Italic, window, cx)
                            }))
                            .child(Label::new("I").text_size(px(12.)).text_color(text_c())),
                    )
                    .child(
                        toolbar_btn("notes-fmt-underline")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::Underline, window, cx)
                            }))
                            .child(Label::new("U").text_size(px(12.)).text_color(text_c())),
                    )
                    .child(
                        toolbar_btn("notes-fmt-strike")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::Strike, window, cx)
                            }))
                            .child(Label::new("S").text_size(px(12.)).text_color(text_c())),
                    )
                    .child(toolbar_divider())
                    .child(
                        toolbar_btn("notes-fmt-h1")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::H1, window, cx)
                            }))
                            .child(
                                Label::new("H1")
                                    .text_size(px(11.))
                                    .font_semibold()
                                    .text_color(text_c()),
                            ),
                    )
                    .child(
                        toolbar_btn("notes-fmt-h2")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::H2, window, cx)
                            }))
                            .child(
                                Label::new("H2")
                                    .text_size(px(11.))
                                    .font_semibold()
                                    .text_color(text_c()),
                            ),
                    )
                    .child(
                        toolbar_btn("notes-fmt-h3")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::H3, window, cx)
                            }))
                            .child(
                                Label::new("H3")
                                    .text_size(px(11.))
                                    .font_semibold()
                                    .text_color(text_c()),
                            ),
                    )
                    .child(toolbar_divider())
                    .child(
                        toolbar_btn("notes-fmt-ul")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::BulletList, window, cx)
                            }))
                            .child(svg_icon(ICON_LIST, 13., text_c())),
                    )
                    .child(
                        toolbar_btn("notes-fmt-ol")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::OrderedList, window, cx)
                            }))
                            .child(
                                svg_icon(ICON_LIST_ORDERED, 13., text_c()),
                            ),
                    )
                    .child(
                        toolbar_btn("notes-fmt-quote")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::Quote, window, cx)
                            }))
                            .child(
                                Label::new("❝")
                                    .text_size(px(13.))
                                    .text_color(text_c()),
                            ),
                    )
                    .child(
                        toolbar_btn("notes-fmt-code")
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.apply_format(MdCmd::CodeBlock, window, cx)
                            }))
                            .child(svg_icon(ICON_CODE, 13., text_c())),
                    )
                    .child(
                        toolbar_btn("notes-fmt-link")
                            .on_click(cx.listener(|v, _, _, cx| v.open_link_input(cx)))
                            .child(svg_icon(ICON_LINK, 13., text_c())),
                    )
                    .child(toolbar_divider())
                    .child(
                        toolbar_btn("notes-fmt-undo")
                            .on_click(cx.listener(|v, _, window, cx| v.undo(window, cx)))
                            .child(Icon::new(IconName::Undo2).size(px(13.)).text_color(text_c())),
                    )
                    .child(
                        toolbar_btn("notes-fmt-redo")
                            .on_click(cx.listener(|v, _, window, cx| v.redo(window, cx)))
                            .child(Icon::new(IconName::Redo2).size(px(13.)).text_color(text_c())),
                    );

                // 分割线后接 flex-1 占位，再接右侧控制区
            }

            toolbar = toolbar.child(div().flex_1()).child(toolbar_divider());

            // 源码 / 富文本切换
            let toggle_fg = if self.show_raw_md {
                accent_fg_c()
            } else {
                text_c()
            };
            toolbar = toolbar.child(
                toolbar_btn("notes-toggle-raw")
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_raw_md(cx)))
                    .child(
                        if self.show_raw_md {
                            Icon::new(IconName::Eye).size(px(13.)).text_color(toggle_fg).into_any_element()
                        } else {
                            svg_icon(ICON_CODE, 13., toggle_fg).into_any_element()
                        },
                    )
                    .child(
                        Label::new(if self.show_raw_md { "富文本" } else { "源码" })
                            .text_size(px(12.))
                            .text_color(toggle_fg),
                    ),
            )
            .child(toolbar_divider());

            // 置顶
            toolbar = toolbar.child(
                toolbar_btn("notes-pin")
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_pin(cx)))
                    .child(
                        Icon::new(IconName::Star)
                            .size(px(13.))
                            .text_color(if pinned { star_c() } else { text_c() }),
                    ),
            );

            // 移动分组（标准 Dropdown，按分组名选择）
            toolbar = toolbar.child(
                div()
                    .id("notes-move-group-wrap")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        Icon::new(IconName::Folder)
                            .size(px(13.))
                            .text_color(muted_c()),
                    )
                    .child(
                        div()
                            .w(px(100.))
                            .child(self.move_group.element("notes-move-group", 100.)),
                    ),
            );

            toolbar = toolbar.child(
                toolbar_btn("notes-delete")
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.confirm_delete_note(sel.id.clone(), sel.title.clone(), cx);
                    }))
                    .child(svg_icon(ICON_TRASH, 13., text_c())),
            );

            main = main.child(toolbar);

            // 链接输入条
            if self.link_input_visible && !self.show_raw_md {
                let link_empty = self.link_input.read(cx).value().trim().is_empty();
                let link_bar = h_flex()
                    .id("notes-link-bar")
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .gap(px(8.))
                    .px(px(20.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(tinted(base_content_hex, 0.10))
                    .bg(tinted(base_content_hex, 0.04))
                    .on_key_down(cx.listener(|v, ev: &KeyDownEvent, _, cx| {
                        if ev.keystroke.key == "escape" {
                            v.link_input_visible = false;
                            cx.notify();
                        }
                    }))
                    .child(
                        svg_icon(ICON_LINK, 12., muted_c()),
                    )
                    .child(
                        Input::new(&self.link_input)
                            .id("notes-link-input")
                            .flex_1()
                            .xsmall(),
                    )
                    .child(
                        primary_btn("notes-link-apply")
                            .xsmall()
                            .label("插入")
                            .disabled(link_empty)
                            .on_click(cx.listener(|v, _, window, cx| v.apply_link(window, cx))),
                    );
                main = main.child(link_bar);
            }

            // 标题
            main = main.child(
                div()
                    .id("notes-title-row")
                    .flex_shrink_0()
                    .w_full()
                    .px(px(20.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .text_size(px(20.))
                    .font_bold()
                    .child(
                        Input::new(&self.editor_title)
                            .id("notes-editor-title")
                            .w_full()
                            .bordered(false)
                            .focus_bordered(false)
                            .appearance(false),
                    ),
            );

            // 正文：富文本预览 / Markdown 源码
            if self.show_raw_md {
                main = main.child(
                    div()
                        .id("notes-source-editor")
                        .flex_1()
                        .min_h(px(0.))
                        .w_full()
                        .px(px(20.))
                        .py(px(12.))
                        .text_size(px(14.))
                        .child(
                            Textarea::new(&self.editor_content)
                                .w_full()
                                .h_full()
                                .bordered(false)
                                .appearance(false),
                        ),
                );
            } else {
                let content = self.editor_content.read(cx).value().to_string();
                let mut rich = v_flex()
                    .id("notes-rich-editor")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .px(px(20.))
                    .pt(px(8.))
                    .pb(px(32.))
                    .gap(px(2.))
                    .cursor_pointer()
                    .on_click(cx.listener(|v, _, _, cx| {
                        if !v.show_raw_md {
                            v.show_raw_md = true;
                            v.link_input_visible = false;
                            v.pending_focus_editor = true;
                            cx.notify();
                        }
                    }))
                    .overflow_y_scrollbar();
                if content.trim().is_empty() {
                    rich = rich.child(
                        Label::new("开始记录...")
                            .text_size(px(14.))
                            .text_color(soft_fg(0.4))
                            .id("notes-rich-placeholder"),
                    );
                } else {
                    for (i, block) in parse_md_blocks(&content).into_iter().enumerate() {
                        let el: AnyElement = match block {
                            MdBlock::H1(t) => div()
                                .mt(px(18.))
                                .mb(px(10.))
                                .pb(px(6.))
                                .border_b_1()
                                .border_color(tinted(base_content_hex, 0.10))
                                .child(
                                    Label::new(t)
                                        .text_size(px(24.))
                                        .font_bold()
                                        .text_color(text_c()),
                                )
                                .into_any_element(),
                            MdBlock::H2(t) => div()
                                .mt(px(16.))
                                .mb(px(8.))
                                .child(
                                    Label::new(t)
                                        .text_size(px(20.))
                                        .font_semibold()
                                        .text_color(text_c()),
                                )
                                .into_any_element(),
                            MdBlock::H3(t) => div()
                                .mt(px(14.))
                                .mb(px(6.))
                                .child(
                                    Label::new(t)
                                        .text_size(px(17.))
                                        .font_semibold()
                                        .text_color(text_c()),
                                )
                                .into_any_element(),
                            MdBlock::Bullet(t) => h_flex()
                                .pl(px(24.))
                                .my(px(4.))
                                .gap(px(6.))
                                .child(
                                    Label::new("•")
                                        .text_size(px(14.))
                                        .text_color(text_c()),
                                )
                                .child(
                                    Label::new(t)
                                        .text_size(px(14.))
                                        .text_color(text_c()),
                                )
                                .into_any_element(),
                            MdBlock::Ordered(t) => div()
                                .pl(px(24.))
                                .my(px(4.))
                                .child(
                                    Label::new(t)
                                        .text_size(px(14.))
                                        .text_color(text_c()),
                                )
                                .into_any_element(),
                            MdBlock::Quote(t) => div()
                                .my(px(12.))
                                .pl(px(14.))
                                .border_l_3()
                                .border_color(primary_c())
                                .child(
                                    Label::new(t)
                                        .text_size(px(14.))
                                        .text_color(soft_fg(0.65)),
                                )
                                .into_any_element(),
                            MdBlock::Code(lines) => v_flex()
                                .my(px(12.))
                                .p(px(14.))
                                .rounded(px(8.))
                                .bg(color(active_theme().base_200))
                                .gap(px(0.))
                                .children(lines.into_iter().map(|l| {
                                    Label::new(l)
                                        .text_size(px(13.))
                                        .text_color(text_c())
                                }))
                                .into_any_element(),
                            MdBlock::Text(t) => {
                                if t.trim().is_empty() {
                                    div().h(px(8.)).into_any_element()
                                } else {
                                    div()
                                        .my(px(8.))
                                        .child(
                                            Label::new(t)
                                                .text_size(px(14.))
                                                .text_color(text_c()),
                                        )
                                        .into_any_element()
                                }
                            }
                        };
                        rich = rich.child(
                            div()
                                .id(ElementId::Name(format!("notes-md-{}", i).into()))
                                .w_full()
                                .child(el),
                        );
                    }
                }
                main = main.child(rich);
            }
        } else {
            // 未选中任何笔记时的空态（对齐原版）
            main = main.child(
                v_flex()
                    .id("notes-editor-empty")
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(64.))
                            .h(px(64.))
                            .rounded(px(16.))
                            .bg(color(active_theme().base_200))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::File)
                                    .size(px(28.))
                                    .text_color(soft_fg(0.4)),
                            ),
                    )
                    .child(
                        Label::new(if loading_now { "正在加载笔记…" } else { "选择左侧笔记开始编辑，或点击「新建笔记」" })
                            .text_size(px(14.))
                            .text_color(muted_c())
                            .id("notes-editor-hint"),
                    ),
            );
        }

        /* ── 删除确认弹窗 ── */
        let delete_modal: Option<AnyElement> = self.delete_target.clone().map(|target| {
            let (title, message) = match &target {
                DeleteTarget::Note { title, .. } => (
                    "删除笔记".to_string(),
                    format!(
                        "确定要删除「{}」吗？此操作不可撤销。",
                        if title.is_empty() { "无标题" } else { title }
                    ),
                ),
                DeleteTarget::Group { name, .. } => (
                    "删除分组".to_string(),
                    format!(
                        "确定要删除分组「{}」吗？分组内的笔记不会被删除，将变为未分组。",
                        name
                    ),
                ),
            };
            let modal = div()
                .id("notes-delete-modal")
                .flex()
                .flex_col()
                .w(px(384.))
                .rounded(px(16.))
                .p(px(20.))
                .gap(px(8.))
                .bg(card_bg())
                .border_1()
                .border_color(border_c())
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .size(px(15.))
                                .text_color(error_fg()),
                        )
                        .child(
                            Label::new(title)
                                .text_size(px(18.))
                                .font_bold()
                                .text_color(text_c())
                                .id("notes-delete-title"),
                        ),
                )
                .child(
                    Label::new(message)
                        .text_size(px(14.))
                        .text_color(soft_fg(0.65))
                        .id("notes-delete-message"),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap(px(8.))
                        .mt(px(8.))
                        .child(
                            Button::new("notes-delete-cancel")
                                .secondary()
                                .label("取消")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.delete_target = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            danger_btn("notes-delete-confirm-btn")
                                .label("删除")
                                .on_click(cx.listener(|v, _, _, cx| v.execute_delete(cx))),
                        ),
                );
            notes_modal_overlay("notes-delete-overlay", modal).into_any_element()
        });

        let page = v_flex()
            .id("notes-page-inner")
            .size_full()
            .overflow_hidden()
            .bg(page_bg())
            .child(header)
            .when(!self.error.is_empty(), |p| {
                p.child(
                    h_flex()
                        .id("notes-error-banner")
                        .w_full()
                        .flex_shrink_0()
                        .px(px(16.))
                        .py(px(6.))
                        .bg(tinted(active_theme().error, 0.10))
                        .border_b_1()
                        .border_color(tinted(active_theme().error, 0.25))
                        .child(
                            Label::new(self.error.clone())
                                .text_size(px(12.))
                                .text_color(error_fg())
                                .id("notes-error"),
                        ),
                )
            })
            .child(group_bar)
            .child(
                h_flex()
                    .id("notes-main-split")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .items_stretch()
                    .child(aside)
                    .child(main),
            );

        let mut root = div()
            .id("notes-page")
            .size_full()
            .relative()
            .bg(page_bg())
            .child(page);
        if let Some(m) = delete_modal {
            root = root.child(m);
        }
        root
    }
}

/* ─────────────────────────── 单元测试 ─────────────────────────── */

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, title: &str, content: &str, group: &str, pinned: bool, updated: &str) -> NoteRow {
        NoteRow {
            id: id.into(),
            title: title.into(),
            content: content.into(),
            group_id: group.into(),
            group_name: String::new(),
            pinned,
            updated_at: updated.into(),
        }
    }

    #[test]
    fn preview_and_date_match_note_manager() {
        assert_eq!(note_preview(""), "空笔记");
        assert_eq!(note_preview("# 标题\n- **加粗** 内容"), "标题 加粗 内容");
        assert_eq!(note_preview("<u>下划线</u> 文本"), "下划线 文本");
        let long = "a".repeat(80);
        let p = note_preview(&long);
        assert_eq!(p.chars().count(), 65);
        assert!(p.ends_with('…'));

        let now = DateTime::parse_from_rfc3339("2026-12-30T12:00:00+08:00").unwrap();
        assert_eq!(format_note_date_at("2026-12-30T11:59:40+08:00", now), "刚刚");
        assert_eq!(format_note_date_at("2026-12-30T11:55:00+08:00", now), "5 分钟前");
        assert_eq!(format_note_date_at("2026-12-30T09:00:00+08:00", now), "3 小时前");
        assert_eq!(format_note_date_at("2026-12-28T12:00:00+08:00", now), "2 天前");
        assert_eq!(format_note_date_at("2026-12-01T12:00:00+08:00", now), "12月1日");
        assert_eq!(format_note_date_at("", now), "");
    }

    #[test]
    fn filter_sort_group_and_search() {
        let notes = vec![
            note("a", "旧未分组", "alpha", "", false, "2026-12-01T00:00:00Z"),
            note("b", "置顶笔记", "beta", "g1", true, "2026-12-02T00:00:00Z"),
            note("c", "最新笔记", "Gamma 内容", "g1", false, "2026-12-03T00:00:00Z"),
        ];
        assert_eq!(filtered_sorted_notes(&notes, "all", "").iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["b", "c", "a"]);
        assert_eq!(filtered_sorted_notes(&notes, "__ungrouped__", "").iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["a"]);
        assert_eq!(filtered_sorted_notes(&notes, "g1", "").iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["b", "c"]);
        assert_eq!(filtered_sorted_notes(&notes, "all", "gamma").iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["c"]);
        assert_eq!(group_note_count(&notes, "g1"), 2);
        assert_eq!(group_note_count(&notes, "missing"), 0);
    }

    #[test]
    fn markdown_format_commands() {
        let (out, range) = apply_md_cmd("hello world", 0, 5, MdCmd::Bold, None);
        assert_eq!(out, "**hello** world");
        assert_eq!(&out[range], "hello");

        let (out, _) = apply_md_cmd("abc", 1, 1, MdCmd::Italic, None);
        assert_eq!(out, "a**bc");
        let (out, _) = apply_md_cmd("abc", 0, 0, MdCmd::Strike, None);
        assert_eq!(out, "~~~~abc");

        let (out, _) = apply_md_cmd("title\nbody", 0, 0, MdCmd::H2, None);
        assert_eq!(out, "## title\nbody");
        let (out, _) = apply_md_cmd("## title", 0, 0, MdCmd::H1, None);
        assert_eq!(out, "# title");

        let (out, _) = apply_md_cmd("a\nb", 0, 3, MdCmd::BulletList, None);
        assert_eq!(out, "- a\n- b");
        let (out, _) = apply_md_cmd("a\nb", 0, 3, MdCmd::OrderedList, None);
        assert_eq!(out, "1. a\n2. b");
        let (out, _) = apply_md_cmd("a\nb", 0, 3, MdCmd::Quote, None);
        assert_eq!(out, "> a\n> b");

        let (out, _) = apply_md_cmd("", 0, 0, MdCmd::CodeBlock, None);
        assert_eq!(out, "```\ncode\n```\n");
        let (out, _) = apply_md_cmd("abc", 0, 0, MdCmd::CodeBlock, None);
        assert_eq!(out, "```\ncode\n```\nabc");

        let (out, range) = apply_md_cmd("click me", 0, 5, MdCmd::Link, Some("https://a.test"));
        assert_eq!(out, "[click](https://a.test) me");
        assert_eq!(&out[range], "click");
        let (out, range) = apply_md_cmd("x", 1, 1, MdCmd::Link, Some("https://a.test"));
        assert_eq!(out, "x[](https://a.test)");
        assert_eq!(range.start, 2);
    }

    #[test]
    fn markdown_preview_parser() {
        let blocks = parse_md_blocks("# H1\n\n## H2\n### H3\n- item\n1. first\n> quote\n```\ncode line\n```\n**bold** [link](https://x.test)");
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::H1(t) if t == "H1")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::H2(t) if t == "H2")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::H3(t) if t == "H3")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Bullet(t) if t == "item")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Ordered(t) if t == "1. first")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Quote(t) if t == "quote")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Code(lines) if lines == &vec!["code line".to_string()])));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Text(t) if t.contains("bold link"))));
    }

    #[test]
    fn inline_markdown_strips_italic_underline_and_keeps_snake_case() {
        assert_eq!(
            strip_inline_markdown("*italic* and **bold** and <u>under</u>"),
            "italic and bold and under"
        );
        assert_eq!(
            strip_inline_markdown("_em_ snake_case ~~strike~~ `code`"),
            "em snake_case strike code"
        );
        assert_eq!(
            strip_inline_markdown("[label](https://x.test)"),
            "label"
        );
        assert_eq!(
            strip_inline_markdown("before [](https://a.test) after"),
            "before https://a.test after"
        );
    }

    #[tokio::test]
    async fn notes_and_groups_crud_persist_on_isolated_db() {
        use supertool_core::db::Database;
        use supertool_core::logic::CoreService;
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "lite-notes-crud-{}-{}",
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());

        // 分组 CRUD
        let g = core.add_note_group(json!({"name": "工作", "icon": "📁"})).await.unwrap();
        let gid = g["id"].as_str().unwrap().to_string();
        let groups = core.get_all_note_groups().await.unwrap();
        assert_eq!(groups.as_array().unwrap().len(), 1);
        assert_eq!(groups[0]["name"], "工作");
        core.update_note_group(&gid, json!({"name": "工作2"})).await.unwrap();
        assert_eq!(core.get_all_note_groups().await.unwrap()[0]["name"], "工作2");

        // 笔记新建（自动新建空标题空正文，与原版 createNewNote 一致）+ 落库查询
        let created = core.add_note(json!({"title": "", "content": "", "pinned": false, "groupId": gid})).await.unwrap();
        let nid = created["id"].as_str().unwrap().to_string();
        assert_eq!(created["groupId"], gid);
        assert_eq!(created["groupName"], "工作2");
        assert_eq!(created["pinned"], false);

        // 编辑标题/内容 + 置顶，按原版防抖保存路径 update_note 落库
        let updated = core.update_note(&nid, json!({"title": "会议纪要", "content": "# 要点\n- A"})).await.unwrap();
        assert_eq!(updated["title"], "会议纪要");
        assert_eq!(updated["content"], "# 要点\n- A");
        let pinned = core.update_note(&nid, json!({"pinned": true})).await.unwrap();
        assert_eq!(pinned["pinned"], true);
        let listed = core.get_all_notes(None, None).await.unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["groupName"], "工作2");
        assert_eq!(filtered_sorted_notes(&[NoteRow::from_value(&listed[0])], "all", "会议").len(), 1);

        // 删除分组：原版语义为组内笔记转未分组（core 不级联，由页面逐条 update groupId=null）
        core.delete_note_group(&gid).await.unwrap();
        core.update_note(&nid, json!({"groupId": null})).await.unwrap();
        assert_eq!(core.get_all_note_groups().await.unwrap().as_array().unwrap().len(), 0);
        let after = core.get_all_notes(None, None).await.unwrap();
        assert!(after[0]["groupId"].is_null());
        assert!(NoteRow::from_value(&after[0]).group_id.is_empty());

        // 删除笔记
        core.delete_note(&nid).await.unwrap();
        assert_eq!(core.get_all_notes(None, None).await.unwrap().as_array().unwrap().len(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
