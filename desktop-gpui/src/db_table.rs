//! dbx 对齐的数据库页纯逻辑：表数据分页/筛选/主键、结构/索引/DDL、多语句拆分、
//! 表/视图/列名解析与 SQL 自动补全。无 GPUI 依赖，便于单测。
//!
//! 所有解析都紧贴 `supertool_core::commands_database` 的实际返回结构；
//! 任何失败都要返回明确错误，绝不静默退化成空结果/全量。

use super::db_sql::{SchemaColumn, check_read_only_sql, strip_strings_and_comments};
use super::db_state::{CellValue, QueryResult};
use serde_json::{Value, json};

/// 表结构弹窗中的列元信息（dbx 结构面板：列名/类型/可空/主键/默认值）。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct StructColumn {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub pk: bool,
    pub default_value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct StructIndex {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

impl StructColumn {
    pub fn to_schema_column(&self) -> SchemaColumn {
        SchemaColumn {
            name: self.name.clone(),
            type_name: self.type_name.clone(),
            pk: self.pk,
            nullable: self.nullable,
        }
    }
}

fn obj_str<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    for k in keys {
        if let Some(v) = obj.get(*k)
            && let Some(s) = v.as_str()
        {
            return Some(s);
        }
    }
    None
}

fn obj_bool(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<bool> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(b) = v.as_bool() {
                return Some(b);
            }
            if let Some(n) = v.as_i64() {
                return Some(n != 0);
            }
        }
    }
    None
}

