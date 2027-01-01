//! database 命令层下沉：51 个 db_* 命令 + 24 个 helper + connect_sqlite。
//!
//! 自 `tauri/src/commands/database.rs` 整体下沉，让 GUI（tauri 薄壳）与
//! webserver / CLI（gen_verbatim 逐字复用）共享同一份业务实现。
//! 桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值）逐字节不变。

#![allow(dead_code)] // S5 回归后删除（见 deliverables/software-company/database-sink-design.md §4）

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::collections::HashMap;
use tokio::sync::Mutex as TokioMutex; // 保留：与原文件 import 一致，避免误删

// Native database drivers（GUI 特有逻辑仍直接使用这些类型）
use mysql_async::{Pool as MySqlPool, prelude::Queryable};
use redis::aio::MultiplexedConnection as RedisConn;

// 连接类型/连接池/建连/查询/行转 JSON 统一来自 core::db_pool
use crate::db_pool::{
    connect_mysql, connect_postgres, connect_redis, execute_mysql_query, execute_postgres_query,
    execute_redis_command, execute_sqlite_query, pg_escape_literal, pg_qualify_table, pg_split_schema_table,
    redis_value_to_json, DbConnection, DbConnectionConfig, CONNECTION_POOL, REDIS_CONFIGS,
    REDIS_DB_CONNS, redis_conn_for,
};
use crate::es::{EsClient, ES_POOL};

/// 结构对比进度回调。tauri 薄壳注入 `AppHandle::emit` 的转发闭包；
/// webserver 注入 WS 广播闭包；CLI 传 `None` 直接静默。
pub type ProgressSink = Option<std::sync::Arc<dyn Fn(u64, u64, &str) + Send + Sync>>;


// ============ MySQL ============
// connect_mysql / execute_mysql_query / mysql_rows_to_json 已下沉 core（见文件头 use）。

/// 取 MySQL 表的列元数据：列名 → (数据类型, 是否可空)。查不到返回空表（退回原有拼接方式）。
pub(crate) async fn mysql_column_meta(
    pool: &MySqlPool,
    db_name: Option<&str>,
    table: &str,
) -> HashMap<String, (String, bool)> {
    let schema_cond = match db_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => format!("TABLE_SCHEMA = '{}'", s.replace('\'', "''")),
        None => "TABLE_SCHEMA = DATABASE()".to_string(),
    };
    let sql = format!(
        "SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE FROM information_schema.COLUMNS WHERE {} AND TABLE_NAME = '{}'",
        schema_cond,
        table.replace('\'', "''")
    );
    let mut meta = HashMap::new();
    let rows = match execute_mysql_query(pool, &sql).await {
        Ok(v) => v.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default(),
        Err(e) => {
            log::warn!("[db] 读取列元数据失败，退回原样拼接: {}", e);
            return meta;
        }
    };
    // information_schema 列名大小写随 MySQL 版本/配置变化，取值时两种都试
    let cell = |row: &serde_json::Value, col: &str| -> Option<String> {
        row.get(col)
            .or_else(|| row.get(&col.to_lowercase()))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    };
    for row in rows {
        let name = match cell(&row, "COLUMN_NAME") {
            Some(n) => n,
            None => continue,
        };
        let ty = cell(&row, "DATA_TYPE").unwrap_or_default().to_lowercase();
        let nullable = cell(&row, "IS_NULLABLE")
            .unwrap_or_else(|| "YES".to_string())
            .eq_ignore_ascii_case("yes");
        meta.insert(name, (ty, nullable));
    }
    meta
}

/// 按列类型生成 SQL 字面量。空串写进数值/时间列会被 MySQL 判成
/// `Truncated incorrect DOUBLE value: ''`（ERROR 1292），这里改成：可空列 → NULL，
/// 非空列 → 直接给出看得懂的错误。
pub(crate) fn mysql_literal(
    col: &str,
    meta: &HashMap<String, (String, bool)>,
    v: &serde_json::Value,
) -> Result<String, String> {
    if let serde_json::Value::String(s) = v {
        if s.trim().is_empty() {
            if let Some((ty, nullable)) = meta.get(col) {
                let typed = matches!(
                    ty.as_str(),
                    "tinyint"
                        | "smallint"
                        | "mediumint"
                        | "int"
                        | "integer"
                        | "bigint"
                        | "decimal"
                        | "numeric"
                        | "float"
                        | "double"
                        | "real"
                        | "bit"
                        | "year"
                        | "date"
                        | "datetime"
                        | "timestamp"
                        | "time"
                );
                if typed {
                    if *nullable {
                        return Ok("NULL".to_string());
                    }
                    return Err(format!(
                        "列 `{}` 是 {} 类型且不允许为空，请填写有效值",
                        col, ty
                    ));
                }
            }
        }
    }
    Ok(match v {
        serde_json::Value::Null => "NULL".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        _ => v.to_string(),
    })
}

// Internal helper (not a Tauri command)
pub(crate) async fn get_conn_type(id: &str) -> String {
    let pool = CONNECTION_POOL.lock().await;
    match pool.get(id) {
        Some(DbConnection::MySql(_)) => "mysql".to_string(),
        Some(DbConnection::Postgres(_)) => "postgresql".to_string(),
        Some(DbConnection::Sqlite(_)) => "sqlite".to_string(),
        _ => "mysql".to_string(),
    }
}

/// Quote identifier based on database type
pub(crate) fn quote_ident(name: &str, db_type: &str) -> String {
    match db_type {
        "postgresql" => format!("\"{}\"", name.replace('"', "\"\"")),
        "sqlite" => format!("\"{}\"", name.replace('"', "\"\"")),
        _ => format!("`{}`", name.replace('`', "``")),
    }
}

