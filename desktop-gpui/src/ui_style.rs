//! 对齐原版 daisyUI 卡片/容器/工具栏视觉（base-100 卡片 + base-300 边框 + 8px 圆角 + 16px 内边距）。

use gpui_kit::component::button::Button;
use gpui_kit::{ElementId, Hsla, InteractiveElement, Rgba, Styled, div, px};

pub const CARD_BG: u32 = 0x1b2130;
pub const PAGE_BG: u32 = 0x232a3b;
pub const BORDER: u32 = 0x2e3648;
pub const TEXT: u32 = 0xdce3ec;
pub const MUTED: u32 = 0x8b99ad;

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

#[allow(dead_code)]
pub fn tinted(hex: u32, alpha: f32) -> Hsla {
    let mut c = color(hex);
    c.a = alpha;
    c
}

use std::sync::atomic::{AtomicBool, Ordering};
static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_light_mode(light: bool) {
    LIGHT_MODE.store(light, Ordering::Relaxed);
}

pub fn is_light_mode() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

pub fn page_bg() -> Hsla {
    if is_light_mode() { color(0xfaf7f5) } else { color(PAGE_BG) }
}
pub fn card_bg() -> Hsla {
    if is_light_mode() { color(0xffffff) } else { color(CARD_BG) }
}
pub fn border_c() -> Hsla {
    if is_light_mode() { color(0xe7e2de) } else { color(BORDER) }
}
pub fn text_c() -> Hsla {
    if is_light_mode() { color(0x4b4453) } else { color(TEXT) }
}
pub fn muted_c() -> Hsla {
    if is_light_mode() { color(0x7a7285) } else { color(MUTED) }
}

pub fn sidebar_bg() -> Hsla {
    if is_light_mode() { color(0xefeae6) } else { color(0x1b2130) }
}

use gpui_kit::component::button::ButtonVariants;

pub const PRIMARY_HEX: u32 = 0x5fc8f5;

/// 主按钮：cyan #5fc8f5 底 + #0b1220 深字（由 theme tokens 保证，不白底）。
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

/// 筛选 chip：选中态低透明度青底 + 青字，未选中深底灰字（浅色下浅底深字）。
pub fn chip_btn(id: impl Into<ElementId>, label: impl Into<gpui_kit::SharedString>, selected: bool) -> Button {
    let id: ElementId = id.into();
    if selected {
        Button::new(id).ghost().label(label).bg(tinted(PRIMARY_HEX, 0.18)).text_color(color(PRIMARY_HEX))
    } else {
        Button::new(id).secondary().label(label).text_color(text_c())
    }
}

/// 统一表层/代码区背景：深色 0x141418，浅色 cupcake 用柔和米白避免突兀黑块。
pub fn surface_alt_c() -> Hsla {
    if is_light_mode() { color(0xf4f1ed) } else { color(0x141418) }
}

/// 统一正文前景色（深浅主题分别取 0x4b4453 / 0xdce3ec）。
pub fn fg_c() -> Hsla {
    text_c()
}

/// 统一代码区前景色（浅色用深灰蓝，深色用浅灰）。
pub fn code_fg_c() -> Hsla {
    if is_light_mode() { color(0x334155) } else { color(0xdce3ec) }
}

/// 统一代码区次级文字（行号/时间戳）。
pub fn code_muted_c() -> Hsla {
    if is_light_mode() { color(0x64748b) } else { color(0x8b99ad) }
}

pub fn diff_context_c() -> Hsla {
    if is_light_mode() { color(0xf4f1ed) } else { color(0x1b2130) }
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
