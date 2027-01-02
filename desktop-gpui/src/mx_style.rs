//! MyXterm 原版视觉令牌（参照 /tmp/MyXterm/apps/desktop/src/theme.rs 与 DES-007 设计规范）。
//!
//! 服务器管理与 SSH 终端模块（MyXterm 移植）统一使用本模块：近黑石墨色阶、
//! JetBrains Mono 等宽字体、蓝色强调色 `ACCENT / ACCENT_FILL`、紧凑 24/36px 栏高。
//! 浅色主题映射为 MyXterm Day 调色板；深色主题映射为 MyXterm Night。

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::Disableable;
use gpui_kit::component::{h_flex, v_flex, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    ElementId, FontWeight, Hsla, IntoElement, Rgba, Styled, div, px,
};

pub use super::ui_style::is_light_mode;

pub mod color {
    // P0 终端/页面底、P1 命令条/标签栏/状态栏/输入槽、P2 侧栏/坞/卡片、P3 菜单/弹层/悬浮卡片
    pub const TERMINAL: u32 = 0x0E0F12;
    pub const APP: u32 = 0x131418;
    pub const SURFACE: u32 = 0x17191D;
    pub const RAISED: u32 = 0x1E2026;
    pub const HOVER: u32 = 0x272A31;
    pub const SEPARATOR: u32 = 0x24262D;
    pub const BORDER: u32 = 0x31343C;
    pub const SEPARATOR_STRONG: u32 = 0x6C717C;
    pub const CONTROL_BORDER: u32 = 0x747985;
    pub const TEXT: u32 = 0xECEDF0;
    pub const TEXT_SECONDARY: u32 = 0xB0B4BD;
    pub const TEXT_TERTIARY: u32 = 0x8D919C;
    pub const ACCENT: u32 = 0x8FA6FF;
    pub const ACCENT_FILL: u32 = 0x4A63E0;
    pub const ON_ACCENT: u32 = 0xFFFFFF;
    pub const SELECTED: u32 = 0x232B45;
    pub const OK: u32 = 0x4CC38A;
    pub const WARN: u32 = 0xF0B658;
    pub const ERROR: u32 = 0xF2777A;
    pub const LOCAL: u32 = 0x6E727C;
    pub const PROD: u32 = 0xE5484D;
    pub const PROD_TEXT: u32 = 0xFF7377;
    pub const STG: u32 = 0xE9A23B;
    pub const LAB: u32 = 0x35BFAA;
    pub const BROADCAST: u32 = 0xF06FC6;
    pub const PROD_MARK: u32 = 0xE5484E;
    pub const STG_MARK: u32 = 0xE9A23C;
    pub const LAB_MARK: u32 = 0x35BFAB;
    pub const ON_FILL: u32 = 0x0B0C0F;
    pub const FOLDER: u32 = 0x8793AE;
}

pub mod size {
    pub const TAB_BAR: f32 = 36.0;
    pub const COMMAND_BAR: f32 = 36.0;
    pub const IDENTITY_STRIP: f32 = 24.0;
    pub const STATUS_BAR: f32 = 24.0;
    pub const BAND: f32 = 3.0;
    pub const R_SM: f32 = 4.0;
    pub const R_MD: f32 = 6.0;
    pub const R_LG: f32 = 8.0;
    pub const R_XL: f32 = 12.0;
    pub const UI_TEXT: f32 = 13.0;
    pub const UI_SECONDARY: f32 = 12.0;
    pub const CAPTION: f32 = 12.0;
    pub const TAG: f32 = 11.0;
    pub const TERMINAL_FONT: f32 = 13.0;
    pub const LINE_HEIGHT: f32 = 1.2;
}

pub const MONO_FONT: &str = "JetBrains Mono";
pub const UI_FONT: &str = ".SystemUIFont";

