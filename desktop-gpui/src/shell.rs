//! 主壳骨架：对齐原版 `MainLayout.vue` 的分组侧栏 + 紧凑 TabBar + 状态栏。

use gpui_kit::component::button::Button;
use super::ai_view::AiView;
use super::alert_view::AlertView;
use super::backup_view::BackupView;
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
    tab::{Tab, TabBar},
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, DispatchPhase, ElementId, Entity, IntoElement, Render, Window,
    canvas, div, px,
};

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
}

impl NavId {
    pub const ALL: [NavId; 24] = [
        NavId::Overview, NavId::Todos, NavId::Servers, NavId::Database,
        NavId::SqlEditor, NavId::Terminal, NavId::AiChat, NavId::Settings,
        NavId::Projects, NavId::CiCd, NavId::Git, NavId::Logs, NavId::Audit,
        NavId::Alert, NavId::Backup, NavId::Nginx, NavId::Notes, NavId::Accounting,
        NavId::Weekly, NavId::MoreHub, NavId::Mfa, NavId::DevTools, NavId::Vpn,
        NavId::DiskCleaner,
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
        }
    }
    pub fn from_u8(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|n| *n as u8 == id)
    }
}

/// 原版有入口、但 Lite 不原生重写的模块承接提示（不出现无提示死按钮）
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
    status: String,
    terminal_counter: usize,
    server_host: String,
    server_port: u32,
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
        let more_hub_view = cx.new(|cx| MoreHubView::new(window, cx));
        let vpn_view = cx.new(|cx| VpnView::new(window, cx, bridge.clone()));
        let disk_cleaner_view = cx.new(|cx| DiskCleanerView::new(window, cx, bridge.clone()));
        let devtools_view = cx.new(|cx| DevToolsView::new(window, cx, bridge.clone()));
        cx.subscribe(&settings_view, |this, _s, ev: &TerminalFontSizeEvent, cx| {
            for (_, tv) in &this.terminals {
                tv.update(cx, |t, cx| t.set_font_size(ev.0, cx));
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
            status: "SuperTool Lite · 隔离数据目录 · CoreService 直连".to_string(),
            terminal_counter: 0,
            server_host: String::new(),
            server_port: 22,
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
                "ai" => NavId::AiChat,
                "settings" => NavId::Settings,
                _ => NavId::Overview,
            };
            shell.open_nav(nav, cx);
        }
        if let Ok(server_id) = std::env::var("SUPERTOOL_LITE_M2_DEMO") {
            shell.open_terminal(&server_id, "本地测试 sshd", cx);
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
                    shell.open_handoff(HandoffPage {
                        label: "消息（局域网聊天）",
                        reason: "原版 messages 路由直连独立 lanchat 库与 mDNS/TCP/UDP、WebRTC、远控画面，Rust 侧有 225 处 AppHandle 宿主耦合；Lite 不强行接 Tauri 桥接，也不做假聊天窗口，请使用原版 SuperTool。",
                    }, cx);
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
                            v.select_tool("diff", cx);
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
                "w5-backup" => {
                    shell.open_nav(NavId::Backup, cx);
                    shell.backup_view.update(cx, |v, cx| v.reload(cx));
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
                    shell.logs_view.update(cx, |v, cx| { v.reload(cx); v.run_local_demo_stream(cx); });
                }
                "w4-audit" => {
                    shell.open_nav(NavId::Audit, cx);
                    shell.audit_view.update(cx, |v, cx| {
                        v.reload(cx);
                        v.expanded = Some(1);
                    });
                }
                "w3-projects" => {
                    shell.open_nav(NavId::Projects, cx);
                    shell.project_view.update(cx, |v, cx| v.reload(cx));
                }
                "w3-project-git" => {
                    shell.open_nav(NavId::Projects, cx);
                    let pid = std::env::var("SUPERTOOL_LITE_W3_PROJECT_ID").unwrap_or_default();
                    shell.project_view.update(cx, move |v, cx| {
                        v.pending_detail_tab = Some(super::project_view::DetailTab::Git);
                        v.open_detail(pid.clone(), cx);
                        cx.notify();
                    });
                }
                "w3-project-detail" => {
                    shell.open_nav(NavId::Projects, cx);
                    let pid = std::env::var("SUPERTOOL_LITE_W3_PROJECT_ID").unwrap_or_default();
                    shell.project_view.update(cx, move |v, cx| v.open_detail(pid.clone(), cx));
                }
                "w3-cicd" => {
                    shell.open_nav(NavId::CiCd, cx);
                    shell.cicd_view.update(cx, |v, cx| v.reload(cx));
                }
                "w3-cicd-demo" => {
                    shell.open_nav(NavId::CiCd, cx);
                    shell.cicd_view.update(cx, |v, cx| { v.reload(cx); v.demo_trigger_local(cx); });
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
                "db-form" => {
                    shell.open_nav(NavId::Database, cx);
                    cx.defer_in(window, |this, win, app| {
                        let _ = win; this.database_view.update(app, |v, cx| v.open_add_conn(cx));
                    });
                }
                "settings-ai" => {
                    shell.open_nav(NavId::Settings, cx);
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
        if let Ok(mode) = std::env::var("SUPERTOOL_LITE_P4_DEMO") {
            match mode.as_str() {
                "todo-dark" => shell.open_nav(NavId::Todos, cx),
                "todo-light" => {
                    shell.settings_view.update(cx, |s, cx| s.set_light(true, window, cx));
                    shell.open_nav(NavId::Todos, cx);
                }
                "servers-tree" => {
                    shell.open_nav(NavId::Servers, cx);
                    shell.server_view.update(cx, |v, cx| { v.group_modal = true; cx.notify(); });
                }
                "db-tabs" => {
                    shell.open_nav(NavId::Database, cx);
                    cx.defer_in(window, |this, win, app| {
                        this.database_view.update(app, |v, cx| v.demo_setup_tabs(win, cx));
                    });
                }
                "db-unlock" => {
                    shell.open_nav(NavId::Database, cx);
                    cx.defer_in(window, |this, win, app| {
                        this.database_view.update(app, |v, cx| {
                            v.demo_setup_tabs(win, cx);
                            v.confirm_unlock = true;
                            cx.notify();
                        });
                    });
                }
                "disk-whitelist" => {
                    shell.open_nav(NavId::DiskCleaner, cx);
                    let dir = std::env::var("SUPERTOOL_LITE_P4_DISK_DIR").unwrap_or_else(|_| "/tmp/p4-disk-demo".into());
                    let custom = std::env::var("SUPERTOOL_LITE_P4_CUSTOM_DIR").unwrap_or_default();
                    cx.defer_in(window, move |this, win, app| {
                        this.disk_cleaner_view.update(app, |v, cx| v.demo_prepare(&dir, &custom, win, cx));
                    });
                }
                _ => {}
            }
        }
        shell
    }

    pub fn open_project_detail(&mut self, id: String, cx: &mut Context<Self>) {
        self.open_nav(NavId::Projects, cx);
        self.project_view.update(cx, |v, cx| v.open_detail(id, cx));
    }

    fn open_nav(&mut self, nav: NavId, cx: &mut Context<Self>) {
        self.handoff = None;
        self.tabs.open_or_focus_main(nav);
        self.status = format!("当前模块：{}", nav.label());
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(TabKind::Terminal { index: ti, .. }) = self.tabs.tabs.get(index).cloned() {
            if let Some((_, view)) = self.terminals.get(ti) {
                view.update(cx, |terminal, _| terminal.close_session());
            }
        }
        if let Some(removed) = self.tabs.close(index) {
            self.status = match removed {
                TabKind::Main(nav) => format!("已关闭标签：{}", nav.label()),
                TabKind::Terminal { .. } => "终端会话已关闭并清理".to_string(),
            };
            cx.notify();
        }
    }

    fn open_handoff(&mut self, page: HandoffPage, cx: &mut Context<Self>) {
        self.handoff = Some(page);
        self.tabs.active = 0;
        self.status = format!("{}（由原版/Web 承接）", page.label);
        cx.notify();
    }

    fn open_terminal(&mut self, server_id: &str, server_name: &str, cx: &mut Context<Self>) {
        let (host, port) = self
            .bridge
            .core()
            .db_read(|conn| {
                conn.query_row(
                    "SELECT host, port FROM servers WHERE id = ?1",
                    rusqlite::params![server_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                )
                .map_err(|e| e.to_string())
            })
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_else(|| ("unknown".into(), 22));
        self.server_host = host;
        self.server_port = port.max(1) as u32;
        self.handoff = None;
        self.terminal_counter += 1;
        let title = format!("终端 {} · {}", server_name, self.terminal_counter);
        let view = cx.new(|cx| {
            TerminalView::new(
                self.window_handle,
                cx,
                self.bridge.clone(),
                server_id.to_string(),
                server_name.to_string(),
                self.server_host.clone(),
                self.server_port,
                self.terminals.len() + 1,
            )
        });
        let term_index = self.terminals.len();
        self.terminals.push((title.clone(), view));
        self.tabs.open_terminal(term_index, title.clone());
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

    /// 对齐原版品牌区：h-14、图标 chip + SuperTool / 运维工具箱 + 折叠按钮
    fn render_brand(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let handle = cx.entity().clone();
        h_flex()
            .id("lite-brand")
            .h(px(56.))
            .px_2()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .justify_between()
            .border_b_1()
            .border_color(super::ui_style::border_c())
            .when(self.sidebar_collapsed, |this| this.justify_center())
            .child(
                div()
                    .id("brand-icon")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(10.))
                    .bg(cx.theme().accent)
                    .text_color(hex_color(PRIMARY))
                    .child(super::icons::brand_icon()),
            )
            .when(!self.sidebar_collapsed, |this| {
                this.child(
                    div()
                        .id("brand-text")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                
                                .text_color(super::ui_style::text_c())
                                .child("SuperTool"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(super::ui_style::muted_c())
                                .child("运维工具箱 · Lite"),
                        ),
                )
                .child(
                    Button::new("brand-collapse")
                        .xsmall()
                        .label("«")
                        .on_click(move |_, _, app| {
                            let _ = handle.update(app, |shell, cx| shell.toggle_sidebar(cx));
                        }),
                )
            })
            .when(self.sidebar_collapsed, |this| {
                let handle = cx.entity().clone();
                this.on_click(move |_, _, app| {
                    let _ = handle.update(app, |shell, cx| shell.toggle_sidebar(cx));
                })
            })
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
            .px_2()
            .py_1()
            .rounded(px(8.))
            .when(active, |this| this.bg(nav_chip_bg(item.view_id, true)))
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
        let this = cx.entity().clone();
        let action_handle = this.clone();
        let nav_collapsed = self.sidebar_collapsed;

        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(super::ui_style::page_bg())
            .child(canvas(
                |_, _, _| {},
                move |_, _, window, _cx| {
                    let connect_handle = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<ConnectServer>(), move |action, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && let Some(connect) = action.downcast_ref::<ConnectServer>()
                        {
                            let _ = connect_handle.update(cx, |shell, cx| {
                                shell.open_terminal(&connect.server_id, &connect.server_name, cx)
                            });
                        }
                    });
                    let close_handle = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<CloseActiveTerminal>(), move |_, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            let _ = close_handle.update(cx, |shell, cx| shell.close_active_terminal(cx));
                        }
                    });
                    let goto_handle = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<GotoNav>(), move |action, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && let Some(goto) = action.downcast_ref::<GotoNav>()
                            && let Some(nav) = NavId::from_u8(goto.nav_id)
                        {
                            let _ = goto_handle.update(cx, |shell, cx| shell.open_nav(nav, cx));
                        }
                    });
                    let rename_handle = action_handle.clone();
                    window.on_action(std::any::TypeId::of::<RenameTerminalTab>(), move |action, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && let Some(rename) = action.downcast_ref::<RenameTerminalTab>()
                        {
                            let _ = rename_handle.update(cx, |shell, cx| {
                                if let Some((title, _)) = shell.terminals.get_mut(rename.tab_index.saturating_sub(1)) {
                                    *title = rename.title.clone();
                                    shell.status = format!("终端标签已重命名为 {}", rename.title);
                                    cx.notify();
                                }
                            });
                        }
                    });
                },
            ))
            // 原版风格侧边栏：232px 展开 / 68px 折叠（gpui-kit Sidebar 默认 255/48，接近）
            .child(
                div()
                    .id("lite-sidebar")
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h_full()
                    .w(if nav_collapsed { px(68.) } else { px(232.) })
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
                            .p_2()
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
                    // 底部工具条：更多功能（含设置） + AI 配置助手
                    .child(
                        h_flex()
                            .id("lite-sidebar-footer")
                            .h(px(40.))
                            .gap_1()
                            .px_2()
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(super::ui_style::border_c())
                            .child(
                                Button::new("footer-settings")
                                    .flex_1()
                                    .xsmall()
                                    .label(if nav_collapsed { "⚙" } else { "更多 / 设置" })
                                    .icon(super::icons::footer_icon("more"))
                                    .on_click(cx.listener(|view, _, _, cx| view.open_nav(NavId::Settings, cx))),
                            )
                            .child(
                                Button::new("footer-assistant")
                                    .flex_1()
                                    .xsmall()
                                    .label(if nav_collapsed { "AI" } else { "AI 助手" })
                                    .icon(super::icons::footer_icon("assistant"))
                                    .on_click(cx.listener(|view, _, _, cx| view.open_nav(NavId::AiChat, cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        TabBar::new("lite-tabbar")
                            .w_full()
                            .h(px(40.))
                            .underline()
                            .selected_index(self.tabs.active)
                            .children(self.tabs.tabs.iter().enumerate().map(|(i, tab)| {
                                let select_handle = this.clone();
                                let close_handle = this.clone();
                                let _ = tab;
                                Tab::new()
                                    .label(self.tabs.label(i))
                                    .on_click(move |_, _, app| {
                                        let _ = select_handle.update(app, |shell, cx| shell.select_tab(i, cx));
                                    })
                                    .suffix(
                                        Button::new(ElementId::Name(format!("close-tab-{}", i).into()))
                                            .xsmall()
                                            .label("×")
                                            .on_click(move |_, _, app| {
                                                let _ = close_handle.update(app, |shell, cx| shell.close_tab(i, cx));
                                            }),
                                    )
                            })),
                    )
                    .child(self.render_content(cx))
                    .child(
                        StatusBar::new()
                            .left(format!("当前模块：{}", self.tabs.label(self.tabs.active)))
                            .right(format!("{} · 数据目录: {}", self.status, self.bridge.core().app_dir().display())),
                    ),
            )
    }
}
