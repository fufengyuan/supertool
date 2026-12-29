//! M8 AI 会话历史持久化到独立 `<Lite 数据目录>/lite_ai_sessions.db`（不存 API Key）。

use crate::ai_state::ChatMessageItem;
use rusqlite::{Connection, params};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionMeta {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
}

pub struct AiSessionStore {
    conn: Connection,
}

impl AiSessionStore {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let conn = Connection::open(dir.join("lite_ai_sessions.db")).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ai_sessions (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL DEFAULT '新会话',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ai_messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL,
                payload TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ai_messages_session ON ai_messages(session_id, id);",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self { conn })
    }

    pub fn create_session(&self, title: &str) -> Result<SessionMeta, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let title = title.trim();
        let title = if title.is_empty() { "新会话" } else { title };
        self.conn
            .execute(
                "INSERT INTO ai_sessions (id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, title, now, now],
            )
            .map_err(|e| e.to_string())?;
        Ok(SessionMeta {
            id,
            title: title.to_string(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionMeta>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, created_at, updated_at FROM ai_sessions ORDER BY updated_at DESC, id DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(SessionMeta {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    created_at: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    #[allow(dead_code)]
    pub fn rename_session(&self, id: &str, title: &str) -> Result<(), String> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "UPDATE ai_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
                params![title.trim(), now, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_session(&mut self, id: &str) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM ai_messages WHERE session_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM ai_sessions WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn load_messages(&self, session_id: &str) -> Result<Vec<ChatMessageItem>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT payload FROM ai_messages WHERE session_id = ?1 ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![session_id], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let text = row.map_err(|e| e.to_string())?;
            out.push(serde_json::from_str::<ChatMessageItem>(&text).map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn save_messages(&mut self, session_id: &str, messages: &[ChatMessageItem]) -> Result<(), String> {
        let now = chrono::Utc::now().to_rfc3339();
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM ai_messages WHERE session_id = ?1", params![session_id])
            .map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare("INSERT INTO ai_messages (session_id, payload, created_at) VALUES (?1, ?2, ?3)")
                .map_err(|e| e.to_string())?;
            for m in messages {
                let payload = serde_json::to_string(m).map_err(|e| e.to_string())?;
                stmt.execute(params![session_id, payload, now])
                    .map_err(|e| e.to_string())?;
            }
        }
        // 标题取首条用户消息前 20 字
        if let Some(first_user) = messages.iter().find(|m| m.role == crate::ai_state::MessageRole::User) {
            let title: String = first_user.text.chars().take(20).collect();
            if !title.trim().is_empty() {
                tx.execute(
                    "UPDATE ai_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
                    params![title.trim(), now, session_id],
                )
                .map_err(|e| e.to_string())?;
            }
        } else {
            tx.execute(
                "UPDATE ai_sessions SET updated_at = ?1 WHERE id = ?2",
                params![now, session_id],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }
}

    #[allow(dead_code)]
    pub fn title_from_first_user(messages: &[ChatMessageItem]) -> String {
    messages
        .iter()
        .find(|m| m.role == crate::ai_state::MessageRole::User)
        .map(|m| m.text.chars().take(20).collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "新会话".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_state::{ToolCallItem, ToolCallStatus};

    #[test]
    fn sessions_and_messages_persist_across_reopen_and_delete_cascades() {
        let dir = std::env::temp_dir().join(format!("lite-m8-ai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sid = {
            let mut store = AiSessionStore::open(&dir).unwrap();
            let meta = store.create_session("新会话").unwrap();
            let mut assistant = ChatMessageItem::assistant();
            assistant.text = "根据结果总结".into();
            assistant.streaming = false;
            assistant.tool_calls.push(ToolCallItem {
                id: "call_1".into(),
                name: "list_todos".into(),
                arguments: "{}".into(),
                status: ToolCallStatus::Confirmed { preview: "3 条待办".into() },
                is_demo: false,
            });
            let msgs = vec![ChatMessageItem::user("查看待办并总结"), assistant];
            store.save_messages(&meta.id, &msgs).unwrap();
            meta.id
        };
        {
            let mut store = AiSessionStore::open(&dir).unwrap();
            let sessions = store.list_sessions().unwrap();
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].title, "查看待办并总结");
            let msgs = store.load_messages(&sid).unwrap();
            assert_eq!(msgs.len(), 2);
            assert_eq!(msgs[1].tool_calls[0].status, ToolCallStatus::Confirmed { preview: "3 条待办".into() });
            assert_eq!(title_from_first_user(&msgs), "查看待办并总结");
            store.delete_session(&sid).unwrap();
            assert!(store.list_sessions().unwrap().is_empty());
            assert!(store.load_messages(&sid).unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
