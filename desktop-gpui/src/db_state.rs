//! M3 数据库页纯逻辑：连接项解析、查询结果单元格归一化、SELECT LIMIT 保护。
//!
//! 无 GPUI 依赖，便于单测覆盖 NULL / 数字 / 字符串 / 二进制与 LIMIT 保护。

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbConnectionItem {
    pub id: String,
    pub name: String,
    pub db_type: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    pub db_name: Option<String>,
    pub db_index: Option<i64>,
    pub path: Option<String>,
    /// 原版 GUI 在 settings.db_connections JSON 中持久化的 SQL 执行审核开关
    ///（Lite `db_connections` 表无此列，读取时由 load_connections 合并进内存项）。
    pub requires_approval: bool,
}

pub fn parse_connections(value: &Value) -> Result<Vec<DbConnectionItem>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| "db_connections 返回值不是数组".to_string())?;
    Ok(arr
        .iter()
        .map(|v| DbConnectionItem {
            id: str_field(v, "id"),
            name: str_field(v, "name"),
            db_type: str_field(v, "type"),
            host: str_field(v, "host"),
            port: v.get("port").and_then(Value::as_i64).unwrap_or(0),
            username: str_field(v, "username"),
            db_name: v
                .get("dbName")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            db_index: v.get("dbIndex").and_then(Value::as_i64),
            path: v
                .get("path")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            requires_approval: v
                .get("requiresApproval")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
        .collect())
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub enum CellValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    /// 十六进制编码的二进制摘要（core 对 SQLite BLOB 已 hex 编码）。
    BlobHex(String),
}

impl CellValue {
    pub fn from_json(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Text(b.to_string()),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Integer(i)
                } else if let Some(f) = n.as_f64() {
                    Self::Real(f)
                } else {
                    Self::Text(n.to_string())
                }
            }
            Value::String(s) => {
                if Self::looks_like_hex_blob(s) {
                    Self::BlobHex(s.clone())
                } else {
                    Self::Text(s.clone())
                }
            }
            other => Self::Text(other.to_string()),
        }
    }

    /// core 的 `execute_sqlite_query` 将 BLOB 以 `hex::encode` 字符串返回；
    /// 无独立类型位，用「偶数长度 ≥8 且全为十六进制字符」识别并以摘要展示。
    fn looks_like_hex_blob(s: &str) -> bool {
        s.len() >= 8 && s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit())
    }

    pub fn display(&self) -> String {
        match self {
            CellValue::Null => "NULL".to_string(),
            CellValue::Integer(i) => i.to_string(),
            CellValue::Real(f) => f.to_string(),
            CellValue::Text(s) => s.clone(),
            CellValue::BlobHex(hex) => {
                // 二进制摘要：前 32 个十六进制字符 + 总字节数
                let bytes = hex.len() / 2;
                let preview: String = hex.chars().take(32).collect();
                if hex.len() > 32 {
                    format!("BLOB({} bytes) 0x{}…", bytes, preview)
                } else {
                    format!("BLOB({} bytes) 0x{}", bytes, preview)
                }
            }
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, CellValue::Null)
    }

    pub fn is_blob(&self) -> bool {
        matches!(self, CellValue::BlobHex(_))
    }
}

/// 查询结果表：保留 SELECT 的列顺序（core 使用 serde_json preserve_order）。
#[derive(Clone, Debug, Default)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<CellValue>>,
    #[allow(dead_code)]
    pub error: Option<String>,
}

