//! CI/CD 页：严格按原版 `CiCdConfig.vue` / `DeployPanel.vue` / `CicdConfigWizard.vue` 整改（0.11.3）。
//! 进入即加载隔离库配置/分组/流水线；向导全字段+deploy_modules 真实落库；标准下拉/单选卡片，禁止自造控件。

use super::bridge::CoreBridge;
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::cicd_state::{
    ConfigItem, LogLine, PipelineRow, PipelineState, StatusFilter, StepLog, apply_progress_event,
    filter_pipelines, group_configs, parse_step_logs, stage_color, status_color,
    status_icon, status_label, normalize_branch_options, short_branch_name,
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
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::{Scrollbar, ScrollableElement}, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, AppContext, Context, ElementId, IntoElement, Render, Window, div, px, relative};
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

    deploy_states: std::collections::HashMap<String, PipelineState>,
    realtime_scroll: gpui_kit::ScrollHandle,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<Value>>,
    preflight_results: Vec<(String, bool, String)>,
    preflight_running: bool,
    expanded_log: Option<String>,
    step_logs: std::collections::HashMap<String, Vec<StepLog>>,
    loaded_log_content: std::collections::HashMap<String, String>,
    loading_log_ids: std::collections::HashSet<String>,
    rolling_back_id: Option<String>,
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
    d_deploy_env: Dropdown,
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
            let mut stmt = conn.prepare("SELECT id, name, host, COALESCE(port, 22), groupId FROM servers").map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |r| Ok(ServerOption {
                id: r.get::<_, String>(0)?, name: r.get::<_, String>(1)?,
                host: r.get::<_, String>(2).unwrap_or_default(),
                port: r.get::<_, i64>(3).unwrap_or(22),
                group: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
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
            deploy_states: std::collections::HashMap::new(), realtime_scroll: gpui_kit::ScrollHandle::new(),
            event_rx: None, preflight_results: Vec::new(), preflight_running: false,
            expanded_log: None, step_logs: std::collections::HashMap::new(),
            loaded_log_content: std::collections::HashMap::new(), loading_log_ids: std::collections::HashSet::new(),
            rolling_back_id: None, confirm_action: None, event_gen: 0,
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
            d_deploy_env: Dropdown::new(vec!["默认（全局配置）".into()], Some(0), window, cx),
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
            let mut stmt = conn.prepare("SELECT id, name, host, COALESCE(port, 22), groupId FROM servers").map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |r| Ok(ServerOption {
                id: r.get::<_, String>(0)?, name: r.get::<_, String>(1)?,
                host: r.get::<_, String>(2).unwrap_or_default(),
                port: r.get::<_, i64>(3).unwrap_or(22),
                group: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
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
        self.selected_branch = short_branch_name(&self.selected_branch);
        let mut db_opts: Vec<String> = normalize_branch_options(&self.deploy_branches)
            .into_iter().map(|b| short_branch_name(&b)).collect();
        db_opts.dedup();
        if !db_opts.contains(&self.selected_branch) { db_opts.insert(0, self.selected_branch.clone()); }
        let db_sel = db_opts.iter().position(|b| *b == self.selected_branch);
        self.d_deploy_branch = Dropdown::new(db_opts, db_sel, window, cx);
        on_select_confirm(&self.d_deploy_branch.state, cx, |view, sel, cx| {
            if let Some(val) = sel { view.selected_branch = short_branch_name(&val); cx.notify(); }
        });
        let mut env_opts = vec!["默认（全局配置）".to_string()];
        if let Some(cfg) = self.selected_item() { env_opts.extend(cfg.environments.clone()); }
        let env_sel = if self.selected_env.is_empty() { Some(0) } else { env_opts.iter().position(|e| *e == self.selected_env) };
        self.d_deploy_env = Dropdown::new(env_opts, env_sel, window, cx);
        on_select_confirm(&self.d_deploy_env.state, cx, |view, sel, cx| {
            if let Some(val) = sel {
                view.selected_env = if val.starts_with("默认") { String::new() } else { val };
                cx.notify();
            }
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
                    let raw: Vec<String> = list.iter()
                        .filter_map(|b| b.get("name").or_else(|| b.get("branch")).and_then(|x| x.as_str()).map(str::to_string))
                        .collect();
                    let names = normalize_branch_options(&raw);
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
    fn enrich_logs(&self, logs: &Value) -> Vec<PipelineRow> {
        let cfg_map: std::collections::HashMap<String, ConfigItem> = self.configs.iter().map(|c| (c.id.clone(), c.clone())).collect();
        logs.as_array().map(|arr| arr.iter().map(|v| {
            let mut row = PipelineRow::from_value(v);
            if let Some(c) = cfg_map.get(&row.config_id) {
                if row.config_name.is_empty() { row.config_name = c.name.clone(); }
                row.config_group_name = c.group_name.clone();
                if row.deploy_branch.is_empty() { row.deploy_branch = c.branch.clone(); }
                row.project_name = self.repos.iter().find(|r| r.id == c.git_repo_id).map(|r| r.name.clone()).unwrap_or_default();
            }
            row
        }).collect()).unwrap_or_default()
    }

    fn load_config_logs(&mut self, config_id: String, cx: &mut Context<Self>) {
        let cid_cb = config_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_cicd::get_deploy_logs_core(&core, config_id, Some(50)).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                if this.selected_config.as_deref() == Some(cid_cb.as_str()) {
                    if let Ok(v) = res {
                        let rows = this.enrich_logs(&v);
                        this.pipelines = rows;
                    }
                }
                cx.notify();
            });
        });
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let selected_hint = self.selected_config.clone();
        bridge.request(cx, move |core| async move {
            let cfgs = supertool_core::commands_cicd::get_cicd_configs_core(&core).await?;
            let cfg_items: Vec<ConfigItem> = cfgs.as_array().map(|a| a.iter().map(ConfigItem::from_value).collect()).unwrap_or_default();
            let chosen = selected_hint.or_else(|| cfg_items.iter().max_by(|a, b| a.last_deployed_at.cmp(&b.last_deployed_at)).map(|c| c.id.clone()));
            let logs = match chosen.clone() {
                Some(id) => supertool_core::commands_cicd::get_deploy_logs_core(&core, id, Some(50)).await.unwrap_or_else(|_| json!([])),
                None => json!([]),
            };
            Ok((cfgs, logs, chosen))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.loading = false;
                match res {
                    Ok((cfgs, logs, chosen)) => {
                        this.configs = cfgs.as_array().map(|a| a.iter().map(ConfigItem::from_value).collect()).unwrap_or_default();
                        if this.selected_config.is_none() {
                            this.selected_config = chosen.clone();
                            if let Some(c) = this.selected_config.as_ref().and_then(|id| this.configs.iter().find(|c| &c.id == id)) {
                                this.selected_branch = c.branch.clone();
                            }
                        }
                        let rows = this.enrich_logs(&logs);
                        this.pipelines = rows;
                        this.needs_dropdown_sync = true;
                        if let Some(id) = this.selected_config.clone() {
                            this.load_deploy_branches(&id, cx);
                        }
                        this.status = format!("部署配置 {} 个 · 部署记录 {} 条", this.configs.len(), this.pipelines.len());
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
        self.preflight_results.clear();
        self.status.clear();
        self.rolling_back_id = None;
        self.realtime_scroll = gpui_kit::ScrollHandle::new();
        self.needs_dropdown_sync = true;
        let Some(cfg) = self.configs.iter().find(|c| c.id == id).cloned() else { cx.notify(); return };
        self.selected_branch = short_branch_name(&cfg.branch);
        self.load_deploy_branches(&id, cx);
        self.load_config_logs(id, cx);
        cx.notify();
    }

    fn selected_item(&self) -> Option<ConfigItem> {
        let id = self.selected_config.as_ref()?;
        self.configs.iter().find(|c| &c.id == id).cloned()
    }

    fn selected_state(&self) -> Option<&PipelineState> {
        self.selected_config.as_ref().and_then(|id| self.deploy_states.get(id))
    }

    fn server_info_text(&self, cfg: &ConfigItem) -> String {
        let parsed: Result<Vec<Value>, _> = serde_json::from_str(&cfg.servers_json);
        let Ok(arr) = parsed else { return "未配置".into(); };
        let names: Vec<String> = arr.iter().filter_map(|v| {
            let sid = v.get("serverId").and_then(Value::as_str)?;
            if let Some(s) = self.servers.iter().find(|s| s.id == sid) {
                let group_tag = if s.group.is_empty() { String::new() } else {
                    self.server_group_names.get(&s.group).map(|g| format!(" [{}]", g.rsplit(" → ").next().unwrap_or(g))).unwrap_or_default()
                };
                Some(format!("{}{} ({}:{})", s.name, group_tag, s.host, s.port))
            } else {
                v.get("label").and_then(Value::as_str).map(str::to_string).or_else(|| Some(sid.to_string()))
            }
        }).collect();
        if names.is_empty() { "未配置".into() } else { names.join(", ") }
    }

    fn build_tool_name(tool: &str) -> &'static str {
        match tool {
            "maven" => "Maven",
            "npm" => "npm",
            "pnpm" => "pnpm",
            "yarn" => "Yarn",
            "gradle" => "Gradle",
            _ => "未设置",
        }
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
                        let cid = ev.get("configId").and_then(Value::as_str).map(str::to_string)
                            .unwrap_or_else(|| this.selected_config.clone().unwrap_or_default());
                        if cid.is_empty() { return; }
                        match kind.as_str() {
                            "progress" => {
                                let follow = {
                                    let h = &this.realtime_scroll;
                                    let max_off = h.max_offset().y;
                                    max_off <= px(0.) || (-h.offset().y) >= (max_off - px(8.))
                                };
                                let st = this.deploy_states.entry(cid.clone()).or_default();
                                st.running = true;
                                if let Some(fields) = ev.get("fields") { apply_progress_event(st, fields, 500); }
                                if let Some(lid) = ev.get("deployLogId").and_then(Value::as_str) {
                                    if !lid.is_empty() { st.deploy_log_id = lid.to_string(); }
                                }
                                if this.selected_config.as_deref() == Some(cid.as_str()) && follow {
                                    this.realtime_scroll.scroll_to_bottom();
                                }
                            }
                            "log_id" => {
                                let st = this.deploy_states.entry(cid.clone()).or_default();
                                st.running = true;
                                if let Some(lid) = ev.get("deployLogId").and_then(Value::as_str) {
                                    if !lid.is_empty() { st.deploy_log_id = lid.to_string(); }
                                }
                            }
                            "notification" => {
                                let data = ev.get("data").cloned().unwrap_or_else(|| ev.clone());
                                let success = data.get("success").and_then(Value::as_bool).unwrap_or(false);
                                let cancelled = data.get("cancelled").and_then(Value::as_bool).unwrap_or(false);
                                let error = data.get("error").and_then(Value::as_str).unwrap_or("").to_string();
                                let st = this.deploy_states.entry(cid.clone()).or_default();
                                st.running = false;
                                st.queued = false;
                                if let Some(lid) = ev.get("deployLogId").and_then(Value::as_str) {
                                    if !lid.is_empty() && lid != "null" { st.deploy_log_id = lid.to_string(); }
                                }
                                if cancelled {
                                    st.current_step = "⏹️ 部署已取消".into();
                                    this.status = "部署已取消".into();
                                } else if success {
                                    st.progress = 100;
                                    st.current_step = "部署成功！".into();
                                    st.push_line(LogLine {
                                        time: chrono::Local::now().format("%H:%M:%S").to_string(),
                                        stage: "deploy".into(), message: "✅ 部署成功完成".into(), error: false,
                                    }, 500);
                                    this.status = "部署完成 ✓".into();
                                } else {
                                    let msg = if error.is_empty() { "未知错误".to_string() } else { error };
                                    st.push_line(LogLine {
                                        time: chrono::Local::now().format("%H:%M:%S").to_string(),
                                        stage: "error".into(), message: format!("❌ 部署失败: {}", msg), error: true,
                                    }, 500);
                                    st.current_step = format!("部署失败: {}", msg);
                                    this.status = format!("部署失败: {}", msg);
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

    fn run_preflight_inner(&mut self, config_id: String, deploy_if_pass: bool, cx: &mut Context<Self>) {
        if self.preflight_running { return; }
        self.preflight_running = true;
        self.preflight_results.clear();
        self.status = "正在执行部署预检…".into();
        cx.notify();
        let cid_cb = config_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            preflight_checks_core(&core, config_id.clone()).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.preflight_running = false;
                let results = match res {
                    Ok(r) => r,
                    Err(e) => vec![("预检执行".to_string(), false, e)],
                };
                let passed = results.iter().all(|r| r.1);
                let failed_count = results.iter().filter(|r| !r.1).count();
                this.preflight_results = results;
                if deploy_if_pass {
                    if passed {
                        this.trigger_deploy_now(cid_cb.clone(), cx);
                    } else {
                        this.confirm_action = Some(("preflight".into(), cid_cb.clone()));
                        this.status = format!("部署预检未通过（{} 项失败），请确认是否继续部署", failed_count);
                        cx.notify();
                    }
                } else {
                    this.status = if passed { "部署预检全部通过 ✅".into() } else { format!("部署预检未通过（{} 项失败）", failed_count) };
                    cx.notify();
                }
            });
        });
    }

    pub fn run_preflight(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.selected_item() else {
            self.status = "请先选择配置".into();
            cx.notify();
            return;
        };
        self.run_preflight_inner(cfg.id, false, cx);
    }

    /// 点击「开始部署 / 审核部署 / 部署中...」入口。
    pub fn start_deploy_click(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.selected_item() else {
            self.status = "请先选择配置".into();
            cx.notify();
            return;
        };
        if self.deploy_states.get(&cfg.id).map(|s| s.running).unwrap_or(false) { return; }
        if cfg.requires_approval {
            self.confirm_action = Some(("approve".into(), cfg.id.clone()));
            cx.notify();
            return;
        }
        self.run_preflight_inner(cfg.id, true, cx);
    }

    pub fn trigger_deploy(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let Some(cfg) = self.selected_item() else { return; };
        self.confirm_action = None;
        if confirmed || !cfg.requires_approval {
            if confirmed { self.run_preflight_inner(cfg.id, true, cx); }
            else { self.start_deploy_click(cx); }
        } else {
            self.start_deploy_click(cx);
        }
    }

    fn trigger_deploy_now(&mut self, config_id: String, cx: &mut Context<Self>) {
        let Some(cfg) = self.configs.iter().find(|c| c.id == config_id).cloned() else { return; };
        if self.deploy_states.get(&config_id).map(|s| s.running).unwrap_or(false) { return; }
        let env = self.selected_env.clone();
        let branch = short_branch_name(&self.selected_branch);
        let current_step = if env.is_empty() { "开始部署...".to_string() } else { format!("开始部署（{}）...", env) };
        let start_msg = if env.is_empty() { "部署任务已启动".to_string() } else { format!("部署任务已启动（环境：{}）", env) };
        let mut st = PipelineState {
            running: true, queued: false, progress: 0, stage: "deploy".into(),
            current_step: current_step.clone(), deploy_log_id: String::new(), logs: Vec::new(),
            started_at: chrono::Utc::now().to_rfc3339(),
            environment: env.clone(), branch: branch.clone(),
        };
        st.push_line(LogLine {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            stage: "deploy".into(), message: start_msg, error: false,
        }, 500);
        self.deploy_states.insert(config_id.clone(), st);
        self.realtime_scroll = gpui_kit::ScrollHandle::new();
        self.realtime_scroll.scroll_to_bottom();
        self.confirm_action = None;
        self.status = format!("部署已提交：{}（事件驱动日志流）", cfg.display_name());
        cx.notify();

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let cid_async = config_id.clone();
        let cid_log = config_id.clone();
        let cid_notif = config_id.clone();
        let cid_err = config_id.clone();
        let branch_opt = if branch.is_empty() { None } else { Some(branch.clone()) };
        let env_opt = if env.is_empty() { None } else { Some(env.clone()) };
        let confirmed = if cfg.requires_approval { Some(true) } else { None };
        self.start_polling_events(rx, cx);
        bridge.request(cx, move |core| async move {
            let tx_prog = tx.clone();
            let tx_log = tx.clone();
            let tx_notif = tx.clone();
            let sink = supertool_core::commands_cicd::DeploySink {
                progress: Some(Arc::new(move |deploy_id: &str, ev_cid: &str, fields: Value| {
                    let cid = if ev_cid.is_empty() { cid_async.clone() } else { ev_cid.to_string() };
                    let _ = tx_prog.send(json!({"kind":"progress","deployLogId":deploy_id,"configId":cid,"fields":fields}));
                })),
                log_id_created: Some(Arc::new(move |deploy_id: &str| {
                    let _ = tx_log.send(json!({"kind":"log_id","deployLogId":deploy_id,"configId":cid_log.clone()}));
                })),
                notification: Some(Arc::new(move |n: Value| {
                    let _ = tx_notif.send(json!({
                        "kind":"notification","configId":cid_notif.clone(),
                        "deployLogId": n.get("deployLogId").cloned().unwrap_or(Value::Null),
                        "data": n
                    }));
                })),
                tray_notify: None,
            };
            supertool_core::commands_cicd::deploy_core(&core, config_id, confirmed, branch_opt, env_opt, sink).await
        }, move |res, app| {
            let failure: Option<String> = match res {
                Err(e) => Some(e),
                Ok(v) => {
                    if v.get("success").and_then(Value::as_bool) == Some(false) {
                        Some(v.get("message").and_then(Value::as_str).unwrap_or("部署启动失败").to_string())
                    } else { None }
                }
            };
            if let Some(e) = failure {
                handle.update(app, |this, cx| {
                    let st = this.deploy_states.entry(cid_err.clone()).or_default();
                    let had_success_banner = st.progress >= 100 || st.current_step.contains("部署成功");
                    if st.running || had_success_banner {
                        st.running = false;
                        st.queued = false;
                        if st.progress >= 100 { st.progress = 0; }
                        st.push_line(LogLine {
                            time: chrono::Local::now().format("%H:%M:%S").to_string(),
                            stage: "error".into(), message: format!("❌ 部署异常: {}", e), error: true,
                        }, 500);
                        st.current_step = format!("部署失败: {}", e);
                    }
                    this.status = format!("部署失败: {}", e);
                    this.reload(cx);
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
                let cid = this.selected_config.clone().unwrap_or_default();
                match res {
                    Ok(_) => {
                        if let Some(st) = this.deploy_states.get_mut(&cid) {
                            st.running = false;
                            st.queued = false;
                            st.current_step = "⏹️ 部署已取消".into();
                            st.push_line(LogLine {
                                time: chrono::Local::now().format("%H:%M:%S").to_string(),
                                stage: "info".into(), message: "⏹️ 部署取消请求已发送".into(), error: false,
                            }, 500);
                        }
                        this.status = "部署取消请求已发送".into();
                        this.reload(cx);
                    }
                    Err(e) => {
                        this.status = format!("取消失败: {}", e);
                        cx.notify();
                    }
                }
            });
        });
    }

    pub fn rollback_deploy(&mut self, config_id: String, log_id: String, cx: &mut Context<Self>) {
        self.confirm_action = None;
        self.rolling_back_id = Some(log_id.clone());
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::commands_cicd::rollback_core(&core, config_id, log_id).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.rolling_back_id = None;
                this.status = match res { Ok(_) => "回滚完成".into(), Err(e) => format!("回滚失败: {}", e) };
                this.reload(cx);
                cx.notify();
            });
        });
    }

    pub fn clear_realtime_logs(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_config.clone() {
            if let Some(st) = self.deploy_states.get_mut(&id) {
                st.logs.clear();
            }
            self.realtime_scroll = gpui_kit::ScrollHandle::new();
        }
        cx.notify();
    }

    fn load_log_content(&mut self, log_id: String, file_path: String, cx: &mut Context<Self>) {
        if file_path.trim().is_empty() || self.loaded_log_content.contains_key(&log_id) || self.loading_log_ids.contains(&log_id) {
            return;
        }
        self.loading_log_ids.insert(log_id.clone());
        let lid_cb = log_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |_core| async move {
            supertool_core::commands_cicd::read_log_file_core(file_path).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.loading_log_ids.remove(&lid_cb);
                match res {
                    Ok(v) if v.get("success").and_then(Value::as_bool).unwrap_or(false) => {
                        let content = v.get("content").and_then(Value::as_str).unwrap_or("").to_string();
                        if this.loaded_log_content.len() >= 3 {
                            if let Some(first) = this.loaded_log_content.keys().next().cloned() {
                                this.loaded_log_content.remove(&first);
                            }
                        }
                        this.loaded_log_content.insert(lid_cb.clone(), content);
                    }
                    Ok(v) => {
                        let msg = v.get("error").and_then(Value::as_str).unwrap_or("未知错误").to_string();
                        this.status = format!("读取日志失败: {}", msg);
                    }
                    Err(e) => { this.status = format!("读取日志失败: {}", e); }
                }
                cx.notify();
            });
        });
    }

    fn toggle_log_details(&mut self, id: String, cx: &mut Context<Self>) {
        self.expanded_log = if self.expanded_log.as_deref() == Some(&id) { None } else { Some(id.clone()) };
        cx.notify();
        if self.expanded_log.is_none() { return; }
        if !id.starts_with("running-") && !self.step_logs.contains_key(&id) {
            let id_cb = id.clone();
            let id_core = id.clone();
            let handle = cx.entity().clone();
            let bridge = self.bridge.clone();
            bridge.request(cx, move |core| async move {
                supertool_core::commands_cicd::get_deploy_step_logs_core(&core, id_core).await
            }, move |res, app| {
                handle.update(app, |this, cx| {
                    if let Ok(v) = res { this.step_logs.insert(id_cb.clone(), parse_step_logs(&v)); }
                    cx.notify();
                });
            });
        }
        if let Some(p) = self.pipelines.iter().find(|p| p.id == id).cloned() {
            if !p.log_file_path.trim().is_empty() {
                self.load_log_content(id, p.log_file_path, cx);
            }
        }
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
        let active_cfg = self.selected_item();
        let sidebar_collapsed = self.sidebar_collapsed;

        let top_tabs = h_flex().id("cicd-top-tabs").gap_1().items_center().px_2()
            .bg(super::ui_style::page_bg())
            .border_b_1().border_color(super::ui_style::border_c())
            .child({
                let h = this.clone();
                h_flex().gap_2().items_center().px(px(16.)).py(px(8.)).id("cicd-tab-deploy")
                    .border_b_2().border_color(if tab == CiCdTab::Deploy { super::ui_style::primary_c() } else { super::ui_style::border_c() })
                    .child(tabler_icon("rocket", 15.))
                    .child(Label::new("一键部署").text_sm().text_color(if tab == CiCdTab::Deploy { super::ui_style::primary_c() } else { super::ui_style::muted_c() }))
                    .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| { v.ensure_loaded(cx); v.tab = CiCdTab::Deploy; cx.notify(); }); })
            })
            .child({
                let h = this.clone();
                h_flex().gap_2().items_center().px(px(16.)).py(px(8.)).id("cicd-tab-config")
                    .border_b_2().border_color(if tab == CiCdTab::Config { super::ui_style::primary_c() } else { super::ui_style::border_c() })
                    .child(tabler_icon("settings", 15.))
                    .child(Label::new("部署配置").text_sm().text_color(if tab == CiCdTab::Config { super::ui_style::primary_c() } else { super::ui_style::muted_c() }))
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
                                .child(Label::new(c.display_name().to_string()).text_xs().text_color(if selected { super::ui_style::primary_c() } else { super::ui_style::text_c() }).flex_1().overflow_hidden())
                                .child(div().px(px(5.)).py(px(1.)).rounded(px(3.)).bg(if selected { tinted(0x5fc8f5, 0.18) } else { tinted(0x8b99ad, 0.12) })
                                    .child(Label::new(if c.branch.is_empty() { "main".to_string() } else { c.branch.clone() }).text_size(px(10.)).text_color(if selected { super::ui_style::primary_c() } else { super::ui_style::muted_c() })))
                                .child(Label::new(format!("· {}台", c.server_count)).text_size(px(11.)).text_color(super::ui_style::muted_c()))
                                .when(!c.last_deployed_at.is_empty(), |q| q.child(Label::new("✓").text_xs().text_color(color(0x10b981))))
                                .when(c.requires_approval, |q| q.child(tabler_icon("mfa", 12.)))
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

        let mut deploy_groups: Vec<(String, Vec<ConfigItem>)> = Vec::new();
        let mut sorted_cfgs: Vec<ConfigItem> = self.configs.clone();
        sorted_cfgs.sort_by(|a, b| b.last_deployed_at.cmp(&a.last_deployed_at));
        for c in sorted_cfgs {
            if let Some((_, list)) = deploy_groups.iter_mut().find(|(g, _)| *g == c.group_name) {
                list.push(c);
            } else {
                deploy_groups.push((c.group_name.clone(), vec![c]));
            }
        }
        let deploy_tree = deploy_groups.iter().enumerate().map(|(gi, (gname, items))| {
            let collapsed = self.collapsed_groups.contains(gname);
            let gkey = gname.clone();
            let mut node = v_flex().id(ElementId::Name(format!("cicd-dp-group-{}", gi).into())).gap_0p5()
                .child(h_flex().id(ElementId::Name(format!("cicd-dp-group-head-{}", gi).into()))
                    .gap_1().items_center().px(px(10.)).py(px(8.)).rounded(px(4.)).bg(tinted(0x8b99ad, 0.08))
                    .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                    .child(Label::new(gname.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                    .child(Label::new(items.len().to_string()).text_xs().text_color(super::ui_style::muted_c()))
                    .on_click(cx.listener(move |v, _, _, cx| { let g = gkey.clone(); v.toggle_group_tree(g, cx); })));
            if !collapsed {
                for c in items {
                    let cid = c.id.clone();
                    let selected = self.selected_config.as_deref() == Some(c.id.as_str());
                    let bg = if selected { tinted_hex(0x5fc8f5, 0.12) } else { tinted(0x000000, 0.0) };
                    let name_c = if selected { super::ui_style::primary_c() } else { super::ui_style::text_c() };
                    node = node.child(
                        h_flex().id(ElementId::Name(format!("cicd-dp-cfg-{}-{}", gi, c.id).into()))
                            .gap_2().items_center().px(px(10.)).pl(px(28.)).py(px(6.)).rounded(px(4.)).bg(bg)
                            .child(Label::new(c.display_name().to_string()).text_xs().text_color(name_c).flex_1().overflow_hidden())
                            .child(div().px(px(5.)).py(px(1.)).rounded(px(3.)).bg(tinted(0x8b99ad, 0.14))
                                .child(Label::new(if c.branch.is_empty() { "main".to_string() } else { c.branch.clone() }).text_size(px(10.)).text_color(super::ui_style::muted_c())))
                            .child(Label::new(format!("· {}台", c.server_count)).text_size(px(11.)).text_color(super::ui_style::muted_c()))
                            .when(!c.last_deployed_at.is_empty(), |q| q.child(Label::new("✓").text_xs().text_color(ci_tone(0x10b981))))
                            .when(c.requires_approval, |q| q.child(tabler_icon("mfa", 12.)))
                            .on_click(cx.listener(move |v, _, _, cx| v.select_config(cid.clone(), cx))),
                    );
                }
            }
            node
        }).collect::<Vec<_>>();

        let root = v_flex().size_full().min_h_0().relative().bg(super::ui_style::page_bg())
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
                        h_flex().id("cicd-deploy-main").gap_4().flex_1().min_h_0().h_full().items_stretch()
                            .child({
                                let selected_running = self.selected_config.as_ref()
                                    .and_then(|id| self.deploy_states.get(id))
                                    .map(|s| s.running).unwrap_or(false);
                                let can_preflight = !selected_running && !self.preflight_running && active_cfg.is_some();
                                let can_start = !selected_running && active_cfg.is_some();
                                let preflight_label = if self.preflight_running { "预检中..." } else { "部署预检" };
                                let start_label = if selected_running { "部署中..." }
                                    else if active_cfg.as_ref().map(|c| c.requires_approval).unwrap_or(false) { "审核部署" }
                                    else { "开始部署" };
                                let mut pf_btn = secondary_btn("cicd-preflight").label(preflight_label).flex_1();
                                if !can_preflight { pf_btn = pf_btn.bg(tinted(0x8b99ad, 0.10)).text_color(super::ui_style::muted_c()); }
                                let mut go_btn = if active_cfg.as_ref().map(|c| c.requires_approval).unwrap_or(false) {
                                    primary_btn("cicd-trigger").label(start_label).flex_1()
                                        .bg(ci_tone(0xf59e0b)).text_color(color(0xffffff))
                                } else {
                                    primary_btn("cicd-trigger").label(start_label).flex_1()
                                };
                                if !can_start { go_btn = go_btn.bg(tinted(0x8b99ad, 0.16)).text_color(super::ui_style::muted_c()); }
                                let left = v_flex().id("cicd-dp-left").w(px(340.)).h_full().min_h_0().gap_3()
                                    .child(card("cicd-dp-config-tree").flex_1().min_h_0().flex().flex_col().gap_2()
                                        .child(Label::new("选择部署配置").text_sm().text_color(super::ui_style::text_c()))
                                        .when(deploy_groups.is_empty(), |q| q.child(
                                            div().id("cicd-dp-empty").py_6().flex().flex_col().items_center().gap_2()
                                                .child(Label::new(if self.loading { "加载中…" } else { "请先在 CI/CD 配置页面创建部署配置" }).text_xs().text_color(super::ui_style::muted_c()))
                                                .child(secondary_btn("cicd-dp-goto-cfg").xsmall().label("前往配置页面")
                                                    .on_click(cx.listener(|v, _, _, cx| { v.tab = CiCdTab::Config; cx.notify(); }))),
                                        ))
                                        .child(div().id("cicd-dp-tree-scroll").flex_1().min_h_0().overflow_y_scrollbar()
                                            .border_1().border_color(super::ui_style::border_c()).rounded(px(6.))
                                            .bg(super::ui_style::surface_alt_c())
                                            .children(deploy_tree)));
                                let left = if active_cfg.is_some() {
                                    left.child(
                                        card("cicd-dp-actions").flex_shrink_0().flex().gap_2()
                                            .child(pf_btn.on_click(cx.listener(|v, _, _, cx| {
                                                let running = v.selected_config.as_ref().and_then(|id| v.deploy_states.get(id)).map(|s| s.running).unwrap_or(false);
                                                if !running && !v.preflight_running && v.selected_config.is_some() { v.run_preflight(cx); }
                                            })))
                                            .child(go_btn.on_click(cx.listener(|v, _, _, cx| {
                                                let running = v.selected_config.as_ref().and_then(|id| v.deploy_states.get(id)).map(|s| s.running).unwrap_or(false);
                                                if !running { v.start_deploy_click(cx); }
                                            }))),
                                    )
                                } else { left };
                                left.into_any_element()
                            })
                            .child(self.render_deploy_right(cx)),
                    ),
            ))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()).px_3().pb_2());

        let mut root_el = root;
        if let Some((action, id)) = self.confirm_action.clone() {
            // 回滚动作传的是部署日志 id，必须先经日志找到 configId 再判断 requiresApproval；
            // 其余动作（approve/cancel/preflight/retry）的 id 才是配置 id。
            let rollback_log = if action == "rollback" { self.pipelines.iter().find(|p| p.id == id).cloned() } else { None };
            let rollback_cfg_id = rollback_log.as_ref().map(|p| p.config_id.clone())
                .filter(|c| !c.is_empty())
                .or_else(|| self.selected_config.clone());
            let cfg_opt = if action == "rollback" {
                rollback_cfg_id.as_deref().and_then(|cid| self.configs.iter().find(|c| c.id == cid))
            } else {
                self.configs.iter().find(|c| c.id == id)
            };
            let cfg_name = cfg_opt.map(|c| c.display_name().to_string()).unwrap_or_else(|| {
                if action == "rollback" {
                    rollback_log.as_ref().map(|p| p.config_name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone())
                } else { id.clone() }
            });
            let requires_approval = cfg_opt.map(|c| c.requires_approval).unwrap_or(false);
            let rollback_approval = action == "rollback" && requires_approval;
            let (title, subtitle, body_text, confirm_label): (String, Option<&str>, String, &str) = match action.as_str() {
                "approve" => ("审核确认".into(), Some("此配置已开启部署审核"),
                    format!("配置「{}」开启了审核模式。\n请确认你已准备好部署，是否继续？", cfg_name), "确认部署"),
                "preflight" => ("预检未通过".into(), None,
                    format!("配置「{}」的部署预检未通过，是否继续部署？", cfg_name), "继续部署"),
                "cancel" => ("确认取消部署".into(), None, "确定要取消当前部署吗？".into(), "确认取消"),
                "retry" => ("确认重新部署".into(), None, format!("确认重新部署配置「{}」？", cfg_name), "确认部署"),
                "rollback" => {
                    let ts = rollback_log.as_ref().map(|p| format_local_datetime(&p.created_at)).unwrap_or_default();
                    if requires_approval {
                        ("审核确认".into(), Some("此配置已开启部署审核"),
                         format!("配置「{}」已开启部署审核。\n\n请确认你要回滚到 {} 的版本，是否继续？", cfg_name, ts), "确认回滚")
                    } else {
                        ("确认回滚部署".into(), None,
                         format!("确定要回滚到 {} 的部署版本吗？\n\n此操作将把服务器恢复到该版本。", ts), "确认回滚")
                    }
                }
                _ => {
                    let ts = self.pipelines.iter().find(|p| p.id == id).map(|p| format_local_datetime(&p.created_at)).unwrap_or_default();
                    ("确认回滚部署".into(), None,
                     format!("确定要回滚到 {} 的部署版本吗？\n\n此操作将把服务器恢复到该版本。", ts), "确认回滚")
                }
            };
            let act = action.clone(); let aid = id.clone(); let h = this.clone();
            let warn_color = ci_tone(0xf59e0b);
            let mut header_left = h_flex().gap_2().items_center();
            if action == "approve" || rollback_approval {
                header_left = header_left.child(div().w(px(40.)).h(px(40.)).rounded_full().bg(tinted(0xf59e0b, 0.20))
                    .flex().items_center().justify_center().child(tabler_icon("mfa", 20.)));
            }
            let mut title_block = v_flex().gap_0p5()
                .child(Label::new(title.clone()).text_lg().text_color(warn_color).font_weight(gpui_kit::FontWeight::SEMIBOLD).id("cicd-confirm-title"));
            if let Some(sub) = subtitle {
                title_block = title_block.child(Label::new(sub).text_xs().text_color(super::ui_style::muted_c()));
            }
            header_left = header_left.child(title_block);
            let confirm = super::ui_style::modal_card("cicd-confirm-dialog").w(px(440.))
                .child(super::ui_style::modal_header(
                    header_left,
                    super::ui_style::modal_close_btn("cicd-confirm-x")
                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_action = None; cx.notify(); })),
                ))
                .child(div().px(px(24.)).py(px(18.))
                    .child(Label::new(body_text).text_sm().text_color(super::ui_style::text_c()).whitespace_normal().w_full().id("cicd-confirm-msg")))
                .child(super::ui_style::modal_footer(
                    h_flex().gap(px(8.)).justify_end()
                        .child(secondary_btn("cicd-confirm-no").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_action = None)))
                        .child({
                            let mut cbtn = if matches!(act.as_str(), "approve" | "preflight" | "retry") || rollback_approval {
                                primary_btn("cicd-confirm-yes").label(confirm_label)
                            } else {
                                danger_btn("cicd-confirm-yes").label(confirm_label)
                            };
                            if act == "approve" || act == "preflight" || rollback_approval {
                                cbtn = cbtn.bg(ci_tone(0xf59e0b)).text_color(color(0xffffff));
                            }
                            cbtn.on_click(move |_, _, app| {
                                let _ = h.update(app, |v, cx| {
                                    let (a, i) = (act.clone(), aid.clone());
                                    v.confirm_action = None;
                                    match a.as_str() {
                                        "approve" => { v.run_preflight_inner(i, true, cx); }
                                        "preflight" => { v.trigger_deploy_now(i, cx); }
                                        "cancel" => v.cancel_deploy(i, cx),
                                        "retry" => { v.select_config(i, cx); v.start_deploy_click(cx); }
                                        _ => {
                                            let cid = v.pipelines.iter().find(|p| p.id == i).map(|p| p.config_id.clone())
                                                .filter(|c| !c.is_empty())
                                                .or_else(|| v.selected_config.clone()).unwrap_or_default();
                                            v.rollback_deploy(cid, i, cx);
                                        }
                                    }
                                });
                            })
                        })),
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

    fn render_deploy_right(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let active_cfg = self.selected_item();
        let selected_id = self.selected_config.clone().unwrap_or_default();
        let cur_state = self.deploy_states.get(&selected_id).cloned();

        let detail = active_cfg.as_ref().map(|cfg| {
            let repo_name = self.repos.iter().find(|r| r.id == cfg.git_repo_id).map(|r| r.name.clone()).unwrap_or_else(|| "-".into());
            let server_info = self.server_info_text(cfg);
            let tool_name = Self::build_tool_name(&cfg.build_tool);
            let st_running = cur_state.as_ref().map(|s| s.running).unwrap_or(false);
            let st_queued = cur_state.as_ref().map(|s| s.queued).unwrap_or(false);
            let st_progress = cur_state.as_ref().map(|s| s.progress).unwrap_or(0);
            let st_step = cur_state.as_ref().map(|s| s.current_step.clone()).unwrap_or_default();
            let cancel_log_id = cur_state.as_ref().map(|s| s.deploy_log_id.clone()).unwrap_or_default();
            let show_progress = cur_state.as_ref().map(|s| s.running || s.progress > 0).unwrap_or(false);

            let mut head = h_flex().id("cicd-dp-meta").gap_4().items_center().flex_wrap();
            if !cfg.name.is_empty() {
                head = head.child(meta_field("cicd-meta-name", "名称", cfg.display_name()));
            }
            head = head.child(meta_field("cicd-meta-repo", "仓库", &repo_name));
            // 分支下拉（原版 select-xs w-28 + 刷新按钮）
            head = head.child(h_flex().gap_1().items_center()
                .child(Label::new("分支").text_xs().text_color(super::ui_style::muted_c()))
                .child(self.d_deploy_branch.element("cicd-dp-branch-select", 112.))
                .child(secondary_btn("cicd-dp-refresh-branches").xsmall().label("⟳")
                    .on_click(cx.listener(|v, _, _, cx| {
                        if let Some(cid) = v.selected_config.clone() { v.load_deploy_branches(&cid, cx); }
                        cx.notify();
                    }))));
            if !cfg.environments.is_empty() {
                head = head.child(h_flex().gap_1().items_center()
                    .child(Label::new("部署环境").text_xs().text_color(super::ui_style::muted_c()))
                    .child(self.d_deploy_env.element("cicd-dp-env-select", 144.)));
            }
            head = head.child(meta_field("cicd-meta-servers", "服务器", &server_info));
            head = head.child(meta_field("cicd-meta-tool", "构建工具", tool_name));
            if !cfg.deploy_path.is_empty() {
                head = head.child(meta_pill_field("cicd-meta-path", "部署路径", &cfg.deploy_path));
            }
            if !cfg.restart_script.is_empty() && cfg.build_tool == "maven" {
                head = head.child(meta_pill_field("cicd-meta-restart", "重启脚本", &cfg.restart_script));
            }

            let mut body = card("cicd-dp-detail").flex().flex_col().gap_2().child(head);
            if show_progress {
                let mut status_row = h_flex().gap_2().items_center();
                if st_queued {
                    status_row = status_row.child(div().px(px(8.)).py(px(2.)).rounded_full()
                        .border_1().border_color(tinted(0xf59e0b, 0.20)).bg(tinted(0xf59e0b, 0.15))
                        .child(Label::new("◷ 排队中").text_size(px(10.)).text_color(ci_tone(0xf59e0b)).font_weight(gpui_kit::FontWeight::BOLD)));
                } else {
                    let text = format!("{} {}%", if st_step.is_empty() { "准备部署..." } else { &st_step }, st_progress);
                    status_row = status_row.child(Label::new(text).text_xs().text_color(super::ui_style::primary_c()).font_weight(gpui_kit::FontWeight::MEDIUM));
                }
                status_row = status_row.child(div().flex_1());
                if st_running {
                    let cid_for_cancel = cancel_log_id.clone();
                    status_row = status_row.child(danger_btn("cicd-cancel-active").xsmall().label("取消部署")
                        .on_click(cx.listener(move |v, _, _, cx| {
                            if cid_for_cancel.is_empty() {
                                v.status = "部署日志尚未创建，请稍后再取消".into();
                                cx.notify();
                            } else {
                                v.confirm_action = Some(("cancel".into(), cid_for_cancel.clone()));
                                cx.notify();
                            }
                        })));
                }
                body = body.child(div().id("cicd-dp-status-row").border_t_1().border_color(super::ui_style::border_c()).pt_2().child(status_row));
            }
            if !self.preflight_results.is_empty() {
                let mut chips = h_flex().gap_2().items_center().flex_wrap();
                for (i, (name, ok, msg)) in self.preflight_results.iter().enumerate() {
                    let c_hex = if *ok { 0x10b981 } else { 0xf87171 };
                    chips = chips.child(h_flex().id(ElementId::Name(format!("cicd-preflight-{}", i).into()))
                        .gap_1().items_center().px(px(8.)).py(px(2.)).rounded_full()
                        .border_1().border_color(tinted(c_hex, 0.25)).bg(tinted(c_hex, 0.10))
                        .child(Label::new(if *ok { "✓" } else { "✗" }).text_xs().text_color(ci_tone(c_hex)))
                        .child(Label::new(name.clone()).text_xs().text_color(ci_tone(c_hex)).font_weight(gpui_kit::FontWeight::MEDIUM))
                        .child(Label::new(msg.clone()).text_xs().text_color(tinted(c_hex, 0.85)).max_w(px(240.)).overflow_hidden()));
                }
                body = body.child(div().id("cicd-preflight-results").border_t_1().border_color(super::ui_style::border_c()).pt_2()
                    .flex().flex_col().gap_1()
                    .child(Label::new("预检结果").text_xs().text_color(super::ui_style::muted_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD))
                    .child(chips));
            }
            body.into_any_element()
        });

        let realtime_panel = cur_state.as_ref().filter(|s| s.running || !s.logs.is_empty()).map(|st| {
            let rows = realtime_log_rows(&st.logs, st.running, "cicd-rt", false);
            let at_bottom = {
                let h = &self.realtime_scroll;
                let max_off = h.max_offset().y;
                max_off <= px(0.) || (-h.offset().y) >= (max_off - px(8.))
            };
            let body_scroll = div().id("cicd-realtime-scroll").max_h(px(440.)).w_full().overflow_scroll()
                .track_scroll(&self.realtime_scroll)
                .px(px(16.)).py(px(10.))
                .child(v_flex().gap_0p5().children(rows));
            let body = div().relative().w_full().child(body_scroll)
                .child(Scrollbar::vertical(&self.realtime_scroll).viewport_from_layout());
            div().id("cicd-realtime-card").flex().flex_col().overflow_hidden()
                .rounded(px(8.)).border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                .child(h_flex().id("cicd-realtime-head").justify_between().items_center().px(px(16.)).py(px(10.))
                    .bg(super::ui_style::surface_alt_c()).border_b_1().border_color(super::ui_style::border_c())
                    .child(h_flex().gap_2().items_center()
                        .child(tabler_icon("log-aggregator", 14.))
                        .child(Label::new("实时日志").text_sm().text_color(super::ui_style::text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD)))
                    .child(secondary_btn("cicd-rt-clear").xsmall().label("清空")
                        .on_click(cx.listener(|v, _, _, cx| v.clear_realtime_logs(cx)))))
                .child(div().relative().child(body)
                    .when(st.running && !at_bottom, |q| q.child(
                        div().absolute().bottom(px(8.)).right(px(8.))
                            .child(primary_btn("cicd-rt-bottom").xsmall().label("回到底部")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.realtime_scroll.scroll_to_bottom();
                                    cx.notify();
                                }))))))
                .into_any_element()
        });

        // 合并本地运行中的部署状态 + 选中配置的历史记录（对齐原版 combinedLogs）
        let mut entries: Vec<(PipelineRow, Option<Vec<LogLine>>)> = Vec::new();
        if let Some(st) = cur_state.as_ref() {
            if st.running {
                let running_id = if st.deploy_log_id.is_empty() { format!("running-{}", selected_id) } else { st.deploy_log_id.clone() };
                let row = PipelineRow {
                    id: running_id, config_id: selected_id.clone(),
                    config_name: active_cfg.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
                    status: "running".into(), created_at: st.started_at.clone(), triggered_by: "user".into(),
                    deploy_branch: st.branch.clone(), environment: st.environment.clone(),
                    current_step: st.current_step.clone(), progress: st.progress,
                    error_message: String::new(), log_output: String::new(), log_file_path: String::new(),
                    start_time: st.started_at.clone(), end_time: String::new(), artifact_paths: String::new(),
                    config_group_name: active_cfg.as_ref().map(|c| c.group_name.clone()).unwrap_or_default(),
                    project_name: active_cfg.as_ref().and_then(|c| self.repos.iter().find(|r| r.id == c.git_repo_id)).map(|r| r.name.clone()).unwrap_or_default(),
                };
                entries.push((row, Some(st.logs.clone())));
            }
        }
        for p in &self.pipelines {
            if let Some(st) = cur_state.as_ref() {
                if st.running && (p.id == st.deploy_log_id || (p.status == "running" && p.config_id == selected_id)) {
                    continue;
                }
            }
            entries.push((p.clone(), None));
        }
        let entry_count = entries.len();

        let history_rows: Vec<gpui_kit::AnyElement> = entries.into_iter().enumerate().map(|(i, (p, local_rt))| {
            let pid = p.id.clone();
            let is_open = self.expanded_log.as_deref() == Some(p.id.as_str());
            let status_hex = status_color(&p.status);
            let status_c = ci_tone(status_hex);
            let status_icon_char = status_icon(&p.status);
            let is_rolling = self.rolling_back_id.as_deref() == Some(p.id.as_str());
            let mut top_left = h_flex().gap_2().items_center().flex_1().min_w(px(0.)).flex_wrap();
            top_left = top_left.child(Label::new(status_icon_char).text_base().text_color(status_c));
            if !p.config_name.is_empty() {
                top_left = top_left.child(Label::new(p.config_name.clone()).text_sm()
                    .text_color(super::ui_style::primary_c()).font_weight(gpui_kit::FontWeight::BOLD)
                    .max_w(px(240.)).overflow_hidden());
            }
            if !p.config_group_name.is_empty() {
                top_left = top_left.child(div().px(px(6.)).py(px(2.)).rounded(px(3.)).bg(tinted(0x8b99ad, 0.14))
                    .child(Label::new(p.config_group_name.clone()).text_size(px(10.)).text_color(super::ui_style::muted_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD)));
            }
            if !p.project_name.is_empty() {
                top_left = top_left.child(Label::new(format!("({})", p.project_name)).text_xs().text_color(tinted(0x8b99ad, 0.75)));
            }
            top_left = top_left.child(Label::new(format_local_datetime(&p.created_at)).text_xs().text_color(super::ui_style::muted_c()));
            top_left = top_left.child(Label::new(format!("触发: {}", if p.triggered_by.is_empty() { "-" } else { &p.triggered_by }))
                .text_xs().text_color(super::ui_style::muted_c()));
            if !p.deploy_branch.is_empty() {
                top_left = top_left.child(div().flex().gap_1().items_center().px(px(6.)).py(px(2.)).rounded(px(3.)).bg(tinted(0x8b99ad, 0.14))
                    .child(tabler_icon("git", 12.))
                    .child(Label::new(p.deploy_branch.clone()).text_xs().text_color(super::ui_style::muted_c())));
            }
            if !p.environment.is_empty() {
                top_left = top_left.child(div().flex().gap_1().items_center().px(px(6.)).py(px(2.)).rounded(px(3.))
                    .border_1().border_color(tinted(0x5fc8f5, 0.25)).bg(tinted(0x5fc8f5, 0.10))
                    .child(Label::new("▤").text_xs().text_color(super::ui_style::primary_c()))
                    .child(Label::new(p.environment.clone()).text_xs().text_color(super::ui_style::primary_c()).font_weight(gpui_kit::FontWeight::MEDIUM)));
            }

            let mut top = h_flex().gap_2().items_center().flex_wrap().child(top_left);
            if p.status == "success" {
                let id_for_rb = p.id.clone();
                let rolling = is_rolling;
                let mut rb_label = "↻ 回滚";
                if rolling { rb_label = "◷ 回滚中"; }
                let mut btn = secondary_btn(ElementId::Name(format!("cicd-rollback-{}", i).into())).xsmall().label(rb_label);
                if !rolling { btn = btn.bg(ci_tone(0x5fc8f5)).text_color(color(0xffffff)); }
                top = top.child(btn.on_click(cx.listener(move |v, _, _, cx| {
                    if v.rolling_back_id.is_some() { return; }
                    v.confirm_action = Some(("rollback".into(), id_for_rb.clone()));
                    cx.notify();
                })));
            }
            if p.status == "running" && !p.id.starts_with("running-") {
                let id_for_cancel = p.id.clone();
                top = top.child(danger_btn(ElementId::Name(format!("cicd-cancel-hist-{}", i).into())).xsmall().label("■ 取消")
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.confirm_action = Some(("cancel".into(), id_for_cancel.clone()));
                        cx.notify();
                    })));
            }

            let mut row = v_flex().id(ElementId::Name(format!("cicd-history-row-{}", i).into()))
                .gap_2().p_3().rounded(px(8.)).bg(super::ui_style::surface_alt_c())
                .border_l_4().border_color(status_c)
                .child(top);

            if p.status == "failed" {
                let err_msg = if p.error_message.is_empty() { "未知错误".to_string() } else { p.error_message.clone() };
                row = row.child(div().id(ElementId::Name(format!("cicd-history-error-{}", i).into()))
                    .p_2().rounded(px(4.)).bg(tinted(0xf87171, 0.10))
                    .child(Label::new(err_msg).text_sm().text_color(super::ui_style::error_c()).font_weight(gpui_kit::FontWeight::MEDIUM).whitespace_normal().w_full()));
            }
            if p.status == "running" {
                let step = if p.current_step.is_empty() { "部署中...".to_string() } else { p.current_step.clone() };
                let frac = (p.progress.clamp(0, 100) as f32) / 100.0;
                row = row.child(div().id(ElementId::Name(format!("cicd-history-progress-{}", i).into()))
                    .p_2().rounded(px(4.)).bg(tinted(0x5fc8f5, 0.10)).flex().flex_col().gap_2()
                    .child(h_flex().justify_between().items_center()
                        .child(Label::new(step).text_sm().text_color(super::ui_style::primary_c()).font_weight(gpui_kit::FontWeight::MEDIUM))
                        .child(Label::new(format!("{}%", p.progress)).text_xs().text_color(super::ui_style::primary_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD)))
                    .child(div().h(px(6.)).w_full().rounded_full().bg(tinted(0x8b99ad, 0.18))
                        .child(div().h_full().w(relative(frac)).rounded_full().bg(super::ui_style::primary_c()))));
            }
            if p.status == "cancelled" {
                row = row.child(div().id(ElementId::Name(format!("cicd-history-cancel-{}", i).into()))
                    .p_2().rounded(px(4.)).bg(tinted(0x8b99ad, 0.10))
                    .child(Label::new("部署已取消").text_sm().text_color(super::ui_style::muted_c()).italic()));
            }

            if is_open {
                let steps = self.step_logs.get(&p.id).cloned().unwrap_or_default();
                let rt_logs: Option<Vec<LogLine>> = if p.status == "running" {
                    local_rt.clone().or_else(|| {
                        cur_state.as_ref().filter(|s| s.running && selected_id == p.config_id).map(|s| s.logs.clone())
                    })
                } else { None };
                let mut detail_inner = v_flex().id(ElementId::Name(format!("cicd-history-detail-{}", i).into()))
                    .p_2().rounded(px(4.)).bg(tinted(0x8b99ad, 0.10)).flex().flex_col().gap_2();
                if !steps.is_empty() {
                    for (si, step) in steps.iter().enumerate() {
                        let step_hex = match step.status.as_str() {
                            "success" => 0x10b981, "failed" => 0xf87171, "running" => 0x5fc8f5, _ => 0x94a3b8,
                        };
                        let step_c = ci_tone(step_hex);
                        let step_icon = match step.status.as_str() {
                            "success" => "✓", "failed" => "✗", "running" => "◷", _ => "⏸",
                        };
                        let mut sc = v_flex().id(ElementId::Name(format!("cicd-step-{}-{}", i, si).into()))
                            .gap_1().p_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                            .border_l_4().border_color(step_c)
                            .child(h_flex().justify_between().items_center().gap_2()
                                .child(Label::new(step.stage.clone()).text_xs().text_color(super::ui_style::text_c())
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD).min_w(px(120.)))
                                .child(div().px(px(8.)).py(px(2.)).rounded_full().bg(tinted(step_hex, 0.15))
                                    .child(h_flex().gap_1().items_center()
                                        .child(Label::new(step_icon).text_size(px(11.)).text_color(step_c))
                                        .child(Label::new(if step.status.is_empty() { "-".to_string() } else { step.status.clone() })
                                            .text_size(px(10.)).text_color(step_c).font_weight(gpui_kit::FontWeight::SEMIBOLD)))));
                        if !step.timestamp.is_empty() {
                            sc = sc.child(Label::new(format_local_datetime(&step.timestamp)).text_size(px(11.)).text_color(super::ui_style::muted_c()));
                        }
                        if !step.message.is_empty() {
                            sc = sc.child(div().p_2().rounded(px(4.)).bg(super::ui_style::page_bg())
                                .max_h(px(260.)).overflow_y_scrollbar()
                                .child(Label::new(step.message.clone()).text_xs().text_color(super::ui_style::text_c()).whitespace_normal().w_full()));
                        }
                        detail_inner = detail_inner.child(sc);
                    }
                } else if p.status == "running" && rt_logs.is_some() {
                    let logs = rt_logs.clone().unwrap_or_default();
                    let prefix = format!("cicd-detail-rt-{}", i);
                    let rows = realtime_log_rows(&logs, false, &prefix, true);
                    detail_inner = detail_inner.child(v_flex().gap_1()
                        .child(h_flex().justify_between().items_center().px(px(10.)).py(px(6.)).rounded(px(4.))
                            .bg(super::ui_style::card_bg())
                            .child(h_flex().gap_2().items_center()
                                .child(tabler_icon("log-aggregator", 14.))
                                .child(Label::new("实时日志").text_sm().text_color(super::ui_style::text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD)))
                            .child(Label::new(format!("{} 行", logs.len())).text_xs().text_color(super::ui_style::muted_c())))
                        .child(div().p_2().rounded(px(4.)).bg(color(0x1e1e1e)).max_h(px(380.)).overflow_y_scrollbar()
                            .child(v_flex().gap_0p5().children(rows))));
                } else if let Some(content) = self.loaded_log_content.get(&p.id).cloned() {
                    let line_count = content.lines().count();
                    detail_inner = detail_inner.child(log_content_panel("cicd-detail-file", "部署日志", line_count, &content));
                } else if !p.log_output.is_empty() {
                    let line_count = p.log_output.lines().count();
                    detail_inner = detail_inner.child(log_content_panel("cicd-detail-output", "部署日志", line_count, &p.log_output));
                } else if !p.log_file_path.is_empty() {
                    detail_inner = detail_inner.child(h_flex().gap_2().items_center().justify_center().p_4()
                        .child(Label::new("◷").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("读取日志中...").text_sm().text_color(super::ui_style::muted_c())));
                } else {
                    detail_inner = detail_inner.child(h_flex().gap_2().items_center().justify_center().p_4()
                        .child(Label::new("✉").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("暂无日志数据").text_sm().text_color(super::ui_style::muted_c())));
                }
                row = row.child(detail_inner);
            }

            let id_for_toggle = pid.clone();
            row = row.child(h_flex().w_full().justify_start()
                .child(secondary_btn(ElementId::Name(format!("cicd-expand-{}", i).into())).xsmall()
                    .label(if is_open { "收起" } else { "展开详情" })
                    .on_click(cx.listener(move |v, _, _, cx| v.toggle_log_details(id_for_toggle.clone(), cx)))));
            row.into_any_element()
        }).collect();

        let mut history = card("cicd-history").flex().flex_col().gap_3();
        history = history.child(h_flex().justify_between().items_center()
            .child(Label::new("部署历史").text_sm().text_color(super::ui_style::text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD))
            .child(Label::new(format!("{} 条记录", entry_count)).text_xs().text_color(super::ui_style::muted_c())));
        if history_rows.is_empty() {
            history = history.child(div().id("cicd-history-empty").py_4().flex().justify_center()
                .child(Label::new("暂无部署记录").text_sm().text_color(super::ui_style::muted_c())));
        } else {
            history = history.child(v_flex().id("cicd-history-list").gap_2().children(history_rows));
        }

        v_flex().id("cicd-deploy-right").flex_1().min_w(px(0.)).h_full().min_h_0().gap_3().overflow_y_scrollbar()
            .children(detail)
            .children(realtime_panel)
            .child(history)
            .into_any_element()
    }

}

