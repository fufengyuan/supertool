//! 设置页：对齐原版 `src/views/settings/SettingsView.vue` 的 PageHeader + `tabs-bordered`
//! 页内 Tab（通用 / 通知 / 快捷键 / AI 模型 / 数据与维护 / 远程访问 / 关于）与卡片分组。

use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, ElementId, FocusHandle, IntoElement, Keystroke, Render,
    Window, div, px,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::theme::{UiPrefs, apply_theme_with_prefs, load_prefs, save_prefs};
use super::ui_style::{
    border_c, card, color, danger_btn, error_c, muted_c, page_bg, primary_btn, primary_c,
    primary_hex, secondary_btn, text_c, tinted,
};
use super::w4_state::{AuditRow, audit_to_csv, redact_field};
use super::w7_state::{
    CleanItem, canonical_delete_target, classify_risk, format_bytes, load_clean_dirs,
    needs_non_tmp_second_confirm, total_selected_size, validate_scan_path,
};

const ICON_SETTINGS: &[u8] = include_bytes!("../assets/icons/settings.svg");
const ICON_BELL: &[u8] = include_bytes!("../assets/icons/bell.svg");
const ICON_KEYBOARD: &[u8] = include_bytes!("../assets/icons/keyboard.svg");
const ICON_SPARKLES: &[u8] = include_bytes!("../assets/icons/sparkles.svg");
const ICON_DOWNLOAD: &[u8] = include_bytes!("../assets/icons/download.svg");
const ICON_GLOBE: &[u8] = include_bytes!("../assets/icons/globe.svg");
const ICON_INFO: &[u8] = include_bytes!("../assets/icons/info.svg");
const ICON_SUN: &[u8] = include_bytes!("../assets/icons/sun.svg");
const ICON_BRAIN: &[u8] = include_bytes!("../assets/icons/brain.svg");
const ICON_CODE: &[u8] = include_bytes!("../assets/icons/code.svg");
const ICON_CHECK: &[u8] = include_bytes!("../assets/icons/check.svg");
const ICON_X: &[u8] = include_bytes!("../assets/icons/x.svg");
const ICON_PLUS: &[u8] = include_bytes!("../assets/icons/plus.svg");
const ICON_CLOCK: &[u8] = include_bytes!("../assets/icons/clock.svg");
const ICON_BAR_CHART: &[u8] = include_bytes!("../assets/icons/bar-chart.svg");
const ICON_KEY: &[u8] = include_bytes!("../assets/icons/key.svg");
const ICON_USER: &[u8] = include_bytes!("../assets/icons/user.svg");
const ICON_LOCK: &[u8] = include_bytes!("../assets/icons/lock.svg");
const ICON_UNDO: &[u8] = include_bytes!("../assets/icons/undo.svg");
const ICON_SKILLS: &[u8] = include_bytes!("../assets/icons/checklist.svg");

const REMINDER_PRESETS: [i64; 5] = [5, 15, 30, 60, 1440];
const REMINDER_LABELS: [&str; 6] = [
    "提前 5 分钟",
    "提前 15 分钟",
    "提前 30 分钟",
    "提前 1 小时",
    "提前 1 天",
    "自定义",
];
const AI_MAX_MODEL_ROWS: usize = 6;
const CONTEXT_PRESETS: [(&str, u32); 7] = [
    ("1M", 1_048_576),
    ("512K", 524_288),
    ("256K", 262_144),
    ("128K", 131_072),
    ("64K", 65_536),
    ("32K", 32_768),
    ("8K", 8_192),
];
const OUTPUT_PRESETS: [(&str, u32); 6] = [
    ("128K", 131_072),
    ("64K", 65_536),
    ("32K", 32_768),
    ("16K", 16_384),
    ("8K", 8_192),
    ("4K", 4_096),
];

fn svg_icon(data: &'static [u8], size: f32, c: gpui_kit::Hsla) -> Icon {
    Icon::default().data(data).size(px(size)).text_color(c)
}

pub fn resolve_production_db() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let dir_file = home.join(".supertool_dir");
    let base = std::fs::read_to_string(&dir_file)
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| home.join(".supertool"));
    Some(base.join("supertool.db"))
}

pub fn copy_production_snapshot(
    prod_db: &std::path::Path,
    lite_dir: &std::path::Path,
) -> Result<String, String> {
    if !prod_db.is_file() {
        return Err(format!("生产库不存在: {}", prod_db.display()));
    }
    std::fs::create_dir_all(lite_dir).map_err(|e| e.to_string())?;
    let tmp = lite_dir.join("supertool.db.lite-import-tmp");
    let target = lite_dir.join("supertool.db");
    let _ = std::fs::remove_file(&tmp);
    std::fs::copy(prod_db, &tmp).map_err(|e| format!("复制生产库只读快照失败: {}", e))?;
    std::fs::rename(&tmp, &target).map_err(|e| format!("原子替换 Lite 库失败: {}", e))?;
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(lite_dir.join(format!("supertool.db{}", suffix)));
    }
    Ok(format!(
        "已导入 {} 字节快照，重启 Lite 生效",
        std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0)
    ))
}

#[derive(Clone)]
pub struct TerminalFontSizeEvent(pub f32);
impl gpui_kit::EventEmitter<TerminalFontSizeEvent> for SettingsView {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Notifications,
    Shortcuts,
    Ai,
    Data,
    Remote,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 7] = [
        SettingsTab::General,
        SettingsTab::Notifications,
        SettingsTab::Shortcuts,
        SettingsTab::Ai,
        SettingsTab::Data,
        SettingsTab::Remote,
        SettingsTab::About,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::General => "通用",
            SettingsTab::Notifications => "通知",
            SettingsTab::Shortcuts => "快捷键",
            SettingsTab::Ai => "AI 模型",
            SettingsTab::Data => "数据与维护",
            SettingsTab::Remote => "远程访问",
            SettingsTab::About => "关于",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            SettingsTab::General => "general",
            SettingsTab::Notifications => "notifications",
            SettingsTab::Shortcuts => "shortcuts",
            SettingsTab::Ai => "ai",
            SettingsTab::Data => "data",
            SettingsTab::Remote => "remote",
            SettingsTab::About => "about",
        }
    }
    pub fn from_key(key: &str) -> Option<SettingsTab> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }
    pub fn icon_svg(self) -> &'static [u8] {
        match self {
            SettingsTab::General => ICON_SETTINGS,
            SettingsTab::Notifications => ICON_BELL,
            SettingsTab::Shortcuts => ICON_KEYBOARD,
            SettingsTab::Ai => ICON_SPARKLES,
            SettingsTab::Data => ICON_DOWNLOAD,
            SettingsTab::Remote => ICON_GLOBE,
            SettingsTab::About => ICON_INFO,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShortcutItem {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub default_shortcut: &'static str,
    pub shortcut: String,
    pub category: &'static str,
}

pub fn default_shortcuts() -> Vec<ShortcutItem> {
    let rows: [(&'static str, &'static str, &'static str, &'static str, &'static str); 15] = [
        ("new_task", "新建任务", "快速创建新任务", "CmdOrCtrl+N", "任务"),
        ("search", "搜索任务", "在任务列表中搜索", "CmdOrCtrl+F", "任务"),
        ("global_search", "全局搜索", "搜索所有模块内容", "CmdOrCtrl+K", "搜索"),
        ("quick_switch", "快速切换", "在功能模块间快速切换", "CmdOrCtrl+Shift+Tab", "导航"),
        ("settings", "设置", "打开设置页面", "CmdOrCtrl+,", "系统"),
        ("toggle_theme", "切换主题", "在亮色/暗色主题间切换", "CmdOrCtrl+Shift+D", "系统"),
        ("toggle_locale", "切换语言", "在中英文之间切换", "CmdOrCtrl+Shift+L", "系统"),
        ("nav:todo", "任务列表", "切换到任务列表", "CmdOrCtrl+1", "导航"),
        ("nav:weekly-report", "周报", "切换到周报", "CmdOrCtrl+2", "导航"),
        ("nav:projects", "项目", "切换到项目管理", "CmdOrCtrl+3", "导航"),
        ("nav:servers", "服务器", "切换到服务器管理", "CmdOrCtrl+4", "导航"),
        ("nav:cicd", "CI/CD", "切换到 CI/CD 部署", "CmdOrCtrl+5", "导航"),
        ("nav:database", "数据库", "切换到数据库管理", "CmdOrCtrl+6", "导航"),
        ("nav:notes", "笔记", "切换到笔记", "CmdOrCtrl+7", "导航"),
        ("nav:devtools", "开发工具", "切换到开发工具", "CmdOrCtrl+8", "导航"),
    ];
    rows.into_iter()
        .map(|(key, label, description, default_shortcut, category)| ShortcutItem {
            key,
            label,
            description,
            default_shortcut,
            shortcut: default_shortcut.to_string(),
            category,
        })
        .collect()
}

#[derive(Clone)]
struct AiModelInputs {
    id: gpui_kit::Entity<InputState>,
    label: gpui_kit::Entity<InputState>,
    ctx: gpui_kit::Entity<InputState>,
    out: gpui_kit::Entity<InputState>,
}

pub struct SettingsView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    lite_dir: PathBuf,
    status: String,
    confirm_import: bool,
    prefs: UiPrefs,
    prompt_input: Option<gpui_kit::Entity<InputState>>,
    temp_input: Option<gpui_kit::Entity<InputState>>,
    tokens_input: Option<gpui_kit::Entity<InputState>>,
    inputs_filled: bool,
    /// 程序化写入 InputState 的待应用队列：在 render 拿到真实 `&mut Window` 时统一 set_value，
    /// 避免在无 Window 的 on_click / 异步回调里通过旧 window handle 更新失效（AI 表单跨弹窗串值根因）。
    pending_inputs: std::cell::RefCell<Vec<(gpui_kit::Entity<InputState>, String)>>,
    pub tab: SettingsTab,
    needs_dropdown_sync: bool,

    d_language: Dropdown,
    d_reminder: Dropdown,
    d_auto_freq: Dropdown,
    d_import_mode: Dropdown,
    d_ai_protocol: Dropdown,
    d_ai_active_model: Dropdown,

    // 通知
    reminder_time: i64,
    notification_custom: bool,
    notification_loaded: bool,
    custom_time_input: gpui_kit::Entity<InputState>,
    quiet_enabled: bool,
    quiet_start_input: gpui_kit::Entity<InputState>,
    quiet_end_input: gpui_kit::Entity<InputState>,
    daily_enabled: bool,
    daily_time_input: gpui_kit::Entity<InputState>,
    mute_completed: bool,
    notification_test_result: Option<(bool, String)>,

    // 快捷键
    shortcuts: Vec<ShortcutItem>,
    shortcuts_loaded: bool,
    shortcut_editing: Option<String>,
    shortcut_temp: String,
    shortcut_conflict: Option<(String, String, String, String)>,
    shortcut_reset_confirm: bool,
    shortcut_status: String,
    shortcut_focus: FocusHandle,

    // AI 模型
    ai_providers: Vec<Value>,
    ai_active: Option<(String, String)>,
    ai_loaded: bool,
    ai_form_open: bool,
    ai_form_id: String,
    ai_form_mask: String,
    ai_form_name: gpui_kit::Entity<InputState>,
    ai_form_base_url: gpui_kit::Entity<InputState>,
    ai_form_api_key: gpui_kit::Entity<InputState>,
    ai_form_protocol: String,
    ai_form_models: Vec<AiModelInputs>,
    ai_form_model_count: usize,
    ai_form_vision: Vec<bool>,
    ai_form_clear_key: bool,
    ai_form_enabled: bool,
    ai_status: String,
    ai_testing: Option<String>,
    ai_test_results: HashMap<String, (bool, String)>,
    ai_model_keys: Vec<(String, String)>,

    // 助手技能（对齐 AssistantSkillsSettings.vue，位于设置 · AI 模型页内）
    skills: Vec<Value>,
    skills_loaded: bool,
    skill_form_open: bool,
    skill_form_id: String,
    skill_form_builtin: bool,
    skill_form_sort_order: i64,
    skill_form_name: gpui_kit::Entity<InputState>,
    skill_form_id_input: gpui_kit::Entity<InputState>,
    skill_form_desc: gpui_kit::Entity<InputState>,
    skill_form_keywords: gpui_kit::Entity<InputState>,
    skill_form_prompt: gpui_kit::Entity<TextareaState>,
    skill_form_tools: gpui_kit::Entity<InputState>,
    skill_form_guides: gpui_kit::Entity<InputState>,
    skill_form_enabled: bool,
    skill_status: String,
    skill_delete_confirm: Option<(String, String, bool)>,
    skill_reset_confirm: bool,
    /// 程序化回填 TextareaState 的待应用队列（与 InputState 的 pending_inputs 同理，避免跨弹窗串值）。
    pending_textareas: std::cell::RefCell<Vec<(gpui_kit::Entity<TextareaState>, String)>>,

    // 数据与维护
    encryption_key: Option<String>,
    encryption_reveal: bool,
    encryption_status: String,
    backup_export_status: String,
    backup_import_open: bool,
    backup_import_path: gpui_kit::Entity<InputState>,
    backup_import_mode: String,
    picker: FilePickerState,
    picker_target: Option<String>,
    auto_backup_enabled: bool,
    auto_backup_freq: String,
    auto_backup_time: gpui_kit::Entity<InputState>,
    auto_backup_path: gpui_kit::Entity<InputState>,
    disk_path_input: gpui_kit::Entity<InputState>,
    disk_whitelist: Vec<String>,
    disk_scanning: bool,
    disk_scanned_files: usize,
    disk_current_dir: String,
    disk_items: Vec<CleanItem>,
    disk_confirm_delete: bool,
    disk_non_tmp_step: bool,
    disk_status: String,
    audit_rows: Vec<AuditRow>,
    audit_status: String,
    audit_loaded: bool,

    // 远程访问
    remote_reachable: bool,
    remote_probe_status: String,
    remote_probe_busy: bool,
    remote_probe_checked: bool,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let dir = bridge.core().app_dir().to_path_buf();
        let prefs = load_prefs(&dir);
        let prompt_input = cx.new(|cx| InputState::new(window, cx).placeholder("AI 系统提示词（留空则不注入）"));
        let temp_input = cx.new(|cx| InputState::new(window, cx).placeholder("temperature 0.0-2.0"));
        let tokens_input = cx.new(|cx| InputState::new(window, cx).placeholder("max tokens 如 2048"));
        let custom_time_input = cx.new(|cx| InputState::new(window, cx).placeholder("15"));
        let quiet_start_input = cx.new(|cx| InputState::new(window, cx).placeholder("22:00"));
        let quiet_end_input = cx.new(|cx| InputState::new(window, cx).placeholder("08:00"));
        let daily_time_input = cx.new(|cx| InputState::new(window, cx).placeholder("21:00"));
        let ai_form_name = cx.new(|cx| InputState::new(window, cx).placeholder("如：公司内网网关"));
        let ai_form_base_url = cx.new(|cx| InputState::new(window, cx).placeholder("https://your-gateway.com/v1"));
        let ai_form_api_key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("填入密钥（本机服务可留空）"));
        let mut ai_form_models = Vec::new();
        for _ in 0..AI_MAX_MODEL_ROWS {
            ai_form_models.push(AiModelInputs {
                id: cx.new(|cx| InputState::new(window, cx).placeholder("模型 ID（必填，如 deepseek-chat）")),
                label: cx.new(|cx| InputState::new(window, cx).placeholder("显示名（可空）")),
                ctx: cx.new(|cx| InputState::new(window, cx).placeholder("上下文窗口 tokens")),
                out: cx.new(|cx| InputState::new(window, cx).placeholder("输出上限 tokens")),
            });
        }
        let backup_import_path = cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/backup.stbackup"));
        let auto_backup_time = cx.new(|cx| InputState::new(window, cx).placeholder("03:00"));
        let auto_backup_path = cx.new(|cx| InputState::new(window, cx).placeholder("自动备份输出目录"));
        let disk_path_input = cx.new(|cx| InputState::new(window, cx).placeholder("/tmp/disk-w7-test-*"));
        let skill_form_name = cx.new(|cx| InputState::new(window, cx).placeholder("如：CICD 部署配置"));
        let skill_form_id_input = cx.new(|cx| InputState::new(window, cx).placeholder("如：cicd"));
        let skill_form_desc = cx.new(|cx| InputState::new(window, cx).placeholder("目录里展示的一句话"));
        let skill_form_keywords = cx.new(|cx| InputState::new(window, cx).placeholder("部署配置, maven, 产物"));
        let skill_form_prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder("提示词全文（注入系统提示词的操作指导）"));
        let skill_form_tools = cx.new(|cx| InputState::new(window, cx).placeholder("list_cicd_configs, get_cicd_config"));
        let skill_form_guides = cx.new(|cx| InputState::new(window, cx).placeholder("cicd-build-vs-output-dir"));

        let d_language = Dropdown::new(vec!["中文".to_string(), "English".to_string()], Some(0), window, cx);
        let d_reminder = Dropdown::new(REMINDER_LABELS.iter().map(|s| s.to_string()).collect(), Some(1), window, cx);
        let d_auto_freq = Dropdown::new(vec!["每天".to_string(), "每周".to_string()], Some(0), window, cx);
        let d_import_mode = Dropdown::new(vec!["覆盖导入 (replace)".to_string(), "合并导入 (merge)".to_string()], Some(0), window, cx);
        let d_ai_protocol = Dropdown::new(vec!["OpenAI 兼容（/chat/completions）".to_string(), "Anthropic（/v1/messages）".to_string()], Some(0), window, cx);
        let d_ai_active_model = Dropdown::new(vec!["请选择要使用的模型".to_string()], None, window, cx);

        let shortcut_focus = cx.focus_handle();

        let mut view = Self {
            bridge,
            window: window.window_handle(),
            lite_dir: dir,
            status: "就绪".to_string(),
            confirm_import: false,
            prefs,
            prompt_input: Some(prompt_input),
            temp_input: Some(temp_input),
            tokens_input: Some(tokens_input),
            inputs_filled: false,
            pending_inputs: std::cell::RefCell::new(Vec::new()),
            tab: SettingsTab::General,
            needs_dropdown_sync: true,
            d_language,
            d_reminder,
            d_auto_freq,
            d_import_mode,
            d_ai_protocol,
            d_ai_active_model,
            reminder_time: 15,
            notification_custom: false,
            notification_loaded: false,
            custom_time_input,
            quiet_enabled: false,
            quiet_start_input,
            quiet_end_input,
            daily_enabled: false,
            daily_time_input,
            mute_completed: false,
            notification_test_result: None,
            shortcuts: default_shortcuts(),
            shortcuts_loaded: false,
            shortcut_editing: None,
            shortcut_temp: String::new(),
            shortcut_conflict: None,
            shortcut_reset_confirm: false,
            shortcut_status: String::new(),
            shortcut_focus,
            ai_providers: Vec::new(),
            ai_active: None,
            ai_loaded: false,
            ai_form_open: false,
            ai_form_id: String::new(),
            ai_form_mask: String::new(),
            ai_form_name,
            ai_form_base_url,
            ai_form_api_key,
            ai_form_protocol: "openai".into(),
            ai_form_models,
            ai_form_model_count: 1,
            ai_form_vision: vec![false; AI_MAX_MODEL_ROWS],
            ai_form_clear_key: false,
            ai_form_enabled: true,
            ai_status: String::new(),
            ai_testing: None,
            ai_test_results: HashMap::new(),
            ai_model_keys: Vec::new(),
            skills: Vec::new(),
            skills_loaded: false,
            skill_form_open: false,
            skill_form_id: String::new(),
            skill_form_builtin: false,
            skill_form_sort_order: 500,
            skill_form_name,
            skill_form_id_input,
            skill_form_desc,
            skill_form_keywords,
            skill_form_prompt,
            skill_form_tools,
            skill_form_guides,
            skill_form_enabled: true,
            skill_status: String::new(),
            skill_delete_confirm: None,
            skill_reset_confirm: false,
            pending_textareas: std::cell::RefCell::new(Vec::new()),
            encryption_key: None,
            encryption_reveal: false,
            encryption_status: String::new(),
            backup_export_status: String::new(),
            backup_import_open: false,
            backup_import_path,
            backup_import_mode: "replace".into(),
            picker: FilePickerState::new("settings-fp"),
            picker_target: None,
            auto_backup_enabled: false,
            auto_backup_freq: "daily".into(),
            auto_backup_time,
            auto_backup_path,
            disk_path_input,
            disk_whitelist: Vec::new(),
            disk_scanning: false,
            disk_scanned_files: 0,
            disk_current_dir: String::new(),
            disk_items: Vec::new(),
            disk_confirm_delete: false,
            disk_non_tmp_step: false,
            disk_status: "安全模式：/tmp 子目录默认允许；非 /tmp 目录需显式加入白名单并二次确认".into(),
            audit_rows: Vec::new(),
            audit_status: "正在加载审计记录…".into(),
            audit_loaded: false,
            remote_reachable: false,
            remote_probe_status: String::new(),
            remote_probe_busy: false,
            remote_probe_checked: false,
        };

        // 输入框变更 → 更新内存状态；失焦/回车 → 落库（对齐原版 @change 自动保存）
        cx.subscribe(&view.custom_time_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => {
                this.reminder_time = this.custom_time_input.read(cx).value().trim().parse::<i64>().unwrap_or(15).max(1);
                cx.notify();
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_notification(cx),
            _ => {}
        }).detach();
        cx.subscribe(&view.quiet_start_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_notification(cx),
            _ => {}
        }).detach();
        cx.subscribe(&view.quiet_end_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_notification(cx),
            _ => {}
        }).detach();
        cx.subscribe(&view.daily_time_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_notification(cx),
            _ => {}
        }).detach();
        cx.subscribe(&view.auto_backup_time, |this, _i, ev, cx| match ev {
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_auto_backup(cx),
            _ => {}
        }).detach();
        cx.subscribe(&view.auto_backup_path, |this, _i, ev, cx| match ev {
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_auto_backup(cx),
            _ => {}
        }).detach();
        cx.subscribe(&view.disk_path_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.start_disk_scan(cx),
            _ => {}
        }).detach();

        view.sync_dropdowns(window, cx);
        view.reload_notifications(cx);
        view.reload_shortcuts(cx);
        view.reload_ai(cx);
        view.reload_skills(cx);
        view.reload_data(cx);
        view
    }

    pub fn set_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == SettingsTab::Ai {
            self.reload_skills(cx);
        }
        cx.notify();
    }

    pub fn set_tab_by_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(tab) = SettingsTab::from_key(key) {
            self.set_tab(tab, cx);
        }
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, _cx: &mut Context<Self>) {
        self.pending_inputs.borrow_mut().push((input.clone(), value.to_string()));
    }

    fn set_textarea(&self, area: &gpui_kit::Entity<TextareaState>, value: &str, _cx: &mut Context<Self>) {
        self.pending_textareas.borrow_mut().push((area.clone(), value.to_string()));
    }

    fn input_value(&self, input: &gpui_kit::Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    /// 写一条 settings 表键值（用于主题/语言/通知扩展/快捷键/自动备份持久化）。
    fn persist_setting(&self, key: &str, value: String, cx: &mut Context<Self>) {
        let key = key.to_string();
        let value = value;
        self.bridge.request(
            cx,
            move |core| async move { core.set_setting(&key, &value).await.map(|_| ()) },
            |_res, _app| {},
        );
    }

    pub fn set_theme(&mut self, theme_id: &str, cx: &mut Context<Self>) {
        let preset = super::ui_style::find_theme(theme_id);
        self.prefs.theme = preset.id.to_string();
        self.prefs.light_theme = !preset.dark;
        apply_theme_with_prefs(cx, &self.prefs);
        let saved = save_prefs(&self.lite_dir, &self.prefs);
        self.persist_setting("theme", preset.id.to_string(), cx);
        self.status = match saved {
            Ok(_) => format!("已切换主题：{}（已保存）", preset.label),
            Err(e) => format!("已切换主题：{}（保存偏好失败: {}）", preset.label, e),
        };
        cx.notify();
    }

    /// 兼容旧调用：浅色 → 浅色薄荷，深色 → 科技风。
    pub fn set_light(&mut self, light: bool, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        self.set_theme(if light { "cupcake" } else { "supertool" }, cx);
    }

    pub fn set_term_font(&mut self, size: f32, cx: &mut Context<Self>) {
        self.prefs.terminal_font_size = size;
        let _ = save_prefs(&self.lite_dir, &self.prefs);
        cx.emit(TerminalFontSizeEvent(size));
        self.status = format!("终端字号已设为 {}（新开终端 Tab 生效）", size);
        cx.notify();
    }

    pub fn save_ai_prefs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = &self.prompt_input { self.prefs.ai_system_prompt = i.read(cx).value().to_string(); }
        if let Some(i) = &self.temp_input { self.prefs.ai_temperature = i.read(cx).value().to_string(); }
        if let Some(i) = &self.tokens_input { self.prefs.ai_max_tokens = i.read(cx).value().to_string(); }
        match save_prefs(&self.lite_dir, &self.prefs) {
            Ok(_) => self.status = "AI 系统提示词与参数已保存（新发送消息生效）".to_string(),
            Err(e) => self.status = format!("保存偏好失败: {}", e),
        }
        let _ = window;
        cx.notify();
    }

    pub fn do_import(&mut self, cx: &mut Context<Self>) {
        self.confirm_import = false;
        let Some(prod_db) = resolve_production_db() else {
            self.status = "无法解析生产数据目录".to_string();
            cx.notify();
            return;
        };
        match copy_production_snapshot(&prod_db, &self.lite_dir) {
            Ok(msg) => self.status = msg,
            Err(e) => self.status = format!("导入失败: {}", e),
        }
        cx.notify();
    }
}