fn index_name_of(row: &serde_json::Value) -> String {
    row.get("Key_name")
        .or_else(|| row.get("index_name"))
        .or_else(|| row.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn index_unique_of(row: &serde_json::Value) -> bool {
    if let Some(v) = row.get("Non_unique") {
        return v.as_i64().map(|n| n == 0).unwrap_or(false);
    }
    for key in ["is_unique", "isUnique", "unique"] {
        if let Some(v) = row.get(key) {
            if let Some(b) = v.as_bool() {
                return b;
            }
            if let Some(n) = v.as_i64() {
                return n != 0;
            }
        }
    }
    false
}

fn columns_from_index_row(row: &serde_json::Value) -> String {
    for key in ["columns", "column_names"] {
        if let Some(v) = row.get(key) {
            if let Some(arr) = v.as_array() {
                let cols: Vec<String> = arr
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect();
                return cols.join(",");
            }
            if let Some(s) = v.as_str() {
                return s.trim().to_string();
            }
        }
    }
    String::new()
}

/// Group index metadata from MySQL SHOW INDEX / PG pg_index / SQLite PRAGMA index_list
/// into `{ name, unique, columns }` objects.
pub(crate) fn group_indexes(
    indexes: &[serde_json::Value],
) -> std::collections::HashMap<String, serde_json::Value> {
    let mut map: std::collections::HashMap<String, Vec<serde_json::Value>> =
        std::collections::HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for idx in indexes {
        let name = index_name_of(idx);
        if name.is_empty() {
            continue;
        }
        let key = name.to_lowercase();
        if !map.contains_key(&key) {
            order.push(key.clone());
        }
        map.entry(key).or_default().push(idx.clone());
    }

    let mut result = std::collections::HashMap::new();
    for key in order {
        let rows = map.remove(&key).unwrap_or_default();
        if rows.is_empty() {
            continue;
        }
        let first = &rows[0];
        let name = index_name_of(first);
        let is_unique = index_unique_of(first);
        // MySQL returns one row per column with Seq_in_index; PG/SQLite return one
        // row per index with a columns array (or comma string).
        let mut col_rows: Vec<(i64, String)> = rows
            .iter()
            .filter_map(|r| {
                let col = r
                    .get("Column_name")
                    .or_else(|| r.get("column_name"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                col.map(|c| {
                    (
                        r.get("Seq_in_index").and_then(|v| v.as_i64()).unwrap_or(1),
                        c,
                    )
                })
            })
            .collect();
        let col_str = if !col_rows.is_empty() {
            col_rows.sort_by_key(|(seq, _)| *seq);
            col_rows
                .into_iter()
                .map(|(_, c)| c)
                .collect::<Vec<_>>()
                .join(",")
        } else {
            columns_from_index_row(first)
        };
        let is_primary = first
            .get("is_primary")
            .or_else(|| first.get("isPrimary"))
            .map(|v| {
                v.as_bool()
                    .or_else(|| v.as_i64().map(|n| n != 0))
                    .unwrap_or(false)
            })
            .unwrap_or(false);

        result.insert(
            key,
            serde_json::json!({
                "name": name,
                "unique": is_unique,
                "columns": col_str,
                "primary": is_primary
            }),
        );
    }
    result
}

fn split_index_columns(cols: &str) -> Vec<String> {
    cols.split(',')
        .map(|s| s.trim().trim_matches('`').trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub(crate) fn create_index_sql(
    name: &str,
    table: &str,
    cols: &str,
    unique: bool,
    db_type: &str,
) -> String {
    let col_list = split_index_columns(cols)
        .iter()
        .map(|c| quote_ident(c, db_type))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "CREATE {}INDEX {} ON {} ({});",
        if unique { "UNIQUE " } else { "" },
        quote_ident(name, db_type),
        quote_ident(table, db_type),
        col_list
    )
}

pub(crate) fn drop_index_sql(name: &str, table: &str, db_type: &str) -> String {
    match db_type {
        "mysql" => format!(
            "DROP INDEX {} ON {};",
            quote_ident(name, "mysql"),
            quote_ident(table, "mysql")
        ),
        _ => format!("DROP INDEX IF EXISTS {};", quote_ident(name, db_type)),
    }
}

/// SQLite 不支持 ALTER COLUMN；用「重命名旧表 → 按源结构建新表 → 拷贝共有列 → 删旧表 →
/// 重建源索引」在单事务内完成表重建，使类型/NULL/默认值差异真实落到目标库。
pub(crate) fn sqlite_rebuild_table_sql(
    table: &str,
    src_cols: &[serde_json::Value],
    src_indexes: &[serde_json::Value],
    tgt_cols: &[serde_json::Value],
) -> String {
    let safe: String = table
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    let tmp = format!("__lite_sync_old_{}", safe);
    let create = generate_create_table_sql_with_type(table, src_cols, "sqlite");
    let tgt_lower: std::collections::HashSet<String> = tgt_cols
        .iter()
        .filter_map(|c| {
            c.get("COLUMN_NAME")
                .and_then(|v| v.as_str())
                .map(|s| s.to_lowercase())
        })
        .collect();
    let copy_cols: Vec<String> = src_cols
        .iter()
        .filter_map(|c| c.get("COLUMN_NAME").and_then(|v| v.as_str()))
        .filter(|n| tgt_lower.contains(&n.to_lowercase()))
        .map(|n| quote_ident(n, "sqlite"))
        .collect();

    let mut parts: Vec<String> = vec![
        format!("DROP TABLE IF EXISTS {};", quote_ident(&tmp, "sqlite")),
        format!(
            "ALTER TABLE {} RENAME TO {};",
            quote_ident(table, "sqlite"),
            quote_ident(&tmp, "sqlite")
        ),
        format!("{};", create.trim_end_matches(';').trim_end_matches('\n')),
    ];
    if !copy_cols.is_empty() {
        let list = copy_cols.join(", ");
        parts.push(format!(
            "INSERT INTO {} ({}) SELECT {} FROM {};",
            quote_ident(table, "sqlite"),
            list,
            list,
            quote_ident(&tmp, "sqlite")
        ));
    }
    parts.push(format!("DROP TABLE {};", quote_ident(&tmp, "sqlite")));
    let grouped = group_indexes(src_indexes);
    let mut idx_list: Vec<(String, serde_json::Value)> = grouped.into_iter().collect();
    idx_list.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, idx) in idx_list {
        let name = idx.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if name.is_empty() || name.to_lowercase().starts_with("sqlite_autoindex_") {
            continue;
        }
        if name.eq_ignore_ascii_case("PRIMARY") {
            continue;
        }
        let cols = idx.get("columns").and_then(|v| v.as_str()).unwrap_or("");
        if cols.is_empty() {
            continue;
        }
        let unique = idx.get("unique").and_then(|v| v.as_bool()).unwrap_or(false);
        parts.push(create_index_sql(name, table, cols, unique, "sqlite"));
    }
    parts.join("\n")
}

/// Extract primary key column names from information_schema columns (COLUMN_KEY = 'PRI')
pub(crate) fn extract_primary_keys(cols: &[serde_json::Value]) -> Vec<String> {
    let mut pks: Vec<(i64, String)> = cols
        .iter()
        .filter_map(|c| {
            let key = c.get("COLUMN_KEY").and_then(|v| v.as_str()).unwrap_or("");
            if key == "PRI" {
                let name = c
                    .get("COLUMN_NAME")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let pos = c
                    .get("ORDINAL_POSITION")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                Some((pos, name))
            } else {
                None
            }
        })
        .collect();
    pks.sort_by_key(|(pos, _)| *pos);
    pks.into_iter().map(|(_, name)| name).collect()
}

/// Generate CREATE TABLE SQL from information_schema column data
pub(crate) fn generate_create_table_sql(table: &str, cols: &[serde_json::Value]) -> String {
    generate_create_table_sql_with_type(table, cols, "mysql")
}

pub(crate) fn generate_create_table_sql_with_type(
    table: &str,
    cols: &[serde_json::Value],
    db_type: &str,
) -> String {
    let mut col_defs: Vec<String> = Vec::new();
    let mut primary_keys: Vec<String> = Vec::new();

    for col in cols {
        let name = col
            .get("COLUMN_NAME")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let raw_type = col
            .get("COLUMN_TYPE")
            .and_then(|v| v.as_str())
            .unwrap_or("TEXT");
        let col_type = if raw_type.trim().is_empty() { "TEXT" } else { raw_type };
        let nullable = col
            .get("IS_NULLABLE")
            .and_then(|v| v.as_str())
            .unwrap_or("YES");
        let default = col.get("COLUMN_DEFAULT");
        let extra = col.get("EXTRA").and_then(|v| v.as_str()).unwrap_or("");
        let comment = col
            .get("COLUMN_COMMENT")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let key = col.get("COLUMN_KEY").and_then(|v| v.as_str()).unwrap_or("");

        let mut def = format!("  {} {}", quote_ident(name, db_type), col_type);
        if nullable == "NO" {
            def.push_str(" NOT NULL");
        }
        if let Some(d) = default {
            if !d.is_null() {
                def.push_str(&format!(" DEFAULT {}", d));
            }
        }
        if !extra.is_empty() {
            def.push_str(&format!(" {}", extra));
        }
        if db_type == "mysql" && !comment.is_empty() {
            def.push_str(&format!(" COMMENT '{}'", comment.replace('\'', "''")));
        }
        col_defs.push(def);

        if key == "PRI" {
            primary_keys.push(quote_ident(name, db_type));
        }
    }

    if !primary_keys.is_empty() {
        col_defs.push(format!("  PRIMARY KEY ({})", primary_keys.join(", ")));
    }

    let mut sql = format!(
        "CREATE TABLE {} (\n{}\n);",
        quote_ident(table, db_type),
        col_defs.join(",\n")
    );

    // PostgreSQL: add COMMENT ON statements separately
    if db_type == "postgresql" {
        let table_ref = quote_ident(table, db_type);
        let comments: Vec<String> = cols
            .iter()
            .filter_map(|c| {
                let name = c.get("COLUMN_NAME").and_then(|v| v.as_str())?;
                let comment = c.get("COLUMN_COMMENT").and_then(|v| v.as_str())?;
                if comment.is_empty() {
                    return None;
                }
                Some(format!(
                    "COMMENT ON COLUMN {}.{} IS '{}';",
                    table_ref,
                    quote_ident(name, db_type),
                    comment.replace('\'', "''")
                ))
            })
            .collect();
        if !comments.is_empty() {
            sql.push_str("\n");
            sql.push_str(&comments.join("\n"));
        }
    }

    sql
}

/// Build a column definition string from information_schema column info
pub(crate) fn build_col_def_from_info(col: &serde_json::Value, db_type: &str) -> String {
    let name = col
        .get("COLUMN_NAME")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let raw_type = col
        .get("COLUMN_TYPE")
        .and_then(|v| v.as_str())
        .unwrap_or("TEXT");
    let col_type = if raw_type.trim().is_empty() { "TEXT" } else { raw_type };
    let nullable = col
        .get("IS_NULLABLE")
        .and_then(|v| v.as_str())
        .unwrap_or("YES");
    let default = col.get("COLUMN_DEFAULT");
    let extra = col.get("EXTRA").and_then(|v| v.as_str()).unwrap_or("");
    let comment = col
        .get("COLUMN_COMMENT")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let mut def = format!("{} {}", quote_ident(name, db_type), col_type);
    if nullable == "NO" {
        def.push_str(" NOT NULL");
    }
    if let Some(d) = default {
        if !d.is_null() {
            def.push_str(&format!(" DEFAULT {}", d));
        }
    }
    if !extra.is_empty() {
        def.push_str(&format!(" {}", extra));
    }
    if db_type == "mysql" && !comment.is_empty() {
        def.push_str(&format!(" COMMENT '{}'", comment.replace('\'', "''")));
    }
    def
}

/// Build a row key from primary key values (case-insensitive PK lookup)
pub(crate) fn row_key(row: &serde_json::Value, pks: &[String]) -> String {
    // Build lowercase -> actual key mapping for case-insensitive lookup
    let row_map: std::collections::HashMap<String, &serde_json::Value> = match row.as_object() {
        Some(obj) => obj.iter().map(|(k, v)| (k.to_lowercase(), v)).collect(),
        None => return "<UNDEF_ROW>".to_string(),
    };
    let parts: Vec<String> = pks
        .iter()
        .map(|pk| match row_map.get(&pk.to_lowercase()) {
            None => "<UNDEF>".to_string(),
            Some(v) if v.is_null() => "<NULL>".to_string(),
            Some(v) => v.to_string(),
        })
        .collect();
    parts.join("|||")
}

/// Extract primary key values from a row (case-insensitive)
pub(crate) fn extract_pk(row: &serde_json::Value, pks: &[String]) -> serde_json::Value {
    let row_map: std::collections::HashMap<String, &serde_json::Value> = match row.as_object() {
        Some(obj) => obj.iter().map(|(k, v)| (k.to_lowercase(), v)).collect(),
        None => return serde_json::Value::Null,
    };
    let mut pk = serde_json::Map::new();
    for p in pks {
        if let Some(v) = row_map.get(&p.to_lowercase()) {
            pk.insert(p.clone(), (*v).clone());
        }
    }
    serde_json::Value::Object(pk)
}

/// Check if two rows differ (excluding primary key columns, case-insensitive column matching)
pub(crate) fn rows_differ(src: &serde_json::Value, tgt: &serde_json::Value, pks: &[String]) -> bool {
    let src_obj = match src.as_object() {
        Some(o) => o,
        None => return true,
    };
    let tgt_obj = match tgt.as_object() {
        Some(o) => o,
        None => return true,
    };

    // Build lowercase -> value maps for case-insensitive lookup
    let src_map: std::collections::HashMap<String, &serde_json::Value> =
        src_obj.iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
    let tgt_map: std::collections::HashMap<String, &serde_json::Value> =
        tgt_obj.iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
    let pk_lower: std::collections::HashSet<String> =
        pks.iter().map(|p| p.to_lowercase()).collect();

    for (col_lower, src_val) in &src_map {
        if pk_lower.contains(col_lower) {
            continue;
        }
        let tgt_val = match tgt_map.get(col_lower) {
            Some(v) => v,
            None => return true,
        };
        if src_val.is_null() && tgt_val.is_null() {
            continue;
        }
        if src_val.is_null() || tgt_val.is_null() {
            return true;
        }
        if src_val.is_object() || tgt_val.is_object() || src_val.is_array() || tgt_val.is_array() {
            if serde_json::to_string(src_val).unwrap_or_default()
                != serde_json::to_string(tgt_val).unwrap_or_default()
            {
                return true;
            }
        } else if src_val.to_string() != tgt_val.to_string() {
            return true;
        }
    }
    false
}

pub(crate) fn generate_insert_sql(table: &str, row: &serde_json::Value, conn: &DbConnection) -> String {
    let db_type = match &conn {
        DbConnection::MySql(_) => "mysql",
        DbConnection::Postgres(_) => "postgresql",
        DbConnection::Sqlite(_) => "sqlite",
        _ => "mysql",
    };
    let obj = match row.as_object() {
        Some(o) => o,
        None => return format!("-- Invalid row for INSERT"),
    };
    let columns: Vec<String> = obj.keys().cloned().collect();
    let values: Vec<String> = columns.iter().map(|c| escape_sql_value(&obj[c])).collect();
    let col_list: Vec<String> = columns.iter().map(|c| quote_ident(c, db_type)).collect();

    let keyword = match db_type {
        "mysql" => "INSERT IGNORE",
        "sqlite" => "INSERT OR IGNORE",
        "postgresql" => "INSERT",
        _ => "INSERT",
    };
    let table_ref = quote_ident(table, db_type);

    let mut sql = format!(
        "{} INTO {} ({}) VALUES ({});",
        keyword,
        table_ref,
        col_list.join(", "),
        values.join(", ")
    );
    if db_type == "postgresql" {
        sql = format!(
            "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT DO NOTHING;",
            table_ref,
            col_list.join(", "),
            values.join(", ")
        );
    }
    sql
}

pub(crate) fn generate_update_sql(
    table: &str,
    row: &serde_json::Value,
    pks: &[String],
    conn: &DbConnection,
) -> String {
    let db_type = match &conn {
        DbConnection::MySql(_) => "mysql",
        DbConnection::Postgres(_) => "postgresql",
        DbConnection::Sqlite(_) => "sqlite",
        _ => "mysql",
    };
    let obj = match row.as_object() {
        Some(o) => o,
        None => return "-- Invalid row for UPDATE".to_string(),
    };
    let non_pk_cols: Vec<&String> = obj.keys().filter(|k| !pks.contains(*k)).collect();
    if non_pk_cols.is_empty() {
        return "-- No non-PK columns to update".to_string();
    }

    let set_clause: Vec<String> = non_pk_cols
        .iter()
        .map(|c| {
            format!(
                "{} = {}",
                quote_ident(c, db_type),
                escape_sql_value(&obj[*c])
            )
        })
        .collect();

    let where_clause: Vec<String> = pks
        .iter()
        .map(|pk| match obj.get(pk) {
            None | Some(serde_json::Value::Null) => format!("{} IS NULL", quote_ident(pk, db_type)),
            Some(v) => format!("{} = {}", quote_ident(pk, db_type), escape_sql_value(v)),
        })
        .collect();

    format!(
        "UPDATE {} SET {} WHERE {};",
        quote_ident(table, db_type),
        set_clause.join(", "),
        where_clause.join(" AND ")
    )
}

pub(crate) fn generate_delete_sql(
    table: &str,
    pk_val: &serde_json::Value,
    pks: &[String],
    conn: &DbConnection,
) -> String {
    let db_type = match &conn {
        DbConnection::MySql(_) => "mysql",
        DbConnection::Postgres(_) => "postgresql",
        DbConnection::Sqlite(_) => "sqlite",
        _ => "mysql",
    };
    let where_clause: Vec<String> = pks
        .iter()
        .map(|pk| match pk_val.get(pk) {
            None | Some(serde_json::Value::Null) => format!("{} IS NULL", quote_ident(pk, db_type)),
            Some(v) => format!("{} = {}", quote_ident(pk, db_type), escape_sql_value(v)),
        })
        .collect();

    format!(
        "DELETE FROM {} WHERE {};",
        quote_ident(table, db_type),
        where_clause.join(" AND ")
    )
}

pub(crate) fn escape_sql_value(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Null => "NULL".to_string(),
        serde_json::Value::Bool(b) => {
            if *b {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => {
            let escaped = s
                .replace('\\', "\\\\")
                .replace('\'', "''")
                .replace('\n', "\\n")
                .replace('\r', "\\r");
            format!("'{}'", escaped)
        }
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            let json = serde_json::to_string(val).unwrap_or_default();
            let escaped = json.replace('\\', "\\\\").replace('\'', "''");
            format!("'{}'", escaped)
        }
    }
}

/// 按字节读 Redis 值并做 UTF-8 容错解码。
/// Redis 值是二进制安全的：之前直接反序列化成 String/HashMap<String,String>，
/// 遇到序列化 blob（protobuf、Java 序列化等）会报「Cannot convert from UTF-8」，
/// 表现为「获取键值失败」。现在改成 lossy 解码并告诉前端该值不是合法 UTF-8。
pub(crate) async fn redis_raw_value(c: &RedisConn, key: &str, key_type: &str) -> Result<(serde_json::Value, bool), String> {
    let mut binary = false;
    let mut dec = |b: Vec<u8>| match String::from_utf8(b) {
        Ok(s) => s,
        Err(e) => {
            binary = true;
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        }
    };
    let val = match key_type {
        "string" => {
            // Option：键可能在 TYPE 与 GET 之间过期，直接解 String 会报错
            let v: Option<Vec<u8>> = redis::cmd("GET")
                .arg(key)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?;
            match v {
                Some(b) => serde_json::Value::String(dec(b)),
                None => serde_json::Value::Null,
            }
        }
        "hash" => {
            let flat: Vec<Vec<u8>> = redis::cmd("HGETALL")
                .arg(key)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?;
            let mut obj = serde_json::Map::new();
            for pair in flat.chunks(2) {
                let f = dec(pair[0].clone());
                let v = pair.get(1).map(|b| dec(b.clone())).unwrap_or_default();
                obj.insert(f, serde_json::Value::String(v));
            }
            serde_json::Value::Object(obj)
        }
        "list" => {
            let v: Vec<Vec<u8>> = redis::cmd("LRANGE")
                .arg(key)
                .arg(0)
                .arg(-1)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?;
            serde_json::Value::Array(v.into_iter().map(|b| serde_json::Value::String(dec(b))).collect())
        }
        "set" => {
            let v: Vec<Vec<u8>> = redis::cmd("SMEMBERS")
                .arg(key)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?;
            serde_json::Value::Array(v.into_iter().map(|b| serde_json::Value::String(dec(b))).collect())
        }
        "zset" => {
            let v: Vec<Vec<u8>> = redis::cmd("ZRANGE")
                .arg(key)
                .arg(0)
                .arg(-1)
                .arg("WITHSCORES")
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?;
            serde_json::Value::Array(v.into_iter().map(|b| serde_json::Value::String(dec(b))).collect())
        }
        _ => serde_json::Value::Null,
    };
    Ok((val, binary))
}

/// S9: 用 SCAN 迭代替代 KEYS（大 key 空间下 KEYS 会阻塞 Redis 服务端）
/// 解析前端传来的键：优先用 `key_b64`（Redis 键二进制安全，非 UTF-8 键的 lossy 文本无法回传），
/// 没有则退回按 UTF-8 字节取键名，保持对旧调用方（CLI/MCP/其它面板）的兼容。
pub(crate) fn redis_key_bytes(key: &str, key_b64: &Option<String>) -> Vec<u8> {
    match key_b64 {
        Some(b) if !b.is_empty() => B64.decode(b).unwrap_or_else(|_| key.as_bytes().to_vec()),
        _ => key.as_bytes().to_vec(),
    }
}

/// 按字节扫描键（保留原始字节，供需要 base64 回传的路径使用）
pub(crate) async fn redis_scan_all_keys_raw(
    conn: &RedisConn,
    pattern: &str,
    max: usize,
) -> Result<Vec<Vec<u8>>, String> {
    let mut raw: Vec<Vec<u8>> = Vec::new();
    let mut cursor: u64 = 0;
    loop {
        let (next_cursor, batch): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(pattern)
            .arg("COUNT")
            .arg(1000)
            .query_async(&mut conn.clone())
            .await
            .map_err(|e| format!("Redis SCAN failed: {}", e))?;
        raw.extend(batch);
        cursor = next_cursor;
        if cursor == 0 || raw.len() >= max {
            break;
        }
    }
    raw.truncate(max);
    Ok(raw)
}

pub(crate) async fn redis_scan_all_keys(
    conn: &RedisConn,
    pattern: &str,
    max: usize,
) -> Result<Vec<String>, String> {
    // 键按字节取回后再 lossy 解码：直接反序列化成 Vec<String> 会让整次 SCAN 因个别
    // 非 UTF-8 键报「Cannot convert from UTF-8」，表现为整个库展开为空。
    let raw = redis_scan_all_keys_raw(conn, pattern, max).await?;
    Ok(raw.iter().map(|k| String::from_utf8_lossy(k).into_owned()).collect())
}

/// 从 FilterCondition[] 数组构建 WHERE 子句（B4 修复：原实现只认对象、数组被静默忽略）
/// `quote` 用于列名引用（MySQL 反引号 / PG+SQLite 双引号），operator 白名单防注入
pub(crate) fn build_where_from_filters(filters_json: &serde_json::Value, quote: &dyn Fn(&str) -> String) -> String {
    let mut clauses: Vec<(String, String)> = Vec::new(); // (clause, logic 连接词)
    if let Some(arr) = filters_json.as_array() {
        for cond in arr {
            let Some(obj) = cond.as_object() else { continue };
            let col = obj.get("column").and_then(|v| v.as_str()).unwrap_or("");
            if col.is_empty() { continue; }
            let op = obj.get("operator").and_then(|v| v.as_str()).unwrap_or("=").to_uppercase();
            let logic = obj.get("logic").and_then(|v| v.as_str()).unwrap_or("AND").to_uppercase();
            let getv = |k: &str| obj.get(k).and_then(|x| x.as_str()).unwrap_or("");
            let esc = |v: &str| v.replace('\'', "''");
            let q = quote(&col);
            let clause = match op.as_str() {
                "=" => Some(format!("{} = '{}'", q, esc(getv("value")))),
                "!=" => Some(format!("{} != '{}'", q, esc(getv("value")))),
                ">" => Some(format!("{} > '{}'", q, esc(getv("value")))),
                "<" => Some(format!("{} < '{}'", q, esc(getv("value")))),
                ">=" => Some(format!("{} >= '{}'", q, esc(getv("value")))),
                "<=" => Some(format!("{} <= '{}'", q, esc(getv("value")))),
                "LIKE" => Some(format!("{} LIKE '%{}%'", q, esc(getv("value")))),
                "NOT LIKE" => Some(format!("{} NOT LIKE '%{}%'", q, esc(getv("value")))),
                "IN" | "NOT IN" => {
                    let items: Vec<String> = getv("value").split(',').map(|x| format!("'{}'", esc(x.trim()))).filter(|x| x != "''").collect();
                    if items.is_empty() { None } else { Some(format!("{} {} ({})", q, op, items.join(", "))) }
                }
                "BETWEEN" => {
                    let a = getv("value"); let b = getv("value2");
                    if a.is_empty() || b.is_empty() { None } else { Some(format!("{} BETWEEN '{}' AND '{}'", q, esc(a), esc(b))) }
                }
                "IS NULL" => Some(format!("{} IS NULL", q)),
                "IS NOT NULL" => Some(format!("{} IS NOT NULL", q)),
                _ => None,
            };
            if let Some(c) = clause {
                clauses.push((c, (if logic == "OR" { " OR " } else { " AND " }).to_string()));
            }
        }
    } else if let Some(obj) = filters_json.as_object() {
        // 兼容旧对象格式 {col: value}
        for (k, v) in obj {
            let q = quote(k);
            let clause = if v.is_null() {
                format!("{} IS NULL", q)
            } else {
                let val = match v {
                    serde_json::Value::Bool(b) => b.to_string(),
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
                    other => other.to_string(),
                };
                format!("{} = {}", q, val)
            };
            clauses.push((clause, " AND ".to_string()));
        }
    }
    if clauses.is_empty() { return String::new(); }
    let mut out = String::new();
    for (i, (c, logic)) in clauses.iter().enumerate() {
        if i > 0 { out.push_str(logic); }
        out.push_str(c);
    }
    out
}

/// B3 修复：MySQL 事务（同一物理连接执行 BEGIN/SQL/COMMIT，pool.get_conn 轮询会破坏事务）
pub(crate) async fn execute_mysql_transaction(
    pool: &MySqlPool,
    sqls: &[String],
    use_db: Option<&str>,
) -> Result<(u64, Vec<String>), String> {
    let mut conn = pool.get_conn().await.map_err(|e| format!("get_conn failed: {}", e))?;
    // USE 必须在事务连接上执行，否则 DDL 落在默认库（structure_sync 修复）
    if let Some(db) = use_db {
        let _ = conn.query_drop(format!("USE `{}`", db.replace('`', "``"))).await;
    }
    conn.query_drop("BEGIN").await.map_err(|e| format!("BEGIN failed: {}", e))?;
    let mut executed = 0u64;
    let mut errors: Vec<String> = vec![];
    for sql in sqls {
        let t = sql.trim();
        if t.is_empty() || t.starts_with("--") { continue; }
        if let Err(e) = conn.query_drop(t).await {
            errors.push(format!(
                "Error executing \"{}\": {}",
                t.chars().take(100).collect::<String>(),
                e
            ));
            let _ = conn.query_drop("ROLLBACK").await;
            return Ok((executed, errors));
        }
        executed += 1;
    }
    conn.query_drop("COMMIT")
        .await
        .map_err(|e| format!("COMMIT failed: {}", e))?;
    Ok((executed, errors))
}

/// B3 修复：SQLite 事务（rusqlite transaction 同一连接，drop 自动回滚）
pub(crate) async fn execute_sqlite_transaction(
    config: &DbConnectionConfig,
    sqls: &[String],
) -> Result<(u64, Vec<String>), String> {
    let db_path = config
        .path
        .as_deref()
        .ok_or_else(|| "SQLite database path required".to_string())?
        .to_string();
    let sqls: Vec<String> = sqls.to_vec();
    tokio::task::spawn_blocking(move || {
        let mut conn = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(|e| format!("SQLite open failed: {}", e))?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("SQLite BEGIN failed: {}", e))?;
        let mut executed = 0u64;
        let mut errors: Vec<String> = vec![];
        for sql in sqls {
            let t = sql.trim();
            if t.is_empty() || t.starts_with("--") { continue; }
            if let Err(e) = tx.execute_batch(t) {
                errors.push(format!(
                    "Error executing \"{}\": {}",
                    t.chars().take(100).collect::<String>(),
                    e
                ));
                // tx drop 自动 ROLLBACK
                return Ok::<_, String>((executed, errors));
            }
            executed += 1;
        }
        tx.commit().map_err(|e| format!("SQLite COMMIT failed: {}", e))?;
        Ok((executed, errors))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 校验 SQLite 路径可访问（纯函数，供各壳层与测试复用）
pub fn connect_sqlite(config: &DbConnectionConfig) -> Result<(), String> {
    let path = config
        .path
        .as_deref()
        .ok_or("SQLite: database path is required")?;
    let expanded = shellexpand::tilde(path);
    // Check file exists and is readable
    std::fs::metadata(expanded.as_ref())
        .map_err(|e| format!("SQLite: cannot access database file '{}': {}", expanded, e))?;
    Ok(())
}

// ============ PostgreSQL ============
// connect_postgres / execute_postgres_query / pg_error_detail / pg_qualify_table /
// pg_row_to_json 已下沉 core（见文件头 use）。

// ============ Redis ============
// connect_redis / execute_redis_command / redis_value_to_json 已下沉 core。

// ============ SQLite ============
// execute_sqlite_query / execute_sqlite_write 已下沉 core（core 自动判读写并选择
// READ_ONLY / READ_WRITE 连接，spawn_blocking 执行）。

// ============ Tauri Commands ============

pub async fn db_connect(config: DbConnectionConfig) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] db_connect() called, type={}, host={}",
        config.db_type,
        crate::logic::log_sanitizer::sanitize_string(&config.host)
    );
    // 前端存的可能是 postgresql，内部一律按 postgres 处理（core::db_pool::normalize_db_type）
    let conn = match crate::db_pool::normalize_db_type(&config.db_type).as_str() {
        "mysql" => connect_mysql(&config).await?,
        "postgres" => connect_postgres(&config).await?,
        "redis" => connect_redis(&config).await?,
        "sqlite" => DbConnection::Sqlite(config.clone()),
        // ES 是 GUI 特有能力，client 存独立池（core 的 DbConnection 不含 ES）
        "elasticsearch" => {
            let es = EsClient::connect(&config).await?;
            ES_POOL.lock().await.insert(config.id.clone(), es);
            return Ok(serde_json::json!({ "success": true }));
        }
        other => return Err(format!("Unsupported database type: {}", other)),
    };
    if config.db_type == "redis" {
        REDIS_CONFIGS.lock().await.insert(config.id.clone(), config.clone());
        // 配置可能变更（host/密码/默认 db），清掉旧的按 db 缓存的连接
        REDIS_DB_CONNS.lock().await.retain(|k, _| !k.starts_with(&format!("{}:", config.id)));
    }
    let mut pool = CONNECTION_POOL.lock().await;
    pool.insert(config.id.clone(), conn);
    Ok(serde_json::json!({ "success": true }))
}

pub async fn db_disconnect(id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_disconnect() called");
    CONNECTION_POOL.lock().await.remove(&id);
    ES_POOL.lock().await.remove(&id);
    REDIS_CONFIGS.lock().await.remove(&id);
    REDIS_DB_CONNS.lock().await.retain(|k, _| !k.starts_with(&format!("{id}:")));
    Ok(serde_json::json!({ "success": true }))
}

pub async fn db_query(id: String, sql: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_query() called");
    // 只读白名单（与 CLI 审批连接同规则）：SELECT/SHOW/EXPLAIN/DESC/PRAGMA 查询；
    // WITH 可携带写语句不放行；PRAGMA 赋值形式拦截。写操作请走 db_execute_write
    if !crate::logic::sql_safety::is_read_only_sql(&sql) {
        let first = sql.trim().split_whitespace().next().unwrap_or("");
        return Err(format!(
            "Only read-only queries allowed. Blocked: {}（写操作请使用专用命令）",
            first
        ));
    }
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found. Call db:connect first.".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => execute_mysql_query(p, &sql).await,
        DbConnection::Postgres(c) => execute_postgres_query(c, &sql).await,
        DbConnection::Redis(c) => execute_redis_command(c, &sql).await,
        DbConnection::Sqlite(cfg) => execute_sqlite_query(cfg, &sql).await,
        // ES 连接走独立 ES_POOL，不会进到这里
        DbConnection::Elasticsearch(_) => Err("Elasticsearch 不支持 SQL 直查".to_string()),
    }
}

/// GUI 专用写通道（DROP TABLE / ALTER / 结构同步等）。
/// CLI/MCP 层对审批连接仍走 is_read_only_sql 白名单，此处仅限 GUI 用户手动操作。
pub async fn db_execute_write(id: String, sql: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_execute_write() called");
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found. Call db:connect first.".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => execute_mysql_query(p, &sql).await,
        DbConnection::Postgres(c) => execute_postgres_query(c, &sql).await,
        // core 的 execute_sqlite_query 自动判写并使用 READ_WRITE 连接
        DbConnection::Sqlite(cfg) => execute_sqlite_query(cfg, &sql).await,
        DbConnection::Redis(_) => Err("Redis 不支持 SQL 写操作".to_string()),
        DbConnection::Elasticsearch(_) => Err("Elasticsearch 不支持 SQL 写操作".to_string()),
    }
}

/// PostgreSQL 系统 schema：这些不出现在用户可见的 schema 树里。
fn is_pg_system_schema(name: &str) -> bool {
    name == "information_schema" || name == "pg_catalog" || name == "pg_toast" || name.starts_with("pg_temp_") || name.starts_with("pg_toast_temp_")
}

/// 列出 PostgreSQL 的 schema（用于「数据库 → schema → 表」多层树）。
///
/// 之前 PG 只查 `schemaname = 'public'`，非 public schema 的表完全不可见，
/// 且树里缺少 schema 这一层。
pub async fn db_get_schemas(id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_get_schemas() called");
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::Postgres(c) => {
            let result = execute_postgres_query(
                c.as_ref(),
                "SELECT nspname FROM pg_namespace WHERE nspname NOT IN ('information_schema', 'pg_catalog', 'pg_toast') AND nspname NOT LIKE 'pg_temp_%' AND nspname NOT LIKE 'pg_toast_temp_%' ORDER BY nspname",
            )
            .await;
            // 兜底过滤：权限/版本差异下仍可能回传系统 schema。
            result.map(|mut v| {
                if let Some(rows) = v.get_mut("rows").and_then(|r| r.as_array_mut()) {
                    rows.retain(|row| {
                        row.as_object()
                            .and_then(|obj| obj.values().next())
                            .and_then(|x| x.as_str())
                            .map(|name| !is_pg_system_schema(name))
                            .unwrap_or(true)
                    });
                }
                v
            })
        }
        DbConnection::MySql(_) => Ok(serde_json::json!({ "success": true, "rows": [] })),
        DbConnection::Sqlite(_) => Ok(serde_json::json!({ "success": true, "rows": [] })),
        _ => Ok(serde_json::json!({ "success": true, "rows": [] })),
    }
}

