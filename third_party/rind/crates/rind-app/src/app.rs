//! 窗口里的根视图：左边原生风格的侧栏（总览 / 清理组 / 底部历史与设置），右边当前页。
//! 所有页面常驻，换页只换显示，不丢扫描结果。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::component_traits::Collapsible;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarItem, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::apps_page::AppsPage;
use crate::cleanup_page::CleanupPage;
use crate::history_page::HistoryPage;
use crate::launch_page::LaunchPage;
use crate::model::{self, Page};
use crate::orphans_page::OrphansPage;
use crate::overview_page::{NavigateTo, OverviewPage};
use crate::services::Services;
use crate::settings_page::{Appearance, SettingsPage};
use crate::space_page::SpacePage;
use crate::store::Scans;
use crate::strings::{self, ui, Key, Lang, LangSetting};

/// 侧栏的一块：单独的菜单（总览），或带标题的一组（清理）。
#[derive(Clone)]
enum NavBlock {
    Menu(Box<SidebarMenu>),
    Group(SidebarGroup<SidebarMenu>),
}

impl Collapsible for NavBlock {
    fn collapsed(self, collapsed: bool) -> Self {
        match self {
            NavBlock::Menu(m) => NavBlock::Menu(Box::new((*m).collapsed(collapsed))),
            NavBlock::Group(g) => NavBlock::Group(g.collapsed(collapsed)),
        }
    }

    fn is_collapsed(&self) -> bool {
        match self {
            NavBlock::Menu(m) => m.is_collapsed(),
            NavBlock::Group(g) => g.is_collapsed(),
        }
    }
}

impl SidebarItem for NavBlock {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        match self {
            NavBlock::Menu(m) => (*m).render(id, window, cx).into_any_element(),
            NavBlock::Group(g) => g.render(id, window, cx).into_any_element(),
        }
    }
}

fn page_icon(page: Page) -> IconName {
    match page {
        Page::Overview => IconName::LayoutDashboard,
        Page::Apps => IconName::AppWindow,
        Page::Orphans => IconName::Ghost,
        Page::Cleanup => IconName::Brush,
        Page::Space => IconName::ChartPie,
        Page::Launch => IconName::Rocket,
        Page::History => IconName::ArchiveRestore,
        Page::Settings => IconName::Settings,
    }
}

fn page_label(lang: Lang, page: Page) -> &'static str {
    let key = match page {
        Page::Overview => Key::NavOverview,
        Page::Apps => Key::NavApps,
        Page::Orphans => Key::NavOrphans,
        Page::Cleanup => Key::NavCleanup,
        Page::Space => Key::NavSpace,
        Page::Launch => Key::NavLaunch,
        Page::History => Key::NavHistory,
        Page::Settings => Key::NavSettings,
    };
    ui(lang, key)
}

pub struct RindApp {
    page: Page,
    demo: bool,
    embedded: bool,
    scans: Entity<Scans>,
    overview: Entity<OverviewPage>,
    apps: Entity<AppsPage>,
    orphans: Entity<OrphansPage>,
    cleanup: Entity<CleanupPage>,
    space: Entity<SpacePage>,
    launch: Entity<LaunchPage>,
    history: Entity<HistoryPage>,
    settings: Entity<SettingsPage>,
    _subscriptions: Vec<Subscription>,
}

/// 嵌入 SuperTool Lite 时设置的全局标记：不套 Rind 自己的外观，设置页也不显示外观选择
/// （SuperTool Lite 自己有主题设置）。
pub struct EmbeddedMode;

impl Global for EmbeddedMode {}

/// 嵌入时可见的页面（Linux 上卸载 App / 孤儿 / 启动项是 macOS 专属逻辑，不显示）。
pub fn visible_pages() -> Vec<Page> {
    let all = [
        Page::Overview,
        Page::Apps,
        Page::Orphans,
        Page::Cleanup,
        Page::Space,
        Page::Launch,
        Page::History,
        Page::Settings,
    ];
    all.into_iter()
        .filter(|p| {
            cfg!(target_os = "macos")
                || !matches!(p, Page::Apps | Page::Orphans | Page::Launch)
        })
        .collect()
}

impl RindApp {
    pub fn new(services: Arc<Services>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(services, window, cx, false)
    }