// CHUNK2

impl SettingsView {
    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = false;

        let lang_sel = if self.prefs.language == "en-US" { 1 } else { 0 };
        self.d_language = Dropdown::new(vec!["中文".to_string(), "English".to_string()], Some(lang_sel), window, cx);
        on_select_confirm(&self.d_language.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                let lang = if label == "English" { "en-US" } else { "zh-CN" };
                if v.prefs.language != lang {
                    v.prefs.language = lang.to_string();
                    let _ = save_prefs(&v.lite_dir, &v.prefs);
                    v.persist_setting("language", lang.to_string(), cx);
                    v.status = if lang == "en-US" {
                        "语言偏好已保存：English（当前原生界面以中文为主）".into()
                    } else {
                        "语言偏好已保存：中文".into()
                    };
                    cx.notify();
                }
            }
        });

        let rem_sel = if self.notification_custom {
            5
        } else {
            REMINDER_PRESETS.iter().position(|v| *v == self.reminder_time).unwrap_or(1)
        };
        self.d_reminder = Dropdown::new(
            REMINDER_LABELS.iter().map(|s| s.to_string()).collect(),
            Some(rem_sel),
            window,
            cx,
        );
        on_select_confirm(&self.d_reminder.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if label == "自定义" {
                    v.notification_custom = true;
                    let val = v.input_value(&v.custom_time_input, cx).trim().parse::<i64>().unwrap_or(15).max(1);
                    v.reminder_time = val;
                } else if let Some(idx) = REMINDER_LABELS.iter().position(|l| *l == label.as_str()) {
                    if idx < REMINDER_PRESETS.len() {
                        v.notification_custom = false;
                        v.reminder_time = REMINDER_PRESETS[idx];
                        v.set_input(&v.custom_time_input, &REMINDER_PRESETS[idx].to_string(), cx);
                    }
                }
                v.save_notification(cx);
                cx.notify();
            }
        });

        let freq_sel = if self.auto_backup_freq == "weekly" { 1 } else { 0 };
        self.d_auto_freq = Dropdown::new(vec!["每天".to_string(), "每周".to_string()], Some(freq_sel), window, cx);
        on_select_confirm(&self.d_auto_freq.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.auto_backup_freq = if label == "每周" { "weekly".into() } else { "daily".into() };
                v.save_auto_backup(cx);
                cx.notify();
            }
        });

        let import_sel = if self.backup_import_mode == "merge" { 1 } else { 0 };
        self.d_import_mode = Dropdown::new(
            vec!["覆盖导入 (replace)".to_string(), "合并导入 (merge)".to_string()],
            Some(import_sel),
            window,
            cx,
        );
        on_select_confirm(&self.d_import_mode.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.backup_import_mode = if label.contains("merge") { "merge".into() } else { "replace".into() };
                cx.notify();
            }
        });

        let proto_sel = if self.ai_form_protocol == "anthropic" { 1 } else { 0 };
        self.d_ai_protocol = Dropdown::new(
            vec!["OpenAI 兼容（/chat/completions）".to_string(), "Anthropic（/v1/messages）".to_string()],
            Some(proto_sel),
            window,
            cx,
        );
        on_select_confirm(&self.d_ai_protocol.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.ai_form_protocol = if label.starts_with("Anthropic") { "anthropic".into() } else { "openai".into() };
                cx.notify();
            }
        });

        self.ai_model_keys.clear();
        let mut model_opts = vec!["请选择要使用的模型".to_string()];
        let mut selected = None;
        for p in &self.ai_providers {
            let pid = p["id"].as_str().unwrap_or("").to_string();
            let pname = p["name"].as_str().unwrap_or("").to_string();
            if let Some(models) = p["models"].as_array() {
                for m in models {
                    let mid = m["id"].as_str().unwrap_or("").to_string();
                    if mid.is_empty() { continue; }
                    let label = m["label"].as_str().unwrap_or(&mid);
                    let cw = m["contextWindow"].as_u64().unwrap_or(8192);
                    let opt = format!("{} · {}（{} 窗口）", pname, label, format_tokens(cw as u32));
                    if self.ai_active.as_ref().map(|(a, b)| a == &pid && b == &mid).unwrap_or(false) {
                        selected = Some(model_opts.len());
                    }
                    self.ai_model_keys.push((pid.clone(), mid));
                    model_opts.push(opt);
                }
            }
        }
        self.d_ai_active_model = Dropdown::new(model_opts, selected, window, cx);
        on_select_confirm(&self.d_ai_active_model.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                if label == "请选择要使用的模型" { return; }
                // 与当前下拉选项顺序一一对应（跳过占位项）
                if let Some(idx) = v.d_ai_active_model.options.iter().position(|o| o == &label) {
                    if idx > 0 {
                        if let Some((pid, mid)) = v.ai_model_keys.get(idx - 1).cloned() {
                            v.set_active_ai_model(pid, mid, cx);
                        }
                    }
                }
            }
        });
    }

    fn reload_notifications(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let base = core.get_notification_settings().await?;
                let ext_raw = core.get_setting("notification_settings").await?;
                let ext: Value = ext_raw
                    .as_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or_else(|| json!({}));
                let mut obj = serde_json::Map::new();
                if let Some(o) = base.as_object() {
                    for (k, v) in o { obj.insert(k.clone(), v.clone()); }
                }
                if let Some(o) = ext.as_object() {
                    for (k, v) in o { obj.insert(k.clone(), v.clone()); }
                }
                Ok(Value::Object(obj))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Ok(v) = res {
                        let reminder = v["reminderTime"].as_i64().unwrap_or(15).max(1);
                        this.reminder_time = reminder;
                        this.notification_custom = !REMINDER_PRESETS.contains(&reminder);
                        this.quiet_enabled = v["quietHoursEnabled"].as_bool().unwrap_or(false);
                        this.daily_enabled = v["dailySummaryEnabled"].as_bool().unwrap_or(false);
                        this.mute_completed = v["muteCompleted"].as_bool().unwrap_or(false);
                        let qs = v["quietHoursStart"].as_str().unwrap_or("22:00").to_string();
                        let qe = v["quietHoursEnd"].as_str().unwrap_or("08:00").to_string();
                        let dst = v["dailySummaryTime"].as_str().unwrap_or("21:00").to_string();
                        let custom = if this.notification_custom { reminder } else { 15 };
                        this.set_input(&this.custom_time_input, &custom.to_string(), cx);
                        this.set_input(&this.quiet_start_input, &qs, cx);
                        this.set_input(&this.quiet_end_input, &qe, cx);
                        this.set_input(&this.daily_time_input, &dst, cx);
                        this.notification_loaded = true;
                        this.needs_dropdown_sync = true;
                    } else if let Err(e) = res {
                        this.status = format!("读取通知设置失败: {}", e);
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn save_notification(&mut self, cx: &mut Context<Self>) {
        let custom_val = self.input_value(&self.custom_time_input, cx).trim().parse::<i64>().unwrap_or(15).max(1);
        let reminder = if self.notification_custom { custom_val } else { self.reminder_time };
        self.reminder_time = reminder;
        let quiet_start = {
            let v = self.input_value(&self.quiet_start_input, cx).trim().to_string();
            if v.is_empty() { "22:00".into() } else { v }
        };
        let quiet_end = {
            let v = self.input_value(&self.quiet_end_input, cx).trim().to_string();
            if v.is_empty() { "08:00".into() } else { v }
        };
        let daily_time = {
            let v = self.input_value(&self.daily_time_input, cx).trim().to_string();
            if v.is_empty() { "21:00".into() } else { v }
        };
        let payload = json!({
            "reminderTime": reminder,
            "quietHoursEnabled": self.quiet_enabled,
            "quietHoursStart": quiet_start,
            "quietHoursEnd": quiet_end,
            "dailySummaryEnabled": self.daily_enabled,
            "dailySummaryTime": daily_time,
            "muteCompleted": self.mute_completed,
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.set_notification_settings(json!({ "reminderTime": reminder })).await?;
                core.set_setting("notification_settings", &payload.to_string()).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "通知设置已保存".into(),
                        Err(e) => format!("保存通知设置失败: {}", e),
                    };
                    cx.notify();
                });
            },
        );
    }

    pub fn test_notification(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |_core| async move {
                match std::process::Command::new("notify-send")
                    .arg("SuperTool Lite")
                    .arg("测试通知已发送！")
                    .status()
                {
                    Ok(st) if st.success() => Ok((true, "测试通知已发送！".to_string())),
                    Ok(_) => Ok((false, "通知不支持或发送失败".to_string())),
                    Err(_) => Ok((false, "通知不支持或发送失败（未找到系统通知工具）".to_string())),
                }
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.notification_test_result = Some(match res {
                        Ok(v) => v,
                        Err(e) => (false, format!("测试通知失败: {}", e)),
                    });
                    cx.notify();
                });
            },
        );
    }

    fn reload_shortcuts(&mut self, cx: &mut Context<Self>) {
        let items = default_shortcuts();
        let keys: Vec<&'static str> = items.iter().map(|i| i.key).collect();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let mut vals: Vec<(String, String)> = Vec::new();
                for key in keys {
                    let k = format!("shortcut_{}", key);
                    if let Ok(v) = core.get_setting(&k).await {
                        let s = v.as_str().unwrap_or("").trim().to_string();
                        if !s.is_empty() {
                            vals.push((key.to_string(), s));
                        }
                    }
                }
                Ok(vals)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Ok(vals) = res {
                        for (key, val) in vals {
                            if let Some(item) = this.shortcuts.iter_mut().find(|i| i.key == key) {
                                item.shortcut = val;
                            }
                        }
                    }
                    this.shortcuts_loaded = true;
                    cx.notify();
                });
            },
        );
    }

    fn start_edit_shortcut(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.shortcuts.iter().find(|i| i.key == key) {
            self.shortcut_editing = Some(key.to_string());
            self.shortcut_temp = item.shortcut.clone();
            window.focus(&self.shortcut_focus, cx);
            cx.notify();
        }
    }

    fn cancel_shortcut_edit(&mut self, cx: &mut Context<Self>) {
        self.shortcut_editing = None;
        self.shortcut_temp.clear();
        cx.notify();
    }

    fn handle_shortcut_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        let Some(editing) = self.shortcut_editing.clone() else { return; };
        if ks.key.eq_ignore_ascii_case("escape") || ks.key.eq_ignore_ascii_case("esc") {
            self.cancel_shortcut_edit(cx);
            return;
        }
        let Some(combo) = format_keystroke(ks) else { return; };
        if let Some(conflict) = self
            .shortcuts
            .iter()
            .find(|i| i.key != editing && i.shortcut == combo)
            .map(|i| (i.key.to_string(), i.label.to_string()))
        {
            self.shortcut_editing = None;
            self.shortcut_temp.clear();
            self.shortcut_conflict = Some((editing, combo, conflict.0, conflict.1));
            cx.notify();
            return;
        }
        self.apply_shortcut(&editing, &combo, cx);
        self.shortcut_editing = None;
        self.shortcut_temp.clear();
        cx.notify();
    }

    fn apply_shortcut(&mut self, key: &str, combo: &str, cx: &mut Context<Self>) {
        if let Some(item) = self.shortcuts.iter_mut().find(|i| i.key == key) {
            item.shortcut = combo.to_string();
        }
        let label = self.shortcuts.iter().find(|i| i.key == key).map(|i| i.label).unwrap_or("");
        self.shortcut_status = format!("已保存：{} → {}", label, combo);
        self.status = self.shortcut_status.clone();
        let setting_key = format!("shortcut_{}", key);
        let combo_val = combo.to_string();
        let all_json = shortcuts_json(&self.shortcuts);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                core.set_setting(&setting_key, &combo_val).await?;
                core.set_setting("shortcuts", &all_json).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = res {
                        this.shortcut_status = format!("保存失败: {}", e);
                        this.status = this.shortcut_status.clone();
                        cx.notify();
                    }
                });
            },
        );
    }

    fn reset_shortcut(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(item) = self.shortcuts.iter().find(|i| i.key == key) {
            let def = item.default_shortcut.to_string();
            self.apply_shortcut(key, &def, cx);
        }
    }

    fn reset_all_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcut_reset_confirm = false;
        for item in self.shortcuts.iter_mut() {
            item.shortcut = item.default_shortcut.to_string();
        }
        let all_json = shortcuts_json(&self.shortcuts);
        let pairs: Vec<(String, String)> = self
            .shortcuts
            .iter()
            .map(|i| (format!("shortcut_{}", i.key), i.shortcut.clone()))
            .collect();
        self.shortcut_status = "已恢复所有默认快捷键".into();
        self.status = self.shortcut_status.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                for (k, v) in pairs {
                    core.set_setting(&k, &v).await?;
                }
                core.set_setting("shortcuts", &all_json).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = res {
                        this.shortcut_status = format!("恢复失败: {}", e);
                    }
                    cx.notify();
                });
            },
        );
    }

    fn resolve_shortcut_conflict(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some((edit_key, combo, conflict_key, conflict_label)) = self.shortcut_conflict.take() else { return; };
        if accept {
            if let Some(item) = self.shortcuts.iter_mut().find(|i| i.key == conflict_key) {
                item.shortcut.clear();
            }
            let clear_key = format!("shortcut_{}", conflict_key);
            self.persist_setting(&clear_key, String::new(), cx);
            self.apply_shortcut(&edit_key, &combo, cx);
            self.shortcut_status = format!("已覆盖「{}」的快捷键 → {}", conflict_label, combo);
            self.status = self.shortcut_status.clone();
        }
        cx.notify();
    }
}

