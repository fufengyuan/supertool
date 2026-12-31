//! 对齐原版 `src/layouts/MainLayout.vue` + `src/styles.css` 的 supertool 默认深色主题与侧栏菜单。

use gpui_kit::{Hsla, Rgba};
use gpui_kit::component::theme::{Theme, ThemeMode};

/// 原版 supertool 主题主色（近似 oklch → sRGB）
pub fn hex_color(hex: u32) -> Hsla {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

pub const BASE_100: u32 = 0x1b2130;
pub const BASE_200: u32 = 0x232a3b;
pub const BASE_300: u32 = 0x2e3648;
pub const BASE_CONTENT: u32 = 0xdce3ec;
pub const PRIMARY: u32 = 0x5fc8f5;
pub const MUTED: u32 = 0x8b99ad;

/// 启动时把 gpui-kit 全局主题切到原版 supertool 深色主题。
pub fn apply_original_theme(cx: &mut gpui_kit::App) {
    let prefs = UiPrefs::default();
    apply_theme_with_prefs(cx, &prefs);
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UiPrefs {
    /// 当前主题 id（对应 `ui_style::THEME_PRESETS`，默认 supertool 科技风）
    #[serde(default = "default_theme")]
    pub theme: String,
    /// 旧字段，保留用于兼容旧 `lite_settings.json`；保存时与 theme 同步
    #[serde(default)]
    pub light_theme: bool,
    #[serde(default = "default_terminal_font_size")]
    pub terminal_font_size: f32,
    #[serde(default = "default_ai_prompt")]
    pub ai_system_prompt: String,
    #[serde(default = "default_ai_temperature")]
    pub ai_temperature: String,
    #[serde(default = "default_ai_max_tokens")]
    pub ai_max_tokens: String,
    /// 界面语言：zh-CN | en-US
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_theme() -> String { "supertool".into() }
fn default_language() -> String { "zh-CN".into() }
fn default_terminal_font_size() -> f32 { 14.0 }
fn default_ai_prompt() -> String { "你是 SuperTool 运维助手，回答简洁专业。".into() }
fn default_ai_temperature() -> String { "0.7".into() }
fn default_ai_max_tokens() -> String { "2048".into() }

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            light_theme: false,
            terminal_font_size: default_terminal_font_size(),
            ai_system_prompt: default_ai_prompt(),
            ai_temperature: default_ai_temperature(),
            ai_max_tokens: default_ai_max_tokens(),
            language: default_language(),
        }
    }
}

pub fn prefs_path(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("lite_settings.json")
}

fn parse_prefs(raw: &str) -> Option<UiPrefs> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let mut prefs: UiPrefs = serde_json::from_value(value.clone()).ok()?;
    // 旧版只有 light_theme 布尔值（无 theme 字段）：映射为 cupcake / supertool，避免用户设置丢失
    if value.get("theme").is_none() {
        prefs.theme = if prefs.light_theme { "cupcake".into() } else { "supertool".into() };
    }
    if prefs.theme.trim().is_empty() {
        prefs.theme = if prefs.light_theme { "cupcake".into() } else { "supertool".into() };
    }
    if prefs.language.trim().is_empty() {
        prefs.language = default_language();
    }
    if prefs.terminal_font_size <= 0.0 {
        prefs.terminal_font_size = default_terminal_font_size();
    }
    let preset = crate::ui_style::find_theme(&prefs.theme);
    prefs.theme = preset.id.to_string();
    prefs.light_theme = !preset.dark;
    Some(prefs)
}

pub fn load_prefs(dir: &std::path::Path) -> UiPrefs {
    std::fs::read_to_string(prefs_path(dir))
        .ok()
        .and_then(|s| parse_prefs(&s))
        .or_else(|| {
            // 兼容早期内部预览文件名
            std::fs::read_to_string(dir.join("lite_ui_prefs.json"))
                .ok()
                .and_then(|s| parse_prefs(&s))
        })
        .unwrap_or_default()
}

