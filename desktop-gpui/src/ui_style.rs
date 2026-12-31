//! 对齐原版 daisyUI 卡片/容器/工具栏视觉（base-100 卡片 + base-300 边框 + 8px 圆角 + 16px 内边距）。
//!
//! 主题色板与 `src/styles.css` 的 10 套 daisyUI 主题一一对应；`theme` 模块把
//! 当前色板同步到 gpui-kit 的 `Theme`，本模块为各视图提供背景/卡片/边框/文字/主色 token。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::{h_flex, v_flex, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{ElementId, Hsla, IntoElement, InteractiveElement, Rgba, Styled, div, px};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CARD_BG: u32 = 0x1b2130;
pub const PAGE_BG: u32 = 0x232a3b;
pub const BORDER: u32 = 0x2e3648;
pub const TEXT: u32 = 0xdce3ec;
pub const MUTED: u32 = 0x8b99ad;

/// 一套主题色板（字段与原版 `SettingsView.vue` 的 `themeOptions` / `styles.css` 对齐）。
#[derive(Clone, Copy, Debug)]
pub struct ThemePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub dark: bool,
    /// 选择器色板预览：[底色, 主色, 辅色]
    pub preview: [u32; 3],
    pub base_100: u32,
    pub base_200: u32,
    pub base_300: u32,
    pub base_content: u32,
    pub muted: u32,
    pub primary: u32,
    pub primary_content: u32,
    pub secondary: u32,
    pub accent: u32,
    pub error: u32,
}