pub fn format_keystroke(ks: &Keystroke) -> Option<String> {
    let key = ks.key.to_ascii_lowercase();
    if matches!(
        key.as_str(),
        "shift" | "control" | "ctrl" | "alt" | "option" | "cmd" | "super" | "platform" | "fn" | "function" | "capslock"
    ) {
        return None;
    }
    if key == "escape" || key == "esc" {
        return Some("Esc".into());
    }
    let mut parts: Vec<String> = Vec::new();
    if ks.modifiers.control || ks.modifiers.platform {
        parts.push("CmdOrCtrl".into());
    }
    if ks.modifiers.shift {
        parts.push("Shift".into());
    }
    if ks.modifiers.alt {
        parts.push("Alt".into());
    }
    let label = match key.as_str() {
        "space" => "Space".to_string(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "tab" => "Tab".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "enter" | "return" => "Enter".into(),
        "comma" => ",".into(),
        "period" => ".".into(),
        "slash" => "/".into(),
        "minus" => "-".into(),
        "equal" => "=".into(),
        "backquote" | "grave" => "`".into(),
        "bracketleft" => "[".into(),
        "bracketright" => "]".into(),
        "semicolon" => ";".into(),
        "quote" => "'".into(),
        "backslash" => "\\".into(),
        other => {
            if other.chars().count() == 1 {
                other.to_ascii_uppercase()
            } else {
                other.to_string()
            }
        }
    };
    parts.push(label);
    Some(parts.join("+"))
}

fn shortcuts_json(items: &[ShortcutItem]) -> String {
    let mut map = serde_json::Map::new();
    for item in items {
        map.insert(item.key.to_string(), Value::String(item.shortcut.clone()));
    }
    Value::Object(map).to_string()
}

pub fn format_reminder_time(minutes: i64) -> String {
    let m = minutes.max(1);
    if m >= 1440 {
        let d = m / 1440;
        let rem = m % 1440;
        if rem == 0 { format!("{}天", d) } else { format!("{}天{}小时", d, rem / 60) }
    } else if m >= 60 {
        let h = m / 60;
        let rem = m % 60;
        if rem == 0 { format!("{}小时", h) } else { format!("{}小时{}分钟", h, rem) }
    } else {
        format!("{}分钟", m)
    }
}

fn format_tokens(n: u32) -> String {
    if n >= 1_048_576 {
        format!("{:.1}M", n as f64 / 1_048_576.0)
    } else if n >= 1024 {
        format!("{}K", (n as f64 / 1024.0).round() as u64)
    } else {
        n.to_string()
    }
}

// ============ 助手技能辅助（对齐 AssistantSkillsSettings.vue 的 splitList / joinList） ============

/// 逗号分隔文本 → 列表（同时识别中文逗号，trim 并过滤空项）。
fn skill_split_list(text: &str) -> Vec<String> {
    text.split(|c| c == ',' || c == '，')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

/// 技能字段（库内存 JSON 数组字符串，偶尔为 JSON 数组）→ 逗号分隔展示文本。
fn skill_join_list(raw: &Value) -> String {
    let arr: Vec<String> = match raw {
        Value::String(s) => serde_json::from_str::<Value>(s)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_else(|| {
                let t = s.trim();
                if t.is_empty() { Vec::new() } else { vec![t.to_string()] }
            }),
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    arr.join(", ")
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// 列表行描述：优先 description，空则退回 prompt；折叠空白并截断，避免长提示词撑破行。
fn skill_summary(description: &str, prompt: &str, max: usize) -> String {
    let base = if description.trim().is_empty() { prompt.trim() } else { description.trim() };
    let collapsed = base.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max)
}

// CHUNK3

enum DiskScanEvent {
    Progress { files: usize, dir: String },
    Done { files: usize, items: Vec<CleanItem> },
}

impl SettingsView {
    fn reload_ai(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let providers = core.list_ai_providers().await.unwrap_or_else(|_| json!([]));
                let active = core.get_active_ai_model().await.unwrap_or(Value::Null);
                Ok(json!({ "providers": providers, "active": active }))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.ai_providers = v["providers"].as_array().cloned().unwrap_or_default();
                            this.ai_active = if v["active"].is_null() {
                                None
                            } else {
                                let pid = v["active"]["providerId"].as_str().unwrap_or("").to_string();
                                let mid = v["active"]["modelId"].as_str().unwrap_or("").to_string();
                                if pid.is_empty() || mid.is_empty() { None } else { Some((pid, mid)) }
                            };
                            this.ai_loaded = true;
                            this.needs_dropdown_sync = true;
                        }
                        Err(e) => this.ai_status = format!("读取模型配置失败：{}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    // ============ 助手技能（core assistant_skills_ops 真实读写） ============

    fn reload_skills(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move { core.assistant_list_skills().await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.skills = v.as_array().cloned().unwrap_or_default();
                            this.skills_loaded = true;
                        }
                        Err(e) => {
                            this.skills_loaded = true;
                            this.skill_status = format!("读取技能失败：{}", e);
                            this.status = this.skill_status.clone();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn open_skill_form(&mut self, skill: Option<Value>, cx: &mut Context<Self>) {
        self.skill_status.clear();
        let is_edit = skill.is_some();
        let s = skill.unwrap_or_else(|| json!({}));
        self.skill_form_id = if is_edit {
            s["id"].as_str().unwrap_or("").to_string()
        } else {
            String::new()
        };
        self.skill_form_builtin = if is_edit { s["builtin"].as_bool().unwrap_or(false) } else { false };
        self.skill_form_sort_order = s["sortOrder"].as_i64().unwrap_or(500);
        self.skill_form_enabled = if is_edit { s["enabled"].as_bool().unwrap_or(true) } else { true };
        let name = if is_edit { s["name"].as_str().unwrap_or("").to_string() } else { String::new() };
        let id_input = if is_edit { s["id"].as_str().unwrap_or("").to_string() } else { String::new() };
        let desc = if is_edit { s["description"].as_str().unwrap_or("").to_string() } else { String::new() };
        let kw = if is_edit { skill_join_list(&s["keywords"]) } else { String::new() };
        let tools = if is_edit { skill_join_list(&s["tools"]) } else { String::new() };
        let guides = if is_edit { skill_join_list(&s["guideIds"]) } else { String::new() };
        let prompt = if is_edit { s["prompt"].as_str().unwrap_or("").to_string() } else { String::new() };
        // 全字段重置回填，避免上一次编辑的内容串到新建/另一条技能
        self.set_input(&self.skill_form_name, &name, cx);
        self.set_input(&self.skill_form_id_input, &id_input, cx);
        self.set_input(&self.skill_form_desc, &desc, cx);
        self.set_input(&self.skill_form_keywords, &kw, cx);
        self.set_textarea(&self.skill_form_prompt, &prompt, cx);
        self.set_input(&self.skill_form_tools, &tools, cx);
        self.set_input(&self.skill_form_guides, &guides, cx);
        self.skill_form_open = true;
        cx.notify();
    }

    fn close_skill_form(&mut self, cx: &mut Context<Self>) {
        self.skill_form_open = false;
        self.skill_status.clear();
        cx.notify();
    }

    fn save_skill_form(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.skill_form_name, cx).trim().to_string();
        let prompt = self.skill_form_prompt.read(cx).value().to_string();
        if name.is_empty() {
            self.skill_status = "名称不能为空".into();
            cx.notify();
            return;
        }
        if prompt.trim().is_empty() {
            self.skill_status = "提示词全文不能为空".into();
            cx.notify();
            return;
        }
        let id = self.input_value(&self.skill_form_id_input, cx).trim().to_string();
        let description = self.input_value(&self.skill_form_desc, cx).trim().to_string();
        let keywords = skill_split_list(&self.input_value(&self.skill_form_keywords, cx));
        let tools: Vec<String> = skill_split_list(&self.input_value(&self.skill_form_tools, cx))
            .into_iter()
            .map(|t| t.to_lowercase())
            .collect();
        let guide_ids = skill_split_list(&self.input_value(&self.skill_form_guides, cx));
        let payload = json!({
            "id": id,
            "name": name,
            "description": description,
            "keywords": serde_json::to_string(&keywords).unwrap_or_else(|_| "[]".to_string()),
            "tools": serde_json::to_string(&tools).unwrap_or_else(|_| "[]".to_string()),
            "guideIds": serde_json::to_string(&guide_ids).unwrap_or_else(|_| "[]".to_string()),
            "prompt": prompt,
            "enabled": self.skill_form_enabled,
            "sortOrder": self.skill_form_sort_order,
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.assistant_save_skill(payload).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.skill_form_open = false;
                            this.skill_status.clear();
                            this.status = "技能已保存".into();
                            this.reload_skills(cx);
                        }
                        Err(e) => this.skill_status = e,
                    }
                    cx.notify();
                });
            },
        );
    }

    /// 启停必须走独立命令 assistant_set_skill_enabled：不得调用 save_skill，
    /// 否则内置技能会被清零 builtinVersion 标记为「用户已改动」，阻断后续文案升级。
    fn toggle_skill(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.assistant_set_skill_enabled(&id, enabled).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.status = if enabled { "技能已启用".into() } else { "技能已停用".into() };
                        }
                        Err(e) => this.status = format!("操作失败：{}", e),
                    }
                    this.reload_skills(cx);
                    cx.notify();
                });
            },
        );
    }

    fn ask_delete_skill(&mut self, id: String, name: String, builtin: bool, cx: &mut Context<Self>) {
        self.skill_delete_confirm = Some((id, name, builtin));
        cx.notify();
    }

    fn confirm_delete_skill(&mut self, cx: &mut Context<Self>) {
        let Some((id, _, _)) = self.skill_delete_confirm.take() else { return; };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.assistant_delete_skill(&id).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => this.status = "已删除".into(),
                        Err(e) => this.status = format!("删除失败：{}", e),
                    }
                    this.reload_skills(cx);
                    cx.notify();
                });
            },
        );
    }

    fn ask_reset_builtin_skills(&mut self, cx: &mut Context<Self>) {
        self.skill_reset_confirm = true;
        cx.notify();
    }

    fn confirm_reset_builtin_skills(&mut self, cx: &mut Context<Self>) {
        self.skill_reset_confirm = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.assistant_reset_builtin_skills().await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.skills = v.as_array().cloned().unwrap_or_default();
                            this.skills_loaded = true;
                            this.status = "已恢复默认技能（仅重置内置技能，用户自建技能不受影响）".into();
                        }
                        Err(e) => this.status = format!("恢复失败：{}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn open_ai_form(&mut self, provider: Option<Value>, cx: &mut Context<Self>) {
        self.ai_status.clear();
        let is_edit = provider.is_some();
        let p = provider.unwrap_or_else(|| json!({}));
        self.ai_form_id = p["id"].as_str().unwrap_or("").to_string();
        self.ai_form_protocol = p["protocol"].as_str().unwrap_or("openai").to_string();
        self.ai_form_mask = p["apiKeyMasked"].as_str().unwrap_or("").to_string();
        self.ai_form_clear_key = false;
        self.ai_form_enabled = p["enabled"].as_bool().unwrap_or(true);
        let name = p["name"].as_str().unwrap_or("").to_string();
        let base_url = p["baseUrl"].as_str().unwrap_or("https://").to_string();
        self.set_input(&self.ai_form_name, &name, cx);
        self.set_input(&self.ai_form_base_url, &base_url, cx);
        self.set_input(&self.ai_form_api_key, "", cx);
        let models = p["models"].as_array().cloned().unwrap_or_default();
        self.ai_form_model_count = if is_edit { models.len().clamp(1, AI_MAX_MODEL_ROWS) } else { 1 };
        for i in 0..AI_MAX_MODEL_ROWS {
            if let Some(m) = models.get(i) {
                let mid = m["id"].as_str().unwrap_or("");
                let label = m["label"].as_str().unwrap_or("");
                let cw = m["contextWindow"].as_u64().unwrap_or(131_072).to_string();
                let out = m["maxOutputTokens"].as_u64().unwrap_or(8_192).to_string();
                self.ai_form_vision[i] = m["vision"].as_bool().unwrap_or(false);
                self.set_input(&self.ai_form_models[i].id, mid, cx);
                self.set_input(&self.ai_form_models[i].label, label, cx);
                self.set_input(&self.ai_form_models[i].ctx, &cw, cx);
                self.set_input(&self.ai_form_models[i].out, &out, cx);
            } else {
                self.ai_form_vision[i] = false;
                self.set_input(&self.ai_form_models[i].id, "", cx);
                self.set_input(&self.ai_form_models[i].label, "", cx);
                self.set_input(&self.ai_form_models[i].ctx, if i == 0 && !is_edit { "131072" } else { "" }, cx);
                self.set_input(&self.ai_form_models[i].out, if i == 0 && !is_edit { "8192" } else { "" }, cx);
            }
        }
        self.ai_form_open = true;
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn add_ai_model_row(&mut self, cx: &mut Context<Self>) {
        if self.ai_form_model_count < AI_MAX_MODEL_ROWS {
            let i = self.ai_form_model_count;
            self.ai_form_vision[i] = false;
            self.set_input(&self.ai_form_models[i].id, "", cx);
            self.set_input(&self.ai_form_models[i].label, "", cx);
            self.set_input(&self.ai_form_models[i].ctx, "131072", cx);
            self.set_input(&self.ai_form_models[i].out, "8192", cx);
            self.ai_form_model_count += 1;
            cx.notify();
        }
    }

    fn remove_ai_model_row(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.ai_form_model_count <= 1 { return; }
        let mut rows: Vec<(String, String, String, String, bool)> = Vec::new();
        for i in 0..self.ai_form_model_count {
            rows.push((
                self.input_value(&self.ai_form_models[i].id, cx),
                self.input_value(&self.ai_form_models[i].label, cx),
                self.input_value(&self.ai_form_models[i].ctx, cx),
                self.input_value(&self.ai_form_models[i].out, cx),
                self.ai_form_vision[i],
            ));
        }
        if idx < rows.len() {
            rows.remove(idx);
        }
        self.ai_form_model_count = rows.len().max(1);
        for i in 0..self.ai_form_model_count {
            let (id, label, ctxv, out, vision) = rows.get(i).cloned().unwrap_or_default();
            self.ai_form_vision[i] = vision;
            self.set_input(&self.ai_form_models[i].id, &id, cx);
            self.set_input(&self.ai_form_models[i].label, &label, cx);
            self.set_input(&self.ai_form_models[i].ctx, &ctxv, cx);
            self.set_input(&self.ai_form_models[i].out, &out, cx);
        }
        cx.notify();
    }

    fn save_ai_form(&mut self, cx: &mut Context<Self>) {
        let name = self.input_value(&self.ai_form_name, cx).trim().to_string();
        let base_url = self.input_value(&self.ai_form_base_url, cx).trim().to_string();
        if name.is_empty() {
            self.ai_status = "提供商名称不能为空".into();
            cx.notify();
            return;
        }
        if base_url.is_empty() {
            self.ai_status = "接口地址不能为空".into();
            cx.notify();
            return;
        }
        let mut models: Vec<Value> = Vec::new();
        for i in 0..self.ai_form_model_count {
            let id = self.input_value(&self.ai_form_models[i].id, cx).trim().to_string();
            if id.is_empty() { continue; }
            let label = self.input_value(&self.ai_form_models[i].label, cx).trim().to_string();
            let ctx = self.input_value(&self.ai_form_models[i].ctx, cx).trim().parse::<u32>().unwrap_or(131_072);
            let out = self.input_value(&self.ai_form_models[i].out, cx).trim().parse::<u32>().unwrap_or(8_192);
            models.push(json!({
                "id": id,
                "label": if label.is_empty() { id.clone() } else { label },
                "contextWindow": ctx,
                "maxOutputTokens": out,
                "vision": self.ai_form_vision.get(i).copied().unwrap_or(false),
            }));
        }
        if models.is_empty() {
            self.ai_status = "请至少填一个模型 ID".into();
            cx.notify();
            return;
        }
        let api_key = if self.ai_form_clear_key {
            "__clear__".to_string()
        } else {
            self.input_value(&self.ai_form_api_key, cx).trim().to_string()
        };
        let payload = json!({
            "id": self.ai_form_id,
            "name": name,
            "protocol": self.ai_form_protocol,
            "baseUrl": base_url,
            "apiKey": api_key,
            "models": models,
            "enabled": self.ai_form_enabled,
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.save_ai_provider(payload).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.ai_form_open = false;
                            this.ai_status.clear();
                            this.status = "AI 提供商已保存".into();
                            this.reload_ai(cx);
                        }
                        Err(e) => this.ai_status = format!("保存失败：{}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn delete_ai_provider(&mut self, id: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.delete_ai_provider(&id).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res { Ok(_) => "提供商已删除".into(), Err(e) => format!("删除失败：{}", e) };
                    this.reload_ai(cx);
                    cx.notify();
                });
            },
        );
    }

    fn set_active_ai_model(&mut self, provider_id: String, model_id: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let pid = provider_id.clone();
        let mid = model_id.clone();
        bridge.request(
            cx,
            move |core| async move { core.set_active_ai_model(&pid, &mid).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.ai_active = Some((provider_id.clone(), model_id.clone()));
                            this.status = format!("已切换当前模型：{} / {}", provider_id, model_id);
                            this.needs_dropdown_sync = true;
                        }
                        Err(e) => this.status = format!("切换失败：{}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn test_ai_model(&mut self, provider_id: String, model_id: String, cx: &mut Context<Self>) {
        let key = format!("{}::{}", provider_id, model_id);
        self.ai_testing = Some(key.clone());
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let pid = provider_id.clone();
        let mid = model_id.clone();
        bridge.request(
            cx,
            move |core| async move {
                supertool_core::logic::assistant_model_ops::test_ai_model(&core, &pid, &mid).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let result = match res {
                        Ok(v) => {
                            if v["ok"].as_bool().unwrap_or(false) {
                                (true, format!("可用 · {}ms · 回复「{}」", v["latencyMs"].as_u64().unwrap_or(0), v["reply"].as_str().unwrap_or("")))
                            } else {
                                (false, v["error"].as_str().unwrap_or("测试失败").to_string())
                            }
                        }
                        Err(e) => (false, e),
                    };
                    this.ai_testing = None;
                    this.ai_test_results.insert(key, result);
                    cx.notify();
                });
            },
        );
    }

    fn reload_data(&mut self, cx: &mut Context<Self>) {
        self.disk_whitelist = load_clean_dirs(&self.lite_dir);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let dir = self.lite_dir.clone();
        bridge.request(
            cx,
            move |core| async move {
                let key = supertool_core::encryption::get_custom_key().await;
                let mut settings = serde_json::Map::new();
                for k in ["auto_backup_enabled", "auto_backup_frequency", "auto_backup_time", "auto_backup_path"] {
                    let v = core.get_setting(k).await.unwrap_or(Value::Null);
                    settings.insert(k.to_string(), v);
                }
                let audit = core.list_audit_with_source(None, None, None, 20, 0).unwrap_or_else(|_| json!({"entries": []}));
                let reachable = std::net::TcpStream::connect_timeout(
                    &"127.0.0.1:14200".parse().unwrap(),
                    std::time::Duration::from_millis(120),
                ).is_ok();
                let _ = &dir;
                Ok(json!({
                    "key": key,
                    "settings": Value::Object(settings),
                    "audit": audit,
                    "reachable": reachable,
                }))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.encryption_key = v["key"].as_str().map(|s| s.to_string());
                            if this.encryption_key.is_some() {
                                this.encryption_status = "已读取自定义加密密钥".into();
                            }
                            let g = |k: &str| -> String {
                                let raw = &v["settings"][k];
                                raw.as_str().map(|s| s.to_string()).unwrap_or_else(|| {
                                    if raw.is_boolean() || raw.is_number() { raw.to_string() } else { String::new() }
                                })
                            };
                            let enabled = matches!(g("auto_backup_enabled").as_str(), "true" | "1" | "yes");
                            this.auto_backup_enabled = enabled;
                            this.auto_backup_freq = if g("auto_backup_frequency") == "weekly" { "weekly".into() } else { "daily".into() };
                            let time = {
                                let s = g("auto_backup_time");
                                if s.trim().is_empty() { "03:00".into() } else { s }
                            };
                            let path = {
                                let s = g("auto_backup_path");
                                if s.trim().is_empty() { this.lite_dir.to_string_lossy().to_string() } else { s }
                            };
                            this.set_input(&this.auto_backup_time, &time, cx);
                            this.set_input(&this.auto_backup_path, &path, cx);
                            let arr = v["audit"].get("entries").and_then(Value::as_array).cloned()
                                .or_else(|| v["audit"].as_array().cloned())
                                .unwrap_or_default();
                            this.audit_rows = arr.iter().map(AuditRow::from_value).collect();
                            this.audit_status = format!("审计记录 {} 条（已脱敏）", this.audit_rows.len());
                            this.audit_loaded = true;
                            this.remote_reachable = v["reachable"].as_bool().unwrap_or(false);
                            this.remote_probe_checked = true;
                            this.remote_probe_status = if this.remote_reachable {
                                "检测到本机 Web 服务（端口 14200）".into()
                            } else {
                                "无法连接后端服务，状态未知。请确认 SuperTool 服务正在运行（本机 Web 服务端口 14200）。".into()
                            };
                            this.needs_dropdown_sync = true;
                        }
                        Err(e) => {
                            this.audit_status = format!("读取维护数据失败: {}", e);
                            this.remote_probe_checked = true;
                            this.remote_probe_status = format!("无法连接后端服务，状态未知（{}）", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn save_auto_backup(&mut self, cx: &mut Context<Self>) {
        let path = self.input_value(&self.auto_backup_path, cx).trim().to_string();
        self.save_auto_backup_with_path(path, cx);
    }

    fn save_auto_backup_with_path(&mut self, path: String, cx: &mut Context<Self>) {
        let time = self.input_value(&self.auto_backup_time, cx).trim().to_string();
        let path = path.trim().to_string();
        let enabled = if self.auto_backup_enabled { "true" } else { "false" }.to_string();
        let freq = self.auto_backup_freq.clone();
        let time = if time.is_empty() { "03:00".into() } else { time };
        let path = if path.is_empty() { self.lite_dir.to_string_lossy().to_string() } else { path };
        self.persist_setting("auto_backup_enabled", enabled, cx);
        self.persist_setting("auto_backup_frequency", freq, cx);
        self.persist_setting("auto_backup_time", time, cx);
        self.persist_setting("auto_backup_path", path, cx);
        self.status = "自动备份设置已保存（Lite 不启动定时守护）".into();
        cx.notify();
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let dir = self.lite_dir.join("exports");
        self.backup_export_status = "正在导出完整备份…".into();
        cx.notify();
        bridge.request(
            cx,
            move |core| async move {
                let _ = std::fs::create_dir_all(&dir);
                let out = dir.join(format!("lite-backup-{}.stbackup", chrono::Local::now().format("%Y%m%d-%H%M%S")));
                let res = supertool_core::commands_data_backup::export_all_data_core(&core, out.to_str().unwrap_or("")).await?;
                Ok(res["path"].as_str().unwrap_or("").to_string())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.backup_export_status = match res {
                        Ok(path) => format!("导出完成：{}", path),
                        Err(e) => format!("导出失败: {}", e),
                    };
                    this.status = this.backup_export_status.clone();
                    cx.notify();
                });
            },
        );
    }

    fn import_backup(&mut self, cx: &mut Context<Self>) {
        let path = self.input_value(&self.backup_import_path, cx).trim().to_string();
        if path.is_empty() {
            self.backup_export_status = "请填写备份文件路径".into();
            cx.notify();
            return;
        }
        let mode = self.backup_import_mode.clone();
        let dir = self.lite_dir.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if !std::path::Path::new(&path).is_file() {
                    return Err(format!("备份文件不存在: {}", path));
                }
                let zip = std::fs::read(&path).map_err(|e| format!("读取备份失败: {}", e))?;
                let (json_str, receipts) = supertool_core::logic::backup::read_backup_zip(&zip)?;
                let data: Value = serde_json::from_str(&json_str).map_err(|e| format!("解析备份失败: {}", e))?;
                let receipt_dir = dir.join("accounting-receipts");
                for (name, content) in receipts {
                    if let Some(fname) = std::path::Path::new(&name).file_name() {
                        let _ = std::fs::create_dir_all(&receipt_dir);
                        let _ = std::fs::write(receipt_dir.join(fname), content);
                    }
                }
                let (imported, skipped, errors, rewritten) = core.import_all_tables(data, &mode).await?;
                Ok(json!({"imported": imported, "skipped": skipped, "errors": errors.len(), "rewritten": rewritten}))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            this.backup_import_open = false;
                            this.backup_export_status = format!(
                                "导入完成：导入 {} 项，跳过 {} 项，错误 {} 条，路径改写 {} 条",
                                v["imported"], v["skipped"], v["errors"], v["rewritten"]
                            );
                        }
                        Err(e) => this.backup_export_status = format!("导入失败: {}", e),
                    }
                    this.status = this.backup_export_status.clone();
                    cx.notify();
                });
            },
        );
    }

    fn start_disk_scan(&mut self, cx: &mut Context<Self>) {
        let path = self.input_value(&self.disk_path_input, cx).trim().to_string();
        let whitelist = self.disk_whitelist.clone();
        let dir = match validate_scan_path(&path, &whitelist) {
            Ok(p) => p,
            Err(e) => {
                self.disk_status = e;
                cx.notify();
                return;
            }
        };
        self.disk_scanning = true;
        self.disk_scanned_files = 0;
        self.disk_current_dir = dir.clone();
        self.disk_items.clear();
        self.disk_confirm_delete = false;
        self.disk_non_tmp_step = false;
        self.disk_status = format!("正在异步扫描 {} …", dir);
        cx.notify();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DiskScanEvent>();
        let handle = cx.entity().clone();
        self.bridge.tokio_handle().spawn(async move {
            let root = PathBuf::from(&dir);
            let mut files = 0usize;
            let mut items: Vec<CleanItem> = Vec::new();
            fn walk(
                path: &std::path::Path,
                root: &std::path::Path,
                files: &mut usize,
                items: &mut Vec<CleanItem>,
                tx: &tokio::sync::mpsc::UnboundedSender<DiskScanEvent>,
            ) {
                let Ok(rd) = std::fs::read_dir(path) else { return; };
                let mut total = 0u64;
                let mut count = 0usize;
                for entry in rd.flatten() {
                    let p = entry.path();
                    let Ok(meta) = entry.metadata() else { continue; };
                    let _ = tx.send(DiskScanEvent::Progress { files: *files, dir: p.to_string_lossy().to_string() });
                    if meta.is_dir() {
                        walk(&p, root, files, items, tx);
                    } else {
                        *files += 1;
                        count += 1;
                        total += meta.len();
                        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        let risk = classify_risk(p.to_string_lossy().strip_prefix("/tmp/").unwrap_or(""));
                        items.push(CleanItem {
                            path: p.to_string_lossy().to_string(),
                            name,
                            size: meta.len(),
                            files: 1,
                            risk,
                            checked: risk.default_checked(),
                        });
                    }
                }
                if path != root {
                    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().to_string();
                    let risk = classify_risk(&rel);
                    items.push(CleanItem {
                        path: path.to_string_lossy().to_string(),
                        name: rel,
                        size: total,
                        files: count,
                        risk,
                        checked: risk.default_checked(),
                    });
                }
                items.sort_by(|a, b| b.size.cmp(&a.size));
                if items.len() > 40 { items.truncate(40); }
            }
            walk(&root, &root, &mut files, &mut items, &tx);
            let _ = tx.send(DiskScanEvent::Done { files, items });
        });
        cx.spawn(async move |_this, app| {
            while let Some(ev) = rx.recv().await {
                app.update(|cx| {
                    handle.update(cx, |this, cx| {
                        match ev {
                            DiskScanEvent::Progress { files, dir } => {
                                this.disk_scanned_files = files;
                                this.disk_current_dir = dir;
                            }
                            DiskScanEvent::Done { files, items } => {
                                this.disk_scanned_files = files;
                                this.disk_items = items;
                                this.disk_scanning = false;
                                this.disk_status = format!("扫描完成：{} 个文件，{} 个排行项", files, this.disk_items.len());
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }).detach();
    }

    fn toggle_disk_item(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.disk_items.get_mut(idx) {
            item.checked = !item.checked;
        }
        cx.notify();
    }

    fn delete_disk_selected(&mut self, cx: &mut Context<Self>) {
        self.disk_confirm_delete = false;
        let root = self.input_value(&self.disk_path_input, cx).trim().to_string();
        let whitelist = self.disk_whitelist.clone();
        let targets: Vec<String> = self.disk_items.iter().filter(|i| i.checked).map(|i| i.path.clone()).collect();
        if targets.is_empty() {
            self.disk_status = "未勾选任何待清理项".into();
            cx.notify();
            return;
        }
        for p in &targets {
            if let Err(e) = validate_scan_path(p, &whitelist) {
                self.disk_status = format!("安全拦截：拒绝删除 {}（{}）", p, e);
                cx.notify();
                return;
            }
            if let Err(e) = canonical_delete_target(&root, p, &whitelist) {
                self.disk_status = format!("安全拦截：{}", e);
                cx.notify();
                return;
            }
        }
        if needs_non_tmp_second_confirm(&root) && !self.disk_non_tmp_step {
            self.disk_non_tmp_step = true;
            self.disk_confirm_delete = true;
            self.disk_status = format!("已列出 {} 项待删清单，请核对后再次点击「确认永久删除」完成二次确认", targets.len());
            cx.notify();
            return;
        }
        self.disk_non_tmp_step = false;
        let mut freed = 0u64;
        for p in &targets {
            let Ok(meta) = std::fs::symlink_metadata(p) else { continue; };
            let size = if meta.is_dir() {
                std::fs::read_dir(p).map(|rd| rd.count() as u64).unwrap_or(0)
            } else {
                meta.len()
            };
            let res = if meta.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            if res.is_ok() { freed += size; }
        }
        self.disk_status = format!("已清理 {} 项（释放约 {}）", targets.len(), format_bytes(freed));
        cx.notify();
    }

    fn reload_audit(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let v = core.list_audit_with_source(None, None, None, 20, 0)?;
                Ok(v)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => {
                            let arr = v.get("entries").and_then(Value::as_array).cloned()
                                .or_else(|| v.as_array().cloned())
                                .unwrap_or_default();
                            this.audit_rows = arr.iter().map(AuditRow::from_value).collect();
                            this.audit_status = format!("审计记录 {} 条（已脱敏）", this.audit_rows.len());
                        }
                        Err(e) => this.audit_status = format!("读取审计失败: {}", e),
                    }
                    this.audit_loaded = true;
                    cx.notify();
                });
            },
        );
    }

    fn export_audit_csv(&mut self, cx: &mut Context<Self>) {
        let dir = self.lite_dir.join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let path = dir.join(format!("audit-{}.csv", stamp));
        self.audit_status = match std::fs::write(&path, audit_to_csv(&self.audit_rows)) {
            Ok(_) => format!("已导出 {} 条脱敏审计记录到 {}", self.audit_rows.len(), path.display()),
            Err(e) => format!("导出失败: {}", e),
        };
        cx.notify();
    }

    fn probe_remote(&mut self, cx: &mut Context<Self>) {
        self.remote_probe_busy = true;
        self.remote_probe_status = "正在检测本机 Web 服务…".into();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |_core| async move {
                let ok = std::net::TcpStream::connect_timeout(
                    &"127.0.0.1:14200".parse().unwrap(),
                    std::time::Duration::from_millis(200),
                ).is_ok();
                Ok(ok)
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.remote_probe_busy = false;
                    this.remote_probe_checked = true;
                    match res {
                        Ok(true) => {
                            this.remote_reachable = true;
                            this.remote_probe_status = "检测到本机 Web 服务（端口 14200）；远程访问配对与隧道由原版 Web 界面管理。".into();
                        }
                        Ok(false) | Err(_) => {
                            this.remote_reachable = false;
                            this.remote_probe_status = "无法连接后端服务，状态未知。请确认 SuperTool 服务正在运行（本机 Web 服务端口 14200）。".into();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }
}

// CHUNK4

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_dropdown_sync {
            self.sync_dropdowns(window, cx);
        }
        let pending_pairs = self.pending_inputs.borrow_mut().split_off(0);
        for (input, value) in pending_pairs {
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        let pending_areas = self.pending_textareas.borrow_mut().split_off(0);
        for (area, value) in pending_areas {
            area.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        let this = cx.entity().clone();
        let status = self.status.clone();
        let tab = self.tab;
        let font_size = self.prefs.terminal_font_size;
        if !self.inputs_filled {
            self.inputs_filled = true;
            if let Some(i) = self.prompt_input.clone() {
                let v = self.prefs.ai_system_prompt.clone();
                i.update(cx, |s, cx| s.set_value(v, window, cx));
            }
            if let Some(i) = self.temp_input.clone() {
                let v = self.prefs.ai_temperature.clone();
                i.update(cx, |s, cx| s.set_value(v, window, cx));
            }
            if let Some(i) = self.tokens_input.clone() {
                let v = self.prefs.ai_max_tokens.clone();
                i.update(cx, |s, cx| s.set_value(v, window, cx));
            }
        }

        let header = super::ui_style::page_header(
            "settings-header",
            "偏好", "settings-eyebrow",
            "设置", "settings-title",
            "配置应用偏好", "settings-subtitle",
            None,
            None,
        );

        let tabs_bar = h_flex()
            .id("settings-tabs")
            .gap_1()
            .border_b_1()
            .border_color(border_c())
            .children(SettingsTab::ALL.into_iter().enumerate().map(|(i, t)| {
                let active = tab == t;
                let h = this.clone();
                h_flex()
                    .id(ElementId::Name(format!("settings-tab-{}", i).into()))
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_2()
                    .border_color(if active { primary_c() } else { border_c() })
                    .hover(|s| s.bg(tinted(primary_hex(), 0.06)))
                    .child(svg_icon(t.icon_svg(), 15., if active { primary_c() } else { muted_c() }))
                    .child(
                        Label::new(t.label())
                            .text_sm()
                            .text_color(if active { primary_c() } else { muted_c() })
                            .id(ElementId::Name(format!("settings-tab-label-{}", i).into())),
                    )
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |v, cx| v.set_tab(t, cx));
                    })
            }));

        let panel: gpui_kit::AnyElement = match tab {
            SettingsTab::General => self.render_general(&this, font_size, cx),
            SettingsTab::Notifications => self.render_notifications(&this, cx),
            SettingsTab::Shortcuts => self.render_shortcuts(&this, cx),
            SettingsTab::Ai => self.render_ai(&this, cx),
            SettingsTab::Data => self.render_data(&this, cx),
            SettingsTab::Remote => self.render_remote(&this, cx),
            SettingsTab::About => self.render_about(&this),
        };

        v_flex()
            .size_full()
            .relative()
            .bg(page_bg())
            .child(
                v_flex()
                    .id("settings-scroll")
                    .size_full()
                    .p_4()
                    .gap_3()
                    .overflow_y_scrollbar()
                    .child(header)
                    .child(tabs_bar)
                    .child(panel)
                    .child(Label::new(status).text_xs().text_color(muted_c()).id("settings-status")),
            )
            .children(self.render_modals(&this, cx))
    }
}

impl SettingsView {
    fn render_general(
        &self,
        this: &gpui_kit::Entity<Self>,
        font_size: f32,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let current_theme = self.prefs.theme.clone();
        v_flex()
            .id("settings-general")
            .gap_3()
            .child(
                card("settings-theme")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(svg_icon(ICON_SUN, 16., text_c()))
                            .child(
                                Label::new("主题")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("settings-theme-title"),
                            ),
                    )
                    .child(Label::new("当前主题").text_sm().text_color(muted_c()).id("settings-theme-current-label"))
                    .child(
                        h_flex()
                            .id("settings-theme-grid")
                            .gap_2()
                            .flex_wrap()
                            .children(super::ui_style::THEME_PRESETS.iter().enumerate().map(|(i, preset)| {
                                let id_str = preset.id;
                                let selected = current_theme == id_str;
                                h_flex()
                                    .id(ElementId::Name(format!("settings-theme-{}", id_str).into()))
                                    .w(px(228.))
                                    .gap_2()
                                    .items_center()
                                    .px_2()
                                    .py_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(if selected { primary_c() } else { border_c() })
                                    .bg(if selected { tinted(primary_hex(), 0.10) } else { super::ui_style::card_bg() })
                                    .hover(|s| s.border_color(tinted(primary_hex(), 0.5)))
                                    .on_click(cx.listener(move |v, _, _, cx| v.set_theme(id_str, cx)))
                                    .child(
                                        h_flex()
                                            .gap_0()
                                            .w(px(48.))
                                            .h(px(36.))
                                            .flex_shrink_0()
                                            .overflow_hidden()
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(border_c())
                                            .child(div().flex_1().h_full().bg(color(preset.preview[0])))
                                            .child(div().w(px(10.)).h_full().bg(color(preset.preview[1])))
                                            .child(div().w(px(10.)).h_full().bg(color(preset.preview[2]))),
                                    )
                                    .child(
                                        Label::new(preset.label)
                                            .text_xs()
                                            .text_color(text_c())
                                            .flex_1()
                                            .id(ElementId::Name(format!("settings-theme-label-{}", i).into())),
                                    )
                                    .when(selected, |c| c.child(svg_icon(ICON_CHECK, 14., primary_c())))
                            })),
                    ),
            )
            .child(
                card("settings-language")
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(svg_icon(ICON_GLOBE, 16., text_c()))
                            .child(
                                Label::new("语言")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("settings-language-title"),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Label::new("选择语言").text_sm().text_color(muted_c()).id("settings-language-label"))
                            .child(self.d_language.element("settings-language-select", 160.)),
                    ),
            )
            .child(
                card("settings-terminal")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(svg_icon(ICON_CODE, 16., text_c()))
                            .child(
                                Label::new("终端")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("settings-terminal-title"),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("settings-theme-btns-legacy")
                            .gap_2()
                            .items_center()
                            .child(Label::new("终端字号:").text_xs().text_color(muted_c()).id("settings-term-font-label"))
                            .children([12.0f32, 13.0, 14.0, 16.0, 18.0].into_iter().enumerate().map(|(i, s)| {
                                let h = this.clone();
                                Button::new(ElementId::Name(format!("term-font-{}", i).into()))
                                    .xsmall()
                                    .when((font_size - s).abs() < 0.1, |b| b.primary())
                                    .label(format!("{}", s as i32))
                                    .on_click(move |_, _, app| {
                                        let _ = h.update(app, |v, cx| v.set_term_font(s, cx));
                                    })
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_notifications(&self, this: &gpui_kit::Entity<Self>, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let custom_val = self.input_value(&self.custom_time_input, cx).trim().parse::<i64>().unwrap_or(15).max(1);
        let display_time = format_reminder_time(if self.notification_custom { custom_val } else { self.reminder_time });
        let quiet_start_shown = {
            let s = self.input_value(&self.quiet_start_input, cx).trim().to_string();
            if s.is_empty() { "22:00".into() } else { s }
        };
        let quiet_end_shown = {
            let s = self.input_value(&self.quiet_end_input, cx).trim().to_string();
            if s.is_empty() { "08:00".into() } else { s }
        };
        let summary_shown = {
            let s = self.input_value(&self.daily_time_input, cx).trim().to_string();
            if s.is_empty() { "21:00".into() } else { s }
        };
        let test_result = self.notification_test_result.clone();

        v_flex()
            .id("settings-notifications")
            .gap_4()
            .child(
                card("notif-reminder")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(svg_icon(ICON_CLOCK, 15., text_c()))
                            .child(
                                Label::new("提醒时间")
                                    .text_sm()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("notif-reminder-title"),
                            ),
                    )
                    .child(self.d_reminder.element("notif-reminder-select", 320.))
                    .when(self.notification_custom, |p| {
                        p.child(
                            v_flex()
                                .gap_1()
                                .child(Label::new("自定义时间（分钟）").text_xs().text_color(muted_c()).id("notif-custom-label"))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(Input::new(&self.custom_time_input).w(px(120.)))
                                        .child(Label::new("分钟前提醒").text_xs().text_color(muted_c()).id("notif-custom-hint")),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("notif-reminder-hint")
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(tinted(primary_hex(), 0.10))
                            .child(
                                Label::new(format!("任务将在截止时间前 {} 收到通知提醒。", display_time))
                                    .text_sm()
                                    .text_color(text_c())
                                    .id("notif-reminder-hint-text"),
                            ),
                    ),
            )
            .child(
                card("notif-quiet")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Label::new("🌙").text_base().id("notif-quiet-icon"))
                                    .child(
                                        Label::new("免打扰时段")
                                            .text_sm()
                                            .text_color(text_c())
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .id("notif-quiet-title"),
                                    ),
                            )
                            .child({
                                let h = this.clone();
                                Switch::new("notif-quiet-switch")
                                    .checked(self.quiet_enabled)
                                    .on_click(move |checked, _, app| {
                                        let c = *checked;
                                        let _ = h.update(app, |v, cx| {
                                            v.quiet_enabled = c;
                                            v.save_notification(cx);
                                            cx.notify();
                                        });
                                    })
                            }),
                    )
                    .when(self.quiet_enabled, |p| {
                        p.child(
                            h_flex()
                                .gap_3()
                                .items_end()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(Label::new("开始时间").text_xs().text_color(muted_c()).id("notif-quiet-start-label"))
                                        .child(Input::new(&self.quiet_start_input).w(px(130.))),
                                )
                                .child(Label::new("至").text_xs().text_color(muted_c()).id("notif-quiet-to"))
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(Label::new("结束时间").text_xs().text_color(muted_c()).id("notif-quiet-end-label"))
                                        .child(Input::new(&self.quiet_end_input).w(px(130.))),
                                ),
                        )
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(tinted(primary_hex(), 0.10))
                                .child(
                                    Label::new(format!(
                                        "在 {} 到 {} 期间将不会发送通知",
                                        quiet_start_shown, quiet_end_shown
                                    ))
                                    .text_sm()
                                    .text_color(text_c())
                                    .id("notif-quiet-hint"),
                                ),
                        )
                    }),
            )
            .child(
                card("notif-summary")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(svg_icon(ICON_BAR_CHART, 15., text_c()))
                                    .child(
                                        Label::new("每日总结")
                                            .text_sm()
                                            .text_color(text_c())
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .id("notif-summary-title"),
                                    ),
                            )
                            .child({
                                let h = this.clone();
                                Switch::new("notif-summary-switch")
                                    .checked(self.daily_enabled)
                                    .on_click(move |checked, _, app| {
                                        let c = *checked;
                                        let _ = h.update(app, |v, cx| {
                                            v.daily_enabled = c;
                                            v.save_notification(cx);
                                            cx.notify();
                                        });
                                    })
                            }),
                    )
                    .when(self.daily_enabled, |p| {
                        p.child(
                            v_flex()
                                .gap_1()
                                .child(Label::new("总结时间").text_xs().text_color(muted_c()).id("notif-summary-time-label"))
                                .child(Input::new(&self.daily_time_input).w(px(130.))),
                        )
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(tinted(primary_hex(), 0.10))
                                .child(
                                    Label::new(format!("每天 {} 发送今日完成与待办任务总结", summary_shown))
                                        .text_sm()
                                        .text_color(text_c())
                                        .id("notif-summary-hint"),
                                ),
                        )
                    }),
            )
            .child(
                card("notif-mute")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Label::new("🔇").text_base().id("notif-mute-icon"))
                                    .child(
                                        Label::new("已完成任务静音")
                                            .text_sm()
                                            .text_color(text_c())
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .id("notif-mute-title"),
                                    ),
                            )
                            .child({
                                let h = this.clone();
                                Switch::new("notif-mute-switch")
                                    .checked(self.mute_completed)
                                    .on_click(move |checked, _, app| {
                                        let c = *checked;
                                        let _ = h.update(app, |v, cx| {
                                            v.mute_completed = c;
                                            v.save_notification(cx);
                                            cx.notify();
                                        });
                                    })
                            }),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(tinted(primary_hex(), 0.10))
                            .child(
                                Label::new(if self.mute_completed {
                                    "已完成的任务将不再发送提醒通知"
                                } else {
                                    "所有任务（包括已完成）都会发送提醒通知"
                                })
                                .text_sm()
                                .text_color(text_c())
                                .id("notif-mute-hint"),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .id("notif-test-row")
                    .gap_3()
                    .items_center()
                    .py_2()
                    .child({
                        let h = this.clone();
                        Button::new("notif-test-btn")
                            .ghost()
                            .label("测试通知")
                            .on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| v.test_notification(cx));
                            })
                    })
                    .when_some(test_result, |r, (ok, msg)| {
                        r.child(
                            Label::new(msg)
                                .text_sm()
                                .text_color(if ok { color(0x10b981) } else { error_c() })
                                .id("notif-test-result"),
                        )
                    }),
            )
            .into_any_element()
    }
}

