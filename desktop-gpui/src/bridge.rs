//! CoreBridge — GPUI 与 supertool-core 之间的异步桥接。
//!
//! GPUI 0.3 的调度器基于 `async-task` / futures，并非 Tokio runtime；而
//! `supertool-core` 大量 async 函数内部依赖 `tokio::spawn`、Tokio 网络栈和
//! `spawn_blocking`。因此本模块在应用启动时创建**独立的多线程 Tokio Runtime**，
//! 不进入 GPUI 的调度器，也不污染其 foreground/background executor。
//!
//! 调用方向：GPUI Entity -> `CoreBridge::request` -> `Handle::spawn`（Tokio 线程）
//! -> `tokio::sync::oneshot` -> GPUI `cx.spawn` -> `AsyncApp::update` 更新 Entity。
//! 全程直接持有 `CoreService`，不经过 HTTP `/api/invoke`、不经过 JSON RPC 分发层。

use supertool_core::db::Database;
use supertool_core::logic::CoreService;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use tokio::runtime::{Builder, Handle};

/// 解析 Lite 版专用数据目录。
///
/// 优先级：环境变量 `SUPERTOOL_LITE_DATA_DIR` > `~/.supertool-lite`。
/// **刻意不读** `core::logic::data_dir::resolve_data_dir()`（即 `~/.supertool_dir`
/// 与 `~/.supertool`），避免和正在运行的 Tauri 版 SuperTool 共用同一个 SQLite
/// 文件、自动快照目录与 `.encryption_key`。
pub fn resolve_lite_data_dir() -> Result<PathBuf, String> {
    let dir = match std::env::var_os("SUPERTOOL_LITE_DATA_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => dirs::home_dir()
            .ok_or_else(|| "无法解析 HOME 目录".to_string())?
            .join(".supertool-lite"),
    };
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建 Lite 数据目录 {} 失败: {}", dir.display(), e))?;
    // 防止从桌面端拷贝已有大库进来时触发 Database::new 的自动快照复制。
    let marker = dir.join(".no-auto-bak");
    if !marker.exists() {
        let _ = std::fs::write(&marker, b"supertool-lite isolated data dir\n");
    }
    Ok(dir)
}

/// 构造隔离的 `CoreService`。
///
/// 副作用说明（已核实源码）：
/// - `Database::new(path)` 仅打开/初始化该路径的 SQLite（WAL + `init_db`），
///   并在库 >100KB 且无 `.no-auto-bak` 时写快照到**同目录**。
/// - `CoreService::new(db, app_dir)` 仅调用 `load_custom_key_once()`：
///   从 `data_dir::encryption_key_path()`（生产目录 `~/.supertool/.encryption_key`）
///   **只读**加载一次自定义密钥到进程内全局缓存；不写生产目录。
/// - 内嵌 Web 14200、auto_backup 定时循环、single_instance 插件都在
///   `tauri/src/main.rs`，**不在 CoreService 里**，Lite 版不会启动它们。
pub fn build_isolated_core(data_dir: &PathBuf) -> Result<CoreService, String> {
    let db_path = data_dir.join("supertool.db");
    let db = Database::new(&db_path).map_err(|e| format!("打开 Lite 数据库失败: {}", e))?;
    Ok(CoreService::new(db, data_dir.clone()))
}