impl QueryResult {
    pub fn from_json(value: &Value) -> Result<Self, String> {
        if value.get("success").and_then(Value::as_bool) == Some(false) {
            return Err(value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("查询失败")
                .to_string());
        }
        let rows = value
            .get("rows")
            .and_then(Value::as_array)
            .ok_or_else(|| "查询结果缺少 rows 数组".to_string())?;
        let mut columns: Vec<String> = Vec::new();
        let mut cells: Vec<Vec<CellValue>> = Vec::with_capacity(rows.len());
        for row in rows {
            let obj = row
                .as_object()
                .ok_or_else(|| "查询结果行不是对象".to_string())?;
            if columns.is_empty() {
                columns = obj.keys().cloned().collect();
            }
            cells.push(
                columns
                    .iter()
                    .map(|k| {
                        obj.get(k)
                            .map(CellValue::from_json)
                            .unwrap_or(CellValue::Null)
                    })
                    .collect(),
            );
        }
        Ok(Self {
            columns,
            rows: cells,
            error: None,
        })
    }

    pub fn cell_display(&self, row: usize, col: usize) -> String {
        self.rows
            .get(row)
            .and_then(|r| r.get(col))
            .map(CellValue::display)
            .unwrap_or_default()
    }

    pub fn cell_is_null(&self, row: usize, col: usize) -> bool {
        self.rows
            .get(row)
            .and_then(|r| r.get(col))
            .is_some_and(CellValue::is_null)
    }

    pub fn cell_is_blob(&self, row: usize, col: usize) -> bool {
        self.rows
            .get(row)
            .and_then(|r| r.get(col))
            .is_some_and(CellValue::is_blob)
    }
}

/// 无 LIMIT 的 SELECT 默认追加安全 LIMIT，避免一次拉回几十万行卡死界面。
/// 仅对 `SELECT`（及 `WITH` 只读查询）生效；PRAGMA/SHOW/EXPLAIN 不变。
/// 返回 `(处理后的 SQL, 是否追加了 LIMIT)`。
#[allow(dead_code)]
pub fn enforce_select_limit(sql: &str, default_limit: usize) -> (String, bool) {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    let first = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    if first != "SELECT" && first != "WITH" {
        return (sql.to_string(), false);
    }
    if has_top_level_limit(trimmed) {
        return (sql.to_string(), false);
    }
    (format!("{} LIMIT {}", trimmed, default_limit), true)
}

/// 跳过单引号/双引号字符串与注释，检查是否存在顶层 LIMIT 关键字。
#[allow(dead_code)]
fn has_top_level_limit(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if in_single {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if b == b'"' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                in_double = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'"' => in_double = true,
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                in_line_comment = true;
                i += 2;
                continue;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                in_block_comment = true;
                i += 2;
                continue;
            }
            _ => {}
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &sql[start..i];
            if word.eq_ignore_ascii_case("LIMIT") {
                return true;
            }
            continue;
        }
        i += 1;
    }
    false
}

/// 结构差异 diffType → 操作分类（对齐原版 StructureSync.vue）。
pub fn diff_action(diff_type: &str) -> &'static str {
    match diff_type {
        "table_only_in_source" => "create",
        "column_added" | "index_added" | "column_modified" | "index_modified"
        | "primary_key_changed" => "modify",
        "table_only_in_target" | "column_removed" | "index_removed" => "drop",
        _ => "noop",
    }
}

/// SQL 是否可执行（后端对删除类差异只写注释，防误删）。
pub fn diff_sql_executable(sql: &str) -> bool {
    let s = sql.trim();
    !s.is_empty() && !s.starts_with("--") && !s.starts_with("//")
}