/// `schema` 仅 PostgreSQL 使用；MySQL/SQLite 传 None。
pub async fn db_get_tables(id: String, db_name: String, schema: Option<String>) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_get_tables() called");
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => execute_mysql_query(p, &format!("SHOW TABLES FROM {}", quote_ident(&db_name, "mysql"))).await,
        DbConnection::Postgres(c) => {
            let s = pg_escape_literal(schema.as_deref().filter(|s| !s.is_empty()).unwrap_or("public"));
            execute_postgres_query(
                c.as_ref(),
                &format!("SELECT tablename FROM pg_tables WHERE schemaname = '{}' ORDER BY tablename", s),
            )
            .await
        }
        DbConnection::Sqlite(cfg) => execute_sqlite_query(cfg, "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").await,
        _ => Err("Unsupported database type for listing tables".to_string()),
    }
}

pub async fn db_get_databases(id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_get_databases() called");
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => {
            let result = execute_mysql_query(p, "SHOW DATABASES").await;
            // Filter out system databases
            result.map(|mut v| {
                if let Some(rows) = v.get_mut("rows").and_then(|r| r.as_array_mut()) {
                    rows.retain(|row| {
                        row.as_object()
                            .and_then(|obj| obj.values().next())
                            .and_then(|v| v.as_str())
                            .map(|name| {
                                !matches!(
                                    name,
                                    "information_schema" | "performance_schema" | "mysql" | "sys"
                                )
                            })
                            .unwrap_or(true)
                    });
                }
                v
            })
        }
        DbConnection::Postgres(c) => {
            let result = execute_postgres_query(
                c,
                "SELECT datname FROM pg_database WHERE datistemplate = false",
            )
            .await;
            result.map(|mut v| {
                if let Some(rows) = v.get_mut("rows").and_then(|r| r.as_array_mut()) {
                    rows.retain(|row| {
                        row.as_object()
                            .and_then(|obj| obj.values().next())
                            .and_then(|v| v.as_str())
                            .map(|name| !matches!(name, "postgres" | "template0" | "template1"))
                            .unwrap_or(true)
                    });
                }
                v
            })
        }
        DbConnection::Sqlite(cfg) => Ok(
            serde_json::json!({ "success": true, "rows": [cfg.path.as_deref().unwrap_or("main")] }),
        ),
        _ => Err("Unsupported database type for listing databases".to_string()),
    }
}

pub async fn db_get_table_structure(
    id: String,
    db_name: Option<String>,
    table: String,
    schema: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_get_table_structure() called");
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => {
            let db = db_name.unwrap_or_default();
            // Query columns
            let col_sql = format!(
                "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY, EXTRA, COLUMN_COMMENT, ORDINAL_POSITION FROM information_schema.COLUMNS WHERE TABLE_SCHEMA='{}' AND TABLE_NAME='{}' ORDER BY ORDINAL_POSITION",
                db.replace('\'', "''"), table.replace('\'', "''")
            );
            let col_result = execute_mysql_query(p, &col_sql).await?;
            // Query indexes
            let idx_sql = format!("SHOW INDEX FROM `{}`.`{}`", db, table);
            let idx_result = execute_mysql_query(p, &idx_sql).await?;
            // Merge into one response
            let cols = col_result
                .get("rows")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));
            let idxs = idx_result
                .get("rows")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));
            Ok(serde_json::json!({ "success": true, "rows": cols, "indexes": idxs }))
        }
        DbConnection::Postgres(c) => {
            let (pg_schema, bare_table) = pg_split_schema_table(&table, schema.as_deref());
            let schema_esc = pg_escape_literal(&pg_schema);
            let table_esc = bare_table.replace('\'', "''");
            // Query columns with length/precision/comment
            let col_sql = format!(
                "SELECT c.column_name AS \"COLUMN_NAME\", \
                 CASE \
                   WHEN c.data_type = 'character varying' THEN 'varchar(' || COALESCE(c.character_maximum_length::text, '255') || ')' \
                   WHEN c.data_type = 'character' THEN 'char(' || COALESCE(c.character_maximum_length::text, '1') || ')' \
                   WHEN c.data_type = 'numeric' THEN 'numeric(' || COALESCE(c.numeric_precision::text, '10') || ',' || COALESCE(c.numeric_scale::text, '0') || ')' \
                   WHEN c.domain_name IS NOT NULL THEN c.domain_name \
                   ELSE c.data_type \
                 END AS \"COLUMN_TYPE\", \
                 c.is_nullable AS \"IS_NULLABLE\", \
                 c.column_default AS \"COLUMN_DEFAULT\", \
                 c.ordinal_position AS \"ORDINAL_POSITION\", \
                 COALESCE(pgd.description, '') AS \"COLUMN_COMMENT\", \
                 CASE WHEN pk.column_name IS NOT NULL THEN 'PRI' ELSE '' END AS \"COLUMN_KEY\", \
                 '' AS \"EXTRA\" \
                 FROM information_schema.columns c \
                 LEFT JOIN pg_catalog.pg_statio_all_tables st ON st.schemaname = c.table_schema AND st.relname = c.table_name \
                 LEFT JOIN pg_catalog.pg_description pgd ON pgd.objoid = st.relid AND pgd.objsubid = c.ordinal_position \
                 LEFT JOIN ( \
                   SELECT ku.column_name, ku.table_schema, ku.table_name \
                   FROM information_schema.table_constraints tc \
                   JOIN information_schema.key_column_usage ku ON tc.constraint_name = ku.constraint_name AND tc.table_schema = ku.table_schema \
                   WHERE tc.constraint_type = 'PRIMARY KEY' \
                 ) pk ON pk.column_name = c.column_name AND pk.table_schema = c.table_schema AND pk.table_name = c.table_name \
                 WHERE c.table_schema='{}' AND c.table_name='{}' \
                 ORDER BY c.ordinal_position",
                schema_esc, table_esc
            );
            let col_result = execute_postgres_query(c, &col_sql).await?;
            // Query indexes
            let idx_sql = format!(
                "SELECT i.relname AS index_name, ix.indisunique AS is_unique, ix.indisprimary AS is_primary, \
                 array_agg(a.attname ORDER BY array_position(ix.indkey, a.attnum)) AS columns \
                FROM pg_class t JOIN pg_index ix ON t.oid = ix.indrelid \
                JOIN pg_class i ON i.oid = ix.indexrelid \
                JOIN pg_namespace n ON n.oid = t.relnamespace \
                JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = ANY(ix.indkey) \
                WHERE n.nspname = '{}' AND t.relname = '{}' \
                GROUP BY i.relname, ix.indisunique, ix.indisprimary ORDER BY i.relname",
                schema_esc, table_esc
            );
            let idx_result = execute_postgres_query(c, &idx_sql).await?;
            let cols = col_result
                .get("rows")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));
            let idxs = idx_result
                .get("rows")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));
            Ok(serde_json::json!({ "success": true, "rows": cols, "indexes": idxs }))
        }
        DbConnection::Sqlite(cfg) => {
            // SQLite: PRAGMA table_info returns cid, name, type, notnull, dflt_value, pk
            // Convert to MySQL-compatible format
            let col_sql = format!(
                "SELECT \
                    name AS \"COLUMN_NAME\", \
                    type AS \"COLUMN_TYPE\", \
                    CASE WHEN \"notnull\" = 1 THEN 'NO' ELSE 'YES' END AS \"IS_NULLABLE\", \
                    \"dflt_value\" AS \"COLUMN_DEFAULT\", \
                    CASE WHEN \"pk\" > 0 THEN 'PRI' ELSE '' END AS \"COLUMN_KEY\", \
                    '' AS \"EXTRA\", \
                    '' AS \"COLUMN_COMMENT\", \
                    \"cid\" + 1 AS \"ORDINAL_POSITION\" \
                FROM pragma_table_info('{}') ORDER BY \"cid\"",
                table.replace('\'', "''")
            );
            let col_result = execute_sqlite_query(cfg, &col_sql).await?;
            // SQLite indexes: PRAGMA index_list + index_info (need to query columns for each index)
            let idx_list_sql = format!(
                "SELECT name, \"unique\" FROM pragma_index_list('{}')",
                table
            );
            let idx_list_result = execute_sqlite_query(cfg, &idx_list_sql).await?;
            let cols = col_result
                .get("rows")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));

            // Build index array with column info
            let idx_rows = idx_list_result
                .get("rows")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));
            let mut indexes_with_columns: Vec<serde_json::Value> = vec![];
            if let serde_json::Value::Array(rows) = idx_rows {
                for row in rows {
                    let idx_name = row.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    // Query columns for this specific index
                    let idx_info_sql = format!(
                        "SELECT name FROM pragma_index_info('{}') ORDER BY seqno",
                        idx_name
                    );
                    let idx_info_result = execute_sqlite_query(cfg, &idx_info_sql).await?;
                    let col_rows = idx_info_result
                        .get("rows")
                        .cloned()
                        .unwrap_or(serde_json::Value::Array(vec![]));
                    let columns: Vec<String> = if let serde_json::Value::Array(cr) = col_rows {
                        cr.iter()
                            .filter_map(|c| {
                                c.get("name")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                            })
                            .collect()
                    } else {
                        vec![]
                    };
                    let is_unique = row.get("unique").and_then(|v| v.as_i64()).unwrap_or(0) == 1;
                    indexes_with_columns.push(serde_json::json!({
                        "name": idx_name,
                        "columns": columns,
                        "isUnique": is_unique,
                        "isPrimary": false  // SQLite primary keys are not in index_list
                    }));
                }
            }

            Ok(
                serde_json::json!({ "success": true, "rows": cols, "indexes": indexes_with_columns }),
            )
        }
        _ => Err("Unsupported database type".to_string()),
    }
}

