//! 综合看板 `/`：完全对齐原版 `src/views/dashboard/Dashboard.vue` 骨架，
//! 通过 CoreBridge 聚合 core 真实数据（隔离库），保留已验收通过的农历/节气万年历。

use super::bridge::CoreBridge;
use super::calendar::{WEEK_DAYS, build_year_calendar};
use super::dropdown::{Dropdown, on_select_confirm};
use super::lunar::{ALMANAC_TIME_LABELS, lookup_almanac};
use super::theme::nav_icon;
use super::todo_state::{ProjectOption, TodoItem, parse_projects, parse_todos};
use super::ui_style::{
    PRIMARY_HEX, border_c, card, card_bg, color, icon_chip, modal_card, modal_close_btn,
    modal_footer, modal_header, modal_overlay, modal_title, muted_c, page_bg, primary_btn, text_c,
    tinted,
};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    Disableable, Icon, IconName, Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex,
};
use gpui_kit::gpui::relative;
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, InteractiveElement, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

const SUCCESS_HEX: u32 = 0x10b981;
const INFO_HEX: u32 = 0x0ea5e9;
const WARNING_HEX: u32 = 0xf59e0b;
const ERROR_HEX: u32 = 0xef4444;
const LOW_DOT_HEX: u32 = 0x64748b;

#[derive(Clone, PartialEq, Debug, gpui_kit::Action, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[action(namespace = lite)]
pub struct GotoNav {
    pub nav_id: u8,
}

/// 看板内跳转事件：由 `LiteShell` 订阅后调用 `open_nav`（不依赖窗口 active 状态，
/// 在无 WM 的隔离 Xephyr 环境下点击卡片/快捷按钮同样可靠导航）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GotoNavEvent(pub u8);

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct OverviewStats {
    pub todo_total: usize,
    pub todo_open: usize,
    pub todo_completed: usize,
    pub todo_due_today_or_overdue: usize,
    pub server_count: usize,
    pub db_connection_count: usize,
    pub project_count: usize,
    pub alert_today: usize,
    pub alert_total: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectTop {
    pub id: String,
    pub name: String,
    pub color: String,
    pub progress: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentRow {
    pub id: String,
    pub status: String,
    pub config_name: String,
    pub created_at: String,
}

pub fn parse_overview_stats(
    todos: &Value,
    servers: &Value,
    db_conn_count: usize,
    project_count: usize,
    alert_today: usize,
    alert_total: usize,
    today: &str,
) -> Result<OverviewStats, String> {
    let items = super::todo_state::parse_todos(todos)?;
    let servers = servers
        .as_array()
        .ok_or_else(|| "get_all_servers 返回值不是数组".to_string())?;
    Ok(OverviewStats {
        todo_total: items.len(),
        todo_open: super::todo_state::open_count(&items),
        todo_completed: super::todo_state::completed_count(&items),
        todo_due_today_or_overdue: super::todo_state::due_today_or_overdue_count(&items, today),
        server_count: servers.len(),
        db_connection_count: db_conn_count,
        project_count,
        alert_today,
        alert_total,
    })
}

/// 原版问候语文案（按本地小时切换）。
pub fn greeting_for_hour(hour: u32) -> &'static str {
    match hour {
        0..=5 => "夜深了，注意休息",
        6..=8 => "早上好，新的一天开始了",
        9..=11 => "上午好",
        12..=13 => "中午好",
        14..=17 => "下午好",
        18..=21 => "晚上好",
        _ => "夜深了，注意休息",
    }
}

/// 原版 `toLocaleDateString('zh-CN', { weekday:'long', month:'long', day:'numeric' })`
/// 输出形如 `12月30日星期三`。
pub fn chinese_date_label(date: NaiveDate) -> String {
    let wd = match date.weekday() {
        chrono::Weekday::Mon => "星期一",
        chrono::Weekday::Tue => "星期二",
        chrono::Weekday::Wed => "星期三",
        chrono::Weekday::Thu => "星期四",
        chrono::Weekday::Fri => "星期五",
        chrono::Weekday::Sat => "星期六",
        chrono::Weekday::Sun => "星期日",
    };
    format!("{}月{}日{}", date.month(), date.day(), wd)
}

/// 原版 `formatDueDate`：今天 / 明天 / 已过期 / N天后。
pub fn format_due_date(due: &str, today: NaiveDate) -> String {
    let s = due.trim();
    if s.is_empty() {
        return String::new();
    }
    let date_part = &s[..s.len().min(10)];
    let Ok(date) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") else {
        return s.to_string();
    };
    let diff = (date - today).num_days();
    if diff == 0 {
        "今天".to_string()
    } else if diff == 1 {
        "明天".to_string()
    } else if diff < 0 {
        "已过期".to_string()
    } else {
        format!("{}天后", diff)
    }
}

fn parse_created_at(s: &str) -> Option<chrono::DateTime<Local>> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Local));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Local.from_local_datetime(&ndt).earliest();
        }
    }
    let date_part = &s[..s.len().min(10)];
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") {
        return d
            .and_hms_opt(0, 0, 0)
            .and_then(|ndt| Local.from_local_datetime(&ndt).earliest());
    }
    None
}

/// 原版 `formatTime`：刚刚 / N分钟前 / N小时前 / N天前 / 本地日期。
pub fn format_relative_time_at(created_at: &str, now: chrono::DateTime<Local>) -> String {
    let Some(dt) = parse_created_at(created_at) else {
        return created_at.trim().to_string();
    };
    let diff_minutes = (now - dt).num_minutes();
    if diff_minutes < 1 {
        return "刚刚".to_string();
    }
    if diff_minutes < 60 {
        return format!("{}分钟前", diff_minutes);
    }
    let diff_hours = (now - dt).num_hours();
    if diff_hours < 24 {
        return format!("{}小时前", diff_hours);
    }
    let diff_days = (now - dt).num_days();
    if diff_days < 7 {
        return format!("{}天前", diff_days);
    }
    dt.format("%Y/%m/%d").to_string()
}

