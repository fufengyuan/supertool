//! 内嵌 Tabler SVG 图标资产（对齐原版 `src/layouts/MainLayout.vue` 的 `iconMap`）。
//!
//! gpui 0.3.0 自带 `Svg::data()`，gpui-component 1.1.0 的 `Icon::data()` 接受原始 SVG 字节，
//! 因此可以通过 `include_bytes!` 直接内嵌 Tabler outline SVG，无需运行时 AssetSource 或自绘 path。
//! 这些 SVG 使用 `stroke="currentColor"`，与 gpui-kit 自带图标资产同一格式，
//! `Icon::into_svg` 会把 `text_color` 传给 SVG 渲染器，深浅主题均可着色。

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

/// 原版侧栏 13 个 viewId 对应的 Tabler 图标字节（与 MainLayout.vue::iconMap 一一对应）。
pub fn tabler_svg_for(view_id: &str) -> &'static [u8] {
    match view_id {
        "dashboard" => DASHBOARD,
        "todo" => CHECKLIST,
        "im" => MESSAGE2,
        "servers" => SERVER,
        "cicd" => ROCKET,
        "log-aggregator" => FILE_TEXT,
        "nginx" => WORLD,
        "database" => DATABASE,
        "devtools" => TOOL,
        "notes" => NOTEBOOK,
        "git" => GIT_BRANCH,
        "mfa" => LOCK,
        "vpn" => SHIELD_LOCK,
        "assistant" => ROBOT,
        "more" | "settings" => GRID,
        _ => GRID,
    }
}

/// 返回可着色、指定像素尺寸的 Tabler 图标元素。
pub fn tabler_icon(view_id: &str, size: f32) -> Icon {
    Icon::default().data(tabler_svg_for(view_id)).size(px(size))
}

pub fn brand_icon() -> Icon {
    Icon::default().data(ZAP).size(px(16.))
}

pub fn footer_icon(view_id: &str) -> Icon {
    Icon::default().data(tabler_svg_for(view_id)).size(px(14.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_tabler_svgs_match_original_outline_format() {
        let ids = [
            "dashboard", "todo", "im", "servers", "cicd", "log-aggregator", "nginx",
            "database", "devtools", "notes", "git", "mfa", "vpn",
        ];
        for id in ids {
            let text = std::str::from_utf8(tabler_svg_for(id)).expect("UTF-8 SVG");
            assert!(text.starts_with("<svg"), "{} 不是 SVG", id);
            assert!(text.contains("viewBox=\"0 0 24 24\""), "{} 缺少 24x24 viewBox", id);
            assert!(text.contains("stroke=\"currentColor\""), "{} 不支持 currentColor 着色", id);
            assert!(text.contains("icon-tabler-"), "{} 应来自 Tabler 图标集", id);
        }
        assert!(std::str::from_utf8(brand_icon_svg()).unwrap().contains("icon-tabler-bolt"));
        assert_eq!(tabler_svg_for("unknown"), tabler_svg_for("more"));
    }

    fn brand_icon_svg() -> &'static [u8] {
        ZAP
    }
}
