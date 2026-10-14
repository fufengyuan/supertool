use rusqlite::params;
use serde_json::{Value, json};

/// Notes module — extracted from mod.rs
///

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
            let mut sql = "SELECT * FROM notes WHERE 1=1".to_string();
            let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            if !gid.is_empty() {
                sql.push_str(" AND groupId = ?1");
                params.push(Box::new(gid.clone()));
            }
            if !q.is_empty() {
                let escaped = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                sql.push_str(&format!(
                    " AND (title LIKE ?{} ESCAPE '\\' OR content LIKE ?{} ESCAPE '\\')",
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
                .query_map(param_refs.as_slice(), |row| {
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "title": row.get::<_, String>("title")?,
                        "content": row.get::<_, String>("content")?,
                        "groupId": row.get::<_, Option<String>>("groupId")?,
                        "pinned": row.get::<_, i64>("pinned")? != 0,
                        "createdAt": row.get::<_, String>("createdAt")?,
                        "updatedAt": row.get::<_, String>("updatedAt")?,
                    }))
                })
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
        Ok(json!({
            "id": id,
            "title": title,
            "content": content,
            "groupId": group_id,
            "pinned": pinned,
            "createdAt": now,
            "updatedAt": now,
        }))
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
                        "SELECT id, title, content, groupId, pinned, createdAt, updatedAt FROM notes WHERE id = ?1",
                    )
                    .map_err(|e| e.to_string())?;
                stmt.query_row(params![id], |row| {
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "title": row.get::<_, String>("title")?,
                        "content": row.get::<_, String>("content")?,
                        "groupId": row.get::<_, Option<String>>("groupId")?,
                        "pinned": row.get::<_, i64>("pinned")? != 0,
                        "createdAt": row.get::<_, String>("createdAt")?,
                        "updatedAt": row.get::<_, String>("updatedAt")?,
                    }))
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
                    "SELECT id, title, content, groupId, pinned, createdAt, updatedAt FROM notes WHERE id = ?1",
                )
                .map_err(|e| e.to_string())?;
            let note = stmt2
                .query_row(params![id], |row| {
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "title": row.get::<_, String>("title")?,
                        "content": row.get::<_, String>("content")?,
                        "groupId": row.get::<_, Option<String>>("groupId")?,
                        "pinned": row.get::<_, i64>("pinned")? != 0,
                        "createdAt": row.get::<_, String>("createdAt")?,
                        "updatedAt": row.get::<_, String>("updatedAt")?,
                    }))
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
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "name": row.get::<_, String>("name")?,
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
                    "INSERT INTO note_groups (id, name, createdAt) VALUES (?1, ?2, ?3)",
                    params![id, name, created_at],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id, "name": name}))
    }

    pub async fn update_note_group(&self, id: &str, params: Value) -> Result<Value, String> {
        if params.get("name").is_some() {
            let name = params["name"].as_str().unwrap_or("").to_string();
            self.with_db(|db| {
                db.conn_mut()
                    .execute(
                        "UPDATE note_groups SET name=?2 WHERE id=?1",
                        params![id, name],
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
