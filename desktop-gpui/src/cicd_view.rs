//! W3 CI/CD 流水线页：对齐 DeployPanel.vue（配置树、状态筛选、事件驱动实时日志、预检、触发/取消/回滚）。

use super::bridge::CoreBridge;
use super::cicd_state::{
    ConfigItem, LogLine, PipelineRow, PipelineState, StatusFilter, StepLog, apply_progress_event,
    filter_pipelines, group_configs, parse_step_logs, stage_color, status_color,
    status_icon, status_label,
};
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiCdTab { Deploy, Config }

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

    // 事件驱动实时日志（DeploySink → Tokio mpsc → GPUI foreground，无 200ms 轮询）
    deploy_state: PipelineState,
    event_rx: Option<tokio::sync::mpsc::UnboundedReceiver<Value>>,
    preflight_results: Vec<(String, bool, String)>,
    expanded_log: Option<String>,
    step_logs: std::collections::HashMap<String, Vec<StepLog>>,
    confirm_action: Option<(String, String)>, // (action, id)
    event_gen: u64,
}

impl CiCdView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let config_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索部署配置…"));
        let pipeline_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索构建/部署记录…"));
        cx.subscribe(&config_query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.config_query = this.config_query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        cx.subscribe(&pipeline_query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.pipeline_query = this.pipeline_query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let view = Self {
            bridge, window: window.window_handle(),
            tab: CiCdTab::Deploy, configs: Vec::new(), selected_config: None,
            config_query: String::new(), config_query_input, collapsed_groups: std::collections::HashSet::new(),
            pipelines: Vec::new(), status_filter: StatusFilter::All, pipeline_query: String::new(), pipeline_query_input,
            selected_branch: String::new(), selected_env: String::new(),
            status: "正在加载 CI/CD 配置与流水线…".into(), loading: true,
            deploy_state: PipelineState::default(), event_rx: None, preflight_results: Vec::new(),
            expanded_log: None, step_logs: std::collections::HashMap::new(), confirm_action: None, event_gen: 0,
        };
        view
    }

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
}