pub async fn db_get_table_data(
    id: String,
    db_name: String,
    table: String,
    limit: usize,
    offset: usize,
    order_by: Option<String>,
    order_dir: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_get_table_data() called");
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    let safe_dir = match order_dir.as_deref().unwrap_or("").to_uppercase().as_str() {
        "DESC" => "DESC",
        _ => "ASC",
    };
    let safe_order =
        order_by.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_'));
    match &conn {
        DbConnection::MySql(p) => {
            let order = safe_order
                .map(|s| format!(" ORDER BY `{}` {}", s, safe_dir))
                .unwrap_or_default();
            let sql = format!(
                "SELECT * FROM `{}`.`{}`{} LIMIT {} OFFSET {}",
                db_name, table, order, limit, offset
            );
            let resp = execute_mysql_query(p, &sql).await?;
            // B5: 返回 total 供前端分页
            let mut total = 0u64;
            if let Ok(cv) = execute_mysql_query(p, &format!("SELECT COUNT(*) AS c FROM `{}`.`{}`", db_name, table)).await {
                if let Some(rows) = cv.get("rows").and_then(|v| v.as_array()) {
                    total = rows.first().and_then(|r| r.get("c")).and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            let mut obj = match resp { serde_json::Value::Object(o) => o, other => { let mut m = serde_json::Map::new(); m.insert("rows".into(), other); m } };
            obj.insert("total".into(), serde_json::json!(total));
            Ok(serde_json::Value::Object(obj))
        }
        DbConnection::Postgres(c) => {
            // PG 的 db_name 是 database（连接时已用 dbname= 选定），不是 schema：
            // 拼成 "db_name"."table" 会按 schema=db_name 解析，必然 relation does not exist
            let qualified = pg_qualify_table(c, &table).await;
            let order = safe_order
                .map(|s| format!(" ORDER BY \"{}\" {}", s, safe_dir))
                .unwrap_or_default();
            let sql = format!(
                "SELECT * FROM {}{} LIMIT {} OFFSET {}",
                qualified, order, limit, offset
            );
            let resp = execute_postgres_query(c, &sql).await?;
            let mut total = 0u64;
            if let Ok(cv) = execute_postgres_query(c, &format!("SELECT COUNT(*) AS c FROM {}", qualified)).await {
                if let Some(rows) = cv.get("rows").and_then(|v| v.as_array()) {
                    total = rows.first().and_then(|r| r.get("c")).and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            let mut obj = match resp { serde_json::Value::Object(o) => o, other => { let mut m = serde_json::Map::new(); m.insert("rows".into(), other); m } };
            obj.insert("total".into(), serde_json::json!(total));
            Ok(serde_json::Value::Object(obj))
        }
        DbConnection::Sqlite(cfg) => {
            let order = safe_order
                .map(|s| format!(" ORDER BY \"{}\" {}", s, safe_dir))
                .unwrap_or_default();
            let resp = execute_sqlite_query(
                cfg,
                &format!(
                    "SELECT * FROM \"{}\"{} LIMIT {} OFFSET {}",
                    table, order, limit, offset
                ),
            )
            .await?;
            let mut total = 0u64;
            if let Ok(cv) = execute_sqlite_query(cfg, &format!("SELECT COUNT(*) AS c FROM \"{}\"", table)).await {
                if let Some(rows) = cv.get("rows").and_then(|v| v.as_array()) {
                    total = rows.first().and_then(|r| r.get("c")).and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            let mut obj = match resp { serde_json::Value::Object(o) => o, other => { let mut m = serde_json::Map::new(); m.insert("rows".into(), other); m } };
            obj.insert("total".into(), serde_json::json!(total));
            Ok(serde_json::Value::Object(obj))
        }
        _ => Err("Unsupported database type".to_string()),
    }
}

pub async fn db_get_table_primary_keys(
    id: String,
    table: String,
    db_name: String,
    schema: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => {
            let sql = format!(
                "SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA='{}' AND TABLE_NAME='{}' AND CONSTRAINT_NAME='PRIMARY' ORDER BY ORDINAL_POSITION",
                db_name.replace('\'', "''"), table.replace('\'', "''")
            );
            execute_mysql_query(p, &sql).await
        }
        DbConnection::Postgres(c) => {
            let (pg_schema, bare_table) = pg_split_schema_table(&table, schema.as_deref());
            let sql = format!(
                "SELECT kcu.column_name FROM information_schema.table_constraints tc JOIN information_schema.key_column_usage kcu ON tc.constraint_name = kcu.constraint_name WHERE tc.table_schema='{}' AND tc.table_name='{}' AND tc.constraint_type='PRIMARY KEY'",
                pg_escape_literal(&pg_schema), bare_table.replace('\'', "''")
            );
            execute_postgres_query(c, &sql).await
        }
        DbConnection::Sqlite(cfg) => {
            // SQLite: PRAGMA table_info returns pk column index > 0
            let sql = format!(
                "SELECT name FROM pragma_table_info('{}') WHERE pk > 0 ORDER BY pk",
                table.replace('\'', "''")
            );
            execute_sqlite_query(cfg, &sql).await
        }
        _ => Err("Unsupported database type".to_string()),
    }
}

pub async fn db_get_views(id: String, db_name: String, schema: Option<String>) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => {
            execute_mysql_query(
                p,
                &format!(
                    "SHOW FULL TABLES FROM `{}` WHERE Table_type = 'VIEW'",
                    db_name
                ),
            )
            .await
        }
        DbConnection::Postgres(c) => {
            let s = pg_escape_literal(schema.as_deref().filter(|s| !s.is_empty()).unwrap_or("public"));
            execute_postgres_query(
                c,
                &format!("SELECT table_name FROM information_schema.views WHERE table_schema='{}'", s),
            )
            .await
        }
        DbConnection::Sqlite(cfg) => {
            execute_sqlite_query(
                cfg,
                "SELECT name FROM sqlite_master WHERE type='view' AND name NOT LIKE 'sqlite_%'",
            )
            .await
        }
        _ => Err("Unsupported database type".to_string()),
    }
}

pub async fn db_get_create_sql(
    id: String,
    table: String,
    db_name: String,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => {
            let sql = format!("SHOW CREATE TABLE {}.{}", quote_ident(&db_name, "mysql"), quote_ident(&table, "mysql"));
            execute_mysql_query(p, &sql).await
        }
        DbConnection::Postgres(_c) => {
            Err("PostgreSQL: use pg_dump for CREATE TABLE SQL".to_string())
        }
        DbConnection::Sqlite(cfg) => {
            // SQLite: get CREATE statement from sqlite_master
            let sql = format!(
                "SELECT sql AS 'Create Table' FROM sqlite_master WHERE type='table' AND name='{}'",
                table
            );
            execute_sqlite_query(cfg, &sql).await
        }
        _ => Err("Unsupported database type".to_string()),
    }
}

// Compare & Sync
pub async fn db_compare_structures(
    source_id: String,
    source_db: String,
    target_id: String,
    target_db: String,
    _table_name: Option<String>,
    progress_sink: ProgressSink,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_compare_structures() called");
    let db_type = get_conn_type(&target_id).await;

    // Get table lists from both databases
    let src_tables_result = db_get_tables(source_id.clone(), source_db.clone(), None).await;
    let tgt_tables_result = db_get_tables(target_id.clone(), target_db.clone(), None).await;

    let src_tables: Vec<String> = match &src_tables_result {
        Ok(v) => v
            .get("rows")
            .and_then(|r| r.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        row.as_object()
                            .and_then(|obj| obj.values().next())
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => vec![],
    };
    let tgt_tables: Vec<String> = match &tgt_tables_result {
        Ok(v) => v
            .get("rows")
            .and_then(|r| r.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        row.as_object()
                            .and_then(|obj| obj.values().next())
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => vec![],
    };

    // Case-insensitive table matching (like Electron)
    let src_lower_map: std::collections::HashMap<String, String> = src_tables
        .iter()
        .map(|t| (t.to_lowercase(), t.clone()))
        .collect();
    let tgt_lower_map: std::collections::HashMap<String, String> = tgt_tables
        .iter()
        .map(|t| (t.to_lowercase(), t.clone()))
        .collect();
    let src_lower_set: std::collections::HashSet<&str> =
        src_lower_map.keys().map(|s| s.as_str()).collect();
    let tgt_lower_set: std::collections::HashSet<&str> =
        tgt_lower_map.keys().map(|s| s.as_str()).collect();

    let only_source: Vec<String> = src_lower_set
        .difference(&tgt_lower_set)
        .map(|k| src_lower_map[*k].clone())
        .collect();
    let only_target: Vec<String> = tgt_lower_set
        .difference(&src_lower_set)
        .map(|k| tgt_lower_map[*k].clone())
        .collect();
    // common tables as (source_actual_name, target_actual_name) pairs
    let common: Vec<(String, String)> = src_lower_set
        .intersection(&tgt_lower_set)
        .map(|k| (src_lower_map[*k].clone(), tgt_lower_map[*k].clone()))
        .collect();

    let mut diffs: Vec<serde_json::Value> = vec![];

    // Tables only in source — generate CREATE TABLE SQL
    for t in &only_source {
        let create_sql =
            match db_get_table_structure(source_id.clone(), Some(source_db.clone()), t.to_string(), None)
                .await
            {
                Ok(v) => {
                    let cols = v
                        .get("rows")
                        .and_then(|r| r.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let mut sql = generate_create_table_sql_with_type(t, &cols, &db_type);
                    let idxs = v
                        .get("indexes")
                        .and_then(|r| r.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let grouped = group_indexes(&idxs);
                    let mut list: Vec<(String, serde_json::Value)> = grouped.into_iter().collect();
                    list.sort_by(|a, b| a.0.cmp(&b.0));
                    for (_, idx) in list {
                        let name = idx.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        if name.is_empty()
                            || name.eq_ignore_ascii_case("PRIMARY")
                            || name.to_lowercase().starts_with("sqlite_autoindex_")
                        {
                            continue;
                        }
                        let cols_str = idx.get("columns").and_then(|v| v.as_str()).unwrap_or("");
                        if cols_str.is_empty() {
                            continue;
                        }
                        let unique = idx.get("unique").and_then(|v| v.as_bool()).unwrap_or(false);
                        sql.push_str("\n");
                        sql.push_str(&create_index_sql(name, t, cols_str, unique, &db_type));
                    }
                    sql
                }
                Err(_) => format!("-- Failed to get structure for table '{}'", t),
            };
        diffs.push(serde_json::json!({
            "tableName": t,
            "diffType": "table_only_in_source",
            "sourceValue": format!("表 {} 仅存在于源数据库", t),
            "sql": create_sql
        }));
    }

    // Tables only in target
    for t in &only_target {
        diffs.push(serde_json::json!({
            "tableName": t,
            "diffType": "table_only_in_target",
            "targetValue": format!("表 {} 仅存在于目标数据库", t),
            "sql": format!("-- Table '{}' only exists in target", t)
        }));
    }

    // Compare column structures for common tables — use ACTUAL table names from each DB
    let total_tables = only_source.len() + only_target.len() + common.len();
    let mut progress: usize = only_source.len() + only_target.len();

    for (src_table, tgt_table) in &common {
        progress += 1;
        if let Some(cb) = &progress_sink {
            cb(progress as u64, total_tables as u64, src_table);
        }

        let src_struct = db_get_table_structure(
            source_id.clone(),
            Some(source_db.clone()),
            src_table.to_string(),
            None,
        )
        .await;
        let tgt_struct = db_get_table_structure(
            target_id.clone(),
            Some(target_db.clone()),
            tgt_table.to_string(),
            None,
        )
        .await;

        let src_resp = src_struct.as_ref().ok();
        let tgt_resp = tgt_struct.as_ref().ok();

        let src_cols = src_resp
            .and_then(|v| v.get("rows"))
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();
        let tgt_cols = tgt_resp
            .and_then(|v| v.get("rows"))
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();

        let src_idxs = src_resp
            .and_then(|v| v.get("indexes"))
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();
        let tgt_idxs = tgt_resp
            .and_then(|v| v.get("indexes"))
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();

        // Build column maps: lowercase name -> (actual name, column info) — case-insensitive matching
        let src_map: std::collections::HashMap<String, (String, serde_json::Value)> = src_cols
            .iter()
            .filter_map(|c| {
                c.get("COLUMN_NAME")
                    .and_then(|v| v.as_str())
                    .map(|name| (name.to_lowercase(), (name.to_string(), c.clone())))
            })
            .collect();
        let tgt_map: std::collections::HashMap<String, (String, serde_json::Value)> = tgt_cols
            .iter()
            .filter_map(|c| {
                c.get("COLUMN_NAME")
                    .and_then(|v| v.as_str())
                    .map(|name| (name.to_lowercase(), (name.to_string(), c.clone())))
            })
            .collect();

        // Columns only in source
        for (key, (name, col)) in &src_map {
            if !tgt_map.contains_key(key) {
                let col_def = build_col_def_from_info(col, &db_type);
                diffs.push(serde_json::json!({
                    "tableName": tgt_table,
                    "diffType": "column_added",
                    "columnName": name,
                    "sourceValue": col,
                    "sql": format!("ALTER TABLE {} ADD COLUMN {};", quote_ident(tgt_table, &db_type), col_def)
                }));
            }
        }

        // Columns only in target
        for (key, (name, col)) in &tgt_map {
            if !src_map.contains_key(key) {
                diffs.push(serde_json::json!({
                    "tableName": tgt_table,
                    "diffType": "column_removed",
                    "columnName": name,
                    "targetValue": col,
                    "sql": format!("-- Column '{}' only exists in target", name)
                }));
            }
        }

        // Columns in both — compare attributes (case-insensitive)
        let sqlite_rebuild_sql = sqlite_rebuild_table_sql(tgt_table, &src_cols, &src_idxs, &tgt_cols);
        let mut sqlite_rebuild_used = false;
        for (key, (name, src_col)) in &src_map {
            if let Some((_, tgt_col)) = tgt_map.get(key) {
                let src_type = src_col
                    .get("COLUMN_TYPE")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let tgt_type = tgt_col
                    .get("COLUMN_TYPE")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let src_nullable = src_col
                    .get("IS_NULLABLE")
                    .and_then(|v| v.as_str())
                    .unwrap_or("NO");
                let tgt_nullable = tgt_col
                    .get("IS_NULLABLE")
                    .and_then(|v| v.as_str())
                    .unwrap_or("NO");
                let src_default = src_col
                    .get("COLUMN_DEFAULT")
                    .and_then(|v| v.as_str())
                    .unwrap_or("NULL");
                let tgt_default = tgt_col
                    .get("COLUMN_DEFAULT")
                    .and_then(|v| v.as_str())
                    .unwrap_or("NULL");
                let src_comment = src_col
                    .get("COLUMN_COMMENT")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let tgt_comment = tgt_col
                    .get("COLUMN_COMMENT")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let src_extra = src_col.get("EXTRA").and_then(|v| v.as_str()).unwrap_or("");
                let tgt_extra = tgt_col.get("EXTRA").and_then(|v| v.as_str()).unwrap_or("");

                let mut changes: Vec<String> = vec![];
                if src_type != tgt_type {
                    changes.push(format!("类型: {} → {}", tgt_type, src_type));
                }
                if src_nullable != tgt_nullable {
                    changes.push(format!("允许NULL: {} → {}", tgt_nullable, src_nullable));
                }
                if src_default != tgt_default {
                    changes.push(format!("默认值: {} → {}", tgt_default, src_default));
                }
                if src_comment != tgt_comment {
                    changes.push(format!("注释: '{}' → '{}'", tgt_comment, src_comment));
                }
                if src_extra != tgt_extra {
                    changes.push(format!("额外: {} → {}", tgt_extra, src_extra));
                }

                if !changes.is_empty() {
                    let sql = if db_type == "sqlite" {
                        if !sqlite_rebuild_used {
                            sqlite_rebuild_used = true;
                            sqlite_rebuild_sql.clone()
                        } else {
                            format!(
                                "-- Column '{}' 的修改已包含在表 {} 的重建语句中",
                                name, tgt_table
                            )
                        }
                    } else {
                        let col_def = build_col_def_from_info(src_col, &db_type);
                        format!(
                            "ALTER TABLE {} MODIFY COLUMN {};",
                            quote_ident(tgt_table, &db_type),
                            col_def
                        )
                    };
                    diffs.push(serde_json::json!({
                        "tableName": tgt_table,
                        "diffType": "column_modified",
                        "columnName": name,
                        "sourceValue": src_col,
                        "targetValue": tgt_col,
                        "sql": sql
                    }));
                }
            }
        }

        // === Compare indexes (case-insensitive, skip PRIMARY) ===
        // Group index rows by index name → { name, unique, columns[] }
        let src_idx_map = group_indexes(&src_idxs);
        let tgt_idx_map = group_indexes(&tgt_idxs);

        if !(db_type == "sqlite" && sqlite_rebuild_used) {
            for (idx_key, src_idx) in &src_idx_map {
                let idx_name = src_idx["name"].as_str().unwrap_or("");
                if idx_name.to_uppercase() == "PRIMARY"
                    || idx_name.to_lowercase().starts_with("sqlite_autoindex_")
                {
                    continue;
                }
                if let Some(tgt_idx) = tgt_idx_map.get(idx_key) {
                    // Index exists in both — compare columns and uniqueness
                    let src_cols_str = src_idx["columns"].as_str().unwrap_or("");
                    let tgt_cols_str = tgt_idx["columns"].as_str().unwrap_or("");
                    let src_unique = src_idx["unique"].as_bool().unwrap_or(false);
                    let tgt_unique = tgt_idx["unique"].as_bool().unwrap_or(false);
                    if src_cols_str != tgt_cols_str || src_unique != tgt_unique {
                        diffs.push(serde_json::json!({
                            "tableName": tgt_table,
                            "diffType": "index_modified",
                            "sourceValue": src_idx,
                            "targetValue": tgt_idx,
                            "sql": format!(
                                "{} {}",
                                drop_index_sql(idx_name, tgt_table, &db_type),
                                create_index_sql(idx_name, tgt_table, src_cols_str, src_unique, &db_type)
                            )
                        }));
                    }
                } else {
                    // Index only in source → need to create
                    let src_cols_str = src_idx["columns"].as_str().unwrap_or("");
                    let unique = src_idx["unique"].as_bool().unwrap_or(false);
                    diffs.push(serde_json::json!({
                        "tableName": tgt_table,
                        "diffType": "index_added",
                        "sourceValue": src_idx,
                        "sql": create_index_sql(idx_name, tgt_table, src_cols_str, unique, &db_type)
                    }));
                }
            }

            for (idx_key, tgt_idx) in &tgt_idx_map {
                let idx_name = tgt_idx["name"].as_str().unwrap_or("");
                if idx_name.to_uppercase() == "PRIMARY"
                    || idx_name.to_lowercase().starts_with("sqlite_autoindex_")
                {
                    continue;
                }
                if !src_idx_map.contains_key(idx_key) {
                    diffs.push(serde_json::json!({
                        "tableName": tgt_table,
                        "diffType": "index_removed",
                        "targetValue": tgt_idx,
                        "sql": format!("-- Index '{}' only exists in target (manual intervention required)", idx_name)
                    }));
                }
            }
        }

        // === Compare primary keys ===
        let src_pks = extract_primary_keys(&src_cols);
        let tgt_pks = extract_primary_keys(&tgt_cols);
        let src_pk_str = src_pks.join(",");
        let tgt_pk_str = tgt_pks.join(",");
        if !src_pk_str.is_empty() && !tgt_pk_str.is_empty() && src_pk_str != tgt_pk_str {
            diffs.push(serde_json::json!({
                "tableName": tgt_table,
                "diffType": "primary_key_changed",
                "sourceValue": src_pks,
                "targetValue": tgt_pks,
                "sql": format!("-- Primary key differs: source({}) vs target({}) — manual intervention required", src_pk_str, tgt_pk_str)
            }));
        }
    }

    Ok(serde_json::json!({
        "success": true,
        "source_tables": src_tables_result.unwrap_or(serde_json::json!({})),
        "target_tables": tgt_tables_result.unwrap_or(serde_json::json!({})),
        "diffs": diffs
    }))
}

#[allow(non_snake_case)]
pub async fn db_execute_structure_sync(
    id: String,
    sqls: Vec<String>,
    targetDbName: String,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] db_execute_structure_sync() called, {} statements",
        sqls.len()
    );
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };

    let mut executed = 0u64;
    let mut errors: Vec<String> = vec![];

    // B3 修复：MySQL/SQLite 用同一物理连接执行事务；Postgres 单连接客户端本身即真事务
    if let DbConnection::MySql(p) = &conn {
        let (executed, errors) = execute_mysql_transaction(p, &sqls, if targetDbName.is_empty() { None } else { Some(targetDbName.as_str()) }).await?;
        return Ok(serde_json::json!({ "success": errors.is_empty(), "executed": executed, "errors": errors }));
    }
    if let DbConnection::Sqlite(cfg) = &conn {
        let (executed, errors) = execute_sqlite_transaction(cfg, &sqls).await?;
        return Ok(serde_json::json!({ "success": errors.is_empty(), "executed": executed, "errors": errors }));
    }

    // PostgreSQL: BEGIN/中间/COMMIT 在同一 client 连接上
    let begin_result = match &conn {
        DbConnection::Postgres(c) => execute_postgres_query(c.as_ref(), "BEGIN").await,
        _ => Err("Unsupported database type".to_string()),
    };
    if let Err(e) = begin_result {
        return Ok(
            serde_json::json!({ "success": false, "executed": 0, "errors": vec![format!("Failed to start transaction: {}", e)] }),
        );
    }

    for sql in &sqls {
        let trimmed = sql.trim();
        if trimmed.is_empty() || trimmed.starts_with("--") {
            continue;
        }

        let r = match &conn {
            DbConnection::Postgres(c) => execute_postgres_query(c.as_ref(), trimmed).await,
            _ => Err("Unsupported database type".to_string()),
        };

        match r {
            Ok(_) => executed += 1,
            Err(e) => {
                errors.push(format!(
                    "Error executing \"{}\": {}",
                    trimmed.chars().take(100).collect::<String>(),
                    e
                ));
                let _ = match &conn {
                    DbConnection::Postgres(c) => execute_postgres_query(c.as_ref(), "ROLLBACK").await,
                    _ => Err("Unsupported".to_string()),
                };
                return Ok(
                    serde_json::json!({ "success": false, "executed": executed, "errors": errors }),
                );
            }
        }
    }

    if let Err(e) = match &conn {
        DbConnection::Postgres(c) => execute_postgres_query(c.as_ref(), "COMMIT").await,
        _ => Err("Unsupported".to_string()),
    } {
        errors.push(format!("COMMIT failed: {}", e));
        return Ok(serde_json::json!({ "success": false, "executed": executed, "errors": errors }));
    }

    Ok(serde_json::json!({ "success": true, "executed": executed, "errors": errors }))
}

/// Pure row-diff helper shared by db_compare_data and Lite data sync UI.
/// Builds maps keyed by primary key values and reports insert/update/delete diffs.
pub fn diff_rows_by_pk(
    src_rows: &[serde_json::Value],
    tgt_rows: &[serde_json::Value],
    primary_keys: &[String],
) -> serde_json::Value {
    let mut src_map: std::collections::HashMap<String, &serde_json::Value> =
        std::collections::HashMap::new();
    let mut tgt_map: std::collections::HashMap<String, &serde_json::Value> =
        std::collections::HashMap::new();

    for row in src_rows {
        src_map.insert(row_key(row, primary_keys), row);
    }
    for row in tgt_rows {
        tgt_map.insert(row_key(row, primary_keys), row);
    }

    let mut diffs: Vec<serde_json::Value> = vec![];
    let mut total_inserts = 0;
    let mut total_updates = 0;
    let mut total_deletes = 0;

    for (key, src_row) in &src_map {
        if !tgt_map.contains_key(key) {
            let pk = extract_pk(src_row, primary_keys);
            diffs.push(serde_json::json!({
                "diffType": "insert",
                "primaryKey": pk,
                "sourceRow": src_row
            }));
            total_inserts += 1;
        } else {
            let tgt_row = tgt_map[key];
            if rows_differ(src_row, tgt_row, primary_keys) {
                let pk = extract_pk(src_row, primary_keys);
                diffs.push(serde_json::json!({
                    "diffType": "update",
                    "primaryKey": pk,
                    "sourceRow": src_row,
                    "targetRow": tgt_row
                }));
                total_updates += 1;
            }
        }
    }

    for (key, tgt_row) in &tgt_map {
        if !src_map.contains_key(key) {
            let pk = extract_pk(tgt_row, primary_keys);
            diffs.push(serde_json::json!({
                "diffType": "delete",
                "primaryKey": pk,
                "targetRow": tgt_row
            }));
            total_deletes += 1;
        }
    }

    serde_json::json!({
        "success": true,
        "diffs": diffs,
        "totalInserts": total_inserts,
        "totalUpdates": total_updates,
        "totalDeletes": total_deletes
    })
}

/// Rename row keys according to field mapping (source column -> target column).
/// Empty target name means skip the column; unmapped columns keep their name.
pub fn apply_field_mapping(
    row: &serde_json::Value,
    mapping: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let Some(obj) = row.as_object() else {
        return row.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, v) in obj {
        let mapped = mapping.get(k).and_then(|m| m.as_str()).map(str::to_string).or_else(|| {
            mapping
                .iter()
                .find(|(mk, _)| mk.eq_ignore_ascii_case(k))
                .and_then(|(_, mv)| mv.as_str())
                .map(str::to_string)
        });
        let target = mapped.unwrap_or_else(|| k.clone());
        if target.trim().is_empty() {
            continue;
        }
        out.insert(target, v.clone());
    }
    serde_json::Value::Object(out)
}

pub async fn db_compare_data(
    source_id: String,
    target_id: String,
    table_name: String,
    primary_keys: Vec<String>,
    source_db: String,
    target_db: String,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] db_compare_data() called for table: {}",
        table_name
    );

    // Fetch all rows from source and target
    let src_result = db_get_table_data(
        source_id,
        source_db,
        table_name.clone(),
        100000,
        0,
        None,
        None,
    )
    .await;
    let tgt_result = db_get_table_data(
        target_id,
        target_db,
        table_name.clone(),
        100000,
        0,
        None,
        None,
    )
    .await;

    let src_rows: Vec<serde_json::Value> = match &src_result {
        Ok(v) => v
            .get("rows")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default(),
        Err(e) => return Err(format!("Source query failed: {}", e)),
    };
    let tgt_rows: Vec<serde_json::Value> = match &tgt_result {
        Ok(v) => v
            .get("rows")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default(),
        Err(e) => return Err(format!("Target query failed: {}", e)),
    };

    Ok(diff_rows_by_pk(&src_rows, &tgt_rows, &primary_keys))
}

pub async fn db_execute_data_sync(params: serde_json::Value) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] db_execute_data_sync() called");

    let target_id = params
        .get("targetConnectionId")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let table_name = params
        .get("tableName")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let db_name = params
        .get("targetDbName")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let primary_keys: Vec<String> = params
        .get("primaryKeys")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let diffs = params
        .get("diffs")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let use_transaction = params
        .get("useTransaction")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let clear_target = params
        .get("clearTarget")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let field_mapping: Option<serde_json::Map<String, serde_json::Value>> = params
        .get("fieldMapping")
        .and_then(|v| v.as_object())
        .cloned();

    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(target_id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };

    let mut inserted = 0u64;
    let mut updated = 0u64;
    let mut deleted = 0u64;
    let mut errors: Vec<String> = vec![];

    // 先收集语句（保留 diffType 用于计数），再由各数据库类型在同一连接上执行事务（B3 修复）
    let mut statements: Vec<(String, String)> = vec![];
    if clear_target && !table_name.is_empty() {
        let db_type = match &conn {
            DbConnection::MySql(_) => "mysql",
            DbConnection::Postgres(_) => "postgresql",
            DbConnection::Sqlite(_) => "sqlite",
            _ => "mysql",
        };
        statements.push((
            "clear".to_string(),
            format!("DELETE FROM {};", quote_ident(table_name, db_type)),
        ));
    }
    for diff in &diffs {
        let diff_type = diff.get("diffType").and_then(|v| v.as_str()).unwrap_or("");
        let source_row = diff.get("sourceRow").cloned();
        let pk = diff.get("primaryKey").cloned();
        let mapped_source = source_row.map(|row| {
            if let Some(mapping) = &field_mapping {
                apply_field_mapping(&row, mapping)
            } else {
                row
            }
        });
        let mapped_pk = pk.map(|pk_val| {
            if let Some(mapping) = &field_mapping {
                apply_field_mapping(&pk_val, mapping)
            } else {
                pk_val
            }
        });
        let sql = match diff_type {
            "insert" => mapped_source.as_ref().map(|row| generate_insert_sql(table_name, row, &conn)),
            "update" => mapped_source.as_ref().map(|row| generate_update_sql(table_name, row, &primary_keys, &conn)),
            "delete" => mapped_pk.as_ref().map(|pk_val| generate_delete_sql(table_name, pk_val, &primary_keys, &conn)),
            _ => None,
        };
        match sql {
            Some(s) => statements.push((diff_type.to_string(), s)),
            None => errors.push(format!("{}: missing row/primaryKey", diff_type)),
        }
    }

    // 各数据库类型在事务连接上执行（MySQL/SQLite 用同一物理连接，PG 用同一 client）
    let mut count = |t: &str| match t {
        "insert" => inserted += 1,
        "update" => updated += 1,
        "delete" => deleted += 1,
        _ => {}
    };
    match &conn {
        DbConnection::MySql(p) => {
            let mut c = p.get_conn().await.map_err(|e| e.to_string())?;
            if !db_name.is_empty() {
                let _ = c.query_drop(format!("USE `{}`", db_name.replace('`', "``"))).await;
            }
            if use_transaction {
                c.query_drop("BEGIN").await.map_err(|e| format!("BEGIN failed: {}", e))?;
            }
            for (t, sql) in &statements {
                if let Err(e) = c.query_drop(sql).await {
                    errors.push(format!("{}: {}", t, e));
                    if use_transaction { let _ = c.query_drop("ROLLBACK").await; break; }
                } else {
                    count(t);
                }
            }
            if use_transaction && errors.is_empty() {
                let _ = c.query_drop("COMMIT").await;
            }
        }
        DbConnection::Sqlite(cfg) => {
            let db_path = cfg.path.as_deref().ok_or("SQLite database path required")?.to_string();
            let statements = statements.clone();
            let use_transaction = use_transaction;
            let (n_i, n_u, n_d, errs) = tokio::task::spawn_blocking(move || {
                let mut c = rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
                    .map_err(|e| format!("SQLite open failed: {}", e))?;
                let mut n_i = 0u64; let mut n_u = 0u64; let mut n_d = 0u64; let mut errs: Vec<String> = vec![];
                if use_transaction {
                    let tx = c.transaction().map_err(|e| format!("SQLite BEGIN failed: {}", e))?;
                    for (t, sql) in &statements {
                        if let Err(e) = tx.execute_batch(sql) {
                            errs.push(format!("{}: {}", t, e));
                            return Ok::<_, String>((n_i, n_u, n_d, errs)); // tx drop 自动回滚
                        }
                        match t.as_str() { "insert" => n_i += 1, "update" => n_u += 1, "delete" => n_d += 1, _ => {} }
                    }
                    tx.commit().map_err(|e| format!("SQLite COMMIT failed: {}", e))?;
                } else {
                    for (t, sql) in &statements {
                        if let Err(e) = c.execute_batch(sql) {
                            errs.push(format!("{}: {}", t, e));
                            break;
                        }
                        match t.as_str() { "insert" => n_i += 1, "update" => n_u += 1, "delete" => n_d += 1, _ => {} }
                    }
                }
                Ok((n_i, n_u, n_d, errs))
            })
            .await
            .map_err(|e| e.to_string())??;
            inserted += n_i; updated += n_u; deleted += n_d; errors.extend(errs);
        }
        DbConnection::Postgres(c) => {
            if use_transaction {
                let _ = execute_postgres_query(c.as_ref(), "BEGIN").await;
            }
            for (t, sql) in &statements {
                let r = execute_postgres_query(c.as_ref(), sql).await;
                match r {
                    Ok(_) => count(t),
                    Err(e) => {
                        errors.push(format!("{}: {}", t, e));
                        if use_transaction { let _ = execute_postgres_query(c.as_ref(), "ROLLBACK").await; break; }
                    }
                }
            }
            if use_transaction && errors.is_empty() {
                let _ = execute_postgres_query(c.as_ref(), "COMMIT").await;
            }
        }
        _ => return Err("Unsupported DB type".to_string()),
    }

    Ok(serde_json::json!({
        "success": errors.is_empty(),
        "inserted": inserted,
        "updated": updated,
        "deleted": deleted,
        "cleared": clear_target,
        "errors": errors
    }))
}

