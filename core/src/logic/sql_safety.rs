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
/// ```text
/// 1. 建表 zz_mcp_sec_test → SHOW TABLES 确认存在
/// 2. 发 "SELECT 1; DROP TABLE zz_mcp_sec_test"
///    返回 {"success":true,"rows":[{"1":"1"}]}   ← 只显示 SELECT 的结果
/// 3. SHOW TABLES → rows: []                      ← **表已被删除**
/// ```
///
/// 这是最经典的一类绕过，而本函数此前只考虑了 WITH / PRAGMA / 前缀，
/// 漏了分号多语句。
///
/// 尾部分号（`SELECT 1;`）放行 —— 单语句的合法写法。
/// 字符串/标识符/注释内的分号不算分隔（见实现）。
/// `;` 之后的内容是否为「空白 + 可到结尾的注释」。
///
/// 允许真正的尾注释（`SELECT 1; -- 说明`），但**注释之后不得再有语句**。
/// 关键区别：行注释在**换行处结束**，所以
/// `SELECT 1; -- c\nDROP TABLE x` 里的 `DROP` 仍会执行，不能视为尾注释。
///
/// 与 `has_multiple_statements` 共用同一套词法规则；独立成函数便于单测。
fn is_blank_or_comment_tail(rest: &str) -> bool {
    let chars: Vec<char> = rest.chars().collect();
    let mut i = 0usize;
    loop {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            return true; // 只剩空白 → 合法尾部
        }
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '-' && next == Some('-') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue; // 跳到行尾后回到顶部：换行后若还有内容会继续校验
        }
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            i += 2;
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return false; // 未闭合的块注释 → 保守判为非法
            }
            continue;
        }
        return false; // 出现非注释、非空白内容 → 分号后仍有语句
    }
}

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
                // 尾分号放行（单语句的合法写法），但必须是**真正的尾部**：
                // 分号之后只能出现空白与注释，且注释要一直延伸到字符串结束。
                //
                // 原先的写法是「rest 以 `--` 或 `#` 开头即视为尾注释」，这可被
                // 绕过：**行注释在换行处结束**，其后的语句仍会执行。
                //
                //   实测（SQLite，2026-10-13）：
                //     "SELECT 1; -- c\nDROP TABLE zz_sec;"
                //     → is_read_only_sql 判为只读（放行）
                //     → 驱动执行整串 → 表**真的被删**
                //
                // 改为「剥离尾部注释后必须为空」。
                let rest: String = chars[i + 1..].iter().collect();
                if !is_blank_or_comment_tail(&rest) {
                    return true;
                }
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


    /// 分号多语句：各类绕过形态必须被拦，合法尾注释必须放行。
    ///
    /// 这是安全回归防线。其中 `-- 注释\nDROP` 一例是**真实绕过**：
    /// 初版实现把「以 `--` 开头」当作尾注释，但行注释在换行处结束，
    /// 其后的语句仍会执行（SQLite 实测确实删表成功）。
    #[test]
    fn blocks_multi_statement_bypasses() {
        // 必须拦下
        for sql in [
            "SELECT 1; DROP TABLE x",
            "SELECT 1;DROP TABLE x",
            "SELECT 1 ; DROP TABLE x",
            "SELECT 1;\nDROP TABLE x",
            "SELECT 1; -- c\nDROP TABLE x",       // ★ 行注释后仍接语句
            "SELECT 1; -- c\nDROP TABLE x;",
            "SELECT 1; /* c */ DROP TABLE x",
            "SELECT 1; /* c */\nDROP TABLE x",
            "SELECT 1; # c\nDROP TABLE x",        // ★ `#` 注释同理
            "SELECT 1; /* 未闭合 DROP TABLE x",    // 未闭合块注释 → 保守拦下
        ] {
            assert!(
                !is_read_only_sql(sql),
                "应拦截（分号后仍有语句）: {:?}", sql
            );
        }

        // 字符串/标识符内的分号不应误判为多语句
        for sql in ["SELECT ';'", "SELECT \"a;b\"", "SELECT `a;b`"] {
            assert!(
                !has_multiple_statements(sql),
                "字符串内的分号不算多语句: {:?}", sql
            );
        }

        // 合法尾分号 / 尾注释必须放行
        for sql in [
            "SELECT 1;",
            "SELECT 1 ;  ",
            "SELECT 1; -- trailing comment",
            "SELECT 1; /* block */",
            "SELECT 1;\n",
        ] {
            assert!(
                is_read_only_sql(sql),
                "应放行（单语句）: {:?}", sql
            );
        }
    }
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