// CHUNK5

impl SettingsView {
    fn render_shortcuts(&self, this: &gpui_kit::Entity<Self>, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let editing = self.shortcut_editing.clone();
        let temp = self.shortcut_temp.clone();
        let list = div()
            .id("shortcuts-root")
            .track_focus(&self.shortcut_focus)
            .on_key_down(cx.listener(|v, ev: &gpui_kit::KeyDownEvent, _, cx| {
                v.handle_shortcut_key(&ev.keystroke, cx);
            }))
            .flex()
            .flex_col()
            .gap_1()
            .children(self.shortcuts.iter().enumerate().map(|(i, item)| {
                let key = item.key;
                let is_editing = editing.as_deref() == Some(key);
                let h = this.clone();
                h_flex()
                    .id(ElementId::Name(format!("shortcut-row-{}", i).into()))
                    .justify_between()
                    .items_center()
                    .px_4()
                    .py_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if is_editing { primary_c() } else { border_c() })
                    .bg(if is_editing { tinted(primary_hex(), 0.10) } else { super::ui_style::card_bg() })
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(item.label)
                                    .text_sm()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id(ElementId::Name(format!("shortcut-label-{}", i).into())),
                            )
                            .child(
                                Label::new(item.description)
                                    .text_xs()
                                    .text_color(muted_c())
                                    .id(ElementId::Name(format!("shortcut-desc-{}", i).into())),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                h_flex()
                                    .id(ElementId::Name(format!("shortcut-box-{}", i).into()))
                                    .min_w(px(180.))
                                    .justify_center()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(if is_editing { primary_c() } else { border_c() })
                                    .bg(super::ui_style::surface_alt_c())
                                    .on_click(cx.listener(move |v, _, window, cx| {
                                        v.start_edit_shortcut(key, window, cx);
                                    }))
                                    .when(is_editing, |b| {
                                        b.child(
                                            Label::new("按下新快捷键...")
                                                .text_xs()
                                                .text_color(muted_c())
                                                .id(ElementId::Name(format!("shortcut-wait-{}", i).into())),
                                        )
                                        .when(!temp.is_empty(), |b| {
                                            b.child(
                                                Label::new(temp.clone())
                                                    .text_sm()
                                                    .text_color(primary_c())
                                                    .id(ElementId::Name(format!("shortcut-temp-{}", i).into())),
                                            )
                                        })
                                    })
                                    .when(!is_editing, |b| {
                                        if item.shortcut.is_empty() {
                                            b.child(
                                                Label::new("未设置")
                                                    .text_sm()
                                                    .text_color(muted_c())
                                                    .id(ElementId::Name(format!("shortcut-value-{}", i).into())),
                                            )
                                        } else {
                                            b.child(
                                                Label::new(item.shortcut.clone())
                                                    .text_sm()
                                                    .text_color(primary_c())
                                                    .id(ElementId::Name(format!("shortcut-value-{}", i).into())),
                                            )
                                        }
                                    }),
                            )
                            .when(item.shortcut != item.default_shortcut, |row| {
                                let h_reset = h.clone();
                                let reset_key = key;
                                row.child(
                                    Button::new(ElementId::Name(format!("shortcut-reset-{}", i).into()))
                                        .ghost()
                                        .xsmall()
                                        .label("恢复默认")
                                        .on_click(move |_, _, app| {
                                            let _ = h_reset.update(app, |v, cx| v.reset_shortcut(reset_key, cx));
                                        }),
                                )
                            }),
                    )
            }));

        v_flex()
            .id("settings-shortcuts")
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(svg_icon(ICON_KEYBOARD, 18., text_c()))
                    .child(
                        Label::new("快捷键设置")
                            .text_lg()
                            .text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("shortcuts-title"),
                    ),
            )
            .child(
                Label::new("自定义功能快捷键，点击输入框后按下新快捷键即可修改。")
                    .text_sm()
                    .text_color(muted_c())
                    .id("shortcuts-subtitle"),
            )
            .child(list)
            .child(
                h_flex()
                    .id("shortcuts-footer")
                    .justify_between()
                    .items_center()
                    .child(
                        Label::new(self.shortcut_status.clone())
                            .text_xs()
                            .text_color(muted_c())
                            .id("shortcuts-status"),
                    )
                    .child({
                        let h = this.clone();
                        Button::new("shortcuts-reset-all")
                            .secondary()
                            .label("恢复所有默认")
                            .on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| {
                                    v.shortcut_reset_confirm = true;
                                    cx.notify();
                                });
                            })
                    }),
            )
            .into_any_element()
    }
}

