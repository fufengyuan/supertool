//! 日志聚合页：对齐 `src/views/logs/LogAggregator.vue`。
//! 左 220px 分组预设栏 + 输出区（模式切换栏 / 搜索条件行 / 状态条 / 日志行），
//! 新增/编辑预设与删除确认为居中模态弹窗（含服务器分组勾选树、标准下拉）；
//! 流式与搜索均走 core 真实接口（`logs_start_stream_core` / `log_search_core`），
//! 无 mock 日志、无本地演示流按钮。

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::ui_style::{card, chip_btn, color, danger_btn, modal_overlay, primary_btn, secondary_btn, tinted};
use super::w4_state::{LogLevel, highlight_ranges, parse_log_level};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Sizable, VirtualListScrollHandle, h_flex, label::Label, scroll::ScrollableElement, v_flex, v_virtual_list};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, AppContext, Context, ElementId, FontStyle, HighlightStyle, IntoElement, Pixels, Render, ScrollStrategy, SharedString, Size, StrikethroughStyle, StyledText, TextRun, UnderlineStyle, Window, div, px, relative, rems, size};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use regex::{Regex, RegexBuilder};

// ======================= 原版字段与下拉选项 =======================

/// 日志类型：value 与原版/core 契约一致（file/journalctl/docker/custom），label 中文。
pub const LOG_TYPE_OPTIONS: [(&str, &str); 4] = [
    ("file", "文件 (tail)"),
    ("journalctl", "Journalctl"),
    ("docker", "Docker"),
    ("custom", "自定义"),
];

pub fn log_type_description(value: &str) -> &'static str {
    match value {
        "journalctl" => "Journalctl：按 systemd 服务单元实时跟踪 journalctl -u 输出",
        "docker" => "Docker：按容器名跟踪 docker logs --tail 输出",
        "custom" => "自定义：直接在服务器上执行填写的 Shell 命令",
        _ => "文件 (tail)：实时 tail -n 行数 -f 跟踪一个或多个日志文件路径",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPreset {
    pub id: String,
    pub name: String,
    pub group: String,
    pub server_ids: Vec<String>,
    pub log_path: String,
    pub log_type: String,
    pub max_lines: usize,
    pub keywords: Vec<String>,
}

impl LogPreset {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let group = {
            let g = s("presetGroup");
            if g.trim().is_empty() { "未分组".into() } else { g }
        };
        let server_ids = parse_id_array(v.get("serverIds"));
        let keywords = parse_string_array(v.get("keywords"));
        let max_lines = v.get("maxLines").and_then(Value::as_i64).filter(|n| *n > 0).map(|n| n as usize).unwrap_or(2000);
        Self {
            id: s("id"), name: s("name"), group, server_ids,
            log_path: s("logPath"),
            log_type: { let t = s("logType"); if t.is_empty() { "file".into() } else { t } },
            max_lines, keywords,
        }
    }

    pub fn keyword_summary(&self) -> String { self.keywords.join(", ") }
}

fn parse_id_array(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(Value::String(s)) => serde_json::from_str::<Vec<String>>(s).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn parse_string_array(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(Value::String(s)) => serde_json::from_str::<Vec<String>>(s).unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerRow { pub id: String, pub name: String, pub host: String, pub port: i64, pub group_id: String }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerGroupRow { pub id: String, pub name: String, pub parent_id: String }

pub fn parse_server_rows(value: &Value) -> Vec<ServerRow> {
    value.as_array().map(|arr| arr.iter().map(|v| ServerRow {
        id: v.get("id").and_then(Value::as_str).unwrap_or("").into(),
        name: v.get("name").and_then(Value::as_str).unwrap_or("").into(),
        host: v.get("host").and_then(Value::as_str).unwrap_or("").into(),
        port: v.get("port").and_then(Value::as_i64).unwrap_or(22),
        group_id: v.get("groupId").and_then(Value::as_str).unwrap_or("").into(),
    }).filter(|s| !s.id.is_empty()).collect()).unwrap_or_default()
}

pub fn parse_server_group_rows(value: &Value) -> Vec<ServerGroupRow> {
    value.as_array().map(|arr| arr.iter().map(|v| ServerGroupRow {
        id: v.get("id").and_then(Value::as_str).unwrap_or("").into(),
        name: v.get("name").and_then(Value::as_str).unwrap_or("").into(),
        parent_id: v.get("parentId").and_then(Value::as_str).unwrap_or("").into(),
    }).filter(|g| !g.id.is_empty()).collect()).unwrap_or_default()
}

/// 预设按分组排序：生产 → 测试 → 预发 → 开发 → 其他 → 未分组（对齐 groupedPresets）。
pub fn group_presets(presets: &[LogPreset]) -> Vec<(String, Vec<LogPreset>)> {
    let mut out: Vec<(String, Vec<LogPreset>)> = Vec::new();
    for p in presets {
        if let Some((_, list)) = out.iter_mut().find(|(g, _)| *g == p.group) { list.push(p.clone()); }
        else { out.push((p.group.clone(), vec![p.clone()])); }
    }
    fn rank(g: &str) -> (usize, String) {
        for (i, key) in ["生产", "测试", "预发", "开发"].iter().enumerate() {
            if g == *key || g.contains(key) { return (i, g.to_string()); }
        }
        if g == "未分组" { return (5, g.to_string()); }
        (4, g.to_string())
    }
    out.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)));
    out
}

pub fn group_style_color(group: &str) -> u32 {
    for (key, hex) in [("生产", 0xf87171u32), ("测试", 0x22c55e), ("预发", 0xf59e0b), ("开发", 0x5fc8f5)] {
        if group.contains(key) { return hex; }
    }
    0x6b7280
}

/// 预设流式命令构造（逐字对齐 LogAggregator.vue buildCommand）。
pub fn build_stream_command(preset: &LogPreset) -> String {
    let paths: Vec<&str> = preset.log_path.split('\n').map(str::trim).filter(|p| !p.is_empty()).collect();
    fn quote_path(p: &str) -> String {
        if let Some(rest) = p.strip_prefix('~') {
            let rest = rest.replace('\'', "'\\''");
            if rest.is_empty() { "$HOME".to_string() } else { format!("$HOME'{}'", rest) }
        } else {
            format!("'{}'", p.replace('\'', "'\\''"))
        }
    }
    let max_lines = preset.max_lines;
    match preset.log_type.as_str() {
        "journalctl" => {
            let units = paths.iter().map(|u| format!("-u {}", quote_path(u))).collect::<Vec<_>>().join(" ");
            format!("journalctl {} -n {} -f --no-pager", units, max_lines)
        }
        "docker" => paths.iter().map(|c| {
            let q = quote_path(c);
            format!("(echo \"=== {} ===\" && docker logs --tail {} -f {} 2>&1)", q, max_lines, q)
        }).collect::<Vec<_>>().join(" & "),
        "custom" => preset.log_path.clone(),
        _ => {
            let q = paths.iter().map(|p| quote_path(p)).collect::<Vec<_>>().join(" ");
            format!("tail -n {} -f {}", max_lines, q)
        }
    }
}

pub fn split_keywords(raw: &str) -> Vec<String> {
    raw.split([',', '，']).map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).collect()
}

pub fn is_real_date(value: &str) -> bool {
    let b = value.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' { return false; }
    if !b.iter().enumerate().all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit()) { return false; }
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

/// 解析搜索日期参数：`date_override` 用于「查这天」直接下钻，避免依赖下一帧才写入 InputState 的值。
fn resolve_search_date(scope: &str, date_override: Option<&str>, input_value: &str) -> Result<Option<String>, ()> {
    if scope != "date" { return Ok(None); }
    let d = match date_override {
        Some(v) => v.trim(),
        None => input_value.trim(),
    };
    if !is_real_date(d) { return Err(()); }
    Ok(Some(d.to_string()))
}

pub fn toggle_id(list: &mut Vec<String>, id: &str) {
    if let Some(pos) = list.iter().position(|x| x == id) { list.remove(pos); }
    else { list.push(id.to_string()); }
}

// ======================= 服务器分组勾选树 =======================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerTreeRow {
    Group { id: String, name: String, depth: usize, count: usize, collapsed: bool },
    Server { id: String, name: String, host: String, port: i64, depth: usize },
}

/// 将服务器/分组展开为可渲染行（对齐 GroupedServerSelector 的展开勾选树）。
pub fn flatten_server_tree(servers: &[ServerRow], groups: &[ServerGroupRow], expanded: &HashSet<String>) -> Vec<ServerTreeRow> {
    fn children_of<'a>(groups: &'a [ServerGroupRow], parent: &str) -> Vec<&'a ServerGroupRow> {
        groups.iter().filter(|g| g.parent_id == parent).collect()
    }
    fn count_subtree(servers: &[ServerRow], groups: &[ServerGroupRow], gid: &str, seen: &mut HashSet<String>) -> usize {
        if !seen.insert(gid.to_string()) { return 0; }
        let own = servers.iter().filter(|s| s.group_id == gid).count();
        let child_count: usize = children_of(groups, gid).iter().map(|g| count_subtree(servers, groups, &g.id, seen)).sum();
        own + child_count
    }
    fn walk(
        gid: &str, name: &str, depth: usize,
        servers: &[ServerRow], groups: &[ServerGroupRow], expanded: &HashSet<String>,
        seen: &mut HashSet<String>, out: &mut Vec<ServerTreeRow>,
    ) {
        if !seen.insert(gid.to_string()) { return; }
        let mut count_seen = HashSet::new();
        let count = count_subtree(servers, groups, gid, &mut count_seen);
        let collapsed = !expanded.contains(gid);
        out.push(ServerTreeRow::Group { id: gid.to_string(), name: name.to_string(), depth, count, collapsed });
        if collapsed { return; }
        for s in servers.iter().filter(|s| s.group_id == gid) {
            out.push(ServerTreeRow::Server { id: s.id.clone(), name: s.name.clone(), host: s.host.clone(), port: s.port, depth: depth + 1 });
        }
        for c in children_of(groups, gid) {
            walk(&c.id, &c.name, depth + 1, servers, groups, expanded, seen, out);
        }
    }
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    let group_ids: HashSet<&str> = groups.iter().map(|g| g.id.as_str()).collect();
    // 未分组服务器（对齐 GroupedServerSelector 顶部未分组区块）
    let ungrouped: Vec<&ServerRow> = servers.iter().filter(|s| s.group_id.is_empty() || !group_ids.contains(s.group_id.as_str())).collect();
    if !ungrouped.is_empty() {
        let key = "__ungrouped__";
        let collapsed = !expanded.contains(key);
        out.push(ServerTreeRow::Group { id: key.into(), name: "未分组".into(), depth: 0, count: ungrouped.len(), collapsed });
        if !collapsed {
            for s in ungrouped {
                out.push(ServerTreeRow::Server { id: s.id.clone(), name: s.name.clone(), host: s.host.clone(), port: s.port, depth: 1 });
            }
        }
    }
    let root_groups: Vec<&ServerGroupRow> = groups.iter().filter(|g| g.parent_id.is_empty() || !group_ids.contains(g.parent_id.as_str())).collect();
    for g in root_groups {
        walk(&g.id, &g.name, 0, servers, groups, expanded, &mut visited, &mut out);
    }
    out
}

// ======================= 查询结果数据 =======================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryMode { Stream, Search }

#[derive(Clone, Debug)]
pub struct LogLine {
    pub server_id: String,
    pub server_name: String,
    pub content: String,
    pub line_num: Option<String>,
    pub is_match: bool,
    pub level: LogLevel,
}

pub fn normalize_level(content: &str) -> LogLevel {
    match parse_log_level(content) {
        LogLevel::All => LogLevel::Info,
        other => other,
    }
}

pub fn parse_search_lines(v: &Value) -> Vec<LogLine> {
    let mut out = Vec::new();
    if let Some(matches) = v.get("matches").and_then(Value::as_array) {
        for m in matches {
            let server_id = m.get("serverId").and_then(Value::as_str).unwrap_or("").to_string();
            let server_name = m.get("serverName").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(lines) = m.get("lines").and_then(Value::as_array) {
                for l in lines {
                    let content = l.get("content").and_then(Value::as_str).unwrap_or("").to_string();
                    let line_num = l.get("lineNum").map(|n| match n {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => String::new(),
                    });
                    out.push(LogLine {
                        server_id: server_id.clone(), server_name: server_name.clone(),
                        level: normalize_level(&content), content, line_num,
                        is_match: l.get("isMatch").and_then(Value::as_bool).unwrap_or(false),
                    });
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryRow { pub date: String, pub matches: usize, pub files: Vec<String> }

pub fn parse_summary_rows(v: &Value) -> Vec<SummaryRow> {
    v.get("byDay").and_then(Value::as_array).map(|arr| arr.iter().map(|d| {
        let files = d.get("files").and_then(Value::as_array).map(|fs| fs.iter().filter_map(|f| {
            let path = f.get("path").and_then(Value::as_str).unwrap_or("");
            let base = path.rsplit('/').next().unwrap_or(path).to_string();
            if base.is_empty() { None } else { Some(base) }
        }).collect()).unwrap_or_default();
        SummaryRow {
            date: d.get("date").and_then(Value::as_str).unwrap_or("").to_string(),
            matches: d.get("matches").and_then(Value::as_u64).unwrap_or(0) as usize,
            files,
        }
    }).collect()).unwrap_or_default()
}

pub fn server_palette_color(server_id: &str) -> u32 {
    const PALETTE: [u32; 8] = [0x4ade80, 0x60a5fa, 0xf472b6, 0xfbbf24, 0xa78bfa, 0x34d399, 0xf87171, 0x38bdf8];
    let sum: u32 = server_id.bytes().fold(0u32, |a, b| a.wrapping_add(b as u32));
    PALETTE[(sum as usize) % PALETTE.len()]
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyledSeg {
    pub text: String,
    pub color: u32,
    pub alpha: f32,
    pub bg: Option<(u32, f32)>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct SpanStyle {
    color: u32,
    alpha: f32,
    bg: Option<(u32, f32)>,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

#[derive(Clone, Debug)]
struct Piece {
    start: usize,
    end: usize,
    style: SpanStyle,
}

const LOG_BASE_DARK: u32 = 0xdce3ec;
const LOG_INFO_DARK: u32 = 0x5fc8f5;
const LOG_WARN_DARK: u32 = 0xfbbf24;
const LOG_ERROR_DARK: u32 = 0xf87171;
const LOG_SUCCESS_DARK: u32 = 0x34d399;
const LOG_PRIMARY_DARK: u32 = 0x60a5fa;
const LOG_SECONDARY_DARK: u32 = 0xa78bfa;

fn plain_style(light: bool) -> SpanStyle {
    SpanStyle {
        color: theme_tone_for(light, LOG_BASE_DARK),
        alpha: 1.0,
        bg: None,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
    }
}

// ======================= 日志着色：对齐原版 src/utils/logFormatter.ts =======================
//
// 原版渲染链路：ANSI 日志 → ansi-to-html（仅 ANSI 配色，不再套 token/关键字）；
// 非 ANSI → 识别 JSON / XML / SQL 载荷（载荷段按各自 token 着色，前缀仍按普通 token 着色），
// 普通 token：时间戳 / 级别 / 线程 / Logger / 键名 / UUID / URL / IP；关键字由 <mark> 覆盖。

static RE_ANSI_DETECT: LazyLock<Regex> = LazyLock::new(|| Regex::new("\x1b\\[[0-9;]*m").unwrap());
static RE_TS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,]\d{1,6})?").unwrap());
static RE_LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:WARNING|TRACE|DEBUG|INFO|WARN|ERROR|FATAL)").unwrap());
static RE_THREAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[A-Za-z][A-Za-z0-9_.-]{1,60}\]").unwrap());
static RE_LOGGER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-z][a-z0-9_$]*(?:\.[A-Za-z0-9_$]+){2,}").unwrap());
static RE_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Z][A-Z0-9_]{1,}:").unwrap());
static RE_UUID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}|[0-9a-fA-F]{32})").unwrap());
static RE_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s"'<>]+"#).unwrap());
static RE_IP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d{1,3}(?:\.\d{1,3}){3}").unwrap());

static RE_JSON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*"(\s*:)?|-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b|\b(?:true|false|null)\b|[\{\}\[\],:]"#).unwrap());
static RE_XML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|</?[A-Za-z][\w:.-]*(?:\s+[\w:.-]+\s*=\s*"[^"]*")*\s*/?>"#).unwrap());
static RE_XML_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^</?([A-Za-z][\w:.-]*)").unwrap());
static RE_XML_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([\w:.-]+)(\s*=\s*)("[^"]*")"#).unwrap());
static RE_SQL_TOKEN: LazyLock<Regex> = LazyLock::new(|| RegexBuilder::new(
    r#"--[^\n]*|/\*[\s\S]*?\*/|'(?:''|[^'])*'|\b\d+(?:\.\d+)?\b|\b(?:SELECT|FROM|WHERE|INSERT|INTO|VALUES|UPDATE|SET|DELETE|JOIN|LEFT|RIGHT|INNER|OUTER|ON|GROUP|BY|ORDER|HAVING|LIMIT|OFFSET|UNION|ALL|DISTINCT|AS|AND|OR|NOT|NULL|IS|IN|LIKE|BETWEEN|EXISTS|CREATE|TABLE|ALTER|DROP|INDEX|PRIMARY|KEY|FOREIGN|REFERENCES|DEFAULT|CASE|WHEN|THEN|ELSE|END|COUNT|SUM|AVG|MIN|MAX|CONCAT|COALESCE|CAST|BEGIN|COMMIT|ROLLBACK|TRANSACTION|TRUNCATE)\b"#
).case_insensitive(true).build().unwrap());
static RE_SQL_START: LazyLock<Regex> = LazyLock::new(|| RegexBuilder::new(
    r"\b(SELECT|INSERT\s+INTO|UPDATE\s+[A-Za-z_]\w*\s+SET|DELETE\s+FROM|CREATE\s+TABLE|ALTER\s+TABLE|DROP\s+TABLE|TRUNCATE\s+TABLE|WITH\s+[A-Za-z_]\w*\s+AS)\b"
).case_insensitive(true).build().unwrap());
static RE_SQL_LOOKS: LazyLock<Regex> = LazyLock::new(|| RegexBuilder::new(
    r"\b(FROM|WHERE|SET|VALUES|JOIN|INTO|UPDATE|SELECT)\b"
).case_insensitive(true).build().unwrap());

fn ascii_word_byte(b: u8) -> bool { b.is_ascii_alphanumeric() || b == b'_' }
fn boundary_before(s: &str, i: usize) -> bool { i == 0 || !ascii_word_byte(s.as_bytes()[i - 1]) }
fn boundary_after(s: &str, i: usize) -> bool { i >= s.len() || !ascii_word_byte(s.as_bytes()[i]) }

#[derive(Clone, Copy, Debug)]
enum TokenKind { Ts, Level, Thread, Logger, Key, Uuid, Url, Ip }

#[derive(Clone, Copy, Debug)]
struct Cand { start: usize, end: usize, prio: u8, kind: TokenKind }

fn token_style(kind: TokenKind, text: &str, light: bool) -> SpanStyle {
    let mut st = plain_style(light);
    match kind {
        TokenKind::Ts => { st.color = theme_tone_for(light, LOG_BASE_DARK); st.alpha = 0.42; }
        TokenKind::Level => {
            match text.to_ascii_uppercase().as_str() {
                "INFO" => { st.color = theme_tone_for(light, LOG_INFO_DARK); st.bold = true; }
                "WARN" | "WARNING" => { st.color = theme_tone_for(light, LOG_WARN_DARK); st.bold = true; }
                "ERROR" | "FATAL" => { st.color = theme_tone_for(light, LOG_ERROR_DARK); st.bold = true; }
                _ => { st.color = theme_tone_for(light, LOG_BASE_DARK); st.alpha = 0.45; st.bold = true; }
            }
        }
        TokenKind::Thread => { st.color = theme_tone_for(light, LOG_SECONDARY_DARK); }
        TokenKind::Logger => { st.color = theme_tone_for(light, LOG_INFO_DARK); st.alpha = 0.85; }
        TokenKind::Key => { st.color = theme_tone_for(light, LOG_WARN_DARK); st.bold = true; }
        TokenKind::Uuid => { st.color = theme_tone_for(light, LOG_BASE_DARK); st.alpha = 0.35; }
        TokenKind::Url => { st.color = theme_tone_for(light, LOG_PRIMARY_DARK); st.underline = true; }
        TokenKind::Ip => { st.color = theme_tone_for(light, LOG_SUCCESS_DARK); }
    }
    st
}

fn style_range(pieces: &mut Vec<Piece>, start: usize, end: usize, f: impl Fn(&mut SpanStyle)) {
    if start >= end { return; }
    let mut out = Vec::with_capacity(pieces.len() + 2);
    for p in pieces.drain(..) {
        if p.end <= start || p.start >= end {
            out.push(p);
            continue;
        }
        if p.start < start {
            out.push(Piece { start: p.start, end: start, style: p.style.clone() });
        }
        let mut mid = p.style.clone();
        f(&mut mid);
        out.push(Piece { start: start.max(p.start), end: end.min(p.end), style: mid });
        if p.end > end {
            out.push(Piece { start: end, end: p.end, style: p.style });
        }
    }
    *pieces = out;
}

fn collect_token_candidates(sub: &str) -> Vec<Cand> {
    let mut cands = Vec::new();
    for m in RE_TS.find_iter(sub) {
        let (s, e) = (m.start(), m.end());
        if boundary_before(sub, s) && boundary_after(sub, e) {
            cands.push(Cand { start: s, end: e, prio: 0, kind: TokenKind::Ts });
        }
    }
    for m in RE_LEVEL.find_iter(sub) {
        let (s, e) = (m.start(), m.end());
        if boundary_before(sub, s) && boundary_after(sub, e) {
            cands.push(Cand { start: s, end: e, prio: 1, kind: TokenKind::Level });
        }
    }
    for m in RE_THREAD.find_iter(sub) {
        cands.push(Cand { start: m.start(), end: m.end(), prio: 2, kind: TokenKind::Thread });
    }
    for m in RE_LOGGER.find_iter(sub) {
        let (s, e) = (m.start(), m.end());
        if boundary_before(sub, s) && boundary_after(sub, e) {
            cands.push(Cand { start: s, end: e, prio: 3, kind: TokenKind::Logger });
        }
    }
    for m in RE_KEY.find_iter(sub) {
        let (s, end_with_colon) = (m.start(), m.end());
        if s < end_with_colon && boundary_before(sub, s) {
            cands.push(Cand { start: s, end: end_with_colon - 1, prio: 4, kind: TokenKind::Key });
        }
    }
    for m in RE_UUID.find_iter(sub) {
        let (s, e) = (m.start(), m.end());
        if boundary_before(sub, s) && boundary_after(sub, e) {
            cands.push(Cand { start: s, end: e, prio: 5, kind: TokenKind::Uuid });
        }
    }
    for m in RE_URL.find_iter(sub) {
        cands.push(Cand { start: m.start(), end: m.end(), prio: 6, kind: TokenKind::Url });
    }
    for m in RE_IP.find_iter(sub) {
        let (s, e) = (m.start(), m.end());
        if boundary_before(sub, s) && boundary_after(sub, e) {
            cands.push(Cand { start: s, end: e, prio: 7, kind: TokenKind::Ip });
        }
    }
    cands
}

