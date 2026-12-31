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
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledSeg { pub text: String, pub color: u32 }

/// 日志行着色：级别词 token 着色 + 搜索关键字高亮（对应原版 formatLogLine 的级别/关键字配色）。
pub fn styled_segments(line: &str, keyword: &str) -> Vec<StyledSeg> {
    const NORMAL: u32 = 0xdce3ec;
    const KEYWORD: u32 = 0xfde047;
    let kw_spans = highlight_ranges(line, keyword);
    let upper = line.as_bytes().to_ascii_uppercase();
    let tokens = [
        ("ERROR", 0xf87171u32), ("FATAL", 0xf87171), ("WARNING", 0xf59e0b), ("WARN", 0xf59e0b),
        ("DEBUG", 0x8b99ad), ("TRACE", 0x8b99ad), ("INFO", 0x5fc8f5),
    ];
    let mut spans: Vec<(usize, usize, u32, u8)> = kw_spans.iter().map(|(s, e)| (*s, *e, KEYWORD, 2u8)).collect();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    for (tok, col) in tokens {
        let tb = tok.as_bytes();
        let mut i = 0usize;
        while i + tb.len() <= upper.len() {
            if &upper[i..i + tb.len()] == tb {
                let before_ok = i == 0 || !is_word(upper[i - 1]);
                let after_ok = i + tb.len() >= upper.len() || !is_word(upper[i + tb.len()]);
                if before_ok && after_ok {
                    spans.push((i, i + tb.len(), col, 1u8));
                    i += tb.len();
                    continue;
                }
            }
            i += 1;
        }
    }
    spans.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(b.3.cmp(&a.3)));
    // 去重叠：关键字优先，其次长 token / 先出现者
    let mut picked: Vec<(usize, usize, u32)> = Vec::new();
    let mut occupied: Vec<(usize, usize)> = Vec::new();
    for (s, e, col, _prio) in spans {
        if occupied.iter().any(|(os, oe)| *os < e && *oe > s) { continue; }
        occupied.push((s, e));
        picked.push((s, e, col));
    }
    picked.sort_by_key(|(s, _, _)| *s);
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for (s, e, col) in picked {
        if s < cursor || e > line.len() || !line.is_char_boundary(s) || !line.is_char_boundary(e) { continue; }
        if s > cursor { out.push(StyledSeg { text: line[cursor..s].to_string(), color: NORMAL }); }
        out.push(StyledSeg { text: line[s..e].to_string(), color: col });
        cursor = e;
    }
    if cursor < line.len() { out.push(StyledSeg { text: line[cursor..].to_string(), color: NORMAL }); }
    if out.is_empty() { out.push(StyledSeg { text: line.to_string(), color: NORMAL }); }
    out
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
            status: "就绪 · 日志流与搜索走 core 真实接口".into(), status_after_reload: None,
            fullscreen: false, preset_form_open: false, editing_preset_id: None,
            f_name, f_group, f_path, f_keywords, f_max_lines,
            f_server_ids: Vec::new(), expanded_server_groups: HashSet::new(),
            confirm_delete: None, pending_demo: None, pending_inputs: Vec::new(), pending_textareas: Vec::new(),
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
        }
        self.active_servers.clear();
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
                cx.notify();
            }
            "logs:error" => {
                let server_id = payload.get("serverId").and_then(Value::as_str).unwrap_or("").to_string();
                let err = payload.get("error").and_then(Value::as_str).unwrap_or("未知错误").to_string();
                self.status = format!("日志流错误: {}", err);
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
                    self.status = "日志流已结束".into();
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
        self.needs_dropdown_sync = true;
        self.mode = mode;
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
        self.lines.clear();
        self.summary_rows.clear();
        self.summary_total = 0;
        self.current_match_index = 0;
        self.summary_total = 0;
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
                            let failed = v.get("failedCount").and_then(Value::as_u64).unwrap_or(0);
                            if failed > 0 {
                                if let Some(hint) = v.get("hint").and_then(Value::as_str) {
                                    this.status = format!("{}（{}）", this.status, hint);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        this.search_failed = true;
                        this.lines.clear();
                        this.summary_rows.clear();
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
        if self.current_match_index > 0 { self.current_match_index -= 1; cx.notify(); }
    }

    pub fn next_match(&mut self, cx: &mut Context<Self>, len: usize) {
        if self.current_match_index + 1 < len { self.current_match_index += 1; cx.notify(); }
    }

    pub fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        self.has_searched = false;
        self.search_failed = false;
        self.summary_rows.clear();
        self.summary_total = 0;
        self.current_match_index = 0;
        self.server_filter = None;
        self.needs_dropdown_sync = true;
        self.status = "已清空当前日志缓冲（未触碰任何系统/日志文件）".into();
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
                    .child(div().w(px(3.)).h(px(12.)).rounded(px(2.)).bg(color(group_style_color(&gname))))
                    .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(gname.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                    .child(Label::new(items.len().to_string()).text_xs().text_color(super::ui_style::muted_c()))
                    .on_click(cx.listener(move |v, _, _, cx| v.toggle_preset_group(gname_click.clone(), cx))));
            if !collapsed {
                for p in items {
                    let selected = selected_id.as_deref() == Some(p.id.as_str());
                    let bg = if selected { tinted(0x5fc8f5, 0.22) } else { super::ui_style::card_bg() };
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
                                .when(active_dot, |q| q.child(Label::new("●").text_xs().text_color(color(0x4ade80))))
                                .child(Label::new(p.name.clone()).text_xs().text_color(if selected { color(0x5fc8f5) } else { super::ui_style::text_c() }))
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
        let line_count_text: String = if self.mode == QueryMode::Stream && !selected_keywords.is_empty() {
            format!("{} 行 / {} 全部", display_lines.len(), self.lines.len())
        } else if self.mode == QueryMode::Search && self.has_searched {
            format!("{} 个匹配 / {} 行", match_count, display_lines.len())
        } else {
            format!("{} 行", display_lines.len())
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
                .text_xs().text_color(color(0x22c55e)));
        }
        if let Some(name) = selected_name.clone() {
            status_left = status_left.child(Label::new(format!("🔖 {}", name)).text_xs().text_color(color(0x5fc8f5)));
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
                .on_click(cx.listener(|v, _, _, cx| v.clear_logs(cx))))
            .child(secondary_btn("logs-fullscreen").xsmall().label(fullscreen_label)
                .on_click(cx.listener(|v, _, _, cx| { v.fullscreen = !v.fullscreen; cx.notify(); })));
        let status_bar = h_flex().id("logs-status-bar").gap_2().items_center().justify_between().flex_wrap()
            .px(px(12.)).py(px(4.)).border_b_1().border_color(super::ui_style::border_c())
            .child(status_left).child(status_right);

        let keyword_hl = self.search_keyword.clone();
        let search_mode = self.mode == QueryMode::Search;
        let mut lines_area = div().id("logs-lines").flex_1().min_h(px(200.)).overflow_y_scrollbar()
            .px(px(8.)).py(px(4.)).bg(super::ui_style::surface_alt_c());
        if !self.summary_rows.is_empty() {
            let mut summary = v_flex().id("logs-summary").gap_1().px(px(10.)).py(px(6.))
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
        if display_lines.is_empty() && !self.streaming && !self.has_searched {
            let (title, sub, icon) = if self.mode == QueryMode::Stream {
                ("选择左侧预设开始查询日志", "流式模式实时追加输出，自动滚到最新", "▤")
            } else {
                ("输入关键字后点击搜索", "搜索模式按时间倒序返回匹配行", "⌕")
            };
            lines_area = lines_area.child(v_flex().id("logs-empty").gap_2().items_center().justify_center().py(px(80.))
                .child(Label::new(icon).text_size(px(36.)).text_color(super::ui_style::tinted(0xffffff, 0.35)))
                .child(Label::new(title).text_sm().text_color(super::ui_style::code_muted_c()))
                .child(Label::new(sub).text_xs().text_color(super::ui_style::code_muted_c())));
        }
        if self.mode == QueryMode::Search && !self.search_keyword.trim().is_empty()
            && !self.is_searching && display_lines.is_empty() && self.has_searched && self.summary_rows.is_empty()
        {
            let msg = if self.search_failed { "搜索未成功（服务器不可达或执行失败），结果不可用 —— 请查看错误提示" } else { "未找到匹配结果" };
            let msg_color = if self.search_failed { color(0xf87171) } else { super::ui_style::code_muted_c() };
            lines_area = lines_area.child(v_flex().id("logs-no-match").gap_2().items_center().justify_center().py(px(80.))
                .child(Label::new(msg).text_sm().text_color(msg_color)));
        }
        if !display_lines.is_empty() {
            let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
            for (i, line) in display_lines.iter().enumerate() {
                let is_current = current_match_row == Some(i);
                let mut row = h_flex().id(ElementId::Name(format!("logs-line-{}", i).into()))
                    .gap_2().items_start().px(px(4.)).py(px(2.)).rounded(px(2.))
                    .when(is_current, |r| r.bg(tinted(0x5fc8f5, 0.20)).border_l_4().border_color(color(0x5fc8f5)))
                    .when(!is_current && line.is_match, |r| r.bg(tinted(0xf59e0b, 0.10)).border_l_4().border_color(color(0xf59e0b)));
                if search_mode {
                    row = row.child(Label::new(line.line_num.clone().unwrap_or_default()).text_xs()
                        .text_color(super::ui_style::code_muted_c()).w(px(50.))
                        .id(ElementId::Name(format!("logs-num-{}", i).into())));
                }
                row = row.child(Label::new(format!("[{}]", line.server_name)).text_xs()
                    .text_color(color(server_palette_color(&line.server_id))).min_w(px(80.))
                    .id(ElementId::Name(format!("logs-srv-{}", i).into())));
                let segs = styled_segments(&line.content, &keyword_hl);
                row = row.child(h_flex().id(ElementId::Name(format!("logs-content-{}", i).into()))
                    .flex_1().flex_wrap().gap_0()
                    .children(segs.into_iter().enumerate().map(move |(si, seg)| {
                        Label::new(seg.text).text_xs().text_color(color(seg.color))
                            .id(ElementId::Name(format!("logs-seg-{}-{}", i, si).into()))
                    })));
                rows.push(row.into_any_element());
            }
            lines_area = lines_area.children(rows);
        }

        let output = v_flex().id("logs-output").flex_1().min_w(px(0.)).h_full().flex().flex_col().overflow_hidden()
            .border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg()).rounded(px(8.))
            .child(mode_bar)
            .when_some(search_row, |q, s| q.child(s))
            .child(status_bar)
            .child(lines_area)
            .child(Label::new(self.status.clone()).text_xs().text_color(super::ui_style::muted_c()).px(px(12.)).py(px(4.)));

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
            let dialog = card("logs-preset-form").w(px(680.)).flex().flex_col().gap_3().max_h(px(780.)).overflow_y_scrollbar()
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
                        .child(Label::new("⚠").text_sm().text_color(color(0xf59e0b)))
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
        let segs = styled_segments(line, "fail");
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, line);
        assert!(segs.iter().any(|s| s.text == "INFO" && s.color == 0x5fc8f5));
        assert!(segs.iter().any(|s| s.text == "ERROR" && s.color == 0xf87171));
        assert!(segs.iter().any(|s| s.text == "fail" && s.color == 0xfde047));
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
}