// Backup
pub async fn db_backup_create(
    id: String,
    db_name: String,
    objects: Vec<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    // Export data to JSON
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    let mut backup = serde_json::Map::new();
    for obj in &objects {
        if let Some(table) = obj.get("table").and_then(|v| v.as_str()) {
            let data = match &conn {
                DbConnection::MySql(p) => {
                    execute_mysql_query(p, &format!("SELECT * FROM `{}`.`{}`", db_name, table))
                        .await
                }
                DbConnection::Postgres(c) => {
                    // db_name 是 database 不是 schema，不能直接当限定前缀
                    let qualified = pg_qualify_table(c, table).await;
                    execute_postgres_query(c, &format!("SELECT * FROM {}", qualified)).await
                }
                DbConnection::Sqlite(cfg) => {
                    execute_sqlite_query(cfg, &format!("SELECT * FROM \"{}\"", table)).await
                }
                _ => Err("Unsupported".to_string()),
            };
            backup.insert(table.to_string(), data.unwrap_or(serde_json::Value::Null));
        }
    }
    Ok(serde_json::json!({ "success": true, "data": backup }))
}

pub async fn db_backup_list(_id: Option<String>) -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({ "success": true, "backups": [] }))
}

pub async fn db_backup_restore(id: String, file: String) -> Result<serde_json::Value, String> {
    log::info!(
        "[db_backup_restore] Restoring backup for connection '{}' from file '{}'",
        id,
        file
    );

    // 1. Read file as binary (nb3 = gzipped JSON)
    let compressed = std::fs::read(&file).map_err(|e| format!("读取备份文件失败: {}", e))?;
    if compressed.is_empty() {
        return Err("备份文件为空（0 字节）".to_string());
    }

    // 2. Decompress gzip
    use std::io::Read;
    let mut decoder = flate2::read::GzDecoder::new(&compressed[..]);
    let mut json_str = String::new();
    decoder
        .read_to_string(&mut json_str)
        .map_err(|e| format!("解压备份文件失败（非有效的 .nb3 格式）: {}", e))?;

    // 3. Parse JSON payload
    let payload: serde_json::Value =
        serde_json::from_str(&json_str).map_err(|e| format!("解析备份文件失败: {}", e))?;

    let files = payload
        .get("files")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "备份文件格式错误：缺少 files 字段".to_string())?;
    let metadata = payload.get("metadata");

    // 4. Get connection from pool
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id)
            .cloned()
            .ok_or_else(|| format!("连接 '{}' 未找到，请先连接数据库", id))?
    };

    // Log restore info
    if let Some(meta) = metadata {
        let db_name = meta
            .get("databaseName")
            .and_then(|v| v.as_str())
            .unwrap_or("?");
        let obj_count = meta
            .get("objects")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        log::info!(
            "[db_backup_restore] Restoring to database '{}', {} objects, {} SQL files",
            db_name,
            obj_count,
            files.len()
        );
    }

    // 5. Execute all SQL statements against the database connection
    let mut executed = 0i64;
    let mut errors: Vec<String> = Vec::new();

    for (filename, sql_content) in files.iter() {
        let sql = match sql_content.as_str() {
            Some(s) => s,
            None => {
                errors.push(format!("{}: 非字符串内容", filename));
                continue;
            }
        };
        let trimmed = sql.trim();
        if trimmed.is_empty() || trimmed.starts_with("--") || trimmed.starts_with("//") {
            continue; // Skip comments/empty
        }

        match &conn {
            DbConnection::MySql(p) => match p.get_conn().await {
                Ok(mut mysql_conn) => {
                    if let Err(e) = mysql_conn.query_drop(trimmed).await {
                        errors.push(format!("{}: MySQL 执行失败: {}", filename, e));
                    } else {
                        executed += 1;
                    }
                }
                Err(e) => {
                    errors.push(format!("{}: MySQL 连接失败: {}", filename, e));
                }
            },
            DbConnection::Postgres(c) => match c.batch_execute(trimmed).await {
                Ok(_) => executed += 1,
                Err(e) => errors.push(format!("{}: PostgreSQL 执行失败: {}", filename, e)),
            },
            DbConnection::Sqlite(cfg) => {
                let db_path = match cfg.path.as_deref() {
                    Some(p) => p.to_string(),
                    None => {
                        errors.push(format!("{}: SQLite 数据库路径缺失", filename));
                        continue;
                    }
                };
                let sql_owned = trimmed.to_string();
                match tokio::task::spawn_blocking(move || {
                    let conn = rusqlite::Connection::open(&db_path)
                        .map_err(|e| format!("SQLite 打开失败: {}", e))?;
                    conn.execute_batch(&sql_owned)
                        .map_err(|e| format!("SQLite 执行失败: {}", e))?;
                    Ok::<_, String>(())
                })
                .await
                {
                    Ok(Ok(_)) => executed += 1,
                    Ok(Err(e)) => errors.push(format!("{}: {}", filename, e)),
                    Err(e) => errors.push(format!("{}: SQLite 任务失败: {}", filename, e)),
                }
            }
            DbConnection::Redis(_) => {
                return Err("Redis 不支持备份恢复操作".to_string());
            }
            DbConnection::Elasticsearch(_) => {
                return Err("Elasticsearch 不支持备份恢复操作".to_string());
            }
        }
    }

    let success = errors.is_empty();
    if !success {
        log::warn!(
            "[db_backup_restore] Restore completed with {} errors: {}",
            errors.len(),
            errors.join("; ")
        );
    }
    log::info!(
        "[db_backup_restore] Restore complete: executed={}, errors={}",
        executed,
        errors.len()
    );

    Ok(serde_json::json!({
        "success": success,
        "executed": executed,
        "errors": errors,
    }))
}

pub async fn db_backup_delete(file: String) -> Result<serde_json::Value, String> {
    std::fs::remove_file(&file).map_err(|e| format!("Failed to delete: {}", e))?;
    Ok(serde_json::json!({ "success": true }))
}

fn sqlite_backup_literal(v: &rusqlite::types::Value) -> String {
    match v {
        rusqlite::types::Value::Null => "NULL".to_string(),
        rusqlite::types::Value::Integer(n) => n.to_string(),
        rusqlite::types::Value::Real(f) => {
            if f.is_finite() {
                f.to_string()
            } else {
                "NULL".to_string()
            }
        }
        rusqlite::types::Value::Text(s) => format!("'{}'", s.replace('\'', "''")),
        rusqlite::types::Value::Blob(b) => {
            let hex: String = b.iter().map(|x| format!("{:02x}", x)).collect();
            format!("X'{}'", hex)
        }
    }
}

/// 校验一个 .nb3 备份文件是否可读（gzip 解压 + JSON 解析 + files 非空）。
pub fn db_backup_verify_file(file: &str) -> Result<serde_json::Value, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("读取备份文件失败: {}", e))?;
    if bytes.is_empty() {
        return Err("备份文件为空（0 字节）".to_string());
    }
    use std::io::Read;
    let mut decoder = flate2::read::GzDecoder::new(&bytes[..]);
    let mut json_str = String::new();
    decoder
        .read_to_string(&mut json_str)
        .map_err(|e| format!("解压备份文件失败（非有效 .nb3 gzip）: {}", e))?;
    let payload: serde_json::Value =
        serde_json::from_str(&json_str).map_err(|e| format!("解析备份 JSON 失败: {}", e))?;
    let files = payload
        .get("files")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "备份文件缺少 files 对象".to_string())?;
    if files.is_empty() {
        return Err("备份文件不含任何 SQL 对象".to_string());
    }
    let non_empty = files
        .values()
        .filter(|v| v.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false))
        .count();
    if non_empty == 0 {
        return Err("备份文件所有 SQL 内容为空".to_string());
    }
    let metadata = payload.get("metadata").cloned().unwrap_or(serde_json::Value::Null);
    Ok(serde_json::json!({
        "success": true,
        "verified": true,
        "file": file,
        "name": std::path::Path::new(file).file_name().and_then(|n| n.to_str()).unwrap_or(file),
        "size": bytes.len(),
        "files": files.len(),
        "nonEmptyFiles": non_empty,
        "metadata": metadata
    }))
}

