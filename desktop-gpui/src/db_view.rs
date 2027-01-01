//! M3 + M7 数据库浏览、tree-sitter SQL 编辑器、服务端分页 DataTable、表结构/历史/收藏/CSV。

use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::Icon;
use super::bridge::CoreBridge;
use super::file_picker::{render_file_picker, FilePickerHost, FilePickerState};
use super::dropdown::{Dropdown, on_select_confirm};
use super::icons::tabler_icon;
use super::ui_style::{card, modal_overlay};
use super::db_conn_state::{
    ColumnInfo, DbForm, IndexDisplay, parse_create_sql, parse_first_col_strings,
    parse_primary_keys, parse_sqlite_index_list, parse_table_structure,
};
use super::db_history::{FavoriteEntry, HistoryEntry, LiteDbTools, export_result_to_csv};
use super::db_sql::{
    SchemaColumn, WriteRisk, WriteUnlock, check_read_only_sql, classify_write_sql, parse_count_result,
    parse_sqlite_table_info, schema_sql_for, wrap_count_sql, wrap_page_sql,
};
use super::db_state::{
    CellValue, DbConnectionItem, QueryResult, compact_diff_value, data_diff_key_label,
    data_diff_preview_sql, data_diff_summary, default_field_mapping, diff_action,
    diff_sql_executable, parse_connections, structure_ddl_preview, structure_deploy_script,
};
use super::db_table::{
    FILTER_OPS, InsertFieldInput, StructColumn, StructIndex, build_filters_json,
    build_insert_values, build_row_key, build_update_cell_values, completion_candidates,
    explain_sql, extract_create_sql, filter_op_code, parse_object_names,
    parse_structure_response, parse_table_page, split_sql_statements, validate_readonly_statements,
};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{CompletionProvider, Editor, EditorState, Input, InputEvent, InputState, Rope};
use gpui_kit::component::table::{Column, ColumnSort, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable, Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, ClickEvent, Context, DispatchPhase, ElementId, Entity,
    FocusHandle, IntoElement, KeyDownEvent, Render, SharedString, Styled, Task, Window, canvas, div, px,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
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

/// 标签类型：SQL 查询 / 表结构独立 Tab
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabKind {
    Query,
    TableStructure { table: String, scope: String },
}

/// 每个 SQL 查询标签独立的编辑器、结果表、分页状态与查询历史。
pub struct SqlTab {
    pub title: String,
    pub kind: TabKind,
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
    pub uid: usize,
    pub table: Option<TableMeta>,
    pub result_sets: Vec<QueryResult>,
    pub result_set_labels: Vec<String>,
    pub active_result_set: usize,
    // 表结构独立 Tab 状态
    pub struct_columns: Vec<ColumnInfo>,
    pub struct_indexes: Vec<IndexDisplay>,
    pub struct_create_sql: Option<String>,
    pub struct_create_hint: Option<String>,
    pub struct_loading: bool,
    pub struct_error: String,
    pub struct_subtab: usize,
}

impl SqlTab {
    fn new(
        window: &mut Window,
        cx: &mut App,
        title: String,
        uid: usize,
        catalog: Rc<RefCell<CompletionCatalog>>,
    ) -> Self {
        let editor = new_sql_editor(window, cx, catalog);
        let result = Rc::new(RefCell::new(QueryResult::default()));
        let table_state = cx.new(|cx| {
            TableState::new(QueryTableDelegate::new(result.clone()), window, cx)
        });
        Self {
            title,
            kind: TabKind::Query,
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
            uid,
            table: None,
            result_sets: Vec::new(),
            result_set_labels: Vec::new(),
            active_result_set: 0,
            struct_columns: Vec::new(),
            struct_indexes: Vec::new(),
            struct_create_sql: None,
            struct_create_hint: None,
            struct_loading: false,
            struct_error: String::new(),
            struct_subtab: 0,
        }
    }

    fn new_structure(
        window: &mut Window,
        cx: &mut App,
        title: String,
        table: String,
        scope: String,
        uid: usize,
        catalog: Rc<RefCell<CompletionCatalog>>,
    ) -> Self {
        let mut tab = Self::new(window, cx, title, uid, catalog);
        tab.kind = TabKind::TableStructure { table, scope };
        tab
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

/// SQL 自动补全数据源（连接/表加载后由视图更新，编辑器补全 Provider 共享读取）。
#[derive(Default, Clone)]
pub struct CompletionCatalog {
    pub tables: Vec<String>,
    pub views: Vec<String>,
    pub columns: Vec<(String, String, String)>,
}

pub struct SqlCompletionProvider {
    pub catalog: Rc<RefCell<CompletionCatalog>>,
}

impl CompletionProvider for SqlCompletionProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _trigger: lsp_types::CompletionContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Task<anyhow::Result<lsp_types::CompletionResponse>> {
        let full = text.to_string();
        let cat = self.catalog.borrow();
        let items = completion_candidates(&full, offset, &cat.tables, &cat.views, &cat.columns)
            .into_iter()
            .map(|s| lsp_types::CompletionItem {
                label: s.label,
                kind: Some(match s.kind {
                    "keyword" => lsp_types::CompletionItemKind::KEYWORD,
                    "table" => lsp_types::CompletionItemKind::STRUCT,
                    "view" => lsp_types::CompletionItemKind::INTERFACE,
                    _ => lsp_types::CompletionItemKind::FIELD,
                }),
                detail: Some(s.detail),
                ..Default::default()
            })
            .collect();
        Task::ready(Ok(lsp_types::CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
    }
}

fn new_sql_editor(
    window: &mut Window,
    cx: &mut App,
    catalog: Rc<RefCell<CompletionCatalog>>,
) -> Entity<EditorState> {
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language("sql")
            .placeholder(SQL_PLACEHOLDER);
        state.lsp_mut().completion_provider = Some(Rc::new(SqlCompletionProvider { catalog }));
        state
    })
}

/// 表数据标签页状态（dbx DataGrid 骨架：服务端分页/筛选/排序/真实增删改）。
pub struct TableMeta {
    pub conn_id: String,
    pub db_name: String,
    pub table: String,
    pub is_view: bool,
    pub columns: Vec<StructColumn>,
    pub column_types: Rc<RefCell<Vec<StructColumn>>>,
    pub primary_keys: Vec<String>,
    pub data: Rc<RefCell<QueryResult>>,
    pub grid: Entity<TableState<TableDataDelegate>>,
    pub page: usize,
    pub page_size: usize,
    pub total: Option<u64>,
    pub sort_col_selected: String,
    pub sort_dir_selected: String,
    pub sort_state: Rc<RefCell<(String, String)>>,
    pub filter_col_selected: String,
    pub filter_op_selected: String,
    pub filter_value: String,
    pub filter_value_input: Entity<InputState>,
    pub filter_col: Option<Dropdown>,
    pub filter_op: Option<Dropdown>,
    pub sort_col: Option<Dropdown>,
    pub sort_dir: Option<Dropdown>,
    pub page_size_dropdown: Option<Dropdown>,
    pub dropdowns_ready: bool,
    pub loading: bool,
    pub status: String,
    pub error: Option<String>,
    pub elapsed_ms: Option<u128>,
}

pub struct TableDataDelegate {
    data: Rc<RefCell<QueryResult>>,
    column_types: Rc<RefCell<Vec<StructColumn>>>,
    sort_state: Rc<RefCell<(String, String)>>,
    tab_uid: usize,
    view: Entity<DatabaseView>,
}

impl TableMeta {
    fn sync_sort_state(&self) {
        *self.sort_state.borrow_mut() = (
            self.sort_col_selected.clone(),
            self.sort_dir_selected.clone(),
        );
    }
}

impl TableDelegate for TableDataDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        self.data.borrow().columns.len()
    }

    fn rows_count(&self, _cx: &App) -> usize {
        self.data.borrow().rows.len()
    }

    fn column(&self, col_ix: usize, _cx: &App) -> Column {
        let name = self
            .data
            .borrow()
            .columns
            .get(col_ix)
            .cloned()
            .unwrap_or_default();
        let ty = self
            .column_types
            .borrow()
            .get(col_ix)
            .map(|c| c.type_name.clone())
            .unwrap_or_default();
        let title = if ty.is_empty() {
            name.clone()
        } else {
            format!("{}  ·  {}", name, ty)
        };
        let (sort_col, sort_dir) = self.sort_state.borrow().clone();
        let sort = if !sort_col.is_empty() && sort_col == name {
            Some(if sort_dir.eq_ignore_ascii_case("DESC") {
                ColumnSort::Descending
            } else {
                ColumnSort::Ascending
            })
        } else {
            None
        };
        let mut column = Column::new(name, title)
            .width(px(if col_ix == 0 { 130. } else { 190. }))
            .resizable(true);
        column = match sort {
            Some(sort) => column.sort(sort),
            None => column.sortable(),
        };
        column
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let name = self
            .data
            .borrow()
            .columns
            .get(col_ix)
            .cloned()
            .unwrap_or_default();
        let (col, dir) = match sort {
            ColumnSort::Ascending => (name, "ASC"),
            ColumnSort::Descending => (name, "DESC"),
            ColumnSort::Default => (String::new(), "ASC"),
        };
        let uid = self.tab_uid;
        let view = self.view.clone();
        let _ = view.update(cx, |v, cx| v.apply_table_sort(uid, &col, dir, cx));
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let data = self.data.borrow();
        let text = data.cell_display(row_ix, col_ix);
        let is_null = data.cell_is_null(row_ix, col_ix);
        let is_blob = data.cell_is_blob(row_ix, col_ix);
        drop(data);
        let view = self.view.clone();
        let uid = self.tab_uid;
        let label = Label::new(text)
            .id(ElementId::Name(format!("tcell-label-{}-{}-{}", uid, row_ix, col_ix).into()));
        div()
            .id(ElementId::Name(format!("tcell-{}-{}-{}", uid, row_ix, col_ix).into()))
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .px_2()
            .when(is_null, |this| this.text_color(gpui_kit::rgb(0x888899)))
            .when(is_blob, |this| this.text_color(gpui_kit::rgb(0x66aaff)))
            .on_click(move |ev, _, app| {
                let dbl = matches!(ev, ClickEvent::Mouse(e) if e.down.click_count >= 2);
                if dbl {
                    let _ = view.update(app, |v, cx| {
                        v.open_cell_editor_uid(uid, row_ix, col_ix, cx)
                    });
                }
            })
            .child(label)
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _cx: &App) -> Option<SharedString> {
        Some(self.data.borrow().cell_display(row_ix, col_ix).into())
    }
}

/// 单元格编辑弹窗（双击/工具栏打开，真实 UPDATE 落库）。
pub struct EditCellModal {
    pub tab_uid: usize,
    pub row: usize,
    pub col: usize,
    pub column: String,
    pub input: Entity<InputState>,
    pub is_null: bool,
    pub error: String,
    pub key: serde_json::Value,
    pub key_hint: String,
    pub read_only: bool,
}

pub struct InsertField {
    pub column: String,
    pub type_name: String,
    pub pk: bool,
    pub input: Entity<InputState>,
    pub is_null: bool,
}

/// 新增行弹窗（dbx 插入行表单：逐列填写/NULL 勾选，真实 INSERT 落库）。
pub struct InsertRowModal {
    pub tab_uid: usize,
    pub table: String,
    pub fields: Vec<InsertField>,
    pub error: String,
}

/// 删除行确认弹窗（按主键/整行定位真实 DELETE）。
pub struct DeleteRowModal {
    pub tab_uid: usize,
    pub row: usize,
    pub key: serde_json::Value,
    pub summary: String,
    pub error: String,
}

/// 表结构/索引/DDL 居中弹窗（dbx 结构面板）。
pub struct StructureModal {
    pub conn_id: String,
    pub table: String,
    pub loading: bool,
    pub error: Option<String>,
    pub columns: Vec<StructColumn>,
    pub indexes: Vec<StructIndex>,
    pub ddl: Option<String>,
    pub ddl_error: Option<String>,
}
#[derive(Clone, Debug, Default)]
struct StructureSyncState {
    step: usize,
    source_id: String,
    target_id: String,
    source_db: String,
    target_db: String,
    source_dbs: Vec<String>,
    target_dbs: Vec<String>,
    source_tables: Vec<String>,
    target_tables: Vec<String>,
    selected_tables: HashSet<String>,
    diffs: Vec<serde_json::Value>,
    deselected_diffs: HashSet<usize>,
    result: Option<serde_json::Value>,
    exec_result: Option<serde_json::Value>,
    busy: bool,
    error: String,
    bottom_tab: usize,
    source_connecting: bool,
    target_connecting: bool,
}

#[derive(Clone, Debug, Default)]
struct DataSyncState {
    step: usize,
    source_id: String,
    target_id: String,
    source_db: String,
    target_db: String,
    source_dbs: Vec<String>,
    target_dbs: Vec<String>,
    source_tables: Vec<String>,
    target_tables: Vec<String>,
    selected_tables: Vec<String>,
    table_source_cols: HashMap<String, Vec<String>>,
    table_target_cols: HashMap<String, Vec<String>>,
    table_pks: HashMap<String, Vec<String>>,
    field_mapping: HashMap<String, Vec<(String, String)>>,
    meta_loading: HashSet<String>,
    sync_mode: usize, // 0 full / 1 insert_only / 2 update_only
    use_tx: bool,
    clear_target: bool,
    diffs: Vec<serde_json::Value>,
    deselected_diffs: HashSet<usize>,
    result: Option<serde_json::Value>,
    exec_result: Option<serde_json::Value>,
    busy: bool,
    error: String,
    bottom_tab: usize,
}

#[derive(Clone, Debug)]
struct BackupObjectItem {
    kind: String, // "table" | "view"
    name: String,
    selected: bool,
    include_data: bool,
}

#[derive(Clone, Debug, Default)]
struct BackupState {
    conn_id: String,
    db_label: String,
    dbs: Vec<String>,
    objects: Vec<BackupObjectItem>,
    loading: bool,
    creating: bool,
    message: String,
    error: String,
    backups: Vec<serde_json::Value>,
    last_created: Option<serde_json::Value>,
}

fn db_type_label(t: &str) -> String {
    match t {
        "mysql" => "MySQL",
        "postgres" | "postgresql" => "PostgreSQL",
        "sqlite" => "SQLite",
        "redis" => "Redis",
        "elasticsearch" => "Elasticsearch",
        other => other,
    }
    .to_string()
}

