//! `add_project` 必须接受**最小载荷**（只给 name），其余字段自行兜底。
//!
//! ## 背景（2026-10-15，CLI 端到端烟测发现）
//!
//! `CoreService::add_project` 走 `serde_json::from_value::<Project>(params)`
//! —— **强类型反序列化**，缺任何非 Option 字段直接报错。
//!
//! `Project` 的必填字段：id / name / description / color /
//! createdAt / updatedAt / archived（其余是 Option）。
//!
//! CLI 原先只发 `{name, description, active}`：
//!
//!     $ stool project add "X"  →  ✗ missing field `color`
//!
//! **`project add` 完全不可用。** GUI 每次构造完整对象，
//! 所以这条路径长期没暴露。
//!
//! 按 CLAUDE.md 第 4 条（主键/必填字段不要依赖调用方填写），
//! 已在 core 侧对全部必填字段兜底 —— 本文件锁住"最小载荷可用"。

use serde_json::json;
use supertool_core::db::Database;
use supertool_core::logic::CoreService;

fn svc(name: &str) -> CoreService {
    let d = std::env::temp_dir().join(format!("projmin_{}_{}", name, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let db = Database::new(&d.join("t.db")).unwrap();
    CoreService::new(db, d)
}

#[tokio::test]
async fn minimal_payload_is_accepted() {
    let s = svc("minimal");
    // 只给 name —— 这正是 `stool project add "X"` 发的内容
    let r = s.add_project(json!({"name": "最小项目"})).await;
    assert!(
        r.is_ok(),
        "只传 name 必须能建项目（core 应自行兜底必填字段）。\
         原实现会报 `missing field 'color'`，导致 CLI 的 project add 完全不可用。\
         实际：{r:?}"
    );
}

#[tokio::test]
async fn created_project_has_all_required_fields() {
    let s = svc("fields");
    s.add_project(json!({"name": "字段检查"})).await.unwrap();
    let all = s.get_all_projects(false).await.unwrap();
    let arr = all.as_array().unwrap();
    let row = arr
        .iter()
        .find(|r| r["name"] == json!("字段检查"))
        .expect("刚建的项目应在列表里");

    // 必填字段一个都不能少、也不能是 null
    for f in ["id", "name", "description", "color", "createdAt", "updatedAt", "archived"] {
        assert!(
            row.get(f).map(|v| !v.is_null()).unwrap_or(false),
            "`{f}` 必须是具体值（不能缺失/为 null）。实际：{row}"
        );
    }
    // id 必须非空且带前缀
    let id = row["id"].as_str().unwrap();
    assert!(!id.is_empty(), "id 不能是空串");
    assert!(id.starts_with("proj_"), "id 应由 core 兜底为 proj_*，实际 {id:?}");
}

#[tokio::test]
async fn caller_supplied_values_are_respected() {
    let s = svc("respect");
    s.add_project(json!({
        "name": "指定字段", "description": "描述", "color": "#ff0000"
    }))
    .await
    .unwrap();
    let all = s.get_all_projects(false).await.unwrap();
    let row = all
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == json!("指定字段"))
        .unwrap();
    assert_eq!(row["description"], json!("描述"), "调用方给的描述不能被默认值覆盖");
    assert_eq!(row["color"], json!("#ff0000"), "调用方给的颜色不能被默认值覆盖");
}

/// 回归保护：GUI 走的是**完整载荷**，必须仍然工作。
#[tokio::test]
async fn full_payload_still_works() {
    let s = svc("full");
    s.add_project(json!({
        "id": "proj_fixed_for_test",
        "name": "完整项目",
        "description": "d",
        "color": "#00ff00",
        "createdAt": "2026-10-15T00:00:00Z",
        "updatedAt": "2026-10-15T00:00:00Z",
        "archived": false,
        "category": "工作"
    }))
    .await
    .unwrap();
    let all = s.get_all_projects(false).await.unwrap();
    let row = all
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!("proj_fixed_for_test"))
        .expect("调用方给的 id 应被尊重（不是被兜底覆盖）");
    assert_eq!(row["category"], json!("工作"));
}
