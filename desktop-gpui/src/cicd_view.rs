//! CI/CD 页：严格按原版 `CiCdConfig.vue` / `DeployPanel.vue` / `CicdConfigWizard.vue` 整改（0.11.3）。
//! 进入即加载隔离库配置/分组/流水线；向导全字段+deploy_modules 真实落库；标准下拉/单选卡片，禁止自造控件。

use super::bridge::CoreBridge;
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::cicd_state::{
    ConfigItem, LogLine, PipelineRow, PipelineState, StatusFilter, StepLog, apply_progress_event,
    filter_pipelines, group_configs, parse_step_logs, stage_color, status_color,
    status_icon, status_label,
};
use super::cicd_wizard::{
    ARTIFACT_TYPES, BUILD_MODE_OPTIONS, BUILD_TOOLS, MODULE_BUILD_TOOLS, WIZARD_STEPS,
    WizardState, EnvDraft, ModuleDraft, RepoOption, ServerOption, artifact_label, tool_label,
};
use super::dropdown::{Dropdown, on_select_confirm};
use super::icons::tabler_icon;
use super::ui_style::{card, chip_btn, color, danger_btn, modal_overlay, primary_btn, secondary_btn, tinted};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiCdTab { Deploy, Config }

#[derive(Clone)]
pub struct ModuleInputs {
    pub build_path: gpui_kit::Entity<InputState>,
    pub output_path: gpui_kit::Entity<InputState>,
    pub build_command: gpui_kit::Entity<InputState>,
    pub artifact_name: gpui_kit::Entity<InputState>,
    pub lib_filter_rules: gpui_kit::Entity<InputState>,
}

pub struct CiCdView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    tab: CiCdTab,
    configs: Vec<ConfigItem>,
    selected_config: Option<String>,
    config_query: String,
    config_query_input: gpui_kit::Entity<InputState>,
    collapsed_groups: std::collections::HashSet<String>,
    pipelines: Vec<PipelineRow>,
    status_filter: StatusFilter,
    pipeline_query: String,
    pipeline_query_input: gpui_kit::Entity<InputState>,
    selected_branch: String,
    selected_env: String,
    status: String,
    loading: bool,
    loaded: bool,

    deploy_state: PipelineState,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<Value>>,
    preflight_results: Vec<(String, bool, String)>,
    expanded_log: Option<String>,
    step_logs: std::collections::HashMap<String, Vec<StepLog>>,
    confirm_action: Option<(String, String)>,
    event_gen: u64,

    sidebar_collapsed: bool,
    groups: Vec<String>,
    group_modal: Option<(bool, String)>,
    pending_delete_group: Option<String>,
    group_name_input: gpui_kit::Entity<InputState>,

    wizard_open: bool,
    wizard: WizardState,
    wizard_config_id: String,
    original_repo_id: String,
    server_group_names: std::collections::HashMap<String, String>,
    repos: Vec<RepoOption>,
    servers: Vec<ServerOption>,
    confirm_switch_repo: bool,
    pending_repo_id: String,

    w_name: gpui_kit::Entity<InputState>,
    w_group: gpui_kit::Entity<InputState>,
    w_branch: gpui_kit::Entity<InputState>,
    w_local_path: gpui_kit::Entity<InputState>,
    w_build_command: gpui_kit::Entity<InputState>,
    w_parent_build_path: gpui_kit::Entity<InputState>,
    w_output_path: gpui_kit::Entity<InputState>,
    w_maven_settings: gpui_kit::Entity<InputState>,
    w_maven_profile: gpui_kit::Entity<InputState>,
    w_java_home: gpui_kit::Entity<InputState>,
    w_maven_home: gpui_kit::Entity<InputState>,
    w_npm_script: gpui_kit::Entity<InputState>,
    w_node_home: gpui_kit::Entity<InputState>,
    w_lib_filter: gpui_kit::Entity<InputState>,
    w_deploy_path: gpui_kit::Entity<InputState>,
    w_restart: gpui_kit::Entity<InputState>,
    w_health: gpui_kit::Entity<InputState>,
    w_health_timeout: gpui_kit::Entity<InputState>,
    w_health_retries: gpui_kit::Entity<InputState>,
    w_env_name: gpui_kit::Entity<InputState>,
    w_env_path: gpui_kit::Entity<InputState>,
    w_env_vars: gpui_kit::Entity<InputState>,
    mod_inputs: Vec<ModuleInputs>,
    mod_artifacts: Vec<Dropdown>,
    mod_tools: Vec<Dropdown>,

    d_repo: Dropdown,
    d_group: Dropdown,
    d_branch: Dropdown,
    d_build_tool: Dropdown,
    d_artifact: Dropdown,
    d_module_tool: Dropdown,
    d_npm_script: Dropdown,
    npm_scripts: Vec<String>,
    d_status_filter: Dropdown,
    d_deploy_branch: Dropdown,
    deploy_branches: Vec<String>,
    needs_dropdown_sync: bool,
    needs_repo_change: bool,
    cached_window: Option<gpui_kit::AnyWindowHandle>,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    picker: FilePickerState,
}