fn default_value_to_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// 解析 `db_get_table_structure` 的返回（SQLite/MySQL/PostgreSQL 三种行形状）。
pub fn parse_structure_response(value: &Value, db_type: &str) -> Result<(Vec<StructColumn>, Vec<StructIndex>), String> {
    if value.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("读取表结构失败")
            .to_string());
    }
    let rows = value
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| "表结构返回缺少 rows 数组".to_string())?;
    let mut columns = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(obj) = row.as_object() else { continue };
        let name = obj_str(obj, &["COLUMN_NAME", "name", "Field", "column_name"])
            .unwrap_or_default()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let type_name = obj_str(obj, &["COLUMN_TYPE", "type", "Type", "data_type", "TYPE"])
            .unwrap_or_default()
            .to_string();
        let nullable = if let Some(s) = obj_str(obj, &["IS_NULLABLE", "Null", "is_nullable"]) {
            !s.eq_ignore_ascii_case("NO")
        } else if let Some(s) = obj_str(obj, &["nullable"]) {
            !(s == "false" || s == "0")
        } else {
            obj_bool(obj, &["nullable", "notnull"]).map(|b| {
                // SQLite PRAGMA 原始行没有 IS_NULLABLE，notnull=1 表示不可空
                if obj.get("notnull").is_some() { !b } else { b }
            }).unwrap_or(true)
        };
        let pk = if let Some(s) = obj_str(obj, &["COLUMN_KEY", "Key", "pk"]) {
            if s.eq_ignore_ascii_case("PRI") || s == "1" || s.eq_ignore_ascii_case("true") {
                true
            } else if let Ok(n) = s.parse::<i64>() {
                n > 0
            } else {
                false
            }
        } else {
            obj_bool(obj, &["pk"]).unwrap_or(false)
        };
        let default_value = default_value_to_string(
            obj.get("COLUMN_DEFAULT")
                .or_else(|| obj.get("Default"))
                .or_else(|| obj.get("default"))
                .or_else(|| obj.get("dflt_value")),
        );
        columns.push(StructColumn {
            name,
            type_name,
            nullable,
            pk,
            default_value,
        });
    }

    let mut indexes: Vec<StructIndex> = Vec::new();
    if let Some(idx_arr) = value.get("indexes").and_then(Value::as_array) {
        let is_mysql_show_index = db_type.eq_ignore_ascii_case("mysql")
            || idx_arr.first().and_then(Value::as_object).is_some_and(|o| o.contains_key("Key_name"));
        if is_mysql_show_index {
            // SHOW INDEX: 每列索引一行，按 Key_name 聚合并按 Seq_in_index 排序
            let mut order: Vec<String> = Vec::new();
            let mut grouped: Vec<(String, bool, Vec<(i64, String)>)> = Vec::new();
            for row in idx_arr {
                let Some(obj) = row.as_object() else { continue };
                let name = obj_str(obj, &["Key_name", "name"]).unwrap_or_default().to_string();
                if name.is_empty() {
                    continue;
                }
                let col = obj_str(obj, &["Column_name", "columns"]).unwrap_or_default().to_string();
                let seq = obj.get("Seq_in_index").and_then(Value::as_i64).unwrap_or(0);
                let non_unique = obj.get("Non_unique").and_then(Value::as_i64).unwrap_or(1);
                if let Some(pos) = grouped.iter().position(|(n, _, _)| n == &name) {
                    grouped[pos].2.push((seq, col));
                } else {
                    order.push(name.clone());
                    grouped.push((name, non_unique == 0, vec![(seq, col)]));
                }
            }
            for name in order {
                if let Some(pos) = grouped.iter().position(|(n, _, _)| n.as_str() == name.as_str()) {
                    let (_, unique, mut cols) = grouped.remove(pos);
                    cols.sort_by_key(|(seq, _)| *seq);
                    indexes.push(StructIndex {
                        name,
                        columns: cols.into_iter().map(|(_, c)| c).filter(|c| !c.is_empty()).collect(),
                        unique,
                    });
                }
            }
        } else {
            for row in idx_arr {
                let Some(obj) = row.as_object() else { continue };
                let name = obj_str(obj, &["name", "index_name", "Key_name"]).unwrap_or_default().to_string();
                if name.is_empty() {
                    continue;
                }
                let cols = match obj.get("columns") {
                    Some(Value::Array(arr)) => arr
                        .iter()
                        .map(|v| match v {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .collect::<Vec<_>>(),
                    Some(Value::String(s)) => s
                        .trim_matches(|c| c == '{' || c == '}' || c == '[' || c == ']')
                        .split(',')
                        .map(|s| s.trim().trim_matches('"').to_string())
                        .filter(|s| !s.is_empty())
                        .collect(),
                    _ => Vec::new(),
                };
                let unique = obj_bool(obj, &["isUnique", "is_unique", "unique", "is_primary"])
                    .unwrap_or(false);
                indexes.push(StructIndex { name, columns: cols, unique });
            }
        }
    }
    Ok((columns, indexes))
}

/// 解析 `db_get_tables` / `db_get_views` 返回的表名/视图名列表（首列值）。
pub fn parse_object_names(value: &Value) -> Result<Vec<String>, String> {
    if value.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("读取对象列表失败")
            .to_string());
    }
    let rows = value
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| "对象列表缺少 rows 数组".to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let name = match row {
            Value::Object(obj) => {
                obj.get("name")
                    .or_else(|| obj.get("table_name"))
                    .or_else(|| obj.get("TABLE_NAME"))
                    .or_else(|| obj.get("Tables_in_db"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        obj.values()
                            .find_map(|v| v.as_str().map(str::to_string))
                    })
            }
            other => other.as_str().map(str::to_string),
        };
        if let Some(name) = name
            && !name.is_empty()
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    Ok(out)
}

/// 解析主键列列表（`db_get_table_primary_keys`：rows [{name: ...}] 或首列字符串）。
pub fn parse_primary_keys(value: &Value) -> Vec<String> {
    value
        .get("rows")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| match r {
                    Value::Object(obj) => obj
                        .get("name")
                        .or_else(|| obj.get("COLUMN_NAME"))
                        .and_then(Value::as_str)
                        .or_else(|| obj.values().find_map(|v| v.as_str()))
                        .map(str::to_string),
                    Value::String(s) => Some(s.clone()),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `db_get_table_data_filtered` / `db_get_table_data` 返回：结果表 + 总行数。
pub fn parse_table_page(value: &Value) -> Result<(QueryResult, Option<u64>), String> {
    let total = value
        .get("total")
        .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|n| n.max(0) as u64)));
    let result = QueryResult::from_json(value)?;
    Ok((result, total))
}

