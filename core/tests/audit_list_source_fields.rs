//! `list_audit` 必须返回 `sourceIp` / `sourceKind` —— 否则前端的「来源」筛选彻底失效。
//!
//! ## 背景（2026-10-16 浏览器实测）
//!
//! 审计页的「来源」下拉（本机 / 局域网 / 公网隧道）切到任何一个值都显示 **0 条**，
//! 而库里 56 条**全是** `source_kind='local'` —— 说明筛选没生效而不是没数据。
//!
//! 查 `AuditView.vue`：它用 `e.sourceKind` 做本地过滤、渲染来源徽标、
//! 以及 tunnel 时显示来源 IP。而后端 `audit_list` 实际返回的字段只有 9 个：
//!
//!     id / actorType / actorName / command / argsJson / target / result /
//!     durationMs / createdAt
//!
//! —— **既没有 sourceKind 也没有 sourceIp**，前端读到的恒是 `undefined`。
//!
//! ## 根因：复用的函数只服务了一半调用方
//!
//! `list_audit` 的 SELECT 原本写的是「只取 9 列」，结构体里那两个字段填空串，
//! 注释写着「原 list_audit 不查这两列（**CLI 不需要**），填默认值保持结构完整」。
//! 但**同一个函数也被 Web 的 `audit_list` 复用**，而 Web **需要**这两列。
//!
//! 更隐蔽的是：结构体填了默认值、`json!` 里却**根本没输出**这两个键 ——
//! 所以即使把「填空串」改成「真读」，不补 `json!` 也仍然没有。
//! 本测试同时锁住这两处。
//!
//! 同文件另有一个 `list_audit_with_source`（113 行）是**正确**的：
//! 它的 SELECT 含这两列、`json!` 也输出了。两个函数并存正是问题来源。

use std::path::PathBuf;

fn fresh_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("audit_src_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 建一个真实库（走应用自己的 `Database::new`，不另写 CREATE），
/// 写入两条**来源不同**的审计记录，返回 service。
fn svc_with_two_sources(tag: &str) -> (supertool_core::logic::CoreService, PathBuf) {
    let d = fresh_dir(tag);
    let db = supertool_core::db::Database::new(&d.join("t.db")).unwrap();
    let svc = supertool_core::logic::CoreService::new(db, d.clone());
    svc.record_audit_with_source(
        "web_user",
        "admin",
        "cli_like_cmd",
        "{}",
        "",
        "success",
        3,
        "127.0.0.1",
        "local",
    )
    .unwrap();
    svc.record_audit_with_source(
        "web_user",
        "admin",
        "tunnel_cmd",
        "{}",
        "",
        "success",
        5,
        "203.0.113.9",
        "tunnel",
    )
    .unwrap();
    (svc, d)
}

/// ★ 核心：返回的条目必须带 `sourceKind` / `sourceIp`
#[test]
fn list_audit_exposes_source_fields() {
    let (svc, _d) = svc_with_two_sources("fields");
    let entries = svc.list_audit(None, None, None, 50, 0).unwrap();
    let arr = entries.as_array().expect("应返回数组");
    assert_eq!(arr.len(), 2, "应能读到两条{entries}");

    for e in arr {
        assert!(
            e.get("sourceKind").is_some(),
            "`list_audit` 必须输出 `sourceKind` —— 否则前端「来源」筛选恒筛空、\
             来源徽标永不显示（实测：56 条全是 local，切「本机」却显示 0 条）。\n条目：{e}"
        );
        assert!(
            e.get("sourceIp").is_some(),
            "`list_audit` 必须输出 `sourceIp`（tunnel 场景要展示真实客户端 IP）。\n条目：{e}"
        );
    }
}

/// 值也要**正确**（不能只补字段名、却仍填空串）
#[test]
fn list_audit_source_values_are_real() {
    let (svc, _d) = svc_with_two_sources("values");
    let entries = svc.list_audit(None, None, None, 50, 0).unwrap();
    let arr = entries.as_array().unwrap();

    // 按 command 定位，避免依赖顺序
    let by_cmd = |cmd: &str| -> serde_json::Value {
        arr.iter()
            .find(|e| e["command"] == serde_json::json!(cmd))
            .unwrap_or_else(|| panic!("找不到 {cmd}：{entries}"))
            .clone()
    };

    let local = by_cmd("cli_like_cmd");
    assert_eq!(
        local["sourceKind"],
        serde_json::json!("local"),
        "local 记录的 sourceKind 必须是真值，不能是空串"
    );
    assert_eq!(local["sourceIp"], serde_json::json!("127.0.0.1"));

    let tunnel = by_cmd("tunnel_cmd");
    assert_eq!(tunnel["sourceKind"], serde_json::json!("tunnel"));
    assert_eq!(
        tunnel["sourceIp"],
        serde_json::json!("203.0.113.9"),
        "tunnel 记录应带真实客户端 IP（非 127.0.0.1）"
    );
}

/// 反向：既有字段不能被这次修复弄丢
#[test]
fn list_audit_keeps_existing_fields() {
    let (svc, _d) = svc_with_two_sources("keep");
    let entries = svc.list_audit(None, None, None, 50, 0).unwrap();
    let first = &entries.as_array().unwrap()[0];
    for key in [
        "id",
        "actorType",
        "actorName",
        "command",
        "argsJson",
        "target",
        "result",
        "durationMs",
        "createdAt",
    ] {
        assert!(
            first.get(key).is_some(),
            "补 source 字段时不得丢掉既有字段 `{key}`：{first}"
        );
    }
}
