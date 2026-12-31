//! 内嵌 SVG 图标资产（对齐原版侧栏 `MainLayout.vue::iconMap`、页脚 `SvgIcon.vue`、`TabBar.vue` 与品牌 `zap`）。
//!
//! gpui 0.3.0 自带 `Svg::data()`，gpui-component 1.1.0 的 `Icon::data()` 接受原始 SVG 字节，
//! 因此可以通过 `include_bytes!` / 原始 SVG 字节直接内嵌图标，无需运行时 AssetSource。
//! 所有 SVG 使用 `stroke="currentColor"`，`Icon::into_svg` 会把 `text_color` 传给 SVG 渲染器，深浅主题均可着色。

use gpui_kit::component::Icon;
use gpui_kit::{Styled, px};

const DASHBOARD: &[u8] = include_bytes!("../assets/icons/layout-dashboard.svg");
const CHECKLIST: &[u8] = include_bytes!("../assets/icons/checklist.svg");
const MESSAGE2: &[u8] = include_bytes!("../assets/icons/message-2.svg");
const SERVER: &[u8] = include_bytes!("../assets/icons/server.svg");
const ROCKET: &[u8] = include_bytes!("../assets/icons/rocket.svg");
const FILE_TEXT: &[u8] = include_bytes!("../assets/icons/file-text.svg");
const WORLD: &[u8] = include_bytes!("../assets/icons/world.svg");
const DATABASE: &[u8] = include_bytes!("../assets/icons/database.svg");
const TOOL: &[u8] = include_bytes!("../assets/icons/tool.svg");
const NOTEBOOK: &[u8] = include_bytes!("../assets/icons/notebook.svg");
const GIT_BRANCH: &[u8] = include_bytes!("../assets/icons/git-branch.svg");
const LOCK: &[u8] = include_bytes!("../assets/icons/lock.svg");
const SHIELD_LOCK: &[u8] = include_bytes!("../assets/icons/shield-lock.svg");
const ZAP: &[u8] = include_bytes!("../assets/icons/zap.svg");
const GRID: &[u8] = include_bytes!("../assets/icons/layout-grid.svg");
const ROBOT: &[u8] = include_bytes!("../assets/icons/robot.svg");
const SETTINGS: &[u8] = include_bytes!("../assets/icons/settings.svg");
const BELL: &[u8] = include_bytes!("../assets/icons/bell.svg");
const DOWNLOAD: &[u8] = include_bytes!("../assets/icons/download.svg");
const X_ICON: &[u8] = include_bytes!("../assets/icons/x.svg");

/// 原版 `SvgIcon.vue::grid`（页脚「更多功能（含设置）」按钮）
const SVG_GRID: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h3a1 1 0 0 0 1-1V3a1 1 0 0 1 2 0v3a1 0 0 0 1 1h3a1 0 0 1 1 1v3a1 0 0 0 1 1h3a1 0 0 1 1 1v3a1 0 0 1-1 1h-3a1 0 0 0-1 1v3a1 0 0 1-2 0v-3a1 0 0 0-1-1H8a1 0 0 1-1-1v-3a1 0 0 0-1-1H3a1 0 0 1-1-1v-3a1 0 0 1 1-1z"/></svg>"##;
/// 原版 `SvgIcon.vue::bot`（页脚「AI 配置助手」按钮）
const SVG_BOT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="10" rx="2"/><circle cx="12" cy="5" r="2"/><path d="M12 7v4"/><line x1="8" y1="16" x2="8" y2="16"/><line x1="16" y1="16" x2="16" y2="16"/></svg>"##;
/// 侧栏折叠按钮 `SvgIcon name="chevronLeft"`（Tabler outline）
const SVG_CHEVRON_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icons-tabler-outline icon-tabler-chevron-left"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M15 6l-6 6l6 6"/></svg>"##;
/// 其余主页面标签图标（Tabler outline，原版 TabBar iconMap 对应）
const SVG_FOLDER: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icons-tabler-outline icon-tabler-folder"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M5 4h4l3 3h7a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-11a2 2 0 0 1 2 -2"/></svg>"##;
const SVG_COIN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icons-tabler-outline icon-tabler-coin"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M12 12m-9 0a9 9 0 1 0 18 0a9 9 0 1 0 -18 0"/><path d="M14.8 9a2 2 0 0 0 -1.8 -1h-2a2 2 0 0 0 0 4h2a2 2 0 0 1 0 4h-2a2 2 0 0 1 -1.8 -1"/><path d="M12 7v10"/></svg>"##;
const SVG_CALENDAR_WEEK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icons-tabler-outline icon-tabler-calendar-week"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><rect x="4" y="5" width="16" height="16" rx="2"/><path d="M4 11h16"/><path d="M8 3v4"/><path d="M12 3v4"/><path d="M16 3v4"/><path d="M8 15h.01"/><path d="M12 15h.01"/><path d="M16 15h.01"/></svg>"##;
const SVG_TRASH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icons-tabler-outline icon-tabler-trash"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M4 7l16 0"/><path d="M10 11l0 6"/><path d="M14 11l0 6"/><path d="M5 7l1 12a2 2 0 0 0 2 2h8a2 2 0 0 0 2 -2l1 -12"/><path d="M9 7v-3a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v3"/></svg>"##;
const SVG_TERMINAL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon icon-tabler icons-tabler-outline icon-tabler-terminal"><path stroke="none" d="M0 0h24v24H0z" fill="none"/><path d="M5 7l5 5l-5 5"/><path d="M12 19l7 0"/></svg>"##;

