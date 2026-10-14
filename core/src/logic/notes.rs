use rusqlite::params;
use serde_json::{Value, json};

/// Notes module — extracted from mod.rs
///

/// 笔记行的**统一投影 SQL**（含 JOIN 出的 `groupName`）。
///
/// 关键：必须 `LEFT JOIN note_groups` 带出 `groupName` ——
/// `add_note` / `update_note` / `get_all_notes` 三条路径的返回形状必须一致
/// （测试 `add_note_returns_every_field_the_list_endpoint_does` 锁定），
/// 否则前端把返回值塞进列表后会出现 undefined 字段。
/// `LEFT JOIN` 而非内连接：未分组 / 分组已删时得 NULL，绝不丢笔记行。
const NOTE_SELECT: &str = "SELECT n.id, n.title, n.content, n.groupId, n.pinned, n.createdAt, n.updatedAt, \
     g.name AS groupName FROM notes n \
     LEFT JOIN note_groups g ON g.id = n.groupId";

/// 由一行 note 记录构造统一形状的 JSON（含 `groupName`）。
fn note_row_to_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "title": row.get::<_, String>("title")?,
        "content": row.get::<_, String>("content")?,
        "groupId": row.get::<_, Option<String>>("groupId")?,
        "pinned": row.get::<_, i64>("pinned")? != 0,
        "createdAt": row.get::<_, String>("createdAt")?,
        "updatedAt": row.get::<_, String>("updatedAt")?,
        // 分组名（LEFT JOIN 得到；未分组为 null）
        "groupName": row.get::<_, Option<String>>("groupName")?,
    }))
}