impl Render for CiCdView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().clone();
        let status = self.status.clone();
        let tab = self.tab;
        let groups = group_configs(&self.configs, &self.config_query);
        let visible = filter_pipelines(&self.pipelines, self.status_filter, &self.pipeline_query);
        let active_cfg = self.selected_item();

        let root = v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar();

        root
            .child(
                h_flex().id("cicd-header").justify_between().items_center()
                    .child(div().id("cicd-header-text").flex().flex_col().gap_1()
                        .child(Label::new("CI/CD").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("一键部署").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("选择部署配置，快速将项目部署到目标服务器").text_sm().text_color(super::ui_style::muted_c())))
                    .child(h_flex().gap_2()
                        .child(chip_btn("cicd-tab-deploy", "一键部署", tab == CiCdTab::Deploy)
                            .on_click(cx.listener(|v, _, _, cx| { v.tab = CiCdTab::Deploy; cx.notify(); })))
                        .child(chip_btn("cicd-tab-config", "部署配置", tab == CiCdTab::Config)
                            .on_click(cx.listener(|v, _, _, cx| { v.tab = CiCdTab::Config; cx.notify(); })))
                        .child(secondary_btn("cicd-refresh").label("刷新").on_click(cx.listener(|v, _, _, cx| v.reload(cx))))),
            )
            // 部署配置页签：说明完整配置向导由原版承接（不缩水承诺，清晰说明）
            .when(tab == CiCdTab::Config, |p| p.child(
                card("cicd-config-handoff").flex().flex_col().gap_3().py_8().items_center()
                    .child(Label::new("部署配置管理（原版承接）").text_lg().text_color(super::ui_style::text_c()))
                    .child(Label::new("一键部署页已展示当前 {} 个配置的分组树、分支/环境、预检与流水线；新增/编辑完整部署配置（仓库扫描、多环境覆盖、Maven/npm 单体与多模块向导）请使用原版 SuperTool /cicd，避免缩水版误改 core 已验证的部署契约。").text_sm().text_color(super::ui_style::muted_c()))
                    .child(secondary_btn("cicd-config-goto-deploy").label("返回一键部署")
                        .on_click(cx.listener(|v, _, _, cx| { v.tab = CiCdTab::Deploy; cx.notify(); }))),
            ))
            .when(tab == CiCdTab::Deploy, |p| p
                .child(
                    h_flex().id("cicd-main").gap_4().items_start()
                    // 左侧 340px：配置树 + 预检/触发操作
                    .child(
                        v_flex().id("cicd-left").w(px(340.)).gap_3()
                            .child(
                                card("cicd-config-tree").flex().flex_col().gap_2()
                                    .child(Label::new("选择部署配置").text_sm().text_color(super::ui_style::text_c()))
                                    .child(Input::new(&self.config_query_input))
                                    .when(groups.is_empty(), |q| q.child(
                                        div().id("cicd-cfg-empty").py_6().flex().flex_col().items_center().gap_2()
                                            .child(Label::new(if self.loading { "加载中…" } else { "暂无 CI/CD 配置" }).text_xs().text_color(super::ui_style::muted_c()))
                                            .child(secondary_btn("cicd-goto-cfg").xsmall().label("前往配置页面")
                                                .on_click(cx.listener(|v, _, _, cx| { v.tab = CiCdTab::Config; cx.notify(); }))),
                                    ))
                                    .children(groups.iter().map(|(gname, depth, count, items)| {
                                        let collapsed = self.collapsed_groups.contains(gname);
                                        let gname_c = gname.clone();
                                        let mut node = v_flex().id(ElementId::Name(format!("cicd-group-{}", gname).into())).gap_1()
                                            .child(
                                                h_flex().id(ElementId::Name(format!("cicd-group-head-{}", gname).into()))
                                                    .gap_2().items_center().px_2().py_1().rounded(px(4.)).bg(super::ui_style::card_bg())
                                                    .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                                                    .child(Label::new(format!("{} ({})", gname, count)).text_xs().text_color(super::ui_style::text_c()))
                                                    .on_click(cx.listener(move |v, _, _, cx| {
                                                        if collapsed { v.collapsed_groups.remove(&gname_c); } else { v.collapsed_groups.insert(gname_c.clone()); }
                                                        cx.notify();
                                                    })),
                                            );
                                        if !collapsed {
                                            for c in items {
                                                let cid = c.id.clone();
                                                let selected = self.selected_config.as_deref() == Some(c.id.as_str());
                                                let bg = if selected { tinted_hex(0x5fc8f5, 0.16) } else { super::ui_style::card_bg() };
                                                node = node.child(
                                                    h_flex().id(ElementId::Name(format!("cicd-cfg-{}-{}", gname, c.id).into()))
                                                        .gap_2().items_center().px_2().py_1().pl(px(10. + (*depth as f32 * 8.))).rounded(px(4.)).bg(bg)
                                                        .child(Label::new(c.display_name().to_string()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                                        .child(Label::new(c.branch.clone()).text_xs().text_color(super::ui_style::muted_c()))
                                                        .child(Label::new(format!("{}台", c.server_count)).text_xs().text_color(super::ui_style::muted_c()))
                                                        .when(!c.last_deployed_at.is_empty(), |q| q.child(Label::new("✓").text_xs().text_color(color(0x10b981))))
                                                        .when(c.requires_approval, |q| q.child(Label::new("🔒").text_xs()))
                                                        .on_click(cx.listener(move |v, _, _, cx| v.select_config(cid.clone(), cx))),
                                                );
                                            }
                                        }
                                        node
                                    })),
                            )
                            .when_some(active_cfg.clone(), |q, cfg| q.child(
                                card("cicd-actions").flex().gap_2()
                                    .child(secondary_btn("cicd-preflight").label("部署预检")
                                        .on_click(cx.listener(|v, _, _, cx| v.run_preflight(cx))))
                                    .child(primary_btn("cicd-trigger").label(if cfg.requires_approval { "审核部署" } else { "开始部署" })
                                        .on_click(cx.listener(|v, _, _, cx| v.trigger_deploy(false, cx)))),
                            )),
                    )
                    // 右侧：配置详情条 + 实时日志 + 流水线历史
                    .child(
                        v_flex().id("cicd-right").flex_1().gap_3()
                            .when_some(active_cfg.clone(), |q, cfg| q.child(
                                card("cicd-detail-bar").flex().flex_col().gap_2()
                                    .child(h_flex().gap_5().flex_wrap()
                                        .child(Label::new(format!("名称: {}", cfg.display_name())).text_xs().text_color(super::ui_style::text_c()))
                                        .child(Label::new(format!("分支: {}", self.selected_branch)).text_xs().text_color(super::ui_style::text_c()).id("cicd-detail-branch"))
                                        .child(Label::new(format!("服务器: {} 台", cfg.server_count)).text_xs().text_color(super::ui_style::text_c()))
                                        .child(Label::new(format!("构建工具: {}", if cfg.build_tool.is_empty() { "自动" } else { &cfg.build_tool })).text_xs().text_color(super::ui_style::text_c()))
                                        .when(!cfg.deploy_path.is_empty(), |r| r.child(Label::new(format!("部署路径: {}", cfg.deploy_path)).text_xs().text_color(super::ui_style::muted_c())))
                                        .when(cfg.build_tool == "maven" && !cfg.restart_script.is_empty(), |r| r.child(Label::new(format!("重启脚本: {}", cfg.restart_script)).text_xs().text_color(super::ui_style::muted_c()))),
                                    )
                                    .when(!cfg.environments.is_empty(), |r| r.child(
                                        h_flex().gap_1().items_center()
                                            .child(Label::new("部署环境:").text_xs().text_color(super::ui_style::muted_c()))
                                            .child(secondary_btn("cicd-env-default").xsmall().label("默认").when(self.selected_env.is_empty(), |b| b.primary())
                                                .on_click(cx.listener(|v, _, _, cx| { v.selected_env.clear(); cx.notify(); })))
                                            .children(cfg.environments.iter().enumerate().map(|(i, e)| {
                                                let ev = e.clone();
                                                secondary_btn(ElementId::Name(format!("cicd-env-{}", i).into())).xsmall().label(e.clone())
                                                    .when(self.selected_env == *e, |b| b.primary())
                                                    .on_click(cx.listener(move |v, _, _, cx| { v.selected_env = ev.clone(); cx.notify(); }))
                                            })),
                                    ))
                                    .when(self.deploy_state.running || self.deploy_state.progress > 0, |r| r.child(
                                        h_flex().id("cicd-deploy-status").gap_2().items_center()
                                            .child(Label::new(format!("{} {}%", if self.deploy_state.queued { "排队中" } else { &self.deploy_state.current_step }, self.deploy_state.progress))
                                                .text_xs().text_color(color(0x5fc8f5)))
                                            .when(self.deploy_state.running, |s| s.child(danger_btn("cicd-cancel-active").xsmall().label("取消部署")
                                                .on_click(cx.listener(|v, _, _, cx| {
                                                    let did = v.deploy_state.deploy_log_id.clone();
                                                    if !did.is_empty() { v.confirm_action = Some(("cancel".into(), did)); } else { v.deploy_state.running = false; }
                                                    cx.notify();
                                                })))),
                                    ))
                                    .when(!self.preflight_results.is_empty(), |r| r.child(
                                        h_flex().id("cicd-preflight-results").gap_2().flex_wrap()
                                            .child(Label::new("预检结果:").text_xs().text_color(super::ui_style::muted_c()))
                                            .children(self.preflight_results.iter().enumerate().map(|(i, (name, ok, msg))| {
                                                Label::new(format!("{} {} {}", if *ok { "✓" } else { "✗" }, name, msg))
                                                    .text_xs().text_color(color(if *ok { 0x10b981 } else { 0xf87171 }))
                                                    .id(ElementId::Name(format!("preflight-{}", i).into()))
                                            })),
                                    )),
                            ))
                            // 实时日志（DeploySink 事件驱动）
                            .when(self.deploy_state.running || !self.deploy_state.logs.is_empty(), |q| q.child(
                                card("cicd-realtime-log").flex().flex_col().gap_1()
                                    .child(h_flex().justify_between().items_center()
                                        .child(Label::new("实时日志（DeploySink 事件驱动）").text_sm().text_color(super::ui_style::text_c()))
                                        .child(secondary_btn("cicd-log-clear").xsmall().label("清空")
                                            .on_click(cx.listener(|v, _, _, cx| { v.deploy_state.logs.clear(); cx.notify(); }))))
                                    .child(
                                        div().id("cicd-log-body").max_h(px(260.)).overflow_y_scrollbar().p_2().rounded(px(4.)).bg(super::ui_style::surface_alt_c())
                                            .children(self.deploy_state.logs.iter().enumerate().map(|(i, l)| {
                                                h_flex().id(ElementId::Name(format!("cicd-log-line-{}", i).into())).gap_2().text_xs()
                                                    .child(Label::new(l.time.clone()).text_color(super::ui_style::code_muted_c()))
                                                    .child(Label::new(format!("[{}]", l.stage)).text_color(color(stage_color(&l.stage))))
                                                    .child(Label::new(l.message.clone()).text_color(color(if l.error { 0xf87171 } else { 0xd4d4d4 })))
                                            })),
                                    ),
                            ))
                            // 流水线历史
                            .child(
                                card("cicd-history").flex().flex_col().gap_2()
                                    .child(h_flex().id("cicd-history-head").justify_between().items_center()
                                        .child(Label::new(format!("部署历史 · 流水线 ({} 条)", visible.len())).text_base().text_color(super::ui_style::text_c()))
                                        .child(Label::new("状态筛选:").text_xs().text_color(super::ui_style::muted_c())))
                                    .child(
                                        h_flex().id("cicd-status-chips").gap_1().flex_wrap()
                                            .children([
                                                (StatusFilter::All, "全部"), (StatusFilter::Success, "成功"), (StatusFilter::Failed, "失败"),
                                                (StatusFilter::Running, "运行中"), (StatusFilter::Cancelled, "已取消"), (StatusFilter::RolledBack, "已回滚"),
                                            ].into_iter().enumerate().map(|(i, (f, lbl))| {
                                                chip_btn(ElementId::Name(format!("cicd-status-{}", i).into()), lbl, self.status_filter == f)
                                                    .xsmall()
                                                    .on_click(cx.listener(move |v, _, _, cx| { v.status_filter = f; cx.notify(); }))
                                            }))
                                            .child(Input::new(&self.pipeline_query_input).w(px(220.))),
                                    )
                                    .when(visible.is_empty(), |q| q.child(
                                        div().id("cicd-history-empty").py_6().flex().justify_center()
                                            .child(Label::new("暂无匹配的部署记录").text_sm().text_color(super::ui_style::muted_c())),
                                    ))
                                    .children(visible.iter().enumerate().map(|(i, p)| {
                                        let pid = p.id.clone();
                                        let pid_cancel = pid.clone();
                                        let pid_rollback = pid.clone();
                                        let pid_toggle = pid.clone();
                                        let cid = p.config_id.clone();
                                        let is_open = self.expanded_log.as_deref() == Some(p.id.as_str());
                                        let steps = self.step_logs.get(&p.id).cloned().unwrap_or_default();
                                        v_flex().id(ElementId::Name(format!("cicd-pipe-{}", i).into()))
                                            .gap_1().p_3().rounded(px(6.)).bg(super::ui_style::card_bg())
                                            .border_l_4().border_color(color(status_color(&p.status)))
                                            .child(
                                                h_flex().id(ElementId::Name(format!("cicd-pipe-head-{}", i).into())).gap_3().items_center().flex_wrap()
                                                    .child(Label::new(format!("{} {}", status_icon(&p.status), status_label(&p.status)))
                                                        .text_sm().text_color(color(status_color(&p.status))))
                                                    .child(Label::new(if p.config_name.is_empty() { "未命名配置".into() } else { p.config_name.clone() })
                                                        .text_sm().text_color(color(0x5fc8f5)))
                                                    .child(Label::new(format!("触发: {}", if p.triggered_by.is_empty() { "manual" } else { &p.triggered_by }))
                                                        .text_xs().text_color(super::ui_style::muted_c()))
                                                    .child(Label::new(p.created_at.chars().take(19).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                                                    .when(!p.duration_text().is_empty(), |q| q.child(Label::new(format!("耗时 {}", p.duration_text())).text_xs().text_color(super::ui_style::muted_c())))
                                                    .when(!p.deploy_branch.is_empty(), |q| q.child(Label::new(format!("[{}]", p.deploy_branch)).text_xs().text_color(super::ui_style::muted_c())))
                                                    .when(!p.environment.is_empty(), |q| q.child(Label::new(format!("环境: {}", p.environment)).text_xs().text_color(color(0x5fc8f5))))
                                                    .child(div().flex_1())
                                                    .when(p.status == "running", |q| q.child(danger_btn(ElementId::Name(format!("cicd-pipe-cancel-{}", i).into())).xsmall().label("取消")
                                                        .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("cancel".into(), pid_cancel.clone()))))))
                                                    .when(p.status == "success", |q| q.child(secondary_btn(ElementId::Name(format!("cicd-pipe-retry-{}", i).into())).xsmall().label("重新部署")
                                                        .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("retry".into(), cid.clone()))))))
                                                    .when(p.status == "success", |q| q.child(secondary_btn(ElementId::Name(format!("cicd-pipe-rollback-{}", i).into())).xsmall().label("回滚")
                                                        .on_click(cx.listener(move |v, _, _, cx| v.confirm_action = Some(("rollback".into(), pid_rollback.clone())))))),
                                            )
                                            .when(p.status == "failed" && !p.error_message.is_empty(), |q| q.child(
                                                Label::new(p.error_message.clone()).text_xs().text_color(color(0xf87171))))
                                            .when(p.status == "running" && p.progress > 0, |q| q.child(
                                                Label::new(format!("{} {}%", p.current_step, p.progress)).text_xs().text_color(color(0x5fc8f5))))
                                            .when(is_open && !steps.is_empty(), |q| q.child(
                                                v_flex().id(ElementId::Name(format!("cicd-steps-{}", i).into())).gap_1().mt_1()
                                                    .children(steps.iter().enumerate().map(|(j, s)| {
                                                        h_flex().id(ElementId::Name(format!("cicd-step-{}-{}", i, j).into())).gap_2().items_center()
                                                            .child(Label::new(format!("{} [{}]", status_icon(&s.status), s.stage)).text_xs()
                                                                .text_color(color(status_color(&s.status))))
                                                            .child(Label::new(s.message.chars().take(180).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                                                    }))
                                            ))
                                            .when(is_open && steps.is_empty(), |q| q.child(
                                                Label::new(if !p.log_output.is_empty() { p.log_output.chars().take(600).collect::<String>() } else { "暂无日志数据".into() })
                                                    .text_xs().text_color(super::ui_style::muted_c())
                                                    .id(ElementId::Name(format!("cicd-log-fallback-{}", i).into()))))
                                            .child(secondary_btn(ElementId::Name(format!("cicd-pipe-toggle-{}", i).into())).xsmall()
                                                .label(if is_open { "收起详情" } else { "展开详情" })
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    v.toggle_log_details(pid_toggle.clone(), cx);
                                                })))
                                    })),
                            ),
                    ),
            )
            )
            // 二次确认弹窗（审核部署 / 取消 / 重试 / 回滚）
            .when_some(self.confirm_action.clone(), |p, (action, id)| {
                let title = match action.as_str() {
                    "approve" => format!("审核确认：配置「{}」开启了审核模式，确认继续部署？", self.selected_item().map(|c| c.display_name().to_string()).unwrap_or_default()),
                    "cancel" => format!("确认取消部署 {}？", id),
                    "retry" => format!("确认重新部署配置 {}？（请确认目标为测试环境）", id),
                    _ => format!("确认回滚部署 {}？此操作会覆盖当前线上版本", id),
                };
                let act = action.clone();
                let aid = id.clone();
                let h = this.clone();
                p.child(
                    div().id("cicd-confirm-overlay").absolute().top_0().left_0().size_full().flex().items_center().justify_center()
                        .bg(super::ui_style::tinted(0x000000, 0.5))
                        .child(
                            card("cicd-confirm-dialog").w(px(460.)).flex().flex_col().gap_3()
                                .child(Label::new(title).text_sm().text_color(super::ui_style::text_c()))
                                .child(Label::new("操作经 core 执行并刷新状态；请勿在生产目标上做自动化验证。").text_xs().text_color(super::ui_style::muted_c()))
                                .child(h_flex().gap_2().justify_end()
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
                                                    _ => {
                                                        let cid = v.selected_config.clone().unwrap_or_default();
                                                        v.rollback_deploy(cid, i, cx);
                                                    }
                                                }
                                            });
                                        }))),
                        ),
                )
            })
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}

fn tinted_hex(hex: u32, alpha: f32) -> gpui_kit::Hsla {
    let mut c = color(hex);
    c.a = alpha;
    c
}
