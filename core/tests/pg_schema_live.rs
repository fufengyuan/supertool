//! PostgreSQL schema 层实机回归测试。
//!
//! 针对「数据库管理里 PostgreSQL 看不到数据表」的修复：
//! 旧实现把 `schemaname` 硬编码成 `'public'`，非 public schema 的表完全不可见，
//! 且树结构缺少 schema 这一层。
//!
//! 本测试直接调用 `commands_database` 里的**真实函数**（db_get_schemas /
//! db_get_tables / db_get_views），而不是手写 SQL —— 手写 SQL 只能证明
//! 「PostgreSQL 支持这些查询」，证明不了「我的代码发出的查询是对的」。
//!
//! 需要本机可用的 PostgreSQL（默认连 localhost:55432，可用
//! `SUPERTOOL_TEST_PG_PORT` 覆盖）。不可用时自动跳过，不阻塞 CI。

use serde_json::Value;
use supertool_core::commands_database::{db_connect, db_disconnect, db_get_schemas, db_get_tables, db_get_views};
use supertool_core::db_pool::DbConnectionConfig;

const TEST_ID: &str = "pg-schema-live-test";

fn test_config() -> DbConnectionConfig {
    let port = std::env::var("SUPERTOOL_TEST_PG_PORT")
        .ok()
        .and_then(|p| p.parse::<i64>().ok())
        .unwrap_or(55432);
    DbConnectionConfig {
        id: TEST_ID.to_string(),
        name: "pg-schema-live".to_string(),
        db_type: "postgresql".to_string(),
        host: "127.0.0.1".to_string(),
        port,
        username: "testuser".to_string(),
        password: Some("testpass".to_string()),
        db_name: Some("testdb".to_string()),
        db_index: None,
        path: None,
    }
}