fn ci_tone(hex: u32) -> gpui_kit::Hsla {
    color(super::logs_view::theme_tone_for(super::ui_style::is_light_mode(), hex))
}

fn format_local_datetime(raw: &str) -> String {
    if raw.trim().is_empty() { return "-".into(); }
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y/%m/%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| raw.to_string())
}

fn meta_field(id: &str, key: &str, value: &str) -> gpui_kit::AnyElement {
    h_flex().id(ElementId::Name(id.into())).gap_1().items_center().min_w(px(0.))
        .child(Label::new(key.to_string()).text_xs().text_color(super::ui_style::muted_c()).font_weight(gpui_kit::FontWeight::MEDIUM)
            .id(ElementId::Name(format!("{}-k", id).into())))
        .child(Label::new(value.to_string()).text_sm().text_color(super::ui_style::text_c()).font_weight(gpui_kit::FontWeight::MEDIUM)
            .max_w(px(280.)).overflow_hidden().id(ElementId::Name(format!("{}-v", id).into())))
        .into_any_element()
}

fn meta_pill_field(id: &str, key: &str, value: &str) -> gpui_kit::AnyElement {
    h_flex().id(ElementId::Name(id.into())).gap_1().items_center().min_w(px(0.))
        .child(Label::new(key.to_string()).text_xs().text_color(super::ui_style::muted_c()).font_weight(gpui_kit::FontWeight::MEDIUM)
            .id(ElementId::Name(format!("{}-k", id).into())))
        .child(div().px(px(8.)).py(px(2.)).rounded(px(4.)).bg(tinted(0x8b99ad, 0.14))
            .child(Label::new(value.to_string()).text_xs().text_color(super::ui_style::text_c()).max_w(px(260.)).overflow_hidden()
                .id(ElementId::Name(format!("{}-v", id).into()))))
        .into_any_element()
}

