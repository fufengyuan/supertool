//! M7 SQL 分页包装与保守只读检查（纯逻辑，充分单测）。

use serde_json::{Value, json};

/// 去掉字符串字面量、 quoted 标识符与注释，返回「可安全扫描关键字」的文本，
/// 保留分号用于多语句检测；字符串内容替换为空格以免误判关键字。
pub fn strip_strings_and_comments(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = Vec::with_capacity(sql.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            out.push(b' ');
            out.push(b' ');
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            out.push(b' ');
            out.push(b' ');
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    out.push(b' ');
                    out.push(b' ');
                    i += 2;
                    break;
                }
                out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                i += 1;
            }
            continue;
        }
        if matches!(b, b'\'' | b'"' | b'`') {
            let quote = b;
            out.push(b' ');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if i + 1 < bytes.len() && bytes[i + 1] == quote {
                        out.push(b' ');
                        out.push(b' ');
                        i += 2;
                        continue;
                    }
                    out.push(b' ');
                    i += 1;
                    break;
                }
                out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                i += 1;
            }
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

const DANGEROUS_WORDS: [&str; 27] = [
    "INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "CREATE", "TRUNCATE", "REPLACE", "ATTACH",
    "DETACH", "PRAGMA", "VACUUM", "GRANT", "REVOKE", "CALL", "EXEC", "EXECUTE", "MERGE", "COPY",
    "LOAD", "INTO", "SET", "BEGIN", "COMMIT", "ROLLBACK", "SAVEPOINT", "LOCK",
];

fn split_statements(clean: &str) -> Vec<&str> {
    clean
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn first_keyword(segment: &str) -> Option<&str> {
    segment
        .split_whitespace()
        .next()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphabetic()))
        .filter(|w| !w.is_empty())
}

/// 保守只读检查：只允许单条 SELECT / WITH ... SELECT，禁止一切写关键字与多语句。
/// 宁可误拦可疑语句，也不放写操作进入 Lite 数据库页。
pub fn check_read_only_sql(sql: &str) -> Result<(), String> {
    let clean = strip_strings_and_comments(sql);
    let statements = split_statements(&clean);
    if statements.len() != 1 {
        return Err("Lite 数据库页仅允许只读查询（禁止分号拼接多语句）".into());
    }
    let stmt = statements[0];
    let first = first_keyword(stmt)
        .unwrap_or("")
        .to_ascii_uppercase();
    if first != "SELECT" && first != "WITH" {
        return Err("Lite 数据库页仅允许只读查询（SELECT / WITH）".into());
    }
    // 逐词扫描危险关键字（词边界）
    let upper = stmt.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &upper[start..i];
            // 允许列名/别名恰巧包含危险词作为子串？这里按整词判断，保守拦截关键字本身
            if DANGEROUS_WORDS.contains(&word) {
                return Err(format!(
                    "Lite 数据库页仅允许只读查询（检测到关键字 {}）",
                    word
                ));
            }
            continue;
        }
        i += 1;
    }
    Ok(())
}

/// 解锁写操作后的单条写语句风险分级（默认只读拦截仍由 `check_read_only_sql` 保持）。
///
/// 安全边界：
/// - 仍严格禁止分号拼接多语句（含 `SELECT 1; DELETE ...` 绕过）；
/// - 不允许 PRAGMA/ATTACH/VACUUM/EXEC 等逃逸语句；
/// - DROP/TRUNCATE/ALTER、以及无 WHERE 的 UPDATE/DELETE 归为 HighRisk，需额外强确认。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteRisk {
    Normal,
    HighRisk,
}

const WRITE_VERBS: [&str; 8] = [
    "INSERT", "UPDATE", "DELETE", "CREATE", "ALTER", "DROP", "TRUNCATE", "REPLACE",
];
const WRITE_ESCAPE_WORDS: [&str; 14] = [
    "ATTACH", "DETACH", "PRAGMA", "VACUUM", "GRANT", "REVOKE", "CALL",
    "EXEC", "EXECUTE", "MERGE", "LOAD", "BEGIN", "COMMIT", "ROLLBACK",
];