pub fn terminal_metrics(font_size: f32) -> (f32, f32, f32) {
    let f = font_size.clamp(10.0, 24.0);
    (f, (f * 20.0 / 14.0 * 10.0).round() / 10.0, f * 8.5 / 14.0)
}

pub fn term_grid_for_bounds(width: f32, height: f32, font_size: f32) -> (usize, usize) {
    let (_, lh, cw) = terminal_metrics(font_size);
    let cols = ((width / cw).floor() as usize).max(20);
    let rows = ((height / lh).floor() as usize).max(5);
    (rows, cols)
}

#[cfg(test)]
mod prefs_tests {
    use super::*;

    #[test]
    fn prefs_roundtrip_and_light_settings_filename() {
        let dir = std::env::temp_dir().join(format!("lite-prefs-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_prefs(&dir), UiPrefs::default());
        let mut p = UiPrefs::default();
        p.theme = "cupcake".into();
        p.light_theme = true;
        p.language = "en-US".into();
        p.terminal_font_size = 16.0;
        p.ai_temperature = "0.4".into();
        save_prefs(&dir, &p).unwrap();
        assert!(prefs_path(&dir).file_name().unwrap() == "lite_settings.json");
        assert_eq!(load_prefs(&dir), p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_prefs_without_theme_map_light_to_cupcake() {
        let dir = std::env::temp_dir().join(format!("lite-prefs-legacy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(prefs_path(&dir), r#"{"light_theme":true,"terminal_font_size":14.0,"ai_system_prompt":"x","ai_temperature":"0.7","ai_max_tokens":"2048"}"#).unwrap();
        let p = load_prefs(&dir);
        assert_eq!(p.theme, "cupcake");
        assert!(p.light_theme);
        assert_eq!(p.language, "zh-CN");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_catalog_has_all_ten_original_themes() {
        assert_eq!(crate::ui_style::THEME_PRESETS.len(), 10);
        let ids: Vec<&str> = crate::ui_style::THEME_PRESETS.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec!["supertool", "cyber", "obsidian", "ocean", "aurora", "daylight", "sand", "mist", "cupcake", "sunset"]);
        let light_count = crate::ui_style::THEME_PRESETS.iter().filter(|t| !t.dark).count();
        assert_eq!(light_count, 5);
    }

    #[test]
    fn font_size_changes_cell_and_grid_metrics() {
        let (f12, lh12, cw12) = terminal_metrics(12.0);
        let (f18, lh18, cw18) = terminal_metrics(18.0);
        assert_eq!(f12, 12.0);
        assert!(cw18 > cw12 && lh18 > lh12);
        let (r1, c1) = term_grid_for_bounds(850.0, 600.0, 12.0);
        let (r2, c2) = term_grid_for_bounds(850.0, 600.0, 18.0);
        assert!(c2 < c1 && r2 < r1, "字号变大行列数应减少");
    }
}

pub fn save_prefs(dir: &std::path::Path, prefs: &UiPrefs) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let s = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    std::fs::write(prefs_path(dir), s).map_err(|e| e.to_string())
}

fn blend_hex(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |ca: u32, cb: u32| -> u32 {
        ((ca as f32) * (1.0 - t) + (cb as f32) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix((a >> 16) & 0xff, (b >> 16) & 0xff) << 16)
        | (mix((a >> 8) & 0xff, (b >> 8) & 0xff) << 8)
        | mix(a & 0xff, b & 0xff)
}

/// 对齐原版 daisyUI 主题色板：把 `prefs.theme` 对应的 10 套主题应用到 gpui-kit。
pub fn apply_theme_with_prefs(cx: &mut gpui_kit::App, prefs: &UiPrefs) {
    let preset = crate::ui_style::find_theme(&prefs.theme);
    crate::ui_style::set_theme_index(crate::ui_style::theme_index(preset.id));
    let light = !preset.dark;
    Theme::change(if light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
    let primary_hover = if light {
        blend_hex(preset.primary, 0x000000, 0.12)
    } else {
        blend_hex(preset.primary, 0xffffff, 0.16)
    };
    let primary_active = if light {
        blend_hex(preset.primary, 0x000000, 0.22)
    } else {
        blend_hex(preset.primary, 0x000000, 0.18)
    };
    let button_bg = if light { 0xffffff } else { preset.base_300 };
    let button_hover = if light { preset.base_200 } else { blend_hex(preset.base_300, 0xffffff, 0.10) };
    let button_active = if light { preset.base_300 } else { blend_hex(preset.base_300, 0xffffff, 0.18) };
    let button_secondary = if light { blend_hex(preset.base_300, preset.base_100, 0.45) } else { blend_hex(preset.base_300, preset.base_100, 0.35) };
    Theme::update(cx, |theme| {
        theme.colors.background = hex_color(preset.base_200);
        theme.colors.border = hex_color(preset.base_300);
        theme.colors.foreground = hex_color(preset.base_content);
        theme.colors.primary = hex_color(preset.primary);
        theme.colors.primary_foreground = hex_color(preset.primary_content);
        theme.colors.accent = hex_color(preset.secondary);
        theme.colors.button_primary = hex_color(preset.primary);
        theme.colors.button_primary_foreground = hex_color(preset.primary_content);
        theme.colors.button_primary_hover = hex_color(primary_hover);
        theme.colors.button_primary_active = hex_color(primary_active);
        theme.colors.button = hex_color(button_bg);
        theme.colors.button_foreground = hex_color(preset.base_content);
        theme.colors.button_hover = hex_color(button_hover);
        theme.colors.button_active = hex_color(button_active);
        theme.colors.button_secondary = hex_color(button_secondary);
        theme.colors.button_secondary_foreground = hex_color(preset.base_content);
        theme.colors.button_secondary_hover = hex_color(button_hover);
        theme.colors.button_secondary_active = hex_color(button_active);
        theme.colors.danger = hex_color(preset.error);
        theme.colors.danger_foreground = hex_color(0xffffff);
        theme.radius = gpui_kit::px(8.);
        theme.font_size = gpui_kit::px(14.);
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// 已在 Lite 原生实现
    Implemented { nav: u8 },
    /// 原版有入口；Lite 验证版由原版/Web 承接，点击显示清晰说明
    Handoff { label: &'static str, reason: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: &'static str,
    /// 对应 src/features/navIconColors.ts 中的 viewId
    pub view_id: &'static str,
    pub kind: MenuKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuGroup {
    pub label: &'static str,
    pub items: &'static [MenuItem],
}

/// 与 `src/layouts/MainLayout.vue` navGroups 顺序/分组/名称完全一致（zh-CN）。
pub const SIDEBAR_GROUPS: &[MenuGroup] = &[
    MenuGroup {
        label: "业务",
        items: &[
            MenuItem { label: "综合看板", view_id: "dashboard", kind: MenuKind::Implemented { nav: 0 } },
            MenuItem { label: "任务", view_id: "todo", kind: MenuKind::Implemented { nav: 1 } },
            MenuItem {
                label: "消息", view_id: "im",
                kind: MenuKind::Handoff {
                    label: "消息（局域网聊天）",
                    reason: "含 WebRTC 音视频通话、摄像头与 181 处 AppHandle 耦合，由原版 SuperTool / Web 端承接，Lite 不原生重写。",
                },
            },
        ],
    },
    MenuGroup {
        label: "运维",
        items: &[
            MenuItem { label: "服务器", view_id: "servers", kind: MenuKind::Implemented { nav: 2 } },
            MenuItem { label: "CI/CD", view_id: "cicd", kind: MenuKind::Implemented { nav: 9 } },
            MenuItem { label: "日志聚合", view_id: "log-aggregator", kind: MenuKind::Implemented { nav: 11 } },
            MenuItem { label: "Nginx", view_id: "nginx", kind: MenuKind::Implemented { nav: 15 } },
        ],
    },
    MenuGroup {
        label: "开发",
        items: &[
            MenuItem { label: "数据库", view_id: "database", kind: MenuKind::Implemented { nav: 3 } },
            MenuItem { label: "开发工具", view_id: "devtools", kind: MenuKind::Implemented { nav: 21 } },
            MenuItem { label: "笔记", view_id: "notes", kind: MenuKind::Implemented { nav: 16 } },
            MenuItem { label: "Git 仓库", view_id: "git", kind: MenuKind::Implemented { nav: 10 } },
        ],
    },
    MenuGroup {
        label: "安全",
        items: &[
            MenuItem { label: "MFA", view_id: "mfa", kind: MenuKind::Implemented { nav: 20 } },
            MenuItem { label: "VPN", view_id: "vpn", kind: MenuKind::Implemented { nav: 22 } },
        ],
    },
];

/// 与 `src/features/navIconColors.ts` 对齐的图标底色（显示用；图标本身用 gpui-kit 标准图标）
pub fn nav_icon_color(view_id: &str) -> u32 {
    match view_id {
        "dashboard" => 0x3b82f6,
        "todo" => 0x10b981,
        "servers" => 0x06b6d4,
        "cicd" => 0x8b5cf6,
        "log-aggregator" => 0x64748b,
        "nginx" => 0x14b8a6,
        "database" => 0x0ea5e9,
        "devtools" => 0xf43f5e,
        "notes" => 0x84cc16,
        "git" => 0xfb923c,
        "mfa" => 0xef4444,
        "vpn" => 0xa855f7,
        "assistant" => 0xd946ef,
        "more" | "settings" => 0x6366f1,
        _ => 0x94a3b8,
    }
}

pub fn nav_icon(view_id: &str) -> gpui_kit::component::IconName {
    use gpui_kit::component::IconName;
    match view_id {
        "dashboard" => IconName::LayoutDashboard,
        "todo" => IconName::CircleCheck,
        "im" => IconName::Inbox,
        "servers" => IconName::HardDrive,
        "cicd" => IconName::Play,
        "log-aggregator" => IconName::FileText,
        "nginx" => IconName::Globe,
        "database" => IconName::File,
        "devtools" => IconName::SquareTerminal,
        "notes" => IconName::BookOpen,
        "git" => IconName::Folder,
        "mfa" => IconName::CircleAlert,
        "vpn" => IconName::Network,
        "assistant" => IconName::Bot,
        _ => IconName::Settings,
    }
}

pub fn nav_chip_bg(view_id: &str, active: bool) -> Hsla {
    let mut c = hex_color(nav_icon_color(view_id));
    c.a = if active { 0.27 } else { 0.12 };
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_matches_original_groups_order_and_labels() {
        assert_eq!(SIDEBAR_GROUPS.len(), 4);
        assert_eq!(SIDEBAR_GROUPS[0].label, "业务");
        assert_eq!(SIDEBAR_GROUPS[1].label, "运维");
        assert_eq!(SIDEBAR_GROUPS[2].label, "开发");
        assert_eq!(SIDEBAR_GROUPS[3].label, "安全");
        let all: Vec<&str> = SIDEBAR_GROUPS.iter().flat_map(|g| g.items.iter().map(|i| i.label)).collect();
        assert_eq!(
            all,
            vec!["综合看板", "任务", "消息", "服务器", "CI/CD", "日志聚合", "Nginx", "数据库", "开发工具", "笔记", "Git 仓库", "MFA", "VPN"]
        );
        // 已实现入口必须唯一且覆盖 4 个核心模块
        let implemented: Vec<u8> = SIDEBAR_GROUPS.iter().flat_map(|g| g.items.iter()).filter_map(|i| match i.kind { MenuKind::Implemented { nav } => Some(nav), _ => None }).collect();
        assert_eq!(implemented, vec![0, 1, 2, 9, 11, 15, 3, 21, 16, 10, 20, 22]);
    }
}
