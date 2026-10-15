//! 旧 schema 的 `note_groups` 必须被迁移，否则**新建笔记分组必失败**。
//!
//! ## 背景（2026-10-16，`scripts/sql_schema_check.py` + 真库实测发现）
//!
//! 真实数据目录里的 `note_groups` 是**老结构**：
//!
//!     id, name, icon, sortOrder, createdAt
//!
//! 而现行 `logic/notes.rs` 读写的是 `id, name, createdAt, updatedAt`：
//!
//!     add_note_group    → INSERT INTO note_groups (id, name, createdAt, updatedAt) …
//!     update_note_group → UPDATE note_groups SET name=?2, updatedAt=?3 WHERE id=?1
//!
//! `CREATE TABLE IF NOT EXISTS` 不会给已存在的表补列（CLAUDE.md 第 5 条）——
//! 而 `note_groups` **压根没有任何迁移**（`log_presets` / `mfa_secrets`
//! 都有各自的 `updatedAt` 迁移，它是漏掉的那一个）。
//!
//! 实测后果（真库上有 4 个分组、11 条笔记）：
//!
//!     INSERT → table note_groups has no column named updatedAt
//!     笔记列表的 JOIN 也会因为读 updatedAt 而失败
//!
//! 即**用户无法再新建笔记分组**。
//!
//! 本文件锁住三件事：
//!   ① 迁移后 `updatedAt` 列存在；
//!   ② 存量分组的**真实内容被保留**（不丢数据），且 `updatedAt` 被回填；
//!   ③ 迁移后现行代码**能真的建出分组**（走 CoreService，端到端）。

use serde_json::json;
use std::path::PathBuf;

/// 造一个**旧结构**的 note_groups（带一行真实数据），再走应用真实
/// `Database::new` 触发迁移。
fn legacy_db(dir: &PathBuf) -> rusqlite::Connection {
    let path = dir.join("legacy.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE note_groups (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL DEFAULT '',
                 icon TEXT NOT NULL DEFAULT '',
                 sortOrder INTEGER DEFAULT 0,
                 createdAt TEXT NOT NULL
             );
             INSERT INTO note_groups (id, name, icon, sortOrder, createdAt)
                  VALUES ('g1','工作','📁',3,'2026-10-01T00:00:00Z');",
        )
        .unwrap();
    }
    supertool_core::db::Database::new(&path).unwrap();
    rusqlite::Connection::open(&path).unwrap()
}

fn fresh_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ng_legacy_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn legacy_note_groups_gets_updated_at_column() {
    let d = fresh_dir("cols");
    let conn = legacy_db(&d);
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(note_groups)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    assert!(
        cols.iter().any(|c| c == "updatedAt"),
        "迁移必须给 note_groups 补上 updatedAt，否则老库上**新建分组必失败**\n\
         （INSERT 报 table note_groups has no column named updatedAt）。\n实际列：{cols:?}"
    );
}

#[test]
fn legacy_note_groups_content_is_preserved_and_backfilled() {
    let d = fresh_dir("data");
    let conn = legacy_db(&d);
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT id, name, updatedAt FROM note_groups WHERE id = 'g1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let (id, name, updated_at) = row.expect("存量分组**不能被删掉**");
    assert_eq!(id, "g1");
    assert_eq!(name, "工作", "分组名必须原样保留");
    assert_eq!(
        updated_at, "2026-10-01T00:00:00Z",
        "updatedAt 应从 createdAt 回填 —— NOT NULL 语义下不该留空串"
    );
}

/// ★ 端到端：迁移后现行代码必须**真的能建出分组**（这是用户可感知的验收点）
#[test]
fn can_add_note_group_after_migration() {
    let d = fresh_dir("e2e");
    let path = d.join("legacy.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE note_groups (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL DEFAULT '',
                 icon TEXT NOT NULL DEFAULT '',
                 sortOrder INTEGER DEFAULT 0,
                 createdAt TEXT NOT NULL);
             INSERT INTO note_groups (id,name,icon,sortOrder,createdAt)
                  VALUES ('old','旧分组','📁',1,'2026-09-01T00:00:00Z');",
        )
        .unwrap();
    }
    let db = supertool_core::db::Database::new(&path).unwrap();
    let svc = supertool_core::logic::CoreService::new(db, d.clone());
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();

    // 新建分组：迁移前这里会失败
    let added = rt
        .block_on(svc.add_note_group(json!({
            "id": "new1",
            "name": "新建分组",
            "createdAt": "2026-10-16T00:00:00Z",
        })))
        .expect("迁移后新建笔记分组必须成功（原缺陷：no column updatedAt）");
    assert_eq!(added["name"], json!("新建分组"));

    // 列表能读出两个分组，且旧分组的名字没被改动
    let all = rt.block_on(svc.get_all_note_groups()).unwrap();
    let arr = all.as_array().unwrap();
    assert_eq!(arr.len(), 2, "应同时看到旧分组与新建分组：{all}");
    let names: Vec<String> = arr
        .iter()
        .map(|g| g["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(names.contains(&"旧分组".to_string()), "旧分组仍在：{names:?}");
    assert!(names.contains(&"新建分组".to_string()), "新分组已建：{names:?}");
}