/// 解析 CREATE TABLE DDL（`db_get_create_sql`）。失败时返回明确错误，不伪造 DDL。
pub fn extract_create_sql(value: &Value) -> Result<String, String> {
    if value.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("读取 DDL 失败")
            .to_string());
    }
    let rows = value
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| "DDL 返回缺少 rows 数组".to_string())?;
    let first = rows.first().ok_or_else(|| "DDL 行为空".to_string())?;
    if let Some(obj) = first.as_object() {
        for key in ["Create Table", "CREATE TABLE", "sql", "create_statement", "ddl"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return Ok(s.to_string());
            }
        }
        // MySQL/PG 列名可能不同：取最长字符串（CREATE TABLE 通常最长）
        if let Some(s) = obj.values().filter_map(Value::as_str).max_by_key(|s| s.len()) {
            return Ok(s.to_string());
        }
    }
    if let Some(s) = first.as_str() {
        return Ok(s.to_string());
    }
    Err("DDL 内容为空".to_string())
}

/// 单元格值 -> JSON（用于主键/WHERE 定位；BLOB 以 hex 文本传递）。
pub fn cell_to_json(cell: &CellValue) -> Value {
    match cell {
        CellValue::Null => Value::Null,
        CellValue::Integer(i) => json!(i),
        CellValue::Real(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(f.to_string())),
        CellValue::Text(s) => Value::String(s.clone()),
        CellValue::BlobHex(hex) => Value::String(hex.clone()),
    }
}

/// 构造 `db_update_table_row` / `db_delete_table_row` 的定位对象。
/// 有主键时只用主键列；无主键时回退使用整行所有列（与 dbx 无主键行定位同义），
/// 返回值保证非空（否则调用方必须拒绝执行并提示）。
pub fn build_row_key(
    columns: &[String],
    row: &[CellValue],
    pk_names: &[String],
) -> Result<Value, String> {
    let use_pk: Vec<String> = if pk_names.is_empty() {
        columns.to_vec()
    } else {
        pk_names.to_vec()
    };
    if use_pk.is_empty() {
        return Err("无法定位行：表没有列信息".to_string());
    }
    let mut obj = serde_json::Map::new();
    for key in &use_pk {
        if let Some(idx) = columns.iter().position(|c| c == key)
            && let Some(cell) = row.get(idx)
        {
            obj.insert(key.clone(), cell_to_json(cell));
        }
    }
    if obj.is_empty() {
        return Err("无法定位行：主键列未在结果列中找到".to_string());
    }
    Ok(Value::Object(obj))
}

/// 更新单元格的 SET 值。
pub fn build_update_cell_values(column: &str, value: &str, is_null: bool) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert(
        column.to_string(),
        if is_null { Value::Null } else { Value::String(value.to_string()) },
    );
    Value::Object(obj)
}

/// 新增行表单的一列输入。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertFieldInput {
    pub column: String,
    pub value: String,
    pub is_null: bool,
}

/// 合并新增行表单：留空且未勾选 NULL = 使用数据库默认值（不写入该列）；
/// 勾选 NULL = 显式写入 NULL；全部跳过时返回明确错误。
pub fn build_insert_values(fields: &[InsertFieldInput]) -> Result<Value, String> {
    let mut obj = serde_json::Map::new();
    for field in fields {
        if field.is_null {
            obj.insert(field.column.clone(), Value::Null);
        } else if !field.value.is_empty() {
            obj.insert(field.column.clone(), Value::String(field.value.clone()));
        }
    }
    if obj.is_empty() {
        return Err("至少填写一个字段值，或勾选 NULL".to_string());
    }
    Ok(Value::Object(obj))
}

/// 表数据筛选栏可用操作（界面展示标签 -> core 期望的 operator）。
pub const FILTER_OPS: &[(&str, &str)] = &[
    ("包含 (LIKE)", "LIKE"),
    ("等于 (=)", "="),
    ("不等于 (!=)", "!="),
    ("大于 (>)", ">"),
    ("小于 (<)", "<"),
    ("大于等于 (>=)", ">="),
    ("小于等于 (<=)", "<="),
    ("为空 (IS NULL)", "IS NULL"),
    ("不为空 (IS NOT NULL)", "IS NOT NULL"),
];

pub fn filter_op_code(label: &str) -> &'static str {
    FILTER_OPS
        .iter()
        .find(|(l, _)| *l == label)
        .map(|(_, code)| *code)
        .unwrap_or("LIKE")
}