/// 浅色主题（MyXterm Day）角色映射；深色直接使用角色常量。
fn resolve(role: u32) -> u32 {
    use color::*;
    if !is_light_mode() {
        return role;
    }
    match role {
        TERMINAL => 0xF0EFEB,
        APP => 0xE1E0DA,
        SURFACE => 0xE8E7E2,
        RAISED => 0xFCFBF9,
        HOVER => 0xDBD9D2,
        SEPARATOR => 0xD8D6CF,
        BORDER => 0xCBC8C0,
        SEPARATOR_STRONG => 0x777469,
        CONTROL_BORDER => 0x75726B,
        TEXT => 0x26251F,
        TEXT_SECONDARY => 0x4F4C46,
        TEXT_TERTIARY => 0x5C5953,
        ACCENT => 0x2F49B8,
        ACCENT_FILL => 0x3B5BDB,
        ON_ACCENT => 0xFFFFFF,
        SELECTED => 0xD3DCF6,
        OK => 0x11612F,
        WARN => 0x744B00,
        ERROR => 0xA8231B,
        LOCAL => 0x6B6862,
        PROD => 0xC62F35,
        PROD_TEXT => 0x961E17,
        STG => 0x754D00,
        LAB => 0x096055,
        BROADCAST => 0x981467,
        ON_FILL => 0xFFFFFF,
        PROD_MARK => 0xCF2F35,
        STG_MARK => 0xA36B00,
        LAB_MARK => 0x0C7A6C,
        FOLDER => 0x66738F,
        other => other,
    }
}

pub fn c(role: u32) -> Hsla {
    literal(resolve(role))
}

pub fn literal(hex: u32) -> Hsla {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

/// 兼容旧调用：字面色值。
pub fn color(hex: u32) -> Hsla {
    literal(hex)
}

pub fn tinted(hex: u32, alpha: f32) -> Hsla {
    let mut c = literal(hex);
    c.a = alpha;
    c
}

/// 角色色调底（MyXterm：深色 16%，浅色 10%，PROD 浅色 14%）。
pub fn tint(role: u32) -> Hsla {
    let a = if is_light_mode() {
        if role == color::PROD { 0.14 } else { 0.10 }
    } else {
        0.16
    };
    let mut col = literal(resolve(role));
    col.a = a;
    col
}

pub fn is_light() -> bool {
    is_light_mode()
}

pub fn page_bg() -> Hsla { c(color::TERMINAL) }
pub fn app_bg() -> Hsla { c(color::APP) }
pub fn card_bg() -> Hsla { c(color::SURFACE) }
pub fn border_c() -> Hsla { c(color::BORDER) }
pub fn text_c() -> Hsla { c(color::TEXT) }
pub fn secondary_c() -> Hsla { c(color::TEXT_SECONDARY) }
pub fn muted_c() -> Hsla { c(color::TEXT_TERTIARY) }
pub fn primary_c() -> Hsla { c(color::ACCENT) }
pub fn primary_content_c() -> Hsla { c(color::ON_ACCENT) }
pub fn error_c() -> Hsla { c(color::ERROR) }
pub fn ok_c() -> Hsla { c(color::OK) }
pub fn warn_c() -> Hsla { c(color::WARN) }

/// 等宽字体（终端画布 shaping 用）。
pub fn mono_font() -> gpui_kit::Font {
    let mut f = gpui_kit::font(MONO_FONT);
    f.weight = FontWeight::default();
    f.fallbacks = Some(gpui_kit::FontFallbacks::from_fonts(vec![
        "Noto Sans CJK SC".into(),
        "DejaVu Sans Mono".into(),
        "WenQuanYi Micro Hei Mono".into(),
    ]));
    f
}

pub fn mono_family() -> &'static str {
    MONO_FONT
}

/// 环境标签 → MyXterm 角色色（归一化后的 prod/stg/lab）。
pub fn env_role(env: &str) -> Option<u32> {
    match super::server_state::normalize_env(env).as_str() {
        "prod" => Some(color::PROD),
        "stg" => Some(color::STG),
        "lab" => Some(color::LAB),
        _ => None,
    }
}

/// MyXterm 统一环境牌（DES-007 §2.3）：11px 半粗大写、18px 高、4px 圆角。
/// filled=true 用于身份条/确认页；false 用于列表中的 PROD。
pub fn plate(text: impl Into<gpui_kit::SharedString>, role: u32, filled: bool) -> gpui_kit::Div {
    let text: gpui_kit::SharedString = text.into();
    let text_col = if role == color::PROD {
        color::PROD_TEXT
    } else if role == color::LOCAL {
        color::TEXT_SECONDARY
    } else {
        role
    };
    div()
        .h(px(18.0))
        .px(px(5.0))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(size::R_SM))
        .text_size(px(size::TAG))
        .font_family(UI_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .when(filled, |d| d.bg(c(role)).text_color(c(color::ON_FILL)))
        .when(!filled, |d| d.bg(tint(role)).text_color(c(text_col)))
        .child(text)
}

pub fn env_plate(env: &str, filled: bool) -> gpui_kit::Div {
    let label = super::server_state::env_label(env);
    let role = env_role(env).unwrap_or(color::LOCAL);
    plate(label, role, filled)
}