fn load_conn_config(
    core: &supertool_core::logic::CoreService,
    id: &str,
) -> Result<DbConnectionConfig, String> {
    let id = id.to_string();
    let cfg = core.db_read(move |conn| {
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
    cfg
}

pub struct DatabaseView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    connections: Vec<DbConnectionItem>,
    active_conn: Option<String>,
    active_db_type: String,
    tables: Vec<String>,
    views: Vec<String>,
    tables_collapsed: bool,
    views_collapsed: bool,
    expanded_tables: HashSet<String>,
    tree_columns: HashMap<String, Vec<StructColumn>>,
    catalog: Rc<RefCell<CompletionCatalog>>,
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
    pending_new_query_tab: bool,
    pending_struct_tab: Option<(String, String)>,
    page_size_dropdown: Dropdown,
    indexes: Vec<(String, bool, Vec<String>)>,
    demo_rx: Option<tokio::sync::mpsc::UnboundedReceiver<DbDemoStep>>,
    edit_cell: Option<EditCellModal>,
    insert_row: Option<InsertRowModal>,
    delete_row: Option<DeleteRowModal>,
    structure_modal: Option<StructureModal>,
    pending_new_tab: bool,
    pending_table_open: Option<(String, bool)>,
    pending_cell_editor: Option<(usize, usize, usize)>,
    pending_insert_row: Option<usize>,
    pending_input_sets: Vec<(Entity<InputState>, String)>,
    picker: FilePickerState,
    // ===== 树形展开状态 =====
    active_scope: String,
    tree_kind: String,
    tree_dbs: Vec<String>,
    tree_tables_by_scope: HashMap<String, Vec<String>>,
    tree_views_by_scope: HashMap<String, Vec<String>>,
    tree_table_columns: HashMap<String, Vec<ColumnInfo>>,
    tree_table_indexes: HashMap<String, Vec<IndexDisplay>>,
    tree_loaded_scopes: HashSet<String>,
    tree_expanded: HashSet<String>,
    tree_loading_tables: HashSet<String>,
    // ===== 结构同步向导 =====
    structure_sync: Option<StructureSyncState>,
    ss_source_conn_dd: Option<Dropdown>,
    ss_target_conn_dd: Option<Dropdown>,
    ss_source_db_dd: Option<Dropdown>,
    ss_target_db_dd: Option<Dropdown>,
    ss_scope_dd: Option<Dropdown>,
    ss_need_conn_dd: bool,
    ss_need_source_db_dd: bool,
    ss_need_target_db_dd: bool,
    // ===== 数据同步向导 =====
    data_sync: Option<DataSyncState>,
    ds_source_conn_dd: Option<Dropdown>,
    ds_target_conn_dd: Option<Dropdown>,
    ds_source_db_dd: Option<Dropdown>,
    ds_target_db_dd: Option<Dropdown>,
    ds_mode_dd: Option<Dropdown>,
    ds_need_conn_dd: bool,
    ds_need_source_db_dd: bool,
    ds_need_target_db_dd: bool,
    ds_need_mode_dd: bool,
    ds_mapping_dds: HashMap<(String, String), Dropdown>,
    ds_need_mapping_tables: HashSet<String>,
    // ===== 备份 =====
    backup: Option<BackupState>,
    bk_conn_dd: Option<Dropdown>,
    bk_db_dd: Option<Dropdown>,
    bk_need_conn_dd: bool,
    bk_need_db_dd: bool,
}

impl DatabaseView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let catalog = Rc::new(RefCell::new(CompletionCatalog::default()));
        let first_tab = SqlTab::new(window, cx, "查询 1".into(), 1, catalog.clone());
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
            views: Vec::new(),
            tables_collapsed: false,
            views_collapsed: false,
            expanded_tables: HashSet::new(),
            tree_columns: HashMap::new(),
            catalog,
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
            pending_new_query_tab: false,
            pending_struct_tab: None,
            page_size_dropdown,
            indexes: Vec::new(),
            demo_rx: None,
            edit_cell: None,
            insert_row: None,
            delete_row: None,
            structure_modal: None,
            pending_new_tab: false,
            pending_table_open: None,
            pending_cell_editor: None,
            pending_insert_row: None,
            pending_input_sets: Vec::new(),
            picker: FilePickerState::new("db-fp"),
            active_scope: "main".into(),
            tree_kind: String::new(),
            tree_dbs: Vec::new(),
            tree_tables_by_scope: HashMap::new(),
            tree_views_by_scope: HashMap::new(),
            tree_table_columns: HashMap::new(),
            tree_table_indexes: HashMap::new(),
            tree_loaded_scopes: HashSet::new(),
            tree_expanded: HashSet::new(),
            tree_loading_tables: HashSet::new(),
            structure_sync: None,
            ss_source_conn_dd: None,
            ss_target_conn_dd: None,
            ss_source_db_dd: None,
            ss_target_db_dd: None,
            ss_scope_dd: None,
            ss_need_conn_dd: false,
            ss_need_source_db_dd: false,
            ss_need_target_db_dd: false,
            data_sync: None,
            ds_source_conn_dd: None,
            ds_target_conn_dd: None,
            ds_source_db_dd: None,
            ds_target_db_dd: None,
            ds_mode_dd: None,
            ds_need_conn_dd: false,
            ds_need_source_db_dd: false,
            ds_need_target_db_dd: false,
            ds_need_mode_dd: false,
            ds_mapping_dds: HashMap::new(),
            ds_need_mapping_tables: HashSet::new(),
            backup: None,
            bk_conn_dd: None,
            bk_db_dd: None,
            bk_need_conn_dd: false,
            bk_need_db_dd: false,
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
        let uid = self.tab_counter;
        let title = format!("查询 {}", self.tab_counter);
        let catalog = self.catalog.clone();
        self.tabs.push(SqlTab::new(window, cx, title, uid, catalog));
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
        self.pending_new_tab = true;
        cx.notify();
    }

    fn flush_pending_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_new_tab {
            self.pending_new_tab = false;
            self.tab_counter += 1;
            let uid = self.tab_counter;
            let title = format!("查询 {}", uid);
            let catalog = self.catalog.clone();
            self.tabs.push(SqlTab::new(window, cx, title, uid, catalog));
            self.active_tab = self.tabs.len() - 1;
            let t = self.tabs[self.active_tab].title.clone();
            self.status = format!("已新建查询标签：{}（独立 SQL / 结果 / 历史）", t);
        }
        if let Some((table, scope)) = self.pending_struct_tab.take() {
            if let Some(idx) = self.tabs.iter().position(|t| {
                matches!(
                    &t.kind,
                    TabKind::TableStructure { table: tt, scope: ss }
                        if tt == &table && ss == &scope
                )
            }) {
                self.active_tab = idx;
            } else {
                self.tab_counter += 1;
                let uid = self.tab_counter;
                let catalog = self.catalog.clone();
                let title = format!("表结构 · {}", table);
                let tab = SqlTab::new_structure(
                    window, cx, title, table.clone(), scope.clone(), uid, catalog,
                );
                self.tabs.push(tab);
                self.active_tab = self.tabs.len() - 1;
            }
            let idx = self.active_tab;
            self.status = format!("已打开 {} 表结构（独立标签）", table);
            self.refresh_structure_tab(idx, cx);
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
        self.views.clear();
        self.expanded_tables.clear();
        self.tree_columns.clear();
        self.tables_collapsed = false;
        self.views_collapsed = false;
        self.conn_collapsed = false;
        self.schema_table = None;
        self.schema_columns.clear();
        self.indexes.clear();
        self.write_unlock = None;
        self.pending_write = None;
        self.tree_dbs.clear();
        self.tree_tables_by_scope.clear();
        self.tree_views_by_scope.clear();
        self.tree_table_columns.clear();
        self.tree_table_indexes.clear();
        self.tree_loaded_scopes.clear();
        self.tree_expanded.clear();
        self.tree_loading_tables.clear();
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
                let cfg = load_conn_config(&core, &id)?;
                let conn_id = cfg.id.clone();
                let db_type = cfg.db_type.clone();
                let normalized = match db_type.as_str() {
                    "postgresql" | "postgres" => "postgres",
                    "mysql" => "mysql",
                    "sqlite" => "sqlite",
                    "redis" => "redis",
                    "elasticsearch" => "elasticsearch",
                    other => other,
                }
                .to_string();
                commands_database::db_connect(cfg.clone()).await?;
                let mut dbs: Vec<String> = Vec::new();
                let mut scope = String::new();
                let mut tables: Vec<String> = Vec::new();
                let mut views: Vec<String> = Vec::new();
                match normalized.as_str() {
                    "sqlite" => {
                        let path = cfg
                            .path
                            .clone()
                            .filter(|p| !p.trim().is_empty())
                            .unwrap_or_else(|| "main".to_string());
                        scope = path.clone();
                        dbs.push(path.clone());
                        let tj = commands_database::db_get_tables(
                            conn_id.clone(),
                            path.clone(),
                            None,
                        )
                        .await?;
                        tables = parse_first_col_strings(&tj);
                        if let Ok(vj) = commands_database::db_get_views(
                            conn_id.clone(),
                            path,
                            None,
                        )
                        .await
                        {
                            views = parse_first_col_strings(&vj);
                        }
                    }
                    "mysql" => {
                        if let Ok(dj) = commands_database::db_get_databases(conn_id.clone()).await {
                            dbs = parse_first_col_strings(&dj);
                        }
                        scope = cfg
                            .db_name
                            .clone()
                            .filter(|d| {
                                !d.is_empty() && (dbs.is_empty() || dbs.contains(d))
                            })
                            .or_else(|| dbs.first().cloned())
                            .unwrap_or_default();
                        if !scope.is_empty() {
                            if let Ok(tj) = commands_database::db_get_tables(
                                conn_id.clone(),
                                scope.clone(),
                                None,
                            )
                            .await
                            {
                                tables = parse_first_col_strings(&tj);
                            }
                            if let Ok(vj) = commands_database::db_get_views(
                                conn_id.clone(),
                                scope.clone(),
                                None,
                            )
                            .await
                            {
                                views = parse_first_col_strings(&vj);
                            }
                        }
                        if dbs.is_empty() && !scope.is_empty() {
                            dbs.push(scope.clone());
                        }
                    }
                    "postgres" => {
                        if let Ok(sj) = commands_database::db_get_schemas(conn_id.clone()).await {
                            dbs = parse_first_col_strings(&sj);
                        }
                        if !dbs.iter().any(|s| s == "public") && dbs.is_empty() {
                            dbs.push("public".to_string());
                        }
                        scope = if dbs.iter().any(|s| s == "public") {
                            "public".to_string()
                        } else {
                            dbs.first().cloned().unwrap_or_default()
                        };
                        if !scope.is_empty() {
                            if let Ok(tj) = commands_database::db_get_tables(
                                conn_id.clone(),
                                String::new(),
                                Some(scope.clone()),
                            )
                            .await
                            {
                                tables = parse_first_col_strings(&tj);
                            }
                            if let Ok(vj) = commands_database::db_get_views(
                                conn_id.clone(),
                                String::new(),
                                Some(scope.clone()),
                            )
                            .await
                            {
                                views = parse_first_col_strings(&vj);
                            }
                        }
                    }
                    "redis" | "elasticsearch" => {}
                    other => return Err(format!("暂不支持连接类型: {}", other)),
                }
                Ok((conn_id, db_type, normalized, dbs, scope, tables, views))
            },
            move |result, app| {
                handle.update(app, |this, cx| match result {
                    Ok((conn_id, db_type, normalized, dbs, scope, tables, views)) => {
                        this.active_conn = Some(conn_id.clone());
                        this.active_db_type = db_type.clone();
                        this.tree_kind = normalized.clone();
                        this.active_scope = scope.clone();
                        this.tree_dbs = dbs.clone();
                        this.tables = tables.clone();
                        if !scope.is_empty() {
                            this.tree_tables_by_scope.insert(scope.clone(), tables.clone());
                            this.tree_views_by_scope.insert(scope.clone(), views.clone());
                            this.tree_loaded_scopes.insert(scope.clone());
                            if matches!(normalized.as_str(), "sqlite" | "mysql" | "postgres") {
                                this.tree_expanded.insert(format!("db|{}", scope));
                                this.tree_expanded.insert(format!("tables|{}", scope));
                            }
                        }
                        this.views = views.clone();
                        this.tables_collapsed = false;
                        this.views_collapsed = false;
                        this.expanded_tables.clear();
                        this.tree_columns.clear();
                        {
                            let mut cat = this.catalog.borrow_mut();
                            cat.tables = this.tables.clone();
                            cat.views = this.views.clone();
                            cat.columns.clear();
                        }
                        this.status = match normalized.as_str() {
                            "redis" => "Redis 连接已就绪：键树/管理器由原版 SuperTool 承接（Lite 仅展示连接与边界提示）".to_string(),
                            "elasticsearch" => "Elasticsearch 连接已就绪：索引管理由原版 SuperTool 承接".to_string(),
                            _ => {
                                if dbs.len() > 1 {
                                    format!(
                                        "已连接 {} · {} 个库/schema · 当前 {} 张表 / {} 个视图",
                                        conn_id,
                                        dbs.len(),
                                        tables.len(),
                                        views.len()
                                    )
                                } else {
                                    format!(
                                        "已连接 {} · {} 张表 / {} 个视图",
                                        conn_id,
                                        tables.len(),
                                        views.len()
                                    )
                                }
                            }
                        };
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
        let stmts = split_sql_statements(&sql);
        if stmts.len() > 1 && validate_readonly_statements(&stmts).is_ok() {
            self.execute_multi_readonly(conn_id, sql, stmts, cx);
            return;
        }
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
        if self.tabs[tab_idx].result_set_labels.len() > 1 {
            self.status = "多结果集模式：分页仅支持单条只读查询，请单独执行一条 SELECT".into();
            cx.notify();
            return;
        }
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
            self.table_filter_input = Some(mk(window, cx, "搜索连接 / 表 / 视图 / 列..."));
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

impl DatabaseView {
    // ---------- dbx 对齐：连接树 / 表数据 / 结构 / 多结果集 / 补全 ----------

    fn tab_index_by_uid(&self, uid: usize) -> Option<usize> {
        self.tabs.iter().position(|t| t.uid == uid)
    }

    fn set_table_feedback(&mut self, uid: usize, msg: &str, cx: &mut Context<Self>) {
        self.status = msg.to_string();
        if let Some(idx) = self.tab_index_by_uid(uid)
            && let Some(m) = self.tabs[idx].table.as_mut()
        {
            m.status = msg.to_string();
        }
        cx.notify();
    }

    fn ensure_table_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let jobs: Vec<(usize, Vec<String>, String, String, String, String, usize)> = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let m = tab.table.as_ref()?;
                if m.dropdowns_ready || m.columns.is_empty() {
                    return None;
                }
                let cols = m.columns.iter().map(|c| c.name.clone()).collect();
                Some((
                    tab.uid,
                    cols,
                    m.filter_col_selected.clone(),
                    m.filter_op_selected.clone(),
                    m.sort_col_selected.clone(),
                    m.sort_dir_selected.clone(),
                    m.page_size,
                ))
            })
            .collect();
        for (uid, col_names, filter_col_sel, filter_op_sel, sort_col_sel, sort_dir_sel, page_size_sel) in jobs {
            let mut filter_col_opts = vec!["(全部列)".to_string()];
            filter_col_opts.extend(col_names.clone());
            let fc_idx = if filter_col_sel.is_empty() {
                0
            } else {
                filter_col_opts
                    .iter()
                    .position(|c| c == &filter_col_sel)
                    .unwrap_or(0)
            };
            let fc = Dropdown::new(filter_col_opts, Some(fc_idx), window, cx);
            on_select_confirm(&fc.state, cx, move |this, sel, cx| {
                if let Some(t) = this.tabs.iter_mut().find(|t| t.uid == uid)
                    && let Some(m) = &mut t.table
                {
                    m.filter_col_selected = match sel.as_deref() {
                        Some("(全部列)") | None => String::new(),
                        Some(s) => s.to_string(),
                    };
                }
                cx.notify();
            });

            let op_labels: Vec<String> = FILTER_OPS.iter().map(|(l, _)| (*l).to_string()).collect();
            let op_idx = FILTER_OPS
                .iter()
                .position(|(_, code)| *code == filter_op_sel)
                .unwrap_or(0);
            let fo = Dropdown::new(op_labels, Some(op_idx), window, cx);
            on_select_confirm(&fo.state, cx, move |this, sel, cx| {
                if let Some(t) = this.tabs.iter_mut().find(|t| t.uid == uid)
                    && let Some(m) = &mut t.table
                {
                    if let Some(label) = sel {
                        m.filter_op_selected = filter_op_code(&label).to_string();
                    }
                }
                cx.notify();
            });

            let mut sort_opts = vec!["(不排序)".to_string()];
            sort_opts.extend(col_names);
            let sc_idx = if sort_col_sel.is_empty() {
                0
            } else {
                sort_opts
                    .iter()
                    .position(|c| c == &sort_col_sel)
                    .unwrap_or(0)
            };
            let sc = Dropdown::new(sort_opts, Some(sc_idx), window, cx);
            on_select_confirm(&sc.state, cx, move |this, sel, cx| {
                let col = match sel.as_deref() {
                    Some("(不排序)") | None => String::new(),
                    Some(s) => s.to_string(),
                };
                if let Some(t) = this.tabs.iter_mut().find(|t| t.uid == uid)
                    && let Some(m) = &mut t.table
                {
                    m.sort_col_selected = col.clone();
                    if col.is_empty() {
                        m.sort_dir_selected = "ASC".into();
                    }
                    m.sync_sort_state();
                    m.page = 1;
                }
                this.reload_table_tab_uid(uid, cx);
            });

            let sd = Dropdown::new(
                vec!["升序 (ASC)".to_string(), "降序 (DESC)".to_string()],
                Some(if sort_dir_sel == "DESC" { 1 } else { 0 }),
                window,
                cx,
            );
            on_select_confirm(&sd.state, cx, move |this, sel, cx| {
                if let Some(t) = this.tabs.iter_mut().find(|t| t.uid == uid)
                    && let Some(m) = &mut t.table
                {
                    m.sort_dir_selected = if sel.as_deref() == Some("降序 (DESC)") {
                        "DESC".into()
                    } else {
                        "ASC".into()
                    };
                    m.sync_sort_state();
                    m.page = 1;
                }
                this.reload_table_tab_uid(uid, cx);
            });

            let ps_opts = vec!["50".to_string(), "100".to_string(), "200".to_string(), "500".to_string()];
            let ps_idx = ps_opts
                .iter()
                .position(|o| o.parse::<usize>().ok() == Some(page_size_sel))
                .unwrap_or(3);
            let ps = Dropdown::new(ps_opts, Some(ps_idx), window, cx);
            on_select_confirm(&ps.state, cx, move |this, sel, cx| {
                if let Some(label) = sel
                    && let Ok(size) = label.parse::<usize>()
                {
                    this.set_table_page_size_uid(uid, size, cx);
                }
            });
            if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
                && let Some(m) = &mut t.table
            {
                m.filter_col = Some(fc);
                m.filter_op = Some(fo);
                m.sort_col = Some(sc);
                m.sort_dir = Some(sd);
                m.page_size_dropdown = Some(ps);
                m.dropdowns_ready = true;
            }
        }
    }

    pub fn open_table_tab(&mut self, table: &str, is_view: bool, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else {
            self.status = "请先选择一个数据库连接".into();
            cx.notify();
            return;
        };
        let Some(conn) = self.connections.iter().find(|c| c.id == conn_id).cloned() else {
            self.status = "连接不存在，请刷新连接列表".into();
            cx.notify();
            return;
        };
        let db_type = conn.db_type.clone();
        let db_name = conn.db_name.clone().unwrap_or_default();
        if matches!(db_type.as_str(), "redis" | "elasticsearch") {
            self.status = format!("{} 连接请使用顶部对应管理器；表数据网格不适用于该类型", db_type);
            cx.notify();
            return;
        }
        if db_type == "mysql" && db_name.trim().is_empty() {
            self.status = "MySQL 连接需在「编辑连接」填写数据库名后才能浏览表数据".into();
            cx.notify();
            return;
        }
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|t| t.table.as_ref().is_some_and(|m| m.conn_id == conn_id && m.table == table))
        {
            self.active_tab = pos;
            let uid = self.tabs[pos].uid;
            self.reload_table_tab_uid(uid, cx);
            return;
        }
        let table_name = table.to_string();
        if table_name.trim().is_empty() {
            return;
        }
        self.pending_table_open = Some((table_name.clone(), is_view));
        self.status = format!(
            "正在打开{} {}…",
            if is_view { "视图" } else { "表" },
            table_name
        );
        cx.notify();
    }

    fn create_table_tab_now(
        &mut self,
        table: &str,
        is_view: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn_id) = self.active_conn.clone() else { return };
        let Some(conn) = self.connections.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        let db_name = conn.db_name.clone().unwrap_or_default();
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|t| t.table.as_ref().is_some_and(|m| m.conn_id == conn_id && m.table == table))
        {
            self.active_tab = pos;
            let uid = self.tabs[pos].uid;
            self.reload_table_tab_uid(uid, cx);
            return;
        }
        if let Some(cur) = self.tabs.get(self.active_tab)
            && cur.table.is_none()
        {
            // 保留现有 SQL 标签，新增表数据标签
        }
        let table_name = table.to_string();
        if table_name.trim().is_empty() {
            return;
        }
        self.tab_counter += 1;
        let uid = self.tab_counter;
        let data = Rc::new(RefCell::new(QueryResult::default()));
        let column_types = Rc::new(RefCell::new(Vec::<StructColumn>::new()));
        let sort_state = Rc::new(RefCell::new((String::new(), "ASC".to_string())));
        let view_entity = cx.entity().clone();
        let catalog = self.catalog.clone();
        let title = if is_view {
            format!("视图 · {}", table_name)
        } else {
            table_name.clone()
        };
        let filter_value_input = cx.new(|cx| InputState::new(window, cx).placeholder("筛选值"));
        cx.subscribe(&filter_value_input, move |this, _input, event, cx| {
            if let InputEvent::Change = event
                && let Some(t) = this.tabs.iter_mut().find(|t| t.uid == uid)
                && let Some(m) = &mut t.table
            {
                m.filter_value = m.filter_value_input.read(cx).value().to_string();
            }
            cx.notify();
        })
        .detach();
        let delegate = TableDataDelegate {
            data: data.clone(),
            column_types: column_types.clone(),
            sort_state: sort_state.clone(),
            tab_uid: uid,
            view: view_entity,
        };
        let grid = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .cell_selectable(true)
                .row_selectable(true)
                .row_header(true)
                .sortable(true)
        });
        let mut tab = SqlTab::new(window, cx, title, uid, catalog);
        tab.table = Some(TableMeta {
            conn_id: conn_id.clone(),
            db_name: db_name.clone(),
            table: table_name.clone(),
            is_view,
            columns: Vec::new(),
            column_types,
            primary_keys: Vec::new(),
            data,
            grid,
            page: 1,
            page_size: DEFAULT_PAGE_SIZE,
            total: None,
            sort_col_selected: String::new(),
            sort_dir_selected: "ASC".into(),
            sort_state,
            filter_col_selected: String::new(),
            filter_op_selected: "LIKE".into(),
            filter_value: String::new(),
            filter_value_input,
            filter_col: None,
            filter_op: None,
            sort_col: None,
            sort_dir: None,
            page_size_dropdown: None,
            dropdowns_ready: false,
            loading: true,
            status: "正在读取表结构与数据…".into(),
            error: None,
            elapsed_ms: None,
        });
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        self.status = format!(
            "已打开{} {}（加载结构/主键/数据）",
            if is_view { "视图" } else { "表" },
            table_name
        );
        cx.notify();
        self.load_table_structure_uid(uid, cx);
    }

    fn load_table_structure_uid(&mut self, uid: usize, cx: &mut Context<Self>) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        let conn_id = meta.conn_id.clone();
        let db_name = meta.db_name.clone();
        let table = meta.table.clone();
        let page_size = meta.page_size.max(1);
        let filter_col = if meta.filter_col_selected.is_empty() {
            None
        } else {
            Some(meta.filter_col_selected.clone())
        };
        let op = meta.filter_op_selected.clone();
        let value = meta.filter_value.clone();
        let filters = build_filters_json(filter_col.as_deref(), &op, &value);
        if let Some(m) = self.tabs[idx].table.as_mut() {
            m.loading = true;
            m.error = None;
            m.status = "正在读取表结构与数据…".into();
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let db_name_for_pk = if db_name.is_empty() { None } else { Some(db_name.clone()) };
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let structure = commands_database::db_get_table_structure(
                    conn_id.clone(),
                    db_name_for_pk.clone(),
                    table.clone(),
                    None,
                )
                .await?;
                let pks = commands_database::db_get_table_primary_keys(
                    conn_id.clone(),
                    table.clone(),
                    db_name.clone(),
                    None,
                )
                .await
                .unwrap_or_else(|_| serde_json::json!({"rows": []}));
                let data = commands_database::db_get_table_data_filtered(
                    conn_id,
                    db_name,
                    table,
                    filters,
                    page_size,
                    0,
                    None,
                    None,
                )
                .await?;
                Ok((structure, pks, data, started.elapsed()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(idx) = this.tab_index_by_uid(uid) else { return };
                    let db_type = this
                        .tabs
                        .get(idx)
                        .and_then(|t| t.table.as_ref())
                        .and_then(|m| {
                            this.connections
                                .iter()
                                .find(|c| c.id == m.conn_id)
                                .map(|c| c.db_type.clone())
                        })
                        .unwrap_or_default();
                    let grid_refresh = match res {
                        Ok((structure, pks, data, elapsed)) => {
                            match parse_structure_response(&structure, &db_type) {
                                Ok((cols, _)) => {
                                    let grid = if let Some(m) = this.tabs[idx].table.as_mut() {
                                        *m.column_types.borrow_mut() = cols.clone();
                                        m.columns = cols.clone();
                                        m.primary_keys = parse_primary_keys(&pks);
                                        m.dropdowns_ready = false;
                                        m.loading = false;
                                        m.elapsed_ms = Some(elapsed.as_millis());
                                        match parse_table_page(&data) {
                                            Ok((qr, total)) => {
                                                let count = qr.rows.len();
                                                let ccount = qr.columns.len();
                                                *m.data.borrow_mut() = qr;
                                                m.total = total;
                                                m.error = None;
                                                m.status = format!(
                                                    "{} · {} 行 × {} 列 · 共 {} 行 · {} ms",
                                                    m.table,
                                                    count,
                                                    ccount,
                                                    total.map(|t| t.to_string()).unwrap_or_else(|| "?".into()),
                                                    elapsed.as_millis()
                                                );
                                                Some(m.grid.clone())
                                            }
                                            Err(e) => {
                                                let msg = format!("解析表数据失败: {}", e);
                                                m.error = Some(e.clone());
                                                m.status = msg.clone();
                                                Some(m.grid.clone())
                                            }
                                        }
                                    } else {
                                        None
                                    };
                                    // 更新补全目录（表 -> 列）
                                    let table_name = this
                                        .tabs
                                        .get(idx)
                                        .and_then(|t| t.table.as_ref())
                                        .map(|m| m.table.clone())
                                        .unwrap_or_default();
                                    if !table_name.is_empty() {
                                        let mut cat = this.catalog.borrow_mut();
                                        cat.columns.retain(|(t, _, _)| t != &table_name);
                                        for c in &cols {
                                            cat.columns.push((table_name.clone(), c.name.clone(), c.type_name.clone()));
                                        }
                                    }
                                    grid
                                }
                                Err(e) => {
                                    if let Some(m) = this.tabs[idx].table.as_mut() {
                                        m.loading = false;
                                        m.error = Some(e.clone());
                                        m.status = format!("读取表结构失败: {}", e);
                                    }
                                    None
                                }
                            }
                        }
                        Err(e) => {
                            if let Some(m) = this.tabs[idx].table.as_mut() {
                                m.loading = false;
                                m.error = Some(e.clone());
                                m.status = format!("读取表结构与数据失败: {}", e);
                            }
                            None
                        }
                    };
                    if let Some(grid) = grid_refresh {
                        grid.update(cx, |state, cx| state.refresh(cx));
                    }
                    cx.notify();
                });
            },
        );
    }

    fn reload_table_tab_uid(&mut self, uid: usize, cx: &mut Context<Self>) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        let conn_id = meta.conn_id.clone();
        let db_name = meta.db_name.clone();
        let table = meta.table.clone();
        let page = meta.page.max(1);
        let page_size = meta.page_size.max(1);
        let sort_col = if meta.sort_col_selected.is_empty() {
            None
        } else {
            Some(meta.sort_col_selected.clone())
        };
        let sort_dir = sort_col.as_ref().map(|_| meta.sort_dir_selected.clone());
        let filter_col = if meta.filter_col_selected.is_empty() {
            None
        } else {
            Some(meta.filter_col_selected.clone())
        };
        let op = meta.filter_op_selected.clone();
        let value = meta.filter_value.clone();
        let filters = build_filters_json(filter_col.as_deref(), &op, &value);
        let offset = (page - 1) * page_size;
        if let Some(m) = self.tabs[idx].table.as_mut() {
            m.loading = true;
            m.error = None;
            m.status = format!("正在加载第 {} 页…", page);
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let value = commands_database::db_get_table_data_filtered(
                    conn_id, db_name, table, filters, page_size, offset, sort_col, sort_dir,
                )
                .await?;
                Ok((value, started.elapsed()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(idx) = this.tab_index_by_uid(uid) else { return };
                    let grid_refresh = if let Some(m) = this.tabs[idx].table.as_mut() {
                        m.loading = false;
                        match res {
                            Ok((value, elapsed)) => match parse_table_page(&value) {
                                Ok((qr, total)) => {
                                    let count = qr.rows.len();
                                    let ccount = qr.columns.len();
                                    *m.data.borrow_mut() = qr;
                                    m.total = total;
                                    m.elapsed_ms = Some(elapsed.as_millis());
                                    m.error = None;
                                    m.status = format!(
                                        "{} · 第 {} 页 · {} 行 × {} 列 · 共 {} 行 · {} ms",
                                        m.table,
                                        m.page,
                                        count,
                                        ccount,
                                        total.map(|t| t.to_string()).unwrap_or_else(|| "?".into()),
                                        elapsed.as_millis()
                                    );
                                    Some(m.grid.clone())
                                }
                                Err(e) => {
                                    m.error = Some(e.clone());
                                    m.status = format!("解析表数据失败: {}", e);
                                    None
                                }
                            },
                            Err(e) => {
                                m.error = Some(e.clone());
                                m.status = format!("桥接错误: {}", e);
                                None
                            }
                        }
                    } else {
                        None
                    };
                    if let Some(grid) = grid_refresh {
                        grid.update(cx, |state, cx| state.refresh(cx));
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn apply_table_sort(
        &mut self,
        uid: usize,
        col: &str,
        dir: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
            && let Some(m) = &mut t.table
        {
            m.sort_col_selected = col.to_string();
            m.sort_dir_selected = dir.to_string();
            m.sync_sort_state();
            m.page = 1;
            m.dropdowns_ready = false;
        }
        self.reload_table_tab_uid(uid, cx);
    }

    pub fn apply_table_filter_uid(&mut self, uid: usize, cx: &mut Context<Self>) {
        let value = self
            .tabs
            .iter()
            .find(|t| t.uid == uid)
            .and_then(|t| t.table.as_ref())
            .map(|m| m.filter_value_input.read(cx).value().to_string())
            .unwrap_or_default();
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
            && let Some(m) = &mut t.table
        {
            m.filter_value = value;
            m.page = 1;
        }
        self.reload_table_tab_uid(uid, cx);
    }

    pub fn clear_table_filter_uid(&mut self, uid: usize, cx: &mut Context<Self>) {
        let input = self
            .tabs
            .iter()
            .find(|t| t.uid == uid)
            .and_then(|t| t.table.as_ref())
            .map(|m| m.filter_value_input.clone());
        if let Some(input) = input {
            self.pending_input_sets.push((input, String::new()));
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
            && let Some(m) = &mut t.table
        {
            m.filter_value.clear();
            m.filter_col_selected.clear();
            m.filter_op_selected = "LIKE".into();
            m.page = 1;
            m.dropdowns_ready = false;
        }
        self.reload_table_tab_uid(uid, cx);
    }

    pub fn goto_table_page_uid(&mut self, uid: usize, page: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
            && let Some(m) = &mut t.table
        {
            let max_page = m
                .total
                .map(|t| (t as usize).div_ceil(m.page_size.max(1)).max(1))
                .unwrap_or(usize::MAX);
            m.page = page.max(1).min(max_page);
        }
        self.reload_table_tab_uid(uid, cx);
    }

    pub fn set_table_page_size_uid(&mut self, uid: usize, size: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
            && let Some(m) = &mut t.table
        {
            m.page_size = size.max(1);
            m.page = 1;
        }
        self.reload_table_tab_uid(uid, cx);
    }

    pub fn export_table_csv_uid(&mut self, uid: usize, cx: &mut Context<Self>) {
        let Some(meta) = self
            .tabs
            .iter()
            .find(|t| t.uid == uid)
            .and_then(|t| t.table.as_ref())
        else {
            return;
        };
        let csv = {
            let data = meta.data.borrow();
            export_result_to_csv(self.bridge.core().app_dir(), &data.columns, &data.rows)
        };
        match csv {
            Ok(path) => {
                let msg = format!("CSV 已导出（UTF-8 BOM）: {}", path.display());
                if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
                    && let Some(m) = &mut t.table
                {
                    m.status = msg.clone();
                }
                self.status = msg;
            }
            Err(e) => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid)
                    && let Some(m) = &mut t.table
                {
                    m.status = format!("CSV 导出失败: {}", e);
                }
                self.status = format!("CSV 导出失败: {}", e);
            }
        }
        cx.notify();
    }

    fn write_unlock_valid_for(&self, conn_id: &str) -> bool {
        self.write_unlock
            .as_ref()
            .is_some_and(|u| u.is_valid_for(conn_id, std::time::Instant::now()))
    }

    fn write_unlock_error_msg(&self, conn_id: &str, action: &str) -> String {
        let expired = self
            .write_unlock
            .as_ref()
            .is_some_and(|u| u.conn_id == conn_id);
        if expired {
            format!(
                "写解锁已过期（5 分钟有效），请重新点击顶部工具栏「解锁写操作…」并确认风险后再{}",
                action
            )
        } else {
            format!(
                "默认只读：请先点击顶部工具栏「解锁写操作…」并确认风险后再{}",
                action
            )
        }
    }

    pub fn open_cell_editor_uid(
        &mut self,
        uid: usize,
        row: usize,
        col: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(m) = self.tabs[idx].table.as_ref() else { return };
        if m.is_view {
            self.status = "视图只读：可双击查看单元格，但不支持编辑保存".into();
        }
        self.pending_cell_editor = Some((uid, row, col));
        cx.notify();
    }

    fn create_cell_editor_now(
        &mut self,
        uid: usize,
        row: usize,
        col: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(m) = self.tabs[idx].table.as_ref() else { return };
        let data = m.data.borrow();
        let Some(cell) = data.rows.get(row).and_then(|r| r.get(col)).cloned() else {
            self.status = "单元格已不存在，请刷新后重试".into();
            cx.notify();
            return;
        };
        let column = data.columns.get(col).cloned().unwrap_or_default();
        let cols = data.columns.clone();
        let row_cells = data.rows.get(row).cloned().unwrap_or_default();
        drop(data);
        let key = match build_row_key(&cols, &row_cells, &m.primary_keys) {
            Ok(k) => k,
            Err(e) => {
                self.status = format!("无法定位该行: {}", e);
                cx.notify();
                return;
            }
        };
        let key_hint = if m.primary_keys.is_empty() {
            "无主键：按整行所有列定位".to_string()
        } else {
            format!("主键 {}", m.primary_keys.join(" + "))
        };
        let initial = match &cell {
            CellValue::Null => String::new(),
            other => other.display(),
        };
        let is_null = cell.is_null();
        let read_only = m.is_view;
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("单元格值"));
        input.update(cx, |s, cx| s.set_value(initial, window, cx));
        self.edit_cell = Some(EditCellModal {
            tab_uid: uid,
            row,
            col,
            column,
            input,
            is_null,
            error: String::new(),
            key,
            key_hint,
            read_only,
        });
        cx.notify();
    }

    pub fn save_cell_edit(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.edit_cell.as_ref() else { return };
        if modal.read_only {
            if let Some(m) = self.edit_cell.as_mut() {
                m.error = "视图只读，不支持编辑数据".into();
            }
            cx.notify();
            return;
        }
        let uid = modal.tab_uid;
        let column = modal.column.clone();
        let key = modal.key.clone();
        let is_null = modal.is_null;
        let value = modal.input.read(cx).value().to_string();
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        let conn_id = meta.conn_id.clone();
        let table = meta.table.clone();
        let db_name = meta.db_name.clone();
        if !self.write_unlock_valid_for(&conn_id) {
            let msg = self.write_unlock_error_msg(&conn_id, "保存");
            if let Some(m) = self.edit_cell.as_mut() {
                m.error = msg;
            }
            cx.notify();
            return;
        }
        let values = build_update_cell_values(&column, &value, is_null);
        if let Some(m) = self.edit_cell.as_mut() {
            m.error.clear();
        }
        self.status = format!("正在更新 {}.{}…", table, column);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let db_name = if db_name.is_empty() { None } else { Some(db_name) };
                commands_database::db_update_table_row(conn_id, table, key, values, db_name).await
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(value) => {
                        this.edit_cell = None;
                        this.status = "单元格已更新并写入数据库".into();
                        if let Some(t) = this.tabs.iter_mut().find(|t| t.uid == uid)
                            && let Some(m) = &mut t.table
                        {
                            m.status = "已更新 1 个单元格".into();
                        }
                        let _ = value;
                        this.reload_table_tab_uid(uid, cx);
                    }
                    Err(e) => {
                        if let Some(m) = this.edit_cell.as_mut() {
                            m.error = format!("更新失败: {}", e);
                        }
                        this.status = format!("更新失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn open_insert_row_uid(&mut self, uid: usize, cx: &mut Context<Self>) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        if meta.is_view {
            self.status = "视图只读，不支持新增行".into();
            cx.notify();
            return;
        }
        if meta.columns.is_empty() {
            self.status = "列信息尚未加载完成，请稍后重试".into();
            cx.notify();
            return;
        }
        self.pending_insert_row = Some(uid);
        cx.notify();
    }

    fn create_insert_row_now(
        &mut self,
        uid: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        let table = meta.table.clone();
        let cols = meta.columns.clone();
        let fields: Vec<InsertField> = cols
            .into_iter()
            .map(|c| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("留空使用默认值")
                });
                InsertField {
                    column: c.name,
                    type_name: c.type_name,
                    pk: c.pk,
                    input,
                    is_null: false,
                }
            })
            .collect();
        self.insert_row = Some(InsertRowModal { tab_uid: uid, table, fields, error: String::new() });
        cx.notify();
    }

    pub fn save_insert_row(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.insert_row.as_ref() else { return };
        let uid = modal.tab_uid;
        let table = modal.table.clone();
        let inputs: Vec<InsertFieldInput> = modal
            .fields
            .iter()
            .map(|f| InsertFieldInput {
                column: f.column.clone(),
                value: f.input.read(cx).value().to_string(),
                is_null: f.is_null,
            })
            .collect();
        let values = match build_insert_values(&inputs) {
            Ok(v) => v,
            Err(e) => {
                if let Some(m) = self.insert_row.as_mut() {
                    m.error = e;
                }
                cx.notify();
                return;
            }
        };
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        let conn_id = meta.conn_id.clone();
        let db_name = meta.db_name.clone();
        if !self.write_unlock_valid_for(&conn_id) {
            let msg = self.write_unlock_error_msg(&conn_id, "保存");
            if let Some(m) = self.insert_row.as_mut() {
                m.error = msg;
            }
            cx.notify();
            return;
        }
        self.status = format!("正在向 {} 新增行…", table);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let db_name = if db_name.is_empty() { None } else { Some(db_name) };
                commands_database::db_insert_table_row(conn_id, table, values, db_name).await
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(_) => {
                        this.insert_row = None;
                        this.status = "已新增 1 行并写入数据库".into();
                        this.reload_table_tab_uid(uid, cx);
                    }
                    Err(e) => {
                        if let Some(m) = this.insert_row.as_mut() {
                            m.error = format!("新增失败: {}", e);
                        }
                        this.status = format!("新增失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn open_delete_row_uid(&mut self, uid: usize, row: usize, cx: &mut Context<Self>) {
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        if meta.is_view {
            self.status = "视图只读，不支持删除行".into();
            cx.notify();
            return;
        }
        let data = meta.data.borrow();
        let Some(row_cells) = data.rows.get(row).cloned() else {
            self.status = "该行已不存在，请刷新".into();
            cx.notify();
            return;
        };
        let key = match build_row_key(&data.columns, &row_cells, &meta.primary_keys) {
            Ok(k) => k,
            Err(e) => {
                self.status = format!("无法定位该行: {}", e);
                cx.notify();
                return;
            }
        };
        let summary = if meta.primary_keys.is_empty() {
            "该表无主键，将按整行所有列匹配删除".to_string()
        } else {
            meta.primary_keys
                .iter()
                .map(|k| {
                    let v = data
                        .columns
                        .iter()
                        .position(|c| c == k)
                        .and_then(|i| row_cells.get(i))
                        .map(|c| c.display())
                        .unwrap_or_default();
                    format!("{} = {}", k, v)
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        self.delete_row = Some(DeleteRowModal {
            tab_uid: uid,
            row,
            key,
            summary,
            error: String::new(),
        });
        cx.notify();
    }

    pub fn confirm_delete_row(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.delete_row.as_ref() else { return };
        let uid = modal.tab_uid;
        let key = modal.key.clone();
        let Some(idx) = self.tab_index_by_uid(uid) else { return };
        let Some(meta) = self.tabs[idx].table.as_ref() else { return };
        let conn_id = meta.conn_id.clone();
        let table = meta.table.clone();
        let db_name = meta.db_name.clone();
        if !self.write_unlock_valid_for(&conn_id) {
            let msg = self.write_unlock_error_msg(&conn_id, "删除");
            if let Some(m) = self.delete_row.as_mut() {
                m.error = msg;
            }
            cx.notify();
            return;
        }
        self.status = format!("正在删除 {} 中的行…", table);
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let db_name = if db_name.is_empty() { None } else { Some(db_name) };
                commands_database::db_delete_table_row(conn_id, table, key, db_name).await
            },
            move |res, app| {
                handle.update(app, |this, cx| match res {
                    Ok(_) => {
                        this.delete_row = None;
                        this.status = "已删除 1 行并写入数据库".into();
                        this.reload_table_tab_uid(uid, cx);
                    }
                    Err(e) => {
                        if let Some(m) = this.delete_row.as_mut() {
                            m.error = format!("删除失败: {}", e);
                        }
                        this.status = format!("删除失败: {}", e);
                        cx.notify();
                    }
                });
            },
        );
    }

    pub fn open_structure_modal(&mut self, table: &str, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else {
            self.status = "请先选择一个数据库连接".into();
            cx.notify();
            return;
        };
        let Some(conn) = self.connections.iter().find(|c| c.id == conn_id).cloned() else {
            self.status = "连接不存在".into();
            cx.notify();
            return;
        };
        let db_type = conn.db_type.clone();
        let db_name = conn.db_name.clone().unwrap_or_default();
        let table = table.to_string();
        self.structure_modal = Some(StructureModal {
            conn_id: conn_id.clone(),
            table: table.clone(),
            loading: true,
            error: None,
            columns: Vec::new(),
            indexes: Vec::new(),
            ddl: None,
            ddl_error: None,
        });
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let t_for_async = table.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let db_opt = if db_name.is_empty() { None } else { Some(db_name.clone()) };
                let structure = commands_database::db_get_table_structure(
                    conn_id.clone(),
                    db_opt,
                    t_for_async.clone(),
                    None,
                )
                .await;
                let ddl = commands_database::db_get_create_sql(conn_id, t_for_async, db_name).await;
                Ok((structure, ddl))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(modal) = this.structure_modal.as_ref() else { return };
                    if modal.table != table {
                        return;
                    }
                    match res {
                        Ok((structure_res, ddl_res)) => {
                            let mut columns: Vec<StructColumn> = Vec::new();
                            let mut indexes: Vec<StructIndex> = Vec::new();
                            let mut error: Option<String> = None;
                            match structure_res {
                                Ok(v) => match parse_structure_response(&v, &db_type) {
                                    Ok((cols, idxs)) => {
                                        columns = cols;
                                        indexes = idxs;
                                    }
                                    Err(e) => error = Some(format!("解析表结构失败: {}", e)),
                                },
                                Err(e) => error = Some(format!("读取表结构失败: {}", e)),
                            }
                            let (ddl, ddl_error) = match ddl_res {
                                Ok(v) => match extract_create_sql(&v) {
                                    Ok(sql) => (Some(sql), None),
                                    Err(e) => (None, Some(e)),
                                },
                                Err(e) => (None, Some(format!("读取 DDL 失败: {}", e))),
                            };
                            if !columns.is_empty() {
                                let mut cat = this.catalog.borrow_mut();
                                cat.columns.retain(|(t, _, _)| t != &table);
                                for c in &columns {
                                    cat.columns.push((table.clone(), c.name.clone(), c.type_name.clone()));
                                }
                            }
                            if let Some(modal) = this.structure_modal.as_mut() {
                                modal.loading = false;
                                modal.error = error;
                                modal.columns = columns;
                                modal.indexes = indexes;
                                modal.ddl = ddl;
                                modal.ddl_error = ddl_error;
                            }
                        }
                        Err(e) => {
                            if let Some(modal) = this.structure_modal.as_mut() {
                                modal.loading = false;
                                modal.error = Some(format!("读取表结构失败: {}", e));
                            }
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn toggle_tree_table_columns(&mut self, table: String, cx: &mut Context<Self>) {
        if self.expanded_tables.contains(&table) {
            self.expanded_tables.remove(&table);
            cx.notify();
            return;
        }
        self.expanded_tables.insert(table.clone());
        cx.notify();
        if self.tree_columns.contains_key(&table) {
            return;
        }
        let Some(conn_id) = self.active_conn.clone() else { return };
        let conn = self.connections.iter().find(|c| c.id == conn_id).cloned();
        let db_type = conn.as_ref().map(|c| c.db_type.clone()).unwrap_or_default();
        let db_name = conn.and_then(|c| c.db_name).unwrap_or_default();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let t = table.clone();
        let db_opt = if db_name.is_empty() { None } else { Some(db_name) };
        bridge.request(
            cx,
            move |_core| async move {
                commands_database::db_get_table_structure(conn_id, db_opt, t, None).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(v) => match parse_structure_response(&v, &db_type) {
                            Ok((cols, _)) => {
                                let mut cat = this.catalog.borrow_mut();
                                cat.columns.retain(|(t, _, _)| t != &table);
                                for c in &cols {
                                    cat.columns.push((table.clone(), c.name.clone(), c.type_name.clone()));
                                }
                                this.tree_columns.insert(table.clone(), cols);
                                cx.notify();
                            }
                            Err(e) => {
                                this.status = format!("读取 {} 列信息失败: {}", table, e);
                                this.expanded_tables.remove(&table);
                                cx.notify();
                            }
                        },
                        Err(e) => {
                            this.status = format!("读取 {} 列信息失败: {}", table, e);
                            this.expanded_tables.remove(&table);
                            cx.notify();
                        }
                    }
                });
            },
        );
    }

    pub fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active_conn.clone() {
            self.connect(id, cx);
        } else {
            self.load_connections(cx);
        }
    }

    pub fn run_explain(&mut self, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else {
            self.status = "请先选择一个数据库连接".into();
            cx.notify();
            return;
        };
        let tab_idx = self.active_tab;
        let selected = self.tabs[tab_idx].editor.read(cx).selected_text().to_string();
        let full = self.tabs[tab_idx].editor.read(cx).value().to_string();
        let sql = super::db_sql::selected_or_full_sql(&full, &selected);
        let db_type = self.active_db_type.clone();
        let explain = match explain_sql(&db_type, &sql) {
            Ok(s) => s,
            Err(e) => {
                self.status = format!("执行计划仅支持只读 SELECT/WITH: {}", e);
                cx.notify();
                return;
            }
        };
        {
            let tab = &mut self.tabs[tab_idx];
            tab.query_running = true;
            tab.status = "正在生成执行计划…".into();
            tab.result_sets.clear();
            tab.result_set_labels.clear();
            tab.active_result_set = 0;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let res = commands_database::db_query(conn_id, explain).await;
                Ok((res, started.elapsed()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(tab) = this.tabs.get_mut(tab_idx) else { return };
                    tab.query_running = false;
                    match res {
                        Ok((Ok(value), elapsed)) => match QueryResult::from_json(&value) {
                            Ok(qr) => {
                                let n = qr.rows.len();
                                *tab.result.borrow_mut() = qr;
                                tab.table_state.update(cx, |state, cx| state.refresh(cx));
                                tab.elapsed_ms = Some(elapsed.as_millis());
                                tab.status = format!("执行计划 · {} 行 · {} ms", n, elapsed.as_millis());
                                tab.page_status = "执行计划".into();
                                tab.limit_hint = Some("执行计划（EXPLAIN）".into());
                            }
                            Err(e) => tab.status = format!("解析执行计划失败: {}", e),
                        },
                        Ok((Err(e), _)) => {
                            tab.status = format!("执行计划失败: {}", e);
                            tab.page_status = "执行计划失败".into();
                        }
                        Err(e) => tab.status = format!("桥接错误: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    fn execute_multi_readonly(
        &mut self,
        conn_id: String,
        full_sql: String,
        stmts: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.active_tab;
        let page_size = self.page_size;
        let n = stmts.len();
        {
            let tab = &mut self.tabs[tab_idx];
            tab.raw_sql = full_sql.clone();
            tab.page = 1;
            tab.total_count = None;
            tab.query_running = true;
            tab.status = format!("正在依次执行 {} 条只读语句…", n);
            tab.result_sets.clear();
            tab.result_set_labels.clear();
            tab.active_result_set = 0;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let sql_for_history = full_sql.clone();
        let conn_for_history = conn_id.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let started = Instant::now();
                let mut results: Vec<Result<serde_json::Value, String>> = Vec::new();
                for stmt in stmts {
                    let wrapped = match wrap_page_sql(&stmt, page_size, 0) {
                        Ok(s) => s,
                        Err(e) => {
                            results.push(Err(e));
                            continue;
                        }
                    };
                    results.push(commands_database::db_query(conn_id.clone(), wrapped).await);
                }
                Ok((results, started.elapsed()))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(tab) = this.tabs.get_mut(tab_idx) else { return };
                    tab.query_running = false;
                    match res {
                        Ok((results, elapsed)) => {
                            let mut sets: Vec<QueryResult> = Vec::new();
                            let mut labels: Vec<String> = Vec::new();
                            let mut total_rows = 0usize;
                            let mut first_error: Option<String> = None;
                            for (i, r) in results.into_iter().enumerate() {
                                labels.push(format!("结果 {}", i + 1));
                                let qr = match r {
                                    Ok(value) => match QueryResult::from_json(&value) {
                                        Ok(q) => q,
                                        Err(e) => QueryResult {
                                            error: Some(format!("解析结果失败: {}", e)),
                                            ..Default::default()
                                        },
                                    },
                                    Err(e) => QueryResult {
                                        error: Some(e),
                                        ..Default::default()
                                    },
                                };
                                if let Some(err) = qr.error.clone() {
                                    if first_error.is_none() {
                                        first_error = Some(format!("结果 {}: {}", i + 1, err));
                                    }
                                }
                                total_rows += qr.rows.len();
                                sets.push(qr);
                            }
                            if let Some(first) = sets.first().cloned() {
                                if let Some(err) = first.error.clone() {
                                    *tab.result.borrow_mut() = QueryResult { error: Some(err), ..Default::default() };
                                } else {
                                    *tab.result.borrow_mut() = first;
                                }
                            }
                            tab.result_set_labels = labels;
                            tab.result_sets = sets;
                            tab.active_result_set = 0;
                            tab.table_state.update(cx, |state, cx| state.refresh(cx));
                            tab.elapsed_ms = Some(elapsed.as_millis());
                            tab.limit_hint = Some(format!("多语句只读查询（{} 个结果集，每语句前 {} 行）", n, page_size));
                            tab.page_status = format!("多结果集（{} 个）· 切换结果标签查看", n);
                            tab.status = match &first_error {
                                Some(e) => format!("多语句执行：{}（{} ms）", e, elapsed.as_millis()),
                                None => format!("多语句执行完成 · {} 个结果集 · 共 {} 行 · {} ms", n, total_rows, elapsed.as_millis()),
                            };
                            if let Some(tools) = this.tools.borrow().as_ref() {
                                let _ = tools.add_history(&sql_for_history, &conn_for_history, elapsed.as_millis(), total_rows);
                            }
                            this.reload_tools(cx);
                        }
                        Err(e) => tab.status = format!("桥接错误: {}", e),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn select_result_set(&mut self, idx: usize, cx: &mut Context<Self>) {
        let tab_idx = self.active_tab;
        let Some(tab) = self.tabs.get_mut(tab_idx) else { return };
        if tab.result_sets.is_empty() {
            return;
        }
        let idx = idx.min(tab.result_sets.len() - 1);
        let qr = tab.result_sets[idx].clone();
        if let Some(err) = qr.error.clone() {
            *tab.result.borrow_mut() = QueryResult { error: Some(err.clone()), ..Default::default() };
            tab.status = format!("结果 {}: {}", idx + 1, err);
        } else {
            let n = qr.rows.len();
            *tab.result.borrow_mut() = qr;
            tab.status = format!("结果 {} · {} 行", idx + 1, n);
        }
        tab.active_result_set = idx;
        tab.table_state.update(cx, |state, cx| state.refresh(cx));
        cx.notify();
    }
    fn sync_eligible(c: &DbConnectionItem) -> bool {
        matches!(c.db_type.as_str(), "sqlite" | "mysql" | "postgres" | "postgresql")
    }

    fn eligible_connections(&self) -> Vec<DbConnectionItem> {
        let mut list: Vec<DbConnectionItem> = self
            .connections
            .iter()
            .filter(|c| Self::sync_eligible(c))
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    fn conn_label(c: &DbConnectionItem) -> String {
        format!("{} ({})", c.name, db_type_label(&c.db_type))
    }

    fn conn_id_from_label(&self, label: &str) -> Option<String> {
        self.connections
            .iter()
            .find(|c| Self::conn_label(c) == label)
            .map(|c| c.id.clone())
    }

    // ================= 树形加载 =================
    fn tree_scope_key(scope: &str, table: &str) -> String {
        format!("{}|{}", scope, table)
    }

    fn tree_table_expanded(&self, scope: &str, table: &str) -> bool {
        self.tree_expanded
            .contains(&format!("table|{}", Self::tree_scope_key(scope, table)))
    }

    fn tree_db_expanded(&self, scope: &str) -> bool {
        self.tree_expanded.contains(&format!("db|{}", scope))
    }

    fn tree_folder_expanded(&self, folder: &str, scope: &str) -> bool {
        self.tree_expanded
            .contains(&format!("{}|{}", folder, scope))
    }

    pub fn toggle_tree_db(&mut self, scope: String, cx: &mut Context<Self>) {
        let key = format!("db|{}", scope);
        if self.tree_expanded.contains(&key) {
            self.tree_expanded.remove(&key);
            cx.notify();
            return;
        }
        self.tree_expanded.insert(key);
        if !self.tree_loaded_scopes.contains(&scope) {
            self.load_tree_scope(scope, cx);
        }
        cx.notify();
    }

    pub fn toggle_tree_folder(&mut self, folder: String, scope: String, cx: &mut Context<Self>) {
        let key = format!("{}|{}", folder, scope);
        if self.tree_expanded.contains(&key) {
            self.tree_expanded.remove(&key);
        } else {
            self.tree_expanded.insert(key);
            if !self.tree_loaded_scopes.contains(&scope) {
                self.load_tree_scope(scope, cx);
            }
        }
        cx.notify();
    }

    fn load_tree_scope(&mut self, scope: String, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_conn.clone() else { return };
        let kind = self.tree_kind.clone();
        if !matches!(kind.as_str(), "sqlite" | "mysql" | "postgres") {
            self.status = "当前连接类型（Redis/ES）的对象树由原版 SuperTool 承接".into();
            cx.notify();
            return;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let scope_for_closure = scope.clone();
        let scope_done = scope.clone();
        let kind_for_closure = kind.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let (tj, vj) = match kind_for_closure.as_str() {
                    "sqlite" | "mysql" => {
                        let tj = commands_database::db_get_tables(
                            conn_id.clone(),
                            scope_for_closure.clone(),
                            None,
                        )
                        .await?;
                        let vj = commands_database::db_get_views(
                            conn_id.clone(),
                            scope_for_closure.clone(),
                            None,
                        )
                        .await
                        .unwrap_or(serde_json::json!({"rows":[]}));
                        (tj, vj)
                    }
                    "postgres" => {
                        let tj = commands_database::db_get_tables(
                            conn_id.clone(),
                            String::new(),
                            Some(scope_for_closure.clone()),
                        )
                        .await?;
                        let vj = commands_database::db_get_views(
                            conn_id.clone(),
                            String::new(),
                            Some(scope_for_closure.clone()),
                        )
                        .await
                        .unwrap_or(serde_json::json!({"rows":[]}));
                        (tj, vj)
                    }
                    _ => return Err("不支持的类型".to_string()),
                };
                Ok((
                    parse_first_col_strings(&tj),
                    parse_first_col_strings(&vj),
                ))
            },
            move |res, app| {
                let scope_done = scope_done.clone();
                handle.update(app, |this, cx| {
                    match res {
                        Ok((tables, views)) => {
                            this.tree_tables_by_scope
                                .insert(scope_done.clone(), tables.clone());
                            this.tree_views_by_scope.insert(scope_done.clone(), views);
                            this.tree_loaded_scopes.insert(scope_done.clone());
                            this.tree_expanded.insert(format!("tables|{}", scope_done));
                            if this.active_scope == scope_done {
                                this.tables = tables;
                            }
                            this.status = format!(
                                "已加载 {} · {} 张表 / {} 个视图",
                                scope_done,
                                this.tree_tables_by_scope
                                    .get(&scope_done)
                                    .map(|v| v.len())
                                    .unwrap_or(0),
                                this.tree_views_by_scope
                                    .get(&scope_done)
                                    .map(|v| v.len())
                                    .unwrap_or(0)
                            );
                        }
                        Err(e) => {
                            this.tree_loading_tables.remove(&scope_done);
                            this.status = format!("加载对象失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
        // 标记已加载，避免展开交叉时重复请求；失败时可从错误状态再次点击重试
        self.tree_loading_tables.insert(format!("scope|{}", scope));
    }

    pub fn toggle_tree_table(&mut self, scope: String, table: String, cx: &mut Context<Self>) {
        let key = format!("table|{}", Self::tree_scope_key(&scope, &table));
        if self.tree_expanded.contains(&key) {
            self.tree_expanded.remove(&key);
            cx.notify();
            return;
        }
        self.tree_expanded.insert(key);
        let struct_key = Self::tree_scope_key(&scope, &table);
        if self.tree_table_columns.contains_key(&struct_key) {
            cx.notify();
            return;
        }
        let Some(conn_id) = self.active_conn.clone() else { return };
        let kind = self.tree_kind.clone();
        let (db_name, schema) = match kind.as_str() {
            "mysql" => (Some(scope.clone()), None),
            "postgres" => (None, Some(scope.clone())),
            _ => (None, None),
        };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let table_for_closure = table.clone();
        bridge.request(
            cx,
            move |_core| async move {
                commands_database::db_get_table_structure(
                    conn_id,
                    db_name,
                    table_for_closure,
                    schema,
                )
                .await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(value) => {
                            let (cols, idxs) = parse_table_structure(&value);
                            this.tree_table_columns.insert(struct_key.clone(), cols);
                            this.tree_table_indexes.insert(struct_key.clone(), idxs);
                        }
                        Err(e) => {
                            this.status = format!("读取 {} 列/索引失败: {}", table, e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    // ================= 表结构独立 Tab =================
    pub fn open_structure_tab(
        &mut self,
        table: String,
        scope: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.tabs.iter().position(|t| {
            matches!(
                &t.kind,
                TabKind::TableStructure { table: tt, scope: ss }
                    if tt == &table && ss == &scope
            )
        }) {
            self.active_tab = idx;
            self.refresh_structure_tab(idx, cx);
            cx.notify();
            return;
        }
        self.pending_struct_tab = Some((table.clone(), scope));
        self.status = format!("正在打开 {} 表结构…", table);
        cx.notify();
    }

    pub fn refresh_structure_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(idx) else { return };
        let (table, scope) = match &tab.kind {
            TabKind::TableStructure { table, scope } => (table.clone(), scope.clone()),
            TabKind::Query => return,
        };
        let Some(conn_id) = self.active_conn.clone() else {
            if let Some(tab) = self.tabs.get_mut(idx) {
                tab.struct_error = "请先连接数据库".to_string();
            }
            cx.notify();
            return;
        };
        let kind = self.tree_kind.clone();
        let (db_name, schema) = match kind.as_str() {
            "mysql" => (Some(scope.clone()), None),
            "postgres" => (None, Some(scope.clone())),
            _ => (None, None),
        };
        let create_db = if kind == "mysql" || kind == "sqlite" {
            scope.clone()
        } else {
            String::new()
        };
        if let Some(tab) = self.tabs.get_mut(idx) {
            tab.struct_loading = true;
            tab.struct_error.clear();
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let st = commands_database::db_get_table_structure(
                    conn_id.clone(),
                    db_name,
                    table.clone(),
                    schema,
                )
                .await?;
                let (cols, idxs) = parse_table_structure(&st);
                let (create_sql, create_hint) = match commands_database::db_get_create_sql(
                    conn_id,
                    table,
                    create_db,
                )
                .await
                {
                    Ok(v) => (parse_create_sql(&v), None),
                    Err(e) => (None, Some(e)),
                };
                Ok((cols, idxs, create_sql, create_hint))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Some(tab) = this.tabs.get_mut(idx) {
                        tab.struct_loading = false;
                        match res {
                            Ok((cols, idxs, create_sql, create_hint)) => {
                                tab.struct_columns = cols;
                                tab.struct_indexes = idxs;
                                tab.struct_create_sql = create_sql;
                                tab.struct_create_hint = create_hint;
                                tab.struct_error.clear();
                            }
                            Err(e) => {
                                tab.struct_error = format!("读取表结构失败: {}", e);
                            }
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn set_struct_subtab(&mut self, idx: usize, subtab: usize, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(idx) {
            tab.struct_subtab = subtab;
        }
        cx.notify();
    }

    // ================= 结构同步 =================
    pub fn open_structure_sync(&mut self, cx: &mut Context<Self>) {
        if self.eligible_connections().is_empty() {
            self.status = "结构同步需要 SQLite / MySQL / PostgreSQL 连接".to_string();
            cx.notify();
            return;
        }
        self.structure_sync = Some(StructureSyncState {
            step: 1,
            bottom_tab: 1,
            ..Default::default()
        });
        self.ss_need_conn_dd = true;
        self.ss_need_source_db_dd = false;
        self.ss_need_target_db_dd = false;
        self.ss_source_db_dd = None;
        self.ss_target_db_dd = None;
        self.ss_scope_dd = None;
        self.status = "结构同步：选择源/目标连接与数据库".to_string();
        cx.notify();
    }

    pub fn close_structure_sync(&mut self, cx: &mut Context<Self>) {
        self.structure_sync = None;
        self.ss_source_conn_dd = None;
        self.ss_target_conn_dd = None;
        self.ss_source_db_dd = None;
        self.ss_target_db_dd = None;
        self.ss_scope_dd = None;
        cx.notify();
    }

    fn ensure_structure_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.structure_sync.is_none() {
            return;
        }
        if self.ss_need_conn_dd
            || self.ss_source_conn_dd.is_none()
            || self.ss_target_conn_dd.is_none()
        {
            let conns = self.eligible_connections();
            let options: Vec<String> = conns.iter().map(Self::conn_label).collect();
            let (source_id, target_id) = self
                .structure_sync
                .as_ref()
                .map(|s| (s.source_id.clone(), s.target_id.clone()))
                .unwrap_or_default();
            let sel_s = conns.iter().position(|c| c.id == source_id);
            let sel_t = conns.iter().position(|c| c.id == target_id);
            let dd_s = Dropdown::new(options.clone(), sel_s, window, cx);
            on_select_confirm(&dd_s.state, cx, |this, sel, cx| {
                if let Some(label) = sel
                    && let Some(id) = this.conn_id_from_label(&label)
                {
                    this.structure_select_source(id, cx);
                }
            });
            let dd_t = Dropdown::new(options, sel_t, window, cx);
            on_select_confirm(&dd_t.state, cx, |this, sel, cx| {
                if let Some(label) = sel
                    && let Some(id) = this.conn_id_from_label(&label)
                {
                    this.structure_select_target(id, cx);
                }
            });
            self.ss_source_conn_dd = Some(dd_s);
            self.ss_target_conn_dd = Some(dd_t);
            self.ss_need_conn_dd = false;
        }
        if self.ss_need_source_db_dd {
            let (dbs, current) = self
                .structure_sync
                .as_ref()
                .map(|s| (s.source_dbs.clone(), s.source_db.clone()))
                .unwrap_or_default();
            if dbs.is_empty() {
                self.ss_source_db_dd = None;
            } else {
                let sel = dbs.iter().position(|d| d == &current);
                let dd = Dropdown::new(dbs, sel, window, cx);
                on_select_confirm(&dd.state, cx, |this, sel, cx| {
                    if let Some(label) = sel {
                        this.structure_select_db(true, label, cx);
                    }
                });
                self.ss_source_db_dd = Some(dd);
            }
            self.ss_need_source_db_dd = false;
        }
        if self.ss_need_target_db_dd {
            let (dbs, current) = self
                .structure_sync
                .as_ref()
                .map(|s| (s.target_dbs.clone(), s.target_db.clone()))
                .unwrap_or_default();
            if dbs.is_empty() {
                self.ss_target_db_dd = None;
            } else {
                let sel = dbs.iter().position(|d| d == &current);
                let dd = Dropdown::new(dbs, sel, window, cx);
                on_select_confirm(&dd.state, cx, |this, sel, cx| {
                    if let Some(label) = sel {
                        this.structure_select_db(false, label, cx);
                    }
                });
                self.ss_target_db_dd = Some(dd);
            }
            self.ss_need_target_db_dd = false;
        }
        if self.ss_scope_dd.is_none() {
            let options = ["所有对象", "仅共有表", "仅源端独有", "自定义"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>();
            let dd = Dropdown::new(options, Some(1), window, cx);
            on_select_confirm(&dd.state, cx, |this, sel, cx| {
                if let Some(label) = sel {
                    this.structure_apply_scope(&label, cx);
                }
            });
            self.ss_scope_dd = Some(dd);
        }
    }

    fn structure_select_source(&mut self, conn_id: String, cx: &mut Context<Self>) {
        if let Some(st) = self.structure_sync.as_mut() {
            st.source_id = conn_id.clone();
            st.source_db.clear();
            st.source_dbs.clear();
            st.source_tables.clear();
            st.selected_tables.clear();
            st.diffs.clear();
            st.deselected_diffs.clear();
            st.result = None;
            st.exec_result = None;
            st.error.clear();
            st.source_connecting = true;
        }
        self.ss_source_db_dd = None;
        self.load_sync_dbs(true, conn_id, cx);
    }

    fn structure_select_target(&mut self, conn_id: String, cx: &mut Context<Self>) {
        if let Some(st) = self.structure_sync.as_mut() {
            st.target_id = conn_id.clone();
            st.target_db.clear();
            st.target_dbs.clear();
            st.target_tables.clear();
            st.selected_tables.clear();
            st.diffs.clear();
            st.deselected_diffs.clear();
            st.result = None;
            st.exec_result = None;
            st.error.clear();
            st.target_connecting = true;
        }
        self.ss_target_db_dd = None;
        self.load_sync_dbs(false, conn_id, cx);
    }

    fn load_sync_dbs(&mut self, is_source: bool, conn_id: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let cfg = load_conn_config(&core, &conn_id)?;
                let normalized = match cfg.db_type.as_str() {
                    "postgresql" | "postgres" => "postgres",
                    "mysql" => "mysql",
                    "sqlite" => "sqlite",
                    other => other,
                };
                if !matches!(normalized, "sqlite" | "mysql" | "postgres") {
                    return Err("结构同步仅支持 SQLite / MySQL / PostgreSQL（Redis/ES 由原版 SuperTool 承接）".to_string());
                }
                commands_database::db_connect(cfg.clone()).await?;
                let dbs = if normalized == "sqlite" {
                    vec![cfg
                        .path
                        .clone()
                        .filter(|p| !p.trim().is_empty())
                        .unwrap_or_else(|| "main".to_string())]
                } else {
                    let v = commands_database::db_get_databases(conn_id.clone()).await?;
                    parse_first_col_strings(&v)
                };
                let auto_db = if dbs.len() == 1 {
                    dbs.first().cloned().unwrap_or_default()
                } else if let Some(dn) = cfg.db_name.clone().filter(|d| dbs.contains(d)) {
                    dn
                } else {
                    String::new()
                };
                Ok((conn_id, dbs, auto_db))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((conn_id, dbs, auto_db)) => {
                            if let Some(st) = this.structure_sync.as_mut() {
                                if is_source {
                                    st.source_dbs = dbs;
                                    st.source_db = auto_db.clone();
                                    st.source_connecting = false;
                                } else {
                                    st.target_dbs = dbs;
                                    st.target_db = auto_db.clone();
                                    st.target_connecting = false;
                                }
                            }
                            if is_source {
                                this.ss_need_source_db_dd = true;
                            } else {
                                this.ss_need_target_db_dd = true;
                            }
                            if !auto_db.is_empty() {
                                this.load_sync_tables(is_source, conn_id.clone(), auto_db, cx);
                            }
                            this.status = format!("结构同步：已连接 {}", conn_id);
                        }
                        Err(e) => {
                            if let Some(st) = this.structure_sync.as_mut() {
                                if is_source {
                                    st.source_connecting = false;
                                } else {
                                    st.target_connecting = false;
                                }
                                st.error = format!("读取数据库列表失败: {}", e);
                            }
                            this.status = format!("读取数据库列表失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn structure_select_db(&mut self, is_source: bool, db: String, cx: &mut Context<Self>) {
        let conn_id = if let Some(st) = self.structure_sync.as_mut() {
            if is_source {
                st.source_db = db.clone();
                st.source_tables.clear();
            } else {
                st.target_db = db.clone();
                st.target_tables.clear();
            }
            st.selected_tables.clear();
            st.diffs.clear();
            st.deselected_diffs.clear();
            st.result = None;
            st.exec_result = None;
            st.error.clear();
            if is_source {
                st.source_id.clone()
            } else {
                st.target_id.clone()
            }
        } else {
            return;
        };
        if !conn_id.is_empty() {
            self.load_sync_tables(is_source, conn_id, db, cx);
        }
        cx.notify();
    }

    fn load_sync_tables(
        &mut self,
        is_source: bool,
        conn_id: String,
        db: String,
        cx: &mut Context<Self>,
    ) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let tj = commands_database::db_get_tables(
                    conn_id.clone(),
                    db.clone(),
                    None,
                )
                .await?;
                Ok(parse_first_col_strings(&tj))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(st) = this.structure_sync.as_mut() else {
                        return;
                    };
                    match res {
                        Ok(tables) => {
                            if is_source {
                                st.source_tables = tables;
                            } else {
                                st.target_tables = tables;
                            }
                            st.error.clear();
                            // 默认仅共有表（与原版一致）；若一方尚未加载完则保留交集
                            let src_lower: HashSet<String> = st
                                .source_tables
                                .iter()
                                .map(|s| s.to_lowercase())
                                .collect();
                            let tgt_lower: HashSet<String> = st
                                .target_tables
                                .iter()
                                .map(|s| s.to_lowercase())
                                .collect();
                            let common: Vec<String> = st
                                .source_tables
                                .iter()
                                .filter(|t| tgt_lower.contains(&t.to_lowercase()))
                                .cloned()
                                .collect();
                            if st.selected_tables.is_empty() {
                                let init = if !common.is_empty() {
                                    common
                                } else {
                                    let mut all = st.source_tables.clone();
                                    all.extend(st.target_tables.clone());
                                    all
                                };
                                st.selected_tables = init.into_iter().collect();
                            } else if !tgt_lower.is_empty() && !src_lower.is_empty() {
                                let keep: HashSet<String> = st
                                    .selected_tables
                                    .iter()
                                    .map(|s| s.to_lowercase())
                                    .collect();
                                let mut next = HashSet::new();
                                for t in st.source_tables.iter().chain(st.target_tables.iter()) {
                                    if keep.contains(&t.to_lowercase()) {
                                        next.insert(t.clone());
                                    }
                                }
                                if !next.is_empty() {
                                    st.selected_tables = next;
                                }
                            }
                            this.status = format!(
                                "结构同步：源 {} 张表 / 目标 {} 张表",
                                st.source_tables.len(),
                                st.target_tables.len()
                            );
                        }
                        Err(e) => {
                            st.error = format!("加载表清单失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn structure_apply_scope(&mut self, label: &str, cx: &mut Context<Self>) {
        let Some(st) = self.structure_sync.as_mut() else {
            return;
        };
        let src = st.source_tables.clone();
        let tgt = st.target_tables.clone();
        let tgt_lower: HashSet<String> = tgt.iter().map(|s| s.to_lowercase()).collect();
        let src_lower: HashSet<String> = src.iter().map(|s| s.to_lowercase()).collect();
        let common: Vec<String> = src
            .iter()
            .filter(|t| tgt_lower.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        let source_only: Vec<String> = src
            .iter()
            .filter(|t| !tgt_lower.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        let mut target_only: Vec<String> = tgt
            .iter()
            .filter(|t| !src_lower.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        target_only.sort();
        let selected: Vec<String> = match label {
            "所有对象" => {
                let mut all = source_only.clone();
                all.extend(target_only.clone());
                all.extend(common.clone());
                all
            }
            "仅共有表" => common,
            "仅源端独有" => source_only,
            _ => vec![],
        };
        st.selected_tables = selected.into_iter().collect();
        st.diffs.clear();
        st.result = None;
        st.exec_result = None;
        cx.notify();
    }

    pub fn structure_toggle_table(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(st) = self.structure_sync.as_mut() {
            if st.selected_tables.contains(&name) {
                st.selected_tables.remove(&name);
            } else {
                st.selected_tables.insert(name);
            }
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        cx.notify();
    }

    pub fn structure_goto(&mut self, step: usize, cx: &mut Context<Self>) {
        if let Some(st) = self.structure_sync.as_mut() {
            st.step = step.max(1).min(5);
            st.error.clear();
        }
        if step == 2 {
            let loads: Vec<(bool, String, String)> = self
                .structure_sync
                .as_ref()
                .map(|st| {
                    let mut v = vec![];
                    if st.source_tables.is_empty()
                        && !st.source_id.is_empty()
                        && !st.source_db.is_empty()
                    {
                        v.push((true, st.source_id.clone(), st.source_db.clone()));
                    }
                    if st.target_tables.is_empty()
                        && !st.target_id.is_empty()
                        && !st.target_db.is_empty()
                    {
                        v.push((false, st.target_id.clone(), st.target_db.clone()));
                    }
                    v
                })
                .unwrap_or_default();
            for (is_source, conn_id, db) in loads {
                self.load_sync_tables(is_source, conn_id, db, cx);
            }
        }
        cx.notify();
    }

    pub fn structure_compare(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.structure_sync.as_ref() else {
            return;
        };
        let source_id = st.source_id.clone();
        let target_id = st.target_id.clone();
        let source_db = st.source_db.clone();
        let target_db = st.target_db.clone();
        let selected: HashSet<String> = st
            .selected_tables
            .iter()
            .map(|s| s.to_lowercase())
            .collect();
        if source_id.is_empty() || target_id.is_empty() || source_db.is_empty() || target_db.is_empty() {
            if let Some(st) = self.structure_sync.as_mut() {
                st.error = "请先选择源/目标连接与数据库".into();
            }
            cx.notify();
            return;
        }
        if selected.is_empty() {
            if let Some(st) = self.structure_sync.as_mut() {
                st.error = "请至少选择一个表/对象".into();
            }
            cx.notify();
            return;
        }
        if let Some(st) = self.structure_sync.as_mut() {
            st.step = 3;
            st.busy = true;
            st.error.clear();
            st.diffs.clear();
            st.deselected_diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if let Ok(cfg) = load_conn_config(&core, &source_id) {
                    let _ = commands_database::db_connect(cfg).await;
                }
                if let Ok(cfg) = load_conn_config(&core, &target_id) {
                    let _ = commands_database::db_connect(cfg).await;
                }
                commands_database::db_compare_structures(
                    source_id,
                    source_db,
                    target_id,
                    target_db,
                    None,
                    None,
                )
                .await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(st) = this.structure_sync.as_mut() else {
                        return;
                    };
                    st.busy = false;
                    match res {
                        Ok(val) => {
                            let all_diffs = val
                                .get("diffs")
                                .and_then(serde_json::Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            let filtered: Vec<serde_json::Value> = all_diffs
                                .into_iter()
                                .filter(|d| {
                                    let t = d
                                        .get("tableName")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("")
                                        .to_lowercase();
                                    selected.is_empty() || selected.contains(&t)
                                })
                                .collect();
                            st.diffs = filtered;
                            st.result = Some(val);
                            st.deselected_diffs.clear();
                            st.step = 3;
                            st.error.clear();
                            this.status = format!("结构对比完成：{} 项差异", st.diffs.len());
                        }
                        Err(e) => {
                            st.error = format!("对比失败: {}", e);
                            st.step = 2;
                            this.status = format!("结构对比失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn structure_toggle_diff(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(st) = self.structure_sync.as_mut() {
            if st.deselected_diffs.contains(&idx) {
                st.deselected_diffs.remove(&idx);
            } else {
                st.deselected_diffs.insert(idx);
            }
            st.exec_result = None;
        }
        cx.notify();
    }

    fn structure_selected_sqls(&self) -> Vec<String> {
        let Some(st) = self.structure_sync.as_ref() else {
            return vec![];
        };
        st.diffs
            .iter()
            .enumerate()
            .filter(|(i, d)| {
                !st.deselected_diffs.contains(i)
                    && d.get("sql")
                        .and_then(serde_json::Value::as_str)
                        .map(diff_sql_executable)
                        .unwrap_or(false)
            })
            .filter_map(|(_, d)| {
                d.get("sql")
                    .and_then(serde_json::Value::as_str)
                    .map(|s| s.trim().to_string())
            })
            .collect()
    }

    pub fn structure_execute(&mut self, cx: &mut Context<Self>) {
        let sqls = self.structure_selected_sqls();
        let Some(st) = self.structure_sync.as_ref() else {
            return;
        };
        let target_id = st.target_id.clone();
        let target_db = st.target_db.clone();
        if sqls.is_empty() {
            if let Some(st) = self.structure_sync.as_mut() {
                st.error = "没有可执行的同步语句".into();
            }
            cx.notify();
            return;
        }
        if let Some(st) = self.structure_sync.as_mut() {
            st.step = 5;
            st.busy = true;
            st.error.clear();
            st.exec_result = None;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if let Ok(cfg) = load_conn_config(&core, &target_id) {
                    let _ = commands_database::db_connect(cfg).await;
                }
                commands_database::db_execute_structure_sync(target_id, sqls, target_db).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(st) = this.structure_sync.as_mut() else {
                        return;
                    };
                    st.busy = false;
                    match res {
                        Ok(val) => {
                            let ok = val
                                .get("success")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false);
                            this.status = if ok {
                                format!(
                                    "结构同步完成：已执行 {} 条语句",
                                    val.get("executed")
                                        .and_then(serde_json::Value::as_u64)
                                        .unwrap_or(0)
                                )
                            } else {
                                "结构同步失败，请查看错误列表".to_string()
                            };
                            st.exec_result = Some(val);
                            st.error.clear();
                            if let Some(tid) = this.active_conn.clone()
                                && st.target_id == tid
                            {
                                this.reload_active_tree(cx);
                            }
                        }
                        Err(e) => {
                            st.exec_result = Some(serde_json::json!({
                                "success": false,
                                "executed": 0,
                                "errors": [format!("执行失败: {}", e)]
                            }));
                            this.status = format!("结构同步失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn reload_active_tree(&mut self, cx: &mut Context<Self>) {
        let scope = self.active_scope.clone();
        if scope.is_empty() || self.active_conn.is_none() {
            return;
        }
        self.tree_table_columns.clear();
        self.tree_table_indexes.clear();
        self.tree_loaded_scopes.remove(&scope);
        self.tree_expanded.remove(&format!("db|{}", scope));
        self.toggle_tree_db(scope, cx);
    }
}

impl DatabaseView {
    // ================= 数据同步 =================
    pub fn open_data_sync(&mut self, cx: &mut Context<Self>) {
        if self.eligible_connections().is_empty() {
            self.status = "数据同步需要 SQLite / MySQL / PostgreSQL 连接".to_string();
            cx.notify();
            return;
        }
        self.data_sync = Some(DataSyncState {
            step: 1,
            use_tx: true,
            sync_mode: 0,
            clear_target: false,
            bottom_tab: 1,
            ..Default::default()
        });
        self.ds_need_conn_dd = true;
        self.ds_need_source_db_dd = false;
        self.ds_need_target_db_dd = false;
        self.ds_need_mode_dd = true;
        self.ds_source_db_dd = None;
        self.ds_target_db_dd = None;
        self.ds_mapping_dds.clear();
        self.ds_need_mapping_tables.clear();
        self.status = "数据同步：选择源/目标连接与数据库".to_string();
        cx.notify();
    }

    pub fn close_data_sync(&mut self, cx: &mut Context<Self>) {
        self.data_sync = None;
        self.ds_source_conn_dd = None;
        self.ds_target_conn_dd = None;
        self.ds_source_db_dd = None;
        self.ds_target_db_dd = None;
        self.ds_mode_dd = None;
        self.ds_mapping_dds.clear();
        self.ds_need_mapping_tables.clear();
        cx.notify();
    }

    fn ensure_data_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data_sync.is_none() {
            return;
        }
        if self.ds_need_conn_dd
            || self.ds_source_conn_dd.is_none()
            || self.ds_target_conn_dd.is_none()
        {
            let conns = self.eligible_connections();
            let options: Vec<String> = conns.iter().map(Self::conn_label).collect();
            let (source_id, target_id) = self
                .data_sync
                .as_ref()
                .map(|s| (s.source_id.clone(), s.target_id.clone()))
                .unwrap_or_default();
            let sel_s = conns.iter().position(|c| c.id == source_id);
            let sel_t = conns.iter().position(|c| c.id == target_id);
            let dd_s = Dropdown::new(options.clone(), sel_s, window, cx);
            on_select_confirm(&dd_s.state, cx, |this, sel, cx| {
                if let Some(label) = sel
                    && let Some(id) = this.conn_id_from_label(&label)
                {
                    this.data_select_source(id, cx);
                }
            });
            let dd_t = Dropdown::new(options, sel_t, window, cx);
            on_select_confirm(&dd_t.state, cx, |this, sel, cx| {
                if let Some(label) = sel
                    && let Some(id) = this.conn_id_from_label(&label)
                {
                    this.data_select_target(id, cx);
                }
            });
            self.ds_source_conn_dd = Some(dd_s);
            self.ds_target_conn_dd = Some(dd_t);
            self.ds_need_conn_dd = false;
        }
        if self.ds_need_source_db_dd {
            let (dbs, current) = self
                .data_sync
                .as_ref()
                .map(|s| (s.source_dbs.clone(), s.source_db.clone()))
                .unwrap_or_default();
            if dbs.is_empty() {
                self.ds_source_db_dd = None;
            } else {
                let sel = dbs.iter().position(|d| d == &current);
                let dd = Dropdown::new(dbs, sel, window, cx);
                on_select_confirm(&dd.state, cx, |this, sel, cx| {
                    if let Some(label) = sel {
                        this.data_select_db(true, label, cx);
                    }
                });
                self.ds_source_db_dd = Some(dd);
            }
            self.ds_need_source_db_dd = false;
        }
        if self.ds_need_target_db_dd {
            let (dbs, current) = self
                .data_sync
                .as_ref()
                .map(|s| (s.target_dbs.clone(), s.target_db.clone()))
                .unwrap_or_default();
            if dbs.is_empty() {
                self.ds_target_db_dd = None;
            } else {
                let sel = dbs.iter().position(|d| d == &current);
                let dd = Dropdown::new(dbs, sel, window, cx);
                on_select_confirm(&dd.state, cx, |this, sel, cx| {
                    if let Some(label) = sel {
                        this.data_select_db(false, label, cx);
                    }
                });
                self.ds_target_db_dd = Some(dd);
            }
            self.ds_need_target_db_dd = false;
        }
        if self.ds_need_mode_dd || self.ds_mode_dd.is_none() {
            let options = ["完整（新增 + 更新 + 删除）", "仅新增", "仅更新"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>();
            let sel = self.data_sync.as_ref().map(|s| s.sync_mode).unwrap_or(0);
            let dd = Dropdown::new(options, Some(sel), window, cx);
            on_select_confirm(&dd.state, cx, |this, sel, cx| {
                if let Some(label) = sel {
                    let mode = match label.as_str() {
                        "仅新增" => 1,
                        "仅更新" => 2,
                        _ => 0,
                    };
                    if let Some(st) = this.data_sync.as_mut() {
                        st.sync_mode = mode;
                        st.diffs.clear();
                        st.result = None;
                        st.deselected_diffs.clear();
                        st.exec_result = None;
                        st.step = 1;
                    }
                    cx.notify();
                }
            });
            self.ds_mode_dd = Some(dd);
            self.ds_need_mode_dd = false;
        }
        if !self.ds_need_mapping_tables.is_empty() {
            let tables: Vec<String> = self.ds_need_mapping_tables.drain().collect();
            for table in tables {
                let Some(st) = self.data_sync.as_ref() else {
                    break;
                };
                let src_cols = st
                    .table_source_cols
                    .get(&table)
                    .cloned()
                    .unwrap_or_default();
                let tgt_cols = st
                    .table_target_cols
                    .get(&table)
                    .cloned()
                    .unwrap_or_default();
                let mapping = st
                    .field_mapping
                    .get(&table)
                    .cloned()
                    .unwrap_or_default();
                self.ds_mapping_dds.retain(|(t, _), _| t != &table);
                for sc in src_cols {
                    let mut options = tgt_cols.clone();
                    options.push("（不映射）".to_string());
                    let cur = mapping
                        .iter()
                        .find(|(s, _)| s == &sc)
                        .map(|(_, t)| t.clone())
                        .unwrap_or_default();
                    let sel = if cur.is_empty() {
                        options.len() - 1
                    } else {
                        tgt_cols
                            .iter()
                            .position(|t| t == &cur)
                            .unwrap_or(options.len() - 1)
                    };
                    let dd = Dropdown::new(options, Some(sel), window, cx);
                    let table_cl = table.clone();
                    let sc_cl = sc.clone();
                    on_select_confirm(&dd.state, cx, move |this, sel, cx| {
                        if let Some(label) = sel {
                            this.data_set_mapping(table_cl.clone(), sc_cl.clone(), label, cx);
                        }
                    });
                    self.ds_mapping_dds.insert((table.clone(), sc), dd);
                }
            }
        }
    }

    fn data_select_source(&mut self, conn_id: String, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            st.source_id = conn_id.clone();
            st.source_db.clear();
            st.source_dbs.clear();
            st.source_tables.clear();
            st.selected_tables.clear();
            st.table_source_cols.clear();
            st.table_target_cols.clear();
            st.table_pks.clear();
            st.field_mapping.clear();
            st.meta_loading.clear();
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
            st.error.clear();
        }
        self.ds_source_db_dd = None;
        self.ds_mapping_dds.clear();
        self.load_data_dbs(true, conn_id, cx);
    }

    fn data_select_target(&mut self, conn_id: String, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            st.target_id = conn_id.clone();
            st.target_db.clear();
            st.target_dbs.clear();
            st.target_tables.clear();
            st.selected_tables.clear();
            st.table_source_cols.clear();
            st.table_target_cols.clear();
            st.table_pks.clear();
            st.field_mapping.clear();
            st.meta_loading.clear();
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
            st.error.clear();
        }
        self.ds_target_db_dd = None;
        self.ds_mapping_dds.clear();
        self.load_data_dbs(false, conn_id, cx);
    }

    fn load_data_dbs(&mut self, is_source: bool, conn_id: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let cfg = load_conn_config(&core, &conn_id)?;
                let normalized = match cfg.db_type.as_str() {
                    "postgresql" | "postgres" => "postgres",
                    "mysql" => "mysql",
                    "sqlite" => "sqlite",
                    other => other,
                };
                if !matches!(normalized, "sqlite" | "mysql" | "postgres") {
                    return Err("数据同步仅支持 SQLite / MySQL / PostgreSQL（Redis/ES 由原版 SuperTool 承接）".to_string());
                }
                commands_database::db_connect(cfg.clone()).await?;
                let dbs = if normalized == "sqlite" {
                    vec![cfg
                        .path
                        .clone()
                        .filter(|p| !p.trim().is_empty())
                        .unwrap_or_else(|| "main".to_string())]
                } else {
                    let v = commands_database::db_get_databases(conn_id.clone()).await?;
                    parse_first_col_strings(&v)
                };
                let auto_db = if dbs.len() == 1 {
                    dbs.first().cloned().unwrap_or_default()
                } else if let Some(dn) = cfg.db_name.clone().filter(|d| dbs.contains(d)) {
                    dn
                } else {
                    String::new()
                };
                Ok((conn_id, dbs, auto_db))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((conn_id, dbs, auto_db)) => {
                            if let Some(st) = this.data_sync.as_mut() {
                                if is_source {
                                    st.source_dbs = dbs;
                                    st.source_db = auto_db.clone();
                                } else {
                                    st.target_dbs = dbs;
                                    st.target_db = auto_db.clone();
                                }
                            }
                            if is_source {
                                this.ds_need_source_db_dd = true;
                            } else {
                                this.ds_need_target_db_dd = true;
                            }
                            if !auto_db.is_empty() {
                                this.data_load_tables(is_source, conn_id.clone(), auto_db, cx);
                            }
                            this.status = format!("数据同步：已连接 {}", conn_id);
                        }
                        Err(e) => {
                            if let Some(st) = this.data_sync.as_mut() {
                                st.error = format!("读取数据库列表失败: {}", e);
                            }
                            this.status = format!("读取数据库列表失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn data_select_db(&mut self, is_source: bool, db: String, cx: &mut Context<Self>) {
        let conn_id = if let Some(st) = self.data_sync.as_mut() {
            if is_source {
                st.source_db = db.clone();
                st.source_tables.clear();
            } else {
                st.target_db = db.clone();
                st.target_tables.clear();
            }
            st.selected_tables.clear();
            st.table_source_cols.clear();
            st.table_target_cols.clear();
            st.table_pks.clear();
            st.field_mapping.clear();
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
            st.error.clear();
            if is_source {
                st.source_id.clone()
            } else {
                st.target_id.clone()
            }
        } else {
            return;
        };
        if !conn_id.is_empty() {
            self.data_load_tables(is_source, conn_id, db, cx);
        }
        cx.notify();
    }

    fn data_load_tables(
        &mut self,
        is_source: bool,
        conn_id: String,
        db: String,
        cx: &mut Context<Self>,
    ) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let tj = commands_database::db_get_tables(conn_id, db, None).await?;
                Ok(parse_first_col_strings(&tj))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let ok = match res {
                        Ok(tables) => {
                            if let Some(st) = this.data_sync.as_mut() {
                                if is_source {
                                    st.source_tables = tables;
                                } else {
                                    st.target_tables = tables;
                                }
                                st.error.clear();
                            }
                            true
                        }
                        Err(e) => {
                            if let Some(st) = this.data_sync.as_mut() {
                                st.error = format!("加载表清单失败: {}", e);
                            }
                            false
                        }
                    };
                    if ok {
                        this.data_after_tables_loaded(cx);
                    }
                    cx.notify();
                });
            },
        );
    }

    fn data_after_tables_loaded(&mut self, cx: &mut Context<Self>) {
        let (selected, to_load) = {
            let Some(st) = self.data_sync.as_mut() else {
                return;
            };
            let tgt_lower: HashSet<String> = st
                .target_tables
                .iter()
                .map(|s| s.to_lowercase())
                .collect();
            let src_lower: HashSet<String> = st
                .source_tables
                .iter()
                .map(|s| s.to_lowercase())
                .collect();
            let common: Vec<String> = st
                .source_tables
                .iter()
                .filter(|t| tgt_lower.contains(&t.to_lowercase()))
                .cloned()
                .collect();
            if st.selected_tables.is_empty() {
                st.selected_tables = common.clone();
            } else {
                st.selected_tables.retain(|t| {
                    let l = t.to_lowercase();
                    (src_lower.contains(&l) && tgt_lower.is_empty())
                        || (tgt_lower.contains(&l) && src_lower.is_empty())
                        || (src_lower.contains(&l) && tgt_lower.contains(&l))
                });
            }
            let selected = st.selected_tables.clone();
            let mut to_load = vec![];
            for t in &selected {
                if !st.table_pks.contains_key(t)
                    && !st.meta_loading.contains(t)
                    && !st.table_target_cols.contains_key(t)
                {
                    st.meta_loading.insert(t.clone());
                    to_load.push(t.clone());
                }
            }
            (selected, to_load)
        };
        let _ = selected;
        for t in to_load {
            self.data_load_table_meta(t, cx);
        }
    }

    fn data_load_table_meta(&mut self, table: String, cx: &mut Context<Self>) {
        let Some(st) = self.data_sync.as_ref() else {
            return;
        };
        if st.table_target_cols.contains_key(&table) && st.table_source_cols.contains_key(&table) {
            return;
        }
        let source_id = st.source_id.clone();
        let target_id = st.target_id.clone();
        let source_db = st.source_db.clone();
        let target_db = st.target_db.clone();
        if let Some(st) = self.data_sync.as_mut() {
            st.meta_loading.insert(table.clone());
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let table_for_closure = table.clone();
        bridge.request(
            cx,
            move |_core| async move {
                let src_st = commands_database::db_get_table_structure(
                    source_id,
                    Some(source_db),
                    table_for_closure.clone(),
                    None,
                )
                .await?;
                let tgt_st = commands_database::db_get_table_structure(
                    target_id.clone(),
                    Some(target_db.clone()),
                    table_for_closure.clone(),
                    None,
                )
                .await?;
                let (src_info, _) = parse_table_structure(&src_st);
                let (tgt_info, _) = parse_table_structure(&tgt_st);
                let src_cols: Vec<String> = src_info
                    .into_iter()
                    .map(|c| c.name)
                    .filter(|s| !s.is_empty())
                    .collect();
                let tgt_cols: Vec<String> = tgt_info
                    .into_iter()
                    .map(|c| c.name)
                    .filter(|s| !s.is_empty())
                    .collect();
                let pk_res = commands_database::db_get_table_primary_keys(
                    target_id,
                    table_for_closure.clone(),
                    target_db,
                    None,
                )
                .await
                .unwrap_or(serde_json::json!({"rows": []}));
                let pks = parse_primary_keys(&pk_res);
                let mapping = default_field_mapping(&src_cols, &tgt_cols);
                Ok((table_for_closure, src_cols, tgt_cols, pks, mapping))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(st) = this.data_sync.as_mut() else {
                        return;
                    };
                    st.meta_loading.remove(&table);
                    match res {
                        Ok((table, src_cols, tgt_cols, pks, mapping)) => {
                            st.table_source_cols.insert(table.clone(), src_cols);
                            st.table_target_cols.insert(table.clone(), tgt_cols);
                            st.table_pks.insert(table.clone(), pks);
                            st.field_mapping.insert(table.clone(), mapping);
                            st.error.clear();
                            this.ds_need_mapping_tables.insert(table);
                        }
                        Err(e) => {
                            st.error = format!("读取表 {} 字段信息失败: {}", table, e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn data_ensure_meta_for_selected(&mut self, cx: &mut Context<Self>) {
        let to_load: Vec<String> = {
            let Some(st) = self.data_sync.as_mut() else {
                return;
            };
            let selected = st.selected_tables.clone();
            let mut out = vec![];
            for t in selected {
                if !st.table_target_cols.contains_key(&t) && !st.meta_loading.contains(&t) {
                    st.meta_loading.insert(t.clone());
                    out.push(t);
                }
            }
            out
        };
        for t in to_load {
            self.data_load_table_meta(t, cx);
        }
    }

    pub fn data_toggle_table(&mut self, table: String, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            if let Some(pos) = st.selected_tables.iter().position(|t| t == &table) {
                st.selected_tables.remove(pos);
            } else {
                st.selected_tables.push(table.clone());
            }
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        self.data_ensure_meta_for_selected(cx);
        cx.notify();
    }

    pub fn data_select_all_common(&mut self, selected: bool, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            if selected {
                let tgt_lower: HashSet<String> = st
                    .target_tables
                    .iter()
                    .map(|s| s.to_lowercase())
                    .collect();
                st.selected_tables = st
                    .source_tables
                    .iter()
                    .filter(|t| tgt_lower.contains(&t.to_lowercase()))
                    .cloned()
                    .collect();
            } else {
                st.selected_tables.clear();
            }
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        self.data_ensure_meta_for_selected(cx);
        cx.notify();
    }

    pub fn data_set_mapping(
        &mut self,
        table: String,
        source_col: String,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let target = if label == "（不映射）" {
            String::new()
        } else {
            label
        };
        if let Some(st) = self.data_sync.as_mut() {
            if let Some(list) = st.field_mapping.get_mut(&table) {
                if let Some(entry) = list.iter_mut().find(|(s, _)| s == &source_col) {
                    entry.1 = target;
                } else {
                    list.push((source_col, target));
                }
            } else {
                st.field_mapping
                    .insert(table, vec![(source_col, target)]);
            }
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        cx.notify();
    }

    pub fn data_toggle_clear_target(&mut self, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            st.clear_target = !st.clear_target;
            st.diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        cx.notify();
    }

    pub fn data_toggle_use_tx(&mut self, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            st.use_tx = !st.use_tx;
        }
        cx.notify();
    }

    pub fn data_goto(&mut self, step: usize, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            st.step = step.max(1).min(5);
            st.error.clear();
        }
        if step == 2 {
            self.data_ensure_meta_for_selected(cx);
        }
        cx.notify();
    }

    fn data_allowed(&self, diff_type: &str) -> bool {
        let mode = self
            .data_sync
            .as_ref()
            .map(|s| s.sync_mode)
            .unwrap_or(0);
        match mode {
            1 => diff_type == "insert",
            2 => diff_type == "update",
            _ => matches!(diff_type, "insert" | "update" | "delete"),
        }
    }

    pub fn data_compare(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.data_sync.as_ref() else {
            return;
        };
        let source_id = st.source_id.clone();
        let target_id = st.target_id.clone();
        let source_db = st.source_db.clone();
        let target_db = st.target_db.clone();
        let selected = st.selected_tables.clone();
        let clear_target = st.clear_target;
        if source_id.is_empty() || target_id.is_empty() {
            if let Some(st) = self.data_sync.as_mut() {
                st.error = "请先选择源/目标连接与数据库".into();
            }
            cx.notify();
            return;
        }
        if selected.is_empty() {
            if let Some(st) = self.data_sync.as_mut() {
                st.error = "请至少选择一个共有表".into();
            }
            cx.notify();
            return;
        }
        let missing: Vec<String> = selected
            .iter()
            .filter(|t| !st.table_target_cols.contains_key(*t))
            .cloned()
            .collect();
        if !missing.is_empty() {
            if let Some(st) = self.data_sync.as_mut() {
                st.error = format!("以下表字段信息尚未加载完成：{}", missing.join(", "));
            }
            cx.notify();
            return;
        }
        let state_clone = st.clone();
        if let Some(st) = self.data_sync.as_mut() {
            st.step = 3;
            st.busy = true;
            st.error.clear();
            st.diffs.clear();
            st.deselected_diffs.clear();
            st.result = None;
            st.exec_result = None;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                if let Ok(cfg) = load_conn_config(&core, &source_id) {
                    let _ = commands_database::db_connect(cfg).await;
                }
                if let Ok(cfg) = load_conn_config(&core, &target_id) {
                    let _ = commands_database::db_connect(cfg).await;
                }
                let mut all_diffs: Vec<serde_json::Value> = vec![];
                let mut total_ins = 0u64;
                let mut total_upd = 0u64;
                let mut total_del = 0u64;
                for table in &selected {
                    let mapping_vec = state_clone
                        .field_mapping
                        .get(table)
                        .cloned()
                        .unwrap_or_default();
                    let mapping_obj: serde_json::Map<String, serde_json::Value> = mapping_vec
                        .into_iter()
                        .map(|(s, t)| (s, serde_json::Value::String(t)))
                        .collect();
                    let pks: Vec<String> = {
                        let p = state_clone
                            .table_pks
                            .get(table)
                            .cloned()
                            .unwrap_or_default();
                        if p.is_empty() {
                            state_clone
                                .table_target_cols
                                .get(table)
                                .and_then(|c| c.first().cloned())
                                .into_iter()
                                .collect()
                        } else {
                            p
                        }
                    };
                    if pks.is_empty() {
                        return Err(format!("表 {} 缺少主键/对比字段", table));
                    }
                    let src_res = commands_database::db_get_table_data(
                        source_id.clone(),
                        source_db.clone(),
                        table.clone(),
                        100000,
                        0,
                        None,
                        None,
                    )
                    .await?;
                    let src_rows = src_res
                        .get("rows")
                        .and_then(serde_json::Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let mapped_rows: Vec<serde_json::Value> = src_rows
                        .iter()
                        .map(|r| {
                            if mapping_obj.is_empty() {
                                r.clone()
                            } else {
                                commands_database::apply_field_mapping(r, &mapping_obj)
                            }
                        })
                        .collect();
                    let tgt_rows: Vec<serde_json::Value> = if clear_target {
                        vec![]
                    } else {
                        let tgt_res = commands_database::db_get_table_data(
                            target_id.clone(),
                            target_db.clone(),
                            table.clone(),
                            100000,
                            0,
                            None,
                            None,
                        )
                        .await?;
                        tgt_res
                            .get("rows")
                            .and_then(serde_json::Value::as_array)
                            .cloned()
                            .unwrap_or_default()
                    };
                    let mut diff_val = commands_database::diff_rows_by_pk(
                        &mapped_rows,
                        &tgt_rows,
                        &pks,
                    );
                    if let Some(arr) = diff_val
                        .get_mut("diffs")
                        .and_then(|v| v.as_array_mut())
                    {
                        for d in arr.iter_mut() {
                            if let Some(obj) = d.as_object_mut() {
                                obj.insert(
                                    "tableName".to_string(),
                                    serde_json::Value::String(table.clone()),
                                );
                                match obj.get("diffType").and_then(|v| v.as_str()) {
                                    Some("insert") => total_ins += 1,
                                    Some("update") => total_upd += 1,
                                    Some("delete") => total_del += 1,
                                    _ => {}
                                }
                            }
                        }
                        all_diffs.extend(arr.iter().cloned());
                    }
                }
                Ok(serde_json::json!({
                    "success": true,
                    "diffs": all_diffs,
                    "totalInserts": total_ins,
                    "totalUpdates": total_upd,
                    "totalDeletes": total_del
                }))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(st) = this.data_sync.as_mut() else {
                        return;
                    };
                    st.busy = false;
                    match res {
                        Ok(val) => {
                            let diffs = val
                                .get("diffs")
                                .and_then(serde_json::Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            let mode = st.sync_mode;
                            st.deselected_diffs.clear();
                            for (i, d) in diffs.iter().enumerate() {
                                let t = d.get("diffType").and_then(|v| v.as_str()).unwrap_or("");
                                let allowed = match mode {
                                    1 => t == "insert",
                                    2 => t == "update",
                                    _ => matches!(t, "insert" | "update" | "delete"),
                                };
                                if !allowed {
                                    st.deselected_diffs.insert(i);
                                }
                            }
                            st.diffs = diffs;
                            st.result = Some(val);
                            st.step = 3;
                            st.error.clear();
                            this.status = format!("数据对比完成：{} 项差异", st.diffs.len());
                        }
                        Err(e) => {
                            st.error = format!("对比失败: {}", e);
                            st.step = 2;
                            this.status = format!("数据对比失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn data_toggle_diff(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(st) = self.data_sync.as_mut() {
            if st.deselected_diffs.contains(&idx) {
                st.deselected_diffs.remove(&idx);
            } else {
                st.deselected_diffs.insert(idx);
            }
            st.exec_result = None;
        }
        cx.notify();
    }

    pub fn data_execute(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.data_sync.as_ref() else {
            return;
        };
        let target_id = st.target_id.clone();
        let target_db = st.target_db.clone();
        let use_tx = st.use_tx;
        let clear_target = st.clear_target;
        let selected_tables = st.selected_tables.clone();
        let mut groups: Vec<(String, Vec<serde_json::Value>)> = vec![];
        let mut selected_diffs: Vec<(String, serde_json::Value)> = vec![];
        for (i, d) in st.diffs.iter().enumerate() {
            if st.deselected_diffs.contains(&i) {
                continue;
            }
            if !diff_sql_executable(d.get("sql").and_then(|v| v.as_str()).unwrap_or("x")) {
                // 数据差异没有 sql 字段；只按 diffType 校验
            }
            let t = d
                .get("diffType")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let allowed = match st.sync_mode {
                1 => t == "insert",
                2 => t == "update",
                _ => matches!(t, "insert" | "update" | "delete"),
            };
            if !allowed {
                continue;
            }
            let table = d
                .get("tableName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !table.is_empty() {
                selected_diffs.push((table, d.clone()));
            }
        }
        for table in &selected_tables {
            let diffs: Vec<serde_json::Value> = selected_diffs
                .iter()
                .filter(|(t, _)| t == table)
                .map(|(_, d)| d.clone())
                .collect();
            if diffs.is_empty() && !clear_target {
                continue;
            }
            if diffs.is_empty() && clear_target {
                continue;
            }
            groups.push((table.clone(), diffs));
        }
        if groups.is_empty() {
            if let Some(st) = self.data_sync.as_mut() {
                st.error = "没有可执行的数据同步操作".into();
            }
            cx.notify();
            return;
        }
        // 每组需要的主键（无 PK 时回退首列，与对比一致）
        let group_params: Vec<(String, Vec<serde_json::Value>, Vec<String>)> = groups
            .into_iter()
            .map(|(table, diffs)| {
                let p = st
                    .table_pks
                    .get(&table)
                    .cloned()
                    .unwrap_or_default();
                let pks = if p.is_empty() {
                    st.table_target_cols
                        .get(&table)
                        .and_then(|c| c.first().cloned())
                        .into_iter()
                        .collect()
                } else {
                    p
                };
                (table, diffs, pks)
            })
            .collect();
        if let Some(st) = self.data_sync.as_mut() {
            st.step = 5;
            st.busy = true;
            st.error.clear();
            st.exec_result = None;
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let cfg = load_conn_config(&core, &target_id)?;
                commands_database::db_connect(cfg).await?;
                let mut inserted = 0u64;
                let mut updated = 0u64;
                let mut deleted = 0u64;
                let mut errors: Vec<String> = vec![];
                for (table, diffs, pks) in group_params {
                    let params = serde_json::json!({
                        "targetConnectionId": target_id,
                        "tableName": table,
                        "targetDbName": target_db,
                        "primaryKeys": pks,
                        "useTransaction": use_tx,
                        "clearTarget": clear_target,
                        "diffs": diffs
                    });
                    match commands_database::db_execute_data_sync(params).await {
                        Ok(v) => {
                            inserted += v.get("inserted").and_then(|x| x.as_u64()).unwrap_or(0);
                            updated += v.get("updated").and_then(|x| x.as_u64()).unwrap_or(0);
                            deleted += v.get("deleted").and_then(|x| x.as_u64()).unwrap_or(0);
                            if let Some(errs) = v.get("errors").and_then(|e| e.as_array()) {
                                for e in errs {
                                    if let Some(s) = e.as_str() {
                                        errors.push(format!("{}: {}", table, s));
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            errors.push(format!("{}: {}", table, e));
                        }
                    }
                }
                Ok(serde_json::json!({
                    "success": errors.is_empty(),
                    "inserted": inserted,
                    "updated": updated,
                    "deleted": deleted,
                    "cleared": clear_target,
                    "errors": errors
                }))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(st) = this.data_sync.as_mut() else {
                        return;
                    };
                    st.busy = false;
                    match res {
                        Ok(val) => {
                            let ok = val
                                .get("success")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false);
                            this.status = if ok {
                                format!(
                                    "数据同步完成：新增 {} / 更新 {} / 删除 {}{}",
                                    val.get("inserted").and_then(|v| v.as_u64()).unwrap_or(0),
                                    val.get("updated").and_then(|v| v.as_u64()).unwrap_or(0),
                                    val.get("deleted").and_then(|v| v.as_u64()).unwrap_or(0),
                                    if clear_target { "（已清空目标）" } else { "" }
                                )
                            } else {
                                "数据同步失败，请查看错误列表".to_string()
                            };
                            st.exec_result = Some(val);
                            st.error.clear();
                            if let Some(tid) = this.active_conn.clone()
                                && st.target_id == tid
                            {
                                this.reload_active_tree(cx);
                            }
                        }
                        Err(e) => {
                            st.exec_result = Some(serde_json::json!({
                                "success": false,
                                "inserted": 0,
                                "updated": 0,
                                "deleted": 0,
                                "errors": [format!("执行失败: {}", e)]
                            }));
                            this.status = format!("数据同步失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    // ================= DB 备份 =================
    pub fn open_backup(&mut self, cx: &mut Context<Self>) {
        self.backup = Some(BackupState::default());
        self.bk_conn_dd = None;
        self.bk_db_dd = None;
        self.bk_need_conn_dd = true;
        self.bk_need_db_dd = false;
        self.status = "数据库备份：选择连接".to_string();
        self.backup_load_history(cx);
        cx.notify();
    }

    pub fn close_backup(&mut self, cx: &mut Context<Self>) {
        self.backup = None;
        self.bk_conn_dd = None;
        self.bk_db_dd = None;
        cx.notify();
    }

    fn ensure_backup_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backup.is_none() {
            return;
        }
        if self.bk_need_conn_dd || self.bk_conn_dd.is_none() {
            let mut conns: Vec<DbConnectionItem> = self
                .connections
                .iter()
                .filter(|c| c.db_type != "redis")
                .cloned()
                .collect();
            conns.sort_by(|a, b| {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.id.cmp(&b.id))
            });
            let options: Vec<String> = conns.iter().map(Self::conn_label).collect();
            let current = self
                .backup
                .as_ref()
                .map(|b| b.conn_id.clone())
                .unwrap_or_default();
            let sel = conns.iter().position(|c| c.id == current);
            let dd = Dropdown::new(options, sel, window, cx);
            on_select_confirm(&dd.state, cx, |this, sel, cx| {
                if let Some(label) = sel
                    && let Some(id) = this.conn_id_from_label(&label)
                {
                    this.backup_select_conn(id, cx);
                }
            });
            self.bk_conn_dd = Some(dd);
            self.bk_need_conn_dd = false;
        }
        if self.bk_need_db_dd {
            let (dbs, current) = self
                .backup
                .as_ref()
                .map(|b| (b.dbs.clone(), b.db_label.clone()))
                .unwrap_or_default();
            if dbs.is_empty() {
                self.bk_db_dd = None;
            } else {
                let sel = dbs.iter().position(|d| d == &current);
                let dd = Dropdown::new(dbs, sel, window, cx);
                on_select_confirm(&dd.state, cx, |this, sel, cx| {
                    if let Some(label) = sel {
                        if let Some(b) = this.backup.as_mut() {
                            b.db_label = label.clone();
                        }
                        cx.notify();
                    }
                });
                self.bk_db_dd = Some(dd);
            }
            self.bk_need_db_dd = false;
        }
    }

    fn backup_select_conn(&mut self, conn_id: String, cx: &mut Context<Self>) {
        let Some(conn) = self.connections.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        if let Some(b) = self.backup.as_mut() {
            b.conn_id = conn_id.clone();
            b.db_label.clear();
            b.dbs.clear();
            b.objects.clear();
            b.error.clear();
            b.message.clear();
            b.last_created = None;
        }
        self.bk_db_dd = None;
        if conn.db_type != "sqlite" {
            if let Some(b) = self.backup.as_mut() {
                b.error = format!(
                    "{} 备份由原版 SuperTool 承接（Lite 的 .nb3 文件备份仅支持 SQLite）",
                    db_type_label(&conn.db_type)
                );
            }
            cx.notify();
            return;
        }
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        let conn_id_for_closure = conn_id.clone();
        bridge.request(
            cx,
            move |core| async move {
                let cfg = load_conn_config(&core, &conn_id_for_closure)?;
                commands_database::db_connect(cfg.clone()).await?;
                let path = cfg
                    .path
                    .clone()
                    .filter(|p| !p.trim().is_empty())
                    .unwrap_or_else(|| "main".to_string());
                let label = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("main")
                    .to_string();
                let tj = commands_database::db_get_tables(
                    conn_id_for_closure.clone(),
                    path.clone(),
                    None,
                )
                .await?;
                let vj = commands_database::db_get_views(
                    conn_id_for_closure.clone(),
                    path.clone(),
                    None,
                )
                .await
                .unwrap_or(serde_json::json!({"rows": []}));
                let tables = parse_first_col_strings(&tj);
                let views = parse_first_col_strings(&vj);
                Ok((cfg.id.clone(), label, path, tables, views))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok((conn_id, label, path, tables, views)) => {
                            if let Some(b) = this.backup.as_mut() {
                                b.conn_id = conn_id.clone();
                                b.db_label = label.clone();
                                b.dbs = vec![label.clone()];
                                b.objects.clear();
                                for t in tables {
                                    b.objects.push(BackupObjectItem {
                                        kind: "table".into(),
                                        name: t,
                                        selected: true,
                                        include_data: true,
                                    });
                                }
                                for v in views {
                                    b.objects.push(BackupObjectItem {
                                        kind: "view".into(),
                                        name: v,
                                        selected: true,
                                        include_data: false,
                                    });
                                }
                                b.error.clear();
                                b.message = format!(
                                    "已读取 {}：{} 个对象（数据库路径 {}）",
                                    label,
                                    b.objects.len(),
                                    path
                                );
                            }
                            this.bk_need_db_dd = true;
                            this.backup_load_history(cx);
                            this.status = format!("数据库备份：已选择 {}", conn_id);
                        }
                        Err(e) => {
                            if let Some(b) = this.backup.as_mut() {
                                b.error = format!("读取备份对象失败: {}", e);
                            }
                            this.status = format!("读取备份对象失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn backup_out_dir(&self) -> String {
        self.bridge
            .core()
            .app_dir()
            .join("db_backups")
            .to_string_lossy()
            .to_string()
    }

    fn backup_load_history(&mut self, cx: &mut Context<Self>) {
        let out_dir = self.backup_out_dir();
        let conn_filter = self
            .backup
            .as_ref()
            .map(|b| b.conn_id.clone())
            .filter(|s| !s.is_empty());
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                commands_database::db_backup_list_dir(out_dir, conn_filter).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Ok(val) = res {
                        if let Some(b) = this.backup.as_mut() {
                            b.backups = val
                                .get("backups")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn backup_toggle_object(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(b) = self.backup.as_mut() {
            if let Some(obj) = b.objects.iter_mut().find(|o| o.name == name) {
                obj.selected = !obj.selected;
            }
        }
        cx.notify();
    }

    pub fn backup_toggle_data(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(b) = self.backup.as_mut() {
            if let Some(obj) = b.objects.iter_mut().find(|o| o.name == name) {
                obj.include_data = !obj.include_data;
            }
        }
        cx.notify();
    }

    pub fn backup_select_all(&mut self, selected: bool, cx: &mut Context<Self>) {
        if let Some(b) = self.backup.as_mut() {
            for obj in &mut b.objects {
                obj.selected = selected;
            }
        }
        cx.notify();
    }

    pub fn backup_create(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.backup.as_ref() else {
            return;
        };
        if b.conn_id.is_empty() {
            if let Some(b) = self.backup.as_mut() {
                b.error = "请先选择 SQLite 连接".into();
            }
            cx.notify();
            return;
        }
        let selected_objects: Vec<serde_json::Value> = b
            .objects
            .iter()
            .filter(|o| o.selected)
            .map(|o| {
                serde_json::json!({
                    "type": o.kind,
                    "name": o.name,
                    "includeData": o.kind == "table" && o.include_data
                })
            })
            .collect();
        if selected_objects.is_empty() {
            if let Some(b) = self.backup.as_mut() {
                b.error = "请至少选择一个表或视图".into();
            }
            cx.notify();
            return;
        }
        let conn_id = b.conn_id.clone();
        let db_label = b.db_label.clone();
        let out_dir = self.backup_out_dir();
        if let Some(b) = self.backup.as_mut() {
            b.creating = true;
            b.error.clear();
            b.message = "正在生成并校验 .nb3 备份文件…".into();
        }
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |core| async move {
                let cfg = load_conn_config(&core, &conn_id)?;
                commands_database::db_connect(cfg).await?;
                let created = commands_database::db_backup_create_file(
                    conn_id.clone(),
                    db_label,
                    selected_objects,
                    out_dir.clone(),
                )
                .await?;
                let listed = commands_database::db_backup_list_dir(out_dir, Some(conn_id))
                    .await
                    .unwrap_or(serde_json::json!({"backups": []}));
                Ok((created, listed))
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    let Some(b) = this.backup.as_mut() else {
                        return;
                    };
                    b.creating = false;
                    match res {
                        Ok((created, listed)) => {
                            b.backups = listed
                                .get("backups")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let file = created
                                .get("file")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let size = created
                                .get("size")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            b.message = format!(
                                "备份完成并已校验可读：{}（{} 字节）",
                                file, size
                            );
                            b.error.clear();
                            b.last_created = Some(created);
                            this.status = format!("DB 备份完成并校验可读：{}", file);
                        }
                        Err(e) => {
                            b.error = format!("备份失败: {}", e);
                            b.message.clear();
                            this.status = format!("DB 备份失败: {}", e);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn backup_verify_file(&mut self, file: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move { commands_database::db_backup_verify_file(&file) },
            move |res, app| {
                handle.update(app, |this, cx| {
                    match res {
                        Ok(val) => {
                            let size = val.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                            if let Some(b) = this.backup.as_mut() {
                                b.message = format!("校验可读通过：{} 字节", size);
                                b.error.clear();
                            }
                            this.status = format!("备份文件校验可读通过（{} 字节）", size);
                        }
                        Err(e) => {
                            if let Some(b) = this.backup.as_mut() {
                                b.error = format!("校验失败: {}", e);
                            }
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn backup_delete_file(&mut self, file: String, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(
            cx,
            move |_core| async move {
                commands_database::db_backup_delete(file).await
            },
            move |res, app| {
                handle.update(app, |this, cx| {
                    if let Err(e) = res {
                        if let Some(b) = this.backup.as_mut() {
                            b.error = format!("删除备份失败: {}", e);
                        }
                    } else {
                        this.backup_load_history(cx);
                    }
                    cx.notify();
                });
            },
        );
    }
}

impl DatabaseView {
    fn render_structure_modal(&self, handle: Entity<Self>) -> Option<AnyElement> {
        let st = self.structure_sync.as_ref()?;
        let text_col = super::ui_style::text_c();
        let muted = super::ui_style::muted_c();
        let border = super::ui_style::border_c();
        let card_bg = super::ui_style::card_bg();
        let page_bg = super::ui_style::page_bg();
        let theme_primary = super::ui_style::primary_c();
        let conn_info = |id: &str| -> Option<(String, String, String, i64, String)> {
            self.connections
                .iter()
                .find(|c| c.id == id)
                .map(|c| {
                    (
                        c.name.clone(),
                        c.db_type.clone(),
                        c.host.clone(),
                        c.port,
                        c.db_name.clone().unwrap_or_default(),
                    )
                })
        };
        let source_conn = conn_info(&st.source_id);
        let target_conn = conn_info(&st.target_id);
        let source_title = source_conn
            .as_ref()
            .map(|c| format!("{} ({})", c.0, db_type_label(&c.1)))
            .unwrap_or_else(|| "请选择源".to_string());
        let target_title = target_conn
            .as_ref()
            .map(|c| format!("{} ({})", c.0, db_type_label(&c.1)))
            .unwrap_or_else(|| "请选择目标".to_string());

        let step_labels = ["连接", "对象选择", "结果", "部署脚本", "执行"];
        let max_step = if st.step == 5 || st.exec_result.is_some() {
            5
        } else if st.result.is_some() {
            4
        } else if !st.source_id.is_empty()
            && !st.target_id.is_empty()
            && !st.source_db.is_empty()
            && !st.target_db.is_empty()
        {
            2
        } else {
            1
        };
        let mut step_buttons: Vec<AnyElement> = vec![];
        for (i, label) in step_labels.iter().enumerate() {
            let step_no = i + 1;
            let h = handle.clone();
            let active = st.step == step_no;
            let done = st.step > step_no;
            step_buttons.push(
                Button::new(ElementId::Name(format!("db-ss-step-{}", step_no).into()))
                    .xsmall()
                    .when(active, |b| b.primary())
                    .when(!active && done, |b| b.secondary())
                    .disabled(step_no > max_step)
                    .label(format!("{}. {}", step_no, label))
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |v, cx| v.structure_goto(step_no, cx));
                    })
                    .into_any_element(),
            );
        }

        // Step 1: 连接与数据库
        let step1 = h_flex()
            .id("db-ss-step1-content")
            .w_full()
            .gap(px(20.))
            .items_start()
            .child({
                let mut col = v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(8.))
                    .child(
                        Label::new("源")
                            .text_sm()
                            .text_color(theme_primary),
                    )
                    .child(Label::new("连接").text_xs().text_color(muted));
                if let Some(dd) = self.ss_source_conn_dd.as_ref() {
                    col = col.child(dd.element("db-ss-source-conn", 320.));
                } else {
                    col = col.child(Label::new("暂无可用连接").text_xs().text_color(muted));
                }
                col = col.child(Label::new("数据库").text_xs().text_color(muted));
                if let Some(dd) = self.ss_source_db_dd.as_ref() {
                    col = col.child(dd.element("db-ss-source-db", 320.));
                } else {
                    col = col.child(Label::new("选择源连接后再选择数据库").text_xs().text_color(muted));
                }
                let mut info = v_flex()
                    .gap(px(2.))
                    .p_2()
                    .w_full()
                    .rounded(px(6.))
                    .bg(super::ui_style::surface_alt_c())
                    .border_1()
                    .border_color(border)
                    .child(Label::new("信息").text_xs().text_color(theme_primary));
                if let Some(c) = &source_conn {
                    for (k, v) in [
                        ("数据库类型", db_type_label(&c.1)),
                        ("名称", c.0.clone()),
                        ("主机", if c.2.is_empty() { "--".into() } else { c.2.clone() }),
                        ("端口", if c.3 == 0 { "--".into() } else { c.3.to_string() }),
                        ("数据库", if st.source_db.is_empty() { "--".into() } else { st.source_db.clone() }),
                    ] {
                        info = info.child(
                            h_flex()
                                .gap(px(6.))
                                .child(Label::new(k).text_xs().text_color(muted).w(px(68.)))
                                .child(
                                    div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                        Label::new(v).text_xs().text_color(text_col),
                                    ),
                                ),
                        );
                    }
                } else {
                    info = info.child(Label::new("尚未选择源连接").text_xs().text_color(muted));
                }
                col.child(info)
            })
            .child({
                let mut col = v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(8.))
                    .child(
                        Label::new("目标")
                            .text_sm()
                            .text_color(theme_primary),
                    )
                    .child(Label::new("连接").text_xs().text_color(muted));
                if let Some(dd) = self.ss_target_conn_dd.as_ref() {
                    col = col.child(dd.element("db-ss-target-conn", 320.));
                } else {
                    col = col.child(Label::new("暂无可用连接").text_xs().text_color(muted));
                }
                col = col.child(Label::new("数据库").text_xs().text_color(muted));
                if let Some(dd) = self.ss_target_db_dd.as_ref() {
                    col = col.child(dd.element("db-ss-target-db", 320.));
                } else {
                    col = col.child(Label::new("选择目标连接后再选择数据库").text_xs().text_color(muted));
                }
                let mut info = v_flex()
                    .gap(px(2.))
                    .p_2()
                    .w_full()
                    .rounded(px(6.))
                    .bg(super::ui_style::surface_alt_c())
                    .border_1()
                    .border_color(border)
                    .child(Label::new("信息").text_xs().text_color(theme_primary));
                if let Some(c) = &target_conn {
                    for (k, v) in [
                        ("数据库类型", db_type_label(&c.1)),
                        ("名称", c.0.clone()),
                        ("主机", if c.2.is_empty() { "--".into() } else { c.2.clone() }),
                        ("端口", if c.3 == 0 { "--".into() } else { c.3.to_string() }),
                        ("数据库", if st.target_db.is_empty() { "--".into() } else { st.target_db.clone() }),
                    ] {
                        info = info.child(
                            h_flex()
                                .gap(px(6.))
                                .child(Label::new(k).text_xs().text_color(muted).w(px(68.)))
                                .child(
                                    div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                        Label::new(v).text_xs().text_color(text_col),
                                    ),
                                ),
                        );
                    }
                } else {
                    info = info.child(Label::new("尚未选择目标连接").text_xs().text_color(muted));
                }
                col.child(info)
            });

        // Step 2: 对象选择
        let mut step2 = v_flex()
            .id("db-ss-step2-content")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .gap(px(8.));
        {
            let select_all_handle = handle.clone();
            let clear_handle = handle.clone();
            step2 = step2.child(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .items_center()
                    .child(
                        Label::new("选择要同步的对象")
                            .text_xs()
                            .text_color(text_col),
                    )
                    .when_some(self.ss_scope_dd.as_ref(), |row, dd| {
                        row.child(dd.element("db-ss-scope", 160.))
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("db-ss-select-all")
                            .xsmall()
                            .label("全选")
                            .on_click(move |_, _, app| {
                                let _ = select_all_handle.update(app, |v, cx| {
                                    if let Some(st) = v.structure_sync.as_mut() {
                                        let mut all: HashSet<String> =
                                            st.source_tables.iter().cloned().collect();
                                        all.extend(st.target_tables.iter().cloned());
                                        st.selected_tables = all;
                                        st.diffs.clear();
                                        st.result = None;
                                        st.exec_result = None;
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("db-ss-select-none")
                            .xsmall()
                            .label("清空")
                            .on_click(move |_, _, app| {
                                let _ = clear_handle.update(app, |v, cx| {
                                    if let Some(st) = v.structure_sync.as_mut() {
                                        st.selected_tables.clear();
                                        st.diffs.clear();
                                        st.result = None;
                                        st.exec_result = None;
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
            );
        }
        let mut entries: Vec<(String, &str, &str)> = vec![];
        let src_set: HashSet<String> = st.source_tables.iter().cloned().collect();
        let tgt_set: HashSet<String> = st.target_tables.iter().cloned().collect();
        for t in &st.target_tables {
            if !src_set.contains(t) {
                entries.push((t.clone(), "仅目标", "0x9333ea"));
            }
        }
        for t in &st.source_tables {
            if tgt_set.contains(t) {
                entries.push((t.clone(), "共有", "0x16a34a"));
            } else {
                entries.push((t.clone(), "仅源", "0x2563eb"));
            }
        }
        let mut list = v_flex()
            .id("db-ss-table-list")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .border_1()
            .border_color(border)
            .rounded(px(6.))
            .bg(card_bg);
        if entries.is_empty() {
            list = list.child(
                div().p_4().child(
                    Label::new("未读取到任何对象（请先在步骤 1 选择源/目标连接与数据库）")
                        .text_xs()
                        .text_color(muted),
                ),
            );
        }
        for (i, (name, badge, _badge_hex)) in entries.iter().enumerate() {
            let h = handle.clone();
            let table_name = name.clone();
            let checked = st.selected_tables.contains(name);
            let badge_color = match *badge {
                "仅源" => super::ui_style::color(0x2563eb),
                "仅目标" => super::ui_style::color(0x9333ea),
                _ => super::ui_style::color(0x16a34a),
            };
            list = list.child(
                h_flex()
                    .id(ElementId::Name(format!("db-ss-table-row-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(4.))
                    .gap(px(6.))
                    .items_center()
                    .border_b_1()
                    .border_color(super::ui_style::tinted(0x8b99ad, 0.08))
                    .child(
                        Checkbox::new(ElementId::Name(
                            format!("db-ss-table-check-{}", i).into(),
                        ))
                        .checked(checked)
                        .on_click(move |_, _, app| {
                            let name = table_name.clone();
                            let _ = h.update(app, |v, cx| v.structure_toggle_table(name, cx));
                        }),
                    )
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                            Label::new(name.clone())
                                .text_xs()
                                .text_color(text_col),
                        ),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(super::ui_style::tinted(0x8b99ad, 0.12))
                            .child(
                                Label::new((*badge).to_string())
                                    .text_xs()
                                    .text_color(badge_color),
                            ),
                    ),
            );
        }
        step2 = step2
            .child(list)
            .child(
                Label::new(format!("已选 {} 个对象", st.selected_tables.len()))
                    .text_xs()
                    .text_color(muted),
            );

        // Step 3: 差异结果
        let mut step3 = v_flex()
            .id("db-ss-step3-content")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .gap(px(6.));
        if st.busy {
            step3 = step3.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .child(
                        Label::new("正在比较数据库...")
                            .text_sm()
                            .text_color(text_col)
                            .id("db-ss-comparing"),
                    ),
            );
        } else {
            let mut counts = (0usize, 0usize, 0usize, 0usize);
            let mut not_exec = 0usize;
            for d in &st.diffs {
                match diff_action(d.get("diffType").and_then(|v| v.as_str()).unwrap_or("")) {
                    "create" => counts.0 += 1,
                    "modify" => counts.1 += 1,
                    "drop" => counts.2 += 1,
                    _ => counts.3 += 1,
                }
                if !d.get("sql").and_then(|v| v.as_str()).map(diff_sql_executable).unwrap_or(false) {
                    not_exec += 1;
                }
            }
            step3 = step3.child(
                h_flex()
                    .w_full()
                    .gap(px(10.))
                    .items_center()
                    .px(px(8.))
                    .py(px(4.))
                    .bg(super::ui_style::surface_alt_c())
                    .rounded(px(4.))
                    .child(Label::new(format!("创建 {}", counts.0)).text_xs().text_color(super::ui_style::color(0x16a34a)))
                    .child(Label::new(format!("修改 {}", counts.1)).text_xs().text_color(super::ui_style::color(0x2563eb)))
                    .child(Label::new(format!("删除 {}", counts.2)).text_xs().text_color(super::ui_style::color(0xdc2626)))
                    .child(Label::new(format!("需人工 {}", not_exec)).text_xs().text_color(muted))
                    .child(div().flex_1())
                    .child(Label::new(format!("共 {} 项差异", st.diffs.len())).text_xs().text_color(muted)),
            );
            step3 = step3.child(
                h_flex()
                    .w_full()
                    .px(px(8.))
                    .py(px(2.))
                    .gap(px(8.))
                    .child(Label::new("源对象").text_xs().text_color(muted).flex_1())
                    .child(Label::new("操作").text_xs().text_color(muted).w(px(70.)))
                    .child(Label::new("目标对象").text_xs().text_color(muted).flex_1()),
            );
            let mut diff_rows: Vec<AnyElement> = vec![];
            if st.diffs.is_empty() {
                diff_rows.push(
                    div().py(px(18.)).w_full().flex().justify_center().child(
                        Label::new("所选对象结构完全一致，无需同步")
                            .text_xs()
                            .text_color(muted)
                            .id("db-ss-no-diff"),
                    ).into_any_element(),
                );
            }
            for group in ["modify", "create", "drop", "noop"] {
                let items: Vec<(usize, &serde_json::Value)> = st
                    .diffs
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| {
                        diff_action(d.get("diffType").and_then(|v| v.as_str()).unwrap_or("")) == group
                    })
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let group_label = match group {
                    "create" => "要创建的对象",
                    "modify" => "要修改的对象",
                    "drop" => "要删除的对象",
                    _ => "无操作/需人工",
                };
                let selected_in_group = items
                    .iter()
                    .filter(|(i, _)| !st.deselected_diffs.contains(i))
                    .count();
                diff_rows.push(
                    div()
                        .w_full()
                        .px(px(8.))
                        .py(px(3.))
                        .bg(super::ui_style::tinted(0x5fc8f5, 0.06))
                        .child(
                            Label::new(format!(
                                "{}（已选择 {} / 共 {} 个）",
                                group_label,
                                selected_in_group,
                                items.len()
                            ))
                            .text_xs()
                            .text_color(text_col),
                        )
                        .into_any_element(),
                );
                for (idx, d) in items {
                    let diff_type = d.get("diffType").and_then(|v| v.as_str()).unwrap_or("");
                    let table_name = d.get("tableName").and_then(|v| v.as_str()).unwrap_or("");
                    let table_level = diff_type.starts_with("table_");
                    let src_label = compact_diff_value(
                        d.get("sourceValue").unwrap_or(&serde_json::Value::Null),
                        table_level,
                        table_name,
                    );
                    let tgt_label = compact_diff_value(
                        d.get("targetValue").unwrap_or(&serde_json::Value::Null),
                        table_level,
                        table_name,
                    );
                    let executable = d
                        .get("sql")
                        .and_then(|v| v.as_str())
                        .map(diff_sql_executable)
                        .unwrap_or(false);
                    let selected = !st.deselected_diffs.contains(&idx);
                    let action_text = match group {
                        "create" => "+",
                        "modify" => "→",
                        "drop" => "×",
                        _ => "=",
                    };
                    let row_handle = handle.clone();
                    let row = h_flex()
                        .id(ElementId::Name(format!("db-ss-diff-{}", idx).into()))
                        .w_full()
                        .px(px(8.))
                        .py(px(3.))
                        .gap(px(8.))
                        .items_center()
                        .border_b_1()
                        .border_color(super::ui_style::tinted(0x8b99ad, 0.06))
                        .child({
                            if executable {
                                Checkbox::new(ElementId::Name(
                                    format!("db-ss-diff-check-{}", idx).into(),
                                ))
                                .checked(selected)
                                .on_click(move |_, _, app| {
                                    let _ = row_handle
                                        .update(app, |v, cx| v.structure_toggle_diff(idx, cx));
                                })
                                .into_any_element()
                            } else {
                                div().w(px(18.)).into_any_element()
                            }
                        })
                        .child(
                            div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                Label::new(src_label).text_xs().text_color(text_col),
                            ),
                        )
                        .child(
                            div().w(px(70.)).flex().justify_center().child(
                                Label::new(action_text)
                                    .text_xs()
                                    .text_color(match group {
                                        "create" => super::ui_style::color(0x16a34a),
                                        "modify" => super::ui_style::color(0x2563eb),
                                        "drop" => super::ui_style::color(0xdc2626),
                                        _ => muted,
                                    }),
                            ),
                        )
                        .child(
                            div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                Label::new(if executable {
                                    tgt_label
                                } else {
                                    format!("{}（需人工）", tgt_label)
                                })
                                .text_xs()
                                .text_color(muted),
                            ),
                        );
                    diff_rows.push(row.into_any_element());
                }
            }
            let diff_scroll = div()
                .id("db-ss-diff-list")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .border_1()
                .border_color(border)
                .rounded(px(6.))
                .bg(card_bg)
                .children(diff_rows);
            step3 = step3.child(diff_scroll);
            // 底部 DDL / 部署脚本预览
            let selected_sqls = self.structure_selected_sqls();
            let preview_text = if st.bottom_tab == 0 {
                structure_ddl_preview(&st.diffs)
            } else {
                structure_deploy_script(&selected_sqls)
            };
            let ddl_handle = handle.clone();
            let deploy_handle = handle.clone();
            step3 = step3.child(
                v_flex()
                    .w_full()
                    .h(px(150.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        h_flex()
                            .px(px(8.))
                            .py(px(3.))
                            .gap(px(6.))
                            .border_b_1()
                            .border_color(border)
                            .child(
                                Button::new("db-ss-preview-ddl")
                                    .xsmall()
                                    .when(st.bottom_tab == 0, |b| b.primary())
                                    .label("DDL 比较")
                                    .on_click(move |_, _, app| {
                                        let _ = ddl_handle.update(app, |v, cx| {
                                            if let Some(s) = v.structure_sync.as_mut() {
                                                s.bottom_tab = 0;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                Button::new("db-ss-preview-deploy")
                                    .xsmall()
                                    .when(st.bottom_tab == 1, |b| b.primary())
                                    .label("部署脚本")
                                    .on_click(move |_, _, app| {
                                        let _ = deploy_handle.update(app, |v, cx| {
                                            if let Some(s) = v.structure_sync.as_mut() {
                                                s.bottom_tab = 1;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("db-ss-preview-code")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .p_2()
                            .child(
                                Label::new(preview_text)
                                    .text_xs()
                                    .text_color(text_col)
                                    .id("db-ss-preview-text"),
                            ),
                    ),
            );
        }

        // Step 4: 部署脚本
        let step4 = {
            let selected_sqls = self.structure_selected_sqls();
            let script = structure_deploy_script(&selected_sqls);
            v_flex()
                .id("db-ss-step4-content")
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .gap(px(6.))
                .child(
                    Label::new(format!(
                        "部署脚本（{} 条语句）",
                        selected_sqls.len()
                    ))
                    .text_xs()
                    .text_color(text_col),
                )
                .child(
                    div()
                        .id("db-ss-deploy-script")
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(border)
                        .bg(super::ui_style::surface_alt_c())
                        .child(
                            Label::new(script)
                                .text_xs()
                                .text_color(text_col)
                                .id("db-ss-deploy-text"),
                        ),
                )
        };

        // Step 5: 执行结果
        let step5 = {
            let mut box_ = v_flex()
                .id("db-ss-step5-content")
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .items_center()
                .justify_center()
                .gap(px(8.));
            if st.busy {
                box_ = box_.child(
                    Label::new("正在执行同步...")
                        .text_sm()
                        .text_color(text_col)
                        .id("db-ss-executing"),
                );
            } else if let Some(res) = &st.exec_result {
                let ok = res
                    .get("success")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                box_ = box_
                    .child(
                        Label::new(if ok { "同步完成" } else { "同步失败" })
                            .text_lg()
                            .text_color(if ok {
                                super::ui_style::color(0x16a34a)
                            } else {
                                super::ui_style::error_c()
                            })
                            .id("db-ss-exec-title"),
                    )
                    .child(
                        Label::new(format!(
                            "已执行 {} 条语句",
                            res.get("executed")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0)
                        ))
                        .text_xs()
                        .text_color(muted)
                        .id("db-ss-exec-count"),
                    );
                if let Some(errs) = res.get("errors").and_then(|v| v.as_array()) {
                    if !errs.is_empty() {
                        let text = errs
                            .iter()
                            .filter_map(|e| e.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        box_ = box_.child(
                            div()
                                .id("db-ss-exec-errors")
                                .w_full()
                                .max_h(px(180.))
                                .overflow_y_scroll()
                                .p_2()
                                .rounded(px(6.))
                                .bg(super::ui_style::tinted(0xdc2626, 0.08))
                                .child(
                                    Label::new(text)
                                        .text_xs()
                                        .text_color(super::ui_style::error_c()),
                                ),
                        );
                    }
                }
            } else {
                box_ = box_.child(
                    Label::new("尚未执行")
                        .text_xs()
                        .text_color(muted),
                );
            }
            box_
        };

        let body = v_flex()
            .id("db-ss-body")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .px(px(18.))
            .py(px(12.))
            .gap(px(8.)).overflow_hidden()
            .when(!st.error.is_empty(), |b| {
                b.child(
                    Label::new(st.error.clone())
                        .text_xs()
                        .text_color(super::ui_style::error_c())
                        .id("db-ss-error"),
                )
            })
            .child(match st.step {
                1 => div().id("db-ss-step1-wrap").flex_1().min_h(px(0.)).overflow_y_scroll().child(step1).into_any_element(),
                2 => div().id("db-ss-step2-wrap").flex_1().min_h(px(0.)).overflow_y_scroll().child(step2).into_any_element(),
                3 => step3.into_any_element(),
                4 => step4.into_any_element(),
                _ => step5.into_any_element(),
            });

        let selected_sqls = self.structure_selected_sqls();
        let mut footer_buttons: Vec<AnyElement> = vec![];
        let h_close = handle.clone();
        footer_buttons.push(
            Button::new("db-ss-close")
                .ghost()
                .xsmall()
                .label("关闭")
                .on_click(move |_, _, app| {
                    let _ = h_close.update(app, |v, cx| v.close_structure_sync(cx));
                })
                .into_any_element(),
        );
        match st.step {
            1 => {
                let h = handle.clone();
                let can = !st.source_id.is_empty()
                    && !st.target_id.is_empty()
                    && !st.source_db.is_empty()
                    && !st.target_db.is_empty()
                    && !st.busy;
                footer_buttons.push(
                    Button::new("db-ss-compare-1")
                        .primary()
                        .xsmall()
                        .disabled(!can)
                        .label("比较")
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.structure_goto(2, cx));
                        })
                        .into_any_element(),
                );
            }
            2 => {
                let h_back = handle.clone();
                let h_cmp = handle.clone();
                let can = !st.selected_tables.is_empty() && !st.busy;
                footer_buttons.push(
                    Button::new("db-ss-back-2")
                        .xsmall()
                        .label("上一步")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.structure_goto(1, cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ss-compare-2")
                        .primary()
                        .xsmall()
                        .disabled(!can)
                        .label(if st.busy { "正在比较..." } else { "比较" })
                        .on_click(move |_, _, app| {
                            let _ = h_cmp.update(app, |v, cx| v.structure_compare(cx));
                        })
                        .into_any_element(),
                );
            }
            3 => {
                let h_back = handle.clone();
                let h_cmp = handle.clone();
                let h_next = handle.clone();
                footer_buttons.push(
                    Button::new("db-ss-back-3")
                        .xsmall()
                        .label("上一步")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.structure_goto(2, cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ss-recompare-3")
                        .xsmall()
                        .disabled(st.busy)
                        .label("重新比较")
                        .on_click(move |_, _, app| {
                            let _ = h_cmp.update(app, |v, cx| v.structure_compare(cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ss-next-3")
                        .primary()
                        .xsmall()
                        .disabled(selected_sqls.is_empty() || st.busy)
                        .label("下一步")
                        .on_click(move |_, _, app| {
                            let _ = h_next.update(app, |v, cx| v.structure_goto(4, cx));
                        })
                        .into_any_element(),
                );
            }
            4 => {
                let h_back = handle.clone();
                let h_cmp = handle.clone();
                let h_exec = handle.clone();
                footer_buttons.push(
                    Button::new("db-ss-back-4")
                        .xsmall()
                        .label("上一步")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.structure_goto(3, cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ss-recompare-4")
                        .xsmall()
                        .disabled(st.busy)
                        .label("重新比较")
                        .on_click(move |_, _, app| {
                            let _ = h_cmp.update(app, |v, cx| v.structure_compare(cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ss-execute")
                        .primary()
                        .xsmall()
                        .disabled(selected_sqls.is_empty() || st.busy)
                        .label(if st.busy { "执行中..." } else { "开始" })
                        .on_click(move |_, _, app| {
                            let _ = h_exec.update(app, |v, cx| v.structure_execute(cx));
                        })
                        .into_any_element(),
                );
            }
            _ => {
                let h = handle.clone();
                footer_buttons.push(
                    Button::new("db-ss-done")
                        .primary()
                        .xsmall()
                        .label("完成")
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.close_structure_sync(cx));
                        })
                        .into_any_element(),
                );
            }
        }

        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(20.))
            .py(px(12.))
            .gap(px(10.))
            .items_center()
            .border_b_1()
            .border_color(border)
            .bg(card_bg)
            .child(db_icon("tool", 16.))
            .child(
                Label::new("结构同步")
                    .text_lg()
                    .text_color(text_col)
                    .id("db-structure-sync-title"),
            )
            .child(
                Label::new(format!("{} / {}  →  {} / {}", source_title, if st.source_db.is_empty() { "—" } else { st.source_db.as_str() }, target_title, if st.target_db.is_empty() { "—" } else { st.target_db.as_str() }))
                    .text_xs()
                    .text_color(muted),
            )
            .child(div().flex_1())
            .child(
                Button::new("db-ss-header-close")
                    .ghost()
                    .xsmall()
                    .label("×")
                    .on_click({
                        let h = handle.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.close_structure_sync(cx));
                        }
                    }),
            );
        let modal = super::ui_style::modal_card("db-structure-sync-card")
            .w(px(940.))
            .h(px(660.))
            .child(header)
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(16.))
                    .py(px(8.))
                    .gap(px(4.))
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .bg(super::ui_style::sidebar_bg())
                    .children(step_buttons),
            )
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(18.))
                    .py(px(10.))
                    .gap(px(8.))
                    .justify_end()
                    .items_center()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Label::new(format!(
                            "模式：{} · 源/目标表 {} 张 / {} 张 · 已选 {}",
                            "结构同步",
                            st.source_tables.len(),
                            st.target_tables.len(),
                            st.selected_tables.len()
                        ))
                        .text_xs()
                        .text_color(muted),
                    )
                    .child(div().flex_1())
                    .children(footer_buttons),
            );
        Some(super::ui_style::modal_overlay("db-structure-sync-overlay", modal).into_any_element())
    }
}

impl DatabaseView {
    fn render_data_modal(&self, handle: Entity<Self>) -> Option<AnyElement> {
        let st = self.data_sync.as_ref()?;
        let text_col = super::ui_style::text_c();
        let muted = super::ui_style::muted_c();
        let border = super::ui_style::border_c();
        let card_bg = super::ui_style::card_bg();
        let theme_primary = super::ui_style::primary_c();
        let conn_info = |id: &str| -> Option<(String, String, String, i64)> {
            self.connections
                .iter()
                .find(|c| c.id == id)
                .map(|c| (c.name.clone(), c.db_type.clone(), c.host.clone(), c.port))
        };
        let source_conn = conn_info(&st.source_id);
        let target_conn = conn_info(&st.target_id);
        let source_title = source_conn
            .as_ref()
            .map(|c| format!("{} ({})", c.0, db_type_label(&c.1)))
            .unwrap_or_else(|| "请选择源".to_string());
        let target_title = target_conn
            .as_ref()
            .map(|c| format!("{} ({})", c.0, db_type_label(&c.1)))
            .unwrap_or_else(|| "请选择目标".to_string());

        let step_labels = ["连接", "对象选择", "结果", "部署脚本", "执行"];
        let max_step = if st.step == 5 || st.exec_result.is_some() {
            5
        } else if st.result.is_some() {
            4
        } else if !st.source_id.is_empty()
            && !st.target_id.is_empty()
            && !st.source_db.is_empty()
            && !st.target_db.is_empty()
        {
            2
        } else {
            1
        };
        let mut step_buttons: Vec<AnyElement> = vec![];
        for (i, label) in step_labels.iter().enumerate() {
            let step_no = i + 1;
            let h = handle.clone();
            let active = st.step == step_no;
            let done = st.step > step_no;
            step_buttons.push(
                Button::new(ElementId::Name(format!("db-ds-step-{}", step_no).into()))
                    .xsmall()
                    .when(active, |b| b.primary())
                    .when(!active && done, |b| b.secondary())
                    .disabled(step_no > max_step)
                    .label(format!("{}. {}", step_no, label))
                    .on_click(move |_, _, app| {
                        let _ = h.update(app, |v, cx| v.data_goto(step_no, cx));
                    })
                    .into_any_element(),
            );
        }

        // Step 1
        let step1 = h_flex()
            .id("db-ds-step1-content")
            .w_full()
            .gap(px(20.))
            .items_start()
            .child({
                let mut col = v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(8.))
                    .child(Label::new("源").text_sm().text_color(theme_primary))
                    .child(Label::new("连接").text_xs().text_color(muted));
                if let Some(dd) = self.ds_source_conn_dd.as_ref() {
                    col = col.child(dd.element("db-ds-source-conn", 320.));
                }
                col = col.child(Label::new("数据库").text_xs().text_color(muted));
                if let Some(dd) = self.ds_source_db_dd.as_ref() {
                    col = col.child(dd.element("db-ds-source-db", 320.));
                }
                let mut info = v_flex()
                    .gap(px(2.))
                    .p_2()
                    .w_full()
                    .rounded(px(6.))
                    .bg(super::ui_style::surface_alt_c())
                    .border_1()
                    .border_color(border)
                    .child(Label::new("信息").text_xs().text_color(theme_primary));
                if let Some(c) = &source_conn {
                    for (k, v) in [
                        ("数据库类型", db_type_label(&c.1)),
                        ("名称", c.0.clone()),
                        ("主机", if c.2.is_empty() { "--".into() } else { c.2.clone() }),
                        ("端口", if c.3 == 0 { "--".into() } else { c.3.to_string() }),
                        ("数据库", if st.source_db.is_empty() { "--".into() } else { st.source_db.clone() }),
                    ] {
                        info = info.child(
                            h_flex()
                                .gap(px(6.))
                                .child(Label::new(k).text_xs().text_color(muted).w(px(68.)))
                                .child(
                                    div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                        Label::new(v).text_xs().text_color(text_col),
                                    ),
                                ),
                        );
                    }
                } else {
                    info = info.child(Label::new("尚未选择源连接").text_xs().text_color(muted));
                }
                col.child(info)
            })
            .child({
                let mut col = v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(8.))
                    .child(Label::new("目标").text_sm().text_color(theme_primary))
                    .child(Label::new("连接").text_xs().text_color(muted));
                if let Some(dd) = self.ds_target_conn_dd.as_ref() {
                    col = col.child(dd.element("db-ds-target-conn", 320.));
                }
                col = col.child(Label::new("数据库").text_xs().text_color(muted));
                if let Some(dd) = self.ds_target_db_dd.as_ref() {
                    col = col.child(dd.element("db-ds-target-db", 320.));
                }
                let mut info = v_flex()
                    .gap(px(2.))
                    .p_2()
                    .w_full()
                    .rounded(px(6.))
                    .bg(super::ui_style::surface_alt_c())
                    .border_1()
                    .border_color(border)
                    .child(Label::new("信息").text_xs().text_color(theme_primary));
                if let Some(c) = &target_conn {
                    for (k, v) in [
                        ("数据库类型", db_type_label(&c.1)),
                        ("名称", c.0.clone()),
                        ("主机", if c.2.is_empty() { "--".into() } else { c.2.clone() }),
                        ("端口", if c.3 == 0 { "--".into() } else { c.3.to_string() }),
                        ("数据库", if st.target_db.is_empty() { "--".into() } else { st.target_db.clone() }),
                    ] {
                        info = info.child(
                            h_flex()
                                .gap(px(6.))
                                .child(Label::new(k).text_xs().text_color(muted).w(px(68.)))
                                .child(
                                    div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                        Label::new(v).text_xs().text_color(text_col),
                                    ),
                                ),
                        );
                    }
                } else {
                    info = info.child(Label::new("尚未选择目标连接").text_xs().text_color(muted));
                }
                // 同步选项
                let h_tx = handle.clone();
                let h_clear = handle.clone();
                let options = v_flex()
                    .gap(px(6.))
                    .p_2()
                    .w_full()
                    .rounded(px(6.))
                    .bg(super::ui_style::surface_alt_c())
                    .border_1()
                    .border_color(border)
                    .child(Label::new("同步选项").text_xs().text_color(theme_primary))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .items_center()
                            .child(Label::new("同步模式").text_xs().text_color(muted).w(px(68.)))
                            .when_some(self.ds_mode_dd.as_ref(), |row, dd| {
                                row.child(dd.element("db-ds-sync-mode", 210.))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .child(
                                Checkbox::new("db-ds-use-tx")
                                    .checked(st.use_tx)
                                    .on_click(move |_, _, app| {
                                        let _ = h_tx
                                            .update(app, |v, cx| v.data_toggle_use_tx(cx));
                                    }),
                            )
                            .child(
                                Label::new("使用事务（失败自动回滚）")
                                    .text_xs()
                                    .text_color(text_col),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .child(
                                Checkbox::new("db-ds-clear-target")
                                    .checked(st.clear_target)
                                    .on_click(move |_, _, app| {
                                        let _ = h_clear.update(app, |v, cx| {
                                            v.data_toggle_clear_target(cx)
                                        });
                                    }),
                            )
                            .child(
                                Label::new("同步前清空目标表（再写入源行，保证两库行一致）")
                                    .text_xs()
                                    .text_color(text_col),
                            ),
                    );
                col.child(info).child(options)
            });

        // Step 2: 表选择 + 字段映射/清空目标
        let mut step2 = v_flex()
            .id("db-ds-step2-content")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .gap(px(8.));
        {
            let h_all = handle.clone();
            let h_none = handle.clone();
            step2 = step2.child(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .items_center()
                    .child(
                        Label::new("选择要同步数据的表")
                            .text_xs()
                            .text_color(text_col),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("db-ds-select-all")
                            .xsmall()
                            .label("全选")
                            .on_click(move |_, _, app| {
                                let _ = h_all.update(app, |v, cx| {
                                    v.data_select_all_common(true, cx)
                                });
                            }),
                    )
                    .child(
                        Button::new("db-ds-select-none")
                            .xsmall()
                            .label("清空")
                            .on_click(move |_, _, app| {
                                let _ = h_none.update(app, |v, cx| {
                                    v.data_select_all_common(false, cx)
                                });
                            }),
                    ),
            );
        }
        let tgt_lower: HashSet<String> = st
            .target_tables
            .iter()
            .map(|s| s.to_lowercase())
            .collect();
        let src_lower: HashSet<String> = st
            .source_tables
            .iter()
            .map(|s| s.to_lowercase())
            .collect();
        let common: Vec<String> = st
            .source_tables
            .iter()
            .filter(|t| tgt_lower.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        let source_only: Vec<String> = st
            .source_tables
            .iter()
            .filter(|t| !tgt_lower.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        let target_only: Vec<String> = st
            .target_tables
            .iter()
            .filter(|t| !src_lower.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        let mut table_list = v_flex()
            .id("db-ds-table-list")
            .w_full()
            .max_h(px(170.))
            .overflow_y_scroll()
            .border_1()
            .border_color(border)
            .rounded(px(6.))
            .bg(card_bg);
        if common.is_empty() && source_only.is_empty() && target_only.is_empty() {
            table_list = table_list.child(
                div().p_4().child(
                    Label::new("两个数据库没有共有的表，或尚未读取表清单")
                        .text_xs()
                        .text_color(muted),
                ),
            );
        }
        for (i, t) in target_only.iter().enumerate() {
            table_list = table_list.child(
                h_flex()
                    .id(ElementId::Name(format!("db-ds-target-only-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(3.))
                    .gap(px(6.))
                    .child(
                        div().w(px(18.)).into_any_element(),
                    )
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                            Label::new(t.clone()).text_xs().text_color(muted),
                        ),
                    )
                    .child(
                        Label::new("仅目标")
                            .text_xs()
                            .text_color(super::ui_style::color(0x9333ea)),
                    ),
            );
        }
        for (i, t) in source_only.iter().enumerate() {
            table_list = table_list.child(
                h_flex()
                    .id(ElementId::Name(format!("db-ds-source-only-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(3.))
                    .gap(px(6.))
                    .child(div().w(px(18.)).into_any_element())
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                            Label::new(t.clone()).text_xs().text_color(muted),
                        ),
                    )
                    .child(
                        Label::new("仅源")
                            .text_xs()
                            .text_color(super::ui_style::color(0x2563eb)),
                    ),
            );
        }
        for (i, t) in common.iter().enumerate() {
            let h = handle.clone();
            let name = t.clone();
            let checked = st.selected_tables.contains(t);
            table_list = table_list.child(
                h_flex()
                    .id(ElementId::Name(format!("db-ds-common-{}", i).into()))
                    .w_full()
                    .px(px(8.))
                    .py(px(4.))
                    .gap(px(6.))
                    .items_center()
                    .border_b_1()
                    .border_color(super::ui_style::tinted(0x8b99ad, 0.08))
                    .child(
                        Checkbox::new(ElementId::Name(
                            format!("db-ds-table-check-{}", i).into(),
                        ))
                        .checked(checked)
                        .on_click(move |_, _, app| {
                            let name = name.clone();
                            let _ = h.update(app, |v, cx| v.data_toggle_table(name, cx));
                        }),
                    )
                    .child(
                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                            Label::new(t.clone()).text_xs().text_color(text_col),
                        ),
                    )
                    .child(
                        Label::new("共有")
                            .text_xs()
                            .text_color(super::ui_style::color(0x16a34a)),
                    ),
            );
        }
        step2 = step2.child(table_list).child(
            Label::new(format!("已选 {} 张表", st.selected_tables.len()))
                .text_xs()
                .text_color(muted),
        );
        // 字段映射 + 清空目标选项
        let h_clear2 = handle.clone();
        step2 = step2.child(
            h_flex()
                .w_full()
                .gap(px(6.))
                .items_center()
                .p_2()
                .rounded(px(6.))
                .bg(super::ui_style::tinted(0x5fc8f5, 0.05))
                .child(
                    Checkbox::new("db-ds-clear-target-step2")
                        .checked(st.clear_target)
                        .on_click(move |_, _, app| {
                            let _ = h_clear2
                                .update(app, |v, cx| v.data_toggle_clear_target(cx));
                        }),
                )
                .child(
                    Label::new("清空目标选项：同步前先清空目标表，再按字段映射写入源表所有行")
                        .text_xs()
                        .text_color(text_col),
                ),
        );
        let mut mapping_box = v_flex()
            .id("db-ds-mapping-box")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .gap(px(6.));
        if st.selected_tables.is_empty() {
            mapping_box = mapping_box.child(
                Label::new("勾选共有表后可配置字段映射")
                    .text_xs()
                    .text_color(muted),
            );
        }
        for table in &st.selected_tables {
            let target_cols = st
                .table_target_cols
                .get(table)
                .cloned()
                .unwrap_or_default();
            let pks = st.table_pks.get(table).cloned().unwrap_or_default();
            let pks_display = if pks.is_empty() {
                target_cols
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "—".into())
            } else {
                pks.join(", ")
            };
            let mut card_el = v_flex()
                .id(ElementId::Name(format!("db-ds-map-card-{}", table).into()))
                .gap(px(4.))
                .p_2()
                .w_full()
                .rounded(px(6.))
                .bg(card_bg)
                .border_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(
                            Label::new(table.clone())
                                .text_xs()
                                .text_color(text_col),
                        )
                        .child(
                            Label::new(format!("主键/对比字段: {}", pks_display))
                                .text_xs()
                                .text_color(muted),
                        ),
                );
            let mapping = st
                .field_mapping
                .get(table)
                .cloned()
                .unwrap_or_default();
            if target_cols.is_empty() || mapping.is_empty() {
                card_el = card_el.child(
                    Label::new("正在读取源/目标字段…")
                        .text_xs()
                        .text_color(muted),
                );
            } else {
                for (src_col, tgt_col) in &mapping {
                    let dd = self
                        .ds_mapping_dds
                        .get(&(table.clone(), src_col.clone()));
                    let row = h_flex()
                        .id(ElementId::Name(
                            format!("db-ds-map-row-{}-{}", table, src_col).into(),
                        ))
                        .w_full()
                        .gap(px(8.))
                        .items_center()
                        .child(
                            div().w(px(160.)).overflow_hidden().child(
                                Label::new(src_col.clone())
                                    .text_xs()
                                    .text_color(text_col),
                            ),
                        )
                        .child(Label::new("→").text_xs().text_color(muted))
                        .child(if let Some(dd) = dd {
                            div().w(px(200.)).child(dd.element(
                                ElementId::Name(
                                    format!("db-ds-map-dd-{}-{}", table, src_col).into(),
                                ),
                                200.,
                            ))
                        } else {
                            div().w(px(200.)).child(
                                Label::new(if tgt_col.is_empty() {
                                    "（不映射）"
                                } else {
                                    tgt_col
                                })
                                .text_xs()
                                .text_color(muted),
                            )
                        });
                    card_el = card_el.child(row);
                }
            }
            mapping_box = mapping_box.child(card_el);
        }
        step2 = step2.child(mapping_box);

        // Selecting diffs
        let allowed_diff = |d: &serde_json::Value| -> bool {
            let t = d.get("diffType").and_then(|v| v.as_str()).unwrap_or("");
            match st.sync_mode {
                1 => t == "insert",
                2 => t == "update",
                _ => matches!(t, "insert" | "update" | "delete"),
            }
        };
        let selected_diffs: Vec<&serde_json::Value> = st
            .diffs
            .iter()
            .enumerate()
            .filter(|(i, d)| !st.deselected_diffs.contains(i) && allowed_diff(d))
            .map(|(_, d)| d)
            .collect();
        let preview_sqls: Vec<String> = selected_diffs
            .iter()
            .map(|d| data_diff_preview_sql(d))
            .collect();

        // Step 3
        let mut step3 = v_flex()
            .id("db-ds-step3-content")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .gap(px(6.));
        if st.busy {
            step3 = step3.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(
                        Label::new("正在比较表数据...")
                            .text_sm()
                            .text_color(text_col)
                            .id("db-ds-comparing"),
                    ),
            );
        } else {
            let total_ins = st
                .result
                .as_ref()
                .and_then(|r| r.get("totalInserts"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let total_upd = st
                .result
                .as_ref()
                .and_then(|r| r.get("totalUpdates"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let total_del = st
                .result
                .as_ref()
                .and_then(|r| r.get("totalDeletes"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            step3 = step3.child(
                h_flex()
                    .w_full()
                    .gap(px(10.))
                    .items_center()
                    .px(px(8.))
                    .py(px(4.))
                    .bg(super::ui_style::surface_alt_c())
                    .rounded(px(4.))
                    .child(Label::new(format!("新增 {}", total_ins)).text_xs().text_color(super::ui_style::color(0x16a34a)))
                    .child(Label::new(format!("更新 {}", total_upd)).text_xs().text_color(super::ui_style::color(0x2563eb)))
                    .child(Label::new(format!("删除 {}", total_del)).text_xs().text_color(super::ui_style::color(0xdc2626)))
                    .child(div().flex_1())
                    .child(Label::new(format!("已选择 {} 项", selected_diffs.len())).text_xs().text_color(muted)),
            );
            step3 = step3.child(
                h_flex()
                    .w_full()
                    .px(px(8.))
                    .py(px(2.))
                    .gap(px(8.))
                    .child(Label::new("主键 / 行标识").text_xs().text_color(muted).w(px(160.)))
                    .child(Label::new("操作").text_xs().text_color(muted).w(px(60.)))
                    .child(Label::new("差异内容").text_xs().text_color(muted).flex_1()),
            );
            let mut diff_rows: Vec<AnyElement> = vec![];
            if st.diffs.is_empty() {
                diff_rows.push(
                    div().py(px(18.)).w_full().flex().justify_center().child(
                        Label::new("所选表数据完全一致，无需同步")
                            .text_xs()
                            .text_color(muted)
                            .id("db-ds-no-diff"),
                    ).into_any_element(),
                );
            }
            for (idx, d) in st.diffs.iter().enumerate() {
                let t = d.get("diffType").and_then(|v| v.as_str()).unwrap_or("");
                let allowed = allowed_diff(d);
                let selected = !st.deselected_diffs.contains(&idx) && allowed;
                let table = d.get("tableName").and_then(|v| v.as_str()).unwrap_or("");
                let key_label = data_diff_key_label(d);
                let summary = data_diff_summary(d);
                let action_label = match t {
                    "insert" => "新增",
                    "update" => "更新",
                    "delete" => "删除",
                    _ => "—",
                };
                let row_handle = handle.clone();
                diff_rows.push(
                    h_flex()
                        .id(ElementId::Name(format!("db-ds-diff-{}", idx).into()))
                        .w_full()
                        .px(px(8.))
                        .py(px(3.))
                        .gap(px(8.))
                        .items_center()
                        .border_b_1()
                        .border_color(super::ui_style::tinted(0x8b99ad, 0.06))
                        .child(if allowed {
                            Checkbox::new(ElementId::Name(
                                format!("db-ds-diff-check-{}", idx).into(),
                            ))
                            .checked(selected)
                            .on_click(move |_, _, app| {
                                let _ = row_handle.update(app, |v, cx| {
                                    v.data_toggle_diff(idx, cx)
                                });
                            })
                            .into_any_element()
                        } else {
                            div().w(px(18.)).into_any_element()
                        })
                        .child(
                            div().w(px(160.)).overflow_hidden().child(
                                Label::new(format!("{} · {}", table, key_label))
                                    .text_xs()
                                    .text_color(text_col),
                            ),
                        )
                        .child(
                            div().w(px(60.)).child(
                                Label::new(action_label)
                                    .text_xs()
                                    .text_color(match t {
                                        "insert" => super::ui_style::color(0x16a34a),
                                        "update" => super::ui_style::color(0x2563eb),
                                        "delete" => super::ui_style::color(0xdc2626),
                                        _ => muted,
                                    }),
                            ),
                        )
                        .child(
                            div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                Label::new(summary).text_xs().text_color(muted),
                            ),
                        )
                        .into_any_element(),
                );
            }
            let diff_scroll = div()
                .id("db-ds-diff-list")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .border_1()
                .border_color(border)
                .rounded(px(6.))
                .bg(card_bg)
                .children(diff_rows);
            step3 = step3.child(diff_scroll);
            let summary_text = format!(
                "差异汇总：新增 {} / 更新 {} / 删除 {}（已选择 {} 项{}）",
                total_ins,
                total_upd,
                total_del,
                selected_diffs.len(),
                if st.clear_target {
                    " · 同步前清空目标表"
                } else {
                    ""
                }
            );
            let preview_text = if st.bottom_tab == 0 {
                summary_text
            } else if preview_sqls.is_empty() {
                "-- 没有需要执行的语句".to_string()
            } else {
                preview_sqls.join("\n")
            };
            let sum_handle = handle.clone();
            let dep_handle = handle.clone();
            step3 = step3.child(
                v_flex()
                    .w_full()
                    .h(px(140.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        h_flex()
                            .px(px(8.))
                            .py(px(3.))
                            .gap(px(6.))
                            .border_b_1()
                            .border_color(border)
                            .child(
                                Button::new("db-ds-preview-summary")
                                    .xsmall()
                                    .when(st.bottom_tab == 0, |b| b.primary())
                                    .label("差异汇总")
                                    .on_click(move |_, _, app| {
                                        let _ = sum_handle.update(app, |v, cx| {
                                            if let Some(s) = v.data_sync.as_mut() {
                                                s.bottom_tab = 0;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                Button::new("db-ds-preview-deploy")
                                    .xsmall()
                                    .when(st.bottom_tab == 1, |b| b.primary())
                                    .label("部署脚本")
                                    .on_click(move |_, _, app| {
                                        let _ = dep_handle.update(app, |v, cx| {
                                            if let Some(s) = v.data_sync.as_mut() {
                                                s.bottom_tab = 1;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("db-ds-preview-code")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .p_2()
                            .child(
                                Label::new(preview_text)
                                    .text_xs()
                                    .text_color(text_col)
                                    .id("db-ds-preview-text"),
                            ),
                    ),
            );
        }

        // Step 4 deploy script
        let step4 = {
            let script = if preview_sqls.is_empty() {
                "-- 没有需要执行的语句".to_string()
            } else {
                preview_sqls.join("\n")
            };
            v_flex()
                .id("db-ds-step4-content")
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .gap(px(6.))
                .child(
                    Label::new(format!(
                        "部署脚本（{} 条语句{}）",
                        preview_sqls.len(),
                        if st.use_tx { "，含事务包裹" } else { "" }
                    ))
                    .text_xs()
                    .text_color(text_col),
                )
                .child(
                    div()
                        .id("db-ds-deploy-script")
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(border)
                        .bg(super::ui_style::surface_alt_c())
                        .child(
                            Label::new(script)
                                .text_xs()
                                .text_color(text_col)
                                .id("db-ds-deploy-text"),
                        ),
                )
        };

        // Step 5 result
        let step5 = {
            let mut box_ = v_flex()
                .id("db-ds-step5-content")
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .items_center()
                .justify_center()
                .gap(px(8.));
            if st.busy {
                box_ = box_.child(
                    Label::new("正在同步数据...")
                        .text_sm()
                        .text_color(text_col)
                        .id("db-ds-executing"),
                );
            } else if let Some(res) = &st.exec_result {
                let ok = res
                    .get("success")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                box_ = box_
                    .child(
                        Label::new(if ok { "同步完成" } else { "同步失败" })
                            .text_lg()
                            .text_color(if ok {
                                super::ui_style::color(0x16a34a)
                            } else {
                                super::ui_style::error_c()
                            })
                            .id("db-ds-exec-title"),
                    )
                    .child(
                        h_flex()
                            .gap(px(12.))
                            .child(Label::new(format!("新增 {}", res.get("inserted").and_then(|v| v.as_u64()).unwrap_or(0))).text_xs().text_color(super::ui_style::color(0x16a34a)))
                            .child(Label::new(format!("更新 {}", res.get("updated").and_then(|v| v.as_u64()).unwrap_or(0))).text_xs().text_color(super::ui_style::color(0x2563eb)))
                            .child(Label::new(format!("删除 {}", res.get("deleted").and_then(|v| v.as_u64()).unwrap_or(0))).text_xs().text_color(super::ui_style::color(0xdc2626)))
                            .when(st.clear_target, |row| row.child(Label::new("已完成清空目标表").text_xs().text_color(muted))),
                    );
                if let Some(errs) = res.get("errors").and_then(|v| v.as_array())
                    && !errs.is_empty()
                {
                    let text = errs
                        .iter()
                        .filter_map(|e| e.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    box_ = box_.child(
                        div()
                            .id("db-ds-exec-errors")
                            .w_full()
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .p_2()
                            .rounded(px(6.))
                            .bg(super::ui_style::tinted(0xdc2626, 0.08))
                            .child(
                                Label::new(text)
                                    .text_xs()
                                    .text_color(super::ui_style::error_c()),
                            ),
                    );
                }
            } else {
                box_ = box_.child(Label::new("尚未执行").text_xs().text_color(muted));
            }
            box_
        };

        let body = v_flex()
            .id("db-ds-body")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .px(px(18.))
            .py(px(12.))
            .gap(px(8.))
            .overflow_hidden()
            .when(!st.error.is_empty(), |b| {
                b.child(
                    Label::new(st.error.clone())
                        .text_xs()
                        .text_color(super::ui_style::error_c())
                        .id("db-ds-error"),
                )
            })
            .child(match st.step {
                1 => div().id("db-ds-step1-wrap").flex_1().min_h(px(0.)).overflow_y_scroll().child(step1).into_any_element(),
                2 => div().id("db-ds-step2-wrap").flex_1().min_h(px(0.)).overflow_hidden().child(step2).into_any_element(),
                3 => step3.into_any_element(),
                4 => step4.into_any_element(),
                _ => step5.into_any_element(),
            });

        let mut footer_buttons: Vec<AnyElement> = vec![];
        let h_close = handle.clone();
        footer_buttons.push(
            Button::new("db-ds-close")
                .ghost()
                .xsmall()
                .label("关闭")
                .on_click(move |_, _, app| {
                    let _ = h_close.update(app, |v, cx| v.close_data_sync(cx));
                })
                .into_any_element(),
        );
        match st.step {
            1 => {
                let h = handle.clone();
                let can = !st.source_id.is_empty()
                    && !st.target_id.is_empty()
                    && !st.source_db.is_empty()
                    && !st.target_db.is_empty()
                    && !st.busy;
                footer_buttons.push(
                    Button::new("db-ds-compare-1")
                        .primary()
                        .xsmall()
                        .disabled(!can)
                        .label("比较")
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.data_goto(2, cx));
                        })
                        .into_any_element(),
                );
            }
            2 => {
                let h_back = handle.clone();
                let h_cmp = handle.clone();
                let can = !st.selected_tables.is_empty()
                    && !st.busy
                    && st
                        .selected_tables
                        .iter()
                        .all(|t| st.table_target_cols.contains_key(t));
                footer_buttons.push(
                    Button::new("db-ds-back-2")
                        .xsmall()
                        .label("上一步")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.data_goto(1, cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ds-compare-2")
                        .primary()
                        .xsmall()
                        .disabled(!can)
                        .label(if st.busy { "正在比较..." } else { "比较" })
                        .on_click(move |_, _, app| {
                            let _ = h_cmp.update(app, |v, cx| v.data_compare(cx));
                        })
                        .into_any_element(),
                );
            }
            3 => {
                let h_back = handle.clone();
                let h_cmp = handle.clone();
                let h_next = handle.clone();
                footer_buttons.push(
                    Button::new("db-ds-back-3")
                        .xsmall()
                        .label("上一步")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.data_goto(2, cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ds-recompare-3")
                        .xsmall()
                        .disabled(st.busy)
                        .label("重新比较")
                        .on_click(move |_, _, app| {
                            let _ = h_cmp.update(app, |v, cx| v.data_compare(cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ds-next-3")
                        .primary()
                        .xsmall()
                        .disabled(selected_diffs.is_empty() || st.busy)
                        .label("下一步")
                        .on_click(move |_, _, app| {
                            let _ = h_next.update(app, |v, cx| v.data_goto(4, cx));
                        })
                        .into_any_element(),
                );
            }
            4 => {
                let h_back = handle.clone();
                let h_cmp = handle.clone();
                let h_exec = handle.clone();
                footer_buttons.push(
                    Button::new("db-ds-back-4")
                        .xsmall()
                        .label("上一步")
                        .on_click(move |_, _, app| {
                            let _ = h_back.update(app, |v, cx| v.data_goto(3, cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ds-recompare-4")
                        .xsmall()
                        .disabled(st.busy)
                        .label("重新比较")
                        .on_click(move |_, _, app| {
                            let _ = h_cmp.update(app, |v, cx| v.data_compare(cx));
                        })
                        .into_any_element(),
                );
                footer_buttons.push(
                    Button::new("db-ds-execute")
                        .primary()
                        .xsmall()
                        .disabled(selected_diffs.is_empty() || st.busy)
                        .label(if st.busy { "执行中..." } else { "开始" })
                        .on_click(move |_, _, app| {
                            let _ = h_exec.update(app, |v, cx| v.data_execute(cx));
                        })
                        .into_any_element(),
                );
            }
            _ => {
                let h = handle.clone();
                footer_buttons.push(
                    Button::new("db-ds-done")
                        .primary()
                        .xsmall()
                        .label("完成")
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.close_data_sync(cx));
                        })
                        .into_any_element(),
                );
            }
        }
        let mode_label = match st.sync_mode {
            1 => "仅新增",
            2 => "仅更新",
            _ => "完整（新增 + 更新 + 删除）",
        };
        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(20.))
            .py(px(12.))
            .gap(px(10.))
            .items_center()
            .border_b_1()
            .border_color(border)
            .bg(card_bg)
            .child(db_icon("package", 16.))
            .child(
                Label::new("数据同步")
                    .text_lg()
                    .text_color(text_col)
                    .id("db-data-sync-title"),
            )
            .child(
                Label::new(format!("{}  →  {}", source_title, target_title))
                    .text_xs()
                    .text_color(muted),
            )
            .child(div().flex_1())
            .child(
                Button::new("db-ds-header-close")
                    .ghost()
                    .xsmall()
                    .label("×")
                    .on_click({
                        let h = handle.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.close_data_sync(cx));
                        }
                    }),
            );
        let modal = super::ui_style::modal_card("db-data-sync-card")
            .w(px(940.))
            .h(px(660.))
            .child(header)
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(16.))
                    .py(px(8.))
                    .gap(px(4.))
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .bg(super::ui_style::sidebar_bg())
                    .children(step_buttons),
            )
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(18.))
                    .py(px(10.))
                    .gap(px(8.))
                    .justify_end()
                    .items_center()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Label::new(format!(
                            "模式：{} · {} · 源/目标表 {} 张 / {} 张 · 已选 {} 张",
                            mode_label,
                            if st.use_tx { "事务" } else { "无事务" },
                            st.source_tables.len(),
                            st.target_tables.len(),
                            st.selected_tables.len()
                        ))
                        .text_xs()
                        .text_color(muted),
                    )
                    .child(div().flex_1())
                    .children(footer_buttons),
            );
        Some(super::ui_style::modal_overlay("db-data-sync-overlay", modal).into_any_element())
    }

    fn render_backup_modal(&self, handle: Entity<Self>) -> Option<AnyElement> {
        let st = self.backup.as_ref()?;
        let text_col = super::ui_style::text_c();
        let muted = super::ui_style::muted_c();
        let border = super::ui_style::border_c();
        let card_bg = super::ui_style::card_bg();
        let theme_primary = super::ui_style::primary_c();
        let selected_count = st.objects.iter().filter(|o| o.selected).count();
        let can_create = !st.conn_id.is_empty() && selected_count > 0 && !st.creating && !st.loading;
        let h_create = handle.clone();
        let h_refresh = handle.clone();
        let h_all = handle.clone();
        let h_none = handle.clone();
        let top = h_flex()
            .w_full()
            .flex_shrink_0()
            .gap(px(12.))
            .items_end()
            .child(
                v_flex()
                    .gap(px(4.))
                    .w(px(260.))
                    .child(Label::new("连接").text_xs().text_color(muted))
                    .when_some(self.bk_conn_dd.as_ref(), |col, dd| {
                        col.child(dd.element("db-bk-conn", 260.))
                    })
                    .when(self.bk_conn_dd.is_none(), |col| {
                        col.child(Label::new("暂无可用连接").text_xs().text_color(muted))
                    }),
            )
            .child(
                v_flex()
                    .gap(px(4.))
                    .w(px(260.))
                    .child(Label::new("数据库").text_xs().text_color(muted))
                    .when_some(self.bk_db_dd.as_ref(), |col, dd| {
                        col.child(dd.element("db-bk-db", 260.))
                    })
                    .when(self.bk_db_dd.is_none(), |col| {
                        col.child(
                            Label::new(if st.db_label.is_empty() {
                                "选择连接后加载".to_string()
                            } else {
                                st.db_label.clone()
                            })
                            .text_xs()
                            .text_color(muted),
                        )
                    }),
            )
            .child(div().flex_1())
            .child(
                v_flex()
                    .gap(px(4.))
                    .items_center()
                    .child(
                        Button::new("db-bk-create")
                            .primary()
                            .xsmall()
                            .disabled(!can_create)
                            .label(if st.creating { "备份中..." } else { "新建备份" })
                            .on_click(move |_, _, app| {
                                let _ = h_create.update(app, |v, cx| v.backup_create(cx));
                            }),
                    )
                    .child(
                        Label::new(format!("已选 {} 项", selected_count))
                            .text_xs()
                            .text_color(muted),
                    ),
            );

        let mut objects_box = v_flex()
            .id("db-bk-objects")
            .flex_1()
            .min_h(px(0.))
            .gap(px(4.));
        let table_objs: Vec<(usize, &BackupObjectItem)> = st
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.kind == "table")
            .collect();
        let view_objs: Vec<(usize, &BackupObjectItem)> = st
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.kind == "view")
            .collect();
        if st.objects.is_empty() {
            objects_box = objects_box.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Label::new(if st.conn_id.is_empty() {
                            "请选择 SQLite 连接以读取表与视图"
                        } else {
                            "该数据库下没有表或视图"
                        })
                        .text_xs()
                        .text_color(muted)
                        .id("db-bk-objects-empty"),
                    ),
            );
        } else {
            objects_box = objects_box.child(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .items_center()
                    .px(px(4.))
                    .py(px(3.))
                    .child(
                        Label::new("选择要备份的对象")
                            .text_xs()
                            .text_color(text_col),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("db-bk-select-all")
                            .xsmall()
                            .label("全选")
                            .on_click(move |_, _, app| {
                                let _ = h_all.update(app, |v, cx| v.backup_select_all(true, cx));
                            }),
                    )
                    .child(
                        Button::new("db-bk-select-none")
                            .xsmall()
                            .label("清空")
                            .on_click(move |_, _, app| {
                                let _ = h_none.update(app, |v, cx| v.backup_select_all(false, cx));
                            }),
                    ),
            );
            let mut scroll = v_flex()
                .id("db-bk-obj-list")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .border_1()
                .border_color(border)
                .rounded(px(6.))
                .bg(card_bg);
            if !table_objs.is_empty() {
                scroll = scroll.child(
                    div()
                        .w_full()
                        .px(px(8.))
                        .py(px(4.))
                        .bg(super::ui_style::surface_alt_c())
                        .child(
                            Label::new(format!("表 ({})", table_objs.len()))
                                .text_xs()
                                .text_color(muted),
                        ),
                );
                for (idx, obj) in table_objs {
                    let h_toggle = handle.clone();
                    let h_data = handle.clone();
                    let name = obj.name.clone();
                    let name2 = obj.name.clone();
                    scroll = scroll.child(
                        h_flex()
                            .id(ElementId::Name(format!("db-bk-table-{}", idx).into()))
                            .w_full()
                            .px(px(8.))
                            .py(px(4.))
                            .gap(px(6.))
                            .items_center()
                            .border_b_1()
                            .border_color(super::ui_style::tinted(0x8b99ad, 0.08))
                            .when(obj.selected, |r| {
                                r.bg(super::ui_style::tinted(0x5fc8f5, 0.05))
                            })
                            .child(
                                Checkbox::new(ElementId::Name(
                                    format!("db-bk-check-{}", idx).into(),
                                ))
                                .checked(obj.selected)
                                .on_click(move |_, _, app| {
                                    let name = name.clone();
                                    let _ = h_toggle
                                        .update(app, |v, cx| v.backup_toggle_object(name, cx));
                                }),
                            )
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                    Label::new(obj.name.clone())
                                        .text_xs()
                                        .text_color(text_col),
                                ),
                            )
                            .when(obj.selected, |r| {
                                r.child(
                                    h_flex()
                                        .gap(px(4.))
                                        .items_center()
                                        .child(
                                            Checkbox::new(ElementId::Name(
                                                format!("db-bk-data-{}", idx).into(),
                                            ))
                                            .checked(obj.include_data)
                                            .on_click(move |_, _, app| {
                                                let name2 = name2.clone();
                                                let _ = h_data.update(app, |v, cx| {
                                                    v.backup_toggle_data(name2, cx)
                                                });
                                            }),
                                        )
                                        .child(
                                            Label::new("含数据")
                                                .text_xs()
                                                .text_color(muted),
                                        ),
                                )
                            }),
                    );
                }
            }
            if !view_objs.is_empty() {
                scroll = scroll.child(
                    div()
                        .w_full()
                        .px(px(8.))
                        .py(px(4.))
                        .bg(super::ui_style::surface_alt_c())
                        .child(
                            Label::new(format!("视图 ({})", view_objs.len()))
                                .text_xs()
                                .text_color(muted),
                        ),
                );
                for (idx, obj) in view_objs {
                    let h_toggle = handle.clone();
                    let name = obj.name.clone();
                    scroll = scroll.child(
                        h_flex()
                            .id(ElementId::Name(format!("db-bk-view-{}", idx).into()))
                            .w_full()
                            .px(px(8.))
                            .py(px(4.))
                            .gap(px(6.))
                            .items_center()
                            .border_b_1()
                            .border_color(super::ui_style::tinted(0x8b99ad, 0.08))
                            .child(
                                Checkbox::new(ElementId::Name(
                                    format!("db-bk-vcheck-{}", idx).into(),
                                ))
                                .checked(obj.selected)
                                .on_click(move |_, _, app| {
                                    let name = name.clone();
                                    let _ = h_toggle
                                        .update(app, |v, cx| v.backup_toggle_object(name, cx));
                                }),
                            )
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                    Label::new(obj.name.clone())
                                        .text_xs()
                                        .text_color(text_col),
                                ),
                            ),
                    );
                }
            }
            objects_box = objects_box.child(scroll);
        }

        // History
        let mut history = v_flex()
            .id("db-bk-history")
            .w(px(360.))
            .flex_shrink_0()
            .h_full()
            .min_h(px(0.))
            .gap(px(6.))
            .pl(px(12.))
            .border_l_1()
            .border_color(border);
        let refresh_handle = h_refresh.clone();
        history = history.child(
            h_flex()
                .w_full()
                .gap(px(6.))
                .items_center()
                .child(
                    Label::new(format!("备份历史（{}）", st.backups.len()))
                        .text_xs()
                        .text_color(text_col),
                )
                .child(div().flex_1())
                .child(
                    Button::new("db-bk-history-refresh")
                        .ghost()
                        .xsmall()
                        .label("刷新")
                        .on_click(move |_, _, app| {
                            let _ = refresh_handle.update(app, |v, cx| v.backup_load_history(cx));
                        }),
                ),
        );
        let mut hlist = v_flex()
            .id("db-bk-history-list")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .gap(px(4.));
        if st.backups.is_empty() {
            hlist = hlist.child(
                Label::new("暂无备份")
                    .text_xs()
                    .text_color(muted)
                    .id("db-bk-history-empty"),
            );
        }
        for (i, b) in st.backups.iter().enumerate() {
            let file = b.get("file").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = b.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let db_name = b
                .get("databaseName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let conn_name = b
                .get("connectionName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let size = b.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let size_text = if size < 1024 {
                format!("{} B", size)
            } else if size < 1024 * 1024 {
                format!("{:.1} KB", size as f64 / 1024.0)
            } else {
                format!("{:.1} MB", size as f64 / (1024.0 * 1024.0))
            };
            let objects_count = b
                .get("objects")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            let backup_time = b
                .get("backupTime")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let verified = b.get("verified").and_then(|v| v.as_bool()).unwrap_or(false);
            let h_v = handle.clone();
            let h_d = handle.clone();
            let file_v = file.clone();
            let file_d = file.clone();
            hlist = hlist.child(
                v_flex()
                    .id(ElementId::Name(format!("db-bk-history-row-{}", i).into()))
                    .w_full()
                    .gap(px(2.))
                    .p_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(super::ui_style::tinted(0x8b99ad, 0.12))
                    .bg(card_bg)
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .child(
                                Label::new(format!("{} · {}", db_name, conn_name))
                                    .text_xs()
                                    .text_color(text_col),
                            )
                            .child(div().flex_1())
                            .when(verified, |r| {
                                r.child(
                                    Label::new("✓ 可读")
                                        .text_xs()
                                        .text_color(super::ui_style::color(0x16a34a)),
                                )
                            }),
                    )
                    .child(
                        div().overflow_hidden().child(
                            Label::new(name).text_xs().text_color(muted),
                        ),
                    )
                    .child(
                        Label::new(format!(
                            "{} · {} 项 · {}",
                            size_text, objects_count, backup_time
                        ))
                        .text_xs()
                        .text_color(muted),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .child(
                                Button::new(ElementId::Name(
                                    format!("db-bk-verify-{}", i).into(),
                                ))
                                .xsmall()
                                .label("校验可读")
                                .on_click(move |_, _, app| {
                                    let file = file_v.clone();
                                    let _ = h_v.update(app, |v, cx| {
                                        v.backup_verify_file(file, cx)
                                    });
                                }),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("db-bk-delete-{}", i).into(),
                                ))
                                .ghost()
                                .xsmall()
                                .label("删除")
                                .on_click(move |_, _, app| {
                                    let file = file_d.clone();
                                    let _ = h_d.update(app, |v, cx| {
                                        v.backup_delete_file(file, cx)
                                    });
                                }),
                            ),
                    ),
            );
        }
        history = history.child(hlist);

        let body = v_flex()
            .id("db-backup-body")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .px(px(18.))
            .py(px(12.))
            .gap(px(8.))
            .overflow_hidden()
            .child(top)
            .when(!st.error.is_empty(), |b| {
                b.child(
                    Label::new(st.error.clone())
                        .text_xs()
                        .text_color(super::ui_style::error_c())
                        .id("db-bk-error"),
                )
            })
            .when(!st.message.is_empty(), |b| {
                b.child(
                    Label::new(st.message.clone())
                        .text_xs()
                        .text_color(super::ui_style::color(0x16a34a))
                        .id("db-bk-message"),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h(px(0.))
                    .gap(px(12.))
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .min_h(px(0.))
                            .gap(px(6.))
                            .child(objects_box),
                    )
                    .child(history),
            );

        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(20.))
            .py(px(12.))
            .gap(px(10.))
            .items_center()
            .border_b_1()
            .border_color(border)
            .bg(card_bg)
            .child(db_icon("archive", 16.))
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        Label::new("数据库备份")
                            .text_lg()
                            .text_color(text_col)
                            .id("db-backup-title"),
                    )
                    .child(
                        Label::new("备份和还原数据库结构和数据（.nb3 格式）")
                            .text_xs()
                            .text_color(muted),
                    ),
            )
            .child(div().flex_1())
            .child(
                Button::new("db-bk-header-close")
                    .ghost()
                    .xsmall()
                    .label("×")
                    .on_click({
                        let h = handle.clone();
                        move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.close_backup(cx));
                        }
                    }),
            );
        let modal = super::ui_style::modal_card("db-backup-card")
            .w(px(940.))
            .h(px(600.))
            .child(header)
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(18.))
                    .py(px(10.))
                    .gap(px(8.))
                    .justify_end()
                    .items_center()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Label::new(format!(
                            "备份目录：{}{}",
                            self.backup_out_dir(),
                            if st.last_created.is_some() { " · 已校验可读" } else { "" }
                        ))
                        .text_xs()
                        .text_color(muted),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("db-bk-close")
                            .xsmall()
                            .label("完成")
                            .on_click({
                                let h = handle.clone();
                                move |_, _, app| {
                                    let _ = h.update(app, |v, cx| v.close_backup(cx));
                                }
                            }),
                    ),
            );
        Some(super::ui_style::modal_overlay("db-backup-overlay", modal).into_any_element())
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_conn_inputs(window, cx);
        self.ensure_structure_dropdowns(window, cx);
        self.ensure_data_dropdowns(window, cx);
        self.ensure_backup_dropdowns(window, cx);
        self.flush_pending_tabs(window, cx);
        if !self.pending_input_sets.is_empty() {
            let items = std::mem::take(&mut self.pending_input_sets);
            for (input, value) in items {
                input.update(cx, |s, cx| s.set_value(value.clone(), window, cx));
            }
        }
        if let Some((table, is_view)) = self.pending_table_open.take() {
            self.create_table_tab_now(&table, is_view, window, cx);
        }
        if let Some((uid, row, col)) = self.pending_cell_editor.take() {
            self.create_cell_editor_now(uid, row, col, window, cx);
        }
        if let Some(uid) = self.pending_insert_row.take() {
            self.create_insert_row_now(uid, window, cx);
        }
        self.ensure_table_dropdowns(window, cx);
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
        let active_kind = self.tabs[active_tab].kind.clone();
        let active_struct_table = match &active_kind {
            TabKind::TableStructure { table, .. } => Some(table.clone()),
            TabKind::Query => None,
        };
        let struct_columns_tab = self.tabs[active_tab].struct_columns.clone();
        let struct_indexes_tab = self.tabs[active_tab].struct_indexes.clone();
        let struct_create_sql_tab = self.tabs[active_tab].struct_create_sql.clone();
        let struct_create_hint_tab = self.tabs[active_tab].struct_create_hint.clone();
        let struct_loading_tab = self.tabs[active_tab].struct_loading;
        let struct_error_tab = self.tabs[active_tab].struct_error.clone();
        let struct_subtab_tab = self.tabs[active_tab].struct_subtab;
        let tree_kind = self.tree_kind.clone();
        let tree_dbs = self.tree_dbs.clone();
        let tree_tables_by_scope = self.tree_tables_by_scope.clone();
        let tree_views_by_scope = self.tree_views_by_scope.clone();
        let tree_table_columns = self.tree_table_columns.clone();
        let tree_table_indexes = self.tree_table_indexes.clone();
        let tree_expanded = self.tree_expanded.clone();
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
                        1 => v.open_structure_sync(cx),
                        2 => v.open_data_sync(cx),
                        3 => v.open_backup(cx),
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
        let qmatch = |s: &str| query.is_empty() || s.to_lowercase().contains(&query);
        let active_tables: Vec<String> = self
            .tables
            .iter()
            .filter(|t| {
                qmatch(t)
                    || self
                        .tree_columns
                        .get(*t)
                        .is_some_and(|cols| cols.iter().any(|c| qmatch(&c.name)))
            })
            .cloned()
            .collect();
        let active_views: Vec<String> = self
            .views
            .iter()
            .filter(|v| qmatch(v))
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
                        && (active_tables
                            .iter()
                            .any(|t| t.to_lowercase().contains(&query))
                            || active_views
                                .iter()
                                .any(|v| v.to_lowercase().contains(&query))
                            || self
                                .tree_columns
                                .values()
                                .flatten()
                                .any(|col| col.name.to_lowercase().contains(&query))))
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
                    .child(Label::new("无匹配连接 / 对象").text_xs().text_color(muted))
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
                    match conn.db_type.as_str() {
                        "redis" => {
                            children = children.child(
                                div()
                                    .id("db-redis-boundary")
                                    .px(px(6.))
                                    .py(px(4.))
                                    .child(
                                        Label::new("Redis 键树/管理器由原版 SuperTool 承接（Lite 仅做连接与边界提示，不伪造外部 Redis 数据）")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            );
                        }
                        "elasticsearch" => {
                            children = children.child(
                                div()
                                    .id("db-es-boundary")
                                    .px(px(6.))
                                    .py(px(4.))
                                    .child(
                                        Label::new("Elasticsearch 索引树/管理器由原版 SuperTool 承接（Lite 不伪造 ES 索引数据）")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            );
                        }
                        _ => {
                            if tree_dbs.is_empty() {
                                children = children.child(
                                    div().px(px(6.)).py(px(2.)).child(
                                        Label::new("无数据库/schema（core 未返回或连接未就绪）")
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                                );
                            }
                            for (di, db_name) in tree_dbs.iter().enumerate() {
                                let scope = db_name.clone();
                                let db_open = tree_expanded.contains(&format!("db|{}", scope));
                                let db_handle = this.clone();
                                let db_scope = scope.clone();
                                let db_row = h_flex()
                                    .id(ElementId::Name(format!("db-tree-db-{}", di).into()))
                                    .h(px(24.))
                                    .w_full()
                                    .items_center()
                                    .gap(px(5.))
                                    .px(px(5.))
                                    .rounded(px(4.))
                                    .hover(|s| s.bg(super::ui_style::tinted(0x5fc8f5, 0.07)))
                                    .on_click(move |_, _, app| {
                                        let scope = db_scope.clone();
                                        let _ = db_handle
                                            .update(app, |v, cx| v.toggle_tree_db(scope, cx));
                                    })
                                    .child(
                                        Label::new(if db_open { "▾" } else { "▸" })
                                            .text_xs()
                                            .text_color(muted),
                                    )
                                    .child(db_icon(
                                        if conn.db_type == "sqlite" { "file-text" } else { "database" },
                                        12.,
                                    ))
                                    .child(
                                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                            Label::new(scope.clone())
                                                .text_xs()
                                                .text_color(text_col),
                                        ),
                                    );
                                children = children.child(db_row);
                                if db_open {
                                    let all_tables = tree_tables_by_scope
                                        .get(&scope)
                                        .cloned()
                                        .unwrap_or_default();
                                    let all_views = tree_views_by_scope
                                        .get(&scope)
                                        .cloned()
                                        .unwrap_or_default();
                                    let tables: Vec<String> = all_tables
                                        .iter()
                                        .filter(|t| {
                                            query.is_empty()
                                                || t.to_lowercase().contains(&query)
                                        })
                                        .cloned()
                                        .collect();
                                    let views: Vec<String> = all_views
                                        .iter()
                                        .filter(|t| {
                                            query.is_empty()
                                                || t.to_lowercase().contains(&query)
                                        })
                                        .cloned()
                                        .collect();
                                    // 表文件夹
                                    let tables_open = tree_expanded
                                        .contains(&format!("tables|{}", scope));
                                    let tf_handle = this.clone();
                                    let tf_scope = scope.clone();
                                    let tables_row = h_flex()
                                        .id(ElementId::Name(
                                            format!("db-tree-tables-folder-{}", di).into(),
                                        ))
                                        .h(px(24.))
                                        .w_full()
                                        .items_center()
                                        .gap(px(5.))
                                        .px(px(5.))
                                        .rounded(px(4.))
                                        .hover(|s| {
                                            s.bg(super::ui_style::tinted(0x5fc8f5, 0.07))
                                        })
                                        .on_click(move |_, _, app| {
                                            let scope = tf_scope.clone();
                                            let _ = tf_handle.update(app, |v, cx| {
                                                v.toggle_tree_folder(
                                                    "tables".into(),
                                                    scope,
                                                    cx,
                                                )
                                            });
                                        })
                                        .child(
                                            Label::new(if tables_open { "▾" } else { "▸" })
                                                .text_xs()
                                                .text_color(muted),
                                        )
                                        .child(db_icon("layout-grid", 12.))
                                        .child(
                                            Label::new("表")
                                                .text_xs()
                                                .text_color(text_col),
                                        )
                                        .child(
                                            div()
                                                .px(px(5.))
                                                .rounded(px(8.))
                                                .bg(super::ui_style::tinted(0x8b99ad, 0.14))
                                                .child(
                                                    Label::new(tables.len().to_string())
                                                        .text_xs()
                                                        .text_color(muted),
                                                ),
                                        );
                                    children = children.child(tables_row);
                                    if tables_open {
                                        if tables.is_empty() {
                                            children = children.child(
                                                div().px(px(10.)).py(px(1.)).child(
                                                    Label::new("无表")
                                                        .text_xs()
                                                        .text_color(muted),
                                                ),
                                            );
                                        }
                                        for (ti, table) in tables.iter().enumerate() {
                                            let table_name = table.clone();
                                            let table_key = format!(
                                                "table|{}|{}",
                                                scope, table
                                            );
                                            let t_open = tree_expanded.contains(&table_key);
                                            let struct_key = format!("{}|{}", scope, table);
                                            let expand_handle = this.clone();
                                            let expand_scope = scope.clone();
                                            let expand_table = table.clone();
                                            let open_handle = this.clone();
                                            let open_scope = scope.clone();
                                            let open_table = table.clone();
                                            let query_handle = this.clone();
                                            let query_table = table.clone();
                                            let data_handle = this.clone();
                                            let data_table = table.clone();
                                            let modal_handle = this.clone();
                                            let modal_table = table.clone();
                                            let table_row = h_flex()
                                                .id(ElementId::Name(
                                                    format!("db-tree-table-{}-{}", di, ti)
                                                        .into(),
                                                ))
                                                .h(px(24.))
                                                .w_full()
                                                .items_center()
                                                .gap(px(4.))
                                                .px(px(5.))
                                                .rounded(px(4.))
                                                .hover(|s| {
                                                    s.bg(super::ui_style::tinted(0x5fc8f5, 0.07))
                                                })
                                                .child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!(
                                                                "db-tree-table-expand-{}-{}",
                                                                di, ti
                                                            )
                                                            .into(),
                                                        ))
                                                        .px(px(2.))
                                                        .on_click(move |_, _, app| {
                                                            let scope = expand_scope.clone();
                                                            let table = expand_table.clone();
                                                            let _ = expand_handle.update(
                                                                app,
                                                                |v, cx| {
                                                                    v.toggle_tree_table(
                                                                        scope,
                                                                        table,
                                                                        cx,
                                                                    )
                                                                },
                                                            );
                                                        })
                                                        .child(
                                                            Label::new(if t_open {
                                                                "▾"
                                                            } else {
                                                                "▸"
                                                            })
                                                            .text_xs()
                                                            .text_color(muted),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!(
                                                                "db-tree-table-name-{}-{}",
                                                                di, ti
                                                            )
                                                            .into(),
                                                        ))
                                                        .flex()
                                                        .flex_1()
                                                        .min_w(px(0.))
                                                        .items_center()
                                                        .gap(px(4.))
                                                        .on_click(move |_, _, app| {
                                                            let scope = open_scope.clone();
                                                            let table = open_table.clone();
                                                            let _ = open_handle.update(
                                                                app,
                                                                |v, cx| {
                                                                    v.open_structure_tab(
                                                                        table, scope, cx,
                                                                    )
                                                                },
                                                            );
                                                        })
                                                        .child(db_icon("file-text", 12.))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w(px(0.))
                                                                .overflow_hidden()
                                                                .child(
                                                                    Label::new(
                                                                        table_name.clone(),
                                                                    )
                                                                    .text_xs()
                                                                    .text_color(text_col),
                                                                ),
                                                        ),
                                                )
                                                .child(
                                                    Button::new(ElementId::Name(
                                                        format!(
                                                            "db-table-query-{}-{}",
                                                            di, ti
                                                        )
                                                        .into(),
                                                    ))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("查")
                                                    .on_click(move |_, _, app| {
                                                        let name = query_table.clone();
                                                        let _ = query_handle.update(
                                                            app,
                                                            |v, cx| {
                                                                v.insert_table_sql(
                                                                    &name, cx,
                                                                )
                                                            },
                                                        );
                                                    }),
                                                )
                                                .child(
                                                    Button::new(ElementId::Name(
                                                        format!("db-table-data-{}-{}", di, ti).into(),
                                                    ))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("数据")
                                                    .on_click(move |_, _, app| {
                                                        let name = data_table.clone();
                                                        let _ = data_handle.update(
                                                            app,
                                                            |v, cx| v.open_table_tab(&name, false, cx),
                                                        );
                                                    }),
                                                )
                                                .child(
                                                    Button::new(ElementId::Name(
                                                        format!("db-table-struct-{}-{}", di, ti).into(),
                                                    ))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("结构")
                                                    .on_click(move |_, _, app| {
                                                        let name = modal_table.clone();
                                                        let _ = modal_handle.update(
                                                            app,
                                                            |v, cx| v.open_structure_modal(&name, cx),
                                                        );
                                                    }),
                                                );
                                            children = children.child(table_row);
                                            if t_open {
                                                let cols = tree_table_columns
                                                    .get(&struct_key)
                                                    .cloned()
                                                    .unwrap_or_default();
                                                let idxs = tree_table_indexes
                                                    .get(&struct_key)
                                                    .cloned()
                                                    .unwrap_or_default();
                                                if cols.is_empty() {
                                                    children = children.child(
                                                        div()
                                                            .ml(px(14.))
                                                            .px(px(4.))
                                                            .py(px(1.))
                                                            .child(
                                                                Label::new(
                                                                    "加载列/索引…",
                                                                )
                                                                .text_xs()
                                                                .text_color(muted),
                                                            ),
                                                    );
                                                }
                                                for (ci, col) in
                                                    cols.iter().enumerate()
                                                {
                                                    let meta = format!(
                                                        "{}{}{}",
                                                        col.type_name,
                                                        if col.pk { " · PK" } else { "" },
                                                        if col.nullable {
                                                            ""
                                                        } else {
                                                            " · NOT NULL"
                                                        }
                                                    );
                                                    children = children.child(
                                                        h_flex()
                                                            .id(ElementId::Name(
                                                                format!(
                                                                    "db-tree-col-{}-{}-{}",
                                                                    di, ti, ci
                                                                )
                                                                .into(),
                                                            ))
                                                            .ml(px(14.))
                                                            .px(px(4.))
                                                            .py(px(1.))
                                                            .gap(px(4.))
                                                            .items_center()
                                                            .when(col.pk, |row| {
                                                                row.child(db_icon("key", 10.))
                                                            })
                                                            .child(
                                                                Label::new(
                                                                    col.name.clone(),
                                                                )
                                                                .text_xs()
                                                                .text_color(text_col),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w(px(0.))
                                                                    .overflow_hidden()
                                                                    .child(
                                                                        Label::new(meta)
                                                                            .text_xs()
                                                                            .text_color(muted),
                                                                    ),
                                                            ),
                                                    );
                                                }
                                                if !idxs.is_empty() {
                                                    children = children.child(
                                                        div()
                                                            .ml(px(14.))
                                                            .px(px(4.))
                                                            .py(px(1.))
                                                            .child(
                                                                Label::new(format!(
                                                                    "索引 ({})",
                                                                    idxs.len()
                                                                ))
                                                                .text_xs()
                                                                .text_color(muted),
                                                            ),
                                                    );
                                                    for (ii, idx_info) in
                                                        idxs.iter().enumerate()
                                                    {
                                                        let label = format!(
                                                            "{}{} · {}",
                                                            idx_info.name,
                                                            if idx_info.unique {
                                                                " (UNIQUE)"
                                                            } else {
                                                                ""
                                                            },
                                                            idx_info.columns.join(", ")
                                                        );
                                                        children = children.child(
                                                            div()
                                                                .id(ElementId::Name(
                                                                    format!(
                                                                        "db-tree-idx-{}-{}-{}",
                                                                        di, ti, ii
                                                                    )
                                                                    .into(),
                                                                ))
                                                                .ml(px(22.))
                                                                .px(px(4.))
                                                                .py(px(1.))
                                                                .child(
                                                                    Label::new(label)
                                                                        .text_xs()
                                                                        .text_color(muted),
                                                                ),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // 视图文件夹
                                    let views_open = tree_expanded
                                        .contains(&format!("views|{}", scope));
                                    let vf_handle = this.clone();
                                    let vf_scope = scope.clone();
                                    let views_row = h_flex()
                                        .id(ElementId::Name(
                                            format!("db-tree-views-folder-{}", di).into(),
                                        ))
                                        .h(px(24.))
                                        .w_full()
                                        .items_center()
                                        .gap(px(5.))
                                        .px(px(5.))
                                        .rounded(px(4.))
                                        .hover(|s| {
                                            s.bg(super::ui_style::tinted(0x5fc8f5, 0.07))
                                        })
                                        .on_click(move |_, _, app| {
                                            let scope = vf_scope.clone();
                                            let _ = vf_handle.update(app, |v, cx| {
                                                v.toggle_tree_folder(
                                                    "views".into(),
                                                    scope,
                                                    cx,
                                                )
                                            });
                                        })
                                        .child(
                                            Label::new(if views_open { "▾" } else { "▸" })
                                                .text_xs()
                                                .text_color(muted),
                                        )
                                        .child(db_icon("database", 12.))
                                        .child(
                                            Label::new("视图")
                                                .text_xs()
                                                .text_color(text_col),
                                        )
                                        .child(
                                            div()
                                                .px(px(5.))
                                                .rounded(px(8.))
                                                .bg(super::ui_style::tinted(0x8b99ad, 0.14))
                                                .child(
                                                    Label::new(views.len().to_string())
                                                        .text_xs()
                                                        .text_color(muted),
                                                ),
                                        );
                                    children = children.child(views_row);
                                    if views_open {
                                        if views.is_empty() {
                                            children = children.child(
                                                div().px(px(10.)).py(px(1.)).child(
                                                    Label::new("无视图")
                                                        .text_xs()
                                                        .text_color(muted),
                                                ),
                                            );
                                        }
                                        for (vi, view) in views.iter().enumerate() {
                                            let query_handle = this.clone();
                                            let view_name = view.clone();
                                            let data_handle = this.clone();
                                            let data_view = view.clone();
                                            let modal_handle = this.clone();
                                            let modal_view = view.clone();
                                            children = children.child(
                                                h_flex()
                                                    .id(ElementId::Name(
                                                        format!(
                                                            "db-tree-view-{}-{}",
                                                            di, vi
                                                        )
                                                        .into(),
                                                    ))
                                                    .h(px(24.))
                                                    .w_full()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .px(px(5.))
                                                    .rounded(px(4.))
                                                    .hover(|s| {
                                                        s.bg(super::ui_style::tinted(
                                                            0x5fc8f5,
                                                            0.07,
                                                        ))
                                                    })
                                                    .on_click(move |_, _, app| {
                                                        let name = view_name.clone();
                                                        let _ = query_handle.update(
                                                            app,
                                                            |v, cx| {
                                                                v.insert_table_sql(
                                                                    &name, cx,
                                                                )
                                                            },
                                                        );
                                                    })
                                                    .child(db_icon("file-text", 12.))
                                                    .child(
                                                        div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                                            Label::new(view.clone())
                                                                .text_xs()
                                                                .text_color(text_col),
                                                        ),
                                                    )
                                                    .child(
                                                        Button::new(ElementId::Name(
                                                            format!("db-view-data-{}-{}", di, vi).into(),
                                                        ))
                                                        .ghost()
                                                        .xsmall()
                                                        .label("数据")
                                                        .on_click(move |_, _, app| {
                                                            let name = data_view.clone();
                                                            let _ = data_handle.update(
                                                                app,
                                                                |v, cx| v.open_table_tab(&name, true, cx),
                                                            );
                                                        }),
                                                    )
                                                    .child(
                                                        Button::new(ElementId::Name(
                                                            format!("db-view-struct-modal-{}-{}", di, vi).into(),
                                                        ))
                                                        .ghost()
                                                        .xsmall()
                                                        .label("结构")
                                                        .on_click(move |_, _, app| {
                                                            let name = modal_view.clone();
                                                            let _ = modal_handle.update(
                                                                app,
                                                                |v, cx| v.open_structure_modal(&name, cx),
                                                            );
                                                        }),
                                                    ),
                                            );
                                        }
                                    }
                                }
                            }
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
                        h_flex()
                            .gap(px(2.))
                            .items_center()
                            .child(
                                Button::new("db-tree-refresh")
                                    .ghost()
                                    .xsmall()
                                    .label("↻")
                                    .on_click(cx.listener(|v, _, _, cx| v.refresh_tree(cx))),
                            )
                            .child(
                                Button::new("db-conn-add")
                                    .ghost()
                                    .xsmall()
                                    .label("+")
                                    .bg(super::ui_style::tinted(0x5fc8f5, 0.10))
                                    .text_color(primary_col)
                            ),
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
                                Button::new("sql-explain")
                                    .ghost()
                                    .xsmall()
                                    .label("执行计划")
                                    .on_click(cx.listener(|view, _, _, cx| view.run_explain(cx))),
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
        let rs_labels = self.tabs[active_tab].result_set_labels.clone();
        let rs_active = self.tabs[active_tab].active_result_set;
        if rs_labels.len() > 1 {
            let mut row = h_flex()
                .id("db-result-set-tabs")
                .px(px(8.))
                .pt(px(4.))
                .gap(px(4.))
                .items_center()
                .flex_wrap();
            for (i, label) in rs_labels.into_iter().enumerate() {
                let h = entity_handle.clone();
                row = row.child(
                    Button::new(ElementId::Name(format!("db-result-set-{}", i).into()))
                        .xsmall()
                        .when(i == rs_active, |b| b.primary())
                        .label(label)
                        .on_click(move |_, _, app| {
                            let _ = h.update(app, |v, cx| v.select_result_set(i, cx));
                        }),
                );
            }
            results = results.child(row);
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
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .id("db-status"),
                        ),
                    )
                    .when_some(elapsed, |row, ms| {
                        row.child(
                            Label::new(format!("耗时 {} ms", ms))
                                .text_xs()
                                .text_color(muted)
                                .whitespace_nowrap()
                                .flex_shrink_0()
                                .id("db-elapsed"),
                        )
                    })
                    .when_some(limit_hint, |row, hint| {
                        row.child(
                            div().min_w(px(0.)).max_w(px(300.)).overflow_hidden().child(
                                Label::new(hint)
                                    .text_xs()
                                    .text_color(muted)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .id("db-limit-hint"),
                            ),
                        )
                    })
                    .when_some(csv_path, |row, path| {
                        row.child(
                            div().min_w(px(0.)).max_w(px(260.)).overflow_hidden().child(
                                Label::new(format!("CSV: {}", path))
                                    .text_xs()
                                    .text_color(muted)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .id("db-csv-path"),
                            ),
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
                                .whitespace_nowrap()
                                .text_ellipsis()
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

        // ---------- dbx 表数据标签页（工具栏 / 筛选排序栏 / DataGrid / 分页 footer） ----------
        let active_table_panel: Option<(AnyElement, AnyElement)> =
            if let Some(tab) = self.tabs.get(active_tab) && let Some(m) = tab.table.as_ref() {
                let uid = tab.uid;
                let table_name = m.table.clone();
                let is_view = m.is_view;
                let pk_text = if m.primary_keys.is_empty() {
                    "无主键（按整行定位）".to_string()
                } else {
                    format!("主键: {}", m.primary_keys.join(", "))
                };
                let unlock_ok = self
                    .write_unlock
                    .as_ref()
                    .is_some_and(|u| u.is_valid_for(&m.conn_id, std::time::Instant::now()));
                let loading = m.loading;
                let error = m.error.clone();
                let status_text = m.status.clone();
                let elapsed = m.elapsed_ms;
                let page = m.page;
                let page_size = m.page_size;
                let total = m.total;
                let grid = m.grid.clone();
                let filter_input = m.filter_value_input.clone();
                let filter_col_el = m.filter_col.as_ref().map(|d| d.element("tbl-filter-col", 150.));
                let filter_op_el = m.filter_op.as_ref().map(|d| d.element("tbl-filter-op", 165.));
                let sort_col_el = m.sort_col.as_ref().map(|d| d.element("tbl-sort-col", 140.));
                let sort_dir_el = m.sort_dir.as_ref().map(|d| d.element("tbl-sort-dir", 115.));
                let ps_el = m.page_size_dropdown.as_ref().map(|d| d.element("tbl-page-size", 78.));
                let (data_rows_len, data_cols_len) = {
                    let d = m.data.borrow();
                    (d.rows.len(), d.columns.len())
                };

                let h_refresh = this.clone();
                let h_add = this.clone();
                let h_edit_sel = this.clone();
                let grid_edit_sel = grid.clone();
                let h_del_sel = this.clone();
                let grid_del_sel = grid.clone();
                let h_struct = this.clone();
                let struct_name = table_name.clone();
                let h_export = this.clone();
                let h_filter_apply = this.clone();
                let h_filter_clear = this.clone();
                let h_p_first = this.clone();
                let h_p_prev = this.clone();
                let h_p_next = this.clone();
                let h_p_last = this.clone();
                let h_p_refresh = this.clone();

                let toolbar_row = h_flex()
                    .id("db-table-toolbar")
                    .h(px(40.))
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .border_b_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(db_icon("file-text", 14.))
                    .child(
                        Label::new(table_name.clone())
                            .text_sm()
                            .text_color(text_col)
                            .id("tbl-title"),
                    )
                    .when(is_view, |r| {
                        r.child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(6.))
                                .bg(super::ui_style::tinted(0x8b99ad, 0.16))
                                .child(Label::new("视图 · 只读").text_xs().text_color(muted)),
                        )
                    })
                    .when(!is_view, |r| {
                        r.child(
                            Label::new(pk_text.clone())
                                .text_xs()
                                .text_color(muted)
                                .id("tbl-pk-info"),
                        )
                    })
                    .child(
                        Label::new(if is_view {
                            "视图只读"
                        } else if unlock_ok {
                            "写已解锁 · 5 分钟"
                        } else {
                            "默认只读 · 在顶部工具栏解锁写操作"
                        })
                        .text_xs()
                        .text_color(if unlock_ok {
                            super::ui_style::color(0xf59e0b)
                        } else {
                            muted
                        })
                        .id("tbl-write-state"),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("tbl-refresh")
                            .ghost()
                            .xsmall()
                            .label("刷新")
                            .on_click(move |_, _, app| {
                                let _ = h_refresh.update(app, |v, cx| v.reload_table_tab_uid(uid, cx));
                            }),
                    )
                    .when(!is_view, |r| {
                        r.child(
                            Button::new("tbl-add-row")
                                .xsmall()
                                .label("新增行")
                                .on_click(move |_, _, app| {
                                    let _ = h_add.update(app, |v, cx| v.open_insert_row_uid(uid, cx));
                                }),
                        )
                    })
                    .when(!is_view, |r| {
                        r.child(
                            Button::new("tbl-edit-selected")
                                .xsmall()
                                .label("编辑所选")
                                .on_click(move |_, _, app| {
                                    let sel = grid_edit_sel.read(app).selected_cell();
                                    let _ = h_edit_sel.update(app, |v, cx| match sel {
                                        Some((r, c)) => v.open_cell_editor_uid(uid, r, c, cx),
                                        None => v.set_table_feedback(
                                            uid,
                                            "请先在表格中单击选中单元格（或双击单元格直接编辑）",
                                            cx,
                                        ),
                                    });
                                }),
                        )
                    })
                    .when(!is_view, |r| {
                        r.child(
                            Button::new("tbl-delete-selected")
                                .xsmall()
                                .label("删除所选行")
                                .on_click(move |_, _, app| {
                                    let row = grid_del_sel
                                        .read(app)
                                        .selected_cell()
                                        .map(|(r, _)| r)
                                        .or_else(|| grid_del_sel.read(app).selected_row());
                                    let _ = h_del_sel.update(app, |v, cx| match row {
                                        Some(r) => v.open_delete_row_uid(uid, r, cx),
                                        None => v.set_table_feedback(
                                            uid,
                                            "请先单击选中要删除的数据行",
                                            cx,
                                        ),
                                    });
                                }),
                        )
                    })
                    .child(
                        Button::new("tbl-structure")
                            .ghost()
                            .xsmall()
                            .label("结构 / DDL")
                            .on_click(move |_, _, app| {
                                let name = struct_name.clone();
                                let _ = h_struct.update(app, |v, cx| v.open_structure_modal(&name, cx));
                            }),
                    )
                    .child(
                        Button::new("tbl-export")
                            .ghost()
                            .xsmall()
                            .label("导出 CSV")
                            .on_click(move |_, _, app| {
                                let _ = h_export.update(app, |v, cx| v.export_table_csv_uid(uid, cx));
                            }),
                    );

                let mut filter_bar = h_flex()
                    .id("db-table-query-bar")
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(6.))
                    .flex_wrap()
                    .px(px(10.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(border)
                    .bg(page_bg)
                    .child(Label::new("筛选").text_xs().text_color(muted));
                if let Some(el) = filter_col_el {
                    filter_bar = filter_bar.child(div().w(px(150.)).flex_shrink_0().child(el));
                }
                if let Some(el) = filter_op_el {
                    filter_bar = filter_bar.child(div().w(px(165.)).flex_shrink_0().child(el));
                }
                filter_bar = filter_bar
                    .child(
                        div().w(px(170.)).flex_shrink_0().child(
                            Input::new(&filter_input).id("tbl-filter-value").w_full(),
                        ),
                    )
                    .child(
                        Button::new("tbl-filter-apply")
                            .xsmall()
                            .label("应用筛选")
                            .on_click(move |_, _, app| {
                                let _ = h_filter_apply
                                    .update(app, |v, cx| v.apply_table_filter_uid(uid, cx));
                            }),
                    )
                    .child(
                        Button::new("tbl-filter-clear")
                            .ghost()
                            .xsmall()
                            .label("清除")
                            .on_click(move |_, _, app| {
                                let _ = h_filter_clear
                                    .update(app, |v, cx| v.clear_table_filter_uid(uid, cx));
                            }),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(18.))
                            .mx(px(2.))
                            .bg(border),
                    )
                    .child(Label::new("排序").text_xs().text_color(muted));
                if let Some(el) = sort_col_el {
                    filter_bar = filter_bar.child(div().w(px(140.)).flex_shrink_0().child(el));
                }
                if let Some(el) = sort_dir_el {
                    filter_bar = filter_bar.child(div().w(px(115.)).flex_shrink_0().child(el));
                }

                let mut panel = v_flex()
                    .id("db-table-tab")
                    .w_full()
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .overflow_hidden()
                    .child(toolbar_row)
                    .child(filter_bar);
                if let Some(err) = error.clone() {
                    panel = panel.child(
                        div()
                            .id("tbl-error-banner")
                            .mx(px(10.))
                            .my(px(4.))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .bg(super::ui_style::tinted(0xf87171, 0.12))
                            .border_1()
                            .border_color(super::ui_style::tinted(0xf87171, 0.35))
                            .child(
                                Label::new(format!("错误: {}", err))
                                    .text_xs()
                                    .text_color(super::ui_style::error_c())
                                    .id("tbl-error"),
                            ),
                    );
                }
                panel = panel
                    .child(
                        div().w_full().px(px(12.)).py(px(4.)).child(
                            Label::new(if loading {
                                "正在加载…".to_string()
                            } else {
                                status_text.clone()
                            })
                            .text_xs()
                            .text_color(muted)
                            .id("tbl-loading-status"),
                        ),
                    )
                    .child(
                        div()
                            .id("tbl-grid-wrap")
                            .flex_1()
                            .min_h(px(0.))
                            .child(DataTable::new(&grid).stripe(true).bordered(true)),
                    );

                let footer_el = v_flex()
                    .id("db-table-footer")
                    .flex_shrink_0()
                    .w_full()
                    .border_t_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        h_flex()
                            .id("db-table-status-bar")
                            .px(px(12.))
                            .py(px(4.))
                            .gap(px(12.))
                            .items_center()
                            .child(
                                div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                    Label::new(status_text)
                                        .text_xs()
                                        .text_color(muted)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .id("tbl-status"),
                                ),
                            )
                            .when(loading, |r| {
                                r.child(
                                    Label::new("加载中…")
                                        .text_xs()
                                        .text_color(super::ui_style::color(0xf59e0b))
                                        .whitespace_nowrap()
                                        .flex_shrink_0(),
                                )
                            })
                            .when_some(elapsed, |r, ms| {
                                r.child(
                                    Label::new(format!("耗时 {} ms", ms))
                                        .text_xs()
                                        .text_color(muted)
                                        .whitespace_nowrap()
                                        .flex_shrink_0(),
                                )
                            })
                            .child(
                                Label::new(format!("{} 行 × {} 列", data_rows_len, data_cols_len))
                                    .text_xs()
                                    .text_color(muted)
                                    .whitespace_nowrap()
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("db-table-pager")
                            .px(px(12.))
                            .py(px(4.))
                            .gap(px(6.))
                            .items_center()
                            .flex_wrap()
                            .child(
                                div().flex_1().min_w(px(160.)).overflow_hidden().child(
                                    Label::new(format!(
                                        "第 {} 页 / 共 {} 行 · 每页 {} 行",
                                        page,
                                        total.map(|t| t.to_string()).unwrap_or_else(|| "?".into()),
                                        page_size
                                    ))
                                    .text_xs()
                                    .text_color(text_col)
                                    .id("tbl-page-status"),
                                ),
                            )
                            .child(Label::new("每页").text_xs().text_color(muted))
                            .when_some(ps_el, |r, el| {
                                r.child(div().w(px(78.)).flex_shrink_0().child(el))
                            })
                            .child(
                                Button::new("tbl-page-first")
                                    .xsmall()
                                    .label("首页")
                                    .on_click(move |_, _, app| {
                                        let _ = h_p_first
                                            .update(app, |v, cx| v.goto_table_page_uid(uid, 1, cx));
                                    }),
                            )
                            .child(
                                Button::new("tbl-page-prev")
                                    .xsmall()
                                    .label("上一页")
                                    .on_click(move |_, _, app| {
                                        let _ = h_p_prev.update(app, |v, cx| {
                                            v.goto_table_page_uid(uid, v.tabs.iter().find(|t| t.uid == uid).and_then(|t| t.table.as_ref()).map(|m| m.page.saturating_sub(1)).unwrap_or(1), cx)
                                        });
                                    }),
                            )
                            .child(
                                Button::new("tbl-page-next")
                                    .xsmall()
                                    .label("下一页")
                                    .on_click(move |_, _, app| {
                                        let _ = h_p_next.update(app, |v, cx| {
                                            v.goto_table_page_uid(uid, v.tabs.iter().find(|t| t.uid == uid).and_then(|t| t.table.as_ref()).map(|m| m.page + 1).unwrap_or(1), cx)
                                        });
                                    }),
                            )
                            .child(
                                Button::new("tbl-page-last")
                                    .xsmall()
                                    .label("末页")
                                    .on_click(move |_, _, app| {
                                        let _ = h_p_last.update(app, |v, cx| {
                                            let max = v.tabs.iter().find(|t| t.uid == uid).and_then(|t| t.table.as_ref()).and_then(|m| m.total.map(|t| (t as usize).div_ceil(m.page_size.max(1)).max(1))).unwrap_or(1);
                                            v.goto_table_page_uid(uid, max, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("tbl-page-refresh")
                                    .ghost()
                                    .xsmall()
                                    .label("刷新本页")
                                    .on_click(move |_, _, app| {
                                        let _ = h_p_refresh
                                            .update(app, |v, cx| v.reload_table_tab_uid(uid, cx));
                                    }),
                            ),
                    );

                Some((panel.into_any_element(), footer_el.into_any_element()))
            } else {
                None
            };

        let structure_workspace: Option<AnyElement> = active_struct_table.as_ref().map(|table| {
            let tab_idx = active_tab;
            let refresh_handle = entity_handle.clone();
            let col_handle = entity_handle.clone();
            let idx_handle = entity_handle.clone();
            let theme_primary = super::ui_style::primary_c();
            let mut body = v_flex()
                .id("db-structure-body")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .gap(px(8.))
                .px(px(14.))
                .py(px(10.));
            if struct_loading_tab {
                body = body.child(
                    Label::new("正在加载表结构…")
                        .text_xs()
                        .text_color(muted)
                        .id("db-struct-loading"),
                );
            } else if !struct_error_tab.is_empty() {
                body = body.child(
                    Label::new(struct_error_tab.clone())
                        .text_xs()
                        .text_color(super::ui_style::error_c())
                        .id("db-struct-error"),
                );
            } else if struct_subtab_tab == 0 {
                let header = h_flex()
                    .id("db-struct-col-head")
                    .w_full()
                    .px(px(6.))
                    .py(px(4.))
                    .gap(px(8.))
                    .rounded(px(4.))
                    .bg(super::ui_style::tinted(0x8b99ad, 0.10))
                    .child(Label::new("字段名").text_xs().text_color(muted).w(px(170.)))
                    .child(Label::new("类型").text_xs().text_color(muted).w(px(130.)))
                    .child(Label::new("主键").text_xs().text_color(muted).w(px(44.)))
                    .child(Label::new("可空").text_xs().text_color(muted).w(px(44.)))
                    .child(Label::new("默认值").text_xs().text_color(muted).w(px(120.)))
                    .child(Label::new("额外/注释").text_xs().text_color(muted));
                body = body.child(header);
                if struct_columns_tab.is_empty() {
                    body = body.child(
                        Label::new("未读取到字段")
                            .text_xs()
                            .text_color(muted),
                    );
                }
                for (i, c) in struct_columns_tab.iter().enumerate() {
                    let mut extra = c.extra.clone();
                    if !c.comment.is_empty() {
                        if !extra.is_empty() {
                            extra.push_str(" · ");
                        }
                        extra.push_str(&c.comment);
                    }
                    let row = h_flex()
                        .id(ElementId::Name(format!("db-struct-col-{}", i).into()))
                        .w_full()
                        .px(px(6.))
                        .py(px(4.))
                        .gap(px(8.))
                        .items_center()
                        .border_b_1()
                        .border_color(super::ui_style::tinted(0x8b99ad, 0.10))
                        .when(c.pk, |r| r.bg(super::ui_style::tinted(0x5fc8f5, 0.06)))
                        .child(
                            h_flex()
                                .w(px(170.))
                                .gap(px(4.))
                                .items_center()
                                .when(c.pk, |r| r.child(db_icon("key", 11.)))
                                .child(
                                    Label::new(c.name.clone())
                                        .text_xs()
                                        .text_color(if c.pk { theme_primary } else { text_col }),
                                ),
                        )
                        .child(
                            div().w(px(130.)).overflow_hidden().child(
                                Label::new(c.type_name.clone()).text_xs().text_color(text_col),
                            ),
                        )
                        .child(
                            div().w(px(44.)).child(
                                Label::new(if c.pk { "PK" } else { "—" })
                                    .text_xs()
                                    .text_color(if c.pk { theme_primary } else { muted }),
                            ),
                        )
                        .child(
                            div().w(px(44.)).child(
                                Label::new(if c.nullable { "YES" } else { "NO" })
                                    .text_xs()
                                    .text_color(muted),
                            ),
                        )
                        .child(
                            div().w(px(120.)).overflow_hidden().child(
                                Label::new(c.default_value.clone().unwrap_or_else(|| "NULL".into()))
                                    .text_xs()
                                    .text_color(muted),
                            ),
                        )
                        .child(
                            div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                Label::new(extra).text_xs().text_color(muted),
                            ),
                        );
                    body = body.child(row);
                }
            } else {
                if struct_indexes_tab.is_empty() {
                    body = body.child(
                        Label::new("暂无索引")
                            .text_xs()
                            .text_color(muted)
                            .id("db-struct-idx-empty"),
                    );
                }
                for (i, idx_info) in struct_indexes_tab.iter().enumerate() {
                    let row = h_flex()
                        .id(ElementId::Name(format!("db-struct-idx-{}", i).into()))
                        .w_full()
                        .px(px(6.))
                        .py(px(5.))
                        .gap(px(8.))
                        .items_center()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(super::ui_style::tinted(0x8b99ad, 0.12))
                        .bg(card_bg)
                        .child(
                            Label::new(idx_info.name.clone())
                                .text_xs()
                                .text_color(text_col),
                        )
                        .when(idx_info.unique, |r| {
                            r.child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(super::ui_style::tinted(0x5fc8f5, 0.16))
                                    .child(
                                        Label::new("UNIQUE")
                                            .text_xs()
                                            .text_color(theme_primary),
                                    ),
                            )
                        })
                        .when(idx_info.primary, |r| {
                            r.child(
                                Label::new("PRIMARY")
                                    .text_xs()
                                    .text_color(muted),
                            )
                        })
                        .child(
                            div().flex_1().min_w(px(0.)).overflow_hidden().child(
                                Label::new(format!(
                                    "包含列: {}",
                                    idx_info.columns.join(", ")
                                ))
                                .text_xs()
                                .text_color(muted),
                            ),
                        );
                    body = body.child(row);
                }
            }
            // 建表 SQL（SQLite/MySQL 真实读取；PG 缺能力时诚实提示）
            let mut create_block = v_flex()
                .id("db-struct-create-block")
                .gap(px(4.))
                .child(Label::new("建表 SQL").text_xs().text_color(muted));
            if let Some(sql) = struct_create_sql_tab.clone() {
                create_block = create_block.child(
                    div()
                        .id("db-struct-create-wrap")
                        .w_full()
                        .p_2()
                        .rounded(px(6.))
                        .bg(super::ui_style::surface_alt_c())
                        .border_1()
                        .border_color(border)
                        .child(
                            Label::new(sql)
                                .text_xs()
                                .text_color(text_col)
                                .id("db-struct-create-sql"),
                        ),
                );
            } else if let Some(hint) = struct_create_hint_tab.clone() {
                create_block = create_block.child(
                    Label::new(format!("当前数据库暂无法读取建表 SQL：{}", hint))
                        .text_xs()
                        .text_color(muted)
                        .id("db-struct-create-hint"),
                );
            } else {
                create_block = create_block.child(
                    Label::new("未读取到建表 SQL")
                        .text_xs()
                        .text_color(muted),
                );
            }
            body = body.child(create_block);

            let header = h_flex()
                .id("db-structure-header")
                .w_full()
                .flex_shrink_0()
                .px(px(14.))
                .py(px(8.))
                .gap(px(8.))
                .items_center()
                .border_b_1()
                .border_color(border)
                .bg(card_bg)
                .child(db_icon("file-text", 15.))
                .child(
                    Label::new(table.clone())
                        .text_lg()
                        .text_color(text_col)
                        .id("db-struct-table-name"),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(super::ui_style::tinted(0x5fc8f5, 0.14))
                        .child(
                            Label::new(db_type_label(&active_type_raw))
                                .text_xs()
                                .text_color(theme_primary),
                        ),
                )
                .child(div().flex_1())
                .child(
                    Button::new("db-struct-refresh")
                        .ghost()
                        .xsmall()
                        .label("刷新")
                        .on_click(move |_, _, app| {
                            let _ = refresh_handle
                                .update(app, |v, cx| v.refresh_structure_tab(tab_idx, cx));
                        }),
                );
            let subtabs = h_flex()
                .id("db-structure-subtabs")
                .w_full()
                .flex_shrink_0()
                .px(px(14.))
                .py(px(6.))
                .gap(px(6.))
                .items_center()
                .border_b_1()
                .border_color(border)
                .bg(super::ui_style::sidebar_bg())
                .child(
                    Button::new("db-struct-tab-columns")
                        .xsmall()
                        .when(struct_subtab_tab == 0, |b| b.primary())
                        .label(format!("字段 ({})", struct_columns_tab.len()))
                        .on_click(move |_, _, app| {
                            let _ = col_handle.update(app, |v, cx| {
                                v.set_struct_subtab(tab_idx, 0, cx)
                            });
                        }),
                )
                .child(
                    Button::new("db-struct-tab-indexes")
                        .xsmall()
                        .when(struct_subtab_tab == 1, |b| b.primary())
                        .label(format!("索引 ({})", struct_indexes_tab.len()))
                        .on_click(move |_, _, app| {
                            let _ = idx_handle.update(app, |v, cx| {
                                v.set_struct_subtab(tab_idx, 1, cx)
                            });
                        }),
                );
            v_flex()
                .id("db-structure-workspace")
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .bg(page_bg)
                .child(header)
                .child(subtabs)
                .child(body)
                .into_any_element()
        });

        let mut right = v_flex()
            .id("db-right-workspace")
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .min_h(px(0.))
            .overflow_hidden();
        right = right.child(tabbar);
        if let Some((panel, table_footer)) = active_table_panel {
            right = right.child(panel).child(table_footer);
        } else if let Some(ws) = structure_workspace {
            right = right.child(ws);
            right = right.child(footer);
        } else {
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
        }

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
            root = root.child(modal_overlay(
                "db-unlock-overlay",
                super::ui_style::modal_card("db-unlock-dialog")
                    .w(px(480.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title("风险确认：解锁数据库写操作")
                            .id("db-unlock-title"),
                        super::ui_style::modal_close_btn("db-unlock-x").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.confirm_unlock = false;
                                cx.notify();
                            },
                        )),
                    ))
                    .child(div().px(px(24.)).py(px(18.)).child(
                        Label::new("解锁后可执行 INSERT/UPDATE/DELETE/CREATE/ALTER/DROP/TRUNCATE 写 SQL，可能永久修改或删除当前连接的数据；仅本次会话当前连接 5 分钟内有效，切换连接或超时自动回落只读；每条写 SQL 仍需逐次确认，多语句拼接与 PRAGMA/ATTACH 等绕过继续拦截；DROP/TRUNCATE/ALTER 与无 WHERE 的 UPDATE/DELETE 需额外强确认。")
                            .text_xs()
                            .text_color(text_col)
                            .id("db-unlock-risk"),
                    ))
                    .child(super::ui_style::modal_footer(
                        h_flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("db-unlock-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("保持只读")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.confirm_unlock = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-unlock-yes")
                                    .danger()
                                    .xsmall()
                                    .label("我已知晓风险，临时解锁")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.confirm_write_unlock(cx)
                                    })),
                            ),
                    )),
            ));
        }
        if let Some((sql, risk)) = pending_write {
            let high = risk == WriteRisk::HighRisk;
            root = root.child(modal_overlay(
                "db-write-confirm-overlay",
                super::ui_style::modal_card("db-write-confirm-dialog")
                    .w(px(520.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title(if high {
                            "高危写操作强确认（可能影响全表或表结构）"
                        } else {
                            "逐次确认写 SQL"
                        })
                        .id("db-write-confirm-title"),
                        super::ui_style::modal_close_btn("db-write-x").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.pending_write = None;
                                cx.notify();
                            },
                        )),
                    ))
                    .child(div().px(px(24.)).py(px(18.)).flex().flex_col().gap(px(10.))
                        .child(
                            Label::new(sql.chars().take(320).collect::<String>())
                                .text_xs()
                                .text_color(text_col)
                                .id("db-write-confirm-sql"),
                        )
                        .when(high, |p| {
                            p.child(
                                Label::new("该语句属于 DROP/TRUNCATE/ALTER 或无 WHERE 的 UPDATE/DELETE，将直接作用于当前数据库，请再次确认目标连接与 WHERE 条件！")
                                    .text_xs()
                                    .text_color(super::ui_style::color(0xf59e0b)),
                            )
                        }))
                    .child(super::ui_style::modal_footer(
                        h_flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("db-write-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("取消执行")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.pending_write = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-write-yes")
                                    .danger()
                                    .xsmall()
                                    .label(if high {
                                        "我已知晓，仍要执行高危语句"
                                    } else {
                                        "确认执行写 SQL"
                                    })
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.confirm_write_execution(cx)
                                    })),
                            ),
                    )),
            ));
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

        // ---------- dbx 对齐弹窗：单元格编辑 / 新增行 / 删除行 / 表结构 DDL ----------
        let edit_snapshot = self.edit_cell.as_ref().map(|m| {
            let tname = self
                .tabs
                .iter()
                .find(|t| t.uid == m.tab_uid)
                .and_then(|t| t.table.as_ref())
                .map(|tm| tm.table.clone())
                .unwrap_or_default();
            (
                tname,
                m.row,
                m.col,
                m.column.clone(),
                m.input.clone(),
                m.is_null,
                m.error.clone(),
                m.key_hint.clone(),
                m.read_only,
            )
        });
        if let Some((tname, row, _col, column, input, is_null, error, key_hint, read_only)) =
            edit_snapshot
        {
            let h_save = this.clone();
            root = root.child(modal_overlay(
                "db-cell-edit-overlay",
                super::ui_style::modal_card("db-cell-edit-modal")
                    .w(px(560.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title(format!(
                            "编辑单元格 · {}.{}",
                            tname, column
                        ))
                        .id("db-cell-edit-title"),
                        super::ui_style::modal_close_btn("db-cell-edit-x").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.edit_cell = None;
                                cx.notify();
                            },
                        )),
                    ))
                    .child(div().px(px(24.)).py(px(16.)).flex().flex_col().gap(px(10.))
                        .child(
                            Label::new(format!("第 {} 行 · 列 {}", row + 1, column))
                                .text_xs()
                                .text_color(muted),
                        )
                        .child(
                            Label::new(key_hint)
                                .text_xs()
                                .text_color(muted)
                                .id("db-cell-key-hint"),
                        )
                        .child(Label::new("单元格值").text_xs().text_color(muted))
                        .child(Input::new(&input).id("db-cell-input").w_full())
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .items_center()
                                .child(
                                    Checkbox::new("db-cell-null")
                                        .checked(is_null)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            if let Some(m) = v.edit_cell.as_mut() {
                                                m.is_null = !m.is_null;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Label::new("设为 NULL（勾选后忽略输入值，写入 NULL）")
                                        .text_xs()
                                        .text_color(text_col),
                                ),
                        )
                        .when(read_only, |d| {
                            d.child(
                                Label::new("当前为视图（只读），不支持编辑保存")
                                    .text_xs()
                                    .text_color(super::ui_style::color(0xf59e0b)),
                            )
                        })
                        .when(!error.is_empty(), |d| {
                            d.child(
                                Label::new(error.clone())
                                    .id("db-cell-error")
                                    .text_xs()
                                    .text_color(super::ui_style::error_c()),
                            )
                        }))
                    .child(super::ui_style::modal_footer(
                        h_flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("db-cell-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.edit_cell = None;
                                        cx.notify();
                                    })),
                            )
                            .child({
                                let save = Button::new("db-cell-save")
                                    .primary()
                                    .xsmall()
                                    .label("保存到数据库")
                                    .disabled(read_only);
                                if read_only {
                                    save
                                } else {
                                    save.on_click(move |_, _, app| {
                                        let _ = h_save.update(app, |v, cx| v.save_cell_edit(cx));
                                    })
                                }
                            }),
                    )),
            ));
        }

        let insert_snapshot = self.insert_row.as_ref().map(|m| {
            (
                m.tab_uid,
                m.table.clone(),
                m.error.clone(),
                m.fields
                    .iter()
                    .map(|f| {
                        (
                            f.column.clone(),
                            f.type_name.clone(),
                            f.pk,
                            f.input.clone(),
                            f.is_null,
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        });
        if let Some((_uid, table, error, fields)) = insert_snapshot {
            let h_save = this.clone();
            let mut body = v_flex()
                .id("db-insert-row-body")
                .px(px(24.))
                .py(px(16.))
                .gap(px(8.))
                .max_h(px(440.))
                .overflow_y_scroll();
            body = body.child(
                Label::new("逐列填写；留空 = 使用数据库默认值，勾选 NULL = 显式写入 NULL")
                    .text_xs()
                    .text_color(muted),
            );
            for (i, (col, ty, pk, input, is_null)) in fields.into_iter().enumerate() {
                let label = format!("{}{}", col, if pk { " (PK)" } else { "" });
                body = body.child(
                    h_flex()
                        .id(ElementId::Name(format!("db-insert-row-{}", i).into()))
                        .gap(px(8.))
                        .items_center()
                        .child(
                            div().w(px(170.)).flex_shrink_0().overflow_hidden().child(
                                Label::new(label).text_xs().text_color(text_col),
                            ),
                        )
                        .child(
                            div().w(px(84.)).flex_shrink_0().overflow_hidden().child(
                                Label::new(ty).text_xs().text_color(muted),
                            ),
                        )
                        .child(
                            div().flex_1().min_w(px(0.)).child(
                                Input::new(&input)
                                    .id(ElementId::Name(format!("db-insert-{}", col).into()))
                                    .w_full(),
                            ),
                        )
                        .child(
                            Checkbox::new(ElementId::Name(format!("db-insert-null-{}", i).into()))
                                .checked(is_null)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if let Some(m) = v.insert_row.as_mut()
                                        && let Some(f) = m.fields.get_mut(i)
                                    {
                                        f.is_null = !f.is_null;
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
            if !error.is_empty() {
                body = body.child(
                    Label::new(error.clone())
                        .id("db-insert-error")
                        .text_xs()
                        .text_color(super::ui_style::error_c()),
                );
            }
            root = root.child(modal_overlay(
                "db-insert-row-overlay",
                super::ui_style::modal_card("db-insert-row-modal")
                    .w(px(640.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title(format!("新增数据行 · {}", table))
                            .id("db-insert-row-title"),
                        super::ui_style::modal_close_btn("db-insert-close").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.insert_row = None;
                                cx.notify();
                            },
                        )),
                    ))
                    .child(body)
                    .child(super::ui_style::modal_footer(
                        h_flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("db-insert-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.insert_row = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-insert-save")
                                    .primary()
                                    .xsmall()
                                    .label("保存新增行")
                                    .on_click(move |_, _, app| {
                                        let _ = h_save.update(app, |v, cx| v.save_insert_row(cx));
                                    }),
                            ),
                    )),
            ));
        }

        let delete_snapshot = self
            .delete_row
            .as_ref()
            .map(|m| (m.row, m.summary.clone(), m.error.clone()));
        if let Some((row, summary, error)) = delete_snapshot {
            let h_yes = this.clone();
            root = root.child(modal_overlay(
                "db-delete-row-overlay",
                super::ui_style::modal_card("db-delete-row-modal")
                    .w(px(460.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title("删除数据行").id("db-delete-row-title"),
                        super::ui_style::modal_close_btn("db-delete-row-x").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.delete_row = None;
                                cx.notify();
                            },
                        )),
                    ))
                    .child(div().px(px(24.)).py(px(18.)).flex().flex_col().gap(px(10.))
                        .child(
                            Label::new(format!("确认删除第 {} 行？此操作不可恢复。", row + 1))
                                .text_sm()
                                .text_color(text_col)
                                .id("db-delete-row-text"),
                        )
                        .child(
                            Label::new(summary)
                                .text_xs()
                                .text_color(muted)
                                .id("db-delete-row-summary"),
                        )
                        .when(!error.is_empty(), |d| {
                            d.child(
                                Label::new(error.clone())
                                    .id("db-delete-row-error")
                                    .text_xs()
                                    .text_color(super::ui_style::error_c()),
                            )
                        }))
                    .child(super::ui_style::modal_footer(
                        h_flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("db-delete-row-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.delete_row = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("db-delete-row-yes")
                                    .danger()
                                    .xsmall()
                                    .label("确认删除")
                                    .on_click(move |_, _, app| {
                                        let _ = h_yes.update(app, |v, cx| v.confirm_delete_row(cx));
                                    }),
                            ),
                    )),
            ));
        }

        let struct_snapshot = self.structure_modal.as_ref().map(|m| {
            (
                m.table.clone(),
                m.loading,
                m.error.clone(),
                m.columns.clone(),
                m.indexes.clone(),
                m.ddl.clone(),
                m.ddl_error.clone(),
            )
        });
        if let Some((table, loading, error, columns, indexes, ddl, ddl_error)) = struct_snapshot {
            let mut body = v_flex()
                .id("db-structure-body")
                .px(px(24.))
                .py(px(16.))
                .gap(px(12.))
                .max_h(px(540.))
                .overflow_y_scroll();
            if loading {
                body = body.child(
                    Label::new("正在读取表结构、索引与 DDL…")
                        .text_xs()
                        .text_color(muted)
                        .id("db-structure-loading"),
                );
            }
            if let Some(err) = error.clone() {
                body = body.child(
                    div()
                        .id("db-structure-error")
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(super::ui_style::tinted(0xf87171, 0.12))
                        .child(
                            Label::new(format!("读取失败: {}", err))
                                .text_xs()
                                .text_color(super::ui_style::error_c()),
                        ),
                );
            }
            if !columns.is_empty() {
                let mut tbl = v_flex()
                    .id("db-structure-columns")
                    .w_full()
                    .border_1()
                    .border_color(border)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .id("db-structure-cols-head")
                            .w_full()
                            .h(px(30.))
                            .items_center()
                            .px(px(8.))
                            .gap(px(8.))
                            .bg(super::ui_style::tinted(0x8b99ad, 0.12))
                            .child(div().w(px(28.)).child(Label::new("#").text_xs().text_color(muted)))
                            .child(div().w(px(170.)).child(Label::new("列名").text_xs().text_color(muted)))
                            .child(div().w(px(130.)).child(Label::new("类型").text_xs().text_color(muted)))
                            .child(div().w(px(70.)).child(Label::new("可空").text_xs().text_color(muted)))
                            .child(div().w(px(60.)).child(Label::new("主键").text_xs().text_color(muted)))
                            .child(div().flex_1().child(Label::new("默认值").text_xs().text_color(muted))),
                    );
                for (i, c) in columns.iter().enumerate() {
                    tbl = tbl.child(
                        h_flex()
                            .id(ElementId::Name(format!("db-structure-col-{}", i).into()))
                            .w_full()
                            .h(px(28.))
                            .items_center()
                            .px(px(8.))
                            .gap(px(8.))
                            .border_t_1()
                            .border_color(border)
                            .child(div().w(px(28.)).child(Label::new((i + 1).to_string()).text_xs().text_color(muted)))
                            .child(div().w(px(170.)).overflow_hidden().child(Label::new(c.name.clone()).text_xs().text_color(text_col)))
                            .child(div().w(px(130.)).overflow_hidden().child(Label::new(c.type_name.clone()).text_xs().text_color(muted)))
                            .child(div().w(px(70.)).child(Label::new(if c.nullable { "YES" } else { "NO" }).text_xs().text_color(muted)))
                            .child(div().w(px(60.)).child(Label::new(if c.pk { "PK" } else { "-" }).text_xs().text_color(if c.pk { primary_col } else { muted })))
                            .child(div().flex_1().overflow_hidden().child(Label::new(c.default_value.clone()).text_xs().text_color(muted))),
                    );
                }
                body = body
                    .child(
                        Label::new(format!("列（{}）", columns.len()))
                            .text_sm()
                            .text_color(text_col),
                    )
                    .child(tbl);
            }
            body = body.child(
                Label::new(format!("索引（{}）", indexes.len()))
                    .text_sm()
                    .text_color(text_col),
            );
            if indexes.is_empty() {
                body = body.child(
                    Label::new("无索引").text_xs().text_color(muted).id("db-structure-no-index"),
                );
            } else {
                for (i, idx) in indexes.iter().enumerate() {
                    body = body.child(
                        h_flex()
                            .id(ElementId::Name(format!("db-structure-index-{}", i).into()))
                            .gap(px(8.))
                            .items_center()
                            .px(px(8.))
                            .py(px(3.))
                            .child(
                                Label::new(idx.name.clone())
                                    .text_xs()
                                    .text_color(text_col),
                            )
                            .child(
                                Label::new(format!(
                                    "{}{}",
                                    if idx.unique { "UNIQUE · " } else { "" },
                                    idx.columns.join(", ")
                                ))
                                .text_xs()
                                .text_color(muted),
                            ),
                    );
                }
            }
            body = body.child(Label::new("DDL").text_sm().text_color(text_col));
            if let Some(ddl) = ddl {
                body = body.child(
                    div()
                        .id("db-structure-ddl")
                        .w_full()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(super::ui_style::tinted(0x8b99ad, 0.08))
                        .border_1()
                        .border_color(border)
                        .child(Label::new(ddl).text_xs().text_color(text_col)),
                );
            }
            if let Some(err) = ddl_error {
                body = body.child(
                    Label::new(format!("DDL 不可用: {}", err))
                        .text_xs()
                        .text_color(muted)
                        .id("db-structure-ddl-error"),
                );
            }
            if columns.is_empty() && error.is_none() && !loading {
                body = body.child(
                    Label::new("暂无结构信息").text_xs().text_color(muted),
                );
            }
            root = root.child(modal_overlay(
                "db-structure-overlay",
                super::ui_style::modal_card("db-structure-modal")
                    .w(px(780.))
                    .child(super::ui_style::modal_header(
                        super::ui_style::modal_title(format!("表结构 · {}", table))
                            .id("db-structure-title"),
                        super::ui_style::modal_close_btn("db-structure-x").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.structure_modal = None;
                                cx.notify();
                            },
                        )),
                    ))
                    .child(body)
                    .child(super::ui_style::modal_footer(
                        h_flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("db-structure-close")
                                    .xsmall()
                                    .label("关闭")
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.structure_modal = None;
                                        cx.notify();
                                    })),
                            ),
                    )),
            ));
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

        if let Some(modal) = self.render_structure_modal(cx.entity()) {
            root = root.child(modal);
        }
        if let Some(modal) = self.render_data_modal(cx.entity()) {
            root = root.child(modal);
        }
        if let Some(modal) = self.render_backup_modal(cx.entity()) {
            root = root.child(modal);
        }
        if let Some(modal) = render_file_picker(&self.picker, cx) {
            root = root.child(modal);
        }
        root
    }
}

impl DatabaseView {
    fn browse_sqlite_button(&self, cx: &mut Context<Self>) -> gpui_kit::component::button::Button {
        super::ui_style::secondary_btn("db-browse-sqlite").xsmall().label("选择")
            .on_click(cx.listener(|v, _, _, cx| v.open_sqlite_picker(cx)))
    }

    fn open_sqlite_picker(&mut self, cx: &mut Context<Self>) {
        let existing = self.conn_path_input.as_ref()
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default();
        self.picker.open("选择 SQLite 数据库文件", false, &["db", "sqlite", "sqlite3"], &existing);
        cx.notify();
    }
}

impl FilePickerHost for DatabaseView {
    fn picker_mut(&mut self) -> &mut FilePickerState {
        &mut self.picker
    }

    fn apply_file_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let path_str = path.to_string_lossy().to_string();
        if let Some(input) = self.conn_path_input.clone() {
            self.pending_conn_inputs.push((input, path_str.clone()));
        }
        self.conn_form.path = path_str;
        cx.notify();
    }
}