/// 10 套主题（顺序与 `src/utils/theme.ts::THEME_ORDER` 一致）。
pub const THEME_PRESETS: [ThemePreset; 10] = [
    ThemePreset {
        id: "supertool", label: "科技风", dark: true,
        preview: [0x0b1220, 0x4f9cf9, 0x8b5cf6],
        base_100: 0x1b2130, base_200: 0x232a3b, base_300: 0x2e3648,
        base_content: 0xdce3ec, muted: 0x8b99ad,
        primary: 0x5fc8f5, primary_content: 0x0b1220, secondary: 0x8b5cf6, accent: 0xf472b6,
        error: 0xb91c1c,
    },
    ThemePreset {
        id: "cyber", label: "赛博霓虹", dark: true,
        preview: [0x0b0614, 0xff2ea6, 0x22d3ee],
        base_100: 0x150b24, base_200: 0x0b0614, base_300: 0x2b1b40,
        base_content: 0xece4f5, muted: 0xa18fb8,
        primary: 0xff2ea6, primary_content: 0x0b0614, secondary: 0x22d3ee, accent: 0x84f05e,
        error: 0xf87171,
    },
    ThemePreset {
        id: "obsidian", label: "曜石金", dark: true,
        preview: [0x0b0b0d, 0xf5b942, 0xf97316],
        base_100: 0x16161a, base_200: 0x0b0b0d, base_300: 0x28282e,
        base_content: 0xe8e2d6, muted: 0x9a9488,
        primary: 0xf5b942, primary_content: 0x201a0a, secondary: 0xb9c0d0, accent: 0xf97316,
        error: 0xdc2626,
    },
    ThemePreset {
        id: "ocean", label: "深海", dark: true,
        preview: [0x0a1a1f, 0x2dd4bf, 0x38bdf8],
        base_100: 0x0f252c, base_200: 0x0a1a1f, base_300: 0x1c3b44,
        base_content: 0xd9f0ee, muted: 0x8db3b3,
        primary: 0x2dd4bf, primary_content: 0x08201d, secondary: 0x38bdf8, accent: 0xa3e635,
        error: 0xf87171,
    },
    ThemePreset {
        id: "aurora", label: "极光浅色", dark: false,
        preview: [0xf5f8fc, 0x0ea5e9, 0x7c3aed],
        base_100: 0xffffff, base_200: 0xf5f8fc, base_300: 0xdce5f0,
        base_content: 0x1e293b, muted: 0x64748b,
        primary: 0x0ea5e9, primary_content: 0xffffff, secondary: 0x7c3aed, accent: 0x14b8a6,
        error: 0xdc2626,
    },
    ThemePreset {
        id: "daylight", label: "日光白", dark: false,
        preview: [0xfcfdff, 0x4f46e5, 0x0ea5e9],
        base_100: 0xffffff, base_200: 0xfcfdff, base_300: 0xe2e8f0,
        base_content: 0x1e1b3a, muted: 0x6b7280,
        primary: 0x4f46e5, primary_content: 0xffffff, secondary: 0x0ea5e9, accent: 0xf59e0b,
        error: 0xdc2626,
    },
    ThemePreset {
        id: "sand", label: "暖砂纸", dark: false,
        preview: [0xfaf6ee, 0xb45309, 0x0f766e],
        base_100: 0xfffdf8, base_200: 0xfaf6ee, base_300: 0xe8dfd0,
        base_content: 0x3b2f24, muted: 0x8a7a68,
        primary: 0xb45309, primary_content: 0xfffaf0, secondary: 0x0f766e, accent: 0xd97706,
        error: 0xdc2626,
    },
    ThemePreset {
        id: "mist", label: "雾青", dark: false,
        preview: [0xf6fbf9, 0x0f766e, 0x2563eb],
        base_100: 0xffffff, base_200: 0xf6fbf9, base_300: 0xd9ece6,
        base_content: 0x19302e, muted: 0x627c78,
        primary: 0x0f766e, primary_content: 0xffffff, secondary: 0x2563eb, accent: 0xf59e0b,
        error: 0xdc2626,
    },
    ThemePreset {
        id: "cupcake", label: "浅色薄荷", dark: false,
        preview: [0xfaf7f5, 0x65c3c8, 0xef9fbc],
        base_100: 0xffffff, base_200: 0xfaf7f5, base_300: 0xe7e2de,
        base_content: 0x4b4453, muted: 0x7a7285,
        primary: 0x65c3c8, primary_content: 0x0f2c2d, secondary: 0xef9fbc, accent: 0xf472b6,
        error: 0xdc2626,
    },
    ThemePreset {
        id: "sunset", label: "深色暖阳", dark: true,
        preview: [0x1f1a2e, 0xff865b, 0xffd166],
        base_100: 0x2a2340, base_200: 0x1f1a2e, base_300: 0x3b3156,
        base_content: 0xf6ecff, muted: 0xb8a8cf,
        primary: 0xff865b, primary_content: 0x2b1208, secondary: 0xffd166, accent: 0xffb3c1,
        error: 0xf87171,
    },
];

pub fn theme_index(id: &str) -> usize {
    THEME_PRESETS.iter().position(|t| t.id == id).unwrap_or(0)
}

pub fn find_theme(id: &str) -> &'static ThemePreset {
    &THEME_PRESETS[theme_index(id)]
}

static ACTIVE_THEME: AtomicUsize = AtomicUsize::new(0);

pub fn set_theme_index(index: usize) {
    ACTIVE_THEME.store(index.min(THEME_PRESETS.len() - 1), Ordering::Relaxed);
}

pub fn active_theme() -> &'static ThemePreset {
    &THEME_PRESETS[ACTIVE_THEME.load(Ordering::Relaxed) % THEME_PRESETS.len()]
}

pub fn color(hex: u32) -> Hsla {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

/// 原版卡片容器：base-100 底色 + base-300 1px 边框 + 8px 圆角 + 16px 内边距。
pub fn card(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .p_4()
        .rounded(px(8.))
        .border_1()
        .border_color(border_c())
        .bg(card_bg())
}

/// 原版图标方块：32×32、8px 圆角、主色 12%/26% 底色。
pub fn icon_chip(id: impl Into<ElementId>, icon_color: u32, active: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    let mut bg = color(icon_color);
    bg.a = if active { 0.26 } else { 0.12 };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(32.))
        .h(px(32.))
        .rounded(px(8.))
        .bg(bg)
}

