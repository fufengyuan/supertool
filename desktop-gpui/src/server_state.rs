//! 服务器 CRUD 表单校验、搜索/分组过滤与生产库不变断言（纯逻辑，可单测）。

use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerForm {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u32,
    pub username: String,
    pub auth_type: String,
    pub password: String,
    pub ssh_key_path: String,
    pub group_id: String,
    pub tags: Vec<String>,
    pub description: String,
    pub requires_approval: bool,
}

impl ServerForm {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("服务器名称不能为空".into());
        }
        if self.host.trim().is_empty() {
            return Err("主机地址不能为空".into());
        }
        if self.port == 0 || self.port > 65535 {
            return Err("端口需为 1–65535 的整数".into());
        }
        if self.username.trim().is_empty() {
            return Err("用户名不能为空".into());
        }
        match self.auth_type.as_str() {
            "password" => {
                // 编辑时允许留空表示保留库中旧密码（id 非空）；新增必须有密码
                if self.id.is_empty() && self.password.is_empty() {
                    return Err("密码认证需要填写密码".into());
                }
            }
            "key" => {
                if self.ssh_key_path.trim().is_empty() {
                    return Err("密钥认证需要填写私钥路径".into());
                }
            }
            other => return Err(format!("未知认证方式: {}", other)),
        }
        Ok(())
    }

    /// 组装 core `CoreService::add_server`/`update_server` 接受的 JSON。
    /// 凭据明文只在此进出 core（由 core 负责加密），绝不写日志。
    pub fn to_params(&self) -> Value {
        let tags: Vec<String> = self
            .tags
            .iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        let mut v = json!({
            "name": self.name.trim(),
            "host": self.host.trim(),
            "port": self.port as i64,
            "username": self.username.trim(),
            "authType": self.auth_type,
            "description": self.description.trim(),
            "tags": tags,
            "requiresApproval": self.requires_approval,
            "updatedAt": chrono::Utc::now().to_rfc3339(),
            "createdAt": chrono::Utc::now().to_rfc3339(),
        });
        if !self.id.is_empty() {
            v["id"] = json!(self.id);
        }
        if self.auth_type == "password" {
            // None/省略 = 保留库中旧密码（编辑时不重输密码）；Some("") 会清空密码
            if !self.password.is_empty() {
                v["password"] = json!(self.password);
            }
            v["sshKeyPath"] = Value::Null;
        } else {
            v["password"] = json!("");
            v["sshKeyPath"] = json!(self.ssh_key_path.trim());
        }
        if self.group_id.trim().is_empty() {
            v["groupId"] = Value::Null;
        } else {
            v["groupId"] = json!(self.group_id.trim());
        }
        v
    }
}

/// 逗号分隔标签输入 → 值数组（去空白/空项）。
pub fn parse_tags_input(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn parse_tags_value(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect(),
        Some(Value::String(s)) => parse_tags_input(s),
        _ => Vec::new(),
    }
}

