//! 主壳骨架：对齐原版 `MainLayout.vue` 的分组侧栏 + 紧凑 TabBar + 状态栏。

use gpui_kit::component::button::{Button, ButtonVariants};
use super::ai_view::AiView;
use super::alert_view::AlertView;
use super::messages_view::MessagesView;
use super::backup_view_aligned::BackupView;
use super::nginx_view::NginxView;
use super::notes_view::NotesView;
use super::mfa_view::MfaView;
use super::accounting_view::AccountingView;
use super::weekly_view::WeeklyView;
use super::more_hub_view::MoreHubView;
use super::vpn_view::VpnView;
use super::disk_cleaner_view::DiskCleanerView;
use super::devtools_view::DevToolsView;
use super::audit_view::AuditView;
use super::git_view::GitView;
use super::logs_view::LogsView;
use super::cicd_view::CiCdView;
use super::project_view::ProjectView;
use super::bridge::CoreBridge;
use super::db_view::DatabaseView;
use super::overview_view::{GotoNav, OverviewView};
use super::server_view::ServerView;
use super::settings_view::{SettingsView, TerminalFontSizeEvent};
use super::terminal_view::TerminalView;
use super::tab_state::{OpenTabs, TabKind};
use super::theme::{
    PRIMARY, SIDEBAR_GROUPS, hex_color, nav_chip_bg,
    nav_icon, nav_icon_color,
};
use super::todo_view::TodoView;
use gpui_kit::component::{label::Label, v_flex,
    ActiveTheme, IconName, Sizable, h_flex,
    status_bar::StatusBar,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, Render, Window,
    div, px,
};

/// 侧栏展开/收起宽度：展开保留分组文字但收窄留白，收起为紧凑图标轨。
pub(crate) const SIDEBAR_WIDTH_EXPANDED: f32 = 180.;
pub(crate) const SIDEBAR_WIDTH_COLLAPSED: f32 = 52.;

pub(crate) fn sidebar_width(collapsed: bool) -> f32 {
    if collapsed { SIDEBAR_WIDTH_COLLAPSED } else { SIDEBAR_WIDTH_EXPANDED }
}

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct ConnectServer {
    pub server_id: String,
    pub server_name: String,
}

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct CloseActiveTerminal;

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct RenameTerminalTab {
    pub tab_index: usize,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavId {
    Overview,
    Todos,
    Servers,
    Database,
    SqlEditor,
    Terminal,
    AiChat,
    Settings,
    Projects,
    CiCd,
    Git,
    Logs,
    Audit,
    Alert,
    Backup,
    Nginx,
    Notes,
    Accounting,
    Weekly,
    MoreHub,
    Mfa,
    DevTools,
    Vpn,
    DiskCleaner,
    Messages,
}

impl NavId {
    pub const ALL: [NavId; 25] = [
        NavId::Overview, NavId::Todos, NavId::Servers, NavId::Database,
        NavId::SqlEditor, NavId::Terminal, NavId::AiChat, NavId::Settings,
        NavId::Projects, NavId::CiCd, NavId::Git, NavId::Logs, NavId::Audit,
        NavId::Alert, NavId::Backup, NavId::Nginx, NavId::Notes, NavId::Accounting,
        NavId::Weekly, NavId::MoreHub, NavId::Mfa, NavId::DevTools, NavId::Vpn,
        NavId::DiskCleaner, NavId::Messages,
    ];
    pub fn label(self) -> &'static str {
        match self {
            NavId::Overview => "综合看板", NavId::Todos => "任务", NavId::Servers => "服务器",
            NavId::Database => "数据库", NavId::SqlEditor => "SQL 编辑器",
            NavId::Terminal => "SSH 终端", NavId::AiChat => "AI 配置助手",
            NavId::Settings => "设置", NavId::Projects => "项目", NavId::CiCd => "CI/CD",
            NavId::Git => "Git 仓库", NavId::Logs => "日志聚合", NavId::Audit => "操作审计",
            NavId::Alert => "告警", NavId::Backup => "数据备份", NavId::Nginx => "Nginx",
            NavId::Notes => "笔记", NavId::Accounting => "记账", NavId::Weekly => "周报",
            NavId::MoreHub => "更多功能", NavId::Mfa => "MFA",
            NavId::DevTools => "开发工具", NavId::Vpn => "VPN", NavId::DiskCleaner => "磁盘清理",
            NavId::Messages => "消息",
        }
    }
    /// 原版侧栏/TabBar 的 viewId（用于映射 Tabler 图标与导航色）。
    pub fn view_id(self) -> &'static str {
        match self {
            NavId::Overview => "dashboard",
            NavId::Todos => "todo",
            NavId::Servers => "servers",
            NavId::Database | NavId::SqlEditor => "database",
            NavId::Terminal => "terminal",
            NavId::AiChat => "assistant",
            NavId::Settings => "settings",
            NavId::Projects => "projects",
            NavId::CiCd => "cicd",
            NavId::Git => "git",
            NavId::Logs => "log-aggregator",
            NavId::Audit => "audit",
            NavId::Alert => "alert",
            NavId::Backup => "data-backup",
            NavId::Nginx => "nginx",
            NavId::Notes => "notes",
            NavId::Accounting => "accounting",
            NavId::Weekly => "weekly-report",
            NavId::MoreHub => "more",
            NavId::Mfa => "mfa",
            NavId::DevTools => "devtools",
            NavId::Vpn => "vpn",
            NavId::DiskCleaner => "disk-cleaner",
            NavId::Messages => "im",
        }
    }
    #[allow(dead_code)]
    pub fn icon(self) -> IconName {
        match self {
            NavId::Overview => IconName::LayoutDashboard, NavId::Todos => IconName::CircleCheck,
            NavId::Servers => IconName::HardDrive, NavId::Database => IconName::FileText,
            NavId::SqlEditor => IconName::File, NavId::Terminal => IconName::SquareTerminal,
            NavId::AiChat => IconName::Bot, NavId::Settings => IconName::Settings, NavId::Projects => IconName::Folder, NavId::CiCd => IconName::Play,
            NavId::Git => IconName::Folder, NavId::Logs => IconName::FileText, NavId::Audit => IconName::File,
            NavId::Alert => IconName::Bell, NavId::Backup => IconName::FileText, NavId::Nginx => IconName::Settings,
            NavId::Notes => IconName::File, NavId::Accounting => IconName::FileText, NavId::Weekly => IconName::FileText,
            NavId::MoreHub => IconName::Folder, NavId::Mfa => IconName::Settings,
            NavId::DevTools => IconName::Settings, NavId::Vpn => IconName::Settings, NavId::DiskCleaner => IconName::HardDrive,
            NavId::Messages => IconName::Inbox,
        }
    }
    pub fn from_u8(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|n| *n as u8 == id)
    }
}