/// 将选中的 SQLite 表/视图导出为真实 .nb3（gzip JSON，兼容 db_backup_restore）并落盘，
/// 写完后重新解压解析校验可读性。返回备份元数据（含 file/size/verified）。
pub async fn db_backup_create_file(
    id: String,
    db_name: String,
    objects: Vec<serde_json::Value>,
    out_dir: String,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    let cfg = match &conn {
        DbConnection::Sqlite(cfg) => cfg.clone(),
        _ => {
            return Err(
                "Lite 的 .nb3 文件备份当前仅支持 SQLite；MySQL/PostgreSQL 备份请使用原版 SuperTool"
                    .to_string(),
            )
        }
    };
    let db_path = cfg
        .path
        .clone()
        .ok_or_else(|| "SQLite 数据库路径缺失".to_string())?;
    let objects_for_blocking = objects.clone();
    let (files, table_count, row_count) = tokio::task::spawn_blocking(move || {
        let conn = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| format!("打开 SQLite 数据库失败: {}", e))?;
        let mut files = serde_json::Map::new();
        let mut table_count = 0u64;
        let mut row_count = 0u64;
        for obj in &objects_for_blocking {
            let kind = obj.get("type").and_then(|v| v.as_str()).unwrap_or("table");
            let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let include_data = obj
                .get("includeData")
                .and_then(|v| v.as_bool())
                .unwrap_or(kind == "table");
            if name.is_empty() {
                continue;
            }
            let sql_type = if kind == "view" { "view" } else { "table" };
            let ddl: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = ?1 AND name = ?2",
                    rusqlite::params![sql_type, name],
                    |r| r.get::<_, Option<String>>(0),
                )
                .map_err(|e| format!("读取 {} '{}' 的建表语句失败: {}", sql_type, name, e))?;
            let Some(ddl) = ddl.filter(|s| !s.trim().is_empty()) else {
                return Err(format!("{} '{}' 在 SQLite 库中不存在或缺少 DDL", sql_type, name));
            };
            let mut sql = String::new();
            if kind == "view" {
                sql.push_str(&format!("DROP VIEW IF EXISTS \"{}\";\n", name.replace('"', "\"\"")));
                sql.push_str(ddl.trim());
                if !sql.trim_end().ends_with(';') {
                    sql.push(';');
                }
                files.insert(format!("view__{}.sql", name), serde_json::Value::String(sql));
                continue;
            }
            table_count += 1;
            sql.push_str(&format!("DROP TABLE IF EXISTS \"{}\";\n", name.replace('"', "\"\"")));
            sql.push_str(ddl.trim());
            if !sql.trim_end().ends_with(';') {
                sql.push(';');
            }
            if include_data {
                let quoted = format!("\"{}\"", name.replace('"', "\"\""));
                let mut stmt = conn
                    .prepare(&format!("SELECT * FROM {}", quoted))
                    .map_err(|e| format!("读取表 '{}' 数据失败: {}", name, e))?;
                let col_names: Vec<String> = stmt
                    .column_names()
                    .iter()
                    .map(|s| format!("\"{}\"", s.replace('"', "\"\"")))
                    .collect();
                let col_count = col_names.len();
                let mut rows = stmt
                    .query([])
                    .map_err(|e| format!("查询表 '{}' 数据失败: {}", name, e))?;
                let mut insert_prefix = format!(
                    "INSERT INTO {} ({}) VALUES (",
                    quoted,
                    col_names.join(", ")
                );
                while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                    let mut vals = Vec::with_capacity(col_count);
                    for i in 0..col_count {
                        let v = row
                            .get::<_, rusqlite::types::Value>(i)
                            .map_err(|e| e.to_string())?;
                        vals.push(sqlite_backup_literal(&v));
                    }
                    sql.push('\n');
                    sql.push_str(&insert_prefix);
                    sql.push_str(&vals.join(", "));
                    sql.push_str(");");
                    insert_prefix.clear();
                    insert_prefix.push_str("INSERT INTO ");
                    insert_prefix.push_str(&quoted);
                    insert_prefix.push_str(" (");
                    insert_prefix.push_str(&col_names.join(", "));
                    insert_prefix.push_str(") VALUES (");
                    row_count += 1;
                }
            }
            sql.push('\n');
            files.insert(format!("table__{}.sql", name), serde_json::Value::String(sql));
        }
        if files.is_empty() {
            return Err("未选择任何要备份的对象".to_string());
        }
        Ok::<_, String>((files, table_count, row_count))
    })
    .await
    .map_err(|e| e.to_string())??;

    let backup_time = chrono::Utc::now().to_rfc3339();
    let database_label = if db_name.trim().is_empty() {
        cfg.path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name().and_then(|n| n.to_str()))
            .unwrap_or("main")
            .to_string()
    } else {
        db_name.clone()
    };
    let payload = serde_json::json!({
        "files": files,
        "metadata": {
            "connectionId": cfg.id,
            "connectionName": cfg.name,
            "connectionType": "sqlite",
            "databaseName": database_label,
            "backupTime": backup_time,
            "objects": objects,
            "format": "super-tool-nb3",
            "tables": table_count,
            "rows": row_count
        }
    });
    let json_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let mut encoder = flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    );
    use std::io::Write;
    encoder
        .write_all(&json_bytes)
        .map_err(|e| format!("压缩备份失败: {}", e))?;
    let compressed = encoder
        .finish()
        .map_err(|e| format!("写入备份失败: {}", e))?;

    let dir = std::path::Path::new(&out_dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("创建备份目录失败: {}", e))?;
    let sanitize = |s: &str| -> String {
        let out: String = s
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let trimmed = out.trim_matches('_').to_string();
        if trimmed.is_empty() { "db".to_string() } else { trimmed.chars().take(28).collect() }
    };
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S_%3f").to_string();
    let file_name = format!(
        "{}_{}_{}.nb3",
        sanitize(&cfg.name),
        sanitize(&database_label),
        stamp
    );
    let file_path = dir.join(&file_name);
    std::fs::write(&file_path, &compressed)
        .map_err(|e| format!("写入备份文件失败: {}", e))?;
    let file_str = file_path.to_string_lossy().to_string();
    let verify = db_backup_verify_file(&file_str)?;
    Ok(serde_json::json!({
        "success": true,
        "verified": true,
        "file": file_str,
        "name": file_name,
        "size": compressed.len(),
        "backupTime": backup_time,
        "objects": objects,
        "connectionId": cfg.id,
        "connectionName": cfg.name,
        "connectionType": "sqlite",
        "databaseName": database_label,
        "verifiedDetail": verify
    }))
}

/// 列出备份目录中的 .nb3 文件，并逐个校验可读性。
pub async fn db_backup_list_dir(
    out_dir: String,
    connection_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let dir = std::path::Path::new(&out_dir);
    if !dir.exists() {
        return Ok(serde_json::json!({ "success": true, "backups": [] }));
    }
    let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("nb3"))
        .collect();
    entries.sort();
    let mut backups: Vec<serde_json::Value> = vec![];
    for path in entries {
        let file_str = path.to_string_lossy().to_string();
        let Ok(verify) = db_backup_verify_file(&file_str) else {
            continue;
        };
        let meta = verify.get("metadata").cloned().unwrap_or(serde_json::Value::Null);
        let row_conn_id = meta
            .get("connectionId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(filter) = &connection_id
            && !filter.is_empty()
            && row_conn_id != *filter
        {
            continue;
        }
        backups.push(serde_json::json!({
            "file": file_str,
            "name": verify["name"],
            "size": verify["size"],
            "backupTime": meta.get("backupTime").cloned().unwrap_or(serde_json::Value::Null),
            "objects": meta.get("objects").cloned().unwrap_or(serde_json::json!([])),
            "connectionId": row_conn_id,
            "connectionName": meta.get("connectionName").cloned().unwrap_or(serde_json::Value::Null),
            "connectionType": meta.get("connectionType").cloned().unwrap_or(serde_json::Value::Null),
            "databaseName": meta.get("databaseName").cloned().unwrap_or(serde_json::Value::Null),
            "verified": true,
            "files": verify["files"],
            "tables": meta.get("tables").cloned().unwrap_or(serde_json::Value::Null),
            "rows": meta.get("rows").cloned().unwrap_or(serde_json::Value::Null)
        }));
    }
    backups.reverse();
    Ok(serde_json::json!({ "success": true, "backups": backups }))
}

