//! M3 + M7 数据库浏览、tree-sitter SQL 编辑器、服务端分页 DataTable、表结构/历史/收藏/CSV。

use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::Icon;
use super::bridge::CoreBridge;
use super::dropdown::{Dropdown, on_select_confirm};
use super::icons::tabler_icon;
use super::ui_style::{card, modal_overlay};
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
use gpui_kit::component::{Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, DispatchPhase, ElementId, Entity, FocusHandle,
    IntoElement, KeyDownEvent, Render, SharedString, Styled, Window, canvas, div, px,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;
use supertool_core::commands_database;
use supertool_core::db_pool::DbConnectionConfig;

const DEFAULT_PAGE_SIZE: usize = 500;
const SQL_PLACEHOLDER: &str = "SELECT * FROM big_rows;";

pub fn clamp_tree_width(width: f32) -> f32 {
    width.clamp(220.0, 500.0)
}

const ICON_PENCIL: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"icon icon-tabler icons-tabler-outline icon-tabler-pencil\"><path stroke=\"none\" d=\"M0 0h24v24H0z\" fill=\"none\"/><path d=\"M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4\"/><path d=\"M13.5 6.5l4 4\"/></svg>";
const ICON_PACKAGE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"icon icon-tabler icons-tabler-outline icon-tabler-package\"><path stroke=\"none\" d=\"M0 0h24v24H0z\" fill=\"none\"/><path d=\"M12 3l8 4.5v9l-8 4.5l-8 -4.5v-9l8 -4.5\"/><path d=\"M12 12l8 -4.5\"/><path d=\"M12 12v9\"/><path d=\"M12 12l-8 -4.5\"/><path d=\"M16 5.25l4 2.25\"/></svg>";
const ICON_ARCHIVE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"icon icon-tabler icons-tabler-outline icon-tabler-archive\"><path stroke=\"none\" d=\"M0 0h24v24H0z\" fill=\"none\"/><path d=\"M3 4m0 2a2 2 0 0 1 2 -2h14a2 2 0 0 1 2 2v0a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2z\"/><path d=\"M5 8v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2 -2v-10\"/><path d=\"M10 12l4 0\"/></svg>";
const ICON_KEY: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"icon icon-tabler icons-tabler-outline icon-tabler-key\"><path stroke=\"none\" d=\"M0 0h24v24H0z\" fill=\"none\"/><path d=\"M16.555 3.843l3.602 3.602a2.877 2.877 0 0 1 0 4.069l-2.643 2.643a2.877 2.877 0 0 1 -4.069 0l-.301 -.301l-6.558 6.558a2 2 0 0 1 -1.239 .578l-.175 .008h-1.172a1 1 0 0 1 -.993 -.883l-.007 -.117v-1.172a2 2 0 0 1 .467 -1.284l.119 -.13l.414 -.414h2v-2h2v-2l2.144 -2.144l-.301 -.301a2.877 2.877 0 0 1 0 -4.069l2.643 -2.643a2.877 2.877 0 0 1 4.069 0z\"/><circle cx=\"15\" cy=\"9\" r=\"1\"/></svg>";

fn db_icon(name: &str, size: f32) -> Icon {
    match name {
        "pencil" => Icon::default().data(ICON_PENCIL).size(px(size)),
        "package" => Icon::default().data(ICON_PACKAGE).size(px(size)),
        "archive" => Icon::default().data(ICON_ARCHIVE).size(px(size)),
        "key" => Icon::default().data(ICON_KEY).size(px(size)),
        "lock" => tabler_icon("mfa", size),
        "file-text" => tabler_icon("log-aggregator", size),
        "server" => tabler_icon("servers", size),
        "database" => tabler_icon("database", size),
        "tool" => tabler_icon("devtools", size),
        _ => tabler_icon("more", size),
    }
}

struct DbResizeGhost;
struct DbResizeDrag {
    grab_offset: Cell<f32>,
}
impl Render for DbResizeGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size(px(0.))
    }
}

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
    tree_width: f32,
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
    conn_host_input: Option<Entity<InputState>>,
    conn_port_input: Option<Entity<InputState>>,
    conn_user_input: Option<Entity<InputState>>,
    conn_password_input: Option<Entity<InputState>>,
    conn_dbname_input: Option<Entity<InputState>>,
    conn_db_index_input: Option<Entity<InputState>>,
    conn_path_input: Option<Entity<InputState>>,
    conn_dropdown: Dropdown,
    conn_dropdown_sync: bool,
    conn_testing: bool,
    conn_test_result: Option<Result<(), String>>,
    conn_form_error: String,
    pending_conn_inputs: Vec<(Entity<InputState>, String)>,
    table_filter: String,
    table_filter_input: Option<Entity<InputState>>,
    table_filter_subscribed: bool,
    conn_test_status: String,
    confirm_delete_conn: Option<String>,
    conn_collapsed: bool,
    pending_editor_sql: Vec<(Entity<EditorState>, String)>,
    page_size_dropdown: Dropdown,
    indexes: Vec<(String, bool, Vec<String>)>,
    demo_rx: Option<tokio::sync::mpsc::UnboundedReceiver<DbDemoStep>>,
}