/// 把查询结果里的单列行转成字符串列表（列名可能是 datname/nspname/tablename...）。
fn col_strings(v: &Value, field: &str) -> Vec<String> {
    v.get(field)
        .and_then(|r| r.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    row.as_object()
                        .and_then(|o| o.values().next())
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 连接测试库；连不上就返回 None（调用方 skip），使该测试在无 PG 环境下不失败。
async fn connect_or_skip() -> Option<()> {
    match db_connect(test_config()).await {
        Ok(_) => Some(()),
        Err(e) => {
            eprintln!("[skip] PostgreSQL 测试库不可用，跳过实机测试: {e}");
            None
        }
    }
}

#[tokio::test]
async fn pg_get_schemas_lists_user_schemas_and_hides_system_ones() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let res = db_get_schemas(TEST_ID.to_string()).await.expect("db_get_schemas 应成功");
    let _ = db_disconnect(TEST_ID.to_string()).await;

    let schemas = col_strings(&res, "rows");
    assert!(
        schemas.contains(&"public".to_string()),
        "应包含 public，实际: {schemas:?}"
    );
    assert!(
        schemas.contains(&"app".to_string()),
        "应包含非 public schema app（这是本次修复的核心），实际: {schemas:?}"
    );
    assert!(
        schemas.contains(&"analytics".to_string()),
        "应包含 analytics，实际: {schemas:?}"
    );

    // 系统 schema 必须被过滤掉，否则树里会出现一堆噪音节点
    for sys in ["pg_catalog", "information_schema", "pg_toast"] {
        assert!(
            !schemas.contains(&sys.to_string()),
            "系统 schema {sys} 不应出现在结果里，实际: {schemas:?}"
        );
    }
    assert!(
        !schemas.iter().any(|s| s.starts_with("pg_temp_")),
        "临时 schema 不应出现，实际: {schemas:?}"
    );
}

#[tokio::test]
async fn pg_get_tables_respects_requested_schema() {
    if connect_or_skip().await.is_none() {
        return;
    }

    // public：users + orders
    let res = db_get_tables(TEST_ID.to_string(), "testdb".to_string(), Some("public".to_string()))
        .await
        .expect("public 表查询应成功");
    let public_tables = col_strings(&res, "rows");
    assert!(public_tables.contains(&"users".to_string()), "public 应有 users，实际: {public_tables:?}");
    assert!(public_tables.contains(&"orders".to_string()), "public 应有 orders，实际: {public_tables:?}");

    // app：sessions + users（同名 users！）—— 旧代码完全查不到这两张
    let res = db_get_tables(TEST_ID.to_string(), "testdb".to_string(), Some("app".to_string()))
        .await
        .expect("app 表查询应成功");
    let app_tables = col_strings(&res, "rows");
    assert!(
        app_tables.contains(&"sessions".to_string()),
        "app schema 应有 sessions，实际: {app_tables:?}（旧实现只查 public，这里会是空）"
    );
    assert!(app_tables.contains(&"users".to_string()), "app schema 应有 users，实际: {app_tables:?}");

    // analytics：events
    let res = db_get_tables(TEST_ID.to_string(), "testdb".to_string(), Some("analytics".to_string()))
        .await
        .expect("analytics 表查询应成功");
    let analytics_tables = col_strings(&res, "rows");
    assert_eq!(analytics_tables, vec!["events".to_string()], "analytics 应只有 events");

    // 三个 schema 的表集合必须不同 —— 证明 schema 参数真的生效了，
    // 而不是三个调用都返回同一份 public 结果。
    assert_ne!(
        public_tables, app_tables,
        "public 与 app 的表集合不应相同（若相同说明 schema 参数被忽略）"
    );
    assert_ne!(public_tables, analytics_tables, "public 与 analytics 不应相同");

    let _ = db_disconnect(TEST_ID.to_string()).await;
}

#[tokio::test]
async fn pg_get_tables_defaults_to_public_when_schema_absent() {
    if connect_or_skip().await.is_none() {
        return;
    }
    // 兼容旧调用方：不传 schema 时回退 public，行为与修复前一致
    let res = db_get_tables(TEST_ID.to_string(), "testdb".to_string(), None)
        .await
        .expect("默认 schema 查询应成功");
    let tables = col_strings(&res, "rows");
    assert!(tables.contains(&"users".to_string()), "默认应回退 public，实际: {tables:?}");
    assert!(tables.contains(&"orders".to_string()), "默认应回退 public，实际: {tables:?}");
    assert!(
        !tables.contains(&"sessions".to_string()),
        "默认不应泄露 app schema 的表，实际: {tables:?}"
    );
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

#[tokio::test]
async fn pg_get_views_respects_requested_schema() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let res = db_get_views(TEST_ID.to_string(), "testdb".to_string(), Some("app".to_string()))
        .await
        .expect("app 视图查询应成功");
    let views = col_strings(&res, "rows");
    assert!(
        views.contains(&"v_sessions".to_string()),
        "app schema 应有视图 v_sessions，实际: {views:?}"
    );

    let res = db_get_views(TEST_ID.to_string(), "testdb".to_string(), Some("public".to_string()))
        .await
        .expect("public 视图查询应成功");
    let public_views = col_strings(&res, "rows");
    assert!(
        public_views.contains(&"v_users".to_string()),
        "public 应有视图 v_users，实际: {public_views:?}"
    );
    assert!(
        !public_views.contains(&"v_sessions".to_string()),
        "public 不应含 app 的视图，实际: {public_views:?}"
    );
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

/// 恶意 schema 名不得逃逸字符串字面量。
/// 若转义失效，`x'; DROP SCHEMA app; --` 会被拼成可执行的多语句，删掉整个 schema。
#[tokio::test]
async fn pg_schema_name_is_escaped_and_cannot_inject() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let evil = "public'; DROP SCHEMA app; --";
    let res = db_get_tables(TEST_ID.to_string(), "testdb".to_string(), Some(evil.to_string())).await;
    // 不关心返回什么（无匹配 schema 就是空表），关键是必须**未报错且 schema 还在**
    assert!(res.is_ok(), "恶意 schema 名不应导致查询报错: {:?}", res.err());

    // 真正的断言：注入若生效，app schema 已被删除
    let schemas = db_get_schemas(TEST_ID.to_string()).await.expect("schema 查询应成功");
    let list = col_strings(&schemas, "rows");
    assert!(
        list.contains(&"app".to_string()),
        "注入生效了！app schema 被删除，实际: {list:?}"
    );
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

/// 回归：无过滤条件时总数必须非 0。
///
/// 修复前 `db_get_table_data_filtered` 只在 `!where_sql.is_empty()` 时才查
/// COUNT，导致「无过滤」场景 total 恒为 0 —— 界面显示「共 0 条 · 显示 1-0」，
/// 但表格里明明有数据，分页器也随之失效。
#[tokio::test]
async fn pg_table_data_total_is_nonzero_without_filters() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let res = supertool_core::commands_database::db_get_table_data_filtered(
        TEST_ID.to_string(),
        "testdb".to_string(),
        "app.users".to_string(),
        serde_json::json!({}),
        100,
        0,
        None,
        None,
    )
    .await
    .expect("表数据查询应成功");

    let rows = res.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "app.users 应有 1 行，实际: {rows:?}");

    let total = res.get("total").and_then(|t| t.as_u64()).unwrap_or(0);
    assert_eq!(
        total, 1,
        "无过滤时 total 应为 1（修复前恒为 0，表现为分页器显示「共 0 条」）。实际: {total}"
    );
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

/// 回归：非 public schema 的表结构必须能查到列与索引。
#[tokio::test]
async fn pg_table_structure_works_for_non_public_schema() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let res = supertool_core::commands_database::db_get_table_structure(
        TEST_ID.to_string(),
        Some("testdb".to_string()),
        "app.sessions".to_string(),
        Some("app".to_string()),
    )
    .await
    .expect("非 public schema 表结构查询应成功");

    let rows = res.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    assert!(
        !rows.is_empty(),
        "app.sessions 应返回列信息（修复前硬编码 public，此处为空）。实际: {res}"
    );
    let names: Vec<String> = rows
        .iter()
        .filter_map(|r| r.get("COLUMN_NAME").and_then(|v| v.as_str()).map(String::from))
        .collect();
    assert!(names.contains(&"id".to_string()), "应有 id 列，实际: {names:?}");
    assert!(names.contains(&"token".to_string()), "应有 token 列，实际: {names:?}");

    // 索引也应查到（索引查询同样曾硬编码 public）
    let idxs = res.get("indexes").and_then(|i| i.as_array()).cloned().unwrap_or_default();
    assert!(!idxs.is_empty(), "app.sessions 应有主键索引，实际: {idxs:?}");
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

/// 回归：非 public schema 的主键必须能识别。
#[tokio::test]
async fn pg_primary_keys_work_for_non_public_schema() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let res = supertool_core::commands_database::db_get_table_primary_keys(
        TEST_ID.to_string(),
        "app.sessions".to_string(),
        "testdb".to_string(),
        Some("app".to_string()),
    )
    .await
    .expect("非 public schema 主键查询应成功");

    let rows = res.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    assert!(
        !rows.is_empty(),
        "app.sessions 应有主键（修复前硬编码 public，此处为空）。实际: {res}"
    );
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

/// 前端实际调用形态：只传限定表名 `schema.table`，schema 参数留空。
///
/// 树里非 public schema 的表名已带前缀，前端 useTableStructure 只传 tableName，
/// 因此后端必须能从限定名里自行解析出 schema。
#[tokio::test]
async fn pg_structure_resolves_schema_from_qualified_table_name() {
    if connect_or_skip().await.is_none() {
        return;
    }
    // 不传 schema，仅靠 "app.sessions" 前缀
    let res = supertool_core::commands_database::db_get_table_structure(
        TEST_ID.to_string(),
        Some("testdb".to_string()),
        "app.sessions".to_string(),
        None,
    )
    .await
    .expect("限定表名应能解析 schema");

    let rows = res.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    assert!(
        !rows.is_empty(),
        "仅凭 'app.sessions' 前缀也应查到列信息，实际: {res}"
    );

    // 主键同理
    let pk = supertool_core::commands_database::db_get_table_primary_keys(
        TEST_ID.to_string(),
        "app.sessions".to_string(),
        "testdb".to_string(),
        None,
    )
    .await
    .expect("限定表名主键查询应成功");
    let pk_rows = pk.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    assert!(!pk_rows.is_empty(), "仅凭前缀应能查到主键，实际: {pk}");
    let _ = db_disconnect(TEST_ID.to_string()).await;
}

/// 裸表名 + 无 schema 参数：必须回退 public（保持修复前行为，不能查不到）。
#[tokio::test]
async fn pg_structure_falls_back_to_public_for_bare_table() {
    if connect_or_skip().await.is_none() {
        return;
    }
    let res = supertool_core::commands_database::db_get_table_structure(
        TEST_ID.to_string(),
        Some("testdb".to_string()),
        "users".to_string(),
        None,
    )
    .await
    .expect("裸表名应回退 public");

    let rows = res.get("rows").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    assert!(
        !rows.is_empty(),
        "裸表名 users 应回退 public 并查到列（public.users 存在），实际: {res}"
    );
    let _ = db_disconnect(TEST_ID.to_string()).await;
}
