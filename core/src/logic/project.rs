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
                        "priority": row.get::<_, String>("priority")?,
                        "tag": row.get::<_, String>("tag")?,
                        "projectId": row.get::<_, Option<String>>("projectId")?,
                        "createdAt": row.get::<_, String>("createdAt")?,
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
