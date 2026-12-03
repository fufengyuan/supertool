/// LAN 协作 Commands（core 版） — 全部绑定到实际 LanService 方法和 DB 查询。
/// GUI（tauri 薄壳）与 webserver 共享同一份业务实现。
use crate::lan::LanService;
use std::process::Command;
use std::sync::{Arc, Mutex};
use crate::db::lan;
use crate::lan_emitter::CallbackEmitter;

use std::sync::OnceLock;
static LAN_SERVICE: OnceLock<Arc<Mutex<Option<LanService>>>> = OnceLock::new();
static LAN_DB_PATH: OnceLock<String> = OnceLock::new();

#[allow(dead_code)]
pub fn init_lan_service(
    _db_conn: Arc<Mutex<rusqlite::Connection>>,
) -> Arc<Mutex<Option<LanService>>> {
    LAN_SERVICE
        .get_or_init(|| Arc::new(Mutex::new(None)))
        .clone()
}

pub fn init_lan_service_with_db(db_path: &str) -> Result<(), String> {
    LAN_SERVICE.get_or_init(|| Arc::new(Mutex::new(None)));
    LAN_DB_PATH
        .set(db_path.to_string())
        .map_err(|_| "DB path already set".to_string())
}

/// 核心常驻：Web 端 / CLI 在进程内懒加载一个 LAN 节点。
/// 打开 DB 读取/创建 user 身份，初始化 LanService，注入默认 emitter（可后续 set_emitter 覆盖）。
/// return = LAN_SERVICE 的 Arc 引用。
pub fn init_lan_node_from_db(
    default_user_name: Option<&str>,
) -> Result<Arc<Mutex<Option<LanService>>>, String> {
    let db_path = LAN_DB_PATH.get().ok_or("LAN DB path not set")?;
    let conn = rusqlite::Connection::open(db_path)
        .map_err(|e| format!("打开数据库失败: {}", e))?;

    let user_id = match lan::get_lan_setting(&conn, "my_user_id") {
        Ok(Some(id)) => id,
        Ok(None) => {
            let id = format!("user_{}", uuid::Uuid::new_v4().simple());
            if let Err(e) = lan::save_lan_setting(&conn, "my_user_id", &id) {
                log::warn!("[LAN] 保存 my_user_id 失败: {}", e);
            }
            id
        }
        Err(e) => return Err(format!("读取 my_user_id 失败: {}", e)),
    };
    let user_name = match lan::get_lan_setting(&conn, "my_user_name") {
        Ok(Some(name)) => name,
        Ok(None) => {
            let name = default_user_name
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    hostname::get()
                        .map(|h| h.to_string_lossy().to_string())
                        .unwrap_or_else(|_| "User".to_string())
                });
            if let Err(e) = lan::save_lan_setting(&conn, "my_user_name", &name) {
                log::warn!("[LAN] 保存 my_user_name 失败: {}", e);
            }
            name
        }
        Err(e) => return Err(format!("读取 my_user_name 失败: {}", e)),
    };

    let db_conn = Arc::new(Mutex::new(conn));
    let lan = LanService::new(user_id, user_name, db_conn);
    let svc = LAN_SERVICE.get_or_init(|| Arc::new(Mutex::new(None))).clone();
    let mut guard = svc
        .lock()
        .map_err(|e| format!("LAN 锁获取失败: {}", e))?;
    if guard.is_none() {
        *guard = Some(lan);
    }
    drop(guard);
    Ok(svc)
}

pub fn get_lan_service() -> Option<Arc<Mutex<Option<LanService>>>> {
    LAN_SERVICE.get().cloned()
}