/// 差异值紧凑展示（对象/字段/索引摘要）。
pub fn compact_diff_value(value: &Value, table_level: bool, table: &str) -> String {
    let raw = match value {
        Value::Null => "—".to_string(),
        Value::String(s) => s.clone(),
        Value::Object(obj) => {
            let col_name = obj
                .get("name")
                .or_else(|| obj.get("COLUMN_NAME"))
                .or_else(|| obj.get("indexName"))
                .or_else(|| obj.get("KEY_NAME"))
                .and_then(Value::as_str);
            let col_type = obj
                .get("type")
                .or_else(|| obj.get("COLUMN_TYPE"))
                .and_then(Value::as_str);
            let nullable = obj
                .get("nullable")
                .and_then(Value::as_bool)
                .or_else(|| obj.get("IS_NULLABLE").and_then(Value::as_str).map(|s| s == "YES"));
            let default_val = obj
                .get("default")
                .or_else(|| obj.get("COLUMN_DEFAULT"))
                .filter(|v| !v.is_null())
                .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
            let comment = obj
                .get("comment")
                .or_else(|| obj.get("COLUMN_COMMENT"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let mut parts: Vec<String> = vec![];
            if let Some(n) = col_name {
                parts.push(n.to_string());
            }
            if let Some(t) = col_type {
                parts.push(t.to_string());
            }
            if let Some(false) = nullable {
                parts.push("NOT NULL".to_string());
            }
            if let Some(d) = default_val {
                parts.push(format!("DEFAULT {}", d));
            }
            if let Some(c) = comment {
                parts.push(format!("COMMENT '{}'", c));
            }
            if parts.is_empty() {
                let json = value.to_string();
                if json.chars().count() > 80 {
                    format!("{}…", json.chars().take(80).collect::<String>())
                } else {
                    json
                }
            } else {
                parts.join(" ")
            }
        }
        other => other.to_string(),
    };
    if table_level || raw == "—" {
        raw
    } else {
        format!("{} · {}", table, raw)
    }
}

/// 结构对比的 DDL 比较预览（按差异项列出注释 + SQL）。
pub fn structure_ddl_preview(diffs: &[Value]) -> String {
    let mut lines: Vec<String> = vec![];
    for d in diffs {
        let sql = d.get("sql").and_then(Value::as_str).unwrap_or("");
        let table = d.get("tableName").and_then(Value::as_str).unwrap_or("");
        let diff_type = d.get("diffType").and_then(Value::as_str).unwrap_or("");
        if !diff_sql_executable(sql) {
            continue;
        }
        let label = match diff_action(diff_type) {
            "create" => "创建",
            "modify" => "修改",
            "drop" => "删除",
            _ => "无操作",
        };
        lines.push(format!("-- {}: {}", table, label));
        lines.push(format!("--   源: {}", compact_diff_value(d.get("sourceValue").unwrap_or(&Value::Null), diff_type.starts_with("table_"), table)));
        lines.push(format!("--   目标: {}", compact_diff_value(d.get("targetValue").unwrap_or(&Value::Null), diff_type.starts_with("table_"), table)));
        lines.push(sql.trim().to_string());
        lines.push(String::new());
    }
    if lines.is_empty() {
        "-- 无差异".to_string()
    } else {
        lines.join("\n")
    }
}

/// 结构同步部署脚本（与选中的可执行 SQL 同源）。
pub fn structure_deploy_script(sqls: &[String]) -> String {
    if sqls.is_empty() {
        return "-- 没有需要执行的语句".to_string();
    }
    let mut parts: Vec<String> = vec![];
    for s in sqls {
        parts.push(s.trim().to_string());
        parts.push(String::new());
    }
    parts.join("\n")
}

/// 默认字段映射：源列与目标列同名（大小写不敏感）时映射到目标列名，否则不映射。
pub fn default_field_mapping(source_cols: &[String], target_cols: &[String]) -> Vec<(String, String)> {
    source_cols
        .iter()
        .map(|sc| {
            let target = target_cols
                .iter()
                .find(|tc| tc.eq_ignore_ascii_case(sc))
                .cloned()
                .unwrap_or_default();
            (sc.clone(), target)
        })
        .collect()
}

fn preview_sql_value(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(b) => if *b { "1".into() } else { "0".into() },
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        other => format!("'{}'", other.to_string().replace('\'', "''")),
    }
}

fn format_diff_cell(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::String(s) => s.clone(),
        Value::Object(_) | Value::Array(_) => v.to_string(),
        other => other.to_string(),
    }
}