// Redis operations
pub async fn db_redis_databases(id: String) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    if let DbConnection::Redis(c) = conn {
        // Query INFO keyspace to get per-db key counts
        let info: String = redis::cmd("INFO")
            .arg("keyspace")
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis INFO failed: {}", e))?;

        // Parse lines like: db0:keys=5,expires=0,avg_ttl=0
        let mut databases: Vec<serde_json::Value> = Vec::new();
        for line in info.lines() {
            let line = line.trim();
            if !line.starts_with("db") {
                continue;
            }
            // Format: dbN:keys=K,...
            if let Some(colon_idx) = line.find(':') {
                let db_part = &line[..colon_idx]; // "db0"
                let rest = &line[colon_idx + 1..]; // "keys=5,expires=0,avg_ttl=0"
                if let Some(db_num_str) = db_part.strip_prefix("db") {
                    if let Ok(db_num) = db_num_str.parse::<i64>() {
                        let keys = rest
                            .split(',')
                            .find_map(|kv| {
                                let mut parts = kv.splitn(2, '=');
                                if parts.next() == Some("keys") {
                                    parts.next().and_then(|v| v.parse::<i64>().ok())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        databases.push(serde_json::json!({ "db": db_num, "keys": keys }));
                    }
                }
            }
        }

        // If no databases found in INFO (empty Redis), default to db0
        if databases.is_empty() {
            databases.push(serde_json::json!({ "db": 0, "keys": 0 }));
        }

        Ok(serde_json::json!({ "success": true, "databases": databases }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_keys(
    id: String,
    db_index: i64,
    pattern: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        // S9: KEYS → SCAN 迭代，避免大 key 空间阻塞 Redis
        let keys = redis_scan_all_keys(&c, &pattern, 100_000).await?;
        Ok(serde_json::json!({ "success": true, "keys": keys }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_keys_tree(
    id: String,
    db_index: i64,
    pattern: String,
    prefix_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    let DbConnection::Redis(c) = conn else {
        return Err("Not a Redis connection".to_string());
    };

    // 前缀按字节处理：Redis 键二进制安全，非 UTF-8 段用 lossy 文本再拼回 MATCH 会匹配不到。
    // 前端展开目录时优先传 prefixB64（该目录完整前缀的 base64），旧调用方仍可传 pattern。
    let prefix_bytes: Vec<u8> = match &prefix_b64 {
        Some(b) if !b.is_empty() => B64.decode(b).unwrap_or_else(|_| pattern.as_bytes().to_vec()),
        _ => {
            if pattern == "*" || pattern.is_empty() {
                Vec::new()
            } else {
                pattern.as_bytes().to_vec()
            }
        }
    };
    // SCAN MATCH = 前缀 + '*'（前缀为空时即 '*'，扫全库）
    let mut match_bytes = prefix_bytes.clone();
    match_bytes.push(b'*');

    let raw_keys = {
        let mut raw: Vec<Vec<u8>> = Vec::new();
        let mut cursor: u64 = 0;
        loop {
            let (next_cursor, batch): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(&match_bytes)
                .arg("COUNT")
                .arg(1000)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis SCAN failed: {}", e))?;
            raw.extend(batch);
            cursor = next_cursor;
            if cursor == 0 || raw.len() >= 100_000 {
                break;
            }
        }
        raw.truncate(100_000);
        raw
    };

    // 按前缀之后的「下一段」分组：还带 `:` 的算文件夹，其余是当前层叶子。
    // 文件夹带 pathB64（含结尾冒号的完整前缀），叶子带 keyB64（真实键名字节）。
    let mut folders: std::collections::BTreeMap<String, (u64, String)> =
        std::collections::BTreeMap::new();
    let mut leaves: Vec<(String, Vec<u8>)> = Vec::new();
    for k in &raw_keys {
        let rest: &[u8] = if !prefix_bytes.is_empty() && k.starts_with(&prefix_bytes) {
            &k[prefix_bytes.len()..]
        } else {
            k.as_slice()
        };
        match rest.iter().position(|&b| b == b':') {
            Some(i) if i > 0 => {
                let name = String::from_utf8_lossy(&rest[..i]).into_owned();
                let mut full = prefix_bytes.clone();
                full.extend_from_slice(&rest[..=i]);
                let path_b64 = B64.encode(&full);
                let e = folders.entry(name).or_insert((0, path_b64));
                e.0 += 1;
            }
            _ => leaves.push((String::from_utf8_lossy(rest).into_owned(), k.clone())),
        }
    }

    // 叶子补真实类型（数量可控才逐个 TYPE，避免大 key 空间下大量往返）
    let probe_types = leaves.len() <= 300;
    let mut leaf_objs: Vec<serde_json::Value> = Vec::with_capacity(leaves.len());
    for (name, raw) in &leaves {
        let mut key_type = "string".to_string();
        if probe_types {
            if let Ok(Some(t)) = redis::cmd("TYPE")
                .arg(raw)
                .query_async::<Option<String>>(&mut c.clone())
                .await
            {
                key_type = t;
            }
        }
        leaf_objs.push(serde_json::json!({
            "name": name,
            "type": key_type,
            "keyB64": B64.encode(raw),
        }));
    }

    let folder_objs: Vec<serde_json::Value> = folders
        .into_iter()
        .map(|(name, (count, path_b64))| {
            serde_json::json!({ "name": name, "count": count, "pathB64": path_b64 })
        })
        .collect();

    Ok(serde_json::json!({
        "success": true,
        "folders": folder_objs,
        "leaves": leaf_objs,
        "hasMore": raw_keys.len() >= 100_000,
        "scanned": raw_keys.len(),
    }))
}

pub async fn db_redis_keys_by_type(
    id: String,
    db_index: i64,
    pattern: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let match_pattern = if pattern.is_empty() || pattern == "*" { "*" } else { &pattern };
        let all_keys = redis_scan_all_keys(&c, match_pattern, 100_000).await?;

        // 按类型分组：TYPE 用 pipeline 分批，避免逐键往返（5k 键曾耗时 60s+）
        let mut keys_by_type: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for chunk in all_keys.chunks(500) {
            let mut pipe = redis::pipe();
            for key in chunk {
                pipe.cmd("TYPE").arg(key);
            }
            let types: Vec<String> = pipe
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis TYPE pipeline failed: {}", e))?;
            for (key, ktype) in chunk.iter().zip(types.into_iter()) {
                keys_by_type.entry(ktype).or_default().push(key.clone());
            }
        }
        Ok(serde_json::json!({ "success": true, "keysByType": keys_by_type }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_key_info(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let kb = redis_key_bytes(&key, &key_b64);
        let key_type: String = redis::cmd("TYPE")
            .arg(&kb)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis TYPE failed: {}", e))?;
        let ttl: i64 = redis::cmd("TTL")
            .arg(&kb)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis TTL failed: {}", e))?;
        // Compute length based on type
        let length: i64 = match key_type.as_str() {
            "string" => redis::cmd("STRLEN").arg(&kb).query_async(&mut c.clone()).await,
            "hash" => redis::cmd("HLEN").arg(&kb).query_async(&mut c.clone()).await,
            "list" => redis::cmd("LLEN").arg(&kb).query_async(&mut c.clone()).await,
            "set" => redis::cmd("SCARD").arg(&kb).query_async(&mut c.clone()).await,
            "zset" => redis::cmd("ZCARD").arg(&kb).query_async(&mut c.clone()).await,
            "stream" => redis::cmd("XLEN").arg(&kb).query_async(&mut c.clone()).await,
            _ => Ok(0i64),
        }
        .map_err(|e| format!("Redis length command failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "type": key_type, "ttl": ttl, "length": length }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_key_value(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let kb = redis_key_bytes(&key, &key_b64);
        let key_type: String = redis::cmd("TYPE")
            .arg(&kb)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis TYPE failed: {}", e))?;
        let (val, binary) = redis_raw_value(&c, &key, &key_type).await?;
        Ok(serde_json::json!({ "success": true, "value": val, "type": key_type, "binary": binary }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_set_key(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
    value: String,
    ttl: i64,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let kb = redis_key_bytes(&key, &key_b64);
        if ttl > 0 {
            redis::cmd("SETEX")
                .arg(&kb)
                .arg(ttl)
                .arg(&value)
                .query_async::<()>(&mut c.clone())
                .await
                .map_err(|e| format!("Redis SETEX failed: {}", e))?;
        } else {
            redis::cmd("SET")
                .arg(&kb)
                .arg(&value)
                .query_async::<()>(&mut c.clone())
                .await
                .map_err(|e| format!("Redis SET failed: {}", e))?;
        }
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_add_key(
    id: String,
    db_index: i64,
    key_type: String,
    key: String,
    value: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        match key_type.as_str() {
            "string" => redis::cmd("SET")
                .arg(&key)
                .arg(value.as_str().unwrap_or(""))
                .query_async::<()>(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?,
            "hash" => {
                if let Some(obj) = value.as_object() {
                    let mut cmd = redis::Cmd::new();
                    cmd.arg("HMSET").arg(&key);
                    for (k, v) in obj {
                        cmd.arg(k).arg(v.as_str().unwrap_or(""));
                    }
                    cmd.query_async::<()>(&mut c.clone())
                        .await
                        .map_err(|e| format!("Redis command failed: {}", e))?;
                }
            }
            "list" => redis::cmd("RPUSH")
                .arg(&key)
                .arg(value.as_str().unwrap_or(""))
                .query_async::<()>(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?,
            "set" => redis::cmd("SADD")
                .arg(&key)
                .arg(value.as_str().unwrap_or(""))
                .query_async::<()>(&mut c.clone())
                .await
                .map_err(|e| format!("Redis command failed: {}", e))?,
            _ => return Err(format!("Unsupported Redis type: {}", key_type)),
        }
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_delete_key(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let kb = redis_key_bytes(&key, &key_b64);
        redis::cmd("DEL")
            .arg(&kb)
            .query_async::<()>(&mut c.clone())
            .await
            .map_err(|e| format!("Redis DEL failed: {}", e))?;
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_exec(
    id: String,
    db_index: i64,
    command: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let parts: Vec<&str> = command.split_whitespace().collect();
        if parts.is_empty() {
            return Err("Empty command".to_string());
        }
        let mut cmd = redis::Cmd::new();
        cmd.arg(parts[0]);
        for p in &parts[1..] {
            cmd.arg(p);
        }
        let result: redis::Value = cmd
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis exec failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "result": redis_value_to_json(&result) }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

#[allow(unused_variables)]
pub async fn db_redis_scan_keys(
    id: String,
    db_index: i64,
    pattern: String,
    type_filter: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        // S9: KEYS → SCAN 迭代，避免大 key 空间阻塞 Redis
        let keys = redis_scan_all_keys(&c, &pattern, 100_000).await?;
        Ok(serde_json::json!({ "success": true, "keys": keys }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

// Stream commands
pub async fn db_redis_streams(
    id: String,
    db_index: i64,
    pattern: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        // S9: KEYS → SCAN 迭代，避免大 key 空间阻塞 Redis
        let keys = redis_scan_all_keys(&c, &pattern, 100_000).await?;
        Ok(serde_json::json!({ "success": true, "streams": keys }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_info(
    id: String,
    db_index: i64,
    stream: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let info: HashMap<String, String> = redis::cmd("XINFO")
            .arg("STREAM")
            .arg(&stream)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XINFO failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "info": info }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_messages(
    id: String,
    db_index: i64,
    stream: String,
    count: i64,
    start: String,
    end: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let end_arg = if end.is_empty() { "+" } else { &end };
        let msgs: Vec<Vec<(String, Vec<(String, String)>)>> = redis::cmd("XRANGE")
            .arg(&stream)
            .arg(&start)
            .arg(end_arg)
            .arg("COUNT")
            .arg(count)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XRANGE failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "messages": msgs }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_add(
    id: String,
    db_index: i64,
    stream: String,
    data: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let mut cmd = redis::Cmd::new();
        cmd.arg("XADD").arg(&stream).arg("*");
        for (k, v) in &data {
            cmd.arg(k).arg(v);
        }
        let msg_id: String = cmd
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XADD failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "message_id": msg_id }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_del(
    id: String,
    db_index: i64,
    stream: String,
    msg_id: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let removed: i64 = redis::cmd("XDEL")
            .arg(&stream)
            .arg(&msg_id)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XDEL failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "removed": removed }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_delete(
    id: String,
    db_index: i64,
    stream: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        redis::cmd("DEL")
            .arg(&stream)
            .query_async::<()>(&mut c.clone())
            .await
            .map_err(|e| format!("Redis DEL failed: {}", e))?;
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_group_create(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        redis::cmd("XGROUP")
            .arg("CREATE")
            .arg(&stream)
            .arg(&group)
            .arg("$")
            .arg("MKSTREAM")
            .query_async::<()>(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XGROUP CREATE failed: {}", e))?;
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_group_destroy(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        redis::cmd("XGROUP")
            .arg("DESTROY")
            .arg(&stream)
            .arg(&group)
            .query_async::<()>(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XGROUP DESTROY failed: {}", e))?;
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_consumers(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let consumers: Vec<HashMap<String, String>> = redis::cmd("XINFO")
            .arg("CONSUMERS")
            .arg(&stream)
            .arg(&group)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XINFO CONSUMERS failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "consumers": consumers }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_pending(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let pending: Vec<Vec<(String, redis::Value)>> = redis::cmd("XPENDING")
            .arg(&stream)
            .arg(&group)
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XPENDING failed: {}", e))?;
        Ok(
            serde_json::json!({ "success": true, "pending": serde_json::Value::Array(pending.iter().map(|inner| serde_json::Value::Array(inner.iter().map(|(k, v)| serde_json::json!({ "key": k, "value": redis_value_to_json(v) })).collect())).collect()) }),
        )
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_claim(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
    consumer: String,
    msg_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let mut cmd = redis::Cmd::new();
        cmd.arg("XCLAIM")
            .arg(&stream)
            .arg(&group)
            .arg(&consumer)
            .arg("0");
        for msg_id in &msg_ids {
            cmd.arg(msg_id);
        }
        let result: redis::Value = cmd
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XCLAIM failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "result": redis_value_to_json(&result) }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_ack(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
    msg_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let mut cmd = redis::Cmd::new();
        cmd.arg("XACK").arg(&stream).arg(&group);
        for msg_id in &msg_ids {
            cmd.arg(msg_id);
        }
        let count: i64 = cmd
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XACK failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "acknowledged": count }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_retry(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
    consumer: String,
    msg_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let mut new_ids = Vec::new();
        for msg_id in &msg_ids {
            // 1. 读取原消息内容（XRANGE stream <id> <id>）
            let orig: Vec<Vec<(String, Vec<(String, String)>)>> = redis::cmd("XRANGE")
                .arg(&stream)
                .arg(msg_id)
                .arg(msg_id)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis XRANGE failed: {}", e))?;
            let (_, fields) = match orig.first() {
                Some(entry) => {
                    let eid = entry.first().map(|(id, _)| id.clone()).unwrap_or_default();
                    let f = entry
                        .iter()
                        .find_map(|(_, vals)| Some(vals.clone()))
                        .unwrap_or_default();
                    (eid, f)
                }
                None => return Err(format!("消息 {} 不存在", msg_id)),
            };
            // 2. 重新投递（XADD stream * field value ...）
            let mut cmd = redis::Cmd::new();
            cmd.arg("XADD").arg(&stream).arg("*");
            for (k, v) in &fields {
                cmd.arg(k).arg(v);
            }
            let new_id: String = cmd
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis XADD failed: {}", e))?;
            // 3. 确认旧消息（XACK stream group <msg_id>）
            let _: i64 = redis::cmd("XACK")
                .arg(&stream)
                .arg(&group)
                .arg(msg_id)
                .query_async(&mut c.clone())
                .await
                .map_err(|e| format!("Redis XACK failed: {}", e))?;
            new_ids.push(new_id);
        }
        Ok(serde_json::json!({
            "success": true,
            "newMessageId": new_ids.first().cloned().unwrap_or_default(),
            "newMessageIds": new_ids,
        }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_stream_trim(
    id: String,
    db_index: i64,
    stream: String,
    count: i64,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        redis::cmd("XTRIM")
            .arg(&stream)
            .arg("MAXLEN")
            .arg(count)
            .query_async::<()>(&mut c.clone())
            .await
            .map_err(|e| format!("Redis XTRIM failed: {}", e))?;
        Ok(serde_json::json!({ "success": true }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_zset_range(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
    start: i64,
    stop: i64,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let kb = redis_key_bytes(&key, &key_b64);
        let result: Vec<String> = redis::cmd("ZRANGE")
            .arg(&kb)
            .arg(start)
            .arg(stop)
            .arg("WITHSCORES")
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis ZRANGE failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "result": result }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

pub async fn db_redis_zset_remove(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
    members: Vec<String>,
) -> Result<serde_json::Value, String> {
    let conn = redis_conn_for(&id, db_index).await?;
    if let DbConnection::Redis(c) = conn {
        let kb = redis_key_bytes(&key, &key_b64);
        let mut cmd = redis::Cmd::new();
        cmd.arg("ZREM").arg(&kb);
        for m in &members {
            cmd.arg(m);
        }
        let removed: i64 = cmd
            .query_async(&mut c.clone())
            .await
            .map_err(|e| format!("Redis ZREM failed: {}", e))?;
        Ok(serde_json::json!({ "success": true, "removed": removed }))
    } else {
        Err("Not a Redis connection".to_string())
    }
}

// Row CRUD
pub async fn db_insert_table_row(
    id: String,
    table_name: String,
    values_json: serde_json::Value,
    db_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    let obj = values_json
        .as_object()
        .ok_or("values_json must be an object")?;
    if obj.is_empty() {
        return Err("Empty values".to_string());
    }
    match &conn {
        DbConnection::MySql(p) => {
            let meta = mysql_column_meta(p, db_name.as_deref(), &table_name).await;
            let mut cols: Vec<String> = Vec::with_capacity(obj.len());
            let mut vals: Vec<String> = Vec::with_capacity(obj.len());
            for (k, v) in obj.iter() {
                cols.push(format!("`{}`", k));
                vals.push(mysql_literal(k, &meta, v)?);
            }
            let prefix = db_name
                .filter(|s| !s.is_empty())
                .map(|d| format!("`{}`.", d))
                .unwrap_or_default();
            let sql = format!(
                "INSERT INTO {}`{}` ({}) VALUES ({})",
                prefix,
                table_name,
                cols.join(", "),
                vals.join(", ")
            );
            execute_mysql_query(p, &sql).await
        }
        DbConnection::Sqlite(cfg) => {
            let (cols, vals): (Vec<String>, Vec<String>) = obj
                .iter()
                .map(|(k, v)| {
                    let val = match v {
                        serde_json::Value::Null => "NULL".to_string(),
                        serde_json::Value::Bool(b) => b.to_string(),
                        serde_json::Value::Number(n) => n.to_string(),
                        serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
                        _ => v.to_string(),
                    };
                    (format!("\"{}\"", k), val)
                })
                .unzip();
            let sql = format!(
                "INSERT INTO \"{}\" ({}) VALUES ({})",
                table_name,
                cols.join(", "),
                vals.join(", ")
            );
            execute_sqlite_query(cfg, &sql).await
        }
        _ => Err("Only MySQL and SQLite supported for now".to_string()),
    }
}

pub async fn db_update_table_row(
    id: String,
    table_name: String,
    primary_key_json: serde_json::Value,
    values_json: serde_json::Value,
    db_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    let pk_obj = primary_key_json
        .as_object()
        .ok_or("primary_key_json must be an object")?;
    let val_obj = values_json
        .as_object()
        .ok_or("values_json must be an object")?;
    match &conn {
        DbConnection::MySql(p) => {
            let meta = mysql_column_meta(p, db_name.as_deref(), &table_name).await;
            let mut sets: Vec<String> = Vec::with_capacity(val_obj.len());
            for (k, v) in val_obj.iter() {
                sets.push(format!("`{}` = {}", k, mysql_literal(k, &meta, v)?));
            }
            let mut wheres: Vec<String> = Vec::with_capacity(pk_obj.len());
            for (k, v) in pk_obj.iter() {
                if matches!(v, serde_json::Value::Null) {
                    wheres.push(format!("`{}` IS NULL", k));
                } else {
                    wheres.push(format!("`{}` = {}", k, mysql_literal(k, &meta, v)?));
                }
            }
            let prefix = db_name
                .filter(|s| !s.is_empty())
                .map(|d| format!("`{}`.", d))
                .unwrap_or_default();
            let sql = format!(
                "UPDATE {}`{}` SET {} WHERE {}",
                prefix,
                table_name,
                sets.join(", "),
                wheres.join(" AND ")
            );
            execute_mysql_query(p, &sql).await
        }
        DbConnection::Sqlite(cfg) => {
            let sets: Vec<String> = val_obj
                .iter()
                .map(|(k, v)| {
                    let val = match v {
                        serde_json::Value::Null => "NULL".to_string(),
                        serde_json::Value::Bool(b) => b.to_string(),
                        serde_json::Value::Number(n) => n.to_string(),
                        serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
                        _ => v.to_string(),
                    };
                    format!("\"{}\" = {}", k, val)
                })
                .collect();
            let wheres: Vec<String> = pk_obj
                .iter()
                .map(|(k, v)| {
                    if matches!(v, serde_json::Value::Null) {
                        format!("\"{}\" IS NULL", k)
                    } else {
                        let val = match v {
                            serde_json::Value::Bool(b) => b.to_string(),
                            serde_json::Value::Number(n) => n.to_string(),
                            serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
                            _ => v.to_string(),
                        };
                        format!("\"{}\" = {}", k, val)
                    }
                })
                .collect();
            let sql = format!(
                "UPDATE \"{}\" SET {} WHERE {}",
                table_name,
                sets.join(", "),
                wheres.join(" AND ")
            );
            execute_sqlite_query(cfg, &sql).await
        }
        _ => Err("Only MySQL and SQLite supported for now".to_string()),
    }
}

pub async fn db_delete_table_row(
    id: String,
    table_name: String,
    primary_key_json: serde_json::Value,
    db_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    let pk_obj = primary_key_json
        .as_object()
        .ok_or("primary_key_json must be an object")?;
    match &conn {
        DbConnection::MySql(p) => {
            let wheres: Vec<String> = pk_obj
                .iter()
                .map(|(k, v)| {
                    if matches!(v, serde_json::Value::Null) {
                        format!("`{}` IS NULL", k)
                    } else {
                        let val = match v {
                            serde_json::Value::Bool(b) => b.to_string(),
                            serde_json::Value::Number(n) => n.to_string(),
                            serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
                            _ => v.to_string(),
                        };
                        format!("`{}` = {}", k, val)
                    }
                })
                .collect();
            let prefix = db_name
                .filter(|s| !s.is_empty())
                .map(|d| format!("`{}`.", d))
                .unwrap_or_default();
            let sql = format!(
                "DELETE FROM {}`{}` WHERE {}",
                prefix,
                table_name,
                wheres.join(" AND ")
            );
            execute_mysql_query(p, &sql).await
        }
        DbConnection::Sqlite(cfg) => {
            let wheres: Vec<String> = pk_obj
                .iter()
                .map(|(k, v)| {
                    if matches!(v, serde_json::Value::Null) {
                        format!("\"{}\" IS NULL", k)
                    } else {
                        let val = match v {
                            serde_json::Value::Bool(b) => b.to_string(),
                            serde_json::Value::Number(n) => n.to_string(),
                            serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
                            _ => v.to_string(),
                        };
                        format!("\"{}\" = {}", k, val)
                    }
                })
                .collect();
            let sql = format!(
                "DELETE FROM \"{}\" WHERE {}",
                table_name,
                wheres.join(" AND ")
            );
            execute_sqlite_query(cfg, &sql).await
        }
        _ => Err("Only MySQL and SQLite supported for now".to_string()),
    }
}

pub async fn db_get_table_data_filtered(
    id: String,
    db_name: String,
    table_name: String,
    filters_json: serde_json::Value,
    limit: usize,
    offset: usize,
    sort_column: Option<String>,
    sort_dir: Option<String>,
) -> Result<serde_json::Value, String> {
    let conn = {
        let pool = CONNECTION_POOL.lock().await;
        pool.get(&id).cloned().ok_or_else(|| "Connection not found".to_string())?
    };
    match &conn {
        DbConnection::MySql(p) => {
            let where_sql = build_where_from_filters(&filters_json, &|c| format!("`{}`", c));
            let mut sql = format!("SELECT * FROM `{}`.`{}`", db_name, table_name);
            if !where_sql.is_empty() {
                sql.push_str(&format!(" WHERE {}", where_sql));
            }
            if let Some(col) = sort_column {
                if !col.is_empty() && col.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    let dir = match sort_dir.as_deref().unwrap_or("").to_uppercase().as_str() {
                        "DESC" => "DESC",
                        _ => "ASC",
                    };
                    sql.push_str(&format!(" ORDER BY `{}` {}", col, dir));
                }
            }
            sql.push_str(&format!(" LIMIT {} OFFSET {}", limit, offset));
            let resp = execute_mysql_query(p, &sql).await?;
            // 计数必须无条件执行：只在有过滤时计数会让「无过滤」的总数恒为 0，
            // 分页器显示「共 0 条 · 显示 1-0」而表格里明明有数据。
            let count_sql = if where_sql.is_empty() {
                format!("SELECT COUNT(*) AS c FROM `{}`.`{}`", db_name, table_name)
            } else {
                format!("SELECT COUNT(*) AS c FROM `{}`.`{}` WHERE {}", db_name, table_name, where_sql)
            };
            let mut total = 0u64;
            if let Ok(cv) = execute_mysql_query(p, &count_sql).await {
                if let Some(rows) = cv.get("rows").and_then(|v| v.as_array()) {
                    total = rows.first().and_then(|r| r.get("c")).and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            let mut obj = match resp { serde_json::Value::Object(o) => o, other => { let mut m = serde_json::Map::new(); m.insert("rows".into(), other); m } };
            obj.insert("total".into(), serde_json::json!(total));
            Ok(serde_json::Value::Object(obj))
        }
        DbConnection::Sqlite(cfg) => {
            let where_sql = build_where_from_filters(&filters_json, &|c| format!("\"{}\"", c));
            let mut sql = format!("SELECT * FROM \"{}\"", table_name);
            if !where_sql.is_empty() {
                sql.push_str(&format!(" WHERE {}", where_sql));
            }
            if let Some(col) = sort_column {
                if !col.is_empty() && col.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    let dir = match sort_dir.as_deref().unwrap_or("").to_uppercase().as_str() {
                        "DESC" => "DESC",
                        _ => "ASC",
                    };
                    sql.push_str(&format!(" ORDER BY \"{}\" {}", col, dir));
                }
            }
            sql.push_str(&format!(" LIMIT {} OFFSET {}", limit, offset));
            let resp = execute_sqlite_query(cfg, &sql).await?;
            // 同上：计数必须无条件执行
            let count_sql = if where_sql.is_empty() {
                format!("SELECT COUNT(*) AS c FROM \"{}\"", table_name)
            } else {
                format!("SELECT COUNT(*) AS c FROM \"{}\" WHERE {}", table_name, where_sql)
            };
            let mut total = 0u64;
            if let Ok(cv) = execute_sqlite_query(cfg, &count_sql).await {
                if let Some(rows) = cv.get("rows").and_then(|v| v.as_array()) {
                    total = rows.first().and_then(|r| r.get("c")).and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            let mut obj = match resp { serde_json::Value::Object(o) => o, other => { let mut m = serde_json::Map::new(); m.insert("rows".into(), other); m } };
            obj.insert("total".into(), serde_json::json!(total));
            Ok(serde_json::Value::Object(obj))
        }
        DbConnection::Postgres(c) => {
            // db_name 是 database（连接时已选定）不是 schema，拼成 "db_name"."table" 必然失败
            let qualified = pg_qualify_table(c, &table_name).await;
            let where_sql = build_where_from_filters(&filters_json, &|c| format!("\"{}\"", c));
            let mut sql = format!("SELECT * FROM {}", qualified);
            if !where_sql.is_empty() {
                sql.push_str(&format!(" WHERE {}", where_sql));
            }
            if let Some(col) = sort_column {
                if !col.is_empty() && col.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    let dir = match sort_dir.as_deref().unwrap_or("").to_uppercase().as_str() {
                        "DESC" => "DESC",
                        _ => "ASC",
                    };
                    sql.push_str(&format!(" ORDER BY \"{}\" {}", col, dir));
                }
            }
            sql.push_str(&format!(" LIMIT {} OFFSET {}", limit, offset));
            let resp = execute_postgres_query(c, &sql).await?;
            // 同上：计数必须无条件执行
            let count_sql = if where_sql.is_empty() {
                format!("SELECT COUNT(*) AS c FROM {}", qualified)
            } else {
                format!("SELECT COUNT(*) AS c FROM {} WHERE {}", qualified, where_sql)
            };
            let mut total = 0u64;
            if let Ok(cv) = execute_postgres_query(c, &count_sql).await {
                if let Some(rows) = cv.get("rows").and_then(|v| v.as_array()) {
                    total = rows.first().and_then(|r| r.get("c")).and_then(|v| v.as_u64()).unwrap_or(0);
                }
            }
            let mut obj = match resp { serde_json::Value::Object(o) => o, other => { let mut m = serde_json::Map::new(); m.insert("rows".into(), other); m } };
            obj.insert("total".into(), serde_json::json!(total));
            Ok(serde_json::Value::Object(obj))
        }
        _ => Err("Unsupported database type".to_string()),
    }
}

// Test connection
pub async fn db_test(config: DbConnectionConfig) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] db_test() called, type={}, host={}",
        config.db_type,
        crate::logic::log_sanitizer::sanitize_string(&config.host)
    );
    match config.db_type.as_str() {
        "mysql" => {
            connect_mysql(&config).await?;
            Ok(serde_json::json!({ "success": true }))
        }
        "postgres" => {
            connect_postgres(&config).await?;
            Ok(serde_json::json!({ "success": true }))
        }
        "redis" => {
            connect_redis(&config).await?;
            Ok(serde_json::json!({ "success": true }))
        }
        "sqlite" => {
            connect_sqlite(&config)?;
            Ok(serde_json::json!({ "success": true }))
        }
        "elasticsearch" => {
            EsClient::connect(&config).await?;
            Ok(serde_json::json!({ "success": true }))
        }
        other => Err(format!("Unsupported database type: {}", other)),
    }
}

#[cfg(test)]
mod tests {
    //! database 命令层下沉回归测试：锁定下沉前的关键行为，防回归。
    //!
    //! 覆盖：
    //! - mysql_literal 空串→NULL 分支（design §5 行编辑重点）
    //! - quote_ident 三类库标识符转义
    //! - extract_primary_keys / group_indexes（compare_structures 依赖）

    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    fn meta_of(cols: &[(&str, &str, bool)]) -> HashMap<String, (String, bool)> {
        cols.iter()
            .map(|(n, t, nu)| (n.to_string(), (t.to_string(), *nu)))
            .collect()
    }

    // ===== mysql_literal 空串 → NULL 分支（行编辑回归重点）=====

    #[test]
    fn mysql_literal_empty_string_on_nullable_int_becomes_null() {
        let meta = meta_of(&[("age", "int", true)]);
        let v = json!("");
        assert_eq!(mysql_literal("age", &meta, &v).unwrap(), "NULL");
    }

    #[test]
    fn mysql_literal_whitespace_string_on_nullable_datetime_becomes_null() {
        let meta = meta_of(&[("created_at", "datetime", true)]);
        let v = json!("   ");
        assert_eq!(mysql_literal("created_at", &meta, &v).unwrap(), "NULL");
    }

    #[test]
    fn mysql_literal_empty_string_on_non_nullable_int_returns_err() {
        let meta = meta_of(&[("age", "int", false)]);
        let v = json!("");
        let err = mysql_literal("age", &meta, &v).unwrap_err();
        assert!(err.contains("age"), "错误信息应包含列名: {}", err);
        assert!(err.contains("int"), "错误信息应包含类型: {}", err);
    }

    #[test]
    fn mysql_literal_empty_string_on_varchar_stays_quoted_empty() {
        // 字符串列允许空串（不是数值/时间），不应被强制 NULL
        let meta = meta_of(&[("name", "varchar", true)]);
        let v = json!("");
        assert_eq!(mysql_literal("name", &meta, &v).unwrap(), "''");
    }

    #[test]
    fn mysql_literal_non_empty_string_escaped() {
        let meta = meta_of(&[("name", "varchar", true)]);
        let v = json!("O'Brien");
        assert_eq!(mysql_literal("name", &meta, &v).unwrap(), "'O''Brien'");
    }

    #[test]
    fn mysql_literal_null_value_becomes_null() {
        let meta = meta_of(&[]);
        assert_eq!(mysql_literal("any", &meta, &json!(null)).unwrap(), "NULL");
    }

    #[test]
    fn mysql_literal_number_passthrough() {
        let meta = meta_of(&[]);
        assert_eq!(mysql_literal("age", &meta, &json!(42)).unwrap(), "42");
    }

    #[test]
    fn mysql_literal_bool_passthrough() {
        let meta = meta_of(&[]);
        assert_eq!(mysql_literal("flag", &meta, &json!(true)).unwrap(), "true");
    }

    // ===== quote_ident =====

    #[test]
    fn quote_ident_mysql_uses_backtick() {
        assert_eq!(quote_ident("users", "mysql"), "`users`");
    }

    #[test]
    fn quote_ident_postgres_uses_double_quote() {
        assert_eq!(quote_ident("users", "postgresql"), "\"users\"");
    }

    #[test]
    fn quote_ident_sqlite_uses_double_quote() {
        assert_eq!(quote_ident("users", "sqlite"), "\"users\"");
    }

    #[test]
    fn quote_ident_escapes_embedded_quote() {
        assert_eq!(quote_ident("a`b", "mysql"), "`a``b`");
        assert_eq!(quote_ident("a\"b", "postgresql"), "\"a\"\"b\"");
    }

    // ===== extract_primary_keys =====

    #[test]
    fn extract_primary_keys_returns_pri_columns_sorted() {
        let cols = vec![
            json!({"COLUMN_NAME": "id", "COLUMN_KEY": "PRI", "ORDINAL_POSITION": 1}),
            json!({"COLUMN_NAME": "name", "COLUMN_KEY": "", "ORDINAL_POSITION": 2}),
            json!({"COLUMN_NAME": "tenant_id", "COLUMN_KEY": "PRI", "ORDINAL_POSITION": 3}),
        ];
        let pks = extract_primary_keys(&cols);
        assert!(pks.contains(&"id".to_string()));
        assert!(pks.contains(&"tenant_id".to_string()));
        assert_eq!(pks.len(), 2);
    }

    #[test]
    fn extract_primary_keys_empty_when_no_pri() {
        let cols = vec![json!({"COLUMN_NAME": "name", "COLUMN_KEY": ""})];
        assert_eq!(extract_primary_keys(&cols), Vec::<String>::new());
    }

    // ===== group_indexes =====

    #[test]
    fn group_indexes_groups_by_lowercase_name() {
        let idxs = vec![
            json!({"Key_name": "idx_email", "Column_name": "email", "Non_unique": 1, "Seq_in_index": 1}),
            json!({"Key_name": "idx_name_age", "Column_name": "name", "Non_unique": 1, "Seq_in_index": 1}),
            json!({"Key_name": "idx_name_age", "Column_name": "age", "Non_unique": 1, "Seq_in_index": 2}),
        ];
        let m = group_indexes(&idxs);
        assert!(m.contains_key("idx_email"));
        assert!(m.contains_key("idx_name_age"));
        let composite = &m["idx_name_age"];
        assert_eq!(composite["columns"].as_str().unwrap(), "name,age");
    }

    // ===== PostgreSQL schema 支持（数据库 → schema → 表/视图）=====

    #[test]
    fn pg_escape_literal_doubles_single_quotes() {
        assert_eq!(pg_escape_literal("public"), "public");
        assert_eq!(pg_escape_literal("o'brien"), "o''brien");
        // 防注入：分号/注释符在字面量内不再有语义
        assert_eq!(pg_escape_literal("a'; DROP SCHEMA public; --"), "a''; DROP SCHEMA public; --");
    }

    #[test]
    fn is_pg_system_schema_filters_internal_namespaces() {
        for sys in [
            "information_schema",
            "pg_catalog",
            "pg_toast",
            "pg_temp_1",
            "pg_toast_temp_1",
        ] {
            assert!(is_pg_system_schema(sys), "{sys} 应被判为系统 schema");
        }
        for user in ["public", "app", "pgdata", "myschema"] {
            assert!(!is_pg_system_schema(user), "{user} 不应被判为系统 schema");
        }
    }

    #[test]
    fn group_indexes_unique_when_non_unique_zero() {
        let idxs = vec![
            json!({"Key_name": "uniq_email", "Column_name": "email", "Non_unique": 0, "Seq_in_index": 1}),
        ];
        let m = group_indexes(&idxs);
        assert_eq!(m["uniq_email"]["unique"].as_bool().unwrap(), true);
    }
}

#[cfg(test)]
mod sqlite_sync_tests {
    use super::*;
    use serde_json::json;
    use crate::db_pool::DbConnectionConfig;

    fn test_cfg(id: &str, name: &str, path: &str) -> DbConnectionConfig {
        DbConnectionConfig {
            id: id.to_string(),
            name: name.to_string(),
            db_type: "sqlite".into(),
            host: String::new(),
            port: 0,
            username: String::new(),
            password: None,
            db_name: None,
            db_index: None,
            path: Some(path.to_string()),
        }
    }

    #[test]
    fn group_indexes_handles_sqlite_and_pg_shapes() {
        let sqlite = vec![
            json!({"name": "idx_name_age", "columns": ["name", "age"], "isUnique": true, "isPrimary": false}),
            json!({"name": "idx_plain", "columns": ["id"], "isUnique": false, "isPrimary": false}),
        ];
        let m = group_indexes(&sqlite);
        assert_eq!(m["idx_name_age"]["columns"].as_str().unwrap(), "name,age");
        assert!(m["idx_name_age"]["unique"].as_bool().unwrap());
        assert!(!m["idx_plain"]["unique"].as_bool().unwrap());

        let pg = vec![
            json!({"index_name": "uidx_email", "is_unique": true, "is_primary": false, "columns": ["email"]}),
        ];
        let m = group_indexes(&pg);
        assert!(m["uidx_email"]["unique"].as_bool().unwrap());
        assert_eq!(m["uidx_email"]["columns"].as_str().unwrap(), "email");
    }

    #[test]
    fn sqlite_rebuild_sql_contains_copy_and_indexes() {
        let cols = vec![
            json!({"COLUMN_NAME": "id", "COLUMN_TYPE": "INTEGER", "IS_NULLABLE": "NO", "COLUMN_KEY": "PRI", "ORDINAL_POSITION": 1}),
            json!({"COLUMN_NAME": "name", "COLUMN_TYPE": "TEXT", "IS_NULLABLE": "NO", "COLUMN_KEY": "", "ORDINAL_POSITION": 2}),
        ];
        let tgt_cols = vec![
            json!({"COLUMN_NAME": "id", "COLUMN_TYPE": "INTEGER", "IS_NULLABLE": "NO", "COLUMN_KEY": "PRI", "ORDINAL_POSITION": 1}),
            json!({"COLUMN_NAME": "name", "COLUMN_TYPE": "INTEGER", "IS_NULLABLE": "YES", "COLUMN_KEY": "", "ORDINAL_POSITION": 2}),
            json!({"COLUMN_NAME": "old_col", "COLUMN_TYPE": "TEXT", "IS_NULLABLE": "YES", "COLUMN_KEY": "", "ORDINAL_POSITION": 3}),
        ];
        let idxs = vec![json!({"name": "idx_name", "columns": ["name"], "isUnique": true})];
        let sql = sqlite_rebuild_table_sql("users", &cols, &idxs, &tgt_cols);
        assert!(sql.contains("ALTER TABLE \"users\" RENAME TO \"__lite_sync_old_users\""));
        assert!(sql.contains("CREATE TABLE \"users\""));
        assert!(sql.contains("INSERT INTO \"users\" (\"id\", \"name\") SELECT \"id\", \"name\" FROM \"__lite_sync_old_users\""));
        assert!(sql.contains("DROP TABLE \"__lite_sync_old_users\""));
        assert!(sql.contains("CREATE UNIQUE INDEX \"idx_name\" ON \"users\" (\"name\")"));
        assert!(!sql.contains("old_col"));
    }

    #[test]
    fn diff_rows_and_field_mapping_helpers() {
        let src = vec![
            json!({"id": 1, "name": "Alpha"}),
            json!({"id": 2, "name": "Beta"}),
        ];
        let tgt = vec![
            json!({"id": 1, "name": "Old"}),
            json!({"id": 3, "name": "Extra"}),
        ];
        let d = diff_rows_by_pk(&src, &tgt, &vec!["id".to_string()]);
        assert_eq!(d["totalInserts"], 1);
        assert_eq!(d["totalUpdates"], 1);
        assert_eq!(d["totalDeletes"], 1);

        let mapping = json!({"src_id": "id", "src_name": "title", "drop_me": ""});
        let row = json!({"src_id": 7, "src_name": "Seven", "drop_me": "x", "keep": true});
        let mapped = apply_field_mapping(&row, mapping.as_object().unwrap());
        assert_eq!(mapped["id"], 7);
        assert_eq!(mapped["title"], "Seven");
        assert_eq!(mapped["keep"], true);
        assert!(mapped.get("drop_me").is_none());
        assert!(mapped.get("src_id").is_none());
    }

    #[test]
    fn sqlite_structure_data_backup_real_roundtrip() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let src_path = dir.path().join("src.db");
            let tgt_path = dir.path().join("tgt.db");
            let src_str = src_path.to_string_lossy().to_string();
            let tgt_str = tgt_path.to_string_lossy().to_string();
            {
                let c = rusqlite::Connection::open(&src_path).unwrap();
                c.execute_batch(
                    "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);
                     CREATE INDEX idx_users_name ON users(name);
                     INSERT INTO users (id, name, age) VALUES (1, 'Alice', 30), (2, 'Bob', 25);
                     CREATE TABLE extra_items (id INTEGER PRIMARY KEY, note TEXT);
                     INSERT INTO extra_items (id, note) VALUES (1, 'hello');",
                )
                .unwrap();
            }
            {
                let c = rusqlite::Connection::open(&tgt_path).unwrap();
                c.execute_batch(
                    "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, age TEXT);
                     INSERT INTO users (id, name, age) VALUES (1, 'Old', 'x');",
                )
                .unwrap();
            }
            let uid = uuid::Uuid::new_v4().simple().to_string();
            let src_id = format!("test-src-{}", uid);
            let tgt_id = format!("test-tgt-{}", uid);
            db_connect(test_cfg(&src_id, "src", &src_str)).await.unwrap();
            db_connect(test_cfg(&tgt_id, "tgt", &tgt_str)).await.unwrap();

            let cmp = db_compare_structures(
                src_id.clone(),
                String::new(),
                tgt_id.clone(),
                String::new(),
                None,
                None,
            )
            .await
            .unwrap();
            let diffs = cmp["diffs"].as_array().unwrap().clone();
            assert!(diffs.iter().any(|d| d["diffType"] == "table_only_in_source" && d["tableName"] == "extra_items"));
            assert!(diffs.iter().any(|d| d["diffType"] == "column_modified" && d["tableName"] == "users"));
            assert!(diffs.iter().any(|d| d["diffType"] == "column_added" || d["diffType"] == "column_modified"));
            assert!(diffs.iter().any(|d| d["tableName"] == "users" && d["sql"].as_str().unwrap_or("").contains("CREATE INDEX \"idx_users_name\"")));

            let sqls: Vec<String> = diffs
                .iter()
                .filter_map(|d| d["sql"].as_str().map(|s| s.to_string()))
                .filter(|s| !s.trim().is_empty() && !s.trim().starts_with("--"))
                .collect();
            let exec = db_execute_structure_sync(tgt_id.clone(), sqls, String::new())
                .await
                .unwrap();
            assert_eq!(exec["success"], true, "exec={}", exec);
            assert!(exec["executed"].as_u64().unwrap() >= 2);

            // 查目标库结构：列类型、NOT NULL、索引、仅源表都已同步
            let c = rusqlite::Connection::open(&tgt_path).unwrap();
            let age_type: String = c
                .query_row(
                    "SELECT type FROM pragma_table_info('users') WHERE name='age'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(age_type, "INTEGER");
            let name_notnull: i64 = c
                .query_row(
                    "SELECT \"notnull\" FROM pragma_table_info('users') WHERE name='name'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(name_notnull, 1);
            let idx_count: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_users_name'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(idx_count, 1);
            let extra_count: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='extra_items'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(extra_count, 1);
            // 已同步的数据仍保留
            let name: String = c
                .query_row("SELECT name FROM users WHERE id=1", [], |r| r.get(0))
                .unwrap();
            assert_eq!(name, "Old");

            // ===== data sync with clear target + field mapping =====
            let ddir = tempfile::tempdir().unwrap();
            let ds_path = ddir.path().join("ds.db");
            let dt_path = ddir.path().join("dt.db");
            let ds_str = ds_path.to_string_lossy().to_string();
            let dt_str = dt_path.to_string_lossy().to_string();
            {
                let c = rusqlite::Connection::open(&ds_path).unwrap();
                c.execute_batch(
                    "CREATE TABLE items (src_id INTEGER PRIMARY KEY, src_name TEXT);
                     INSERT INTO items (src_id, src_name) VALUES (1, 'Alpha'), (2, 'Beta');",
                )
                .unwrap();
            }
            {
                let c = rusqlite::Connection::open(&dt_path).unwrap();
                c.execute_batch(
                    "CREATE TABLE items (id INTEGER PRIMARY KEY, title TEXT);
                     INSERT INTO items (id, title) VALUES (99, 'Stale');",
                )
                .unwrap();
            }
            let ds_id = format!("test-ds-{}", uid);
            let dt_id = format!("test-dt-{}", uid);
            db_connect(test_cfg(&ds_id, "ds", &ds_str)).await.unwrap();
            db_connect(test_cfg(&dt_id, "dt", &dt_str)).await.unwrap();
            let params = json!({
                "targetConnectionId": dt_id,
                "tableName": "items",
                "targetDbName": "",
                "primaryKeys": ["id"],
                "useTransaction": true,
                "clearTarget": true,
                "fieldMapping": {"src_id": "id", "src_name": "title"},
                "diffs": [
                    {"diffType": "insert", "primaryKey": {"src_id": 1}, "sourceRow": {"src_id": 1, "src_name": "Alpha"}},
                    {"diffType": "insert", "primaryKey": {"src_id": 2}, "sourceRow": {"src_id": 2, "src_name": "Beta"}}
                ]
            });
            let res = db_execute_data_sync(params).await.unwrap();
            assert_eq!(res["success"], true, "res={}", res);
            assert_eq!(res["inserted"], 2);
            let c = rusqlite::Connection::open(&dt_path).unwrap();
            let mut stmt = c.prepare("SELECT id, title FROM items ORDER BY id").unwrap();
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            assert_eq!(rows, vec![(1, "Alpha".to_string()), (2, "Beta".to_string())]);

            // ===== backup real .nb3 file, verify readable, list, and restore =====
            let backup_dir = ddir.path().join("backups");
            let out_str = backup_dir.to_string_lossy().to_string();
            let objects = vec![json!({"type": "table", "name": "items", "includeData": true})];
            let backup = db_backup_create_file(dt_id.clone(), String::new(), objects, out_str.clone())
                .await
                .unwrap();
            assert_eq!(backup["success"], true);
            assert_eq!(backup["verified"], true);
            let file = backup["file"].as_str().unwrap().to_string();
            assert!(std::path::Path::new(&file).exists());
            assert!(backup["size"].as_u64().unwrap() > 20);
            let verified = db_backup_verify_file(&file).unwrap();
            assert_eq!(verified["verified"], true);
            assert!(verified["files"].as_u64().unwrap() >= 1);
            let listed = db_backup_list_dir(out_str, Some(dt_id.clone())).await.unwrap();
            assert_eq!(listed["backups"].as_array().unwrap().len(), 1);

            // restore into a blank isolated SQLite database via existing restore helper
            let restore_path = ddir.path().join("restore.db");
            {
                let c = rusqlite::Connection::open(&restore_path).unwrap();
                c.execute_batch("CREATE TABLE seed (x INTEGER);").unwrap();
            }
            let restore_id = format!("test-restore-{}", uid);
            db_connect(test_cfg(&restore_id, "restore", &restore_path.to_string_lossy())).await.unwrap();
            let restored = db_backup_restore(restore_id.clone(), file.clone()).await.unwrap();
            assert_eq!(restored["success"], true, "restored={}", restored);
            let c = rusqlite::Connection::open(&restore_path).unwrap();
            let mut stmt = c.prepare("SELECT id, title FROM items ORDER BY id").unwrap();
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            assert_eq!(rows, vec![(1, "Alpha".to_string()), (2, "Beta".to_string())]);

            let _ = db_disconnect(src_id).await;
            let _ = db_disconnect(tgt_id).await;
            let _ = db_disconnect(ds_id).await;
            let _ = db_disconnect(restore_id).await;
        });
    }
}
