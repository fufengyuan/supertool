//! SQL 安全工具：只读 SQL 判定（CLI 审批连接与 MCP/GUI 查询共用）

/// 只读 SQL 判定中「语句分隔」的检查。
///
/// ## 为什么必须有这一条（2026-10-13 实测确认的绕过）
///
/// 仅看**开头**不够：`SELECT 1; DROP TABLE x` 以 SELECT 开头，
/// 于是被判为只读 —— 但**驱动会执行整串**，DROP 真的生效。
///
/// 实测证据（MCP `db_query`）：
///
///     1. 建表 zz_mcp_sec_test → SHOW TABLES 确认存在
///     2. 发 "SELECT 1; DROP TABLE zz_mcp_sec_test"
///        返回 {"success":true,"rows":[{"1":"1"}]}   ← 只显示 SELECT 的结果
///     3. SHOW TABLES → rows: []                      ← **表已被删除**
///
/// 这是最经典的一类绕过，而本函数此前只考虑了 WITH / PRAGMA / 前缀，
/// 漏了分号多语句。
///
/// 尾部分号（`SELECT 1;`）放行 —— 单语句的合法写法。
/// 字符串/标识符/注释内的分号不算分隔（见实现）。
pub fn has_multiple_statements(sql: &str) -> bool {
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            if c == '\n' { in_line_comment = false; }
            i += 1;
            continue;
        }
        if in_block_comment {
            if c == '*' && next == Some('/') { in_block_comment = false; i += 2; continue; }
            i += 1;
            continue;
        }
        if in_single {
            if c == '\\' { i += 2; continue; }
            if c == '\'' {
                if next == Some('\'') { i += 2; continue; }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' { i += 2; continue; }
            if c == '"' {
                if next == Some('"') { i += 2; continue; }
                in_double = false;
            }
            i += 1;
            continue;
        }
        if in_backtick {
            if c == '`' { in_backtick = false; }
            i += 1;
            continue;
        }

        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '`' => in_backtick = true,
            '-' if next == Some('-') => { in_line_comment = true; i += 2; continue; }
            '#' => in_line_comment = true,
            '/' if next == Some('*') => { in_block_comment = true; i += 2; continue; }
            ';' => {
                let rest: String = chars[i + 1..].iter().collect();
                let rest_trimmed = rest.trim();
                let tail_only = rest_trimmed.is_empty()
                    || rest_trimmed.starts_with("--")
                    || rest_trimmed.starts_with('#');
                if !tail_only { return true; }
            }
            _ => {}
        }
        i += 1;
    }
    false
}
/// SQL 是否只读（只读语句放行，写语句拦截）
/// - 白名单前缀需后跟空白/结尾（防止 SELECTOR 等误判）
/// - 不含 WITH（`WITH cte AS (...) DELETE ...` 是合法写语句，可绕过）
/// - PRAGMA 仅放行查询形式（`PRAGMA x=y` / `PRAGMA journal_mode(WAL)` 等改库状态，判为写）
pub fn is_read_only_sql(sql: &str) -> bool {
    // 先拦多语句：否则 "SELECT 1; DROP TABLE x" 会因开头是 SELECT 而放行。
    // 这是实测确认过的绕过（见 has_multiple_statements 的说明）。
    if has_multiple_statements(sql) {
        return false;
    }
    let s = sql.trim_start();
    let upper = s.to_uppercase();
    let bound = |p: &str| -> bool {
        upper.starts_with(p)
            && (upper.len() == p.len() || upper.as_bytes()[p.len()].is_ascii_whitespace())
    };
    if bound("SELECT")
        || bound("SHOW")
        || bound("EXPLAIN")
        || bound("DESC")
        || bound("DESCRIBE")
        || bound("VALUES")
    {
        return true;
    }
    if upper.starts_with("PRAGMA") {
        // 取 PRAGMA 名（第一个标识符），只拦已知会修改库/会话状态的 PRAGMA
        let rest = upper["PRAGMA".len()..].trim_start();
        let name = rest
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or("");
        return !matches!(
            name,
            "JOURNAL_MODE"
                | "WRITABLE_SCHEMA"
                | "SYNCHRONOUS"
                | "CACHE_SIZE"
                | "PAGE_SIZE"
                | "AUTO_VACUUM"
                | "ENCODING"
                | "FOREIGN_KEYS"
                | "TEMP_STORE"
                | "LOCKING_MODE"
                | "JOURNAL_SIZE_LIMIT"
                | "MMAP_SIZE"
                | "SECURE_DELETE"
                | "TRUSTED_SCHEMA"
                | "OPTIMIZE"
                | "VACUUM"
                | "ANALYZE"
        );
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_read_only() {
        assert!(is_read_only_sql("SELECT * FROM t"));
        assert!(is_read_only_sql("select 1"));
        assert!(is_read_only_sql("SHOW TABLES"));
        assert!(is_read_only_sql("EXPLAIN SELECT 1"));
        assert!(is_read_only_sql("DESC t"));
        assert!(is_read_only_sql("DESCRIBE t"));
        assert!(is_read_only_sql("SELECT\n1"));
        assert!(is_read_only_sql("SELECT\t1"));
        assert!(is_read_only_sql("PRAGMA table_info(t)"));
    }

    #[test]
    fn blocks_writes() {
        assert!(!is_read_only_sql("DELETE FROM t"));
        assert!(!is_read_only_sql("UPDATE t SET a=1"));
        assert!(!is_read_only_sql("INSERT INTO t VALUES (1)"));
        assert!(!is_read_only_sql("DROP TABLE t"));
        assert!(!is_read_only_sql("ALTER TABLE t ADD COLUMN x"));
        assert!(!is_read_only_sql("TRUNCATE t"));
        // WITH 可携带写语句，不放行
        assert!(!is_read_only_sql("WITH cte AS (SELECT 1) DELETE FROM t"));
        assert!(!is_read_only_sql("WITH cte AS (SELECT 1) UPDATE t SET a=1"));
        // SELECTOR 前缀误判防护
        assert!(!is_read_only_sql("SELECTOR bad"));
        // PRAGMA 改状态形式
        assert!(!is_read_only_sql("PRAGMA journal_mode=WAL"));
        assert!(!is_read_only_sql("PRAGMA journal_mode(WAL)"));
        assert!(!is_read_only_sql("PRAGMA writable_schema(ON)"));
    }
}