fn realtime_log_rows(logs: &[LogLine], deploying: bool, prefix: &str, dark: bool) -> Vec<gpui_kit::AnyElement> {
    let mut out: Vec<gpui_kit::AnyElement> = Vec::new();
    let time_c = if dark { color(0x8b99ad) } else { super::ui_style::code_muted_c() };
    let default_stage_c = if dark { color(0x8b99ad) } else { super::ui_style::muted_c() };
    for (i, line) in logs.iter().enumerate() {
        let stage_c = if dark { color(0x8b99ad) } else { ci_tone(stage_color(&line.stage)) };
        let msg_c = if dark { color(0xd4d4d4) } else if line.error { super::ui_style::error_c() } else { super::ui_style::text_c() };
        let stage = if line.stage.is_empty() { "info".to_string() } else { line.stage.clone() };
        out.push(h_flex().id(ElementId::Name(format!("{}-row-{}", prefix, i).into()))
            .gap_2().items_start().py(px(1.)).w_full()
            .child(Label::new(line.time.clone()).text_xs().text_color(time_c).w(px(75.)).flex_shrink_0()
                .id(ElementId::Name(format!("{}-time-{}", prefix, i).into())))
            .child(Label::new(format!("[{}]", stage)).text_xs().text_color(if stage_c == default_stage_c { default_stage_c } else { stage_c })
                .w(px(55.)).flex_shrink_0().id(ElementId::Name(format!("{}-stage-{}", prefix, i).into())))
            .child(Label::new(line.message.clone()).text_xs().text_color(msg_c).flex_1().min_w(px(0.)).whitespace_normal()
                .id(ElementId::Name(format!("{}-msg-{}", prefix, i).into())))
            .into_any_element());
    }
    if deploying {
        let now = chrono::Local::now().format("%H:%M:%S").to_string();
        out.push(h_flex().id(ElementId::Name(format!("{}-running-row", prefix).into()))
            .gap_2().items_start().py(px(1.)).w_full()
            .child(Label::new(now).text_xs().text_color(time_c).w(px(75.)).flex_shrink_0()
                .id(ElementId::Name(format!("{}-running-time", prefix).into())))
            .child(Label::new("[deploy]").text_xs().text_color(super::ui_style::primary_c())
                .w(px(55.)).flex_shrink_0().id(ElementId::Name(format!("{}-running-stage", prefix).into())))
            .child(Label::new("⠋ 部署进行中...").text_xs().text_color(super::ui_style::muted_c()).flex_1().min_w(px(0.))
                .id(ElementId::Name(format!("{}-running-msg", prefix).into())))
            .into_any_element());
    }
    out
}

