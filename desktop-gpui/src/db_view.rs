//! M3 + M7 数据库浏览、tree-sitter SQL 编辑器、服务端分页 DataTable、表结构/历史/收藏/CSV。

use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::db_conn_state::{
    DbForm, parse_sqlite_index_list,
};
use super::db_history::{FavoriteEntry, HistoryEntry, LiteDbTools, export_result_to_csv};
use super::db_sql::{
    SchemaColumn, WriteRisk, WriteUnlock, check_read_only_sql, classify_write_sql, parse_count_result,
    parse_sqlite_table_info, schema_sql_for, wrap_count_sql, wrap_page_sql,
};
use super::db_state::{
    DbConnectionItem, QueryResult, parse_connections,
};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, DispatchPhase, ElementId, Entity, FocusHandle,
    IntoElement, KeyDownEvent, Render, SharedString, Window, canvas, div, px,
};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use supertool_core::commands_database;
use supertool_core::db_pool::DbConnectionConfig;

const DEFAULT_PAGE_SIZE: usize = 500;
const SQL_PLACEHOLDER: &str = "SELECT * FROM big_rows;";

/// 每个 SQL 查询标签独立的编辑器、结果表、分页状态与查询历史。
pub struct SqlTab {
    pub title: String,
    pub editor: Entity<EditorState>,
    pub result: Rc<RefCell<QueryResult>>,
    pub table_state: Entity<TableState<QueryTableDelegate>>,
    pub raw_sql: String,
    pub page: usize,
    pub total_count: Option<u64>,
    pub page_status: String,
    pub status: String,
    pub elapsed_ms: Option<u128>,
    pub limit_hint: Option<String>,
    pub query_running: bool,
    pub history: Vec<HistoryEntry>,
}

impl SqlTab {
    fn new(window: &mut Window, cx: &mut App, title: String) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .placeholder(SQL_PLACEHOLDER)
        });
        let result = Rc::new(RefCell::new(QueryResult::default()));
        let table_state = cx.new(|cx| {
            TableState::new(QueryTableDelegate::new(result.clone()), window, cx)
        });
        Self {
            title,
            editor,
            result,
            table_state,
            raw_sql: String::new(),
            page: 1,
            total_count: None,
            page_status: "尚未执行查询".to_string(),
            status: "就绪（默认只读；解锁写操作后需逐次确认）".to_string(),
            elapsed_ms: None,
            limit_hint: None,
            query_running: false,
            history: Vec::new(),
        }
    }
}

#[derive(Debug)]
enum DbDemoStep {
    Connect(String),
    Query(String),
    Count,
    Page(usize),
    Schema(String),
    ExportCsv,
    SaveFavorite,
    ToggleHistory,
}

pub struct QueryTableDelegate {
    result: Rc<RefCell<QueryResult>>,
}

impl QueryTableDelegate {
    pub fn new(result: Rc<RefCell<QueryResult>>) -> Self {
        Self { result }
    }
}

impl TableDelegate for QueryTableDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        self.result.borrow().columns.len()
    }

    fn rows_count(&self, _cx: &App) -> usize {
        self.result.borrow().rows.len()
    }

    fn column(&self, col_ix: usize, _cx: &App) -> Column {
        let result = self.result.borrow();
        let name = result.columns.get(col_ix).cloned().unwrap_or_default();
        let width = if result
            .rows
            .first()
            .and_then(|r| r.get(col_ix))
            .is_some_and(|v| v.is_blob())
        {
            px(260.)
        } else if col_ix == 0 {
            px(110.)
        } else {
            px(190.)
        };
        Column::new(name.clone(), name).width(width).resizable(true)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let result = self.result.borrow();
        let text = result.cell_display(row_ix, col_ix);
        let is_null = result.cell_is_null(row_ix, col_ix);
        let is_blob = result.cell_is_blob(row_ix, col_ix);
        let label = Label::new(text).id(ElementId::Name(format!("cell-label-{}-{}", row_ix, col_ix).into()));
        div()
            .id(ElementId::Name(format!("cell-{}-{}", row_ix, col_ix).into()))
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .px_2()
            .when(is_null, |this| this.text_color(gpui_kit::rgb(0x888899)))
            .when(is_blob, |this| this.text_color(gpui_kit::rgb(0x66aaff)))
            .child(label)
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _cx: &App) -> Option<SharedString> {
        Some(self.result.borrow().cell_display(row_ix, col_ix).into())
    }
}

pub struct DatabaseView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    connections: Vec<DbConnectionItem>,
    active_conn: Option<String>,
    active_db_type: String,
    tables: Vec<String>,
    tabs: Vec<SqlTab>,
    active_tab: usize,
    tab_counter: usize,
    write_unlock: Option<WriteUnlock>,
    pub(crate) confirm_unlock: bool,
    pending_write: Option<(String, WriteRisk)>,
    focus_handle: FocusHandle,
    status: String,
    page_size: usize,
    schema_table: Option<String>,
    schema_columns: Vec<SchemaColumn>,
    favorites: Vec<FavoriteEntry>,
    tools: Rc<RefCell<Option<LiteDbTools>>>,
    favorite_name: Option<Entity<InputState>>,
    show_history: bool,
    show_favorites: bool,
    csv_path: Option<String>,
    // 连接管理 CRUD（第二批 A）
    conn_form_open: bool,
    conn_form: DbForm,
    conn_name_input: Option<Entity<InputState>>,
    conn_type_input: Option<Entity<InputState>>,
    conn_host_input: Option<Entity<InputState>>,
    conn_port_input: Option<Entity<InputState>>,
    conn_user_input: Option<Entity<InputState>>,
    conn_password_input: Option<Entity<InputState>>,
    conn_dbname_input: Option<Entity<InputState>>,
    conn_path_input: Option<Entity<InputState>>,
    table_filter: String,
    table_filter_input: Option<Entity<InputState>>,
    conn_test_status: String,
    confirm_delete_conn: Option<String>,
    indexes: Vec<(String, bool, Vec<String>)>,
    demo_rx: Option<tokio::sync::mpsc::UnboundedReceiver<DbDemoStep>>,
}