/// 原版 `recentTodos`：仅未完成，按优先级（high>medium>low）再按创建时间倒序，取前 10。
pub fn recent_open_todos(todos: Vec<TodoItem>) -> Vec<TodoItem> {
    let mut list: Vec<TodoItem> = todos.into_iter().filter(|t| !t.completed).collect();
    list.sort_by(|a, b| {
        let rank = |p: &str| match p {
            "high" => 0u8,
            "medium" => 1,
            _ => 2,
        };
        rank(&a.priority)
            .cmp(&rank(&b.priority))
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    list.truncate(10);
    list
}

/// 原版 `projectStats.topProjects`：progress > 0，按进度倒序取 3（UI 展示前 2）。
pub fn top_projects_from_stats(stats: &Value, projects: &[ProjectOption]) -> Vec<ProjectTop> {
    let mut map: std::collections::HashMap<String, (i64, i64)> = std::collections::HashMap::new();
    if let Some(arr) = stats.as_array() {
        for row in arr {
            let pid = row.get("projectId").and_then(Value::as_str).unwrap_or("");
            if pid.is_empty() {
                continue;
            }
            let total = row.get("total").and_then(Value::as_i64).unwrap_or(0);
            let completed = row.get("completed").and_then(Value::as_i64).unwrap_or(0);
            map.insert(pid.to_string(), (total, completed));
        }
    }
    let mut list: Vec<ProjectTop> = projects
        .iter()
        .filter_map(|p| {
            let (total, completed) = *map.get(&p.id)?;
            if total <= 0 {
                return None;
            }
            let progress = completed as f64 * 100.0 / total as f64;
            if progress <= 0.0 {
                return None;
            }
            Some(ProjectTop {
                id: p.id.clone(),
                name: p.name.clone(),
                color: p.color.clone(),
                progress,
            })
        })
        .collect();
    list.sort_by(|a, b| {
        b.progress
            .partial_cmp(&a.progress)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    list.truncate(3);
    list
}

/// 解析 `get_all_deploy_logs` 同构返回（deploy_logs JOIN cicd_configs）。
pub fn parse_deploy_logs(value: &Value) -> Vec<DeploymentRow> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| {
                    let name = v
                        .get("configName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    DeploymentRow {
                        id: v.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                        status: v.get("status").and_then(Value::as_str).unwrap_or("").to_string(),
                        config_name: if name.is_empty() { "未知配置".into() } else { name },
                        created_at: v.get("createdAt").and_then(Value::as_str).unwrap_or("").to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_hex_color(s: &str) -> u32 {
    let t = s.trim().trim_start_matches('#');
    if t.len() == 6 {
        u32::from_str_radix(t, 16).unwrap_or(0x6366f1)
    } else {
        0x6366f1
    }
}

impl gpui_kit::EventEmitter<GotoNavEvent> for OverviewView {}

pub struct OverviewView {
    bridge: CoreBridge,
    stats: OverviewStats,
    projects: Vec<ProjectOption>,
    top_projects: Vec<ProjectTop>,
    recent_todos: Vec<TodoItem>,
    recent_deployments: Vec<DeploymentRow>,
    last_refresh_label: String,
    refreshing: bool,
    last_error: Option<String>,
    cal_year: i32,
    almanac_day: Option<NaiveDate>,
    clock_tick: u64,
    // 快速添加待办弹窗（原版 Modal「添加待办」）
    show_quick_todo: bool,
    quick_input: gpui_kit::Entity<InputState>,
    quick_priority: String,
    quick_project_id: String,
    d_quick_priority: Dropdown,
    d_quick_project: Dropdown,
    form_error: String,
    pending_inputs: Vec<(gpui_kit::Entity<InputState>, String)>,
    needs_dropdown_sync: bool,
}

impl OverviewView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let quick_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入待办内容...")
        });
        cx.subscribe(&quick_input, |this, _input, event, cx| match event {
            InputEvent::PressEnter { .. } => this.submit_quick_todo(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        let dummy = |window: &mut Window, cx: &mut Context<Self>, label: &str| {
            Dropdown::new(vec![label.to_string()], Some(0), window, cx)
        };
        let mut view = Self {
            bridge,
            stats: OverviewStats::default(),
            projects: Vec::new(),
            top_projects: Vec::new(),
            recent_todos: Vec::new(),
            recent_deployments: Vec::new(),
            last_refresh_label: "—".to_string(),
            refreshing: false,
            last_error: None,
            cal_year: Local::now().year(),
            almanac_day: None,
            clock_tick: 0,
            show_quick_todo: false,
            quick_input,
            quick_priority: "medium".to_string(),
            quick_project_id: String::new(),
            d_quick_priority: dummy(window, cx, "中优先级"),
            d_quick_project: dummy(window, cx, "无项目"),
            form_error: String::new(),
            pending_inputs: Vec::new(),
            needs_dropdown_sync: true,
        };
        view.sync_dropdowns(window, cx);
        view.start_clock_timer(cx);
        view.refresh(cx);
        view
    }

    /// 每秒驱动一次重绘，保持顶部日期与实时时间分钟跳动（不轮询后端）。
    fn start_clock_timer(&mut self, cx: &mut Context<Self>) {
        let bridge = self.bridge.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        bridge.tokio_handle().spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                interval.tick().await;
                if tx.send(()).is_err() {
                    break;
                }
            }
        });
        let h = cx.entity().clone();
        cx.spawn(async move |_this, app| {
            while rx.recv().await.is_some() {
                app.update(|cx| {
                    h.update(cx, |this, cx| {
                        this.clock_tick = this.clock_tick.wrapping_add(1);
                        cx.notify();
                    });
                });
            }
        })
        .detach();
    }

    fn sync_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.needs_dropdown_sync = false;
        let prio_opts = vec![
            "低优先级".to_string(),
            "中优先级".to_string(),
            "高优先级".to_string(),
        ];
        let prio_sel = match self.quick_priority.as_str() {
            "low" => 0,
            "high" => 2,
            _ => 1,
        };
        self.d_quick_priority = Dropdown::new(prio_opts, Some(prio_sel), window, cx);
        on_select_confirm(&self.d_quick_priority.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.quick_priority = match label.as_str() {
                    "低优先级" => "low",
                    "高优先级" => "high",
                    _ => "medium",
                }
                .into();
                cx.notify();
            }
        });

        let mut opts = vec!["无项目".to_string()];
        opts.extend(self.projects.iter().map(|p| p.name.clone()));
        let sel = if self.quick_project_id.is_empty() {
            0
        } else {
            self.projects
                .iter()
                .position(|p| p.id == self.quick_project_id)
                .map(|i| i + 1)
                .unwrap_or(0)
        };
        self.d_quick_project = Dropdown::new(opts, Some(sel), window, cx);
        on_select_confirm(&self.d_quick_project.state, cx, |v, sel, cx| {
            if let Some(label) = sel {
                v.quick_project_id = if label == "无项目" {
                    String::new()
                } else {
                    v.projects
                        .iter()
                        .find(|p| p.name == label)
                        .map(|p| p.id.clone())
                        .unwrap_or_default()
                };
                cx.notify();
            }
        });
    }

    pub fn open_quick_todo(&mut self, cx: &mut Context<Self>) {
        self.show_quick_todo = true;
        self.form_error.clear();
        self.quick_priority = "medium".into();
        self.quick_project_id.clear();
        let e = self.quick_input.clone();
        self.pending_inputs.push((e, String::new()));
        self.needs_dropdown_sync = true;
        cx.notify();
    }

    pub fn close_quick_todo(&mut self, cx: &mut Context<Self>) {
        self.show_quick_todo = false;
        self.form_error.clear();
        cx.notify();
    }

    pub fn open_almanac(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        self.almanac_day = Some(date);
        cx.notify();
    }

    pub fn close_almanac(&mut self, cx: &mut Context<Self>) {
        self.almanac_day = None;
        cx.notify();
    }

    pub fn submit_quick_todo(&mut self, cx: &mut Context<Self>) {
        let text = self.quick_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            self.form_error = "请输入待办内容".into();
            cx.notify();
            return;
        }
        let priority = match self.quick_priority.as_str() {
            "low" | "high" => self.quick_priority.clone(),
            _ => "medium".into(),
        };
        let project_id = self.quick_project_id.trim().to_string();
        let mut params = json!({
            "text": text,
            "priority": priority,
            "tag": "未分类",
            "completed": false,
        });
        if !project_id.is_empty() {
            params["projectId"] = json!(project_id);
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move { core.add_todo(params).await },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(_) => {
                        this.show_quick_todo = false;
                        this.form_error.clear();
                        this.quick_priority = "medium".into();
                        this.quick_project_id.clear();
                        let e = this.quick_input.clone();
                        this.pending_inputs.push((e, String::new()));
                        this.needs_dropdown_sync = true;
                        this.refresh(cx);
                    }
                    Err(e) => {
                        this.form_error = format!("添加待办失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        self.last_error = None;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let todos = core.get_all_todos().await?;
                let servers = core.get_all_servers().await?;
                let projects = core.get_all_projects(true).await?;
                let today = Local::now().format("%Y-%m-%d").to_string();
                let today_q = today.clone();
                let extra = core.db_read(move |conn| -> Result<Value, String> {
                    let db_conn_count: i64 = conn
                        .query_row("SELECT COUNT(*) FROM db_connections", [], |r| r.get(0))
                        .unwrap_or(0);
                    let mut stats_rows: Vec<Value> = Vec::new();
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT projectId, COUNT(*) as total, \
                         COALESCE(SUM(CASE WHEN completed = 1 THEN 1 ELSE 0 END), 0) as completed \
                         FROM todos WHERE projectId IS NOT NULL AND projectId != '' \
                         GROUP BY projectId",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, i64>(2)?,
                            ))
                        }) {
                            for (pid, total, completed) in rows.flatten() {
                                stats_rows.push(json!({
                                    "projectId": pid,
                                    "total": total,
                                    "completed": completed,
                                }));
                            }
                        }
                    }
                    let mut deploy_rows: Vec<Value> = Vec::new();
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT l.id, l.configId, c.name as configName, l.status, l.createdAt \
                         FROM deploy_logs l LEFT JOIN cicd_configs c ON l.configId = c.id \
                         ORDER BY l.createdAt DESC LIMIT 10",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |row| {
                            Ok(json!({
                                "id": row.get::<_, String>(0)?,
                                "configId": row.get::<_, String>(1)?,
                                "configName": row.get::<_, Option<String>>(2)?,
                                "status": row.get::<_, String>(3)?,
                                "createdAt": row.get::<_, String>(4)?,
                            }))
                        }) {
                            for r in rows.flatten() {
                                deploy_rows.push(r);
                            }
                        }
                    }
                    let (alert_total, alert_today): (i64, i64) = conn
                        .query_row(
                            "SELECT COUNT(*), \
                             COALESCE(SUM(CASE WHEN substr(COALESCE(sent_at, ''), 1, 10) = ?1 THEN 1 ELSE 0 END), 0) \
                             FROM alert_history",
                            rusqlite::params![today_q],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .unwrap_or((0, 0));
                    Ok(json!({
                        "dbConnCount": db_conn_count.max(0),
                        "projectStats": Value::Array(stats_rows),
                        "deployLogs": Value::Array(deploy_rows),
                        "alertTotal": alert_total.max(0),
                        "alertToday": alert_today.max(0),
                    }))
                })?;
                let extra = extra?;
                Ok((todos, servers, projects, today, extra))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.refreshing = false;
                    match res {
                        Ok((todos, servers, projects, today, extra)) => {
                            let db_conn_count = extra.get("dbConnCount").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let alert_total = extra.get("alertTotal").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let alert_today = extra.get("alertToday").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let projects_list = parse_projects(&projects);
                            let project_count = projects_list.len();
                            match parse_overview_stats(
                                &todos,
                                &servers,
                                db_conn_count,
                                project_count,
                                alert_today,
                                alert_total,
                                &today,
                            ) {
                                Ok(stats) => {
                                    let null = Value::Null;
                                    let top = top_projects_from_stats(
                                        extra.get("projectStats").unwrap_or(&null),
                                        &projects_list,
                                    );
                                    let deploy_logs = extra.get("deployLogs").unwrap_or(&null).clone();
                                    this.stats = stats;
                                    this.projects = projects_list;
                                    this.top_projects = top;
                                    this.recent_todos = recent_open_todos(
                                        parse_todos(&todos).unwrap_or_default(),
                                    );
                                    this.recent_deployments = parse_deploy_logs(&deploy_logs);
                                    this.last_refresh_label =
                                        Local::now().format("%H:%M:%S").to_string();
                                    this.last_error = None;
                                    this.needs_dropdown_sync = true;
                                }
                                Err(e) => this.last_error = Some(format!("聚合失败: {}", e)),
                            }
                        }
                        Err(e) => this.last_error = Some(format!("读取 core 数据失败: {}", e)),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn navigate(&mut self, nav_id: u8, cx: &mut Context<Self>) {
        cx.emit(GotoNavEvent(nav_id));
    }

    fn render_kpi_card_shell(
        &self,
        id: &'static str,
        chip: impl IntoElement,
        title: &'static str,
        nav_id: u8,
        alert_border: bool,
        body: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut c = card(id)
            .flex_1()
            .min_w(px(200.))
            .min_h(px(132.))
            .rounded(px(12.))
            .flex()
            .flex_col()
            .on_click(cx.listener(move |view, _, _, cx| view.navigate(nav_id, cx)));
        if alert_border {
            c = c.border_color(tinted(ERROR_HEX, 0.3));
        }
        c.hover(|s| s.border_color(tinted(PRIMARY_HEX, 0.5)))
            .child(
                h_flex().items_center().gap(px(10.)).mb_4()
                    .child(chip)
                    .child(
                        Label::new(title)
                            .text_size(px(13.))
                            .text_color(muted_c())
                            .id(ElementId::Name(format!("ov-title-{}", id).into())),
                    ),
            )
            .child(body)
    }
}