pub fn tinted(hex: u32, alpha: f32) -> Hsla {
    let mut c = color(hex);
    c.a = alpha;
    c
}

/// 兼容旧调用：切到浅色薄荷 / 默认深色科技主题。
pub fn set_light_mode(light: bool) {
    set_theme_index(theme_index(if light { "cupcake" } else { "supertool" }));
}

pub fn is_light_mode() -> bool {
    !active_theme().dark
}

pub fn page_bg() -> Hsla {
    color(active_theme().base_200)
}
pub fn card_bg() -> Hsla {
    color(active_theme().base_100)
}
pub fn border_c() -> Hsla {
    color(active_theme().base_300)
}
pub fn text_c() -> Hsla {
    color(active_theme().base_content)
}
pub fn muted_c() -> Hsla {
    color(active_theme().muted)
}
pub fn primary_c() -> Hsla {
    color(active_theme().primary)
}
pub fn primary_content_c() -> Hsla {
    color(active_theme().primary_content)
}
pub fn secondary_c() -> Hsla {
    color(active_theme().secondary)
}
pub fn error_c() -> Hsla {
    color(active_theme().error)
}

pub fn sidebar_bg() -> Hsla {
    if is_light_mode() { color(0xefeae6) } else { color(active_theme().base_100) }
}


pub const PRIMARY_HEX: u32 = 0x5fc8f5;

/// 当前主题主色的 hex（供需要十六进制色的场景使用）。
pub fn primary_hex() -> u32 {
    active_theme().primary
}

/// 主按钮：主色底 + 深/浅对比前景（由 theme tokens 与主题色板共同保证）。
pub fn primary_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).primary()
}

/// 次按钮：深灰蓝底 + 浅色字（浅色主题下由 tokens 自动切为白底深字）。
pub fn secondary_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).secondary()
}

/// 危险按钮：柔和危险色（outline 描边红字，深底下不刺眼、不是实心白/红块）。
pub fn danger_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).outline().danger()
}

/// 筛选 chip：选中态低透明度主色底 + 主色字，未选中深底灰字（浅色下浅底深字）。
pub fn chip_btn(id: impl Into<ElementId>, label: impl Into<gpui_kit::SharedString>, selected: bool) -> Button {
    let id: ElementId = id.into();
    if selected {
        Button::new(id).ghost().label(label).bg(tinted(primary_hex(), 0.18)).text_color(primary_c())
    } else {
        Button::new(id).secondary().label(label).text_color(text_c())
    }
}

/// 原版 PageHeader：eyebrow（10px/大写/35% 前景）+ 标题（22px/700）+ 副标题（13px/50% 前景），
/// 右侧 actions 区域主按钮固定排在右侧、可换行。
pub fn eyebrow_c() -> Hsla {
    let mut c = color(active_theme().base_content);
    c.a = 0.35;
    c
}
pub fn subtitle_c() -> Hsla {
    let mut c = color(active_theme().base_content);
    c.a = 0.50;
    c
}

#[allow(clippy::too_many_arguments)]
pub fn page_header(
    root_id: impl Into<ElementId>,
    eyebrow: &str,
    eyebrow_id: impl Into<ElementId>,
    title: &str,
    title_id: impl Into<ElementId>,
    subtitle: &str,
    subtitle_id: impl Into<ElementId>,
    icon: Option<Icon>,
    actions: Option<gpui_kit::AnyElement>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let mut left = h_flex().items_start().gap(px(12.)).min_w(px(0.));
    if let Some(icon) = icon {
        left = left.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(36.))
                .h(px(36.))
                .rounded(px(10.))
                .flex_shrink_0()
                .bg(tinted(primary_hex(), 0.12))
                .text_color(primary_c())
                .child(icon),
        );
    }
    let text = v_flex()
        .min_w(px(0.))
        .gap(px(2.))
        .child(
            Label::new(eyebrow.to_string())
                .text_size(px(10.))
                .line_height(px(14.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(eyebrow_c())
                .id(eyebrow_id),
        )
        .child(
            Label::new(title.to_string())
                .text_size(px(22.))
                .line_height(px(28.))
                .font_weight(gpui_kit::FontWeight::BOLD)
                .text_color(text_c())
                .id(title_id),
        )
        .child(
            Label::new(subtitle.to_string())
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(subtitle_c())
                .id(subtitle_id),
        );
    let mut root = h_flex()
        .id(root_id)
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .mb(px(4.))
        .child(left.child(text));
    if let Some(actions) = actions {
        root = root.child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .child(actions),
        );
    }
    root
}

