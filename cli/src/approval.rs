//! 审批资源（`requiresApproval = true`）的 CLI/MCP 可见性与操作门禁 —— 单一收口点。
//!
//! 规则（2026-11-10 按用户要求明确）：
//!   1. **服务器 / 数据库连接 / CICD 配置**开启「需审批/执行审核」后，
//!      不出现在 CLI/MCP 的任何列表里（`server list` / `db list` / `cicd list` /
//!      MCP 的 `*_list` 与 `stool://` 资源）；
//!   2. 直接用 id（或名称）操作它们 → `[E3]`（`EXIT_UNAUTHORIZED`），提示改用 GUI；
//!   3. **日志查询不受影响**：`stool log` / MCP `log_*` 走日志预设，与上面三类无关
//!      （用户明确要求「要确保日志查询能用」）。
//!
//! 为什么放在 CLI 层而不是 core：GUI 需要看到并操作这些资源。core 一律返回全量，
//! 由「面向 AI/脚本的入口」统一收口，避免把 GUI 一起挡掉（也避免每个命令各写一遍门禁）。
//!
//! 注意：日志模块**不得**调用本模块的任何函数（有测试锁定，见文件末尾）。

use serde_json::Value;

use crate::output;

pub const KIND_SERVER: &str = "服务器";
pub const KIND_DB: &str = "数据库连接";
pub const KIND_CICD: &str = "CICD 配置";

/// JSON 形态资源是否开启审批（缺省/非布尔一律视为未开启）
pub fn requires_approval(v: &Value) -> bool {
    v.get("requiresApproval")
        .and_then(|b| b.as_bool())
        .unwrap_or(false)
}

/// 显示名：`name` 非空优先，否则回退（通常是 id）
pub fn display_name<'a>(v: &'a Value, fallback: &'a str) -> &'a str {
    v.get("name")
        .and_then(|n| n.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

/// 按 id 或名称查找资源（CLI 的部分命令接受名称）
pub fn find_by_id_or_name<'a>(items: &'a [Value], key: &str) -> Option<&'a Value> {
    items.iter().find(|v| {
        v.get("id").and_then(|x| x.as_str()) == Some(key)
            || v.get("name").and_then(|x| x.as_str()) == Some(key)
    })
}

/// 通用过滤：返回 (可见项, 隐藏数)，保持原有顺序
pub fn split_visible<T>(items: Vec<T>, is_hidden: impl Fn(&T) -> bool) -> (Vec<T>, usize) {
    let mut visible = Vec::with_capacity(items.len());
    let mut hidden = 0usize;
    for item in items {
        if is_hidden(&item) {
            hidden += 1;
        } else {
            visible.push(item);
        }
    }
    (visible, hidden)
}

/// 命中审批资源时的统一错误（exit 3，供 AI/脚本识别「需 GUI 操作」）
pub fn blocked(kind: &str, name: &str) -> anyhow::Error {
    output::fail(output::EXIT_UNAUTHORIZED, blocked_message(kind, name))
}

/// 同上，纯文本版本（MCP 的工具实现返回 `Result<_, String>`）
pub fn blocked_message(kind: &str, name: &str) -> String {
    format!(
        "{kind}「{name}」已开启审批，CLI/MCP 不提供该操作；请到 GUI 中执行。日志查询不受影响（可继续用 stool log）。"
    )
}

/// 列表隐藏提示：必须走 **stderr**，避免污染 stdout 里的 JSON（`-j` 契约）
pub fn hint_hidden(kind: &str, hidden: usize) {
    if hidden > 0 {
        eprintln!("  ℹ 已隐藏 {hidden} 个开启审批的{kind}（仅 GUI 可操作）");
    }
}

/// 过滤 MCP `cicd_list` / `stool://cicd-configs` 的全量数据。
///
/// 只删配置本身不够：`deployModules` / `deployLogs` / `deployHistory` / `deployStepLogs`
/// 里仍带着 configId 或 deployLogId，AI 照样能拿到 id 去操作（而操作侧已被拒，等于白给）。
/// 返回 (过滤后的数据, 隐藏的配置数)。
pub fn filter_cicd_data(mut data: Value) -> (Value, usize) {
    let Some(obj) = data.as_object_mut() else {
        return (data, 0);
    };
    let hidden_config_ids: std::collections::HashSet<String> = obj
        .get("cicdConfigs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|c| requires_approval(c))
                .filter_map(|c| c.get("id").and_then(|v| v.as_str()))
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();
    if hidden_config_ids.is_empty() {
        return (data, 0);
    }
    let hidden = hidden_config_ids.len();

    // 先算出被隐藏配置名下的部署日志 id，再删各表 —— 顺序不能反
    let hidden_log_ids: std::collections::HashSet<String> = obj
        .get("deployLogs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|l| {
                    l.get("configId")
                        .and_then(|v| v.as_str())
                        .is_some_and(|id| hidden_config_ids.contains(id))
                })
                .filter_map(|l| l.get("id").and_then(|v| v.as_str()))
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();

    let belongs_to_hidden = |v: &Value| {
        v.get("configId")
            .and_then(|x| x.as_str())
            .is_some_and(|id| hidden_config_ids.contains(id))
    };
    let step_of_hidden = |v: &Value| {
        v.get("deployLogId")
            .and_then(|x| x.as_str())
            .is_some_and(|id| hidden_log_ids.contains(id))
    };

    if let Some(arr) = obj.get_mut("cicdConfigs").and_then(|v| v.as_array_mut()) {
        arr.retain(|c| !requires_approval(c));
    }
    for key in ["deployLogs", "deployHistory", "deployModules"] {
        if let Some(arr) = obj.get_mut(key).and_then(|v| v.as_array_mut()) {
            arr.retain(|x| !belongs_to_hidden(x));
        }
    }
    if let Some(arr) = obj.get_mut("deployStepLogs").and_then(|v| v.as_array_mut()) {
        arr.retain(|x| !step_of_hidden(x));
    }

    (data, hidden)
}