/// 原版有入口、但 Lite 不原生重写的模块承接提示（不出现无提示死按钮）
fn is_more_hub_nav(nav: NavId) -> bool {
    matches!(nav, NavId::MoreHub | NavId::Settings | NavId::Projects | NavId::Audit | NavId::Alert | NavId::Backup | NavId::Accounting | NavId::Weekly | NavId::DiskCleaner)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandoffPage {
    pub label: &'static str,
    pub reason: &'static str,
}

pub struct LiteShell {
    bridge: CoreBridge,
    window_handle: gpui_kit::AnyWindowHandle,
    handoff: Option<HandoffPage>,
    tabs: OpenTabs,
    terminals: Vec<(String, Entity<TerminalView>)>,
    sidebar_collapsed: bool,
    todo_view: Entity<TodoView>,
    server_view: Entity<ServerView>,
    database_view: Entity<DatabaseView>,
    overview_view: Entity<OverviewView>,
    ai_view: Entity<AiView>,
    settings_view: Entity<SettingsView>,
    project_view: Entity<ProjectView>,
    cicd_view: Entity<CiCdView>,
    git_view: Entity<GitView>,
    logs_view: Entity<LogsView>,
    audit_view: Entity<AuditView>,
    alert_view: Entity<AlertView>,
    backup_view: Entity<BackupView>,
    nginx_view: Entity<NginxView>,
    notes_view: Entity<NotesView>,
    mfa_view: Entity<MfaView>,
    accounting_view: Entity<AccountingView>,
    weekly_view: Entity<WeeklyView>,
    more_hub_view: Entity<MoreHubView>,
    vpn_view: Entity<VpnView>,
    disk_cleaner_view: Entity<DiskCleanerView>,
    devtools_view: Entity<DevToolsView>,
    messages_view: Entity<MessagesView>,
    status: String,
    terminal_counter: usize,
    server_host: String,
    server_port: u32,
    hub_return: bool,
}

impl LiteShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let todo_view = cx.new(|cx| TodoView::new(window, cx, bridge.clone()));
        let server_view = cx.new(|cx| ServerView::new(window, cx, bridge.clone()));
        let database_view = cx.new(|cx| DatabaseView::new(window, cx, bridge.clone()));
        let overview_view = cx.new(|cx| OverviewView::new(window, cx, bridge.clone()));
        let ai_view = cx.new(|cx| AiView::new(window, cx, bridge.clone()));
        let settings_view = cx.new(|cx| SettingsView::new(window, cx, bridge.clone()));
        let project_view = cx.new(|cx| ProjectView::new(window, cx, bridge.clone()));
        let cicd_view = cx.new(|cx| CiCdView::new(window, cx, bridge.clone()));
        let git_view = cx.new(|cx| GitView::new(window, cx, bridge.clone()));
        let logs_view = cx.new(|cx| LogsView::new(window, cx, bridge.clone()));
        let audit_view = cx.new(|cx| AuditView::new(window, cx, bridge.clone()));
        let alert_view = cx.new(|cx| AlertView::new(window, cx, bridge.clone()));
        let backup_view = cx.new(|cx| BackupView::new(window, cx, bridge.clone()));
        let nginx_view = cx.new(|cx| NginxView::new(window, cx, bridge.clone()));
        let notes_view = cx.new(|cx| NotesView::new(window, cx, bridge.clone()));
        let mfa_view = cx.new(|cx| MfaView::new(window, cx, bridge.clone()));
        let accounting_view = cx.new(|cx| AccountingView::new(window, cx, bridge.clone()));
        let weekly_view = cx.new(|cx| WeeklyView::new(window, cx, bridge.clone()));
        let shell_handle = cx.entity().clone();
        let more_hub_view = cx.new(|cx| MoreHubView::new(window, cx, shell_handle.clone()));
        let vpn_view = cx.new(|cx| VpnView::new(window, cx, bridge.clone()));
        let disk_cleaner_view = cx.new(|cx| DiskCleanerView::new(window, cx, bridge.clone()));
        let devtools_view = cx.new(|cx| DevToolsView::new(window, cx, bridge.clone(), shell_handle));
        let messages_view = cx.new(|cx| MessagesView::new(window, cx, bridge.clone()));
        cx.subscribe(&settings_view, |this, _s, ev: &TerminalFontSizeEvent, cx| {
            for (_, tv) in &this.terminals {
                tv.update(cx, |t, cx| t.set_font_size(ev.0, cx));
            }
        }).detach();
        cx.subscribe(&overview_view, |this, _v, ev: &super::overview_view::GotoNavEvent, cx| {
            if let Some(nav) = NavId::from_u8(ev.0) {
                this.open_nav(nav, cx);
            }
        }).detach();
        let mut shell = Self {
            bridge,
            window_handle: window.window_handle(),
            handoff: None,
            tabs: OpenTabs::new(),
            terminals: Vec::new(),
            sidebar_collapsed: false,
            todo_view,
            server_view,
            database_view,
            overview_view,
            ai_view,
            settings_view,
            project_view,
            cicd_view,
            git_view,
            logs_view,
            audit_view,
            alert_view,
            backup_view,
            nginx_view,
            notes_view,
            mfa_view,
            accounting_view,
            weekly_view,
            more_hub_view,
            vpn_view,
            disk_cleaner_view,
            devtools_view,
            messages_view,
            status: "SuperTool Lite · 隔离数据目录 · CoreService 直连".to_string(),
            terminal_counter: 0,
            server_host: String::new(),
            server_port: 22,
            hub_return: false,
        };
        match std::env::var("SUPERTOOL_LITE_M4_DEMO").as_deref() {
            Ok("todos") => shell.open_nav(NavId::Todos, cx),
            Ok("ai") | Ok("agent") => shell.open_nav(NavId::AiChat, cx),
            Ok("settings") => shell.open_nav(NavId::Settings, cx),
            _ => shell.open_nav(NavId::Overview, cx),
        }
        if std::env::var("SUPERTOOL_LITE_M8_DEMO").as_deref() == Ok("agent") {
            shell.open_nav(NavId::AiChat, cx);
        }
        if let Ok(page) = std::env::var("SUPERTOOL_LITE_ALIGN_DEMO") {
            let nav = match page.as_str() {
                "todos" => NavId::Todos,
                "servers" => NavId::Servers,
                "database" => NavId::Database,
                "git" => NavId::Git,
                "audit" => NavId::Audit,
                "ai" => NavId::AiChat,
                "settings" => NavId::Settings,
                "notes" => NavId::Notes,
                "projects" => NavId::Projects,
                "backup" => NavId::Backup,
                _ => NavId::Overview,
            };
            shell.open_nav(nav, cx);
        }
        if let Ok(server_id) = std::env::var("SUPERTOOL_LITE_M2_DEMO") {
            shell.open_terminal(&server_id, "本地测试 sshd", cx);
        }
        if let Ok(mode) = std::env::var("SUPERTOOL_LITE_S09_DEMO") {
            if let Some((_, view)) = shell.terminals.last().cloned() {
                let mode = mode.clone();
                view.update(cx, |v, cx| match mode.as_str() {
                    "monitor" => v.toggle_monitor(cx),
                    "split-h" => v.split(super::terminal_view::SplitDir::Horizontal, cx),
                    "split-v" => v.split(super::terminal_view::SplitDir::Vertical, cx),
                    "snippets" => v.toggle_snippets(cx),
                    "sftp" => v.toggle_sftp(cx),
                    "search" => v.toggle_search(cx),
                    "multi" => { v.toggle_multi_input(cx); v.split(super::terminal_view::SplitDir::Horizontal, cx); }
                    _ => {}
                });
            }
        }
        if std::env::var("SUPERTOOL_LITE_M3_DEMO").is_ok()
            || std::env::var("SUPERTOOL_LITE_M7_DEMO").is_ok()
        {
            shell.open_nav(NavId::Database, cx);
        }
        if std::env::var("SUPERTOOL_LITE_M6_DEMO").is_ok() {
            shell.open_nav(NavId::Todos, cx);
        }
        if let Ok(mode) = std::env::var("SUPERTOOL_LITE_ALIGN2_DEMO") {
            match mode.as_str() {
                "w8-messages" => {
                    shell.open_nav(NavId::Messages, cx);
                }
                "w8-light-git" => {
                    shell.settings_view.update(cx, |v, cx| v.set_light(true, window, cx));
                    shell.open_nav(NavId::Git, cx);
                    shell.git_view.update(cx, |v, cx| v.reload(cx));
                }
                "w8-light-devtools" => {
                    shell.settings_view.update(cx, |v, cx| v.set_light(true, window, cx));
                    shell.open_nav(NavId::DevTools, cx);
                    let h = shell.devtools_view.clone();
                    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                    shell.bridge.tokio_handle().spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                        let _ = tx.send(());
                    });
                    cx.spawn(async move |_this, app| {
                        let _ = rx.await;
                        let _ = h.update(app, |v, cx| { v.load_example(cx); v.run(cx); });
                    }).detach();
                }
                "w7-vpn" => {
                    shell.open_nav(NavId::Vpn, cx);
                    shell.vpn_view.update(cx, |v, cx| v.reload(cx));
                }
                "w7-disk" => {
                    shell.open_nav(NavId::DiskCleaner, cx);
                    shell.disk_cleaner_view.update(cx, |v, cx| {
                        let _ = v.path_input.update(cx, |s, cx| s.set_value("/tmp/disk-w7-test-demo", window, cx));
                        v.path = "/tmp/disk-w7-test-demo".into();
                        v.start_scan(cx);
                    });
                }
                "w7-devtools" => {
                    shell.open_nav(NavId::DevTools, cx);
                    let h = shell.devtools_view.clone();
                    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                    shell.bridge.tokio_handle().spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                        let _ = tx.send(());
                    });
                    cx.spawn(async move |_this, app| {
                        let _ = rx.await;
                        let _ = h.update(app, |v, cx| { v.load_example(cx); v.run(cx); });
                    }).detach();
                }
                "w7-devtools-diff" => {
                    shell.open_nav(NavId::DevTools, cx);
                    let h = shell.devtools_view.clone();
                    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                    shell.bridge.tokio_handle().spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                        let _ = tx.send(());
                    });
                    cx.spawn(async move |_this, app| {
                        let _ = rx.await;
                        let _ = h.update(app, |v, cx| {
                            v.select_tool_deferred("diff", cx);
                            v.load_example(cx);
                            v.run(cx);
                        });
                    }).detach();
                }
                "w6-notes" => {
                    shell.open_nav(NavId::Notes, cx);
                    shell.notes_view.update(cx, |v, cx| v.reload(cx));
                }
                "w6-mfa" => {
                    shell.open_nav(NavId::Mfa, cx);
                    shell.mfa_view.update(cx, |v, cx| v.reload(cx));
                }
                "w6-accounting" => {
                    shell.open_nav(NavId::Accounting, cx);
                    shell.accounting_view.update(cx, |v, cx| v.reload(cx));
                }
                "accounting-form" | "w6-accounting-form" => {
                    shell.open_nav(NavId::Accounting, cx);
                    shell.accounting_view.update(cx, |v, cx| { v.reload(cx); v.open_form(None, cx); });
                }
                "w6-weekly" => {
                    shell.open_nav(NavId::Weekly, cx);
                    shell.weekly_view.update(cx, |v, cx| v.reload(cx));
                }
                "w6-morehub" => {
                    shell.open_nav(NavId::MoreHub, cx);
                }
                "w5-alert" => {
                    shell.open_nav(NavId::Alert, cx);
                    shell.alert_view.update(cx, |v, cx| v.reload(cx));
                }
                "w5-alert-history" => {
                    shell.open_nav(NavId::Alert, cx);
                    shell.alert_view.update(cx, |v, cx| { v.tab = super::alert_view::AlertTab::History; v.reload(cx); });
                }
                "backup" | "w5-backup" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| v.reload(cx));
                }
                "backup-export" | "backup-export-modal" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| { v.reload(cx); v.open_export_modal(cx); });
                }
                "backup-import" | "backup-import-modal" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| { v.reload(cx); v.open_import_modal(cx); });
                }
                "backup-restore" | "backup-restore-modal" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| { v.reload(cx); v.demo_open_restore(cx); });
                }
                "backup-task-form" | "backup-form" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| { v.reload(cx); v.open_task_form_demo(cx); });
                }
                "w5-backup-progress" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| {
                        v.reload(cx);
                        super::w5_state::apply_backup_progress(&mut v.progress, 72, "copy");
                    });
                }
                "w5-nginx" => {
                    shell.open_nav(NavId::Nginx, cx);
                    shell.nginx_view.update(cx, |v, cx| v.reload(cx));
                    let h = shell.nginx_view.clone();
                    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                    shell.bridge.tokio_handle().spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                        let _ = tx.send(());
                    });
                    cx.spawn(async move |_this, app| {
                        let _ = rx.await;
                        let _ = h.update(app, |v, cx| {
                            if let Some((id, _)) = v.presets.first().cloned() { v.select_preset(id, cx); }
                        });
                    }).detach();
                }
                "git-list" | "git" => {
                    shell.open_nav(NavId::Git, cx);
                    shell.git_view.update(cx, |v, cx| v.reload(cx));
                }
                "git-add-form" | "git-repo-form" => {
                    shell.open_nav(NavId::Git, cx);
                    shell.git_view.update(cx, |v, cx| { v.reload(cx); v.open_add_for_demo(cx); });
                }
                "git-branch-form" | "git-branch-popup" | "git-push-dialog" => {
                    shell.open_nav(NavId::Git, cx);
                    let repo_id = std::env::var("SUPERTOOL_LITE_W4_REPO")
                        .or_else(|_| std::env::var("SUPERTOOL_LITE_P4_GIT_REPO"))
                        .unwrap_or_default();
                    shell.git_view.update(cx, |v, cx| v.reload(cx));
                    if !repo_id.is_empty() {
                        let h = shell.git_view.clone();
                        let mode_s = mode.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        shell.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                            let _ = tx.send(());
                        });
                        cx.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = h.update(app, move |v, cx| {
                                if let Some(r) = v.repos.iter().find(|r| r.id == repo_id).cloned() {
                                    v.open_repo(r, cx);
                                }
                                match mode_s.as_str() {
                                    "git-branch-form" => v.open_create_branch_for_demo(cx),
                                    "git-branch-popup" => v.open_branch_popup_for_demo(cx),
                                    _ => v.open_push_dialog_for_demo(cx),
                                }
                            });
                        }).detach();
                    }
                }
                "w4-git" => {
                    shell.open_nav(NavId::Git, cx);
                    let repo_id = std::env::var("SUPERTOOL_LITE_W4_REPO").unwrap_or_default();
                    shell.git_view.update(cx, |v, cx| v.reload(cx));
                    if !repo_id.is_empty() {
                        let h = shell.git_view.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        shell.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                            let _ = tx.send(());
                        });
                        cx.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = h.update(app, |v, cx| {
                                if let Some(r) = v.repos.iter().find(|r| r.id == repo_id).cloned() { v.open_repo(r, cx); }
                            });
                        }).detach();
                    }
                }
                "w4-git-diff" => {
                    shell.open_nav(NavId::Git, cx);
                    let repo_id = std::env::var("SUPERTOOL_LITE_W4_REPO").unwrap_or_default();
                    shell.git_view.update(cx, |v, cx| v.reload(cx));
                    if !repo_id.is_empty() {
                        let h = shell.git_view.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        shell.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                            let _ = tx.send(());
                        });
                        cx.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = h.update(app, |v, cx| {
                                if let Some(r) = v.repos.iter().find(|r| r.id == repo_id).cloned() { v.open_repo(r, cx); }
                            });
                        }).detach();
                    }
                    let h = shell.git_view.clone();
                    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                    shell.bridge.tokio_handle().spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                        let _ = tx.send(());
                    });
                    cx.spawn(async move |_this, app| {
                        let _ = rx.await;
                        let _ = h.update(app, |v, cx| {
                            if let Some(c) = v.commits.first().cloned() { v.show_commit_diff(c.hash, cx); }
                        });
                    }).detach();
                }
                "w4-logs" => {
                    shell.open_nav(NavId::Logs, cx);
                }
                "w4-audit" | "audit" | "audit-detail" => {
                    shell.open_nav(NavId::Audit, cx);
                    shell.audit_view.update(cx, |v, cx| v.demo_open_first_detail(cx));
                }
                "w3-projects" | "projects" => {
                    shell.open_nav(NavId::Projects, cx);
                }
                "w3-project-git" | "project-detail-git" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| {
                        v.demo_open_detail_first(super::project_view::DetailTab::Git, cx);
                    });
                }
                "w3-project-detail" | "project-detail" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| {
                        v.demo_open_detail_first(super::project_view::DetailTab::Active, cx);
                    });
                }
                "project-detail-completed" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| {
                        v.demo_open_detail_first(super::project_view::DetailTab::Completed, cx);
                    });
                }
                "project-add-form" | "projects-form" | "project-form" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| v.demo_open_add(cx));
                }
                "project-edit-form" | "project-edit" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| v.demo_open_edit_first(cx));
                }
                "project-delete-confirm" | "project-delete" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| v.demo_open_delete_first(cx));
                }
                "w3-cicd" => {
                    shell.open_nav(NavId::CiCd, cx);
                    shell.cicd_view.update(cx, |v, cx| v.reload(cx));
                }
                "w3-cicd-demo" => {
                    shell.open_nav(NavId::CiCd, cx);
                    shell.cicd_view.update(cx, |v, cx| v.reload(cx));
                }
                "todo-batch" => {
                    shell.open_nav(NavId::Todos, cx);
                    let th2 = shell.todo_view.clone();
                    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                    shell.bridge.tokio_handle().spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                        let _ = tx.send(());
                    });
                    cx.spawn(async move |_this, _cx| {
                        let _ = rx.await;
                        let _ = th2.update(_cx, |t, cx| t.select_first_two_open(cx));
                    }).detach();
                }
                "todo-form" => {
                    shell.open_nav(NavId::Todos, cx);
                    shell.todo_view.update(cx, |t, cx| t.open_add_modal_for_demo(window, cx));
                }
                "ai-params" => {
                    shell.open_nav(NavId::AiChat, cx);
                    shell.ai_view.update(cx, |v, cx| v.show_ai_params_for_demo(cx));
                }
                "db-form" | "db-conn-form" | "database-form" => {
                    shell.open_nav(NavId::Database, cx);
                    shell.database_view.update(cx, |v, cx| v.open_add_conn(cx));
                }
                "settings" | "settings-general" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("general", cx));
                }
                "settings-notifications" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("notifications", cx));
                }
                "settings-shortcuts" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("shortcuts", cx));
                }
                "settings-ai" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("ai", cx));
                }
                "settings-data" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("data", cx));
                }
                "settings-remote" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("remote", cx));
                }
                "settings-about" => {
                    shell.open_nav(NavId::Settings, cx);
                    shell.settings_view.update(cx, |s, cx| s.set_tab_by_key("about", cx));
                }
                "theme-light" => {
                    shell.settings_view.update(cx, |s, cx| s.set_light(true, window, cx));
                    shell.open_nav(NavId::Settings, cx);
                }
                "overview-calendar" => {
                    shell.open_nav(NavId::Overview, cx);
                }
                "tabs" => {
                    shell.open_nav(NavId::Overview, cx);
                    shell.open_nav(NavId::Todos, cx);
                    shell.open_nav(NavId::Servers, cx);
                    shell.open_nav(NavId::Database, cx);
                    shell.tabs.select(2);
                    cx.notify();
                }
                "servers-form" => {
                    shell.open_nav(NavId::Servers, cx);
                    shell.server_view.update(cx, |v, cx| v.open_add_form_for_demo(cx));
                }
                "servers" => {
                    shell.open_nav(NavId::Servers, cx);
                }
                "db-test" => {
                    shell.open_nav(NavId::Database, cx);
                    let bridge2 = shell.bridge.clone();
                    let _ = bridge2;
                    shell.database_view.update(cx, |v, cx| {
                        v.demo_connect_and_test(cx);
                    });
                }
                _ => shell.open_nav(NavId::Overview, cx),
            }
        }
        // 首次启动保持展开，用户点开任一菜单页面后才自动收起。
        shell.sidebar_collapsed = false;
        cx.defer_in(window, move |this, win, app| {
            if let Ok(mode) = std::env::var("SUPERTOOL_LITE_P4_DEMO") {
                match mode.as_str() {
                    "audit" | "audit-detail" | "w4-audit" => {
                        this.open_nav(NavId::Audit, app);
                        this.audit_view.update(app, |v, cx| v.demo_open_first_detail(cx));
                    }
                    "backup" | "w5-backup" => {
                        this.open_nav(NavId::Backup, app);
                        this.backup_view.update(app, |v, cx| v.reload(cx));
                    }
                    "backup-export" | "backup-export-modal" => {
                        this.open_nav(NavId::Backup, app);
                        this.backup_view.update(app, |v, cx| { v.reload(cx); v.open_export_modal(cx); });
                    }
                    "backup-import" | "backup-import-modal" => {
                        this.open_nav(NavId::Backup, app);
                        this.backup_view.update(app, |v, cx| { v.reload(cx); v.open_import_modal(cx); });
                    }
                    "backup-restore" | "backup-restore-modal" => {
                        this.open_nav(NavId::Backup, app);
                        this.backup_view.update(app, |v, cx| { v.reload(cx); v.demo_open_restore(cx); });
                    }
                    "backup-task-form" | "backup-form" => {
                        this.open_nav(NavId::Backup, app);
                        this.backup_view.update(app, |v, cx| { v.reload(cx); v.open_task_form_demo(cx); });
                    }
                    "git" | "git-list" => {
                        this.open_nav(NavId::Git, app);
                        this.git_view.update(app, |v, cx| v.reload(cx));
                    }
                    "git-add-form" | "git-repo-form" => {
                        this.open_nav(NavId::Git, app);
                        this.git_view.update(app, |v, cx| { v.reload(cx); v.open_add_for_demo(cx); });
                    }
                    "git-branch-form" | "git-branch-popup" | "git-push-dialog" => {
                        this.open_nav(NavId::Git, app);
                        let repo_id = std::env::var("SUPERTOOL_LITE_W4_REPO")
                            .or_else(|_| std::env::var("SUPERTOOL_LITE_P4_GIT_REPO"))
                            .unwrap_or_default();
                        this.git_view.update(app, |v, cx| v.reload(cx));
                        if !repo_id.is_empty() {
                            let gh = this.git_view.clone();
                            let mode_s = mode.clone();
                            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                            this.bridge.tokio_handle().spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                                let _ = tx.send(());
                            });
                            app.spawn(async move |_this, app| {
                                let _ = rx.await;
                                let _ = gh.update(app, move |v, cx| {
                                    if let Some(r) = v.repos.iter().find(|r| r.id == repo_id).cloned() {
                                        v.open_repo(r, cx);
                                    }
                                    match mode_s.as_str() {
                                        "git-branch-form" => v.open_create_branch_for_demo(cx),
                                        "git-branch-popup" => v.open_branch_popup_for_demo(cx),
                                        _ => v.open_push_dialog_for_demo(cx),
                                    }
                                });
                            }).detach();
                        }
                    }
                    "cicd-wizard" => {
                        this.open_nav(NavId::CiCd, app);
                        this.cicd_view.update(app, |v, cx| { v.open_wizard(None, 0, win, cx); v.apply_default_repo(win, cx); });
                    }
                    "logs" => {
                        this.open_nav(NavId::Logs, app);
                    }
                    "logs-preset-form" | "logs-preset-edit" | "logs-delete-confirm" | "logs-search" => {
                        let action = mode.strip_prefix("logs-").unwrap_or("search").to_string();
                        this.logs_view.update(app, |v, _cx| v.set_pending_demo(&action));
                        this.open_nav(NavId::Logs, app);
                    }
                    "cicd-deploy" => {
                        this.open_nav(NavId::CiCd, app);
                        this.cicd_view.update(app, |v, cx| v.demo_deploy_tab(cx));
                    }
                    "cicd-config-tree" => {
                        this.open_nav(NavId::CiCd, app);
                        this.cicd_view.update(app, |v, cx| v.demo_config_tree(cx));
                    }
                    "cicd-group-modal" => {
                        this.open_nav(NavId::CiCd, app);
                        this.cicd_view.update(app, |v, cx| v.demo_group_modal(win, cx));
                    }
                    "cicd-wizard-1" | "cicd-wizard-2" | "cicd-wizard-3" | "cicd-wizard-4" => {
                        this.open_nav(NavId::CiCd, app);
                        let step = mode.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(1) as usize - 1;
                        this.cicd_view.update(app, move |v, cx| { v.demo_wizard(step, win, cx); v.apply_default_repo(win, cx); });
                    }
                    "edit-task-form" | "todo-edit-form" => {
                        this.open_nav(NavId::Todos, app);
                        let th = this.todo_view.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        this.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
                            let _ = tx.send(());
                        });
                        app.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = th.update(app, |v, cx| {
                                if let Some(first) = v.first_open_id() { v.open_edit_modal_for(first, cx); }
                            });
                        }).detach();
                    }
                    "todo-add-form" => {
                        this.open_nav(NavId::Todos, app);
                        this.todo_view.update(app, |v, cx| v.open_add_modal(cx));
                    }
                    "todo-delete-confirm" => {
                        this.open_nav(NavId::Todos, app);
                        let th = this.todo_view.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        this.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
                            let _ = tx.send(());
                        });
                        app.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = th.update(app, |v, cx| {
                                if let Some(first) = v.first_open_id() { v.open_delete_confirm(first, cx); }
                            });
                        }).detach();
                    }
                    "server-list-view" => {
                        this.open_nav(NavId::Servers, app);
                        this.server_view.update(app, |v, cx| v.set_view_mode(super::server_view::ServerViewMode::List, cx));
                    }
                    "devtools-tool-workspace" => {
                        this.open_nav(NavId::DevTools, app);
                        this.devtools_view.update(app, |v, cx| v.select_tool_deferred("json", cx));
                    }
                    "accounting-form" => {
                        this.open_nav(NavId::Accounting, app);
                        this.accounting_view.update(app, |v, cx| v.open_form(None, cx));
                    }
                    "accounting-more-fields" => {
                        this.open_nav(NavId::Accounting, app);
                        this.accounting_view.update(app, |v, cx| { v.open_form_with_more(cx); });
                    }
                    "accounting-budget" => {
                        this.open_nav(NavId::Accounting, app);
                        this.accounting_view.update(app, |v, cx| v.demo_open_budget(cx));
                    }
                    "accounting-category" => {
                        this.open_nav(NavId::Accounting, app);
                        this.accounting_view.update(app, |v, cx| v.demo_open_category(cx));
                    }
                    "accounting-templates" => {
                        this.open_nav(NavId::Accounting, app);
                        this.accounting_view.update(app, |v, cx| v.demo_open_templates(cx));
                    }
                    "accounting-edit-form" | "accounting-delete-confirm" | "accounting-preview" => {
                        this.open_nav(NavId::Accounting, app);
                        let av = this.accounting_view.clone();
                        let mode = mode.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        this.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                            let _ = tx.send(());
                        });
                        app.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = av.update(app, |v, cx| match mode.as_str() {
                                "accounting-edit-form" => v.demo_open_edit_first(cx),
                                "accounting-delete-confirm" => v.demo_open_delete_confirm(cx),
                                _ => v.demo_open_preview_first(cx),
                            });
                        }).detach();
                    }
                    "projects" | "w3-projects" => {
                        this.open_nav(NavId::Projects, app);
                    }
                    "project-add-form" | "projects-form" | "project-form" => {
                        this.open_nav(NavId::Projects, app);
                        this.project_view.update(app, |v, cx| v.demo_open_add(cx));
                    }
                    "project-edit-form" | "project-edit" => {
                        this.open_nav(NavId::Projects, app);
                        this.project_view.update(app, |v, cx| v.demo_open_edit_first(cx));
                    }
                    "project-delete-confirm" | "project-delete" => {
                        this.open_nav(NavId::Projects, app);
                        this.project_view.update(app, |v, cx| v.demo_open_delete_first(cx));
                    }
                    "project-detail" | "w3-project-detail" => {
                        this.open_nav(NavId::Projects, app);
                        this.project_view.update(app, |v, cx| {
                            v.demo_open_detail_first(super::project_view::DetailTab::Active, cx)
                        });
                    }
                    "project-detail-git" | "w3-project-git" => {
                        this.open_nav(NavId::Projects, app);
                        this.project_view.update(app, |v, cx| {
                            v.demo_open_detail_first(super::project_view::DetailTab::Git, cx)
                        });
                    }
                    "project-detail-completed" => {
                        this.open_nav(NavId::Projects, app);
                        this.project_view.update(app, |v, cx| {
                            v.demo_open_detail_first(super::project_view::DetailTab::Completed, cx)
                        });
                    }
                    "notes" | "w6-notes" => {
                        this.open_nav(NavId::Notes, app);
                        this.notes_view.update(app, |v, cx| v.reload(cx));
                    }
                    "notes-group-create" => {
                        this.open_nav(NavId::Notes, app);
                        this.notes_view.update(app, |v, cx| { v.reload(cx); v.open_create_group(cx); });
                    }
                    "notes-select-first" => {
                        this.open_nav(NavId::Notes, app);
                        let nv = this.notes_view.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        this.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                            let _ = tx.send(());
                        });
                        app.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = nv.update(app, |v, cx| v.demo_select_first(cx));
                        }).detach();
                    }
                    "notes-delete-confirm" | "notes-delete-group-confirm" | "notes-rename-group" => {
                        this.open_nav(NavId::Notes, app);
                        let nv = this.notes_view.clone();
                        let mode2 = mode.clone();
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        this.bridge.tokio_handle().spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                            let _ = tx.send(());
                        });
                        app.spawn(async move |_this, app| {
                            let _ = rx.await;
                            let _ = nv.update(app, |v, cx| match mode2.as_str() {
                                "notes-delete-group-confirm" => v.demo_delete_first_group(cx),
                                "notes-rename-group" => v.demo_open_rename_first_group(cx),
                                _ => v.demo_delete_first_note(cx),
                            });
                        }).detach();
                    }
                    "db-form" | "db-conn-form" | "database-form" => {
                        this.open_nav(NavId::Database, app);
                        this.database_view.update(app, |v, cx| v.open_add_conn(cx));
                    }
                    "db-selected-tree" | "db-tabs" => {
                        this.open_nav(NavId::Database, app);
                        this.database_view.update(app, |v, cx| v.demo_setup_tabs(win, cx));
                    }
                    "db-unlock" => {
                        this.open_nav(NavId::Database, app);
                        this.database_view.update(app, |v, cx| {
                            v.demo_setup_tabs(win, cx);
                            v.confirm_unlock = true;
                            cx.notify();
                        });
                    }
                    "todo-dark" => this.open_nav(NavId::Todos, app),
                    "todo-light" => {
                        this.settings_view.update(app, |s, cx| s.set_light(true, win, cx));
                        this.open_nav(NavId::Todos, app);
                    }
                    "servers-tree" => {
                        this.open_nav(NavId::Servers, app);
                        this.server_view.update(app, |v, cx| v.open_group_modal_for_demo(cx));
                    }
                    "servers-form" => {
                        this.open_nav(NavId::Servers, app);
                        this.server_view.update(app, |v, cx| v.open_add(cx));
                    }
                    "settings" | "settings-general" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("general", cx));
                    }
                    "settings-notifications" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("notifications", cx));
                    }
                    "settings-shortcuts" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("shortcuts", cx));
                    }
                    "settings-ai" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("ai", cx));
                    }
                    "settings-ai-form" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| {
                            s.set_tab_by_key("ai", cx);
                            s.open_ai_form(None, cx);
                        });
                    }
                    "settings-data" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("data", cx));
                    }
                    "settings-remote" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("remote", cx));
                    }
                    "settings-about" => {
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, |s, cx| s.set_tab_by_key("about", cx));
                    }
                    m if m.starts_with("settings-theme-") => {
                        let theme_id = m.strip_prefix("settings-theme-").unwrap_or("supertool").to_string();
                        this.open_nav(NavId::Settings, app);
                        this.settings_view.update(app, move |s, cx| {
                            s.set_tab_by_key("general", cx);
                            s.set_theme(&theme_id, cx);
                        });
                    }
                    "theme-light" => {
                        this.settings_view.update(app, |s, cx| s.set_light(true, win, cx));
                        this.open_nav(NavId::Settings, app);
                    }
                    "overview-calendar" => this.open_nav(NavId::Overview, app),
                    "overview-quick-todo" | "dashboard-quick-todo" => {
                        this.open_nav(NavId::Overview, app);
                        this.overview_view.update(app, |v, cx| v.open_quick_todo(cx));
                    }
                    "tabs" => {
                        this.open_nav(NavId::Overview, app);
                        this.open_nav(NavId::Todos, app);
                        this.open_nav(NavId::Servers, app);
                        this.open_nav(NavId::Database, app);
                        this.tabs.select(2);
                        app.notify();
                    }
                    "disk-whitelist" => {
                        this.open_nav(NavId::DiskCleaner, app);
                        let dir = std::env::var("SUPERTOOL_LITE_P4_DISK_DIR").unwrap_or_else(|_| "/tmp/p4-disk-demo".into());
                        let custom = std::env::var("SUPERTOOL_LITE_P4_CUSTOM_DIR").unwrap_or_default();
                        this.disk_cleaner_view.update(app, |v, cx| v.demo_prepare(&dir, &custom, win, cx));
                    }
                    _ => {}
                }
            }
        });
        shell
    }

    pub fn open_project_detail(&mut self, id: String, cx: &mut Context<Self>) {
        self.open_nav(NavId::Projects, cx);
        self.project_view.update(cx, |v, cx| v.open_detail(id, cx));
    }

    pub fn open_nav_from_hub(&mut self, nav: NavId, cx: &mut Context<Self>) {
        self.open_nav(nav, cx);
        self.hub_return = true;
        cx.notify();
    }

    pub(crate) fn open_nav(&mut self, nav: NavId, cx: &mut Context<Self>) {
        self.handoff = None;
        self.hub_return = false;
        // 打开菜单页面即自动收起侧栏，为右侧内容让出空间。
        self.sidebar_collapsed = true;
        self.tabs.open_or_focus_main(nav);
        if nav == NavId::Overview { self.overview_view.update(cx, |v, cx| v.refresh(cx)); }
        if nav == NavId::Todos { self.todo_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::CiCd { self.cicd_view.update(cx, |v, cx| v.ensure_loaded(cx)); }
        if nav == NavId::Logs { self.logs_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Nginx { self.nginx_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Notes { self.notes_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Projects { self.project_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Backup { self.backup_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Mfa { self.mfa_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Weekly { self.weekly_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Vpn { self.vpn_view.update(cx, |v, cx| v.reload(cx)); }
        while self.tabs.tabs.len() > 6 {
            let idx = (0..self.tabs.tabs.len()).find(|i| *i != self.tabs.active).unwrap_or(0);
            self.close_tab(idx, cx);
        }
        if nav == NavId::Audit { self.audit_view.update(cx, |v, cx| v.reload(cx)); }
        if nav == NavId::Messages { self.messages_view.update(cx, |v, cx| v.reload(cx)); }
        self.status = format!("当前模块：{}", nav.label());
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(TabKind::Terminal { index: ti, .. }) = self.tabs.tabs.get(index).cloned() {
            if let Some((_, view)) = self.terminals.get(ti) {
                view.update(cx, |terminal, cx| terminal.close_all_sessions(cx));
            }
        }
        if let Some(removed) = self.tabs.close(index) {
            self.status = match removed {
                TabKind::Main(nav) => format!("已关闭标签：{}", nav.label()),
                TabKind::Terminal { .. } => "终端会话已关闭并清理".to_string(),
            };
            // 关闭激活的终端标签后，把键盘焦点交给相邻的终端标签（若存在）。
            if let Some(ti) = self.tabs.active_terminal()
                && let Some((_, view)) = self.terminals.get(ti)
            {
                view.update(cx, |v, cx| v.request_focus(cx));
            }
            cx.notify();
        }
    }

    fn open_handoff(&mut self, page: HandoffPage, cx: &mut Context<Self>) {
        self.handoff = Some(page);
        self.tabs.active = 0;
        self.sidebar_collapsed = true;
        self.status = format!("{}（由原版/Web 承接）", page.label);
        cx.notify();
    }

    fn open_terminal(&mut self, server_id: &str, server_name: &str, cx: &mut Context<Self>) {
        let (host, port, environment) = self
            .bridge
            .core()
            .db_read(|conn| {
                conn.query_row(
                    "SELECT host, port, COALESCE(environment, '') FROM servers WHERE id = ?1",
                    rusqlite::params![server_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, String>(2).unwrap_or_default(),
                        ))
                    },
                )
                .map_err(|e| e.to_string())
            })
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_else(|| ("unknown".into(), 22, String::new()));
        self.server_host = host;
        self.server_port = port.max(1) as u32;
        self.handoff = None;
        self.terminal_counter += 1;
        let title = format!("终端 {} · {}", server_name, self.terminal_counter);
        let server_view_handle = self.server_view.clone();
        let view = cx.new(|cx| {
            TerminalView::new_full(
                self.window_handle,
                cx,
                self.bridge.clone(),
                server_id.to_string(),
                server_name.to_string(),
                self.server_host.clone(),
                self.server_port,
                self.terminals.len() + 1,
                false,
                None,
                Some(server_view_handle),
            )
        });
        view.update(cx, |v, _| v.server_environment = environment);
        let term_index = self.terminals.len();
        self.terminals.push((title.clone(), view));
        self.tabs.open_terminal(term_index, title.clone());
        while self.tabs.tabs.len() > 6 {
            let idx = (0..self.tabs.tabs.len()).find(|i| *i != self.tabs.active).unwrap_or(0);
            self.close_tab(idx, cx);
        }
        self.status = format!("已打开 {}（点击终端页「关闭会话」清理 PTY）", title);
        cx.notify();
    }

    fn close_active_terminal(&mut self, cx: &mut Context<Self>) {
        if self.tabs.active_terminal().is_some() {
            let pos = self.tabs.active;
            self.close_tab(pos, cx);
        }
    }

    fn select_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tabs.select(index);
        self.handoff = None;
        if let Some(ti) = self.tabs.active_terminal()
            && let Some((_, view)) = self.terminals.get(ti)
        {
            view.update(cx, |v, cx| v.request_focus(cx));
        }
        self.status = format!("当前标签：{}", self.tabs.label(self.tabs.active));
        cx.notify();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        cx.notify();
    }

    fn render_content(&self, cx: &mut App) -> AnyElement {
        if let Some(ti) = self.tabs.active_terminal()
            && let Some((_, view)) = self.terminals.get(ti)
        {
            return view.clone().into_any_element();
        }
        if let Some(handoff) = self.handoff {
            return v_flex()
                .flex_1()
                .size_full()
                .bg(super::ui_style::page_bg())
                .p_4()
                .gap_4()
                .child(
                    div().id("handoff-header").flex().flex_col().gap_1()
                        .child(div().text_xs().text_color(super::ui_style::muted_c()).child("原版功能入口"))
                        .child(Label::new(handoff.label).text_xl().id("handoff-title"))
                        .child(Label::new("该模块在 Lite 验证版中由原版 SuperTool / Web 端承接").text_sm().text_color(super::ui_style::muted_c()).id("handoff-sub")),
                )
                .child(
                    super::ui_style::card("handoff-card")
                        .flex().flex_col().gap_3()
                        .child(Label::new("承接说明").text_sm().id("handoff-reason-title"))
                        .child(Label::new(handoff.reason).text_sm().text_color(super::ui_style::muted_c()).id("handoff-reason")),
                )
                .into_any_element();
        }
        if let Some(nav) = self.tabs.active_main() {
            match nav {
                NavId::Overview => self.overview_view.clone().into_any_element(),
                NavId::Todos => self.todo_view.clone().into_any_element(),
                NavId::Servers => self.server_view.clone().into_any_element(),
                NavId::Database | NavId::SqlEditor => self.database_view.clone().into_any_element(),
                NavId::AiChat => self.ai_view.clone().into_any_element(),
                NavId::Settings => self.settings_view.clone().into_any_element(),
            NavId::Projects => self.project_view.clone().into_any_element(),
            NavId::CiCd => self.cicd_view.clone().into_any_element(),
            NavId::Git => self.git_view.clone().into_any_element(),
            NavId::Logs => self.logs_view.clone().into_any_element(),
            NavId::Audit => self.audit_view.clone().into_any_element(),
            NavId::Alert => self.alert_view.clone().into_any_element(),
            NavId::Backup => self.backup_view.clone().into_any_element(),
            NavId::Nginx => self.nginx_view.clone().into_any_element(),
            NavId::Notes => self.notes_view.clone().into_any_element(),
            NavId::Mfa => self.mfa_view.clone().into_any_element(),
            NavId::Accounting => self.accounting_view.clone().into_any_element(),
            NavId::Weekly => self.weekly_view.clone().into_any_element(),
            NavId::MoreHub => self.more_hub_view.clone().into_any_element(),
            NavId::Vpn => self.vpn_view.clone().into_any_element(),
            NavId::DiskCleaner => self.disk_cleaner_view.clone().into_any_element(),
            NavId::DevTools => self.devtools_view.clone().into_any_element(),
            NavId::Messages => self.messages_view.clone().into_any_element(),
                NavId::Terminal => {
                    if let Some((_, view)) = self.terminals.last() {
                        view.clone().into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .size_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(div().text_xl().child("SSH 终端"))
                            .child(div().text_sm().text_color(cx.theme().muted_foreground).child("请先在「服务器」页点击「连接」打开终端会话"))
                            .into_any_element()
                    }
                }
            }
        } else {
            div().size_full().bg(super::ui_style::page_bg()).into_any_element()
        }
    }

    /// 对齐原版品牌区：h-14、zap 图标 chip + SuperTool / 运维工具箱 + 折叠图标按钮。
    fn render_brand(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let handle = cx.entity().clone();
        let primary = super::ui_style::primary_hex();
        let icon_chip = div()
            .id("brand-icon")
            .flex()
            .items_center()
            .justify_center()
            .w(px(32.))
            .h(px(32.))
            .rounded(px(10.))
            .flex_shrink_0()
            .bg(super::ui_style::tinted(primary, 0.15))
            .text_color(super::ui_style::primary_c())
            .child(super::icons::brand_icon());
        let mut brand = h_flex()
            .id("lite-brand")
            .h(px(56.))
            .px(px(8.))
            .flex_shrink_0()
            .items_center()
            .gap(px(10.))
            .justify_between()
            .border_b_1()
            .border_color(super::ui_style::border_c());
        if self.sidebar_collapsed {
            let handle = handle.clone();
            brand = brand.justify_center().child(
                icon_chip
                    .cursor_pointer()
                    .on_click(move |_, _, app| {
                        let _ = handle.update(app, |shell, cx| {
                            if shell.sidebar_collapsed {
                                shell.toggle_sidebar(cx);
                            }
                        });
                    }),
            );
        } else {
            brand = brand
                .child(
                    div()
                        .id("brand-main")
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .flex_1()
                        .min_w(px(0.))
                        .child(icon_chip)
                        .child(
                            div()
                                .id("brand-text")
                                .min_w(px(0.))
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .font_weight(gpui_kit::FontWeight::BOLD)
                                        .text_color(super::ui_style::text_c())
                                        .child("SuperTool"),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .line_height(px(14.))
                                        .text_color(super::ui_style::muted_c())
                                        .child("运维工具箱"),
                                ),
                        ),
                )
                .child(
                    Button::new("brand-collapse")
                        .ghost()
                        .xsmall()
                        .w(px(28.))
                        .h(px(28.))
                        .p_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(super::ui_style::muted_c())
                                .child(super::icons::chevron_left_icon(16.)),
                        )
                        .on_click(move |_, _, app| {
                            let _ = handle.update(app, |shell, cx| shell.toggle_sidebar(cx));
                        }),
                );
        }
        brand
    }

    fn render_group_item(
        &self,
        group_idx: usize,
        item_idx: usize,
        item: super::theme::MenuItem,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let handle = cx.entity().clone();
        let active = match item.kind {
            super::theme::MenuKind::Implemented { nav } => {
                self.tabs.active_main() == Some(NavId::from_u8(nav).unwrap_or(NavId::Overview)) && self.handoff.is_none()
            }
            super::theme::MenuKind::Handoff { .. } => false,
        };
        h_flex()
            .id(ElementId::Name(format!("nav-{}-{}", group_idx, item_idx).into()))
            .items_center()
            .gap_2()
            .py_1()
            .when(self.sidebar_collapsed, |this| this.px_1().justify_center())
            .when(!self.sidebar_collapsed, |this| this.px_2())
            .rounded(px(8.))
            .border_l_2()
            .border_color(if active { hex_color(PRIMARY) } else { super::ui_style::tinted(0x5fc8f5, 0.0) })
            .when(active, |this| this.bg(super::ui_style::tinted(0x5fc8f5, 0.12)))
            .hover(|s| s.bg(super::ui_style::border_c()))
            .child(
                div()
                    .id(ElementId::Name(format!("nav-chip-{}-{}", group_idx, item_idx).into()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(8.))
                    .bg(nav_chip_bg(item.view_id, active))
                    .text_color(hex_color(nav_icon_color(item.view_id)))
                    .child(super::icons::tabler_icon(item.view_id, 17.0)),
            )
            .when(!self.sidebar_collapsed, |this| {
                this.child(
                    div()
                        .id(ElementId::Name(format!("nav-label-{}-{}", group_idx, item_idx).into()))
                        .flex_1()
                        .text_sm()
                        .text_color(if active { super::ui_style::text_c() } else { super::ui_style::muted_c() })
                        .child(item.label),
                )
                .when(active, |this| {
                    this.child(
                        div()
                            .id(ElementId::Name(format!("nav-dot-{}-{}", group_idx, item_idx).into()))
                            .w(px(6.))
                            .h(px(6.))
                            .rounded_full()
                            .bg(hex_color(PRIMARY)),
                    )
                })
            })
            .on_click(move |_, _, app| {
                let _ = handle.update(app, |shell, cx| match item.kind {
                    super::theme::MenuKind::Implemented { nav } => {
                        if let Some(nav) = NavId::from_u8(nav) {
                            shell.open_nav(nav, cx)
                        }
                    }
                    super::theme::MenuKind::Handoff { label, reason } => {
                        shell.open_handoff(HandoffPage { label, reason }, cx)
                    }
                });
            })
    }
}

impl Render for LiteShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((server_id, server_name, sftp)) = self.server_view.read(cx).take_pending_terminal() {
            self.open_terminal(&server_id, &server_name, cx);
            if sftp {
                let view = self.terminals.last().map(|(_, v)| v.clone());
                if let Some(view) = view {
                    view.update(cx, |v, cx| v.toggle_sftp(cx));
                }
            }
        }
        let this = cx.entity().clone();
        let nav_collapsed = self.sidebar_collapsed;
        let show_hub_return = self.hub_return && self.handoff.is_none() && self.tabs.active_terminal().is_none() && self.tabs.active_main() != Some(NavId::MoreHub);
        let return_handle = cx.entity().clone();
        let home_handle = cx.entity().clone();

        let root = div()
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .bg(super::ui_style::page_bg())
            // 全局 Action 监听挂在根节点（聚焦节点的祖先），终端「关闭会话」等
            // action 才能沿焦点路径冒泡到根；原先挂在同级 canvas 节点上监听不到。
            .on_action(cx.listener(|shell, action: &ConnectServer, _window, cx| {
                shell.open_terminal(&action.server_id, &action.server_name, cx);
            }))
            .on_action(cx.listener(|shell, _: &CloseActiveTerminal, _window, cx| {
                shell.close_active_terminal(cx);
            }))
            .on_action(cx.listener(|shell, action: &GotoNav, _window, cx| {
                if let Some(nav) = NavId::from_u8(action.nav_id) {
                    shell.open_nav(nav, cx);
                }
            }))
            .on_action(cx.listener(|shell, action: &RenameTerminalTab, _window, cx| {
                let idx = action.tab_index.saturating_sub(1);
                if let Some((title, _)) = shell.terminals.get_mut(idx) {
                    *title = action.title.clone();
                }
                shell.tabs.rename_terminal(idx, action.title.clone());
                shell.status = format!("终端标签已重命名为 {}", action.title);
                cx.notify();
            }))
            // 紧凑侧栏：180px 展开 / 52px 收起（打开菜单页面后自动收起）
            .child(
                div()
                    .id("lite-sidebar")
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h_full()
                    .w(px(sidebar_width(nav_collapsed)))
                    .bg(super::ui_style::sidebar_bg())
                    .border_r_1()
                    .border_color(super::ui_style::border_c())
                    .overflow_hidden()
                    .child(self.render_brand(cx))
                    .child(
                        div()
                            .id("lite-nav-groups")
                            .flex_1()
                            .overflow_y_scroll()
                            .when(nav_collapsed, |this| this.px_1().py_2())
                            .when(!nav_collapsed, |this| this.p_2())
                            .flex()
                            .flex_col()
                            .gap_3()
                            .children(SIDEBAR_GROUPS.iter().enumerate().map(|(gi, group)| {
                                div()
                                    .id(ElementId::Name(format!("nav-group-{}", gi).into()))
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .when(!nav_collapsed, |this| {
                                        this.child(
                                            div()
                                                .id(ElementId::Name(format!("nav-group-label-{}", gi).into()))
                                                .px_2()
                                                .pt_1()
                                                .pb_1()
                                                .text_xs()
                                                
                                                .text_color(super::ui_style::muted_c())
                                                .child(group.label),
                                        )
                                    })
                                    .children(group.items.iter().enumerate().map(|(ii, item)| {
                                        self.render_group_item(gi, ii, *item, cx).into_any_element()
                                    }))
                            })),
                    )
                    // 底部工具条：原版双图标按钮（更多功能（含设置） / AI 配置助手）
                    .child({
                        let active_more = self.handoff.is_none() && self.tabs.active_main().is_some_and(is_more_hub_nav);
                        let active_ai = self.tabs.active_main() == Some(NavId::AiChat) && self.handoff.is_none();
                        let h_more = cx.entity().clone();
                        let h_ai = cx.entity().clone();
                        let make_footer_btn = |id: &'static str,
                                               view_id: &'static str,
                                               _tip: &'static str,
                                               active: bool|
                         -> gpui_kit::Stateful<gpui_kit::Div> {
                            let chip = div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(20.))
                                .h(px(20.))
                                .rounded(px(6.))
                                .flex_shrink_0()
                                .bg(nav_chip_bg(view_id, active))
                                .text_color(hex_color(nav_icon_color(view_id)))
                                .child(super::icons::footer_icon(view_id));
                            div()
                                .id(id)
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(32.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|s| s.bg(super::ui_style::tinted(super::ui_style::active_theme().base_content, 0.06)))
                                .when(nav_collapsed, |s| s.w(px(32.)))
                                .when(!nav_collapsed, |s| s.flex_1())
                                .child(chip)
                        };
                        h_flex()
                            .id("lite-sidebar-footer")
                            .gap(px(4.))
                            .px(px(8.))
                            .py(px(6.))
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(super::ui_style::border_c())
                            .when(nav_collapsed, |s| s.flex_col().items_center())
                            .child(
                                make_footer_btn("footer-settings", "more", "更多功能（含设置）", active_more)
                                    .on_click(move |_, _, app| {
                                        let _ = h_more.update(app, |shell, cx| shell.open_nav(NavId::MoreHub, cx));
                                    }),
                            )
                            .child(
                                make_footer_btn("footer-assistant", "assistant", "AI 配置助手", active_ai)
                                    .on_click(move |_, _, app| {
                                        let _ = h_ai.update(app, |shell, cx| shell.open_nav(NavId::AiChat, cx));
                                    }),
                            )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        // 原版 40px TabBar：每个标签带对应 viewId 图标（14px）+ 文案 + ×
                        div()
                            .id("lite-tabbar")
                            .w_full()
                            .h(px(40.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(8.))
                            .bg(super::ui_style::page_bg())
                            .border_b_1()
                            .border_color(super::ui_style::border_c())
                            .overflow_hidden()
                            .child(
                                Button::new("tab-home").ghost().xsmall().label("← 主页").tooltip("返回综合看板")
                                    .on_click(move |_, _, app| {
                                        let _ = home_handle.update(app, |shell, cx| shell.open_nav(NavId::Overview, cx));
                                    }),
                            )
                            .children(self.tabs.tabs.iter().enumerate().map(|(i, tab)| {
                                let active = i == self.tabs.active;
                                let select_handle = this.clone();
                                let close_handle = this.clone();
                                let view_id = match tab {
                                    TabKind::Main(nav) => nav.view_id(),
                                    TabKind::Terminal { .. } => "terminal",
                                };
                                let label = self.tabs.label(i);
                                let tab_env = match tab {
                                    TabKind::Terminal { index: ti, .. } => self
                                        .terminals
                                        .get(*ti)
                                        .map(|(_, v)| v.read(cx).server_environment.clone())
                                        .unwrap_or_default(),
                                    TabKind::Main(_) => String::new(),
                                };
                                let active_text = super::ui_style::text_c();
                                let inactive_text = {
                                    let mut c = super::ui_style::text_c();
                                    c.a = 0.58;
                                    c
                                };
                                let pill = h_flex()
                                    .id(ElementId::Name(format!("lite-tab-{}", i).into()))
                                    .h(px(30.))
                                    .px(px(10.))
                                    .rounded(px(8.))
                                    .gap(px(6.))
                                    .items_center()
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if active { super::ui_style::border_c() } else { super::ui_style::tinted(0x000000, 0.0) })
                                    .when(active, |s| s.bg(super::ui_style::card_bg()))
                                    .hover(|s| s.bg(super::ui_style::tinted(0xffffff, 0.06)))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .text_color(hex_color(nav_icon_color(view_id)))
                                            .child(super::icons::tabler_icon(view_id, 14.)),
                                    )
                                    .when(!super::server_state::env_label(&tab_env).is_empty(), |p| {
                                        let hex = super::server_state::env_color_hex(&tab_env);
                                        p.child(
                                            div()
                                                .px(px(4.))
                                                .py(px(1.))
                                                .rounded(px(3.))
                                                .bg(super::ui_style::tinted(hex, if super::server_state::is_prod_env(&tab_env) { 0.9 } else { 0.2 }))
                                                .child(
                                                    Label::new(super::server_state::env_label(&tab_env))
                                                        .text_size(px(9.))
                                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                        .text_color(if super::server_state::is_prod_env(&tab_env) { super::ui_style::color(0x1b1418) } else { super::ui_style::color(hex) }),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .max_w(px(120.))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_color(if active { active_text } else { inactive_text })
                                            .child(label),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(format!("close-tab-{}", i).into()))
                                            .ghost()
                                            .xsmall()
                                            .w(px(16.))
                                            .h(px(16.))
                                            .p_0()
                                            .child(super::icons::x_icon(10.))
                                            .on_click(move |_, _, app| {
                                                let _ = close_handle.update(app, |shell, cx| shell.close_tab(i, cx));
                                            }),
                                    )
                                    .on_click(move |_, _, app| {
                                        let _ = select_handle.update(app, |shell, cx| shell.select_tab(i, cx));
                                    });
                                pill.into_any_element()
                            })),
                    )
                    .when(show_hub_return, |p| {
                        p.child(
                            h_flex()
                                .id("hub-return-bar")
                                .w_full()
                                .flex_shrink_0()
                                .px(px(12.))
                                .py(px(4.))
                                .gap_2()
                                .items_center()
                                .border_b_1()
                                .border_color(super::ui_style::border_c())
                                .bg(super::ui_style::card_bg())
                                .child(
                                    Button::new("hub-return-btn")
                                        .ghost()
                                        .xsmall()
                                        .label("← 返回更多功能")
                                        .on_click(move |_, _, app| {
                                            let _ = return_handle.update(app, |shell, cx| shell.open_nav(NavId::MoreHub, cx));
                                        }),
                                )
                                .child(Label::new("从「更多功能」进入").text_xs().text_color(super::ui_style::muted_c())),
                        )
                    })
                    .child(self.render_content(cx)),
            );
        let mut root = root;
        if self.cicd_view.read(cx).has_group_modal() {
            root = root.child(self.cicd_view.read(cx).render_group_modal(self.cicd_view.clone(), cx));
        }
        if self.cicd_view.read(cx).has_switch_repo_modal() {
            root = root.child(self.cicd_view.read(cx).render_switch_repo_modal(self.cicd_view.clone(), cx));
        }
        if self.cicd_view.read(cx).has_pending_delete_group() {
            root = root.child(self.cicd_view.read(cx).render_delete_group_modal(self.cicd_view.clone(), cx));
        }
        if self.server_view.read(cx).has_server_modal() {
            let sv = self.server_view.clone();
            let modal = sv.read(cx).render_server_modals(sv.clone(), cx);
            root = root.child(modal);
        }
        if self.project_view.read(cx).has_project_modal() {
            let pv = self.project_view.clone();
            let modal = pv.read(cx).render_project_modals(pv.clone(), cx);
            root = root.child(modal);
        }
        root.into_any_element()
    }
}


#[cfg(test)]
mod sidebar_layout_tests {
    use super::*;

    #[test]
    fn sidebar_widths_are_compact() {
        assert_eq!(sidebar_width(false), 180.);
        assert_eq!(sidebar_width(true), 52.);
        assert!(sidebar_width(false) < 232.);
        assert!(sidebar_width(true) < 68.);
    }

    #[test]
    fn sidebar_rail_fits_icon_and_padding() {
        // 收起轨内可用宽度（左右各 4px 内边距）仍能容纳 28px 导航图标块与 32px 底部按钮。
        let inner = SIDEBAR_WIDTH_COLLAPSED - 8.;
        assert!(inner >= 28.);
        assert!(SIDEBAR_WIDTH_COLLAPSED - 16. >= 32.);
    }
}