fn log_content_panel(id: &str, title: &str, line_count: usize, content: &str) -> gpui_kit::AnyElement {
    v_flex().id(ElementId::Name(id.into())).gap_1()
        .child(h_flex().justify_between().items_center().px(px(10.)).py(px(6.)).rounded(px(4.)).bg(super::ui_style::card_bg())
            .child(h_flex().gap_2().items_center()
                .child(tabler_icon("log-aggregator", 14.))
                .child(Label::new(title.to_string()).text_sm().text_color(super::ui_style::text_c()).font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .id(ElementId::Name(format!("{}-title", id).into()))))
            .child(Label::new(format!("{} 行", line_count)).text_xs().text_color(super::ui_style::muted_c())
                .id(ElementId::Name(format!("{}-count", id).into()))))
        .child(div().p_2().rounded(px(4.)).bg(color(0x1e1e1e)).max_h(px(400.)).overflow_y_scrollbar()
            .child(Label::new(content.to_string()).text_xs().text_color(color(0xd4d4d4)).whitespace_normal().w_full()
                .id(ElementId::Name(format!("{}-content", id).into()))))
        .into_any_element()
}

static VERSION_PAT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\d+(?:\.\d+)+").unwrap());

fn short_version(raw: &str) -> String {
    VERSION_PAT.find(raw).map(|m| m.as_str().to_string()).unwrap_or_else(|| raw.lines().next().unwrap_or(raw).trim().to_string())
}