#[cfg(test)]
mod approval_visibility_tests {
    use super::*;
    use serde_json::json;

    fn server(id: &str, name: &str, gated: bool) -> Value {
        json!({ "id": id, "name": name, "requiresApproval": gated })
    }

    #[test]
    fn requires_approval_tolerates_missing_and_wrong_types() {
        assert!(requires_approval(&json!({ "requiresApproval": true })));
        assert!(!requires_approval(&json!({ "requiresApproval": false })));
        assert!(!requires_approval(&json!({})), "缺字段按未开启处理");
        assert!(!requires_approval(&json!({ "requiresApproval": "true" })), "类型不对不能当开启");
        assert!(!requires_approval(&json!(null)));
    }

    #[test]
    fn split_visible_keeps_order_and_counts_hidden() {
        let items = vec![server("a", "甲", false), server("b", "乙", true), server("c", "丙", false)];
        let (visible, hidden) = split_visible(items, |v| requires_approval(v));
        assert_eq!(hidden, 1);
        assert_eq!(
            visible.iter().map(|v| v["id"].as_str().unwrap()).collect::<Vec<_>>(),
            vec!["a", "c"],
            "隐藏审批项后必须保持原顺序（AI 按列表序号取资源）"
        );
    }

    #[test]
    fn find_by_id_or_name_matches_both() {
        let items = vec![server("s1", "生产库", true)];
        assert!(find_by_id_or_name(&items, "s1").is_some());
        assert!(find_by_id_or_name(&items, "生产库").is_some(), "CLI 部分命令接受名称");
        assert!(find_by_id_or_name(&items, "不存在").is_none());
    }

    #[test]
    fn blocked_message_points_to_gui_and_exit_code_is_3() {
        let msg = blocked_message(KIND_SERVER, "生产机");
        assert!(msg.contains("GUI"), "必须告诉调用方改去 GUI");
        assert!(msg.contains("日志查询不受影响"), "要明确日志仍可用，避免 AI 放弃排查");
        let err = blocked(KIND_DB, "订单库");
        assert_eq!(output::exit_code_for(&err), output::EXIT_UNAUTHORIZED);
    }

    #[test]
    fn cicd_data_filter_drops_config_and_its_children() {
        let data = json!({
            "cicdConfigs": [
                { "id": "c1", "name": "生产部署", "requiresApproval": true },
                { "id": "c2", "name": "测试部署", "requiresApproval": false },
            ],
            "deployModules": [
                { "id": "m1", "configId": "c1" },
                { "id": "m2", "configId": "c2" },
            ],
            "deployLogs": [
                { "id": "l1", "configId": "c1" },
                { "id": "l2", "configId": "c2" },
            ],
            "deployHistory": [
                { "id": "h1", "configId": "c1" },
                { "id": "h2", "configId": "c2" },
            ],
            "deployStepLogs": [
                { "id": "s1", "deployLogId": "l1" },
                { "id": "s2", "deployLogId": "l2" },
            ],
        });
        let (out, hidden) = filter_cicd_data(data);
        assert_eq!(hidden, 1);
        assert_eq!(out["cicdConfigs"].as_array().unwrap().len(), 1);
        assert_eq!(out["cicdConfigs"][0]["id"], "c2");
        for key in ["deployModules", "deployLogs", "deployHistory"] {
            let arr = out[key].as_array().unwrap();
            assert_eq!(arr.len(), 1, "{key} 里属于审批配置的条目必须一并隐藏");
            assert_eq!(arr[0]["configId"], "c2");
        }
        let steps = out["deployStepLogs"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["id"], "s2", "步骤日志按 deployLogId 归属过滤");
    }

    #[test]
    fn cicd_data_filter_is_noop_when_nothing_gated() {
        let data = json!({
            "cicdConfigs": [{ "id": "c1", "requiresApproval": false }],
            "deployLogs": [{ "id": "l1", "configId": "c1" }],
        });
        let (out, hidden) = filter_cicd_data(data);
        assert_eq!(hidden, 0);
        assert_eq!(out["cicdConfigs"].as_array().unwrap().len(), 1);
        assert_eq!(out["deployLogs"].as_array().unwrap().len(), 1);
    }

    /// 「日志查询必须能用」是用户明确要求 —— 用源码断言锁死，防止后人"顺手统一"。
    #[test]
    fn log_commands_are_not_gated() {
        let src = include_str!("commands/log.rs");
        assert!(
            !src.contains("approval::"),
            "日志命令不得接入审批门禁（用户明确要求日志查询保持可用）"
        );
        assert!(
            !src.contains("requiresApproval"),
            "日志命令不应读取审批标记"
        );
    }
}
