use supertool_core::logic::CoreService;
use tauri::State;

/// 解析 `otpauth://` URI 并提取 TOTP 参数。
///
/// 实现已下移到 `supertool_core::logic::mfa::parse_otp_auth_uri`
/// —— 原先只在 Tauri 层，导致 Web 端无法添加 otpauth 链接形式的 MFA 账户
/// （粘贴标准链接报「Web 端暂未实现命令: mfa_parse_uri」）。
/// 三端共用一份，避免再出现同类不对称。
#[tauri::command(rename_all = "camelCase")]
pub fn mfa_parse_uri(uri: String) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] mfa_parse_uri() called");
    supertool_core::logic::mfa::parse_otp_auth_uri(&uri)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_all_mfa_secrets(
    core: State<'_, CoreService>,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] get_all_mfa_secrets() called");
    let result = core.get_all_mfa_secrets().await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_mfa_secret(
    core: State<'_, CoreService>,
    secret: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] add_mfa_secret() called");
    let result = core.add_mfa_secret(secret).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn update_mfa_secret(
    core: State<'_, CoreService>,
    id: String,
    updates: serde_json::Value,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] update_mfa_secret() called");
    let result = core.update_mfa_secret(&id, updates).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_mfa_secret(
    core: State<'_, CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    log::info!("[Tauri CMD] delete_mfa_secret() called");
    let result = core.delete_mfa_secret(&id).await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn generate_totp(
    core: State<'_, CoreService>,
    secret: String,
    digits: u32,
    period: u32,
    algorithm: String,
) -> Result<serde_json::Value, String> {
    let result = core
        .generate_totp(&secret, digits, period, &algorithm)
        .await?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}