/// 统一居中模态弹窗遮罩（对齐原版 Modal.vue / daisyUI modal-backdrop black/50）。
/// `.occlude()` 阻止点击穿透到底层页面控件。
pub fn modal_overlay(id: impl Into<ElementId>, content: impl IntoElement) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(tinted(0x000000, 0.50))
        .occlude()
        .child(content)
}

/// 统一 Modal 卡片外壳（对齐原版 Modal.vue modal-box：12px 圆角 + base-100 底 + base-300 边框）。
pub fn modal_card(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .rounded(px(12.))
        .border_1()
        .border_color(border_c())
        .bg(card_bg())
        .overflow_hidden()
}

/// 统一 Modal 标题栏：左侧标题，右上角 × 关闭按钮（由调用方传入带 on_click 的按钮）。
pub fn modal_header(title: impl IntoElement, close_btn: gpui_kit::component::button::Button) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_between()
        .items_center()
        .flex_shrink_0()
        .px(px(24.))
        .py(px(18.))
        .border_b_1()
        .border_color(border_c())
        .child(title)
        .child(close_btn)
}

/// 统一 Modal 标题文本样式（text-lg 加粗）。
pub fn modal_title(text: impl Into<gpui_kit::SharedString>) -> Label {
    Label::new(text)
        .text_lg()
        .text_color(text_c())
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
}

/// 统一 Modal 底部按钮行：右下角对齐，次按钮在左、主/危险按钮在右。
pub fn modal_footer(buttons: impl IntoElement) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_end()
        .items_center()
        .gap(px(8.))
        .flex_shrink_0()
        .px(px(24.))
        .py(px(14.))
        .border_t_1()
        .border_color(border_c())
        .child(buttons)
}

/// 统一 Modal 右上角 × 按钮（调用方仅需补 `.on_click(...)`）。
pub fn modal_close_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).ghost().xsmall().label("×").tooltip("关闭")
}

/// 统一表层/代码区背景：深色 0x141418，浅色 cupcake 用柔和米白避免突兀黑块。
pub fn surface_alt_c() -> Hsla {
    if is_light_mode() { color(0xf4f1ed) } else { color(0x141418) }
}

/// 统一正文前景色（深浅主题分别取当前色板正文色）。
pub fn fg_c() -> Hsla {
    text_c()
}

/// 统一代码区前景色（浅色用深灰蓝，深色用浅灰）。
pub fn code_fg_c() -> Hsla {
    if is_light_mode() { color(0x334155) } else { text_c() }
}

/// 统一代码区次级文字（行号/时间戳）。
pub fn code_muted_c() -> Hsla {
    if is_light_mode() { color(0x64748b) } else { muted_c() }
}

pub fn diff_context_c() -> Hsla {
    if is_light_mode() { color(0xf4f1ed) } else { color(active_theme().base_100) }
}
pub fn diff_add_c() -> (Hsla, Hsla) {
    if is_light_mode() { (color(0xdcfce7), color(0x166534)) } else { (color(0x143d2b), color(0x86efac)) }
}
pub fn diff_del_c() -> (Hsla, Hsla) {
    if is_light_mode() { (color(0xfee2e2), color(0x991b1b)) } else { (color(0x4c1d24), color(0xfca5a5)) }
}
pub fn diff_hunk_c() -> (Hsla, Hsla) {
    if is_light_mode() { (color(0xdbeafe), color(0x1e40af)) } else { (color(0x1e3a5f), color(0x93c5fd)) }
}