fn apply_token_styles(pieces: &mut Vec<Piece>, full: &str, range_start: usize, range_end: usize, light: bool) {
    if range_start >= range_end { return; }
    let sub = &full[range_start..range_end];
    let mut cands = collect_token_candidates(sub);
    // 原版 JS 单正则按位置从左到右扫描：起点最先者优先，同起点按 alternation 顺序（prio）优先。
    cands.sort_by(|a, b| a.start.cmp(&b.start).then(a.prio.cmp(&b.prio)).then(b.end.cmp(&a.end)));
    let mut cursor = 0usize;
    for c in cands {
        if c.start < cursor || c.end <= c.start { continue; }
        let abs_s = range_start + c.start;
        let abs_e = range_start + c.end;
        let text_slice = &full[abs_s..abs_e];
        let style = token_style(c.kind, text_slice, light);
        style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
        cursor = c.end;
    }
}

fn apply_keyword_spans(pieces: &mut Vec<Piece>, full: &str, range_start: usize, range_end: usize, kw: &str, light: bool) {
    if kw.is_empty() || range_start >= range_end { return; }
    let mark = (theme_tone_for(light, LOG_WARN_DARK), 0.38f32);
    let sub = &full[range_start..range_end];
    let mut pos = 0usize;
    while pos <= sub.len() {
        let Some(idx) = sub[pos..].find(kw) else { break; };
        let s = pos + idx;
        let e = s + kw.len();
        if full.is_char_boundary(range_start + s) && full.is_char_boundary(range_start + e) {
            style_range(pieces, range_start + s, range_start + e, |st| st.bg = Some(mark));
        }
        pos = if kw.is_empty() { break; } else { e };
    }
}

fn apply_plain(pieces: &mut Vec<Piece>, full: &str, start: usize, end: usize, kw: &str, light: bool) {
    apply_token_styles(pieces, full, start, end, light);
    if !kw.is_empty() { apply_keyword_spans(pieces, full, start, end, kw, light); }
}

fn split_json(text: &str) -> Option<(usize, usize)> {
    let mut i = 0usize;
    while i < text.len() {
        let ch = text[i..].chars().next()?;
        if ch == '{' || ch == '[' {
            let mut cand = text[i..].trim();
            if cand.ends_with(',') || cand.ends_with(';') {
                cand = &cand[..cand.len() - 1];
            }
            if let Ok(v) = serde_json::from_str::<Value>(cand) {
                if matches!(v, Value::Object(_) | Value::Array(_)) {
                    return Some((i, i + cand.len()));
                }
            }
        }
        i += ch.len_utf8();
    }
    None
}

fn apply_json_payload(pieces: &mut Vec<Piece>, full: &str, start: usize, end: usize, light: bool) {
    if start >= end { return; }
    let sub = &full[start..end];
    for caps in RE_JSON.captures_iter(sub) {
        let m = caps.get(0).unwrap();
        let token = m.as_str();
        let abs_s = start + m.start();
        let abs_e = start + m.end();
        if token.starts_with('"') {
            if caps.get(1).is_some() {
                if let Some(colon_idx) = token.rfind(':') {
                    let key_part = token[..colon_idx].trim_end();
                    let key_end = abs_s + key_part.len();
                    let style = SpanStyle { color: theme_tone_for(light, LOG_PRIMARY_DARK), ..plain_style(light) };
                    style_range(pieces, abs_s, key_end, |st| *st = style.clone());
                    let punct = SpanStyle { color: theme_tone_for(light, LOG_BASE_DARK), alpha: 0.45, ..plain_style(light) };
                    style_range(pieces, abs_s + colon_idx, abs_s + colon_idx + 1, |st| *st = punct.clone());
                } else {
                    let style = SpanStyle { color: theme_tone_for(light, LOG_PRIMARY_DARK), ..plain_style(light) };
                    style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
                }
            } else {
                let style = SpanStyle { color: theme_tone_for(light, LOG_SUCCESS_DARK), ..plain_style(light) };
                style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
            }
        } else if token.starts_with('-') || token.as_bytes().first().map(|b| b.is_ascii_digit()).unwrap_or(false) {
            let style = SpanStyle { color: theme_tone_for(light, LOG_WARN_DARK), ..plain_style(light) };
            style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
        } else if token == "true" || token == "false" || token == "null" {
            let style = SpanStyle { color: theme_tone_for(light, LOG_SECONDARY_DARK), bold: true, ..plain_style(light) };
            style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
        } else if token.chars().all(|c| "{}[],:".contains(c)) {
            let style = SpanStyle { color: theme_tone_for(light, LOG_BASE_DARK), alpha: 0.45, ..plain_style(light) };
            style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
        }
    }
}

fn split_xml(text: &str) -> Option<usize> {
    RE_XML.find(text).map(|m| m.start())
}

fn apply_xml_payload(pieces: &mut Vec<Piece>, full: &str, start: usize, end: usize, light: bool) {
    if start >= end { return; }
    let sub = &full[start..end];
    let punct_style = SpanStyle { color: theme_tone_for(light, LOG_BASE_DARK), alpha: 0.45, ..plain_style(light) };
    let comment_style = SpanStyle { color: theme_tone_for(light, LOG_BASE_DARK), alpha: 0.40, italic: true, ..plain_style(light) };
    let tag_style = SpanStyle { color: theme_tone_for(light, LOG_PRIMARY_DARK), bold: true, ..plain_style(light) };
    let attr_style = SpanStyle { color: theme_tone_for(light, LOG_WARN_DARK), ..plain_style(light) };
    let string_style = SpanStyle { color: theme_tone_for(light, LOG_SUCCESS_DARK), ..plain_style(light) };
    for m in RE_XML.find_iter(sub) {
        let token = m.as_str();
        let abs_s = start + m.start();
        let abs_e = start + m.end();
        if token.starts_with("<!--") || token.starts_with("<![CDATA[") {
            style_range(pieces, abs_s, abs_e, |st| *st = comment_style.clone());
            continue;
        }
        let Some(name_caps) = RE_XML_NAME.captures(token) else { continue; };
        let Some(name_m) = name_caps.get(1) else { continue; };
        let prefix_len = if token.starts_with("</") { 2 } else { 1 };
        style_range(pieces, abs_s, abs_s + prefix_len, |st| *st = punct_style.clone());
        let name_start = abs_s + name_m.start();
        let name_end = abs_s + name_m.end();
        style_range(pieces, name_start, name_end, |st| *st = tag_style.clone());
        let self_close = token.ends_with("/>");
        let suffix_len = if self_close { 2 } else { 1 };
        let attrs_end = token.len().saturating_sub(suffix_len);
        if attrs_end > name_end - abs_s {
            let attr_start = name_m.end();
            let attr_sub = &token[attr_start..attrs_end];
            for a in RE_XML_ATTR.captures_iter(attr_sub) {
                if let (Some(g1), Some(g2), Some(g3)) = (a.get(1), a.get(2), a.get(3)) {
                    let b = abs_s + attr_start;
                    style_range(pieces, b + g1.start(), b + g1.end(), |st| *st = attr_style.clone());
                    style_range(pieces, b + g2.start(), b + g2.end(), |st| *st = punct_style.clone());
                    style_range(pieces, b + g3.start(), b + g3.end(), |st| *st = string_style.clone());
                }
            }
        }
        let suffix_start = abs_s + attrs_end;
        style_range(pieces, suffix_start, abs_e, |st| *st = punct_style.clone());
    }
}

fn split_sql(text: &str) -> Option<usize> {
    let m = RE_SQL_START.find(text)?;
    let idx = m.start();
    let before = text[..idx].trim();
    let rest = &text[idx..];
    if before.is_empty() || RE_SQL_LOOKS.is_match(rest) {
        Some(idx)
    } else {
        None
    }
}

fn apply_sql_payload(pieces: &mut Vec<Piece>, full: &str, start: usize, end: usize, light: bool) {
    if start >= end { return; }
    let sub = &full[start..end];
    let keyword_style = SpanStyle { color: theme_tone_for(light, LOG_PRIMARY_DARK), bold: true, ..plain_style(light) };
    let string_style = SpanStyle { color: theme_tone_for(light, LOG_SUCCESS_DARK), ..plain_style(light) };
    let number_style = SpanStyle { color: theme_tone_for(light, LOG_WARN_DARK), ..plain_style(light) };
    let comment_style = SpanStyle { color: theme_tone_for(light, LOG_BASE_DARK), alpha: 0.40, italic: true, ..plain_style(light) };
    for m in RE_SQL_TOKEN.find_iter(sub) {
        let token = m.as_str();
        let abs_s = start + m.start();
        let abs_e = start + m.end();
        let style = if token.starts_with("--") || token.starts_with("/*") {
            comment_style.clone()
        } else if token.starts_with('\'') {
            string_style.clone()
        } else if token.as_bytes().first().map(|b| b.is_ascii_digit()).unwrap_or(false) {
            number_style.clone()
        } else {
            keyword_style.clone()
        };
        style_range(pieces, abs_s, abs_e, |st| *st = style.clone());
    }
}

// ---------- ANSI 解析（对齐 ansi-to-html：LIGHT_ANSI / DARK_ANSI 16 色 + 256 色 + truecolor） ----------

const LIGHT_ANSI: [u32; 16] = [
    0x475569, 0xdc2626, 0x16a34a, 0xca8a04, 0x2563eb, 0x9333ea, 0x0891b2, 0x334155,
    0x64748b, 0xef4444, 0x22c55e, 0xeab308, 0x3b82f6, 0xa855f7, 0x06b6d4, 0x0f172a,
];
const DARK_ANSI: [u32; 16] = [
    0x94a3b8, 0xf87171, 0x4ade80, 0xfacc15, 0x60a5fa, 0xc084fc, 0x22d3ee, 0xe2e8f0,
    0xcbd5e1, 0xfca5a5, 0x86efac, 0xfde047, 0x93c5fd, 0xd8b4fe, 0x67e8f9, 0xf8fafc,
];

fn ansi_palette_color(idx: usize, light: bool) -> u32 {
    if idx < 16 {
        return if light { LIGHT_ANSI[idx] } else { DARK_ANSI[idx] };
    }
    if idx < 232 {
        let c = idx - 16;
        let r = c / 36;
        let g = (c % 36) / 6;
        let b = c % 6;
        let ch = |v: usize| -> u32 { if v == 0 { 0 } else { (v * 40 + 55) as u32 } };
        return (ch(r) << 16) | (ch(g) << 8) | ch(b);
    }
    let v = ((idx - 232) * 10 + 8) as u32;
    (v << 16) | (v << 8) | v
}

#[derive(Clone)]
struct AnsiState {
    fg: Option<u32>,
    bg: Option<u32>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

impl Default for AnsiState {
    fn default() -> Self {
        Self { fg: None, bg: None, bold: false, dim: false, italic: false, underline: false, strike: false }
    }
}

impl AnsiState {
    fn to_span(&self, light: bool) -> SpanStyle {
        SpanStyle {
            color: self.fg.unwrap_or_else(|| theme_tone_for(light, LOG_BASE_DARK)),
            alpha: if self.dim { 0.6 } else { 1.0 },
            bg: self.bg.map(|c| (c, 1.0)),
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
        }
    }
}

fn apply_sgr(st: &mut AnsiState, params: &str, light: bool) {
    let nums: Vec<i64> = if params.is_empty() {
        vec![0]
    } else {
        params.split(';').map(|p| p.trim().parse::<i64>().unwrap_or(0)).collect()
    };
    let mut k = 0usize;
    while k < nums.len() {
        let code = nums[k];
        match code {
            0 => *st = AnsiState::default(),
            1 => st.bold = true,
            2 => st.dim = true,
            3 => st.italic = true,
            4 => st.underline = true,
            9 => st.strike = true,
            22 => { st.bold = false; st.dim = false; st.italic = false; st.underline = false; }
            23 => st.italic = false,
            24 => st.underline = false,
            29 => st.strike = false,
            38 | 48 => {
                let is_fg = code == 38;
                if k + 1 < nums.len() {
                    match nums[k + 1] {
                        5 if k + 2 < nums.len() => {
                            let idx = nums[k + 2].clamp(0, 255) as usize;
                            let c = ansi_palette_color(idx, light);
                            if is_fg { st.fg = Some(c); } else { st.bg = Some(c); }
                            k += 2;
                        }
                        2 if k + 4 < nums.len() => {
                            let r = nums[k + 2].clamp(0, 255) as u32;
                            let g = nums[k + 3].clamp(0, 255) as u32;
                            let b = nums[k + 4].clamp(0, 255) as u32;
                            let c = (r << 16) | (g << 8) | b;
                            if is_fg { st.fg = Some(c); } else { st.bg = Some(c); }
                            k += 4;
                        }
                        _ => {}
                    }
                }
            }
            30..=37 => st.fg = Some(ansi_palette_color((code - 30) as usize, light)),
            39 => st.fg = None,
            40..=47 => st.bg = Some(ansi_palette_color((code - 40) as usize, light)),
            49 => st.bg = None,
            90..=97 => st.fg = Some(ansi_palette_color((8 + code - 90) as usize, light)),
            100..=107 => st.bg = Some(ansi_palette_color((8 + code - 100) as usize, light)),
            _ => {}
        }
        k += 1;
    }
}

fn parse_escape(text: &str, i: usize) -> Option<(usize, &str, char)> {
    let b = text.as_bytes();
    if b.get(i) != Some(&0x1b) { return None; }
    match b.get(i + 1).copied() {
        Some(b'[') => {
            let mut j = i + 2;
            while j < b.len() {
                let c = b[j];
                if (0x30..=0x3f).contains(&c) || (0x20..=0x2f).contains(&c) {
                    j += 1;
                } else {
                    break;
                }
            }
            if j < b.len() && (0x40..=0x7e).contains(&b[j]) {
                Some((j + 1, &text[i + 2..j], b[j] as char))
            } else {
                None
            }
        }
        Some(b']') => {
            let mut j = i + 2;
            while j < b.len() {
                if b[j] == 0x07 { return Some((j + 1, "", '\0')); }
                if b[j] == 0x1b && b.get(j + 1) == Some(&b'\\') { return Some((j + 2, "", '\0')); }
                j += 1;
            }
            Some((b.len(), "", '\0'))
        }
        Some(c) if c.is_ascii() => Some((i + 2, "", '\u{0}')),
        _ => None,
    }
}

fn parse_ansi(text: &str, light: bool) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut st = AnsiState::default();
    let mut run_start = 0usize;
    let mut i = 0usize;
    while i < text.len() {
        if text.as_bytes()[i] == 0x1b {
            if let Some((end, params, final_ch)) = parse_escape(text, i) {
                if run_start < i {
                    pieces.push(Piece { start: run_start, end: i, style: st.to_span(light) });
                }
                if final_ch == 'm' {
                    apply_sgr(&mut st, params, light);
                }
                i = end;
                run_start = end;
                continue;
            }
        }
        let ch_len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        i += ch_len;
    }
    if run_start < text.len() {
        pieces.push(Piece { start: run_start, end: text.len(), style: st.to_span(light) });
    }
    pieces
}

fn pieces_to_segments(pieces: Vec<Piece>, full: &str) -> Vec<StyledSeg> {
    let mut out: Vec<StyledSeg> = Vec::new();
    for p in pieces {
        if p.start >= p.end || p.end > full.len() { continue; }
        if !full.is_char_boundary(p.start) || !full.is_char_boundary(p.end) { continue; }
        let text = full[p.start..p.end].to_string();
        let seg = StyledSeg {
            text,
            color: p.style.color,
            alpha: p.style.alpha,
            bg: p.style.bg,
            bold: p.style.bold,
            italic: p.style.italic,
            underline: p.style.underline,
            strike: p.style.strike,
        };
        if let Some(last) = out.last_mut() {
            if last.color == seg.color && last.alpha == seg.alpha && last.bg == seg.bg
                && last.bold == seg.bold && last.italic == seg.italic
                && last.underline == seg.underline && last.strike == seg.strike
            {
                last.text.push_str(&seg.text);
                continue;
            }
        }
        out.push(seg);
    }
    out
}

/// 纯规则入口：给定主题（light）与关键字，返回带完整样式（ANSI/token/JSON/XML/SQL/关键字 mark）的分段。
pub fn styled_segments_for(line: &str, keyword: &str, light: bool) -> Vec<StyledSeg> {
    if line.is_empty() { return Vec::new(); }
    if RE_ANSI_DETECT.is_match(line) {
        return pieces_to_segments(parse_ansi(line, light), line);
    }
    let mut pieces = vec![Piece { start: 0, end: line.len(), style: plain_style(light) }];
    let kw = keyword.trim();
    if let Some((js, je)) = split_json(line) {
        apply_plain(&mut pieces, line, 0, js, kw, light);
        apply_json_payload(&mut pieces, line, js, je, light);
        return pieces_to_segments(pieces, line);
    }
    if let Some(xs) = split_xml(line) {
        apply_plain(&mut pieces, line, 0, xs, kw, light);
        apply_xml_payload(&mut pieces, line, xs, line.len(), light);
        return pieces_to_segments(pieces, line);
    }
    if let Some(ss) = split_sql(line) {
        apply_plain(&mut pieces, line, 0, ss, kw, light);
        apply_sql_payload(&mut pieces, line, ss, line.len(), light);
        return pieces_to_segments(pieces, line);
    }
    apply_plain(&mut pieces, line, 0, line.len(), kw, light);
    pieces_to_segments(pieces, line)
}

/// 日志行着色：按当前主题解析 ANSI/token/JSON/XML/SQL 与关键字高亮（对齐原版 formatLogLine）。
pub fn styled_segments(line: &str, keyword: &str) -> Vec<StyledSeg> {
    styled_segments_for(line, keyword, super::ui_style::is_light_mode())
}

/// 浅色主题下的语义色映射：原版硬编码亮色在 aurora 白底对比不足，映射为高对比深色；
/// 深色主题保持原亮色。仅用于日志页渲染，不改共享 ui_style。
pub fn theme_tone_for(light: bool, hex: u32) -> u32 {
    if !light { return hex; }
    match hex {
        0xdce3ec => 0x1e293b,
        0xf87171 | 0xef4444 | 0xdc2626 => 0xdc2626,
        0xf59e0b | 0xfbbf24 | 0xd97706 => 0xb45309,
        0x5fc8f5 | 0x38bdf8 | 0x60a5fa | 0x0ea5e9 => 0x0369a1,
        0x22c55e | 0x4ade80 | 0x34d399 | 0x10b981 => 0x047857,
        0x8b99ad | 0x6b7280 => 0x475569,
        0xfde047 => 0x92400e,
        0xf472b6 => 0xbe185d,
        0xa78bfa => 0x6d28d9,
        0xffffff => 0x64748b,
        _ => hex,
    }
}

pub fn theme_tone(hex: u32) -> u32 {
    theme_tone_for(super::ui_style::is_light_mode(), hex)
}

fn tone_c(hex: u32) -> gpui_kit::Hsla {
    color(theme_tone(hex))
}

// ======================= 离线查看（多节点日志缓存 + 虚拟滚动） =======================

pub const LOG_ROW_HEIGHT: f32 = 22.0;
pub const OFFLINE_ROW_HEIGHT: f32 = 20.0;

fn fixed_row_sizes(count: usize, row_h: f32) -> Rc<Vec<Size<Pixels>>> {
    Rc::new((0..count).map(|_| size(px(0.), px(row_h))).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfflineStatus { Pending, Downloading, Done, Failed }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteLogFile {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modify_time: String,
    pub is_gz: bool,
}

#[derive(Clone, Debug)]
pub struct OfflineSession {
    pub server_id: String,
    pub server_name: String,
    pub file_name: String,
    pub remote_path: String,
    pub local_path: String,
    pub status: OfflineStatus,
    pub bytes: u64,
    pub error: String,
    pub lines: Rc<Vec<String>>,
    pub loaded: bool,
    pub search_matches: Vec<usize>,
    pub current_match: usize,
}

/// 离线日志缓存目录：`$HOME/.supertool/logs`（与 core `read_log_cache_file_core` 的
/// `read_log_cache_file_core` 基线目录一致；隔离测试时 HOME 隔离即自动隔离缓存）。
pub fn offline_cache_dir_from_home(home: &str) -> PathBuf {
    PathBuf::from(home).join(".supertool").join("logs")
}

fn resolve_offline_cache_dir() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "无法解析 HOME 目录".to_string())?;
    if home.trim().is_empty() { return Err("无法解析 HOME 目录".to_string()); }
    let dir = offline_cache_dir_from_home(&home);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建离线日志缓存目录失败 {}: {}", dir.display(), e))?;
    Ok(dir)
}

/// 清理缓存文件名组件：禁止路径分隔符与控制字符，避免 `../` 逃逸出缓存目录。
pub fn sanitize_cache_part(raw: &str) -> String {
    let cleaned: String = raw.chars().map(|c| match c {
        '/' | '\\' | '\0' | ':' => '_',
        c if c.is_control() => '_',
        _ => c,
    }).collect();
    let t = cleaned.trim();
    if t.is_empty() || t == "." || t == ".." { "log".to_string() } else { t.to_string() }
}

pub fn build_offline_local_path(home: &str, server_name: &str, timestamp: &str, file_name: &str, index: usize) -> PathBuf {
    let dir = offline_cache_dir_from_home(home);
    let server = sanitize_cache_part(server_name);
    let file = sanitize_cache_part(file_name);
    let ts = sanitize_cache_part(timestamp);
    dir.join(format!("{}_{}_{}_{}", server, ts, index, file))
}

/// 远端路径的基名（与原版 `logPath.split('/').pop() || 'log.txt'` 对齐）。
pub fn offline_file_basename(path: &str) -> String {
    let base = path.trim().split('/').next_back().unwrap_or("").trim();
    if base.is_empty() { "log.txt".to_string() } else { base.to_string() }
}