impl DatabaseView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let first_tab = SqlTab::new(window, cx, "查询 1".into());
        let tools = LiteDbTools::open(bridge.core().app_dir()).ok();
        let favorite_name = Some(cx.new(|cx| InputState::new(window, cx).placeholder("收藏名称")));
        let conn_dropdown = Dropdown::new(vec!["MySQL".to_string()], Some(0), window, cx);
        let page_size_dropdown = Dropdown::new(
            vec!["50".to_string(), "100".to_string(), "200".to_string(), "500".to_string()],
            Some(3),
            window,
            cx,
        );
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
            tree_width: 288.0,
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
            favorite_name,
            show_history: false,
            show_favorites: false,
            csv_path: None,
            conn_form_open: false,
            conn_form: DbForm {
                db_type: "mysql".into(),
                host: "127.0.0.1".into(),
                port: "3306".into(),
                ..Default::default()
            },
            conn_name_input: None,
            conn_host_input: None,
            conn_port_input: None,
            conn_user_input: None,
            conn_password_input: None,
            conn_dbname_input: None,
            conn_db_index_input: None,
            conn_path_input: None,
            conn_dropdown,
            conn_dropdown_sync: false,
            conn_testing: false,
            conn_test_result: None,
            conn_form_error: String::new(),
            pending_conn_inputs: Vec::new(),
            table_filter: String::new(),
            table_filter_input: None,
            table_filter_subscribed: false,
            conn_test_status: String::new(),
            confirm_delete_conn: None,
            conn_collapsed: false,
            pending_editor_sql: Vec::new(),
            page_size_dropdown,
            indexes: Vec::new(),
            demo_rx: None,
        };
        on_select_confirm(&view.page_size_dropdown.state, cx, |this, sel, cx| {
            if let Some(label) = sel
                && let Ok(size) = label.parse::<usize>()
            {
                this.set_page_size(size, cx);
            }
        });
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
                            view.set_editor_sql(sql.clone(), cx);
                            view.run_sql_impl(sql, cx);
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
        let editor = self.tab().editor.clone();
        self.pending_editor_sql.push((editor, sql));
        cx.notify();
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
                let settings_conns = core
                    .get_db_connections()
                    .await
                    .unwrap_or_else(|_| serde_json::json!([]));
                // 原版 GUI 只写 settings.db_connections；导入其库后 Lite 若只读表会
                // 连不出/编辑不了这些连接，先补齐到 db_connections 表（已存在不覆盖）。
                let _ = CoreBridge::sync_settings_db_connections(&core, &settings_conns).await;
                let rows = core.db_read(|conn| {
                    let mut stmt = conn
                        .prepare("SELECT id, name, type, host, port, username, dbName, dbIndex, path FROM db_connections ORDER BY createdAt")
                        .map_err(|e| e.to_string())?;
                    let rows = stmt
                        .query_map([], |row| {
                            Ok(serde_json::json!({
                                "id": row.get::<_, String>("id")?,
                                "name": row.get::<_, String>("name")?,
                                "type": row.get::<_, String>("type")?,
                                "host": row.get::<_, String>("host")?,
                                "port": row.get::<_, i64>("port")?,
                                "username": row.get::<_, String>("username")?,
                                "dbName": row.get::<_, Option<String>>("dbName")?,
                                "dbIndex": row.get::<_, Option<i64>>("dbIndex")?,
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
                        if let Some(existing) = merged
                            .iter_mut()
                            .find(|r| r.get("id").and_then(serde_json::Value::as_str) == Some(id))
                        {
                            if let Some(flag) = item.get("requiresApproval")
                                && let Some(obj) = existing.as_object_mut()
                            {
                                obj.insert("requiresApproval".to_string(), flag.clone());
                            }
                            if existing.get("dbIndex").map(|v| v.is_null()).unwrap_or(true)
                                && let Some(di) = item.get("dbIndex").filter(|v| !v.is_null())
                                && let Some(obj) = existing.as_object_mut()
                            {
                                obj.insert("dbIndex".to_string(), di.clone());
                            }
                        } else if !id.is_empty() {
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
        self.conn_collapsed = false;
        self.schema_table = None;
        self.schema_columns.clear();
        self.indexes.clear();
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
            {
                let tab = self.tab_mut();
                tab.raw_sql = sql;
                tab.page = 1;
                tab.total_count = None;
            }
            self.status = "就绪".to_string();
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
        self.set_editor_sql(sql.clone(), cx);
        // 直接执行刚生成的 SQL，避免依赖编辑器状态在下一帧才回填
        self.run_sql_impl(sql, cx);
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
            self.conn_name_input = Some(mk(window, cx, "我的数据库"));
            self.conn_host_input = Some(mk(window, cx, "127.0.0.1"));
            self.conn_port_input = Some(mk(window, cx, "端口"));
            self.conn_user_input = Some(mk(window, cx, "用户名"));
            self.conn_password_input = Some(cx.new(|cx| {
                InputState::new(window, cx).masked(true).placeholder("密码")
            }));
            self.conn_dbname_input = Some(mk(window, cx, "数据库名"));
            self.conn_db_index_input = Some(mk(window, cx, "0"));
            self.conn_path_input = Some(mk(window, cx, "/path/to/database.db"));
        }
        if self.table_filter_input.is_none() {
            self.table_filter_input = Some(mk(window, cx, "搜索对象..."));
        }
        if !self.table_filter_subscribed
            && let Some(filter_input) = self.table_filter_input.clone()
        {
            self.table_filter_subscribed = true;
            cx.subscribe(&filter_input, |this, _input, event, cx| match event {
                InputEvent::Change => {
                    this.table_filter = this
                        .table_filter_input
                        .as_ref()
                        .map(|i| i.read(cx).value().to_string())
                        .unwrap_or_default();
                    cx.notify();
                }
                _ => {}
            })
            .detach();
        }
    }

    fn conn_input_value(&self, input: &Option<Entity<InputState>>, cx: &App) -> String {
        input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default()
    }

    fn queue_conn_input(&mut self, input: Option<Entity<InputState>>, value: &str) {
        if let Some(input) = input {
            self.pending_conn_inputs.push((input, value.to_string()));
        }
    }

    fn sync_conn_dropdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = ["MySQL", "PostgreSQL", "Redis", "SQLite", "Elasticsearch"]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        let selected = match self.conn_form.db_type.as_str() {
            "postgres" | "postgresql" => 1,
            "redis" => 2,
            "sqlite" => 3,
            "elasticsearch" => 4,
            _ => 0,
        };
        self.conn_dropdown = Dropdown::new(options, Some(selected), window, cx);
        on_select_confirm(&self.conn_dropdown.state, cx, |this, sel, cx| {
            let Some(label) = sel else { return };
            this.conn_form.db_type = match label.as_str() {
                "PostgreSQL" => "postgresql",
                "Redis" => "redis",
                "SQLite" => "sqlite",
                "Elasticsearch" => "elasticsearch",
                _ => "mysql",
            }
            .into();
            this.conn_form_error.clear();
            this.conn_test_result = None;
            cx.notify();
        });
    }

    pub fn demo_connect_and_test(&mut self, cx: &mut Context<Self>) {
        let first_id = self.connections.first().map(|c| c.id.clone());
        if let Some(id) = first_id {
            self.test_conn(id.clone(), cx);
            self.connect(id, cx);
        }
    }

    pub fn open_add_conn(&mut self, cx: &mut Context<Self>) {
        self.conn_form = DbForm {
            db_type: "mysql".into(),
            host: "127.0.0.1".into(),
            port: "3306".into(),
            ..Default::default()
        };
        self.conn_testing = false;
        self.conn_test_result = None;
        self.conn_form_error.clear();
        self.fill_conn_form(cx);
        self.conn_dropdown_sync = true;
        self.conn_form_open = true;
        self.confirm_delete_conn = None;
        cx.notify();
    }

    pub fn open_edit_conn(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(c) = self.connections.iter().find(|c| c.id == id).cloned() else { return };
        let approval = c.requires_approval;
        // 用 db_read 取完整配置构造表单（密码不回显）
        let cfg = self.bridge.core().db_read(|conn| {
            conn.query_row(
                "SELECT id, name, type, host, port, username, dbName, dbIndex, path FROM db_connections WHERE id = ?1",
                rusqlite::params![id],
                |row| {
                    let db_index: Option<i64> = row.get(7)?;
                    Ok(DbForm {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        db_type: row.get(2)?,
                        host: row.get(3)?,
                        port: row.get::<_, i64>(4)?.to_string(),
                        username: row.get(5)?,
                        password: String::new(),
                        db_name: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                        db_index: db_index.map(|v| v.to_string()).unwrap_or_default(),
                        path: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                        requires_approval: approval,
                    })
                },
            )
            .map_err(|e| e.to_string())
        }).ok().and_then(|r| r.ok());
        let Some(form) = cfg else { return };
        self.conn_form = form;
        self.conn_testing = false;
        self.conn_test_result = None;
        self.conn_form_error.clear();
        self.fill_conn_form(cx);
        self.conn_dropdown_sync = true;
        self.conn_form_open = true;
        self.confirm_delete_conn = None;
        cx.notify();
    }

    fn fill_conn_form(&mut self, cx: &mut Context<Self>) {
        let f = self.conn_form.clone();
        self.pending_conn_inputs.clear();
        let inp = self.conn_name_input.clone();
        self.queue_conn_input(inp, &f.name);
        let inp = self.conn_host_input.clone();
        self.queue_conn_input(inp, &f.host);
        let inp = self.conn_port_input.clone();
        self.queue_conn_input(inp, &f.port);
        let inp = self.conn_user_input.clone();
        self.queue_conn_input(inp, &f.username);
        let inp = self.conn_password_input.clone();
        self.queue_conn_input(inp, "");
        let inp = self.conn_dbname_input.clone();
        self.queue_conn_input(inp, &f.db_name);
        let inp = self.conn_db_index_input.clone();
        self.queue_conn_input(inp, &f.db_index);
        let inp = self.conn_path_input.clone();
        self.queue_conn_input(inp, &f.path);
        let _ = cx;
    }

    fn collect_conn_form(&mut self, cx: &mut Context<Self>) {
        self.conn_form.name = self.conn_input_value(&self.conn_name_input, cx);
        self.conn_form.host = self.conn_input_value(&self.conn_host_input, cx);
        self.conn_form.port = self.conn_input_value(&self.conn_port_input, cx);
        self.conn_form.username = self.conn_input_value(&self.conn_user_input, cx);
        self.conn_form.password = self.conn_input_value(&self.conn_password_input, cx);
        self.conn_form.db_name = self.conn_input_value(&self.conn_dbname_input, cx);
        self.conn_form.db_index = self.conn_input_value(&self.conn_db_index_input, cx);
        self.conn_form.path = self.conn_input_value(&self.conn_path_input, cx);
    }

    pub fn close_conn_form(&mut self, cx: &mut Context<Self>) {
        self.conn_form_open = false;
        self.conn_testing = false;
        self.conn_test_result = None;
        self.conn_form_error.clear();
        cx.notify();
    }

    pub fn save_conn(&mut self, cx: &mut Context<Self>) {
        self.collect_conn_form(cx);
        let cfg = match self.conn_form.to_config() {
            Ok(cfg) => cfg,
            Err(e) => {
                self.conn_form_error = e.clone();
                self.status = format!("连接表单校验失败：{}", e);
                cx.notify();
                return;
            }
        };
        self.conn_form_error.clear();
        let is_edit = !self.conn_form.id.is_empty();
        let approval = self.conn_form.requires_approval;
        let cfg_id = cfg.id.clone();
        let cfg_id_cb = cfg_id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                CoreBridge::write_db_connection(&core, &cfg, is_edit).await?;
                // 原版把 requiresApproval 存在 settings.db_connections JSON 中；
                // db_connections 表没有该列，写入后补同步回 settings 列表。
                let mut list = core
                    .get_db_connections()
                    .await
                    .unwrap_or_else(|_| serde_json::json!([]));
                if let Some(arr) = list.as_array_mut() {
                    for item in arr {
                        if item.get("id").and_then(|v| v.as_str()) == Some(cfg_id.as_str())
                            && let Some(obj) = item.as_object_mut()
                        {
                            obj.insert("requiresApproval".to_string(), serde_json::json!(approval));
                        }
                    }
                }
                core.set_db_connections(list).await?;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(_) => {
                        this.conn_form_open = false;
                        this.conn_test_result = None;
                        this.conn_form_error.clear();
                        this.status = "数据库连接已保存".to_string();
                        this.load_connections(cx);
                        if !is_edit {
                            // 与原版 handleSaveConnection 一致：新建后自动选中并连接
                            this.connect(cfg_id_cb.clone(), cx);
                        }
                    }
                    Err(e) => {
                        this.conn_form_error = format!("保存失败: {}", e);
                        this.status = format!("保存连接失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn delete_conn(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete_conn = None;
        let id_async = id.clone();
        let id_cb = id.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                CoreBridge::delete_db_connection(&core, &id_async).await?;
                let _ = supertool_core::commands_database::db_disconnect(id_async).await;
                Ok(())
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(_) => {
                            this.status = "数据库连接已删除".to_string();
                            if this.active_conn.as_deref() == Some(id_cb.as_str()) {
                                this.active_conn = None;
                                this.tables.clear();
                                this.schema_table = None;
                                this.schema_columns.clear();
                                this.indexes.clear();
                                this.write_unlock = None;
                                this.pending_write = None;
                                this.conn_collapsed = false;
                            }
                        }
                        Err(e) => this.status = format!("删除连接失败: {}", e),
                    }
                    this.load_connections(cx);
                });
            },
        );
    }

    pub fn test_conn_form(&mut self, cx: &mut Context<Self>) {
        if self.conn_testing {
            return;
        }
        self.collect_conn_form(cx);
        self.conn_form_error.clear();
        let mut cfg = match self.conn_form.to_config_for_test() {
            Ok(cfg) => cfg,
            Err(e) => {
                self.conn_test_result = Some(Err(e.clone()));
                self.status = format!("连接测试失败: {}", e);
                cx.notify();
                return;
            }
        };
        // core 的 db_test 旧分支按 postgres 匹配；表单枚举保持原版 postgresql 契约
        if cfg.db_type.eq_ignore_ascii_case("postgresql") {
            cfg.db_type = "postgres".into();
        }
        self.conn_testing = true;
        self.conn_test_result = None;
        self.status = "正在测试连接…".to_string();
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let res = commands_database::db_test(cfg).await.map(|_| ());
                Ok((res, started.elapsed().as_millis()))
            },
            move |result, app| {
                handle.update(app, |this, cx| {
                    this.conn_testing = false;
                    match result {
                        Ok((Ok(()), ms)) => {
                            this.conn_test_result = Some(Ok(()));
                            this.status = format!("连接测试成功（{} ms）", ms);
                        }
                        Ok((Err(e), ms)) => {
                            this.conn_test_result = Some(Err(e.clone()));
                            this.status = format!("连接测试失败（{} ms）: {}", ms, e);
                        }
                        Err(e) => {
                            this.conn_test_result = Some(Err(e.clone()));
                            this.status = format!("测试失败: {}", e);
                        }
                    }
                    cx.notify();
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
        if !self.pending_conn_inputs.is_empty() {
            let items = std::mem::take(&mut self.pending_conn_inputs);
            cx.defer_in(window, move |_v, win, app| {
                for (inp, val) in items {
                    inp.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if !self.pending_editor_sql.is_empty() {
            let items = std::mem::take(&mut self.pending_editor_sql);
            cx.defer_in(window, move |_v, win, app| {
                for (ed, sql) in items {
                    ed.update(app, |s, cx| s.set_value(sql.clone(), win, cx));
                }
            });
        }
        if self.conn_dropdown_sync {
            self.conn_dropdown_sync = false;
            self.sync_conn_dropdown(window, cx);
        }

        let this = cx.entity().clone();
        let entity_handle = this.clone();
        let action_handle = this.clone();
        let focus_handle = self.focus_handle.clone();
        let connections = self.connections.clone();
        let active_conn = self.active_conn.clone();
        let active_tab = self.active_tab.min(self.tabs.len() - 1);
        let tab_titles: Vec<String> = self.tabs.iter().map(|t| t.title.clone()).collect();
        let tab_raw_sql = self.tabs[active_tab].raw_sql.clone();
        let tab_status = self.tabs[active_tab].status.clone();
        let elapsed = self.tabs[active_tab].elapsed_ms;
        let limit_hint = self.tabs[active_tab].limit_hint.clone();
        let running = self.tabs[active_tab].query_running;
        let page_status = self.tabs[active_tab].page_status.clone();
        let result_rows = self.tabs[active_tab].result.borrow().rows.len();
        let result_error = self.tabs[active_tab].result.borrow().error.clone();
        let editor = self.tabs[active_tab].editor.clone();
        let table_state = self.tabs[active_tab].table_state.clone();
        let tab_history = self.tabs[active_tab].history.clone();
        let editor_value = editor.read(cx).value().to_string();
        let history = tab_history;
        let favorites = self.favorites.clone();
        let show_history = self.show_history;
        let show_favorites = self.show_favorites;
        let csv_path = self.csv_path.clone();
        let status = format!("{} · {}", self.status, tab_status);
        let unlock_active = self.write_unlock.as_ref().is_some_and(|u| {
            u.is_valid_for(
                &self.active_conn.clone().unwrap_or_default(),
                std::time::Instant::now(),
            )
        });
        let remaining_secs = self
            .write_unlock
            .as_ref()
            .map(|u| u.expires_at.saturating_duration_since(std::time::Instant::now()).as_secs())
            .unwrap_or(0);
        let pending_write = self.pending_write.clone();
        let confirm_unlock = self.confirm_unlock;
        let schema_table = self.schema_table.clone();
        let schema_columns = self.schema_columns.clone();
        let indexes = self.indexes.clone();
        let conn_form_open = self.conn_form_open;
        let confirm_delete_conn = self.confirm_delete_conn.clone();
        let conn_testing = self.conn_testing;
        let conn_test_result = self.conn_test_result.clone();
        let conn_form_error = self.conn_form_error.clone();
        let search_input = self
            .table_filter_input
            .clone()
            .expect("table_filter_input initialized in ensure_conn_inputs");
        let favorite_name_input = self
            .favorite_name
            .clone()
            .expect("favorite_name initialized in new");
        let active_item = connections
            .iter()
            .find(|c| Some(c.id.as_str()) == active_conn.as_deref())
            .cloned();
        let active_name = active_item.as_ref().map(|c| c.name.clone()).unwrap_or_default();
        let active_type_raw = active_item
            .as_ref()
            .map(|c| c.db_type.clone())
            .unwrap_or_default();

        let muted = super::ui_style::muted_c();
        let text_col = super::ui_style::text_c();
        let border = super::ui_style::border_c();
        let card_bg = super::ui_style::card_bg();
        let page_bg = super::ui_style::page_bg();
        let primary_col = super::ui_style::color(0x5fc8f5);

        // ---------- Navicat 风格图标工具条（图标在上、文字在下） ----------
        let tool_this = this.clone();
        let tool_btn = move |id: &'static str,
                             label: &'static str,
                             icon_name: &'static str,
                             active: bool,
                             action: usize|
              -> AnyElement {
            let handle = tool_this.clone();
            div()
                .id(id)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .min_w(px(60.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(8.))
                .border_1()
                .border_color(if active {
                    super::ui_style::tinted(0x5fc8f5, 0.35)
                } else {
                    super::ui_style::tinted(0x000000, 0.0)
                })
                .when(active, |d| d.bg(super::ui_style::tinted(0x5fc8f5, 0.14)))
                .hover(|s| {
                    s.bg(super::ui_style::tinted(0x5fc8f5, 0.10))
                        .border_color(super::ui_style::tinted(0x5fc8f5, 0.25))
                })
                .child(db_icon(icon_name, 18.))
                .child(
                    Label::new(label)
                        .text_xs()
                        .text_color(if active {
                            super::ui_style::color(0x5fc8f5)
                        } else {
                            super::ui_style::muted_c()
                        }),
                )
                .on_click(move |_, _, app| {
                    let _ = handle.update(app, |v, cx| match action {
                        0 => v.add_tab(cx),
                        1 => {
                            v.status =
                                "结构同步需双连接比对，Lite 当前由原版 SuperTool 承接".to_string();
                            cx.notify();
                        }
                        2 => {
                            v.status =
                                "数据同步由原版 SuperTool 承接（Lite 当前聚焦连接管理与 SQL 查询）"
                                    .to_string();
                            cx.notify();
                        }
                        3 => {
                            v.status =
                                "数据库备份由原版 SuperTool 承接（Lite 可导出本页 CSV）".to_string();
                            cx.notify();
                        }
                        4 => {
                            v.status = "Redis 管理器由原版 SuperTool 承接".to_string();
                            cx.notify();
                        }
                        5 => {
                            v.status = "Redis 控制台由原版 SuperTool 承接".to_string();
                            cx.notify();
                        }
                        6 => {
                            v.status = "Redis 消息队列由原版 SuperTool 承接".to_string();
                            cx.notify();
                        }
                        _ => {
                            v.status = "Elasticsearch 管理器由原版 SuperTool 承接".to_string();
                            cx.notify();
                        }
                    });
                })
                .into_any_element()
        };

        let mut tool_items: Vec<AnyElement> = Vec::new();
        if active_item.is_none() {
            tool_items.push(
                div()
                    .flex()
                    .items_center()
                    .px(px(8.))
                    .child(
                        Label::new("从左侧选择一个连接以启用工具栏")
                            .text_xs()
                            .text_color(muted),
                    )
                    .into_any_element(),
            );
        } else if active_type_raw == "redis" {
            tool_items.push(tool_btn("db-tool-redis-mgr", "管理器", "database", true, 4));
            tool_items.push(tool_btn("db-tool-redis-console", "控制台", "key", false, 5));
            tool_items.push(tool_btn("db-tool-redis-queue", "消息队列", "archive", false, 6));
        } else if active_type_raw == "elasticsearch" {
            tool_items.push(tool_btn("db-tool-es-mgr", "ES 管理器", "database", true, 7));
        } else {
            tool_items.push(tool_btn("db-tool-newtab", "查询", "pencil", false, 0));
            tool_items.push(
                div().w(px(1.)).h(px(26.)).mx(px(4.)).bg(border).into_any_element(),
            );
            tool_items.push(tool_btn("db-tool-structure-sync", "结构同步", "tool", false, 1));
            tool_items.push(tool_btn("db-tool-data-sync", "数据同步", "package", false, 2));
            tool_items.push(
                div().w(px(1.)).h(px(26.)).mx(px(4.)).bg(border).into_any_element(),
            );
            tool_items.push(tool_btn("db-tool-backup", "备份", "archive", false, 3));
        }

        let conn_status_chip = active_item.as_ref().map(|c| {
            let dot_hex = match c.db_type.as_str() {
                "sqlite" => 0x10b981,
                "mysql" => 0x3b82f6,
                "postgres" | "postgresql" => 0x60a5fa,
                "redis" => 0xef4444,
                "elasticsearch" => 0xf59e0b,
                _ => 0x5fc8f5,
            };
            h_flex()
                .gap(px(6.))
                .items_center()
                .px(px(8.))
                .child(
                    div()
                        .w(px(6.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(super::ui_style::color(dot_hex)),
                )
                .child(
                    div()
                        .max_w(px(220.))
                        .overflow_hidden()
                        .child(Label::new(c.name.clone()).text_xs().text_color(text_col)),
                )
                .child(
                    Label::new(c.db_type.to_uppercase())
                        .text_xs()
                        .text_color(muted),
                )
                .into_any_element()
        });

        let unlock_control = if unlock_active {
            h_flex()
                .gap(px(6.))
                .items_center()
                .child(
                    Label::new(format!("写解锁 {}s", remaining_secs))
                        .text_xs()
                        .text_color(super::ui_style::color(0xf59e0b))
                        .id("db-write-unlock-status"),
                )
                .child(
                    Button::new("db-write-lock")
                        .xsmall()
                        .label("回落只读")
                        .on_click(cx.listener(|v, _, _, cx| v.lock_writes(cx))),
                )
                .into_any_element()
        } else {
            h_flex()
                .gap(px(6.))
                .items_center()
                .child(
                    Label::new("默认只读")
                        .text_xs()
                        .text_color(muted)
                        .id("db-readonly-status"),
                )
                .child(
                    Button::new("db-write-unlock")
                        .xsmall()
                        .label("解锁写操作…")
                        .on_click(cx.listener(|v, _, _, cx| v.request_write_unlock(cx))),
                )
                .into_any_element()
        };

        let toolbar = div()
            .id("db-ng-toolbar")
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(border)
            .bg(card_bg)
            .child(
                h_flex()
                    .w_full()
                    .px(px(8.))
                    .py(px(6.))
                    .gap(px(2.))
                    .items_center()
                    .children(tool_items)
                    .child(div().flex_1())
                    .when_some(conn_status_chip, |row, chip| row.child(chip))
                    .child(unlock_control),
            );

        // ---------- 左侧连接 / 库表树 ----------
        let query = self.table_filter.trim().to_lowercase();
        let active_tables: Vec<String> = self
            .tables
            .iter()
            .filter(|t| query.is_empty() || t.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let mut sorted_conns = connections.clone();
        sorted_conns.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        let filtered_conns: Vec<DbConnectionItem> = sorted_conns
            .into_iter()
            .filter(|c| {
                query.is_empty()
                    || c.name.to_lowercase().contains(&query)
                    || c.db_type.to_lowercase().contains(&query)
                    || c.path
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&query)
                    || (Some(c.id.as_str()) == active_conn.as_deref()
                        && active_tables
                            .iter()
                            .any(|t| t.to_lowercase().contains(&query)))
            })
            .collect();

        let mut tree_children: Vec<AnyElement> = Vec::new();
        if connections.is_empty() {
            tree_children.push(
                v_flex()
                    .py(px(40.))
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_color(muted).child(db_icon("database", 28.)))
                    .child(Label::new("暂无数据库连接").text_sm().text_color(muted))
                    .child(
                        Button::new("db-conn-add-empty")
                            .primary()
                            .xsmall()
                            .label("添加连接")
                            .on_click(cx.listener(|v, _, _, cx| v.open_add_conn(cx))),
                    )
                    .into_any_element(),
            );
        } else if filtered_conns.is_empty() {
            tree_children.push(
                v_flex()
                    .py(px(20.))
                    .items_center()
                    .child(Label::new("无匹配连接").text_xs().text_color(muted))
                    .into_any_element(),
            );
        } else {
            for (idx, conn) in filtered_conns.into_iter().enumerate() {
                let id = conn.id.clone();
                let active = active_conn.as_deref() == Some(id.as_str());
                let expanded = active && !self.conn_collapsed;
                let conn_icon = match conn.db_type.as_str() {
                    "sqlite" => "file-text",
                    "redis" => "key",
                    _ => "database",
                };
                let click_handle = this.clone();
                let click_id = id.clone();
                let row = h_flex()
                    .id(ElementId::Name(format!("db-conn-item-{}", id).into()))
                    .h(px(28.))
                    .w_full()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .rounded(px(4.))
                    .when(active, |d| d.bg(super::ui_style::tinted(0x5fc8f5, 0.12)))
                    .hover(|s| s.bg(super::ui_style::tinted(0x5fc8f5, 0.07)))
                    .child(
                        div()
                            .id(ElementId::Name(format!("db-conn-{}", idx).into()))
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .items_center()
                            .gap(px(6.))
                            .on_click(move |_, _, app| {
                                let id = click_id.clone();
                                let _ = click_handle.update(app, |v, cx| {
                                    if v.active_conn.as_deref() == Some(id.as_str()) {
                                        v.conn_collapsed = !v.conn_collapsed;
                                        cx.notify();
                                    } else {
                                        v.conn_collapsed = false;
                                        v.connect(id, cx);
                                    }
                                });
                            })
                            .child(
                                Label::new(if expanded { "▾" } else { "▸" })
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(db_icon(conn_icon, 14.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .child(
                                        Label::new(conn.name.clone())
                                            .text_sm()
                                            .text_color(if active { primary_col } else { text_col }),
                                    ),
                            )
                            .when(conn.requires_approval, |d| {
                                d.child(db_icon("lock", 12.))
                            }),
                    );
                let edit_handle = this.clone();
                let edit_id = id.clone();
                let del_handle = this.clone();
                let del_id = id.clone();
                let row = row
                    .child(
                        Button::new(ElementId::Name(format!("db-conn-edit-{}", idx).into()))
                            .ghost()
                            .xsmall()
                            .label("✎")
                            .on_click(move |_, _, app| {
                                let id = edit_id.clone();
                                let _ = edit_handle
                                    .update(app, |v, cx| v.open_edit_conn(id, cx));
                            }),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("db-conn-del-{}", idx).into()))
                            .ghost()
                            .xsmall()
                            .label("×")
                            .on_click(move |_, _, app| {
                                let id = del_id.clone();
                                let _ = del_handle.update(app, |v, cx| {
                                    v.confirm_delete_conn = Some(id);
                                    cx.notify();
                                });
                            }),
                    );
                tree_children.push(row.into_any_element());

                if expanded {
                    let mut children = v_flex()
                        .id(ElementId::Name(format!("db-conn-children-{}", id).into()))
                        .ml(px(14.))
                        .pl(px(8.))
                        .border_l_1()
                        .border_color(border)
                        .py(px(2.))
                        .gap(px(1.))
                        .flex_shrink_0();
                    if conn.db_type == "sqlite"
                        && let Some(path) = conn.path.as_ref()
                    {
                        children = children.child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .overflow_hidden()
                                .child(Label::new(path.clone()).text_xs().text_color(muted)),
                        );
                    }
                    children = children.child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .px(px(6.))
                            .py(px(2.))
                            .child(Label::new("▾").text_xs().text_color(muted))
                            .child(db_icon("layout-grid", 12.))
                            .child(Label::new("表").text_xs().text_color(text_col))
                            .child(
                                div()
                                    .px(px(5.))
                                    .rounded(px(8.))
                                    .bg(super::ui_style::tinted(0x8b99ad, 0.14))
                                    .child(
                                        Label::new(active_tables.len().to_string())
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            ),
                    );
                    if active_tables.is_empty() {
                        children = children.child(
                            div().px(px(6.)).py(px(2.)).child(
                                Label::new("无表").text_xs().text_color(muted),
                            ),
                        );
                    } else {
                        for (ti, table) in active_tables.iter().enumerate() {
                            let table_name = table.clone();
                            let selected = schema_table.as_deref() == Some(table.as_str());
                            let schema_handle = this.clone();
                            let schema_table_name = table_name.clone();
                            let index_handle = this.clone();
                            let index_table_name = table_name.clone();
                            let query_handle = this.clone();
                            let query_table_name = table_name.clone();
                            let row = h_flex()
                                .id(ElementId::Name(format!("db-table-item-{}", ti).into()))
                                .h(px(26.))
                                .w_full()
                                .items_center()
                                .gap(px(6.))
                                .px(px(6.))
                                .rounded(px(4.))
                                .when(selected, |d| {
                                    d.bg(super::ui_style::tinted(0x5fc8f5, 0.08))
                                })
                                .hover(|s| s.bg(super::ui_style::tinted(0x5fc8f5, 0.07)))
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("db-table-schema-{}", ti).into(),
                                        ))
                                        .flex()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .items_center()
                                        .gap(px(6.))
                                        .on_click(move |_, _, app| {
                                            let name = schema_table_name.clone();
                                            let idx_name = index_table_name.clone();
                                            let _ = schema_handle.update(app, |v, cx| {
                                                v.show_schema(&name, cx)
                                            });
                                            let _ = index_handle.update(app, |v, cx| {
                                                v.load_indexes(idx_name.clone(), cx)
                                            });
                                        })
                                        .child(db_icon("file-text", 12.))
                                        .child(
                                            div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                                Label::new(table_name.clone())
                                                    .text_xs()
                                                    .text_color(text_col),
                                            ),
                                        ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("db-table-query-{}", ti).into(),
                                    ))
                                    .ghost()
                                    .xsmall()
                                    .label("查")
                                    .on_click(move |_, _, app| {
                                        let name = query_table_name.clone();
                                        let _ = query_handle.update(app, |v, cx| {
                                            v.insert_table_sql(&name, cx)
                                        });
                                    }),
                                );
                            children = children.child(row);
                        }
                    }
                    tree_children.push(children.into_any_element());
                }
            }
        }

        let left_tree = v_flex()
            .id("db-left-tree")
            .w(px(self.tree_width))
            .flex_shrink_0()
            .h_full()
            .min_h(px(0.))
            .min_w(px(0.))
            .overflow_hidden()
            .border_r_1()
            .border_color(border)
            .bg(card_bg)
            .child(
                h_flex()
                    .id("db-tree-header")
                    .h(px(38.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .child(db_icon("server", 14.))
                            .child(Label::new("连接").text_xs().text_color(text_col))
                            .child(
                                div()
                                    .px(px(6.))
                                    .rounded(px(8.))
                                    .bg(super::ui_style::tinted(0x8b99ad, 0.14))
                                    .child(
                                        Label::new(connections.len().to_string())
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("db-conn-add")
                            .ghost()
                            .xsmall()
                            .label("+")
                            .bg(super::ui_style::tinted(0x5fc8f5, 0.10))
                            .text_color(primary_col)
                            .on_click(cx.listener(|v, _, _, cx| v.open_add_conn(cx))),
                    ),
            )
            .child(
                div()
                    .id("db-tree-search-wrap")
                    .px(px(10.))
                    .py(px(8.))
                    .child(Input::new(&search_input).id("db-tree-search").w_full()),
            )
            .child(
                div()
                    .id("db-tree-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(6.))
                    .py(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(tree_children),
            );

        // 可拖拽分隔条：用拖拽起始时指针在句柄内的偏移反算目标宽，避免随句柄移动抖动/残留
        let handle_tree = this.clone();
        let resize_drag = DbResizeDrag {
            grab_offset: Cell::new(0.),
        };
        let split_handle = div()
            .id("db-split-handle")
            .w(px(4.))
            .h_full()
            .flex_shrink_0()
            .bg(border)
            .hover(|s| s.bg(primary_col))
            .on_drag(resize_drag, move |payload, offset, _, cx| {
                // 拖拽阈值的首个 move 才触发 drag，offset 可能是阈值位移后的值；
                // 句柄只有 4px 宽，钳制到句柄范围即可贴合指针且不再滞后/抖动
                payload
                    .grab_offset
                    .set((offset.x.to_f64() as f32).clamp(0.0, 4.0));
                cx.new(|_| DbResizeGhost)
            })
            .on_drag_move(move |ev: &gpui_kit::gpui::DragMoveEvent<DbResizeDrag>, _, app| {
                let pointer_x = ev.event.position.x.to_f64() as f32;
                let bounds_left = ev.bounds.left().to_f64() as f32;
                let payload = ev.drag(app);
                let grab_offset = payload.grab_offset.get();
                let _ = handle_tree.update(app, |v, cx| {
                    // bounds_left 与当前 tree_width 同帧；content_left = bounds_left - tree_width
                    let content_left = bounds_left - v.tree_width;
                    let w = clamp_tree_width(pointer_x - content_left - grab_offset);
                    if (w - v.tree_width).abs() > 0.05 {
                        v.tree_width = w;
                        cx.notify();
                    }
                });
            });

        // ---------- 右侧工作区 ----------
        let tab_items: Vec<AnyElement> = tab_titles
            .into_iter()
            .enumerate()
            .map(|(i, title)| {
                let active = i == active_tab;
                let sel_handle = entity_handle.clone();
                let close_handle = entity_handle.clone();
                h_flex()
                    .id(ElementId::Name(format!("db-tab-{}-wrap", i).into()))
                    .relative()
                    .h(px(27.))
                    .min_w(px(96.))
                    .max_w(px(210.))
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.))
                    .px(px(8.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(if active { border } else { super::ui_style::tinted(0x8b99ad, 0.10) })
                    .bg(if active {
                        card_bg
                    } else {
                        super::ui_style::tinted(0x8b99ad, 0.06)
                    })
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(0.))
                                .left(px(0.))
                                .right(px(0.))
                                .h(px(2.))
                                .rounded(px(2.))
                                .bg(primary_col),
                        )
                    })
                    .child(
                        div()
                            .id(ElementId::Name(format!("db-tab-{}", i).into()))
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .items_center()
                            .gap(px(5.))
                            .on_click(move |_, _, app| {
                                let _ = sel_handle
                                    .update(app, |v, cx| v.select_tab(i, cx));
                            })
                            .child(db_icon("file-text", 13.))
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                    Label::new(title)
                                        .text_xs()
                                        .text_color(if active { text_col } else { muted }),
                                ),
                            ),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("db-tab-close-{}", i).into()))
                            .ghost()
                            .xsmall()
                            .label("×")
                            .on_click(move |_, _, app| {
                                let _ = close_handle
                                    .update(app, |v, cx| v.close_tab(i, cx));
                            }),
                    )
                    .into_any_element()
            })
            .collect();

        let tabbar = h_flex()
            .id("db-sql-tabs")
            .h(px(32.))
            .w_full()
            .flex_shrink_0()
            .items_end()
            .gap(px(2.))
            .px(px(4.))
            .pt(px(4.))
            .bg(super::ui_style::sidebar_bg())
            .border_b_1()
            .border_color(border)
            .children(tab_items)
            .child(
                Button::new("db-tab-add")
                    .ghost()
                    .xsmall()
                    .label("+")
                    .on_click(cx.listener(|v, _, _, cx| v.add_tab(cx))),
            )
            .child(div().flex_1());

        let schema_panel: Option<AnyElement> = schema_table.as_ref().map(|table| {
            div()
                .id("db-schema-panel")
                .px(px(12.))
                .py(px(4.))
                .flex()
                .gap(px(12.))
                .flex_wrap()
                .bg(page_bg)
                .border_b_1()
                .border_color(border)
                .child(Label::new(format!("{} 表结构:", table)).text_xs().text_color(text_col))
                .children(schema_columns.clone().into_iter().enumerate().map(|(i, c)| {
                    Label::new(format!(
                        "{}{} {}{}",
                        c.name,
                        if c.pk { " (PK)" } else { "" },
                        c.type_name,
                        if c.nullable { "" } else { " NOT NULL" }
                    ))
                    .text_xs()
                    .text_color(muted)
                    .id(ElementId::Name(format!("schema-col-{}", i).into()))
                }))
                .when(!indexes.is_empty(), |panel| {
                    panel.child(
                        Label::new(format!(
                            "索引: {}",
                            indexes
                                .iter()
                                .map(|(n, u, _)| format!(
                                    "{}{}",
                                    n,
                                    if *u { "(unique)" } else { "" }
                                ))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                        .text_xs()
                        .text_color(muted)
                        .id("schema-indexes"),
                    )
                })
                .into_any_element()
        });

        let active_badge = active_item.as_ref().map(|_| {
            h_flex()
                .items_center()
                .gap(px(4.))
                .px(px(8.))
                .py(px(3.))
                .rounded(px(6.))
                .bg(super::ui_style::tinted(0x5fc8f5, 0.10))
                .child(db_icon(
                    match active_type_raw.as_str() {
                        "redis" => "key",
                        "sqlite" => "file-text",
                        _ => "database",
                    },
                    12.,
                ))
                .child(Label::new(active_name.clone()).text_xs().text_color(primary_col))
                .into_any_element()
        });

        let line_count = if editor_value.is_empty() {
            1
        } else {
            editor_value.lines().count().max(1)
        };
        let editor_block = v_flex()
            .id("db-editor-block")
            .h(px(238.))
            .flex_shrink_0()
            .px(px(12.))
            .py(px(8.))
            .gap(px(6.))
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .h(px(28.))
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.))
                            .when_some(active_badge, |row, badge| row.child(badge))
                            .child(
                                Label::new(if unlock_active {
                                    "写解锁 · 逐次确认"
                                } else {
                                    "默认只读"
                                })
                                .text_xs()
                                .text_color(muted)
                                .id("db-editor-hint"),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                Button::new("sql-run")
                                    .primary()
                                    .xsmall()
                                    .label(if running { "执行中…" } else { "执行" })
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.run_selected_sql(cx)
                                    })),
                            )
                            .child(
                                Button::new("sql-format")
                                    .ghost()
                                    .xsmall()
                                    .label("格式化")
                                    .on_click(cx.listener(|view, _, _, cx| view.format_sql(cx))),
                            )
                            .child(
                                Button::new("sql-clear")
                                    .ghost()
                                    .xsmall()
                                    .label("清空")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.set_editor_sql(String::new(), cx)
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("sql-editor-container")
                    .flex_1()
                    .min_h(px(0.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .overflow_hidden()
                    .track_focus(&self.focus_handle)
                    .child(Editor::new(&editor).h(px(150.))),
            )
            .child(
                h_flex()
                    .id("sql-editor-status")
                    .h(px(22.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .px(px(8.))
                    .rounded(px(4.))
                    .bg(super::ui_style::tinted(0x8b99ad, 0.08))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .items_center()
                            .when_some(elapsed, |row, ms| {
                                row.child(
                                    Label::new(format!("{}ms", ms))
                                        .text_xs()
                                        .text_color(primary_col),
                                )
                            })
                            .when(result_rows > 0, |row| {
                                row.child(
                                    Label::new(format!("{} 行", result_rows))
                                        .text_xs()
                                        .text_color(super::ui_style::color(0x22c55e)),
                                )
                            })
                            .when(!tab_raw_sql.is_empty(), |row| {
                                row.child(
                                    Label::new(format!(
                                        "已执行: {}",
                                        tab_raw_sql.chars().take(60).collect::<String>()
                                    ))
                                    .text_xs()
                                    .text_color(muted),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .items_center()
                            .child(
                                Label::new(format!("{} 字符", editor_value.chars().count()))
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(
                                Label::new(format!("{} 行", line_count))
                                    .text_xs()
                                    .text_color(muted),
                            ),
                    ),
            );

        let mut results = v_flex()
            .id("db-results")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .px(px(8.))
            .py(px(6.))
            .gap(px(4.));
        if let Some(err) = result_error {
            results = results.child(
                Label::new(format!("SQL 错误: {}", err))
                    .text_xs()
                    .text_color(super::ui_style::color(0xf87171))
                    .id("db-result-error"),
            );
        }
        results = results.child(
            div()
                .id("db-grid-wrap")
                .flex_1()
                .min_h(px(0.))
                .child(DataTable::new(&table_state).stripe(true).bordered(true)),
        );

        let history_panel: Option<AnyElement> = show_history.then(|| {
            let mut panel = v_flex()
                .id("db-history-panel")
                .max_h(px(140.))
                .flex_shrink_0()
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(4.))
                .gap(px(4.))
                .bg(card_bg)
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(
                            Label::new(format!("查询历史（最近 {} 条）", history.len()))
                                .text_xs()
                                .text_color(muted),
                        )
                        .child(
                            Button::new("history-clear")
                                .xsmall()
                                .label("清空历史")
                                .on_click(cx.listener(|view, _, _, cx| view.clear_history(cx))),
                        ),
                );
            for (i, h) in history.iter().enumerate() {
                let handle = entity_handle.clone();
                let sql = h.sql.clone();
                panel = panel.child(
                    h_flex()
                        .id(ElementId::Name(format!("history-row-{}", i).into()))
                        .gap(px(8.))
                        .items_center()
                        .child(
                            Button::new(ElementId::Name(
                                format!("history-fill-{}", i).into(),
                            ))
                            .xsmall()
                            .label(h.sql.chars().take(90).collect::<String>())
                            .on_click(move |_, _, app| {
                                let sql = sql.clone();
                                let _ = handle.update(app, |view, cx| {
                                    view.set_editor_sql(sql, cx)
                                });
                            }),
                        )
                        .child(
                            Label::new(format!("{}行 {}ms", h.row_count, h.elapsed_ms))
                                .text_xs()
                                .text_color(muted),
                        ),
                );
            }
            panel.into_any_element()
        });

        let favorites_panel: Option<AnyElement> = show_favorites.then(|| {
            let mut panel = v_flex()
                .id("db-favorites-panel")
                .max_h(px(140.))
                .flex_shrink_0()
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(4.))
                .gap(px(4.))
                .bg(card_bg)
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(Label::new("SQL 收藏").text_xs().text_color(muted))
                        .child(Input::new(&favorite_name_input).w(px(180.)))
                        .child(
                            Button::new("favorite-save")
                                .xsmall()
                                .label("收藏当前 SQL")
                                .on_click(cx.listener(|view, _, _, cx| view.save_favorite(cx))),
                        ),
                );
            for (i, f) in favorites.iter().enumerate() {
                let sql = f.sql.clone();
                let fav_id = f.id;
                let h = entity_handle.clone();
                let h2 = h.clone();
                let h3 = h.clone();
                panel = panel.child(
                    h_flex()
                        .id(ElementId::Name(format!("fav-row-{}", i).into()))
                        .gap(px(8.))
                        .items_center()
                        .child(
                            Button::new(ElementId::Name(format!("fav-fill-{}", i).into()))
                                .xsmall()
                                .label(format!(
                                    "{}: {}",
                                    f.name,
                                    f.sql.chars().take(60).collect::<String>()
                                ))
                                .on_click(move |_, _, app| {
                                    let sql = sql.clone();
                                    let _ = h2.update(app, |view, cx| {
                                        view.set_editor_sql(sql, cx)
                                    });
                                }),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("fav-del-{}", i).into()))
                                .xsmall()
                                .label("删除")
                                .on_click(move |_, _, app| {
                                    let _ = h3.update(app, |view, cx| {
                                        view.delete_favorite(fav_id, cx)
                                    });
                                }),
                        ),
                );
            }
            panel.into_any_element()
        });

        let footer = v_flex()
            .id("db-footer")
            .flex_shrink_0()
            .w_full()
            .border_t_1()
            .border_color(border)
            .bg(card_bg)
            .child(
                h_flex()
                    .id("db-status-bar")
                    .px(px(12.))
                    .py(px(4.))
                    .gap(px(12.))
                    .items_center()
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                            Label::new(status.clone())
                                .text_xs()
                                .text_color(muted)
                                .id("db-status"),
                        ),
                    )
                    .when_some(elapsed, |row, ms| {
                        row.child(
                            Label::new(format!("耗时 {} ms", ms))
                                .text_xs()
                                .text_color(muted)
                                .id("db-elapsed"),
                        )
                    })
                    .when_some(limit_hint, |row, hint| {
                        row.child(
                            Label::new(hint)
                                .text_xs()
                                .text_color(muted)
                                .id("db-limit-hint"),
                        )
                    })
                    .when_some(csv_path, |row, path| {
                        row.child(
                            Label::new(format!("CSV: {}", path))
                                .text_xs()
                                .text_color(muted)
                                .id("db-csv-path"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .id("db-pager")
                    .px(px(12.))
                    .py(px(4.))
                    .gap(px(6.))
                    .items_center()
                    .flex_wrap()
                    .child(
                        div().flex_1().min_w(px(160.)).overflow_hidden().child(
                            Label::new(page_status)
                                .text_xs()
                                .text_color(text_col)
                                .id("page-status"),
                        ),
                    )
                    .child(Label::new("每页").text_xs().text_color(muted))
                    .child(
                        div()
                            .w(px(78.))
                            .flex_shrink_0()
                            .child(self.page_size_dropdown.element("db-page-size", 78.)),
                    )
                    .child(
                        Button::new("page-first")
                            .xsmall()
                            .label("首页")
                            .on_click(cx.listener(|view, _, _, cx| view.goto_page(1, cx))),
                    )
                    .child(
                        Button::new("page-prev")
                            .xsmall()
                            .label("上一页")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.goto_page(view.tab().page.saturating_sub(1), cx)
                            })),
                    )
                    .child(
                        Button::new("page-next")
                            .xsmall()
                            .label("下一页")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.goto_page(view.tab().page + 1, cx)
                            })),
                    )
                    .child(
                        Button::new("page-last")
                            .xsmall()
                            .label("末页")
                            .on_click(cx.listener(|view, _, _, cx| {
                                let max = view
                                    .tab()
                                    .total_count
                                    .map(|t| (t as usize).div_ceil(view.page_size).max(1));
                                if let Some(p) = max {
                                    view.goto_page(p, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("page-count")
                            .xsmall()
                            .label("统计总行数")
                            .on_click(cx.listener(|view, _, _, cx| view.count_total(cx))),
                    )
                    .child(
                        Button::new("csv-export")
                            .xsmall()
                            .label("导出本页 CSV")
                            .on_click(cx.listener(|view, _, _, cx| view.export_csv(cx))),
                    )
                    .child(
                        Button::new("toggle-history")
                            .xsmall()
                            .when(show_history, |b| b.primary())
                            .label("历史")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_history = !view.show_history;
                                view.show_favorites = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("toggle-favorites")
                            .xsmall()
                            .when(show_favorites, |b| b.primary())
                            .label("收藏")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_favorites = !view.show_favorites;
                                view.show_history = false;
                                cx.notify();
                            })),
                    ),
            );

        let mut right = v_flex()
            .id("db-right-workspace")
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .min_h(px(0.))
            .overflow_hidden();
        right = right.child(tabbar);
        if let Some(panel) = schema_panel {
            right = right.child(panel);
        }
        right = right.child(editor_block).child(results);
        if let Some(panel) = history_panel {
            right = right.child(panel);
        }
        if let Some(panel) = favorites_panel {
            right = right.child(panel);
        }
        right = right.child(footer);

        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(page_bg)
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
            .child(toolbar)
            .child(
                h_flex()
                    .id("db-main-split")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .items_start()
                    .overflow_hidden()
                    .child(left_tree)
                    .child(split_handle)
                    .child(right),
            );

        if confirm_unlock {
            root = root.child(
                div()
                    .id("db-unlock-dialog")
                    .px(px(12.))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .bg(card_bg)
                    .border_b_1()
                    .border_color(super::ui_style::color(0xf59e0b))
                    .child(
                        Label::new("风险确认：解锁数据库写操作")
                            .text_sm()
                            .text_color(super::ui_style::color(0xf59e0b))
                            .id("db-unlock-title"),
                    )
                    .child(
                        Label::new("解锁后可执行 INSERT/UPDATE/DELETE/CREATE/ALTER/DROP/TRUNCATE 写 SQL，可能永久修改或删除当前连接的数据；仅本次会话当前连接 5 分钟内有效，切换连接或超时自动回落只读；每条写 SQL 仍需逐次确认，多语句拼接与 PRAGMA/ATTACH 等绕过继续拦截；DROP/TRUNCATE/ALTER 与无 WHERE 的 UPDATE/DELETE 需额外强确认。")
                            .text_xs()
                            .text_color(text_col)
                            .id("db-unlock-risk"),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .justify_end()
                            .child(
                                Button::new("db-unlock-cancel")
                                    .xsmall()
                                    .label("保持只读")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.confirm_unlock = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-unlock-yes")
                                    .xsmall()
                                    .danger()
                                    .label("我已知晓风险，临时解锁")
                                    .on_click(cx.listener(|v, _, _, cx| v.confirm_write_unlock(cx))),
                            ),
                    ),
            );
        }
        if let Some((sql, risk)) = pending_write {
            let high = risk == WriteRisk::HighRisk;
            root = root.child(
                div()
                    .id("db-write-confirm-dialog")
                    .px(px(12.))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .bg(card_bg)
                    .border_b_1()
                    .border_color(super::ui_style::color(0xf87171))
                    .child(
                        Label::new(if high {
                            "高危写操作强确认（可能影响全表或表结构）"
                        } else {
                            "逐次确认写 SQL"
                        })
                        .text_sm()
                        .text_color(super::ui_style::color(0xf87171))
                        .id("db-write-confirm-title"),
                    )
                    .child(
                        Label::new(sql.chars().take(220).collect::<String>())
                            .text_xs()
                            .text_color(text_col)
                            .id("db-write-confirm-sql"),
                    )
                    .when(high, |p| {
                        p.child(
                            Label::new("该语句属于 DROP/TRUNCATE/ALTER 或无 WHERE 的 UPDATE/DELETE，将直接作用于当前数据库，请再次确认目标连接与WHERE条件！")
                                .text_xs()
                                .text_color(super::ui_style::color(0xf59e0b)),
                        )
                    })
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .justify_end()
                            .child(
                                Button::new("db-write-cancel")
                                    .xsmall()
                                    .label("取消执行")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.pending_write = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-write-yes")
                                    .xsmall()
                                    .danger()
                                    .label(if high {
                                        "我已知晓，仍要执行高危语句"
                                    } else {
                                        "确认执行写 SQL"
                                    })
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.confirm_write_execution(cx)
                                    })),
                            ),
                    ),
            );
        }

        if conn_form_open {
            let is_edit = !self.conn_form.id.is_empty();
            let is_sqlite = self.conn_form.db_type == "sqlite";
            let is_redis = self.conn_form.db_type == "redis";
            let is_es = self.conn_form.db_type == "elasticsearch";

            let header = h_flex()
                .justify_between()
                .items_center()
                .px(px(24.))
                .py(px(18.))
                .border_b_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(db_icon(if is_edit { "pencil" } else { "archive" }, 16.))
                        .child(
                            Label::new(if is_edit { "编辑连接" } else { "添加数据库连接" })
                                .text_lg()
                                .text_color(text_col)
                                .id("db-conn-form-title"),
                        ),
                )
                .child(
                    Button::new("db-conn-form-x")
                        .ghost()
                        .xsmall()
                        .label("×")
                        .on_click(cx.listener(|v, _, _, cx| v.close_conn_form(cx))),
                );

            let row1 = h_flex()
                .id("db-conn-form-row1")
                .gap(px(16.))
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(4.))
                        .child(Label::new("连接名称 *").text_xs().text_color(muted))
                        .child(
                            Input::new(self.conn_name_input.as_ref().expect("init"))
                                .id("db-conn-name")
                                .w_full(),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(4.))
                        .child(Label::new("数据库类型 *").text_xs().text_color(muted))
                        .child(self.conn_dropdown.element("db-conn-type", 224.)),
                );

            let sqlite_row = v_flex()
                .id("db-conn-form-sqlite")
                .gap(px(4.))
                .child(Label::new("数据库文件路径").text_xs().text_color(muted))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(
                            Input::new(self.conn_path_input.as_ref().expect("init"))
                                .id("db-conn-path")
                                .flex_1(),
                        )
                        .child(self.browse_sqlite_button(cx)),
                );

            let net_fields = v_flex()
                .id("db-conn-form-net")
                .gap(px(12.))
                .child(
                    h_flex()
                        .gap(px(16.))
                        .items_start()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(4.))
                                .child(Label::new("主机地址").text_xs().text_color(muted))
                                .child(
                                    Input::new(self.conn_host_input.as_ref().expect("init"))
                                        .id("db-conn-host")
                                        .w_full(),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(4.))
                                .child(Label::new("端口").text_xs().text_color(muted))
                                .child(
                                    Input::new(self.conn_port_input.as_ref().expect("init"))
                                        .id("db-conn-port")
                                        .w_full(),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap(px(16.))
                        .items_start()
                        .when(!is_redis, |row| {
                            row.child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(4.))
                                    .child(Label::new("用户名").text_xs().text_color(muted))
                                    .child(
                                        Input::new(
                                            self.conn_user_input.as_ref().expect("init"),
                                        )
                                        .id("db-conn-user")
                                        .w_full(),
                                    ),
                            )
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(4.))
                                .child(Label::new("密码").text_xs().text_color(muted))
                                .child(
                                    Input::new(
                                        self.conn_password_input.as_ref().expect("init"),
                                    )
                                    .id("db-conn-password")
                                    .mask_toggle()
                                    .w_full(),
                                ),
                        ),
                )
                .when(!is_sqlite && !is_redis && !is_es, |fields| {
                    fields.child(
                        v_flex()
                            .gap(px(4.))
                            .child(Label::new("数据库名").text_xs().text_color(muted))
                            .child(
                                Input::new(self.conn_dbname_input.as_ref().expect("init"))
                                    .id("db-conn-db-name")
                                    .w_full(),
                            ),
                    )
                })
                .when(is_redis, |fields| {
                    fields.child(
                        v_flex()
                            .gap(px(4.))
                            .child(Label::new("数据库索引").text_xs().text_color(muted))
                            .child(
                                Input::new(
                                    self.conn_db_index_input.as_ref().expect("init"),
                                )
                                .id("db-conn-db-index")
                                .w_full(),
                            ),
                    )
                })
                .child(div().h(px(1.)).w_full().bg(border))
                .child(
                    h_flex()
                        .id("db-conn-approval-panel")
                        .gap(px(8.))
                        .items_center()
                        .p_2()
                        .rounded(px(8.))
                        .bg(super::ui_style::tinted(0xf59e0b, 0.05))
                        .border_1()
                        .border_color(super::ui_style::tinted(0xf59e0b, 0.20))
                        .child(
                            Checkbox::new("db-conn-approval")
                                .checked(self.conn_form.requires_approval)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.conn_form.requires_approval =
                                        !v.conn_form.requires_approval;
                                    cx.notify();
                                })),
                        )
                        .child(
                            v_flex()
                                .gap(px(2.))
                                .child(
                                    h_flex()
                                        .gap(px(4.))
                                        .items_center()
                                        .child(db_icon("lock", 14.))
                                        .child(
                                            Label::new("SQL 执行审核")
                                                .text_xs()
                                                .text_color(text_col),
                                        ),
                                )
                                .child(
                                    Label::new("开启后 CLI 无法执行 SQL，GUI 执行前需要确认")
                                        .text_xs()
                                        .text_color(muted),
                                ),
                        ),
                );

            let body = v_flex()
                .id("db-conn-form-body")
                .px(px(24.))
                .py(px(20.))
                .gap(px(12.))
                .child(row1)
                .when(is_sqlite, |b| b.child(sqlite_row))
                .when(!is_sqlite, |b| b.child(net_fields));

            let footer = h_flex()
                .id("db-conn-form-actions")
                .px(px(24.))
                .py(px(16.))
                .gap(px(8.))
                .justify_end()
                .items_center()
                .border_t_1()
                .border_color(border)
                .child(
                    Button::new("db-conn-test-form")
                        .ghost()
                        .xsmall()
                        .label(if conn_testing { "测试中..." } else { "测试连接" })
                        .on_click(cx.listener(|v, _, _, cx| v.test_conn_form(cx))),
                )
                .child(
                    Button::new("db-conn-cancel")
                        .ghost()
                        .xsmall()
                        .label("取消")
                        .on_click(cx.listener(|v, _, _, cx| v.close_conn_form(cx))),
                )
                .child(
                    Button::new("db-conn-save")
                        .primary()
                        .xsmall()
                        .label("保存")
                        .on_click(cx.listener(|v, _, _, cx| v.save_conn(cx))),
                );

            let modal = card("db-conn-form")
                .p_0()
                .w(px(520.))
                .rounded(px(12.))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(header)
                .child(body)
                .when(!conn_form_error.is_empty(), |m| {
                    m.child(
                        Label::new(conn_form_error.clone())
                            .id("db-conn-form-error")
                            .text_xs()
                            .text_color(super::ui_style::color(0xf87171))
                            .px(px(24.))
                            .pb(px(4.)),
                    )
                })
                .child(footer)
                .when_some(conn_test_result, |m, res| {
                    let (ok, msg) = match res {
                        Ok(()) => (true, "连接成功！".to_string()),
                        Err(e) => {
                            let full = format!("连接失败: {}", e);
                            let short = if full.chars().count() > 68 {
                                format!("{}…", full.chars().take(68).collect::<String>())
                            } else {
                                full
                            };
                            (false, short)
                        }
                    };
                    let color_hex = if ok { 0x22c55e } else { 0xef4444 };
                    m.child(
                        h_flex()
                            .id("db-conn-test-result")
                            .mx(px(24.))
                            .mb(px(20.))
                            .px(px(12.))
                            .py(px(8.))
                            .gap(px(8.))
                            .items_center()
                            .rounded(px(8.))
                            .bg(super::ui_style::tinted(color_hex, 0.14))
                            .border_1()
                            .border_color(super::ui_style::tinted(color_hex, 0.35))
                            .child(
                                Label::new(if ok { "✓" } else { "!" })
                                    .text_xs()
                                    .text_color(super::ui_style::color(color_hex)),
                            )
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                    Label::new(msg)
                                        .text_xs()
                                        .text_color(super::ui_style::color(color_hex)),
                                ),
                            ),
                    )
                });
            root = root.child(modal_overlay("db-conn-form-overlay", modal));
        }

        if let Some(did) = confirm_delete_conn {
            let conn_name = connections
                .iter()
                .find(|c| c.id == did)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| did.clone());
            let del_handle = this.clone();
            let del_id = did.clone();
            root = root.child(modal_overlay(
                "db-conn-del-overlay",
                super::ui_style::modal_card("db-conn-del-confirm")
                    .w(px(400.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title("删除数据库连接").id("db-conn-del-title"),
                        super::ui_style::modal_close_btn("db-conn-del-x")
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.confirm_delete_conn = None;
                                cx.notify();
                            })),
                    ))
                    .child(div().px(px(24.)).py(px(18.))
                        .child(Label::new(format!(
                            "确认删除数据库连接「{}」？此操作不可恢复。",
                            conn_name
                        ))
                        .text_sm()
                        .text_color(text_col)
                        .id("db-conn-del-text")))
                    .child(super::ui_style::modal_footer(
                        h_flex().justify_end().gap(px(8.))
                            .child(
                                Button::new("db-conn-del-no")
                                    .ghost()
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.confirm_delete_conn = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-conn-del-yes")
                                    .danger()
                                    .xsmall()
                                    .label("确认删除")
                                    .on_click(move |_, _, app| {
                                        let d = del_id.clone();
                                        let _ = del_handle
                                            .update(app, |v, cx| v.delete_conn(d, cx));
                                    }),
                            ),
                    )),
            ));
        }

        root
    }
}

impl DatabaseView {
    fn browse_sqlite_button(&self, cx: &mut Context<Self>) -> gpui_kit::component::button::Button {
        let entity = cx.entity().clone();
        let wh = self.window;
        super::ui_style::secondary_btn("db-browse-sqlite").xsmall().label("选择")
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