pub fn filter_op_needs_value(op: &str) -> bool {
    !matches!(op, "IS NULL" | "IS NOT NULL")
}

/// 构造 `db_get_table_data_filtered` 的 filters JSON；空条件返回 `[]`（= 无过滤）。
pub fn build_filters_json(column: Option<&str>, op: &str, value: &str) -> Value {
    let Some(col) = column.filter(|c| !c.trim().is_empty()) else {
        return json!([]);
    };
    let op_upper = op.trim().to_ascii_uppercase();
    if filter_op_needs_value(&op_upper) && value.is_empty() {
        return json!([]);
    }
    json!([{
        "column": col,
        "operator": op_upper,
        "value": value,
        "logic": "AND"
    }])
}

/// 拆分多条 SQL 语句：跳过字符串/引号标识符/注释里的分号，保留原始语句文本。
pub fn split_sql_statements(sql: &str) -> Vec<String> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i < len {
                if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if matches!(b, b'\'' | b'"' | b'`') {
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == quote {
                    if i + 1 < len && bytes[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b';' {
            push_statement(&mut out, &sql[start..i]);
            i += 1;
            start = i;
            continue;
        }
        i += 1;
    }
    if start < len {
        push_statement(&mut out, &sql[start..]);
    }
    out
}

fn push_statement(out: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if strip_strings_and_comments(trimmed).trim().is_empty() {
        return;
    }
    out.push(trimmed.to_string());
}

/// 多语句只读校验：全部为单条 SELECT/WITH 才允许批量执行；任意一条不通过都报错定位。
pub fn validate_readonly_statements(stmts: &[String]) -> Result<(), String> {
    for (i, stmt) in stmts.iter().enumerate() {
        if let Err(e) = check_read_only_sql(stmt) {
            return Err(format!("第 {} 条语句: {}", i + 1, e));
        }
    }
    Ok(())
}

/// 生成执行计划 SQL（只读 SELECT/WITH 才允许）。
pub fn explain_sql(db_type: &str, sql: &str) -> Result<String, String> {
    check_read_only_sql(sql)?;
    let inner = sql.trim().trim_end_matches(';').trim();
    if inner.is_empty() {
        return Err("SQL 不能为空".to_string());
    }
    let prefix = if db_type.eq_ignore_ascii_case("sqlite") {
        "EXPLAIN QUERY PLAN "
    } else {
        "EXPLAIN "
    };
    Ok(format!("{}{}", prefix, inner))
}

pub const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "AND", "OR", "NOT", "NULL", "IS", "IN", "LIKE",
    "ORDER", "BY", "GROUP", "HAVING", "LIMIT", "OFFSET", "JOIN", "LEFT", "RIGHT",
    "INNER", "OUTER", "ON", "AS", "DISTINCT", "COUNT", "SUM", "AVG", "MIN", "MAX",
    "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "VIEW",
    "INDEX", "DROP", "ALTER", "ADD", "COLUMN", "PRIMARY", "KEY", "FOREIGN",
    "REFERENCES", "PRAGMA", "EXPLAIN", "QUERY", "PLAN", "UNION", "ALL", "CASE",
    "WHEN", "THEN", "ELSE", "END", "ASC", "DESC", "WITH", "EXISTS", "BETWEEN",
    "NOT NULL", "DEFAULT", "UNIQUE", "INTEGER", "TEXT", "REAL", "BLOB",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionSuggestion {
    pub label: String,
    pub kind: &'static str,
    pub detail: String,
}

/// 当前光标处的标识符前缀（字节范围与文本），用于补全过滤。
pub fn word_prefix_at(text: &str, offset: usize) -> (usize, String, Option<String>) {
    let bytes = text.as_bytes();
    let off = offset.min(bytes.len());
    let mut start = off;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    let prefix = text[start..off].to_string();
    // 形如 "orders.st" 或 "orders." 的表限定补全：取 "." 前的标识符
    let mut qualifier: Option<String> = None;
    if start > 0 && bytes[start - 1] == b'.' {
        let q_end = start - 1;
        let mut q_start = q_end;
        while q_start > 0
            && (bytes[q_start - 1].is_ascii_alphanumeric()
                || bytes[q_start - 1] == b'_'
                || bytes[q_start - 1] == b'"')
        {
            q_start -= 1;
        }
        let q = text[q_start..q_end].trim_matches('"').to_string();
        if !q.is_empty() {
            qualifier = Some(q);
        }
    }
    (start, prefix, qualifier)
}

/// 计算 SQL 补全候选：表、视图、列（含表名限定）与关键字。
/// `columns` 为 `(table_name, column_name, type_name)`。
pub fn completion_candidates(
    text: &str,
    offset: usize,
    tables: &[String],
    views: &[String],
    columns: &[(String, String, String)],
) -> Vec<CompletionSuggestion> {
    let (_, prefix, qualifier) = word_prefix_at(text, offset);
    let need = prefix.to_ascii_lowercase();
    let mut out: Vec<CompletionSuggestion> = Vec::new();
    let mut push = |s: CompletionSuggestion, out: &mut Vec<CompletionSuggestion>| {
        let lower = s.label.to_ascii_lowercase();
        let matches = if let Some(q) = qualifier.as_ref() {
            // 限定表名时只给该表的列
            s.kind == "column"
                && s.detail.starts_with(&format!("表 {} ·", q))
                && (need.is_empty() || lower.starts_with(&need))
        } else if need.is_empty() {
            // 无前缀（手动触发）：给出常用关键字 + 表
            s.kind == "keyword" || s.kind == "table" || s.kind == "view"
        } else {
            lower.starts_with(&need) || lower.contains(&need)
        };
        if matches && !out.iter().any(|x| x.label == s.label && x.kind == s.kind) {
            out.push(s);
        }
    };
    if qualifier.is_none() {
        for kw in SQL_KEYWORDS {
            push(
                CompletionSuggestion {
                    label: (*kw).to_string(),
                    kind: "keyword",
                    detail: "SQL 关键字".to_string(),
                },
                &mut out,
            );
        }
        for t in tables {
            push(
                CompletionSuggestion { label: t.clone(), kind: "table", detail: "表".to_string() },
                &mut out,
            );
        }
        for v in views {
            push(
                CompletionSuggestion { label: v.clone(), kind: "view", detail: "视图".to_string() },
                &mut out,
            );
        }
    }
    for (table, col, ty) in columns {
        push(
            CompletionSuggestion {
                label: col.clone(),
                kind: "column",
                detail: if ty.is_empty() {
                    format!("表 {} · 列", table)
                } else {
                    format!("表 {} · 列 · {}", table, ty)
                },
            },
            &mut out,
        );
    }
    // 空前缀时表/视图/列优先于关键字；有前缀时按「前缀匹配 > 包含」且表/列优先于关键字
    let kind_rank = |kind: &str| match kind {
        "table" => 0,
        "view" => 1,
        "column" => 2,
        _ => 3,
    };
    out.sort_by_key(|s| {
        let prefix_rank = if need.is_empty() {
            0
        } else {
            let lower = s.label.to_ascii_lowercase();
            if lower.starts_with(&need) { 0 } else { 1 }
        };
        (prefix_rank, kind_rank(s.kind))
    });
    out.truncate(40);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sqlite_structure_and_indexes() {
        let v = json!({
            "success": true,
            "rows": [
                {"COLUMN_NAME":"id","COLUMN_TYPE":"INTEGER","IS_NULLABLE":"NO","COLUMN_DEFAULT":null,"COLUMN_KEY":"PRI"},
                {"COLUMN_NAME":"name","COLUMN_TYPE":"TEXT","IS_NULLABLE":"YES","COLUMN_DEFAULT":"'x'","COLUMN_KEY":""}
            ],
            "indexes": [
                {"name":"idx_users_name","columns":["name"],"isUnique":false,"isPrimary":false},
                {"name":"sqlite_autoindex_users_1","columns":["id"],"isUnique":true,"isPrimary":false}
            ]
        });
        let (cols, idxs) = parse_structure_response(&v, "sqlite").unwrap();
        assert_eq!(cols.len(), 2);
        assert!(cols[0].pk && !cols[0].nullable);
        assert_eq!(cols[1].default_value, "'x'");
        assert!(cols[1].nullable);
        assert_eq!(idxs.len(), 2);
        assert!(!idxs[0].unique);
        assert!(idxs[1].unique);
        assert_eq!(idxs[1].columns, vec!["id"]);
    }

    #[test]
    fn parses_mysql_structure_index_rows() {
        let v = json!({
            "success": true,
            "rows": [
                {"COLUMN_NAME":"id","COLUMN_TYPE":"bigint","IS_NULLABLE":"NO","COLUMN_DEFAULT":null,"COLUMN_KEY":"PRI"},
                {"COLUMN_NAME":"email","COLUMN_TYPE":"varchar(255)","IS_NULLABLE":"YES","COLUMN_DEFAULT":null,"COLUMN_KEY":"UNI"}
            ],
            "indexes": [
                {"Key_name":"PRIMARY","Column_name":"id","Non_unique":0,"Seq_in_index":1},
                {"Key_name":"idx_email","Column_name":"email","Non_unique":1,"Seq_in_index":1}
            ]
        });
        let (cols, idxs) = parse_structure_response(&v, "mysql").unwrap();
        assert_eq!(cols[0].pk, true);
        assert!(!cols[1].pk);
        assert_eq!(idxs.len(), 2);
        assert_eq!(idxs[0].name, "PRIMARY");
        assert!(idxs[0].unique);
        assert_eq!(idxs[1].columns, vec!["email"]);
    }

    #[test]
    fn parse_structure_error_is_explicit() {
        let v = json!({"success": false, "error": "Unsupported database type"});
        assert!(parse_structure_response(&v, "redis").unwrap_err().contains("Unsupported"));
    }

    #[test]
    fn parses_object_names_and_primary_keys() {
        let tables = json!({"success": true, "rows": [{"name":"orders"},{"name":"users"}]});
        assert_eq!(parse_object_names(&tables).unwrap(), vec!["orders", "users"]);
        let views = json!({"success": true, "rows": [{"name":"v_users"}]});
        assert_eq!(parse_object_names(&views).unwrap(), vec!["v_users"]);
        let pks = json!({"success": true, "rows": [{"name":"id"},{"name":"tenant"}]});
        assert_eq!(parse_primary_keys(&pks), vec!["id", "tenant"]);
        assert!(parse_object_names(&json!({"success": false, "error":"boom"})).is_err());
    }

    #[test]
    fn parses_table_page_with_total() {
        let v = json!({
            "success": true,
            "total": 42,
            "rows": [{"id": 1, "name": "a"}, {"id": 2, "name": null}]
        });
        let (res, total) = parse_table_page(&v).unwrap();
        assert_eq!(total, Some(42));
        assert_eq!(res.columns, vec!["id", "name"]);
        assert_eq!(res.rows.len(), 2);
        assert!(res.cell_is_null(1, 1));
        // 失败返回必须报错，不能当空页
        assert!(parse_table_page(&json!({"success": false, "error":"no such table: x"})).is_err());
    }

    #[test]
    fn extracts_ddl_or_explicit_error() {
        let v = json!({"success": true, "rows": [{"Create Table": "CREATE TABLE users (id INTEGER PRIMARY KEY)"}]});
        assert!(extract_create_sql(&v).unwrap().contains("CREATE TABLE users"));
        assert_eq!(
            extract_create_sql(&json!({"success": false, "error": "PostgreSQL: use pg_dump for CREATE TABLE SQL"}))
                .unwrap_err(),
            "PostgreSQL: use pg_dump for CREATE TABLE SQL"
        );
        assert!(extract_create_sql(&json!({"success": true, "rows": []})).is_err());
    }

    #[test]
    fn builds_row_key_with_pk_and_fallback() {
        let cols = vec!["id".to_string(), "name".to_string()];
        let row = vec![CellValue::Integer(7), CellValue::Text("alice".into())];
        let key = build_row_key(&cols, &row, &["id".to_string()]).unwrap();
        assert_eq!(key, json!({"id": 7}));
        let fallback = build_row_key(&cols, &row, &[]).unwrap();
        assert_eq!(fallback, json!({"id": 7, "name": "alice"}));
        // 主键列不在结果列中必须报错，不能用错列定位更新
        assert!(build_row_key(&cols, &row, &["missing".to_string()]).is_err());
    }

    #[test]
    fn builds_update_and_insert_values() {
        assert_eq!(build_update_cell_values("name", "bob", false), json!({"name": "bob"}));
        assert_eq!(build_update_cell_values("name", "ignored", true), json!({"name": null}));
        let fields = vec![
            InsertFieldInput { column: "id".into(), value: "".into(), is_null: false },
            InsertFieldInput { column: "name".into(), value: "bob".into(), is_null: false },
            InsertFieldInput { column: "note".into(), value: "".into(), is_null: true },
        ];
        assert_eq!(build_insert_values(&fields).unwrap(), json!({"name":"bob","note":null}));
        let empty = vec![InsertFieldInput { column: "id".into(), value: "".into(), is_null: false }];
        assert!(build_insert_values(&empty).is_err());
    }

    #[test]
    fn builds_filter_json_by_operator() {
        assert_eq!(build_filters_json(Some("name"), "LIKE", "ali"), json!([{"column":"name","operator":"LIKE","value":"ali","logic":"AND"}]));
        assert_eq!(build_filters_json(Some("name"), "IS NULL", ""), json!([{"column":"name","operator":"IS NULL","value":"","logic":"AND"}]));
        // 值操作缺值 -> 无过滤（不误过滤）；空列 -> 无过滤
        assert_eq!(build_filters_json(Some("name"), "=", ""), json!([]));
        assert_eq!(build_filters_json(None, "LIKE", "x"), json!([]));
        assert_eq!(filter_op_code("为空 (IS NULL)"), "IS NULL");
        assert!(!filter_op_needs_value("IS NOT NULL"));
    }

    #[test]
    fn splits_statements_respecting_strings_and_comments() {
        let sql = "SELECT 1; SELECT ';' AS x; -- c;\nSELECT 2;";
        let stmts = split_sql_statements(sql);
        assert_eq!(stmts, vec!["SELECT 1", "SELECT ';' AS x", "-- c;\nSELECT 2"]);
        assert!(validate_readonly_statements(&stmts).is_ok());
        // 写语句混入多语句必须被校验拦截
        let bad = split_sql_statements("SELECT 1; DELETE FROM t");
        assert!(validate_readonly_statements(&bad).is_err());
        assert!(split_sql_statements("  ; -- only comment\n").is_empty());
    }

    #[test]
    fn builds_explain_plan_only_for_readonly() {
        assert_eq!(explain_sql("sqlite", "SELECT * FROM t;").unwrap(), "EXPLAIN QUERY PLAN SELECT * FROM t");
        assert_eq!(explain_sql("mysql", "SELECT 1").unwrap(), "EXPLAIN SELECT 1");
        assert!(explain_sql("sqlite", "DELETE FROM t").is_err());
    }

    #[test]
    fn completion_candidates_cover_tables_columns_keywords() {
        let tables = vec!["orders".to_string()];
        let views = vec!["v_orders".to_string()];
        let cols = vec![
            ("orders".to_string(), "order_no".to_string(), "TEXT".to_string()),
            ("orders".to_string(), "status".to_string(), "TEXT".to_string()),
        ];
        let sql = "SELECT ord";
        let out = completion_candidates(sql, sql.len(), &tables, &views, &cols);
        assert!(out.iter().any(|s| s.kind == "column" && s.label == "order_no"));
        // 表限定补全：orders.st -> 只补该表列
        let sql2 = "SELECT orders.st";
        let out2 = completion_candidates(sql2, sql2.len(), &tables, &views, &cols);
        assert_eq!(out2.len(), 1);
        assert_eq!(out2[0].label, "status");
        // 关键字
        let sql3 = "sel";
        let out3 = completion_candidates(sql3, sql3.len(), &tables, &views, &cols);
        assert!(out3.iter().any(|s| s.label == "SELECT" && s.kind == "keyword"));
        // 空前缀手动触发给出表/视图/关键字
        let out4 = completion_candidates("SELECT ", 7, &tables, &views, &cols);
        assert!(out4.iter().any(|s| s.label == "orders"));
        assert!(out4.iter().any(|s| s.label == "v_orders"));
    }
}