impl DatabaseView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let first_tab = SqlTab::new(window, cx, "查询 1".into());
        let tools = LiteDbTools::open(bridge.core().app_dir()).ok();
        let mut view = Self {
            bridge,
            window: window.window_handle(),
            connections: Vec::new(),
            active_conn: None,
            active_db_type: "sqlite".into(),
            tables: Vec::new(),
            tabs: vec![first_tab],
            active_tab: 0,
            tab_counter: 1,
            write_unlock: None,
            confirm_unlock: false,
            pending_write: None,
            focus_handle: cx.focus_handle(),
            status: "正在读取隔离库的连接列表…".to_string(),
            page_size: DEFAULT_PAGE_SIZE,
            schema_table: None,
            schema_columns: Vec::new(),
            favorites: Vec::new(),
            tools: Rc::new(RefCell::new(tools)),
            favorite_name: None,
            show_history: false,
            show_favorites: false,
            csv_path: None,
            conn_form_open: false,
            conn_form: DbForm::default(),
            conn_name_input: None,
            conn_type_input: None,
            conn_host_input: None,
            conn_port_input: None,
            conn_user_input: None,
            conn_password_input: None,
            conn_dbname_input: None,
            conn_path_input: None,
            table_filter: String::new(),
            table_filter_input: None,
            conn_test_status: String::new(),
            confirm_delete_conn: None,
            indexes: Vec::new(),
            demo_rx: None,
        };
        view.load_connections(cx);
        view.reload_tools(cx);
        if std::env::var("SUPERTOOL_LITE_M3_DEMO").is_ok()
            || std::env::var("SUPERTOOL_LITE_M7_DEMO").is_ok()
        {
            view.start_demo(cx);
        } else if std::env::var("SUPERTOOL_LITE_ALIGN2_DEMO").as_deref() == Ok("db-test") {
            let handle = cx.entity().clone();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(2500));
                let _ = tx.send(());
            });
            App::spawn(cx, async move |app| {
                if rx.recv().await.is_some() {
                    app.update(|cx| {
                        let _ = handle.update(cx, |v, cx| v.demo_connect_and_test(cx));
                    });
                }
            }).detach();
        }
        view
    }

    fn start_demo(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.demo_rx = Some(rx);
        std::thread::Builder::new()
            .name("supertool-lite-m7-demo".into())
            .spawn(move || {
                use std::time::Duration;
                let steps: Vec<(u64, DbDemoStep)> = if std::env::var("SUPERTOOL_LITE_M7_DEMO").is_ok() {
                    vec![
                        (600, DbDemoStep::Connect("lite-sqlite-testdata".into())),
                        (1200, DbDemoStep::Schema("big_rows".into())),
                        (1200, DbDemoStep::Query("SELECT * FROM big_rows".into())),
                        (1200, DbDemoStep::Count),
                        (1200, DbDemoStep::Page(50)),
                        (1500, DbDemoStep::ExportCsv),
                        (1000, DbDemoStep::SaveFavorite),
                        (1000, DbDemoStep::ToggleHistory),
                    ]
                } else {
                    vec![
                        (600, DbDemoStep::Connect("lite-sqlite-testdata".into())),
                        (1800, DbDemoStep::Query("SELECT * FROM big_rows LIMIT 1000".into())),
                        (2500, DbDemoStep::Query("SELECT * FROM big_rows LIMIT 100000".into())),
                        (1500, DbDemoStep::Page(2)),
                    ]
                };
                for (delay, step) in steps {
                    std::thread::sleep(Duration::from_millis(delay));
                    if tx.send(step).is_err() {
                        break;
                    }
                }
            })
            .ok();
        let handle = cx.entity().clone();
        App::spawn(cx, async move |app| {
            let rx = app.update(|cx| handle.update(cx, |view, _| view.demo_rx.take()));
            let Some(mut rx) = rx else { return };
            while let Some(step) = rx.recv().await {
                app.update(|cx| {
                    let _ = handle.update(cx, |view, cx| match step {
                        DbDemoStep::Connect(id) => view.connect(id, cx),
                        DbDemoStep::Query(sql) => {
                            view.set_editor_sql(sql, cx);
                            view.run_query(cx);
                        }
                        DbDemoStep::Count => view.count_total(cx),
                        DbDemoStep::Page(p) => view.goto_page(p, cx),
                        DbDemoStep::Schema(t) => view.show_schema(&t, cx),
                        DbDemoStep::ExportCsv => view.export_csv(cx),
                        DbDemoStep::SaveFavorite => {
                            let fav_name = view.favorite_name.clone();
                            view.set_input_value(&fav_name, "大表分页", cx);
                            view.save_favorite(cx);
                            view.show_favorites = true;
                            view.show_history = false;
                        }
                        DbDemoStep::ToggleHistory => {
                            view.show_history = true;
                            view.show_favorites = false;
                            cx.notify();
                        }
                    });
                });
            }
        })
        .detach();
    }

    pub fn demo_setup_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connect("c1".into(), cx);
        let editor = self.tab().editor.clone();
        editor.update(cx, |s, cx| s.set_value("SELECT name, type, path FROM db_connections".to_string(), window, cx));
        self.tab_counter += 1;
        let title = format!("查询 {}", self.tab_counter);
        self.tabs.push(SqlTab::new(window, cx, title));
        self.active_tab = self.tabs.len() - 1;
        let editor = self.tab().editor.clone();
        editor.update(cx, |s, cx| s.set_value("SELECT * FROM todos LIMIT 20".to_string(), window, cx));
        self.active_tab = 0;
        cx.notify();
    }

    fn tab(&self) -> &SqlTab {
        &self.tabs[self.active_tab.min(self.tabs.len() - 1)]
    }

    fn tab_mut(&mut self) -> &mut SqlTab {
        let idx = self.active_tab.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }

    pub fn add_tab(&mut self, cx: &mut Context<Self>) {
        let window = self.window;
        self.tab_counter += 1;
        let title = format!("查询 {}", self.tab_counter);
        let tab = window.update(cx, |_, window, cx| SqlTab::new(window, cx, title)).ok();
        if let Some(tab) = tab {
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
            self.status = format!("已新建查询标签：{}（独立 SQL / 结果 / 历史）", self.tabs[self.active_tab].title);
            cx.notify();
        }
    }

    pub fn select_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx < self.tabs.len() {
            self.active_tab = idx;
            cx.notify();
        }
    }

    pub fn close_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            self.status = "至少保留一个查询标签".into();
            cx.notify();
            return;
        }
        if idx < self.tabs.len() {
            self.tabs.remove(idx);
            self.active_tab = self.active_tab.min(self.tabs.len() - 1);
            cx.notify();
        }
    }

    fn set_editor_sql(&mut self, sql: String, cx: &mut Context<Self>) {
        let window = self.window;
        let editor = self.tab().editor.clone();
        let _ = window.update(cx, |_, window, cx| {
            editor.update(cx, |state, cx| state.set_value(sql, window, cx));
        });
    }

    fn set_input_value(
        &mut self,
        input: &Option<Entity<InputState>>,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = input.as_ref() else { return };
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        });
    }

    pub fn reload_tools(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.tools.borrow().as_ref() {
            let history = t.list_history().unwrap_or_default();
            self.favorites = t.list_favorites().unwrap_or_default();
            for tab in &mut self.tabs {
                tab.history = history.clone();
            }
        }
        cx.notify();
    }

    pub fn load_connections(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            |core| async move {
                let settings_conns = core.get_db_connections().await.unwrap_or_else(|_| serde_json::json!([]));
                let rows = core.db_read(|conn| {
                    let mut stmt = conn
                        .prepare("SELECT id, name, type, host, port, username, dbName, path FROM db_connections ORDER BY createdAt")
                        .map_err(|e| e.to_string())?;
                    let rows = stmt
                        .query_map([], |row| {
                            Ok(json!({
                                "id": row.get::<_, String>("id")?,
                                "name": row.get::<_, String>("name")?,
                                "type": row.get::<_, String>("type")?,
                                "host": row.get::<_, String>("host")?,
                                "port": row.get::<_, i64>("port")?,
                                "username": row.get::<_, String>("username")?,
                                "dbName": row.get::<_, Option<String>>("dbName")?,
                                "path": row.get::<_, Option<String>>("path")?,
                            }))
                        })
                        .map_err(|e| e.to_string())?;
                    let out: Result<Vec<serde_json::Value>, _> = rows.collect();
                    out.map_err(|e| e.to_string())
                })?;
                let mut merged = rows?;
                if let Some(arr) = settings_conns.as_array() {
                    for item in arr {
                        let id = item.get("id").and_then(serde_json::Value::as_str).unwrap_or("");
                        if !id.is_empty() && !merged.iter().any(|r| r.get("id").and_then(serde_json::Value::as_str) == Some(id)) {
                            merged.push(item.clone());
                        }
                    }
                }
                Ok(serde_json::Value::Array(merged))
            },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok(value) => match parse_connections(&value) {
                        Ok(connections) => {
                            this.status = if connections.is_empty() {
                                "隔离库暂无数据库连接".to_string()
                            } else {
                                format!("已加载 {} 条数据库连接", connections.len())
                            };
                            this.connections = connections;
                            cx.notify();
                        }
                        Err(e) => {
                            this.status = format!("解析连接失败: {}", e);
                            cx.notify();
                        }
                    },
                    Err(e) => {
                        this.status = format!("读取连接失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn connect(&mut self, id: String, cx: &mut Context<Self>) {
        self.status = format!("正在连接 {}…", id);
        self.active_conn = None;
        self.tables.clear();
        self.write_unlock = None;
        self.pending_write = None;
        {
            let tab = self.tab_mut();
            tab.total_count = None;
            tab.page = 1;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let cfg = core.db_read(|conn| {
                    conn.query_row(
                        "SELECT id, name, type, host, port, username, password, dbName, dbIndex, path FROM db_connections WHERE id = ?1",
                        rusqlite::params![id],
                        |row| {
                            Ok(DbConnectionConfig {
                                id: row.get("id")?,
                                name: row.get("name")?,
                                db_type: row.get("type")?,
                                host: row.get("host")?,
                                port: row.get("port")?,
                                username: row.get("username")?,
                                password: row
                                    .get::<_, Option<String>>("password")?
                                    .filter(|p| !p.is_empty())
                                    .map(|p| supertool_core::encryption::try_decrypt_password(&p)),
                                db_name: row.get("dbName")?,
                                db_index: row.get("dbIndex")?,
                                path: row.get("path")?,
                            })
                        },
                    )
                    .map_err(|e| format!("读取连接配置失败: {}", e))
                })?;
                let cfg = cfg?;
                let conn_id = cfg.id.clone();
                let db_type = cfg.db_type.clone();
                commands_database::db_connect(cfg).await?;
                let tables = commands_database::db_get_tables(conn_id.clone(), String::new(), None).await?;
                Ok((conn_id, db_type, tables))
            },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok((conn_id, db_type, tables_json)) => {
                        this.active_conn = Some(conn_id.clone());
                        this.active_db_type = db_type;
                        this.tables = tables_json
                            .get("rows")
                            .and_then(serde_json::Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|row| {
                                        row.as_object()
                                            .and_then(|o| o.values().next())
                                            .and_then(serde_json::Value::as_str)
                                            .map(str::to_string)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        this.status = format!("已连接 {} · {} 张表", conn_id, this.tables.len());
                        cx.notify();
                    }
                    Err(e) => {
                        this.status = format!("连接失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    /// 读取编辑器 SQL 并做只读检查+服务端分页包装（M7 核心入口）。
    /// 若只读检查不通过且写解锁有效，则进入写确认流程（仍逐次确认，禁止多语句绕过）。
    pub fn run_selected_sql(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.active_tab;
        let selected = self.tabs[tab_idx].editor.read(cx).selected_text().to_string();
        let full = self.tabs[tab_idx].editor.read(cx).value().to_string();
        let sql = super::db_sql::selected_or_full_sql(&full, &selected);
        self.run_sql_impl(sql, cx);
    }

    pub fn run_query(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.active_tab;
        let raw = self.tabs[tab_idx].editor.read(cx).value().to_string();
        self.run_sql_impl(raw, cx);
    }

    fn run_sql_impl(&mut self, sql: String, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else {
            self.status = "请先选择一个数据库连接".to_string();
            cx.notify();
            return;
        };
        if check_read_only_sql(&sql).is_ok() {
            let tab = self.tab_mut();
            tab.raw_sql = sql;
            tab.page = 1;
            tab.total_count = None;
            self.execute_page(conn_id, cx);
            return;
        }
        // 默认只读拦截：检查是否已显式解锁写操作（会话级、5 分钟、切连接自动回落）
        let now = std::time::Instant::now();
        if !self.write_unlock.as_ref().is_some_and(|u| u.is_valid_for(&conn_id, now)) {
            self.write_unlock = None;
            let tab = self.tab_mut();
            *tab.result.borrow_mut() = QueryResult::default();
            tab.status = "只读保护拦截（需先点「解锁写操作」并确认风险）".to_string();
            tab.page_status = "只读保护拦截".to_string();
            self.status = "已拦截：默认只读，写操作需显式解锁".to_string();
            cx.notify();
            return;
        }
        // 解锁后仍严格禁止多语句绕过与逃逸关键字，并按风险分级逐次确认
        match classify_write_sql(&sql) {
            Err(e) => {
                let tab = self.tab_mut();
                *tab.result.borrow_mut() = QueryResult::default();
                tab.status = format!("安全拦截：{}", e);
                tab.page_status = "写语句安全拦截".to_string();
                self.status = format!("已拦截：{}", e);
                cx.notify();
            }
            Ok(risk) => {
                self.pending_write = Some((sql, risk));
                cx.notify();
            }
        }
    }

    pub fn request_write_unlock(&mut self, cx: &mut Context<Self>) {
        self.confirm_unlock = true;
        cx.notify();
    }

    pub fn confirm_write_unlock(&mut self, cx: &mut Context<Self>) {
        self.confirm_unlock = false;
        if let Some(conn_id) = self.active_conn.clone() {
            self.write_unlock = Some(WriteUnlock::new(conn_id, std::time::Instant::now()));
            self.status = "写操作已解锁（仅限当前连接 5 分钟；每次执行仍需确认，切换连接自动回落只读）".into();
        } else {
            self.status = "请先连接数据库再解锁写操作".into();
        }
        cx.notify();
    }

    pub fn lock_writes(&mut self, cx: &mut Context<Self>) {
        self.write_unlock = None;
        self.pending_write = None;
        self.status = "已回落只读模式".into();
        cx.notify();
    }

    pub fn confirm_write_execution(&mut self, cx: &mut Context<Self>) {
        let Some((sql, risk)) = self.pending_write.take() else { return };
        let Some(conn_id) = self.active_conn.clone() else { return };
        let now = std::time::Instant::now();
        if !self.write_unlock.as_ref().is_some_and(|u| u.is_valid_for(&conn_id, now)) {
            self.status = "写解锁已超时或连接已变更，已回落只读".into();
            cx.notify();
            return;
        }
        if classify_write_sql(&sql) != Ok(risk) {
            self.status = "写语句复核失败，已拦截".into();
            cx.notify();
            return;
        }
        let tab_idx = self.active_tab;
        self.status = format!("正在执行写 SQL（{}）…", if risk == WriteRisk::HighRisk { "高危强确认" } else { "逐次确认" });
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let origin_sql = sql.clone();
        let conn_for_history = conn_id.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let result = commands_database::db_execute_write(conn_id, sql).await;
                Ok((result, started.elapsed()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Some(tab) = this.tabs.get_mut(tab_idx) {
                        match res {
                            Ok((Ok(value), elapsed)) => {
                                let rows = value.get("rows").and_then(serde_json::Value::as_array).map(|r| r.len()).unwrap_or(0);
                                tab.status = format!("写 SQL 执行成功 · 返回 {} 行 · {} ms", rows, elapsed.as_millis());
                                tab.page_status = "写操作已执行".to_string();
                                *tab.result.borrow_mut() = QueryResult::from_json(&value).unwrap_or_default();
                                tab.table_state.update(cx, |state, cx| state.refresh(cx));
                                if let Some(tools) = this.tools.borrow().as_ref() {
                                    let _ = tools.add_history(&origin_sql, &conn_for_history, elapsed.as_millis(), rows);
                                }
                                this.reload_tools(cx);
                                this.load_connections(cx);
                            }
                            Ok((Err(e), elapsed)) => {
                                tab.status = format!("写 SQL 失败: {}（{} ms）", e, elapsed.as_millis());
                                tab.page_status = "写操作失败".to_string();
                            }
                            Err(e) => tab.status = format!("桥接错误: {}", e),
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn execute_page(&mut self, conn_id: String, cx: &mut Context<Self>) {
        let tab_idx = self.active_tab;
        let page = self.tabs[tab_idx].page;
        let sql = match wrap_page_sql(&self.tabs[tab_idx].raw_sql, self.page_size, (page - 1) * self.page_size) {
            Ok(s) => s,
            Err(e) => {
                self.tabs[tab_idx].status = format!("分页 SQL 生成失败: {}", e);
                cx.notify();
                return;
            }
        };
        self.tabs[tab_idx].query_running = true;
        self.tabs[tab_idx].status = format!("正在执行第 {} 页查询…", page);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let origin_sql = self.tabs[tab_idx].raw_sql.clone();
        let conn_for_history = conn_id.clone();
        let page_size = self.page_size;
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let result = commands_database::db_query(conn_id, sql).await;
                let elapsed = started.elapsed();
                Ok((result, elapsed))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(tab) = this.tabs.get_mut(tab_idx) else { return };
                    tab.query_running = false;
                    match res {
                        Ok((Ok(value), elapsed)) => match QueryResult::from_json(&value) {
                            Ok(qr) => {
                                let count = qr.rows.len();
                                let cols = qr.columns.len();
                                *tab.result.borrow_mut() = qr;
                                tab.table_state.update(cx, |state, cx| state.refresh(cx));
                                tab.elapsed_ms = Some(elapsed.as_millis());
                                tab.status = format!("查询成功 · 本页 {} 行 × {} 列 · {} ms", count, cols, elapsed.as_millis());
                                tab.page_status = match tab.total_count {
                                    Some(total) => format!(
                                        "第 {} 页（本页 {} 行 / 共 {} 行 · 每页 {} 行）",
                                        tab.page, count, total, page_size
                                    ),
                                    None => format!(
                                        "已加载第 {} 页（本页 {} 行 · 每页 {} 行，未统计总数）",
                                        tab.page, count, page_size
                                    ),
                                };
                                tab.limit_hint = Some("服务端分页保护（只读查询）".to_string());
                                if let Some(tools) = this.tools.borrow().as_ref() {
                                    let _ = tools.add_history(&origin_sql, &conn_for_history, elapsed.as_millis(), count);
                                }
                                this.reload_tools(cx);
                            }
                            Err(e) => {
                                *tab.result.borrow_mut() = QueryResult::default();
                                tab.table_state.update(cx, |state, cx| state.refresh(cx));
                                tab.status = format!("解析查询结果失败: {}", e);
                                tab.elapsed_ms = None;
                            }
                        },
                        Ok((Err(e), elapsed)) => {
                            *tab.result.borrow_mut() = QueryResult {
                                error: Some(e.clone()),
                                ..Default::default()
                            };
                            tab.table_state.update(cx, |state, cx| state.refresh(cx));
                            tab.elapsed_ms = Some(elapsed.as_millis());
                            tab.status = format!("SQL 错误: {}", e);
                            tab.page_status = "查询失败".to_string();
                        }
                        Err(e) => tab.status = format!("桥接错误: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn count_total(&mut self, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else { return };
        let tab_idx = self.active_tab;
        let sql = match wrap_count_sql(&self.tabs[tab_idx].raw_sql) {
            Ok(s) => s,
            Err(e) => {
                self.tabs[tab_idx].status = format!("统计失败: {}", e);
                cx.notify();
                return;
            }
        };
        self.tabs[tab_idx].status = "正在统计总行数…".to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let page_size = self.page_size;
        bridge.request(
            cx,
            move |_core| async move { commands_database::db_query(conn_id, sql).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(tab) = this.tabs.get_mut(tab_idx) else { return };
                    match res {
                        Ok(value) => {
                            tab.total_count = parse_count_result(&value);
                            tab.status = match tab.total_count {
                                Some(n) => format!("总行数: {}", n),
                                None => "无法解析总行数".to_string(),
                            };
                            let count = tab.result.borrow().rows.len();
                            tab.page_status = match tab.total_count {
                                Some(total) => format!(
                                    "第 {} 页（本页 {} 行 / 共 {} 行 · 每页 {} 行）",
                                    tab.page, count, total, page_size
                                ),
                                None => tab.page_status.clone(),
                            };
                        }
                        Err(e) => tab.status = format!("统计失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn goto_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let tab_idx = self.active_tab;
        if self.tabs[tab_idx].raw_sql.is_empty() {
            return;
        }
        let max_page = self.tabs[tab_idx]
            .total_count
            .map(|t| (t as usize).div_ceil(self.page_size).max(1))
            .unwrap_or(usize::MAX);
        self.tabs[tab_idx].page = page.max(1).min(max_page);
        if let Some(conn_id) = self.active_conn.clone() {
            self.execute_page(conn_id, cx);
        }
    }

    pub fn set_page_size(&mut self, size: usize, cx: &mut Context<Self>) {
        self.page_size = size;
        self.goto_page(1, cx);
    }

    pub fn insert_table_sql(&mut self, table: &str, cx: &mut Context<Self>) {
        let sql = format!("SELECT * FROM \"{}\"", table.replace('"', "\"\""));
        self.set_editor_sql(sql, cx);
        self.run_query(cx);
    }

    pub fn show_schema(&mut self, table: &str, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else {
            self.status = "请先连接数据库".to_string();
            cx.notify();
            return;
        };
        let sql = match schema_sql_for(&self.active_db_type, table) {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                cx.notify();
                return;
            }
        };
        let db_type = self.active_db_type.clone();
        let table = table.to_string();
        self.schema_table = Some(table.clone());
        self.status = format!("正在读取 {} 表结构…", table);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move { commands_database::db_query(conn_id, sql).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(value) => {
                            this.schema_columns = if db_type == "sqlite" {
                                parse_sqlite_table_info(&value)
                            } else {
                                // MySQL/PG 结果列名不同，按行对象 key 做通用展示
                                value
                                    .get("rows")
                                    .and_then(serde_json::Value::as_array)
                                    .map(|rows| {
                                        rows.iter()
                                            .map(|r| {
                                                let obj = r.as_object();
                                                let name = obj
                                                    .and_then(|o| {
                                                        o.get("name")
                                                            .or_else(|| o.get("column_name"))
                                                            .or_else(|| o.get("Field"))
                                                    })
                                                    .and_then(serde_json::Value::as_str)
                                                    .unwrap_or_default()
                                                    .to_string();
                                                let type_name = obj
                                                    .and_then(|o| {
                                                        o.get("type")
                                                            .or_else(|| o.get("data_type"))
                                                            .or_else(|| o.get("Type"))
                                                    })
                                                    .and_then(serde_json::Value::as_str)
                                                    .unwrap_or_default()
                                                    .to_string();
                                                let pk = obj
                                                    .and_then(|o| o.get("pk").or_else(|| o.get("Key")))
                                                    .and_then(serde_json::Value::as_str)
                                                    .map(|s| s == "PRI")
                                                    .unwrap_or(false);
                                                let nullable = obj
                                                    .and_then(|o| o.get("nullable").or_else(|| o.get("is_nullable")))
                                                    .and_then(serde_json::Value::as_bool)
                                                    .unwrap_or(true);
                                                SchemaColumn {
                                                    name,
                                                    type_name,
                                                    pk,
                                                    nullable,
                                                }
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default()
                            };
                            this.status = format!("{} 表结构 · {} 列", table, this.schema_columns.len());
                        }
                        Err(e) => this.status = format!("读取表结构失败: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn load_indexes(&mut self, table: String, cx: &mut Context<Self>) {
        self.indexes.clear();
        let Some(conn_id) = self.active_conn.clone() else { return };
        if self.active_db_type != "sqlite" {
            return;
        }
        let sql = format!("PRAGMA index_list(\"{}\")", table.replace('"', "\"\""));
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move { commands_database::db_query(conn_id, sql).await },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Ok(value) = res {
                        this.indexes = parse_sqlite_index_list(&value)
                            .into_iter()
                            .map(|(name, unique)| (name, unique, Vec::new()))
                            .collect();
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn export_csv(&mut self, cx: &mut Context<Self>) {
        let csv = {
            let result = self.tab().result.borrow();
            export_result_to_csv(
                self.bridge.core().app_dir(),
                &result.columns,
                &result.rows,
            )
        };
        match csv {
            Ok(path) => {
                self.csv_path = Some(path.display().to_string());
                self.status = format!("CSV 已导出（UTF-8 BOM）: {}", path.display());
            }
            Err(e) => self.status = format!("CSV 导出失败: {}", e),
        }
        cx.notify();
    }

    pub fn save_favorite(&mut self, cx: &mut Context<Self>) {
        let name = self
            .favorite_name
            .as_ref()
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default();
        let sql = self.tab().editor.read(cx).value().to_string();
        let result = {
            let tools = self.tools.borrow();
            tools.as_ref().map(|t| t.add_favorite(&name, &sql))
        };
        match result {
            Some(Ok(())) => {
                let fav = self.favorite_name.clone();
                self.set_input_value(&fav, "", cx);
                self.status = format!("已收藏 SQL：{}", name.trim());
                self.reload_tools(cx);
            }
            Some(Err(e)) => self.status = format!("收藏失败: {}", e),
            None => self.status = "本地工具库未初始化".to_string(),
        }
        cx.notify();
    }

    pub fn delete_favorite(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(tools) = self.tools.borrow().as_ref()
            && let Err(e) = tools.delete_favorite(id)
        {
            self.status = format!("删除收藏失败: {}", e);
        }
        self.reload_tools(cx);
    }

    pub fn clear_history(&mut self, cx: &mut Context<Self>) {
        if let Some(tools) = self.tools.borrow().as_ref()
            && let Err(e) = tools.clear_history()
        {
            self.status = format!("清空历史失败: {}", e);
        }
        self.reload_tools(cx);
    }

    fn ensure_conn_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        if self.conn_name_input.is_none() {
            self.conn_name_input = Some(mk(window, cx, "连接名称"));
            self.conn_type_input = Some(mk(window, cx, "sqlite / mysql / postgres"));
            self.conn_host_input = Some(mk(window, cx, "主机"));
            self.conn_port_input = Some(mk(window, cx, "端口"));
            self.conn_user_input = Some(mk(window, cx, "用户名"));
            self.conn_password_input = Some(mk(window, cx, "密码（仅 core 加密保存）"));
            self.conn_dbname_input = Some(mk(window, cx, "默认库名"));
            self.conn_path_input = Some(mk(window, cx, "SQLite 文件路径"));
            self.table_filter_input = Some(mk(window, cx, "过滤表名…"));
            let filter_input = self.table_filter_input.clone().unwrap();
            cx.subscribe(&filter_input, |this, _input, event, cx| match event {
                InputEvent::Change => {
                    this.table_filter = this.table_filter_input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
                    cx.notify();
                }
                _ => {}
            }).detach();
        }
    }

    fn set_conn_input(&self, input: &Option<Entity<InputState>>, value: &str, cx: &mut Context<Self>) {
        let Some(input) = input.as_ref() else { return };
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| {
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        });
    }

    fn conn_input_value(&self, input: &Option<Entity<InputState>>, cx: &App) -> String {
        input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default()
    }

    pub fn demo_connect_and_test(&mut self, cx: &mut Context<Self>) {
        let first_id = self.connections.first().map(|c| c.id.clone());
        if let Some(id) = first_id {
            self.test_conn(id.clone(), cx);
            self.connect(id, cx);
        }
    }

    pub fn open_add_conn(&mut self, cx: &mut Context<Self>) {
        self.conn_form = DbForm { db_type: "sqlite".into(), ..Default::default() };
        self.fill_conn_form(cx);
        self.conn_form_open = true;
        self.confirm_delete_conn = None;
        cx.notify();
    }

    pub fn open_edit_conn(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(c) = self.connections.iter().find(|c| c.id == id).cloned() else { return };
        // 用 db_read 取完整配置构造表单（密码不回显）
        let cfg = self.bridge.core().db_read(|conn| {
            conn.query_row(
                "SELECT id, name, type, host, port, username, dbName, path FROM db_connections WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok(DbForm {
                    id: row.get(0)?, name: row.get(1)?, db_type: row.get(2)?,
                    host: row.get(3)?, port: row.get::<_, i64>(4)?.to_string(),
                    username: row.get(5)?, password: String::new(),
                    db_name: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    path: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                }),
            ).map_err(|e| e.to_string())
        }).ok().and_then(|r| r.ok());
        let Some(form) = cfg else { return };
        let _ = c;
        self.conn_form = form;
        self.fill_conn_form(cx);
        self.conn_form_open = true;
        cx.notify();
    }

    fn fill_conn_form(&mut self, cx: &mut Context<Self>) {
        let f = self.conn_form.clone();
        self.set_conn_input(&self.conn_name_input, &f.name, cx);
        self.set_conn_input(&self.conn_type_input, &f.db_type, cx);
        self.set_conn_input(&self.conn_host_input, &f.host, cx);
        self.set_conn_input(&self.conn_port_input, &f.port, cx);
        self.set_conn_input(&self.conn_user_input, &f.username, cx);
        self.set_conn_input(&self.conn_password_input, "", cx);
        self.set_conn_input(&self.conn_dbname_input, &f.db_name, cx);
        self.set_conn_input(&self.conn_path_input, &f.path, cx);
    }

    fn collect_conn_form(&mut self, cx: &mut Context<Self>) {
        self.conn_form.name = self.conn_input_value(&self.conn_name_input, cx);
        self.conn_form.db_type = self.conn_input_value(&self.conn_type_input, cx);
        self.conn_form.host = self.conn_input_value(&self.conn_host_input, cx);
        self.conn_form.port = self.conn_input_value(&self.conn_port_input, cx);
        self.conn_form.username = self.conn_input_value(&self.conn_user_input, cx);
        self.conn_form.password = self.conn_input_value(&self.conn_password_input, cx);
        self.conn_form.db_name = self.conn_input_value(&self.conn_dbname_input, cx);
        self.conn_form.path = self.conn_input_value(&self.conn_path_input, cx);
    }

    pub fn save_conn(&mut self, cx: &mut Context<Self>) {
        self.collect_conn_form(cx);
        let Ok(cfg) = self.conn_form.to_config() else {
            self.status = "连接表单校验失败：请检查名称/类型/主机/路径".to_string();
            cx.notify();
            return;
        };
        let is_edit = !self.conn_form.id.is_empty();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                CoreBridge::write_db_connection(&core, &cfg, is_edit).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.conn_form_open = !res.is_ok();
                    this.status = match res {
                        Ok(_) => "数据库连接已保存".to_string(),
                        Err(e) => format!("保存连接失败: {}", e),
                    };
                    this.load_connections(cx);
                });
            },
        );
    }

    pub fn delete_conn(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete_conn = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                CoreBridge::delete_db_connection(&core, &id).await?;
                let _ = supertool_core::commands_database::db_disconnect(id).await;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.status = match res {
                        Ok(_) => "数据库连接已删除".to_string(),
                        Err(e) => format!("删除连接失败: {}", e),
                    };
                    this.load_connections(cx);
                });
            },
        );
    }

    pub fn test_conn(&mut self, id: String, cx: &mut Context<Self>) {
        self.conn_test_status = format!("测试中… {}", id);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let start = Instant::now();
                let res = CoreBridge::test_db_connection(&core, &id).await;
                Ok((res, start.elapsed().as_millis()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    this.conn_test_status = match res {
                        Ok((Ok(()), ms)) => format!("连接成功（{} ms）", ms),
                        Ok((Err(e), ms)) => format!("连接失败（{} ms）: {}", ms, e),
                        Err(e) => format!("测试失败: {}", e),
                    };
                    this.status = this.conn_test_status.clone();
                    cx.notify();
                });
            },
        );
    }

    pub fn format_sql(&mut self, cx: &mut Context<Self>) {
        let sql = self.tab().editor.read(cx).value().to_string();
        let formatted = sqlformat::format(
            &sql,
            &sqlformat::QueryParams::None,
            &sqlformat::FormatOptions::default(),
        );
        self.set_editor_sql(formatted, cx);
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_conn_inputs(window, cx);
        let this = cx.entity().clone();
        let entity_handle = this.clone();
        let action_handle = this.clone();
        let connections = self.connections.clone();
        let tables = self.tables.iter().filter(|t| self.table_filter.is_empty() || t.to_lowercase().contains(&self.table_filter.to_lowercase())).cloned().collect::<Vec<_>>();
        let conn_test_status = self.conn_test_status.clone();
        let confirm_delete_conn = self.confirm_delete_conn.clone();
        let conn_form_open = self.conn_form_open;
        let active_conn = self.active_conn.clone();
        let active_tab = self.active_tab.min(self.tabs.len() - 1);
        let tab = &self.tabs[active_tab];
        let tab_titles: Vec<String> = self.tabs.iter().map(|t| t.title.clone()).collect();
        let unlock_active = self.write_unlock.as_ref().is_some_and(|u| {
            u.is_valid_for(&self.active_conn.clone().unwrap_or_default(), std::time::Instant::now())
        });
        let remaining_secs = self.write_unlock.as_ref()
            .map(|u| u.expires_at.saturating_duration_since(std::time::Instant::now()).as_secs())
            .unwrap_or(0);
        let pending_write = self.pending_write.clone();
        let confirm_unlock = self.confirm_unlock;
        let status = format!("{} · {}", self.status, tab.status);
        let elapsed = tab.elapsed_ms;
        let limit_hint = tab.limit_hint.clone();
        let running = tab.query_running;
        let editor = tab.editor.clone();
        let focus_handle = self.focus_handle.clone();
        let _page = tab.page;
        let page_size = self.page_size;
        let _total_count = tab.total_count;
        let page_status = tab.page_status.clone();
        let schema_table = self.schema_table.clone();
        let schema_columns = self.schema_columns.clone();
        let history = tab.history.clone();
        let favorites = self.favorites.clone();
        let show_history = self.show_history;
        let show_favorites = self.show_favorites;
        let csv_path = self.csv_path.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(canvas(
                |_, _, _| {},
                move |_, _, window, _cx| {
                    let run_handle = action_handle.clone();
                    window.on_key_event::<KeyDownEvent>(move |event, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && event.keystroke.modifiers.control
                            && event.keystroke.key == "enter"
                            && focus_handle.is_focused(window)
                        {
                            let _ = run_handle.update(cx, |view, cx| view.run_query(cx));
                            cx.stop_propagation();
                        }
                    });
                },
            ))
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(Label::new("数据库连接").text_sm())
                    .children(connections.into_iter().enumerate().map(|(idx, conn)| {
                        let id = conn.id.clone();
                        let active = active_conn.as_deref() == Some(id.as_str());
                        let handle = this.clone();
                        let edit_handle = this.clone();
                        let test_handle = this.clone();
                        let del_handle = this.clone();
                        let eid = id.clone();
                        let tid = id.clone();
                        let did = id.clone();
                        h_flex()
                            .id(ElementId::Name(format!("db-conn-item-{}", id).into()))
                            .gap_1()
                            .child(
                                Button::new(ElementId::Name(format!("db-conn-{}", idx).into()))
                                    .label(format!("{} [{}]", conn.name, conn.db_type))
                                    .when(active, |b| b.primary())
                                    .on_click(move |_, _, app| {
                                        let id = id.clone();
                                        handle.update(app, |view, cx| view.connect(id, cx));
                                    }),
                            )
                            .child(Button::new(ElementId::Name(format!("db-conn-test-{}", idx).into())).xsmall().label("测试")
                                .on_click(move |_, _, app| { let tid = tid.clone(); let _ = test_handle.update(app, |v, cx| v.test_conn(tid, cx)); }))
                            .child(Button::new(ElementId::Name(format!("db-conn-edit-{}", idx).into())).xsmall().label("编辑")
                                .on_click(move |_, _, app| { let eid = eid.clone(); let _ = edit_handle.update(app, |v, cx| v.open_edit_conn(eid, cx)); }))
                            .child(Button::new(ElementId::Name(format!("db-conn-del-{}", idx).into())).xsmall().label("删除")
                                .on_click(move |_, _, app| { let did = did.clone(); let _ = del_handle.update(app, |v, cx| { v.confirm_delete_conn = Some(did); cx.notify(); }); }))
                    }))
                    .child(div().flex_1())
                    .child(
                        Button::new("db-conn-add").primary().label("+ 新增连接")
                            .on_click(cx.listener(|view, _, _, cx| view.open_add_conn(cx))),
                    )
                    .child(
                        Button::new("db-reload-conns")
                            .label("刷新")
                            .on_click(cx.listener(|view, _, _, cx| view.load_connections(cx))),
                    ),
            )
            .when(!conn_test_status.is_empty(), |panel| {
                panel.child(Label::new(conn_test_status.clone()).text_xs().id("db-conn-test-status"))
            })
            // SQL 多标签页：每个标签独立 SQL 文本、结果与历史
            .child(
                h_flex().id("db-sql-tabs").px_3().py_1().gap_1().items_center().flex_wrap()
                    .border_b_1().border_color(cx.theme().border)
                    .child(Label::new("查询标签:").text_xs().text_color(super::ui_style::muted_c()))
                    .children(tab_titles.into_iter().enumerate().map(|(i, title)| {
                        let h = entity_handle.clone();
                        h_flex().gap_1().id(ElementId::Name(format!("db-tab-{}-wrap", i).into()))
                            .child(Button::new(ElementId::Name(format!("db-tab-{}", i).into()))
                                .xsmall().label(title.clone())
                                .when(i == active_tab, |b| b.primary())
                                .on_click(move |_, _, app| { let _ = h.update(app, |v, cx| v.select_tab(i, cx)); }))
                            .child(Button::new(ElementId::Name(format!("db-tab-close-{}", i).into()))
                                .xsmall().label("×")
                                .on_click(cx.listener(move |v, _, _, cx| v.close_tab(i, cx))))
                    }))
                    .child(Button::new("db-tab-add").xsmall().label("+ 新建查询")
                        .on_click(cx.listener(|v, _, _, cx| v.add_tab(cx))))
                    .child(div().flex_1())
                    .child(
                        if unlock_active {
                            h_flex().gap_1()
                                .child(Label::new(format!("写操作已解锁 · 剩余 {}s", remaining_secs)).text_xs().text_color(super::ui_style::color(0xf59e0b)).id("db-write-unlock-status"))
                                .child(Button::new("db-write-lock").xsmall().label("立即回落只读")
                                    .on_click(cx.listener(|v, _, _, cx| v.lock_writes(cx))))
                        } else {
                            h_flex().gap_1()
                                .child(Label::new("默认只读").text_xs().text_color(super::ui_style::muted_c()).id("db-readonly-status"))
                                .child(Button::new("db-write-unlock").xsmall().label("解锁写操作…")
                                    .on_click(cx.listener(|v, _, _, cx| v.request_write_unlock(cx))))
                        }
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .gap_2()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(Label::new("表:").text_sm())
                    .child(Input::new(self.table_filter_input.as_ref().expect("init in render")).w(px(180.)))
                    .children(tables.into_iter().enumerate().map(|(idx, table)| {
                        let handle = this.clone();
                        let t1 = table.clone();
                        let t2 = table.clone();
                        let schema_handle = this.clone();
                        let index_handle = this.clone();
                        let t3 = table.clone();
                        h_flex()
                            .id(ElementId::Name(format!("db-table-item-{}", idx).into()))
                            .gap_1()
                            .child(
                                Button::new(ElementId::Name(format!("db-table-schema-{}", idx).into()))
                                    .xsmall()
                                    .label(format!("{} 结构", table))
                                    .on_click(move |_, _, app| {
                                        schema_handle.update(app, |view, cx| view.show_schema(&t1, cx));
                                        index_handle.update(app, |view, cx| view.load_indexes(t3.clone(), cx));
                                    }),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("db-table-query-{}", idx).into()))
                                    .xsmall()
                                    .label("查询")
                                    .on_click(move |_, _, app| {
                                        handle.update(app, |view, cx| view.insert_table_sql(&t2, cx));
                                    }),
                            )
                    })),
            )
            .when_some(schema_table, |this, table| {
                this.child(
                    div()
                        .id("db-schema-panel")
                        .px_3()
                        .py_1()
                        .flex()
                        .gap_3()
                        .flex_wrap()
                        .bg(cx.theme().background)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(Label::new(format!("{} 表结构:", table)).text_xs())
                        .children(schema_columns.into_iter().enumerate().map(|(i, c)| {
                            Label::new(format!(
                                "{}{} {}{}",
                                c.name,
                                if c.pk { " (PK)" } else { "" },
                                c.type_name,
                                if c.nullable { "" } else { " NOT NULL" }
                            ))
                            .text_xs()
                            .id(ElementId::Name(format!("schema-col-{}", i).into()))
                        }))
                        .when(!self.indexes.is_empty(), |panel| {
                            panel.child(
                                Label::new(format!("索引: {}", self.indexes.iter().map(|(n, u, _)| format!("{}{}", n, if *u { "(unique)" } else { "" })).collect::<Vec<_>>().join(", ")))
                                    .text_xs()
                                    .id("schema-indexes"),
                            )
                        }),
                )
            })
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .h(px(230.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Label::new(if unlock_active {
                                "SQL 编辑器（写解锁 · 逐次确认 · tree-sitter-sql · Ctrl+Enter 执行）"
                            } else {
                                "SQL 编辑器（默认只读 · tree-sitter-sql · Ctrl+Enter 执行）"
                            }).text_sm().id("db-editor-hint"))
                            .child(div().flex_1())
                            .child(
                                Button::new("sql-format")
                                    .label("格式化")
                                    .on_click(cx.listener(|view, _, _, cx| view.format_sql(cx))),
                            )
                            .child(
                                Button::new("sql-run-selected")
                                    .label("执行选中 SQL")
                                    .on_click(cx.listener(|view, _, _, cx| view.run_selected_sql(cx))),
                            )
                            .child(
                                Button::new("sql-run")
                                    .primary()
                                    .label(if running { "执行中…" } else { "执行查询" })
                                    .on_click(cx.listener(|view, _, _, cx| view.run_query(cx))),
                            ),
                    )
                    .child(
                        div()
                            .id("sql-editor-container")
                            .track_focus(&self.focus_handle)
                            .flex_1()
                            .min_h_0()
                            .child(Editor::new(&editor).h(px(180.))),
                    ),
            )
            .child(
                h_flex()
                    .id("db-pager")
                    .px_3()
                    .py_1()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new("page-first").xsmall().label("首页")
                            .on_click(cx.listener(|view, _, _, cx| view.goto_page(1, cx))),
                    )
                    .child(
                        Button::new("page-prev").xsmall().label("上一页")
                            .on_click(cx.listener(|view, _, _, cx| view.goto_page(view.tab().page.saturating_sub(1), cx))),
                    )
                    .child(Label::new(page_status.clone()).text_xs().id("page-status"))
                    .child(
                        Button::new("page-next").xsmall().label("下一页")
                            .on_click(cx.listener(|view, _, _, cx| view.goto_page(view.tab().page + 1, cx))),
                    )
                    .child(Label::new("每页:").text_xs())
                    .children([100usize, 500, 1000].into_iter().enumerate().map(|(i, size)| {
                        let handle = this.clone();
                        Button::new(ElementId::Name(format!("page-size-{}", i).into()))
                            .xsmall()
                            .when(page_size == size, |b| b.primary())
                            .label(size.to_string())
                            .on_click(move |_, _, app| {
                                handle.update(app, |view, cx| view.set_page_size(size, cx));
                            })
                    }))
                    .child(
                        Button::new("page-count").xsmall().label("统计总行数")
                            .on_click(cx.listener(|view, _, _, cx| view.count_total(cx))),
                    )
                    .child(
                        Button::new("csv-export").xsmall().label("导出本页 CSV")
                            .on_click(cx.listener(|view, _, _, cx| view.export_csv(cx))),
                    )
                    .child(
                        Button::new("toggle-history").xsmall()
                            .when(show_history, |b| b.primary())
                            .label("历史")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_history = !view.show_history;
                                view.show_favorites = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("toggle-favorites").xsmall()
                            .when(show_favorites, |b| b.primary())
                            .label("收藏")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_favorites = !view.show_favorites;
                                view.show_history = false;
                                cx.notify();
                            })),
                    ),
            )
            .when(show_history, |panel| {
                panel.child(
                    v_flex()
                        .id("db-history-panel")
                        .max_h(px(140.))
                        .overflow_y_scroll()
                        .px_3()
                        .py_1()
                        .gap_1()
                        .bg(cx.theme().background)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            h_flex()
                                .gap_2()
                                .child(Label::new(format!("查询历史（最近 {} 条）", history.len())).text_xs())
                                .child(
                                    Button::new("history-clear").xsmall().label("清空历史")
                                        .on_click(cx.listener(|view, _, _, cx| view.clear_history(cx))),
                                ),
                        )
                        .children(history.into_iter().enumerate().map(|(i, h)| {
                            let handle = entity_handle.clone();
                            let sql = h.sql.clone();
                            h_flex()
                                .id(ElementId::Name(format!("history-row-{}", i).into()))
                                .gap_2()
                                .child(
                                    Button::new(ElementId::Name(format!("history-fill-{}", i).into()))
                                        .xsmall()
                                        .label(h.sql.chars().take(90).collect::<String>())
                                        .on_click(move |_, _, app| {
                                            let sql = sql.clone();
                                            handle.update(app, |view, cx| view.set_editor_sql(sql, cx));
                                        }),
                                )
                                .child(Label::new(format!("{}行 {}ms", h.row_count, h.elapsed_ms)).text_xs())
                        })),
                )
            })
            .when(show_favorites, |panel| {
                panel.child(
                    v_flex()
                        .id("db-favorites-panel")
                        .max_h(px(140.))
                        .overflow_y_scroll()
                        .px_3()
                        .py_1()
                        .gap_1()
                        .bg(cx.theme().background)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            h_flex()
                                .gap_2()
                                .child(Label::new("SQL 收藏").text_xs())
                                .child(Input::new(self.favorite_name.as_ref().expect("init in render")))
                                .child(
                                    Button::new("favorite-save").xsmall().label("收藏当前 SQL")
                                        .on_click(cx.listener(|view, _, _, cx| view.save_favorite(cx))),
                                ),
                        )
                        .children(favorites.into_iter().enumerate().map(|(i, f)| {
                            let sql = f.sql.clone();
                            let fav_id = f.id;
                            let h = entity_handle.clone();
                            let h2 = h.clone();
                            let h3 = h.clone();
                            h_flex()
                                .id(ElementId::Name(format!("fav-row-{}", i).into()))
                                .gap_2()
                                .child(
                                    Button::new(ElementId::Name(format!("fav-fill-{}", i).into()))
                                        .xsmall()
                                        .label(format!("{}: {}", f.name, f.sql.chars().take(60).collect::<String>()))
                                        .on_click(move |_, _, app| {
                                            let sql = sql.clone();
                                            h2.update(app, |view, cx| view.set_editor_sql(sql, cx));
                                        }),
                                )
                                .child(
                                    Button::new(ElementId::Name(format!("fav-del-{}", i).into()))
                                        .xsmall().label("删除")
                                        .on_click(move |_, _, app| {
                                            h3.update(app, |view, cx| view.delete_favorite(fav_id, cx));
                                        }),
                                )
                        })),
                )
            })
            .when(confirm_unlock, |panel| {
                panel.child(
                    div().id("db-unlock-dialog").px_3().py_3().flex().flex_col().gap_2()
                        .bg(super::ui_style::card_bg()).border_b_1().border_color(super::ui_style::color(0xf59e0b))
                        .child(Label::new("风险确认：解锁数据库写操作").text_sm().text_color(super::ui_style::color(0xf59e0b)).id("db-unlock-title"))
                        .child(Label::new("解锁后可执行 INSERT/UPDATE/DELETE/CREATE/ALTER/DROP/TRUNCATE 写 SQL，可能永久修改或删除当前连接的数据；仅本次会话当前连接 5 分钟内有效，切换连接或超时自动回落只读；每条写 SQL 仍需逐次确认，多语句拼接与 PRAGMA/ATTACH 等绕过继续拦截；DROP/TRUNCATE/ALTER 与无 WHERE 的 UPDATE/DELETE 需额外强确认。").text_xs().text_color(super::ui_style::text_c()).id("db-unlock-risk"))
                        .child(h_flex().gap_2().justify_end()
                            .child(Button::new("db-unlock-cancel").xsmall().label("保持只读")
                                .on_click(cx.listener(|v, _, _, cx| { v.confirm_unlock = false; cx.notify(); })))
                            .child(Button::new("db-unlock-yes").xsmall().danger().label("我已知晓风险，临时解锁")
                                .on_click(cx.listener(|v, _, _, cx| v.confirm_write_unlock(cx))))),
                )
            })
            .when_some(pending_write, |panel, (sql, risk)| {
                let high = risk == super::db_sql::WriteRisk::HighRisk;
                panel.child(
                    div().id("db-write-confirm-dialog").px_3().py_3().flex().flex_col().gap_2()
                        .bg(super::ui_style::card_bg()).border_b_1().border_color(super::ui_style::color(0xf87171))
                        .child(Label::new(if high { "高危写操作强确认（可能影响全表或表结构）" } else { "逐次确认写 SQL" })
                            .text_sm().text_color(super::ui_style::color(0xf87171)).id("db-write-confirm-title"))
                        .child(Label::new(sql.chars().take(220).collect::<String>()).text_xs().text_color(super::ui_style::text_c()).id("db-write-confirm-sql"))
                        .when(high, |p| p.child(Label::new("该语句属于 DROP/TRUNCATE/ALTER 或无 WHERE 的 UPDATE/DELETE，将直接作用于当前数据库，请再次确认目标连接与WHERE条件！").text_xs().text_color(super::ui_style::color(0xf59e0b))))
                        .child(h_flex().gap_2().justify_end()
                            .child(Button::new("db-write-cancel").xsmall().label("取消执行")
                                .on_click(cx.listener(|v, _, _, cx| { v.pending_write = None; cx.notify(); })))
                            .child(Button::new("db-write-yes").xsmall().danger().label(if high { "我已知晓，仍要执行高危语句" } else { "确认执行写 SQL" })
                                .on_click(cx.listener(|v, _, _, cx| v.confirm_write_execution(cx))))),
                )
            })
            .when(conn_form_open, |panel| {
                panel.child(
                    div().id("db-conn-form").px_3().py_2().flex().flex_col().gap_2()
                        .bg(cx.theme().background).border_b_1().border_color(cx.theme().border)
                        .child(Label::new(self.conn_form.id.is_empty().then(|| "新增数据库连接").unwrap_or("编辑数据库连接")).text_sm().id("db-conn-form-title"))
                        .child(
                            h_flex().id("db-conn-form-row").gap_2().flex_wrap()
                                .child(Input::new(self.conn_name_input.as_ref().expect("init")).w(px(160.)))
                                .child(Input::new(self.conn_type_input.as_ref().expect("init")).w(px(120.)))
                                .when(self.conn_form.db_type != "sqlite", |this| this
                                    .child(Input::new(self.conn_host_input.as_ref().expect("init")).w(px(160.)))
                                    .child(Input::new(self.conn_port_input.as_ref().expect("init")).w(px(80.)))
                                    .child(Input::new(self.conn_user_input.as_ref().expect("init")).w(px(120.)))
                                    .child(Input::new(self.conn_password_input.as_ref().expect("init")).w(px(160.)))
                                    .child(Input::new(self.conn_dbname_input.as_ref().expect("init")).w(px(140.)))
                                )
                                .when(self.conn_form.db_type == "sqlite", |this| this
                                    .child(Input::new(self.conn_path_input.as_ref().expect("init")).w(px(320.)))
                                    .child(self.browse_sqlite_button(cx))
                                ),
                        )
                        .child(
                            h_flex().id("db-conn-form-actions").gap_2()
                                .child(Button::new("db-conn-save").primary().label("保存连接")
                                    .on_click(cx.listener(|v, _, _, cx| v.save_conn(cx))))
                                .child(Button::new("db-conn-cancel").label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| { v.conn_form_open = false; cx.notify(); }))),
                        ),
                )
            })
            .when_some(confirm_delete_conn, |panel, did| {
                let handle = this.clone();
                panel.child(
                    h_flex().id("db-conn-del-confirm").gap_2().px_3().py_2().items_center()
                        .bg(cx.theme().background).border_b_1().border_color(cx.theme().border)
                        .child(Label::new(format!("确认删除数据库连接 {}？", did)).text_xs().id("db-conn-del-text"))
                        .child(Button::new("db-conn-del-yes").danger().xsmall().label("确认删除")
                            .on_click(move |_, _, app| { let d = did.clone(); let h = handle.clone(); let _ = h.update(app, |v, cx| v.delete_conn(d, cx)); }))
                        .child(Button::new("db-conn-del-no").xsmall().label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete_conn = None; cx.notify(); }))),
                )
            })
            .child(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_sm()
                    .child(Label::new(status.clone()).id("db-status"))
                    .when_some(elapsed, |this, ms| {
                        this.child(Label::new(format!("耗时 {} ms", ms)).id("db-elapsed"))
                    })
                    .when_some(limit_hint, |this, hint| {
                        this.child(Label::new(hint).id("db-limit-hint"))
                    })
                    .when_some(csv_path, |this, path| {
                        this.child(Label::new(format!("CSV: {}", path)).text_xs().id("db-csv-path"))
                    }),
            )
            .child(
                div()
                    .id("db-results")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pb_2()
                    .child(DataTable::new(&self.tabs[self.active_tab.min(self.tabs.len() - 1)].table_state).stripe(true).bordered(true)),
            )
    }
}

impl DatabaseView {
    fn browse_sqlite_button(&self, cx: &mut Context<Self>) -> gpui_kit::component::button::Button {
        let entity = cx.entity().clone();
        let wh = self.window;
        super::ui_style::secondary_btn("db-browse-sqlite").xsmall().label("浏览…")
            .on_click(move |_, _, app| {
                let entity = entity.clone();
                let rx = app.prompt_for_paths(gpui_kit::PathPromptOptions {
                    files: true, directories: false, multiple: false,
                    prompt: Some("选择 SQLite 数据库文件".into()),
                });
                app.spawn(async move |cx| {
                    if let Ok(Ok(Some(paths))) = rx.await {
                        if let Some(path_str) = super::db_conn_state::pick_first_sqlite_path(Some(paths)) {
                            let _ = wh.update(cx, |_, window, app| {
                                entity.update(app, |v, cx| {
                                    if let Some(input) = v.conn_path_input.clone() {
                                        input.update(cx, |s, cx| s.set_value(path_str, window, cx));
                                    }
                                });
                            });
                        }
                    }
                }).detach();
            })
    }
}