/// 远端路径父目录（原版 getParentDir：末尾 `/` 不重复剥，根目录回退 `/`）。
pub fn offline_parent_dir(path: &str) -> String {
    let t = path.trim();
    if t.is_empty() { return "/".to_string(); }
    match t.rfind('/') {
        Some(idx) if idx > 0 => t[..idx].to_string(),
        _ => "/".to_string(),
    }
}

pub fn parse_remote_log_files(value: &Value, current_dir: &str) -> Result<Vec<RemoteLogFile>, String> {
    let arr = value.get("files").and_then(Value::as_array)
        .ok_or_else(|| "sftp_list_dir 返回值缺少 files 数组".to_string())?;
    let base = current_dir.trim_end_matches('/');
    let mut out: Vec<RemoteLogFile> = arr.iter().filter_map(|v| {
        let name = v.get("name").and_then(Value::as_str)?.to_string();
        if name.is_empty() || name == "." || name == ".." { return None; }
        let is_dir = v.get("type").and_then(Value::as_str).map(|t| t == "directory").unwrap_or(false);
        let path = if base.is_empty() || base == "/" { format!("/{}", name) } else { format!("{}/{}", base, name) };
        let is_gz = name.to_lowercase().ends_with(".gz");
        Some(RemoteLogFile {
            name,
            path,
            is_dir,
            size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
            modify_time: v.get("modifyTime").and_then(Value::as_str).unwrap_or("").to_string(),
            is_gz,
        })
    }).collect();
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

pub fn format_remote_time(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() { return "-".to_string(); }
    chrono::DateTime::parse_from_rfc3339(t)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| t.chars().take(19).collect::<String>().replace('T', " "))
}

pub fn parse_line_jump(raw: &str, total: usize) -> Option<usize> {
    let n = raw.trim().parse::<usize>().ok()?;
    if total > 0 && (1..=total).contains(&n) { Some(n - 1) } else { None }
}

pub fn offline_matches(lines: &[String], keyword: &str) -> Vec<usize> {
    let kw = keyword.trim().to_lowercase();
    if kw.is_empty() { return Vec::new(); }
    lines.iter().enumerate().filter(|(_, l)| l.to_lowercase().contains(&kw)).map(|(i, _)| i).collect()
}

pub struct LogsView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    presets: Vec<LogPreset>,
    presets_loading: bool,
    selected_preset_id: Option<String>,
    servers: Vec<ServerRow>,
    server_groups: Vec<ServerGroupRow>,
    sidebar_visible: bool,
    collapsed_preset_groups: HashSet<String>,
    mode: QueryMode,
    search_keyword: String,
    keyword_input: gpui_kit::Entity<InputState>,
    search_context: usize,
    search_context_input: gpui_kit::Entity<InputState>,
    search_scope: String,
    search_days: usize,
    search_days_input: gpui_kit::Entity<InputState>,
    search_date_input: gpui_kit::Entity<InputState>,
    stat_by_day: bool,
    is_searching: bool,
    has_searched: bool,
    search_failed: bool,
    summary_rows: Vec<SummaryRow>,
    summary_total: usize,
    current_match_index: usize,
    d_scope: Dropdown,
    d_level: Dropdown,
    d_type: Dropdown,
    d_server_filter: Dropdown,
    server_filter_ids: Vec<Option<String>>,
    server_filter: Option<String>,
    level_filter: LogLevel,
    form_log_type: String,
    needs_dropdown_sync: bool,
    lines: Vec<LogLine>,
    active_servers: HashSet<String>,
    stream_servers_remaining: HashSet<String>,
    stream_id: String,
    streaming: bool,
    stream_error: Option<String>,
    search_partial_failed: bool,
    status: String,
    status_after_reload: Option<String>,
    fullscreen: bool,
    preset_form_open: bool,
    editing_preset_id: Option<String>,
    f_name: gpui_kit::Entity<InputState>,
    f_group: gpui_kit::Entity<InputState>,
    f_path: gpui_kit::Entity<TextareaState>,
    f_keywords: gpui_kit::Entity<InputState>,
    f_max_lines: gpui_kit::Entity<InputState>,
    f_server_ids: Vec<String>,
    expanded_server_groups: HashSet<String>,
    confirm_delete: Option<(String, String)>,
    pending_demo: Option<String>,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    pending_textareas: Vec<(gpui_kit::Entity<TextareaState>, String)>,
    // 虚拟滚动（主结果列表）
    main_scroll: VirtualListScrollHandle,
    main_item_sizes: Rc<Vec<Size<Pixels>>>,
    main_list_count: usize,
    main_rendered_range: Option<Range<usize>>,
    main_sizes_dirty: bool,
    main_sizes_key: Option<(bool, i32)>,
    follow_tail: bool,
    // 离线查看
    offline_entry_open: bool,
    offline_viewer_open: bool,
    offline_gen: u64,
    offline_sessions: Vec<OfflineSession>,
    offline_active: usize,
    offline_pending: usize,
    offline_first_shown: bool,
    offline_error: Option<String>,
    offline_status: String,
    offline_keyword: String,
    offline_search_input: gpui_kit::Entity<InputState>,
    offline_jump_input: gpui_kit::Entity<InputState>,
    offline_copying: bool,
    offline_scroll: VirtualListScrollHandle,
    offline_item_sizes: Rc<Vec<Size<Pixels>>>,
    offline_list_count: usize,
    offline_rendered_range: Option<Range<usize>>,
    offline_jump_line: Option<usize>,
    // 历史日志文件选择器
    picker_open: bool,
    picker_gen: u64,
    picker_server_id: String,
    picker_server_name: String,
    picker_current_path: String,
    picker_path_input: gpui_kit::Entity<InputState>,
    picker_stack: Vec<String>,
    picker_entries: Vec<RemoteLogFile>,
    picker_selected: Vec<RemoteLogFile>,
    picker_loading: bool,
    picker_error: Option<String>,
}