    /// 嵌入 SuperTool Lite 的「磁盘清理」页：不套 Rind 外观、不渲染 Rind 自己的侧栏，
    /// 改用页面顶部的一排标签页。
    pub fn new_embedded(
        services: Arc<Services>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(services, window, cx, true)
    }

    fn build(
        services: Arc<Services>,
        window: &mut Window,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Self {
        // 外观：默认跟随系统，系统切换深浅色时跟着变。嵌入时不碰窗口外观（由 SuperTool 主题控制）。
        if !embedded {
            let appearance = cx.try_global::<Appearance>().copied().unwrap_or_default();
            appearance.apply(Some(window), cx);
        }

        let scans = cx.new(|cx| Scans::new(services.clone(), cx));
        let overview = cx.new(|cx| OverviewPage::new(scans.clone(), cx));
        let apps = cx.new(|cx| AppsPage::new(services.clone(), scans.clone(), window, cx));
        let orphans = cx.new(|cx| OrphansPage::new(services.clone(), scans.clone(), cx));
        let cleanup = cx.new(|cx| CleanupPage::new(services.clone(), scans.clone(), cx));
        let space = cx.new(|cx| SpacePage::new(services.clone(), scans.clone(), cx));
        let launch = cx.new(|cx| LaunchPage::new(services.clone(), scans.clone(), cx));
        let history = cx.new(|cx| HistoryPage::new(services.clone(), cx));
        let settings = cx.new(|cx| SettingsPage::new(services.clone(), cx));
        let mut subscriptions = vec![
            cx.observe_global::<LangSetting>(|_, cx| cx.notify()),
            cx.observe(&scans, |_, _, cx| cx.notify()),
            cx.subscribe(&overview, |this, _, event: &NavigateTo, cx| {
                this.show(event.0, cx)
            }),
        ];
        if !embedded {
            subscriptions.push(cx.observe_window_appearance(window, |_, window, cx| {
                if cx.try_global::<Appearance>().copied().unwrap_or_default() == Appearance::System
                {
                    Appearance::System.apply(Some(window), cx);
                }
            }));
        }
        // 开发辅助：`RIND_AUTOSCAN=1` 启动即跑智能扫描和家目录的空间分析，`RIND_PAGE=space` 等指定首页。
        if std::env::var_os("RIND_AUTOSCAN").is_some_and(|v| v == "1") {
            let prefs = crate::store::cleanup_prefs(cx);
            let home = services.env().home.clone();
            scans.update(cx, |s, cx| {
                s.smart_scan(prefs, cx);
                s.analyze_space(home, cx);
            });
        }
        let mut app = Self {
            page: Page::Overview,
            demo: services.is_demo(),
            embedded,
            scans,
            overview,
            apps,
            orphans,
            cleanup,
            space,
            launch,
            history,
            settings,
            _subscriptions: subscriptions,
        };
        if let Some(page) = std::env::var("RIND_PAGE")
            .ok()
            .and_then(|name| model::page_from_name(&name))
            .filter(|page| visible_pages().contains(page))
        {
            app.show(page, cx);
        }
        app
    }

    /// 嵌入时给演示 / 自测钩子：切到清理页并立刻开始扫描。
    pub fn demo_scan_cleanup(&mut self, cx: &mut Context<Self>) {
        self.show(Page::Cleanup, cx);
        let prefs = crate::store::cleanup_prefs(cx);
        self.scans.update(cx, |s, cx| s.scan_cleanup(prefs, false, cx));
    }

    /// 嵌入时给演示 / 自测钩子：切到空间页并分析指定目录。
    pub fn demo_analyze_space(&mut self, root: std::path::PathBuf, cx: &mut Context<Self>) {
        self.show(Page::Space, cx);
        self.scans.update(cx, |scans, cx| scans.analyze_space(root, cx));
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if !visible_pages().contains(&page) || self.page == page {
            return;
        }
        self.page = page;
        match page {
            Page::History => self.history.update(cx, |h, cx| h.refresh(cx)),
            Page::Launch => self.launch.update(cx, |l, cx| l.ensure_loaded(cx)),
            _ => {}
        }
        cx.notify();
    }

    /// 侧栏条目右边的小数字：有结果才显示。
    fn badge(&self, page: Page, lang: Lang, cx: &App) -> Option<String> {
        let scans = self.scans.read(cx);
        match page {
            Page::Apps => scans.apps.data.as_ref().map(|a| a.len().to_string()),
            Page::Orphans => scans
                .orphans
                .data
                .as_ref()
                .filter(|r| !r.groups.is_empty())
                .map(|r| r.groups.len().to_string()),
            Page::Cleanup => scans
                .cleanup
                .data
                .as_ref()
                .map(|r| model::cleanup_suggested_bytes(r))
                .filter(|n| *n > 0)
                .map(|n| crate::ui::bytes(lang, n)),
            Page::Launch => scans
                .launch
                .data
                .as_ref()
                .map(|items| items.iter().filter(|i| i.orphan).count())
                .filter(|n| *n > 0)
                .map(|n| n.to_string()),
            _ => None,
        }
    }

    fn menu_item(&self, page: Page, lang: Lang, cx: &mut Context<Self>) -> SidebarMenuItem {
        let badge = self.badge(page, lang, cx);
        SidebarMenuItem::new(page_label(lang, page))
            .icon(Icon::new(page_icon(page)))
            .active(self.page == page)
            .when_some(badge, |item, badge| {
                item.suffix(move |_, cx| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(badge.clone())
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
    }

    fn render_brand(&self, lang: Lang, cx: &App) -> impl IntoElement {
        h_flex()
            .w_full()
            .gap_2p5()
            .pb_1()
            .child(crate::ui::brand_logo(px(30.)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_semibold().child(ui(lang, Key::AppTitle)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().sidebar_foreground.opacity(0.6))
                            .truncate()
                            .child(ui(lang, Key::AppTagline)),
                    ),
            )
            .when(self.demo, |this| {
                this.child(Tag::warning().xsmall().child(ui(lang, Key::DemoBadge)))
            })
    }
}

impl Render for RindApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = strings::lang(cx);
        let content: AnyElement = match self.page {
            Page::Overview => self.overview.clone().into_any_element(),
            Page::Apps => self.apps.clone().into_any_element(),
            Page::Orphans => self.orphans.clone().into_any_element(),
            Page::Cleanup => self.cleanup.clone().into_any_element(),
            Page::Space => self.space.clone().into_any_element(),
            Page::Launch => self.launch.clone().into_any_element(),
            Page::History => self.history.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };
        if self.embedded {
            let tabs: Vec<AnyElement> = visible_pages()
                .into_iter()
                .map(|page| {
                    let id: SharedString = format!("rind-tab-{}", page as u8).into();
                    let button = Button::new(id)
                        .small()
                        .icon(Icon::new(page_icon(page)))
                        .label(page_label(lang, page));
                    let button = if self.page == page {
                        button.primary()
                    } else {
                        button.outline()
                    };
                    button
                        .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
                        .into_any_element()
                })
                .collect();
            let nav = h_flex()
                .id("rind-embedded-tabs")
                .w_full()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .children(tabs);
            // 作为 SuperTool 内容区（flex 列）里的直接 flex 子项：必须 flex_1 + min_h_0，
            // 否则 size_full/100% 会把底部操作栏挤出可视区域。
            return v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .child(nav)
                .child(v_flex().flex_1().min_h_0().w_full().child(content))
                .into_any_element();
        }
        let overview = NavBlock::Menu(Box::new(SidebarMenu::new().child(self.menu_item(
            Page::Overview,
            lang,
            cx,
        ))));
        let clean_items: Vec<SidebarMenuItem> = Page::CLEAN
            .iter()
            .map(|&page| self.menu_item(page, lang, cx))
            .collect();
        let clean = NavBlock::Group(
            SidebarGroup::new(ui(lang, Key::NavGroupClean))
                .child(SidebarMenu::new().children(clean_items)),
        );
        let footer_items: Vec<SidebarMenuItem> = Page::FOOTER
            .iter()
            .map(|&page| self.menu_item(page, lang, cx))
            .collect();
        let footer = SidebarMenu::new()
            .w_full()
            .children(footer_items)
            .render("footer-nav", window, cx)
            .into_any_element();

        h_flex()
            .items_stretch()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                Sidebar::new("navigation")
                    .w(px(228.))
                    .collapsible(false)
                    .header(self.render_brand(lang, cx))
                    .child(overview)
                    .child(clean)
                    .footer(footer),
            )
            .child(div().flex_1().min_w_0().h_full().child(content))
            .into_any_element()
    }
}
