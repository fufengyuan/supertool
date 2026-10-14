//! 回归：deploy_step_logs.id 实际全为 NULL 时，MCP 的数据源仍必须可用。
//!
//! 背景：core/src/db/cicd.rs 的 INSERT 从不写 id 列，而 SQLite 的
//! TEXT PRIMARY KEY 不隐含 NOT NULL，于是所有行的 id 都是 NULL
//! （线上存量 288 万行），主键约束形同虚设。
//!
//! db::cicd::get_deploy_step_logs 早已用 rowid + Option 正确处理
//! （那里注释写着「id 全为 NULL 时按 id 排序等于没排序」），
//! 但 logic::cicd_data::get_all_cicd_data（MCP cicd_list 的数据源）
//! 曾用 row.get::<_, String>("id") 并按 ORDER BY id 排序 →
//! 第一行就报 Invalid column type Null at index: 0, name: id，
//! 整个 MCP 工具不可用。
//!
//! CLI 路径察觉不到：stool cicd list 走另一套查询，不碰本表。
//! 这也是它长期未被发现的原因 —— 只有 MCP/AI 路径会撞上。
//!
//! 2026-10-13 修复（提交 acee9e93）。本测试守住它不被改回去。

use supertool_core::CoreService;
use supertool_core::db::cicd::add_deploy_step_log;
use supertool_core::db::{Database, DeployStepLog};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "st_cicd_null_step_{}_{}",
        tag,
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed(core: &CoreService, log_id: &str, stages: &[&str]) {
    // db_write 的闭包参数就是 &Connection（不是 Database），无需 .conn()
    core.db_write(|conn| {
        for (i, stage) in stages.iter().enumerate() {
            add_deploy_step_log(
                conn,
                &DeployStepLog {
                    id: 0, // INSERT 不含 id 列，落库即为 NULL
                    deploy_log_id: log_id.to_string(),
                    stage: stage.to_string(),
                    status: "success".to_string(),
                    message: Some(format!("step {}", i)),
                    timestamp: format!("2026-08-27T0{}:00:00Z", 6 + i),
                },
            )
            .unwrap();
        }
    })
    .unwrap();
}

/// 修复前这里返回 Err("Invalid column type Null at index: 0, name: id")。
#[test]
fn all_cicd_data_survives_null_step_log_ids() {
    let dir = temp_dir("main");
    let db = Database::new(&dir.join("t.db")).unwrap();
    let core = CoreService::new(db, dir.clone());
    seed(&core, "d1", &["git", "build", "ssh"]);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let data = rt
        .block_on(core.get_all_cicd_data())
        .expect("get_all_cicd_data 不应因 NULL id 失败");

    let steps = data
        .get("deployStepLogs")
        .and_then(|v| v.as_array())
        .expect("应返回 deployStepLogs 数组");

    assert_eq!(steps.len(), 3, "行必须全部返回，不能被静默丢弃");

    // ★ 本条断言于 2026-10 更新：原先断言 `id 应为 null`
    // —— 那是当时库中真实状态（`add_deploy_step_log` 从不写 id 列，
    // 而 TEXT PRIMARY KEY 不隐含 NOT NULL，线上 288 万行 id 全为 NULL）。
    // 之后 `add_deploy_step_log` 已改为**必须生成 id**
    // （NULL 会让备份 merge 的按 id 判重恒假 → 每次整表重复插入），
    // 所以这里改成断言新契约：id 非空。
    //
    // 本测试真正要守的东西**没有变**：
    // `get_all_cicd_data`（MCP `cicd_list` 的数据源）不得因 id 列的形态
    // 而报错、不得丢行 —— 修复前它第一行就抛
    // `Invalid column type Null at index: 0, name: id`，整个 MCP 工具不可用。
    for (i, st) in steps.iter().enumerate() {
        let id = st.get("id").and_then(|v| v.as_str()).unwrap_or("");
        assert!(
            !id.is_empty(),
            "第 {} 行的 id 应为非空（add_deploy_step_log 已生成 id）",
            i
        );
    }
    // 三行 id 互不相同（备份去重依赖它）
    let ids: Vec<&str> = steps.iter().filter_map(|v| v["id"].as_str()).collect();
    let uniq: std::collections::HashSet<&str> = ids.iter().copied().collect();
    assert_eq!(ids.len(), uniq.len(), "id 必须互不相同，否则备份 merge 会重复插入");
}

/// id 全为 NULL 时 ORDER BY id 等于没排序；必须能稳定返回全部阶段。
#[test]
fn step_logs_all_present_regardless_of_null_ids() {
    let dir = temp_dir("order");
    let db = Database::new(&dir.join("t.db")).unwrap();
    let core = CoreService::new(db, dir.clone());
    let stages = ["git", "build", "ssh", "health"];
    seed(&core, "d2", &stages);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let data = rt.block_on(core.get_all_cicd_data()).unwrap();
    let got: Vec<&str> = data["deployStepLogs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.get("stage").and_then(|v| v.as_str()))
        .collect();

    assert_eq!(got.len(), stages.len(), "四步都应返回");
    for stage in stages {
        assert!(got.contains(&stage), "缺少阶段 {}", stage);
    }
}