impl Render for OverviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_inputs);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if self.needs_dropdown_sync {
            self.sync_dropdowns(window, cx);
        }

        let s = self.stats.clone();
        let top = self.top_projects.clone();
        let recent = self.recent_todos.clone();
        let deploys = self.recent_deployments.clone();
        let last_refresh = self.last_refresh_label.clone();
        let now = Local::now();
        let date_str = chinese_date_label(now.date_naive());
        let time_str = now.format("%H:%M").to_string();
        let greeting = greeting_for_hour(now.hour());
        let today_date = now.date_naive();
        let todo_progress = if s.todo_total > 0 {
            s.todo_completed as f32 / s.todo_total as f32
        } else {
            0.0
        };

        let page = v_flex()
            .id("overview-page")
            .size_full()
            .bg(page_bg())
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            // 顶部欢迎：左标题 + 问候；右日期 + 实时时间
            .child(
                h_flex()
                    .id("ov-header")
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex().gap_1()
                            .child(
                                Label::new("综合看板")
                                    .text_xl()
                                    .text_color(text_c())
                                    .id("ov-title-main"),
                            )
                            .child(
                                Label::new(greeting)
                                    .text_sm()
                                    .text_color(muted_c())
                                    .id("ov-sub"),
                            ),
                    )
                    .child(
                        h_flex().items_center().gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted_c())
                                    .child(date_str),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted_c())
                                    .child(time_str),
                            ),
                    ),
            )
            // 运行状态条：绿点系统运行中 | 服务器 N 台 | 今日告警 N | 右侧最近刷新 + 刷新
            .child(
                h_flex()
                    .id("ov-status-strip")
                    .items_center()
                    .gap(px(14.))
                    .flex_wrap()
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(border_c())
                    .bg(card_bg())
                    .child(
                        h_flex().items_center().gap(px(6.))
                            .child(
                                div()
                                    .w(px(8.))
                                    .h(px(8.))
                                    .rounded_full()
                                    .bg(tinted(SUCCESS_HEX, 0.35))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w(px(8.))
                                            .h(px(8.))
                                            .rounded_full()
                                            .bg(color(SUCCESS_HEX)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(color(SUCCESS_HEX))
                                    .child("系统运行中"),
                            ),
                    )
                    .child(div().w(px(1.)).h(px(12.)).bg(border_c()))
                    .child(
                        h_flex().items_center().gap(px(4.))
                            .child(div().text_xs().text_color(muted_c()).child("服务器"))
                            .child(
                                Label::new(format!("{}", s.server_count))
                                    .text_xs()
                                    .text_color(text_c())
                                    .id("ov-strip-server-count"),
                            )
                            .child(div().text_xs().text_color(muted_c()).child("台")),
                    )
                    .child(div().w(px(1.)).h(px(12.)).bg(border_c()))
                    .child(
                        h_flex().items_center().gap(px(4.))
                            .child(div().text_xs().text_color(muted_c()).child("今日告警"))
                            .child(
                                Label::new(format!("{}", s.alert_today))
                                    .text_xs()
                                    .text_color(if s.alert_today > 0 {
                                        color(ERROR_HEX)
                                    } else {
                                        text_c()
                                    })
                                    .id("ov-strip-alert-count"),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        h_flex().items_center().gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_c())
                                    .child(format!("最近刷新 {}", last_refresh)),
                            )
                            .child(
                                Button::new("overview-refresh")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::RefreshCw).size(px(12.)))
                                    .label("刷新")
                                    .loading(self.refreshing)
                                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                            ),
                    ),
            )
            // 4 张 KPI 卡：待办事项（进度条）/ 服务器（已配置）/ 项目（活跃 + Top2）/ 告警（今日告警）
            .child(
                h_flex().id("ov-kpi-row").items_stretch().gap_3().flex_wrap()
                    // 待办事项
                    .child(self.render_kpi_card_shell(
                        "overview-card-todo",
                        icon_chip("ov-chip-todo", PRIMARY_HEX, false)
                            .child(div().text_color(color(PRIMARY_HEX)).child(super::icons::tabler_icon("todo", 16.))),
                        "待办事项",
                        1,
                        false,
                        v_flex().flex_col()
                            .child(
                                h_flex().items_end().justify_between()
                                    .child(
                                        h_flex().items_end().gap(px(4.))
                                            .child(
                                                Label::new(format!("{}", s.todo_open))
                                                    .text_size(px(28.))
                                                    .line_height(px(28.))
                                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                                    .text_color(text_c())
                                                    .id("ov-value-todo"),
                                            )
                                            .child(div().text_xs().text_color(muted_c()).child("进行中")),
                                    )
                                    .child(
                                        h_flex().items_end().gap(px(4.))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(color(SUCCESS_HEX))
                                                    .child(format!("{}", s.todo_completed)),
                                            )
                                            .child(div().text_xs().text_color(muted_c()).child("已完成")),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_3()
                                    .h(px(6.))
                                    .w_full()
                                    .rounded_full()
                                    .bg(super::ui_style::border_c())
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .bg(color(PRIMARY_HEX))
                                            .w(relative(todo_progress.clamp(0.0, 1.0))),
                                    ),
                            ),
                        cx,
                    ))
                    // 服务器
                    .child(self.render_kpi_card_shell(
                        "overview-card-servers",
                        icon_chip("ov-chip-servers", INFO_HEX, false)
                            .child(div().text_color(color(INFO_HEX)).child(super::icons::tabler_icon("servers", 16.))),
                        "服务器",
                        2,
                        false,
                        v_flex().flex_col().flex_1()
                            .child(
                                h_flex().items_end().justify_between()
                                    .child(
                                        h_flex().items_end().gap(px(4.))
                                            .child(
                                                Label::new(format!("{}", s.server_count))
                                                    .text_size(px(28.))
                                                    .line_height(px(28.))
                                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                                    .text_color(color(SUCCESS_HEX))
                                                    .id("ov-value-servers"),
                                            )
                                            .child(div().text_xs().text_color(muted_c()).child("已配置")),
                                    )
                                    .when(s.server_count > 0, |this| this.child(
                                        Button::new("ov-server-detect")
                                            .ghost()
                                            .xsmall()
                                            .label("未做连通性检测 · 去检测")
                                            .text_color(muted_c())
                                            .on_click(cx.listener(|view, _, _, cx| view.navigate(2, cx))),
                                    )),
                            )
                            .child(
                                div()
                                    .mt_3()
                                    .text_xs()
                                    .text_color(muted_c())
                                    .child(format!("{} 台服务器", s.server_count)),
                            ),
                        cx,
                    ))
                    // 项目
                    .child(self.render_kpi_card_shell(
                        "overview-card-projects",
                        icon_chip("ov-chip-projects", WARNING_HEX, false)
                            .child(div().text_color(color(WARNING_HEX)).child(Icon::new(IconName::Folder).size(px(16.)))),
                        "项目",
                        8,
                        false,
                        v_flex().flex_col()
                            .child(
                                h_flex().items_end().justify_between()
                                    .child(
                                        h_flex().items_end().gap(px(4.))
                                            .child(
                                                Label::new(format!("{}", s.project_count))
                                                    .text_size(px(28.))
                                                    .line_height(px(28.))
                                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                                    .text_color(text_c())
                                                    .id("ov-value-projects"),
                                            )
                                            .child(div().text_xs().text_color(muted_c()).child("活跃")),
                                    ),
                            )
                            .when(!top.is_empty(), |this| this.child(
                                v_flex().mt_3().gap_1()
                                    .children(top.iter().take(2).enumerate().map(|(i, p)| {
                                        h_flex().items_center().gap(px(6.))
                                            .child(
                                                div()
                                                    .w(px(6.))
                                                    .h(px(6.))
                                                    .rounded_full()
                                                    .bg(color(parse_hex_color(&p.color))),
                                            )
                                            .child(
                                                Label::new(p.name.clone())
                                                    .text_xs()
                                                    .text_color(muted_c())
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .flex_1()
                                                    .id(ElementId::Name(format!("ov-proj-name-{}", i).into())),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_c())
                                                    .child(format!("{}%", p.progress)),
                                            )
                                    })),
                            )),
                        cx,
                    ))
                    // 告警
                    .child(self.render_kpi_card_shell(
                        "overview-card-alerts",
                        div()
                            .id("ov-chip-alerts")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded(px(8.))
                            .bg(if s.alert_today > 0 {
                                tinted(ERROR_HEX, 0.12)
                            } else {
                                tinted(0x8b99ad, 0.08)
                            })
                            .child(
                                div()
                                    .text_color(if s.alert_today > 0 {
                                        color(ERROR_HEX)
                                    } else {
                                        muted_c()
                                    })
                                    .child(Icon::new(IconName::Bell).size(px(16.))),
                            ),
                        "告警",
                        13,
                        s.alert_today > 0,
                        v_flex().flex_col()
                            .child(
                                h_flex().items_end().justify_between()
                                    .child(
                                        h_flex().items_end().gap(px(4.))
                                            .child(
                                                Label::new(format!("{}", s.alert_today))
                                                    .text_size(px(28.))
                                                    .line_height(px(28.))
                                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                                    .text_color(if s.alert_today > 0 {
                                                        color(ERROR_HEX)
                                                    } else {
                                                        text_c()
                                                    })
                                                    .id("ov-value-alerts"),
                                            )
                                            .child(div().text_xs().text_color(muted_c()).child("今日告警")),
                                    ),
                            )
                            .when(s.alert_total > 0, |this| this.child(
                                div()
                                    .mt_3()
                                    .text_xs()
                                    .text_color(muted_c())
                                    .child(format!("共 {} 条告警记录", s.alert_total)),
                            )),
                        cx,
                    )),
            )
            // 快速操作外层卡片：5 个按钮（添加待办 / CI/CD / 日志搜索 / 数据库 / 笔记）
            .child(
                card("ov-quick-actions")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(12.))
                    .p_4()
                    .child(
                        h_flex().items_center().gap_2()
                            .child(
                                div()
                                    .text_color(color(WARNING_HEX))
                                    .child(super::icons::brand_icon()),
                            )
                            .child(
                                Label::new("快速操作")
                                    .text_sm()
                                    .text_color(muted_c())
                                    .id("ov-quick-title"),
                            ),
                    )
                    .child(
                        h_flex().id("ov-quick-buttons").items_center().gap_2().flex_wrap()
                            .child(
                                primary_btn("ov-go-todos")
                                    .small()
                                    .icon(Icon::new(IconName::Plus).size(px(14.)))
                                    .label("添加待办")
                                    .on_click(cx.listener(|view, _, _, cx| view.open_quick_todo(cx))),
                            )
                            .child(
                                Button::new("ov-go-cicd")
                                    .ghost()
                                    .small()
                                    .icon(super::icons::tabler_icon("cicd", 14.))
                                    .label("CI/CD")
                                    .on_click(cx.listener(|view, _, _, cx| view.navigate(9, cx))),
                            )
                            .child(
                                Button::new("ov-go-logs")
                                    .ghost()
                                    .small()
                                    .icon(super::icons::tabler_icon("log-aggregator", 14.))
                                    .label("日志搜索")
                                    .on_click(cx.listener(|view, _, _, cx| view.navigate(11, cx))),
                            )
                            .child(
                                Button::new("ov-go-database")
                                    .ghost()
                                    .small()
                                    .icon(super::icons::tabler_icon("database", 14.))
                                    .label("数据库")
                                    .on_click(cx.listener(|view, _, _, cx| view.navigate(3, cx))),
                            )
                            .child(
                                Button::new("ov-go-notes")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(IconName::File).size(px(14.)))
                                    .label("笔记")
                                    .on_click(cx.listener(|view, _, _, cx| view.navigate(16, cx))),
                            ),
                    ),
            )
            // 最近活动：左最近待办 / 右最近部署
            .child(
                h_flex().id("ov-lower-panels").items_start().gap_3()
                    // 最近待办
                    .child(
                        card("ov-recent-todos")
                            .flex_1()
                            .min_w_0()
                            .rounded(px(12.))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex().items_center().justify_between()
                                    .child(
                                        h_flex().items_center().gap_2()
                                            .child(
                                                div()
                                                    .text_color(color(PRIMARY_HEX))
                                                    .child(super::icons::tabler_icon("todo", 14.)),
                                            )
                                            .child(
                                                Label::new("最近待办")
                                                    .text_sm()
                                                    .text_color(muted_c())
                                                    .id("ov-recent-title"),
                                            ),
                                    )
                                    .child(
                                        Button::new("ov-recent-all")
                                            .ghost()
                                            .xsmall()
                                            .label("查看全部")
                                            .on_click(cx.listener(|view, _, _, cx| view.navigate(1, cx))),
                                    ),
                            )
                            .when(recent.is_empty(), |this| this.child(
                                v_flex().items_center().py_6().gap_2()
                                    .child(
                                        div()
                                            .text_color(tinted(0x8b99ad, 0.5))
                                            .child(Icon::new(IconName::Inbox).size(px(24.))),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(muted_c())
                                            .child("暂无待办"),
                                    ),
                            ))
                            .when(!recent.is_empty(), |this| this.child(
                                v_flex()
                                    .id("ov-recent-list")
                                    .gap_2()
                                    .max_h(px(300.))
                                    .overflow_y_scrollbar()
                                    .children(recent.iter().enumerate().map(|(i, t)| {
                                        let dot = match t.priority.as_str() {
                                            "high" => ERROR_HEX,
                                            "medium" => WARNING_HEX,
                                            _ => LOW_DOT_HEX,
                                        };
                                        let due_label = format_due_date(&t.due_date, today_date);
                                        h_flex()
                                            .id(ElementId::Name(format!("ov-recent-row-{}", i).into()))
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .py(px(6.))
                                            .rounded(px(8.))
                                            .hover(|s| s.bg(tinted(0x8b99ad, 0.12)))
                                            .child(
                                                div()
                                                    .w(px(8.))
                                                    .h(px(8.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(color(dot)),
                                            )
                                            .child(
                                                Label::new(t.text.clone())
                                                    .text_sm()
                                                    .text_color(text_c())
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .id(ElementId::Name(format!("ov-recent-text-{}", i).into())),
                                            )
                                            .when(!due_label.is_empty(), |this| this.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_c())
                                                    .child(due_label),
                                            ))
                                    })),
                            )),
                    )
                    // 最近部署
                    .child(
                        card("ov-deploy-handoff")
                            .flex_1()
                            .min_w_0()
                            .rounded(px(12.))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex().items_center().justify_between()
                                    .child(
                                        h_flex().items_center().gap_2()
                                            .child(
                                                div()
                                                    .text_color(color(INFO_HEX))
                                                    .child(super::icons::tabler_icon("cicd", 14.)),
                                            )
                                            .child(
                                                Label::new("最近部署")
                                                    .text_sm()
                                                    .text_color(muted_c())
                                                    .id("ov-deploy-title"),
                                            ),
                                    )
                                    .child(
                                        Button::new("ov-deploy-all")
                                            .ghost()
                                            .xsmall()
                                            .label("查看全部")
                                            .on_click(cx.listener(|view, _, _, cx| view.navigate(9, cx))),
                                    ),
                            )
                            .when(deploys.is_empty(), |this| this.child(
                                v_flex().items_center().py_6().gap_2()
                                    .child(
                                        div()
                                            .text_color(tinted(0x8b99ad, 0.5))
                                            .child(super::icons::tabler_icon("cicd", 24.)),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(muted_c())
                                            .child("暂无部署记录"),
                                    ),
                            ))
                            .when(!deploys.is_empty(), |this| this.child(
                                v_flex()
                                    .id("ov-deploy-list")
                                    .gap_2()
                                    .max_h(px(300.))
                                    .overflow_y_scrollbar()
                                    .children(deploys.iter().enumerate().map(|(i, d)| {
                                        let dot = match d.status.as_str() {
                                            "success" => SUCCESS_HEX,
                                            "failed" => ERROR_HEX,
                                            _ => WARNING_HEX,
                                        };
                                        let time_label = format_relative_time_at(&d.created_at, now);
                                        h_flex()
                                            .id(ElementId::Name(format!("ov-deploy-row-{}", i).into()))
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .py(px(6.))
                                            .rounded(px(8.))
                                            .hover(|s| s.bg(tinted(0x8b99ad, 0.12)))
                                            .child(
                                                div()
                                                    .w(px(8.))
                                                    .h(px(8.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(color(dot)),
                                            )
                                            .child(
                                                Label::new(d.config_name.clone())
                                                    .text_sm()
                                                    .text_color(text_c())
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .id(ElementId::Name(format!("ov-deploy-text-{}", i).into())),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_c())
                                                    .child(time_label),
                                            )
                                    })),
                            )),
                    ),
            )
            // 农历/节气万年历（置底，已验收通过）
            .child({
                let today = Local::now().date_naive();
                let months = build_year_calendar(self.cal_year, today);
                let header = h_flex().id("ov-cal-header").items_center().justify_between().mb_2()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(icon_chip("ov-cal-chip", 0x5fc8f5, false).child(div().text_color(color(0x5fc8f5)).child(nav_icon("dashboard"))))
                            .child(Label::new("万年历").text_sm().text_color(text_c()).id("ov-cal-title")),
                    )
                    .child(
                        h_flex().id("ov-cal-year-btns").items_center().gap_1()
                            .child(Button::new("cal-prev-year").ghost().xsmall().label("‹")
                                .on_click(cx.listener(|v, _, _, cx| { v.cal_year -= 1; cx.notify(); })))
                            .child(Button::new("cal-year-label").ghost().xsmall().label(format!("{} 年", self.cal_year)))
                            .child(Button::new("cal-next-year").ghost().xsmall().label("›")
                                .on_click(cx.listener(|v, _, _, cx| { v.cal_year += 1; cx.notify(); })))
                            .child(Button::new("cal-this-year").ghost().xsmall().label("今年")
                                .on_click(cx.listener(move |v, _, _, cx| { v.cal_year = Local::now().year(); cx.notify(); }))),
                    );
                let mut rows = v_flex().id("ov-cal-grid").gap_2();
                for r in 0..3 {
                    let mut row = h_flex().gap_3().id(ElementId::Name(format!("ov-cal-row-{}", r).into()));
                    for c in 0..4 {
                        let mc = &months[r * 4 + c];
                        let border_col = if mc.is_current_month { tinted(0x5fc8f5, 0.5) } else { border_c() };
                        let mut mc_card = div().flex_1().rounded(px(6.)).border_1().border_color(border_col).bg(card_bg()).p_2().flex().flex_col().gap_1()
                            .child(Label::new(mc.label.clone()).text_xs().text_color(text_c()).id(ElementId::Name(format!("cal-mtitle-{}-{}", self.cal_year, mc.month).into())));
                        let mut wrow = h_flex().gap_0();
                        for (wi, wname) in WEEK_DAYS.iter().enumerate() {
                            let col = if wi == 0 || wi == 6 { color(0xfb7185) } else { muted_c() };
                            wrow = wrow.child(div().flex_1().flex().justify_center().text_xs().text_color(col).child(*wname));
                        }
                        mc_card = mc_card.child(wrow);
                        for (week_i, chunk) in mc.cells.chunks(7).enumerate() {
                            let mut wk = h_flex().gap_0().id(ElementId::Name(format!("cal-wk-{}-{}-{}", self.cal_year, mc.month, week_i).into()));
                            for cell in chunk {
                                let cv: gpui_kit::AnyElement = match cell {
                                    Some(dc) => {
                                        let cell_date = NaiveDate::from_ymd_opt(self.cal_year, mc.month, dc.day)
                                            .unwrap_or(today);
                                        let cell_id = ElementId::Name(
                                            format!("ov-cal-day-{}-{}-{}", self.cal_year, mc.month, dc.day).into(),
                                        );
                                        let bg_col = if dc.is_today {
                                            color(0x0ea5e9)
                                        } else if dc.is_holiday {
                                            tinted(0xef4444, 0.16)
                                        } else {
                                            card_bg()
                                        };
                                        let txt_col: gpui_kit::Hsla = if dc.is_today { color(0xffffff) } else if dc.is_holiday { color(0xef4444) } else if dc.is_weekend { color(0xfb7185) } else { text_c() };
                                        let sub_col: gpui_kit::Hsla = if dc.is_today { color(0xffffff) } else if dc.is_holiday { color(0xef4444) } else { muted_c() };
                                        div().id(cell_id).flex_1().h(px(26.)).rounded(px(3.)).bg(bg_col)
                                            .flex().flex_col().items_center().justify_center()
                                            .on_click(cx.listener(move |v, _, _, cx| v.open_almanac(cell_date, cx)))
                                            .child(div().text_xs().text_color(txt_col).child(dc.day.to_string()))
                                            .child(div().text_xs().text_color(sub_col).child(dc.lunar_label.clone()))
                                            .into_any_element()
                                    }
                                    None => div().flex_1().h(px(26.)).into_any_element(),
                                };
                                wk = wk.child(cv);
                            }
                            mc_card = mc_card.child(wk);
                        }
                        row = row.child(mc_card);
                    }
                    rows = rows.child(row);
                }
                card("ov-calendar-card").rounded(px(12.)).p_3().flex().flex_col().child(header).child(rows)
            });

        let page = page.when(self.last_error.is_some(), |p| {
            p.child(
                div()
                    .id("overview-error")
                    .text_xs()
                    .text_color(color(ERROR_HEX))
                    .child(self.last_error.clone().unwrap_or_default()),
            )
        });

        let root = div().size_full().relative().child(page);

        let almanac_modal = self.almanac_day.and_then(|date| {
            let al = lookup_almanac(date)?;
            let badge = |id: String, text: String, tint: u32| {
                div()
                    .id(ElementId::Name(id.into()))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(tinted(tint, 0.14))
                    .text_xs()
                    .text_color(color(tint))
                    .child(text)
            };
            let chips = |prefix: &str, joined: &str, tint: u32| -> Vec<gpui_kit::Stateful<gpui_kit::Div>> {
                let empty = joined.is_empty();
                let items: Vec<String> = if empty {
                    vec![String::new()]
                } else {
                    joined.split('、').map(|s| s.to_string()).collect()
                };
                items.into_iter().enumerate().map(|(i, item)| {
                    let text = if empty {
                        if prefix == "yi" { "诸事不宜".to_string() } else { "无忌".to_string() }
                    } else {
                        item
                    };
                    badge(format!("ov-alm-{}-{}", prefix, i), text, tint)
                }).collect()
            };
            let mut badges_row = h_flex().id("ov-almanac-ganzhi").gap_1().flex_wrap();
            for (i, text) in [
                format!("{}年", al.year_gan_zhi),
                format!("{}月", al.month_gan_zhi),
                format!("{}日", al.day_gan_zhi),
                format!("{}年", al.zodiac),
                al.constellation.clone(),
                format!("纳音 {}", al.na_yin),
            ].into_iter().enumerate() {
                badges_row = badges_row.child(badge(format!("ov-alm-badge-{}", i), text, 0x5fc8f5));
            }
            let mut yi_row = h_flex().id("ov-almanac-yi").gap_1().flex_wrap();
            for c in chips("yi", &al.yi, 0x10b981) {
                yi_row = yi_row.child(c);
            }
            let mut ji_row = h_flex().id("ov-almanac-ji").gap_1().flex_wrap();
            for c in chips("ji", &al.ji, 0xef4444) {
                ji_row = ji_row.child(c);
            }
            let mut time_row = h_flex().id("ov-almanac-times").gap_1().flex_wrap();
            for (i, luck) in al.time_luck.iter().enumerate() {
                let tint = if luck == "吉" { 0x10b981 } else if luck == "凶" { 0xef4444 } else { 0xf59e0b };
                time_row = time_row.child(
                    div().id(ElementId::Name(format!("ov-alm-time-{}", i).into()))
                        .w(px(96.)).px(px(6.)).py(px(2.)).rounded(px(4.))
                        .bg(tinted(0x8b99ad, 0.1)).flex().justify_between()
                        .child(div().text_xs().text_color(text_c()).child(ALMANAC_TIME_LABELS[i]))
                        .child(div().text_xs().text_color(color(tint)).child(luck.clone())),
                );
            }
            let mut body = v_flex()
                .id("ov-almanac-body")
                .w_full().gap_3().px(px(24.)).py(px(18.)).max_h(px(560.)).overflow_y_scroll();
            body = body.child(
                h_flex().w_full().gap_3()
                    .child(
                        div().flex_1().rounded(px(8.)).p_3().bg(tinted(0x8b99ad, 0.1))
                            .child(div().text_xs().text_color(muted_c()).child("公历"))
                            .child(div().text_sm().text_color(text_c()).child(al.solar_str.clone())),
                    )
                    .child(
                        div().flex_1().rounded(px(8.)).p_3().bg(tinted(0x8b99ad, 0.1))
                            .child(div().text_xs().text_color(muted_c()).child("农历"))
                            .child(div().text_sm().text_color(text_c()).child(al.lunar_str.clone())),
                    ),
            );
            body = body.child(badges_row);
            if !al.jie_qi.is_empty() || !al.festivals.is_empty() {
                let mut row = h_flex().id("ov-almanac-jq-fest").gap_2().flex_wrap();
                if !al.jie_qi.is_empty() {
                    row = row.child(badge("ov-alm-jieqi".into(), format!("📌 节气：{}", al.jie_qi), 0x0ea5e9));
                }
                if !al.festivals.is_empty() {
                    row = row.child(badge("ov-alm-festivals".into(), format!("🎉 节日：{}", al.festivals), 0x10b981));
                }
                body = body.child(row);
            }
            body = body.child(
                h_flex().id("ov-almanac-yi-ji").w_full().gap_3()
                    .child(
                        div().flex_1()
                            .child(div().text_xs().text_color(color(0x10b981)).child("✅ 宜"))
                            .child(yi_row),
                    )
                    .child(
                        div().flex_1()
                            .child(div().text_xs().text_color(color(0xef4444)).child("❌ 忌"))
                            .child(ji_row),
                    ),
            );
            body = body.child(
                div().id("ov-almanac-details").w_full().rounded(px(8.)).p_3()
                    .bg(tinted(0x8b99ad, 0.1)).flex().flex_col().gap_1()
                    .child(div().text_xs().text_color(text_c()).child(format!("彭祖百忌：{}", al.pengzu)))
                    .child(div().text_xs().text_color(text_c()).child(format!("冲煞：{}", al.chong_sha)))
                    .child(div().text_xs().text_color(text_c()).child(format!(
                        "吉神方位：喜神{} / 福神{} / 财神{}", al.gods_xi, al.gods_fu, al.gods_cai
                    )))
                    .child(div().text_xs().text_color(text_c()).child(format!(
                        "二十八宿：{}（{}）", al.xiu, al.xiu_luck
                    ))),
            );
            body = body.child(
                v_flex().gap_1()
                    .child(div().text_xs().text_color(muted_c()).child("⏰ 时辰吉凶"))
                    .child(time_row),
            );
            let modal = modal_card("ov-almanac-modal").w(px(640.))
                .child(modal_header(
                    modal_title(format!("{}年{}月{}日 黄历", date.year(), date.month(), date.day())),
                    modal_close_btn("ov-almanac-close-x")
                        .on_click(cx.listener(|v, _, _, cx| v.close_almanac(cx))),
                ))
                .child(body)
                .child(modal_footer(
                    primary_btn("ov-almanac-close").label("关闭")
                        .on_click(cx.listener(|v, _, _, cx| v.close_almanac(cx))),
                ));
            Some(modal_overlay("ov-almanac-overlay", modal))
        });

        if let Some(ov) = almanac_modal {
            root.child(ov)
        } else if self.show_quick_todo {
            let quick_empty = self.quick_input.read(cx).value().trim().is_empty();
            let modal = card("ov-quick-todo-modal")
                .w(px(480.))
                .rounded(px(12.))
                .flex()
                .flex_col()
                .gap_3()
                .px(px(24.))
                .py(px(20.))
                .child(
                    h_flex().justify_between().items_center()
                        .child(
                            Label::new("添加待办")
                                .text_lg()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(text_c())
                                .id("ov-quick-todo-title"),
                        )
                        .child(
                            Button::new("ov-quick-todo-close")
                                .ghost()
                                .xsmall()
                                .label("×")
                                .on_click(cx.listener(|v, _, _, cx| v.close_quick_todo(cx))),
                        ),
                )
                .child(
                    v_flex().gap_1()
                        .child(
                            Input::new(&self.quick_input).id("ov-quick-todo-input"),
                        ),
                )
                .child(
                    h_flex().gap_2().items_center()
                        .child(self.d_quick_priority.element("ov-quick-priority", 150.))
                        .child(self.d_quick_project.element("ov-quick-project", 274.)),
                )
                .when(!self.form_error.is_empty(), |m| {
                    m.child(
                        div()
                            .id("ov-quick-todo-error")
                            .text_xs()
                            .text_color(color(ERROR_HEX))
                            .child(self.form_error.clone()),
                    )
                })
                .child(
                    h_flex().justify_end().gap_2().pt_1()
                        .child(
                            Button::new("ov-quick-todo-cancel")
                                .ghost()
                                .small()
                                .label("取消")
                                .on_click(cx.listener(|v, _, _, cx| v.close_quick_todo(cx))),
                        )
                        .child(
                            Button::new("ov-quick-todo-submit")
                                .primary()
                                .small()
                                .label("添加")
                                .disabled(quick_empty)
                                .on_click(cx.listener(|v, _, _, cx| v.submit_quick_todo(cx))),
                        ),
                );
            root.child(modal_overlay("ov-quick-todo-overlay", modal))
        } else {
            root
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aggregates_real_core_shapes() {
        let todos = json!([
            {"id": "1", "text": "a", "completed": false, "priority": "high", "dueDate": "2026-12-28", "tag": "dev"},
            {"id": "2", "text": "b", "completed": true, "priority": "medium", "dueDate": "", "tag": ""},
            {"id": "3", "text": "c", "completed": false, "priority": "low", "dueDate": "2027-01-01", "tag": ""}
        ]);
        let servers = json!([{"id": "s1", "name": "local"}]);
        let stats = parse_overview_stats(&todos, &servers, 2, 0, 0, 0, "2026-12-28").unwrap();
        assert_eq!(stats.todo_total, 3);
        assert_eq!(stats.todo_open, 2);
        assert_eq!(stats.todo_completed, 1);
        assert_eq!(stats.todo_due_today_or_overdue, 1);
        assert_eq!(stats.server_count, 1);
        assert_eq!(stats.db_connection_count, 2);
        assert_eq!(stats.project_count, 0);
        assert_eq!(stats.alert_today, 0);
        assert!(parse_overview_stats(&json!({}), &servers, 0, 0, 0, 0, "2026-12-28").is_err());
    }

    #[test]
    fn greeting_matches_original_buckets() {
        assert_eq!(greeting_for_hour(0), "夜深了，注意休息");
        assert_eq!(greeting_for_hour(5), "夜深了，注意休息");
        assert_eq!(greeting_for_hour(6), "早上好，新的一天开始了");
        assert_eq!(greeting_for_hour(8), "早上好，新的一天开始了");
        assert_eq!(greeting_for_hour(9), "上午好");
        assert_eq!(greeting_for_hour(12), "中午好");
        assert_eq!(greeting_for_hour(14), "下午好");
        assert_eq!(greeting_for_hour(18), "晚上好");
        assert_eq!(greeting_for_hour(21), "晚上好");
        assert_eq!(greeting_for_hour(22), "夜深了，注意休息");
    }

    #[test]
    fn chinese_date_label_matches_locale_output() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        assert_eq!(chinese_date_label(d), "12月30日星期三");
    }

    #[test]
    fn due_date_labels_match_dashboard_format() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        assert_eq!(format_due_date("2026-12-30", today), "今天");
        assert_eq!(format_due_date("2026-12-31", today), "明天");
        assert_eq!(format_due_date("2026-12-29", today), "已过期");
        assert_eq!(format_due_date("2027-01-01", today), "2天后");
        assert_eq!(format_due_date("", today), "");
    }

    #[test]
    fn relative_time_labels_match_dashboard_format() {
        let now = Local.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap();
        assert_eq!(format_relative_time_at("2026-12-30 11:59:30", now), "刚刚");
        assert_eq!(format_relative_time_at("2026-12-30 11:50:00", now), "10分钟前");
        assert_eq!(format_relative_time_at("2026-12-30 09:00:00", now), "3小时前");
        assert_eq!(format_relative_time_at("2026-12-28 12:00:00", now), "2天前");
        assert_eq!(format_relative_time_at("2026-12-20 12:00:00", now), "2026/12/20");
    }

    #[test]
    fn recent_todos_filters_completed_sorts_priority_and_limits_ten() {
        let mut todos = Vec::new();
        for i in 0..12 {
            todos.push(TodoItem {
                id: format!("l{}", i),
                text: format!("low {}", i),
                completed: false,
                priority: "low".into(),
                due_date: String::new(),
                tag: String::new(),
                created_at: format!("2026-12-30T10:{:02}:00Z", i),
                description: String::new(),
                order_num: i as i64,
                repeat_type: String::new(),
                repeat_interval: 1,
                repeat_end_date: String::new(),
                project_id: String::new(),
            });
        }
        todos.push(TodoItem {
            id: "done".into(),
            text: "finished".into(),
            completed: true,
            priority: "high".into(),
            due_date: String::new(),
            tag: String::new(),
            created_at: "2026-12-30T11:00:00Z".into(),
            description: String::new(),
            order_num: 20,
            repeat_type: String::new(),
            repeat_interval: 1,
            repeat_end_date: String::new(),
            project_id: String::new(),
        });
        todos.push(TodoItem {
            id: "high".into(),
            text: "urgent".into(),
            completed: false,
            priority: "high".into(),
            due_date: String::new(),
            tag: String::new(),
            created_at: "2026-12-30T09:00:00Z".into(),
            description: String::new(),
            order_num: 21,
            repeat_type: String::new(),
            repeat_interval: 1,
            repeat_end_date: String::new(),
            project_id: String::new(),
        });
        let out = recent_open_todos(todos);
        assert_eq!(out.len(), 10);
        assert_eq!(out[0].id, "high");
        assert!(out.iter().all(|t| !t.completed));
    }

    #[test]
    fn top_projects_sorts_progress_and_skips_zero() {
        let projects = vec![
            ProjectOption { id: "p1".into(), name: "A".into(), color: "#111111".into() },
            ProjectOption { id: "p2".into(), name: "B".into(), color: "#222222".into() },
            ProjectOption { id: "p3".into(), name: "C".into(), color: "#333333".into() },
        ];
        let stats = json!([
            {"projectId": "p1", "total": 4, "completed": 1},
            {"projectId": "p2", "total": 2, "completed": 2},
            {"projectId": "p3", "total": 3, "completed": 0}
        ]);
        let top = top_projects_from_stats(&stats, &projects);
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].id, "p2");
        assert_eq!(top[1].id, "p1");
        assert_eq!(top[0].progress, 100.0);
    }

    #[test]
    fn deploys_parse_config_name_fallback_and_dots() {
        let raw = json!([
            {"id": "d1", "status": "success", "configName": "订单服务", "createdAt": "2026-12-30T10:00:00Z"},
            {"id": "d2", "status": "failed", "configName": null, "createdAt": "2026-12-30T09:00:00Z"}
        ]);
        let rows = parse_deploy_logs(&raw);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].config_name, "订单服务");
        assert_eq!(rows[1].config_name, "未知配置");
        assert_eq!(parse_hex_color("#6366f1"), 0x6366f1);
    }
}