impl CiCdView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let config_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索配置..."));
        let pipeline_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索构建/部署记录…"));
        cx.subscribe(&config_query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.config_query = this.config_query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        cx.subscribe(&pipeline_query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.pipeline_query = this.pipeline_query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let server_group_names: std::collections::HashMap<String, String> = bridge.core().db_read(|conn| {
            let mut st = conn.prepare("SELECT id, name, parentId FROM server_groups").map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default()))).map_err(|e| e.to_string())?;
            let list: Vec<(String, String, String)> = rows.filter_map(|r| r.ok()).collect();
            let by_id: std::collections::HashMap<String, (String, String)> = list.iter().map(|(id, name, parent)| (id.clone(), (name.clone(), parent.clone()))).collect();
            let mut out: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for (id, _, _) in &list {
                let mut parts = vec![];
                let mut cur = id.clone();
                let mut guard = 0;
                while let Some((name, parent)) = by_id.get(&cur) {
                    parts.push(name.clone());
                    if parent.is_empty() || guard > 8 { break; }
                    cur = parent.clone();
                    guard += 1;
                }
                parts.reverse();
                out.insert(id.clone(), parts.join(" → "));
            }
            Ok::<_, String>(out)
        }).ok().and_then(|r| r.ok()).unwrap_or_default();
        let repos: Vec<RepoOption> = bridge.core().get_all_git_repos().ok()
            .and_then(|r| r.data).unwrap_or_default().into_iter()
            .map(|r| RepoOption { id: r.id, name: r.name, path: r.path }).collect();
        let servers: Vec<ServerOption> = bridge.core().db_read(|conn| {
            let mut stmt = conn.prepare("SELECT id, name, host, groupId FROM servers").map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |r| Ok(ServerOption {
                id: r.get::<_, String>(0)?, name: r.get::<_, String>(1)?,
                host: r.get::<_, String>(2).unwrap_or_default(),
                group: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            })).map_err(|e| e.to_string())?;
            Ok::<Vec<ServerOption>, String>(rows.filter_map(|r| r.ok()).collect())
        }).ok().and_then(|r| r.ok()).unwrap_or_default();
        let mut view = Self {
            bridge, window: window.window_handle(),
            tab: CiCdTab::Deploy, configs: Vec::new(), selected_config: None,
            config_query: String::new(), config_query_input, collapsed_groups: std::collections::HashSet::new(),
            pipelines: Vec::new(), status_filter: StatusFilter::All, pipeline_query: String::new(), pipeline_query_input,
            selected_branch: String::new(), selected_env: String::new(),
            status: "正在加载 CI/CD 配置与流水线…".into(), loading: true, loaded: false,
            deploy_state: PipelineState::default(), event_rx: None, preflight_results: Vec::new(),
            expanded_log: None, step_logs: std::collections::HashMap::new(), confirm_action: None, event_gen: 0,
            sidebar_collapsed: false, groups: Vec::new(), group_modal: None, pending_delete_group: None,
            group_name_input: cx.new(|cx| InputState::new(window, cx).placeholder("输入分组名称，可用 / 分层")),
            wizard_open: false, wizard: WizardState::default(), wizard_config_id: String::new(),
            original_repo_id: String::new(), server_group_names, repos, servers, confirm_switch_repo: false, pending_repo_id: String::new(),
            w_name: cx.new(|cx| InputState::new(window, cx).placeholder("例如：用户中心后端")),
            w_group: cx.new(|cx| InputState::new(window, cx).placeholder("未分组")),
            w_branch: cx.new(|cx| InputState::new(window, cx).placeholder("main")),
            w_local_path: cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/project")),
            w_build_command: cx.new(|cx| InputState::new(window, cx).placeholder("mvn clean package / npm run build")),
            w_parent_build_path: cx.new(|cx| InputState::new(window, cx).placeholder("主模块构建目录")),
            w_output_path: cx.new(|cx| InputState::new(window, cx).placeholder("产物目录，如 target")),
            w_maven_settings: cx.new(|cx| InputState::new(window, cx).placeholder("settings.xml 路径（可选）")),
            w_maven_profile: cx.new(|cx| InputState::new(window, cx).placeholder("Maven Profile（可选）")),
            w_java_home: cx.new(|cx| InputState::new(window, cx).placeholder("JAVA_HOME（可选）")),
            w_maven_home: cx.new(|cx| InputState::new(window, cx).placeholder("Maven Home（可选）")),
            w_npm_script: cx.new(|cx| InputState::new(window, cx).placeholder("npm build* 脚本")),
            w_node_home: cx.new(|cx| InputState::new(window, cx).placeholder("Node Home（可选）")),
            w_lib_filter: cx.new(|cx| InputState::new(window, cx).placeholder("lib 过滤规则，如 *.jar")),
            w_deploy_path: cx.new(|cx| InputState::new(window, cx).placeholder("/opt/app")),
            w_restart: cx.new(|cx| InputState::new(window, cx).placeholder("重启脚本（可选）")),
            w_health: cx.new(|cx| InputState::new(window, cx).placeholder("http://127.0.0.1/health")),
            w_health_timeout: cx.new(|cx| InputState::new(window, cx).placeholder("30")),
            w_health_retries: cx.new(|cx| InputState::new(window, cx).placeholder("2")),
            w_env_name: cx.new(|cx| InputState::new(window, cx).placeholder("环境名，如 prod")),
            w_env_path: cx.new(|cx| InputState::new(window, cx).placeholder("环境部署路径")),
            w_env_vars: cx.new(|cx| InputState::new(window, cx).placeholder("KEY=VALUE，每行一个")),
            mod_inputs: (0..12).map(|_| ModuleInputs {
                build_path: cx.new(|cx| InputState::new(window, cx).placeholder("构建目录")),
                output_path: cx.new(|cx| InputState::new(window, cx).placeholder("产物路径")),
                build_command: cx.new(|cx| InputState::new(window, cx).placeholder("构建命令")),
                artifact_name: cx.new(|cx| InputState::new(window, cx).placeholder("产物文件名")),
                lib_filter_rules: cx.new(|cx| InputState::new(window, cx).placeholder("lib 过滤规则")),
            }).collect(),
            mod_artifacts: (0..12).map(|_| Dropdown::new(ARTIFACT_TYPES.iter().map(|(_, v)| v.to_string()).collect(), Some(0), window, cx)).collect(),
            mod_tools: (0..12).map(|_| Dropdown::new(MODULE_BUILD_TOOLS.iter().map(|(_, v)| v.to_string()).collect(), Some(0), window, cx)).collect(),
            d_repo: Dropdown::new(vec!["请选择 Git 仓库".into()], None, window, cx),
            d_group: Dropdown::new(vec!["未分组".into()], Some(0), window, cx),
            d_branch: Dropdown::new(vec!["main".into(), "master".into()], Some(0), window, cx),
            d_build_tool: Dropdown::new(BUILD_TOOLS.iter().map(|(k, v)| format!("{} ({})", v, k)).collect(), Some(0), window, cx),
            d_artifact: Dropdown::new(ARTIFACT_TYPES.iter().map(|(_, v)| v.to_string()).collect(), Some(0), window, cx),
            d_module_tool: Dropdown::new(MODULE_BUILD_TOOLS.iter().map(|(_, v)| v.to_string()).collect(), Some(0), window, cx),
            d_npm_script: Dropdown::new(vec!["自定义…".into()], Some(0), window, cx),
            npm_scripts: Vec::new(),
            d_status_filter: Dropdown::new(vec!["全部".into(), "成功".into(), "失败".into(), "运行中".into(), "已取消".into(), "已回滚".into()], Some(0), window, cx),
            d_deploy_branch: Dropdown::new(vec!["main".into()], Some(0), window, cx),
            deploy_branches: vec!["main".into()],
            needs_dropdown_sync: true,
            needs_repo_change: false,
            cached_window: Some(window.window_handle()),
            pending_inputs: Vec::new(),
            picker: FilePickerState::new("cicd-fp"),
        };
        for i in 0..12 {
            let a = view.mod_artifacts[i].state.clone();
            on_select_confirm(&a, cx, move |v, sel, cx| {
                if let Some(label) = sel {
                    if let Some((k, _)) = ARTIFACT_TYPES.iter().find(|(_, l)| *l == label) {
                        if let Some(m) = v.wizard.modules.get_mut(i) { m.artifact_type = (*k).into(); }
                        cx.notify();
                    }
                }
            });
            let t = view.mod_tools[i].state.clone();
            on_select_confirm(&t, cx, move |v, sel, cx| {
                if let Some(label) = sel {
                    if let Some((k, _)) = MODULE_BUILD_TOOLS.iter().find(|(_, l)| *l == label) {
                        if let Some(m) = v.wizard.modules.get_mut(i) { m.build_tool = (*k).into(); }
                        cx.notify();
                    }
                }
            });
        }
        view.sync_dropdowns(window, cx);
        view.reload(cx);
        view.load_groups(cx);
        view
    }

    /// 刷新 Git 仓库 / 服务器 / 服务器分组引用，避免应用启动后新增的仓库或服务器在向导里不可见。
    fn refresh_refs(&mut self) {
        let repos: Vec<RepoOption> = self.bridge.core().get_all_git_repos().ok()
            .and_then(|r| r.data).unwrap_or_default().into_iter()
            .map(|r| RepoOption { id: r.id, name: r.name, path: r.path }).collect();
        let servers: Vec<ServerOption> = self.bridge.core().db_read(|conn| {
            let mut stmt = conn.prepare("SELECT id, name, host, groupId FROM servers").map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |r| Ok(ServerOption {
                id: r.get::<_, String>(0)?, name: r.get::<_, String>(1)?,
                host: r.get::<_, String>(2).unwrap_or_default(),
                group: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            })).map_err(|e| e.to_string())?;
            Ok::<Vec<ServerOption>, String>(rows.filter_map(|r| r.ok()).collect())
        }).ok().and_then(|r| r.ok()).unwrap_or_default();
        let group_names: std::collections::HashMap<String, String> = self.bridge.core().db_read(|conn| {
            let mut st = conn.prepare("SELECT id, name, parentId FROM server_groups").map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default()))).map_err(|e| e.to_string())?;
            let list: Vec<(String, String, String)> = rows.filter_map(|r| r.ok()).collect();
            let by_id: std::collections::HashMap<String, (String, String)> = list.iter().map(|(id, name, parent)| (id.clone(), (name.clone(), parent.clone()))).collect();
            let mut out: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for (id, _, _) in &list {
                let mut parts = vec![];
                let mut cur = id.clone();
                let mut guard = 0;
                while let Some((name, parent)) = by_id.get(&cur) {
                    parts.push(name.clone());
                    if parent.is_empty() || guard > 8 { break; }
                    cur = parent.clone();
                    guard += 1;
                }
                parts.reverse();
                out.insert(id.clone(), parts.join(" → "));
            }
            Ok::<_, String>(out)
        }).ok().and_then(|r| r.ok()).unwrap_or_default();
        self.repos = repos;
        self.servers = servers;
        self.server_group_names = group_names;
        self.needs_dropdown_sync = true;
    }

    /// 进入 CI/CD 立即刷新仓库/服务器引用并加载配置（配置已加载时也刷新引用）。
    pub fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        self.refresh_refs();
        if !self.loaded {
            self.reload(cx);
            self.load_groups(cx);
        }
        cx.notify();
    }

    fn set_in(&self, input: &gpui_kit::Entity<InputState>, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        input.update(cx, |s, cx| s.set_value(value.to_string(), window, cx));
        cx.notify();
    }
    fn set_in_async(&mut self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        self.pending_inputs.push((input.clone(), value.to_string()));
        cx.notify();
    }
    fn get_in(&self, input: &gpui_kit::Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repo_opts: Vec<String> = std::iter::once("请选择 Git 仓库".to_string())
            .chain(self.repos.iter().map(|r| format!("{} — {}", r.name, r.path))).collect();
        let repo_sel = self.repos.iter().position(|r| r.id == self.wizard.git_repo_id).map(|i| i + 1);
        self.d_repo = Dropdown::new(repo_opts, repo_sel, window, cx);
        on_select_confirm(&self.d_repo.state, cx, |view, sel, cx| {
            if let Some(val) = sel {
                let repo = view.d_repo.options.iter().position(|o| *o == val)
                    .and_then(|i| if i == 0 { None } else { view.repos.get(i - 1).cloned() });
                match repo {
                    Some(r) => view.wizard_select_repo(r.id, cx),
                    None => { view.wizard.git_repo_id.clear(); cx.notify(); }
                }
            }
        });
        let mut group_names: Vec<String> = std::iter::once("未分组".to_string())
            .chain(self.groups.iter().cloned())
            .chain(self.configs.iter().map(|c| c.group_name.clone()))
            .collect();
        group_names.retain(|g| !g.trim().is_empty());
        group_names.sort(); group_names.dedup();
        let group_opts = group_names;
        let group_sel = group_opts.iter().position(|g| *g == self.wizard.group_name);
        self.d_group = Dropdown::new(group_opts, group_sel, window, cx);
        on_select_confirm(&self.d_group.state, cx, |view, sel, cx| {
            if let Some(val) = sel { view.wizard.group_name = val; cx.notify(); }
        });
        let branch_opts = self.wizard.branches.clone();
        let branch_sel = branch_opts.iter().position(|b| *b == self.wizard.deploy_branch);
        self.d_branch = Dropdown::new(branch_opts, branch_sel, window, cx);
        on_select_confirm(&self.d_branch.state, cx, |view, sel, cx| {
            if let Some(val) = sel { view.wizard.deploy_branch = val.clone(); view.set_in_async(&view.w_branch.clone(), &val, cx); cx.notify(); }
        });
        let tool_opts: Vec<String> = BUILD_TOOLS.iter().map(|(k, v)| format!("{} ({})", v, k)).collect();
        let tool_sel = tool_opts.iter().position(|t| t.contains(&format!("({})", self.wizard.build_tool)));
        self.d_build_tool = Dropdown::new(tool_opts, tool_sel, window, cx);
        on_select_confirm(&self.d_build_tool.state, cx, |view, sel, cx| {
            if let Some(val) = sel {
                if let Some((k, _)) = BUILD_TOOLS.iter().find(|(k, v)| val == format!("{} ({})", v, k)) {
                    view.wizard.build_tool = (*k).into(); cx.notify();
                }
            }
        });
        let mut scripts = self.npm_scripts.clone();
        scripts.push("自定义…".into());
        let sel = scripts.iter().position(|x| *x == self.wizard.npm_script).or_else(|| self.wizard.npm_script.is_empty().then_some(0));
        self.d_npm_script = Dropdown::new(scripts, sel, window, cx);
        on_select_confirm(&self.d_npm_script.state, cx, |view, sel, cx| {
            if let Some(val) = sel {
                view.wizard.npm_script = if val == "自定义…" { String::new() } else { val };
                cx.notify();
            }
        });
        let mut db_opts = self.deploy_branches.clone();
        if !db_opts.contains(&self.selected_branch) { db_opts.insert(0, self.selected_branch.clone()); }
        let db_sel = db_opts.iter().position(|b| *b == self.selected_branch);
        self.d_deploy_branch = Dropdown::new(db_opts, db_sel, window, cx);
        on_select_confirm(&self.d_deploy_branch.state, cx, |view, sel, cx| {
            if let Some(val) = sel { view.selected_branch = val; cx.notify(); }
        });
        self.d_artifact = Dropdown::new(ARTIFACT_TYPES.iter().map(|(_, v)| v.to_string()).collect(), Some(0), window, cx);
        self.d_module_tool = Dropdown::new(MODULE_BUILD_TOOLS.iter().map(|(_, v)| v.to_string()).collect(), Some(0), window, cx);
        let fs = vec!["全部", "成功", "失败", "运行中", "已取消", "已回滚"];
        let fsel = fs.iter().position(|s| *s == match self.status_filter {
            StatusFilter::All => "全部", StatusFilter::Success => "成功", StatusFilter::Failed => "失败",
            StatusFilter::Running => "运行中", StatusFilter::Cancelled => "已取消", StatusFilter::RolledBack => "已回滚",
        });
        self.d_status_filter = Dropdown::new(fs.iter().map(|s| s.to_string()).collect(), fsel, window, cx);
        on_select_confirm(&self.d_status_filter.state, cx, |view, sel, cx| {
            if let Some(val) = sel {
                view.status_filter = match val.as_str() {
                    "成功" => StatusFilter::Success, "失败" => StatusFilter::Failed,
                    "运行中" => StatusFilter::Running, "已取消" => StatusFilter::Cancelled,
                    "已回滚" => StatusFilter::RolledBack, _ => StatusFilter::All,
                };
                cx.notify();
            }
        });
        cx.notify();
    }

    pub fn load_groups(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.get_setting("lite_cicd_groups").await },
        move |res, app| {
            handle.update(app, |v, cx| {
                if let Ok(val) = res {
                    let parsed: Option<Vec<String>> = match &val {
                        Value::Array(a) => Some(a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
                        Value::String(s) => serde_json::from_str(s).ok(),
                        _ => None,
                    };
                    if let Some(gs) = parsed { v.groups = gs; }
                }
                v.needs_dropdown_sync = true;
                cx.notify();
            });
        });
    }

    pub fn save_groups(&mut self, cx: &mut Context<Self>) {
        let arr: Vec<Value> = self.groups.iter().map(|g| json!(g)).collect();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.set_setting("lite_cicd_groups", &Value::Array(arr).to_string()).await.map(|_| ()) },
        move |_res, app| { handle.update(app, |_, cx| cx.notify()); });
    }

    pub fn open_group_modal(&mut self, is_rename: bool, current: String, window: &mut Window, cx: &mut Context<Self>) {
        self.group_modal = Some((is_rename, current.clone()));
        self.set_in(&self.group_name_input, if is_rename { &current } else { "" }, window, cx);
        cx.notify();
    }

    pub fn save_group_modal(&mut self, cx: &mut Context<Self>) {
        let Some((is_rename, old)) = self.group_modal.take() else { return };
        let name = self.get_in(&self.group_name_input, cx).trim().to_string();
        if name.is_empty() { self.status = "分组名称不能为空".into(); cx.notify(); return; }
        if is_rename && old != name {
            self.groups.retain(|g| g != &old);
            if !self.groups.contains(&name) { self.groups.push(name.clone()); }
            for c in self.configs.iter().filter(|c| c.group_name == old).cloned().collect::<Vec<_>>() {
                let payload = json!({"id": c.id, "name": c.name, "groupName": name, "deployBranch": c.branch.clone(),
                    "deployPath": c.deploy_path.clone(), "restartScript": c.restart_script.clone(),
                    "buildTool": c.build_tool.clone(), "mavenProfile": "", "parentBuildPath": "",
                    "buildMode": "local", "parentBuildMode": false, "libSeparate": false,
                    "healthCheckTimeout": 30, "requiresApproval": false, "createdAt": "", "updatedAt": ""});
                let bridge = self.bridge.clone();
                bridge.request(cx, move |core| async move { core.save_cicd_config_exact(payload).map(|_| ()) }, move |_res, _app| {});
            }
        } else if !self.groups.contains(&name) {
            self.groups.push(name.clone());
        }
        self.save_groups(cx);
        self.needs_dropdown_sync = true;
        self.status = format!("已保存分组「{}」", name);
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        cx.notify();
    }
    pub fn toggle_group_tree(&mut self, key: String, cx: &mut Context<Self>) {
        if self.collapsed_groups.contains(&key) { self.collapsed_groups.remove(&key); }
        else { self.collapsed_groups.insert(key); }
        cx.notify();
    }

    /// 选仓库 = 原版 onRepoChange：填名称/本地目录、真实读分支、扫描项目。
    pub fn wizard_select_repo(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.wizard_config_id.is_empty() && !self.original_repo_id.is_empty() && id != self.original_repo_id {
            self.pending_repo_id = id;
            self.confirm_switch_repo = true;
            cx.notify();
            return;
        }
        self.apply_repo_change_async(id, cx);
    }
    pub fn apply_repo_change(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let repo = self.repos.iter().find(|r| r.id == id).cloned();
        self.wizard.git_repo_id = id;
        if let Some(r) = repo {
            self.wizard.name = r.name.clone();
            self.wizard.local_path = r.path.clone();
            self.set_in(&self.w_name, &r.name, window, cx);
            self.set_in(&self.w_local_path, &r.path, window, cx);
            self.wizard.modules.clear();
            self.wizard.deploy_mode = "mono".into();
            self.load_branches(&r.path, cx);
            self.scan_wizard_project(window, cx);
        }
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    fn apply_repo_change_async(&mut self, id: String, cx: &mut Context<Self>) {
        let repo = self.repos.iter().find(|r| r.id == id).cloned();
        self.wizard.git_repo_id = id;
        if let Some(r) = repo {
            self.wizard.name = r.name.clone();
            self.wizard.local_path = r.path.clone();
            self.set_in_async(&self.w_name.clone(), &r.name, cx);
            self.set_in_async(&self.w_local_path.clone(), &r.path, cx);
            self.wizard.modules.clear();
            self.wizard.deploy_mode = "mono".into();
            self.load_branches(&r.path, cx);
            self.scan_wizard_project_async(cx);
        }
        self.needs_dropdown_sync = true;
        cx.notify();
    }
    fn scan_wizard_project_async(&mut self, cx: &mut Context<Self>) {
        let path = self.wizard.local_path.clone();
        if path.trim().is_empty() { self.wizard.scan_status = "请先选择本地代码目录".into(); cx.notify(); return; }
        let scan = supertool_core::commands_cicd::scan_project_impl(path.trim());
        self.npm_scripts = scan.npm_scripts.clone().unwrap_or_default();
        self.wizard.scanned_build_tool = scan.build_tool.clone().unwrap_or_default();
        self.wizard.scanned_multi = scan.is_multi_module.unwrap_or(false);
        if let Some(bt) = &scan.build_tool { self.wizard.build_tool = bt.clone(); }
        if let Some(d) = &scan.suggested_deploy_path {
            self.wizard.deploy_path = d.clone();
            self.set_in_async(&self.w_deploy_path.clone(), d, cx);
        }
        self.wizard.deploy_mode = if self.wizard.scanned_multi { "multi".into() } else { "mono".into() };
        if self.wizard.scanned_multi {
            let names = scan.module_names.clone().unwrap_or_default();
            self.wizard.modules = names.into_iter().map(|n| ModuleDraft {
                name: n.clone(), module_path: n.clone(), checked: true, remote_subdir: n.clone(), build_path: String::new(),
                output_path: "target".into(), build_command: String::new(),
                build_tool: String::new(), artifact_type: "auto".into(), artifact_name: String::new(),
                lib_filter_rules: String::new(), expanded: false,
            }).collect();
            self.sync_module_inputs_async(cx);
        }
        self.wizard.scan_status = format!("扫描完成：构建工具 {} · {} · 分支 {}",
            tool_label(&self.wizard.build_tool),
            if self.wizard.scanned_multi { format!("多模块 ({})", self.wizard.modules.len()) } else { "单体".into() },
            scan.current_branch.unwrap_or_else(|| "未知".into()));
        self.needs_dropdown_sync = true;
        cx.notify();
    }
    fn sync_module_inputs_async(&mut self, cx: &mut Context<Self>) {
        let mods = self.wizard.modules.clone();
        for (i, m) in mods.iter().enumerate() {
            if let Some(inp) = self.mod_inputs.get(i).cloned() {
                self.set_in_async(&inp.build_path, &m.build_path, cx);
                self.set_in_async(&inp.output_path, &m.output_path, cx);
                self.set_in_async(&inp.build_command, &m.build_command, cx);
                self.set_in_async(&inp.artifact_name, &m.artifact_name, cx);
                self.set_in_async(&inp.lib_filter_rules, &m.lib_filter_rules, cx);
            }
        }
    }

    pub fn load_branches(&mut self, repo_path: &str, cx: &mut Context<Self>) {
        let path = repo_path.to_string();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |_core| async move {
            supertool_core::logic::git::git_branches_for_path(&path).await
        }, move |res, app| {
            handle.update(app, |v, cx| {
                if let Ok(list) = res {
                    let names: Vec<String> = list.iter()
                        .filter_map(|b| b.get("name").or_else(|| b.get("branch")).and_then(|x| x.as_str()).map(str::to_string))
                        .collect();
                    if !names.is_empty() {
                        v.wizard.branches = names.clone();
                        if !names.contains(&v.wizard.deploy_branch) {
                            v.wizard.deploy_branch = names[0].clone();
                            v.set_in_async(&v.w_branch.clone(), &names[0], cx);
                        }
                        v.needs_dropdown_sync = true;
                    }
                }
                cx.notify();
            });
        });
    }

    /// 打开向导：新建从真实仓库/分组/分支起步；编辑先清空并全量回填隔离库记录 + deploy_modules。
    pub fn open_wizard(&mut self, config_id: Option<String>, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_loaded(cx);
        self.tab = CiCdTab::Config;
        self.wizard_open = true;
        self.wizard = WizardState { step, group_name: self.groups.first().cloned().unwrap_or_else(|| "未分组".into()), ..Default::default() };
        self.wizard_config_id = config_id.clone().unwrap_or_default();
        self.original_repo_id.clear();
        self.wizard.name.clear();
        let fields = [
            (&self.w_name, ""), (&self.w_group, &self.wizard.group_name), (&self.w_branch, "main"),
            (&self.w_local_path, ""), (&self.w_build_command, ""), (&self.w_parent_build_path, ""),
            (&self.w_output_path, ""), (&self.w_maven_settings, ""), (&self.w_maven_profile, ""),
            (&self.w_java_home, ""), (&self.w_maven_home, ""), (&self.w_npm_script, ""), (&self.w_node_home, ""), (&self.w_lib_filter, ""), (&self.w_deploy_path, ""),
            (&self.w_restart, ""), (&self.w_health, ""), (&self.w_health_timeout, "30"), (&self.w_health_retries, "2"),
            (&self.w_env_name, ""), (&self.w_env_path, ""), (&self.w_env_vars, ""),
        ];
        for (inp, val) in fields { self.set_in(inp, val, window, cx); }
        for inp in &self.mod_inputs {
            self.set_in(&inp.build_path, "", window, cx);
            self.set_in(&inp.output_path, "", window, cx);
            self.set_in(&inp.build_command, "", window, cx);
            self.set_in(&inp.artifact_name, "", window, cx);
            self.set_in(&inp.lib_filter_rules, "", window, cx);
        }
        if let Some(id) = config_id {
            let full = self.bridge.core().db_read(|conn| {
                conn.query_row("SELECT * FROM cicd_configs WHERE id = ?1", rusqlite::params![id], |r| {
                    let g = |k: &str| r.get::<_, Option<String>>(k).unwrap_or(None).unwrap_or_default();
                    Ok(json!({
                        "name": g("name"), "groupName": g("groupName"), "gitRepoId": g("gitRepoId"),
                        "localPath": g("localPath"), "deployBranch": g("deployBranch"),
                        "buildTool": g("buildTool"), "buildCommand": g("buildCommand"),
                        "buildMode": g("buildMode"), "parentBuildMode": r.get::<_, Option<i64>>("parentBuildMode").unwrap_or(Some(0)).unwrap_or(0),
                        "parentBuildPath": g("parentBuildPath"), "outputPath": g("outputPath"),
                        "mavenSettings": g("mavenSettings"), "mavenProfile": g("mavenProfile"),
                        "javaHome": g("javaHome"), "mavenHome": g("mavenHome"), "npmScript": g("npmScript"), "nodeHome": g("nodeHome"), "healthCheckRetries": r.get::<_, Option<i64>>("healthCheckRetries").unwrap_or(Some(2)).unwrap_or(2), "libSeparate": r.get::<_, Option<i64>>("libSeparate").unwrap_or(Some(0)).unwrap_or(0),
                        "libFilterRules": g("libFilterRules"), "deployPath": g("deployPath"),
                        "restartScript": g("restartScript"), "healthCheckUrl": g("healthCheckUrl"),
                        "healthCheckTimeout": r.get::<_, Option<i64>>("healthCheckTimeout").unwrap_or(Some(30)).unwrap_or(30),
                        "requiresApproval": r.get::<_, Option<i64>>("requiresApproval").unwrap_or(Some(0)).unwrap_or(0),
                        "incrementalUpload": r.get::<_, Option<i64>>("incrementalUpload").unwrap_or(Some(1)).unwrap_or(1),
                        "servers": g("servers"), "environments": g("environments"),
                    }))
                }).map_err(|e| e.to_string())
            }).ok().and_then(|r| r.ok());
            let mods = self.bridge.core().db_read(|conn| {
                let mut st = conn.prepare("SELECT moduleName, modulePath, buildPath, outputPath, buildCommand, artifactType, artifactName, libFilterRules, buildTool, deployPath FROM deploy_modules WHERE configId = ?1 ORDER BY deployOrder")
                    .map_err(|e| e.to_string())?;
                let rows = st.query_map(rusqlite::params![id], |r| Ok(ModuleDraft {
                    name: r.get::<_, String>(0)?,
                    module_path: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    build_path: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    output_path: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    build_command: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    artifact_type: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    artifact_name: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    lib_filter_rules: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    build_tool: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    remote_subdir: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    checked: true, expanded: false,
                })).map_err(|e| e.to_string())?;
                Ok::<Vec<ModuleDraft>, String>(rows.filter_map(|r| r.ok()).collect())
            }).ok().and_then(|r| r.ok()).unwrap_or_default();
            if let Some(c) = full {
                let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let i64v = |k: &str| c.get(k).and_then(Value::as_i64).unwrap_or(0);
                self.wizard.name = s("name");
                self.wizard.group_name = s("groupName");
                self.wizard.git_repo_id = s("gitRepoId");
                self.original_repo_id = self.wizard.git_repo_id.clone();
                self.wizard.local_path = s("localPath");
                self.wizard.deploy_branch = s("deployBranch");
                self.wizard.build_tool = s("buildTool");
                self.wizard.build_command = s("buildCommand");
                self.wizard.build_mode = if s("buildMode") == "git_clone" { "git_clone".into() } else { "local".into() };
                self.wizard.deploy_mode = if i64v("parentBuildMode") != 0 { "mono".into() } else { "multi".into() };
                self.wizard.parent_build_path = s("parentBuildPath");
                self.wizard.output_path = s("outputPath");
                self.wizard.maven_settings = s("mavenSettings");
                self.wizard.maven_profile = s("mavenProfile");
                self.wizard.java_home = s("javaHome");
                self.wizard.maven_home = s("mavenHome");
                self.wizard.npm_script = s("npmScript");
                self.wizard.node_home = s("nodeHome");
                self.wizard.health_check_retries = i64v("healthCheckRetries");
                self.wizard.lib_separate = i64v("libSeparate") != 0;
                self.wizard.lib_filter_rules = s("libFilterRules");
                self.wizard.deploy_path = s("deployPath");
                self.wizard.restart_script = s("restartScript");
                self.wizard.health_check_url = s("healthCheckUrl");
                self.wizard.health_check_timeout = if i64v("healthCheckTimeout") > 0 { i64v("healthCheckTimeout") } else { 30 };
                self.wizard.requires_approval = i64v("requiresApproval") != 0;
                self.wizard.incremental_upload = i64v("incrementalUpload") != 0;
                let servers_str = s("servers");
                let server_vals: Option<Vec<Value>> = if !servers_str.trim().is_empty() {
                    serde_json::from_str(&servers_str).ok()
                } else { None };
                if let Some(arr) = server_vals {
                    self.wizard.server_ids = arr.iter().filter_map(|x| {
                        x.get("serverId").and_then(Value::as_str)
                            .or_else(|| x.as_str())
                            .map(str::to_string)
                    }).collect();
                }
                if let Ok(envs) = serde_json::from_str::<Vec<Value>>(&s("environments")) {
                    self.wizard.environments = envs.iter().map(|e| EnvDraft {
                        name: e.get("name").and_then(Value::as_str).unwrap_or("").into(),
                        deploy_path: e.get("deployPath").and_then(Value::as_str).unwrap_or("").into(),
                        env_vars: e.get("envVars").and_then(Value::as_object)
                            .map(|o| o.iter().map(|(k, v)| format!("{}={}", k, v.as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"))
                            .unwrap_or_default(),
                    }).collect();
                }
                self.wizard.modules = mods;
                self.set_in(&self.w_name, &self.wizard.name, window, cx);
                self.set_in(&self.w_group, &self.wizard.group_name, window, cx);
                self.set_in(&self.w_branch, &self.wizard.deploy_branch, window, cx);
                self.set_in(&self.w_local_path, &self.wizard.local_path, window, cx);
                self.set_in(&self.w_build_command, &self.wizard.build_command, window, cx);
                self.set_in(&self.w_parent_build_path, &self.wizard.parent_build_path, window, cx);
                self.set_in(&self.w_output_path, &self.wizard.output_path, window, cx);
                self.set_in(&self.w_maven_settings, &self.wizard.maven_settings, window, cx);
                self.set_in(&self.w_maven_profile, &self.wizard.maven_profile, window, cx);
                self.set_in(&self.w_java_home, &self.wizard.java_home, window, cx);
                self.set_in(&self.w_maven_home, &self.wizard.maven_home, window, cx);
                self.set_in(&self.w_npm_script, &self.wizard.npm_script, window, cx);
                self.set_in(&self.w_node_home, &self.wizard.node_home, window, cx);
                self.set_in(&self.w_lib_filter, &self.wizard.lib_filter_rules, window, cx);
                self.set_in(&self.w_deploy_path, &self.wizard.deploy_path, window, cx);
                self.set_in(&self.w_restart, &self.wizard.restart_script, window, cx);
                self.set_in(&self.w_health, &self.wizard.health_check_url, window, cx);
                self.set_in(&self.w_health_timeout, &self.wizard.health_check_timeout.to_string(), window, cx);
                self.set_in(&self.w_health_retries, &self.wizard.health_check_retries.to_string(), window, cx);
                self.sync_module_inputs(window, cx);
                self.sync_module_selects(window, cx);
                if !self.wizard.local_path.is_empty() { self.load_branches(&self.wizard.local_path.clone(), cx); }
            }
        }
        self.needs_dropdown_sync = true;        cx.notify();
    }

    /// 原版新建向导初始为「选择 Git 仓库...」空态，不自动选中首个仓库。
    pub fn apply_default_repo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn close_wizard(&mut self, cx: &mut Context<Self>) {
        self.wizard_open = false;
        self.selected_config = None;
        cx.notify();
    }

    fn sync_module_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mods = self.wizard.modules.clone();
        for (i, m) in mods.iter().enumerate() {
            if let Some(d) = self.mod_artifacts.get_mut(i) {
                *d = Dropdown::new(
                    ARTIFACT_TYPES.iter().map(|(_, v)| v.to_string()).collect(),
                    ARTIFACT_TYPES.iter().position(|(k, _)| *k == m.artifact_type).or(Some(0)),
                    window, cx,
                );
                let h = cx.entity().clone();
                on_select_confirm(&d.state, cx, move |v, sel, cx| {
                    if let Some(label) = sel
                        && let Some((k, _)) = ARTIFACT_TYPES.iter().find(|(_, l)| *l == label)
                        && let Some(mm) = v.wizard.modules.get_mut(i)
                    { mm.artifact_type = (*k).into(); cx.notify(); }
                });
            }
            if let Some(d) = self.mod_tools.get_mut(i) {
                *d = Dropdown::new(
                    MODULE_BUILD_TOOLS.iter().map(|(_, v)| v.to_string()).collect(),
                    MODULE_BUILD_TOOLS.iter().position(|(k, _)| *k == m.build_tool).or(Some(0)),
                    window, cx,
                );
                let h = cx.entity().clone();
                on_select_confirm(&d.state, cx, move |v, sel, cx| {
                    if let Some(label) = sel
                        && let Some((k, _)) = MODULE_BUILD_TOOLS.iter().find(|(_, l)| *l == label)
                        && let Some(mm) = v.wizard.modules.get_mut(i)
                    { mm.build_tool = (*k).into(); cx.notify(); }
                });
            }
        }
    }

    fn sync_module_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mods = self.wizard.modules.clone();
        for (i, m) in mods.iter().enumerate() {
            if let Some(inp) = self.mod_inputs.get(i) {
                self.set_in(&inp.build_path, &m.build_path, window, cx);
                self.set_in(&inp.output_path, &m.output_path, window, cx);
                self.set_in(&inp.build_command, &m.build_command, window, cx);
                self.set_in(&inp.artifact_name, &m.artifact_name, window, cx);
                self.set_in(&inp.lib_filter_rules, &m.lib_filter_rules, window, cx);
            }
        }
    }

    fn collect_wizard(&mut self, cx: &App) {
        let name = self.get_in(&self.w_name, cx);
        let group_name = self.d_group.selected(cx).unwrap_or_else(|| "未分组".into());
        let deploy_branch = self.get_in(&self.w_branch, cx);
        let local_path = self.get_in(&self.w_local_path, cx);
        let build_command = self.get_in(&self.w_build_command, cx);
        let parent_build_path = self.get_in(&self.w_parent_build_path, cx);
        let output_path = self.get_in(&self.w_output_path, cx);
        let maven_settings = self.get_in(&self.w_maven_settings, cx);
        let maven_profile = self.get_in(&self.w_maven_profile, cx);
        let java_home = self.get_in(&self.w_java_home, cx);
        let maven_home = self.get_in(&self.w_maven_home, cx);
        let node_home = self.get_in(&self.w_node_home, cx);
        let lib_filter_rules = self.get_in(&self.w_lib_filter, cx);
        let deploy_path = self.get_in(&self.w_deploy_path, cx);
        let restart_script = self.get_in(&self.w_restart, cx);
        let health_check_url = self.get_in(&self.w_health, cx);
        let health_check_timeout = self.get_in(&self.w_health_timeout, cx).parse().unwrap_or(30);
        let health_check_retries = self.get_in(&self.w_health_retries, cx).parse().unwrap_or(2);
        let env_name = self.get_in(&self.w_env_name, cx);
        let env_path = self.get_in(&self.w_env_path, cx);
        let env_vars = self.get_in(&self.w_env_vars, cx);
                let mut mod_vals: Vec<(String, String, String, String, String)> = Vec::new();
        for inp in &self.mod_inputs {
            mod_vals.push((
                self.get_in(&inp.build_path, cx),
                self.get_in(&inp.output_path, cx),
                self.get_in(&inp.build_command, cx),
                self.get_in(&inp.artifact_name, cx),
                self.get_in(&inp.lib_filter_rules, cx),
            ));
        }
        let w = &mut self.wizard;
        for (i, (bp, op, bc, an, lf)) in mod_vals.into_iter().enumerate() {
            if let Some(m) = w.modules.get_mut(i) { m.build_path = bp; m.output_path = op; m.build_command = bc; m.artifact_name = an; m.lib_filter_rules = lf; }
        }
        w.name = name; w.group_name = group_name; w.deploy_branch = deploy_branch;
        w.local_path = local_path; w.build_command = build_command;
        w.parent_build_path = parent_build_path; w.output_path = output_path;
        w.maven_settings = maven_settings; w.maven_profile = maven_profile;
        w.java_home = java_home; w.maven_home = maven_home; w.node_home = node_home;
        w.health_check_retries = health_check_retries; w.lib_filter_rules = lib_filter_rules;
        w.deploy_path = deploy_path; w.restart_script = restart_script;
        w.health_check_url = health_check_url; w.health_check_timeout = health_check_timeout;
        let _ = (env_name, env_path, env_vars);
    }

    pub fn wizard_next(&mut self, cx: &mut Context<Self>) {
        self.collect_wizard(cx);
        self.wizard.next();
        cx.notify();
    }
    pub fn wizard_prev(&mut self, cx: &mut Context<Self>) {
        self.collect_wizard(cx);
        self.wizard.prev();
        cx.notify();
    }
    pub fn wizard_goto(&mut self, step: usize, cx: &mut Context<Self>) {
        self.collect_wizard(cx);
        self.wizard.goto(step);
        cx.notify();
    }

    /// 从选中配置的真实 Git 仓库读取分支，供部署页分支下拉使用
    pub fn load_deploy_branches(&mut self, config_id: &str, cx: &mut Context<Self>) {
        let path = self.bridge.core().db_read(|conn| {
            conn.query_row("SELECT localPath, gitRepoId FROM cicd_configs WHERE id = ?1", rusqlite::params![config_id], |r| {
                Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default()))
            }).map_err(|e| e.to_string())
        }).ok().and_then(|r| r.ok()).and_then(|(lp, rid)| {
            if !lp.trim().is_empty() { Some(lp) }
            else { self.repos.iter().find(|r| r.id == rid).map(|r| r.path.clone()) }
        });
        let Some(path) = path.filter(|p| !p.trim().is_empty()) else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |_core| async move {
            supertool_core::logic::git::git_branches_for_path(&path).await
        }, move |res, app| {
            handle.update(app, |v, cx| {
                if let Ok(list) = res {
                    let names: Vec<String> = list.iter()
                        .filter_map(|b| b.get("name").or_else(|| b.get("branch")).and_then(|x| x.as_str()).map(str::to_string))
                        .collect();
                    if !names.is_empty() {
                        v.deploy_branches = names;
                        v.needs_dropdown_sync = true;
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn refresh_branches(&mut self, cx: &mut Context<Self>) {
        let path = self.get_in(&self.w_local_path, cx);
        if path.trim().is_empty() { self.status = "请先选择本地代码目录".into(); cx.notify(); return; }
        self.load_branches(path.trim(), cx);
    }

    pub fn scan_wizard_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.collect_wizard(cx);
        let path = self.wizard.local_path.clone();
        if path.trim().is_empty() { self.wizard.scan_status = "请先选择本地代码目录".into(); cx.notify(); return; }
        let scan = supertool_core::commands_cicd::scan_project_impl(path.trim());
        self.npm_scripts = scan.npm_scripts.clone().unwrap_or_default();
        self.wizard.scanned_build_tool = scan.build_tool.clone().unwrap_or_default();
        self.wizard.scanned_multi = scan.is_multi_module.unwrap_or(false);
        if let Some(bt) = &scan.build_tool { self.wizard.build_tool = bt.clone(); }
        if let Some(d) = &scan.suggested_deploy_path {
            self.wizard.deploy_path = d.clone();
            self.set_in(&self.w_deploy_path, d, window, cx);
        }
        self.wizard.deploy_mode = if self.wizard.scanned_multi { "multi".into() } else { "mono".into() };
        if self.wizard.scanned_multi {
            let names = scan.module_names.clone().unwrap_or_default();
            self.wizard.modules = names.into_iter().map(|n| ModuleDraft {
                name: n.clone(), module_path: n.clone(), checked: true, remote_subdir: n.clone(), build_path: String::new(),
                output_path: "target".into(), build_command: String::new(),
                build_tool: String::new(), artifact_type: "auto".into(), artifact_name: String::new(),
                lib_filter_rules: String::new(), expanded: false,
            }).collect();
            self.sync_module_inputs(window, cx);
            self.sync_module_selects(window, cx);
        }
        self.wizard.scan_status = format!("扫描完成：构建工具 {} · {} · 分支 {}",
            tool_label(&self.wizard.build_tool),
            if self.wizard.scanned_multi { format!("多模块 ({})", self.wizard.modules.len()) } else { "单体".into() },
            scan.current_branch.unwrap_or_else(|| "未知".into()));
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn pick_local_dir(&mut self, cx: &mut Context<Self>) {
        let existing = self.wizard.local_path.clone();
        self.picker.open("选择本地代码目录", true, &[], &existing);
        cx.notify();
    }

    pub fn wizard_add_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.collect_wizard(cx);
        let mut e = EnvDraft { name: self.get_in(&self.w_env_name, cx), deploy_path: self.get_in(&self.w_env_path, cx), env_vars: self.get_in(&self.w_env_vars, cx) };
        if !e.name.trim().is_empty() {
            if e.deploy_path.trim().is_empty() { e.deploy_path = self.wizard.deploy_path.clone(); }
            self.wizard.environments.push(e);
            self.set_in(&self.w_env_name, "", window, cx);
            self.set_in(&self.w_env_path, "", window, cx);
            self.set_in(&self.w_env_vars, "", window, cx);
        }
        cx.notify();
    }

    pub fn wizard_save(&mut self, cx: &mut Context<Self>) {
        self.collect_wizard(cx);
        let payload = match self.wizard.to_full_payload(&self.repos, &self.servers, self.wizard_config_id.clone()) {
            Ok(p) => p, Err(e) => { self.wizard.error = e; cx.notify(); return; }
        };
        let name = payload["name"].as_str().unwrap_or("").to_string();
        self.wizard_open = false;
        self.status = format!("正在保存部署配置「{}」…", name);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.save_cicd_config_exact(payload).map(|_| ()) },
        move |res, app| {
            handle.update(app, |v, cx| {
                v.status = match res {
                    Ok(_) => format!("部署配置「{}」已保存（配置与 {} 个模块写入隔离库）", name, v.wizard.modules.iter().filter(|m| m.checked).count()),
                    Err(e) => format!("保存部署配置失败: {}", e),
                };
                v.loaded = false;
                v.reload(cx);
                v.load_groups(cx);
            });
        });
    }

    // ============ Demo 钩子（全部从隔离库真实数据起步，不硬编码假 repo/服务器/模块） ============
    pub fn copy_config(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(c) = self.configs.iter().find(|c| c.id == id).cloned() else { return };
        let new_id = format!("cicd_{}", uuid::Uuid::new_v4().simple());
        let payload = json!({
            "id": new_id, "name": format!("{}-副本", c.name),
            "groupName": c.group_name, "deployBranch": c.branch, "deployPath": c.deploy_path,
            "restartScript": c.restart_script, "buildTool": c.build_tool, "mavenProfile": "",
            "parentBuildPath": "", "buildMode": "local", "parentBuildMode": false,
            "libSeparate": false, "healthCheckTimeout": 30, "healthCheckRetries": 2,
            "requiresApproval": c.requires_approval, "createdAt": "", "updatedAt": "",
        });
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move { core.save_cicd_config_exact(payload).map(|_| ()) },
        move |_res, app| {
            let _ = handle.update(app, |v, cx| { v.loaded = false; v.reload(cx); });
        });
    }

    pub fn delete_config(&mut self, id: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write(|conn| {
                conn.execute("DELETE FROM deploy_modules WHERE configId = ?1", rusqlite::params![id]).map_err(|e| e.to_string())?;
                conn.execute("DELETE FROM deploy_logs WHERE configId = ?1", rusqlite::params![id]).map_err(|e| e.to_string())?;
                conn.execute("DELETE FROM cicd_configs WHERE id = ?1", rusqlite::params![id]).map_err(|e| e.to_string())?;
                Ok(())
            })?.map_err(|e| e)
        }, move |_res, app| {
            let _ = handle.update(app, |v, cx| { v.loaded = false; v.reload(cx); });
        });
    }

    pub fn rename_group(&mut self, old: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_group_modal(true, old, window, cx);
    }
    /// 从无 &mut Window 的按钮回调触发重命名分组（输入清空走 pending_inputs）
    pub fn rename_group_ui(&mut self, old: String, cx: &mut Context<Self>) {
        if old == "未分组" { return; }
        self.group_modal = Some((true, old.clone()));
        self.set_in_async(&self.group_name_input.clone(), &old, cx);
        cx.notify();
    }

    pub fn request_delete_group(&mut self, group: String, cx: &mut Context<Self>) {
        if group == "未分组" { return; }
        self.pending_delete_group = Some(group);
        cx.notify();
    }

    /// 读取隔离库 cicd_configs 整行（含全部字段）+ deploy_modules，仅替换 groupName 后原样写回，避免任何字段丢失。
    pub fn full_config_payload(&self, id: &str, group_override: Option<&str>) -> Option<Value> {
        let mut obj = self.bridge.core().db_read(|conn| {
            let mut st = conn.prepare("SELECT * FROM cicd_configs WHERE id = ?1").map_err(|e| e.to_string())?;
            let cols: Vec<String> = st.column_names().into_iter().map(str::to_string).collect();
            let mut m = st.query_row(rusqlite::params![id], |r| {
                let mut m = serde_json::Map::new();
                for col in &cols {
                    let v = match r.get::<_, rusqlite::types::Value>(col.as_str())? {
                        rusqlite::types::Value::Null => Value::Null,
                        rusqlite::types::Value::Integer(n) => {
                            if matches!(col.as_str(), "libSeparate" | "parentBuildMode" | "requiresApproval" | "incrementalUpload" | "enabled") {
                                json!(n != 0)
                            } else { json!(n) }
                        },
                        rusqlite::types::Value::Real(f) => json!(f),
                        rusqlite::types::Value::Text(t) => Value::String(t),
                        rusqlite::types::Value::Blob(b) => Value::String(String::from_utf8_lossy(&b).to_string()),
                    };
                    m.insert(col.clone(), v);
                }
                Ok(m)
            }).map_err(|e| e.to_string())?;
            if let Some(g) = group_override { m.insert("groupName".into(), Value::String(g.to_string())); }
            Ok::<serde_json::Map<String, Value>, String>(m)
        }).ok()?.ok()?;
        let modules: Vec<Value> = self.bridge.core().db_read(|conn| {
            let mut st = conn.prepare("SELECT * FROM deploy_modules WHERE configId = ?1 ORDER BY deployOrder").map_err(|e| e.to_string())?;
            let cols: Vec<String> = st.column_names().into_iter().map(str::to_string).collect();
            let rows = st.query_map(rusqlite::params![id], |r| {
                let mut m = serde_json::Map::new();
                for col in &cols {
                    let v = match r.get::<_, rusqlite::types::Value>(col.as_str())? {
                        rusqlite::types::Value::Null => Value::Null,
                        rusqlite::types::Value::Integer(n) => {
                            if matches!(col.as_str(), "libSeparate" | "parentBuildMode" | "requiresApproval" | "incrementalUpload" | "enabled") {
                                json!(n != 0)
                            } else { json!(n) }
                        },
                        rusqlite::types::Value::Real(f) => json!(f),
                        rusqlite::types::Value::Text(t) => Value::String(t),
                        rusqlite::types::Value::Blob(b) => Value::String(String::from_utf8_lossy(&b).to_string()),
                    };
                    m.insert(col.clone(), v);
                }
                Ok(Value::Object(m))
            }).map_err(|e| e.to_string())?;
            Ok::<Vec<Value>, String>(rows.filter_map(|r| r.ok()).collect())
        }).ok()?.ok()?;
        obj.insert("modules".into(), Value::Array(modules));
        Some(Value::Object(obj))
    }

    pub fn delete_group(&mut self, group: String, cx: &mut Context<Self>) {
        if group == "未分组" { return; }
        let ids: Vec<String> = self.configs.iter().filter(|c| c.group_name == group).map(|c| c.id.clone()).collect();
        let payloads: Vec<Value> = ids.iter().filter_map(|id| self.full_config_payload(id, Some("未分组"))).collect();
        self.groups.retain(|g| g != &group);
        self.save_groups(cx);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            for p in payloads { core.save_cicd_config_exact(p)?; }
            Ok(())
        }, move |_res, app| {
            let _ = handle.update(app, |v, cx| { v.loaded = false; v.reload(cx); });
        });
        self.pending_delete_group = None;
        self.loaded = false;
        self.reload(cx);
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn demo_deploy_tab(&mut self, cx: &mut Context<Self>) {
        self.ensure_loaded(cx);
        self.tab = CiCdTab::Deploy;
        cx.notify();
    }
    pub fn demo_config_tree(&mut self, cx: &mut Context<Self>) {
        self.ensure_loaded(cx);
        self.tab = CiCdTab::Config;
        self.wizard_open = false;
        cx.notify();
    }
    pub fn demo_group_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_loaded(cx);
        self.tab = CiCdTab::Config;
        self.open_group_modal(false, String::new(), window, cx);
    }
    pub fn demo_wizard(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_wizard(None, step, window, cx);
        if let Some(first) = self.repos.first().cloned() {
            self.apply_repo_change(first.id, window, cx);
        }
        self.wizard.step = step;
        cx.notify();
    }
}