pub fn classify_write_sql(sql: &str) -> Result<WriteRisk, String> {
    let clean = strip_strings_and_comments(sql);
    let statements = split_statements(&clean);
    if statements.len() != 1 {
        return Err("安全拦截：禁止分号拼接多语句（含写操作绕过）".into());
    }
    let stmt = statements[0];
    let first = first_keyword(stmt).unwrap_or("").to_ascii_uppercase();
    if !WRITE_VERBS.contains(&first.as_str()) {
        return Err(format!("仅允许单条 INSERT/UPDATE/DELETE/CREATE/ALTER/DROP/TRUNCATE/REPLACE 写语句（当前：{}）", first));
    }
    let upper = stmt.to_ascii_uppercase();
    let words: Vec<&str> = upper
        .split(|c: char| !(c.is_ascii_alphabetic() || c == b'_' as char))
        .filter(|w| !w.is_empty())
        .collect();
    for w in &words {
        if WRITE_ESCAPE_WORDS.contains(w) {
            return Err(format!("安全拦截：写语句禁止使用 {} 逃逸关键字", w));
        }
    }
    let high = matches!(first.as_str(), "DROP" | "TRUNCATE" | "ALTER")
        || (matches!(first.as_str(), "UPDATE" | "DELETE") && !words.contains(&"WHERE"));
    Ok(if high { WriteRisk::HighRisk } else { WriteRisk::Normal })
}

/// 写解锁状态：会话级、默认 5 分钟超时；切换连接或超时自动回落只读。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteUnlock {
    pub conn_id: String,
    pub expires_at: std::time::Instant,
}

impl WriteUnlock {
    pub const TTL: std::time::Duration = std::time::Duration::from_secs(300);

    pub fn new(conn_id: String, now: std::time::Instant) -> Self {
        Self { conn_id, expires_at: now + Self::TTL }
    }

    pub fn is_valid_for(&self, conn_id: &str, now: std::time::Instant) -> bool {
        self.conn_id == conn_id && now < self.expires_at
    }
}

fn trim_trailing_semicolon(sql: &str) -> &str {
    // 逐字节扫描：把注释和尾部分号当非代码，但保留字符串/双引号标识符等完整 token。
    // 旧实现用 strip_strings_and_comments 的“最后一个非空白字符”作为切点，
    // 会把 SQL 末尾的字符串或带引号表名（如 SELECT * FROM "items"）整段截掉。
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut last_code_end = 0usize;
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
            last_code_end = i;
            continue;
        }
        if b == b';' {
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        i += 1;
        last_code_end = i;
    }
    sql[..last_code_end].trim_end()
}

/// 用子查询包装用户 SQL 做服务端分页；对已含 LIMIT 的用户 SQL 同样有效。
pub fn wrap_page_sql(sql: &str, limit: usize, offset: usize) -> Result<String, String> {
    check_read_only_sql(sql)?;
    if limit == 0 {
        return Err("页大小必须大于 0".into());
    }
    let inner = trim_trailing_semicolon(sql);
    if inner.is_empty() {
        return Err("SQL 不能为空".into());
    }
    Ok(format!(
        "SELECT * FROM ({}) AS _st_lite_page LIMIT {} OFFSET {}",
        inner, limit, offset
    ))
}

pub fn wrap_count_sql(sql: &str) -> Result<String, String> {
    check_read_only_sql(sql)?;
    let inner = trim_trailing_semicolon(sql);
    if inner.is_empty() {
        return Err("SQL 不能为空".into());
    }
    Ok(format!(
        "SELECT COUNT(*) AS _st_lite_total FROM ({}) AS _st_lite_cnt",
        inner
    ))
}