fn local_tool_version(program: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(program).args(args).output()
        .map_err(|e| format!("{}: {}", program, e))?;
    let combined = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let first = combined.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
    if out.status.success() {
        Ok(first)
    } else {
        Err(if first.is_empty() { format!("{} 退出码 {:?}", program, out.status.code()) } else { first })
    }
}

fn home_bin(home: &str, bin: &str, default: &str) -> String {
    let h = home.trim();
    if h.is_empty() { default.to_string() } else {
        std::path::Path::new(h).join(bin).to_string_lossy().to_string()
    }
}

async fn preflight_checks_core(core: &supertool_core::logic::CoreService, config_id: String) -> Result<Vec<(String, bool, String)>, String> {
    let cfg = core.db_read(|conn| {
        conn.query_row(
            "SELECT COALESCE(deployPath,''), COALESCE(servers,''), COALESCE(buildTool,''), COALESCE(mavenHome,''), COALESCE(javaHome,''), COALESCE(nodeHome,'') FROM cicd_configs WHERE id = ?1",
            rusqlite::params![config_id],
            |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?,
            )),
        ).map_err(|e| e.to_string())
    })??;
    let (deploy_path, servers_json, build_tool, maven_home, java_home, node_home) = cfg;
    let mut results: Vec<(String, bool, String)> = Vec::new();

    let parsed_servers: Result<Vec<Value>, _> = serde_json::from_str(&servers_json);
    let server_ids: Vec<String> = match &parsed_servers {
        Ok(arr) => arr.iter().filter_map(|s| s.get("serverId").and_then(Value::as_str).map(str::to_string)).filter(|s| !s.is_empty()).collect(),
        Err(_) => Vec::new(),
    };
    if deploy_path.trim().is_empty() {
        results.push(("配置完整性".into(), false, "缺少必要配置: 部署路径".into()));
    } else if servers_json.trim().is_empty() {
        results.push(("配置完整性".into(), false, "未配置服务器".into()));
    } else if parsed_servers.is_err() {
        results.push(("配置完整性".into(), false, "服务器配置格式错误".into()));
    } else if server_ids.is_empty() {
        results.push(("配置完整性".into(), false, "未选择有效服务器".into()));
    } else {
        results.push(("配置完整性".into(), true, "配置完整".into()));
    }

    if let Some(first_sid) = server_ids.first() {
        let meta: Option<(String, String, i64)> = core.db_read(|conn| {
            conn.query_row(
                "SELECT name, host, COALESCE(port, 22) FROM servers WHERE id = ?1",
                rusqlite::params![first_sid],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)),
            ).ok()
        }).ok().flatten();
        match core.ssh_test_connection(json!({"serverId": first_sid})).await {
            Ok(_) => {
                let msg = meta.map(|(_, host, port)| format!("SSH 连接成功 ({}:{})", host, port))
                    .unwrap_or_else(|| "SSH 连接成功".to_string());
                results.push(("SSH 连接".into(), true, msg));
            }
            Err(e) => results.push(("SSH 连接".into(), false, format!("连接失败: {}", e))),
        }
    } else {
        results.push(("SSH 连接".into(), false, "未配置有效服务器".into()));
    }

    let bt = build_tool.to_lowercase();
    let tool_checks = tokio::task::spawn_blocking(move || -> Vec<(String, bool, String)> {
        let mut out = Vec::new();
        if bt == "maven" {
            let mvn = home_bin(&maven_home, "bin/mvn", "mvn");
            match local_tool_version(&mvn, &["-v"]) {
                Ok(v) => out.push(("Maven 可用性".into(), true, format!("Maven 可用 ({})", short_version(&v)))),
                Err(e) => out.push(("Maven 可用性".into(), false, format!("Maven 不可用: {}", e))),
            }
            let java = home_bin(&java_home, "bin/java", "java");
            let label = if java_home.trim().is_empty() { "JDK 可用性".to_string() } else { format!("JDK 路径 ({})", java_home) };
            match local_tool_version(&java, &["-version"]) {
                Ok(v) => out.push((label, true, format!("Java 可用 (v{})", short_version(&v)))),
                Err(e) => out.push((label, false, format!("Java 不可用: {}", e))),
            }
        } else if matches!(bt.as_str(), "npm" | "pnpm" | "yarn") {
            let node = home_bin(&node_home, "bin/node", "node");
            let label = if node_home.trim().is_empty() { "Node.js 可用性".to_string() } else { format!("Node.js 路径 ({})", node_home) };
            match local_tool_version(&node, &["-v"]) {
                Ok(v) => out.push((label, true, format!("Node.js 可用 (v{})", short_version(&v)))),
                Err(e) => out.push((label, false, format!("Node.js 不可用: {}", e))),
            }
        }
        out
    }).await.unwrap_or_else(|e| vec![("工具可用性".into(), false, format!("检查任务失败: {}", e))]);
    results.extend(tool_checks);

    Ok(results)
}

fn tinted_hex(hex: u32, alpha: f32) -> gpui_kit::Hsla {
    let mut c = color(hex);
    c.a = alpha;
    c
}