/// 桌面端启动兜底（auto_start）：初始化节点 + 启动 + 失败后台自动重连。
/// emitter 由调用方在启动前通过 set_lan_emitter 注入（tauri 壳传 app.emit 转发）。
pub fn auto_start_lan_core(default_user_name: Option<&str>) -> Result<(), String> {
    // Check if already running
    if let Some(svc) = get_lan_service() {
        if let Ok(guard) = svc.lock() {
            if guard.is_some() {
                log::info!("[LAN] Already running, skip auto-start");
                return Ok(());
            }
        }
    }

    let svc = init_lan_node_from_db(default_user_name)?;

    let svc2 = svc.clone();
    let result = {
        let guard = svc.lock().map_err(|e| format!("Lock error: {}", e))?;
        match guard.as_ref() {
            Some(service) => service.ensure_running(),
            None => Ok(()),
        }
    };

    match result {
        Ok(()) => {
            log::info!("[LAN] auto_start_lan_core: success");
            Ok(())
        }
        Err(e) => {
            // 启动失败（端口占用/网络未就绪/TCC 等）不放弃：进入后台自动重连，
            // 每 10 秒重试一次，直到启动成功（对应"断开后自动重连"保障）。
            log::error!("[LAN] auto_start_lan_core: start failed: {}, entering auto-retry loop", e);
            std::thread::spawn(move || {
                let mut attempt = 0u64;
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(10));
                    attempt += 1;
                    match svc2.lock() {
                        Ok(guard) => {
                            if let Some(lan) = guard.as_ref() {
                                match lan.ensure_running() {
                                    Ok(()) => {
                                        log::info!("[LAN] auto-retry: LAN service started (attempt #{})", attempt);
                                        break;
                                    }
                                    Err(err) => {
                                        if attempt % 12 == 0 {
                                            log::warn!(
                                                "[LAN] auto-retry: attempt #{} still failing: {}",
                                                attempt, err
                                            );
                                        }
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
            Ok(())
        }
    }
}

/// Helper: lock the LAN service and run a closure on it.
/// Returns None if LAN service is not initialized (not running).
fn with_lan<F, T>(f: F) -> Option<T>
where
    F: FnOnce(&LanService) -> T,
{
    if let Some(svc) = get_lan_service() {
        let guard = svc.lock().ok()?;
        if let Some(lan) = guard.as_ref() {
            return Some(f(lan));
        }
    }
    None
}

/// Require LAN to be running, otherwise return an error.
fn require_lan() -> Result<Arc<Mutex<Option<LanService>>>, String> {
    get_lan_service().ok_or("LAN 服务未启动".to_string())
}

/// 通用：给 LAN 服务注入 emitter（tauri 壳传 app.emit 转发闭包，Web 传 EventBus 转发闭包）。
pub fn set_lan_emitter<F>(emitter: F) -> Result<(), String>
where
    F: Fn(&str, serde_json::Value) + Send + Sync + 'static,
{
    let svc = get_lan_service().ok_or("LAN 未初始化")?;
    let guard = svc.lock().map_err(|e| format!("Lock error: {}", e))?;
    if let Some(lan) = guard.as_ref() {
        lan.set_emitter(Arc::new(CallbackEmitter::new(emitter)));
        Ok(())
    } else {
        Err("LAN 服务未启动".to_string())
    }
}

/// 静默 emitter（LAN 单例存在但无 UI 层时，仍能运行但事件丢弃）
pub fn ensure_lan_emitter_set() {
    if let Some(svc) = get_lan_service() {
        if let Ok(guard) = svc.lock() {
            if let Some(lan) = guard.as_ref() {
                lan.set_emitter(Arc::new(CallbackEmitter::new(
                    |_event: &str, _payload: serde_json::Value| {},
                )));
            }
        }
    }
}

pub fn lan_get_user_info() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_user_info() called");
    let defaults = serde_json::json!({
        "id": "",
        "name": "",
        "userName": "",
        "avatar": "😀",
    });
    Ok(with_lan(|lan| lan.get_user_info()).unwrap_or(defaults))
}

pub fn lan_start(user_id: String, user_name: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_start() called, user={}", user_name);
    let db_path = LAN_DB_PATH
        .get()
        .ok_or("DB path not set. Call init_lan_service_with_db first.")?;
    let svc = require_lan()?;
    let mut guard = svc.lock().map_err(|e| format!("Lock error: {}", e))?;
    if guard.is_some() {
        return Ok(serde_json::json!({ "success": true, "message": "LAN 已在运行" }));
    }
    let conn = rusqlite::Connection::open(db_path).map_err(|e| format!("打开数据库失败: {}", e))?;
    let db_conn = Arc::new(Mutex::new(conn));
    let lan = LanService::new(user_id, user_name, db_conn);
    if let Err(e) = lan.start() {
        log::error!("[Tauri CMD] LAN start failed: {}", e);
        return Err(format!("LAN 启动失败: {}", e));
    }
    *guard = Some(lan);
    log::info!("[Tauri CMD] LAN service started successfully");
    Ok(serde_json::json!({ "success": true, "message": "LAN 服务已启动" }))
}

pub fn lan_stop() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_stop() called");
    if let Some(svc) = get_lan_service() {
        let mut guard = svc.lock().map_err(|e| format!("Lock error: {}", e))?;
        if let Some(lan) = guard.take() {
            lan.stop();
            return Ok(serde_json::json!({ "success": true, "message": "LAN 服务已停止" }));
        }
    }
    Ok(serde_json::json!({ "success": false, "error": "LAN 服务未启动" }))
}

pub fn lan_set_status(status: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_set_status() called");
    require_lan()?;
    with_lan(|lan| lan.set_status(status));
    Ok(serde_json::json!({ "success": true }))
}

pub fn lan_assign_task(peer_id: String, task: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_assign_task() called, peer={}", peer_id);
    let task_val: serde_json::Value =
        serde_json::from_str(&task).unwrap_or_else(|_| serde_json::json!({ "task": task }));
    require_lan()?;
    let result = with_lan(|lan| match lan.assign_task(&peer_id, &task_val) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_sync_task_status(task_json: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_sync_task_status() called");
    let task_val: serde_json::Value = serde_json::from_str(&task_json)
        .unwrap_or_else(|_| serde_json::json!({ "task": task_json }));
    require_lan()?;
    let result = with_lan(|lan| match lan.broadcast_task_status_change(&task_val) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_refresh_discovery() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_refresh_discovery() called");
    require_lan()?;
    with_lan(|lan| lan.refresh_discovery());
    Ok(serde_json::json!({ "success": true }))
}

/// 保证 LAN 服务在运行（断线/启动失败后的重连兜底）。
/// 服务未初始化时重新走 auto_start 流程；已初始化但停止时 ensure_running 重新拉起。
pub fn lan_start_if_stopped() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_start_if_stopped() called");
    let svc = get_lan_service().ok_or("LAN 未初始化")?;
    let guard = svc.lock().map_err(|e| format!("Lock error: {}", e))?;
    match guard.as_ref() {
        Some(lan) => match lan.ensure_running() {
            Ok(()) => Ok(serde_json::json!({ "success": true, "running": true })),
            Err(e) => {
                log::error!("[Tauri CMD] lan_start_if_stopped: ensure_running failed: {}", e);
                Ok(serde_json::json!({ "success": false, "running": false, "error": e }))
            }
        },
        None => {
            // 服务从未启动成功（启动失败等）——尝试重新初始化节点；上层确保 emitter 已注入
            drop(guard);
            match init_lan_node_from_db(None) {
                Ok(svc) => {
                    ensure_lan_emitter_set();
                    if let Ok(guard) = svc.lock() {
                        if let Some(lan) = guard.as_ref() {
                            if let Err(e) = lan.ensure_running() {
                                log::warn!("[Tauri CMD] lan_start_if_stopped: re-init ensure_running failed: {}", e);
                            }
                        }
                    }
                    Ok(serde_json::json!({ "success": true, "running": false, "retrying": true }))
                }
                Err(e) => {
                    log::warn!("[Tauri CMD] lan_start_if_stopped: re-init failed: {}", e);
                    Ok(serde_json::json!({ "success": false, "running": false, "error": e }))
                }
            }
        }
    }
}

pub fn lan_broadcast_message(message: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_broadcast_message() called");
    require_lan()?;
    let result = with_lan(|lan| match lan.broadcast_message(&message) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_broadcast_task_update(task: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_broadcast_task_update() called");
    let task_val: serde_json::Value =
        serde_json::from_str(&task).unwrap_or_else(|_| serde_json::json!({ "task": task }));
    require_lan()?;
    let result = with_lan(|lan| match lan.broadcast_task_update(&task_val) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_broadcast_task_status_change(task: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_broadcast_task_status_change() called");
    let task_val: serde_json::Value =
        serde_json::from_str(&task).unwrap_or_else(|_| serde_json::json!({ "task": task }));
    require_lan()?;
    let result = with_lan(|lan| match lan.broadcast_task_status_change(&task_val) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_broadcast_task_comment(data: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_broadcast_task_comment() called");
    let data_val: serde_json::Value =
        serde_json::from_str(&data).unwrap_or_else(|_| serde_json::json!({ "data": data }));
    if let Some(peer_id) = data_val.get("peerId").and_then(|v| v.as_str()) {
        require_lan()?;
        let result = with_lan(|lan| match lan.broadcast_task_comment(peer_id, &data_val) {
            Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
            Err(e) => serde_json::json!({ "success": false, "error": e }),
        });
        Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
    } else {
        Err("缺少 peerId".to_string())
    }
}

pub fn lan_broadcast_collaboration_started(data: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_broadcast_collaboration_started() called");
    let data_val: serde_json::Value =
        serde_json::from_str(&data).unwrap_or_else(|_| serde_json::json!({ "data": data }));
    require_lan()?;
    let result = with_lan(|lan| match lan.broadcast_collaboration_started(&data_val) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_broadcast_collaboration_ended(data: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_broadcast_collaboration_ended() called");
    let data_val: serde_json::Value =
        serde_json::from_str(&data).unwrap_or_else(|_| serde_json::json!({ "data": data }));
    require_lan()?;
    let result = with_lan(|lan| match lan.broadcast_collaboration_ended(&data_val) {
        Ok(sent) => serde_json::json!({ "success": true, "data": { "sent": sent } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_get_all_unread_counts(user_id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_all_unread_counts() called");
    require_lan()?;
    let result = with_lan(|lan| {
        let db_conn = lan.get_db_conn();
        if let Ok(conn) = db_conn.lock() {
            match lan::get_all_unread_counts(&conn, &user_id) {
                Ok(counts) => {
                    let data: serde_json::Map<String, serde_json::Value> = counts
                        .into_iter()
                        .map(|(peer_id, peer_name, count)| {
                            (
                                peer_id.clone(),
                                serde_json::json!({
                                    "name": peer_name,
                                    "count": count,
                                }),
                            )
                        })
                        .collect();
                    serde_json::json!({ "success": true, "data": data })
                }
                Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            serde_json::json!({ "success": false, "error": "DB lock failed" })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_get_status() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_status() called");
    let result = with_lan(|lan| {
        serde_json::json!({
            "running": lan.is_running(),
            "status": lan.get_status(),
            // 待重发队列：让界面能显示「还有 N 个在后台重试」
            "retryQueue": lan.get_retry_queue_summary(),
        })
    });
    Ok(result.unwrap_or(serde_json::json!({
        "running": false,
        "status": "stopped",
    })))
}

pub fn lan_get_network_info() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_network_info() called");
    let result = with_lan(|lan| {
        serde_json::json!({
            "address": lan.get_local_ip(),
            "ports": "49152/49154",
            "version": env!("CARGO_PKG_VERSION"),
        })
    });
    Ok(result.unwrap_or(serde_json::json!({
        "address": "",
        "ports": "49152/49154",
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

pub fn lan_get_receive_path() -> Result<String, String> {
    log::info!("[Tauri CMD] lan_get_receive_path() called");
    with_lan(|lan| lan.get_receive_path()).ok_or("LAN 服务未启动".to_string())
}

pub fn lan_get_peers() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_peers() called");
    let peers = with_lan(|lan| lan.get_all_peers()).unwrap_or_default();
    Ok(serde_json::to_value(peers).map_err(|e| e.to_string())?)
}

pub fn lan_set_nick_name(name: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_set_nick_name() called");
    require_lan()?;
    with_lan(|lan| lan.set_nickname(name));
    Ok(serde_json::json!({ "success": true }))
}

pub fn lan_set_avatar(avatar: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_set_avatar() called");
    require_lan()?;
    with_lan(|lan| lan.set_avatar(avatar));
    Ok(serde_json::json!({ "success": true }))
}

pub fn lan_upload_avatar(file_path: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_upload_avatar() called, path={}", file_path);
    require_lan()?;

    use std::fs;
    use std::path::Path;

    // 获取 supertool 数据目录
    let data_dir = crate::logic::data_dir::resolve_data_dir();
    let avatars_dir = data_dir.join("avatars");

    // 创建 avatars 目录
    if !avatars_dir.exists() {
        fs::create_dir_all(&avatars_dir).map_err(|e| e.to_string())?;
    }

    // 读取源文件。先过路径护栏：该命令同样注册在 Web dispatch 且不在
    // requires_admin 名单里，无护栏时可将宿主任意文件（如 SSH 私钥）
    // 复制进 avatars 目录再经头像接口取回（2026-11-26 审查 H3 同类）。
    let safe_source = match crate::lan::validate_local_file_path(&file_path) {
        Ok(p) => p,
        Err(e) => return Ok(serde_json::json!({ "success": false, "error": e })),
    };
    let source_path = Path::new(&safe_source);
    if !source_path.exists() {
        return Err("文件不存在".to_string());
    }

    // 生成目标文件名（使用时间戳 + 原始扩展名）
    let ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png");
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let dest_filename = format!("avatar_{}.{}", timestamp, ext);
    let dest_path = avatars_dir.join(&dest_filename);

    // 复制文件
    fs::copy(&source_path, &dest_path).map_err(|e| e.to_string())?;

    // 返回相对路径（用于存储到数据库）
    let avatar_path = format!("avatar:{}", dest_filename);

    // 更新 avatar
    with_lan(|lan| lan.set_avatar(avatar_path.clone()));

    Ok(serde_json::json!({
        "success": true,
        "data": {
            "path": avatar_path,
            "fullPath": dest_path.to_string_lossy().to_string()
        }
    }))
}

pub fn lan_get_avatar_path(avatar: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_avatar_path() called");

    // 如果是 emoji（短字符串），直接返回
    if avatar.len() <= 4 || !avatar.starts_with("avatar:") {
        return Ok(
            serde_json::json!({ "success": true, "data": { "isEmoji": true, "path": avatar } }),
        );
    }

    // 解析 avatar:filename 格式
    let filename = avatar.strip_prefix("avatar:").unwrap_or(&avatar);
    let data_dir = crate::logic::data_dir::resolve_data_dir();
    let full_path = data_dir.join("avatars").join(filename);

    Ok(serde_json::json!({
        "success": true,
        "data": {
            "isEmoji": false,
            "path": full_path.to_string_lossy().to_string()
        }
    }))
}

pub fn lan_set_receive_path(path: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_set_receive_path() called");
    require_lan()?;
    let result = with_lan(|lan| match lan.set_receive_path(path) {
        Ok(()) => serde_json::json!({ "success": true }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_show_open_dialog_for_dirs() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_show_open_dialog_for_dirs() called");
    Ok(serde_json::json!({
        "success": true,
        "message": "请使用前端 tauri.dialog.open({ directory: true }) 选择目录"
    }))
}

pub fn lan_send_message(peer_id: String, content: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_send_message() called");
    require_lan()?;
    let result = with_lan(|lan| match lan.send_message(&peer_id, &content) {
        // messageId 必须回传：前端用它作为乐观消息的 id，与数据库行保持一致，
        // 否则「发出后回显两条」（本地随机 id + 兜底拉库的数据库行）。
        Ok(message_id) => serde_json::json!({
            "success": true,
            "data": { "sent": true, "messageId": message_id }
        }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_send_file(
    peer_id: String,
    file_path: String,
    file_name: String,
    resume_offset: Option<u64>,
    file_id: Option<String>,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] lan_send_file() called, peer={}, file={}",
        peer_id,
        file_name
    );
    require_lan()?;
    let result = with_lan(|lan| {
        match lan.send_file(
            &peer_id,
            &file_path,
            &file_name,
            resume_offset.unwrap_or(0),
            file_id,
        ) {
            Ok(file_id) => serde_json::json!({ "success": true, "data": { "fileId": file_id } }),
            Err(e) => serde_json::json!({ "success": false, "error": e }),
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_screenshot() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_screenshot() called");
    require_lan()?;
    let result = with_lan(|lan| match lan.screenshot() {
        Ok(path) => serde_json::json!({ "success": true, "data": { "path": path } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_save_temp_file(
    base64_data: String,
    file_name: String,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] lan_save_temp_file() called, file={}",
        file_name
    );
    require_lan()?;
    let result = with_lan(|lan| match lan.save_temp_file(&base64_data, &file_name) {
        Ok(path) => serde_json::json!({ "success": true, "data": { "path": path } }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_load_local_file_as_base64(file_path: String) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] lan_load_local_file_as_base64() called, path={}",
        file_path
    );
    require_lan()?;
    let result = with_lan(|lan| match lan.load_file_as_base64(&file_path) {
        Ok(encoded) => serde_json::json!({ "success": true, "data": encoded }),
        Err(e) => serde_json::json!({ "success": false, "error": e }),
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_open_file(file_path: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_open_file() called, path={}", file_path);
    // 路径护栏：该命令在 Web dispatch 也注册，无护栏时任一登录用户可让宿主
    // 打开任意路径（恶意文件 / 记事本炸弹）。2026-11-26 审查发现。
    let safe = match crate::lan::validate_local_file_path(&file_path) {
        Ok(p) => p,
        Err(e) => return Ok(serde_json::json!({ "success": false, "error": e })),
    };
    let result = if cfg!(target_os = "macos") {
        Command::new("open").arg(&safe).spawn()
    } else {
        Command::new("xdg-open").arg(&safe).spawn()
    };
    match result {
        Ok(_) => Ok(serde_json::json!({ "success": true })),
        Err(e) => Ok(serde_json::json!({ "success": false, "error": e.to_string() })),
    }
}

pub fn lan_open_file_folder(file_path: String) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] lan_open_file_folder() called, path={}",
        file_path
    );
    if let Err(e) = crate::lan::validate_local_file_path(&file_path) {
        return Ok(serde_json::json!({ "success": false, "error": e }));
    }
    let folder_path = std::path::Path::new(&file_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| file_path.clone());
    let result = if cfg!(target_os = "macos") {
        Command::new("open").arg(&folder_path).spawn()
    } else {
        Command::new("xdg-open").arg(&folder_path).spawn()
    };
    match result {
        Ok(_) => Ok(serde_json::json!({ "success": true })),
        Err(e) => Ok(serde_json::json!({ "success": false, "error": e.to_string() })),
    }
}

pub fn lan_get_messages_between(
    user_id1: String,
    user_id2: String,
    limit: usize,
    offset: usize,
) -> Result<serde_json::Value, String> {
    log::info!(
        "[Tauri CMD] lan_get_messages_between() called, user1={}, user2={}",
        user_id1,
        user_id2
    );
    require_lan()?;
    let result = with_lan(|lan| {
        let db_conn = lan.get_db_conn();
        if let Ok(conn) = db_conn.lock() {
            match lan::get_messages_between(&conn, &user_id1, &user_id2, limit, offset) {
                Ok(msgs) => {
                    let data: Vec<serde_json::Value> = msgs
                        .into_iter()
                        .filter_map(|m| match serde_json::to_value(&m) {
                            Ok(v) => Some(v),
                            Err(e) => {
                                log::error!("[LAN] 消息序列化失败（{}）: {}", m.id, e);
                                None
                            }
                        })
                        .collect();
                    serde_json::json!({ "success": true, "data": data })
                }
                Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            serde_json::json!({ "success": false, "error": "DB lock failed" })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_check_network_permission() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_check_network_permission() called");
    use std::net::UdpSocket;

    // 收集本地 IPv4 地址，用于计算定向广播地址（x.y.z.255）
    let local_ips: Vec<std::net::Ipv4Addr> = match get_local_ipv4_addrs() {
        Ok(ips) => ips,
        Err(e) => {
            log::warn!("[lan_check_network_permission] get_local_ipv4_addrs failed: {}", e);
            Vec::new()
        }
    };

    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => {
            log::warn!("[lan_check_network_permission] UDP bind failed: {}", e);
            return Ok(serde_json::json!({ "success": true, "data": { "granted": false, "error": format!("UDP socket bind failed: {}", e), "kind": "bind_failed" } }));
        }
    };
    if let Err(e) = socket.set_broadcast(true) {
        log::warn!("[lan_check_network_permission] set_broadcast failed: {}", e);
    }

    // 候选广播目标：限制广播 + 各网卡的定向广播
    let mut targets: Vec<String> = vec!["255.255.255.255:49152".to_string()];
    for ip in &local_ips {
        let octets = ip.octets();
        // 跳过回环和链路本地
        if octets[0] == 127 || (octets[0] == 169 && octets[1] == 254) {
            continue;
        }
        targets.push(format!("{}.{}.{}.255:49152", octets[0], octets[1], octets[2]));
    }

    let mut last_err: Option<String> = None;
    let mut last_kind: String = "unknown".to_string();
    for addr in &targets {
        match socket.send_to(&[0u8], addr) {
            Ok(_) => {
                log::info!("[lan_check_network_permission] broadcast OK via {}", addr);
                return Ok(serde_json::json!({ "success": true, "data": { "granted": true } }));
            }
            Err(e) => {
                let kind = e.kind();
                log::warn!("[lan_check_network_permission] broadcast to {} failed: {} (kind={:?})", addr, e, kind);
                // 权限拒绝是确定性失败，无需继续尝试
                if kind == std::io::ErrorKind::PermissionDenied {
                    return Ok(serde_json::json!({ "success": true, "data": { "granted": false, "error": format!("Operation not permitted (PermissionDenied): {}", e), "kind": "tcc_blocked" } }));
                }
                last_err = Some(format!("{}", e));
                last_kind = format!("{:?}", kind);
            }
        }
    }

    let err_msg = last_err.unwrap_or_else(|| "UDP broadcast not permitted".to_string());
    Ok(serde_json::json!({ "success": true, "data": { "granted": false, "error": err_msg, "kind": last_kind } }))
}

/// 获取本机所有非回环 IPv4 地址
fn get_local_ipv4_addrs() -> Result<Vec<std::net::Ipv4Addr>, String> {
    use std::process::Command;
    // macOS: ifconfig，Linux: ip addr。优先 ifconfig（macOS 默认有），失败回退 ip
    let out = Command::new("ifconfig").output();
    let text = match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(_) => {
            let o = Command::new("ip").args(["-4", "addr"]).output()
                .map_err(|e| format!("ip addr failed: {}", e))?;
            String::from_utf8_lossy(&o.stdout).to_string()
        }
    };
    let mut ips = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        // ifconfig: "inet 192.168.1.5 netmask ..."
        // ip addr:  "inet 192.168.1.5/24 brd ..."
        if let Some(rest) = trimmed.strip_prefix("inet ") {
            let addr_str = rest.split_whitespace().next().unwrap_or("");
            let addr_clean = addr_str.split('/').next().unwrap_or("");
            if let Ok(ip) = addr_clean.parse::<std::net::Ipv4Addr>() {
                if !ip.is_loopback() && !ip.is_link_local() {
                    ips.push(ip);
                }
            }
        }
    }
    Ok(ips)
}

pub fn lan_get_permission_status() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_permission_status() called");
    use std::net::UdpSocket;

    let (granted, detail) = match UdpSocket::bind("0.0.0.0:0") {
        Ok(socket) => {
            if let Err(e) = socket.set_broadcast(true) {
                log::warn!("[lan_get_permission_status] set_broadcast failed: {}", e);
            }
            match socket.send_to(&[0u8], "255.255.255.255:49152") {
                Ok(_) => ("granted", "UDP broadcast OK".to_string()),
                Err(e) => ("denied", format!("UDP broadcast failed: {}", e)),
            }
        }
        Err(e) => ("denied", format!("UDP bind failed: {}", e)),
    };
    Ok(serde_json::json!({ "success": true, "data": { "status": granted, "detail": detail } }))
}

pub fn lan_get_message_history(
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_message_history() called");
    let limit = limit.unwrap_or(100);
    let offset = offset.unwrap_or(0);
    require_lan()?;
    let result = with_lan(|lan| {
        let db_conn = lan.get_db_conn();
        if let Ok(conn) = db_conn.lock() {
            match lan::get_all_chat_messages(&conn) {
                Ok(msgs) => {
                    let page: Vec<serde_json::Value> = msgs
                        .into_iter()
                        .skip(offset)
                        .take(limit)
                        // 不能 `unwrap_or_default()`：序列化失败会变成 JSON `null`，
                        // 前端把它当一条消息渲染会直接崩。宁可跳过并留日志。
                        .filter_map(|m| match serde_json::to_value(&m) {
                            Ok(v) => Some(v),
                            Err(e) => {
                                log::error!("[LAN] 消息序列化失败（{}）: {}", m.id, e);
                                None
                            }
                        })
                        .collect();
                    serde_json::json!({ "success": true, "data": page })
                }
                Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            let all_history = lan.get_message_history(limit + offset);
            let page: Vec<serde_json::Value> = all_history
                .into_iter()
                .skip(offset)
                .take(limit)
                .filter_map(|m| match serde_json::to_value(&m) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        log::error!("[LAN] 内存消息序列化失败: {}", e);
                        None
                    }
                })
                .collect();
            serde_json::json!({ "success": true, "data": page })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_get_file_transfer_history(
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_file_transfer_history() called");
    let limit = limit.unwrap_or(50);
    let offset = offset.unwrap_or(0);
    require_lan()?;
    let result = with_lan(|lan| {
        let db_conn = lan.get_db_conn();
        if let Ok(conn) = db_conn.lock() {
            match lan::get_all_file_transfers(&conn) {
                Ok(transfers) => {
                    let page: Vec<serde_json::Value> = transfers
                        .into_iter()
                        .skip(offset)
                        .take(limit)
                        .filter_map(|t| match serde_json::to_value(&t) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            log::error!("[LAN] 传输记录序列化失败: {}", e);
                            None
                        }
                    })
                        .collect();
                    serde_json::json!({ "success": true, "data": page })
                }
                Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            let transfers = lan.get_file_transfer_history(limit + offset, offset);
            let data: Vec<serde_json::Value> = transfers
                .into_iter()
                .filter_map(|t| match serde_json::to_value(&t) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            log::error!("[LAN] 传输记录序列化失败: {}", e);
                            None
                        }
                    })
                .collect();
            serde_json::json!({ "success": true, "data": data })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_get_logs(
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_logs() called");
    let limit = limit.unwrap_or(100);
    let offset = offset.unwrap_or(0);
    require_lan()?;
    let result = with_lan(|lan| {
        let all_logs = lan.get_logs(limit + offset);
        let page: Vec<serde_json::Value> = all_logs
            .into_iter()
            .skip(offset)
            .take(limit)
            .filter_map(|e| match serde_json::to_value(&e) {
                Ok(v) => Some(v),
                Err(err) => {
                    log::error!("[LAN] 序列化失败: {}", err);
                    None
                }
            })
            .collect();
        serde_json::json!({ "success": true, "data": page })
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_mark_messages_read(peer_id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_mark_messages_read() called");
    require_lan()?;
    let result = with_lan(|lan| {
        let my_user_id = lan.get_user_id();
        let db_conn = lan.get_db_conn();
        if let Ok(conn) = db_conn.lock() {
            match lan::mark_messages_read(&conn, &my_user_id, &peer_id) {
                Ok(count) => serde_json::json!({ "success": true, "data": { "marked": count } }),
                Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            serde_json::json!({ "success": false, "error": "DB lock failed" })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

pub fn lan_get_unread_count(peer_id: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_unread_count() called");
    require_lan()?;
    let result = with_lan(|lan| {
        let my_user_id = lan.get_user_id();
        let db_conn = lan.get_db_conn();
        if let Ok(conn) = db_conn.lock() {
            match lan::get_unread_count(&conn, &my_user_id, &peer_id) {
                Ok(count) => serde_json::json!({ "success": true, "data": { "count": count } }),
                Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            serde_json::json!({ "success": false, "error": "DB lock failed" })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

/// 读取图片文件并返回 base64 数据（用于前端预览）
pub fn lan_read_image_file(file_path: String) -> Result<serde_json::Value, String> {
    use std::fs;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    
    // 检查文件扩展名，确定 MIME 类型
    let ext = file_path.rsplit('.').next().unwrap_or("").to_lowercase();
    let mime_types = [
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("png", "image/png"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("bmp", "image/bmp"),
        ("svg", "image/svg+xml"),
    ];
    let mime = mime_types
        .iter()
        .find(|(k, _)| k == &ext)
        .map(|(_, v)| *v)
        .unwrap_or("image/jpeg");
    
    // 读取文件。必须先过路径护栏：该命令注册在 Web dispatch 且不在
    // requires_admin 名单里，无护栏时任一登录用户可读宿主任意文件
    // （`~/.ssh/id_rsa`、`supertool.db` 都会被 base64 返回）。2026-11-26 审查 H3。
    let safe = match crate::lan::validate_local_file_path(&file_path) {
        Ok(p) => p,
        Err(e) => return Ok(serde_json::json!({ "success": false, "error": e })),
    };
    let data = match fs::read(&safe) {
        Ok(d) => d,
        Err(e) => return Ok(serde_json::json!({ "success": false, "error": e.to_string() })),
    };
    
    // 转换为 base64
    let base64_str = STANDARD.encode(&data);
    
    log::info!("[LAN] Read image file: {} ({} bytes, mime={})", file_path, data.len(), mime);
    
    Ok(serde_json::json!({
        "success": true,
        "data": {
            "base64": base64_str,
            "mime": mime,
            "size": data.len(),
            "url": format!("data:{};base64,{}", mime, base64_str)
        }
    }))
}

/// 设置局域网用户的备注名（本地存储，不会同步到其他设备）
pub fn lan_set_peer_remark(peer_id: String, remark: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_set_peer_remark() called, peer={}, remark={}", peer_id, remark);
    let result = with_lan(|lan| {
        let key = format!("peer_remark:{}", peer_id);
        if let Ok(conn) = lan.get_db_conn().lock() {
            let trimmed = remark.trim();
            if trimmed.is_empty() {
                // 空备注 = 删除
                let _ = conn.execute("DELETE FROM lan_settings WHERE key = ?1", rusqlite::params![key]);
            } else {
                if let Err(e) = lan::save_lan_setting(&conn, &key, trimmed) {
                    log::warn!("[LAN] 保存设置 {} 失败: {}", key, e);
                }
            }
            serde_json::json!({ "success": true })
        } else {
            serde_json::json!({ "success": false, "error": "数据库锁定失败" })
        }
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": false, "error": "LAN 服务未启动" })))
}

/// 获取所有局域网用户的备注名（返回 { peerId: remark } 映射）
pub fn lan_get_peer_remarks() -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] lan_get_peer_remarks() called");
    let result = with_lan(|lan| {
        let mut remarks = serde_json::Map::new();
        if let Ok(conn) = lan.get_db_conn().lock() {
            // 查询所有 peer_remark: 开头的设置项
            if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM lan_settings WHERE key LIKE 'peer_remark:%'") {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                }) {
                    for row in rows.flatten() {
                        let peer_id = row.0.strip_prefix("peer_remark:").unwrap_or(&row.0).to_string();
                        remarks.insert(peer_id, serde_json::Value::String(row.1));
                    }
                }
            }
        }
        serde_json::json!({ "success": true, "data": { "remarks": remarks } })
    });
    Ok(result.unwrap_or(serde_json::json!({ "success": true, "data": { "remarks": {} } })))
}

// =================== 存储占用与清理 ===================

/// 查看局域网/IM 相关目录的占用情况（**只统计，不删除任何东西**）。
///
/// 为什么要区分 auto_cleanable：`received_files` / `lan_temp` / `im_received` 里
/// 放的是用户真实收发的文件（实测有用户传的微信图片、笔记文档），
/// **绝不能自动删**；只有 `tmp` 与未引用的旧头像是可以安全清理的。
pub fn lan_get_storage_usage() -> Result<serde_json::Value, String> {
    use crate::logic::lan_storage as store;

    let dirs = store::managed_dirs();
    let usages: Vec<store::DirUsage> = dirs
        .iter()
        .map(|(name, path)| {
            let (auto, note) = match *name {
                "received_files" => (false, "局域网收到的文件（用户内容，不会自动删除）"),
                "lan_temp" => (false, "发送文件时的中转副本（可能是唯一副本，不会自动删除）"),
                "im_received" => (false, "IM 收到的文件（用户内容，不会自动删除）"),
                "avatars" => (true, "头像（自动清理未被引用的旧头像）"),
                "tmp" => (true, "程序临时文件（按时间自动清理）"),
                _ => (false, "未知目录"),
            };
            store::dir_usage(name, path, auto, note)
        })
        .collect();

    let total: u64 = usages.iter().map(|u| u.total_bytes).sum();
    let total_files: u64 = usages.iter().map(|u| u.file_count).sum();

    Ok(serde_json::json!({
        "success": true,
        "data": {
            "dirs": usages,
            "totalBytes": total,
            "totalBytesText": store::format_bytes(total),
            "totalFiles": total_files,
        }
    }))
}

/// 执行清理：清 `tmp` 下超龄临时文件 + 未被引用的旧头像。
///
/// **不碰用户内容目录**（received_files / lan_temp / im_received）。
/// `tmp_max_age_hours` 为 0 时表示「全部清理 tmp」（仅对 tmp 生效，仍不碰用户文件）。
pub fn lan_cleanup_storage(tmp_max_age_hours: u64) -> Result<serde_json::Value, String> {
    use crate::logic::lan_storage as store;

    // 收集「仍在引用」的头像文件名：avatar:<userId> → avatar_xxx.jpg
    let keep: Vec<String> = with_lan(|lan| {
        let conn = lan.get_db_conn();
        let Ok(guard) = conn.lock() else {
            return Vec::new();
        };
        let Ok(vals) = crate::db::lan::get_lan_settings_with_prefix(&guard, "avatar:") else {
            return Vec::new();
        };
        // 设置值形如 "avatar:avatar_111.jpg"，取出文件名部分
        vals.into_iter()
            .filter_map(|v| v.strip_prefix("avatar:").map(|s| s.to_string()))
            .collect::<Vec<String>>()
    })
    .unwrap_or_default();

    let dirs = store::managed_dirs();
    let get = |name: &str| {
        dirs.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, p)| p.clone())
            .unwrap_or_default()
    };

    let outcome = store::run_managed_cleanup(
        &get("received_files"),
        &get("lan_temp"),
        &get("im_received"),
        &get("avatars"),
        &get("tmp"),
        &keep,
        tmp_max_age_hours.saturating_mul(3600),
    );

    log::info!(
        "[LAN] 存储清理完成：释放 {}，删除 {} 个文件（tmp {} / 头像 {}）",
        store::format_bytes(outcome.total_freed_bytes),
        outcome.tmp_cleanup.removed_files + outcome.avatar_cleanup.removed_files,
        outcome.tmp_cleanup.removed_files,
        outcome.avatar_cleanup.removed_files
    );

    Ok(serde_json::json!({
        "success": true,
        "data": {
            "freedBytes": outcome.total_freed_bytes,
            "freedText": store::format_bytes(outcome.total_freed_bytes),
            "removedFiles": outcome.tmp_cleanup.removed_files + outcome.avatar_cleanup.removed_files,
            "tmp": outcome.tmp_cleanup,
            "avatars": outcome.avatar_cleanup,
            "usages": outcome.usages,
        }
    }))
}
