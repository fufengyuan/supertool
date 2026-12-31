/// 回归：replace 模式导入时，备份 JSON 里出现目标库不存在的表（如 Lite 库没有
/// `web_ownership` 表，而备份从 Web/Tauri 端导出带 `webOwnership: []` 键）时，
/// 必须跳过清空该表并继续导入，绝不能让整个事务报错回滚（曾导致备份导入完全没生效）。
use std::sync::atomic::{AtomicU32, Ordering};
use tokio::runtime::Runtime;

use serde_json::json;
use supertool_core::db::Database;
use supertool_core::logic::CoreService;

static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

fn setup_lite_like_core() -> (CoreService, std::path::PathBuf) {
    let counter = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("supertool_import_missing_table_test_{counter}"));
    let _ = std::fs::create_dir_all(&dir);
    let db_path = dir.join("test.db");
    let _ = std::fs::remove_file(&db_path);

    let db = Database::new(&db_path).expect("create db");
    // 模拟 Lite 库：core init 不创建 web_ownership 表
    let has_web_ownership: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='web_ownership'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(has_web_ownership, 0, "Lite 库应没有 web_ownership 表");

    let core = CoreService::new(db, dir.clone());
    (core, dir)
}

#[test]
fn replace_import_skips_missing_target_table_instead_of_rolling_back() {
    let rt = Runtime::new().unwrap();
    let (core, dir) = setup_lite_like_core();

    let data = json!({
        "todos": [{
            "id": "t-import-1",
            "text": "导入回归待办",
            "completed": false,
            "priority": "medium",
            "dueDate": "",
            "description": "",
            "tag": "",
            "createdAt": "n",
            "updatedAt": "n"
        }],
        "webOwnership": []
    });

    let res = rt
        .block_on(core.import_all_tables(data, "replace"))
        .expect("replace 导入不应因目标库缺 web_ownership 表而失败");
    assert!(res.2.is_empty(), "不应有导入错误: {:?}", res.2);

    let todos: i64 = core
        .db_read(|c| c.query_row("SELECT COUNT(*) FROM todos", [], |r| r.get(0)).unwrap())
        .unwrap();
    assert_eq!(todos, 1, "replace 模式应真实写入 todos");

    let _ = std::fs::remove_dir_all(&dir);
}
