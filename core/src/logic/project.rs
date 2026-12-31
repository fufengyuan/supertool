use crate::db::Project;
use crate::db::projects;
use rusqlite::params;
use serde_json::{Value, json};

impl super::CoreService {
    pub async fn get_all_projects(&self, only_active: bool) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let resp = projects::get_projects(db, only_active);
            if resp.success {
                serde_json::to_value(&resp.data).map_err(|e| e.to_string())
            } else {
                Err(resp.error.unwrap_or_default())
            }
        });
        Ok(result?)
    }
    pub async fn add_project(&self, params: Value) -> Result<Value, String> {
        // 先补主键再反序列化：`Project.id` 是必填 `String`，
        // 调用方不传时 serde 会直接报 `missing field 'id'`，
        // 根本走不到 db 层的兜底逻辑（CLAUDE.md 第 4 条）。
        // GUI 由前端 crypto.randomUUID() 掩盖了这一点。
        let mut params = params;
        if params.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty() {
            params["id"] = Value::String(format!("proj_{}", uuid::Uuid::new_v4().simple()));
        }
        // 其余**非 Option** 字段同样兜底（CLAUDE.md 第 4 条）。
        //
        // `Project` 的必填字段是 id/name/description/color/createdAt/updatedAt/archived。
        // 只给 id 兜底时，任何"只传名字"的调用方（如 CLI 的 `project add`）
        // 依然会撞 `missing field 'color'` 而**完全不可用**：
        //     $ stool project add "X"   →  ✗ missing field `color`
        // GUI 每次传完整对象，掩盖了这一点。
        let now = chrono::Utc::now().to_rfc3339();
        for (key, default) in [
            ("name", Value::String(String::new())),
            ("description", Value::String(String::new())),
            ("color", Value::String(String::new())),
            ("createdAt", Value::String(now.clone())),
            ("updatedAt", Value::String(now.clone())),
            ("archived", Value::Bool(false)),
        ] {
            if params.get(key).is_none() {
                params[key] = default;
            }
        }
        let project = serde_json::from_value::<Project>(params).map_err(|e| e.to_string())?;
        let result = self.with_db(|db| projects::add_project(db, project));
        if result.success {
            Ok(json!(result.data))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn update_project(&self, params: Value) -> Result<Value, String> {
        let project = serde_json::from_value::<Project>(params).map_err(|e| e.to_string())?;
        let result = self.with_db(|db| projects::update_project(db, project));
        if result.success {
            Ok(json!(result.data))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn delete_project(&self, id: &str) -> Result<Value, String> {
        let result = self.with_db(|db| projects::delete_project(db, id.to_string()));
        if result.success {
            Ok(json!({"id": id}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn get_project_stats(&self, project_id: &str) -> Result<Value, String> {
        let result = self.with_db(|db| projects::get_project_stats(db, project_id.to_string()));
        if result.success {
            Ok(json!(result.data))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn get_project_todos(&self, project_id: &str) -> Result<Value, String> {
        let pid = project_id.to_string();
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT * FROM todos WHERE projectId = ?1 ORDER BY createdAt DESC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![pid], |row| {
                    let completed: i64 = row.get("completed")?;
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "text": row.get::<_, String>("text")?,
                        "completed": completed == 1,
                        "priority": row.get::<_, Option<String>>("priority")?.unwrap_or_else(|| "medium".into()),
                        "dueDate": row.get::<_, Option<String>>("dueDate")?,
                        "description": row.get::<_, Option<String>>("description")?.unwrap_or_default(),
                        "tag": row.get::<_, Option<String>>("tag")?.unwrap_or_default(),
                        "projectId": row.get::<_, Option<String>>("projectId")?,
                        "createdAt": row.get::<_, String>("createdAt")?,
                        "updatedAt": row.get::<_, Option<String>>("updatedAt")?,
                        "completedAt": row.get::<_, Option<String>>("completedAt")?,
                    }))
                })
                .map_err(|e| e.to_string())?;
            let todos: Result<Vec<Value>, _> = rows.collect();
            todos.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }
    // ============ Servers ============
}

#[cfg(test)]
mod project_todos_null_tag_tests {
    use super::*;
    use crate::db::{Database, Project};
    use crate::logic::CoreService;

    #[tokio::test]
    async fn get_project_todos_tolerates_null_tag_and_priority() {
        let dir = std::env::temp_dir().join(format!("proj_todos_null_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Database::new(&dir.join("t.db")).unwrap();
        let core = CoreService::new(db, dir.clone());
        let pid = "p-null-tag".to_string();
        let now = chrono::Utc::now().to_rfc3339();
        core.add_project(json!({"id": pid, "name": "Demo", "description": "", "color": "#6366f1",
            "createdAt": now, "updatedAt": now, "archived": false})).await.unwrap();
        // 未传 tag / priority 时 core add_todo 写入 NULL，与老库一致
        core.add_todo(json!({"text": "no-tag-task", "projectId": pid})).await.unwrap();
        let todos = core.get_project_todos(&pid).await.unwrap();
        let arr = todos.as_array().unwrap();
        assert_eq!(arr.len(), 1, "tag 为 NULL 的任务不能被整列表读取失败吞掉");
        assert_eq!(arr[0]["text"], "no-tag-task");
        assert_eq!(arr[0]["tag"], "");
        assert_eq!(arr[0]["priority"], "medium");
        // 详情页需要展示截止日期与完成时间：core 的 get_project_todos 必须带出原始字段
        core.add_todo(json!({"text": "due-task", "projectId": pid, "dueDate": "2026-12-31", "priority": "high"})).await.unwrap();
        let todos = core.get_project_todos(&pid).await.unwrap();
        let due = todos.as_array().unwrap().iter().find(|t| t["text"] == "due-task").expect("due-task");
        assert_eq!(due["dueDate"], "2026-12-31");
        assert!(due["completedAt"].is_null());
        let tid = due["id"].as_str().unwrap().to_string();
        core.update_todo(json!({"id": tid, "completed": true})).await.unwrap();
        let todos = core.get_project_todos(&pid).await.unwrap();
        let done = todos.as_array().unwrap().iter().find(|t| t["text"] == "due-task").expect("done-task");
        assert_eq!(done["completed"], true);
        assert!(done["completedAt"].as_str().map(|s| !s.is_empty()).unwrap_or(false));
        let _ = std::fs::remove_dir_all(dir);
    }
}