impl LogsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let keyword_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索关键字"));
        cx.subscribe(&keyword_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => {
                this.search_keyword = this.keyword_input.read(cx).value().to_string();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.search_keyword = this.keyword_input.read(cx).value().to_string();
                this.do_search(cx);
            }
            _ => {}
        }).detach();
        let search_context_input = cx.new(|cx| InputState::new(window, cx).placeholder("自定义"));
        cx.subscribe(&search_context_input, |this, _i, ev, cx| {
            if let InputEvent::Change = ev {
                let raw = this.search_context_input.read(cx).value().to_string();
                if let Ok(n) = raw.trim().parse::<usize>() { this.search_context = n.min(500); }
                cx.notify();
            }
        }).detach();
        let search_days_input = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        let search_date_input = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let f_name = cx.new(|cx| InputState::new(window, cx).placeholder("例如：API服务日志"));
        let f_group = cx.new(|cx| InputState::new(window, cx).placeholder("例如：生产 / 测试"));
        let f_path = cx.new(|cx| TextareaState::new(window, cx));
        let f_keywords = cx.new(|cx| InputState::new(window, cx).placeholder("ERROR, Exception"));
        let f_max_lines = cx.new(|cx| InputState::new(window, cx).placeholder("2000"));
        let d_scope = Dropdown::new(Vec::new(), None, window, cx);
        let d_level = Dropdown::new(Vec::new(), None, window, cx);
        let d_type = Dropdown::new(Vec::new(), None, window, cx);
        let d_server_filter = Dropdown::new(Vec::new(), None, window, cx);
        let offline_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索关键字（高亮匹配，可上下跳转）..."));
        cx.subscribe(&offline_search_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.offline_search(cx);
            }
        }).detach();
        let offline_jump_input = cx.new(|cx| InputState::new(window, cx).placeholder("行号"));
        cx.subscribe(&offline_jump_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.offline_jump(cx);
            }
        }).detach();
        let picker_path_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入路径后回车"));
        cx.subscribe(&picker_path_input, |this, _i, ev, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.picker_go_to_input(cx);
            }
        }).detach();
        let mut view = Self {
            bridge, window: window.window_handle(),
            presets: Vec::new(), presets_loading: true, selected_preset_id: None,
            servers: Vec::new(), server_groups: Vec::new(),
            sidebar_visible: true, collapsed_preset_groups: HashSet::new(),
            mode: QueryMode::Stream,
            search_keyword: String::new(), keyword_input,
            search_context: 10, search_context_input,
            search_scope: "current".into(), search_days: 1, search_days_input, search_date_input,
            stat_by_day: true, is_searching: false, has_searched: false, search_failed: false,
            summary_rows: Vec::new(), summary_total: 0, current_match_index: 0,
            d_scope, d_level, d_type, d_server_filter,
            server_filter_ids: Vec::new(), server_filter: None,
            level_filter: LogLevel::All, form_log_type: "file".into(), needs_dropdown_sync: true,
            lines: Vec::new(), active_servers: HashSet::new(), stream_servers_remaining: HashSet::new(),
            stream_id: String::new(), streaming: false,
            stream_error: None, search_partial_failed: false,
            status: "就绪 · 日志流与搜索走 core 真实接口".into(), status_after_reload: None,
            fullscreen: false, preset_form_open: false, editing_preset_id: None,
            f_name, f_group, f_path, f_keywords, f_max_lines,
            f_server_ids: Vec::new(), expanded_server_groups: HashSet::new(),
            confirm_delete: None, pending_demo: None, pending_inputs: Vec::new(), pending_textareas: Vec::new(),
            main_scroll: VirtualListScrollHandle::new(),
            main_item_sizes: fixed_row_sizes(0, LOG_ROW_HEIGHT), main_list_count: 0, main_rendered_range: None,
            main_sizes_dirty: true, main_sizes_key: None, follow_tail: true,
            offline_entry_open: false, offline_viewer_open: false, offline_gen: 0,
            offline_sessions: Vec::new(), offline_active: 0, offline_pending: 0, offline_first_shown: false,
            offline_error: None, offline_status: String::new(), offline_keyword: String::new(),
            offline_search_input, offline_jump_input, offline_copying: false,
            offline_scroll: VirtualListScrollHandle::new(),
            offline_item_sizes: fixed_row_sizes(0, OFFLINE_ROW_HEIGHT), offline_list_count: 0,
            offline_rendered_range: None, offline_jump_line: None,
            picker_open: false, picker_gen: 0, picker_server_id: String::new(), picker_server_name: String::new(),
            picker_current_path: String::new(), picker_path_input, picker_stack: Vec::new(),
            picker_entries: Vec::new(), picker_selected: Vec::new(), picker_loading: false, picker_error: None,
        };
        let sci = view.search_context_input.clone();
        view.queue_input(&sci, "10");
        let sdi = view.search_days_input.clone();
        view.queue_input(&sdi, "1");
        view.sync_dropdowns(window, cx);
        view
    }

    fn queue_input(&mut self, input: &gpui_kit::Entity<InputState>, value: &str) {
        self.pending_inputs.push((input.clone(), value.to_string()));
    }

    fn queue_textarea(&mut self, input: &gpui_kit::Entity<TextareaState>, value: &str) {
        self.pending_textareas.push((input.clone(), value.to_string()));
    }

    fn input_value(&self, input: &gpui_kit::Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn textarea_value(&self, input: &gpui_kit::Entity<TextareaState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 时间范围下拉（对齐原版 searchScope select）
        let scope_opts = vec!["当前日志".to_string(), "最近N天".to_string(), "指定日期".to_string()];
        let scope_sel = match self.search_scope.as_str() { "days" => Some(1), "date" => Some(2), _ => Some(0) };
        self.d_scope = Dropdown::new(scope_opts, scope_sel, window, cx);
        on_select_confirm(&self.d_scope.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.search_scope = match label.as_str() { "最近N天" => "days", "指定日期" => "date", _ => "current" }.into();
                cx.notify();
            }
        });
        // 级别标准下拉（替代自造 chips）
        let level_opts = vec!["全部级别".to_string(), "ERROR".to_string(), "WARN".to_string(), "INFO".to_string(), "DEBUG".to_string()];
        let level_sel = match self.level_filter { LogLevel::All => 0, LogLevel::Error => 1, LogLevel::Warn => 2, LogLevel::Info => 3, LogLevel::Debug => 4 };
        self.d_level = Dropdown::new(level_opts, Some(level_sel), window, cx);
        on_select_confirm(&self.d_level.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.level_filter = match label.as_str() {
                    "ERROR" => LogLevel::Error, "WARN" => LogLevel::Warn,
                    "INFO" => LogLevel::Info, "DEBUG" => LogLevel::Debug, _ => LogLevel::All,
                };
                v.main_sizes_dirty = true;
                v.follow_tail = true;
                cx.notify();
            }
        });
        // 预设表单日志类型下拉（中文标签，value 原版契约）
        let type_opts: Vec<String> = LOG_TYPE_OPTIONS.iter().map(|(_, l)| l.to_string()).collect();
        let type_sel = LOG_TYPE_OPTIONS.iter().position(|(k, _)| *k == self.form_log_type).or(Some(0));
        self.d_type = Dropdown::new(type_opts, type_sel, window, cx);
        on_select_confirm(&self.d_type.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if let Some((k, _)) = LOG_TYPE_OPTIONS.iter().find(|(_, l)| *l == label) {
                    v.form_log_type = (*k).into();
                    cx.notify();
                }
            }
        });
        // 节点筛选下拉（全部节点 / 单节点）
        let mut opts: Vec<String> = Vec::new();
        let mut ids: Vec<Option<String>> = Vec::new();
        if let Some(p) = self.selected_preset() {
            opts.push(format!("全部节点 ({})", p.server_ids.len()));
            ids.push(None);
            for sid in &p.server_ids {
                let name = self.servers.iter().find(|s| &s.id == sid).map(|s| s.name.clone()).unwrap_or_else(|| sid.clone());
                let online = self.active_servers.contains(sid);
                opts.push(format!("{}{}", name, if online { " ●" } else { "" }));
                ids.push(Some(sid.clone()));
            }
        }
        if opts.is_empty() { opts.push("全部节点".into()); ids.push(None); }
        let sel_idx = self.server_filter.as_ref().and_then(|sf| ids.iter().position(|x| x.as_deref() == Some(sf.as_str()))).or(Some(0));
        if sel_idx == Some(0) { self.server_filter = None; }
        self.server_filter_ids = ids;
        self.d_server_filter = Dropdown::new(opts, sel_idx, window, cx);
        on_select_confirm(&self.d_server_filter.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if let Some(idx) = v.d_server_filter.options.iter().position(|o| o == &label) {
                    v.server_filter = v.server_filter_ids.get(idx).cloned().flatten();
                    v.main_sizes_dirty = true;
                    cx.notify();
                }
            }
        });
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.presets.is_empty() { self.presets_loading = true; }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let presets = supertool_core::commands_logs::get_log_presets_core(&core).await?;
            let servers = core.get_all_servers().await?;
            let groups = core.get_all_server_groups().await?;
            Ok::<Value, String>(json!({"presets": presets, "servers": servers, "groups": groups}))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.presets_loading = false;
                match res {
                    Ok(v) => {
                        let arr = v.get("presets").and_then(Value::as_array).or_else(|| v.get("presets").and_then(|p| p.as_array()));
                        this.presets = arr.map(|a| a.iter().map(LogPreset::from_value).collect()).unwrap_or_default();
                        this.servers = parse_server_rows(v.get("servers").unwrap_or(&Value::Null));
                        this.server_groups = parse_server_group_rows(v.get("groups").unwrap_or(&Value::Null));
                        let mut exp: HashSet<String> = this.expanded_server_groups.clone();
                        exp.insert("__ungrouped__".into());
                        for g in &this.server_groups { exp.insert(g.id.clone()); }
                        this.expanded_server_groups = exp;
                        if let Some(sel) = this.selected_preset_id.clone() {
                            if !this.presets.iter().any(|p| p.id == sel) { this.selected_preset_id = None; }
                        }
                        this.needs_dropdown_sync = true;
                        this.status = this.status_after_reload.take().unwrap_or_else(|| format!("日志预设 {} 个 · 服务器 {} 台", this.presets.len(), this.servers.len()));
                        if let Some(action) = this.pending_demo.take() {
                            match action.as_str() {
                                "preset-form" => this.open_new_preset_form(cx),
                                "preset-edit" => if let Some(p) = this.presets.first().cloned() { this.open_edit_preset_form(p, cx); },
                                "delete-confirm" => if let Some(p) = this.presets.first().cloned() { this.confirm_delete = Some((p.id.clone(), p.name.clone())); },
                                "search" => {
                                    this.mode = QueryMode::Search;
                                    if let Some(p) = this.presets.first().cloned() { this.select_preset(p, cx); }
                                },
                                _ => {}
                            }
                        }
                    }
                    Err(e) => {
                        this.status = format!("读取日志数据失败: {}", e);
                        this.pending_demo = None;
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn set_pending_demo(&mut self, action: &str) {
        self.pending_demo = Some(action.to_string());
    }

    pub fn selected_preset(&self) -> Option<LogPreset> {
        let id = self.selected_preset_id.as_ref()?;
        self.presets.iter().find(|p| &p.id == id).cloned()
    }

    fn selected_preset_max_lines(&self) -> usize {
        self.selected_preset().map(|p| p.max_lines).filter(|n| (500..=50000).contains(n)).unwrap_or(3000)
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        cx.notify();
    }

    pub fn toggle_preset_group(&mut self, group: String, cx: &mut Context<Self>) {
        if !self.collapsed_preset_groups.remove(&group) { self.collapsed_preset_groups.insert(group); }
        cx.notify();
    }

    pub fn toggle_form_server(&mut self, id: String, cx: &mut Context<Self>) {
        toggle_id(&mut self.f_server_ids, &id);
        cx.notify();
    }

    pub fn toggle_form_server_group(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.expanded_server_groups.remove(&id) { self.expanded_server_groups.insert(id); }
        cx.notify();
    }

    pub fn select_preset(&mut self, preset: LogPreset, cx: &mut Context<Self>) {
        let same_streaming = self.streaming && self.selected_preset_id.as_deref() == Some(preset.id.as_str());
        self.sidebar_visible = false;
        self.selected_preset_id = Some(preset.id.clone());
        self.server_filter = None;
        self.needs_dropdown_sync = true;
        if self.mode == QueryMode::Search {
            self.status = format!("已选预设「{}」", preset.name);
            self.main_sizes_dirty = true;
            cx.notify();
            return;
        }
        if same_streaming { cx.notify(); return; }
        self.start_stream_for_preset(preset, true, cx);
    }

    pub fn resume_query(&mut self, cx: &mut Context<Self>) {
        if !self.streaming && self.mode == QueryMode::Stream {
            if let Some(p) = self.selected_preset() { self.start_stream_for_preset(p, false, cx); }
        }
    }

    pub fn stop_stream_internal(&mut self) {
        let sid = std::mem::take(&mut self.stream_id);
        self.streaming = false;
        self.stream_servers_remaining.clear();
        self.active_servers.clear();
        if !sid.is_empty() {
            let bridge = self.bridge.clone();
            bridge.tokio_handle().spawn(async move {
                let _ = supertool_core::commands_logs::logs_stop_stream_core(sid).await;
            });
        }
    }

    pub fn stop_query(&mut self, cx: &mut Context<Self>) {
        self.stop_stream_internal();
        self.status = "已终止日志流".into();
        cx.notify();
    }

    pub fn start_stream_for_preset(&mut self, preset: LogPreset, clear_lines: bool, cx: &mut Context<Self>) {
        self.stop_stream_internal();
        if clear_lines {
            self.lines.clear();
            self.has_searched = false;
            self.search_failed = false;
            self.summary_rows.clear();
            self.summary_total = 0;
            self.current_match_index = 0;
            self.main_scroll = VirtualListScrollHandle::new();
            self.main_rendered_range = None;
            self.main_list_count = 0;
            self.main_item_sizes = fixed_row_sizes(0, LOG_ROW_HEIGHT);
            self.main_sizes_dirty = true;
            self.main_sizes_key = None;
        }
        // 新开/切引流式查询始终恢复贴底跟随，避免搜索把视口置顶后滞留
        self.follow_tail = true;
        self.active_servers.clear();
        self.stream_error = None;
        self.search_partial_failed = false;
        self.stream_servers_remaining = preset.server_ids.iter().cloned().collect();
        let stream_id = format!("stream_{}", chrono::Utc::now().timestamp_millis());
        self.stream_id = stream_id.clone();
        self.streaming = true;
        self.status = format!("正在启动日志流 · 预设「{}」…", preset.name);
        self.needs_dropdown_sync = true;
        let command = build_stream_command(&preset);
        let params = json!({"streamId": stream_id, "serverIds": preset.server_ids, "command": command});
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, Value)>();
        let h_events = cx.entity().clone();
        let expected_sid = self.stream_id.clone();
        cx.spawn(async move |_this, app| {
            while let Some((kind, payload)) = rx.recv().await {
                let _ = app.update(|cx| {
                    h_events.update(cx, |this, cx| this.handle_stream_event(&expected_sid, &kind, &payload, cx));
                });
            }
        }).detach();
        let sink_tx = tx.clone();
        let h_start = cx.entity().clone();
        let started_sid = self.stream_id.clone();
        let preset_name = preset.name.clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let sink = Arc::new(move |event: &str, _sid: &str, payload: Value| {
                let _ = sink_tx.send((event.to_string(), payload));
            });
            supertool_core::commands_logs::logs_start_stream_core(&core, params, Some(sink)).await
        }, move |res, app| {
            h_start.update(app, |this, cx| {
                if this.stream_id != started_sid { return; }
                match res {
                    Ok(v) if v.get("success").and_then(Value::as_bool).unwrap_or(false) => {
                        this.status = format!("流式查询中 · 预设「{}」", preset_name);
                    }
                    Ok(v) => {
                        this.streaming = false;
                        this.stream_id.clear();
                        this.status = format!("启动日志流失败: {}", v.get("error").and_then(Value::as_str).unwrap_or("未知错误"));
                    }
                    Err(e) => {
                        this.streaming = false;
                        this.stream_id.clear();
                        this.status = format!("启动日志流失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn handle_stream_event(&mut self, expected_sid: &str, kind: &str, payload: &Value, cx: &mut Context<Self>) {
        let sid = payload.get("streamId").and_then(Value::as_str).unwrap_or("");
        if sid != expected_sid { return; }
        match kind {
            "logs:line" => {
                let content = payload.get("line").and_then(Value::as_str).unwrap_or("");
                if content.is_empty() { return; }
                let max_off = self.main_scroll.max_offset().y;
                let off = self.main_scroll.offset().y;
                let near_bottom = max_off <= px(0.) || (-off) >= (max_off - px(8.));
                if !near_bottom { self.follow_tail = false; }
                let server_id = payload.get("serverId").and_then(Value::as_str).unwrap_or("").to_string();
                let server_name = payload.get("serverName").and_then(Value::as_str).unwrap_or(&server_id).to_string();
                self.active_servers.insert(server_id.clone());
                self.lines.push(LogLine {
                    server_id, server_name, content: content.to_string(), line_num: None,
                    is_match: false, level: normalize_level(content),
                });
                let max = self.selected_preset_max_lines();
                if self.lines.len() > max {
                    let overflow = self.lines.len() - max;
                    self.lines.drain(0..overflow);
                }
                self.main_sizes_dirty = true;
                if self.follow_tail || near_bottom {
                    self.follow_tail = true;
                    self.main_scroll.scroll_to_bottom();
                }
                cx.notify();
            }
            "logs:error" => {
                let server_id = payload.get("serverId").and_then(Value::as_str).unwrap_or("").to_string();
                let server_name = payload.get("serverName").and_then(Value::as_str).map(str::to_string)
                    .or_else(|| self.servers.iter().find(|s| s.id == server_id).map(|s| s.name.clone()))
                    .unwrap_or_else(|| server_id.clone());
                let err = payload.get("error").and_then(Value::as_str).unwrap_or("未知错误").to_string();
                self.stream_error = Some(format!("{}: {}", server_name, err));
                self.status = format!("日志流错误 ({}): {}", server_name, err);
                self.active_servers.remove(&server_id);
                self.stream_servers_remaining.remove(&server_id);
                if self.stream_servers_remaining.is_empty() && self.streaming {
                    self.streaming = false;
                    self.stream_id.clear();
                }
                cx.notify();
            }
            "logs:server-end" => {
                let server_id = payload.get("serverId").and_then(Value::as_str).unwrap_or("").to_string();
                self.active_servers.remove(&server_id);
                self.stream_servers_remaining.remove(&server_id);
                if self.stream_servers_remaining.is_empty() && self.streaming {
                    self.streaming = false;
                    self.stream_id.clear();
                    self.status = match &self.stream_error {
                        Some(err) => format!("日志流失败: {}", err),
                        None => "日志流已结束".into(),
                    };
                }
                cx.notify();
            }
            _ => {}
        }
    }

    pub fn switch_mode(&mut self, mode: QueryMode, cx: &mut Context<Self>) {
        if self.mode == mode { return; }
        if self.streaming { self.stop_stream_internal(); }
        self.lines.clear();
        self.has_searched = false;
        self.search_failed = false;
        self.summary_rows.clear();
        self.summary_total = 0;
        self.current_match_index = 0;
        self.server_filter = None;
        self.stream_error = None;
        self.search_partial_failed = false;
        self.needs_dropdown_sync = true;
        self.mode = mode;
        self.follow_tail = mode == QueryMode::Stream;
        self.main_scroll = VirtualListScrollHandle::new();
        self.main_rendered_range = None;
        self.main_list_count = 0;
        self.main_item_sizes = fixed_row_sizes(0, LOG_ROW_HEIGHT);
        self.main_sizes_dirty = true;
        self.main_sizes_key = None;
        if mode == QueryMode::Stream {
            if let Some(p) = self.selected_preset() {
                self.start_stream_for_preset(p, true, cx);
                return;
            }
            self.status = "流式查询 · 选择左侧预设开始查询日志".into();
        } else {
            self.status = "日志搜索 · 输入关键字后点击搜索".into();
        }
        cx.notify();
    }

    pub fn set_search_context(&mut self, n: usize, cx: &mut Context<Self>) {
        self.search_context = n;
        let inp = self.search_context_input.clone();
        self.queue_input(&inp, &n.to_string());
        cx.notify();
    }

    pub fn do_search(&mut self, cx: &mut Context<Self>) {
        self.do_search_with_date(None, cx);
    }

    fn do_search_with_date(&mut self, date_override: Option<String>, cx: &mut Context<Self>) {
        let Some(preset) = self.selected_preset() else {
            self.status = "请先选择一个预设".into();
            cx.notify();
            return;
        };
        let keyword = self.input_value(&self.keyword_input, cx).trim().to_string();
        self.search_keyword = keyword.clone();
        if keyword.is_empty() {
            self.status = "请输入搜索关键字".into();
            cx.notify();
            return;
        }
        let ctx_raw = self.input_value(&self.search_context_input, cx);
        let context = ctx_raw.trim().parse::<usize>().unwrap_or(self.search_context).min(500);
        self.search_context = context;
        let scope = self.search_scope.clone();
        let mut date_param: Option<String> = None;
        let mut days_param: Option<u64> = None;
        if scope == "date" {
            let input_d = self.input_value(&self.search_date_input, cx);
            match resolve_search_date(&scope, date_override.as_deref(), &input_d) {
                Ok(Some(d)) => date_param = Some(d),
                _ => {
                    self.status = "日期格式应为 YYYY-MM-DD 且必须是真实存在的日期".into();
                    cx.notify();
                    return;
                }
            }
        } else if scope == "days" {
            let raw = self.input_value(&self.search_days_input, cx);
            let n = raw.trim().parse::<i64>().unwrap_or(self.search_days as i64).clamp(1, 365) as u64;
            self.search_days = n as usize;
            days_param = Some(n);
        }
        let summary = scope == "days" && self.stat_by_day;
        let scope_label = if scope == "current" {
            "当前日志".to_string()
        } else if scope == "days" {
            format!("最近 {} 天", days_param.unwrap_or(1))
        } else {
            format!("日期 {}", date_param.clone().unwrap_or_default())
        };
        let preset_id = preset.id.clone();
        self.is_searching = true;
        self.has_searched = true;
        self.search_failed = false;
        self.search_partial_failed = false;
        self.lines.clear();
        self.summary_rows.clear();
        self.summary_total = 0;
        self.current_match_index = 0;
        self.summary_total = 0;
        self.follow_tail = false;
        self.main_sizes_dirty = true;
        self.status = "正在搜索...".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_logs::log_search_core(
                &core, preset_id, keyword, context, date_param, days_param, Some(false), Some(summary),
            ).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.is_searching = false;
                match res {
                    Ok(v) => {
                        let has_matches_field = v.get("matches").is_some();
                        if !has_matches_field {
                            this.search_failed = true;
                            this.status = format!("搜索失败: {}", v.get("error").and_then(Value::as_str).unwrap_or("返回格式异常"));
                        } else if summary {
                            this.summary_rows = parse_summary_rows(&v);
                            this.summary_total = v.get("totalMatches").and_then(Value::as_u64).unwrap_or(0) as usize;
                            this.lines.clear();
                            if v.get("truncated").and_then(Value::as_bool).unwrap_or(false) {
                                this.status = "统计输出被截断，结果不完整；请缩小天数窗口后重试".into();
                            } else if this.summary_rows.is_empty() {
                                this.status = format!("{}按天统计：未找到匹配", scope_label);
                            } else {
                                this.status = format!("{}按天统计：合计 {} 行命中，点某天的「查这天」看明细", scope_label, this.summary_total);
                            }
                        } else {
                            this.summary_rows.clear();
                            this.lines = parse_search_lines(&v);
                            this.current_match_index = 0;
                            let total = v.get("totalMatches").and_then(Value::as_u64).unwrap_or(0);
                            let truncated = v.get("truncated").and_then(Value::as_bool).unwrap_or(false);
                            if truncated {
                                this.status = format!("{}搜索结果被截断（输出超单次上限），结果不完整！改用「按天统计」，或缩小天数/上下文行数", scope_label);
                            } else if total == 0 {
                                let sc = v.get("scope").and_then(|s| s.get("serverCount")).and_then(Value::as_u64).unwrap_or(0);
                                this.status = format!("搜索完成（{}）：未找到匹配。检索范围：{} 台服务器", scope_label, sc);
                            } else {
                                this.status = format!("搜索完成（{}）：{} 个匹配，{} 行结果", scope_label, total, this.lines.len());
                            }
                            let failed = v.get("failedCount").and_then(Value::as_u64).unwrap_or(0) as usize;
                            this.search_partial_failed = failed > 0;
                            if failed > 0 {
                                if let Some(hint) = v.get("hint").and_then(Value::as_str) {
                                    this.status = format!("{}（{}）", this.status, hint);
                                }
                            }
                            this.main_sizes_dirty = true;
                            this.main_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    }
                    Err(e) => {
                        this.search_failed = true;
                        this.search_partial_failed = false;
                        this.lines.clear();
                        this.summary_rows.clear();
                        this.main_sizes_dirty = true;
                        this.status = format!("搜索失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn drill_day(&mut self, date: String, cx: &mut Context<Self>) {
        self.search_scope = "date".into();
        self.stat_by_day = false;
        let inp = self.search_date_input.clone();
        self.queue_input(&inp, &date);
        self.needs_dropdown_sync = true;
        self.do_search_with_date(Some(date), cx);
    }

    pub fn prev_match(&mut self, cx: &mut Context<Self>) {
        if self.current_match_index > 0 {
            self.current_match_index -= 1;
            self.scroll_to_current_match(cx);
        }
    }

    pub fn next_match(&mut self, cx: &mut Context<Self>, len: usize) {
        let _ = len;
        if self.current_match_index + 1 < len {
            self.current_match_index += 1;
            self.scroll_to_current_match(cx);
        }
    }

    fn scroll_to_current_match(&mut self, cx: &mut Context<Self>) {
        let lines = self.display_lines();
        let matches = match_indices(&lines);
        if let Some(&row) = matches.get(self.current_match_index.min(matches.len().saturating_sub(1))) {
            self.main_scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    pub fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        self.has_searched = false;
        self.search_failed = false;
        self.search_partial_failed = false;
        self.stream_error = None;
        self.summary_rows.clear();
        self.summary_total = 0;
        self.current_match_index = 0;
        self.server_filter = None;
        self.follow_tail = true;
        self.main_scroll = VirtualListScrollHandle::new();
        self.main_rendered_range = None;
        self.main_list_count = 0;
        self.main_item_sizes = fixed_row_sizes(0, LOG_ROW_HEIGHT);
        self.main_sizes_dirty = true;
        self.main_sizes_key = None;
        self.needs_dropdown_sync = true;
        self.status = "已清空当前日志缓冲（未触碰任何系统/日志文件）".into();
        cx.notify();
    }

    // ======================= 离线查看（多节点下载到隔离缓存 + 虚拟滚动查看） =======================

    fn set_offline_error(&mut self, msg: String, cx: &mut Context<Self>) {
        self.offline_entry_open = false;
        self.picker_open = false;
        self.offline_viewer_open = true;
        self.offline_error = Some(msg.clone());
        self.offline_status = format!("离线查看失败: {}", msg);
        cx.notify();
    }

    pub fn open_offline_entry(&mut self, cx: &mut Context<Self>) {
        let Some(preset) = self.selected_preset() else {
            self.status = "离线查看失败: 请先选择一个预设".into();
            cx.notify();
            return;
        };
        if preset.log_type != "file" {
            self.status = "离线查看失败: 仅文件 (tail) 类型预设支持离线查看".into();
            cx.notify();
            return;
        }
        if preset.server_ids.is_empty() {
            self.status = "离线查看失败: 预设未配置服务器".into();
            cx.notify();
            return;
        }
        if preset.log_path.split('\n').map(str::trim).all(|p| p.is_empty()) {
            self.status = "离线查看失败: 日志路径为空".into();
            cx.notify();
            return;
        }
        self.offline_entry_open = true;
        self.offline_error = None;
        cx.notify();
    }

    pub fn close_offline_entry(&mut self, cx: &mut Context<Self>) {
        self.offline_entry_open = false;
        cx.notify();
    }

    pub fn start_offline_realtime(&mut self, cx: &mut Context<Self>) {
        self.offline_entry_open = false;
        let Some(preset) = self.selected_preset() else {
            self.set_offline_error("请先选择一个预设".into(), cx);
            return;
        };
        let Some(path) = preset.log_path.split('\n').map(str::trim).find(|p| !p.is_empty()).map(str::to_string) else {
            self.set_offline_error("预设日志路径为空".into(), cx);
            return;
        };
        let name = offline_file_basename(&path);
        let file = RemoteLogFile {
            name, path, is_dir: false, size: 0, modify_time: String::new(), is_gz: false,
        };
        self.begin_offline_download(vec![file], false, cx);
    }

    pub fn start_offline_history(&mut self, cx: &mut Context<Self>) {
        self.offline_entry_open = false;
        let Some(preset) = self.selected_preset() else {
            self.set_offline_error("请先选择一个预设".into(), cx);
            return;
        };
        let Some(first_sid) = preset.server_ids.first().cloned() else {
            self.set_offline_error("预设未配置服务器".into(), cx);
            return;
        };
        let server_name = self.servers.iter().find(|s| s.id == first_sid).map(|s| s.name.clone()).unwrap_or_else(|| first_sid.clone());
        let first_path = preset.log_path.split('\n').map(str::trim).find(|p| !p.is_empty()).unwrap_or("");
        let initial = offline_parent_dir(first_path);
        self.picker_open = true;
        self.picker_gen = self.picker_gen.wrapping_add(1);
        self.picker_server_id = first_sid;
        self.picker_server_name = server_name;
        self.picker_current_path = initial.clone();
        self.picker_stack.clear();
        self.picker_entries.clear();
        self.picker_selected.clear();
        self.picker_error = None;
        let inp = self.picker_path_input.clone();
        self.queue_input(&inp, &initial);
        self.picker_load_dir(initial, cx);
        cx.notify();
    }

    fn picker_load_dir(&mut self, path: String, cx: &mut Context<Self>) {
        let sid = self.picker_server_id.clone();
        if sid.is_empty() {
            self.picker_loading = false;
            self.picker_error = Some("未选择服务器".into());
            cx.notify();
            return;
        }
        self.picker_gen = self.picker_gen.wrapping_add(1);
        let generation = self.picker_gen;
        self.picker_loading = true;
        self.picker_error = None;
        self.picker_entries.clear();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let req_path = path.clone();
        bridge.request(cx, move |core| async move {
            core.sftp_list_dir(&sid, &req_path).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if this.picker_gen != generation || !this.picker_open { return; }
                this.picker_loading = false;
                match res.and_then(|v| parse_remote_log_files(&v, &path)) {
                    Ok(entries) => {
                        this.picker_current_path = path.clone();
                        this.picker_entries = entries;
                        this.picker_error = None;
                        let inp = this.picker_path_input.clone();
                        this.queue_input(&inp, &path);
                    }
                    Err(e) => {
                        this.picker_error = Some(format!("读取目录失败: {}", e));
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn picker_enter_dir(&mut self, path: String, cx: &mut Context<Self>) {
        let cur = self.picker_current_path.clone();
        self.picker_stack.push(cur);
        self.picker_load_dir(path, cx);
    }

    pub fn picker_go_up(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.picker_stack.pop() {
            self.picker_load_dir(prev, cx);
        }
    }

    pub fn picker_go_to_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.input_value(&self.picker_path_input, cx).trim().to_string();
        if raw.is_empty() || raw == self.picker_current_path { return; }
        let cur = self.picker_current_path.clone();
        self.picker_stack.push(cur);
        self.picker_load_dir(raw, cx);
    }

    pub fn picker_goto(&mut self, cx: &mut Context<Self>) {
        self.picker_go_to_input(cx);
    }

    pub fn picker_toggle_select(&mut self, entry: RemoteLogFile, cx: &mut Context<Self>) {
        if entry.is_dir { return; }
        if let Some(pos) = self.picker_selected.iter().position(|f| f.path == entry.path) {
            self.picker_selected.remove(pos);
        } else {
            self.picker_selected.push(entry);
        }
        cx.notify();
    }

    pub fn picker_cancel(&mut self, cx: &mut Context<Self>) {
        self.picker_gen = self.picker_gen.wrapping_add(1);
        self.picker_open = false;
        self.picker_entries.clear();
        self.picker_selected.clear();
        self.picker_error = None;
        self.picker_loading = false;
        cx.notify();
    }

    pub fn picker_confirm(&mut self, cx: &mut Context<Self>) {
        if self.picker_selected.is_empty() {
            self.picker_error = Some("请至少选择一个文件".into());
            cx.notify();
            return;
        }
        let selected = self.picker_selected.clone();
        self.picker_gen = self.picker_gen.wrapping_add(1);
        self.picker_open = false;
        self.picker_entries.clear();
        self.picker_selected.clear();
        self.picker_error = None;
        self.picker_loading = false;
        self.begin_offline_download(selected, true, cx);
    }

    fn begin_offline_download(&mut self, mut files: Vec<RemoteLogFile>, historical: bool, cx: &mut Context<Self>) {
        let Some(preset) = self.selected_preset() else {
            self.set_offline_error("请先选择一个预设".into(), cx);
            return;
        };
        if files.is_empty() {
            self.set_offline_error("未选择日志文件".into(), cx);
            return;
        }
        let home = match std::env::var("HOME") {
            Ok(h) if !h.trim().is_empty() => h,
            _ => { self.set_offline_error("无法解析 HOME 目录".into(), cx); return; }
        };
        if let Err(e) = resolve_offline_cache_dir() {
            self.set_offline_error(e, cx);
            return;
        }
        let servers: Vec<(String, String)> = preset.server_ids.iter().filter_map(|sid| {
            self.servers.iter().find(|s| &s.id == sid).map(|s| (s.id.clone(), s.name.clone()))
        }).collect();
        if servers.is_empty() {
            self.set_offline_error("预设中没有可用的服务器节点".into(), cx);
            return;
        }
        let expand_files: Vec<RemoteLogFile> = if historical { files } else { vec![files.remove(0)] };
        let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let mut sessions: Vec<OfflineSession> = Vec::new();
        let mut idx = 0usize;
        for file in &expand_files {
            for (sid, sname) in &servers {
                let local = build_offline_local_path(&home, sname, &timestamp, &file.name, idx);
                sessions.push(OfflineSession {
                    server_id: sid.clone(),
                    server_name: sname.clone(),
                    file_name: file.name.clone(),
                    remote_path: file.path.clone(),
                    local_path: local.to_string_lossy().to_string(),
                    status: OfflineStatus::Downloading,
                    bytes: 0,
                    error: String::new(),
                    lines: Rc::new(Vec::new()),
                    loaded: false,
                    search_matches: Vec::new(),
                    current_match: 0,
                });
                idx += 1;
            }
        }
        self.offline_gen = self.offline_gen.wrapping_add(1);
        let generation = self.offline_gen;
        self.offline_viewer_open = true;
        self.offline_entry_open = false;
        self.picker_open = false;
        self.offline_sessions = sessions;
        self.offline_active = 0;
        self.offline_pending = self.offline_sessions.len();
        self.offline_first_shown = false;
        self.offline_error = None;
        self.offline_status = format!("正在并行下载 {} 个日志文件…", self.offline_sessions.len());
        self.offline_keyword.clear();
        self.offline_copying = false;
        self.offline_jump_line = None;
        self.offline_list_count = 0;
        self.offline_rendered_range = None;
        self.offline_scroll = VirtualListScrollHandle::new();
        let si = self.offline_search_input.clone();
        self.queue_input(&si, "");
        let ji = self.offline_jump_input.clone();
        self.queue_input(&ji, "");
        let to_spawn = self.offline_sessions.clone();
        for (i, s) in to_spawn.into_iter().enumerate() {
            let server_id = s.server_id.clone();
            let remote_path = s.remote_path.clone();
            let local_path = s.local_path.clone();
            let is_gz = historical && s.file_name.to_lowercase().ends_with(".gz");
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                let dl = core.sftp_download_to_local(&server_id, &remote_path, &local_path).await
                    .map_err(|e| format!("下载失败: {}", e))?;
                let bytes = dl.get("data").and_then(|d| d.get("bytesDownloaded")).and_then(Value::as_u64).unwrap_or(0);
                let mut final_path = local_path.clone();
                if is_gz {
                    let gz_path = local_path.clone();
                    let v = tokio::task::spawn_blocking(move || supertool_core::commands_cicd::gunzip_local_file_core(gz_path)).await
                        .map_err(|e| format!("解压失败: {}", e))?
                        .map_err(|e| format!("解压失败: {}", e))?;
                    final_path = v.get("data").and_then(|d| d.get("decompressedPath")).and_then(Value::as_str)
                        .map(str::to_string).ok_or_else(|| "解压失败: 返回缺少 decompressedPath".to_string())?;
                }
                let content = supertool_core::commands_logs::read_log_cache_file_core(final_path.clone()).await
                    .map_err(|e| format!("读取失败: {}", e))?;
                let lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
                Ok::<Value, String>(json!({"bytes": bytes, "localPath": final_path, "lines": lines}))
            }, move |res, app| {
                handle.update(app, |this, cx| {
                    if this.offline_gen != generation || !this.offline_viewer_open { return; }
                    if i >= this.offline_sessions.len() { return; }
                    match res {
                        Ok(v) => {
                            let lines: Vec<String> = v.get("lines").and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                                .unwrap_or_default();
                            {
                                let s = &mut this.offline_sessions[i];
                                s.status = OfflineStatus::Done;
                                s.bytes = v.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                                s.local_path = v.get("localPath").and_then(Value::as_str).unwrap_or(&s.local_path).to_string();
                                s.lines = Rc::new(lines);
                                s.loaded = true;
                                s.error.clear();
                            }
                            if !this.offline_keyword.is_empty() {
                                let matches = offline_matches(this.offline_sessions[i].lines.as_slice(), &this.offline_keyword);
                                this.offline_sessions[i].search_matches = matches;
                                this.offline_sessions[i].current_match = 0;
                            }
                            if !this.offline_first_shown {
                                this.offline_first_shown = true;
                                this.offline_active = i;
                                this.offline_scroll = VirtualListScrollHandle::new();
                                this.offline_list_count = 0;
                                this.offline_jump_line = None;
                            }
                        }
                        Err(e) => {
                            let s = &mut this.offline_sessions[i];
                            s.status = OfflineStatus::Failed;
                            s.error = e;
                        }
                    }
                    this.offline_pending = this.offline_sessions.iter()
                        .filter(|s| matches!(s.status, OfflineStatus::Pending | OfflineStatus::Downloading))
                        .count();
                    let done_count = this.offline_sessions.iter().filter(|s| s.status == OfflineStatus::Done).count();
                    if this.offline_pending == 0 {
                        if done_count > 0 {
                            let failed = this.offline_sessions.len() - done_count;
                            this.offline_status = if failed > 0 {
                                format!("已加载 {} 个文件，{} 个文件下载失败", done_count, failed)
                            } else {
                                format!("已加载 {} 个文件", done_count)
                            };
                        } else {
                            let errs: Vec<String> = this.offline_sessions.iter()
                                .filter(|s| !s.error.is_empty())
                                .map(|s| format!("{} · {}: {}", s.server_name, s.file_name, s.error))
                                .collect();
                            let msg = if errs.is_empty() { "所有节点下载失败".to_string() } else { format!("所有节点下载失败\n{}", errs.join("\n")) };
                            this.offline_error = Some(msg);
                            this.offline_status = "所有节点下载失败".into();
                        }
                    }
                    cx.notify();
                });
            });
        }
        cx.notify();
    }

    pub fn switch_offline_session(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.offline_sessions.len() || idx == self.offline_active { return; }
        self.offline_active = idx;
        self.offline_jump_line = None;
        self.offline_list_count = 0;
        self.offline_rendered_range = None;
        self.offline_scroll = VirtualListScrollHandle::new();
        if let Some(s) = self.offline_sessions.get(idx) {
            self.offline_status = format!("已切换节点：{} · {}", s.server_name, s.file_name);
        }
        cx.notify();
    }

    pub fn offline_search(&mut self, cx: &mut Context<Self>) {
        let kw = self.input_value(&self.offline_search_input, cx).trim().to_string();
        let active_loaded = self.offline_sessions.get(self.offline_active).map(|s| s.loaded).unwrap_or(false);
        if kw.is_empty() {
            self.offline_keyword.clear();
            self.offline_jump_line = None;
            for s in &mut self.offline_sessions {
                s.search_matches.clear();
                s.current_match = 0;
            }
            self.offline_status = "已清除搜索高亮".into();
            cx.notify();
            return;
        }
        if !active_loaded {
            let msg = self.offline_sessions.get(self.offline_active).map(|s| s.error.clone()).unwrap_or_default();
            self.offline_status = if msg.is_empty() {
                "当前节点尚未下载完成，无法搜索".into()
            } else {
                format!("当前节点下载失败: {}", msg)
            };
            cx.notify();
            return;
        }
        self.offline_keyword = kw;
        for s in &mut self.offline_sessions {
            if s.loaded {
                s.search_matches = offline_matches(s.lines.as_slice(), &self.offline_keyword);
                s.current_match = 0;
            } else {
                s.search_matches.clear();
                s.current_match = 0;
            }
        }
        let active_matches = self.offline_sessions.get(self.offline_active).map(|s| s.search_matches.clone()).unwrap_or_default();
        if active_matches.is_empty() {
            self.offline_jump_line = None;
            self.offline_status = "当前节点未找到匹配".into();
        } else {
            let line = active_matches[0];
            self.offline_jump_line = Some(line);
            self.offline_scroll.scroll_to_item(line, ScrollStrategy::Center);
            self.offline_status = format!("找到 {} 个匹配", active_matches.len());
        }
        cx.notify();
    }

    pub fn offline_prev_match(&mut self, cx: &mut Context<Self>) {
        let active = self.offline_active;
        let (line, idx, total) = {
            let Some(s) = self.offline_sessions.get_mut(active) else { return; };
            if s.search_matches.is_empty() { return; }
            let total = s.search_matches.len();
            let idx = (s.current_match + total - 1) % total;
            s.current_match = idx;
            (s.search_matches[idx], idx, total)
        };
        self.offline_jump_line = Some(line);
        self.offline_scroll.scroll_to_item(line, ScrollStrategy::Center);
        self.offline_status = format!("匹配 {}/{} · 第 {} 行", idx + 1, total, line + 1);
        cx.notify();
    }

    pub fn offline_next_match(&mut self, cx: &mut Context<Self>) {
        let active = self.offline_active;
        let (line, idx, total) = {
            let Some(s) = self.offline_sessions.get_mut(active) else { return; };
            if s.search_matches.is_empty() { return; }
            let total = s.search_matches.len();
            let idx = (s.current_match + 1) % total;
            s.current_match = idx;
            (s.search_matches[idx], idx, total)
        };
        self.offline_jump_line = Some(line);
        self.offline_scroll.scroll_to_item(line, ScrollStrategy::Center);
        self.offline_status = format!("匹配 {}/{} · 第 {} 行", idx + 1, total, line + 1);
        cx.notify();
    }

    pub fn offline_jump(&mut self, cx: &mut Context<Self>) {
        let total = self.offline_sessions.get(self.offline_active).map(|s| s.lines.len()).unwrap_or(0);
        if total == 0 {
            self.offline_status = "当前节点没有日志可跳转".into();
            cx.notify();
            return;
        }
        let raw = self.input_value(&self.offline_jump_input, cx);
        match parse_line_jump(&raw, total) {
            Some(idx) => {
                self.offline_jump_line = Some(idx);
                self.offline_scroll.scroll_to_item(idx, ScrollStrategy::Center);
                self.offline_status = format!("已跳转到第 {} 行", idx + 1);
            }
            None => {
                self.offline_jump_line = None;
                self.offline_status = format!("行号无效：请输入 1-{} 之间的整数", total);
            }
        }
        cx.notify();
    }

    pub fn copy_offline_all(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.offline_sessions.get(self.offline_active).cloned() else {
            self.offline_status = "复制失败: 尚未选择日志".into();
            cx.notify();
            return;
        };
        if !s.loaded || s.local_path.is_empty() {
            self.offline_status = if !s.error.is_empty() {
                format!("复制失败: {}", s.error)
            } else {
                "复制失败: 日志尚未下载完成".into()
            };
            cx.notify();
            return;
        }
        if self.offline_copying { return; }
        self.offline_copying = true;
        self.offline_status = "正在复制完整日志…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let path = s.local_path.clone();
        let generation = self.offline_gen;
        bridge.request(cx, move |_core| async move {
            supertool_core::commands_logs::read_log_cache_file_core(path).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if this.offline_gen != generation { return; }
                this.offline_copying = false;
                match res {
                    Ok(content) => {
                        let bytes = content.len();
                        let _ = this.window.update(cx, |_, _, app| {
                            app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(content));
                        });
                        this.offline_status = format!("已复制完整日志（{} 字节）", bytes);
                    }
                    Err(e) => {
                        this.offline_status = format!("复制失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn close_offline_viewer(&mut self, cx: &mut Context<Self>) {
        self.offline_gen = self.offline_gen.wrapping_add(1);
        self.offline_viewer_open = false;
        self.offline_sessions.clear();
        self.offline_pending = 0;
        self.offline_first_shown = false;
        self.offline_error = None;
        self.offline_status.clear();
        self.offline_keyword.clear();
        self.offline_copying = false;
        self.offline_jump_line = None;
        self.offline_list_count = 0;
        self.offline_rendered_range = None;
        self.offline_scroll = VirtualListScrollHandle::new();
        let si = self.offline_search_input.clone();
        self.queue_input(&si, "");
        let ji = self.offline_jump_input.clone();
        self.queue_input(&ji, "");
        cx.notify();
    }

    pub fn open_new_preset_form(&mut self, cx: &mut Context<Self>) {
        self.editing_preset_id = None;
        self.preset_form_open = true;
        self.form_log_type = "file".into();
        self.f_server_ids.clear();
        let mut exp: HashSet<String> = self.expanded_server_groups.clone();
        exp.insert("__ungrouped__".into());
        for g in &self.server_groups { exp.insert(g.id.clone()); }
        self.expanded_server_groups = exp;
        self.needs_dropdown_sync = true;
        let e = self.f_name.clone(); self.queue_input(&e, "");
        let e = self.f_group.clone(); self.queue_input(&e, "未分组");
        let e = self.f_keywords.clone(); self.queue_input(&e, "");
        let e = self.f_max_lines.clone(); self.queue_input(&e, "2000");
        let e = self.f_path.clone(); self.queue_textarea(&e, "");
        cx.notify();
    }

    pub fn open_edit_preset_form(&mut self, preset: LogPreset, cx: &mut Context<Self>) {
        self.editing_preset_id = Some(preset.id.clone());
        self.preset_form_open = true;
        self.form_log_type = preset.log_type.clone();
        self.f_server_ids = preset.server_ids.clone();
        let mut exp: HashSet<String> = self.expanded_server_groups.clone();
        exp.insert("__ungrouped__".into());
        for g in &self.server_groups { exp.insert(g.id.clone()); }
        self.expanded_server_groups = exp;
        self.needs_dropdown_sync = true;
        let name = preset.name.clone(); let group = preset.group.clone();
        let kws = preset.keyword_summary(); let maxl = preset.max_lines.to_string(); let path = preset.log_path.clone();
        let e = self.f_name.clone(); self.queue_input(&e, &name);
        let e = self.f_group.clone(); self.queue_input(&e, &group);
        let e = self.f_keywords.clone(); self.queue_input(&e, &kws);
        let e = self.f_max_lines.clone(); self.queue_input(&e, &maxl);
        let e = self.f_path.clone(); self.queue_textarea(&e, &path);
        cx.notify();
    }

    pub fn save_preset_form(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.f_name, cx).trim().to_string();
        if name.is_empty() {
            self.status = "请输入预设名称".into();
            cx.notify();
            return;
        }
        let group_raw = self.input_value(&self.f_group, cx).trim().to_string();
        let group = if group_raw.is_empty() { "未分组".to_string() } else { group_raw };
        let log_path = self.textarea_value(&self.f_path, cx);
        let keywords = split_keywords(&self.input_value(&self.f_keywords, cx));
        let max_lines = self.input_value(&self.f_max_lines, cx).trim().parse::<i64>().unwrap_or(2000);
        let payload = json!({
            "name": name,
            "presetGroup": group,
            "serverIds": self.f_server_ids,
            "logPath": log_path,
            "logType": self.form_log_type,
            "keywords": keywords,
            "maxLines": max_lines,
        });
        let edit_id = self.editing_preset_id.clone();
        self.status = "正在保存预设…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            if let Some(id) = edit_id { core.update_log_preset(&id, payload).await }
            else { core.add_log_preset(payload).await }
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(_) => {
                        this.preset_form_open = false;
                        this.editing_preset_id = None;
                        this.status_after_reload = Some("预设已保存".into());
                        this.reload(cx);
                    }
                    Err(e) => {
                        this.status = format!("保存预设失败: {}", e);
                        cx.notify();
                    }
                }
            });
        });
    }

    pub fn execute_delete(&mut self, cx: &mut Context<Self>) {
        let Some((id, _name)) = self.confirm_delete.take() else { return; };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let del_id_cb = id.clone();
        self.status_after_reload = Some("预设已删除".into());
        self.status = "正在删除预设…".into();
        cx.notify();
        bridge.request(cx, move |core| async move {
            core.delete_log_preset(&id).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(_) => {
                        if this.selected_preset_id.as_deref() == Some(del_id_cb.as_str()) {
                            this.stop_stream_internal();
                            this.selected_preset_id = None;
                            this.lines.clear();
                            this.has_searched = false;
                            this.summary_rows.clear();
                            this.summary_total = 0;
                            this.needs_dropdown_sync = true;
                        }
                        this.reload(cx);
                    }
                    Err(e) => {
                        this.status_after_reload = None;
                        this.status = format!("删除预设失败: {}", e);
                        cx.notify();
                    }
                }
            });
        });
    }

    fn display_lines(&self) -> Vec<LogLine> {
        let keywords: Vec<String> = self.selected_preset()
            .map(|p| p.keywords.iter().map(|k| k.to_lowercase()).filter(|k| !k.is_empty()).collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        for l in &self.lines {
            if self.mode == QueryMode::Stream && !keywords.is_empty()
                && !keywords.iter().any(|k| l.content.to_lowercase().contains(k)) { continue; }
            if let Some(sf) = &self.server_filter {
                if &l.server_id != sf { continue; }
            }
            if self.level_filter != LogLevel::All && l.level != self.level_filter { continue; }
            out.push(l.clone());
        }
        out
    }
}

fn render_styled_segments(segs: Vec<StyledSeg>, container_id: String, seg_prefix: String) -> gpui_kit::AnyElement {
    h_flex().id(ElementId::Name(container_id.into()))
        .flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().gap_0()
        .children(segs.into_iter().enumerate().map(move |(si, seg)| {
            let mut label = Label::new(seg.text)
                .text_xs()
                .text_color(tinted(seg.color, seg.alpha.max(0.01)))
                .whitespace_nowrap()
                .id(ElementId::Name(format!("{}-{}", seg_prefix, si).into()));
            if seg.bold { label = label.font_weight(gpui_kit::FontWeight::BOLD); }
            if seg.italic { label = label.italic(); }
            if seg.underline { label = label.underline(); }
            if seg.strike { label = label.line_through(); }
            if let Some((bg_hex, bg_alpha)) = seg.bg {
                div().bg(tinted(bg_hex, bg_alpha)).rounded(px(2.)).child(label).into_any_element()
            } else {
                label.into_any_element()
            }
        }))
        .into_any_element()
}

/// 用单个 StyledText + highlight runs 渲染整行（保留 token/ANSI 颜色、粗斜体、下划线、删除线、mark 底色），
/// 让 GPUI 原生按可用宽度自动换行（对齐原版 `whitespace-pre-wrap break-all`，避免长行信息被裁掉）。
fn render_styled_text(segs: Vec<StyledSeg>) -> gpui_kit::AnyElement {
    let mut full = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(segs.len());
    for seg in segs {
        if seg.text.is_empty() { continue; }
        let start = full.len();
        full.push_str(&seg.text);
        let end = full.len();
        let fg = tinted(seg.color, seg.alpha.max(0.01));
        let hs = HighlightStyle {
            color: Some(fg),
            font_weight: if seg.bold { Some(gpui_kit::FontWeight::BOLD) } else { None },
            font_style: if seg.italic { Some(FontStyle::Italic) } else { None },
            background_color: seg.bg.map(|(hex, alpha)| tinted(hex, alpha)),
            underline: if seg.underline { Some(UnderlineStyle { thickness: px(1.), color: Some(fg), wavy: false }) } else { None },
            strikethrough: if seg.strike { Some(StrikethroughStyle { thickness: px(1.), color: Some(fg) }) } else { None },
            fade_out: None,
        };
        highlights.push((start..end, hs));
    }
    div().flex_1().min_w(px(0.)).whitespace_normal().line_height(rems(1.25))
        .child(StyledText::new(full).with_highlights(highlights))
        .into_any_element()
}

/// 主日志区文本可用宽度的保守下界：逐项扣除 shell 侧栏(232)、logs 根 padding(24)、
/// 输出边框(2)、行区 padding(16)、行 padding(8)、`[节点]` 列上限(160)、列间 gap(8/16)、
/// 搜索行号列(50+gap8)、滚动条(14) 与安全余量(18)，保证 shape_text 计算宽度 <= 实际文本区宽度。
fn main_text_wrap_width(viewport_w: f32, sidebar_extra: f32, search_mode: bool) -> f32 {
    let search_extra = if search_mode { 50.0 + 8.0 } else { 0.0 };
    (viewport_w - 232.0 - 24.0 - 2.0 - 16.0 - 8.0 - 160.0 - 8.0 - 14.0 - 18.0 - sidebar_extra - search_extra).max(180.0)
}

/// 逐行计算换行后的真实行高（保持虚拟滚动）；使用 GPUI 自身的 shape_text 与**与渲染同源的**
/// `StyledSeg` 字体 runs（含 bold/italic/ANSI 样式）测量，宽度取 `main_text_wrap_width`
/// 的保守下界，确保测量行数 >= StyledText 实际行数，内容完整可见且不重叠下一行。
fn wrapped_row_sizes(window: &Window, lines: &[LogLine], wrap_width: Pixels, keyword: &str) -> Rc<Vec<Size<Pixels>>> {
    let rem = window.rem_size();
    let font_size = rem * 0.75;
    let line_height = rem * 1.25;
    let base_style = window.text_style();
    let light = super::ui_style::is_light_mode();
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        // 快速路径：极短且确定单行的行无需正则/styled 解析
        let cols = unicode_width::UnicodeWidthStr::width(line.content.as_str());
        let n_lines = if (cols as f32) * 8.2 <= wrap_width.as_f32() - 12.0 {
            1usize
        } else {
            let segs = styled_segments_for(&line.content, keyword, light);
            let mut runs: Vec<TextRun> = Vec::with_capacity(segs.len());
            let mut covered = 0usize;
            for seg in &segs {
                if seg.text.is_empty() { continue; }
                covered += seg.text.len();
                let mut run = base_style.to_run(seg.text.len());
                if seg.bold { run.font.weight = gpui_kit::FontWeight::BOLD; }
                if seg.italic { run.font.style = FontStyle::Italic; }
                runs.push(run);
            }
            if covered != line.content.len() || runs.is_empty() {
                runs = vec![base_style.to_run(line.content.len())];
            }
            match window.text_system().shape_text(
                SharedString::from(line.content.clone()),
                font_size,
                &runs,
                Some(wrap_width),
                None,
            ) {
                Ok(shaped) => shaped.iter().map(|w| w.wrap_boundaries().len() + 1).sum::<usize>().max(1),
                Err(_) => 1,
            }
        };
        let h = (line_height * n_lines as f32 + px(2.)).max(px(LOG_ROW_HEIGHT));
        out.push(size(px(0.), h));
    }
    Rc::new(out)
}

pub fn match_indices(lines: &[LogLine]) -> Vec<usize> {
    lines.iter().enumerate().filter(|(_, l)| l.is_match).map(|(i, _)| i).collect()
}

impl Render for LogsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = window.window_handle();
        if !self.pending_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_inputs);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if !self.pending_textareas.is_empty() {
            let items = std::mem::take(&mut self.pending_textareas);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if self.needs_dropdown_sync {
            self.needs_dropdown_sync = false;
            self.sync_dropdowns(window, cx);
        }
        let display_lines = self.display_lines();
        let match_idx = match_indices(&display_lines);
        let match_count = match_idx.len();
        let current_match_row = match_idx.get(self.current_match_index.min(match_count.saturating_sub(1))).copied();
        let selected_preset = self.selected_preset();
        let selected_name = selected_preset.as_ref().map(|p| p.name.clone());
        let preset_server_count = selected_preset.as_ref().map(|p| p.server_ids.len()).unwrap_or(0);
        let selected_keywords = selected_preset.as_ref().map(|p| p.keywords.clone()).unwrap_or_default();

        // ---------- 左侧 220px 查询预设栏 ----------
        let mut sidebar = card("logs-presets").w(px(220.)).flex_shrink_0().h_full().flex().flex_col().gap_2().overflow_y_scrollbar()
            .child(Label::new("查询预设").text_xs().text_color(super::ui_style::muted_c()));
        if self.presets_loading && self.presets.is_empty() {
            sidebar = sidebar.child(v_flex().gap_2().py_1()
                .child(Label::new("加载预设中…").text_xs().text_color(super::ui_style::muted_c()).id("logs-loading")));
        } else if self.presets.is_empty() {
            if self.servers.is_empty() {
                sidebar = sidebar.child(v_flex().gap_1().py_3().items_center()
                    .child(Label::new("尚未配置服务器").text_xs().text_color(super::ui_style::text_c()))
                    .child(Label::new("日志聚合需要先添加 SSH 服务器：").text_xs().text_color(super::ui_style::muted_c())));
            } else {
                sidebar = sidebar.child(v_flex().gap_1().py_3().items_center()
                    .child(Label::new("暂无预设，点击上方按钮添加").text_xs().text_color(super::ui_style::muted_c()).id("logs-no-presets")));
            }
        }
        let selected_id = self.selected_preset_id.clone();
        let streaming_now = self.streaming;
        for (gi, (gname, items)) in group_presets(&self.presets).into_iter().enumerate() {
            let collapsed = self.collapsed_preset_groups.contains(&gname);
            let gname_click = gname.clone();
            let mut node = v_flex().gap_0p5().id(ElementId::Name(format!("logs-preset-group-{}", gi).into()))
                .child(h_flex().id(ElementId::Name(format!("logs-group-head-{}", gi).into())).gap_1().items_center().px(px(4.)).py(px(3.)).rounded(px(4.))
                    .child(div().w(px(3.)).h(px(12.)).rounded(px(2.)).bg(tone_c(group_style_color(&gname))))
                    .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(gname.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                    .child(Label::new(items.len().to_string()).text_xs().text_color(super::ui_style::muted_c()))
                    .on_click(cx.listener(move |v, _, _, cx| v.toggle_preset_group(gname_click.clone(), cx))));
            if !collapsed {
                for p in items {
                    let selected = selected_id.as_deref() == Some(p.id.as_str());
                    let bg = if selected { tinted(super::ui_style::primary_hex(), 0.16) } else { super::ui_style::card_bg() };
                    let p_sel = p.clone();
                    let p_edit = p.clone();
                    let del_id = p.id.clone();
                    let del_name = p.name.clone();
                    let active_dot = streaming_now && selected;
                    let row = h_flex().id(ElementId::Name(format!("logs-preset-{}", p.id).into())).gap_1().items_center()
                        .px(px(6.)).py(px(4.)).rounded(px(4.)).bg(bg)
                        .child(v_flex().id(ElementId::Name(format!("logs-preset-main-{}", p.id).into())).flex_1().gap_0p5()
                            .on_click(cx.listener(move |v, _, _, cx| v.select_preset(p_sel.clone(), cx)))
                            .child(h_flex().gap_1().items_center()
                                .when(active_dot, |q| q.child(Label::new("●").text_xs().text_color(tone_c(0x4ade80))))
                                .child(Label::new(p.name.clone()).text_xs().text_color(if selected { super::ui_style::primary_c() } else { super::ui_style::text_c() }))
                                .child(div().flex_1())
                                .child(Label::new(format!("{}节点", p.server_ids.len())).text_xs().text_color(super::ui_style::muted_c()))))
                        .child(Button::new(ElementId::Name(format!("logs-preset-edit-{}", p.id).into())).ghost().xsmall().label("✎")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_edit_preset_form(p_edit.clone(), cx))))
                        .child(Button::new(ElementId::Name(format!("logs-preset-del-{}", p.id).into())).ghost().xsmall().label("×")
                            .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some((del_id.clone(), del_name.clone())); cx.notify(); })));
                    node = node.child(row);
                }
            }
            sidebar = sidebar.child(node);
        }

        // ---------- 顶部模式切换栏（顺序：预设列表开关 / 流式查询 / 日志搜索 / + 新增预设） ----------
        let toggle_label: String = format!("{} {}", if self.sidebar_visible { "◀" } else { "▶" },
            selected_name.clone().unwrap_or_else(|| "预设列表".into()));
        let mode_bar = h_flex().id("logs-mode-bar").gap_2().items_center().flex_wrap()
            .px(px(12.)).py(px(6.)).border_b_1().border_color(super::ui_style::border_c())
            .when(!self.fullscreen, |q| q.child(
                secondary_btn("logs-toggle-sidebar").xsmall().label(toggle_label)
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_sidebar(cx)))))
            .child(h_flex().id("logs-mode-seg").gap_0().rounded(px(6.)).border_1().border_color(super::ui_style::border_c())
                .child(chip_btn("logs-mode-stream", "流式查询", self.mode == QueryMode::Stream).xsmall()
                    .on_click(cx.listener(|v, _, _, cx| v.switch_mode(QueryMode::Stream, cx))))
                .child(chip_btn("logs-mode-search", "日志搜索", self.mode == QueryMode::Search).xsmall()
                    .on_click(cx.listener(|v, _, _, cx| v.switch_mode(QueryMode::Search, cx)))))
            .child(primary_btn("logs-new-preset").xsmall().label("+ 新增预设")
                .on_click(cx.listener(|v, _, _, cx| v.open_new_preset_form(cx))));

        // ---------- 搜索模式条件行（关键字 / 上下文行数 / 时间范围下拉 / 搜索按钮） ----------
        let mut search_row: Option<gpui_kit::AnyElement> = None;
        if self.mode == QueryMode::Search {
            let ctx_hint: String = if self.search_context == 0 { "精确匹配".into() } else { format!("匹配行上下各 {} 行", self.search_context) };
            let mut row = h_flex().id("logs-search-row").gap_2().items_center().flex_wrap()
                .px(px(12.)).py(px(6.)).border_b_1().border_color(super::ui_style::border_c())
                .child(Input::new(&self.keyword_input).w(px(320.)))
                .child(Label::new("上下文行数").text_xs().text_color(super::ui_style::muted_c()))
                .child(chip_btn("logs-context-0", "0行", self.search_context == 0).xsmall()
                    .on_click(cx.listener(|v, _, _, cx| v.set_search_context(0, cx))))
                .child(chip_btn("logs-context-10", "±10行", self.search_context == 10).xsmall()
                    .on_click(cx.listener(|v, _, _, cx| v.set_search_context(10, cx))))
                .child(Input::new(&self.search_context_input).w(px(60.)))
                .child(Label::new(ctx_hint).text_xs().text_color(super::ui_style::muted_c()))
                .child(div().w(px(110.)).flex_shrink_0().child(self.d_scope.element("logs-scope-select", 110.)));
            if self.search_scope == "days" {
                row = row.child(Input::new(&self.search_days_input).w(px(58.)))
                    .child(Label::new("天").text_xs().text_color(super::ui_style::muted_c()))
                    .child(h_flex().gap_1().items_center()
                        .child(Checkbox::new("logs-stat-by-day").checked(self.stat_by_day)
                            .on_click(cx.listener(|v, _, _, cx| { v.stat_by_day = !v.stat_by_day; cx.notify(); })))
                        .child(Label::new("按天统计").text_xs().text_color(super::ui_style::muted_c())));
            } else if self.search_scope == "date" {
                row = row.child(Input::new(&self.search_date_input).w(px(120.)));
            }
            let search_label: String = if self.is_searching { "搜索中...".into() } else { "搜索".into() };
            row = row.child(primary_btn("logs-do-search").xsmall().label(search_label)
                .on_click(cx.listener(|v, _, _, cx| v.do_search(cx))));
            search_row = Some(row.into_any_element());
        }

        // ---------- 状态条 ----------
        let main_rendered = self.main_rendered_range.as_ref().map(|r| r.len()).unwrap_or(0);
        let rendered_suffix = if display_lines.is_empty() { String::new() } else { format!(" · 视口渲染 {} 行", main_rendered) };
        let line_count_text: String = if self.mode == QueryMode::Stream && !selected_keywords.is_empty() {
            format!("{} 行 / {} 全部{}", display_lines.len(), self.lines.len(), rendered_suffix)
        } else if self.mode == QueryMode::Search && self.has_searched {
            format!("{} 个匹配 / {} 行{}", match_count, display_lines.len(), rendered_suffix)
        } else {
            format!("{} 行{}", display_lines.len(), rendered_suffix)
        };
        let current_pos: usize = if match_count > 0 { self.current_match_index.min(match_count - 1) + 1 } else { 0 };
        let mut status_left = h_flex().gap_1().items_center().flex_wrap()
            .child(Label::new(line_count_text).text_xs().text_color(super::ui_style::muted_c()));
        if self.mode == QueryMode::Search && self.has_searched {
            let max_len = match_count;
            status_left = status_left
                .child(Button::new("logs-prev-match").ghost().xsmall().label("▲")
                    .on_click(cx.listener(|v, _, _, cx| v.prev_match(cx))))
                .child(Label::new(format!("{}/{}", current_pos, match_count)).text_xs().text_color(super::ui_style::muted_c()))
                .child(Button::new("logs-next-match").ghost().xsmall().label("▼")
                    .on_click(cx.listener(move |v, _, _, cx| v.next_match(cx, max_len))));
        }
        if !self.active_servers.is_empty() {
            status_left = status_left.child(Label::new(format!("● {} 个节点在线", self.active_servers.len()))
                .text_xs().text_color(tone_c(0x22c55e)));
        }
        if let Some(name) = selected_name.clone() {
            status_left = status_left.child(Label::new(format!("🔖 {}", name)).text_xs().text_color(super::ui_style::primary_c()));
        }
        let mut status_right = h_flex().gap_2().items_center()
            .child(Label::new("级别").text_xs().text_color(super::ui_style::muted_c()))
            .child(div().w(px(105.)).flex_shrink_0().child(self.d_level.element("logs-level-select", 105.)));
        if preset_server_count > 1 {
            status_right = status_right.child(div().w(px(140.)).flex_shrink_0().child(self.d_server_filter.element("logs-server-filter", 140.)));
        }
        if self.streaming {
            status_right = status_right.child(danger_btn("logs-stop").xsmall().label("终止")
                .on_click(cx.listener(|v, _, _, cx| v.stop_query(cx))));
        } else if selected_preset.is_some() && self.mode == QueryMode::Stream && !self.lines.is_empty() {
            status_right = status_right.child(primary_btn("logs-resume").xsmall().label("继续")
                .on_click(cx.listener(|v, _, _, cx| v.resume_query(cx))));
        }
        let fullscreen_label: String = if self.fullscreen { "退出全屏".into() } else { "全屏".into() };
        status_right = status_right
            .child(secondary_btn("logs-clear").xsmall().label("清除")
                .on_click(cx.listener(|v, _, _, cx| v.clear_logs(cx))));
        if selected_preset.as_ref().map(|p| p.log_type == "file").unwrap_or(false) {
            status_right = status_right.child(secondary_btn("logs-offline").xsmall().label("离线查看")
                .on_click(cx.listener(|v, _, _, cx| v.open_offline_entry(cx))));
        }
        status_right = status_right
            .child(secondary_btn("logs-fullscreen").xsmall().label(fullscreen_label)
                .on_click(cx.listener(|v, _, _, cx| { v.fullscreen = !v.fullscreen; cx.notify(); })));
        let status_bar = h_flex().id("logs-status-bar").gap_2().items_center().justify_between().flex_wrap()
            .px(px(12.)).py(px(4.)).border_b_1().border_color(super::ui_style::border_c())
            .child(status_left).child(status_right);

        let keyword_hl = self.search_keyword.clone();
        let search_mode = self.mode == QueryMode::Search;
        let mut lines_area = v_flex().id("logs-lines").flex_1().min_h(px(200.)).flex().flex_col().overflow_hidden()
            .px(px(8.)).py(px(4.)).bg(super::ui_style::surface_alt_c());
        if !self.summary_rows.is_empty() {
            let mut summary = v_flex().id("logs-summary").flex_shrink_0().gap_1().px(px(10.)).py(px(6.))
                .border_b_1().border_color(super::ui_style::border_c())
                .child(h_flex().gap_2().items_center()
                    .child(Label::new("按天命中统计").text_sm().text_color(super::ui_style::text_c()))
                    .child(Label::new(format!("合计 {} 行", self.summary_total)).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(format!("（{} 天有命中，点「查这天」看明细）", self.summary_rows.len())).text_xs().text_color(super::ui_style::muted_c())));
            for (i, r) in self.summary_rows.clone().iter().enumerate() {
                let files = r.files.join(" · ");
                let date = r.date.clone();
                summary = summary.child(h_flex().id(ElementId::Name(format!("logs-summary-row-{}", i).into())).gap_3().items_center()
                    .px(px(4.)).py(px(2.))
                    .child(Label::new(r.date.clone()).text_xs().text_color(super::ui_style::text_c()).w(px(90.)))
                    .child(Label::new(format!("{} 行", r.matches)).text_xs().text_color(super::ui_style::text_c()).w(px(64.)))
                    .child(Label::new(files).text_xs().text_color(super::ui_style::muted_c()).flex_1())
                    .child(secondary_btn(ElementId::Name(format!("logs-drill-{}", i).into())).xsmall().label("查这天")
                        .on_click(cx.listener(move |v, _, _, cx| v.drill_day(date.clone(), cx)))));
            }
            lines_area = lines_area.child(summary);
        }

        let has_stream_error = self.stream_error.is_some();
        let mut body = div().id("logs-body").relative().flex_1().min_h(px(0.)).w_full().flex().flex_col().overflow_hidden();
        if let Some(err) = self.stream_error.clone() {
            body = body.child(v_flex().id("logs-stream-error").flex_shrink_0().gap_1().mx(px(4.)).my(px(4.)).px(px(10.)).py(px(6.))
                .rounded(px(4.)).border_1().border_color(super::ui_style::error_c())
                .bg(tinted(theme_tone(0xf87171), 0.08))
                .child(Label::new(format!("日志流错误：{}", err)).text_xs().text_color(super::ui_style::error_c()).id("logs-stream-error-text")));
        }
        let display_empty = display_lines.is_empty();
        if display_empty && !self.streaming && !self.has_searched && !has_stream_error {
            let (title, sub, icon) = if self.mode == QueryMode::Stream {
                ("选择左侧预设开始查询日志", "流式模式实时追加输出，自动滚到最新", "▤")
            } else {
                ("输入关键字后点击搜索", "搜索模式按时间倒序返回匹配行", "⌕")
            };
            body = body.child(v_flex().id("logs-empty").flex_1().gap_2().items_center().justify_center().py(px(60.))
                .child(Label::new(icon).text_size(px(36.)).text_color(super::ui_style::code_muted_c()))
                .child(Label::new(title).text_sm().text_color(super::ui_style::code_muted_c()))
                .child(Label::new(sub).text_xs().text_color(super::ui_style::code_muted_c())));
        }
        if self.mode == QueryMode::Search && !self.search_keyword.trim().is_empty()
            && !self.is_searching && display_empty && self.has_searched && self.summary_rows.is_empty()
        {
            let (msg, msg_color) = if self.search_failed {
                ("搜索未成功（服务器不可达或执行失败），结果不可用 —— 请查看错误提示", super::ui_style::error_c())
            } else if self.search_partial_failed {
                ("部分节点检索失败，结果不代表全貌 —— 请查看下方错误提示", tone_c(0xf59e0b))
            } else {
                ("未找到匹配结果", super::ui_style::code_muted_c())
            };
            body = body.child(v_flex().id("logs-no-match").flex_1().gap_2().items_center().justify_center().py(px(60.))
                .child(Label::new(msg).text_sm().text_color(msg_color)));
        }
        let at_bottom = {
            let max_off = self.main_scroll.max_offset().y;
            max_off <= px(0.) || (-self.main_scroll.offset().y) >= (max_off - px(8.))
        };
        if !display_empty {
            let viewport_w = window.viewport_size().width.as_f32();
            let sidebar_extra = if self.sidebar_visible && !self.fullscreen { 232.0 } else { 0.0 };
            let wrap_w = main_text_wrap_width(viewport_w, sidebar_extra, search_mode);
            let sizes_key = (search_mode, (wrap_w * 2.0).round() as i32);
            if self.main_sizes_dirty || self.main_sizes_key != Some(sizes_key)
                || self.main_list_count != display_lines.len() || self.main_item_sizes.len() != display_lines.len()
            {
                self.main_sizes_dirty = false;
                self.main_sizes_key = Some(sizes_key);
                self.main_list_count = display_lines.len();
                self.main_item_sizes = wrapped_row_sizes(window, &display_lines, px(wrap_w), &keyword_hl);
            }
            let item_sizes = self.main_item_sizes.clone();
            let row_sizes = self.main_item_sizes.clone();
            let main_handle = self.main_scroll.clone();
            let lines_snap: Rc<Vec<LogLine>> = Rc::new(display_lines);
            let keyword_snap = keyword_hl.clone();
            let current_row = current_match_row;
            let vlist = v_virtual_list(cx.entity(), "logs-virtual-list", item_sizes, move |view, range, window, cx| {
                if view.main_rendered_range.as_ref() != Some(&range) {
                    view.main_rendered_range = Some(range.clone());
                    let entity_id = cx.entity().entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(entity_id));
                }
                let mut out: Vec<gpui_kit::AnyElement> = Vec::with_capacity(range.len());
                for i in range {
                    let Some(line) = lines_snap.get(i) else { continue; };
                    let is_current = current_row == Some(i);
                    let row_h = row_sizes.get(i).map(|s| s.height).unwrap_or(px(LOG_ROW_HEIGHT));
                    let mut row = h_flex().id(ElementId::Name(format!("logs-line-{}", i).into()))
                        .h(row_h).w_full().flex_shrink_0().gap_2().items_start().px(px(4.)).py(px(1.))
                        .rounded(px(2.))
                        .when(is_current, |r| r.bg(tinted(super::ui_style::primary_hex(), 0.14)).border_l_4().border_color(super::ui_style::primary_c()))
                        .when(!is_current && line.is_match, |r| r.bg(tinted(theme_tone(0xf59e0b), 0.10)).border_l_4().border_color(tone_c(0xf59e0b)));
                    if search_mode {
                        row = row.child(Label::new(line.line_num.clone().unwrap_or_default()).text_xs()
                            .text_color(super::ui_style::code_muted_c()).w(px(50.)).whitespace_nowrap()
                            .id(ElementId::Name(format!("logs-num-{}", i).into())));
                    }
                    row = row.child(Label::new(format!("[{}]", line.server_name)).text_xs()
                        .text_color(tone_c(server_palette_color(&line.server_id))).min_w(px(80.)).max_w(px(160.))
                        .whitespace_nowrap()
                        .id(ElementId::Name(format!("logs-srv-{}", i).into())));
                    let segs = styled_segments(&line.content, &keyword_snap);
                    row = row.child(render_styled_text(segs));
                    out.push(row.into_any_element());
                }
                out
            }).track_scroll(&main_handle);
            body = body.child(div().id("logs-virtual-wrap").relative().flex_1().min_h(px(0.)).w_full().overflow_hidden()
                .child(vlist)
                .child(Scrollbar::vertical(&main_handle).viewport_from_layout()));
            if self.mode == QueryMode::Stream && !at_bottom {
                body = body.child(div().id("logs-scroll-bottom-wrap").absolute().bottom(px(10.)).right(px(14.))
                    .child(primary_btn("logs-scroll-bottom").xsmall().rounded_full().label("↓ 回到底部")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.follow_tail = true;
                            v.main_scroll.scroll_to_bottom();
                            cx.notify();
                        }))));
            }
        }
        lines_area = lines_area.child(body);

        let output = v_flex().id("logs-output").flex_1().min_w(px(0.)).h_full().flex().flex_col().overflow_hidden()
            .border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg()).rounded(px(8.))
            .child(mode_bar)
            .when_some(search_row, |q, s| q.child(s))
            .child(status_bar)
            .child(lines_area)
            .child({
                let status_err = self.status.contains("失败") || self.status.contains("错误");
                Label::new(self.status.clone()).text_xs()
                    .text_color(if status_err { super::ui_style::error_c() } else { super::ui_style::muted_c() })
                    .px(px(12.)).py(px(4.))
            });

        let mut main = h_flex().id("logs-main").flex_1().min_h(px(0.)).gap_3().items_start();
        if self.sidebar_visible && !self.fullscreen { main = main.child(sidebar); }
        main = main.child(output);
        let mut root = v_flex().id("logs-root").size_full().relative().bg(super::ui_style::page_bg())
            .flex().flex_col().gap_3().p_3().overflow_hidden().child(main);

        // ---------- 新增/编辑预设居中 Modal（680px，对齐原版） ----------
        if self.preset_form_open {
            let tree_rows = flatten_server_tree(&self.servers, &self.server_groups, &self.expanded_server_groups);
            let selected_server_ids = self.f_server_ids.clone();
            let tree_elems: Vec<gpui_kit::AnyElement> = tree_rows.into_iter().map(|row| match row {
                ServerTreeRow::Group { id, name, depth, count, collapsed } => {
                    let h_id = id.clone();
                    h_flex().id(ElementId::Name(format!("logs-srv-grp-{}", id).into())).gap_1().items_center()
                        .pl(px(depth as f32 * 14.)).py(px(3.))
                        .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new(name).text_xs().text_color(super::ui_style::text_c()).flex_1())
                        .child(Label::new(format!("{}台", count)).text_xs().text_color(super::ui_style::muted_c()))
                        .on_click(cx.listener(move |v, _, _, cx| v.toggle_form_server_group(h_id.clone(), cx)))
                        .into_any_element()
                }
                ServerTreeRow::Server { id, name, host, port, depth } => {
                    let checked = selected_server_ids.contains(&id);
                    let sid = id.clone();
                    h_flex().id(ElementId::Name(format!("logs-srv-row-{}", id).into())).gap_2().items_center()
                        .pl(px(depth as f32 * 14. + 12.)).py(px(2.))
                        .child(Checkbox::new(ElementId::Name(format!("logs-srv-check-{}", id).into())).checked(checked)
                            .on_click(cx.listener(move |v, _, _, cx| v.toggle_form_server(sid.clone(), cx))))
                        .child(Label::new(name).text_xs().text_color(super::ui_style::text_c()).flex_1())
                        .child(Label::new(format!("{}:{}", host, port)).text_xs().text_color(super::ui_style::muted_c()))
                        .into_any_element()
                }
            }).collect();
            let type_desc = log_type_description(&self.form_log_type).to_string();
            let dialog = card("logs-preset-form").w(relative(0.94)).max_w(px(680.)).flex().flex_col().gap_3().max_h(relative(0.94)).overflow_y_scrollbar()
                .child(h_flex().justify_between().items_center()
                    .child(Label::new(if self.editing_preset_id.is_some() { "编辑预设" } else { "新增预设" })
                        .text_xl().text_color(super::ui_style::text_c()).id("logs-preset-form-title"))
                    .child(Button::new("logs-preset-close").ghost().xsmall().label("×")
                        .on_click(cx.listener(|v, _, _, cx| { v.preset_form_open = false; cx.notify(); }))))
                .child(v_flex().gap_1().id("logs-field-name")
                    .child(Label::new("预设名称").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Input::new(&self.f_name).w_full()))
                .child(v_flex().gap_1().id("logs-field-group")
                    .child(Label::new("分组").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Input::new(&self.f_group).w_full()))
                .child(v_flex().gap_1().id("logs-field-servers")
                    .child(Label::new("服务器").text_xs().text_color(super::ui_style::muted_c()))
                    .child(div().id("logs-server-tree").max_h(px(170.)).overflow_y_scrollbar().p_2().rounded(px(6.))
                        .border_1().border_color(super::ui_style::border_c())
                        .flex().flex_col().gap_0p5()
                        .when(self.servers.is_empty(), |q| q.child(Label::new("暂无服务器，请先到「服务器」页添加").text_xs().text_color(super::ui_style::muted_c())))
                        .children(tree_elems)))
                .child(v_flex().gap_1().id("logs-field-type")
                    .child(Label::new("日志类型").text_xs().text_color(super::ui_style::muted_c()))
                    .child(div().w(px(260.)).flex_shrink_0().child(self.d_type.element("logs-type-select", 260.)))
                    .child(Label::new(type_desc).text_xs().text_color(super::ui_style::muted_c()).id("logs-type-desc")))
                .child(v_flex().gap_1().id("logs-field-path")
                    .child(Label::new("日志路径 / 容器名（每行一个）").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Textarea::new(&self.f_path).h(px(84.)).w_full()))
                .child(v_flex().gap_1().id("logs-field-keywords")
                    .child(Label::new("关键字（逗号分隔）").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Input::new(&self.f_keywords).w_full()))
                .child(v_flex().gap_1().id("logs-field-maxlines")
                    .child(Label::new("初始行数").text_xs().text_color(super::ui_style::muted_c()))
                    .child(Input::new(&self.f_max_lines).w(px(90.))))
                .child(h_flex().gap_2().justify_end()
                    .child(secondary_btn("logs-preset-cancel").label("取消")
                        .on_click(cx.listener(|v, _, _, cx| { v.preset_form_open = false; cx.notify(); })))
                    .child(primary_btn("logs-preset-save").label("保存")
                        .on_click(cx.listener(|v, _, _, cx| v.save_preset_form(cx)))));
            root = root.child(modal_overlay("logs-preset-overlay", dialog));
        }

        // ---------- 删除确认居中 Modal（对齐原版 daisyUI max-w-sm） ----------
        if let Some((_, name)) = self.confirm_delete.clone() {
            let dialog = super::ui_style::modal_card("logs-delete-confirm").w(px(400.))
                .child(super::ui_style::modal_header(
                    h_flex().gap(px(8.)).items_center()
                        .child(Label::new("⚠").text_sm().text_color(tone_c(0xf59e0b)))
                        .child(Label::new("确认删除").text_lg().text_color(super::ui_style::text_c()).id("logs-delete-title")),
                    super::ui_style::modal_close_btn("logs-delete-close")
                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); })),
                ))
                .child(div().px(px(24.)).py(px(18.))
                    .child(Label::new(format!("确定删除预设\"{}\"？", name)).text_sm().text_color(super::ui_style::text_c()).id("logs-delete-msg")))
                .child(super::ui_style::modal_footer(
                    h_flex().gap(px(8.)).items_center()
                        .child(secondary_btn("logs-delete-cancel").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); })))
                        .child(danger_btn("logs-delete-confirm-yes").label("确认删除")
                            .on_click(cx.listener(|v, _, _, cx| v.execute_delete(cx)))),
                ));
            root = root.child(modal_overlay("logs-delete-overlay", dialog));
        }

        // ---------- 离线查看入口选择：实时日志 / 历史日志（居中 Modal） ----------
        if self.offline_entry_open {
            let preset_name = self.selected_preset().map(|p| p.name).unwrap_or_default();
            let server_count = self.selected_preset().map(|p| p.server_ids.len()).unwrap_or(0);
            let entry_btn = |id: &'static str, icon: &'static str, title: &'static str, sub: &'static str| {
                div().id(id).flex_1().flex().flex_col().items_center().justify_center().gap_1().h(px(100.)).rounded(px(8.))
                    .border_1().border_color(super::ui_style::primary_c()).bg(tinted(super::ui_style::primary_hex(), 0.06))
                    .cursor_pointer().hover(|s| s.bg(tinted(super::ui_style::primary_hex(), 0.12)))
                    .child(Label::new(icon).text_size(px(20.)).text_color(super::ui_style::primary_c()))
                    .child(Label::new(title).text_sm().text_color(super::ui_style::text_c()))
                    .child(Label::new(sub).text_xs().text_color(super::ui_style::muted_c()))
            };
            let dialog = card("logs-offline-entry").w(px(460.)).flex().flex_col().gap_3()
                .child(h_flex().justify_between().items_center()
                    .child(h_flex().gap_2().items_center()
                        .child(Label::new("▤").text_size(px(18.)).text_color(super::ui_style::primary_c()))
                        .child(Label::new("离线查看").text_lg().text_color(super::ui_style::text_c()).id("logs-offline-entry-title")))
                    .child(Button::new("logs-offline-entry-close").ghost().xsmall().label("×").tooltip("关闭")
                        .on_click(cx.listener(|v, _, _, cx| v.close_offline_entry(cx)))))
                .child(Label::new("请选择日志类型：").text_sm().text_color(super::ui_style::muted_c()))
                .child(h_flex().gap_3().items_start()
                    .child(entry_btn("logs-offline-realtime", "⟳", "实时日志", "按预设路径下载当前文件")
                        .on_click(cx.listener(|v, _, _, cx| v.start_offline_realtime(cx))))
                    .child(entry_btn("logs-offline-history", "▤", "历史日志", "浏览服务器选择历史文件")
                        .on_click(cx.listener(|v, _, _, cx| v.start_offline_history(cx)))))
                .child(v_flex().gap_0p5().p_2().rounded(px(6.)).bg(super::ui_style::surface_alt_c())
                    .child(Label::new(format!("预设：{}", preset_name)).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(format!("节点数：{}", server_count)).text_xs().text_color(super::ui_style::muted_c())));
            root = root.child(modal_overlay("logs-offline-entry-overlay", dialog));
        }

        // ---------- 历史日志文件选择器（SFTP 浏览 + 多选） ----------
        if self.picker_open {
            let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
            for (idx, e) in self.picker_entries.clone().into_iter().enumerate() {
                if e.is_dir {
                    let path_for_click = e.path.clone();
                    rows.push(
                        h_flex().id(ElementId::Name(format!("logs-picker-dir-{}", idx).into()))
                            .w_full().gap_2().items_center().px(px(6.)).py(px(5.)).rounded(px(4.)).cursor_pointer()
                            .hover(|s| s.bg(tinted(super::ui_style::primary_hex(), 0.08)))
                            .on_click(cx.listener(move |v, _, _, cx| v.picker_enter_dir(path_for_click.clone(), cx)))
                            .child(Label::new("▸").text_xs().text_color(tone_c(0xf59e0b)))
                            .child(Label::new(format!("{}/", e.name)).text_xs().text_color(super::ui_style::text_c()).flex_1().whitespace_nowrap())
                            .child(Label::new("-").text_xs().text_color(super::ui_style::muted_c()).w(px(80.)))
                            .child(Label::new(format_remote_time(&e.modify_time)).text_xs().text_color(super::ui_style::muted_c()).w(px(150.)))
                            .into_any_element()
                    );
                } else {
                    let checked = self.picker_selected.iter().any(|f| f.path == e.path);
                    let entry_for_click = e.clone();
                    rows.push(
                        h_flex().id(ElementId::Name(format!("logs-picker-file-{}", idx).into()))
                            .w_full().gap_2().items_center().px(px(6.)).py(px(5.)).rounded(px(4.)).cursor_pointer()
                            .when(checked, |r| r.bg(tinted(super::ui_style::primary_hex(), 0.12)))
                            .hover(|s| s.bg(tinted(super::ui_style::primary_hex(), 0.08)))
                            .on_click(cx.listener(move |v, _, _, cx| v.picker_toggle_select(entry_for_click.clone(), cx)))
                            .child(Checkbox::new(ElementId::Name(format!("logs-picker-check-{}", idx).into())).checked(checked))
                            .child(h_flex().gap_1().items_center().flex_1().min_w(px(0.))
                                .child(Label::new(e.name.clone()).text_xs().text_color(super::ui_style::text_c()).whitespace_nowrap())
                                .when(e.is_gz, |q| q.child(Label::new("gz").text_xs().text_color(super::ui_style::primary_c())
                                    .px(px(4.)).rounded(px(3.)).bg(tinted(super::ui_style::primary_hex(), 0.12)))))
                            .child(Label::new(super::sftp_helper::format_size(e.size)).text_xs()
                                .text_color(super::ui_style::muted_c()).w(px(80.)))
                            .child(Label::new(format_remote_time(&e.modify_time)).text_xs()
                                .text_color(super::ui_style::muted_c()).w(px(150.)))
                            .into_any_element()
                    );
                }
            }
            let picker_content: gpui_kit::AnyElement = if self.picker_loading {
                v_flex().id("logs-picker-loading").flex_1().items_center().justify_center()
                    .child(Label::new("加载中...").text_sm().text_color(super::ui_style::muted_c()))
                    .into_any_element()
            } else if let Some(err) = self.picker_error.clone() {
                v_flex().id("logs-picker-error").flex_1().items_center().justify_center().p_4()
                    .child(Label::new(format!("⚠ {}", err)).text_sm().text_color(super::ui_style::error_c())
                        .id("logs-picker-error-text"))
                    .into_any_element()
            } else if rows.is_empty() {
                v_flex().id("logs-picker-empty").flex_1().items_center().justify_center()
                    .child(Label::new("目录为空").text_sm().text_color(super::ui_style::code_muted_c()))
                    .into_any_element()
            } else {
                v_flex().id("logs-picker-rows").flex_1().min_h(px(0.)).flex().flex_col().gap_0p5().p_2()
                    .children(rows).into_any_element()
            };
            let mut footer = v_flex().gap_1().px(px(16.)).py(px(8.)).border_t_1().border_color(super::ui_style::border_c())
                .bg(super::ui_style::surface_alt_c());
            if !self.picker_selected.is_empty() {
                let mut chips = h_flex().gap_1().flex_wrap();
                for (i, f) in self.picker_selected.clone().into_iter().enumerate() {
                    let f_click = f.clone();
                    chips = chips.child(secondary_btn(ElementId::Name(format!("logs-picker-sel-{}", i).into())).xsmall()
                        .label(format!("{} ×", f.name))
                        .on_click(cx.listener(move |v, _, _, cx| v.picker_toggle_select(f_click.clone(), cx))));
                }
                footer = footer.child(chips);
            }
            footer = footer.child(h_flex().justify_between().items_center()
                .child(Label::new("所选文件将从所有服务器节点下载（.gz 自动解压）").text_xs().text_color(super::ui_style::muted_c()))
                .child(h_flex().gap_2().items_center()
                    .child(secondary_btn("logs-picker-cancel").label("取消")
                        .on_click(cx.listener(|v, _, _, cx| v.picker_cancel(cx))))
                    .child(primary_btn("logs-picker-confirm").label(format!("下载并查看 ({})", self.picker_selected.len()))
                        .on_click(cx.listener(|v, _, _, cx| v.picker_confirm(cx))))));
            let dialog = super::ui_style::modal_card("logs-offline-picker").w(relative(0.95)).max_w(px(1000.)).h(relative(0.90)).max_h(px(620.)).flex().flex_col()
                .child(h_flex().gap_2().items_center().px(px(16.)).py(px(10.)).border_b_1().border_color(super::ui_style::border_c())
                    .child(Label::new("▤").text_sm().text_color(super::ui_style::primary_c()))
                    .child(Label::new("选择历史日志文件").text_sm().text_color(super::ui_style::text_c()).id("logs-picker-title"))
                    .child(secondary_btn("logs-picker-up").xsmall().label("↑ 上一级")
                        .on_click(cx.listener(|v, _, _, cx| v.picker_go_up(cx))))
                    .child(div().flex_1().min_w(px(0.)).child(Input::new(&self.picker_path_input).w_full()))
                    .child(primary_btn("logs-picker-goto").xsmall().label("前往")
                        .on_click(cx.listener(|v, _, _, cx| v.picker_goto(cx))))
                    .child(Button::new("logs-picker-close").ghost().xsmall().label("×").tooltip("关闭")
                        .on_click(cx.listener(|v, _, _, cx| v.picker_cancel(cx)))))
                .child(h_flex().justify_between().items_center().px(px(16.)).py(px(5.))
                    .border_b_1().border_color(super::ui_style::border_c()).bg(super::ui_style::surface_alt_c())
                    .child(Label::new(format!("当前目录：{}", self.picker_current_path)).text_xs()
                        .text_color(super::ui_style::code_muted_c()).flex_1().whitespace_nowrap())
                    .child(Label::new(if self.picker_selected.is_empty() { String::new() } else { format!("已选 {} 个文件", self.picker_selected.len()) })
                        .text_xs().text_color(super::ui_style::primary_c())))
                .child(picker_content)
                .child(footer);
            root = root.child(modal_overlay("logs-picker-overlay", dialog));
        }

        // ---------- 离线日志查看器（多节点会话切换 + 虚拟滚动 + 全文复制/搜索/跳行） ----------
        if self.offline_viewer_open {
            let active = self.offline_sessions.get(self.offline_active).cloned();
            let match_count = active.as_ref().map(|s| s.search_matches.len()).unwrap_or(0);
            let match_pos = active.as_ref().map(|s| if s.search_matches.is_empty() { 0 } else { s.current_match.min(s.search_matches.len() - 1) + 1 }).unwrap_or(0);
            let title = active.as_ref().map(|s| format!("{} · {}", s.server_name, s.file_name)).unwrap_or_else(|| "离线日志".into());
            let header = h_flex().id("logs-offline-header").gap_2().items_center().flex_wrap()
                .px(px(16.)).py(px(10.)).border_b_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                .child(h_flex().gap_2().items_center().flex_1().min_w(px(160.))
                    .child(Label::new("▤").text_sm().text_color(super::ui_style::primary_c()))
                    .child(Label::new(title).text_sm().text_color(super::ui_style::text_c()).whitespace_nowrap()
                        .overflow_hidden().id("logs-offline-title")))
                .child(Input::new(&self.offline_search_input).w(px(230.)))
                .child(primary_btn("logs-offline-search").xsmall().label("搜索")
                    .on_click(cx.listener(|v, _, _, cx| v.offline_search(cx))))
                .child(Button::new("logs-offline-prev").ghost().xsmall().label("▲").tooltip("上一个匹配")
                    .on_click(cx.listener(|v, _, _, cx| v.offline_prev_match(cx))))
                .child(Label::new(format!("{}/{}", match_pos, match_count)).text_xs()
                    .text_color(super::ui_style::muted_c()).id("logs-offline-match-pos"))
                .child(Button::new("logs-offline-next").ghost().xsmall().label("▼").tooltip("下一个匹配")
                    .on_click(cx.listener(|v, _, _, cx| v.offline_next_match(cx))))
                .child(Input::new(&self.offline_jump_input).w(px(64.)))
                .child(secondary_btn("logs-offline-jump").xsmall().label("跳转")
                    .on_click(cx.listener(|v, _, _, cx| v.offline_jump(cx))))
                .child(secondary_btn("logs-offline-copy").xsmall()
                    .label(if self.offline_copying { "复制中..." } else { "复制全部" })
                    .on_click(cx.listener(|v, _, _, cx| v.copy_offline_all(cx))))
                .child(secondary_btn("logs-offline-close").xsmall().label("关闭")
                    .on_click(cx.listener(|v, _, _, cx| v.close_offline_viewer(cx))));

            let mut dialog = super::ui_style::modal_card("logs-offline-viewer").w(relative(0.96)).max_w(px(1180.)).h(relative(0.94)).max_h(px(720.)).flex().flex_col()
                .child(header);
            if self.offline_sessions.len() > 1 {
                let mut tabs = h_flex().id("logs-offline-tabs").gap_1().items_center().flex_wrap()
                    .px(px(16.)).py(px(6.)).border_b_1().border_color(super::ui_style::border_c())
                    .bg(super::ui_style::surface_alt_c());
                for (idx, s) in self.offline_sessions.clone().into_iter().enumerate() {
                    let mark = match s.status { OfflineStatus::Done => "", OfflineStatus::Failed => " ⚠", _ => " ⏳" };
                    let cnt = if s.loaded { format!(" ({})", s.lines.len()) } else { String::new() };
                    let label = format!("{} · {}{}{}", s.server_name, s.file_name, cnt, mark);
                    tabs = tabs.child(chip_btn(ElementId::Name(format!("logs-offline-tab-{}", idx).into()), label, idx == self.offline_active)
                        .xsmall().on_click(cx.listener(move |v, _, _, cx| v.switch_offline_session(idx, cx))));
                }
                dialog = dialog.child(tabs);
            }
            if self.offline_pending > 0 {
                let done_count = self.offline_sessions.iter().filter(|s| s.status == OfflineStatus::Done).count();
                dialog = dialog.child(h_flex().id("logs-offline-pending").gap_2().items_center()
                    .px(px(16.)).py(px(4.)).border_b_1().border_color(super::ui_style::border_c())
                    .bg(super::ui_style::surface_alt_c())
                    .child(Label::new(format!("正在下载剩余节点... {}/{} 完成", done_count, self.offline_sessions.len()))
                        .text_xs().text_color(tone_c(0xf59e0b))));
            }

            let mut body = div().id("logs-offline-body").relative().flex_1().min_h(px(0.)).w_full().flex().flex_col()
                .overflow_hidden().bg(super::ui_style::surface_alt_c());
            if let Some(err) = self.offline_error.clone() {
                body = body.child(v_flex().id("logs-offline-error").flex_1().gap_2().items_center().justify_center().p_4()
                    .child(Label::new("⚠").text_size(px(28.)).text_color(super::ui_style::error_c()))
                    .child(Label::new(err).text_sm().text_color(super::ui_style::error_c()).id("logs-offline-error-text")));
            } else if let Some(s) = active.clone() {
                if s.loaded {
                    if s.lines.is_empty() {
                        body = body.child(v_flex().id("logs-offline-empty").flex_1().items_center().justify_center()
                            .child(Label::new("日志为空").text_sm().text_color(super::ui_style::code_muted_c())));
                    } else {
                        if self.offline_list_count != s.lines.len() {
                            self.offline_list_count = s.lines.len();
                            self.offline_item_sizes = fixed_row_sizes(s.lines.len(), OFFLINE_ROW_HEIGHT);
                        }
                        let item_sizes = self.offline_item_sizes.clone();
                        let handle_clone = self.offline_scroll.clone();
                        let lines_snap = s.lines.clone();
                        let kw_snap = self.offline_keyword.clone();
                        let current_match_line = if s.search_matches.is_empty() { None } else {
                            s.search_matches.get(s.current_match.min(s.search_matches.len() - 1)).copied()
                        };
                        let jump_line = self.offline_jump_line;
                        let vlist = v_virtual_list(cx.entity(), "logs-offline-virtual-list", item_sizes, move |view, range, window, cx| {
                            if view.offline_rendered_range.as_ref() != Some(&range) {
                                view.offline_rendered_range = Some(range.clone());
                                let entity_id = cx.entity().entity_id();
                                window.on_next_frame(move |_, cx| cx.notify(entity_id));
                            }
                            let mut out: Vec<gpui_kit::AnyElement> = Vec::with_capacity(range.len());
                            for i in range {
                                let Some(text) = lines_snap.get(i) else { continue; };
                                let is_current = current_match_line == Some(i);
                                let is_jump = jump_line == Some(i);
                                let mut row = h_flex().id(ElementId::Name(format!("logs-offline-line-{}", i).into()))
                                    .h(px(OFFLINE_ROW_HEIGHT)).w_full().flex_shrink_0().gap_2().items_center().px(px(4.))
                                    .overflow_hidden()
                                    .when(is_current, |r| r.bg(tinted(super::ui_style::primary_hex(), 0.14))
                                        .border_l_4().border_color(super::ui_style::primary_c()))
                                    .when(is_jump && !is_current, |r| r.bg(tinted(theme_tone(0xf59e0b), 0.12))
                                        .border_l_4().border_color(tone_c(0xf59e0b)));
                                row = row.child(Label::new((i + 1).to_string()).text_xs()
                                    .text_color(super::ui_style::code_muted_c()).w(px(52.)).whitespace_nowrap());
                                let segs = styled_segments(text, &kw_snap);
                                row = row.child(render_styled_segments(segs, format!("logs-offline-content-{}", i), format!("logs-offline-seg-{}", i)));
                                out.push(row.into_any_element());
                            }
                            out
                        }).track_scroll(&handle_clone);
                        body = body.child(div().id("logs-offline-virtual-wrap").relative().flex_1().min_h(px(0.))
                            .w_full().overflow_hidden().child(vlist)
                            .child(Scrollbar::vertical(&handle_clone).viewport_from_layout()));
                    }
                } else if s.status == OfflineStatus::Failed {
                    body = body.child(v_flex().id("logs-offline-session-error").flex_1().gap_2().items_center().justify_center().p_4()
                        .child(Label::new(format!("该节点下载失败：{}", s.error)).text_sm()
                            .text_color(super::ui_style::error_c()).id("logs-offline-session-error-text")));
                } else {
                    let mut panel = v_flex().id("logs-offline-loading").flex_1().gap_3().items_center().justify_center().p_4()
                        .child(Label::new("正在下载日志文件...").text_sm().text_color(super::ui_style::muted_c()));
                    let mut list = v_flex().id("logs-offline-progress").w_full().max_w(px(640.)).gap_1();
                    for (i, ss) in self.offline_sessions.iter().enumerate() {
                        let (st, col) = match ss.status {
                            OfflineStatus::Done => (format!("完成 ({})", super::sftp_helper::format_size(ss.bytes)), tone_c(0x22c55e)),
                            OfflineStatus::Failed => (format!("失败: {}", ss.error), super::ui_style::error_c()),
                            _ => ("下载中…".to_string(), tone_c(0xf59e0b)),
                        };
                        list = list.child(h_flex().id(ElementId::Name(format!("logs-offline-progress-row-{}", i).into()))
                            .gap_2().items_center().px(px(8.)).py(px(4.)).rounded(px(4.))
                            .bg(super::ui_style::card_bg()).border_1().border_color(super::ui_style::border_c())
                            .child(Label::new(format!("{} · {}", ss.server_name, ss.file_name)).text_xs()
                                .text_color(super::ui_style::text_c()).flex_1().whitespace_nowrap())
                            .child(Label::new(st).text_xs().text_color(col)));
                    }
                    panel = panel.child(list);
                    body = body.child(panel);
                }
            } else {
                body = body.child(v_flex().id("logs-offline-idle").flex_1().items_center().justify_center()
                    .child(Label::new("暂无离线日志会话").text_sm().text_color(super::ui_style::code_muted_c())));
            }
            dialog = dialog.child(body);

            let mut footer_left = v_flex().gap_0p5().flex_1().min_w(px(0.));
            if let Some(s) = &active {
                footer_left = footer_left
                    .child(Label::new(format!("{} · {}", s.server_name, s.file_name)).text_xs()
                        .text_color(super::ui_style::text_c()).whitespace_nowrap())
                    .child(Label::new(s.local_path.clone()).text_xs()
                        .text_color(super::ui_style::code_muted_c()).whitespace_nowrap());
            }
            if !self.offline_status.is_empty() {
                let is_err = self.offline_status.contains("失败") || self.offline_status.contains("无效")
                    || self.offline_status.contains("错误");
                footer_left = footer_left.child(Label::new(self.offline_status.clone()).text_xs()
                    .text_color(if is_err { super::ui_style::error_c() } else { super::ui_style::muted_c() })
                    .id("logs-offline-status"));
            }
            let rendered = self.offline_rendered_range.as_ref().map(|r| r.len()).unwrap_or(0);
            let footer_info = match &active {
                Some(s) if s.loaded => {
                    let mut t = format!("{} 行", s.lines.len());
                    if !s.search_matches.is_empty() {
                        t.push_str(&format!(" · {} 个匹配", s.search_matches.len()));
                    }
                    if !s.lines.is_empty() {
                        t.push_str(&format!(" · 视口渲染 {} 行", rendered));
                    }
                    t
                }
                _ => String::new(),
            };
            dialog = dialog.child(h_flex().id("logs-offline-footer").justify_between().items_center().gap_3()
                .px(px(16.)).py(px(6.)).border_t_1().border_color(super::ui_style::border_c())
                .bg(super::ui_style::card_bg())
                .child(footer_left)
                .child(Label::new(footer_info).text_xs().text_color(super::ui_style::muted_c())
                    .whitespace_nowrap().id("logs-offline-info")));
            root = root.child(modal_overlay("logs-offline-overlay", dialog));
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn preset(id: &str, name: &str, group: &str, log_type: &str, path: &str) -> LogPreset {
        LogPreset {
            id: id.into(), name: name.into(), group: group.into(),
            server_ids: vec!["s1".into(), "s2".into()],
            log_path: path.into(), log_type: log_type.into(), max_lines: 2000,
            keywords: vec!["ERROR".into()],
        }
    }

    #[test]
    fn presets_group_order_and_counts() {
        let rows = vec![
            preset("1", "A", "未分组", "file", "/a.log"),
            preset("2", "B", "测试", "file", "/b.log"),
            preset("3", "C", "生产", "file", "/c.log"),
            preset("4", "D", "生产", "file", "/d.log"),
            preset("5", "E", "其他", "file", "/e.log"),
        ];
        let g = group_presets(&rows);
        assert_eq!(g.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), vec!["生产", "测试", "其他", "未分组"]);
        assert_eq!(g[0].1.len(), 2);
        assert_eq!(g[0].1[0].server_ids.len(), 2);
        assert_eq!(group_style_color("生产环境"), 0xf87171);
        assert_eq!(group_style_color("测试"), 0x22c55e);
    }

    #[test]
    fn stream_command_matches_original_build_command() {
        let p = preset("1", "A", "生产", "file", "/var/log/app/api.log\n/var/log/app/error.log");
        assert_eq!(build_stream_command(&p), "tail -n 2000 -f '/var/log/app/api.log' '/var/log/app/error.log'");
        let p = preset("2", "B", "生产", "journalctl", "nginx.service\nsshd");
        assert_eq!(build_stream_command(&p), "journalctl -u 'nginx.service' -u 'sshd' -n 2000 -f --no-pager");
        let p = preset("3", "C", "生产", "docker", "api\nworker");
        assert_eq!(build_stream_command(&p), "(echo \"=== 'api' ===\" && docker logs --tail 2000 -f 'api' 2>&1) & (echo \"=== 'worker' ===\" && docker logs --tail 2000 -f 'worker' 2>&1)");
        let p = preset("4", "D", "生产", "custom", "echo hello");
        assert_eq!(build_stream_command(&p), "echo hello");
        let mut p = preset("5", "E", "生产", "file", "~/logs/a.log\n/tmp/a'b.log");
        p.max_lines = 500;
        assert_eq!(build_stream_command(&p), "tail -n 500 -f $HOME'/logs/a.log' '/tmp/a'\\''b.log'");
    }

    #[test]
    fn flatten_server_tree_groups_and_expand_collapse() {
        let servers = vec![
            ServerRow { id: "s1".into(), name: "一号机".into(), host: "10.0.0.1".into(), port: 22, group_id: "g1".into() },
            ServerRow { id: "s2".into(), name: "二号机".into(), host: "10.0.0.2".into(), port: 2222, group_id: "g2".into() },
            ServerRow { id: "s3".into(), name: "散机".into(), host: "10.0.0.3".into(), port: 22, group_id: "".into() },
        ];
        let groups = vec![
            ServerGroupRow { id: "g1".into(), name: "生产".into(), parent_id: "".into() },
            ServerGroupRow { id: "g2".into(), name: "后端".into(), parent_id: "g1".into() },
        ];
        let mut exp: HashSet<String> = ["__ungrouped__", "g1", "g2"].iter().map(|s| s.to_string()).collect();
        let rows = flatten_server_tree(&servers, &groups, &exp);
        assert!(matches!(&rows[0], ServerTreeRow::Group { id, count: 1, .. } if id == "__ungrouped__"));
        assert!(matches!(&rows[1], ServerTreeRow::Server { id, depth: 1, .. } if id == "s3"));
        assert!(matches!(&rows[2], ServerTreeRow::Group { id, count: 2, .. } if id == "g1"));
        assert!(matches!(&rows[3], ServerTreeRow::Server { id, depth: 1, .. } if id == "s1"));
        assert!(matches!(&rows[4], ServerTreeRow::Group { id, depth: 1, .. } if id == "g2"));
        assert!(matches!(&rows[5], ServerTreeRow::Server { id, depth: 2, .. } if id == "s2"));
        exp.remove("g1");
        let rows = flatten_server_tree(&servers, &groups, &exp);
        assert!(rows.iter().any(|r| matches!(r, ServerTreeRow::Group { id, collapsed: true, .. } if id == "g1")));
        assert!(!rows.iter().any(|r| matches!(r, ServerTreeRow::Server { id, .. } if id == "s1" || id == "s2")));
        let mut toggled = vec!["a".into(), "b".into()];
        toggle_id(&mut toggled, "b");
        toggle_id(&mut toggled, "c");
        assert_eq!(toggled, vec!["a", "c"]);
    }

    #[test]
    fn log_level_and_keyword_coloring_and_search_parsing() {
        let line = "2026-01-01 INFO ok ERROR fail";
        let segs = styled_segments_for(line, "fail", false);
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, line);
        assert!(segs.iter().any(|s| s.text == "INFO" && s.color == 0x5fc8f5 && s.bold));
        assert!(segs.iter().any(|s| s.text == "ERROR" && s.color == 0xf87171 && s.bold));
        assert!(segs.iter().any(|s| s.text == "fail" && s.color == 0xdce3ec
            && s.bg == Some((0xfbbf24, 0.38))));
        assert_eq!(split_keywords(" ERROR, Exception ,  "), vec!["ERROR", "Exception"]);
        assert!(is_real_date("2026-12-30"));
        assert!(!is_real_date("2026-02-30"));
        assert!(!is_real_date("2026/12/30"));

        let v = json!({"matches":[{"serverId":"s1","serverName":"一号机","matchCount":1,"lines":[
            {"lineNum":12,"content":"ERROR boom","isMatch":true},
            {"lineNum":13,"content":"INFO ok","isMatch":false}
        ]}]});
        let rows = parse_search_lines(&v);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].line_num.as_deref(), Some("12"));
        assert!(rows[0].is_match && rows[0].level == LogLevel::Error);
        assert!(!rows[1].is_match && rows[1].level == LogLevel::Info);
        assert_eq!(match_indices(&rows), vec![0]);
        let sum = json!({"byDay":[{"date":"2026-12-29","matches":3,"files":[{"path":"/var/log/a.log","count":3}]}]});
        let sr = parse_summary_rows(&sum);
        assert_eq!(sr.len(), 1);
        assert_eq!(sr[0].matches, 3);
        assert_eq!(sr[0].files, vec!["a.log"]);
    }

    #[test]
    fn drill_day_date_override_bypasses_stale_input_state() {
        // 「查这天」首次点击时 InputState 尚未渲染回填（旧值为空），必须使用显式 override 日期。
        assert_eq!(resolve_search_date("date", Some("2026-12-30"), ""), Ok(Some("2026-12-30".to_string())));
        assert_eq!(resolve_search_date("date", None, "2026-12-30"), Ok(Some("2026-12-30".to_string())));
        assert_eq!(resolve_search_date("date", None, ""), Err(()));
        assert_eq!(resolve_search_date("date", Some("2026-02-30"), ""), Err(()));
        assert_eq!(resolve_search_date("days", Some("2026-12-30"), ""), Ok(None));
    }

    #[tokio::test]
    async fn log_preset_crud_persists_all_fields_on_isolated_db() {
        use supertool_core::db::Database;
        use supertool_core::logic::CoreService;
        let dir = std::env::temp_dir().join(format!(
            "supertool-lite-logs-crud-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"test\n").unwrap();
        let db = Database::new(&dir.join("supertool.db")).unwrap();
        let core = CoreService::new(db, dir.clone());
        let added = core.add_log_preset(json!({
            "name": "集成测试预设",
            "presetGroup": "生产",
            "serverIds": ["srv-1", "srv-2"],
            "logPath": "/tmp/a.log\n/tmp/b.log",
            "logType": "journalctl",
            "keywords": ["ERROR", "Exception"],
            "maxLines": 2500
        })).await.unwrap();
        let id = added["id"].as_str().unwrap().to_string();
        let list = core.get_log_presets().await.unwrap();
        let row = list.as_array().unwrap().iter().find(|p| p["id"].as_str() == Some(id.as_str())).unwrap().clone();
        assert_eq!(row["name"], "集成测试预设");
        assert_eq!(row["presetGroup"], "生产");
        assert_eq!(row["serverIds"], json!(["srv-1", "srv-2"]));
        assert_eq!(row["logPath"], "/tmp/a.log\n/tmp/b.log");
        assert_eq!(row["logType"], "journalctl");
        assert_eq!(row["keywords"], json!(["ERROR", "Exception"]));
        assert_eq!(row["maxLines"], 2500);
        core.update_log_preset(&id, json!({
            "name": "集成测试预设-改", "presetGroup": "测试", "serverIds": ["srv-2"],
            "logPath": "/tmp/c.log", "logType": "docker", "keywords": ["WARN"], "maxLines": 800
        })).await.unwrap();
        let list = core.get_log_presets().await.unwrap();
        let row = list.as_array().unwrap().iter().find(|p| p["id"].as_str() == Some(id.as_str())).unwrap().clone();
        assert_eq!(row["name"], "集成测试预设-改");
        assert_eq!(row["presetGroup"], "测试");
        assert_eq!(row["serverIds"], json!(["srv-2"]));
        assert_eq!(row["logType"], "docker");
        assert_eq!(row["keywords"], json!(["WARN"]));
        assert_eq!(row["maxLines"], 800);
        core.delete_log_preset(&id).await.unwrap();
        let list = core.get_log_presets().await.unwrap();
        assert!(!list.as_array().unwrap().iter().any(|p| p["id"].as_str() == Some(id.as_str())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_cache_paths_stay_inside_isolated_home_and_sanitize_traversal() {
        let home = "/tmp/lite-G07-logs/home";
        let base = offline_cache_dir_from_home(home);
        assert_eq!(base, PathBuf::from("/tmp/lite-G07-logs/home/.supertool/logs"));
        let p = build_offline_local_path(home, "../evil", "20270101-120000", "../../etc/passwd", 0);
        assert!(p.starts_with(&base), "缓存路径必须位于 HOME/.supertool/logs 内: {}", p.display());
        assert!(!p.components().any(|c| matches!(c, std::path::Component::ParentDir)), "不应出现 .. 父目录组件: {}", p.display());
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.contains("evil") && name.contains(".._.._etc_passwd"), "分隔符应被清洗: {}", name);
        assert_eq!(sanitize_cache_part(".."), "log");
        assert_eq!(sanitize_cache_part("a/b\\c"), "a_b_c");
        assert_eq!(offline_file_basename("/var/log/app/api.log"), "api.log");
        assert_eq!(offline_file_basename("~/logs/a.log"), "a.log");
        assert_eq!(offline_file_basename("/"), "log.txt");
        assert_eq!(offline_file_basename(""), "log.txt");
        assert_eq!(offline_parent_dir("/var/log/app/api.log"), "/var/log/app");
        assert_eq!(offline_parent_dir("api.log"), "/");
        assert_eq!(offline_parent_dir("/"), "/");
    }

    #[test]
    fn offline_remote_entries_sort_gz_and_reject_dot_names() {
        let v = json!({
            "success": true,
            "files": [
                {"name": "z.log", "type": "file", "size": 120, "modifyTime": "2027-01-01T12:00:00+08:00"},
                {"name": "dir1", "type": "directory", "size": 0, "modifyTime": "2027-01-01T12:00:00+08:00"},
                {"name": "a.log.gz", "type": "file", "size": 2048, "modifyTime": ""},
                {"name": ".", "type": "directory", "size": 0},
                {"name": "..", "type": "directory", "size": 0}
            ]
        });
        let files = parse_remote_log_files(&v, "/var/log/app").unwrap();
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["dir1", "a.log.gz", "z.log"]);
        assert!(files[0].is_dir);
        assert_eq!(files[0].path, "/var/log/app/dir1");
        assert!(files[1].is_gz);
        assert_eq!(files[1].path, "/var/log/app/a.log.gz");
        assert_eq!(files[2].size, 120);
        assert!(parse_remote_log_files(&json!({}), "/").is_err());
        assert_eq!(format_remote_time(""), "-");
        assert_eq!(format_remote_time("not-a-time"), "not-a-time");
    }

    #[test]
    fn offline_search_jump_and_virtual_row_sizes() {
        let lines: Vec<String> = (1..=1000).map(|i| format!("line {} ERROR item {}", i, i)).collect();
        let m = offline_matches(&lines, "error");
        assert_eq!(m.len(), 1000);
        assert_eq!(m[0], 0);
        assert_eq!(m[999], 999);
        assert!(offline_matches(&lines, "").is_empty());
        assert!(offline_matches(&lines, "NOT-PRESENT").is_empty());
        assert_eq!(parse_line_jump("1", 1000), Some(0));
        assert_eq!(parse_line_jump("1000", 1000), Some(999));
        assert_eq!(parse_line_jump("0", 1000), None);
        assert_eq!(parse_line_jump("1001", 1000), None);
        assert_eq!(parse_line_jump("abc", 1000), None);
        assert_eq!(parse_line_jump("10", 0), None);
        let sizes = fixed_row_sizes(1000, OFFLINE_ROW_HEIGHT);
        assert_eq!(sizes.len(), 1000);
        assert!(sizes.iter().all(|s| s.height == px(OFFLINE_ROW_HEIGHT)), "所有行固定同高，虚拟列表垫高与实际逐行高度一致，不会触底回弹");
        assert_eq!(LOG_ROW_HEIGHT, 22.0);
        assert_eq!(OFFLINE_ROW_HEIGHT, 20.0);
    }

    #[test]
    fn main_wrap_width_reserves_columns_and_scrollbar_safely() {
        // 1280 窗口、预设侧栏收起：文本宽度下界应明显小于实际内容区，临界长行宁可多算一行不裁切
        let stream_w = main_text_wrap_width(1280.0, 0.0, false);
        let search_w = main_text_wrap_width(1280.0, 0.0, true);
        assert!(stream_w > 700.0 && stream_w <= 810.0, "stream wrap {stream_w}");
        assert!(search_w <= stream_w - 58.0, "search 需额外扣除行号列与 gap");
        // 预设侧栏展开再扣 232
        assert_eq!(main_text_wrap_width(1280.0, 232.0, false), stream_w - 232.0);
        // 窄窗口下限保护
        assert_eq!(main_text_wrap_width(300.0, 232.0, true), 180.0);
    }

    #[test]
    fn light_theme_tone_maps_semantic_colors_to_high_contrast() {
        // 纯规则函数不依赖全局主题态：浅色映射高对比深色，深色保持原亮色。
        assert_eq!(theme_tone_for(true, 0xdce3ec), 0x1e293b);
        assert_eq!(theme_tone_for(true, 0xf87171), 0xdc2626);
        assert_eq!(theme_tone_for(true, 0x5fc8f5), 0x0369a1);
        assert_eq!(theme_tone_for(true, 0x22c55e), 0x047857);
        assert_eq!(theme_tone_for(true, 0xfde047), 0x92400e);
        assert_eq!(theme_tone_for(false, 0xdce3ec), 0xdce3ec);
        assert_eq!(theme_tone_for(false, 0xf87171), 0xf87171);
    }

    fn seg_containing<'a>(segs: &'a [StyledSeg], needle: &str) -> &'a StyledSeg {
        segs.iter().find(|s| s.text.contains(needle)).unwrap_or_else(|| panic!("missing segment containing {needle:?} in {:?}", segs.iter().map(|s| &s.text).collect::<Vec<_>>()))
    }

    #[test]
    fn log_formatter_tokens_match_original() {
        let line = "2026-11-06 10:11:37 [tomcat-handler-1866] INFO c.e.a.j.s.aspect.ControllerLogAspect - \\
            [(0123456789abcdef0123456789abcdef)] IP: 203.0.113.10 URL: http://api.example.com/a HTTP_METHOD: GET";
        let segs = styled_segments_for(line, "", false);
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, line);
        let ts = seg_containing(&segs, "2026-11-06 10:11:37");
        assert_eq!((ts.color, ts.alpha), (0xdce3ec, 0.42));
        let level = seg_containing(&segs, "INFO");
        assert_eq!(level.color, 0x5fc8f5);
        assert!(level.bold);
        let thread = seg_containing(&segs, "[tomcat-handler-1866]");
        assert_eq!(thread.color, 0xa78bfa);
        let logger = seg_containing(&segs, "c.e.a.j.s.aspect.ControllerLogAspect");
        assert_eq!(logger.color, 0x5fc8f5);
        assert_eq!(logger.alpha, 0.85);
        let key = seg_containing(&segs, "HTTP_METHOD");
        assert_eq!(key.color, 0xfbbf24);
        assert!(key.bold);
        let id = seg_containing(&segs, "0123456789abcdef0123456789abcdef");
        assert_eq!(id.alpha, 0.35);
        let url = seg_containing(&segs, "http://api.example.com/a");
        assert_eq!(url.color, 0x60a5fa);
        assert!(url.underline);
        let ip = seg_containing(&segs, "203.0.113.10");
        assert_eq!(ip.color, 0x34d399);
    }

    #[test]
    fn log_formatter_levels_and_keyword_mark_overlay() {
        let segs = styled_segments_for("ERROR fail ERROR", "ERROR", false);
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "ERROR fail ERROR");
        let errors: Vec<&StyledSeg> = segs.iter().filter(|s| s.text == "ERROR").collect();
        assert_eq!(errors.len(), 2);
        for e in errors {
            assert_eq!(e.color, 0xf87171);
            assert_eq!(e.bg, Some((0xfbbf24, 0.38)));
            assert!(e.bold);
        }
        let warn = styled_segments_for("WARNING TRACE DEBUG FATAL", "", false);
        assert_eq!(seg_containing(&warn, "WARNING").color, 0xfbbf24);
        assert_eq!(seg_containing(&warn, "TRACE").alpha, 0.45);
        assert_eq!(seg_containing(&warn, "DEBUG").alpha, 0.45);
        assert_eq!(seg_containing(&warn, "FATAL").color, 0xf87171);
    }

    #[test]
    fn log_formatter_json_payload_coloring() {
        let line = "2026-11-06 10:11:37 INFO response {\"code\":0,\"ok\":true,\"msg\":\"done\"}";
        let segs = styled_segments_for(line, "done", false);
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, line);
        assert_eq!(seg_containing(&segs, "INFO").color, 0x5fc8f5);
        let key = seg_containing(&segs, "\"code\"");
        assert_eq!(key.color, 0x60a5fa);
        assert_eq!(segs.iter().find(|s| s.text == "0").unwrap().color, 0xfbbf24);
        assert_eq!(seg_containing(&segs, "true").color, 0xa78bfa);
        assert!(seg_containing(&segs, "true").bold);
        assert_eq!(seg_containing(&segs, "\"done\"").color, 0x34d399);
        assert_eq!(seg_containing(&segs, "{").alpha, 0.45);
        // 原版 JSON 载荷段不做关键字 mark，关键字只作用于前缀
        assert!(seg_containing(&segs, "done").bg.is_none());
        let arr = styled_segments_for("[{\"id\":1},{\"id\":2}]", "", false);
        assert_eq!(seg_containing(&arr, "\"id\"").color, 0x60a5fa);
        assert_eq!(arr.iter().find(|s| s.text == "1").unwrap().color, 0xfbbf24);
        let bad = styled_segments_for("payload {not json} end", "", false);
        assert!(bad.iter().all(|s| s.color == 0xdce3ec && !s.bold));
    }

    #[test]
    fn log_formatter_xml_and_sql_coloring() {
        let xml = "INFO <bean id=\"x\"><property name=\"p\" value=\"v\"/></bean>";
        let segs = styled_segments_for(xml, "", false);
        assert_eq!(seg_containing(&segs, "bean").color, 0x60a5fa);
        assert!(seg_containing(&segs, "bean").bold);
        assert_eq!(seg_containing(&segs, "id").color, 0xfbbf24);
        assert_eq!(seg_containing(&segs, "\"x\"").color, 0x34d399);
        assert_eq!(seg_containing(&segs, "INFO").color, 0x5fc8f5);
        let sql = "SELECT id, name FROM users WHERE id = 1 AND name = 'a' -- note";
        let segs = styled_segments_for(sql, "", false);
        assert_eq!(seg_containing(&segs, "SELECT").color, 0x60a5fa);
        assert!(seg_containing(&segs, "SELECT").bold);
        assert_eq!(seg_containing(&segs, "'a'").color, 0x34d399);
        assert_eq!(seg_containing(&segs, "1").color, 0xfbbf24);
        let note = seg_containing(&segs, "-- note");
        assert_eq!(note.alpha, 0.40);
        assert!(note.italic);
        let plain = styled_segments_for("INFO message from remote server about update", "", false);
        assert!(plain.iter().all(|s| s.color == 0xdce3ec || s.text == "INFO"));
        let html = styled_segments_for("<img src=x onerror=\"alert(1)\">", "", false);
        let joined: String = html.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "<img src=x onerror=\"alert(1)\">");
    }

    #[test]
    fn log_formatter_ansi_colors_and_styles() {
        let dark = styled_segments_for("\u{1b}[31mERROR\u{1b}[0m 红色错误", "", false);
        let joined: String = dark.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "ERROR 红色错误");
        assert!(!joined.contains('\u{1b}'));
        let red = seg_containing(&dark, "ERROR");
        assert_eq!(red.color, 0xf87171);
        assert_eq!(seg_containing(&dark, "红色错误").color, 0xdce3ec);
        // 原版 ANSI 分支不再叠加关键字 mark
        let kw = styled_segments_for("\u{1b}[32mOK\u{1b}[0m OK", "OK", false);
        assert!(seg_containing(&kw, "OK").bg.is_none());

        let styled = styled_segments_for("\u{1b}[1;3;4mBold\u{1b}[0m", "", false);
        let s = seg_containing(&styled, "Bold");
        assert!(s.bold && s.italic && s.underline);
        assert_eq!(s.color, 0xdce3ec);
        let reset = styled_segments_for("\u{1b}[1m\u{1b}[0mplain", "", false);
        assert!(!seg_containing(&reset, "plain").bold);

        let tc = styled_segments_for("\u{1b}[38;2;1;2;3mRGB\u{1b}[0m", "", false);
        assert_eq!(seg_containing(&tc, "RGB").color, 0x010203);
        let c256 = styled_segments_for("\u{1b}[38;5;196mRED\u{1b}[0m", "", false);
        assert_eq!(seg_containing(&c256, "RED").color, 0xff0000);
        let bg = styled_segments_for("\u{1b}[48;2;10;20;30mBG\u{1b}[0m", "", false);
        assert_eq!(seg_containing(&bg, "BG").bg, Some((0x0a141e, 1.0)));
        let light_red = styled_segments_for("\u{1b}[31mX\u{1b}[0m", "", true);
        assert_eq!(seg_containing(&light_red, "X").color, 0xdc2626);
    }

    #[test]
    fn log_formatter_light_theme_high_contrast_palette() {
        let light = styled_segments_for("ERROR INFO WARN 2026-11-06 10:11:37.123 light", "light", true);
        assert_eq!(seg_containing(&light, "ERROR").color, 0xdc2626);
        assert_eq!(seg_containing(&light, "INFO").color, 0x0369a1);
        assert_eq!(seg_containing(&light, "WARN").color, 0xb45309);
        assert_eq!(seg_containing(&light, "2026-11-06 10:11:37.123").color, 0x1e293b);
        let mark = seg_containing(&light, "light");
        assert_eq!(mark.bg, Some((0xb45309, 0.38)));
        assert_eq!(mark.color, 0x1e293b);
        let dark = styled_segments_for("ERROR INFO", "", false);
        assert_eq!(seg_containing(&dark, "ERROR").color, 0xf87171);
        assert_eq!(seg_containing(&dark, "INFO").color, 0x5fc8f5);
    }
}

