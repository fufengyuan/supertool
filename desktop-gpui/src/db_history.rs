//! M7 查询历史/收藏持久化（独立 `lite_db_tools.db`）与 CSV 导出纯逻辑。

use rusqlite::{Connection, params};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const HISTORY_LIMIT: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub sql: String,
    pub connection_id: String,
    pub elapsed_ms: u128,
    pub row_count: usize,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FavoriteEntry {
    pub id: i64,
    pub name: String,
    pub sql: String,
    pub created_at: String,
}

pub struct LiteDbTools {
    conn: Connection,
}

impl LiteDbTools {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path: PathBuf = dir.join("lite_db_tools.db");
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS query_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                sql TEXT NOT NULL,
                connection_id TEXT NOT NULL DEFAULT '',
                elapsed_ms INTEGER NOT NULL DEFAULT 0,
                row_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS query_favorites (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                sql TEXT NOT NULL,
                created_at TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self { conn })
    }

    pub fn add_history(
        &self,
        sql: &str,
        connection_id: &str,
        elapsed_ms: u128,
        row_count: usize,
    ) -> Result<(), String> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO query_history (sql, connection_id, elapsed_ms, row_count, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![sql, connection_id, elapsed_ms as i64, row_count as i64, now],
            )
            .map_err(|e| e.to_string())?;
        // 仅保留最近 100 条
        self.conn
            .execute(
                "DELETE FROM query_history WHERE id NOT IN (SELECT id FROM query_history ORDER BY id DESC LIMIT ?1)",
                params![HISTORY_LIMIT as i64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_history(&self) -> Result<Vec<HistoryEntry>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, sql, connection_id, elapsed_ms, row_count, created_at FROM query_history ORDER BY id DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![HISTORY_LIMIT as i64], |row| {
                Ok(HistoryEntry {
                    id: row.get(0)?,
                    sql: row.get(1)?,
                    connection_id: row.get(2)?,
                    elapsed_ms: row.get::<_, i64>(3)? as u128,
                    row_count: row.get::<_, i64>(4)? as usize,
                    created_at: row.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn clear_history(&self) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM query_history", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn add_favorite(&self, name: &str, sql: &str) -> Result<(), String> {
        if name.trim().is_empty() || sql.trim().is_empty() {
            return Err("收藏名称与 SQL 不能为空".into());
        }
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO query_favorites (name, sql, created_at) VALUES (?1, ?2, ?3)",
                params![name.trim(), sql.trim(), now],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_favorites(&self) -> Result<Vec<FavoriteEntry>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, sql, created_at FROM query_favorites ORDER BY id DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(FavoriteEntry {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    sql: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn delete_favorite(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM query_favorites WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// CSV 字段转义：含逗号、双引号、换行一律用双引号包裹，内部双引号双写。
pub fn escape_csv_field(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// 生成带 UTF-8 BOM 的 CSV（方便 Excel 直接打开中文）。
/// NULL 统一导出为 `\N`，与空字符串 `""` 区分。
pub fn rows_to_csv(columns: &[String], rows: &[Vec<super::db_state::CellValue>]) -> String {
    let mut out = String::new();
    out.push('\u{feff}');
    out.push_str(
        &columns
            .iter()
            .map(|c| escape_csv_field(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push('\r');
    out.push('\n');
    for row in rows {
        let line = row
            .iter()
            .map(|cell| match cell {
                super::db_state::CellValue::Null => "\\N".to_string(),
                other => escape_csv_field(&other.display()),
            })
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push('\r');
        out.push('\n');
    }
    out
}

pub fn export_result_to_csv(
    dir: &Path,
    columns: &[String],
    rows: &[Vec<super::db_state::CellValue>],
) -> Result<PathBuf, String> {
    let exports = dir.join("exports");
    std::fs::create_dir_all(&exports).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let path = exports.join(format!("query-{}.csv", stamp));
    std::fs::write(&path, rows_to_csv(columns, rows)).map_err(|e| e.to_string())?;
    Ok(path)
}

#[allow(dead_code)]
pub fn parse_history_from_json(value: &Value) -> Vec<HistoryEntry> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    Some(HistoryEntry {
                        id: v.get("id")?.as_i64()?,
                        sql: v.get("sql")?.as_str()?.to_string(),
                        connection_id: v
                            .get("connection_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        elapsed_ms: v.get("elapsed_ms").and_then(Value::as_u64).unwrap_or(0) as u128,
                        row_count: v.get("row_count").and_then(Value::as_u64).unwrap_or(0) as usize,
                        created_at: v
                            .get("created_at")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db_state::CellValue;

    #[test]
    fn history_and_favorites_persist_across_reopen() {
        let dir = std::env::temp_dir().join(format!("lite-m7-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        {
            let store = LiteDbTools::open(&dir).unwrap();
            store.add_history("SELECT 1", "c1", 12, 1).unwrap();
            store.add_history("SELECT 2", "c1", 34, 2).unwrap();
            store.add_favorite("大表", "SELECT * FROM big_rows").unwrap();
            assert_eq!(store.list_history().unwrap().len(), 2);
            assert_eq!(store.list_favorites().unwrap().len(), 1);
        }
        {
            let store = LiteDbTools::open(&dir).unwrap();
            let hist = store.list_history().unwrap();
            assert_eq!(hist.len(), 2);
            assert_eq!(hist[0].sql, "SELECT 2");
            assert_eq!(hist[0].elapsed_ms, 34);
            let fav = store.list_favorites().unwrap();
            assert_eq!(fav[0].name, "大表");
            store.delete_favorite(fav[0].id).unwrap();
            assert!(store.list_favorites().unwrap().is_empty());
            store.clear_history().unwrap();
            assert!(store.list_history().unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn csv_escapes_quotes_commas_newlines_and_distinguishes_null() {
        assert_eq!(escape_csv_field("plain"), "plain");
        assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
        assert_eq!(escape_csv_field("a\"b"), "\"a\"\"b\"");
        assert_eq!(escape_csv_field("line1\nline2"), "\"line1\nline2\"");
        let cols = vec!["name".into(), "note".into()];
        let rows = vec![
            vec![CellValue::Text("中文,测试".into()), CellValue::Null],
            vec![CellValue::Text("".into()), CellValue::Text("say \"hi\"".into())],
        ];
        let csv = rows_to_csv(&cols, &rows);
        assert!(csv.starts_with('\u{feff}'), "应带 UTF-8 BOM");
        assert!(csv.contains("\"中文,测试\",\\N"));
        assert!(csv.contains(",\"say \"\"hi\"\"\""));
        assert!(csv.contains("\r\n"));
        let dir = std::env::temp_dir().join(format!("lite-m7-csv-{}", std::process::id()));
        let p = export_result_to_csv(&dir, &cols, &rows).unwrap();
        assert!(p.exists() && p.file_name().unwrap().to_string_lossy().starts_with("query-"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