// CHUNK6

impl SettingsView {
    fn render_ai(&self, this: &gpui_kit::Entity<Self>, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let active_detail = self.ai_active.as_ref().and_then(|(pid, mid)| {
            let p = self.ai_providers.iter().find(|p| p["id"].as_str() == Some(pid.as_str()))?;
            let m = p["models"].as_array()?.iter().find(|m| m["id"].as_str() == Some(mid.as_str()))?;
            Some((
                p["name"].as_str().unwrap_or("").to_string(),
                m["label"].as_str().unwrap_or(mid.as_str()).to_string(),
                m["contextWindow"].as_u64().unwrap_or(8192) as u32,
                m["maxOutputTokens"].as_u64().unwrap_or(2048) as u32,
                m["vision"].as_bool().unwrap_or(false),
            ))
        });

        let mut panel = v_flex().id("settings-ai").gap_4();

        // 说明卡
        panel = panel.child(
            card("ai-intro").flex().flex_col().gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(svg_icon(ICON_BRAIN, 16., text_c()))
                        .child(
                            Label::new("AI 模型")
                                .text_base()
                                .text_color(text_c())
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .id("ai-intro-title"),
                        ),
                )
                .child(
                    Label::new("给「AI 配置助手」接入模型。支持任意 OpenAI 兼容网关（/chat/completions）与 Anthropic（/v1/messages）两种协议，模型 ID 与上下文窗口都可自定义；接口地址允许内网/本机（如 http://127.0.0.1:11434/v1）。apiKey 用 AES-256-GCM 加密后存在本地库，界面与助手永远只会看到掩码。")
                        .text_sm()
                        .text_color(muted_c())
                        .id("ai-intro-desc"),
                ),
        );

        // 当前使用
        let mut current = card("ai-current-model").flex().flex_col().gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        Label::new("当前使用的模型")
                            .text_sm()
                            .text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("ai-current-title"),
                    )
                    .child({
                        let h = this.clone();
                        Button::new("ai-add-provider-top")
                            .primary()
                            .xsmall()
                            .label("+ 新增提供商")
                            .on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| v.open_ai_form(None, cx));
                            })
                    }),
            );
        if self.ai_providers.is_empty() {
            current = current.child(
                Label::new("还没有配置模型。点「新增提供商」，填名称 + 协议 + 接口地址 + apiKey，再加至少一个模型 ID 就能用。")
                    .text_sm()
                    .text_color(muted_c())
                    .id("ai-no-providers"),
            );
        } else {
            current = current.child(self.d_ai_active_model.element("ai-active-model-select", 460.));
            if let Some((pname, mlabel, cw, out, vision)) = active_detail.as_ref() {
                current = current.child(
                    Label::new(format!(
                        "{} · {} · 上下文窗口 {} tokens（{}） · 单次输出上限 {} tokens · {}",
                        pname,
                        mlabel,
                        format_tokens(*cw),
                        cw,
                        format_tokens(*out),
                        if *vision { "支持识图，可粘贴截图" } else { "未开启识图" }
                    ))
                    .text_xs()
                    .text_color(muted_c())
                    .id("ai-active-model-detail"),
                );
            }
        }
        panel = panel.child(current);

        // 提供商列表
        for (pi, p) in self.ai_providers.iter().enumerate() {
            let pid = p["id"].as_str().unwrap_or("").to_string();
            let pname = p["name"].as_str().unwrap_or("").to_string();
            let protocol = p["protocol"].as_str().unwrap_or("openai").to_string();
            let base_url = p["baseUrl"].as_str().unwrap_or("").to_string();
            let mask = p["apiKeyMasked"].as_str().unwrap_or("").to_string();
            let enabled = p["enabled"].as_bool().unwrap_or(true);
            let models = p["models"].as_array().cloned().unwrap_or_default();

            let mut header_left = h_flex().gap_2().items_center()
                .child(
                    Label::new(pname.clone())
                        .text_sm()
                        .text_color(text_c())
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .id(ElementId::Name(format!("ai-provider-name-{}", pi).into())),
                )
                .child(
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded(px(999.))
                        .bg(if protocol == "anthropic" { tinted(0x8b5cf6, 0.15) } else { tinted(primary_hex(), 0.12) })
                        .child(
                            Label::new(if protocol == "anthropic" { "Anthropic" } else { "OpenAI 兼容" })
                                .text_xs()
                                .text_color(if protocol == "anthropic" { color(0x8b5cf6) } else { primary_c() })
                                .id(ElementId::Name(format!("ai-provider-proto-{}", pi).into())),
                        ),
                );
            if !enabled {
                header_left = header_left.child(
                    div().px_2().py_0p5().rounded(px(999.)).bg(tinted(0x8b99ad, 0.18)).child(
                        Label::new("已停用")
                            .text_xs()
                            .text_color(muted_c())
                            .id(ElementId::Name(format!("ai-provider-off-{}", pi).into())),
                    ),
                );
            }

            let h_edit = this.clone();
            let p_edit = p.clone();
            let h_del = this.clone();
            let pid_del = pid.clone();
            let header = h_flex().justify_between().items_start()
                .child(v_flex().gap_1().flex_1().child(header_left).child(
                    Label::new(format!("{} · key {}", base_url, if mask.is_empty() { "（未设置）" } else { &mask }))
                        .text_xs()
                        .text_color(muted_c())
                        .id(ElementId::Name(format!("ai-provider-url-{}", pi).into())),
                ))
                .child(
                    h_flex().gap_1()
                        .child(Button::new(ElementId::Name(format!("ai-provider-edit-{}", pi).into()))
                            .secondary().xsmall().label("编辑")
                            .on_click(move |_, _, app| {
                                let _ = h_edit.update(app, |v, cx| v.open_ai_form(Some(p_edit.clone()), cx));
                            }))
                        .child(Button::new(ElementId::Name(format!("ai-provider-del-{}", pi).into()))
                            .ghost().xsmall().label("删除")
                            .on_click(move |_, _, app| {
                                let id = pid_del.clone();
                                let _ = h_del.update(app, |v, cx| v.delete_ai_provider(id, cx));
                            })),
                );

            let mut provider_card = card(ElementId::Name(format!("ai-provider-{}", pi).into()))
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(
                    h_flex().gap_3().items_center()
                        .child(Label::new("模型 ID").text_xs().text_color(muted_c()).w(px(170.)).id(ElementId::Name(format!("ai-th-id-{}", pi).into())))
                        .child(Label::new("显示名").text_xs().text_color(muted_c()).w(px(140.)).id(ElementId::Name(format!("ai-th-label-{}", pi).into())))
                        .child(Label::new("上下文窗口").text_xs().text_color(muted_c()).w(px(90.)).id(ElementId::Name(format!("ai-th-ctx-{}", pi).into())))
                        .child(Label::new("输出上限").text_xs().text_color(muted_c()).w(px(80.)).id(ElementId::Name(format!("ai-th-out-{}", pi).into())))
                        .child(Label::new("状态").text_xs().text_color(muted_c()).id(ElementId::Name(format!("ai-th-state-{}", pi).into()))),
                );

            if models.is_empty() {
                provider_card = provider_card.child(
                    Label::new("这个提供商还没有模型，点「编辑」添加模型 ID")
                        .text_xs()
                        .text_color(muted_c())
                        .id(ElementId::Name(format!("ai-no-model-{}", pi).into())),
                );
            }
            for (mi, m) in models.iter().enumerate() {
                let mid = m["id"].as_str().unwrap_or("").to_string();
                let mlabel = m["label"].as_str().unwrap_or(&mid).to_string();
                let cw = m["contextWindow"].as_u64().unwrap_or(8192);
                let out = m["maxOutputTokens"].as_u64().unwrap_or(2048);
                let test_key = format!("{}::{}", pid, mid);
                let is_active = self.ai_active.as_ref().map(|(a, b)| a == &pid && b == &mid).unwrap_or(false);
                let testing = self.ai_testing.as_deref() == Some(test_key.as_str());
                let result = self.ai_test_results.get(&test_key).cloned();
                let mut row = h_flex().gap_3().items_center()
                    .child(Label::new(mid.clone()).text_xs().text_color(text_c()).w(px(170.)).id(ElementId::Name(format!("ai-mid-{}-{}", pi, mi).into())))
                    .child(Label::new(mlabel).text_xs().text_color(text_c()).w(px(140.)).id(ElementId::Name(format!("ai-mlabel-{}-{}", pi, mi).into())))
                    .child(Label::new(cw.to_string()).text_xs().text_color(muted_c()).w(px(90.)).id(ElementId::Name(format!("ai-mcw-{}-{}", pi, mi).into())))
                    .child(Label::new(out.to_string()).text_xs().text_color(muted_c()).w(px(80.)).id(ElementId::Name(format!("ai-mout-{}-{}", pi, mi).into())));
                if is_active {
                    row = row.child(
                        Label::new("使用中")
                            .text_xs()
                            .text_color(color(0x10b981))
                            .id(ElementId::Name(format!("ai-mactive-{}-{}", pi, mi).into())),
                    );
                } else {
                    let h_set = this.clone();
                    let h_test = this.clone();
                    let pid_set = pid.clone();
                    let mid_set = mid.clone();
                    let pid_test = pid.clone();
                    let mid_test = mid.clone();
                    row = row.child(
                        h_flex().gap_1()
                            .child(Button::new(ElementId::Name(format!("ai-mset-{}-{}", pi, mi).into()))
                                .ghost().xsmall().label("设为当前")
                                .on_click(move |_, _, app| {
                                    let p = pid_set.clone();
                                    let m = mid_set.clone();
                                    let _ = h_set.update(app, |v, cx| v.set_active_ai_model(p, m, cx));
                                }))
                            .child(Button::new(ElementId::Name(format!("ai-mtest-{}-{}", pi, mi).into()))
                                .secondary().xsmall().label(if testing { "测试中…" } else { "测试" })
                                .on_click(move |_, _, app| {
                                    let p = pid_test.clone();
                                    let m = mid_test.clone();
                                    let _ = h_test.update(app, |v, cx| v.test_ai_model(p, m, cx));
                                })),
                    );
                }
                provider_card = provider_card.child(row);
                if let Some((ok, msg)) = result {
                    provider_card = provider_card.child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if ok { tinted(0x10b981, 0.4) } else { tinted(0xdc2626, 0.4) })
                            .bg(if ok { tinted(0x10b981, 0.08) } else { tinted(0xdc2626, 0.08) })
                            .child(
                                Label::new(msg)
                                    .text_xs()
                                    .text_color(if ok { color(0x10b981) } else { error_c() })
                                    .id(ElementId::Name(format!("ai-mresult-{}-{}", pi, mi).into())),
                            ),
                    );
                }
            }
            panel = panel.child(provider_card);
        }


        // 保留原有 AI 提示词与参数卡片（不丢原有功能）
        let h_save_ai = this.clone();
        panel = panel.child(
            card("settings-ai-prefs")
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Label::new("AI 提示词与参数（不存 API Key）")
                        .text_sm()
                        .text_color(text_c())
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .id("settings-ai-title"),
                )
                .child(Input::new(self.prompt_input.as_ref().unwrap()))
                .child(
                    h_flex().id("settings-ai-params").gap_2()
                        .child(Input::new(self.temp_input.as_ref().unwrap()).w(px(200.)))
                        .child(Input::new(self.tokens_input.as_ref().unwrap()).w(px(200.)))
                        .child(Button::new("save-ai-prefs").primary().label("保存 AI 偏好").on_click(
                            move |_, window, app| {
                                let _ = h_save_ai.update(app, |v, cx| v.save_ai_prefs(window, cx));
                            },
                        )),
                ),
        );

        // 助手技能（对齐原版 AiModelSettings.vue 末尾的 AssistantSkillsSettings）
        panel = panel.child(self.render_skills_section(this, cx));

        panel.into_any_element()
    }
}

