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
    pub light_theme: bool,
    pub terminal_font_size: f32,
    pub ai_system_prompt: String,
    pub ai_temperature: String,
    pub ai_max_tokens: String,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            light_theme: false,
            terminal_font_size: 14.0,
            ai_system_prompt: "你是 SuperTool 运维助手，回答简洁专业。".into(),
            ai_temperature: "0.7".into(),
            ai_max_tokens: "2048".into(),
        }
    }
}

pub fn prefs_path(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("lite_settings.json")
}

pub fn load_prefs(dir: &std::path::Path) -> UiPrefs {
    std::fs::read_to_string(prefs_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .or_else(|| {
            // 兼容早期内部预览文件名
            std::fs::read_to_string(dir.join("lite_ui_prefs.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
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
        p.light_theme = true;
        p.terminal_font_size = 16.0;
        p.ai_temperature = "0.4".into();
        save_prefs(&dir, &p).unwrap();
        assert!(prefs_path(&dir).file_name().unwrap() == "lite_settings.json");
        assert_eq!(load_prefs(&dir), p);
        let _ = std::fs::remove_dir_all(&dir);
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

/// 对齐原版 supertool（深色科技）或 cupcake（浅色薄荷绿）主题。
pub fn apply_theme_with_prefs(cx: &mut gpui_kit::App, prefs: &UiPrefs) {
    crate::ui_style::set_light_mode(prefs.light_theme);
    if prefs.light_theme {
        Theme::change(ThemeMode::Light, None, cx);
        Theme::update(cx, |theme| {
            theme.colors.background = hex_color(0xfaf7f5);
            theme.colors.border = hex_color(0xe7e2de);
            theme.colors.foreground = hex_color(0x4b4453);
            theme.colors.primary = hex_color(0x65c3c8);
            theme.colors.primary_foreground = hex_color(0x0f2c2d);
            theme.colors.accent = hex_color(0x65c3c8);
            theme.colors.button_primary = hex_color(0x65c3c8);
            theme.colors.button_primary_foreground = hex_color(0x0f2c2d);
            theme.colors.button_primary_hover = hex_color(0x4fb0b5);
            theme.colors.button_primary_active = hex_color(0x439da2);
            theme.colors.button = hex_color(0xffffff);
            theme.colors.button_foreground = hex_color(0x4b4453);
            theme.colors.button_hover = hex_color(0xefeae6);
            theme.colors.button_active = hex_color(0xe4ddd7);
            theme.colors.button_secondary = hex_color(0xefeae6);
            theme.colors.button_secondary_foreground = hex_color(0x4b4453);
            theme.colors.button_secondary_hover = hex_color(0xe5dfd9);
            theme.radius = gpui_kit::px(8.);
            theme.font_size = gpui_kit::px(14.);
        });
    } else {
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::update(cx, |theme| {
            theme.colors.background = hex_color(BASE_200);
            theme.colors.border = hex_color(BASE_300);
            theme.colors.foreground = hex_color(BASE_CONTENT);
            theme.colors.primary = hex_color(PRIMARY);
            theme.colors.primary_foreground = hex_color(0x0b1220);
            theme.colors.accent = hex_color(PRIMARY);
            theme.colors.button_primary = hex_color(PRIMARY);
            theme.colors.button_primary_foreground = hex_color(0x0b1220);
            theme.colors.button_primary_hover = hex_color(0x7dd6f8);
            theme.colors.button_primary_active = hex_color(0x3cb2e5);
            theme.colors.button = hex_color(0x2e3648);
            theme.colors.button_foreground = hex_color(0xdce3ec);
            theme.colors.button_hover = hex_color(0x3b465e);
            theme.colors.button_active = hex_color(0x48556f);
            theme.colors.button_secondary = hex_color(0x30394d);
            theme.colors.button_secondary_foreground = hex_color(0xdce3ec);
            theme.colors.button_secondary_hover = hex_color(0x3d4861);
            theme.colors.button_secondary_active = hex_color(0x47536d);
            theme.colors.danger = hex_color(0xb91c1c);
            theme.colors.danger_foreground = hex_color(0xffffff);
            theme.radius = gpui_kit::px(8.);
            theme.font_size = gpui_kit::px(14.);
        });
    }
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