impl CiCdView {
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let cfgs = supertool_core::commands_cicd::get_cicd_configs_core(&core).await?;
            let logs = core.db_read(|conn| {
                let mut stmt = conn.prepare("SELECT * FROM deploy_logs ORDER BY createdAt DESC LIMIT 100")
                    .map_err(|e| e.to_string())?;
                let rows = stmt.query_map([], |r| {
                    let g = |k: &str| r.get::<_, Option<String>>(k).unwrap_or(None).unwrap_or_default();
                    Ok(serde_json::json!({
                        "id": g("id"), "configId": g("configId"), "status": g("status"),
                        "createdAt": g("createdAt"), "triggeredBy": g("triggeredBy"),
                        "deployBranch": "", "environment": g("environment"),
                        "currentStep": "", "progress": r.get::<_, Option<i64>>("progress").unwrap_or(Some(0)).unwrap_or(0),
                        "errorMessage": g("errorMessage"), "logOutput": g("logOutput"),
                        "logFilePath": g("logFilePath"), "startTime": g("startTime"),
                        "endTime": g("endTime"), "artifactPaths": g("artifactPaths"),
                    }))
                }).map_err(|e| e.to_string())?;
                let list: Vec<Value> = rows.filter_map(|r| r.ok()).collect();
                Ok::<Vec<Value>, String>(list)
            })??;
            // 补齐 configName（JOIN cicd_configs，与 get_all_deploy_logs_core 口径一致）
            let cfg_names: std::collections::HashMap<String, String> = cfgs.as_array().map(|arr| arr.iter()
                .filter_map(|c| Some((c.get("id")?.as_str()?.to_string(), c.get("name")?.as_str().unwrap_or("").to_string())))
                .collect()).unwrap_or_default();
            let logs: Vec<Value> = logs.into_iter().map(|mut l| {
                let cid = l.get("configId").and_then(Value::as_str).unwrap_or("").to_string();
                l["configName"] = json!(cfg_names.get(&cid).cloned().unwrap_or_default());
                if let Some(cid_entry) = cfgs.as_array().and_then(|a| a.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(&cid))) {
                    l["deployBranch"] = json!(cid_entry.get("deployBranch").and_then(Value::as_str).unwrap_or(""));
                }
                l
            }).collect();
            Ok((cfgs, logs))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.loading = false;
                match res {
                    Ok((cfgs, logs)) => {
                        this.configs = cfgs.as_array().map(|a| a.iter().map(ConfigItem::from_value).collect()).unwrap_or_default();
                        this.pipelines = logs.iter().map(PipelineRow::from_value).collect();
                        if this.selected_config.is_none() {
                            this.selected_config = this.configs.first().map(|c| c.id.clone());
                            if let Some(c) = this.configs.first() { this.selected_branch = c.branch.clone(); }
                        }
                        this.status = format!("部署配置 {} 个 · 流水线记录 {} 条", this.configs.len(), this.pipelines.len());
                    }
                    Err(e) => this.status = format!("读取 CI/CD 数据失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn select_config(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected_config = Some(id.clone());
        self.selected_env.clear();
        self.confirm_action = None;
        self.expanded_log = None;
        let Some(cfg) = self.configs.iter().find(|c| c.id == id).cloned() else { cx.notify(); return };
        self.selected_branch = cfg.branch.clone();
        self.load_deploy_branches(&id, cx);
        cx.notify();
        // 选中配置时加载其结构化步骤日志（按需，不轮询）
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let logs = supertool_core::commands_cicd::get_deploy_logs_core(&core, id.clone(), Some(20)).await?;
            let mut steps = std::collections::HashMap::new();
            if let Some(arr) = logs.as_array() {
                for l in arr.iter().take(3) {
                    if let Some(lid) = l.get("id").and_then(Value::as_str) {
                        if let Ok(s) = supertool_core::commands_cicd::get_deploy_step_logs_core(&core, lid.to_string()).await {
                            steps.insert(lid.to_string(), parse_step_logs(&s));
                        }
                    }
                }
            }
            Ok(steps)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if let Ok(steps) = res { this.step_logs.extend(steps); }
                cx.notify();
            });
        });
    }

    fn selected_item(&self) -> Option<ConfigItem> {
        let id = self.selected_config.as_ref()?;
        self.configs.iter().find(|c| &c.id == id).cloned()
    }

    fn start_polling_events(&mut self, rx: tokio::sync::mpsc::UnboundedReceiver<Value>, cx: &mut Context<Self>) {
        self.event_rx = Some(rx);
        let handle = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            let mut rx = match app.update(|cx| handle.update(cx, |this, _| this.event_rx.take())) {
                Some(rx) => rx,
                None => return,
            };
            while let Some(ev) = rx.recv().await {
                app.update(|cx| {
                    handle.update(cx, |this, cx| {
                        let kind = ev.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
                        match kind.as_str() {
                            "progress" => {
                                this.deploy_state.running = true;
                                if let Some(fields) = ev.get("fields") { apply_progress_event(&mut this.deploy_state, fields, 500); }
                                if let Some(lid) = ev.get("deployLogId").and_then(Value::as_str) { this.deploy_state.deploy_log_id = lid.to_string(); }
                            }
                            "log_id" => {
                                this.deploy_state.running = true;
                                if let Some(lid) = ev.get("deployLogId").and_then(Value::as_str) { this.deploy_state.deploy_log_id = lid.to_string(); }
                            }
                            "notification" => {
                                this.deploy_state.running = false;
                                this.deploy_state.queued = false;
                                if let Some(s) = ev.get("success").and_then(Value::as_bool) {
                                    this.status = if s { "部署完成 ✓".into() } else { "部署失败，请查看实时日志".into() };
                                }
                                let h = handle.clone();
                                cx.defer(move |app| { h.update(app, |v, cx| v.reload(cx)); });
                            }
                            _ => {}
                        }
                        cx.notify();
                    });
                });
            }
        }).detach();
    }

    pub fn run_preflight(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.selected_item() else { return };
        let mut results: Vec<(String, bool, String)> = Vec::new();
        results.push(("部署配置".to_string(), !cfg.name.is_empty(), if cfg.name.is_empty() { "未命名配置".into() } else { cfg.display_name().to_string() }));
        results.push(("目标服务器".to_string(), cfg.server_count > 0, format!("{} 台服务器", cfg.server_count)));
        results.push(("分支".to_string(), !cfg.branch.is_empty(), cfg.branch.clone()));
        self.preflight_results = results;
        self.status = "部署预检完成（仅本地配置检查，未连接远端）".into();
        cx.notify();
    }

    pub fn trigger_deploy(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let Some(cfg) = self.selected_item() else { return };
        if cfg.requires_approval && !confirmed {
            self.confirm_action = Some(("approve".into(), cfg.id.clone()));
            cx.notify();
            return;
        }
        self.confirm_action = None;
        self.deploy_state = PipelineState { running: true, ..Default::default() };
        self.deploy_state.push_line(LogLine {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            stage: "deploy".into(), message: format!("开始部署 {}（分支 {}）", cfg.display_name(), self.selected_branch), error: false,
        }, 500);
        self.status = format!("部署已提交：{}（事件驱动日志流）", cfg.display_name());
        cx.notify();

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let config_id = cfg.id.clone();
        let branch = if self.selected_branch.is_empty() { None } else { Some(self.selected_branch.clone()) };
        let env = if self.selected_env.is_empty() { None } else { Some(self.selected_env.clone()) };
        self.start_polling_events(rx, cx);

        let tx_prog = tx.clone();
        let tx_id = tx.clone();
        let tx_done = tx.clone();
        bridge.request(cx, move |core| async move {
            let sink = supertool_core::commands_cicd::DeploySink {
                progress: Some(Arc::new(move |deploy_id: &str, config_id: &str, fields: Value| {
                    let _ = tx_prog.send(json!({"kind":"progress","deployLogId":deploy_id,"configId":config_id,"fields":fields}));
                })),
                log_id_created: Some(Arc::new(move |deploy_id: &str| {
                    let _ = tx_id.send(json!({"kind":"log_id","deployLogId":deploy_id}));
                })),
                notification: Some(Arc::new(move |n: Value| {
                    let _ = tx_done.send(json!({"kind":"notification","success":n.get("success").and_then(Value::as_bool).unwrap_or(false)}));
                })),
                tray_notify: None,
            };
            supertool_core::commands_cicd::deploy_core(&core, config_id, Some(true), branch, env, sink).await
        }, move |res, app| {
            if let Err(e) = res {
                handle.update(app, |this, cx| {
                    this.deploy_state.running = false;
                    this.status = format!("部署启动失败: {}", e);
                    cx.notify();
                });
            }
        });
    }

    pub fn cancel_deploy(&mut self, deploy_id: String, cx: &mut Context<Self>) {
        self.confirm_action = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_cicd::cancel_deploy_core(&core, deploy_id).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.deploy_state.running = false;
                this.status = match res { Ok(_) => "部署已取消".into(), Err(e) => format!("取消失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn rollback_deploy(&mut self, config_id: String, log_id: String, cx: &mut Context<Self>) {
        self.confirm_action = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_cicd::rollback_core(&core, config_id, log_id).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "回滚完成".into(), Err(e) => format!("回滚失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    fn toggle_log_details(&mut self, id: String, cx: &mut Context<Self>) {
        self.expanded_log = if self.expanded_log.as_deref() == Some(&id) { None } else { Some(id.clone()) };
        cx.notify();
        if !self.step_logs.contains_key(&id) {
            let id_cb = id.clone();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                supertool_core::commands_cicd::get_deploy_step_logs_core(&core, id).await
            }, move |res, app| {
                handle.update(app, |this, cx| {
                    if let Ok(v) = res { this.step_logs.insert(id_cb.clone(), parse_step_logs(&v)); }
                    cx.notify();
                });
            });
        }
    }

    pub fn demo_trigger_local(&mut self, cx: &mut Context<Self>) {
        self.deploy_state.running = true;
        self.deploy_state.progress = 0;
        let lines = [
            ("git", "同步本地测试仓库代码..."), ("maven", "mvn -T 1 -Dmaven.build.cache.enabled=false package"),
            ("collect", "收集构建产物 demo-service.jar"), ("ssh", "上传到本地回环测试目标 127.0.0.1"),
            ("health", "健康检查通过"), ("info", "部署完成（仅本地 mock 演示，未连接任何生产服务器）"),
        ];
        for (i, (stage, msg)) in lines.iter().enumerate() {
            self.deploy_state.push_line(LogLine {
                time: format!("00:00:0{}", i), stage: stage.to_string(), message: msg.to_string(), error: false,
            }, 500);
        }
        self.deploy_state.progress = 100;
        self.deploy_state.current_step = "部署完成".into();
        self.status = "本地 mock 流水线演示完成（事件驱动，无轮询）".into();
        cx.notify();
    }

    pub fn has_switch_repo_modal(&self) -> bool { self.confirm_switch_repo }

    /// 全窗口居中「确认切换 Git 仓库」弹窗（由 LiteShell 根层渲染）
    pub fn render_switch_repo_modal(&self, this: gpui_kit::Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let from = self.repos.iter().find(|r| r.id == self.wizard.git_repo_id).map(|r| r.name.as_str()).unwrap_or("当前仓库");
        let to = self.repos.iter().find(|r| r.id == self.pending_repo_id).map(|r| r.name.as_str()).unwrap_or("新仓库");
        let n = self.wizard.modules.len();
        let h = this.clone();
        let h_close = this.clone();
        let confirm = super::ui_style::modal_card("cicd-switch-repo-dialog").w(px(440.))
            .child(super::ui_style::modal_header(
                Label::new("确认切换 Git 仓库？").text_lg().text_color(color(0xf59e0b)).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("cicd-switch-repo-title"),
                super::ui_style::modal_close_btn("cicd-switch-repo-x")
                    .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.confirm_switch_repo = false; v.pending_repo_id.clear(); v.wizard.git_repo_id = v.original_repo_id.clone(); v.needs_dropdown_sync = true; cx.notify(); }); }),
            ))
            .child(div().px(px(24.)).py(px(18.))
                .child(Label::new(format!("由 {} 切换到 {}，{} 个部署模块将被替换并重新扫描。", from, to, n))
                    .text_sm().text_color(super::ui_style::text_c()).id("cicd-switch-repo-msg")))
            .child(super::ui_style::modal_footer(
                h_flex().gap(px(8.)).justify_end()
                    .child({
                        let h = h.clone();
                        secondary_btn("cicd-switch-repo-no").label("取消")
                            .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.confirm_switch_repo = false; v.pending_repo_id.clear(); v.wizard.git_repo_id = v.original_repo_id.clone(); v.needs_dropdown_sync = true; cx.notify(); }); })
                    })
                    .child({
                        let id = self.pending_repo_id.clone();
                        danger_btn("cicd-switch-repo-yes").label("确认切换")
                            .on_click(move |_, _, app| { let id = id.clone(); let _ = h.update(app, |v, cx| { v.confirm_switch_repo = false; v.pending_repo_id.clear(); v.apply_repo_change_async(id, cx); }); })
                    }),
            ));
        div().id("cicd-switch-repo-overlay").absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(super::ui_style::tinted(0x000000, 0.60))
            .child(confirm)
            .into_any_element()
    }

    pub fn has_pending_delete_group(&self) -> bool { self.pending_delete_group.is_some() }

    pub fn render_delete_group_modal(&self, this: gpui_kit::Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let group = self.pending_delete_group.clone().unwrap_or_default();
        let count = self.configs.iter().filter(|c| c.group_name == group).count();
        let h = this.clone();
        let h_close = this.clone();
        let confirm = super::ui_style::modal_card("cicd-delgroup-dialog").w(px(420.))
            .child(super::ui_style::modal_header(
                Label::new("确认删除分组？").text_lg().text_color(color(0xf59e0b)).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("cicd-delgroup-title"),
                super::ui_style::modal_close_btn("cicd-delgroup-x")
                    .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.pending_delete_group = None; cx.notify(); }); }),
            ))
            .child(div().px(px(24.)).py(px(18.))
                .child(Label::new(format!("分组「{}」下的 {} 个配置将移动到「未分组」，配置内容不会被删除。", group, count))
                    .text_sm().text_color(super::ui_style::text_c()).id("cicd-delgroup-msg")))
            .child(super::ui_style::modal_footer(
                h_flex().gap(px(8.)).justify_end()
                    .child({
                        let h = h.clone();
                        secondary_btn("cicd-delgroup-no").label("取消")
                            .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.pending_delete_group = None; cx.notify(); }); })
                    })
                    .child({
                        let g = group.clone();
                        danger_btn("cicd-delgroup-yes").label("确认删除")
                            .on_click(move |_, _, app| { let g = g.clone(); let _ = h.update(app, |v, cx| v.delete_group(g, cx)); })
                    }),
            ));
        div().id("cicd-delgroup-overlay").absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(super::ui_style::tinted(0x000000, 0.60))
            .child(confirm)
            .into_any_element()
    }

    pub fn has_group_modal(&self) -> bool { self.group_modal.is_some() }

    /// 全窗口居中分组弹窗（由 LiteShell 根层渲染，遮罩覆盖侧栏与内容区）
    pub fn render_group_modal(&self, this: gpui_kit::Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let (is_rename, old) = self.group_modal.clone().unwrap_or_default();
        let empty = self.get_in(&self.group_name_input, cx).trim().is_empty();
        let footer = h_flex().gap_2().justify_end()
            .child({
                let h = this.clone();
                secondary_btn("cicd-group-cancel").label("取消")
                    .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.group_modal = None; cx.notify(); }); })
            })
            .child({
                let h = this.clone();
                if empty {
                    Button::new("cicd-group-save").secondary().label("确定")
                        .text_color(super::ui_style::muted_c())
                } else {
                    Button::new("cicd-group-save").primary().label("确定")
                }
                .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| if !v.get_in(&v.group_name_input.clone(), cx).trim().is_empty() { v.save_group_modal(cx); }); })
            });
        let h_close = this.clone();
        let dialog = super::ui_style::modal_card("cicd-group-dialog").w(px(360.)).min_h(px(206.))
            .child(super::ui_style::modal_header(
                super::ui_style::modal_title(if is_rename { "重命名分组" } else { "新建分组" }).id("cicd-group-modal-title"),
                super::ui_style::modal_close_btn("cicd-group-close")
                    .on_click(move |_, _, app| { let _ = h_close.update(app, |v, cx| { v.group_modal = None; cx.notify(); }); }),
            ))
            .child(v_flex().w_full().px(px(24.)).py(px(16.)).gap(px(10.))
                .child(Input::new(&self.group_name_input).w_full())
                .child(Label::new("用 / 表示层级，例如：示例项目/测试环境/后端").text_xs().text_color(super::ui_style::muted_c()))
                .when(is_rename, |q| q.child(Label::new(format!("原分组：{}", old)).text_xs().text_color(super::ui_style::muted_c()))))
            .child(super::ui_style::modal_footer(footer));
        div().id("cicd-group-overlay").absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center()
            .bg(super::ui_style::tinted(0x000000, 0.60))
            .child(dialog)
            .into_any_element()
    }
}