/// 列表里的环境标记（MyXterm ENV_COLOUR_R1 §2.1）：
/// PROD 用淡色牌；STG/LAB 用 6px 方块 + 文字（无底色无边框）；其它不显示。
pub fn env_marker(env: &str) -> Option<gpui_kit::Div> {
    match env_role(env) {
        None => None,
        Some(role) if role == color::PROD => {
            Some(plate(super::server_state::env_label(env), color::PROD, false))
        }
        Some(role) => {
            let square = if role == color::STG { color::STG_MARK } else { color::LAB_MARK };
            Some(
                div()
                    .h(px(18.0))
                    .pr(px(5.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(size::TAG))
                    .font_family(UI_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(color::TEXT_SECONDARY))
                    .child(div().w(px(6.0)).h(px(6.0)).flex_none().rounded(px(1.0)).bg(c(square)))
                    .child(super::server_state::env_label(env)),
            )
        }
    }
}

/// 浅色主题卡片阴影 elevation(1)：只有 Light 才有阴影（MyXterm DES-007 §2.2）。
pub fn card_shadow() -> Vec<gpui_kit::BoxShadow> {
    if !is_light_mode() {
        return Vec::new();
    }
    let mut color = c(0x14120C);
    color.a = 0.05;
    vec![gpui_kit::BoxShadow {
        color,
        offset: gpui_kit::point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// 浅色主题卡片悬停抬升阴影（深色主题靠填充色抬升，无阴影）。
pub fn card_hover_shadow() -> Vec<gpui_kit::BoxShadow> {
    if !is_light_mode() {
        return Vec::new();
    }
    let mut color = c(0x14120C);
    color.a = 0.08;
    vec![gpui_kit::BoxShadow {
        color,
        offset: gpui_kit::point(px(0.0), px(2.0)),
        blur_radius: px(8.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// 卡片/列表行的 3px 左边缘：只有 PROD 才画红色边（红色只代表 PROD）。
pub fn card_edge(env: &str) -> Option<u32> {
    (env_role(env) == Some(color::PROD)).then_some(color::PROD_MARK)
}

fn transparent() -> Hsla {
    let mut h = c(color::TEXT);
    h.a = 0.0;
    h
}

/// Ghost 按钮自定义变体：悬停 HOVER 底 + TEXT 字（不随全局 gpui-kit accent 变紫/粉）。
pub fn ghost_variant(cx: &gpui_kit::App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(transparent())
        .foreground(c(color::TEXT_SECONDARY))
        .hover_foreground(c(color::TEXT))
        .hover(c(color::HOVER))
        .active(c(color::RAISED))
}

/// 主按钮变体：悬停略深 ACCENT_FILL（不随全局 primary hover 变色）。
pub fn primary_variant(cx: &gpui_kit::App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(transparent())
        .foreground(c(color::ON_ACCENT))
        .hover_foreground(c(color::ON_ACCENT))
        .hover(c(color::ACCENT_FILL).opacity(0.88))
        .active(c(color::ACCENT_FILL).opacity(0.78))
}

/// 描边/次按钮变体：悬停 HOVER 底、保持前景色。
pub fn outline_variant(cx: &gpui_kit::App, fg: Hsla) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(transparent())
        .foreground(fg)
        .hover_foreground(fg)
        .hover(c(color::HOVER))
        .active(c(color::RAISED))
}

/// 主按钮：实心 ACCENT_FILL、白字、6px 圆角（MyXterm 每屏一个主按钮）。
pub fn primary_btn(id: impl Into<ElementId>, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(primary_variant(cx))
        .bg(c(color::ACCENT_FILL))
        .text_color(c(color::ON_ACCENT))
        .border_color(c(color::ACCENT_FILL))
        .rounded(px(size::R_MD))
}

/// 次按钮：RAISED 底 + BORDER 描边。
pub fn secondary_btn(id: impl Into<ElementId>, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(outline_variant(cx, c(color::TEXT)))
        .outline()
        .bg(c(color::RAISED))
        .text_color(c(color::TEXT))
        .border_color(c(color::BORDER))
        .rounded(px(size::R_MD))
}

/// 危险按钮：红色描边/红字（不铺满大红块）。
pub fn danger_btn(id: impl Into<ElementId>, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(outline_variant(cx, c(color::PROD_TEXT)))
        .outline()
        .bg(c(color::RAISED))
        .text_color(c(color::PROD_TEXT))
        .border_color(c(color::PROD))
        .rounded(px(size::R_MD))
}

/// 图标/幽灵按钮：无边框、悬停 HOVER。用于工具栏、卡片操作、标题栏。
pub fn ghost_icon_btn(id: impl Into<ElementId>, icon: gpui_kit::AnyElement, tip: &'static str, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(ghost_variant(cx))
        .xsmall()
        .w(px(24.0))
        .h(px(24.0))
        .p_0()
        .rounded(px(size::R_SM))
        .child(icon)
        .tooltip(tip)
}

/// 居中模态遮罩（MyXterm scrim：深色 black 45%）。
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
        .bg(tinted(0x000000, 0.45))
        .occlude()
        .child(content)
}

/// 模态卡片外壳：RAISED 底 + BORDER 边 + 12px 圆角（MyXterm 弹层 P3 平面）。
pub fn modal_card(id: impl Into<ElementId>) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .rounded(px(size::R_XL))
        .border_1()
        .border_color(c(color::SEPARATOR_STRONG))
        .bg(c(color::RAISED))
        .overflow_hidden()
}

pub fn modal_header(title: impl IntoElement, close_btn: Button) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_between()
        .items_center()
        .flex_shrink_0()
        .px(px(16.0))
        .py(px(12.0))
        .border_b_1()
        .border_color(c(color::SEPARATOR))
        .child(title)
        .child(close_btn)
}

pub fn modal_title(text: impl Into<gpui_kit::SharedString>) -> Label {
    Label::new(text)
        .text_size(px(14.0))
        .line_height(px(20.0))
        .text_color(c(color::TEXT))
        .font_weight(FontWeight::SEMIBOLD)
}

pub fn modal_footer(buttons: impl IntoElement) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_end()
        .items_center()
        .gap(px(8.0))
        .flex_shrink_0()
        .px(px(16.0))
        .py(px(12.0))
        .border_t_1()
        .border_color(c(color::SEPARATOR))
        .child(buttons)
}

pub fn modal_close_btn(id: impl Into<ElementId>, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(ghost_variant(cx))
        .xsmall()
        .w(px(24.0))
        .h(px(24.0))
        .p_0()
        .rounded(px(size::R_SM))
        .label("×")
        .text_color(c(color::TEXT_SECONDARY))
        .tooltip("关闭")
}

/// 输入框统一风格（MyXterm 输入槽：APP 底、6px 圆角、SEPARATOR_STRONG 边框）。
pub fn styled_input(input: gpui_kit::component::input::Input) -> gpui_kit::component::input::Input {
    input
        .bg(c(color::APP))
        .border_color(c(color::SEPARATOR_STRONG))
        .text_color(c(color::TEXT))
        .rounded(px(size::R_MD))
}

/// 轻量分组标签（侧栏小节标题）。
pub fn section_label(text: impl Into<gpui_kit::SharedString>) -> Label {
    Label::new(text)
        .text_size(px(size::TAG))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(color::TEXT_TERTIARY))
}

/// 卡片视图选择器（分段控件：凹槽 APP，选中片 RAISED）。
pub fn segment_track_c() -> Hsla {
    c(color::APP)
}

#[allow(dead_code)]
pub fn badge(text: impl Into<gpui_kit::SharedString>, role: u32) -> Label {
    Label::new(text).text_size(px(size::TAG)).text_color(c(role))
}

/// 命令条文字按钮（MyXterm command bar：ghost、11–12px、圆角 4、悬停 HOVER，激活态强调色）。
pub fn bar_button(id: impl Into<ElementId>, label: impl Into<gpui_kit::SharedString>, active: bool, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(ghost_variant(cx))
        .xsmall()
        .label(label)
        .rounded(px(size::R_SM))
        .h(px(24.0))
        .px(px(7.0))
        .text_color(c(if active { color::ACCENT } else { color::TEXT_SECONDARY }))
        .when(active, |b| b.bg(tint(color::ACCENT)))
}

/// 工具栏图标按钮（24×24、16px 图标、ghost、悬停 HOVER，MyXterm tool_button）。
pub fn tool_button(id: impl Into<ElementId>, icon: gpui_kit::AnyElement, tip: &'static str, enabled: bool, cx: &gpui_kit::App) -> Button {
    Button::new(id)
        .custom(ghost_variant(cx))
        .xsmall()
        .w(px(24.0))
        .h(px(24.0))
        .p_0()
        .rounded(px(size::R_SM))
        .child(icon)
        .tooltip(tip)
        .when(!enabled, |b| b.disabled(true))
}
