//! Nginx 管理：对齐原版 12 个子页签（Server/Upstream/HTTP/Stream/Cert/模板/基本设置/额外参数/黑白名单/密码文件/静态站点/日志），
//! 保留预设列表、生成配置编辑器（行号）、预检与重载 mock 确认。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyWindowHandle, App, AppContext, Context, ElementId, Entity, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use supertool_core::db::nginx::{
    NginxBasicSetting, NginxCert, NginxDenyAllow, NginxHttpParam, NginxLocation, NginxLogEntry,
    NginxParam, NginxPassword, NginxPreset, NginxServer, NginxStream, NginxTemplate,
    NginxUpstream, NginxUpstreamServer, NginxWwwDir,
};

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::file_picker;
use super::ui_style::{
    card, color, danger_btn, is_light_mode, modal_card, modal_close_btn, modal_footer, modal_header,
    modal_overlay, modal_title, muted_c, page_bg, primary_btn, secondary_btn, surface_alt_c,
    text_c, tinted, border_c,
};
use super::w5_state::parse_nginx_server_summary;

// ====================================================================
// 页内 12 子 tab（顺序/文案对齐 NginxManager.vue 的 tabs 数组）
// ====================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NginxTab { Server, Upstream, Http, Stream, Cert, Template, Basic, Param, Deny, Password, Www, Log }

impl NginxTab {
    pub const ALL: [NginxTab; 12] = [
        NginxTab::Server, NginxTab::Upstream, NginxTab::Http, NginxTab::Stream,
        NginxTab::Cert, NginxTab::Template, NginxTab::Basic, NginxTab::Param,
        NginxTab::Deny, NginxTab::Password, NginxTab::Www, NginxTab::Log,
    ];
    pub fn key(self) -> &'static str {
        match self {
            NginxTab::Server => "server", NginxTab::Upstream => "upstream",
            NginxTab::Http => "http", NginxTab::Stream => "stream",
            NginxTab::Cert => "cert", NginxTab::Template => "template",
            NginxTab::Basic => "basic", NginxTab::Param => "param",
            NginxTab::Deny => "deny", NginxTab::Password => "password",
            NginxTab::Www => "www", NginxTab::Log => "log",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            NginxTab::Server => "Server", NginxTab::Upstream => "Upstream",
            NginxTab::Http => "HTTP", NginxTab::Stream => "Stream",
            NginxTab::Cert => "Cert", NginxTab::Template => "模板",
            NginxTab::Basic => "基本设置", NginxTab::Param => "额外参数",
            NginxTab::Deny => "黑白名单", NginxTab::Password => "密码文件",
            NginxTab::Www => "静态站点", NginxTab::Log => "日志",
        }
    }
    fn title(self) -> &'static str {
        match self {
            NginxTab::Server => "Server 配置", NginxTab::Upstream => "Upstream 配置",
            NginxTab::Http => "HTTP 全局参数", NginxTab::Stream => "Stream 配置",
            NginxTab::Cert => "证书", NginxTab::Template => "配置模板",
            NginxTab::Basic => "全局基础参数", NginxTab::Param => "额外参数",
            NginxTab::Deny => "IP 黑白名单", NginxTab::Password => "密码文件 (auth_basic)",
            NginxTab::Www => "静态站点目录", NginxTab::Log => "日志登记",
        }
    }
    fn add_label(self) -> &'static str {
        match self {
            NginxTab::Server => "＋ 新增 Server", NginxTab::Upstream => "＋ 新增 Upstream",
            NginxTab::Http => "＋ 新增参数", NginxTab::Stream => "＋ 新增 Stream",
            NginxTab::Cert => "＋ 新增证书", NginxTab::Template => "＋ 新增模板",
            NginxTab::Basic => "＋ 新增参数", NginxTab::Param => "＋ 新增参数",
            NginxTab::Deny => "＋ 新增名单", NginxTab::Password => "＋ 新增密码",
            NginxTab::Www => "＋ 新增站点目录", NginxTab::Log => "＋ 新增日志",
        }
    }
    fn empty_title(self) -> &'static str {
        match self {
            NginxTab::Server => "暂无 Server 配置", NginxTab::Upstream => "暂无 Upstream 配置",
            NginxTab::Http => "暂无 HTTP 参数", NginxTab::Stream => "暂无 Stream 配置",
            NginxTab::Cert => "暂无证书", NginxTab::Template => "暂无模板配置",
            NginxTab::Basic => "暂无全局参数，点击上方按钮添加", NginxTab::Param => "暂无额外参数",
            NginxTab::Deny => "暂无黑白名单", NginxTab::Password => "暂无密码文件",
            NginxTab::Www => "暂无静态站点目录", NginxTab::Log => "暂无日志登记",
        }
    }
}

// ====================================================================
// 小工具
// ====================================================================

fn now_iso() -> String { chrono::Utc::now().to_rfc3339() }
fn eid(s: String) -> ElementId { ElementId::Name(s.into()) }
fn s_val(v: &Value, k: &str) -> String { v.get(k).and_then(Value::as_str).unwrap_or("").to_string() }
fn i_val(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0)
}
fn b_val(v: &Value, k: &str, default: bool) -> bool {
    v.get(k).and_then(|x| x.as_bool().or_else(|| x.as_i64().map(|n| n != 0))).unwrap_or(default)
}
fn row_s(row: Option<&Value>, k: &str) -> String { row.map(|v| s_val(v, k)).unwrap_or_default() }
fn row_i(row: Option<&Value>, k: &str, default: i64) -> i64 { row.filter(|v| v.get(k).is_some()).map(|v| i_val(v, k)).unwrap_or(default) }
fn hv(vals: &HashMap<String, String>, k: &str) -> String { vals.get(k).cloned().unwrap_or_default() }
fn sv(vals: &HashMap<String, String>, k: &str) -> String { hv(vals, k).trim().to_string() }
fn iv(vals: &HashMap<String, String>, k: &str, default: i64) -> i64 { sv(vals, k).parse().unwrap_or(default) }
fn bv(vals: &HashMap<String, String>, k: &str) -> bool { hv(vals, k) == "1" }

fn proxy_type_label(t: i64) -> &'static str {
    match t { 1 => "TCP", 2 => "UDP", _ => "HTTP" }
}
fn strategy_label(s: &str) -> String {
    match s {
        "polling" => "轮询".into(), "ip_hash" => "IP Hash".into(),
        "least_conn" => "最小连接".into(), "random" => "随机".into(),
        "" => "轮询".into(), other => other.to_string(),
    }
}
fn fg_on_theme(hex: u32) -> gpui_kit::Hsla {
    if !is_light_mode() { return color(hex); }
    match hex {
        0x10b981 => color(0x047857),
        0xf87171 | 0xdc2626 | 0xef4444 => color(0xb91c1c),
        0xf59e0b => color(0xb45309),
        0x5fc8f5 => color(0x0369a1),
        0x8b99ad => color(0x475569),
        _ => color(hex),
    }
}
fn badge(id: impl Into<ElementId>, text: impl Into<gpui_kit::SharedString>, fg_hex: u32) -> AnyElement {
    div().id(id).px(px(6.)).py(px(1.)).rounded(px(4.)).bg(tinted(fg_hex, 0.16))
        .child(Label::new(text).text_xs().text_color(fg_on_theme(fg_hex)))
        .into_any_element()
}
fn empty_state(id: &'static str, title: &str, sub: &str) -> AnyElement {
    v_flex().id(id).items_center().justify_center().py(px(32.)).gap_1()
        .child(Label::new(title.to_string()).text_sm().text_color(muted_c()))
        .child(Label::new(sub.to_string()).text_xs().text_color(muted_c()))
        .into_any_element()
}

/// 只允许在隔离目录内导航/选择（Www 文件选择器用）。
pub fn path_within_root(root: &Path, candidate: &Path) -> bool {
    let root_c = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let cand_c = candidate.canonicalize().unwrap_or_else(|_| candidate.to_path_buf());
    cand_c.starts_with(&root_c)
}

/// 取文本末尾 max 行（日志本地查看用）。
pub fn tail_lines(text: &str, max: usize) -> Vec<String> {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if max > 0 && lines.len() > max { lines[lines.len() - max..].to_vec() } else { lines }
}

// ====================================================================
// 通用表单状态（标准 Input / Textarea / Select / Checkbox 居中 Modal）
// ====================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
enum FormContext { Main, Node(String), Loc(String) }

enum FieldKind {
    Text,
    Textarea { height: f32 },
    Select { values: Vec<String> },
    Checkbox,
}

struct FormField {
    key: String,
    label: String,
    kind: FieldKind,
    input: Option<Entity<InputState>>,
    textarea: Option<Entity<TextareaState>>,
    dropdown: Option<Dropdown>,
    checked: bool,
    visible_if: Vec<(String, Vec<String>)>,
}

struct FormState {
    kind: &'static str,
    title: String,
    id: String,
    preset_id: String,
    ctx: FormContext,
    edit_row: Option<Value>,
    fields: Vec<FormField>,
    error: String,
    saving: bool,
    pending: Vec<(Entity<InputState>, String)>,
    pending_ta: Vec<(Entity<TextareaState>, String)>,
}

fn field_value_raw(field: &FormField, cx: &App) -> String {
    match &field.kind {
        FieldKind::Text => field.input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(),
        FieldKind::Textarea { .. } => field.textarea.as_ref().map(|t| t.read(cx).value().to_string()).unwrap_or_default(),
        FieldKind::Select { values, .. } => field.dropdown.as_ref()
            .and_then(|d| d.state.read(cx).selected_index(cx))
            .and_then(|ip| values.get(ip.row).cloned())
            .unwrap_or_default(),
        FieldKind::Checkbox => if field.checked { "1".into() } else { "0".into() },
    }
}

fn field_visible(form: &FormState, field: &FormField, cx: &App) -> bool {
    field.visible_if.iter().all(|(k, allowed)| {
        let v = form.fields.iter().find(|f| f.key == *k).map(|f| field_value_raw(f, cx)).unwrap_or_default();
        allowed.iter().any(|a| a == &v)
    })
}

struct NodesState { upstream_id: String, upstream_name: String, rows: Vec<Value> }
struct LocsState { server_id: String, server_name: String, rows: Vec<Value> }

struct TailState { title: String, lines: Vec<String>, note: String }

struct WwwPickerState {
    open: bool,
    root: PathBuf,
    current: PathBuf,
    entries: Vec<(String, PathBuf)>,
    error: String,
    target_id: String,
    target_name: String,
}
impl Default for WwwPickerState {
    fn default() -> Self {
        Self { open: false, root: PathBuf::from("/"), current: PathBuf::from("/"), entries: Vec::new(),
            error: String::new(), target_id: String::new(), target_name: String::new() }
    }
}

struct LoadedNginxData {
    presets: Vec<Value>,
    server_opts: Vec<(String, String)>,
    servers: Vec<Value>,
    upstreams: Vec<Value>,
    http_params: Vec<Value>,
    streams: Vec<Value>,
    certs: Vec<Value>,
    templates: Vec<Value>,
    basic: Vec<Value>,
    params: Vec<Value>,
    denies: Vec<Value>,
    passwords: Vec<Value>,
    www: Vec<Value>,
    logs: Vec<Value>,
    config: String,
    pid: String,
    log_files: Vec<String>,
}

fn to_values<T: serde::Serialize>(v: &T) -> Vec<Value> {
    serde_json::to_value(v).ok().and_then(|x| x.as_array().cloned()).unwrap_or_default()
}

pub struct NginxView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    pub presets: Vec<(String, String)>,
    selected_preset: Option<String>,
    preset_rows: Vec<Value>,
    all_servers: Vec<(String, String)>,
    tab: NginxTab,
    servers: Vec<Value>,
    upstreams: Vec<Value>,
    http_params: Vec<Value>,
    streams: Vec<Value>,
    certs: Vec<Value>,
    templates: Vec<Value>,
    basic_settings: Vec<Value>,
    params: Vec<Value>,
    denies: Vec<Value>,
    passwords: Vec<Value>,
    www_dirs: Vec<Value>,
    logs: Vec<Value>,
    isolated_log_files: Vec<String>,
    query: String,
    query_input: Entity<InputState>,
    config_path: String,
    config_editor: Entity<TextareaState>,
    editor_open: bool,
    generated_config: String,
    open_editor_on_load: bool,
    pending_status: Option<String>,
    status: String,
    test_output: String,
    confirm_reload: bool,
    deploy_approval: bool,

    form: Option<FormState>,
    confirm_delete: Option<(String, String, String)>,
    info_modal: Option<(String, String)>,
    nodes_for: Option<NodesState>,
    locs_for: Option<LocsState>,
    tail_modal: Option<TailState>,
    picker: WwwPickerState,
    www_new_dir_input: Entity<InputState>,
    www_picked: Option<(String, String)>,
    loaded_once: bool,
}

// ====================================================================
// reload：一次加载预设 + 当前预设的 12 子页数据 + 生成配置
// ====================================================================

