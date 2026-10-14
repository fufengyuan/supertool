//! AI 助手「技能」的存储操作 —— 三端共用的汇聚点。
//!
//! ## 为什么下沉（CLAUDE.md 第 19 条）
//!
//! 这 5 个操作的实现原先只在 `tauri/src/assistant/commands.rs`，
//! 但它们**没有任何 Tauri 依赖**（纯 SQLite 读写 + 少量校验）。
//! 而 Web 的「设置 → AI 模型 → 技能」页在浏览器里可达，
//! 2026-10-14 全页面巡检发现它把
//! 「读取技能失败：Web 端暂未实现命令: assistant_list_skills」
//! 直接显示给用户。
//!
//! 若只在 Web 手抄一份，save 里的校验（名称/提示词非空、
//! builtin 以库内现值为准、新技能自动生成 id）就会**两处漂移** ——
//! 且 builtin 防篡改这条是安全语义，抄错即成漏洞。

use serde_json::{json, Value};

use crate::db::assistant_skills::{self, AssistantSkill};
use crate::logic::CoreService;

impl CoreService {
    pub async fn assistant_list_skills(&self) -> Result<Value, String> {
        let skills = self
            .db_read(|conn| assistant_skills::list_skills(conn).map_err(|e| e.to_string()))?
            .map_err(|e| e.to_string())?;
        serde_json::to_value(&skills).map_err(|e| e.to_string())
    }

    /// 新建/保存技能。builtin 标记以库内现值为准（前端不可篡改）；
    /// 新技能自动生成 id；名称与提示词不得为空。
    pub async fn assistant_save_skill(&self, skill: Value) -> Result<Value, String> {
        let mut s: AssistantSkill =
            serde_json::from_value(skill).map_err(|e| format!("解析技能失败: {e}"))?;
        if s.id.trim().is_empty() {
            s.id = format!("skill-{}", chrono::Utc::now().timestamp_millis());
        }
        s.name = s.name.trim().to_string();
        if s.name.is_empty() {
            return Err("技能名称不能为空".to_string());
        }
        if s.prompt.trim().is_empty() {
            return Err("技能提示词不能为空".to_string());
        }
        s.builtin = self
            .db_read(|conn| {
                assistant_skills::get_skill(conn, &s.id)
                    .map(|opt| opt.map(|e| e.builtin).unwrap_or(false))
                    .map_err(|e| e.to_string())
            })?
            .map_err(|e| e.to_string())?;
        self.db_write(|conn| {
            assistant_skills::save_skill(conn, &s).map_err(|e| e.to_string())
        })?
        .map_err(|e| e.to_string())?;
        Ok(json!({ "ok": true, "id": s.id }))
    }

    pub async fn assistant_delete_skill(&self, id: &str) -> Result<Value, String> {
        let n = self
            .db_write(|conn| {
                assistant_skills::delete_skill(conn, id).map_err(|e| e.to_string())
            })?
            .map_err(|e| e.to_string())?;
        Ok(json!({ "ok": n > 0 }))
    }

    /// 切换启用状态。独立于 save：**不得**影响内置技能的版本号，
    /// 否则会阻断后续内置文案升级。
    pub async fn assistant_set_skill_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<Value, String> {
        let n = self
            .db_write(|conn| {
                assistant_skills::set_skill_enabled(conn, id, enabled)
                    .map_err(|e| e.to_string())
            })?
            .map_err(|e| e.to_string())?;
        Ok(json!({ "ok": n > 0 }))
    }

    /// 恢复内置技能默认文案（用户自建技能不受影响）。
    pub async fn assistant_reset_builtin_skills(&self) -> Result<Value, String> {
        self.db_write(|conn| {
            assistant_skills::reset_builtin_skills(conn).map_err(|e| e.to_string())
        })?
        .map_err(|e| e.to_string())?;
        self.assistant_list_skills().await
    }
}

#[cfg(test)]
mod assistant_skills_ops_tests {
    //! 用**应用真实的 Database::new** 验证技能 CRUD
    //! （CLAUDE.md 第 21 条：测试建库必须走真实初始化）。

    use crate::logic::CoreService;

    /// 按项目既有范式构造：`Database::new`（真实建表）+ tempdir。
    /// ⚠️ 别写成想当然的 `new_in_memory()` —— 那个构造器**不存在**
    /// （我第一版就这么写了，编译立刻抓到）。
    fn service() -> (CoreService, tempfile::TempDir) {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::new(&tmp.path().join("t.db")).unwrap();
        (CoreService::new(db, tmp.path().to_path_buf()), tmp)
    }

    #[tokio::test]
    async fn save_list_delete_roundtrip_with_builtin_protection() {
        let (svc, _tmp) = service();

        // 新建（不传 id → 自动生成）
        // ⚠️ `id: ""` 是**前端真实行为**（`AssistantSkillsSettings.vue` 的
        //    `id: form.value.id || ''`），必须照此构造。
        //    `AssistantSkill.id` 是 `String` 且**没有** `#[serde(default)]`，
        //    所以缺 `id` 键会在反序列化阶段就报 "missing field `id`"，
        //    根本走不到下面"空 id 则生成"的分支 —— 我第一版测试就漏了这个键，
        //    得到的报错一度让我误以为原实现有死代码。
        let created = svc
            .assistant_save_skill(serde_json::json!({
                "id": "", "name": "probe", "prompt": "do probe", "description": "",
                "keywords": "[]", "tools": "[]", "guideIds": "", "enabled": true,
            }))
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("skill-"), "应自动生成 id，实际 {}", id);

        // 列表能查到
        let listed = svc.assistant_list_skills().await.unwrap();
        let arr = listed.as_array().unwrap();
        assert!(arr.iter().any(|s| s["id"] == created["id"]));

        // builtin 防篡改：把 builtin 传成 true 也**不会**生效（以库内现值为准）
        let tampered = svc
            .assistant_save_skill(serde_json::json!({
                "id": id, "name": "probe2", "prompt": "x", "builtin": true,
                "keywords": "[]", "tools": "[]", "guideIds": "", "enabled": true,
            }))
            .await
            .unwrap();
        assert_eq!(tampered["id"], id);
        let listed2 = svc.assistant_list_skills().await.unwrap();
        let row = listed2
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == created["id"])
            .unwrap();
        assert_eq!(
            row["builtin"], false,
            "新建技能的 builtin 不得被前端改成 true（防篡改）"
        );

        // 校验：名称为空必须报错
        let bad = svc
            .assistant_save_skill(serde_json::json!({ "id": "", "name": "  ", "prompt": "x" }))
            .await;
        assert!(bad.is_err(), "空名称应报错");
        let bad2 = svc
            .assistant_save_skill(serde_json::json!({ "id": "", "name": "x", "prompt": " " }))
            .await;
        assert!(bad2.is_err(), "空提示词应报错");

        // 删除
        let del = svc.assistant_delete_skill(&id).await.unwrap();
        assert_eq!(del["ok"], true);
        let listed3 = svc.assistant_list_skills().await.unwrap();
        assert!(!listed3
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == created["id"]));
    }
}