impl Render for CiCdView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.cached_window = Some(window.window_handle());
        if !self.pending_inputs.is_empty() {
            let pairs = std::mem::take(&mut self.pending_inputs);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in pairs {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if self.needs_dropdown_sync {
            self.needs_dropdown_sync = false;
            self.sync_dropdowns(window, cx);
        }
        if self.needs_repo_change {
            self.needs_repo_change = false;
            let id = self.pending_repo_id.clone();
            cx.defer_in(window, move |v, win, app| {
                // v is &mut CiCdView; call methods via direct mutable access with app context
                let _ = (v, win, app, id);
            });
        }
        let this = cx.entity().clone();
        let status = self.status.clone();
        let tab = self.tab;
        let groups = group_configs(&self.configs, &self.config_query);
        let mut visible = filter_pipelines(&self.pipelines, self.status_filter, &self.pipeline_query);
        if let Some(cid) = &self.selected_config {
            visible.retain(|p| p.config_id == *cid);
        }
        let active_cfg = self.selected_item();
        let sidebar_collapsed = self.sidebar_collapsed;

        let top_tabs = h_flex().id("cicd-top-tabs").gap_1().items_center().px_2()
            .border_b_1().border_color(super::ui_style::border_c())
            .child({
                let h = this.clone();
                h_flex().gap_2().items_center().px_4().py_2().id("cicd-tab-deploy")
                    .border_b_2().border_color(if tab == CiCdTab::Deploy { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() })
                    .child(tabler_icon("rocket", 15.))
                    .child(Label::new("一键部署").text_sm().text_color(if tab == CiCdTab::Deploy { super::ui_style::color(0x5fc8f5) } else { super::ui_style::muted_c() }))
                    .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.ensure_loaded(cx); v.tab = CiCdTab::Deploy; cx.notify(); }); })
            })
            .child({
                let h = this.clone();
                h_flex().gap_2().items_center().px_4().py_2().id("cicd-tab-config")
                    .border_b_2().border_color(if tab == CiCdTab::Config { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() })
                    .child(tabler_icon("settings", 15.))
                    .child(Label::new("部署配置").text_sm().text_color(if tab == CiCdTab::Config { super::ui_style::color(0x5fc8f5) } else { super::ui_style::muted_c() }))
                    .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.ensure_loaded(cx); v.tab = CiCdTab::Config; cx.notify(); }); })
            });

        let config_sidebar = if sidebar_collapsed {
            v_flex().id("cicd-config-sidebar").w(px(52.)).flex_shrink_0().gap_2().px_2().py_3()
                .border_r_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                .child(Button::new("cicd-sidebar-new").primary().xsmall().label("+")
                    .on_click(cx.listener(|v, _, window, cx| { v.open_wizard(None, 0, window, cx); v.apply_default_repo(window, cx); })))
                .child(secondary_btn("cicd-sidebar-expand").xsmall().label("»")
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_sidebar(cx))))
                .into_any_element()
        } else {
            let tree_items = groups.iter().enumerate().map(|(gi, (gname, depth, count, items))| {
                let collapsed = self.collapsed_groups.contains(gname);
                let g_cfg = gname.clone(); let g_sub = gname.clone(); let g_toggle = gname.clone();
                let g_cfg_click = gname.clone(); let g_sub_click = gname.clone();
                let h_group = this.clone();
                let mut node = v_flex().id(ElementId::Name(format!("cicd-cfg-tree-group-{}", gi).into())).gap_0p5()
                    .child(
                        h_flex().id(ElementId::Name(format!("cicd-cfg-group-head-{}", gi).into()))
                            .gap_1().items_center().px_2().py_1().rounded(px(4.)).bg(super::ui_style::tinted(0x5fc8f5, 0.06))
                            .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Label::new(gname.rsplit('/').next().unwrap_or(&gname).to_string()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                            .child(Label::new(count.to_string()).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Button::new(ElementId::Name(format!("cicd-group-newcfg-{}", gi).into())).ghost().xsmall().label("+")
                                .on_click(cx.listener({ let g = g_cfg_click.clone(); move |v, _, window, cx| { let g = g.clone(); v.open_wizard(None, 0, window, cx); v.apply_default_repo(window, cx); v.wizard.group_name = g; cx.notify(); } })))
                            .when(gname != "未分组", |p| p.child(Button::new(ElementId::Name(format!("cicd-group-newsub-{}", gi).into())).ghost().xsmall().label("⊞")
                                .on_click(cx.listener({ let g = g_sub_click.clone(); move |v, _, window, cx| v.open_group_modal(false, g.clone(), window, cx) }))))
                            .when(gname != "未分组", |p| p.child({
                                let g = gname.clone(); let h = this.clone();
                                Button::new(ElementId::Name(format!("cicd-group-rename-{}", gi).into())).ghost().xsmall().label("✎")
                                    .on_click(move |_, _, app| { let g = g.clone(); let _ = h.update(app, |v, cx| v.rename_group_ui(g, cx)); })
                            }))
                            .when(gname != "未分组", |p| p.child({
                                let g = gname.clone(); let h = this.clone();
                                Button::new(ElementId::Name(format!("cicd-group-del-{}", gi).into())).ghost().xsmall().label("×")
                                    .on_click(move |_, _, app| { let g = g.clone(); let _ = h.update(app, |v, cx| v.request_delete_group(g, cx)); })
                            }))
                            .on_click(move |_, _, app| { let g = g_toggle.clone(); let _ = h_group.update(app, |v, cx| v.toggle_group_tree(g, cx)); }),
                    );
                if !collapsed {
                    if items.is_empty() && *count == 0 {
                        node = node.child(Label::new("暂无配置").text_xs().text_color(super::ui_style::muted_c()));
                    }
                    for c in items {
                        let cid = c.id.clone();
                        let selected = self.wizard_open && self.wizard_config_id == c.id;
                        let bg = if selected { tinted_hex(0x5fc8f5, 0.16) } else { super::ui_style::card_bg() };
                        let h_edit = this.clone();
                        node = node.child(
                            h_flex().id(ElementId::Name(format!("cicd-cfg-leaf-{}-{}", gi, c.id).into()))
                                .gap_2().items_center().px_2().py_1().pl(px(10. + (*depth as f32 * 10.))).rounded(px(4.)).bg(bg)
                                .child(Label::new(c.display_name().to_string()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                .child(Label::new(c.branch.clone()).text_xs().text_color(super::ui_style::muted_c()))
                                .child(Label::new(format!("{}台", c.server_count)).text_xs().text_color(super::ui_style::muted_c()))
                                .when(!c.last_deployed_at.is_empty(), |q| q.child(Label::new("✓").text_xs().text_color(color(0x10b981))))
                                .when(c.requires_approval, |q| q.child(tabler_icon("lock", 12.)))
                                .child({
                                    let id = c.id.clone(); let h = this.clone();
                                    Button::new(ElementId::Name(format!("cicd-cfg-copy-{}-{}", gi, c.id).into())).ghost().xsmall().label("⧉")
                                        .on_click(move |_, _, app| { let id = id.clone(); let _ = h.update(app, |v, cx| v.copy_config(id, cx)); })
                                })
                                .child({
                                    let id = c.id.clone(); let h = this.clone();
                                    Button::new(ElementId::Name(format!("cicd-cfg-del-{}-{}", gi, c.id).into())).ghost().xsmall().label("×")
                                        .on_click(move |_, _, app| { let id = id.clone(); let _ = h.update(app, |v, cx| v.delete_config(id, cx)); })
                                })
                                .on_click(cx.listener(move |v, _, window, cx| { let id = cid.clone(); v.open_wizard(Some(id), 0, window, cx); v.apply_default_repo(window, cx); })),
                        );
                    }
                }
                node
            }).collect::<Vec<_>>();
            v_flex().id("cicd-config-sidebar").w(px(300.)).flex_shrink_0().gap_2().p_3()
                .border_r_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg()).overflow_y_scrollbar()
                .child(h_flex().justify_between().items_center()
                    .child(h_flex().gap_2().items_center()
                        .child(tabler_icon("rocket", 16.))
                        .child(Label::new("部署配置").text_base().text_color(super::ui_style::text_c())))
                    .child(secondary_btn("cicd-sidebar-collapse").xsmall().label("«")
                        .on_click(cx.listener(|v, _, _, cx| v.toggle_sidebar(cx)))))
                .child(h_flex().gap_2()
                    .child(primary_btn("cicd-new-config").label("新建配置").flex_1()
                        .on_click(cx.listener(|v, _, window, cx| { v.open_wizard(None, 0, window, cx); v.apply_default_repo(window, cx); })))
                    .child(secondary_btn("cicd-new-group").label("新建分组").flex_1()
                        .on_click(cx.listener(|v, _, window, cx| v.open_group_modal(false, String::new(), window, cx)))))
                .child(Input::new(&self.config_query_input).w_full())
                .when(groups.is_empty(), |p| p.child(
                    v_flex().gap_2().items_center().py_10()
                        .child(tabler_icon("layout-dashboard", 36.))
                        .child(Label::new(if self.loading { "加载中…" } else if self.configs.is_empty() { "还没有部署配置" } else { "没有匹配的搜索结果" })
                            .text_sm().text_color(super::ui_style::muted_c()))
                        .child(primary_btn("cicd-create-first").xsmall().label("创建第一个")
                            .on_click(cx.listener(|v, _, window, cx| { v.open_wizard(None, 0, window, cx); v.apply_default_repo(window, cx); }))),
                ))
                .children(tree_items)
                .into_any_element()
        };

        let config_workspace: gpui_kit::AnyElement = if self.wizard_open {
            self.render_wizard(cx)
        } else {
            v_flex().id("cicd-config-guide").flex_1().gap_3().items_center().justify_center().py_16()
                .child(tabler_icon("rocket", 42.))
                .child(Label::new("选择或创建部署配置").text_lg().text_color(super::ui_style::text_c()))
                .child(Label::new("从左侧选择已有配置编辑，或新建配置以设置 Git 仓库、构建与部署目标").text_sm().text_color(super::ui_style::muted_c()))
                .child(primary_btn("cicd-guide-new").label("+ 新建部署配置")
                    .on_click(cx.listener(|v, _, window, cx| { v.open_wizard(None, 0, window, cx); v.apply_default_repo(window, cx); })))
                .into_any_element()
        };

        let deploy_tree = groups.iter().enumerate().map(|(gi, (gname, depth, count, items))| {
            let collapsed = self.collapsed_groups.contains(gname);
            let gkey = gname.clone();
            let mut node = v_flex().id(ElementId::Name(format!("cicd-dp-group-{}", gi).into())).gap_1()
                .child(h_flex().id(ElementId::Name(format!("cicd-dp-group-head-{}", gi).into()))
                    .gap_2().items_center().px_2().py_1().rounded(px(4.)).bg(super::ui_style::card_bg())
                    .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(gname.rsplit('/').next().unwrap_or(&gname).to_string()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                    .child(Label::new(count.to_string()).text_xs().text_color(super::ui_style::muted_c()))
                    .on_click(cx.listener(move |v, _, _, cx| { let g = gkey.clone(); v.toggle_group_tree(g, cx); })));
            if !collapsed {
                for c in items {
                    let cid = c.id.clone();
                    let selected = self.selected_config.as_deref() == Some(c.id.as_str());
                    let bg = if selected { tinted_hex(0x5fc8f5, 0.16) } else { super::ui_style::card_bg() };
                    node = node.child(
                        h_flex().id(ElementId::Name(format!("cicd-dp-cfg-{}-{}", gi, c.id).into()))
                            .gap_2().items_center().px_2().py_1().pl(px(10. + (*depth as f32 * 8.))).rounded(px(4.)).bg(bg)
                            .child(Label::new(c.display_name().to_string()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                            .child(Label::new(c.branch.clone()).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Label::new(format!("{}台", c.server_count)).text_xs().text_color(super::ui_style::muted_c()))
                            .when(!c.last_deployed_at.is_empty(), |q| q.child(Label::new("✓").text_xs().text_color(color(0x10b981))))
                            .on_click(cx.listener(move |v, _, _, cx| v.select_config(cid.clone(), cx))),
                    );
                }
            }
            node
        }).collect::<Vec<_>>();

        let root = v_flex().size_full().relative().bg(super::ui_style::page_bg())
            .child(top_tabs)
            .when(tab == CiCdTab::Config, |p| p.child(
                h_flex().id("cicd-config-main").flex_1().min_h_0().items_start()
                    .child(config_sidebar)
                    .child(config_workspace),
            ))
            .when(tab == CiCdTab::Deploy, |p| p.child(
                v_flex().id("cicd-deploy-page").flex_1().min_h_0().gap_3().px_3().pt_2()
                    .child(super::ui_style::page_header(
                        "cicd-deploy-title",
                        "CI/CD", "cicd-deploy-eyebrow",
                        "一键部署", "cicd-deploy-title-main",
                        "选择部署配置，快速将项目部署到目标服务器", "cicd-deploy-subtitle",
                        None,
                        None,
                    ))
                    .child(
                        h_flex().id("cicd-deploy-main").gap_4().flex_1().min_h_0().items_start()
                            .child(
                                v_flex().id("cicd-dp-left").w(px(340.)).gap_3()
                                    .child(card("cicd-dp-config-tree").flex().flex_col().gap_2()
                                        .child(Label::new("选择部署配置").text_sm().text_color(super::ui_style::text_c()))
                                        .child(Input::new(&self.config_query_input).w_full())
                                        .when(groups.is_empty(), |q| q.child(
                                            div().id("cicd-dp-empty").py_6().flex().flex_col().items_center().gap_2()
                                                .child(Label::new(if self.loading { "加载中…" } else { "暂无 CI/CD 配置" }).text_xs().text_color(super::ui_style::muted_c()))
                                                .child(secondary_btn("cicd-dp-goto-cfg").xsmall().label("去创建配置")
                                                    .on_click(cx.listener(|v, _, _, cx| { v.tab = CiCdTab::Config; cx.notify(); }))),
                                        ))
                                        .children(deploy_tree))
                                    .when_some(active_cfg.clone(), |q, cfg| q.child(
                                        card("cicd-dp-actions").flex().gap_2()
                                            .child(secondary_btn("cicd-preflight").label("部署预检")
                                                .on_click(cx.listener(|v, _, _, cx| v.run_preflight(cx))))
                                            .child(primary_btn("cicd-trigger").label(if cfg.requires_approval { "审核部署" } else { "开始部署" })
                                                .on_click(cx.listener(|v, _, _, cx| v.trigger_deploy(false, cx)))),
                                    )),
                            )
                            .child(self.render_deploy_right(cx, visible)),
                    ),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()).px_3().pb_2());

        let mut root_el = root;
        if let Some((action, id)) = self.confirm_action.clone() {
            let title = match action.as_str() {
                "approve" => format!("确认审核并部署 {}？", id),
                "cancel" => format!("确认取消部署 {}？", id),
                "retry" => format!("确认重新部署配置 {}？（请确认目标为测试环境）", id),
                _ => format!("确认回滚部署 {}？此操作会覆盖当前线上版本", id),
            };
            let act = action.clone(); let aid = id.clone(); let h = this.clone();
            let confirm = super::ui_style::modal_card("cicd-confirm-dialog").w(px(460.))
                .child(super::ui_style::modal_header(
                    Label::new(title).text_lg().text_color(color(0xf59e0b)).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("cicd-confirm-title"),
                    super::ui_style::modal_close_btn("cicd-confirm-x")
                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })),
                ))
                .child(div().px(px(24.)).py(px(18.))
                    .child(Label::new("操作经 core 执行并刷新状态；请勿在生产目标上做自动化验证。").text_xs().text_color(super::ui_style::muted_c()).id("cicd-confirm-msg")))
                .child(super::ui_style::modal_footer(
                    h_flex().gap(px(8.)).justify_end()
                        .child(secondary_btn("cicd-confirm-no").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_action = None)))
                        .child(danger_btn("cicd-confirm-yes").label("确认执行")
                            .on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| {
                                    let (a, i) = (act.clone(), aid.clone());
                                    v.confirm_action = None;
                                    match a.as_str() {
                                        "approve" => v.trigger_deploy(true, cx),
                                        "cancel" => v.cancel_deploy(i, cx),
                                        "retry" => { v.select_config(i, cx); v.trigger_deploy(false, cx); }
                                        _ => { let cid = v.selected_config.clone().unwrap_or_default(); v.rollback_deploy(cid, i, cx); }
                                    }
                                });
                            }))),
                );
            root_el = root_el.child(modal_overlay("cicd-confirm-overlay", confirm));
        }
        if let Some(modal) = render_file_picker(&self.picker, cx) {
            root_el = root_el.child(modal);
        }
        root_el
    }
}