impl super::CoreService {
    pub async fn get_all_notes(
        &self,
        query: Option<String>,
        group_id: Option<String>,
    ) -> Result<Value, String> {
        let q = query.unwrap_or_default();
        let gid = group_id.unwrap_or_default();
        let result = self.with_db(|db| {
            // 参数化查询：groupId 与搜索词均绑定参数，LIKE 通配符 %/_ 转义避免误命中全表
            // ★ 必须 LEFT JOIN 出 `groupName`。CLI（`cli/src/commands/notes.rs` 列表打印）
            // 读的是 `n.get("groupName")`，而原实现只 `SELECT * FROM notes`（表里无此列）
            // → **`stool note list` 的分组名永远空白**（实测：设了 groupId 仍不显示）。
            // 与上一轮修的 `get_all_note_groups` 丢列同类（CLAUDE.md 第 21 条）。
            // LEFT JOIN：未分组/分组已删时得 NULL，不能因此丢行。
            let mut sql =
                "SELECT n.*, g.name AS groupName FROM notes n \n                 LEFT JOIN note_groups g ON g.id = n.groupId \n                 WHERE 1=1".to_string();
            let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            if !gid.is_empty() {
                sql.push_str(" AND n.groupId = ?1");
                params.push(Box::new(gid.clone()));
            }
            if !q.is_empty() {
                let escaped = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                sql.push_str(&format!(
                    " AND (n.title LIKE ?{} ESCAPE '\\' OR n.content LIKE ?{} ESCAPE '\\')",
                    params.len() + 1,
                    params.len() + 2
                ));
                let like = format!("%{}%", escaped);
                params.push(Box::new(like.clone()));
                params.push(Box::new(like));
            }
            sql.push_str(" ORDER BY pinned DESC, updatedAt DESC");
            let mut stmt = db.conn().prepare(&sql).map_err(|e| e.to_string())?;
            let param_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
            let rows = stmt
                .query_map(param_refs.as_slice(), |row| note_row_to_json(row))
                .map_err(|e| e.to_string())?;
            let notes: Result<Vec<Value>, _> = rows.collect();
            notes.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_note(&self, params: Value) -> Result<Value, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let title = params["title"].as_str().unwrap_or("").to_string();
        let content = params["content"].as_str().unwrap_or("").to_string();
        let group_id = params.get("groupId").and_then(|v| v.as_str());
        let pinned = params.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
        self.with_db(|db| {
            db.conn_mut()
                .execute(
                    "INSERT INTO notes (id, title, content, groupId, pinned, createdAt, updatedAt) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![id, title, content, group_id, pinned as i64, now, now],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        // 返回**完整记录**，字段与 `get_all_notes` 逐一对应。
        //
        // 原先只返回 `{id, title}`，而前端 `NoteManager.createNewNote` 会把返回值
        // 直接 `notes.value.unshift(note)` 塞进列表 —— 于是列表里出现一个
        // **没有 content/groupId/pinned 的对象**，随后
        // `filteredNotes` 里的 `n.content.toLowerCase()` 抛
        // `TypeError: Cannot read properties of undefined (reading 'toLowerCase')`
        // （2026-10-14 浏览器实测「新建笔记」必现）。
        //
        // 注：`todoStore.addTodo` 早就用「合并传入的完整数据」绕过同一个后端缺陷
        // （见其注释「后端返回不完整」），笔记侧没有这层兜底所以直接崩。
        // 从源头返回完整记录，比在每个调用方各补一次更可靠。
        // 返回**统一形状**（含 JOIN 出的 groupName）：
        // 三路径形状必须一致，否则前端把返回值塞进列表会出现 undefined 字段
        // （有测试锁定这一点）。
        self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare(&format!("{NOTE_SELECT} WHERE n.id = ?1"))
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![id], note_row_to_json)
                .map_err(|e| e.to_string())
        })
    }

    pub async fn update_note(&self, id: &str, params: Value) -> Result<Value, String> {
        let now = chrono::Utc::now().to_rfc3339();
        let id = id.to_string();

        let has_title = params.get("title").is_some();
        let has_content = params.get("content").is_some();
        let has_group_id = params.get("groupId").is_some();
        let has_pinned = params.get("pinned").is_some();

        if !has_title && !has_content && !has_group_id && !has_pinned {
            // Nothing updatable — read and return current state
            return self.with_db(|db| {
                let mut stmt = db
                    .conn()
                    .prepare(
                        &format!("{NOTE_SELECT} WHERE n.id = ?1"),
                    )
                    .map_err(|e| e.to_string())?;
                stmt.query_row(params![id], |row| {
                    note_row_to_json(row)
                })
                .map_err(|e| e.to_string())
            });
        }

        self.with_db(|db| {
            // 1. Read current values to merge with partial params
            let (cur_title, cur_content, cur_group_id, cur_pinned): (String, String, Option<String>, i64) = {
                let mut stmt = db
                    .conn()
                    .prepare("SELECT title, content, groupId, pinned FROM notes WHERE id = ?1")
                    .map_err(|e| e.to_string())?;
                stmt.query_row(params![id], |row| {
                    Ok((
                        row.get::<_, String>("title")?,
                        row.get::<_, String>("content")?,
                        row.get::<_, Option<String>>("groupId")?,
                        row.get::<_, i64>("pinned")?,
                    ))
                })
                .map_err(|e| e.to_string())?
            }; // drop stmt, release immutable borrow on db

            // 2. Merge: only overwrite fields present in params
            let new_title = if has_title {
                params["title"].as_str().unwrap_or("").to_string()
            } else {
                cur_title
            };
            let new_content = if has_content {
                params["content"].as_str().unwrap_or("").to_string()
            } else {
                cur_content
            };
            let new_group_id = if has_group_id {
                params["groupId"].as_str().map(|s| s.to_string())
            } else {
                cur_group_id
            };
            let new_pinned = if has_pinned {
                params["pinned"].as_bool().unwrap_or(false) as i64
            } else {
                cur_pinned
            };

            // 3. Write merged values
            db.conn_mut()
                .execute(
                    "UPDATE notes SET title=?2, content=?3, groupId=?4, pinned=?5, updatedAt=?6 WHERE id=?1",
                    params![id, new_title, new_content, new_group_id, new_pinned, now],
                )
                .map_err(|e| e.to_string())?;

            // 4. Return the full note
            let mut stmt2 = db
                .conn()
                .prepare(
                    &format!("{NOTE_SELECT} WHERE n.id = ?1"),
                )
                .map_err(|e| e.to_string())?;
            let note = stmt2
                .query_row(params![id], |row| {
                    note_row_to_json(row)
                })
                .map_err(|e| e.to_string())?;

            Ok(note)
        })
    }

    pub async fn delete_note(&self, id: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("DELETE FROM notes WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    // ============ Note Groups ============

    pub async fn get_all_note_groups(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT * FROM note_groups ORDER BY name")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    // ★ 必须把表里**真实存在**的列都投影出来。
                    //
                    // `SELECT *` 取了 4 列，这里原先只挑 2 列 ——
                    // `createdAt` / `updatedAt` 被静默丢弃。
                    // 实测（2026-10-15，CLI）：`note add-group` 落库正确
                    // （库里 updatedAt 有值），但 `note groups --json`
                    // 输出里没有该字段；前端 `types.ts` 的 `NoteGroup`
                    // 却把 `createdAt` 声明为**必填** —— 类型在骗人，
                    // 按声明读会拿到 undefined（排序/显示类代码迟早踩到）。
                    //
                    // 用 `get` 即可：这两列在建表语句里就是 `NOT NULL`
                    // （`core/db/mod.rs` 的 note_groups DDL），实测库里也都有值。
                    // 注：`try_get` 需要 rusqlite 的 `column_decltype` 类 feature，
                    // 本项目未启用 —— 我第一版就写了 `try_get` 导致编译失败。
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "name": row.get::<_, String>("name")?,
                        "createdAt": row.get::<_, String>("createdAt")?,
                        "updatedAt": row.get::<_, String>("updatedAt")?,
                    }))
                })
                .map_err(|e| e.to_string())?;
            let groups: Result<Vec<Value>, _> = rows.collect();
            groups.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_note_group(&self, params: Value) -> Result<Value, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let name = params["name"].as_str().unwrap_or("").to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let created_at = params
            .get("createdAt")
            .and_then(|v| v.as_str())
            .unwrap_or(&now)
            .to_string();
        self.with_db(|db| {
            db.conn_mut()
                .execute(
                    // ★ 必须写入 `updatedAt`：该列是 `NOT NULL` **且无 DEFAULT**
                    // （见 core/src/db/mod.rs 的建表语句）。
                    // 原先只插 (id, name, createdAt) → 每次「新建分组」直接报
                    //   NOT NULL constraint failed: note_groups.updatedAt
                    // 即**笔记分组功能完全不可用**（2026-10-14 浏览器实测确认）。
                    "INSERT INTO note_groups (id, name, createdAt, updatedAt) VALUES (?1, ?2, ?3, ?4)",
                    params![id, name, created_at, now],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id, "name": name, "createdAt": created_at, "updatedAt": now}))
    }

    pub async fn update_note_group(&self, id: &str, params: Value) -> Result<Value, String> {
        if params.get("name").is_some() {
            let name = params["name"].as_str().unwrap_or("").to_string();
            // 顺带维护 `updatedAt`（该列 NOT NULL，语义上也应随修改更新）
            let now = chrono::Utc::now().to_rfc3339();
            self.with_db(|db| {
                db.conn_mut()
                    .execute(
                        "UPDATE note_groups SET name=?2, updatedAt=?3 WHERE id=?1",
                        params![id, name, now],
                    )
                    .map_err(|e| e.to_string())
            })
            .map_err(|e| e.to_string())?;
        }

        // Return full group data
        self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT id, name FROM note_groups WHERE id = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![id], |row| {
                Ok(json!({
                    "id": row.get::<_, String>("id")?,
                    "name": row.get::<_, String>("name")?,
                }))
            })
            .map_err(|e| e.to_string())
        })
    }

    pub async fn delete_note_group(&self, id: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("DELETE FROM note_groups WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    // ============ Weekly Reports ============
}

#[cfg(test)]
mod add_note_shape_tests {
    //! `add_note` 的返回形状契约。
    //!
    //! 回归背景（2026-10-14 浏览器实测）：`add_note` 原先只返回
    //! `{id, title}`，而 `NoteManager.createNewNote` 会把返回值直接
    //! `notes.value.unshift(note)` 塞进列表 —— 列表里于是出现一个
    //! 没有 `content`/`groupId`/`pinned` 的对象，随后
    //! `filteredNotes` 里的 `n.content.toLowerCase()` 抛
    //! `TypeError: Cannot read properties of undefined (reading 'toLowerCase')`，
    //! 表现为「点新建笔记就报错」。
    //!
    //! 因此断言：返回字段必须与 `get_all_notes` 的行形状**完全一致**。

    use crate::logic::CoreService;

    fn svc(dir: &std::path::Path) -> crate::logic::CoreService {
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        CoreService::new(db, dir.to_path_buf())
    }

    #[tokio::test]
    async fn add_note_returns_every_field_the_list_endpoint_does() {
        let dir = std::env::temp_dir().join(format!("note_shape_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = svc(&dir);

        let created = s
            .add_note(serde_json::json!({
                "title": "形状", "content": "正文", "groupId": null, "pinned": false
            }))
            .await
            .unwrap();

        let listed = s.get_all_notes(None, None).await.unwrap();
        let row = listed
            .as_array()
            .and_then(|a| a.first())
            .cloned()
            .expect("列表里应有这条笔记");

        let mut created_keys: Vec<&String> = created.as_object().unwrap().keys().collect();
        let mut row_keys: Vec<&String> = row.as_object().unwrap().keys().collect();
        created_keys.sort();
        row_keys.sort();
        assert_eq!(
            created_keys, row_keys,
            "add_note 的返回字段必须与 get_all_notes 一致，\
             否则前端把返回值塞进列表后会出现 undefined 字段"
        );

        // 关键三个字段单独断言（错误信息更直接）
        for field in ["content", "groupId", "pinned"] {
            assert!(
                created.get(field).is_some(),
                "add_note 返回缺少 {} —— 前端 unshift 后会导致 \
                 filteredNotes 里的 .toLowerCase() 抛 TypeError",
                field
            );
        }
        assert_eq!(created["content"], "正文");
        assert_eq!(created["title"], "形状");
    }

    /// 前端依赖「新建后立即可渲染」，所以返回值还要能被列表原样读出。
    #[tokio::test]
    async fn created_note_round_trips_through_the_list() {
        let dir = std::env::temp_dir().join(format!("note_rt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = svc(&dir);

        let created = s
            .add_note(serde_json::json!({ "title": "T", "content": "C", "pinned": true }))
            .await
            .unwrap();
        let listed = s.get_all_notes(None, None).await.unwrap();
        let row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == created["id"])
            .expect("新建的笔记应出现在列表里");

        assert_eq!(row["content"], created["content"], "content 应一致");
        assert_eq!(row["pinned"], created["pinned"], "pinned 应一致");
        assert_eq!(row["pinned"], serde_json::json!(true));
    }
}

#[cfg(test)]
mod note_group_required_columns_tests {
    //! `note_groups` 的 **NOT NULL 列必须被写入**。
    //!
    //! 回归背景（2026-10-14 浏览器实测）：
    //! `add_note_group` 的 INSERT 只写 `(id, name, createdAt)`，
    //! 而建表语句里 `updatedAt` 是 `NOT NULL` **且无 DEFAULT** →
    //! 每次「新建分组」都报
    //!   `NOT NULL constraint failed: note_groups.updatedAt`
    //! 即**笔记分组功能完全不可用**。
    //!
    //! 应用层的 `with_db` 会把 SQL 错误原样上抛，前端 toast 提示失败，
    //! 所以用户看到的就是"点新建分组没反应/报错"。

    use crate::logic::CoreService;
    use serde_json::json;

    fn svc(dir: &std::path::Path) -> crate::logic::CoreService {
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        CoreService::new(db, dir.to_path_buf())
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ngroup_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// ★ 查询必须投影**表里全部真实列** —— 少投影 = 静默丢字段。
    ///
    /// ## 背景（2026-10-15，CLI 端到端烟测发现）
    ///
    /// `get_all_note_groups` 用 `SELECT *` 取了 4 列，却在手工 `json!`
    /// 里只挑了 `id` / `name`，把 `createdAt` / `updatedAt` 丢了。
    ///
    /// 隐蔽之处：**落库是对的**（库里两列都有值），只有**读取路径**缺字段；
    /// 而前端 `types.ts` 的 `NoteGroup` 把 `createdAt` 声明为**必填** ——
    /// 类型在骗人，按声明读会拿到 `undefined`，排序/显示类代码迟早踩到。
    /// 我此前给 `add_note_group` 补过 `updatedAt`（否则新建必失败），
    /// 所以"新建成功"会让人以为这条链路已经好了。
    ///
    /// 这类缺陷 `cargo check` 完全看不出来（JSON 是动态构造的），
    /// 只能靠**断言字段集合**来守。
    #[tokio::test]
    async fn get_note_groups_projects_all_table_columns() {
        let d = tmp("project_cols");
        let s = svc(&d);
        s.add_note_group(json!({"name": "组"})).await.unwrap();

        let groups = s.get_all_note_groups().await.unwrap();
        let first = &groups.as_array().unwrap()[0];

        // 表的真实列（见 core/db/mod.rs 的 note_groups DDL）：
        // id / name / createdAt / updatedAt —— 一个都不能少。
        for col in ["id", "name", "createdAt", "updatedAt"] {
            assert!(
                first.get(col).map(|v| !v.is_null()).unwrap_or(false),
                "分组查询丢了列 `{col}` —— SELECT * 取到了但 json! 没投影，\n\
                 前端 NoteGroup 把 createdAt 声明为必填，读到 undefined 会静默出错。\n\
                 实际返回：{}",
                first
            );
        }
    }

    /// 反向确认：真实列集合与投影集合一致（防止将来加列又忘投影）。
    #[tokio::test]
    async fn note_groups_projection_matches_schema() {
        let d = tmp("proj_schema");
        let s = svc(&d);
        s.add_note_group(json!({"name": "组"})).await.unwrap();

        let schema_cols: Vec<String> = s
            .with_db(|db| {
                // 这里必须显式 map_err：闭包的错误类型已标注为 String，
                // rusqlite::Error 不会自动 `?` 转换。
                let mut stmt = db
                    .conn()
                    .prepare("PRAGMA table_info(note_groups)")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| e.to_string())?;
                Ok::<Vec<String>, String>(rows.filter_map(|r| r.ok()).collect())
            })
            .unwrap();
        assert!(!schema_cols.is_empty(), "读不到表结构，测试无效");

        let groups = s.get_all_note_groups().await.unwrap();
        let first = groups.as_array().unwrap()[0].clone();
        let missing: Vec<&String> = schema_cols
            .iter()
            .filter(|c| first.get(c.as_str()).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "以下真实列未出现在返回里：{:?}\n表结构：{:?}\n返回：{}",
            missing,
            schema_cols,
            first
        );
    }

    #[tokio::test]
    async fn add_note_group_succeeds() {
        let d = tmp("add");
        let s = svc(&d);
        // 修复前这里直接 Err("NOT NULL constraint failed: note_groups.updatedAt")
        let r = s
            .add_note_group(serde_json::json!({ "name": "新分组" }))
            .await
            .expect("add_note_group 不应因缺 NOT NULL 列而失败");
        assert_eq!(r["name"], serde_json::json!("新分组"));
        assert!(!r["id"].as_str().unwrap_or("").is_empty());

        let groups = s.get_all_note_groups().await.unwrap();
        assert_eq!(groups.as_array().unwrap().len(), 1, "分组应真的落库");
    }

    /// 所有 NOT NULL 且无 DEFAULT 的列，写入后都不得为空。
    ///
    /// 这条比"能建出来"更强：它直接核对**每列的数据**，
    /// 将来加新的 NOT NULL 列而忘记赋值时会立即暴露。
    #[tokio::test]
    async fn every_not_null_column_is_populated() {
        let d = tmp("cols");
        let s = svc(&d);
        s.add_note_group(serde_json::json!({ "name": "列校验" })).await.unwrap();

        let missing = s
            .with_db(|db| -> Result<Vec<String>, String> {
                let mut out = Vec::new();
                // 只查 NOT NULL 且无 DEFAULT 的 TEXT 列
                let mut cols = db
                    .conn()
                    .prepare("PRAGMA table_info(note_groups)")
                    .map_err(|e| e.to_string())?;
                let names: Vec<String> = cols
                    .query_map([], |r| {
                        let name: String = r.get(1)?;
                        let notnull: i64 = r.get(3)?;
                        let dflt: Option<String> = r.get(4)?;
                        Ok((name, notnull, dflt))
                    })
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .filter(|(_, nn, d)| *nn == 1 && d.is_none())
                    .map(|(n, _, _)| n)
                    .collect();
                for name in names {
                    let sql = format!(
                        "SELECT COUNT(*) FROM note_groups WHERE {} IS NULL OR {} = ''",
                        name, name
                    );
                    let n: i64 = db
                        .conn()
                        .query_row(&sql, [], |r| r.get(0))
                        .map_err(|e| e.to_string())?;
                    if n > 0 {
                        out.push(format!("{} 有 {} 行为空", name, n));
                    }
                }
                Ok(out)
            })
            .unwrap();
        assert!(
            missing.is_empty(),
            "note_groups 存在 NOT NULL 但为空的列（说明 INSERT 漏写）：{:?}",
            missing
        );
    }

    /// 更新名称后 `updatedAt` 应随之变化（该列 NOT NULL，语义上也应维护）。
    #[tokio::test]
    async fn update_note_group_maintains_updated_at() {
        let d = tmp("upd");
        let s = svc(&d);
        let created = s
            .add_note_group(serde_json::json!({ "name": "旧名" }))
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let before = created["updatedAt"].as_str().unwrap_or("").to_string();

        // 拉开时间差，避免同毫秒导致断言无意义
        std::thread::sleep(std::time::Duration::from_millis(15));
        let updated = s
            .update_note_group(&id, serde_json::json!({ "name": "新名" }))
            .await
            .unwrap();
        assert_eq!(updated["name"], serde_json::json!("新名"));

        let after = s
            .with_db(|db| -> Result<String, String> {
                db.conn()
                    .query_row(
                        "SELECT updatedAt FROM note_groups WHERE id = ?1",
                        rusqlite::params![id],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_ne!(after, before, "更新后 updatedAt 应变化");
    }
}

#[cfg(test)]
mod note_group_name_projection_tests {
    //! `get_all_notes` 必须投影 `groupName`，且 JOIN 不得改变行集/转义语义。

    use crate::db::Database;
    use crate::logic::CoreService;
    use serde_json::json;

    fn svc(name: &str) -> CoreService {
        let d = std::env::temp_dir().join(format!("notegn_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let db = Database::new(&d.join("t.db")).unwrap();
        CoreService::new(db, d)
    }

    async fn seed(s: &CoreService) -> String {
        let g = s.add_note_group(json!({"name": "工作笔记"})).await.unwrap();
        let gid = g["id"].as_str().unwrap().to_string();
        s.add_note(json!({"title": "有分组的笔记", "content": "a", "groupId": gid}))
            .await
            .unwrap();
        s.add_note(json!({"title": "未分组的笔记", "content": "b"}))
            .await
            .unwrap();
        gid
    }

    /// ★ 核心回归：CLI 读 `groupName`，原实现从不投影 → 分组列永久空白。
    #[tokio::test]
    async fn notes_carry_group_name() {
        let s = svc("carry");
        seed(&s).await;
        let all = s.get_all_notes(None, None).await.unwrap();
        let arr = all.as_array().unwrap();
        let named: Vec<&str> = arr
            .iter()
            .filter_map(|r| r.get("groupName").and_then(|v| v.as_str()))
            .collect();
        assert!(
            named.contains(&"工作笔记"),
            "有分组的笔记必须带出 groupName（CLI 列表依赖它）。\
             原实现只 SELECT * FROM notes，该键根本不存在 → \
             `stool note list` 的分组名永远空白。实际：{}",
            all
        );
    }

    /// LEFT JOIN 不得丢行：未分组的笔记要返回（`groupName` 为 null）。
    #[tokio::test]
    async fn ungrouped_notes_are_not_dropped() {
        let s = svc("drop");
        seed(&s).await;
        let all = s.get_all_notes(None, None).await.unwrap();
        let arr = all.as_array().unwrap();
        assert_eq!(arr.len(), 2, "两条笔记都应返回（JOIN 不能变内连接）");
        let un = arr
            .iter()
            .find(|r| r["title"] == json!("未分组的笔记"))
            .unwrap();
        assert!(
            un.get("groupName").is_some() && un["groupName"].is_null(),
            "未分组应显式为 null（键要存在，CLI 才能区分「无分组」与「没投影」）"
        );
    }

    /// 分组被删后笔记仍在（LEFT JOIN + NULL，而不是丢行）。
    #[tokio::test]
    async fn notes_survive_group_deletion() {
        let s = svc("delgroup");
        let gid = seed(&s).await;
        s.delete_note_group(&gid).await.unwrap();
        let all = s.get_all_notes(None, None).await.unwrap();
        assert_eq!(
            all.as_array().unwrap().len(),
            2,
            "删分组不应连带丢笔记行（且它们仍在库里）"
        );
    }

    /// 按分组过滤仍要工作（我把列名加了 `n.` 前缀，此处防改错）。
    #[tokio::test]
    async fn group_filter_still_works() {
        let s = svc("filter");
        let gid = seed(&s).await;
        let all = s.get_all_notes(None, Some(gid.clone())).await.unwrap();
        let arr = all.as_array().unwrap();
        assert_eq!(arr.len(), 1, "按 groupId 过滤应只剩一条");
        assert_eq!(arr[0]["title"], json!("有分组的笔记"));
    }

    /// ★ 搜索路径 + 通配符转义（`n.title` / `n.content` 前缀别改错）。
    ///
    /// `%` 与 `_` 必须**按字面**匹配，不能当通配符命中全表
    /// （原代码用 `ESCAPE '\'` 显式转义，这里锁住它不被 JOIN 改造破坏）。
    #[tokio::test]
    async fn search_escapes_like_wildcards() {
        let s = svc("escape");
        s.add_note(json!({"title": "百分比%special", "content": "含下划线_a"}))
            .await
            .unwrap();
        s.add_note(json!({"title": "普通笔记", "content": "plain"}))
            .await
            .unwrap();

        for pat in ["%", "_"] {
            let hit = s
                .get_all_notes(Some(pat.to_string()), None)
                .await
                .unwrap();
            let arr = hit.as_array().unwrap();
            assert_eq!(
                arr.len(),
                1,
                "搜索 {pat:?} 只应命中字面含该字符的那条，\
                 命中 {} 条说明 LIKE 通配符未被转义（会误命中全表）。\
                 实际：{}",
                arr.len(),
                hit
            );
            assert_eq!(arr[0]["title"], json!("百分比%special"));
        }

        // 普通关键词仍走同一表达式
        let hit = s
            .get_all_notes(Some("普通".to_string()), None)
            .await
            .unwrap();
        assert_eq!(hit.as_array().unwrap().len(), 1, "普通关键词应命中 1 条");
    }
}
