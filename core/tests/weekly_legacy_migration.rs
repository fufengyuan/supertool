//! 旧 schema 的 `weekly_reports` 必须被迁移，且**用户内容不得丢失**。
//!
//! ## 背景（2026-10-15，CLI 端到端排查发现）
//!
//! 真实数据目录里的 `weekly_reports` 是**老结构**：
//!
//!     id, startDate, endDate, data, createdAt
//!
//! 而现行 `logic/weekly.rs` 读写的是 `weekStart / weekEnd / content`。
//! `CREATE TABLE IF NOT EXISTS` 不会给已存在的表补列（CLAUDE.md 第 5 条），
//! 所以老库上周报写入会直接 `no such column: weekStart` 失败。
//!
//! 原代码对此只有一句补丁：
//!
//!     DELETE FROM weekly_reports WHERE weekStart = ''
//!
//! —— 那是**删数据**而不是迁移；而且在老库上它自己也因缺列**静默失败**
//! （所有迁移都是 `let _ =`）。结果：老库永远停在旧 schema，
//! 而因 CLI 键名错位写出的行被这句话顺手抹掉，把症状藏了起来。
//!
//! 现在改成 **补列 → 回填 → 才清理**，本文件锁住三件事：
//!   ① 迁移后新列存在；
//!   ② 旧列里的**真实内容被保留**（不丢数据）；
//!   ③ 只有"回填后仍无任何周次"的行才被清理。

use serde_json::json;
use std::path::PathBuf;

fn legacy_db(dir: &PathBuf) -> rusqlite::Connection {
    let path = dir.join("legacy.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    // 手工造出**旧结构** + 一行真实内容
    conn.execute_batch(
        "CREATE TABLE weekly_reports (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             startDate TEXT,
             endDate TEXT,
             data TEXT,
             createdAt TEXT
         );
         INSERT INTO weekly_reports (startDate, endDate, data, createdAt)
              VALUES ('2026-10-06','2026-10-12','本周完成了迁移排查','2026-10-12T00:00:00Z');",
    )
    .unwrap();
    drop(conn);
    // 走应用真实的 Database::new → 触发迁移
    supertool_core::db::Database::new(&path).unwrap();
    rusqlite::Connection::open(&path).unwrap()
}

#[test]
fn legacy_columns_are_added() {
    let d = std::env::temp_dir().join(format!("wk_legacy_cols_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let conn = legacy_db(&d);
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(weekly_reports)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    for c in ["weekStart", "weekEnd", "content"] {
        assert!(
            cols.iter().any(|x| x == c),
            "迁移必须补上新列 {c}，否则老库上周报功能整体不可用。\n实际列：{cols:?}"
        );
    }
}

#[test]
fn legacy_content_is_preserved() {
    let d = std::env::temp_dir().join(format!("wk_legacy_data_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let conn = legacy_db(&d);
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT weekStart, weekEnd, content FROM weekly_reports LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    assert!(
        row.is_some(),
        "有日期的旧行**不能被删掉** —— 原补丁会在回填前就把它抹掉"
    );
    let (ws, we, content) = row.unwrap();
    assert_eq!(ws, "2026-10-06", "weekStart 应从 startDate 回填");
    assert_eq!(we, "2026-10-12", "weekEnd 应从 endDate 回填");
    assert_eq!(content, "本周完成了迁移排查", "正文应从 data 回填");
}

#[test]
fn legacy_table_is_readable_by_current_code() {
    let d = std::env::temp_dir().join(format!("wk_legacy_read_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let path = d.join("legacy.db");
    // 先造旧库
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE weekly_reports (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 startDate TEXT, endDate TEXT, data TEXT, createdAt TEXT);
             INSERT INTO weekly_reports (startDate,endDate,data,createdAt)
                  VALUES ('2026-09-01','2026-09-07','九月的周报','x');",
        )
        .unwrap();
        drop(conn);
    }
    let db = supertool_core::db::Database::new(&path).unwrap();
    let s = supertool_core::logic::CoreService::new(db, d.clone());
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let list = rt.block_on(s.get_weekly_reports(10)).unwrap();
    let arr = list.as_array().unwrap();
    assert_eq!(arr.len(), 1, "老库上的 list 必须能读到迁移后的行");
    assert_eq!(arr[0]["weekStart"], json!("2026-09-01"));
    assert_eq!(arr[0]["content"], json!("九月的周报"));
}
