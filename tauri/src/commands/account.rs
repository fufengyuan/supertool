//! 账号管理命令（桌面端 IPC）。
//!
//! **架构**：逻辑唯一实现在 `supertool_core::commands_account`（`core` 层）。
//! 本文件只做「薄壳转发」——拿 `State<CoreService>` 传给 core，不写任何业务逻辑。
//!
//! **为什么走 IPC 而不是 HTTP**：账号管理是**桌面端独占**功能，桌面端 App 通过
//! Tauri IPC 直连本机 core，无需 JWT、无需本机 Web 服务在跑。此前误用 HTTP
//! (`/api/admin/*`) 导致桌面端因无 `supertool_token` 而 401。
//!
//! **不变量**：Web 端（`/api/invoke` dispatch）**不注册** `account_*` 命令，
//! 因此账号管理对 Web/公网**结构性不可达**（不是靠运行时来源判定）。

use supertool_core::commands_account as acc;
use supertool_core::logic::CoreService;

/// 列出全部账号（不含密码哈希）。
#[tauri::command(rename_all = "camelCase")]
pub async fn account_list_users(
    core: tauri::State<'_, CoreService>,
) -> Result<serde_json::Value, String> {
    acc::account_list_users(&*core).await
}

/// 新建账号。
#[tauri::command(rename_all = "camelCase")]
pub async fn account_create_user(
    core: tauri::State<'_, CoreService>,
    username: String,
    password: String,
    role: Option<String>,
) -> Result<serde_json::Value, String> {
    acc::account_create_user(&*core, username, password, role).await
}

/// 改密 / 改角色（至少给一项）。
#[tauri::command(rename_all = "camelCase")]
pub async fn account_update_user(
    core: tauri::State<'_, CoreService>,
    id: String,
    password: Option<String>,
    role: Option<String>,
) -> Result<serde_json::Value, String> {
    acc::account_update_user(&*core, id, password, role).await
}

/// 删除账号（防呆：最后一个 admin / 内置 desktop 均拒绝）。
#[tauri::command(rename_all = "camelCase")]
pub async fn account_delete_user(
    core: tauri::State<'_, CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    acc::account_delete_user(&*core, id).await
}