/// `#rrggbb` / `rrggbb` → u32 色值，坏数据回退原版默认分组色 `#6c63ff`。
pub fn parse_hex_color(color: &str) -> u32 {
    let hex = color.trim().trim_start_matches('#');
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        u32::from_str_radix(hex, 16).unwrap_or(0x6c63ff)
    } else {
        0x6c63ff
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerRow {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    pub group_id: String,
    pub description: String,
    pub tags: Vec<String>,
    pub ssh_key_path: String,
    pub has_password: bool,
    pub requires_approval: bool,
}

pub fn parse_servers(value: &Value) -> Result<Vec<ServerRow>, String> {
    let arr = value.as_array().ok_or("get_all_servers 返回值不是数组")?;
    Ok(arr
        .iter()
        .map(|v| ServerRow {
            id: v.get("id").and_then(Value::as_str).unwrap_or_default().into(),
            name: v.get("name").and_then(Value::as_str).unwrap_or_default().into(),
            host: v.get("host").and_then(Value::as_str).unwrap_or_default().into(),
            port: v.get("port").and_then(Value::as_i64).unwrap_or(22),
            username: v.get("username").and_then(Value::as_str).unwrap_or_default().into(),
            group_id: v.get("groupId").and_then(Value::as_str).unwrap_or_default().into(),
            description: v.get("description").and_then(Value::as_str).unwrap_or_default().into(),
            tags: parse_tags_value(v.get("tags")),
            ssh_key_path: v.get("sshKeyPath").and_then(Value::as_str).unwrap_or_default().into(),
            has_password: v.get("hasPassword").and_then(Value::as_bool).unwrap_or(false),
            requires_approval: v.get("requiresApproval").and_then(Value::as_bool).unwrap_or(false),
        })
        .collect())
}

#[allow(dead_code)]
pub fn filter_servers(rows: &[ServerRow], query: &str, group_id: &str) -> Vec<ServerRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|s| {
            if group_id.is_empty() { true }
            else if group_id == UNGROUPED_KEY { s.group_id.is_empty() }
            else { s.group_id == group_id }
        })
        .filter(|s| {
            q.is_empty()
                || s.name.to_lowercase().contains(&q)
                || s.host.to_lowercase().contains(&q)
                || s.username.to_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

fn matches_query(s: &ServerRow, q: &str) -> bool {
    q.is_empty()
        || s.name.to_lowercase().contains(q)
        || s.host.to_lowercase().contains(q)
        || s.username.to_lowercase().contains(q)
}

/// 生产库文件指纹（字节长度 + mtime），用于安全测试断言「测试绝未触碰生产库」。
#[allow(dead_code)]
pub fn file_fingerprint(path: &std::path::Path) -> Option<(u64, String)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos()
        .to_string();
    Some((meta.len(), mtime))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> ServerForm {
        ServerForm {
            id: String::new(),
            name: "local-dev".into(),
            host: "127.0.0.1".into(),
            port: 22222,
            username: "fufy".into(),
            auth_type: "key".into(),
            password: String::new(),
            ssh_key_path: "/tmp/gpui-m2-client_key".into(),
            group_id: "g1".into(),
            tags: vec!["生产".into(), "Web".into()],
            description: "demo".into(),
            requires_approval: false,
        }
    }

    #[test]
    fn form_validation_and_params() {
        let mut f = form();
        assert!(f.validate().is_ok());
        f.name.clear();
        assert!(f.validate().unwrap_err().contains("名称"));
        f = form();
        f.auth_type = "password".into();
        assert!(f.validate().unwrap_err().contains("密码"));
        f.password = "secret".into();
        assert!(f.validate().is_ok());
        let p = f.to_params();
        assert_eq!(p["host"], "127.0.0.1");
        assert_eq!(p["port"], 22222);
        assert_eq!(p["authType"], "password");
        assert_eq!(p["password"], "secret");
        assert_eq!(p["groupId"], "g1");
        assert_eq!(p["tags"], json!(["生产", "Web"]));
        assert_eq!(p["requiresApproval"], false);
        assert!(p.get("sshKeyPath").unwrap().is_null());
        f.port = 70000;
        assert!(f.validate().unwrap_err().contains("端口"));
    }

    #[test]
    fn form_params_null_group_and_approval_true() {
        let mut f = form();
        f.group_id.clear();
        f.requires_approval = true;
        let p = f.to_params();
        assert!(p["groupId"].is_null());
        assert_eq!(p["requiresApproval"], true);
        assert_eq!(p["tags"], json!(["生产", "Web"]));
        assert_eq!(parse_tags_input(" 生产, , Web , API "), vec!["生产", "Web", "API"]);
    }

    #[test]
    fn parse_servers_reads_tags_key_and_approval() {
        let rows = parse_servers(&json!([
            {
                "id": "s1", "name": "demo", "host": "192.0.2.1", "port": 2222, "username": "root",
                "groupId": "g1", "description": "d", "tags": ["生产", "Web"],
                "sshKeyPath": "/tmp/k", "hasPassword": true, "requiresApproval": true
            }
        ]))
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tags, vec!["生产", "Web"]);
        assert_eq!(rows[0].ssh_key_path, "/tmp/k");
        assert!(rows[0].has_password);
        assert!(rows[0].requires_approval);
        assert_eq!(parse_hex_color("#5fc8f5"), 0x5fc8f5);
        assert_eq!(parse_hex_color("bad"), 0x6c63ff);
    }

    #[test]
    fn search_and_group_filter() {
        let rows = vec![
            ServerRow { id:"1".into(), name:"prod-db".into(), host:"203.0.113.1".into(), port:22, username:"root".into(), group_id:"ops".into(), ..Default::default() },
            ServerRow { id:"2".into(), name:"dev-app".into(), host:"192.0.2.8".into(), port:2222, username:"fufy".into(), group_id:"dev".into(), ..Default::default() },
        ];
        assert_eq!(filter_servers(&rows, "PROD", "").len(), 1);
        assert_eq!(filter_servers(&rows, "192.0.2", "").len(), 1);
        assert_eq!(filter_servers(&rows, "", "dev")[0].name, "dev-app");
        assert_eq!(filter_servers(&rows, "root", "dev").len(), 0);
    }

    #[test]
    fn production_db_fingerprint_is_readable_without_modifying() {
        let dir = std::env::temp_dir().join(format!("lite-fp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("prod.db");
        std::fs::write(&p, b"untouched").unwrap();
        let before = file_fingerprint(&p);
        // 仅读取指纹，不写文件
        let after = file_fingerprint(&p);
        assert_eq!(before, after);
        assert_eq!(before.unwrap().0, 9);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub const UNGROUPED_KEY: &str = "__ungrouped__";

/// 聚合分组 chips：返回 (过滤键, 显示名, 服务器数)，含「全部」「未分组」与 server_groups 及行内 groupId 并集。
#[allow(dead_code)]
pub fn build_group_chips(rows: &[ServerRow], groups: &[(String, String)]) -> Vec<(String, String, usize)> {
    let mut out = vec![(String::new(), format!("全部 ({})", rows.len()), rows.len())];
    let ungrouped = rows.iter().filter(|r| r.group_id.is_empty()).count();
    out.push((UNGROUPED_KEY.into(), format!("未分组 ({})", ungrouped), ungrouped));

    let mut entries: Vec<(String, String)> = Vec::new(); // (group_id, display_name)
    for (id, name) in groups {
        if !entries.iter().any(|(k, _)| k == id) {
            entries.push((id.clone(), name.clone()));
        }
    }
    for r in rows {
        if r.group_id.is_empty() { continue; }
        let resolved = groups.iter().find(|(id, _)| id == &r.group_id).map(|(_, n)| n.clone())
            .unwrap_or_else(|| r.group_id.clone());
        if let Some((_, name)) = entries.iter_mut().find(|(k, _)| k == &r.group_id) {
            *name = resolved;
        } else {
            entries.push((r.group_id.clone(), resolved));
        }
    }
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    for (key, name) in entries {
        let count = rows.iter().filter(|r| r.group_id == key).count();
        out.push((key, format!("{} ({})", name, count), count));
    }
    out
}

/// 分组树行：来自 core `server_groups` 表（含 parentId，不改生产表结构）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerGroupRow {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub description: String,
    pub color: String,
}

pub fn parse_server_groups(value: &Value) -> Vec<ServerGroupRow> {
    value
        .get("data")
        .or_else(|| Some(value))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    let name = v.get("name").and_then(Value::as_str)?.to_string();
                    let id = v.get("id").and_then(Value::as_str).unwrap_or(&name).to_string();
                    let parent_id = v.get("parentId").and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let color = v
                        .get("color")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("#6c63ff")
                        .to_string();
                    Some(ServerGroupRow {
                        id,
                        name,
                        parent_id,
                        description: v.get("description").and_then(Value::as_str).unwrap_or_default().into(),
                        color,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 深度优先展开为 `(分组, 缩进层级)`，按名称排序并带环检测，避免坏数据造成死循环。
pub fn build_group_tree(groups: &[ServerGroupRow]) -> Vec<(ServerGroupRow, usize)> {
    fn walk(
        groups: &[ServerGroupRow],
        parent: Option<&str>,
        depth: usize,
        visited: &mut HashSet<String>,
        out: &mut Vec<(ServerGroupRow, usize)>,
    ) {
        let mut children: Vec<&ServerGroupRow> = groups
            .iter()
            .filter(|g| {
                if depth == 0 {
                    g.parent_id.is_none()
                        || g.parent_id.as_deref().is_none_or(|p| !groups.iter().any(|x| x.id == p))
                } else {
                    g.parent_id.as_deref() == parent
                }
            })
            .collect();
        children.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        for g in children {
            if !visited.insert(g.id.clone()) {
                continue;
            }
            out.push((g.clone(), depth));
            walk(groups, Some(&g.id), depth + 1, visited, out);
        }
    }
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    walk(groups, None, 0, &mut visited, &mut out);
    // 环中节点仍要可见，附在根层避免丢失
    for g in groups {
        if !visited.contains(&g.id) {
            out.push((g.clone(), 0));
        }
    }
    out
}

fn is_root_group(g: &ServerGroupRow, groups: &[ServerGroupRow]) -> bool {
    g.parent_id
        .as_deref()
        .is_none_or(|p| p.is_empty() || !groups.iter().any(|x| x.id == p))
}

/// 指定分组及其所有后代分组的 id 集合（用于父分组筛选涵盖子分组服务器）。
pub fn descendant_group_ids(groups: &[ServerGroupRow], root_id: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    set.insert(root_id.to_string());
    loop {
        let before = set.len();
        for g in groups {
            if let Some(p) = &g.parent_id
                && set.contains(p)
            {
                set.insert(g.id.clone());
            }
        }
        if set.len() == before {
            break;
        }
    }
    set
}

#[allow(dead_code)]
pub fn filter_servers_in_group_tree(rows: &[ServerRow], groups: &[ServerGroupRow], root_id: &str) -> Vec<ServerRow> {
    let ids = descendant_group_ids(groups, root_id);
    rows.iter().filter(|r| ids.contains(&r.group_id)).cloned().collect()
}

/// 设置父分组前校验：禁止自挂与环形层级。
pub fn validate_group_parent(groups: &[ServerGroupRow], group_id: &str, new_parent: Option<&str>) -> Result<(), String> {
    let Some(parent) = new_parent.filter(|p| !p.is_empty()) else { return Ok(()) };
    if parent == group_id {
        return Err("分组不能设为自己的上级".into());
    }
    if descendant_group_ids(groups, group_id).contains(parent) {
        return Err("不能将分组挂到自己的子分组下（会形成环）".into());
    }
    Ok(())
}

/// 树形分组 chips：层级缩进 + 包含子分组的服务器总数。
#[allow(dead_code)]
pub fn build_group_tree_chips(rows: &[ServerRow], groups: &[ServerGroupRow]) -> Vec<(String, String, usize)> {
    let mut out = vec![(String::new(), format!("全部 ({})", rows.len()), rows.len())];
    let ungrouped = rows.iter().filter(|r| r.group_id.is_empty()).count();
    out.push((UNGROUPED_KEY.into(), format!("未分组 ({})", ungrouped), ungrouped));
    for (g, depth) in build_group_tree(groups) {
        let ids = descendant_group_ids(groups, &g.id);
        let count = rows.iter().filter(|r| ids.contains(&r.group_id)).count();
        let indent = "　".repeat(depth);
        let prefix = if depth > 0 { "└ " } else { "" };
        out.push((g.id, format!("{}{}{} ({})", indent, prefix, g.name, count), count));
    }
    out
}

/// 工具栏顶层环境（根分组）筛选项：色点 + 名称 + 含子分组服务器总数（不受搜索影响）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootGroupFilter {
    pub id: String,
    pub name: String,
    pub color: String,
    pub count: usize,
}

pub fn root_group_filters(rows: &[ServerRow], groups: &[ServerGroupRow]) -> Vec<RootGroupFilter> {
    groups
        .iter()
        .filter(|g| is_root_group(g, groups))
        .map(|g| {
            let ids = descendant_group_ids(groups, &g.id);
            let count = rows.iter().filter(|r| ids.contains(&r.group_id)).count();
            RootGroupFilter {
                id: g.id.clone(),
                name: g.name.clone(),
                color: if g.color.trim().is_empty() { "#6b7280".into() } else { g.color.clone() },
                count,
            }
        })
        .collect()
}

fn group_descendants_ordered(groups: &[ServerGroupRow], root_id: &str) -> Vec<ServerGroupRow> {
    fn walk(groups: &[ServerGroupRow], parent: &str, seen: &mut HashSet<String>, out: &mut Vec<ServerGroupRow>) {
        for g in groups {
            if g.parent_id.as_deref() == Some(parent) && seen.insert(g.id.clone()) {
                out.push(g.clone());
                walk(groups, &g.id, seen, out);
            }
        }
    }
    let mut seen = HashSet::new();
    seen.insert(root_id.to_string());
    let mut out = Vec::new();
    walk(groups, root_id, &mut seen, &mut out);
    out
}

/// 一级分段：环境（根分组）→ 业务分组小标题，卡片平铺；未分组/失效分组兜底。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSection {
    pub key: String,
    pub name: String,
    pub color: String,
    pub env_name: String,
    pub servers: Vec<ServerRow>,
}

pub fn build_server_sections(
    rows: &[ServerRow],
    groups: &[ServerGroupRow],
    env_filter: &str,
    query: &str,
) -> Vec<ServerSection> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    let mut assigned: HashSet<String> = HashSet::new();
    let roots: Vec<&ServerGroupRow> = groups
        .iter()
        .filter(|g| is_root_group(g, groups))
        .filter(|g| env_filter.is_empty() || g.id == env_filter)
        .collect();
    for root in roots {
        let own: Vec<ServerRow> = rows
            .iter()
            .filter(|s| s.group_id == root.id && matches_query(s, &q))
            .cloned()
            .collect();
        let root_color = if root.color.trim().is_empty() { "#6b7280".to_string() } else { root.color.clone() };
        if !own.is_empty() {
            out.push(ServerSection {
                key: format!("g-{}", root.id),
                name: root.name.clone(),
                color: root_color.clone(),
                env_name: root.name.clone(),
                servers: own,
            });
        }
        for g in group_descendants_ordered(groups, &root.id) {
            let list: Vec<ServerRow> = rows
                .iter()
                .filter(|s| s.group_id == g.id && matches_query(s, &q))
                .cloned()
                .collect();
            if !list.is_empty() {
                let color = if g.color.trim().is_empty() { root_color.clone() } else { g.color.clone() };
                out.push(ServerSection {
                    key: format!("g-{}", g.id),
                    name: g.name.clone(),
                    color,
                    env_name: root.name.clone(),
                    servers: list,
                });
            }
            assigned.insert(g.id.clone());
        }
        assigned.insert(root.id.clone());
    }
    if env_filter.is_empty() {
        let known: HashSet<&str> = groups.iter().map(|g| g.id.as_str()).collect();
        let loose: Vec<ServerRow> = rows
            .iter()
            .filter(|s| {
                matches_query(s, &q)
                    && (s.group_id.is_empty()
                        || !known.contains(s.group_id.as_str())
                        || !assigned.contains(&s.group_id))
            })
            .cloned()
            .collect();
        if !loose.is_empty() {
            out.push(ServerSection {
                key: "g-none".into(),
                name: "未分组".into(),
                color: "#94a3b8".into(),
                env_name: String::new(),
                servers: loose,
            });
        }
    }
    out
}

/// 列表视图「分组」列：完整路径 `生产环境 › 卡券集群`。
pub fn group_path(groups: &[ServerGroupRow], group_id: &str) -> String {
    if group_id.is_empty() {
        return "未分组".into();
    }
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut cur = groups.iter().find(|g| g.id == group_id);
    while let Some(g) = cur {
        if !seen.insert(g.id.clone()) {
            break;
        }
        chain.insert(0, g.name.clone());
        cur = g.parent_id.as_deref().and_then(|pid| groups.iter().find(|x| x.id == pid));
    }
    if chain.is_empty() { "未分组".into() } else { chain.join(" › ") }
}

/// 列表行状态文案（对齐原版 statusText）。
pub fn status_text(status: Option<&str>) -> &'static str {
    match status {
        Some("online") => "已连接",
        Some("connecting") => "连接中",
        Some("heartbeat_failed") => "心跳失败",
        _ => "未连接",
    }
}

pub fn status_color_hex(status: Option<&str>) -> u32 {
    match status {
        Some("online") => 0x10b981,
        Some("connecting") => 0xf59e0b,
        Some("heartbeat_failed") => 0xf87171,
        _ => 0x8b99ad,
    }
}

/// 卡片徽标文案（对齐原版 statusLabel）。
pub fn card_status_label(status: Option<&str>) -> &'static str {
    match status {
        Some("online") => "已连接",
        Some("connecting") => "连接中...",
        Some("heartbeat_failed") => "已断开",
        _ => "未连接",
    }
}

pub fn online_count(servers: &[ServerRow], statuses: &HashMap<String, String>) -> usize {
    servers
        .iter()
        .filter(|s| statuses.get(&s.id).map(|v| v == "online").unwrap_or(false))
        .count()
}

#[cfg(test)]
mod tree_tests {
    use super::*;
    use serde_json::json;

    fn sample_groups() -> Vec<ServerGroupRow> {
        vec![
            ServerGroupRow { id: "prod".into(), name: "生产".into(), ..Default::default() },
            ServerGroupRow { id: "east".into(), name: "华东".into(), parent_id: Some("prod".into()), ..Default::default() },
            ServerGroupRow { id: "pay".into(), name: "支付".into(), parent_id: Some("east".into()), ..Default::default() },
            ServerGroupRow { id: "test".into(), name: "测试".into(), ..Default::default() },
        ]
    }

    #[test]
    fn parse_tree_and_descendant_filter() {
        let groups = parse_server_groups(&json!({"data":[
            {"id":"prod","name":"生产","parentId":null,"color":"#5fc8f5","description":"prod"},
            {"id":"east","name":"华东","parentId":"prod"},
            {"id":"pay","name":"支付","parentId":"east"}
        ]}));
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].color, "#5fc8f5");
        assert_eq!(groups[0].description, "prod");
        assert_eq!(groups[1].parent_id.as_deref(), Some("prod"));
        let tree = build_group_tree(&sample_groups());
        let depths: Vec<(&str, usize)> = tree.iter().map(|(g, d)| (g.id.as_str(), *d)).collect();
        assert_eq!(depths, vec![("test", 0), ("prod", 0), ("east", 1), ("pay", 2)]);
        let descendants = descendant_group_ids(&sample_groups(), "prod");
        assert_eq!(descendants.len(), 3);
        assert!(descendants.contains("pay"));
        let rows = vec![
            ServerRow { id: "1".into(), name: "a".into(), host: "h".into(), port: 22, username: "u".into(), group_id: "pay".into(), ..Default::default() },
            ServerRow { id: "2".into(), name: "b".into(), host: "h".into(), port: 22, username: "u".into(), group_id: "test".into(), ..Default::default() },
        ];
        assert_eq!(filter_servers_in_group_tree(&rows, &sample_groups(), "prod").len(), 1);
        let chips = build_group_tree_chips(&rows, &sample_groups());
        assert_eq!(chips[0].1, "全部 (2)");
        assert!(chips.iter().any(|(k, label, cnt)| k == "prod" && label.contains("生产 (1)") && *cnt == 1));
        assert!(chips.iter().any(|(k, label, _)| k == "pay" && label.contains("└ 支付")));
    }

    #[test]
    fn parent_cycle_is_rejected_and_cyclic_data_terminates() {
        let gs = sample_groups();
        assert!(validate_group_parent(&gs, "prod", Some("prod")).is_err());
        assert!(validate_group_parent(&gs, "prod", Some("pay")).is_err());
        assert!(validate_group_parent(&gs, "test", Some("prod")).is_ok());
        assert!(validate_group_parent(&gs, "test", None).is_ok());
        let cyclic = vec![
            ServerGroupRow { id: "a".into(), name: "A".into(), parent_id: Some("b".into()), ..Default::default() },
            ServerGroupRow { id: "b".into(), name: "B".into(), parent_id: Some("a".into()), ..Default::default() },
        ];
        assert_eq!(build_group_tree(&cyclic).len(), 2, "环数据不无限递归");
        assert_eq!(descendant_group_ids(&cyclic, "a").len(), 2);
    }

    #[test]
    fn sections_filters_and_group_path() {
        let groups = sample_groups();
        let rows = vec![
            ServerRow { id: "1".into(), name: "支付网关".into(), host: "10.0.0.1".into(), port: 22, username: "root".into(), group_id: "pay".into(), ..Default::default() },
            ServerRow { id: "2".into(), name: "测试机".into(), host: "10.0.0.2".into(), port: 22, username: "dev".into(), group_id: "test".into(), ..Default::default() },
            ServerRow { id: "3".into(), name: "散机".into(), host: "10.0.0.3".into(), port: 22, username: "ops".into(), group_id: "".into(), ..Default::default() },
        ];
        let filters = root_group_filters(&rows, &groups);
        assert_eq!(filters.len(), 2);
        assert!(filters.iter().any(|f| f.id == "prod" && f.count == 1));
        assert!(filters.iter().any(|f| f.id == "test" && f.count == 1));

        let all = build_server_sections(&rows, &groups, "", "");
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["支付", "测试", "未分组"]);
        assert_eq!(all[0].env_name, "生产");
        assert_eq!(all[1].env_name, "测试");
        assert!(all[2].env_name.is_empty());

        let prod = build_server_sections(&rows, &groups, "prod", "");
        assert_eq!(prod.len(), 1);
        assert_eq!(prod[0].name, "支付");
        let searched = build_server_sections(&rows, &groups, "", "测试");
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].servers[0].name, "测试机");

        assert_eq!(group_path(&groups, "pay"), "生产 › 华东 › 支付");
        assert_eq!(group_path(&groups, ""), "未分组");
        let mut statuses = HashMap::new();
        statuses.insert("1".into(), "online".into());
        assert_eq!(online_count(&rows, &statuses), 1);
        assert_eq!(status_text(Some("online")), "已连接");
        assert_eq!(card_status_label(Some("heartbeat_failed")), "已断开");
        assert_eq!(status_color_hex(Some("connecting")), 0xf59e0b);
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    #[test]
    fn group_chips_merge_table_and_rows_and_ungrouped() {
        let rows = vec![
            ServerRow { id: "1".into(), name: "a".into(), host: "h".into(), port: 22, username: "u".into(), group_id: "g1".into(), ..Default::default() },
            ServerRow { id: "2".into(), name: "b".into(), host: "h".into(), port: 22, username: "u".into(), group_id: "raw-name".into(), ..Default::default() },
            ServerRow { id: "3".into(), name: "c".into(), host: "h".into(), port: 22, username: "u".into(), group_id: "".into(), ..Default::default() },
        ];
        let groups = vec![("g1".into(), "生产环境".into()), ("g2".into(), "测试环境".into())];
        let chips = build_group_chips(&rows, &groups);
        assert_eq!(chips[0].1, "全部 (3)");
        assert_eq!(chips[1].1, "未分组 (1)");
        assert!(chips.iter().any(|(_, l, _)| l == "生产环境 (1)"));
        assert!(chips.iter().any(|(_, l, _)| l == "raw-name (1)"));
        assert!(chips.iter().any(|(_, l, _)| l == "测试环境 (0)"));
        assert_eq!(filter_servers(&rows, "", UNGROUPED_KEY).len(), 1);
        assert_eq!(filter_servers(&rows, "", "g1")[0].id, "1");
    }
}