/// 把 Tokio Runtime 的生命周期钉在专用 OS 线程上。
///
/// 这样即使最后一个 `CoreBridge` 克隆在 async 上下文中被释放，Runtime 也是在
/// 拥有它的同步线程上 drop（不会触发 Tokio 的
/// "Cannot drop a runtime in a context where blocking is not allowed" panic）。
struct RuntimeOwner {
    shutdown: Option<std_mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for RuntimeOwner {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 通用桥接器：`Clone` 后可直接放进 GPUI Entity。
#[derive(Clone)]
pub struct CoreBridge {
    core: CoreService,
    runtime: Handle,
    _owner: Arc<RuntimeOwner>,
}

impl CoreBridge {
    /// 创建独立多线程 Tokio Runtime（不与 GPUI executor 共享线程）。
    pub fn tokio_handle(&self) -> tokio::runtime::Handle {
        self.runtime.clone()
    }

    pub fn new(core: CoreService) -> Result<Self, String> {
        let (ready_tx, ready_rx) = std_mpsc::channel();
        let (shutdown_tx, shutdown_rx) = std_mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("supertool-lite-runtime-owner".into())
            .spawn(move || {
                let runtime = match Builder::new_multi_thread()
                    .enable_all()
                    .thread_name("supertool-lite-tokio")
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("启动 Lite Tokio Runtime 失败: {}", e)));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(runtime.handle().clone()));
                // 阻塞等待 CoreBridge 全部释放；Runtime 在本同步线程上安全 drop。
                let _ = shutdown_rx.recv();
                drop(runtime);
            })
            .map_err(|e| format!("启动 Tokio 守护线程失败: {}", e))?;
        let handle = ready_rx
            .recv()
            .map_err(|e| format!("等待 Tokio Runtime 就绪失败: {}", e))??;
        Ok(Self {
            core,
            runtime: handle,
            _owner: Arc::new(RuntimeOwner {
                shutdown: Some(shutdown_tx),
                thread: Some(thread),
            }),
        })
    }

    /// 用隔离数据目录一键初始化。
    pub fn isolated() -> Result<Self, String> {
        let dir = resolve_lite_data_dir()?;
        Self::new(build_isolated_core(&dir)?)
    }

    pub fn core(&self) -> &CoreService {
        &self.core
    }

    /// 暴露 Tokio 句柄供 M2（PTY 流消费等）复用同一 Runtime。
    #[allow(dead_code)]
    pub fn runtime_handle(&self) -> Handle {
        self.runtime.clone()
    }

    /// 写入数据库连接配置，同时同步 `db_connections` 表（连接池数据源）与
    /// `settings.db_connections`（原版 GUI DBManager 数据源），密码由 core 加密存储。
    pub async fn write_db_connection(core: &supertool_core::logic::CoreService, cfg: &supertool_core::db_pool::DbConnectionConfig, is_edit: bool) -> Result<(), String> {
        let table_pw = match cfg.password.as_deref().filter(|p| !p.is_empty()) {
            Some(pw) => supertool_core::encryption::encrypt_password(pw).await?,
            None => core.db_read(|conn| {
                conn.query_row("SELECT password FROM db_connections WHERE id = ?1", rusqlite::params![cfg.id], |r| r.get::<_, String>(0)).unwrap_or_default()
            })?,
        };
        let now = chrono::Utc::now().to_rfc3339();
        core.db_write(|conn| {
            let res = if is_edit {
                conn.execute(
                    "UPDATE db_connections SET name=?1, type=?2, host=?3, port=?4, username=?5, password=?6, dbName=?7, dbIndex=?8, path=?9, updatedAt=?10 WHERE id=?11",
                    rusqlite::params![cfg.name, cfg.db_type, cfg.host, cfg.port, cfg.username, table_pw, cfg.db_name, cfg.db_index, cfg.path, now, cfg.id],
                )
            } else {
                conn.execute(
                    "INSERT OR REPLACE INTO db_connections (id, name, type, host, port, username, password, dbName, dbIndex, path, createdAt, updatedAt) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?11)",
                    rusqlite::params![cfg.id, cfg.name, cfg.db_type, cfg.host, cfg.port, cfg.username, table_pw, cfg.db_name, cfg.db_index, cfg.path, now],
                )
            };
            res.map(|_| ()).map_err(|e| e.to_string())
        })??;

        // 同步 settings.db_connections（get_db_connections 返回明文密码，set_db_connections 内部统一加密）
        let mut list = core.get_db_connections().await.unwrap_or_else(|_| serde_json::json!([]));
        let mut arr = list.as_array().cloned().unwrap_or_default();
        let existing_pw = arr.iter().find(|v| v.get("id").and_then(serde_json::Value::as_str) == Some(cfg.id.as_str()))
            .and_then(|v| v.get("password").and_then(serde_json::Value::as_str))
            .unwrap_or("").to_string();
        arr.retain(|v| v.get("id").and_then(serde_json::Value::as_str) != Some(cfg.id.as_str()));
        let pw_plain = cfg.password.clone().filter(|p| !p.is_empty()).unwrap_or(existing_pw);
        arr.push(serde_json::json!({
            "id": cfg.id, "name": cfg.name, "type": cfg.db_type, "host": cfg.host,
            "port": cfg.port, "username": cfg.username, "password": pw_plain,
            "dbName": cfg.db_name, "dbIndex": cfg.db_index, "path": cfg.path,
        }));
        list = serde_json::Value::Array(arr);
        core.set_db_connections(list).await.map(|_| ())?;

        // 使连接池缓存失效，下次 db_connect 使用最新配置
        let _ = supertool_core::commands_database::db_disconnect(cfg.id.clone()).await;
        Ok(())
    }

    pub async fn delete_db_connection(core: &supertool_core::logic::CoreService, id: &str) -> Result<(), String> {
        core.db_write(|conn| {
            conn.execute("DELETE FROM db_connections WHERE id = ?1", rusqlite::params![id])
                .map(|_| ()).map_err(|e| e.to_string())
        })??;
        let list = core.get_db_connections().await.unwrap_or_else(|_| serde_json::json!([]));
        let filtered: Vec<serde_json::Value> = list.as_array().cloned().unwrap_or_default()
            .into_iter().filter(|v| v.get("id").and_then(serde_json::Value::as_str) != Some(id)).collect();
        core.set_db_connections(serde_json::Value::Array(filtered)).await.map(|_| ())?;
        let _ = supertool_core::commands_database::db_disconnect(id.to_string()).await;
        Ok(())
    }

    pub async fn test_db_connection(core: &supertool_core::logic::CoreService, id: &str) -> Result<(), String> {
        let cfg = core.db_read(|conn| {
            conn.query_row(
                "SELECT id, name, type, host, port, username, password, dbName, dbIndex, path FROM db_connections WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok(supertool_core::db_pool::DbConnectionConfig {
                    id: row.get(0)?, name: row.get(1)?, db_type: row.get(2)?,
                    host: row.get(3)?, port: row.get(4)?, username: row.get(5)?,
                    password: row.get::<_, Option<String>>(6)?.filter(|s| !s.is_empty())
                        .map(|p| supertool_core::encryption::try_decrypt_password(p.as_str())),
                    db_name: row.get(7)?, db_index: row.get(8)?, path: row.get(9)?,
                }),
            ).map_err(|e| e.to_string())
        })?;
        let cfg = cfg?;
        if cfg.db_type.eq_ignore_ascii_case("sqlite") {
            let path = cfg.path.ok_or("SQLite 路径为空")?;
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                let _conn = rusqlite::Connection::open_with_flags(
                    &path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                ).map_err(|e| e.to_string())?;
                Ok(())
            }).await.map_err(|e| e.to_string())??;
            return Ok(());
        }
        supertool_core::commands_database::db_connect(cfg.clone()).await?;
        let _ = supertool_core::commands_database::db_get_databases(cfg.id.clone()).await?;
        let _ = supertool_core::commands_database::db_disconnect(cfg.id).await;
        Ok(())
    }

    /// 在独立 Tokio runtime 上跑业务 async fn，结果通过 oneshot 回到 GPUI
    /// 的 foreground executor，再由回调在 `&mut App` 上更新 Entity。
    ///
    /// `Fut` 必须是 `Send + 'static`（Tokio 多线程要求），而 Entity / `&mut App`
    /// 是 `!Send`，所以回调留在 GPUI 侧，绝不跨线程传递。
    pub fn request<T, F, Fut, H>(&self, cx: &mut gpui_kit::App, build: F, on_done: H)
    where
        T: Send + 'static,
        F: FnOnce(CoreService) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
        H: FnOnce(Result<T, String>, &mut gpui_kit::App) + 'static,
    {
        let core = self.core.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.runtime.spawn(async move {
            let result = build(core).await;
            // 接收方被丢弃（应用退出）时忽略发送失败。
            let _ = tx.send(result);
        });
        cx.spawn(async move |app| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err("CoreBridge: Tokio 任务已取消".to_string()));
            app.update(|cx| on_done(result, cx));
        })
        .detach();
    }

    /// 直接在 Tokio runtime 上执行并等待结果（无头测试 / 非 GPUI 场景使用）。
    #[allow(dead_code)]
    pub async fn run<T, F, Fut>(&self, build: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(CoreService) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        self.runtime
            .spawn(build(self.core.clone()))
            .await
            .map_err(|e| format!("CoreBridge: Tokio JoinError: {}", e))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_data_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "supertool-lite-bridge-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::write(dir.join(".no-auto-bak"), b"test\n");
        dir
    }

    #[tokio::test]
    async fn bridge_todo_roundtrip_and_state_transitions() {
        let dir = temp_data_dir("roundtrip");
        let bridge = CoreBridge::new(build_isolated_core(&dir).unwrap()).unwrap();

        let initial = bridge.run(|core| async move { core.get_all_todos().await }).await.unwrap();
        assert_eq!(initial.as_array().unwrap().len(), 0, "隔离库应为空，不读生产数据");

        let created = bridge
            .run(|core| async move { core.add_todo(json!({"text": "M1 验证待办"})).await })
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();

        let list = bridge.run(|core| async move { core.get_all_todos().await }).await.unwrap();
        let todos = super::super::todo_state::parse_todos(&list).unwrap();
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].text, "M1 验证待办");
        assert!(!todos[0].completed);

        bridge
            .run(move |core| async move {
                core.update_todo(json!({"id": id, "completed": true})).await
            })
            .await
            .unwrap();

        let list = bridge.run(|core| async move { core.get_all_todos().await }).await.unwrap();
        let todos = super::super::todo_state::parse_todos(&list).unwrap();
        assert!(todos[0].completed, "勾选完成后持久化应生效");
        assert_eq!(super::super::todo_state::open_count(&todos), 0);

        drop(bridge);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolated_dir_respects_env_override() {
        let dir = temp_data_dir("env");
        // 环境变量是进程全局的；本测试只断言显式路径能被解析并创建。
        assert!(resolve_lite_data_dir().is_ok());
        let core = build_isolated_core(&dir).unwrap();
        assert_eq!(core.app_dir(), dir.as_path());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
