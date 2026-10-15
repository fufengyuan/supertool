//! 老库的 `subtasks` 必须被迁移，否则**新增/编辑子任务必失败**。
//!
//! ## 背景（2026-10-16，`scripts/sql_schema_check.py` 扫描 + 真库实测）
//!
//! 真实数据目录里的 `subtasks` 是**老结构**：
//!
//!     id, todoId, text, completed, orderNum, createdAt, updatedAt
//!     （真库实测列集会多出旧版遗留的 `updatedAt`；现行 DDL 已不含它，
//!      故测试表按**现行 DDL** 建，只额外保留旧库确实存在的差异列）
//!
//! 而现行 `logic/todo.rs` 写的是带 `description` 的形态：
//!
//!     INSERT INTO subtasks (id, todoId, text, description, completed, createdAt) …
//!     UPDATE subtasks SET text=?2, description=?3, completed=?4 …
//!
//! `CREATE TABLE IF NOT EXISTS` 不会给已存在的表补列（CLAUDE.md 第 5 条），
//! 而 `subtasks` **没有任何迁移** —— 实测报
//! `table subtasks has no column named description`。
//!
//! 与 `note_groups.updatedAt` 是**同一批漏迁移**（同一次扫描报出）。
//!
//! 本文件锁住：① 迁移补列；② 旧行不被破坏；③ 迁移后**真的能增删子任务**。

use serde_json::json;
use std::path::PathBuf;

fn fresh_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("st_legacy_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 造**旧结构** subtasks（含一行旧数据），再走应用真实 `Database::new` 触发迁移。
fn legacy_db(dir: &PathBuf, with_row: bool) -> PathBuf {
    let path = dir.join("legacy.db");
    // ⚠️ 顺序：先建父表 `todos`（旧 subtasks 带 FK REFERENCES todos(id)，
    //   父表不存在时 INSERT 会被 FK 拒绝 —— 我第一版顺序反了，
    //   表现成"存量子任务被删掉"的**假失败**，其实根本没插进去）。
    let mut sql = String::from(
        "CREATE TABLE IF NOT EXISTS todos (
             id TEXT PRIMARY KEY,
             text TEXT NOT NULL DEFAULT '',
             completed INTEGER NOT NULL DEFAULT 0,
             priority TEXT,
             dueDate TEXT,
             description TEXT,
             markdownDescription TEXT,
             tag TEXT,
             createdAt TEXT NOT NULL,
             updatedAt TEXT NOT NULL,
             completedAt TEXT,
             assignedTo TEXT,
             assignedBy TEXT,
             assignedAt TEXT,
             owner TEXT,
             orderNum INTEGER DEFAULT 0,
             repeatType TEXT,
             repeatInterval INTEGER,
             repeatEndDate TEXT,
             repeatCount INTEGER NOT NULL DEFAULT 0,
             parentTodoId TEXT,
             projectId TEXT
         );
         INSERT OR IGNORE INTO todos (id, text, createdAt, updatedAt)
              VALUES ('t1','父待办','2026-09-01T00:00:00Z','2026-09-01T00:00:00Z');",
    );
    // 照抄**真库的原始建表语句**（2026-10-16 用 PRAGMA 读出）：
    // 关键点 `updatedAt TEXT NOT NULL` **没有默认值**、且**没有 description 列**。
    // 我一开始按"现行 DDL 减一列"来造，测不出第二个坑：补了 description 之后
    // INSERT 仍会因 `updatedAt` NOT NULL 无默认而失败。
    // 所以测试表必须还原**真实历史形态**，否则测的是我编的表（第 21/23 条）。
    sql.push_str(
        "CREATE TABLE subtasks (
             id TEXT PRIMARY KEY,
             todoId TEXT NOT NULL,
             text TEXT NOT NULL,
             completed INTEGER DEFAULT 0,
             orderNum INTEGER DEFAULT 0,
             createdAt TEXT NOT NULL,
             updatedAt TEXT NOT NULL,
             FOREIGN KEY (todoId) REFERENCES todos (id) ON DELETE CASCADE
         );",
    );
    if with_row {
        sql.push_str(
            "INSERT INTO subtasks (id,todoId,text,completed,orderNum,createdAt,updatedAt)
                  VALUES ('old1','t1','旧子任务',0,1,'2026-09-01T00:00:00Z','2026-09-01T00:00:00Z');",
        );
    }
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(&sql).unwrap();
    }
    supertool_core::db::Database::new(&path).unwrap();
    path
}
#[test]
fn legacy_subtasks_gets_description_column() {
    let d = fresh_dir("cols");
    let path = legacy_db(&d, false);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(subtasks)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    assert!(
        cols.iter().any(|c| c == "description"),
        "迁移必须给 subtasks 补上 description，否则老库上新增/编辑子任务必失败\n\
         （INSERT 报 table subtasks has no column named description）。\n实际列：{cols:?}"
    );
}