impl FilePickerHost for CiCdView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let p = path.to_string_lossy().to_string();
        self.wizard.local_path = p.clone();
        let input = self.w_local_path.clone();
        self.set_in_async(&input, &p, cx);
        self.scan_wizard_project_async(cx);
        cx.notify();
    }
}

impl CiCdView {
    fn render_wizard(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let this = cx.entity().clone();
        let step = self.wizard.step;
        let err = self.wizard.error.clone();

        let steps_bar = h_flex().id("cicd-wizard-steps").gap_2().items_center().p_4()
            .rounded(px(10.)).bg(super::ui_style::card_bg()).border_1().border_color(super::ui_style::border_c())
            .children(WIZARD_STEPS.iter().enumerate().map(|(i, title)| {
                let h = this.clone();
                let mut node = h_flex().gap_2().items_center().id(ElementId::Name(format!("cicd-wiz-stepbar-{}", i).into()))
                    .child(div().w(px(28.)).h(px(28.)).rounded_full().flex().items_center().justify_center()
                        .bg(if i < step { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() })
                        .text_color(if i < step { super::ui_style::color(0xffffff) } else { super::ui_style::text_c() })
                        .child(Label::new(if i < step { "✓".to_string() } else { (i + 1).to_string() }).text_xs()))
                    .child(Label::new(*title).text_sm().text_color(if i == step { super::ui_style::color(0x5fc8f5) } else { super::ui_style::muted_c() }));
                if i < step {
                    node = node.on_click(move |_, _, app| { let _ = h.update(app, |v, cx| v.wizard_goto(i, cx)); });
                }
                if i < WIZARD_STEPS.len() - 1 {
                    h_flex().gap_2().items_center().child(node)
                        .child(div().flex_1().h(px(1.)).bg(if i < step { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() }))
                        .into_any_element()
                } else { node.into_any_element() }
            }));

        let body: gpui_kit::AnyElement = match step {
            0 => {
                let repo_empty = self.repos.is_empty();
                let repo_ctrl: gpui_kit::AnyElement = if repo_empty {
                    v_flex().gap_2()
                        .child(Label::new("还没有 Git 仓库，CI/CD 需要先有仓库才能拉取代码").text_xs().text_color(color(0xf59e0b)))
                        .child(secondary_btn("cicd-wiz-goto-git").xsmall().label("去添加 Git 仓库"))
                        .into_any_element()
                } else { self.d_repo.element("cicd-wiz-repo-select", 360.).into_any_element() };
                let branch_row = h_flex().gap_2().items_center()
                    .child(self.d_branch.element("cicd-wiz-branch-select", 200.))
                    .child(secondary_btn("cicd-wiz-refresh-branches").xsmall().label("刷新分支")
                        .on_click(cx.listener(|v, _, _, cx| v.refresh_branches(cx))));
                let build_mode_cards = h_flex().gap_3()
                    .children(BUILD_MODE_OPTIONS.iter().enumerate().map(|(i, (key, title, desc))| {
                        let active = self.wizard.build_mode == *key;
                        let h = this.clone(); let k = key.to_string();
                        v_flex().gap_1().p_3().rounded(px(8.)).border_2()
                            .border_color(if active { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() })
                            .bg(if active { super::ui_style::tinted(0x5fc8f5, 0.10) } else { super::ui_style::card_bg() })
                            .child(Label::new(*title).text_sm().text_color(super::ui_style::text_c()))
                            .child(Label::new(*desc).text_xs().text_color(super::ui_style::muted_c()))
                            .id(ElementId::Name(format!("cicd-wiz-buildmode-{}", i).into()))
                            .on_click(move |_, _, app| { let k = k.clone(); let _ = h.update(app, |v, cx| { v.wizard.build_mode = k; cx.notify(); }); })
                    }));
                v_flex().gap_4().id("cicd-wiz-step-0")
                    .child(Label::new("Git 仓库 *").text_xs().text_color(super::ui_style::muted_c()))
                    .child(repo_ctrl)
                    .child(v_flex().gap_1()
                        .child(Label::new("配置名称 *").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Input::new(&self.w_name).w(px(360.))))
                    .child(h_flex().gap_3().items_end()
                        .child(v_flex().w(px(220.)).gap_1().child(Label::new("分组").text_xs().text_color(super::ui_style::muted_c())).child(self.d_group.element("cicd-wiz-group-select", 220.)))
                        .child(secondary_btn("cicd-wiz-new-group-inline").xsmall().label("+ 新建分组")
                            .on_click(cx.listener(|v, _, window, cx| v.open_group_modal(false, String::new(), window, cx)))))
                    .child(v_flex().gap_1().child(Label::new("部署分支").text_xs().text_color(super::ui_style::muted_c())).child(branch_row))
                    .child(v_flex().gap_1()
                        .child(Label::new("本地代码目录").text_xs().text_color(super::ui_style::muted_c()))
                        .child(h_flex().gap_2().items_center()
                            .child(Input::new(&self.w_local_path).flex_1())
                            .child(secondary_btn("cicd-wiz-pick-dir").xsmall().label("选择目录")
                                .on_click(cx.listener(|v, _, _, cx| v.pick_local_dir(cx))))
                            .child(secondary_btn("cicd-wiz-scan").xsmall().label("重新定位扫描")
                                .on_click(cx.listener(|v, _, window, cx| v.scan_wizard_project(window, cx))))))
                    .child(v_flex().gap_2().child(Label::new("构建方式").text_xs().text_color(super::ui_style::muted_c())).child(build_mode_cards))
                    .when(!self.wizard.scan_status.is_empty(), |q| q.child(
                        Label::new(self.wizard.scan_status.clone()).text_xs().text_color(color(0x10b981)).id("cicd-scan-status")))
                    .child(Label::new("选择代码目录后会自动扫描构建工具与多模块，并加载 Git 分支。").text_xs().text_color(super::ui_style::muted_c()))
                    .into_any_element()
            }
            1 => {
                let tool_cards = h_flex().gap_2().flex_wrap()
                    .children(BUILD_TOOLS.iter().enumerate().map(|(i, (key, label))| {
                        let active = self.wizard.build_tool == *key;
                        let h = this.clone(); let k = key.to_string();
                        v_flex().gap_0p5().w(px(110.)).p_2().rounded(px(8.)).border_1()
                            .border_color(if active { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() })
                            .bg(if active { super::ui_style::tinted(0x5fc8f5, 0.10) } else { super::ui_style::card_bg() })
                            .child(tabler_icon(match *key {
                                "maven" => "tool", "npm" => "package", "pnpm" => "package",
                                "yarn" => "package", "gradle" => "settings", _ => "terminal",
                            }, 18.))
                            .child(Label::new(*label).text_sm().text_color(super::ui_style::text_c()))
                            .id(ElementId::Name(format!("cicd-wiz-tool-card-{}", i).into()))
                            .on_click(move |_, _, app| { let k = k.clone(); let _ = h.update(app, |v, cx| { v.wizard.build_tool = k; cx.notify(); }); })
                    }));
                let mode_cards = h_flex().gap_3()
                    .children([("mono", "单体部署", "主模块统一构建，配置主模块构建目录与独立产物目录"),
                               ("multi", "多模块部署", "逐模块构建与收集，按模块树勾选部署单元")]
                        .into_iter().enumerate().map(|(i, (key, title, desc))| {
                            let active = self.wizard.deploy_mode == key;
                            let h = this.clone(); let k = key.to_string();
                            v_flex().id(ElementId::Name(format!("cicd-wiz-mode-card-{}", i).into())).gap_1().flex_1().p_3().rounded(px(8.)).border_2()
                                .border_color(if active { super::ui_style::color(0x5fc8f5) } else { super::ui_style::border_c() })
                                .bg(if active { super::ui_style::tinted(0x5fc8f5, 0.10) } else { super::ui_style::card_bg() })
                                .child(h_flex().gap_2().items_center()
                                    .child(Radio::new(ElementId::Name(format!("cicd-wiz-deploy-mode-{}", i).into())).checked(active)
                                        .on_click(move |_, _, app| { let k = k.clone(); let _ = h.update(app, |v, cx| { v.wizard.deploy_mode = k; cx.notify(); }); }))
                                    .child(Label::new(title).id(ElementId::Name(format!("cicd-wiz-mode-title-{}", i).into())).text_sm().text_color(super::ui_style::text_c())))
                                .child(Label::new(desc).id(ElementId::Name(format!("cicd-wiz-mode-desc-{}", i).into())).text_xs().text_color(super::ui_style::muted_c()))
                        }));
                let maven_fields = v_flex().gap_2()
                    .child(h_flex().gap_3()
                        .child(v_flex().flex_1().gap_1().child(Label::new("settings.xml").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_maven_settings).w_full()))
                        .child(v_flex().flex_1().gap_1().child(Label::new("Maven Profile").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_maven_profile).w_full())))
                    .child(h_flex().gap_3()
                        .child(v_flex().flex_1().gap_1().child(Label::new("JDK 路径").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_java_home).w_full()))
                        .child(v_flex().flex_1().gap_1().child(Label::new("Maven 路径").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_maven_home).w_full())));
                let module_items = self.wizard.modules.iter().enumerate().map(|(mi, m)| {
                    let h = this.clone(); let mname = m.name.clone();
                    let mut node = v_flex().id(ElementId::Name(format!("cicd-wiz-module-{}", mi).into())).gap_1().p_2().rounded(px(6.)).bg(super::ui_style::card_bg()).border_1().border_color(super::ui_style::border_c())
                        .child(h_flex().gap_2().items_center()
                            .child(Checkbox::new(ElementId::Name(format!("cicd-wiz-mod-check-{}", mi).into())).checked(m.checked)
                                .on_click(cx.listener({ let n = mname.clone(); move |v, _, _, cx| { v.wizard.toggle_module(n.clone()); cx.notify(); } })))
                            .child(Label::new(m.name.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                            .child(Label::new(m.build_path.clone()).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Button::new(ElementId::Name(format!("cicd-wiz-mod-expand-{}", mi).into())).ghost().xsmall()
                                .label(if m.expanded { "▾" } else { "▸" })
                                .on_click(cx.listener({ let n = mname.clone(); move |v, _, _, cx| { v.wizard.toggle_module_expand(n.clone()); if let Some(inp) = v.mod_inputs.get(mi).cloned() { let vals = v.wizard.modules.get(mi).cloned(); if let Some(mm) = vals { v.set_in_async(&inp.build_path, &mm.build_path, cx); v.set_in_async(&inp.output_path, &mm.output_path, cx); v.set_in_async(&inp.build_command, &mm.build_command, cx); v.set_in_async(&inp.artifact_name, &mm.artifact_name, cx); v.set_in_async(&inp.lib_filter_rules, &mm.lib_filter_rules, cx); } } cx.notify(); } }))));
                    if m.expanded {
                        if let Some(inp) = self.mod_inputs.get(mi) {
                            node = node.child(
                                v_flex().gap_2().p_2().rounded(px(4.)).bg(super::ui_style::page_bg())
                                    .child(h_flex().gap_2()
                                        .child(v_flex().flex_1().gap_0p5().child(Label::new("构建目录").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&inp.build_path).w_full()))
                                        .child(v_flex().flex_1().gap_0p5().child(Label::new("产物路径").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&inp.output_path).w_full()))
                                        .child(v_flex().flex_1().gap_0p5().child(Label::new("构建命令").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&inp.build_command).w_full())))
                                    .child(h_flex().gap_2()
                                        .child(v_flex().w(px(150.)).gap_0p5().child(Label::new("产物类型").text_xs().text_color(super::ui_style::muted_c())).child(self.mod_artifacts.get(mi).map(|d| d.element(ElementId::Name(format!("cicd-mod-artifact-{}", mi).into()), 150.)).unwrap_or_else(|| self.d_artifact.element(ElementId::Name(format!("cicd-mod-artifact-fb-{}", mi).into()), 150.))))
                                        .child(v_flex().w(px(150.)).gap_0p5().child(Label::new("构建工具").text_xs().text_color(super::ui_style::muted_c())).child(self.mod_tools.get(mi).map(|d| d.element(ElementId::Name(format!("cicd-mod-tool-{}", mi).into()), 150.)).unwrap_or_else(|| self.d_module_tool.element(ElementId::Name(format!("cicd-mod-tool-fb-{}", mi).into()), 150.))))
                                        .child(v_flex().flex_1().gap_0p5().child(Label::new("产物文件名").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&inp.artifact_name).w_full()))
                                        .child(v_flex().flex_1().gap_0p5().child(Label::new("lib 过滤规则").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&inp.lib_filter_rules).w_full()))),
                            );
                        }
                    }
                    node
                }).collect::<Vec<_>>();
                v_flex().gap_3().id("cicd-wiz-step-1")
                    .child(Label::new("构建工具").text_xs().text_color(super::ui_style::muted_c()))
                    .child(tool_cards)
                    .child(Label::new("部署模式").text_xs().text_color(super::ui_style::muted_c()))
                    .child(mode_cards)
                    .when(self.wizard.build_tool == "maven", |p| p.child(maven_fields))
                    .when(matches!(self.wizard.build_tool.as_str(), "npm" | "pnpm" | "yarn"), |p| p.child(
                        h_flex().gap_3()
                            .child(v_flex().flex_1().gap_1().child(Label::new("构建脚本").text_xs().text_color(super::ui_style::muted_c())).child(self.d_npm_script.element("cicd-wiz-npm-script", 220.)))
                            .child(v_flex().flex_1().gap_1().child(Label::new("Node Home").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_node_home).w_full()))))
                    .when(self.wizard.deploy_mode == "mono", |p| p.child(
                        h_flex().gap_3()
                            .child(v_flex().flex_1().gap_1().child(Label::new("主模块构建目录").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_parent_build_path).w_full()))
                            .child(v_flex().flex_1().gap_1().child(Label::new("独立产物目录").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_output_path).w_full()))))
                    .child(v_flex().gap_1()
                        .child(Label::new("构建命令").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Input::new(&self.w_build_command).w_full()))
                    .child(v_flex().gap_1().child(Label::new("重启脚本").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_restart).w_full()))
                    .child(h_flex().gap_2().items_center()
                        .child(Checkbox::new("cicd-wiz-lib-sep").checked(self.wizard.lib_separate)
                            .on_click(cx.listener(|v, _, _, cx| { v.wizard.lib_separate = !v.wizard.lib_separate; cx.notify(); })))
                        .child(Label::new("Jar / Lib 分离").text_sm().text_color(super::ui_style::text_c()))
                        .when(self.wizard.lib_separate, |p| p.child(Input::new(&self.w_lib_filter).w(px(240.)))))
                    .when(self.wizard.deploy_mode == "multi", |p| p.child(
                        v_flex().gap_2()
                            .child(Label::new("部署模块").text_xs().text_color(super::ui_style::muted_c()))
                            .when(module_items.is_empty(), |q| q.child(Label::new("在步骤 1 选择代码目录并执行扫描后显示模块树").text_xs().text_color(super::ui_style::muted_c())))
                            .children(module_items)))
                    .into_any_element()
            }
            2 => {
                // 服务器分组层级树（按 parentId 折叠、显示名称与计数，对齐 GroupedServerSelector）
                let group_meta: Vec<(String, String, String)> = self.bridge.core().db_read(|conn| {
                    let mut st = conn.prepare("SELECT id, name, parentId FROM server_groups ORDER BY createdAt").map_err(|e| e.to_string())?;
                    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default()))).map_err(|e| e.to_string())?;
                    Ok::<_, String>(rows.filter_map(|r| r.ok()).collect())
                }).ok().and_then(|r| r.ok()).unwrap_or_default();
                let roots: Vec<(String, String)> = group_meta.iter()
                    .filter(|(_, _, p)| p.is_empty() || !group_meta.iter().any(|(id, _, _)| id == p))
                    .map(|(id, name, _)| (id.clone(), name.clone())).collect();
                fn render_srv_group(
                    gid: &str, label: &str, depth: usize, meta: &[(String, String, String)],
                    servers: &[ServerOption], selected: &[String], collapsed: &std::collections::HashSet<String>,
                    cx: &mut Context<CiCdView>, key_prefix: &str,
                ) -> gpui_kit::AnyElement {
                    let children: Vec<(String, String)> = meta.iter()
                        .filter(|(_, _, p)| p == gid)
                        .map(|(id, name, _)| (id.clone(), name.clone())).collect();
                    let own: Vec<&ServerOption> = servers.iter().filter(|s| s.group == gid).collect();
                    let is_collapsed = collapsed.contains(gid);
                    let h = cx.entity().clone(); let k = gid.to_string();
                    let mut node = v_flex().gap_0p5()
                        .child(h_flex().gap_1().items_center().pl(px(depth as f32 * 12.)).py_0p5()
                            .id(ElementId::Name(format!("{}-{}", key_prefix, gid).into()))
                            .child(Label::new(if is_collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                            .child(Label::new(label.to_string()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                            .child(Label::new(format!("{}{}", own.len() + children.iter().map(|(cid, _)| servers.iter().filter(|s| s.group == *cid).count()).sum::<usize>(), "台")).text_xs().text_color(super::ui_style::muted_c()))
                            .on_click(move |_, _, app| { let k = k.clone(); let _ = h.update(app, |v, cx| v.toggle_group_tree(k, cx)); }));
                    if !is_collapsed {
                        for s in own {
                            let h = cx.entity().clone(); let sid = s.id.clone();
                            node = node.child(h_flex().id(ElementId::Name(format!("cicd-srv-row-{}", s.id).into())).gap_2().items_center().pl(px(depth as f32 * 12. + 14.)).py_0p5()
                                .child(Checkbox::new(ElementId::Name(format!("cicd-srv-{}", s.id).into()))
                                    .checked(selected.contains(&s.id))
                                    .on_click(move |_, _, app| { let id = sid.clone(); let _ = h.update(app, |v, cx| { v.wizard.toggle_server(id); cx.notify(); }); }))
                                .child(Label::new(format!("{} ({}:{})", s.name, s.host, "22")).text_xs().text_color(super::ui_style::text_c())));
                        }
                        for (cid, cname) in children {
                            node = node.child(render_srv_group(&cid, &cname, depth + 1, meta, servers, selected, collapsed, cx, key_prefix));
                        }
                    }
                    node.into_any_element()
                }
                let server_tree: Vec<gpui_kit::AnyElement> = roots.iter().map(|(id, name)| {
                    render_srv_group(id, name, 0, &group_meta, &self.servers, &self.wizard.server_ids, &self.collapsed_groups, cx, "cicd-srv-grp")
                }).collect();
                let ungrouped: Vec<&ServerOption> = self.servers.iter().filter(|s| s.group.is_empty() || !group_meta.iter().any(|(id, _, _)| *id == s.group)).collect();
                let ungrouped_node = if ungrouped.is_empty() { None } else {
                    Some(v_flex().gap_0p5().child(Label::new("未分组").text_xs().text_color(super::ui_style::muted_c()))
                        .children(ungrouped.iter().map(|s| {
                            let h = cx.entity().clone(); let sid = s.id.clone();
                            h_flex().id(ElementId::Name(format!("cicd-srv-u-row-{}", s.id).into())).gap_2().items_center().pl_4().py_0p5()
                                .child(Checkbox::new(ElementId::Name(format!("cicd-srv-u-{}", s.id).into()))
                                    .checked(self.wizard.server_ids.contains(&s.id))
                                    .on_click(move |_, _, app| { let id = sid.clone(); let _ = h.update(app, |v, cx| { v.wizard.toggle_server(id); cx.notify(); }); }))
                                .child(Label::new(format!("{} ({})", s.name, s.host)).text_xs().text_color(super::ui_style::text_c()))
                        })).into_any_element())
                };
                v_flex().gap_4().id("cicd-wiz-step-2")
                    .child(h_flex().justify_between().items_center()
                        .child(Label::new(format!("目标服务器（已选 {} 台）", self.wizard.server_ids.len())).text_sm().text_color(super::ui_style::text_c()))
                        .child(Label::new("按服务器分组选择部署目标").text_xs().text_color(super::ui_style::muted_c())))
                    .child(v_flex().gap_1().p_2().rounded(px(6.)).border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                        .children(server_tree)
                        .children(ungrouped_node))
                    .child(v_flex().gap_1()
                        .child(Label::new("部署路径 *").text_sm().text_color(super::ui_style::text_c()))
                        .child(Input::new(&self.w_deploy_path).w(px(420.)))
                        .child(Label::new("远端部署根目录；扫描推荐路径会自动填入").text_xs().text_color(super::ui_style::muted_c())))
                    .into_any_element()
            }
            _ => {
                let rows: Vec<(String, String)> = vec![
                    ("配置名称".into(), self.wizard.name.clone()),
                    ("分组".into(), self.wizard.group_name.clone()),
                    ("Git 仓库".into(), self.repos.iter().find(|r| r.id == self.wizard.git_repo_id).map(|r| format!("{} — {}", r.name, r.path)).unwrap_or_default()),
                    ("部署分支".into(), self.wizard.deploy_branch.clone()),
                    ("构建方式".into(), BUILD_MODE_OPTIONS.iter().find(|(k, _, _)| *k == self.wizard.build_mode).map(|(_, t, _)| (*t).into()).unwrap_or_default()),
                    ("构建工具".into(), tool_label(&self.wizard.build_tool).into()),
                    ("部署模式".into(), if self.wizard.deploy_mode == "mono" { "单体部署".into() } else { "多模块部署".into() }),
                    ("构建目录".into(), if self.wizard.parent_build_path.trim().is_empty() { self.wizard.local_path.clone() } else { self.wizard.parent_build_path.clone() }),
                    ("工作区目录".into(), if self.wizard.build_mode == "git_clone" { "独立 CI 工作区".into() } else { "本地目录构建".into() }),
                    ("本地代码目录".into(), self.wizard.local_path.clone()),
                    ("Jar / Lib 分离".into(), if self.wizard.lib_separate { "开启".into() } else { "关闭".into() }),
                    ("部署模块".into(), format!("{} 个", self.wizard.modules.iter().filter(|m| m.checked).count())),
                    ("目标服务器".into(), format!("{} 台", self.wizard.server_ids.len())),
                    ("部署路径".into(), self.wizard.deploy_path.clone()),
                ];
                let summary_table = v_flex().gap_0p5()
                    .children(rows.into_iter().enumerate().map(|(i, (k, v))| {
                        h_flex().id(ElementId::Name(format!("cicd-wiz-summary-row-{}", i).into())).gap_3().px_2().py_1().rounded(px(4.))
                            .bg(if i % 2 == 0 { super::ui_style::card_bg() } else { super::ui_style::page_bg() })
                            .child(Label::new(k).id(ElementId::Name(format!("cicd-wiz-summary-key-{}", i).into())).text_xs().w(px(120.)).text_color(super::ui_style::muted_c()))
                            .child(Label::new(v).id(ElementId::Name(format!("cicd-wiz-summary-val-{}", i).into())).text_xs().text_color(super::ui_style::text_c()))
                    }));
                let advanced = v_flex().gap_2().p_3().rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                    .child(h_flex().justify_between().items_center()
                        .child(Label::new("高级设置").text_sm().text_color(super::ui_style::text_c()))
                        .child(secondary_btn("cicd-wiz-toggle-advanced").xsmall().label(if self.wizard.advanced_open { "收起" } else { "展开" })
                            .on_click(cx.listener(|v, _, _, cx| { v.wizard.advanced_open = !v.wizard.advanced_open; cx.notify(); }))))
                    .when(self.wizard.advanced_open, |p| p.child(
                        v_flex().gap_3()
                            .child(h_flex().justify_between().items_center()
                                .child(Label::new(format!("多环境部署 ({})", self.wizard.environments.len())).text_xs().text_color(super::ui_style::muted_c()))
                                .child(secondary_btn("cicd-wiz-add-env").xsmall().label("+ 添加环境")
                                    .on_click(cx.listener(|v, _, window, cx| v.wizard_add_env(window, cx)))))
                            .children(self.wizard.environments.iter().enumerate().map(|(ei, e)| {
                                let h = this.clone();
                                h_flex().id(ElementId::Name(format!("cicd-wiz-env-row-{}", ei).into())).gap_2().items_center().p_2().rounded(px(4.)).bg(super::ui_style::page_bg())
                                    .child(Label::new(format!("{} · {}", e.name, e.deploy_path)).id(ElementId::Name(format!("cicd-wiz-env-name-{}", ei).into())).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                    .child(Label::new(e.env_vars.clone()).id(ElementId::Name(format!("cicd-wiz-env-vars-{}", ei).into())).text_xs().text_color(super::ui_style::muted_c()))
                                    .child(Button::new(ElementId::Name(format!("cicd-wiz-env-del-{}", ei).into())).ghost().xsmall().label("×")
                                        .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.wizard.remove_environment(ei); cx.notify(); }); }))
                            }))
                            .child(h_flex().gap_2().items_end()
                                .child(v_flex().w(px(120.)).gap_1().child(Label::new("环境名").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_env_name).w_full()))
                                .child(v_flex().w(px(160.)).gap_1().child(Label::new("环境部署路径").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_env_path).w_full()))
                                .child(v_flex().flex_1().gap_1().child(Label::new("环境变量 KEY=VALUE").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_env_vars).w_full()))
                                .child(secondary_btn("cicd-wiz-env-add-row").xsmall().label("添加")
                                    .on_click(cx.listener(|v, _, window, cx| v.wizard_add_env(window, cx)))))
                            .child(h_flex().gap_3()
                                .child(v_flex().flex_1().gap_1().child(Label::new("健康检查 URL").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_health).w_full()))
                                .child(v_flex().w(px(90.)).gap_1().child(Label::new("超时(秒)").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_health_timeout).w_full()))
                                .child(v_flex().w(px(90.)).gap_1().child(Label::new("重试次数").text_xs().text_color(super::ui_style::muted_c())).child(Input::new(&self.w_health_retries).w_full()))
                                .child(Checkbox::new("cicd-wiz-incremental").checked(self.wizard.incremental_upload)
                                    .on_click(cx.listener(|v, _, _, cx| { v.wizard.incremental_upload = !v.wizard.incremental_upload; cx.notify(); })))
                                .child(Label::new("增量上传").text_xs().text_color(super::ui_style::text_c()))
                                .child(Checkbox::new("cicd-wiz-approval").checked(self.wizard.requires_approval)
                                    .on_click(cx.listener(|v, _, _, cx| { v.wizard.requires_approval = !v.wizard.requires_approval; cx.notify(); })))
                                .child(Label::new("部署需审核").text_xs().text_color(super::ui_style::text_c())))));
                v_flex().gap_3().id("cicd-wiz-step-3")
                    .child(Label::new("确认创建").text_base().text_color(super::ui_style::text_c()))
                    .child(summary_table)
                    .child(advanced)
                    .into_any_element()
            }
        };

        let footer = h_flex().gap_2().items_center()
            .child(secondary_btn("cicd-wiz-cancel").label("取消")
                .on_click(cx.listener(|v, _, _, cx| v.close_wizard(cx))))
            .child(secondary_btn("cicd-wiz-prev").label("上一步")
                .on_click(cx.listener(|v, _, _, cx| v.wizard_prev(cx))))
            .child(div().flex_1())
            .child(if step < WIZARD_STEPS.len() - 1 {
                let invalid = self.wizard.step_valid().is_err();
                let mut btn = primary_btn("cicd-wiz-next").label("下一步");
                if invalid { btn = btn.bg(super::ui_style::border_c()).text_color(super::ui_style::muted_c()); }
                btn.on_click(cx.listener(|v, _, _, cx| v.wizard_next(cx)))
            } else {
                primary_btn("cicd-wiz-save").label(if self.wizard_config_id.is_empty() { "创建配置" } else { "保存配置" })
                    .on_click(cx.listener(|v, _, _, cx| v.wizard_save(cx)))
            });

        v_flex().id("cicd-wizard-inline").flex_1().min_w_0().gap_3().overflow_y_scrollbar()
            .child(h_flex().justify_between().items_center()
                .child(v_flex().gap_1()
                    .child(Label::new(if self.wizard_config_id.is_empty() { "新建部署配置" } else { "编辑部署配置" }).text_lg().text_color(super::ui_style::text_c()))
                    .child(Label::new("按步骤快速配置；多环境、健康检查等高级能力在「确认创建」步骤展开高级设置").text_xs().text_color(super::ui_style::muted_c())))
                .child(Button::new("cicd-wiz-x").xsmall().label("×")
                    .on_click(cx.listener(|v, _, _, cx| v.close_wizard(cx)))))
            .child(steps_bar)
            .child(card("cicd-wizard-panel").flex().flex_col().gap_3().child(body))
            .when(!err.is_empty(), |q| q.child(Label::new(err).text_xs().text_color(gpui_kit::rgb(0xf87171)).id("cicd-wiz-error")))
            .child(footer)
            .into_any_element()
    }

    fn render_deploy_right(&self, cx: &mut Context<Self>, visible: Vec<PipelineRow>) -> gpui_kit::AnyElement {
        let visible_count = visible.len();
        let active_cfg = self.selected_item();
        let detail = active_cfg.map(|cfg| {
            let full = self.bridge.core().db_read(|conn| {
                conn.query_row("SELECT gitRepoId, deployBranch, restartScript FROM cicd_configs WHERE id = ?1", rusqlite::params![cfg.id],
                    |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, Option<String>>(2)?.unwrap_or_default())))
                    .map_err(|e| e.to_string())
            }).ok().and_then(|r| r.ok()).unwrap_or_default();
            let repo_name = self.repos.iter().find(|r| r.id == full.0).map(|r| r.name.as_str()).unwrap_or("未指定仓库");
            let head = v_flex().gap_2()
                .child(h_flex().gap_4().flex_wrap()
                    .child(Label::new(format!("名称: {}", cfg.display_name())).text_xs().text_color(super::ui_style::text_c()))
                    .child(Label::new(format!("仓库: {}", repo_name)).text_xs().text_color(super::ui_style::text_c()))
                    .child(Label::new(format!("部署路径: {}", cfg.deploy_path)).text_xs().text_color(super::ui_style::text_c()))
                    .child(Label::new(format!("服务器: {} 台", cfg.server_count)).text_xs().text_color(super::ui_style::text_c()))
                    .child(Label::new(format!("构建工具: {}", if cfg.build_tool.is_empty() { "自动" } else { &cfg.build_tool })).text_xs().text_color(super::ui_style::text_c()))
                    .when(!cfg.restart_script.is_empty(), |q| q.child(Label::new(format!("重启脚本: {}", cfg.restart_script)).text_xs().text_color(super::ui_style::muted_c()))))
                .child(h_flex().gap_2().items_center()
                    .child(Label::new("部署分支:").text_xs().text_color(super::ui_style::muted_c()))
                    .child(self.d_deploy_branch.element("cicd-dp-branch-select", 160.))
                    .child(secondary_btn("cicd-dp-refresh-branches").xsmall().label("刷新分支")
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(cid) = v.selected_config.clone() { v.load_deploy_branches(&cid, cx); }
                            cx.notify();
                        }))));
            let cancel_btn = danger_btn("cicd-cancel-active").xsmall().label("取消部署")
                .on_click(cx.listener(|v, _, _, cx| { let id = v.selected_config.clone().unwrap_or_default(); v.confirm_action = Some(("cancel".into(), id)); }));
            let progress = h_flex().gap_2()
                .child(Label::new(format!("{} {}%", self.deploy_state.current_step, self.deploy_state.progress))
                    .text_xs().text_color(color(0x5fc8f5)))
                .when(self.deploy_state.running, |s| s.child(cancel_btn));
            card("cicd-dp-detail").flex().flex_col().gap_2().child(head)
                .when(self.deploy_state.running || self.deploy_state.progress > 0, |r| r.child(progress))
        });
        let history_rows = visible.iter().enumerate().map(|(i, p)| {
            let pid = p.id.clone();
            let is_open = self.expanded_log.as_deref() == Some(p.id.as_str());
            let mut row = v_flex().id(ElementId::Name(format!("cicd-pipe-{}", i).into())).gap_1().p_2()
                .rounded(px(6.)).bg(super::ui_style::card_bg()).border_1().border_color(super::ui_style::border_c())
                .child(h_flex().gap_2().items_center()
                    .child(Button::new(ElementId::Name(format!("cicd-pipe-toggle-{}", i).into())).ghost().xsmall()
                        .label(if is_open { "▾" } else { "▸" })
                        .on_click(cx.listener({ let id = pid.clone(); move |v, _, _, cx| v.toggle_log_details(id.clone(), cx) })))
                    .child(Label::new(format!("{} · {}", p.config_name, status_label(&p.status))).text_xs()
                        .text_color(color(status_color(&p.status))).flex_1())
                    .child(Label::new(p.created_at.clone()).text_xs().text_color(super::ui_style::muted_c())));
            if is_open {
                row = row.child(Label::new(if p.log_output.is_empty() { "暂无日志数据".into() } else { p.log_output.chars().take(600).collect::<String>() })
                    .text_xs().text_color(super::ui_style::code_muted_c()));
            }
            row
        }).collect::<Vec<_>>();
        v_flex().id("cicd-deploy-right").flex_1().min_w_0().gap_3()
            .children(detail)
            .when(!self.preflight_results.is_empty(), |q| q.child(
                card("cicd-preflight-results").flex().flex_col().gap_1()
                    .children(self.preflight_results.iter().enumerate().map(|(i, (name, ok, msg))| {
                        Label::new(format!("{} {} · {}", if *ok { "✓" } else { "✗" }, name, msg)).text_xs()
                            .text_color(color(if *ok { 0x10b981 } else { 0xef4444 }))
                            .id(ElementId::Name(format!("cicd-preflight-{}", i).into()))
                    }))))
            .child(card("cicd-history").flex().flex_col().gap_2()
                .child(h_flex().justify_between().items_center()
                    .child(Label::new(format!("部署历史 · 流水线 ({} 条)", visible_count)).text_base().text_color(super::ui_style::text_c())))
                .child(h_flex().id("cicd-status-chips").gap_2().items_center().flex_wrap()
                    .child(self.d_status_filter.element("cicd-status-select", 140.))
                    .child(Input::new(&self.pipeline_query_input).w(px(220.))))
                .when(visible.is_empty(), |q| q.child(Label::new("暂无部署记录").text_xs().text_color(super::ui_style::muted_c())))
                .children(history_rows))
            .into_any_element()
    }
}

fn tinted_hex(hex: u32, alpha: f32) -> gpui_kit::Hsla {
    let mut c = color(hex);
    c.a = alpha;
    c
}