/// 数据同步差异行主键展示。
pub fn data_diff_key_label(diff: &Value) -> String {
    if let Some(pk) = diff.get("primaryKey").and_then(Value::as_object) {
        let parts: Vec<String> = pk
            .iter()
            .map(|(k, v)| format!("{}={}", k, format_diff_cell(v)))
            .collect();
        if parts.is_empty() {
            "—".into()
        } else {
            parts.join(" / ")
        }
    } else {
        "—".into()
    }
}

/// 数据差异摘要（新增/更新/删除）。
pub fn data_diff_summary(diff: &Value) -> String {
    let diff_type = diff.get("diffType").and_then(Value::as_str).unwrap_or("");
    if diff_type == "update" {
        let src = diff.get("sourceRow").and_then(Value::as_object);
        let tgt = diff.get("targetRow").and_then(Value::as_object);
        let (Some(src), Some(tgt)) = (src, tgt) else {
            return "—".into();
        };
        let mut keys: Vec<String> = src.keys().cloned().collect();
        for k in tgt.keys() {
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
        let mut changed: Vec<String> = vec![];
        for k in keys {
            let a = src.get(&k).unwrap_or(&Value::Null);
            let b = tgt.get(&k).unwrap_or(&Value::Null);
            if format_diff_cell(a) != format_diff_cell(b) {
                changed.push(format!(
                    "{}: {} → {}",
                    k,
                    format_diff_cell(b),
                    format_diff_cell(a)
                ));
            }
        }
        if changed.is_empty() {
            "所有列值相同".into()
        } else {
            changed.join("; ")
        }
    } else {
        let row = if diff_type == "delete" {
            diff.get("targetRow")
        } else {
            diff.get("sourceRow")
        };
        if let Some(obj) = row.and_then(Value::as_object) {
            let mut parts: Vec<String> = vec![];
            for (i, (k, v)) in obj.iter().enumerate() {
                if i >= 4 {
                    parts.push("…".into());
                    break;
                }
                parts.push(format!("{}={}", k, format_diff_cell(v)));
            }
            parts.join(", ")
        } else {
            "—".into()
        }
    }
}

/// 数据同步部署脚本单条语句预览（与 core 执行语义对齐：新增/更新/删除）。
pub fn data_diff_preview_sql(diff: &Value) -> String {
    let table = diff.get("tableName").and_then(Value::as_str).unwrap_or("");
    let diff_type = diff.get("diffType").and_then(Value::as_str).unwrap_or("");
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    match diff_type {
        "insert" => {
            let Some(obj) = diff.get("sourceRow").and_then(Value::as_object) else {
                return "-- 缺失源行".into();
            };
            let cols: Vec<String> = obj.keys().map(|k| quote(k)).collect();
            let vals: Vec<String> = obj.values().map(preview_sql_value).collect();
            format!(
                "INSERT INTO {} ({}) VALUES ({});",
                quote(table),
                cols.join(", "),
                vals.join(", ")
            )
        }
        "update" => {
            let Some(obj) = diff.get("sourceRow").and_then(Value::as_object) else {
                return "-- 缺失源行".into();
            };
            let Some(pk_obj) = diff.get("primaryKey").and_then(Value::as_object) else {
                return "-- 缺失主键".into();
            };
            let set: Vec<String> = obj
                .iter()
                .filter(|(k, _)| !pk_obj.contains_key(*k))
                .map(|(k, v)| format!("{} = {}", quote(k), preview_sql_value(v)))
                .collect();
            let wh: Vec<String> = pk_obj
                .iter()
                .map(|(k, v)| format!("{} = {}", quote(k), preview_sql_value(v)))
                .collect();
            if set.is_empty() {
                "-- 无更新列".into()
            } else {
                format!(
                    "UPDATE {} SET {} WHERE {};",
                    quote(table),
                    set.join(", "),
                    wh.join(" AND ")
                )
            }
        }
        "delete" => {
            let Some(pk_obj) = diff.get("primaryKey").and_then(Value::as_object) else {
                return "-- 缺失主键".into();
            };
            let wh: Vec<String> = pk_obj
                .iter()
                .map(|(k, v)| format!("{} = {}", quote(k), preview_sql_value(v)))
                .collect();
            format!("DELETE FROM {} WHERE {};", quote(table), wh.join(" AND "))
        }
        _ => "-- 未知操作".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_connections_extracts_sqlite_path_and_name() {
        let v = json!([
            {"id": "c1", "name": "本地测试", "type": "sqlite", "path": "/tmp/t.db", "host": "", "port": 0, "username": ""},
            {"id": "c2", "name": "pg", "type": "postgresql", "host": "127.0.0.1", "port": 5432, "username": "u", "dbName": "d", "requiresApproval": true},
            {"id": "c3", "name": "redis", "type": "redis", "host": "127.0.0.1", "port": 6379, "dbIndex": 2}
        ]);
        let list = parse_connections(&v).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].path.as_deref(), Some("/tmp/t.db"));
        assert!(!list[0].requires_approval);
        assert_eq!(list[1].db_type, "postgresql");
        assert_eq!(list[1].db_name.as_deref(), Some("d"));
        assert!(list[1].requires_approval);
        assert_eq!(list[2].db_index, Some(2));
        assert!(parse_connections(&json!({})).is_err());
    }

    #[test]
    fn result_parses_null_numbers_text_and_blob() {
        let v = json!({
            "success": true,
            "rows": [
                {"id": 1, "score": 3.5, "name": "中文", "note": null, "data": "deadbeef00"},
                {"id": 2, "score": null, "name": "", "note": "ok", "data": null}
            ]
        });
        let res = QueryResult::from_json(&v).unwrap();
        assert_eq!(res.columns, vec!["id", "score", "name", "note", "data"]);
        assert_eq!(res.rows.len(), 2);
        assert_eq!(res.cell_display(0, 0), "1");
        assert_eq!(res.cell_display(0, 1), "3.5");
        assert_eq!(res.cell_display(0, 2), "中文");
        assert_eq!(res.cell_display(0, 3), "NULL");
        assert!(res.cell_is_null(0, 3));
        assert_eq!(res.cell_display(0, 4), "BLOB(5 bytes) 0xdeadbeef00");
        assert!(res.cell_is_blob(0, 4));
        assert_eq!(res.cell_display(1, 1), "NULL");
        assert_eq!(res.cell_display(1, 4), "NULL");
    }

    #[test]
    fn empty_result_and_error_result() {
        let empty = QueryResult::from_json(&json!({"success": true, "rows": []})).unwrap();
        assert!(empty.columns.is_empty());
        assert!(empty.rows.is_empty());
        assert!(QueryResult::from_json(&json!({"success": false, "error": "SQL 语法错误"})).is_err());
    }

    #[test]
    fn structure_diff_helpers_classify_preview_and_script() {
        assert_eq!(diff_action("table_only_in_source"), "create");
        assert_eq!(diff_action("column_added"), "modify");
        assert_eq!(diff_action("column_modified"), "modify");
        assert_eq!(diff_action("index_removed"), "drop");
        assert_eq!(diff_action("unknown"), "noop");
        assert!(diff_sql_executable("ALTER TABLE t ADD COLUMN c INT;"));
        assert!(!diff_sql_executable("-- only exists in target"));
        assert!(!diff_sql_executable("   "));

        let diffs = vec![
            json!({
                "tableName": "users",
                "diffType": "column_added",
                "sourceValue": {"COLUMN_NAME": "email", "COLUMN_TYPE": "TEXT", "IS_NULLABLE": "YES"},
                "sql": "ALTER TABLE \"users\" ADD COLUMN \"email\" TEXT;"
            }),
            json!({
                "tableName": "old",
                "diffType": "table_only_in_target",
                "targetValue": "表 old 仅存在于目标数据库",
                "sql": "-- Table 'old' only exists in target"
            }),
        ];
        let preview = structure_ddl_preview(&diffs);
        assert!(preview.contains("ALTER TABLE \"users\" ADD COLUMN \"email\" TEXT;"));
        assert!(preview.contains("users · email TEXT"));
        assert!(!preview.contains("only exists in target"));

        let script = structure_deploy_script(&["CREATE TABLE a (id INTEGER);".to_string()]);
        assert!(script.contains("CREATE TABLE a (id INTEGER);"));
        assert_eq!(structure_deploy_script(&[]), "-- 没有需要执行的语句");

        let map = default_field_mapping(
            &["src_id".to_string(), "NAME".to_string(), "extra".to_string()],
            &["id".to_string(), "name".to_string()],
        );
        assert_eq!(map, vec![("src_id".to_string(), "".to_string()), ("NAME".to_string(), "name".to_string()), ("extra".to_string(), "".to_string())]);
    }

    #[test]
    fn data_diff_helpers_format_key_summary_and_preview() {
        let ins = json!({
            "tableName": "items", "diffType": "insert",
            "primaryKey": {"id": 1},
            "sourceRow": {"id": 1, "title": "Alpha"}
        });
        assert_eq!(data_diff_key_label(&ins), "id=1");
        assert_eq!(data_diff_summary(&ins), "id=1, title=Alpha");
        assert_eq!(
            data_diff_preview_sql(&ins),
            "INSERT INTO \"items\" (\"id\", \"title\") VALUES (1, 'Alpha');"
        );
        let upd = json!({
            "tableName": "items", "diffType": "update",
            "primaryKey": {"id": 1},
            "sourceRow": {"id": 1, "title": "New"},
            "targetRow": {"id": 1, "title": "Old"}
        });
        assert_eq!(data_diff_summary(&upd), "title: Old → New");
        assert_eq!(
            data_diff_preview_sql(&upd),
            "UPDATE \"items\" SET \"title\" = 'New' WHERE \"id\" = 1;"
        );
        let del = json!({
            "tableName": "items", "diffType": "delete",
            "primaryKey": {"id": 3},
            "targetRow": {"id": 3, "title": "Old"}
        });
        assert_eq!(data_diff_key_label(&del), "id=3");
        assert_eq!(data_diff_preview_sql(&del), "DELETE FROM \"items\" WHERE \"id\" = 3;");
        // SQL 值中的单引号转义
        let quote_row = json!({
            "tableName": "t", "diffType": "insert",
            "primaryKey": {"id": 2},
            "sourceRow": {"id": 2, "name": "O'Brien"}
        });
        assert!(data_diff_preview_sql(&quote_row).contains("'O''Brien'"));
    }

    #[test]
    fn limit_protection_skips_existing_limit_and_non_select() {
        let (sql, limited) = enforce_select_limit("SELECT * FROM big_rows", 1000);
        assert_eq!(sql, "SELECT * FROM big_rows LIMIT 1000");
        assert!(limited);

        let (sql, limited) = enforce_select_limit("select id from t;", 500);
        assert_eq!(sql, "select id from t LIMIT 500");
        assert!(limited);

        let (sql, limited) = enforce_select_limit("SELECT * FROM t LIMIT 10", 1000);
        assert_eq!(sql, "SELECT * FROM t LIMIT 10");
        assert!(!limited);

        // 字符串字面量里的 "limit" 不算真正 LIMIT
        let (sql, limited) = enforce_select_limit("SELECT 'limit' AS label FROM t", 1000);
        assert!(limited, "sql={}", sql);

        let (sql, limited) = enforce_select_limit("PRAGMA table_info(t)", 1000);
        assert_eq!(sql, "PRAGMA table_info(t)");
        assert!(!limited);
    }
}