#[test]
fn legacy_subtasks_rows_are_preserved() {
    let d = fresh_dir("data");
    let path = legacy_db(&d, true);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT id, text, description FROM subtasks WHERE id = 'old1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let (id, text, desc) = row.expect("存量子任务**不能被删掉**");
    assert_eq!(id, "old1");
    assert_eq!(text, "旧子任务", "子任务文本必须原样保留");
    assert_eq!(desc, "", "新列默认空串（NOT NULL DEFAULT ''）");
}

/// ★ 端到端：迁移后现行代码必须**真的能增删子任务**（用户可感知验收点）
#[test]
fn can_add_and_update_subtask_after_migration() {
    let d = fresh_dir("e2e");
    let path = legacy_db(&d, true);
    let db = supertool_core::db::Database::new(&path).unwrap();
    let svc = supertool_core::logic::CoreService::new(db, d.clone());
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();

    // 先建一个待办（子任务挂在它下面）
    rt.block_on(svc.add_todo(json!({
        "id": "t1", "text": "父待办",
        "createdAt": "2026-10-16T00:00:00Z",
        "updatedAt": "2026-10-16T00:00:00Z",
    })))
    .expect("建父待办应成功");

    // 新增子任务：迁移前这里会因缺 description 失败
    rt.block_on(svc.add_subtask(json!({
        "id": "new1", "todoId": "t1", "text": "新子任务",
        "description": "带描述的",
        "createdAt": "2026-10-16T00:00:00Z",
    })))
    .expect("迁移后新增子任务必须成功（原缺陷：no column description）");

    // ★ 关键回归点：老库的 `updatedAt` 是 NOT NULL **且无默认值**，
    //   INSERT 必须显式写它 —— 否则"只补 description"的半个迁移仍会失败。
    let upd = rt.block_on(svc.update_subtask(json!({
        "id": "new1", "text": "改过的子任务", "description": "d2",
        "completed": true,
    })));
    assert!(upd.is_ok(), "迁移后编辑子任务也应成功: {upd:?}");

    let list = rt.block_on(svc.get_subtasks_for_todo("t1")).unwrap();
    let arr = list.as_array().unwrap();
    assert_eq!(arr.len(), 2, "旧子任务 + 新子任务都应在：{list}");
    let texts: Vec<String> = arr
        .iter()
        .map(|s| s["text"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(texts.contains(&"旧子任务".to_string()), "旧行仍在：{texts:?}");
    // 上面 update_subtask 已把新行的 text 改成"改过的子任务"，
    // 所以这里找的是**改名后**的值（找"新子任务"是我自己的断言写错）。
    assert!(
        texts.contains(&"改过的子任务".to_string()),
        "新增的子任务应存在且编辑生效：{texts:?}"
    );
    // 迁移补的 description 列必须真的可读写
    let with_desc = arr
        .iter()
        .filter(|s| s["description"].as_str().unwrap_or("") == "d2")
        .count();
    assert_eq!(with_desc, 1, "description 应能写入并读回：{list}");
}