// CHUNK7

impl SettingsView {
    fn render_data(&self, this: &gpui_kit::Entity<Self>, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let prod = resolve_production_db();
        let selected_size = total_selected_size(&self.disk_items);
        let selected_count = self.disk_items.iter().filter(|i| i.checked).count();

        let mut panel = v_flex().id("settings-data").gap_4();

        // 数据备份卡
        let h_export = this.clone();
        let h_import_ask = this.clone();
        let h_auto = this.clone();
        let auto_enabled = self.auto_backup_enabled;
        panel = panel.child(
            card("settings-backup").flex().flex_col().gap_3()
                .child(
                    h_flex().gap_2().items_center()
                        .child(svg_icon(ICON_DOWNLOAD, 16., text_c()))
                        .child(
                            Label::new("数据备份")
                                .text_base()
                                .text_color(text_c())
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .id("settings-backup-title"),
                        ),
                )
                .child(
                    Label::new("导出所有模块数据为压缩包（服务器密码以密文随备份导出）；导入支持覆盖/合并。")
                        .text_sm()
                        .text_color(muted_c())
                        .id("settings-backup-desc"),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(primary_btn("settings-backup-export").label("完整备份 (.stbackup)").on_click(move |_, _, app| {
                            let _ = h_export.update(app, |v, cx| v.export_backup(cx));
                        }))
                        .child(secondary_btn("settings-backup-import-ask").label("导入备份…").on_click(move |_, _, app| {
                            let _ = h_import_ask.update(app, |v, cx| {
                                v.backup_import_open = true;
                                cx.notify();
                            });
                        })),
                )
                .when(!self.backup_export_status.is_empty(), |p| {
                    p.child(
                        Label::new(self.backup_export_status.clone())
                            .text_xs()
                            .text_color(muted_c())
                            .id("settings-backup-status"),
                    )
                })
                .child(
                    h_flex().gap_2().items_center()
                        .child(Switch::new("settings-auto-backup-switch")
                            .checked(auto_enabled)
                            .on_click(move |c, _, app| {
                                let c = *c;
                                let _ = h_auto.update(app, |v, cx| {
                                    v.auto_backup_enabled = c;
                                    v.save_auto_backup(cx);
                                    cx.notify();
                                });
                            }))
                        .child(Label::new("启用自动备份").text_xs().text_color(text_c()).id("settings-auto-backup-label"))
                        .child(self.d_auto_freq.element("settings-auto-backup-freq", 110.))
                        .child(Input::new(&self.auto_backup_time).w(px(100.))),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(Label::new("自动备份目录").text_xs().text_color(muted_c()).id("settings-auto-backup-path-label"))
                        .child(Input::new(&self.auto_backup_path).flex_1())
                        .child(secondary_btn("settings-auto-backup-pick").xsmall().label("选择").on_click(cx.listener(|v, _, _, cx| {
                            v.open_path_picker("auto", true, &[], "选择自动备份目录", cx);
                        }))),
                ),
        );

        // 加密密钥卡（只读查看；Lite 不修改生产密钥文件）
        let key_display = match (&self.encryption_key, self.encryption_reveal) {
            (Some(k), true) => k.clone(),
            (Some(k), false) => {
                if k.chars().count() <= 8 { "•".repeat(k.chars().count()) } else {
                    format!("{}…{}", &k[..4], &k[k.len().saturating_sub(4)..])
                }
            }
            (None, _) => "内置默认密钥（未设置自定义密钥）".to_string(),
        };
        let h_copy = this.clone();
        let h_reveal = this.clone();
        let key_for_copy = self.encryption_key.clone();
        panel = panel.child(
            card("settings-encryption").flex().flex_col().gap_2()
                .child(
                    h_flex().gap_2().items_center()
                        .child(svg_icon(ICON_KEY, 16., text_c()))
                        .child(
                            Label::new("加密密钥")
                                .text_base()
                                .text_color(text_c())
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .id("settings-encryption-title"),
                        )
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(px(999.))
                                .bg(if self.encryption_key.is_some() { tinted(0x10b981, 0.15) } else { tinted(0x8b99ad, 0.18) })
                                .child(
                                    Label::new(if self.encryption_key.is_some() { "自定义" } else { "内置默认" })
                                        .text_xs()
                                        .text_color(if self.encryption_key.is_some() { color(0x10b981) } else { muted_c() })
                                        .id("settings-encryption-badge"),
                                ),
                        ),
                )
                .child(
                    Label::new("服务器、数据库、AI 等敏感凭据用它加密后入库；备份文件里保存的是密文。把同一份密钥配到另一台机器，导入备份后密码可直接用；不配则密码为空需重新录入。")
                        .text_xs()
                        .text_color(muted_c())
                        .id("settings-encryption-desc"),
                )
                .child(
                    Label::new("当前密钥（32 字节 base64）").text_xs().text_color(muted_c()).id("settings-encryption-key-label"),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(
                            div()
                                .id("settings-encryption-key-value")
                                .flex_1()
                                .px_2()
                                .py_1()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(border_c())
                                .bg(super::ui_style::surface_alt_c())
                                .child(Label::new(key_display).text_xs().text_color(text_c()).id("settings-encryption-key-text")),
                        )
                        .child(Button::new("settings-encryption-copy").secondary().xsmall().label("复制").on_click(move |_, _, app| {
                            if let Some(k) = key_for_copy.clone() {
                                app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(k));
                            }
                            let _ = h_copy.update(app, |v, cx| {
                                v.encryption_status = "密钥已复制到剪贴板".into();
                                cx.notify();
                            });
                        }))
                        .child(Button::new("settings-encryption-reveal").secondary().xsmall()
                            .label(if self.encryption_reveal { "隐藏" } else { "查看" })
                            .on_click(move |_, _, app| {
                                let _ = h_reveal.update(app, |v, cx| {
                                    v.encryption_reveal = !v.encryption_reveal;
                                    cx.notify();
                                });
                            })),
                )
                .when(!self.encryption_status.is_empty(), |p| {
                    p.child(Label::new(self.encryption_status.clone()).text_xs().text_color(muted_c()).id("settings-encryption-status"))
                })
                .child(
                    Label::new("加密密钥轮换由原版 SuperTool 执行（Lite 隔离版不写入生产数据目录的密钥文件，避免影响正式版解密密文）。")
                        .text_xs()
                        .text_color(muted_c())
                        .id("settings-encryption-note"),
                ),
        );

        // 磁盘清理卡
        let h_scan = this.clone();
        let h_clean = this.clone();
        let mut disk_card = card("settings-disk").flex().flex_col().gap_2()
            .child(
                h_flex().gap_2().items_center()
                    .child(svg_icon(ICON_DOWNLOAD, 16., text_c()))
                    .child(
                        Label::new("磁盘清理")
                            .text_base()
                            .text_color(text_c())
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .id("settings-disk-title"),
                    ),
            )
            .child(
                h_flex().gap_2().items_center()
                    .child(Label::new("扫描路径:").text_sm().text_color(text_c()).id("settings-disk-path-label"))
                    .child(Input::new(&self.disk_path_input).w(px(360.)))
                    .child(primary_btn("settings-disk-scan").xsmall().label("扫描目录").on_click(move |_, _, app| {
                        let _ = h_scan.update(app, |v, cx| v.start_disk_scan(cx));
                    })),
            )
            .child(
                Label::new("/tmp 子目录默认允许；非 /tmp 目录须加白名单并二次确认；禁区永不放行").text_xs().text_color(muted_c()).id("settings-disk-hint"),
            );
        if self.disk_scanning {
            disk_card = disk_card.child(
                Label::new(format!("扫描中 · 已扫描 {} 个文件 · 当前: {}", self.disk_scanned_files, self.disk_current_dir))
                    .text_xs()
                    .text_color(primary_c())
                    .id("settings-disk-progress"),
            );
        }
        if self.disk_items.is_empty() {
            disk_card = disk_card.child(
                Label::new("尚未扫描（输入 /tmp/disk-w7-test-* 后点「扫描目录」）").text_xs().text_color(muted_c()).id("settings-disk-empty"),
            );
        } else {
            let visible: Vec<(usize, CleanItem)> = self.disk_items.iter().cloned().enumerate().collect();
            disk_card = disk_card.child(
                v_flex().id("settings-disk-list").gap_1().max_h(px(260.)).overflow_y_scrollbar()
                    .children(visible.into_iter().map(|(idx, item)| {
                        let h = this.clone();
                        let risk_color = item.risk.color();
                        h_flex().id(ElementId::Name(format!("settings-disk-row-{}", idx).into()))
                            .gap_2().items_center().px_2().py_1().rounded(px(4.)).bg(super::ui_style::card_bg())
                            .child(Checkbox::new(ElementId::Name(format!("settings-disk-check-{}", idx).into()))
                                .checked(item.checked)
                                .on_click(move |_, _, app| {
                                    let _ = h.update(app, |v, cx| v.toggle_disk_item(idx, cx));
                                }))
                            .child(Label::new(item.risk.label()).text_xs().w(px(84.)).text_color(color(risk_color)).id(ElementId::Name(format!("settings-disk-risk-{}", idx).into())))
                            .child(Label::new(item.name.clone()).text_xs().flex_1().text_color(text_c()).id(ElementId::Name(format!("settings-disk-name-{}", idx).into())))
                            .child(Label::new(format!("{} · {} 文件", format_bytes(item.size), item.files)).text_xs().text_color(muted_c()).id(ElementId::Name(format!("settings-disk-size-{}", idx).into())))
                    })),
            );
            disk_card = disk_card.child(
                h_flex().justify_between().items_center()
                    .child(
                        Label::new(format!("已选 {} 项 · 合计 {}", selected_count, format_bytes(selected_size)))
                            .text_sm().text_color(primary_c()).id("settings-disk-selected"),
                    )
                    .child(danger_btn("settings-disk-delete").label("清理已选…").on_click(move |_, _, app| {
                        let _ = h_clean.update(app, |v, cx| {
                            v.disk_confirm_delete = true;
                            cx.notify();
                        });
                    })),
            );
        }
        disk_card = disk_card.child(
            Label::new(self.disk_status.clone()).text_xs().text_color(muted_c()).id("settings-disk-status"),
        );
        panel = panel.child(disk_card);

        // 操作审计卡
        let h_audit = this.clone();
        let h_csv = this.clone();
        let mut audit_card = card("settings-audit").flex().flex_col().gap_2()
            .child(
                h_flex().justify_between().items_center()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(svg_icon(ICON_CLOCK, 16., text_c()))
                            .child(
                                Label::new("操作审计")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("settings-audit-title"),
                            ),
                    )
                    .child(
                        h_flex().gap_2()
                            .child(secondary_btn("settings-audit-refresh").xsmall().label("刷新").on_click(move |_, _, app| {
                                let _ = h_audit.update(app, |v, cx| v.reload_audit(cx));
                            }))
                            .child(secondary_btn("settings-audit-export").xsmall().label("导出 CSV").on_click(move |_, _, app| {
                                let _ = h_csv.update(app, |v, cx| v.export_audit_csv(cx));
                            })),
                    ),
            )
            .child(Label::new(self.audit_status.clone()).text_xs().text_color(muted_c()).id("settings-audit-status"));
        if self.audit_rows.is_empty() {
            audit_card = audit_card.child(
                Label::new("暂无审计记录（CLI / GUI / AI 写操作会自动记录）").text_xs().text_color(muted_c()).id("settings-audit-empty"),
            );
        } else {
            for (ai, row) in self.audit_rows.iter().take(8).enumerate() {
                let icon = match row.result.as_str() {
                    "success" => "✓",
                    "failed" => "✗",
                    "blocked" => "⊘",
                    _ => "•",
                };
                let status_col = match row.result.as_str() {
                    "success" => 0x10b981,
                    "failed" => 0xf87171,
                    "blocked" => 0xf59e0b,
                    _ => 0x8b99ad,
                };
                audit_card = audit_card.child(
                    h_flex().id(ElementId::Name(format!("settings-audit-row-{}", ai).into()))
                        .gap_2().items_center().px_2().py_1().rounded(px(4.)).bg(super::ui_style::card_bg())
                        .child(Label::new(icon).text_xs().text_color(color(status_col)).id(ElementId::Name(format!("settings-audit-icon-{}", ai).into())))
                        .child(Label::new(row.created_at.chars().take(19).collect::<String>()).text_xs().text_color(muted_c()).w(px(150.)).id(ElementId::Name(format!("settings-audit-time-{}", ai).into())))
                        .child(Label::new(row.actor_type.clone()).text_xs().text_color(primary_c()).w(px(50.)).id(ElementId::Name(format!("settings-audit-actor-{}", ai).into())))
                        .child(Label::new(row.command.clone()).text_xs().text_color(text_c()).flex_1().id(ElementId::Name(format!("settings-audit-cmd-{}", ai).into())))
                        .child(Label::new(format!("{}ms", row.duration_ms)).text_xs().text_color(muted_c()).id(ElementId::Name(format!("settings-audit-ms-{}", ai).into()))),
                );
                let _ = redact_field; // 保留脱敏函数引用（详情由独立审计页展示）
            }
        }
        panel = panel.child(audit_card);

        // 原有隔离目录与生产库快照导入卡片（不丢原有功能）
        let h_import_btn = this.clone();
        panel = panel.child(
            card("settings-isolation").flex().flex_col().gap_2()
                .child(
                    Label::new("运行模式与隔离目录")
                        .text_sm().text_color(text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("settings-isolation-title"),
                )
                .child(Label::new(format!("Lite 数据目录: {}", self.lite_dir.display())).text_xs().text_color(text_c()).id("settings-dir"))
                .child(Label::new("CoreService 直连（不经 HTTP）；不启动内嵌 Web 14200、auto_backup 与 single_instance；不与原版抢端口。").text_xs().text_color(muted_c()).id("settings-mode")),
        );
        panel = panel.child(
            card("settings-import").flex().flex_col().gap_2()
                .child(
                    Label::new("从生产库复制一份数据快照到 Lite 目录")
                        .text_sm().text_color(text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("settings-import-title"),
                )
                .child(Label::new(prod.as_ref().map(|p| format!("生产库（只读）: {}", p.display())).unwrap_or_default()).text_xs().text_color(muted_c()).id("settings-prod-path"))
                .child(
                    h_flex().id("settings-import-actions").gap_2().items_center()
                        .child(
                            Button::new("settings-import-btn").label("复制生产库快照…").on_click(move |_, _, app| {
                                let _ = h_import_btn.update(app, |v, cx| { v.confirm_import = true; cx.notify(); });
                            }),
                        )
                        .when(self.confirm_import, |p| {
                            p.child(Label::new("将覆盖 Lite 库（不写生产库），确认？").text_xs().text_color(text_c()).id("settings-import-confirm-label"))
                                .child(Button::new("settings-import-yes").danger().xsmall().label("确认覆盖")
                                    .on_click(cx.listener(|view, _, _, cx| view.do_import(cx))))
                                .child(Button::new("settings-import-no").xsmall().label("取消")
                                    .on_click(cx.listener(|view, _, _, cx| { view.confirm_import = false; cx.notify(); })))
                        }),
                ),
        );

        panel.into_any_element()
    }
}

