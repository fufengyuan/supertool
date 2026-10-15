//! 操作审计：记录 CLI / GUI / AI 的写操作（参数已脱敏），供追溯与合规。
//! 表结构见 core/src/db/mod.rs 的 `audit_logs`。

use crate::logic::CoreService;
use rusqlite::params;
use serde_json::{Value, json};

/// 审计记录条目（list_audit 返回结构）
#[derive(Debug, serde::Serialize)]
pub struct AuditEntry {
    pub id: i64,
    pub actor_type: String,
    pub actor_name: String,
    pub command: String,
    pub args_json: String,
    pub target: String,
    pub result: String,
    pub duration_ms: i64,
    pub created_at: String,
    /// 来源 IP（隧道场景为真实客户端 IP，非 127.0.0.1）。
    pub source_ip: String,
    /// 来源类别：`local` / `lan` / `tunnel` / `self`。
    pub source_kind: String,
}

impl CoreService {
    /// 写入一条审计记录。调用方负责参数脱敏（应经 log_sanitizer）。
    /// 审计失败静默返回 Err，不阻塞主流程（由调用方决定是否忽略）。
    pub fn record_audit(
        &self,
        actor_type: &str,
        actor_name: &str,
        command: &str,
        args_json: &str,
        target: &str,
        result: &str,
        duration_ms: i64,
    ) -> Result<(), String> {
        let created_at = chrono::Local::now()
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        self.with_db(|db| {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO audit_logs (actor_type, actor_name, command, args_json, target, result, duration_ms, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    actor_type,
                    actor_name,
                    command,
                    args_json,
                    target,
                    result,
                    duration_ms,
                    created_at
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
    }

    /// 写入审计记录（**带来源信息**）。
    ///
    /// 与 [`Self::record_audit`] 分开而不是加参数：后者已被 CLI/MCP 调用，
    /// 改签名会波及无关模块；来源信息是 Web 侧的诉求，单独入口更清晰。
    ///
    /// `source_kind` 约定取值：`local`（本机）/ `lan`（局域网）/ `tunnel`（公网隧道）。
    /// 这样审计查询可以一眼筛出「哪些操作来自公网」—— 这是运维审计最关心的问题。
    pub fn record_audit_with_source(
        &self,
        actor_type: &str,
        actor_name: &str,
        command: &str,
        args_json: &str,
        target: &str,
        result: &str,
        duration_ms: i64,
        source_ip: &str,
        source_kind: &str,
    ) -> Result<(), String> {
        let created_at = chrono::Local::now()
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        self.with_db(|db| {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO audit_logs
                 (actor_type, actor_name, command, args_json, target, result, duration_ms, created_at, source_ip, source_kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    actor_type,
                    actor_name,
                    command,
                    args_json,
                    target,
                    result,
                    duration_ms,
                    created_at,
                    source_ip,
                    source_kind,
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
    }

    /// 查询审计记录（**含来源信息**），支持按 actor_type / result / 来源类别过滤。
    ///
    /// 与 [`Self::list_audit`] 并存：后者是 CLI/MCP 的既有入口，改签名会波及
    /// 无关模块；本入口供 Web 审计界面使用（需要 source_ip / source_kind）。
    pub fn list_audit_with_source(
        &self,
        actor_type: Option<&str>,
        result: Option<&str>,
        source_kind: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Value, String> {
        let limit = limit.clamp(1, 1000);
        self.with_db(|db| {
            let conn = db.conn();
            let mut sql = String::from(
                "SELECT id, actor_type, actor_name, command, args_json, target, result, duration_ms, created_at, source_ip, source_kind
                 FROM audit_logs WHERE 1=1",
            );
            let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
            if let Some(a) = actor_type.filter(|s| !s.is_empty()) {
                sql.push_str(" AND actor_type = ?");
                params_vec.push(Box::new(a.to_string()));
            }
            if let Some(r) = result.filter(|s| !s.is_empty()) {
                sql.push_str(" AND result = ?");
                params_vec.push(Box::new(r.to_string()));
            }
            if let Some(k) = source_kind.filter(|s| !s.is_empty()) {
                sql.push_str(" AND source_kind = ?");
                params_vec.push(Box::new(k.to_string()));
            }
            sql.push_str(" ORDER BY id DESC LIMIT ? OFFSET ?");
            params_vec.push(Box::new(limit as i64));
            params_vec.push(Box::new(offset as i64));

            let mut stmt = conn.prepare(&sql).map_err(|e| format!("审计查询失败: {}", e))?;
            let rows = stmt
                .query_map(
                    rusqlite::params_from_iter(params_vec.iter().map(|b| b.as_ref())),
                    |row| {
                        // source_ip/source_kind 用 COALESCE 语义读取：老库该列为 NULL
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, String>(6)?,
                            row.get::<_, i64>(7)?,
                            row.get::<_, String>(8)?,
                            row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                            row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                        ))
                    },
                )
                .map_err(|e| format!("审计查询失败: {}", e))?;

            let mut entries: Vec<Value> = Vec::new();
            for r in rows.flatten() {
                entries.push(json!({
                    "id": r.0,
                    "actorType": r.1,
                    "actorName": r.2,
                    "command": r.3,
                    "argsJson": r.4,
                    "target": r.5,
                    "result": r.6,
                    "durationMs": r.7,
                    "createdAt": r.8,
                    "sourceIp": r.9,
                    "sourceKind": r.10,
                }));
            }
            let total: i64 = conn
                .query_row("SELECT COUNT(*) FROM audit_logs", [], |row| row.get(0))
                .unwrap_or(entries.len() as i64);
            Ok(json!({ "entries": entries, "total": total }))
        })
    }

    /// 查询审计记录（按时间倒序），支持按 actor_type / actor_name / result 过滤
    ///
    /// actor_name 是**具体的人**（如 "alice"），actor_type 是**类型**
    /// （cli / gui / ai / user）。两者刻意分开：混成一个参数会让
    /// 「筛 cli 的记录」与「筛 alice 的记录」语义纠缠。
    pub fn list_audit(
        &self,
        actor_type: Option<&str>,
        actor_name: Option<&str>,
        result: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Value, String> {
        let limit = limit.clamp(1, 1000);
        self.with_db(|db| {
            let conn = db.conn();
            let mut sql = String::from(
                "SELECT id, actor_type, actor_name, command, args_json, target, result, duration_ms, created_at,
                        source_ip, source_kind
                 FROM audit_logs WHERE 1=1",
            );
            let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
            if let Some(a) = actor_type {
                sql.push_str(" AND actor_type = ?");
                params_vec.push(Box::new(a.to_string()));
            }
            if let Some(n) = actor_name {
                sql.push_str(" AND actor_name = ?");
                params_vec.push(Box::new(n.to_string()));
            }
            if let Some(r) = result {
                sql.push_str(" AND result = ?");
                params_vec.push(Box::new(r.to_string()));
            }
            sql.push_str(" ORDER BY id DESC LIMIT ? OFFSET ?");
            params_vec.push(Box::new(limit as i64));
            params_vec.push(Box::new(offset as i64));

            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| format!("审计查询失败: {}", e))?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params_vec.iter().map(|b| b.as_ref())), |row| {
                    Ok(AuditEntry {
                        id: row.get(0)?,
                        actor_type: row.get(1)?,
                        actor_name: row.get(2)?,
                        command: row.get(3)?,
                        args_json: row.get(4)?,
                        target: row.get(5)?,
                        result: row.get(6)?,
                        duration_ms: row.get(7)?,
                        created_at: row.get(8)?,
                        // ⚠️ 这两列**必须真读**（2026-10-16 浏览器实测修复）。
                        //
                        // 原先注释写「原 list_audit 不查这两列（CLI 不需要），
                        // 填默认值保持结构完整」—— 但本函数**同时被 Web 的
                        // `audit_list` 复用**，而前端 `AuditView.vue` 明确读
                        // `sourceKind`：用它做「来源」筛选、渲染来源徽标、
                        // tunnel 时显示来源 IP。
                        //
                        // 结果：SELECT 不含这两列 → 结构体填空串 → 下面 `json!`
                        // 又**根本没输出**这两个字段 → 前端 `e.sourceKind`
                        // 恒 undefined → **来源筛选永远筛空**
                        // （实测：库中 56 条全是 source_kind='local'，
                        // 切「本机」却显示 0 条），来源徽标也永不显示。
                        source_ip: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                        source_kind: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                    })
                })
                .map_err(|e| format!("审计查询失败: {}", e))?;

            let mut entries: Vec<Value> = Vec::new();
            for row in rows.flatten() {
                entries.push(json!({
                    "id": row.id,
                    "actorType": row.actor_type,
                    "actorName": row.actor_name,
                    "command": row.command,
                    "argsJson": row.args_json,
                    "target": row.target,
                    "result": row.result,
                    "durationMs": row.duration_ms,
                    "createdAt": row.created_at,
                    // 与上面 `list_with_sources` 分支保持同款 camelCase 键
                    // （前端读的就是这两个）
                    "sourceIp": row.source_ip,
                    "sourceKind": row.source_kind,
                }));
            }
            Ok(Value::Array(entries))
        })
    }
}