impl NginxView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索 server_name / 端口 / 路径…"));
        let config_editor = cx.new(|cx| TextareaState::new(window, cx));
        let www_new_dir_input = cx.new(|cx| InputState::new(window, cx).placeholder("新目录名称（仅隔离目录内）"));
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        Self {
            bridge, window: window.window_handle(),
            presets: Vec::new(), selected_preset: None, preset_rows: Vec::new(), all_servers: Vec::new(),
            tab: NginxTab::Server,
            servers: Vec::new(), upstreams: Vec::new(), http_params: Vec::new(), streams: Vec::new(),
            certs: Vec::new(), templates: Vec::new(), basic_settings: Vec::new(), params: Vec::new(),
            denies: Vec::new(), passwords: Vec::new(), www_dirs: Vec::new(), logs: Vec::new(),
            isolated_log_files: Vec::new(),
            query: String::new(), query_input,
            config_path: "/tmp/nginx-w5-test/nginx.conf".into(), config_editor,
            editor_open: false, generated_config: String::new(), open_editor_on_load: false,
            pending_status: None,
            status: "正在加载 Nginx 预设…".into(), test_output: String::new(),
            confirm_reload: false, deploy_approval: false,
            form: None, confirm_delete: None, info_modal: None,
            nodes_for: None, locs_for: None, tail_modal: None,
            picker: WwwPickerState::default(), www_new_dir_input, www_picked: None,
            loaded_once: false,
        }
    }

    fn set_textarea(&self, value: &str, cx: &mut Context<Self>) {
        let input = self.config_editor.clone(); let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    /// 重新读取预设/隔离库数据；若已选预设则同时重算生成配置。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let pid_hint = self.selected_preset.clone().unwrap_or_default();
        let force_editor = self.open_editor_on_load;
        self.open_editor_on_load = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let presets_resp = core.get_all_nginx_presets().await?;
            if !presets_resp.success { return Err(presets_resp.error.unwrap_or_else(|| "读取预设失败".into())); }
            let presets_typed = presets_resp.data.unwrap_or_default();
            let presets = to_values(&presets_typed);
            let pid = if !pid_hint.is_empty() && presets_typed.iter().any(|p| p.id == pid_hint) {
                pid_hint
            } else {
                presets_typed.first().map(|p| p.id.clone()).unwrap_or_default()
            };
            let server_opts = core.db_read(|conn| -> Result<Vec<(String, String)>, String> {
                let mut stmt = conn.prepare("SELECT id, COALESCE(name,''), COALESCE(host,'') FROM servers ORDER BY name").map_err(|e| e.to_string())?;
                let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(|e| e.to_string())?;
                Ok(rows.filter_map(|r| r.ok()).map(|(id, name, host)| {
                    let label = if !name.trim().is_empty() { format!("{} ({})", name, host) } else if !host.trim().is_empty() { host } else { id.clone() };
                    (id, label)
                }).collect())
            })??;
            let log_dir = core.app_dir().join("nginx-logs");
            let _ = std::fs::create_dir_all(&log_dir);
            let mut log_files: Vec<String> = std::fs::read_dir(&log_dir).map(|rd| rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()).unwrap_or_default();
            log_files.sort();
            if pid.is_empty() {
                return Ok(LoadedNginxData {
                    presets, server_opts, servers: vec![], upstreams: vec![], http_params: vec![], streams: vec![],
                    certs: vec![], templates: vec![], basic: vec![], params: vec![], denies: vec![], passwords: vec![],
                    www: vec![], logs: vec![], config: String::new(), pid, log_files,
                });
            }
            let servers_typed = core.get_servers_by_preset(&pid).await?.data.unwrap_or_default();
            let upstreams_typed = core.get_upstreams_by_preset(&pid).await?.data.unwrap_or_default();
            let http_typed = core.get_http_params_by_preset(&pid).await?.data.unwrap_or_default();
            let streams_typed = core.get_streams_by_preset(&pid).await?.data.unwrap_or_default();
            let certs_typed = core.get_certs_by_preset(&pid).await?.data.unwrap_or_default();
            let templates_typed = core.get_templates_by_preset(&pid).await?.data.unwrap_or_default();
            let basic_typed = core.get_basic_settings(&pid).await?.data.unwrap_or_default();
            let params_typed = core.get_params_by_preset(&pid).await?.data.unwrap_or_default();
            let denies_typed = core.get_deny_allows_by_preset(&pid).await?.data.unwrap_or_default();
            let passwords_typed = core.get_passwords_by_preset(&pid).await?.data.unwrap_or_default();
            let www_typed = core.get_www_dirs_by_preset(&pid).await?.data.unwrap_or_default();
            let logs_typed = core.get_logs_by_preset(&pid).await?.data.unwrap_or_default();
            let cfg_resp = core.generate_nginx_config(&pid).await?;
            let config = if cfg_resp.success {
                cfg_resp.data.unwrap_or_default()
            } else {
                let e = cfg_resp.error.unwrap_or_else(|| "未知错误".into());
                fallback_config(&e)
            };
            Ok(LoadedNginxData {
                presets, server_opts,
                servers: to_values(&servers_typed), upstreams: to_values(&upstreams_typed),
                http_params: to_values(&http_typed), streams: to_values(&streams_typed),
                certs: to_values(&certs_typed), templates: to_values(&templates_typed),
                basic: to_values(&basic_typed), params: to_values(&params_typed),
                denies: to_values(&denies_typed), passwords: to_values(&passwords_typed),
                www: to_values(&www_typed), logs: to_values(&logs_typed),
                config, pid, log_files,
            })
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(d) => {
                        this.presets = d.presets.iter().map(|p| (s_val(p, "id"), s_val(p, "name"))).collect();
                        this.preset_rows = d.presets;
                        this.all_servers = d.server_opts;
                        this.servers = d.servers;
                        this.upstreams = d.upstreams;
                        this.http_params = d.http_params;
                        this.streams = d.streams;
                        this.certs = d.certs;
                        this.templates = d.templates;
                        this.basic_settings = d.basic;
                        this.params = d.params;
                        this.denies = d.denies;
                        this.passwords = d.passwords;
                        this.www_dirs = d.www;
                        this.logs = d.logs;
                        this.isolated_log_files = d.log_files;
                        this.generated_config = d.config.clone();
                        this.selected_preset = if d.pid.is_empty() { None } else { Some(d.pid.clone()) };
                        if (force_editor || this.editor_open) && !d.config.is_empty() {
                            this.set_textarea(&d.config, cx);
                            this.editor_open = true;
                        }
                        if force_editor {
                            let name = this.presets.iter().find(|(id, _)| id == &d.pid).map(|(_, n)| n.clone()).unwrap_or_default();
                            let (names, listens, _) = parse_nginx_server_summary(&d.config);
                            this.status = format!("预设「{}」配置已生成（{} 个 server_name，{} 个 listen）", name, names.len(), listens.len());
                        } else {
                            this.status = this.pending_status.take().unwrap_or_else(|| {
                                if d.pid.is_empty() {
                                    "尚无 Nginx 预设：点击左侧「新增预设」开始配置".into()
                                } else {
                                    format!("Nginx 预设 {} 个 · 当前预设已加载 {} 个子页数据", this.presets.len(), 12)
                                }
                            });
                        }
                    }
                    Err(e) => {
                        this.status = format!("读取 Nginx 数据失败: {}", e);
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn select_preset(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected_preset = Some(id);
        self.open_editor_on_load = true;
        self.reload(cx);
    }

    pub fn preview_config(&mut self, cx: &mut Context<Self>) {
        if let Some(_id) = self.selected_preset.clone() {
            self.open_editor_on_load = true;
            self.reload(cx);
        } else {
            self.status = "请先选择一个 Nginx 预设".into();
            cx.notify();
        }
    }
}

fn fallback_config(err: &str) -> String {
    format!("events {{ worker_connections 1024; }}\nhttp {{\n  server {{\n    listen 80;\n    server_name example.test;\n    root /tmp/nginx-w5-test/html;\n  }}\n}}\n# core 生成回退（演示配置）: {}", err)
}

fn bind_form_dropdown(d: &Dropdown, cx: &mut Context<NginxView>) {
    on_select_confirm(&d.state, cx, |_v, _sel, cx| { cx.notify(); });
}

fn form_title(kind: &str, is_edit: bool) -> String {
    let label = match kind {
        "preset" => "预设", "server" => "Server", "location" => "Location",
        "upstream" => "Upstream", "upnode" => "上游服务器", "http" => "HTTP 参数",
        "stream" => "Stream", "cert" => "证书", "template" => "模板",
        "basic" => "基本设置", "param" => "额外参数", "deny" => "黑白名单",
        "password" => "密码文件", "www" => "站点目录", "log" => "日志登记",
        other => other,
    };
    format!("{} {}", if is_edit { "编辑" } else { "新增" }, label)
}

fn vis(pairs: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    pairs.iter().map(|(k, vs)| (k.to_string(), vs.iter().map(|s| s.to_string()).collect())).collect()
}

impl NginxView {
    fn mk_input(&self, window: &mut Window, cx: &mut Context<Self>, placeholder: &'static str, masked: bool) -> Entity<InputState> {
        cx.new(|cx| {
            let st = InputState::new(window, cx).placeholder(placeholder);
            if masked { st.masked(true) } else { st }
        })
    }

    fn mk_textarea(&self, window: &mut Window, cx: &mut Context<Self>, placeholder: &'static str) -> Entity<TextareaState> {
        cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder))
    }

    fn f_text(&self, window: &mut Window, cx: &mut Context<Self>,
              pending: &mut Vec<(Entity<InputState>, String)>,
              key: &'static str, label: &'static str, value: String, placeholder: &'static str) -> FormField {
        let inp = self.mk_input(window, cx, placeholder, false);
        pending.push((inp.clone(), value));
        FormField { key: key.into(), label: label.into(), kind: FieldKind::Text,
            input: Some(inp), textarea: None, dropdown: None, checked: false, visible_if: Vec::new() }
    }

    fn f_masked(&self, window: &mut Window, cx: &mut Context<Self>,
                pending: &mut Vec<(Entity<InputState>, String)>,
                key: &'static str, label: &'static str, value: String, placeholder: &'static str) -> FormField {
        let inp = self.mk_input(window, cx, placeholder, true);
        pending.push((inp.clone(), value));
        FormField { key: key.into(), label: label.into(), kind: FieldKind::Text,
            input: Some(inp), textarea: None, dropdown: None, checked: false, visible_if: Vec::new() }
    }

    fn f_area(&self, window: &mut Window, cx: &mut Context<Self>,
              pending_ta: &mut Vec<(Entity<TextareaState>, String)>,
              key: &'static str, label: &'static str, value: String, placeholder: &'static str, height: f32) -> FormField {
        let ta = self.mk_textarea(window, cx, placeholder);
        pending_ta.push((ta.clone(), value));
        FormField { key: key.into(), label: label.into(), kind: FieldKind::Textarea { height },
            input: None, textarea: Some(ta), dropdown: None, checked: false, visible_if: Vec::new() }
    }

    fn f_select(&self, window: &mut Window, cx: &mut Context<Self>,
                key: &'static str, label: &'static str, current: String,
                mut options: Vec<(String, String)>, visible_if: Vec<(String, Vec<String>)>) -> FormField {
        if !options.iter().any(|(v, _)| v == &current) {
            let lbl = if current.is_empty() { "（默认）".to_string() } else { current.clone() };
            options.push((current.clone(), lbl));
        }
        let values: Vec<String> = options.iter().map(|(v, _)| v.clone()).collect();
        let labels: Vec<String> = options.iter().map(|(_, l)| l.clone()).collect();
        let idx = values.iter().position(|v| v == &current).unwrap_or(0);
        let dd = Dropdown::new(labels.clone(), Some(idx), window, cx);
        bind_form_dropdown(&dd, cx);
        FormField { key: key.into(), label: label.into(), kind: FieldKind::Select { values },
            input: None, textarea: None, dropdown: Some(dd), checked: false, visible_if }
    }

    fn f_check(key: &'static str, label: &'static str, checked: bool, visible_if: Vec<(String, Vec<String>)>) -> FormField {
        FormField { key: key.into(), label: label.into(), kind: FieldKind::Checkbox,
            input: None, textarea: None, dropdown: None, checked, visible_if }
    }

    fn with_empty(opts: Vec<(String, String)>, empty_label: &str) -> Vec<(String, String)> {
        let mut v = vec![(String::new(), empty_label.to_string())];
        v.extend(opts);
        v
    }

    fn cert_options(&self) -> Vec<(String, String)> {
        self.certs.iter().map(|c| {
            let id = s_val(c, "id");
            let name = s_val(c, "name");
            let domain = s_val(c, "domain");
            let pem = s_val(c, "pem");
            let label = if !name.is_empty() { name } else if !domain.is_empty() { domain } else if !pem.is_empty() { pem } else { id.clone() };
            (id, label)
        }).collect()
    }
    fn upstream_options(&self) -> Vec<(String, String)> {
        self.upstreams.iter().map(|u| (s_val(u, "id"), s_val(u, "name"))).collect()
    }
    fn deny_options(&self) -> Vec<(String, String)> {
        self.denies.iter().map(|d| {
            let id = s_val(d, "id"); let name = s_val(d, "name"); let ip = s_val(d, "ip");
            (id, if !name.is_empty() { name } else { ip })
        }).collect()
    }
    fn password_options(&self) -> Vec<(String, String)> {
        self.passwords.iter().map(|p| {
            let id = s_val(p, "id"); let name = s_val(p, "name"); let path = s_val(p, "path");
            (id, if !name.is_empty() { name } else { path })
        }).collect()
    }
    fn template_options(&self) -> Vec<(String, String)> {
        self.templates.iter().map(|t| (s_val(t, "id"), s_val(t, "name"))).collect()
    }
    fn server_options(&self) -> Vec<(String, String)> {
        Self::with_empty(self.all_servers.clone(), "跟随预设绑定的服务器")
    }

    fn open_form(&mut self, kind: &'static str, edit_row: Option<Value>, ctx: FormContext, window: &mut Window, cx: &mut Context<Self>) {
        let preset_id = self.selected_preset.clone().unwrap_or_default();
        let is_edit = edit_row.is_some();
        let row = edit_row.clone().unwrap_or_else(|| json!({}));
        let id = if is_edit { s_val(&row, "id") } else { uuid::Uuid::new_v4().to_string() };
        let mut pending = Vec::new();
        let mut pending_ta = Vec::new();
        let fields = self.build_fields(kind, &row, is_edit, &ctx, window, cx, &mut pending, &mut pending_ta);
        self.form = Some(FormState {
            kind, title: form_title(kind, is_edit), id, preset_id, ctx, edit_row,
            fields, error: String::new(), saving: false, pending, pending_ta,
        });
        cx.notify();
    }

    fn build_fields(&self, kind: &str, row: &Value, is_edit: bool, ctx: &FormContext,
                    window: &mut Window, cx: &mut Context<Self>,
                    pending: &mut Vec<(Entity<InputState>, String)>,
                    pending_ta: &mut Vec<(Entity<TextareaState>, String)>) -> Vec<FormField> {
        let mut f: Vec<FormField> = Vec::new();
        let v = |k: &str| s_val(row, k);
        let n = |k: &str, d: i64| if row.get(k).is_some() { i_val(row, k) } else { d };
        match kind {
            "preset" => {
                f.push(self.f_text(window, cx, pending, "name", "预设名称 *", v("name"), "例如：生产环境API配置"));
                f.push(self.f_text(window, cx, pending, "groupName", "分组", v("groupName"), "例如：生产 / 测试"));
                f.push(self.f_select(window, cx, "serverId", "服务器", v("serverId"), self.server_options(), Vec::new()));
                f.push(self.f_text(window, cx, pending, "configPath", "配置文件路径", if is_edit { v("configPath") } else { "/etc/nginx/nginx.conf".into() }, "例如：/etc/nginx/nginx.conf"));
                f.push(self.f_area(window, cx, pending_ta, "description", "描述", v("description"), "可选描述信息", 64.));
            }
            "server" => {
                f.push(self.f_select(window, cx, "proxyType", "代理类型", n("proxyType", 0).to_string(),
                    vec![("0".into(), "HTTP".into()), ("1".into(), "TCP".into()), ("2".into(), "UDP".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "listen", "监听端口 *", if is_edit { v("listen") } else { "80".into() }, "80 或 443 ssl"));
                f.push(self.f_text(window, cx, pending, "serverName", "serverName", v("serverName"), "example.com"));
                f.push(self.f_text(window, cx, pending, "ip", "监听 IP", v("ip"), "0.0.0.0"));
                f.push(self.f_text(window, cx, pending, "descr", "描述", v("descr"), "可选描述"));
                f.push(Self::f_check("def", "default", b_val(row, "def", false), Vec::new()));
                f.push(Self::f_check("ipv6", "IPv6", b_val(row, "ipv6", false), Vec::new()));
                f.push(self.f_select(window, cx, "ssl", "SSL", if b_val(row, "ssl", false) { "1".into() } else { "0".into() },
                    vec![("0".into(), "关闭".into()), ("1".into(), "开启".into())], Vec::new()));
                f.push(self.f_select(window, cx, "certId", "证书", v("certId"), Self::with_empty(self.cert_options(), "无（使用 PEM/Key 路径）"), Vec::new()));
                f.push(self.f_text(window, cx, pending, "pem", "PEM 路径", v("pem"), "/etc/nginx/ssl/cert.pem"));
                f.push(self.f_text(window, cx, pending, "key", "Key 路径", v("key"), "/etc/nginx/ssl/cert.key"));
                f.push(Self::f_check("rewrite", "HTTP→HTTPS 跳转", b_val(row, "rewrite", false), Vec::new()));
                f.push(self.f_text(window, cx, pending, "rewriteListen", "重定向端口", if is_edit { v("rewriteListen") } else { "80".into() }, "80"));
                f.push(self.f_select(window, cx, "http2", "HTTP/2", n("http2", 0).to_string(),
                    vec![("0".into(), "禁用".into()), ("1".into(), "旧版".into()), ("2".into(), "新版".into())], Vec::new()));
                f.push(self.f_select(window, cx, "protocols", "TLS 协议", v("protocols"),
                    vec![
                        (String::new(), "默认（不指定）".into()),
                        ("TLSv1.2 TLSv1.3".into(), "TLSv1.2 TLSv1.3".into()),
                        ("TLSv1.2".into(), "TLSv1.2".into()),
                        ("TLSv1.3".into(), "TLSv1.3".into()),
                        ("TLSv1 TLSv1.1 TLSv1.2 TLSv1.3".into(), "TLSv1 / TLSv1.1 / TLSv1.2 / TLSv1.3".into()),
                    ], Vec::new()));
                f.push(Self::f_check("proxyProtocol", "proxy protocol", b_val(row, "proxyProtocol", false), Vec::new()));
                f.push(self.f_select(window, cx, "passwordId", "密码验证", v("passwordId"), Self::with_empty(self.password_options(), "无"), Vec::new()));
                f.push(self.f_select(window, cx, "denyAllow", "黑白名单策略", n("denyAllow", 0).to_string(),
                    vec![("0".into(), "无".into()), ("1".into(), "仅拒绝".into()), ("2".into(), "仅允许".into()), ("3".into(), "同时".into())], Vec::new()));
                f.push(self.f_select(window, cx, "denyId", "拒绝规则", v("denyId"), Self::with_empty(self.deny_options(), "无"), Vec::new()));
                f.push(self.f_select(window, cx, "allowId", "允许规则", v("allowId"), Self::with_empty(self.deny_options(), "无"), Vec::new()));
                f.push(self.f_select(window, cx, "proxyUpstreamId", "代理 Upstream", v("proxyUpstreamId"), Self::with_empty(self.upstream_options(), "无"), Vec::new()));
                f.push(Self::f_check("enabled", "启用", b_val(row, "enabled", true), Vec::new()));
            }
            "location" => {
                f.push(self.f_text(window, cx, pending, "path", "路径 *", if is_edit { v("path") } else { "/".into() }, "/api"));
                f.push(self.f_select(window, cx, "locType", "类型", n("locType", 0).to_string(),
                    vec![("0".into(), "反向代理".into()), ("1".into(), "静态目录".into()), ("2".into(), "上游集群".into()),
                         ("3".into(), "空白".into()), ("4".into(), "重定向".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "value", "目标 / 状态码", v("value"), "http://127.0.0.1:8080 或 302"));
                f.push(self.f_select(window, cx, "upstreamType", "上游协议", n("upstreamType", 0).to_string(),
                    vec![("0".into(), "http".into()), ("1".into(), "https".into())], Vec::new()));
                f.push(self.f_select(window, cx, "upstreamId", "上游集群", v("upstreamId"), Self::with_empty(self.upstream_options(), "无"), Vec::new()));
                f.push(self.f_text(window, cx, pending, "upstreamPath", "上游路径", v("upstreamPath"), "/path"));
                f.push(self.f_select(window, cx, "rootType", "静态目录类型", if v("rootType").is_empty() { "root".into() } else { v("rootType") },
                    vec![("root".into(), "root 目录".into()), ("alias".into(), "alias 别名".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "rootPath", "静态目录路径", v("rootPath"), "/var/www/html"));
                f.push(self.f_text(window, cx, pending, "rootPage", "首页文件", v("rootPage"), "index.html"));
                f.push(self.f_text(window, cx, pending, "returnUrl", "重定向地址", v("returnUrl"), "https://example.com$request_uri"));
                f.push(Self::f_check("returnPath", "追加路径", b_val(row, "returnPath", false), Vec::new()));
                f.push(Self::f_check("header", "Host 转发", b_val(row, "header", false), Vec::new()));
                let hh = v("headerHost");
                let hh_std = ["$host", "$http_host", "$proxy_host", "$server_name"];
                let (mode, custom) = if hh_std.contains(&hh.as_str()) { (hh.clone(), String::new()) }
                    else if hh.is_empty() { ("$host".to_string(), String::new()) }
                    else { ("__custom__".to_string(), hh) };
                f.push(self.f_select(window, cx, "headerHostMode", "Host 值", mode,
                    vec![("$host".into(), "$host".into()), ("$http_host".into(), "$http_host".into()),
                         ("$proxy_host".into(), "$proxy_host".into()), ("$server_name".into(), "$server_name".into()),
                         ("__custom__".into(), "自定义…".into())], Vec::new()));
                let mut hh_custom = self.f_text(window, cx, pending, "headerHostCustom", "自定义 Host 值", custom, "例如 $host:$server_port");
                hh_custom.visible_if = vis(&[("headerHostMode", &["__custom__"])]);
                f.push(hh_custom);
                f.push(Self::f_check("websocket", "WebSocket", b_val(row, "websocket", false), Vec::new()));
                f.push(Self::f_check("cros", "跨域 CORS", b_val(row, "cros", false), Vec::new()));
                f.push(Self::f_check("enabled", "启用", b_val(row, "enabled", true), Vec::new()));
                f.push(self.f_text(window, cx, pending, "descr", "描述", v("descr"), "可选描述"));
            }
            "upstream" => {
                f.push(self.f_text(window, cx, pending, "name", "名称 *", v("name"), "例如：backend-api"));
                f.push(self.f_select(window, cx, "proxyType", "代理类型", n("proxyType", 0).to_string(),
                    vec![("0".into(), "HTTP".into()), ("1".into(), "TCP".into()), ("2".into(), "UDP".into())], Vec::new()));
                f.push(self.f_select(window, cx, "strategy", "负载均衡策略", if v("strategy").is_empty() { "polling".into() } else { v("strategy") },
                    vec![("polling".into(), "轮询 (polling)".into()), ("ip_hash".into(), "IP Hash".into()),
                         ("least_conn".into(), "最小连接".into()), ("random".into(), "随机".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "descr", "描述", v("descr"), "可选描述"));
                f.push(Self::f_check("monitor", "节点监控", b_val(row, "monitor", false), Vec::new()));
            }
            "upnode" => {
                f.push(self.f_text(window, cx, pending, "address", "地址 *", v("address"), "127.0.0.1"));
                f.push(self.f_text(window, cx, pending, "port", "端口 *", if is_edit { n("port", 80).to_string() } else { "80".into() }, "80"));
                f.push(self.f_text(window, cx, pending, "weight", "权重", if is_edit { n("weight", 1).to_string() } else { "1".into() }, "1"));
                f.push(self.f_text(window, cx, pending, "maxFails", "最大失败", if is_edit { n("maxFails", 3).to_string() } else { "3".into() }, "3"));
                f.push(self.f_text(window, cx, pending, "failTimeout", "超时", if is_edit { v("failTimeout") } else { "10s".into() }, "10s"));
                f.push(self.f_text(window, cx, pending, "maxConns", "最大连接", if is_edit { n("maxConns", 0).to_string() } else { "0".into() }, "0"));
                let status = if b_val(row, "backup", false) { "backup" } else if b_val(row, "down", false) { "down" } else { "none" };
                f.push(self.f_select(window, cx, "status", "状态", status.to_string(),
                    vec![("none".into(), "无".into()), ("backup".into(), "备用".into()), ("down".into(), "下线".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "param", "附加参数", v("param"), "可选"));
                f.push(Self::f_check("enabled", "启用", b_val(row, "enabled", true), Vec::new()));
            }
            "http" => {
                f.push(self.f_text(window, cx, pending, "name", "参数名 *", v("name"), "参数名 (如 keepalive_timeout)"));
                f.push(self.f_text(window, cx, pending, "value", "参数值", v("value"), "参数值 (如 65s)"));
                f.push(Self::f_check("enabled", "启用", b_val(row, "enabled", true), Vec::new()));
            }
            "stream" => {
                f.push(self.f_text(window, cx, pending, "listen", "监听地址 *", if is_edit { v("listen") } else { "0.0.0.0:80".into() }, "0.0.0.0:80"));
                f.push(self.f_select(window, cx, "protocol", "协议", if v("protocol").is_empty() { "TCP".into() } else { v("protocol") },
                    vec![("TCP".into(), "TCP".into()), ("UDP".into(), "UDP".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "proxyPass", "代理目标 (proxyPass)", v("proxyPass"), "例如：127.0.0.1:3000"));
                f.push(self.f_select(window, cx, "proxyUpstreamId", "代理 Upstream", v("proxyUpstreamId"), Self::with_empty(self.upstream_options(), "无"), Vec::new()));
                f.push(self.f_select(window, cx, "ssl", "SSL", if b_val(row, "ssl", false) { "1".into() } else { "0".into() },
                    vec![("0".into(), "关闭".into()), ("1".into(), "开启".into())], Vec::new()));
                f.push(self.f_select(window, cx, "certId", "证书", v("certId"), Self::with_empty(self.cert_options(), "无"), Vec::new()));
                f.push(self.f_text(window, cx, pending, "descr", "描述", v("descr"), "可选描述"));
                f.push(Self::f_check("enabled", "启用", b_val(row, "enabled", true), Vec::new()));
            }
            "cert" => {
                f.push(self.f_text(window, cx, pending, "name", "名称 *", v("name"), "例如：example-com-cert"));
                f.push(self.f_select(window, cx, "certType", "获取方式", n("certType", 0).to_string(),
                    vec![("0".into(), "手动/上传（自行填写 PEM 与 Key 路径）".into()),
                         ("1".into(), "ACME 自动签发（DNS 验证）".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "domain", "域名", v("domain"), "example.com,www.example.com"));
                let manual = vis(&[("certType", &["0"])]);
                let mut m = self.f_text(window, cx, pending, "pem", "PEM 路径", v("pem"), "/etc/nginx/ssl/cert.pem"); m.visible_if = manual.clone(); f.push(m);
                let mut k = self.f_text(window, cx, pending, "key", "Key 路径", v("key"), "/etc/nginx/ssl/cert.key"); k.visible_if = manual; f.push(k);
                let acme = vis(&[("certType", &["1"])]);
                let srv = self.f_select(window, cx, "serverId", "目标服务器", v("serverId"), self.server_options(), acme.clone()); f.push(srv);
                f.push(self.f_select(window, cx, "dnsType", "DNS 服务商", v("dnsType"),
                    vec![
                        (String::new(), "请选择".into()), ("ali".into(), "阿里云 DNS".into()),
                        ("dp".into(), "DNSPod".into()), ("tencent".into(), "腾讯云 DNSPod（新版）".into()),
                        ("aws".into(), "AWS Route 53".into()), ("ipv64".into(), "IPv64".into()),
                        ("cf".into(), "Cloudflare（Email + API Key）".into()), ("cfToken".into(), "Cloudflare（API Token）".into()),
                        ("gd".into(), "GoDaddy".into()), ("hw".into(), "华为云 DNS".into()),
                    ], acme.clone()));
                f.push(self.f_select(window, cx, "encryption", "密钥算法", if v("encryption").is_empty() { "RSA".into() } else { v("encryption") },
                    vec![("RSA".into(), "RSA（2048 位）".into()), ("ECC".into(), "ECC（ec-256，更快、更短）".into())], acme.clone()));
                f.push(Self::f_check("autoRenew", "自动续签（签发满 60 天后由后台任务续签）", b_val(row, "autoRenew", false), acme));
                let mk_vis = |prov: &'static str| vis(&[("certType", &["1"]), ("dnsType", &[prov])]);
                let mut add_cred = |f: &mut Vec<FormField>, key: &'static str, label: &'static str, masked: bool, prov: &'static str| {
                    let value = v(key);
                    let mut fld = if masked {
                        self.f_masked(window, cx, pending, key, label, value, label)
                    } else {
                        self.f_text(window, cx, pending, key, label, value, label)
                    };
                    fld.visible_if = mk_vis(prov);
                    f.push(fld);
                };
                add_cred(&mut f, "aliKey", "阿里云 AccessKey ID", true, "ali");
                add_cred(&mut f, "aliSecret", "阿里云 AccessKey Secret", true, "ali");
                add_cred(&mut f, "dpId", "DNSPod DP_Id", true, "dp");
                add_cred(&mut f, "dpKey", "DNSPod DP_Key", true, "dp");
                add_cred(&mut f, "tencentSecretId", "腾讯云 SecretId", true, "tencent");
                add_cred(&mut f, "tencentSecretKey", "腾讯云 SecretKey", true, "tencent");
                add_cred(&mut f, "awsAccessKeyId", "AWS Access Key ID", true, "aws");
                add_cred(&mut f, "awsSecretAccessKey", "AWS Secret Access Key", true, "aws");
                add_cred(&mut f, "ipv64Token", "IPv64 API Token", true, "ipv64");
                add_cred(&mut f, "cfEmail", "Cloudflare 账号邮箱", false, "cf");
                add_cred(&mut f, "cfKey", "Cloudflare Global API Key", true, "cf");
                add_cred(&mut f, "cfToken", "Cloudflare API Token", true, "cfToken");
                add_cred(&mut f, "cfAccountId", "Cloudflare Account ID（可选）", false, "cfToken");
                add_cred(&mut f, "cfZoneId", "Cloudflare Zone ID（可选）", false, "cfToken");
                add_cred(&mut f, "gdKey", "GoDaddy API Key", true, "gd");
                add_cred(&mut f, "gdSecret", "GoDaddy API Secret", true, "gd");
                add_cred(&mut f, "hwUsername", "华为云用户名", false, "hw");
                add_cred(&mut f, "hwPassword", "华为云密码", true, "hw");
                add_cred(&mut f, "hwDomainName", "华为云 DomainName", false, "hw");
            }
            "template" => {
                f.push(self.f_text(window, cx, pending, "name", "名称 *", v("name"), "例如：location-template"));
                f.push(self.f_area(window, cx, pending_ta, "content", "模板内容", v("content"), "粘贴 Nginx 配置片段...", 220.));
            }
            "basic" => {
                f.push(self.f_text(window, cx, pending, "name", "参数名 *", v("name"), "参数名 (如 worker_processes)"));
                f.push(self.f_text(window, cx, pending, "value", "参数值", v("value"), "参数值 (如 auto)"));
            }
            "param" => {
                f.push(self.f_select(window, cx, "templateValue", "使用模板（可选）", v("templateValue"),
                    Self::with_empty(self.template_options(), "— 自定义参数 —"), Vec::new()));
                f.push(self.f_text(window, cx, pending, "name", "参数名", v("name"), "sendfile"));
                f.push(self.f_text(window, cx, pending, "value", "参数值", v("value"), "on"));
                f.push(self.f_select(window, cx, "position", "位置", n("position", 0).to_string(),
                    vec![("0".into(), "追加（末尾）".into()), ("1".into(), "前置（指令前）".into())], Vec::new()));
                f.push(self.f_text(window, cx, pending, "sort", "排序", if is_edit { n("sort", 0).to_string() } else { "0".into() }, "0"));
            }
            "deny" => {
                f.push(self.f_text(window, cx, pending, "name", "名称 *", v("name"), "名单名称"));
                f.push(self.f_area(window, cx, pending_ta, "ip", "IP 列表（每行一个）*", v("ip"), "10.0.0.1 / 192.168.1.0/24 … 每行一个", 110.));
            }
            "password" => {
                f.push(self.f_text(window, cx, pending, "name", "用户名 *", v("name"), "admin"));
                f.push(self.f_masked(window, cx, pending, "pass", "密码", v("pass"), "密码"));
                f.push(self.f_text(window, cx, pending, "descr", "描述", v("descr"), "Restricted Area"));
                f.push(self.f_text(window, cx, pending, "path", "文件路径", v("path"), "/etc/nginx/.htpasswd"));
            }
            "www" => {
                f.push(self.f_text(window, cx, pending, "name", "名称 *", v("name"), "例如：官网静态站"));
                f.push(self.f_text(window, cx, pending, "dir", "目标目录（webroot）*", v("dir"), "/var/www/example.com"));
                f.push(self.f_select(window, cx, "serverId", "服务器", v("serverId"), self.server_options(), Vec::new()));
                f.push(self.f_area(window, cx, pending_ta, "descr", "描述", v("descr"), "可选", 72.));
            }
            "log" => {
                f.push(self.f_text(window, cx, pending, "name", "名称 *", v("name"), "例如：站点 access 日志"));
                f.push(self.f_area(window, cx, pending_ta, "path", "日志路径（每行一个）*", v("path"), "/var/log/nginx/access.log", 90.));
                f.push(self.f_select(window, cx, "logType", "类型", if v("logType").is_empty() { "access".into() } else { v("logType") },
                    vec![("access".into(), "access".into()), ("error".into(), "error".into()), ("custom".into(), "custom".into())], Vec::new()));
                f.push(self.f_select(window, cx, "serverId", "服务器", v("serverId"), self.server_options(), Vec::new()));
                f.push(self.f_area(window, cx, pending_ta, "descr", "描述", v("descr"), "可选", 72.));
            }
            _ => {}
        }
        // 上下文相关预填（Location 默认归属 server，Node 默认归属 upstream）由保存阶段处理
        let _ = ctx;
        f
    }
}

// ====================================================================
// 保存：校验 -> 构造 core 结构体 -> CoreService 真实落库
// ====================================================================

enum SaveOp {
    Preset { preset: NginxPreset, is_edit: bool },
    Server { server: NginxServer, is_edit: bool },
    Location { loc: NginxLocation, is_edit: bool },
    Upstream { up: NginxUpstream, is_edit: bool },
    UpNode { node: NginxUpstreamServer, is_edit: bool },
    Http { param: NginxHttpParam, is_edit: bool },
    Stream { stream: NginxStream, is_edit: bool },
    Cert { cert: NginxCert, is_edit: bool },
    Template { tpl: NginxTemplate, is_edit: bool },
    Basic { setting: NginxBasicSetting, is_edit: bool },
    Param { param: NginxParam, is_edit: bool },
    Deny { deny: NginxDenyAllow, is_edit: bool },
    Password { pw: NginxPassword, is_edit: bool },
    Www { dir: NginxWwwDir, is_edit: bool },
    Log { log: NginxLogEntry, is_edit: bool },
}

fn validate_form(kind: &str, vals: &HashMap<String, String>) -> Result<(), String> {
    let req = |key: &str, msg: &str| -> Result<(), String> {
        if sv(vals, key).is_empty() { Err(msg.to_string()) } else { Ok(()) }
    };
    match kind {
        "preset" => { req("name", "预设名称不能为空")?; req("configPath", "配置文件路径不能为空")?; }
        "server" => { req("listen", "监听端口不能为空")?; }
        "location" => { req("path", "路径不能为空")?; }
        "upstream" => { req("name", "Upstream 名称不能为空")?; }
        "upnode" => {
            req("address", "地址不能为空")?;
            let p = iv(vals, "port", 0);
            if !(1..=65535).contains(&p) { return Err("端口需为 1–65535 的整数".into()); }
        }
        "http" => { req("name", "参数名不能为空")?; }
        "stream" => { req("listen", "监听地址不能为空")?; }
        "cert" => { req("name", "证书名称不能为空")?; }
        "template" => { req("name", "模板名称不能为空")?; }
        "basic" => { req("name", "参数名不能为空")?; }
        "param" => {
            if sv(vals, "templateValue").is_empty() && sv(vals, "name").is_empty() {
                return Err("参数名不能为空（或选择一个模板）".into());
            }
        }
        "deny" => { req("name", "名单名称不能为空")?; req("ip", "IP 列表不能为空")?; }
        "password" => { req("name", "用户名不能为空")?; }
        "www" => { req("name", "目录名称不能为空")?; req("dir", "目标目录不能为空")?; }
        "log" => { req("name", "名称不能为空")?; req("path", "日志路径不能为空")?; }
        _ => {}
    }
    Ok(())
}

async fn apply_save_op(core: &supertool_core::logic::CoreService, op: SaveOp) -> Result<(), String> {
    match op {
        SaveOp::Preset { preset, is_edit } => {
            if is_edit {
                let r = core.update_nginx_preset(preset).await?;
                if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存预设失败".into())) }
            } else {
                let r = core.add_nginx_preset(preset).await?;
                if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "新增预设失败".into())) }
            }
        }
        SaveOp::Server { server, is_edit } => {
            let r = if is_edit { core.update_nginx_server(&server).await? } else { core.add_nginx_server(&server).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存 Server 失败".into())) }
        }
        SaveOp::Location { loc, is_edit } => {
            let r = if is_edit { core.update_nginx_location(&loc).await? } else { core.add_nginx_location(&loc).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存 Location 失败".into())) }
        }
        SaveOp::Upstream { up, is_edit } => {
            let r = if is_edit { core.update_nginx_upstream(&up).await? } else { core.add_nginx_upstream(&up).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存 Upstream 失败".into())) }
        }
        SaveOp::UpNode { node, is_edit } => {
            let r = if is_edit { core.update_nginx_upstream_server(&node).await? } else { core.add_nginx_upstream_server(&node).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存上游服务器失败".into())) }
        }
        SaveOp::Http { param, is_edit } => {
            let r = if is_edit { core.update_nginx_http_param(&param).await? } else { core.add_nginx_http_param(&param).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存 HTTP 参数失败".into())) }
        }
        SaveOp::Stream { stream, is_edit } => {
            let r = if is_edit { core.update_nginx_stream(&stream).await? } else { core.add_nginx_stream(&stream).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存 Stream 失败".into())) }
        }
        SaveOp::Cert { cert, is_edit } => {
            let r = if is_edit { core.update_nginx_cert(&cert).await? } else { core.add_nginx_cert(&cert).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存证书失败".into())) }
        }
        SaveOp::Template { tpl, is_edit } => {
            let r = if is_edit { core.update_nginx_template(&tpl).await? } else { core.add_nginx_template(&tpl).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存模板失败".into())) }
        }
        SaveOp::Basic { setting, is_edit } => {
            let r = if is_edit { core.update_basic_setting(&setting).await? } else { core.add_basic_setting(&setting).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存基本设置失败".into())) }
        }
        SaveOp::Param { param, is_edit } => {
            let r = if is_edit { core.update_nginx_param(&param).await? } else { core.add_nginx_param(&param).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存额外参数失败".into())) }
        }
        SaveOp::Deny { deny, is_edit } => {
            let r = if is_edit { core.update_nginx_deny_allow(&deny).await? } else { core.add_nginx_deny_allow(&deny).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存黑白名单失败".into())) }
        }
        SaveOp::Password { pw, is_edit } => {
            let r = if is_edit { core.update_nginx_password(&pw).await? } else { core.add_nginx_password(&pw).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存密码文件失败".into())) }
        }
        SaveOp::Www { dir, is_edit } => {
            let r = if is_edit { core.update_nginx_www_dir(&dir).await? } else { core.add_nginx_www_dir(&dir).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存站点目录失败".into())) }
        }
        SaveOp::Log { log, is_edit } => {
            let r = if is_edit { core.update_nginx_log(&log).await? } else { core.add_nginx_log(&log).await? };
            if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "保存日志登记失败".into())) }
        }
    }
}

impl NginxView {
    fn collect_form_values(&self, cx: &App) -> HashMap<String, String> {
        let mut m = HashMap::new();
        if let Some(f) = &self.form {
            for fld in &f.fields { m.insert(fld.key.clone(), field_value_raw(fld, cx)); }
        }
        m
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        if self.form.as_ref().map(|f| f.saving).unwrap_or(false) { return; }
        let vals = self.collect_form_values(cx);
        let Some(form) = self.form.as_ref() else { return; };
        let kind = form.kind;
        let id = form.id.clone();
        let preset_id = form.preset_id.clone();
        let ctx = form.ctx.clone();
        let edit_row = form.edit_row.clone();
        let is_edit = edit_row.is_some();
        if let Err(msg) = validate_form(kind, &vals) {
            if let Some(f) = self.form.as_mut() { f.error = msg.clone(); }
            self.status = msg;
            cx.notify();
            return;
        }
        let op = match self.build_save_op(kind, &id, &preset_id, &ctx, edit_row.as_ref(), &vals) {
            Ok(o) => o,
            Err(e) => {
                if let Some(f) = self.form.as_mut() { f.error = e.clone(); f.saving = false; }
                self.status = e;
                cx.notify();
                return;
            }
        };
        if let Some(f) = self.form.as_mut() { f.error.clear(); f.saving = true; }
        let new_select = if kind == "preset" && !is_edit { Some(id.clone()) } else { None };
        let ok_msg = format!("{}已保存到 Lite 隔离库（重进可回显）", form_title(kind, is_edit));
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let ctx_cb = ctx.clone();
        let ok_msg_cb = ok_msg.clone();
        bridge.request(cx, move |core| async move { apply_save_op(&core, op).await }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(()) => {
                        this.form = None;
                        if let Some(nid) = new_select { this.selected_preset = Some(nid); }
                        match &ctx_cb {
                            FormContext::Node(uid) => { let u = uid.clone(); this.refresh_nodes(&u, cx); }
                            FormContext::Loc(sid) => { let s = sid.clone(); this.refresh_locs(&s, cx); }
                            FormContext::Main => {}
                        }
                        this.pending_status = Some(ok_msg_cb);
                        this.reload(cx);
                    }
                    Err(e) => {
                        if let Some(f) = this.form.as_mut() { f.saving = false; f.error = format!("保存失败: {}", e); }
                        this.status = format!("保存失败: {}", e);
                        cx.notify();
                    }
                }
            });
        });
    }

    fn build_save_op(&self, kind: &str, id: &str, preset_id: &str, ctx: &FormContext,
                     edit_row: Option<&Value>, vals: &HashMap<String, String>) -> Result<SaveOp, String> {
        let now = now_iso();
        let is_edit = edit_row.is_some();
        let created = edit_row.map(|r| s_val(r, "createdAt")).filter(|s| !s.is_empty()).unwrap_or_else(|| now.clone());
        let updated = edit_row.map(|r| s_val(r, "updatedAt")).filter(|s| !s.is_empty()).unwrap_or_else(|| now.clone());
        let id = id.to_string();
        let preset_id = preset_id.to_string();
        let op = match kind {
            "preset" => {
                let server_id = sv(vals, "serverId");
                let config_path = { let c = sv(vals, "configPath"); if c.is_empty() { "/etc/nginx/nginx.conf".into() } else { c } };
                let group = { let g = sv(vals, "groupName"); if g.is_empty() { "未分组".into() } else { g } };
                SaveOp::Preset {
                    preset: NginxPreset {
                        id, name: sv(vals, "name"), server_id, config_path,
                        description: sv(vals, "description"), group_name: group,
                        is_active: edit_row.map(|r| b_val(r, "isActive", true)).unwrap_or(true),
                        created_at: created, updated_at: updated,
                    }, is_edit,
                }
            }
            "server" => {
                let server = NginxServer {
                    id, preset_id, proxy_type: iv(vals, "proxyType", 0), listen: sv(vals, "listen"),
                    ip: sv(vals, "ip"), def: bv(vals, "def"), ipv6: bv(vals, "ipv6"),
                    proxy_protocol: bv(vals, "proxyProtocol"), server_name: sv(vals, "serverName"),
                    ssl: bv(vals, "ssl"), cert_id: sv(vals, "certId"), pem: sv(vals, "pem"), key: sv(vals, "key"),
                    rewrite: bv(vals, "rewrite"), rewrite_listen: sv(vals, "rewriteListen"),
                    http2: iv(vals, "http2", 0), protocols: sv(vals, "protocols"),
                    password_id: sv(vals, "passwordId"), deny_allow: iv(vals, "denyAllow", 0),
                    deny_id: sv(vals, "denyId"), allow_id: sv(vals, "allowId"),
                    proxy_upstream_id: sv(vals, "proxyUpstreamId"), descr: sv(vals, "descr"),
                    enabled: bv(vals, "enabled"),
                    sort: row_i(edit_row, "sort", self.servers.len() as i64),
                    param_json: row_s(edit_row, "paramJson"),
                    created_at: created, updated_at: updated,
                };
                SaveOp::Server { server, is_edit }
            }
            "location" => {
                let server_id = match ctx {
                    FormContext::Loc(s) => s.clone(),
                    _ => row_s(edit_row, "serverId"),
                };
                let mode = sv(vals, "headerHostMode");
                let custom = sv(vals, "headerHostCustom");
                let header_host = if mode == "__custom__" { custom } else if mode.is_empty() { "$host".into() } else { mode };
                let root_type = { let s = sv(vals, "rootType"); if s.is_empty() { "root".into() } else { s } };
                let loc = NginxLocation {
                    id, server_id, enabled: bv(vals, "enabled"), path: sv(vals, "path"),
                    loc_type: iv(vals, "locType", 0), value: sv(vals, "value"),
                    upstream_type: iv(vals, "upstreamType", 0), upstream_id: sv(vals, "upstreamId"),
                    upstream_path: sv(vals, "upstreamPath"), root_path: sv(vals, "rootPath"),
                    root_page: sv(vals, "rootPage"), root_type, header: bv(vals, "header"),
                    websocket: bv(vals, "websocket"), cros: bv(vals, "cros"), header_host,
                    return_url: sv(vals, "returnUrl"), return_path: bv(vals, "returnPath"),
                    param_json: row_s(edit_row, "paramJson"),
                    sort: row_i(edit_row, "sort", self.locs_for.as_ref().map(|s| s.rows.len() as i64).unwrap_or(0)),
                    descr: sv(vals, "descr"), created_at: created,
                };
                SaveOp::Location { loc, is_edit }
            }
            "upstream" => {
                let up = NginxUpstream {
                    id, preset_id, name: sv(vals, "name"), proxy_type: iv(vals, "proxyType", 0),
                    strategy: { let s = sv(vals, "strategy"); if s.is_empty() { "polling".into() } else { s } },
                    descr: sv(vals, "descr"), param_json: row_s(edit_row, "paramJson"),
                    sort: row_i(edit_row, "sort", self.upstreams.len() as i64),
                    monitor: bv(vals, "monitor"), created_at: created, updated_at: updated,
                };
                SaveOp::Upstream { up, is_edit }
            }
            "upnode" => {
                let upstream_id = match ctx {
                    FormContext::Node(u) => u.clone(),
                    _ => row_s(edit_row, "upstreamId"),
                };
                let status = sv(vals, "status");
                let fail_timeout = { let s = sv(vals, "failTimeout"); if s.is_empty() { "10s".into() } else { s } };
                let node = NginxUpstreamServer {
                    id, upstream_id, address: sv(vals, "address"), port: iv(vals, "port", 80),
                    weight: iv(vals, "weight", 1), max_fails: iv(vals, "maxFails", 3),
                    fail_timeout, max_conns: iv(vals, "maxConns", 0),
                    backup: status == "backup", down: status == "down",
                    sort: row_i(edit_row, "sort", self.nodes_for.as_ref().map(|s| s.rows.len() as i64).unwrap_or(0)),
                    enabled: bv(vals, "enabled"), param: sv(vals, "param"),
                    weight_explicit: true, max_fails_explicit: true, fail_timeout_explicit: true,
                    max_conns_explicit: true, monitor_status: row_i(edit_row, "monitorStatus", -1),
                };
                SaveOp::UpNode { node, is_edit }
            }
            "http" => {
                let param = NginxHttpParam {
                    id, preset_id, name: sv(vals, "name"), value: sv(vals, "value"),
                    enabled: bv(vals, "enabled"),
                    sort: row_i(edit_row, "sort", self.http_params.len() as i64 + 1),
                    created_at: created,
                };
                SaveOp::Http { param, is_edit }
            }
            "stream" => {
                let stream = NginxStream {
                    id, preset_id, listen: sv(vals, "listen"), proxy_upstream_id: sv(vals, "proxyUpstreamId"),
                    proxy_pass: sv(vals, "proxyPass"), ssl: bv(vals, "ssl"), cert_id: sv(vals, "certId"),
                    protocol: { let p = sv(vals, "protocol"); if p.is_empty() { "TCP".into() } else { p } },
                    descr: sv(vals, "descr"), enabled: bv(vals, "enabled"),
                    param_json: row_s(edit_row, "paramJson"),
                    sort: row_i(edit_row, "sort", self.streams.len() as i64),
                    created_at: created, updated_at: updated,
                };
                SaveOp::Stream { stream, is_edit }
            }
            "cert" => {
                let cert = NginxCert {
                    id, preset_id, name: sv(vals, "name"), pem: sv(vals, "pem"), key: sv(vals, "key"),
                    domain: sv(vals, "domain"), created_at: created,
                    cert_type: iv(vals, "certType", 0), server_id: sv(vals, "serverId"),
                    dns_type: sv(vals, "dnsType"),
                    encryption: { let e = sv(vals, "encryption"); if e.is_empty() { "RSA".into() } else { e } },
                    auto_renew: bv(vals, "autoRenew"),
                    make_time: row_i(edit_row, "makeTime", 0), end_time: row_s(edit_row, "endTime"),
                    ali_key: hv(vals, "aliKey"), ali_secret: hv(vals, "aliSecret"),
                    dp_id: hv(vals, "dpId"), dp_key: hv(vals, "dpKey"),
                    tencent_secret_id: hv(vals, "tencentSecretId"), tencent_secret_key: hv(vals, "tencentSecretKey"),
                    aws_access_key_id: hv(vals, "awsAccessKeyId"), aws_secret_access_key: hv(vals, "awsSecretAccessKey"),
                    ipv64_token: hv(vals, "ipv64Token"), cf_email: hv(vals, "cfEmail"), cf_key: hv(vals, "cfKey"),
                    cf_token: hv(vals, "cfToken"), cf_account_id: hv(vals, "cfAccountId"), cf_zone_id: hv(vals, "cfZoneId"),
                    gd_key: hv(vals, "gdKey"), gd_secret: hv(vals, "gdSecret"),
                    hw_username: hv(vals, "hwUsername"), hw_password: hv(vals, "hwPassword"),
                    hw_domain_name: hv(vals, "hwDomainName"),
                };
                SaveOp::Cert { cert, is_edit }
            }
            "template" => {
                let tpl = NginxTemplate {
                    id, preset_id, name: sv(vals, "name"), content: hv(vals, "content"),
                    created_at: created,
                };
                SaveOp::Template { tpl, is_edit }
            }
            "basic" => {
                let setting = NginxBasicSetting {
                    id, preset_id, name: sv(vals, "name"), value: sv(vals, "value"),
                    sort: row_i(edit_row, "sort", self.basic_settings.len() as i64 + 1),
                    created_at: created,
                };
                SaveOp::Basic { setting, is_edit }
            }
            "param" => {
                let param = NginxParam {
                    id, preset_id,
                    server_id: row_s(edit_row, "serverId"), location_id: row_s(edit_row, "locationId"),
                    upstream_id: row_s(edit_row, "upstreamId"),
                    name: sv(vals, "name"), value: sv(vals, "value"),
                    position: iv(vals, "position", 0), template_value: sv(vals, "templateValue"),
                    sort: iv(vals, "sort", 0), created_at: created,
                };
                SaveOp::Param { param, is_edit }
            }
            "deny" => {
                let deny = NginxDenyAllow {
                    id, preset_id, name: sv(vals, "name"), ip: hv(vals, "ip").trim().to_string(),
                    created_at: created,
                };
                SaveOp::Deny { deny, is_edit }
            }
            "password" => {
                let pw = NginxPassword {
                    id, preset_id, name: sv(vals, "name"), pass: hv(vals, "pass"),
                    descr: sv(vals, "descr"), path: sv(vals, "path"), created_at: created,
                };
                SaveOp::Password { pw, is_edit }
            }
            "www" => {
                let dir = NginxWwwDir {
                    id, preset_id, name: sv(vals, "name"), dir: sv(vals, "dir"),
                    descr: sv(vals, "descr"), server_id: sv(vals, "serverId"),
                    last_upload_at: row_s(edit_row, "lastUploadAt"), created_at: created,
                };
                SaveOp::Www { dir, is_edit }
            }
            "log" => {
                let log = NginxLogEntry {
                    id, preset_id, name: sv(vals, "name"),
                    path: hv(vals, "path").trim().to_string(),
                    log_type: { let t = sv(vals, "logType"); if t.is_empty() { "access".into() } else { t } },
                    descr: sv(vals, "descr"), server_id: sv(vals, "serverId"),
                    sort: row_i(edit_row, "sort", self.logs.len() as i64), created_at: created,
                };
                SaveOp::Log { log, is_edit }
            }
            _ => return Err(format!("未知表单类型: {}", kind)),
        };
        Ok(op)
    }
}

// ====================================================================
// 删除 / 子表管理 / Www 隔离目录选择器 / 本地日志查看 / 硬边界提示
// ====================================================================

async fn apply_delete(core: &supertool_core::logic::CoreService, kind: &str, id: &str) -> Result<(), String> {
    let r = match kind {
        "preset" => core.delete_nginx_preset(id).await?,
        "server" => core.delete_nginx_server(id).await?,
        "location" => core.delete_nginx_location(id).await?,
        "upstream" => core.delete_nginx_upstream(id).await?,
        "upnode" => core.delete_nginx_upstream_server(id).await?,
        "http" => core.delete_nginx_http_param(id).await?,
        "stream" => core.delete_nginx_stream(id).await?,
        "cert" => core.delete_nginx_cert(id).await?,
        "template" => core.delete_nginx_template(id).await?,
        "basic" => core.delete_basic_setting(id).await?,
        "param" => core.delete_nginx_param(id).await?,
        "deny" => core.delete_nginx_deny_allow(id).await?,
        "password" => core.delete_nginx_password(id).await?,
        "www" => core.delete_nginx_www_dir(id).await?,
        "log" => core.delete_nginx_log(id).await?,
        _ => return Err(format!("未知删除类型: {}", kind)),
    };
    if r.success { Ok(()) } else { Err(r.error.unwrap_or_else(|| "删除失败".into())) }
}

impl NginxView {
    pub fn delete_item(&mut self, kind: String, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let kind_cb = kind.clone();
        let id_cb = id.clone();
        bridge.request(cx, move |core| async move { apply_delete(&core, &kind, &id).await }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok(()) => {
                        if kind_cb == "preset" && this.selected_preset.as_deref() == Some(id_cb.as_str()) {
                            this.selected_preset = None;
                        }
                        if kind_cb == "upnode" {
                            if let Some(n) = &this.nodes_for { let u = n.upstream_id.clone(); this.refresh_nodes(&u, cx); }
                        }
                        if kind_cb == "location" {
                            if let Some(l) = &this.locs_for { let s = l.server_id.clone(); this.refresh_locs(&s, cx); }
                        }
                        this.pending_status = Some("已从 Lite 隔离库删除".into());
                        this.reload(cx);
                    }
                    Err(e) => {
                        this.status = format!("删除失败: {}", e);
                        cx.notify();
                    }
                }
            });
        });
    }

    pub fn open_nodes(&mut self, upstream_id: String, upstream_name: String, cx: &mut Context<Self>) {
        self.nodes_for = Some(NodesState { upstream_id: upstream_id.clone(), upstream_name, rows: Vec::new() });
        self.refresh_nodes(&upstream_id, cx);
        cx.notify();
    }

    fn refresh_nodes(&mut self, upstream_id: &str, cx: &mut Context<Self>) {
        let uid = upstream_id.to_string();
        let uid_cb = uid.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let r = core.get_upstream_servers(&uid).await?;
            Ok(to_values(&r.data.unwrap_or_default()))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Ok(rows) = res {
                    if let Some(n) = &mut this.nodes_for {
                        if n.upstream_id == uid_cb { n.rows = rows; }
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn open_locs(&mut self, server_id: String, server_name: String, cx: &mut Context<Self>) {
        self.locs_for = Some(LocsState { server_id: server_id.clone(), server_name, rows: Vec::new() });
        self.refresh_locs(&server_id, cx);
        cx.notify();
    }

    fn refresh_locs(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let sid = server_id.to_string();
        let sid_cb = sid.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let r = core.get_locations_by_server(&sid).await?;
            Ok(to_values(&r.data.unwrap_or_default()))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Ok(rows) = res {
                    if let Some(l) = &mut this.locs_for {
                        if l.server_id == sid_cb { l.rows = rows; }
                    }
                }
                cx.notify();
            });
        });
    }

    // ---------- Www 隔离目录文件选择器（应用内选择器，只允许隔离目录内） ----------

    pub fn open_www_picker(&mut self, target_id: String, target_name: String, cx: &mut Context<Self>) {
        let root = self.bridge.core().app_dir().to_path_buf();
        let _ = std::fs::create_dir_all(&root);
        let root = root.canonicalize().unwrap_or(root);
        self.picker = WwwPickerState {
            open: true, root: root.clone(), current: root, entries: Vec::new(),
            error: String::new(), target_id, target_name,
        };
        self.www_picker_list(cx);
        cx.notify();
    }

    fn www_picker_list(&mut self, cx: &mut Context<Self>) {
        if !path_within_root(&self.picker.root, &self.picker.current) {
            self.picker.current = self.picker.root.clone();
        }
        match file_picker::list_dir(&self.picker.current, true, &[]) {
            Ok(entries) => {
                self.picker.entries = entries.into_iter().filter(|e| e.is_dir)
                    .filter(|e| path_within_root(&self.picker.root, &e.path))
                    .map(|e| (e.name, e.path)).collect();
                self.picker.error.clear();
            }
            Err(e) => { self.picker.error = e; self.picker.entries.clear(); }
        }
        cx.notify();
    }

    fn www_picker_enter(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if dir.is_dir() && path_within_root(&self.picker.root, &dir) {
            self.picker.current = dir.canonicalize().unwrap_or(dir);
            self.www_picker_list(cx);
        } else {
            self.picker.error = "仅允许进入 Lite 隔离目录内的子目录".into();
            cx.notify();
        }
    }

    fn www_picker_up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.picker.current.parent().map(|p| p.to_path_buf()) {
            if parent != self.picker.current && path_within_root(&self.picker.root, &parent) {
                self.picker.current = parent.canonicalize().unwrap_or(parent);
                self.www_picker_list(cx);
            }
        }
    }

    fn www_picker_new_dir(&mut self, cx: &mut Context<Self>) {
        let name = self.www_new_dir_input.read(cx).value().trim().to_string();
        if name.is_empty() { self.picker.error = "请输入新目录名称".into(); cx.notify(); return; }
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            self.picker.error = "目录名称不能包含路径分隔符或 ..".into(); cx.notify(); return;
        }
        let target = self.picker.current.join(&name);
        if !path_within_root(&self.picker.root, &self.picker.current) {
            self.picker.error = "当前目录不在隔离目录内".into(); cx.notify(); return;
        }
        match std::fs::create_dir_all(&target) {
            Ok(_) => {
                let inp = self.www_new_dir_input.clone();
                let _ = self.window.update(cx, |_, window, cx| { inp.update(cx, |s, cx| s.set_value(String::new(), window, cx)); });
                self.picker.current = target.canonicalize().unwrap_or(target);
                self.www_picker_list(cx);
            }
            Err(e) => { self.picker.error = format!("创建目录失败: {}", e); cx.notify(); }
        }
    }

    fn www_picker_confirm(&mut self, cx: &mut Context<Self>) {
        let root = self.picker.root.clone();
        let current = self.picker.current.clone();
        if !path_within_root(&root, &current) {
            self.picker.error = "仅允许选择 Lite 隔离目录内的目录".into();
            cx.notify();
            return;
        }
        let target_id = self.picker.target_id.clone();
        let name = self.picker.target_name.clone();
        self.picker.open = false;
        let path_str = current.display().to_string();
        self.www_picked = Some((target_id, path_str.clone()));
        self.status = format!("已为「{}」选择隔离目录 {}（仅本地记录选择；Lite 不建立 SSH 连接、不执行真实上传，不会写入服务器 webroot）", name, path_str);
        cx.notify();
    }

    // ---------- 日志：本地隔离文件查看（不执行真实 SSH tail / 下载） ----------

    fn open_log_tail(&mut self, row: &Value, cx: &mut Context<Self>) {
        let name = s_val(row, "name");
        let first_path = s_val(row, "path").lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("").to_string();
        let root = self.bridge.core().app_dir().canonicalize().unwrap_or_else(|_| self.bridge.core().app_dir().to_path_buf());
        if !first_path.is_empty() && path_within_root(&root, Path::new(&first_path)) && Path::new(&first_path).is_file() {
            match std::fs::read_to_string(&first_path) {
                Ok(text) => {
                    let lines = tail_lines(&text, 200);
                    self.tail_modal = Some(TailState {
                        title: format!("{}（Lite 隔离本地文件）", name),
                        lines: if lines.is_empty() { vec!["（空文件）".into()] } else { lines },
                        note: "仅读取 Lite 隔离目录内的本地文件，不建立 SSH 连接、不执行远端 tail".into(),
                    });
                }
                Err(e) => {
                    self.tail_modal = Some(TailState {
                        title: format!("{}（读取失败）", name),
                        lines: vec![format!("读取本地文件失败: {}", e)],
                        note: "仅读取 Lite 隔离目录内的本地文件".into(),
                    });
                }
            }
        } else {
            let mut lines: Vec<String> = Vec::new();
            lines.push("Lite 隔离版不建立 SSH 连接、不执行远端 tail，也不读取服务器上的真实日志。".into());
            lines.push(format!("登记路径不在隔离目录内或文件不存在: {}", if first_path.is_empty() { "（空）" } else { &first_path }));
            lines.push(format!("可查看的隔离日志目录: {}", root.join("nginx-logs").display()));
            if self.isolated_log_files.is_empty() {
                lines.push("（隔离日志目录内暂无文件）".into());
            } else {
                for f in &self.isolated_log_files { lines.push(format!("隔离日志文件: {}", f)); }
            }
            self.tail_modal = Some(TailState {
                title: format!("{}（远程 tail 边界说明）", name),
                lines,
                note: "仅支持查看 Lite 隔离目录内的日志文件".into(),
            });
        }
        cx.notify();
    }

    fn open_isolated_log(&mut self, file_name: &str, cx: &mut Context<Self>) {
        let root = self.bridge.core().app_dir().canonicalize().unwrap_or_else(|_| self.bridge.core().app_dir().to_path_buf());
        let path = root.join("nginx-logs").join(file_name);
        let (lines, note) = if path_within_root(&root, &path) && path.is_file() {
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    let l = tail_lines(&text, 200);
                    (if l.is_empty() { vec!["（空文件）".into()] } else { l }, "仅读取 Lite 隔离目录内的本地文件，不建立 SSH 连接".to_string())
                }
                Err(e) => (vec![format!("读取本地文件失败: {}", e)], "仅读取 Lite 隔离目录内的本地文件".to_string()),
            }
        } else {
            (vec!["隔离日志文件不存在或不在隔离目录内".into()], "仅支持查看 Lite 隔离目录内的日志文件".to_string())
        };
        self.tail_modal = Some(TailState { title: format!("隔离日志: {}", file_name), lines, note });
        cx.notify();
    }

    fn export_log_local(&mut self, row: &Value, cx: &mut Context<Self>) {
        let name = s_val(row, "name");
        let first_path = s_val(row, "path").lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("").to_string();
        let root = self.bridge.core().app_dir().canonicalize().unwrap_or_else(|_| self.bridge.core().app_dir().to_path_buf());
        if !first_path.is_empty() && path_within_root(&root, Path::new(&first_path)) && Path::new(&first_path).is_file() {
            let dir = root.join("nginx-logs").join("exports");
            let _ = std::fs::create_dir_all(&dir);
            let file_name = Path::new(&first_path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "nginx.log".into());
            let dest = dir.join(file_name);
            let msg = match std::fs::copy(&first_path, &dest) {
                Ok(_) => format!("已将隔离日志「{}」复制到隔离目录 {}（仅本地文件操作，不执行 SFTP 下载）", name, dest.display()),
                Err(e) => format!("复制隔离日志失败: {}", e),
            };
            self.info_modal = Some(("导出日志（本地隔离）".into(), msg));
        } else {
            self.info_modal = Some(("下载日志边界说明".into(),
                "Lite 隔离版不建立 SSH 连接，不执行 SFTP 下载远端日志；该登记路径不在 Lite 隔离目录内，无法读取或导出。请在原版 SuperTool 的真实环境下载远端日志，或在日志登记中使用隔离目录内的本地文件路径。".into()));
        }
        cx.notify();
    }

    fn open_boundary_info(&mut self, title: &str, msg: &str, cx: &mut Context<Self>) {
        self.info_modal = Some((title.to_string(), msg.to_string()));
        cx.notify();
    }

    // ---------- 配置编辑器 / 预检 / 重载 mock（沿用既有行为） ----------

    pub fn save_config(&mut self, cx: &mut Context<Self>) {
        let content = self.config_editor.read(cx).value().to_string();
        let path = self.config_path.clone();
        if !(path.starts_with("/tmp/nginx-w5-test") || path.starts_with(self.bridge.core().app_dir().to_string_lossy().as_ref())) {
            self.status = "安全拦截：只允许保存到 /tmp/nginx-w5-test 或 Lite 隔离目录".into();
            cx.notify();
            return;
        }
        self.status = match std::fs::write(&path, content) {
            Ok(_) => format!("配置已保存到 {}（未触碰 /etc/nginx）", path),
            Err(e) => format!("保存失败: {}", e),
        };
        cx.notify();
    }

    /// 用 core `parse_nginx_config` 校验，并尝试 `nginx -t -c <tmp> -p <tmp>`。
    pub fn test_config(&mut self, cx: &mut Context<Self>) {
        let mut content = self.config_editor.read(cx).value().to_string();
        if content.trim().is_empty() && !self.generated_config.is_empty() {
            content = self.generated_config.clone();
            self.set_textarea(&content, cx);
        }
        let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&content);
        let mut out = match parsed {
            Ok(p) => format!("core 解析通过：{} 个 server 块", p.servers.len()),
            Err(e) => format!("core 解析失败：{}", e),
        };
        let path = self.config_path.clone();
        if let Some(parent) = Path::new(&path).parent() { let _ = std::fs::create_dir_all(parent); }
        if !Path::new(&path).exists() { let _ = std::fs::write(&path, content); } else { let _ = std::fs::write(&path, &content); }
        if Path::new("/usr/sbin/nginx").exists() || Path::new("/usr/bin/nginx").exists() {
            let bin = if Path::new("/usr/sbin/nginx").exists() { "/usr/sbin/nginx" } else { "/usr/bin/nginx" };
            let dir = Path::new(&path).parent().unwrap_or(Path::new("/tmp/nginx-w5-test"));
            match std::process::Command::new(bin).args(["-t", "-c", &path, "-p", dir.to_str().unwrap_or("/tmp/nginx-w5-test")]).output() {
                Ok(o) => {
                    out.push_str(&format!("\nnginx -t（临时目录 {}）退出码 {}:\n{}", dir.display(), o.status.code().unwrap_or(-1),
                        String::from_utf8_lossy(&o.stderr).trim()));
                }
                Err(e) => out.push_str(&format!("\nnginx -t 执行失败: {}", e)),
            }
        } else {
            out.push_str("\n本机无 nginx 二进制，已使用 core 自带解析校验（未测 /etc/nginx/nginx.conf）");
        }
        self.test_output = out;
        self.status = "配置预检完成（仅临时目录/解析校验，未触碰系统 nginx）".into();
        cx.notify();
    }

    pub fn reload_mock(&mut self, cx: &mut Context<Self>) {
        self.confirm_reload = false;
        self.status = "模拟重载确认已记录：Lite 绝不执行真实 nginx -s reload 或 systemctl reload nginx".into();
        cx.notify();
    }
}

// ====================================================================
// 渲染：12 个子页
// ====================================================================

fn short_text(s: &str, max: usize) -> String {
    let first = s.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
    if first.chars().count() <= max { first.to_string() } else { format!("{}…", first.chars().take(max).collect::<String>()) }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "preset" => "预设", "server" => "Server", "location" => "Location",
        "upstream" => "Upstream", "upnode" => "上游服务器", "http" => "HTTP 参数",
        "stream" => "Stream", "cert" => "证书", "template" => "模板",
        "basic" => "基本设置", "param" => "额外参数", "deny" => "黑白名单",
        "password" => "密码文件", "www" => "站点目录", "log" => "日志登记",
        _ => "记录",
    }
}

impl NginxView {
    fn server_label(&self, id: &str) -> String {
        if id.trim().is_empty() { return "跟随预设".into(); }
        self.all_servers.iter().find(|(sid, _)| sid == id).map(|(_, l)| l.clone()).unwrap_or_else(|| id.to_string())
    }

    fn tab_add_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = self.tab.key();
        primary_btn(eid(format!("nginx-add-{}", key)))
            .label(self.tab.add_label())
            .on_click(cx.listener(move |v, _, window, cx| {
                v.open_form(key, None, FormContext::Main, window, cx);
            }))
            .into_any_element()
    }

    fn render_tab_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.selected_preset.is_none() {
            return v_flex().id("nginx-tab-no-preset").items_center().justify_center().py(px(40.)).gap_2()
                .child(Label::new("先在左侧选择一个 Nginx 预设，或新增一个开始配置").text_sm().text_color(muted_c()))
                .child(primary_btn("nginx-empty-add-preset").label("＋ 新增预设")
                    .on_click(cx.listener(|v, _, window, cx| v.open_form("preset", None, FormContext::Main, window, cx))))
                .into_any_element();
        }
        let tab = self.tab;
        let mut wrap = v_flex().id(eid(format!("nginx-tab-{}", tab.key()))).w_full().gap_2();
        let toolbar = h_flex().id(eid(format!("nginx-{}-toolbar", tab.key()))).w_full().justify_between().items_center()
            .child(h_flex().gap_2().items_center()
                .child(Label::new(tab.title()).text_sm().text_color(text_c()))
                .child(Label::new(format!("共 {} 条", self.tab_count(tab))).text_xs().text_color(muted_c())))
            .child(self.tab_add_button(cx));
        wrap = wrap.child(toolbar);
        if tab == NginxTab::Server {
            wrap = wrap.child(h_flex().id("nginx-server-search-row").gap_2().items_center()
                .child(Input::new(&self.query_input).id("nginx-server-search").w(px(260.))));
        }
        if tab == NginxTab::Www {
            if let Some((_, path)) = &self.www_picked {
                wrap = wrap.child(Label::new(format!("最近选择的隔离目录: {}（仅本地记录，未上传服务器）", path))
                    .text_xs().text_color(fg_on_theme(0x5fc8f5)).id("nginx-www-picked"));
            }
        }
        match tab {
            NginxTab::Server => {
                let q = self.query.to_lowercase();
                let rows: Vec<Value> = self.servers.iter().filter(|r| q.is_empty()
                    || s_val(r, "serverName").to_lowercase().contains(&q)
                    || s_val(r, "listen").to_lowercase().contains(&q)
                    || s_val(r, "ip").to_lowercase().contains(&q)).cloned().collect();
                if self.servers.is_empty() {
                    wrap = wrap.child(empty_state("nginx-server-empty", tab.empty_title(), "点击右上角「新增 Server」创建，配置会进入生成配置"));
                } else if rows.is_empty() {
                    wrap = wrap.child(empty_state("nginx-server-no-match", &format!("未匹配到「{}」", self.query.trim()), "尝试其他搜索词"));
                } else {
                    let els: Vec<AnyElement> = rows.iter().enumerate().map(|(i, r)| {
                        let rid = s_val(r, "id");
                        let listen = s_val(r, "listen");
                        let name = s_val(r, "serverName");
                        let proxy = i_val(r, "proxyType");
                        let ssl = b_val(r, "ssl", false);
                        let enabled = b_val(r, "enabled", true);
                        let edit_row = r.clone();
                        let loc_id = rid.clone(); let loc_name = if name.is_empty() { listen.clone() } else { name.clone() };
                        let del_id = rid.clone(); let del_name = if name.is_empty() { listen.clone() } else { name.clone() };
                        h_flex().id(eid(format!("nginx-server-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(badge(eid(format!("nginx-server-proxy-{}", i)), proxy_type_label(proxy), 0x5fc8f5))
                            .child(Label::new(listen.clone()).text_xs().text_color(text_c()))
                            .child(Label::new(if name.is_empty() { "-".into() } else { name.clone() }).text_sm().text_color(text_c()).flex_1())
                            .when(ssl, |p| p.child(badge(eid(format!("nginx-server-ssl-{}", i)), "SSL", 0x10b981)))
                            .child(Label::new(if enabled { "启用" } else { "停用" }).text_xs()
                                .text_color(if enabled { fg_on_theme(0x10b981) } else { muted_c() }))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-server-locs-{}", i))).xsmall().label("Location")
                                    .on_click(cx.listener(move |v, _, _, cx| v.open_locs(loc_id.clone(), loc_name.clone(), cx))))
                                .child(secondary_btn(eid(format!("nginx-server-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("server", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-server-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("server".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-server-list").gap_1().children(els));
                }
            }
            NginxTab::Upstream => {
                if self.upstreams.is_empty() {
                    wrap = wrap.child(empty_state("nginx-upstream-empty", tab.empty_title(), "新增 Upstream 后可管理上游服务器节点"));
                } else {
                    let els: Vec<AnyElement> = self.upstreams.iter().enumerate().map(|(i, r)| {
                        let uid = s_val(r, "id"); let name = s_val(r, "name");
                        let edit_row = r.clone(); let node_id = uid.clone(); let node_name = name.clone();
                        let del_id = uid.clone(); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-upstream-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(badge(eid(format!("nginx-upstream-proxy-{}", i)), proxy_type_label(i_val(r, "proxyType")), 0x5fc8f5))
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(badge(eid(format!("nginx-upstream-strategy-{}", i)), strategy_label(&s_val(r, "strategy")), 0x8b99ad))
                            .child(Label::new(s_val(r, "descr")).text_xs().text_color(muted_c()).flex_1())
                            .when(b_val(r, "monitor", false), |p| p.child(badge(eid(format!("nginx-upstream-monitor-{}", i)), "节点监控", 0x10b981)))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-upstream-nodes-{}", i))).xsmall().label("节点")
                                    .on_click(cx.listener(move |v, _, _, cx| v.open_nodes(node_id.clone(), node_name.clone(), cx))))
                                .child(secondary_btn(eid(format!("nginx-upstream-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("upstream", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-upstream-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("upstream".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-upstream-list").gap_1().children(els));
                }
            }
            NginxTab::Http => {
                if self.http_params.is_empty() {
                    wrap = wrap.child(empty_state("nginx-http-empty", tab.empty_title(), "添加 keepalive_timeout / client_max_body_size 等 http 块指令"));
                } else {
                    let els: Vec<AnyElement> = self.http_params.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name"); let value = s_val(r, "value");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-http-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(Label::new(value.clone()).text_xs().text_color(muted_c()).flex_1())
                            .child(if b_val(r, "enabled", true) { badge(eid(format!("nginx-http-enabled-{}", i)), "启用", 0x10b981) }
                                else { badge(eid(format!("nginx-http-disabled-{}", i)), "停用", 0x8b99ad) })
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-http-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("http", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-http-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("http".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-http-list").gap_1().children(els));
                }
            }
            NginxTab::Stream => {
                if self.streams.is_empty() {
                    wrap = wrap.child(empty_state("nginx-stream-empty", tab.empty_title(), "新增 TCP/UDP Stream 转发配置"));
                } else {
                    let els: Vec<AnyElement> = self.streams.iter().enumerate().map(|(i, r)| {
                        let listen = s_val(r, "listen"); let proto = s_val(r, "protocol");
                        let target = { let pp = s_val(r, "proxyPass"); if !pp.is_empty() { pp } else {
                            let uid = s_val(r, "proxyUpstreamId");
                            if uid.is_empty() { "-".into() } else {
                                self.upstreams.iter().find(|u| s_val(u, "id") == uid).map(|u| s_val(u, "name")).unwrap_or(uid)
                            } } };
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = listen.clone();
                        h_flex().id(eid(format!("nginx-stream-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(listen.clone()).text_sm().text_color(text_c()))
                            .child(badge(eid(format!("nginx-stream-proto-{}", i)), if proto.is_empty() { "TCP".to_string() } else { proto.clone() }, 0x5fc8f5))
                            .child(Label::new(target).text_xs().text_color(muted_c()).flex_1())
                            .when(b_val(r, "ssl", false), |p| p.child(badge(eid(format!("nginx-stream-ssl-{}", i)), "SSL", 0x10b981)))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-stream-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("stream", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-stream-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("stream".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-stream-list").gap_1().children(els));
                }
            }
            NginxTab::Cert => {
                if self.certs.is_empty() {
                    wrap = wrap.child(empty_state("nginx-cert-empty", tab.empty_title(), "新增手动证书或 ACME 自动签发证书配置"));
                } else {
                    let els: Vec<AnyElement> = self.certs.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name"); let ct = i_val(r, "certType");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-cert-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(badge(eid(format!("nginx-cert-type-{}", i)), if ct == 1 { "ACME" } else { "手动" }, if ct == 1 { 0x5fc8f5 } else { 0x8b99ad }))
                            .child(Label::new(if s_val(r, "domain").is_empty() { "-".into() } else { s_val(r, "domain") }).text_xs().text_color(muted_c()))
                            .child(Label::new(short_text(&s_val(r, "pem"), 34)).text_xs().text_color(muted_c()).flex_1())
                            .child(h_flex().gap_1().items_center()
                                .when(ct == 1, |p| p
                                    .child(secondary_btn(eid(format!("nginx-cert-issue-{}", i))).xsmall().label("签发")
                                        .on_click(cx.listener(|v, _, _, cx| v.open_boundary_info("ACME 签发边界说明",
                                            "Lite 隔离版不执行真实 ACME 签发（不连接目标服务器/DNS 服务商，不调用 acme.sh，不写生产证书）；仅保存证书配置。请在原版 SuperTool 的真实环境执行签发。", cx))))
                                    .child(secondary_btn(eid(format!("nginx-cert-renew-{}", i))).xsmall().label("续签")
                                        .on_click(cx.listener(|v, _, _, cx| v.open_boundary_info("ACME 续签边界说明",
                                            "Lite 隔离版不执行真实 ACME 续签（不连接目标服务器/DNS 服务商，不调用 acme.sh）；仅保存证书配置。请在原版 SuperTool 的真实环境执行续签。", cx)))))
                                .child(secondary_btn(eid(format!("nginx-cert-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("cert", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-cert-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("cert".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-cert-list").gap_1().children(els));
                }
            }
            NginxTab::Template => {
                if self.templates.is_empty() {
                    wrap = wrap.child(empty_state("nginx-template-empty", tab.empty_title(), "保存可复用的 Nginx 配置片段模板"));
                } else {
                    let els: Vec<AnyElement> = self.templates.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-template-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(Label::new(short_text(&s_val(r, "content"), 56)).text_xs().text_color(muted_c()).flex_1())
                            .child(Label::new(s_val(r, "createdAt")).text_xs().text_color(muted_c()))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-template-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("template", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-template-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("template".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-template-list").gap_1().children(els));
                }
            }
            NginxTab::Basic => {
                if self.basic_settings.is_empty() {
                    wrap = wrap.child(empty_state("nginx-basic-empty", tab.empty_title(), "例如 worker_processes auto、events { worker_connections 1024; }"));
                } else {
                    let els: Vec<AnyElement> = self.basic_settings.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name"); let value = s_val(r, "value");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-basic-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(format!("#{}", i + 1)).text_xs().text_color(muted_c()))
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(Label::new(value.clone()).text_xs().text_color(muted_c()).flex_1())
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-basic-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("basic", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-basic-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("basic".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-basic-list").gap_1().children(els));
                }
            }
            NginxTab::Param => {
                if self.params.is_empty() {
                    wrap = wrap.child(empty_state("nginx-param-empty", tab.empty_title(), "添加预设级额外参数或引用配置模板（会进入生成配置 http 块）"));
                } else {
                    let els: Vec<AnyElement> = self.params.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name"); let tpl_id = s_val(r, "templateValue");
                        let tpl_name = self.templates.iter().find(|t| s_val(t, "id") == tpl_id).map(|t| s_val(t, "name"));
                        let title = if !name.is_empty() { name.clone() } else if let Some(t) = &tpl_name { format!("模板: {}", t) } else { "（未命名）".into() };
                        let pos = i_val(r, "position");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = title.clone();
                        h_flex().id(eid(format!("nginx-param-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(title).text_sm().text_color(text_c()))
                            .child(Label::new(s_val(r, "value")).text_xs().text_color(muted_c()).flex_1())
                            .child(badge(eid(format!("nginx-param-pos-{}", i)), if pos == 1 { "前置" } else { "追加" }, 0x8b99ad))
                            .child(Label::new(format!("sort {}", i_val(r, "sort"))).text_xs().text_color(muted_c()))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-param-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("param", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-param-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("param".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-param-list").gap_1().children(els));
                }
            }
            NginxTab::Deny => {
                if self.denies.is_empty() {
                    wrap = wrap.child(empty_state("nginx-deny-empty", tab.empty_title(), "名单可在 Server 表单的「黑白名单策略」中引用"));
                } else {
                    let els: Vec<AnyElement> = self.denies.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name");
                        let ip_preview = s_val(r, "ip").lines().map(|l| l.trim()).filter(|l| !l.is_empty())
                            .collect::<Vec<_>>().join(", ");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-deny-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(Label::new(ip_preview).text_xs().text_color(muted_c()).flex_1())
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-deny-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("deny", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-deny-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("deny".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-deny-list").gap_1().children(els));
                }
            }
            NginxTab::Password => {
                if self.passwords.is_empty() {
                    wrap = wrap.child(empty_state("nginx-password-empty", tab.empty_title(), "密码文件可在 Server 表单的「密码验证」中引用"));
                } else {
                    let els: Vec<AnyElement> = self.passwords.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name");
                        let edit_row = r.clone(); let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-password-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(Label::new(if s_val(r, "pass").is_empty() { "未设置密码" } else { "已设置密码" }).text_xs().text_color(muted_c()))
                            .child(Label::new(s_val(r, "descr")).text_xs().text_color(muted_c()))
                            .child(Label::new(s_val(r, "path")).text_xs().text_color(muted_c()).flex_1())
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-password-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("password", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-password-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("password".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-password-list").gap_1().children(els));
                }
            }
            NginxTab::Www => {
                if self.www_dirs.is_empty() {
                    wrap = wrap.child(empty_state("nginx-www-empty", tab.empty_title(), "添加 webroot 目录后可用应用内选择器选择隔离目录"));
                } else {
                    let els: Vec<AnyElement> = self.www_dirs.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name"); let dir = s_val(r, "dir");
                        let server = self.server_label(&s_val(r, "serverId"));
                        let edit_row = r.clone(); let pick_id = s_val(r, "id"); let pick_name = name.clone();
                        let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-www-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(Label::new(dir.clone()).text_xs().text_color(muted_c()).flex_1())
                            .child(Label::new(server).text_xs().text_color(muted_c()))
                            .child(Label::new(if s_val(r, "lastUploadAt").is_empty() { "-".into() } else { s_val(r, "lastUploadAt") }).text_xs().text_color(muted_c()))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-www-pick-{}", i))).xsmall().label("选择目录")
                                    .on_click(cx.listener(move |v, _, _, cx| v.open_www_picker(pick_id.clone(), pick_name.clone(), cx))))
                                .child(secondary_btn(eid(format!("nginx-www-clean-{}", i))).xsmall().label("清空")
                                    .on_click(cx.listener(|v, _, _, cx| v.open_boundary_info("清空静态目录边界说明",
                                        "Lite 隔离版不建立 SSH 连接、不执行远程清空（不会删除服务器 webroot 中的任何文件）。请在原版 SuperTool 的真实环境执行清空操作。", cx))))
                                .child(secondary_btn(eid(format!("nginx-www-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("www", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-www-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("www".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-www-list").gap_1().children(els));
                }
            }
            NginxTab::Log => {
                if self.logs.is_empty() {
                    wrap = wrap.child(empty_state("nginx-log-empty", tab.empty_title(), "登记日志路径（可多行），Lite 仅可查看隔离目录内的本地日志文件"));
                } else {
                    let els: Vec<AnyElement> = self.logs.iter().enumerate().map(|(i, r)| {
                        let name = s_val(r, "name"); let lt = s_val(r, "logType");
                        let lt = if lt.is_empty() { "access".to_string() } else { lt };
                        let lt_color = match lt.as_str() { "error" => 0xf87171, "custom" => 0x5fc8f5, _ => 0x8b99ad };
                        let server = self.server_label(&s_val(r, "serverId"));
                        let edit_row = r.clone(); let tail_row = r.clone(); let export_row = r.clone();
                        let del_id = s_val(r, "id"); let del_name = name.clone();
                        h_flex().id(eid(format!("nginx-log-row-{}", i))).gap_2().items_center().px_3().py_2()
                            .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                            .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                            .child(badge(eid(format!("nginx-log-type-{}", i)), lt, lt_color))
                            .child(Label::new(short_text(&s_val(r, "path"), 46)).text_xs().text_color(muted_c()).flex_1())
                            .child(Label::new(server).text_xs().text_color(muted_c()))
                            .child(h_flex().gap_1().items_center()
                                .child(secondary_btn(eid(format!("nginx-log-tail-{}", i))).xsmall().label("查看")
                                    .on_click(cx.listener(move |v, _, _, cx| v.open_log_tail(&tail_row, cx))))
                                .child(secondary_btn(eid(format!("nginx-log-export-{}", i))).xsmall().label("导出")
                                    .on_click(cx.listener(move |v, _, _, cx| v.export_log_local(&export_row.clone(), cx))))
                                .child(secondary_btn(eid(format!("nginx-log-edit-{}", i))).xsmall().label("编辑")
                                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("log", Some(edit_row.clone()), FormContext::Main, window, cx))))
                                .child(danger_btn(eid(format!("nginx-log-del-{}", i))).xsmall().label("删除")
                                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("log".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                            .into_any_element()
                    }).collect();
                    wrap = wrap.child(v_flex().id("nginx-log-list").gap_1().children(els));
                }
                // 隔离日志文件/配置（Lite 本地）
                let iso_files: Vec<AnyElement> = self.isolated_log_files.iter().enumerate().map(|(i, f)| {
                    let fname = f.clone();
                    h_flex().id(eid(format!("nginx-isolated-log-row-{}", i))).gap_2().items_center().px_3().py_1()
                        .rounded(px(4.)).bg(surface_alt_c()).border_1().border_color(border_c())
                        .child(Label::new(f.clone()).text_xs().text_color(text_c()).flex_1())
                        .child(secondary_btn(eid(format!("nginx-isolated-log-{}", i))).xsmall().label("查看")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_isolated_log(&fname, cx))))
                        .into_any_element()
                }).collect();
                wrap = wrap.child(div().id("nginx-log-isolated-card").flex().flex_col().gap_1().mt_2().p_3()
                    .rounded(px(8.)).border_1().border_color(border_c()).bg(surface_alt_c())
                    .child(Label::new("隔离日志文件 / 配置（Lite 数据目录）").text_xs().text_color(text_c()))
                    .child(Label::new(format!("Lite 不建立 SSH 连接、不执行远端 tail/下载；仅可查看隔离目录内文件。当前生成配置保存路径: {}", self.config_path))
                        .text_xs().text_color(muted_c()).id("nginx-log-isolated-note"))
                    .when(self.isolated_log_files.is_empty(), |p| p.child(Label::new("隔离日志目录（nginx-logs）暂无文件；上方登记的日志路径可保存为配置并在真实环境使用").text_xs().text_color(muted_c())))
                    .children(iso_files));
            }
        }
        wrap.into_any_element()
    }

    fn tab_count(&self, tab: NginxTab) -> usize {
        match tab {
            NginxTab::Server => self.servers.len(), NginxTab::Upstream => self.upstreams.len(),
            NginxTab::Http => self.http_params.len(), NginxTab::Stream => self.streams.len(),
            NginxTab::Cert => self.certs.len(), NginxTab::Template => self.templates.len(),
            NginxTab::Basic => self.basic_settings.len(), NginxTab::Param => self.params.len(),
            NginxTab::Deny => self.denies.len(), NginxTab::Password => self.passwords.len(),
            NginxTab::Www => self.www_dirs.len(), NginxTab::Log => self.logs.len(),
        }
    }
}

// ====================================================================
// 渲染：居中模态（统一 Modal 外壳 + 底部右对齐按钮）
// ====================================================================

impl NginxView {
    fn render_form_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = self.form.as_ref() else { return div().into_any_element(); };
        let kind = form.kind;
        let title = form.title.clone();
        let saving = form.saving;
        let error = form.error.clone();
        let header = modal_header(
            modal_title(title).id("nginx-form-title"),
            modal_close_btn("nginx-form-close")
                .on_click(cx.listener(|v, _, _, cx| { v.form = None; cx.notify(); })),
        );
        let mut body = v_flex().id("nginx-form-body").w_full().gap(px(10.)).px(px(20.)).py(px(16.))
            .max_h(px(540.)).overflow_y_scrollbar();
        for field in &form.fields {
            if !field_visible(form, field, cx) { continue; }
            let fid = format!("nginx-form-{}-{}", kind, field.key);
            let row_id = format!("nginx-form-row-{}-{}", kind, field.key);
            let label_id = format!("nginx-form-label-{}-{}", kind, field.key);
            let label_el = Label::new(field.label.clone()).text_xs().text_color(muted_c()).id(eid(label_id));
            let entry: AnyElement = match &field.kind {
                FieldKind::Text => {
                    let inp = field.input.as_ref().unwrap();
                    v_flex().id(eid(row_id)).gap(px(4.)).child(label_el)
                        .child(Input::new(inp).id(eid(fid)).w_full()).into_any_element()
                }
                FieldKind::Textarea { height } => {
                    let ta = field.textarea.as_ref().unwrap();
                    v_flex().id(eid(row_id)).gap(px(4.)).child(label_el)
                        .child(div().id(eid(fid)).w_full().h(px(*height)).overflow_y_scrollbar()
                            .child(Textarea::new(ta).w_full().h(px(*height)))).into_any_element()
                }
                FieldKind::Select { .. } => {
                    let dd = field.dropdown.as_ref().unwrap();
                    v_flex().id(eid(row_id)).gap(px(4.)).child(label_el)
                        .child(dd.element(eid(fid), 340.)).into_any_element()
                }
                FieldKind::Checkbox => {
                    let key = field.key.clone();
                    let h = cx.entity().clone();
                    let cb_label_id = format!("nginx-form-cblabel-{}-{}", kind, field.key);
                    h_flex().id(eid(row_id)).items_center().gap_2().pt(px(4.))
                        .child(Checkbox::new(eid(fid)).checked(field.checked)
                            .on_click(move |checked, _, app| {
                                let c = *checked; let k = key.clone();
                                let _ = h.update(app, |v, cx| {
                                    if let Some(f) = v.form.as_mut() {
                                        if let Some(fld) = f.fields.iter_mut().find(|f| f.key == k) { fld.checked = c; }
                                    }
                                    cx.notify();
                                });
                            }))
                        .child(Label::new(field.label.clone()).text_sm().text_color(text_c()).id(eid(cb_label_id)))
                        .into_any_element()
                }
            };
            body = body.child(entry);
        }
        if !error.is_empty() {
            body = body.child(Label::new(error).text_xs().text_color(fg_on_theme(0xf87171)).id("nginx-form-error"));
        }
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(secondary_btn("nginx-form-cancel").label("取消")
                    .on_click(cx.listener(|v, _, _, cx| { v.form = None; cx.notify(); })))
                .child(primary_btn("nginx-form-save").label(if saving { "保存中…" } else { "保存" })
                    .disabled(saving)
                    .on_click(cx.listener(|v, _, _, cx| v.save_form(cx)))),
        );
        let dialog = modal_card("nginx-form-modal").w(px(600.)).max_h(px(740.))
            .child(header).child(body).child(footer);
        modal_overlay("nginx-form-overlay", dialog).into_any_element()
    }

    fn render_confirm_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((kind, id, name)) = self.confirm_delete.clone() else { return div().into_any_element(); };
        let msg = format!("确定删除{}「{}」吗？仅删除 Lite 隔离库中的记录，不会删除服务器上的真实文件。", kind_label(&kind), name);
        let header = modal_header(
            modal_title("确认删除").id("nginx-confirm-title"),
            modal_close_btn("nginx-confirm-close")
                .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); })),
        );
        let body = v_flex().px(px(20.)).py(px(18.))
            .child(Label::new(msg).text_sm().text_color(text_c()).id("nginx-confirm-message"));
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(secondary_btn("nginx-confirm-cancel").label("取消")
                    .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = None; cx.notify(); })))
                .child(danger_btn("nginx-confirm-delete").label("确认删除")
                    .on_click(cx.listener(move |v, _, _, cx| v.delete_item(kind.clone(), id.clone(), cx)))),
        );
        let dialog = modal_card("nginx-confirm-modal").w(px(430.)).child(header).child(body).child(footer);
        modal_overlay("nginx-confirm-overlay", dialog).into_any_element()
    }

    fn render_info_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((title, msg)) = self.info_modal.clone() else { return div().into_any_element(); };
        let header = modal_header(
            modal_title(title).id("nginx-info-title"),
            modal_close_btn("nginx-info-close-x")
                .on_click(cx.listener(|v, _, _, cx| { v.info_modal = None; cx.notify(); })),
        );
        let body = v_flex().px(px(20.)).py(px(18.)).max_h(px(420.)).overflow_y_scrollbar()
            .child(Label::new(msg).text_sm().text_color(text_c()).id("nginx-info-message"));
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(primary_btn("nginx-info-close").label("关闭")
                    .on_click(cx.listener(|v, _, _, cx| { v.info_modal = None; cx.notify(); }))),
        );
        let dialog = modal_card("nginx-info-modal").w(px(540.)).child(header).child(body).child(footer);
        modal_overlay("nginx-info-overlay", dialog).into_any_element()
    }

    fn render_nodes_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(nodes) = self.nodes_for.as_ref() else { return div().into_any_element(); };
        let uid = nodes.upstream_id.clone();
        let title = format!("上游服务器 · {}", nodes.upstream_name);
        let rows = nodes.rows.clone();
        let header = modal_header(
            modal_title(title).id("nginx-nodes-title"),
            modal_close_btn("nginx-nodes-close")
                .on_click(cx.listener(|v, _, _, cx| { v.nodes_for = None; cx.notify(); })),
        );
        let toolbar = h_flex().w_full().justify_between().items_center().px(px(20.)).py(px(10.))
            .child(Label::new("地址:端口、权重、失败重试与状态（保存后进入生成配置 upstream 块）").text_xs().text_color(muted_c()))
            .child(primary_btn("nginx-node-add").xsmall().label("＋ 新增上游服务器")
                .on_click(cx.listener({ let uid = uid.clone(); move |v, _, window, cx| {
                    v.open_form("upnode", None, FormContext::Node(uid.clone()), window, cx)
                } })));
        let list: Vec<AnyElement> = if rows.is_empty() {
            vec![div().px(px(20.)).py(px(16.)).child(Label::new("暂无上游服务器，点击右上角新增").text_sm().text_color(muted_c())).into_any_element()]
        } else {
            rows.iter().enumerate().map(|(i, r)| {
                let address = s_val(r, "address"); let port = i_val(r, "port");
                let status = if b_val(r, "backup", false) { "备用" } else if b_val(r, "down", false) { "下线" } else { "无" };
                let edit_row = r.clone(); let uid_edit = uid.clone();
                let del_id = s_val(r, "id"); let del_name = format!("{}:{}", address, port);
                h_flex().id(eid(format!("nginx-node-row-{}", i))).gap_2().items_center().px_3().py_2()
                    .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                    .child(Label::new(format!("{}:{}", address, port)).text_sm().text_color(text_c()))
                    .child(Label::new(format!("weight={} max_fails={} fail_timeout={} max_conns={}",
                        i_val(r, "weight"), i_val(r, "maxFails"), s_val(r, "failTimeout"), i_val(r, "maxConns")))
                        .text_xs().text_color(muted_c()).flex_1())
                    .child(badge(eid(format!("nginx-node-status-{}", i)), status, 0x8b99ad))
                    .child(h_flex().gap_1().items_center()
                        .child(secondary_btn(eid(format!("nginx-node-edit-{}", i))).xsmall().label("编辑")
                            .on_click(cx.listener(move |v, _, window, cx| v.open_form("upnode", Some(edit_row.clone()), FormContext::Node(uid_edit.clone()), window, cx))))
                        .child(danger_btn(eid(format!("nginx-node-del-{}", i))).xsmall().label("删除")
                            .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("upnode".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                    .into_any_element()
            }).collect()
        };
        let body = v_flex().w_full().max_h(px(420.)).overflow_y_scrollbar().gap_1().px(px(20.)).py(px(8.)).children(list);
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(secondary_btn("nginx-nodes-done").label("关闭")
                    .on_click(cx.listener(|v, _, _, cx| { v.nodes_for = None; cx.notify(); }))),
        );
        let dialog = modal_card("nginx-nodes-modal").w(px(680.)).max_h(px(680.))
            .child(header).child(toolbar).child(body).child(footer);
        modal_overlay("nginx-nodes-overlay", dialog).into_any_element()
    }

    fn render_locs_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(locs) = self.locs_for.as_ref() else { return div().into_any_element(); };
        let sid = locs.server_id.clone();
        let title = format!("Location 规则 · {}", locs.server_name);
        let rows = locs.rows.clone();
        let header = modal_header(
            modal_title(title).id("nginx-locs-title"),
            modal_close_btn("nginx-locs-close")
                .on_click(cx.listener(|v, _, _, cx| { v.locs_for = None; cx.notify(); })),
        );
        let toolbar = h_flex().w_full().justify_between().items_center().px(px(20.)).py(px(10.))
            .child(Label::new("反向代理 / 静态目录 / 上游集群 / 重定向规则（保存后进入生成配置 server 块）").text_xs().text_color(muted_c()))
            .child(primary_btn("nginx-loc-add").xsmall().label("＋ 新增 Location")
                .on_click(cx.listener({ let sid = sid.clone(); move |v, _, window, cx| {
                    v.open_form("location", None, FormContext::Loc(sid.clone()), window, cx)
                } })));
        let list: Vec<AnyElement> = if rows.is_empty() {
            vec![div().px(px(20.)).py(px(16.)).child(Label::new("暂无 Location 规则，点击右上角新增").text_sm().text_color(muted_c())).into_any_element()]
        } else {
            rows.iter().enumerate().map(|(i, r)| {
                let path = s_val(r, "path"); let lt = i_val(r, "locType");
                let target = match lt {
                    0 => s_val(r, "value"),
                    1 => format!("{} {}", if s_val(r, "rootType").is_empty() { "root".to_string() } else { s_val(r, "rootType") }, s_val(r, "rootPath")),
                    2 => {
                        let uid = s_val(r, "upstreamId");
                        let up_name = self.upstreams.iter().find(|u| s_val(u, "id") == uid).map(|u| s_val(u, "name")).unwrap_or(uid);
                        format!("{} {}{}", if i_val(r, "upstreamType") == 1 { "https" } else { "http" }, up_name, s_val(r, "upstreamPath"))
                    }
                    4 => format!("{} {}", s_val(r, "value"), s_val(r, "returnUrl")),
                    _ => "-".into(),
                };
                let type_label = match lt { 0 => "反向代理", 1 => "静态目录", 2 => "上游集群", 3 => "空白", 4 => "重定向", _ => "未知" };
                let edit_row = r.clone(); let sid_edit = sid.clone();
                let del_id = s_val(r, "id"); let del_name = path.clone();
                h_flex().id(eid(format!("nginx-loc-row-{}", i))).gap_2().items_center().px_3().py_2()
                    .rounded(px(6.)).bg(surface_alt_c()).border_1().border_color(border_c())
                    .child(Label::new(path).text_sm().text_color(text_c()))
                    .child(badge(eid(format!("nginx-loc-type-{}", i)), type_label, 0x5fc8f5))
                    .child(Label::new(target).text_xs().text_color(muted_c()).flex_1())
                    .child(h_flex().gap_1().items_center()
                        .child(secondary_btn(eid(format!("nginx-loc-edit-{}", i))).xsmall().label("编辑")
                            .on_click(cx.listener(move |v, _, window, cx| v.open_form("location", Some(edit_row.clone()), FormContext::Loc(sid_edit.clone()), window, cx))))
                        .child(danger_btn(eid(format!("nginx-loc-del-{}", i))).xsmall().label("删除")
                            .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("location".into(), del_id.clone(), del_name.clone())); cx.notify(); }))))
                    .into_any_element()
            }).collect()
        };
        let body = v_flex().w_full().max_h(px(420.)).overflow_y_scrollbar().gap_1().px(px(20.)).py(px(8.)).children(list);
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(secondary_btn("nginx-locs-done").label("关闭")
                    .on_click(cx.listener(|v, _, _, cx| { v.locs_for = None; cx.notify(); }))),
        );
        let dialog = modal_card("nginx-locs-modal").w(px(700.)).max_h(px(680.))
            .child(header).child(toolbar).child(body).child(footer);
        modal_overlay("nginx-locs-overlay", dialog).into_any_element()
    }

    fn render_tail_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tail) = self.tail_modal.as_ref() else { return div().into_any_element(); };
        let title = tail.title.clone();
        let note = tail.note.clone();
        let lines = tail.lines.clone();
        let header = modal_header(
            modal_title(title).id("nginx-tail-title"),
            modal_close_btn("nginx-tail-close-x")
                .on_click(cx.listener(|v, _, _, cx| { v.tail_modal = None; cx.notify(); })),
        );
        let body = v_flex().w_full().gap_2().px(px(20.)).py(px(14.))
            .child(Label::new(note).text_xs().text_color(muted_c()).id("nginx-tail-note"))
            .child(div().id("nginx-tail-lines").w_full().max_h(px(380.)).overflow_y_scrollbar()
                .p_2().rounded(px(6.)).border_1().border_color(border_c()).bg(surface_alt_c())
                .children(lines.into_iter().enumerate().map(|(i, l)| div().id(eid(format!("nginx-tail-row-{}", i)))
                    .child(Label::new(l).text_xs().text_color(text_c()).id(eid(format!("nginx-tail-line-{}", i)))))));
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(primary_btn("nginx-tail-close").label("关闭")
                    .on_click(cx.listener(|v, _, _, cx| { v.tail_modal = None; cx.notify(); }))),
        );
        let dialog = modal_card("nginx-tail-modal").w(px(760.)).max_h(px(620.))
            .child(header).child(body).child(footer);
        modal_overlay("nginx-tail-overlay", dialog).into_any_element()
    }

    fn render_picker_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.picker.open { return div().into_any_element(); }
        let current = self.picker.current.clone();
        let root = self.picker.root.clone();
        let entries = self.picker.entries.clone();
        let error = self.picker.error.clone();
        let target_name = self.picker.target_name.clone();
        let header = modal_header(
            modal_title(format!("选择隔离目录 · {}", target_name)).id("nginx-www-picker-title"),
            modal_close_btn("nginx-www-picker-close-x")
                .on_click(cx.listener(|v, _, _, cx| { v.picker.open = false; cx.notify(); })),
        );
        let top = h_flex().w_full().gap_2().items_center().flex_wrap().px(px(20.)).py(px(10.))
            .child(Label::new(format!("当前目录: {}", current.display())).text_xs().text_color(text_c()).id("nginx-www-picker-current"))
            .child(Label::new(format!("隔离根: {}", root.display())).text_xs().text_color(muted_c()).id("nginx-www-picker-root"))
            .child(secondary_btn("nginx-www-picker-up").xsmall().label("↑ 上级目录")
                .on_click(cx.listener(|v, _, _, cx| v.www_picker_up(cx))));
        let newdir_row = h_flex().w_full().gap_2().items_center().px(px(20.)).py(px(6.))
            .child(Input::new(&self.www_new_dir_input).id("nginx-www-picker-newdir-input").w(px(260.)))
            .child(secondary_btn("nginx-www-picker-newdir").xsmall().label("新建子目录")
                .on_click(cx.listener(|v, _, _, cx| v.www_picker_new_dir(cx))));
        let list: Vec<AnyElement> = if entries.is_empty() {
            vec![div().px(px(12.)).py(px(12.)).child(Label::new("此目录下没有子目录（可直接选择当前目录，或新建子目录）").text_xs().text_color(muted_c())).into_any_element()]
        } else {
            entries.iter().enumerate().map(|(i, (name, path))| {
                let p = path.clone();
                h_flex().id(eid(format!("nginx-www-picker-entry-{}", i))).w_full().gap_2().items_center()
                    .px(px(10.)).py(px(6.)).rounded(px(5.)).cursor_pointer()
                    .hover(|s| s.bg(tinted(0x5fc8f5, 0.10)))
                    .child(Label::new("📁").text_xs().text_color(muted_c()))
                    .child(Label::new(name.clone()).text_sm().text_color(text_c()))
                    .on_click(cx.listener(move |v, _, _, cx| v.www_picker_enter(p.clone(), cx)))
                    .into_any_element()
            }).collect()
        };
        let body = v_flex().w_full().gap_1()
            .child(top).child(newdir_row)
            .child(Label::new("仅列出 Lite 隔离目录内的子目录；不会访问或写入系统其它目录/SFTP 服务器").text_xs().text_color(muted_c()).id("nginx-www-picker-note"))
            .child(div().id("nginx-www-picker-list").w_full().max_h(px(300.)).overflow_y_scrollbar()
                .p_1().rounded(px(6.)).border_1().border_color(border_c()).bg(surface_alt_c()).children(list))
            .when(!error.is_empty(), |p| p.child(Label::new(error).text_xs().text_color(fg_on_theme(0xf87171)).id("nginx-www-picker-error")));
        let footer = modal_footer(
            h_flex().gap(px(8.)).items_center()
                .child(secondary_btn("nginx-www-picker-cancel").label("取消")
                    .on_click(cx.listener(|v, _, _, cx| { v.picker.open = false; cx.notify(); })))
                .child(primary_btn("nginx-www-picker-confirm").label("选择此目录")
                    .on_click(cx.listener(|v, _, _, cx| v.www_picker_confirm(cx)))),
        );
        let dialog = modal_card("nginx-www-picker-modal").w(px(660.)).max_h(px(620.))
            .child(header).child(body).child(footer);
        modal_overlay("nginx-www-picker-overlay", dialog).into_any_element()
    }
}

impl NginxView {
    fn render_reload_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        super::ui_style::modal_overlay(
            "nginx-reload-overlay",
            modal_card("nginx-reload-confirm").w(px(480.))
                .child(modal_header(
                    modal_title("重载确认").id("nginx-reload-title"),
                    modal_close_btn("nginx-reload-close")
                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_reload = false; cx.notify(); })),
                ))
                .child(div().px(px(24.)).py(px(18.))
                    .child(Label::new("二次确认：重载 Nginx 会将当前配置应用于生产网关。Lite 隔离版仅记录 mock/dry-run，绝不执行真实 nginx -s reload 或 systemctl reload nginx；请通过原版 SuperTool 执行真实发布。")
                        .text_sm().text_color(color(0xf59e0b)).id("nginx-reload-msg")))
                .child(modal_footer(
                    h_flex().gap(px(8.)).items_center()
                        .child(secondary_btn("nginx-reload-cancel").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_reload = false; cx.notify(); })))
                        .child(danger_btn("nginx-reload-yes").label("确认（仅 mock）")
                            .on_click(cx.listener(|v, _, _, cx| v.reload_mock(cx)))),
                )),
        ).into_any_element()
    }
}

impl Render for NginxView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 应用表单预填值（动态创建的 InputState/TextareaState 初始值）
        let (pend_in, pend_ta) = self.form.as_mut()
            .map(|f| (std::mem::take(&mut f.pending), std::mem::take(&mut f.pending_ta)))
            .unwrap_or_default();
        for (inp, val) in pend_in { inp.update(cx, |s, cx| s.set_value(val, window, cx)); }
        for (ta, val) in pend_ta { ta.update(cx, |s, cx| s.set_value(val, window, cx)); }
        if !self.loaded_once {
            self.loaded_once = true;
            cx.defer_in(window, |this, _win, cx| this.reload(cx));
        }

        let status = self.status.clone();
        let selected_name = self.selected_preset.as_ref()
            .and_then(|id| self.presets.iter().find(|(pid, _)| pid == id))
            .map(|(_, n)| n.clone());

        let header_actions = h_flex().gap_2().items_center()
            .child(Checkbox::new("nginx-deploy-approval").checked(self.deploy_approval)
                .on_click(cx.listener(|v, _, _, cx| { v.deploy_approval = !v.deploy_approval; cx.notify(); })))
            .child(Label::new("部署需审批").text_xs().text_color(muted_c()))
            .child(secondary_btn("nginx-view-config").label("查看生成配置")
                .on_click(cx.listener(|v, _, _, cx| v.preview_config(cx))))
            .child(secondary_btn("nginx-test").label("预检测试")
                .on_click(cx.listener(|v, _, _, cx| v.test_config(cx))))
            .child(danger_btn("nginx-reload").label("重载（确认）")
                .on_click(cx.listener(|v, _, _, cx| { v.confirm_reload = true; cx.notify(); })))
            .into_any_element();

        let mut scroll = v_flex().id("nginx-scroll").size_full().p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "nginx-header", "网关", "nginx-eyebrow", "Nginx", "nginx-title",
                "预设、站点、证书与日志管理（原版 12 子页签）", "nginx-subtitle", None, Some(header_actions),
            ));

        // 左侧：预设列表（保留既有「查看」作为生成配置并打开编辑器）
        let presets = self.presets.clone();
        let preset_rows = self.preset_rows.clone();
        let selected_id = self.selected_preset.clone();
        let preset_list: Vec<AnyElement> = presets.iter().enumerate().map(|(i, (pid, name))| {
            let row = preset_rows.iter().find(|r| s_val(r, "id") == *pid).cloned().unwrap_or_else(|| json!({}));
            let selected = selected_id.as_deref() == Some(pid.as_str());
            let bg = if selected { tinted(super::ui_style::active_theme().primary, 0.16) } else { super::ui_style::card_bg() };
            let view_id = pid.clone();
            let edit_row = row.clone(); let del_pid = pid.clone(); let del_name = name.clone();
            let cp = s_val(&row, "configPath");
            h_flex().id(eid(format!("nginx-preset-{}", i))).gap_1().items_center().px_2().py_2()
                .rounded(px(5.)).bg(bg)
                .child(v_flex().flex_1().min_w(px(0.)).gap_1()
                    .child(Label::new(name.clone()).text_xs().text_color(text_c()))
                    .child(Label::new(if cp.is_empty() { "未设置路径".into() } else { cp }).text_xs().text_color(muted_c())))
                .child(secondary_btn(eid(format!("nginx-open-{}", i))).xsmall().label("查看")
                    .on_click(cx.listener(move |v, _, _, cx| v.select_preset(view_id.clone(), cx))))
                .child(secondary_btn(eid(format!("nginx-preset-edit-{}", i))).xsmall().label("编辑")
                    .on_click(cx.listener(move |v, _, window, cx| v.open_form("preset", Some(edit_row.clone()), FormContext::Main, window, cx))))
                .child(danger_btn(eid(format!("nginx-preset-del-{}", i))).xsmall().label("删除")
                    .on_click(cx.listener(move |v, _, _, cx| { v.confirm_delete = Some(("preset".into(), del_pid.clone(), del_name.clone())); cx.notify(); })))
                .into_any_element()
        }).collect();
        let preset_card = card("nginx-presets").w(px(280.)).flex().flex_col().gap_2()
            .child(h_flex().justify_between().items_center()
                .child(Label::new("Nginx 配置预设").text_sm().text_color(text_c()))
                .child(h_flex().gap_1().items_center()
                    .child(primary_btn("nginx-add-preset").xsmall().label("＋ 新增")
                        .on_click(cx.listener(|v, _, window, cx| v.open_form("preset", None, FormContext::Main, window, cx))))
                    .child(secondary_btn("nginx-reload-presets").xsmall().label("刷新")
                        .on_click(cx.listener(|v, _, _, cx| v.reload(cx))))))
            .when(presets.is_empty(), |p| p.child(
                Label::new("暂无预设，点击上方「新增」添加").text_xs().text_color(muted_c()).id("nginx-no-presets")))
            .child(v_flex().id("nginx-preset-list").gap_1().children(preset_list));

        // 右侧工具栏 + 12 子 tab 导航 + 子页内容
        let primary_hex = super::ui_style::active_theme().primary;
        let tab_buttons: Vec<AnyElement> = NginxTab::ALL.iter().map(|t| {
            let t = *t;
            let active = self.tab == t;
            let variant = ButtonCustomVariant::new(cx)
                .color(if active { tinted(primary_hex, 0.18) } else { tinted(0x000000, 0.0) })
                .foreground(if active { fg_on_theme(primary_hex) } else { muted_c() })
                .hover(tinted(primary_hex, 0.12))
                .hover_foreground(fg_on_theme(primary_hex))
                .active(tinted(primary_hex, 0.24));
            Button::new(eid(format!("nginx-tab-{}", t.key())))
                .custom(variant).label(t.label())
                .on_click(cx.listener(move |v, _, _, cx| { v.tab = t; cx.notify(); }))
                .into_any_element()
        }).collect();
        let toolbar_card = card("nginx-toolbar").flex().items_center().justify_between().gap_2()
            .child(v_flex().gap_1()
                .child(Label::new(selected_name.unwrap_or_else(|| "请先选择预设".into())).text_sm().text_color(text_c()))
                .child(Label::new("上次发布：暂无（Lite 仅本地记录，不执行真实发布/重载）").text_xs().text_color(muted_c())))
            .child(Label::new("数据存于 Lite 隔离库").text_xs().text_color(muted_c()));

        let tab_nav = h_flex().id("nginx-tabs").gap_1().items_center().flex_wrap().p_1()
            .rounded(px(8.)).border_1().border_color(border_c()).bg(super::ui_style::card_bg())
            .children(tab_buttons);

        let tab_content = self.render_tab_content(cx);
        let tab_card = card("nginx-tab-content").p_3().flex().flex_col().min_h(px(220.)).child(tab_content);

        let right = v_flex().id("nginx-right").flex_1().gap_2().min_w(px(0.))
            .child(toolbar_card).child(tab_nav).child(tab_card);

        scroll = scroll.child(
            h_flex().id("nginx-main").gap_3().items_start()
                .child(preset_card)
                .child(right),
        );

        // 配置编辑器（带行号；沿用既有 ID / 行为）
        if self.editor_open {
            let line_count = self.config_editor.read(cx).value().lines().count().max(18);
            let editor = card("nginx-editor-card").flex().flex_col().gap_2()
                .child(h_flex().justify_between().items_center()
                    .child(Label::new("配置文件查看与编辑（等宽多行 + 行号）").text_sm().text_color(text_c()))
                    .child(Label::new(self.config_path.clone()).text_xs().text_color(muted_c())))
                .child(h_flex().gap_2().items_start()
                    .child(
                        div().id("nginx-line-numbers").flex().flex_col().px_2().py_2().rounded(px(4.))
                            .border_1().border_color(border_c()).bg(surface_alt_c())
                            .children((1..=line_count).map(|n| Label::new(n.to_string()).text_xs()
                                .text_color(super::ui_style::code_muted_c())
                                .id(ElementId::Name(format!("nginx-ln-{}", n).into()))))
                    )
                    .child(div().flex_1().h(px(300.)).overflow_y_scrollbar()
                        .child(Textarea::new(&self.config_editor).h(px(300.)))))
                .child(h_flex().gap_2()
                    .child(primary_btn("nginx-save").label("保存到临时路径")
                        .on_click(cx.listener(|v, _, _, cx| v.save_config(cx))))
                    .child(secondary_btn("nginx-editor-close").label("关闭")
                        .on_click(cx.listener(|v, _, _, cx| { v.editor_open = false; cx.notify(); }))));
            scroll = scroll.child(editor);
        }

        if !self.test_output.is_empty() {
            scroll = scroll.child(
                card("nginx-test-output").flex().flex_col().gap_1()
                    .child(Label::new("预检输出").text_xs().text_color(fg_on_theme(0x5fc8f5)))
                    .child(Label::new(self.test_output.clone()).text_xs().text_color(text_c())),
            );
        }
        scroll = scroll.child(Label::new(status).text_xs().text_color(muted_c()).id("nginx-status"));

        let mut root = v_flex().id("nginx-view").size_full().relative().bg(page_bg());
        root = root.child(scroll);
        if self.locs_for.is_some() { root = root.child(self.render_locs_modal(cx)); }
        if self.nodes_for.is_some() { root = root.child(self.render_nodes_modal(cx)); }
        if self.form.is_some() { root = root.child(self.render_form_modal(cx)); }
        if self.confirm_delete.is_some() { root = root.child(self.render_confirm_modal(cx)); }
        if self.info_modal.is_some() { root = root.child(self.render_info_modal(cx)); }
        if self.tail_modal.is_some() { root = root.child(self.render_tail_modal(cx)); }
        if self.picker.open { root = root.child(self.render_picker_modal(cx)); }
        if self.confirm_reload { root = root.child(self.render_reload_modal(cx)); }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nginx_tabs_match_original_twelve() {
        assert_eq!(NginxTab::ALL.len(), 12);
        let keys: Vec<&str> = NginxTab::ALL.iter().map(|t| t.key()).collect();
        assert_eq!(keys, vec!["server", "upstream", "http", "stream", "cert", "template", "basic", "param", "deny", "password", "www", "log"]);
        let labels: Vec<&str> = NginxTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, vec!["Server", "Upstream", "HTTP", "Stream", "Cert", "模板", "基本设置", "额外参数", "黑白名单", "密码文件", "静态站点", "日志"]);
    }

    #[test]
    fn www_path_within_root_rejects_escape() {
        let root = std::env::temp_dir().join(format!("g15-root-{}", uuid::Uuid::new_v4()));
        let sub = root.join("site");
        std::fs::create_dir_all(&sub).unwrap();
        assert!(path_within_root(&root, &sub));
        assert!(!path_within_root(&sub, &root));
        assert!(!path_within_root(&sub, Path::new("/etc")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tail_lines_keeps_last_lines() {
        let text = "a\nb\nc\nd";
        assert_eq!(tail_lines(text, 2), vec!["c", "d"]);
        assert_eq!(tail_lines(text, 10).len(), 4);
        assert!(tail_lines("", 5).is_empty());
    }

    #[test]
    fn strategy_and_proxy_labels_are_localized() {
        assert_eq!(strategy_label("polling"), "轮询");
        assert_eq!(strategy_label("ip_hash"), "IP Hash");
        assert_eq!(strategy_label(""), "轮询");
        assert_eq!(proxy_type_label(0), "HTTP");
        assert_eq!(proxy_type_label(1), "TCP");
        assert_eq!(proxy_type_label(2), "UDP");
    }

    #[test]
    fn short_text_truncates_first_nonempty_line() {
        assert_eq!(short_text("  \n hello world ", 5), "hello…");
        assert_eq!(short_text("abc", 5), "abc");
    }
}