// CHUNK8

impl SettingsView {
    fn render_remote(&self, _this: &gpui_kit::Entity<Self>, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let h_retry = cx.entity().clone();
        v_flex()
            .id("settings-remote")
            .gap_4()
            .child(
                card("remote-access-card").flex().flex_col().gap_3()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(svg_icon(ICON_GLOBE, 16., text_c()))
                            .child(
                                Label::new("远程访问")
                                    .text_sm()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("remote-title"),
                            )
                            .child(
                                div().px_2().py_0p5().rounded(px(999.)).bg(tinted(0x8b99ad, 0.18)).child(
                                    Label::new("未启用")
                                        .text_xs()
                                        .text_color(muted_c())
                                        .id("remote-badge"),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(tinted(0xf59e0b, 0.35))
                            .bg(tinted(0xf59e0b, 0.10))
                            .child(
                                Label::new("配对设备拥有完全控制权。配对成功后该设备可访问你的全部数据与配置，等同于本机操作。只配对你自己的设备；不再使用时请在下方「逐设备撤销」或点「停止远程访问」。")
                                    .text_xs()
                                    .text_color(color(0xf59e0b))
                                    .id("remote-warning"),
                            ),
                    )
                    .when(!self.remote_probe_checked && self.remote_probe_status.is_empty(), |p| {
                        p.child(
                            Label::new("正在检测后端服务状态…")
                                .text_xs()
                                .text_color(muted_c())
                                .id("remote-checking"),
                        )
                    })
                    .when(self.remote_probe_checked && !self.remote_reachable, |p| {
                        p.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(tinted(0xdc2626, 0.35))
                                .bg(tinted(0xdc2626, 0.10))
                                .child(
                                    Label::new(self.remote_probe_status.clone())
                                        .text_xs()
                                        .text_color(error_c())
                                        .id("remote-offline"),
                                ),
                        )
                    })
                    .when(self.remote_reachable, |p| {
                        p.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(tinted(primary_hex(), 0.35))
                                .bg(tinted(primary_hex(), 0.10))
                                .child(
                                    Label::new(self.remote_probe_status.clone())
                                        .text_xs()
                                        .text_color(primary_c())
                                        .id("remote-online-note"),
                                ),
                        )
                    })
                    .child(
                        h_flex().gap_2().items_center()
                            .child(
                                primary_btn("remote-probe-btn")
                                    .label(if self.remote_probe_busy { "检测中…" } else { "重新检测" })
                                    .on_click(move |_, _, app| {
                                        let _ = h_retry.update(app, |v, cx| v.probe_remote(cx));
                                    }),
                            )
                            .child(
                                Label::new("Lite 不启动内嵌 Web 服务（14200 端口）；远程访问配对、二维码与公网隧道由原版 SuperTool Web 端承接。")
                                    .text_xs()
                                    .text_color(muted_c())
                                    .id("remote-lite-note"),
                            ),
                    ),
            )
            .child(
                card("remote-totp-card").flex().flex_col().gap_2()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(svg_icon(ICON_LOCK, 16., primary_c()))
                            .child(
                                Label::new("登录二次验证（TOTP）")
                                    .text_sm()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("totp-title"),
                            )
                            .child(
                                div().px_2().py_0p5().rounded(px(999.)).bg(tinted(0x8b99ad, 0.18)).child(
                                    Label::new("未启用")
                                        .text_xs()
                                        .text_color(muted_c())
                                        .id("totp-badge"),
                                ),
                            ),
                    )
                    .child(
                        Label::new("启用后，登录时需要额外输入认证器 App（如 Google Authenticator、1Password）生成的 6 位动态码。即使密码泄露，攻击者也无法登录。公网暴露的运维工具强烈建议开启。")
                            .text_xs()
                            .text_color(muted_c())
                            .id("totp-desc"),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(tinted(primary_hex(), 0.10))
                            .child(
                                Label::new("Lite 单机版未启用账号登录体系，无登录会话可绑定 TOTP；请在原版 SuperTool Web 端账号中心开启登录二次验证。")
                                    .text_xs()
                                    .text_color(text_c())
                                    .id("totp-lite-note"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_about(&self, _this: &gpui_kit::Entity<Self>) -> gpui_kit::AnyElement {
        let version = env!("CARGO_PKG_VERSION");
        let tech: [(&str, &str); 6] = [
            ("GPUI 0.3", "gpui"),
            ("Rust", "rust"),
            ("supertool-core", "core"),
            ("SQLite", "sqlite"),
            ("Tokio", "tokio"),
            ("Tabler Icons", "tabler"),
        ];
        v_flex()
            .id("settings-about-tab")
            .gap_4()
            .child(
                card("settings-about").flex().flex_col().gap_3()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(svg_icon(ICON_INFO, 16., text_c()))
                            .child(
                                Label::new("关于")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("settings-about-title"),
                            ),
                    )
                    .child(
                        h_flex().justify_between().items_center()
                            .child(Label::new("应用版本").text_sm().text_color(muted_c()).id("settings-version-label"))
                            .child(Label::new(version).text_xs().text_color(text_c()).id("settings-version")),
                    )
                    .child(
                        h_flex().justify_between().items_center()
                            .child(Label::new("数据目录").text_sm().text_color(muted_c()).id("settings-data-dir-label"))
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(6.))
                                    .bg(super::ui_style::surface_alt_c())
                                    .child(
                                        Label::new(self.lite_dir.to_string_lossy().to_string())
                                            .text_xs()
                                            .text_color(text_c())
                                            .id("settings-data-dir"),
                                    ),
                            ),
                    ),
            )
            .child(
                card("settings-tech").flex().flex_col().gap_2()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(svg_icon(ICON_CODE, 16., text_c()))
                            .child(
                                Label::new("技术栈")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("settings-tech-title"),
                            ),
                    )
                    .child(
                        h_flex().id("settings-tech-badges").gap_2().flex_wrap()
                            .children(tech.iter().enumerate().map(|(i, (label, _))| {
                                div()
                                    .id(ElementId::Name(format!("settings-tech-badge-{}", i).into()))
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(999.))
                                    .border_1()
                                    .border_color(border_c())
                                    .child(
                                        Label::new(*label)
                                            .text_xs()
                                            .text_color(text_c())
                                            .id(ElementId::Name(format!("settings-tech-label-{}", i).into())),
                                    )
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_skills_section(&self, this: &gpui_kit::Entity<Self>, _cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let h_reset = this.clone();
        let h_add = this.clone();
        let mut list = v_flex().id("ai-skills-list").gap_2();
        if !self.skills_loaded {
            list = list.child(
                Label::new("正在加载技能…")
                    .text_sm()
                    .text_color(muted_c())
                    .id("ai-skills-loading"),
            );
        } else if self.skills.is_empty() {
            list = list.child(
                Label::new("还没有技能，点「恢复默认」找回内置技能。")
                    .text_sm()
                    .text_color(muted_c())
                    .id("ai-skills-empty"),
            );
        } else {
            for (i, s) in self.skills.iter().enumerate() {
                let sid = s["id"].as_str().unwrap_or("").to_string();
                let sname = s["name"].as_str().unwrap_or("").to_string();
                let sdesc = s["description"].as_str().unwrap_or("");
                let sprompt = s["prompt"].as_str().unwrap_or("");
                let skw = skill_join_list(&s["keywords"]);
                let sbuiltin = s["builtin"].as_bool().unwrap_or(false);
                let senabled = s["enabled"].as_bool().unwrap_or(true);
                let summary = skill_summary(sdesc, sprompt, 160);
                let kw_display = if skw.is_empty() { "（无）".to_string() } else { skw };
                let h_toggle = this.clone();
                let h_edit = this.clone();
                let h_del = this.clone();
                let sid_toggle = sid.clone();
                let s_edit = s.clone();
                let sid_del = sid.clone();
                let sname_del = sname.clone();
                let mut row = h_flex()
                    .id(ElementId::Name(format!("ai-skill-row-{}", i).into()))
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border_c())
                    .bg(page_bg())
                    .child(
                        Switch::new(ElementId::Name(format!("ai-skill-toggle-{}", i).into()))
                            .checked(senabled)
                            .on_click(move |checked, _, app| {
                                let c = *checked;
                                let id = sid_toggle.clone();
                                let _ = h_toggle.update(app, |v, cx| v.toggle_skill(id, c, cx));
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        Label::new(sname.clone())
                                            .text_sm()
                                            .text_color(text_c())
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .id(ElementId::Name(format!("ai-skill-name-{}", i).into())),
                                    )
                                    .child(
                                        Label::new(sid.clone())
                                            .text_xs()
                                            .text_color(muted_c())
                                            .font_family("monospace")
                                            .id(ElementId::Name(format!("ai-skill-id-{}", i).into())),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(px(999.))
                                            .border_1()
                                            .border_color(if sbuiltin { tinted(primary_hex(), 0.35) } else { border_c() })
                                            .bg(if sbuiltin { tinted(primary_hex(), 0.12) } else { super::ui_style::surface_alt_c() })
                                            .child(
                                                Label::new(if sbuiltin { "内置" } else { "自定义" })
                                                    .text_xs()
                                                    .text_color(if sbuiltin { primary_c() } else { muted_c() })
                                                    .id(ElementId::Name(format!("ai-skill-badge-{}", i).into())),
                                            ),
                                    )
                                    .when(!senabled, |r| {
                                        r.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(px(999.))
                                                .bg(tinted(0x8b99ad, 0.18))
                                                .child(
                                                    Label::new("已停用")
                                                        .text_xs()
                                                        .text_color(muted_c())
                                                        .id(ElementId::Name(format!("ai-skill-off-{}", i).into())),
                                                ),
                                        )
                                    }),
                            )
                            .child(
                                Label::new(summary)
                                    .text_xs()
                                    .text_color(muted_c())
                                    .id(ElementId::Name(format!("ai-skill-desc-{}", i).into())),
                            )
                            .child(
                                Label::new(format!("关键词：{}", kw_display))
                                    .text_xs()
                                    .text_color(muted_c())
                                    .id(ElementId::Name(format!("ai-skill-keywords-{}", i).into())),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                secondary_btn(ElementId::Name(format!("ai-skill-edit-{}", i).into()))
                                    .xsmall()
                                    .label("编辑")
                                    .on_click(move |_, _, app| {
                                        let val = s_edit.clone();
                                        let _ = h_edit.update(app, |v, cx| v.open_skill_form(Some(val), cx));
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("ai-skill-del-{}", i).into()))
                                    .ghost()
                                    .xsmall()
                                    .label("删除")
                                    .text_color(error_c())
                                    .on_click(move |_, _, app| {
                                        let id = sid_del.clone();
                                        let nm = sname_del.clone();
                                        let _ = h_del.update(app, |v, cx| v.ask_delete_skill(id, nm, sbuiltin, cx));
                                    }),
                            ),
                    );
                list = list.child(row);
            }
        }
        card("settings-ai-skills")
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(svg_icon(ICON_SKILLS, 16., text_c()))
                            .child(
                                Label::new("助手技能")
                                    .text_base()
                                    .text_color(text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .id("ai-skills-title"),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                secondary_btn("ai-skills-reset")
                                    .xsmall()
                                    .label("恢复默认")
                                    .on_click(move |_, _, app| {
                                        let _ = h_reset.update(app, |v, cx| v.ask_reset_builtin_skills(cx));
                                    }),
                            )
                            .child(
                                primary_btn("ai-skills-add")
                                    .xsmall()
                                    .label("+ 新增技能")
                                    .on_click(move |_, _, app| {
                                        let _ = h_add.update(app, |v, cx| v.open_skill_form(None, cx));
                                    }),
                            ),
                    ),
            )
            .child(
                Label::new("技能 = 按功能拆分的提示词指导。助手每轮会按用户话题自动加载命中的技能（其余只留目录，模型可用 load_skill 主动拉取）。改文案立即生效，无需重启。")
                    .text_sm()
                    .text_color(muted_c())
                    .id("ai-skills-desc"),
            )
            .when(!self.skill_status.is_empty() && !self.skill_form_open, |c| {
                c.child(
                    Label::new(self.skill_status.clone())
                        .text_xs()
                        .text_color(error_c())
                        .id("ai-skills-status"),
                )
            })
            .child(list)
            .into_any_element()
    }

    fn render_skill_form_modal(&self, this: &gpui_kit::Entity<Self>, _cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if !self.skill_form_open {
            return None;
        }
        let editing_existing = !self.skill_form_id.is_empty();
        let h_close = this.clone();
        let h_cancel = this.clone();
        let h_save = this.clone();
        let header = super::ui_style::modal_header(
            Label::new(if editing_existing { "编辑技能" } else { "新增技能" })
                .text_lg()
                .text_color(text_c())
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .id("skill-form-title"),
            super::ui_style::modal_close_btn("skill-form-close").on_click(move |_, _, app| {
                let _ = h_close.update(app, |v, cx| v.close_skill_form(cx));
            }),
        );
        let body = v_flex()
            .id("skill-form-body")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scrollbar()
            .px(px(24.))
            .py(px(16.))
            .gap(px(12.))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(Label::new("名称 *").text_xs().text_color(muted_c()).id("skill-form-name-label"))
                            .child(Input::new(&self.skill_form_name).id("skill-form-name").w_full()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(Label::new("ID（留空自动生成）").text_xs().text_color(muted_c()).id("skill-form-id-label"))
                            .child(
                                Input::new(&self.skill_form_id_input)
                                    .id("skill-form-id")
                                    .w_full()
                                    .font_family("monospace")
                                    .disabled(self.skill_form_builtin),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(Label::new("描述（目录里展示的一句话）").text_xs().text_color(muted_c()).id("skill-form-desc-label"))
                    .child(Input::new(&self.skill_form_desc).id("skill-form-desc").w_full()),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(Label::new("触发关键词（逗号分隔，命中即自动注入；不区分大小写）").text_xs().text_color(muted_c()).id("skill-form-keywords-label"))
                    .child(Input::new(&self.skill_form_keywords).id("skill-form-keywords").w_full().font_family("monospace")),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(Label::new("提示词全文 *（注入系统提示词的操作指导）").text_xs().text_color(muted_c()).id("skill-form-prompt-label"))
                    .child(
                        Textarea::new(&self.skill_form_prompt)
                            .w_full()
                            .h(px(220.))
                            .font_family("monospace"),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(Label::new("关联工具（逗号分隔，仅提示用）").text_xs().text_color(muted_c()).id("skill-form-tools-label"))
                            .child(Input::new(&self.skill_form_tools).id("skill-form-tools").w_full().font_family("monospace")),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(Label::new("关联知识条目 id（load_skill 时附带正文）").text_xs().text_color(muted_c()).id("skill-form-guides-label"))
                            .child(Input::new(&self.skill_form_guides).id("skill-form-guides").w_full().font_family("monospace")),
                    ),
            )
            .child({
                let h_enabled = this.clone();
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Switch::new("skill-form-enabled")
                            .checked(self.skill_form_enabled)
                            .on_click(move |checked, _, app| {
                                let c = *checked;
                                let _ = h_enabled.update(app, |v, cx| {
                                    v.skill_form_enabled = c;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(Label::new("启用").text_xs().text_color(text_c()).id("skill-form-enabled-label"))
            });
        let form = super::ui_style::modal_card("skill-form-modal")
            .w(px(640.))
            .max_h(px(760.))
            .child(header)
            .child(body)
            .child(super::ui_style::modal_footer(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .justify_end()
                    .when(!self.skill_status.is_empty(), |r| {
                        r.child(
                            Label::new(self.skill_status.clone())
                                .text_xs()
                                .text_color(error_c())
                                .id("skill-form-status"),
                        )
                    })
                    .child(
                        secondary_btn("skill-form-cancel")
                            .label("取消")
                            .on_click(move |_, _, app| {
                                let _ = h_cancel.update(app, |v, cx| v.close_skill_form(cx));
                            }),
                    )
                    .child(
                        primary_btn("skill-form-save")
                            .label("保存")
                            .on_click(move |_, _, app| {
                                let _ = h_save.update(app, |v, cx| v.save_skill_form(cx));
                            }),
                    ),
            ));
        Some(super::ui_style::modal_overlay("skill-form-overlay", form).into_any_element())
    }

    fn render_ai_form_modal(&self, this: &gpui_kit::Entity<Self>, _cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if !self.ai_form_open {
            return None;
        }
        let editing_existing = !self.ai_form_id.is_empty();
        let h_add = this.clone();
        let h_close = this.clone();
        let h_save = this.clone();
        let h_cancel = this.clone();
        let header = super::ui_style::modal_header(
            Label::new(if editing_existing { "编辑提供商" } else { "新增提供商" })
                .text_lg()
                .text_color(text_c())
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .id("ai-form-title"),
            super::ui_style::modal_close_btn("ai-form-close").on_click(move |_, _, app| {
                let _ = h_close.update(app, |v, cx| {
                    v.ai_form_open = false;
                    v.ai_status.clear();
                    cx.notify();
                });
            }),
        );
        let mut body = v_flex()
                    .id("ai-form-body")
                    .w_full()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scrollbar()
                    .px(px(24.))
                    .py(px(16.))
                    .gap(px(12.))
                .child(
                    h_flex().gap_3()
                        .child(
                            v_flex().flex_1().gap_1()
                                .child(Label::new("名称").text_xs().text_color(muted_c()).id("ai-form-name-label"))
                                .child(Input::new(&self.ai_form_name).id("ai-form-name").w_full()),
                        )
                        .child(
                            v_flex().flex_1().gap_1()
                                .child(Label::new("接口协议").text_xs().text_color(muted_c()).id("ai-form-proto-label"))
                                .child(self.d_ai_protocol.element("ai-form-protocol-select", 280.)),
                        ),
                )
                .child(
                    v_flex().flex_1().gap_1()
                        .child(Label::new("接口地址").text_xs().text_color(muted_c()).id("ai-form-url-label"))
                        .child(Input::new(&self.ai_form_base_url).id("ai-form-url").w_full())
                        .child(
                            Label::new("填到 /v1 这一层即可，请求端点由工具自动拼接；支持内网与本机地址")
                                .text_xs()
                                .text_color(muted_c())
                                .id("ai-form-url-hint"),
                        ),
                )
                .child(
                    v_flex().flex_1().gap_1()
                        .child(Label::new("apiKey").text_xs().text_color(muted_c()).id("ai-form-key-label"))
                        .child(Input::new(&self.ai_form_api_key).id("ai-form-key").w_full().mask_toggle())
                        .when(editing_existing, |p| {
                            let h_clear = this.clone();
                            p.child(
                                h_flex().gap_2().items_center()
                                    .child(Checkbox::new("ai-form-clear-key")
                                        .checked(self.ai_form_clear_key)
                                        .on_click(move |_, _, app| {
                                            let _ = h_clear.update(app, |v, cx| {
                                                v.ai_form_clear_key = !v.ai_form_clear_key;
                                                cx.notify();
                                            });
                                        }))
                                    .child(Label::new("清除已存密钥").text_xs().text_color(text_c()).id("ai-form-clear-label"))
                                    .child(
                                        Label::new(format!("已存 {}", if self.ai_form_mask.is_empty() { "（未设置）" } else { &self.ai_form_mask }))
                                            .text_xs()
                                            .text_color(muted_c())
                                            .id("ai-form-mask"),
                                    ),
                            )
                        }),
                )
                .child(
                    h_flex().justify_between().items_center()
                        .child(Label::new("模型（模型 ID 按网关实际命名自由填）").text_xs().text_color(muted_c()).id("ai-form-models-title"))
                        .child(
                            Button::new("ai-form-add-model")
                                .ghost()
                                .xsmall()
                                .label("+ 加一行")
                                .on_click(move |_, _, app| {
                                    let _ = h_add.update(app, |v, cx| v.add_ai_model_row(cx));
                                }),
                        ),
                );

            for i in 0..self.ai_form_model_count {
                let h_rm = this.clone();
                let h_vision = this.clone();
                let id_row = self.ai_form_models[i].id.clone();
                let label_row = self.ai_form_models[i].label.clone();
                let ctx_row = self.ai_form_models[i].ctx.clone();
                let out_row = self.ai_form_models[i].out.clone();
                let vision = self.ai_form_vision.get(i).copied().unwrap_or(false);
                body = body.child(
                    v_flex()
                        .id(ElementId::Name(format!("ai-model-row-{}", i).into()))
                        .gap_2()
                        .p_3()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(border_c())
                        .child(
                            h_flex().justify_between().items_center()
                                .child(Label::new(format!("模型 #{}", i + 1)).text_xs().text_color(text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD).id(ElementId::Name(format!("ai-model-row-title-{}", i).into())))
                                .when(self.ai_form_model_count > 1, |r| {
                                    r.child(
                                        Button::new(ElementId::Name(format!("ai-model-del-{}", i).into()))
                                            .ghost().xsmall().label("删除")
                                            .on_click(move |_, _, app| {
                                                let _ = h_rm.update(app, |v, cx| v.remove_ai_model_row(i, cx));
                                            }),
                                    )
                                }),
                        )
                        .child(
                            h_flex().gap_3()
                                .child(
                                    v_flex().flex_1().gap_1()
                                        .child(Label::new("模型 ID（必填）").text_xs().text_color(muted_c()).id(ElementId::Name(format!("ai-model-id-label-{}", i).into())))
                                        .child(Input::new(&id_row).w_full()),
                                )
                                .child(
                                    v_flex().flex_1().gap_1()
                                        .child(Label::new("显示名（可空）").text_xs().text_color(muted_c()).id(ElementId::Name(format!("ai-model-label-label-{}", i).into())))
                                        .child(Input::new(&label_row).w_full()),
                                ),
                        )
                        .child(
                            v_flex().gap_1()
                                .child(Label::new("上下文窗口（tokens）").text_xs().text_color(muted_c()).id(ElementId::Name(format!("ai-model-ctx-label-{}", i).into())))
                                .child(Input::new(&ctx_row).w(px(160.)))
                                .child(
                                    h_flex().gap_1().flex_wrap()
                                        .children(CONTEXT_PRESETS.iter().enumerate().map(|(pi, (label, val))| {
                                            let h = this.clone();
                                            let inp = ctx_row.clone();
                                            let val = val.to_string();
                                            Button::new(ElementId::Name(format!("ai-ctx-preset-{}-{}", i, pi).into()))
                                                .ghost().xsmall().label(*label)
                                                .on_click(move |_, _, app| {
                                                    let inp = inp.clone();
                                                    let val = val.clone();
                                                    let _ = h.update(app, |v, cx| {
                                                        v.set_input(&inp, &val, cx);
                                                        cx.notify();
                                                    });
                                                })
                                        })),
                                ),
                        )
                        .child(
                            v_flex().gap_1()
                                .child(Label::new("单次输出上限（tokens）").text_xs().text_color(muted_c()).id(ElementId::Name(format!("ai-model-out-label-{}", i).into())))
                                .child(Input::new(&out_row).w(px(160.)))
                                .child(
                                    h_flex().gap_1().flex_wrap()
                                        .children(OUTPUT_PRESETS.iter().enumerate().map(|(pi, (label, val))| {
                                            let h = this.clone();
                                            let inp = out_row.clone();
                                            let val = val.to_string();
                                            Button::new(ElementId::Name(format!("ai-out-preset-{}-{}", i, pi).into()))
                                                .ghost().xsmall().label(*label)
                                                .on_click(move |_, _, app| {
                                                    let inp = inp.clone();
                                                    let val = val.clone();
                                                    let _ = h.update(app, |v, cx| {
                                                        v.set_input(&inp, &val, cx);
                                                        cx.notify();
                                                    });
                                                })
                                        })),
                                ),
                        )
                        .child(
                            h_flex().gap_2().items_center()
                                .child(Switch::new(ElementId::Name(format!("ai-model-vision-{}", i).into()))
                                    .checked(vision)
                                    .on_click(move |checked, _, app| {
                                        let c = *checked;
                                        let _ = h_vision.update(app, |v, cx| {
                                            if let Some(slot) = v.ai_form_vision.get_mut(i) { *slot = c; }
                                            cx.notify();
                                        });
                                    }))
                                .child(Label::new("支持识图").text_xs().text_color(text_c()).id(ElementId::Name(format!("ai-model-vision-label-{}", i).into())))
                                .child(Label::new("开启后可给助手粘贴截图/图片排查问题").text_xs().text_color(muted_c()).id(ElementId::Name(format!("ai-model-vision-hint-{}", i).into()))),
                        ),
                );
            }

            let h_enabled = this.clone();
            let h_save = this.clone();
            let h_cancel = this.clone();
            body = body.child(
                    h_flex().gap_2().items_center()
                        .child({
                            let checked = self.ai_form_enabled;
                            let h = this.clone();
                            Switch::new("ai-form-enabled")
                                .checked(checked)
                                .on_click(move |c, _, app| {
                                    let c = *c;
                                    let _ = h.update(app, |v, cx| {
                                        v.ai_form_enabled = c;
                                        cx.notify();
                                    });
                                })
                        })
                        .child({
                            let _ = &h_enabled;
                            Label::new("启用该提供商").text_xs().text_color(text_c()).id("ai-form-enabled-label")
                        }),
            );
            let form = super::ui_style::modal_card("ai-form-modal")
                .w(px(640.))
                .max_h(px(760.))
                .child(header)
                .child(body)
                .child(super::ui_style::modal_footer(
            h_flex().gap(px(8.)).items_center()
                .when(!self.ai_status.is_empty(), |r| {
                    r.child(Label::new(self.ai_status.clone()).text_xs().text_color(error_c()).id("ai-form-status"))
                })
                .child(Button::new("ai-form-cancel").secondary().label("取消").on_click(move |_, _, app| {
                    let _ = h_cancel.update(app, |v, cx| {
                        v.ai_form_open = false;
                        v.ai_status.clear();
                        cx.notify();
                    });
                }))
                .child(Button::new("ai-form-save").primary().label("保存").on_click(move |_, _, app| {
                    let _ = h_save.update(app, |v, cx| v.save_ai_form(cx));
                })),
        ));
        let _ = editing_existing;
        Some(super::ui_style::modal_overlay("ai-form-overlay", form).into_any_element())
    }


    fn render_modals(&self, this: &gpui_kit::Entity<Self>, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let mut modals: Vec<gpui_kit::AnyElement> = Vec::new();

        if let Some((_edit_key, combo, _conflict_key, conflict_label)) = self.shortcut_conflict.clone() {
            let h_ok = this.clone();
            let h_cancel = this.clone();
            let h_close = this.clone();
            modals.push(
                super::ui_style::modal_overlay(
                    "shortcut-conflict-overlay",
                    super::ui_style::modal_card("shortcut-conflict-modal").w(px(420.))
                        .child(super::ui_style::modal_header(
                            Label::new(format!("「{}」正在使用此快捷键，是否覆盖？", conflict_label))
                                .text_lg().text_color(text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("shortcut-conflict-title"),
                            super::ui_style::modal_close_btn("shortcut-conflict-x").on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| v.resolve_shortcut_conflict(false, cx));
                            }),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new(format!("新快捷键：{}", combo))
                                .text_sm().text_color(muted_c()).id("shortcut-conflict-combo")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).justify_end()
                                .child(secondary_btn("shortcut-conflict-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| v.resolve_shortcut_conflict(false, cx));
                                }))
                                .child(primary_btn("shortcut-conflict-ok").label("覆盖").on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.resolve_shortcut_conflict(true, cx));
                                })),
                        )),
                ).into_any_element(),
            );
        }