pub fn parse_count_result(value: &Value) -> Option<u64> {
    value
        .get("rows")
        .and_then(Value::as_array)
        .and_then(|r| r.first())
        .and_then(|row| {
            row.as_object().and_then(|o| {
                o.values()
                    .next()
                    .and_then(Value::as_u64)
                    .or_else(|| o.values().next().and_then(Value::as_i64).map(|v| v.max(0) as u64))
            })
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaColumn {
    pub name: String,
    pub type_name: String,
    pub pk: bool,
    pub nullable: bool,
}

/// 各方言表结构查询 SQL（SQLite 实跑验证；MySQL/PG 提供方言路径）。
pub fn schema_sql_for(db_type: &str, table: &str) -> Result<String, String> {
    if table.trim().is_empty() {
        return Err("表名不能为空".into());
    }
    match db_type.trim().to_ascii_lowercase().as_str() {
        "sqlite" => Ok(format!("PRAGMA table_info(\"{}\")", table.replace('"', "\"\""))),
        "mysql" => Ok(format!("SHOW COLUMNS FROM `{}`", table.replace('`', "``"))),
        "postgres" | "postgresql" => Ok(format!(
            "SELECT column_name AS name, data_type AS type, (is_nullable = 'YES') AS nullable FROM information_schema.columns WHERE table_name = '{}' ORDER BY ordinal_position",
            table.replace('\'', "''")
        )),
        other => Err(format!("暂不支持 {} 的表结构浏览", other)),
    }
}

pub fn parse_sqlite_table_info(value: &Value) -> Vec<SchemaColumn> {
    value
        .get("rows")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|r| SchemaColumn {
                    name: r.get("name").and_then(Value::as_str).unwrap_or_default().into(),
                    type_name: r.get("type").and_then(Value::as_str).unwrap_or_default().into(),
                    pk: r.get("pk").and_then(Value::as_i64).unwrap_or(0) != 0,
                    nullable: r.get("notnull").and_then(Value::as_i64).unwrap_or(0) == 0,
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wraps_page_and_count_sql_with_semicolons_and_comments() {
        let p = wrap_page_sql("SELECT * FROM big_rows; ", 500, 1000).unwrap();
        assert_eq!(p, "SELECT * FROM (SELECT * FROM big_rows) AS _st_lite_page LIMIT 500 OFFSET 1000");
        assert_eq!(
            wrap_page_sql("SELECT * FROM \"items\";", 500, 0).unwrap(),
            "SELECT * FROM (SELECT * FROM \"items\") AS _st_lite_page LIMIT 500 OFFSET 0"
        );
        assert_eq!(
            wrap_page_sql("SELECT 'abc'", 500, 0).unwrap(),
            "SELECT * FROM (SELECT 'abc') AS _st_lite_page LIMIT 500 OFFSET 0"
        );
        let p = wrap_page_sql("-- header\nSELECT id FROM t WHERE x = 1; -- tail", 100, 0).unwrap();
        assert!(p.starts_with("SELECT * FROM (-- header\nSELECT id FROM t WHERE x = 1)"));
        let c = wrap_count_sql("SELECT * FROM big_rows;").unwrap();
        assert_eq!(c, "SELECT COUNT(*) AS _st_lite_total FROM (SELECT * FROM big_rows) AS _st_lite_cnt");
        // 用户 SQL 已含 LIMIT，包一层子查询仍然有效
        let p = wrap_page_sql("SELECT * FROM t LIMIT 5", 100, 50).unwrap();
        assert!(p.contains("(SELECT * FROM t LIMIT 5) AS _st_lite_page LIMIT 100 OFFSET 50"));
        assert!(wrap_page_sql("SELECT 1", 0, 0).is_err());
        assert_eq!(parse_count_result(&json!({"rows":[{"_st_lite_total": 100000}]})), Some(100000));
    }

    #[test]
    fn read_only_guard_blocks_writes_and_bypasses() {
        assert!(check_read_only_sql("SELECT * FROM t").is_ok());
        assert!(check_read_only_sql("WITH x AS (SELECT 1 AS a) SELECT * FROM x").is_ok());
        // 字符串/注释中的危险词不应误拦
        assert!(check_read_only_sql("SELECT 'DROP TABLE users' AS note FROM t").is_ok());
        assert!(check_read_only_sql("SELECT 1 /* DELETE FROM t */").is_ok());

        for bad in [
            "INSERT INTO t VALUES (1)",
            "UPDATE t SET a=1",
            "DELETE FROM t",
            "DROP TABLE t",
            "ALTER TABLE t ADD COLUMN x INT",
            "CREATE TABLE x (a INT)",
            "ATTACH DATABASE 'x.db' AS x",
            "PRAGMA journal_mode=WAL",
            "SELECT 1; DROP TABLE t",
            "SELECT 1; -- comment\n DELETE FROM t",
            "WITH x AS (SELECT 1) DELETE FROM t",
            "EXPLAIN SELECT 1",
            "VACUUM",
        ] {
            let err = check_read_only_sql(bad).unwrap_err();
            assert!(err.contains("只读"), "{} -> {}", bad, err);
        }
        assert!(wrap_page_sql("SELECT 1; DROP TABLE t", 100, 0).is_err());
        assert!(wrap_count_sql("DELETE FROM t").is_err());
    }

    #[test]
    fn strips_strings_and_comments() {
        let clean = strip_strings_and_comments("SELECT '; DROP' -- ;DELETE\nFROM t /* ;UPDATE */");
        assert!(!clean.contains("DROP"));
        assert!(!clean.contains("DELETE"));
        assert!(!clean.contains("UPDATE"));
        assert_eq!(clean.matches(';').count(), 0);
    }

    #[test]
    fn schema_sql_and_sqlite_info_parsing() {
        assert_eq!(schema_sql_for("sqlite", "big_rows").unwrap(), "PRAGMA table_info(\"big_rows\")");
        assert_eq!(schema_sql_for("mysql", "users").unwrap(), "SHOW COLUMNS FROM `users`");
        assert!(schema_sql_for("postgres", "users").unwrap().contains("information_schema.columns"));
        assert!(schema_sql_for("redis", "x").is_err());
        let cols = parse_sqlite_table_info(&json!({"rows":[
            {"name":"id","type":"INTEGER","notnull":0,"pk":1},
            {"name":"name","type":"TEXT","notnull":1,"pk":0}
        ]}));
        assert_eq!(cols.len(), 2);
        assert!(cols[0].pk && cols[0].nullable);
        assert_eq!(cols[1].type_name, "TEXT");
        assert!(!cols[1].nullable);
    }

    #[test]
    fn write_policy_classifies_risk_and_blocks_injection_bypass() {
        assert_eq!(classify_write_sql("INSERT INTO t (id) VALUES (1)").unwrap(), WriteRisk::Normal);
        assert_eq!(classify_write_sql("UPDATE t SET a = 2 WHERE id = 1").unwrap(), WriteRisk::Normal);
        assert_eq!(classify_write_sql("DELETE FROM t WHERE id = 1").unwrap(), WriteRisk::Normal);
        assert_eq!(classify_write_sql("UPDATE t SET a = 2").unwrap(), WriteRisk::HighRisk);
        assert_eq!(classify_write_sql("DELETE FROM t").unwrap(), WriteRisk::HighRisk);
        assert_eq!(classify_write_sql("DROP TABLE t").unwrap(), WriteRisk::HighRisk);
        assert_eq!(classify_write_sql("TRUNCATE TABLE t").unwrap(), WriteRisk::HighRisk);
        assert_eq!(classify_write_sql("ALTER TABLE t ADD COLUMN c INT").unwrap(), WriteRisk::HighRisk);
        // 字符串里的 WHERE 不算真正的 WHERE 子句
        assert_eq!(classify_write_sql("DELETE FROM t -- WHERE id=1").unwrap(), WriteRisk::HighRisk);
        for bad in [
            "SELECT 1; DROP TABLE t",
            "INSERT INTO t VALUES (1); DELETE FROM t",
            "PRAGMA journal_mode = WAL",
            "ATTACH DATABASE 'x.db' AS x",
            "UPDATE t SET a=1; PRAGMA writable_schema=ON",
            "WITH x AS (SELECT 1) DELETE FROM t",
            "SELECT 1",
        ] {
            assert!(classify_write_sql(bad).is_err(), "应拦截 {}", bad);
        }
    }

    #[test]
    fn db_tree_splitter_clamps_width() {
        assert_eq!(crate::db_view::clamp_tree_width(100.0), 220.0);
        assert_eq!(crate::db_view::clamp_tree_width(288.0), 288.0);
        assert_eq!(crate::db_view::clamp_tree_width(900.0), 500.0);
    }

    #[test]
    fn write_unlock_is_session_scoped_and_expires() {
        let now = std::time::Instant::now();
        let u = WriteUnlock::new("c1".into(), now);
        assert!(u.is_valid_for("c1", now));
        assert!(u.is_valid_for("c1", now + WriteUnlock::TTL - std::time::Duration::from_secs(1)));
        assert!(!u.is_valid_for("c1", now + WriteUnlock::TTL + std::time::Duration::from_secs(1)));
        assert!(!u.is_valid_for("c2", now), "切连接自动回落只读");
    }
}

/// 执行选中 SQL：优先使用编辑器选区（只读检查仍由调用方执行），无选区时回退整段 SQL。
pub fn selected_or_full_sql(full: &str, selected: &str) -> String {
    let s = selected.trim();
    if s.is_empty() { full.trim().to_string() } else { s.to_string() }
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    #[test]
    fn selected_sql_falls_back_to_full_when_empty() {
        assert_eq!(selected_or_full_sql("  SELECT 1;  ", "  SELECT 2;  "), "SELECT 2;");
        assert_eq!(selected_or_full_sql("  SELECT 1;  ", "   "), "SELECT 1;");
        assert_eq!(selected_or_full_sql("SELECT 1;", ""), "SELECT 1;");
    }
}
