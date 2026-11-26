//! 2026-11-26 审计发现的两处**缺失迁移**回归。
//!
//! 两个问题有同一个根因：列的 DDL 加进了建表语句，但迁移区忘了加 `ALTER`，
//! 于是 **老库缺列 → 运行时 SQL 直接报 no column**。
//!
//! ## 1. `note_groups.createdAt`
//!
//! `2178b7df` 把 `createdAt` 加进了 `CREATE TABLE note_groups`，迁移区只加了
//! `updatedAt`。老库（`id, name, icon, sortOrder` 或更早）没有 `createdAt`，
//! 而 `add_note_group` 写的是：
//!
//!     INSERT INTO note_groups (id, name, createdAt, updatedAt) …
//!
//! → `table note_groups has no column named createdAt`，**新建分组每次必失败**。
//!
//! ⚠️ 为什么原测试 `note_group_legacy_migration.rs` 没抓到：它的"老库"夹具
//!    里**带着 `createdAt`**（`id, name, icon, sortOrder, createdAt`），
//!    正好覆盖了这个缺口。本文件的夹具刻意**连 `createdAt` 也没有**。
//!
//! ## 2. `nginx_locations.descr`
//!
//! `9aa70018` 把 `descr` 加进建表语句，而 `nginx_locations` **一条 ALTER 都没有**。
//! 老库上 `add_nginx_location` 报 `no column named descr`。
//!
//! ## 方法
//!
//! 必须用应用真实的 `Database::new` 触发迁移（不要手写 CREATE 后就当"已迁移"），
//! 且一律在 `/tmp` 隔离目录，绝不触碰 `~/.supertool`。

use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "migr_{}_{}_{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn columns(conn: &rusqlite::Connection, table: &str) -> Vec<String> {
    conn.prepare(&format!("PRAGMA table_info({})", table))
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect()
}

/// 造一个**极老**的 `note_groups`（连 `createdAt` 都没有），
/// 带一行存量数据，然后走真实 `Database::new` 触发迁移。
#[test]
fn note_groups_gains_created_at_on_legacy_db() {
    let dir = temp_dir("notegrp");
    let path = dir.join("legacy.db");

    // ① 极老结构：只有 id / name / icon / sortOrder（连 createdAt 都没有）
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE note_groups (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                icon TEXT,
                sortOrder INTEGER DEFAULT 0
            );
            INSERT INTO note_groups (id, name, icon, sortOrder)
            VALUES ('g1', '存量分组', 'folder', 1);",
        )
        .unwrap();
    }

    // ② 走应用真实入口触发迁移
    let db = supertool_core::db::Database::new(&path).expect("Database::new 应成功");
    let conn = db.conn();

    // ③ createdAt 必须已补上
    let cols = columns(conn, "note_groups");
    assert!(
        cols.contains(&"createdAt".to_string()),
        "迁移后 note_groups 必须有 createdAt（否则新建分组必失败）。实际列: {:?}",
        cols
    );

    // ④ 存量数据保留且 createdAt 被回填为非空
    let (name, created): (String, String) = conn
        .query_row(
            "SELECT name, COALESCE(createdAt, '') FROM note_groups WHERE id = 'g1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("存量分组应仍在");
    assert_eq!(name, "存量分组", "迁移不得丢数据");
    assert!(!created.is_empty(), "createdAt 必须被回填（空串会让 UI 显示异常）");

    // ⑤ 端到端：老库上现在能真的建出新分组
    conn.execute(
        "INSERT INTO note_groups (id, name, createdAt, updatedAt) VALUES ('g2','新分组','2026-01-01','2026-01-01')",
        [],
    )
    .expect("迁移后 INSERT（含 createdAt）必须成功——这正是修复前失败的那条 SQL");

    let _ = std::fs::remove_dir_all(&dir);
}

/// `nginx_locations.descr` 在老库上必须被补上。
#[test]
fn nginx_locations_gains_descr_on_legacy_db() {
    let dir = temp_dir("ngxloc");
    let path = dir.join("legacy.db");

    // 老结构：没有 descr
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE nginx_locations (
                id TEXT PRIMARY KEY,
                serverId TEXT NOT NULL,
                name TEXT NOT NULL,
                sort INTEGER DEFAULT 0,
                createdAt TEXT NOT NULL DEFAULT ''
            );",
        )
        .unwrap();
    }

    let db = supertool_core::db::Database::new(&path).expect("Database::new 应成功");
    let conn = db.conn();

    let cols = columns(conn, "nginx_locations");
    assert!(
        cols.contains(&"descr".to_string()),
        "迁移后 nginx_locations 必须有 descr。实际列: {:?}",
        cols
    );

    // 端到端：含 descr 的写入必须成功
    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, name, descr) VALUES ('l1','s1','站点','说明')",
        [],
    )
    .expect("迁移后 INSERT（含 descr）必须成功");

    let _ = std::fs::remove_dir_all(&dir);
}
