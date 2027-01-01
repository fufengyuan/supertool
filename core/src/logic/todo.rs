use rusqlite::params;
use rusqlite::ToSql;
use serde_json::{Value, json};

/// Todo module — extracted from mod.rs
///

impl super::CoreService {
    pub async fn get_all_todos(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT * FROM todos ORDER BY createdAt DESC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    let completed: i64 = row.get("completed")?;
                    let todo: Value = json!({
                        "id": row.get::<_, String>("id")?,
                        "text": row.get::<_, String>("text")?,
                        "completed": completed == 1,
                        "priority": row.get::<_, String>("priority")?,
                        "dueDate": row.get::<_, Option<String>>("dueDate")?,
                        "description": row.get::<_, String>("description")?,
                        "markdownDescription": row.get::<_, Option<String>>("markdownDescription")?,
                        // `tag` 列是 `TEXT`（**可空**，无 NOT NULL / 无 DEFAULT），
                        // 所以必须按 `Option<String>` 读。
                        // 原先按 `String` 读：只要有一行 tag 为 NULL，
                        // 整个 `get_all_todos` 就失败并报
                        //   Invalid column type Null at index: 7, name: tag
                        // —— **一条脏数据让全部待办不可读**（2026-10-14 实测）。
                        // 正常写入路径总会给非空串，但备份导入 / 手工修数据 /
                        // 外部工具都可能留下 NULL，故读取端必须容错。
                        // 同文件的 dueDate / completedAt / assignedTo 等可空列
                        // 都已用 Option<String>，`tag` 是漏掉的那个。
                        "tag": row
                            .get::<_, Option<String>>("tag")?
                            .unwrap_or_default(),
                        "createdAt": row.get::<_, String>("createdAt")?,
                        "updatedAt": row.get::<_, String>("updatedAt")?,
                        "completedAt": row.get::<_, Option<String>>("completedAt")?,
                        "assignedTo": row.get::<_, Option<String>>("assignedTo")?,
                        "assignedBy": row.get::<_, Option<String>>("assignedBy")?,
                        "assignedAt": row.get::<_, Option<String>>("assignedAt")?,
                        "owner": row.get::<_, Option<String>>("owner")?,
                        "orderNum": row.get::<_, i64>("orderNum")?,
                        "repeatType": row.get::<_, Option<String>>("repeatType")?,
                        "repeatInterval": row.get::<_, Option<i64>>("repeatInterval")?,
                        "repeatEndDate": row.get::<_, Option<String>>("repeatEndDate")?,
                        "repeatCount": row.get::<_, i64>("repeatCount")?,
                        "parentTodoId": row.get::<_, Option<String>>("parentTodoId")?,
                        "projectId": row.get::<_, Option<String>>("projectId")?,
                    });
                    Ok(todo)
                })
                .map_err(|e| e.to_string())?;
            let todos: Result<Vec<Value>, _> = rows.collect();
            todos.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_todo(&self, params: Value) -> Result<Value, String> {
        let now = chrono::Utc::now().to_rfc3339();
        let id = uuid::Uuid::new_v4().to_string();
        self.with_db(|db| {
            db.conn_mut()
                .execute(
                    "INSERT INTO todos (id, text, completed, priority, dueDate, description, markdownDescription, tag, createdAt, updatedAt, orderNum, repeatCount, repeatType, repeatInterval, repeatEndDate, projectId) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 0, ?10, ?11, ?12, ?13)",
                    params![
                        id,
                        params["text"].as_str().unwrap_or(""),
                        params["priority"].as_str().unwrap_or("medium"),
                        params["dueDate"].as_str().filter(|s| !s.is_empty()).unwrap_or(""),
                        params["description"].as_str().unwrap_or(""),
                        params.get("markdownDescription").and_then(|v| v.as_str()),
                        params["tag"].as_str().unwrap_or(""),
                        now,
                        now,
                        params.get("repeatType").and_then(|v| v.as_str()).filter(|s| !s.is_empty()),
                        params.get("repeatInterval").and_then(|v| v.as_i64()),
                        params.get("repeatEndDate").and_then(|v| v.as_str()).filter(|s| !s.is_empty()),
                        params.get("projectId").and_then(|v| v.as_str()).filter(|s| !s.is_empty()),
                    ],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id, "text": params["text"], "createdAt": now}))
    }

    /// Create the next instance of a recurring todo when the original is completed.
    /// Computes the next dueDate based on repeatType/repeatInterval, copies content,
    /// links via parentTodoId, and respects repeatEndDate.
    pub async fn create_repeat_instance(&self, todo_id: &str) -> Result<Value, String> {
        use chrono::{Datelike, Duration, NaiveDate};

        // Read the original todo's fields
        let orig = self.with_db(|db| {
            db.conn()
                .query_row(
                    "SELECT text, priority, dueDate, description, markdownDescription, tag, projectId, repeatType, repeatInterval, repeatEndDate FROM todos WHERE id = ?1",
                    params![todo_id],
                    |row| {
                        Ok(json!({
                            "text": row.get::<_, String>("text").unwrap_or_default(),
                            "priority": row.get::<_, String>("priority").unwrap_or_else(|_| "medium".into()),
                            "dueDate": row.get::<_, Option<String>>("dueDate").unwrap_or(None),
                            "description": row.get::<_, String>("description").unwrap_or_default(),
                            "markdownDescription": row.get::<_, Option<String>>("markdownDescription").unwrap_or(None),
                            "tag": row.get::<_, Option<String>>("tag").unwrap_or(None),
                            "projectId": row.get::<_, Option<String>>("projectId").unwrap_or(None),
                            "repeatType": row.get::<_, Option<String>>("repeatType").unwrap_or(None),
                            "repeatInterval": row.get::<_, Option<i64>>("repeatInterval").unwrap_or(None),
                            "repeatEndDate": row.get::<_, Option<String>>("repeatEndDate").unwrap_or(None),
                        }))
                    },
                )
                .map_err(|e| e.to_string())
        })?;

        let repeat_type = orig["repeatType"].as_str().unwrap_or("");
        if repeat_type.is_empty() {
            return Ok(json!({"skipped": "no repeatType"}));
        }
        let interval = orig["repeatInterval"].as_i64().unwrap_or(1).max(1);

        // Compute next due date. Base off existing dueDate if present, else today.
        let base_date = orig["dueDate"].as_str()
            .and_then(|s| NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok())
            .unwrap_or_else(|| chrono::Utc::now().date_naive());

        let next_date: NaiveDate = match repeat_type {
            "daily" => base_date + Duration::days(interval),
            "weekly" => base_date + Duration::days(7 * interval),
            "monthly" => {
                let total_month0 = (base_date.year() as i64) * 12 + (base_date.month0() as i64) + interval;
                let ny = (total_month0.div_euclid(12)) as i32;
                let nm0 = total_month0.rem_euclid(12) as u32;
                NaiveDate::from_ymd_opt(ny, nm0 + 1, base_date.day())
                    .or_else(|| NaiveDate::from_ymd_opt(ny, nm0 + 1, 28))
                    .unwrap_or(base_date)
            }
            "yearly" => NaiveDate::from_ymd_opt(base_date.year() + interval as i32, base_date.month(), base_date.day())
                .unwrap_or(base_date),
            "custom" => base_date + Duration::days(interval),
            _ => base_date + Duration::days(1),
        };

        // Respect repeatEndDate
        if let Some(end_str) = orig["repeatEndDate"].as_str() {
            if let Ok(end_date) = NaiveDate::parse_from_str(&end_str[..end_str.len().min(10)], "%Y-%m-%d") {
                if next_date > end_date {
                    return Ok(json!({"stopped": "past repeatEndDate"}));
                }
            }
        }

        let now = chrono::Utc::now().to_rfc3339();
        let new_id = uuid::Uuid::new_v4().to_string();
        let next_due = next_date.format("%Y-%m-%d").to_string();
        let rt = repeat_type.to_string();

        self.with_db(|db| {
            db.conn_mut()
                .execute(
                    "INSERT INTO todos (id, text, completed, priority, dueDate, description, markdownDescription, tag, createdAt, updatedAt, orderNum, repeatCount, repeatType, repeatInterval, repeatEndDate, parentTodoId, projectId) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 0, ?10, ?11, ?12, ?13, ?14)",
                    params![
                        new_id,
                        orig["text"].as_str().unwrap_or(""),
                        orig["priority"].as_str().unwrap_or("medium"),
                        next_due,
                        orig["description"].as_str().unwrap_or(""),
                        orig["markdownDescription"].as_str(),
                        orig["tag"].as_str(),
                        now,
                        now,
                        rt,
                        interval,
                        orig["repeatEndDate"].as_str(),
                        todo_id,
                        orig["projectId"].as_str().filter(|s| !s.is_empty()),
                    ],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;

        Ok(json!({"id": new_id, "parentTodoId": todo_id, "dueDate": next_due}))
    }



    pub async fn update_todo(&self, params: Value) -> Result<Value, String> {
        let id = params["id"].as_str().unwrap_or("").to_string();
        if id.is_empty() {
            return Err("update_todo: missing id".to_string());
        }
        let now = chrono::Utc::now().to_rfc3339();
        self.with_db(|db| {
            // PATCH 语义：只更新请求中提供的字段，避免误清空未传字段
            let mut sets: Vec<String> = Vec::new();
            let mut vals: Vec<Option<String>> = Vec::new();

            if let Some(v) = params.get("text").and_then(|v| v.as_str()) {
                sets.push(format!("text = ?{}", sets.len() + 1));
                vals.push(Some(v.to_string()));
            }
            if let Some(v) = params.get("completed") {
                // 兼容布尔与 0/1 数字，避免 "1" 等真值被误判为 false
                let completed = v.as_bool().unwrap_or_else(|| v.as_i64().map(|n| n != 0).unwrap_or(false));
                sets.push(format!("completed = ?{}", sets.len() + 1));
                vals.push(Some(if completed { "1" } else { "0" }.to_string()));
                sets.push(format!("completedAt = ?{}", sets.len() + 1));
                vals.push(if completed { Some(now.clone()) } else { None });
            }
            if let Some(v) = params.get("priority").and_then(|v| v.as_str()) {
                sets.push(format!("priority = ?{}", sets.len() + 1));
                vals.push(Some(v.to_string()));
            }
            if let Some(v) = params.get("dueDate").and_then(|v| v.as_str()) {
                sets.push(format!("dueDate = ?{}", sets.len() + 1));
                vals.push(Some(v.to_string()));
            }
            if let Some(v) = params.get("description").and_then(|v| v.as_str()) {
                sets.push(format!("description = ?{}", sets.len() + 1));
                vals.push(Some(v.to_string()));
            }
            if let Some(v) = params.get("markdownDescription") {
                sets.push(format!("markdownDescription = ?{}", sets.len() + 1));
                vals.push(v.as_str().filter(|s| !s.is_empty()).map(|s| s.to_string()));
            }
            if let Some(v) = params.get("tag").and_then(|v| v.as_str()) {
                sets.push(format!("tag = ?{}", sets.len() + 1));
                vals.push(Some(v.to_string()));
            }
            if let Some(v) = params.get("orderNum") {
                sets.push(format!("orderNum = ?{}", sets.len() + 1));
                vals.push(Some(v.as_i64().map(|n| n.to_string()).unwrap_or_else(|| "0".to_string())));
            }
            if let Some(v) = params.get("projectId") {
                // 原版清空项目传 null / Lite 传 ""；统一落 NULL 而不是空串，
                // 与「无项目」语义一致（分组逻辑按空视为无项目，但库里应为 NULL）。
                if v.is_null() || v.as_str().map(|s| s.is_empty()).unwrap_or(false) {
                    sets.push(format!("projectId = ?{}", sets.len() + 1));
                    vals.push(None);
                } else if let Some(s) = v.as_str() {
                    sets.push(format!("projectId = ?{}", sets.len() + 1));
                    vals.push(Some(s.to_string()));
                }
            }

            if sets.is_empty() {
                return Err("update_todo: no fields to update".to_string());
            }
            sets.push(format!("updatedAt = ?{}", sets.len() + 1));
            vals.push(Some(now));

            let sql = format!(
                "UPDATE todos SET {} WHERE id = ?{}",
                sets.join(", "),
                sets.len() + 1
            );
            vals.push(Some(id.clone()));
            let param_refs: Vec<&dyn ToSql> = vals.iter().map(|v| v as &dyn ToSql).collect();
            db.conn_mut()
                .execute(&sql, param_refs.as_slice())
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    pub async fn delete_todo(&self, id: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("DELETE FROM todos WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    /// 批量删除多条待办。`ids` 为空时返回 0。
    /// 下沉自 tauri/todos.rs::delete_many（原为 GUI 内联 SQL，批量能力本应属于 core）。
    pub async fn delete_todos_many(&self, ids: Vec<String>) -> Result<Value, String> {
        if ids.is_empty() {
            return Ok(json!({"deleted": 0}));
        }
        let placeholders: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
        let sql = format!("DELETE FROM todos WHERE id IN ({})", placeholders.join(","));
        let deleted = self
            .with_db(|db| {
                db.conn_mut()
                    .execute(&sql, rusqlite::params_from_iter(&ids))
                    .map_err(|e| e.to_string())
            })
            .map_err(|e| e.to_string())?;
        Ok(json!({"deleted": deleted}))
    }

    /// 批量更新待办排序：每项取 `id` + `orderNum`，逐条 `UPDATE ... SET orderNum, updatedAt`。
    /// 下沉自 tauri/todos.rs::update_order（原为 GUI 内联 SQL，批量排序本应属于 core）。
    pub async fn update_todos_order(&self, items: Vec<Value>) -> Result<Value, String> {
        if items.is_empty() {
            return Ok(json!({"updated": 0}));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let mut count = 0;
        for item in &items {
            let id = item["id"].as_str().unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            let order_num = item["orderNum"].as_i64().unwrap_or(0);
            let affected = self
                .with_db(|db| {
                    db.conn_mut()
                        .execute(
                            "UPDATE todos SET orderNum = ?1, updatedAt = ?2 WHERE id = ?3",
                            params![order_num, now, id],
                        )
                        .map_err(|e| e.to_string())
                })
                .map_err(|e| e.to_string())?;
            count += affected;
        }
        Ok(json!({"updated": count}))
    }

    /// 导出待办为 CSV 文本（表头：id,text,completed,priority,createdAt,dueDate）。
    ///
    /// GUI(tauri/commands/data_backup.rs::export_csv) 与 CLI(cli/commands/backup.rs::ExportCsv)
    /// 曾各写一份完全相同的拼接逻辑，统一收敛到 core。
    pub async fn export_todos_csv(&self) -> Result<String, String> {
        let todos = self.get_all_todos().await?;
        let todos = todos.as_array().cloned().unwrap_or_default();
        let mut csv = String::from("id,text,completed,priority,createdAt,dueDate\n");
        for todo in &todos {
            let id = todo.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let text = todo.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let completed = todo
                .get("completed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let priority = todo.get("priority").and_then(|v| v.as_str()).unwrap_or("");
            let created = todo.get("createdAt").and_then(|v| v.as_str()).unwrap_or("");
            let due = todo.get("dueDate").and_then(|v| v.as_str()).unwrap_or("");
            let text_escaped = text.replace('"', "\"\"");
            csv.push_str(&format!(
                "{},\"{}\",{},{},{},{}\n",
                id, text_escaped, completed, priority, created, due
            ));
        }
        Ok(csv)
    }

    // ============ Subtasks ============

    pub async fn get_subtasks_for_todo(&self, todo_id: &str) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT * FROM subtasks WHERE todoId = ?1 ORDER BY createdAt")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![todo_id], |row| {
                    let completed: i64 = row.get("completed")?;
                    Ok(json!({
                        "id": row.get::<_, String>("id")?,
                        "todoId": row.get::<_, String>("todoId")?,
                        "text": row.get::<_, String>("text")?,
                        "description": row.get::<_, String>("description")?,
                        "completed": completed == 1,
                        "createdAt": row.get::<_, String>("createdAt")?,
                    }))
                })
                .map_err(|e| e.to_string())?;
            let subtasks: Result<Vec<Value>, _> = rows.collect();
            subtasks.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_subtask(&self, params: Value) -> Result<Value, String> {
        let now = chrono::Utc::now().to_rfc3339();
        // ★ 主键与 completed 都必须尊重调用方传入值（CLAUDE.md 第 4 条）。
        //
        // 原先此处**无条件** `uuid::new_v4()`，且 SQL 里把 completed **硬编码为 0**，
        // 造成两个静默失效（2026-10-14 实测）：
        //
        // ① id 被丢弃：前端 `addSubtask` 自己生成 `crypto.randomUUID()` 并
        //    `subtasks.value.push(newSubtask)`（用**那个** id），于是内存对象的
        //    id ≠ 库中行的 id → 之后按该 id 勾选/编辑/删除子任务**全部静默 no-op**
        //    （`UPDATE ... WHERE id = ?` 匹配 0 行，不报错、不提示）。
        //    实测：传 `id: "MY_OWN_ID_12345"` → 落库变成另一个 UUID。
        //
        // ② completed 被丢弃：实测传 `completed: true` → 存成 false。
        //
        // 与 `add_nginx_preset` 同一范式：**传空才兜底生成**，非空沿用调用方 id。
        let caller_id = params["id"].as_str().unwrap_or("").trim().to_string();
        let id = if caller_id.is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            caller_id
        };
        let completed = params["completed"].as_bool().unwrap_or(false);
        let todo_id = params["todoId"].as_str().unwrap_or("").to_string();
        let text = params["text"].as_str().unwrap_or("").to_string();
        let description = params["description"].as_str().unwrap_or("").to_string();
        self.with_db(|db| {
            db.conn_mut()
                .execute(
                    // ⚠️ 必须显式写 `updatedAt`：老库（真实数据目录实测）的
                    //   `subtasks.updatedAt` 是 **NOT NULL 且无默认值**，
                    //   不写它 INSERT 会报
                    //     `NOT NULL constraint failed: subtasks.updatedAt`
                    //   （即便已迁移补上 `description` 也过不去）。
                    //   现行 DDL 给该列带了 `DEFAULT ''`，所以两边都兼容。
                    "INSERT INTO subtasks (id, todoId, text, description, completed, createdAt, updatedAt) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![id, todo_id, text, description, completed as i64, now, now],
                )
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        // 返回**完整记录**（同 `add_note` 的教训：前端会把它直接塞进列表，
        // 字段不全会让后续读取到 undefined）
        Ok(json!({
            "id": id,
            "todoId": todo_id,
            "text": text,
            "description": description,
            "completed": completed,
            "createdAt": now,
        }))
    }

    pub async fn update_subtask(&self, params: Value) -> Result<Value, String> {
        let id = params["id"].as_str().unwrap_or("").to_string();
        if id.is_empty() {
            return Err("update_subtask: missing id".to_string());
        }

        // ★ **PATCH 语义** —— 与 `update_todo` 保持一致（CLAUDE.md 明确写着
        //   "update_todo 只更新请求中提供的字段，不会误清空未传字段"）。
        //
        // 原实现是**整行覆盖**：
        //     UPDATE subtasks SET text=?2, description=?3, completed=?4
        //   配 `params["text"].as_str().unwrap_or("")`
        // 于是**任何调用方漏传 text，就会把子任务文本静默清空**。
        //
        // 实测踩到（2026-10-15，CLI 端到端烟测）：
        //   `stool subtask complete <id>` 完成后，库里该子任务 text=''，
        //   内容永久丢失。CLI 原先"照抄 add 的全字段形状"传了 text:""，
        //   而我把 CLI 改成只传 `{id, completed}` 之后**仍然被清空** ——
        //   因为根因在 core 不在调用方。
        //
        // 按 CLAUDE.md 第 19 条（护栏/规则要下移到汇聚点）：
        // 修在 core 这一层，才能同时保护 GUI / CLI / Web / 未来调用方。
        // GUI（`useTodos.updateSubtask`）每次都传完整对象，改成 PATCH
        // 后行为不变；漏传字段的调用方从此安全。
        // 与 `update_todo` 同款：动态拼 SET，用位置参数按序绑定。
        let mut sets: Vec<&str> = Vec::new();
        let mut vals: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(v) = params.get("text").and_then(|v| v.as_str()) {
            sets.push("text = ?");
            vals.push(Box::new(v.to_string()));
        }
        if let Some(v) = params.get("description").and_then(|v| v.as_str()) {
            sets.push("description = ?");
            vals.push(Box::new(v.to_string()));
        }
        if let Some(v) = params.get("completed") {
            // 兼容布尔与 0/1（与 update_todo 同款处理，避免 "1" 被误判为 false）
            let completed = v
                .as_bool()
                .unwrap_or_else(|| v.as_i64().map(|n| n != 0).unwrap_or(false));
            sets.push("completed = ?");
            vals.push(Box::new(if completed { 1i64 } else { 0i64 }));
        }

        // 什么都没传就什么都不改（不是"把所有字段清空"）
        if sets.is_empty() {
            return Ok(json!({"id": id}));
        }

        let sql = format!(
            "UPDATE subtasks SET {} WHERE id = ?",
            sets.join(", ")
        );
        vals.push(Box::new(id.clone()));
        self.with_db(move |db| {
            db.conn_mut()
                .execute(&sql, rusqlite::params_from_iter(vals.iter().map(|b| b.as_ref())))
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    pub async fn delete_subtask(&self, id: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("DELETE FROM subtasks WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"id": id}))
    }

    /// 按子任务完成度回写父任务的完成状态。
    ///
    /// 前端 `SubtaskList.vue` 在**新增/删除/勾选子任务后**都会调用它
    /// （`updateTodoCompletion()`），因此它必须存在。
    ///
    /// ## 为什么补这个实现
    ///
    /// 该方法此前**三端都没有**：`webserver/src/events.rs` 把
    /// `update_todo_completion_based_on_subtasks` 列进了「写操作名单」，
    /// 但**没有任何 dispatch 分支**，Tauri 的 `generate_handler!` 里也没有，
    /// core 更没有对应函数 —— 即只登记了分类、漏了实现。
    /// 实测调用即报「Web 端暂未实现命令」，表现为
    /// **删除子任务后弹「更新任务完成状态」错误**。
    /// （与 Kanban 同型：命令名到处出现，实现一处都没有。）
    ///
    /// ## 语义
    ///
    /// - **没有任何子任务时不改父任务状态**，返回 `false`。
    ///   这点很关键：若按「所有子任务都完成（空集为真）」的字面逻辑，
    ///   删掉最后一个子任务就会**把父任务自动标记为完成**，属于错误行为。
    /// - 有子任务时：全部完成 → 父任务完成；否则父任务未完成。
    /// - 返回 `allCompleted`，供前端决定是否广播「子任务全部完成」事件。
    pub async fn update_todo_completion_based_on_subtasks(
        &self,
        todo_id: &str,
    ) -> Result<Value, String> {
        let todo_id = todo_id.to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let all_completed = self
            .with_db(move |db| -> Result<bool, String> {
                let conn = db.conn_mut();
                let (total, done): (i64, i64) = conn
                    .query_row(
                        "SELECT COUNT(*), COALESCE(SUM(completed), 0) FROM subtasks WHERE todoId = ?1",
                        params![todo_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .map_err(|e| e.to_string())?;
                // 无子任务：不动父任务，避免「删掉最后一个子任务就把父任务标记完成」
                if total == 0 {
                    return Ok(false);
                }
                let complete = done == total;
                conn.execute(
                    "UPDATE todos SET completed = ?1, updatedAt = ?2 WHERE id = ?3",
                    params![complete as i64, now, todo_id],
                )
                .map_err(|e| e.to_string())?;
                Ok(complete)
            })
            .map_err(|e| e.to_string())?;
        Ok(json!({ "allCompleted": all_completed }))
    }

    // ============ Tags ============

    pub async fn get_all_tags(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let mut stmt = db
                .conn()
                .prepare("SELECT DISTINCT tag FROM todos WHERE tag != '' ORDER BY tag")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| Ok(row.get::<_, String>("tag")?))
                .map_err(|e| e.to_string())?;
            let tags: Result<Vec<String>, _> = rows.collect();
            tags.map_err(|e| e.to_string())
        });
        Ok(json!(result?))
    }

    pub async fn add_tag(&self, name: &str) -> Result<Value, String> {
        Ok(json!({"name": name}))
    }

    pub async fn delete_tag(&self, name: &str) -> Result<Value, String> {
        self.with_db(|db| {
            db.conn_mut()
                .execute("UPDATE todos SET tag = '' WHERE tag = ?1", params![name])
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({"name": name}))
    }

    // ============ Settings ============
}

#[cfg(test)]
mod subtask_completion_tests {
    //! `update_todo_completion_based_on_subtasks` 的语义契约。
    //!
    //! 回归背景（2026-10-14）：该命令**三端都没有实现** ——
    //! `webserver/src/events.rs` 把它列进了「写操作名单」，但没有
    //! dispatch 分支、Tauri 没注册、core 没函数。
    //! 实测删除子任务后弹「Web 端暂未实现命令」错误。
    //!
    //! 同时锁住一条容易写错的边界：**没有子任务时不得改父任务状态**。

    use crate::logic::CoreService;
    use serde_json::json;

    fn svc(dir: &std::path::Path) -> crate::logic::CoreService {
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        CoreService::new(db, dir.to_path_buf())
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("todo_sub_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// 建父任务并**返回它真实的 id**。
    ///
    /// ⚠️ 不能传固定 id 然后按那个 id 查：`add_todo` 会**无条件自生成主键**
    /// （CLAUDE.md 第 4 条记录的同一族缺陷），于是"按 t1 查"永远查不到，
    /// `todo_completed` 恒返回 false ——
    /// 我第一版就因此写出了一条**假通过**的用例（断言 false 恰好蒙对），
    /// 正是第 18 条警告的情形。这里显式取返回值里的 id，杜绝该陷阱。
    async fn seed_todo(s: &CoreService, _label: &str) -> String {
        let r = s
            .add_todo(json!({ "text": "父任务", "completed": false }))
            .await
            .unwrap();
        let id = r["id"].as_str().unwrap_or("").to_string();
        assert!(!id.is_empty(), "seed 的父任务应拿到非空 id");
        id
    }

    async fn add_sub(s: &CoreService, id: &str, todo_id: &str, completed: bool) {
        s.add_subtask(json!({
            "id": id, "todoId": todo_id, "text": "子", "completed": completed
        }))
        .await
        .unwrap();
    }

    async fn todo_completed(s: &CoreService, id: &str) -> bool {
        let all = s.get_all_todos().await.unwrap();
        all.as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .map(|t| t["completed"].as_bool().unwrap_or(false))
            .unwrap_or(false)
    }

    #[tokio::test]
    async fn all_subtasks_done_marks_parent_completed() {
        let d = tmp("all");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;
        add_sub(&s, "s1", &t1, true).await;
        add_sub(&s, "s2", &t1, true).await;

        let r = s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();
        assert_eq!(r["allCompleted"], json!(true));
        assert!(todo_completed(&s, &t1).await, "子任务全完成时父任务应标记完成");
    }

    #[tokio::test]
    async fn partial_completion_leaves_parent_incomplete() {
        let d = tmp("partial");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;
        add_sub(&s, "s1", &t1, true).await;
        add_sub(&s, "s2", &t1, false).await;

        let r = s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();
        assert_eq!(r["allCompleted"], json!(false));
        assert!(!todo_completed(&s, &t1).await, "尚有未完成子任务时父任务不应完成");
    }

    /// ★ 最容易写错的边界：删掉最后一个子任务后**不能**把父任务自动完成。
    ///
    /// 若按「所有子任务都完成」的字面逻辑，空集会被判为真（vacuous truth），
    /// 于是「删光子任务」= 「父任务完成」—— 这是错误行为。
    #[tokio::test]
    async fn no_subtasks_must_not_touch_parent() {
        let d = tmp("empty");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;

        // 先有一条已完成子任务，使父任务被置为完成
        add_sub(&s, "s1", &t1, true).await;
        s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();
        assert!(todo_completed(&s, &t1).await, "前置条件：父任务应已被置为完成");

        // 删掉唯一的子任务后再算一次
        s.delete_subtask("s1").await.unwrap();
        let r = s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();

        assert_eq!(r["allCompleted"], json!(false), "无子任务时应返回 false");
        assert!(
            todo_completed(&s, &t1).await,
            "无子任务时**不得**改动父任务状态（删光子任务不能等于完成，也不该把它改回未完成）"
        );
    }

    /// 未完成 → 全部勾选后应转为完成（前端勾选子任务的真实路径）。
    #[tokio::test]
    async fn completing_remaining_subtask_completes_parent() {
        let d = tmp("toggle");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;
        add_sub(&s, "s1", &t1, false).await;

        s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();
        assert!(!todo_completed(&s, &t1).await, "前置条件：有未完成子任务时父任务不该完成");

        // 勾选该子任务
        s.update_subtask(json!({ "id": "s1", "completed": true })).await.unwrap();
        let r = s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();
        assert_eq!(r["allCompleted"], json!(true));
        assert!(todo_completed(&s, &t1).await);
    }

    /// ★ `add_subtask` 必须尊重调用方的 id 与 completed（本会话第 4 次踩到同一族缺陷）。
    ///
    /// 原先 id 无条件自生成、completed 在 SQL 里硬编码 0，
    /// 而前端 `SubtaskList.vue` 会 `subtasks.value.push(newSubtask)` 用自己的 id，
    /// 于是内存 id ≠ 库中 id → 后续按该 id 勾选/编辑/删除**静默 no-op**。
    #[tokio::test]
    async fn add_subtask_honors_caller_id_and_completed() {
        let d = tmp("subfields");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;

        let r = s
            .add_subtask(json!({
                "id": "MY_OWN_ID_12345", "todoId": &t1, "text": "子", "completed": true
            }))
            .await
            .unwrap();

        assert_eq!(r["id"], json!("MY_OWN_ID_12345"), "调用方给的 id 不能被丢弃");
        assert_eq!(r["completed"], json!(true), "completed 不能被硬编码为 false");
        // 返回值形状要完整（前端会直接塞进列表）
        for f in ["id", "todoId", "text", "completed", "createdAt"] {
            assert!(r.get(f).is_some(), "add_subtask 返回缺少 {} 字段", f);
        }

        // 落库核对（不是只看返回值）
        let subs = s.get_subtasks_for_todo(&t1).await.unwrap();
        let row = subs.as_array().unwrap().iter().find(|x| x["id"] == "MY_OWN_ID_12345");
        assert!(row.is_some(), "按调用方 id 应能查到该行");
        assert_eq!(row.unwrap()["completed"], json!(true));
    }

    /// id 传空时才兜底生成（不能反过来强制覆盖调用方的 id）。
    #[tokio::test]
    async fn add_subtask_generates_id_only_when_empty() {
        let d = tmp("subid");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;
        let r = s
            .add_subtask(json!({ "id": "", "todoId": &t1, "text": "子" }))
            .await
            .unwrap();
        let id = r["id"].as_str().unwrap();
        assert!(!id.is_empty() && !id.contains("::"), "空 id 应生成非空主键，实际: {}", id);
    }

    /// 只统计**本任务**的子任务（别把别人的算进来）。
    #[tokio::test]
    async fn other_todos_subtasks_are_not_counted() {
        let d = tmp("isolate");
        let s = svc(&d);
        let t1 = seed_todo(&s, "t1").await;
        let t2 = seed_todo(&s, "t2").await;
        add_sub(&s, "s1", &t1, true).await;
        add_sub(&s, "s2", &t2, false).await; // 属于另一个任务

        let r = s.update_todo_completion_based_on_subtasks(&t1).await.unwrap();
        assert_eq!(r["allCompleted"], json!(true), "不应被其它任务的未完成子任务影响");
        assert!(todo_completed(&s, &t1).await);
        assert!(!todo_completed(&s, &t2).await, "t2 不应被改动");
    }
}

#[cfg(test)]
mod nullable_tag_tests {
    //! `tag` 列可空，读取端必须容错。
    //!
    //! 回归背景（2026-10-14 实测）：`todos.tag` 的 DDL 是裸 `TEXT`
    //! （无 NOT NULL、无 DEFAULT），而 `get_all_todos` 按 `String` 读它。
    //! 只要库里有一行 `tag IS NULL`，**整个待办列表**就报
    //!   `Invalid column type Null at index: 7, name: tag`
    //! 而完全无法读取 —— 一条脏数据摧毁整个功能。
    //!
    //! NULL 的正常来源：备份导入、手工修数据、外部工具写入
    //! （应用自身的 `add_todo` 总写非空串，所以日常用不出来）。

    use crate::logic::CoreService;

    fn svc(dir: &std::path::Path) -> crate::logic::CoreService {
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        CoreService::new(db, dir.to_path_buf())
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("todo_nulltag_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[tokio::test]
    async fn null_tag_does_not_break_the_whole_list() {
        let d = tmp("one");
        let s = svc(&d);
        s.add_todo(serde_json::json!({ "text": "正常任务", "tag": "work" }))
            .await
            .unwrap();

        // 直接写入一行 tag 为 NULL 的脏数据（模拟导入/外部写入）
        s.with_db(|db| {
            db.conn_mut()
                .execute(
                    "INSERT INTO todos (id,text,completed,priority,dueDate,description,createdAt,updatedAt,tag)
                     VALUES ('dirty','脏数据',0,'medium','','','2026-01-01','2026-01-01',NULL)",
                    [],
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();

        // 关键：列表必须仍能读出来（修复前这里直接 Err）
        let all = s.get_all_todos().await.expect("有一行 tag NULL 不应让整个列表失败");
        let arr = all.as_array().unwrap();
        assert_eq!(arr.len(), 2, "两行都应返回");
        let dirty = arr.iter().find(|t| t["id"] == "dirty").expect("脏数据行也应返回");
        assert_eq!(dirty["tag"], serde_json::json!(""), "NULL 应降级为空串");
        let ok = arr.iter().find(|t| t["id"] != "dirty").unwrap();
        assert_eq!(ok["tag"], serde_json::json!("work"), "正常行的 tag 不应被影响");
    }
}

#[cfg(test)]
mod subtask_patch_semantics_tests {
    //! `update_subtask` 必须是 **PATCH 语义**（与 `update_todo` 一致）。
    //!
    //! ## 缺陷（2026-10-15，CLI 端到端烟测发现）
    //!
    //! 原实现是**整行覆盖**：
    //!
    //!     UPDATE subtasks SET text=?2, description=?3, completed=?4 WHERE id=?1
    //!     ... params["text"].as_str().unwrap_or("")
    //!
    //! → **任何调用方漏传 `text`，子任务文本就被静默清空**。
    //!
    //! 实测破坏路径：`stool subtask complete <id>` 之后库里 `text=''`，
    //! 内容永久丢失。CLI 原先还额外"照抄 add 的全字段形状"显式传 `text: ""`；
    //! 但**把 CLI 改成只传 `{id, completed}` 之后仍然被清空** ——
    //! 因为根因在 core，不在调用方。
    //!
    //! 同批还发现 `stool todo complete` / `todo uncomplete` 会
    //! **整条清空任务**（text/tag/dueDate/description → 空，priority 重置为
    //! medium）—— 那两个是 CLI 侧传了全字段，已单独修。
    //!
    //! 按 CLAUDE.md 第 19 条：规则要修在**汇聚点**（core），
    //! 才能同时保护 GUI / CLI / Web / 未来调用方。

    // `CoreService` 定义在 `crate::service`（本文件只 impl 它），
    // `super::*` 不含该名字 —— 我第一版漏了这行，导致一批 E0425/E0433。
    use crate::logic::CoreService;
    use crate::db::Database;
    use serde_json::json;

    fn svc(name: &str) -> CoreService {
        let d = std::env::temp_dir().join(format!("subpatch_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let db = Database::new(&d.join("t.db")).unwrap();
        CoreService::new(db, d)
    }

    async fn seed(s: &CoreService) -> (String, String) {
        let t = s
            .add_todo(json!({"text": "父任务", "priority": "high"}))
            .await
            .unwrap();
        let tid = t["id"].as_str().unwrap().to_string();
        let st = s
            .add_subtask(json!({"todoId": tid, "text": "子任务X", "description": "子描述"}))
            .await
            .unwrap();
        let sid = st["id"].as_str().unwrap().to_string();
        (tid, sid)
    }

    /// ★ 核心回归：只传 `id` + `completed`，**不得动 text / description**。
    #[tokio::test]
    async fn completing_subtask_does_not_wipe_text() {
        let s = svc("wipe");
        let (tid, sid) = seed(&s).await;

        s.update_subtask(json!({"id": sid, "completed": true}))
            .await
            .unwrap();

        let list = s.get_subtasks_for_todo(&tid).await.unwrap();
        let row = &list.as_array().unwrap()[0];
        assert_eq!(
            row["text"], json!("子任务X"),
            "只改 completed 不该动 text —— 原实现会清空（实测 text=''）"
        );
        assert_eq!(
            row["description"], json!("子描述"),
            "只改 completed 不该动 description"
        );
        assert_eq!(row["completed"], json!(true), "completed 应已置真");
    }

    /// 传 text 时仍要能改（PATCH 不是"忽略 text"）。
    #[tokio::test]
    async fn explicit_text_still_updates() {
        let s = svc("explicit");
        let (tid, sid) = seed(&s).await;
        s.update_subtask(json!({"id": sid, "text": "改过的文本"}))
            .await
            .unwrap();
        let list = s.get_subtasks_for_todo(&tid).await.unwrap();
        assert_eq!(list.as_array().unwrap()[0]["text"], json!("改过的文本"));
    }

    /// 一个字段都不传 → 不改任何东西（而不是"全清空"）。
    #[tokio::test]
    async fn empty_patch_changes_nothing() {
        let s = svc("empty");
        let (tid, sid) = seed(&s).await;
        s.update_subtask(json!({"id": sid})).await.unwrap();
        let list = s.get_subtasks_for_todo(&tid).await.unwrap();
        let row = &list.as_array().unwrap()[0];
        assert_eq!(row["text"], json!("子任务X"), "空 PATCH 不该清空 text");
        assert_eq!(row["description"], json!("子描述"), "空 PATCH 不该清空 description");
    }

    /// 缺 id 要明确报错，而不是"更新了 0 行"静默成功。
    #[tokio::test]
    async fn missing_id_errors() {
        let s = svc("noid");
        let r = s.update_subtask(json!({"completed": true})).await;
        assert!(r.is_err(), "缺 id 应报错（原实现会静默更新 0 行并返回成功）");
    }

    /// 对照组：`update_todo` 的 PATCH 语义必须同样成立
    /// （它是既有正确实现，此处防将来被"改成整行覆盖"而无人察觉）。
    #[tokio::test]
    async fn update_todo_is_also_patch() {
        let s = svc("todopatch");
        let t = s
            .add_todo(json!({"text": "重要任务", "priority": "high", "tag": "finance"}))
            .await
            .unwrap();
        let tid = t["id"].as_str().unwrap().to_string();

        s.update_todo(json!({"id": tid, "completed": true}))
            .await
            .unwrap();

        let all = s.get_all_todos().await.unwrap();
        let row = all
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == json!(tid))
            .unwrap();
        assert_eq!(row["text"], json!("重要任务"), "只改 completed 不该清空 text");
        assert_eq!(row["priority"], json!("high"), "不该把 priority 重置成 medium");
        assert_eq!(row["tag"], json!("finance"), "不该清空 tag");
        assert_eq!(row["completed"], json!(true));

        // markdownDescription 可写入与清空，同时不丢失其他字段
        s.update_todo(json!({"id": tid, "markdownDescription": "# 标题\n- 项"}))
            .await
            .unwrap();
        let all = s.get_all_todos().await.unwrap();
        let row = all.as_array().unwrap().iter().find(|r| r["id"] == json!(tid)).unwrap();
        assert_eq!(row["markdownDescription"], json!("# 标题\n- 项"));
        assert_eq!(row["text"], json!("重要任务"));
        s.update_todo(json!({"id": tid, "markdownDescription": ""}))
            .await
            .unwrap();
        let all = s.get_all_todos().await.unwrap();
        let row = all.as_array().unwrap().iter().find(|r| r["id"] == json!(tid)).unwrap();
        assert!(row["markdownDescription"].is_null(), "空串清空 markdownDescription 应写 NULL");
    }

    /// 项目清空时 Lite 传 ""、原版传 null：都应落 NULL，而不是空串。
    #[tokio::test]
    async fn todo_project_id_empty_or_null_stored_as_null() {
        let s = svc("projectnull");
        let t = s
            .add_todo(json!({"text": "无项目任务", "projectId": ""}))
            .await
            .unwrap();
        let tid = t["id"].as_str().unwrap().to_string();
        let all = s.get_all_todos().await.unwrap();
        let row = all.as_array().unwrap().iter().find(|r| r["id"] == json!(tid)).unwrap();
        assert!(row["projectId"].is_null(), "空串 projectId 入库应为 NULL");

        let t2 = s.add_todo(json!({"text": "有项目任务", "projectId": "p1"})).await.unwrap();
        let tid2 = t2["id"].as_str().unwrap().to_string();
        s.update_todo(json!({"id": tid2, "projectId": ""})).await.unwrap();
        let all = s.get_all_todos().await.unwrap();
        let row = all.as_array().unwrap().iter().find(|r| r["id"] == json!(tid2)).unwrap();
        assert!(row["projectId"].is_null(), "清空项目（空串）应写 NULL");

        s.update_todo(json!({"id": tid2, "projectId": "p2"})).await.unwrap();
        s.update_todo(json!({"id": tid2, "projectId": null})).await.unwrap();
        let all = s.get_all_todos().await.unwrap();
        let row = all.as_array().unwrap().iter().find(|r| r["id"] == json!(tid2)).unwrap();
        assert!(row["projectId"].is_null(), "清空项目（null）应写 NULL");
    }
}