/// 原版侧栏导航 viewId 对应的图标字节（与 MainLayout.vue::iconMap + TabBar.vue::iconMap 对应）。
pub fn tabler_svg_for(view_id: &str) -> &'static [u8] {
    match view_id {
        "dashboard" => DASHBOARD,
        "todo" => CHECKLIST,
        "im" => MESSAGE2,
        "servers" => SERVER,
        "cicd" => ROCKET,
        "log-aggregator" => FILE_TEXT,
        "nginx" => WORLD,
        "database" | "sql-editor" => DATABASE,
        "devtools" | "terminal" => TOOL,
        "notes" => NOTEBOOK,
        "git" => GIT_BRANCH,
        "mfa" => LOCK,
        "vpn" => SHIELD_LOCK,
        "assistant" => ROBOT,
        "more" => GRID,
        "settings" => SETTINGS,
        "projects" => SVG_FOLDER,
        "accounting" => SVG_COIN,
        "weekly-report" => SVG_CALENDAR_WEEK,
        "alert" => BELL,
        "data-backup" => DOWNLOAD,
        "disk-cleaner" => SVG_TRASH,
        "audit" => FILE_TEXT,
        _ => GRID,
    }
}

/// 返回可着色、指定像素尺寸的 Tabler 图标元素。
pub fn tabler_icon(view_id: &str, size: f32) -> Icon {
    Icon::default().data(tabler_svg_for(view_id)).size(px(size))
}

/// 品牌图标：严格对齐原版 `MainLayout.vue` 的 `<SvgIcon name="zap" :size="16" />`
///（`SvgIcon.vue::zap` 为闪电多边形，而非 Tabler bolt 线性路径）。
pub fn brand_icon() -> Icon {
    Icon::default().data(ZAP).size(px(16.))
}

/// 侧栏底部双图标按钮的原版 `SvgIcon.vue` 图标（grid / bot）。
pub fn footer_icon(view_id: &str) -> Icon {
    let data = match view_id {
        "more" | "settings" => SVG_GRID,
        "assistant" => SVG_BOT,
        other => tabler_svg_for(other),
    };
    Icon::default().data(data).size(px(14.))
}

pub fn x_icon(size: f32) -> Icon {
    Icon::default().data(X_ICON).size(px(size))
}

pub fn chevron_left_icon(size: f32) -> Icon {
    Icon::default().data(SVG_CHEVRON_LEFT).size(px(size))
}

/// 返回任意内嵌 SVG 字节的图标（用于 PageHeader 的 icon 槽位）。
pub fn svg_icon_bytes(data: &'static [u8], size: f32) -> Icon {
    Icon::default().data(data).size(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_tabler_svgs_match_original_outline_format() {
        let ids = [
            "dashboard", "todo", "im", "servers", "cicd", "log-aggregator", "nginx",
            "database", "devtools", "notes", "git", "mfa", "vpn", "assistant",
        ];
        for id in ids {
            let text = std::str::from_utf8(tabler_svg_for(id)).expect("UTF-8 SVG");
            assert!(text.starts_with("<svg"), "{} 不是 SVG", id);
            assert!(text.contains("viewBox=\"0 0 24 24\""), "{} 缺少 24x24 viewBox", id);
            assert!(text.contains("stroke=\"currentColor\""), "{} 不支持 currentColor 着色", id);
            assert!(text.contains("icon-tabler-"), "{} 应来自 Tabler 图标集", id);
        }
        // 品牌 zap 必须对齐原版 SvgIcon.vue::zap 的闪电多边形
        let brand = std::str::from_utf8(ZAP).unwrap();
        assert!(brand.contains("stroke=\"currentColor\""));
        assert!(brand.contains("points=\"13 2 3 14 12 14 11 22 21 10 12 10 13 2\""), "品牌 zap 应与原版 SvgIcon zap 一致");
        assert_eq!(tabler_svg_for("unknown"), tabler_svg_for("more"));
    }

    #[test]
    fn footer_icons_match_original_svg_icon_grid_and_bot() {
        let grid = std::str::from_utf8(SVG_GRID).unwrap();
        assert!(grid.contains("stroke=\"currentColor\""));
        assert!(grid.contains("M4 7h3a1 1 0 0 0 1-1V3"), "页脚更多按钮应为原版 SvgIcon grid");
        let bot = std::str::from_utf8(SVG_BOT).unwrap();
        assert!(bot.contains("rect x=\"3\" y=\"11\" width=\"18\" height=\"10\""), "页脚 AI 按钮应为原版 SvgIcon bot");
    }
}