        if self.shortcut_reset_confirm {
            let h_ok = this.clone();
            let h_cancel = this.clone();
            let h_close = this.clone();
            modals.push(
                super::ui_style::modal_overlay(
                    "shortcut-reset-overlay",
                    super::ui_style::modal_card("shortcut-reset-modal").w(px(400.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("恢复默认快捷键").id("shortcut-reset-title"),
                            super::ui_style::modal_close_btn("shortcut-reset-x").on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| { v.shortcut_reset_confirm = false; cx.notify(); });
                            }),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new("确定恢复所有快捷键为默认设置？")
                                .text_sm().text_color(text_c()).id("shortcut-reset-msg")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).justify_end()
                                .child(secondary_btn("shortcut-reset-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| { v.shortcut_reset_confirm = false; cx.notify(); });
                                }))
                                .child(primary_btn("shortcut-reset-ok").label("确认恢复").on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.reset_all_shortcuts(cx));
                                })),
                        )),
                ).into_any_element(),
            );
        }

        if self.backup_import_open {
            let h_cancel = this.clone();
            let h_ok = this.clone();
            let h_close = this.clone();
            modals.push(
                super::ui_style::modal_overlay(
                    "settings-backup-import-overlay",
                    super::ui_style::modal_card("settings-backup-import-modal").w(px(520.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("导入备份").id("settings-backup-import-title"),
                            super::ui_style::modal_close_btn("settings-backup-import-x").on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| { v.backup_import_open = false; cx.notify(); });
                            }),
                        ))
                        .child(v_flex().w_full().px(px(24.)).py(px(18.)).gap(px(12.))
                            .child(
                                v_flex().gap_1()
                                    .child(Label::new("备份文件路径（.stbackup）").text_xs().text_color(muted_c()).id("settings-backup-import-path-label"))
                                    .child(h_flex().gap_2().items_center()
                                        .child(Input::new(&self.backup_import_path).id("settings-backup-import-path").flex_1())
                                        .child(secondary_btn("settings-backup-import-pick").xsmall().label("选择文件").on_click(cx.listener(|v, _, _, cx| {
                                            v.open_path_picker("import", false, &["stbackup"], "选择备份文件 (.stbackup)", cx);
                                        })))),
                            )
                            .child(
                                v_flex().gap_1()
                                    .child(Label::new("导入模式").text_xs().text_color(muted_c()).id("settings-backup-import-mode-label"))
                                    .child(self.d_import_mode.element("settings-backup-import-mode", 240.)),
                            )
                            .child(
                                Label::new("导入将按所选模式写入 Lite 隔离库（不写生产库）；建议先导出当前数据备份。")
                                    .text_xs().text_color(color(0xf59e0b)).id("settings-backup-import-warning"),
                            ))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).justify_end()
                                .child(secondary_btn("settings-backup-import-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| { v.backup_import_open = false; cx.notify(); });
                                }))
                                .child(primary_btn("settings-backup-import-confirm").label("确认导入").on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.import_backup(cx));
                                })),
                        )),
                ).into_any_element(),
            );
        }

        if self.disk_confirm_delete {
            let h_cancel = this.clone();
            let h_ok = this.clone();
            let h_close = this.clone();
            let selected = total_selected_size(&self.disk_items);
            modals.push(
                super::ui_style::modal_overlay(
                    "settings-disk-confirm-overlay",
                    super::ui_style::modal_card("settings-disk-confirm-modal").w(px(480.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("清理已选项目").id("settings-disk-confirm-title"),
                            super::ui_style::modal_close_btn("settings-disk-confirm-x").on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| { v.disk_confirm_delete = false; cx.notify(); });
                            }),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new(format!(
                                "将永久删除 {} 项，释放约 {}。{}",
                                self.disk_items.iter().filter(|i| i.checked).count(),
                                format_bytes(selected),
                                if self.disk_non_tmp_step { "非 /tmp 目录需二次确认，请核对清单后再次确认。" } else { "此操作不可撤销。" }
                            ))
                            .text_sm().text_color(text_c()).id("settings-disk-confirm-desc")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).justify_end()
                                .child(secondary_btn("settings-disk-confirm-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| { v.disk_confirm_delete = false; cx.notify(); });
                                }))
                                .child(danger_btn("settings-disk-confirm-ok").label("确认永久删除").on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.delete_disk_selected(cx));
                                })),
                        )),
                ).into_any_element(),
            );
        }

        if let Some((del_id, del_name, del_builtin)) = self.skill_delete_confirm.clone() {
            let _ = del_id;
            let h_ok = this.clone();
            let h_cancel = this.clone();
            let h_close = this.clone();
            let msg = if del_builtin {
                format!("确定删除技能「{}」吗？内置技能删除后可用「恢复默认」找回。", del_name)
            } else {
                format!("确定删除技能「{}」吗？", del_name)
            };
            modals.push(
                super::ui_style::modal_overlay(
                    "skill-delete-overlay",
                    super::ui_style::modal_card("skill-delete-modal").w(px(440.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("删除技能").id("skill-delete-title"),
                            super::ui_style::modal_close_btn("skill-delete-x").on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| { v.skill_delete_confirm = None; cx.notify(); });
                            }),
                        ))
                        .child(div().px(px(24.)).py(px(18.))
                            .child(Label::new(msg).text_sm().text_color(text_c()).id("skill-delete-msg")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).justify_end()
                                .child(secondary_btn("skill-delete-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| { v.skill_delete_confirm = None; cx.notify(); });
                                }))
                                .child(danger_btn("skill-delete-ok").label("删除").on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.confirm_delete_skill(cx));
                                })),
                        )),
                ).into_any_element(),
            );
        }

        if self.skill_reset_confirm {
            let h_ok = this.clone();
            let h_cancel = this.clone();
            let h_close = this.clone();
            modals.push(
                super::ui_style::modal_overlay(
                    "skill-reset-overlay",
                    super::ui_style::modal_card("skill-reset-modal").w(px(460.))
                        .child(super::ui_style::modal_header(
                            super::ui_style::modal_title("恢复默认技能").id("skill-reset-title"),
                            super::ui_style::modal_close_btn("skill-reset-x").on_click(move |_, _, app| {
                                let _ = h_close.update(app, |v, cx| { v.skill_reset_confirm = false; cx.notify(); });
                            }),
                        ))
                        .child(div().px(px(24.)).py(px(18.)).flex().flex_col().gap_2()
                            .child(Label::new("恢复全部内置技能的默认文案？你自己写的技能不受影响。")
                                .text_sm().text_color(text_c()).id("skill-reset-msg"))
                            .child(Label::new("内置技能的停用状态也会被清除；用户自建技能保持不变。")
                                .text_xs().text_color(muted_c()).id("skill-reset-hint")))
                        .child(super::ui_style::modal_footer(
                            h_flex().gap(px(8.)).justify_end()
                                .child(secondary_btn("skill-reset-cancel").label("取消").on_click(move |_, _, app| {
                                    let _ = h_cancel.update(app, |v, cx| { v.skill_reset_confirm = false; cx.notify(); });
                                }))
                                .child(primary_btn("skill-reset-ok").label("确认恢复").on_click(move |_, _, app| {
                                    let _ = h_ok.update(app, |v, cx| v.confirm_reset_builtin_skills(cx));
                                })),
                        )),
                ).into_any_element(),
            );
        }

        if let Some(skill_modal) = self.render_skill_form_modal(this, cx) {
            modals.push(skill_modal);
        }

        if let Some(ai_modal) = self.render_ai_form_modal(this, cx) {
            modals.push(ai_modal);
        }
        if let Some(m) = render_file_picker(&self.picker, cx) {
            modals.push(m);
        }
        modals
    }
}

impl SettingsView {
    fn open_path_picker(&mut self, target: &'static str, directories: bool, filters: &[&str], title: &'static str, cx: &mut Context<Self>) {
        let existing = match target {
            "import" => self.backup_import_path.read(cx).value().to_string(),
            "auto" => self.auto_backup_path.read(cx).value().to_string(),
            _ => String::new(),
        };
        self.picker_target = Some(target.to_string());
        self.picker.open(title, directories, filters, &existing);
        cx.notify();
    }
}

impl FilePickerHost for SettingsView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let p = path.to_string_lossy().to_string();
        match self.picker_target.take().as_deref() {
            Some("import") => {
                self.set_input(&self.backup_import_path, &p, cx);
                self.backup_export_status = format!("已选择备份文件: {}", p);
                self.status = self.backup_export_status.clone();
            }
            Some("auto") => {
                self.set_input(&self.auto_backup_path, &p, cx);
                self.save_auto_backup_with_path(p, cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn settings_tabs_match_original_desktop_order() {
        let keys: Vec<&str> = SettingsTab::ALL.iter().map(|t| t.key()).collect();
        assert_eq!(keys, vec!["general", "notifications", "shortcuts", "ai", "data", "remote", "about"]);
        let labels: Vec<&str> = SettingsTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, vec!["通用", "通知", "快捷键", "AI 模型", "数据与维护", "远程访问", "关于"]);
        assert_eq!(SettingsTab::from_key("ai"), Some(SettingsTab::Ai));
        assert_eq!(SettingsTab::from_key("nope"), None);
    }

    #[test]
    fn reminder_display_formatting_matches_original() {
        assert_eq!(format_reminder_time(5), "5分钟");
        assert_eq!(format_reminder_time(60), "1小时");
        assert_eq!(format_reminder_time(90), "1小时30分钟");
        assert_eq!(format_reminder_time(1440), "1天");
    }

    #[test]
    fn shortcuts_defaults_and_json_roundtrip() {
        let items = default_shortcuts();
        assert_eq!(items.len(), 15);
        assert_eq!(items[0].key, "new_task");
        assert_eq!(items[0].shortcut, "CmdOrCtrl+N");
        let json_str = shortcuts_json(&items);
        let v: Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(v["new_task"], "CmdOrCtrl+N");
        assert_eq!(v["nav:devtools"], "CmdOrCtrl+8");
    }

    #[test]
    fn token_formatting_is_friendly() {
        assert_eq!(format_tokens(1_048_576), "1.0M");
        assert_eq!(format_tokens(131_072), "128K");
        assert_eq!(format_tokens(512), "512");
    }

    #[test]
    fn skill_helpers_match_original_list_semantics() {
        assert_eq!(
            skill_split_list("部署配置, maven，产物 , "),
            vec!["部署配置".to_string(), "maven".to_string(), "产物".to_string()]
        );
        assert!(skill_split_list("  ").is_empty());
        assert_eq!(skill_join_list(&json!("[\"a\",\"b\"]")), "a, b");
        assert_eq!(skill_join_list(&json!(["x", "y"])), "x, y");
        assert_eq!(skill_join_list(&json!("")), "");
        assert_eq!(skill_join_list(&Value::Null), "");
    }

    #[test]
    fn skill_summary_truncates_and_falls_back_to_prompt() {
        assert_eq!(skill_summary("描述", "提示词", 10), "描述");
        assert_eq!(skill_summary("", "a\nb  c", 10), "a b c");
        assert_eq!(skill_summary("", "abcdefghijkl", 5), "abcde…");
    }
}
