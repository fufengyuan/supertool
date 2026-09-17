use supertool_core::db::wireguard as db_wg;
use supertool_core::logic::wireguard::WireGuardManager;

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_get_all(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
) -> Result<serde_json::Value, String> {
    let configs = core.db_read(|conn| db_wg::get_all(conn).map_err(|e| e.to_string()))?
        .map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(configs).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_get_by_id(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    let config = core.db_read(|conn| db_wg::get_by_id(conn, &id).map_err(|e| e.to_string()))?
        .map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(config).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_add(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
    data: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let name = data["name"].as_str().unwrap_or("").to_string();
    let private_key = data["privateKey"].as_str().unwrap_or("").to_string();
    let public_key = data["publicKey"].as_str().unwrap_or("").to_string();
    let address = data["address"]
        .as_str()
        .unwrap_or("10.0.0.2/32")
        .to_string();
    let dns = data["dns"].as_str().map(|s| s.to_string());
    let mtu = data["mtu"].as_i64();
    let peer_public_key = data["peerPublicKey"].as_str().unwrap_or("").to_string();
    let peer_endpoint = data["peerEndpoint"].as_str().unwrap_or("").to_string();
    let peer_allowed_ips = data["peerAllowedIPs"]
        .as_str()
        .unwrap_or("0.0.0.0/0")
        .to_string();
    let peer_keepalive = data["peerPersistentKeepalive"].as_i64();
    let preshared_key = data["presharedKey"].as_str().map(|s| s.to_string());

    let id = core.db_write(|conn| {
        db_wg::add(
            conn,
            &name,
            &private_key,
            &public_key,
            &address,
            dns.as_deref(),
            mtu,
            &peer_public_key,
            &peer_endpoint,
            &peer_allowed_ips,
            peer_keepalive,
            preshared_key.as_deref(),
        )
        .map_err(|e| e.to_string())
    })?.map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "id": id }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_update(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
    data: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let id = data["id"].as_str().unwrap_or("").to_string();
    let name = data["name"].as_str().unwrap_or("").to_string();
    let private_key = data["privateKey"].as_str().unwrap_or("").to_string();
    let public_key = data["publicKey"].as_str().unwrap_or("").to_string();
    let address = data["address"].as_str().unwrap_or("").to_string();
    let dns = data["dns"].as_str().map(|s| s.to_string());
    let mtu = data["mtu"].as_i64();
    let peer_public_key = data["peerPublicKey"].as_str().unwrap_or("").to_string();
    let peer_endpoint = data["peerEndpoint"].as_str().unwrap_or("").to_string();
    let peer_allowed_ips = data["peerAllowedIPs"].as_str().unwrap_or("").to_string();
    let peer_keepalive = data["peerPersistentKeepalive"].as_i64();
    let preshared_key = data["presharedKey"].as_str().map(|s| s.to_string());

    let _ = core.db_write(|conn| {
        db_wg::update(
            conn,
            &id,
            &name,
            &private_key,
            &public_key,
            &address,
            dns.as_deref(),
            mtu,
            &peer_public_key,
            &peer_endpoint,
            &peer_allowed_ips,
            peer_keepalive,
            preshared_key.as_deref(),
        )
        .map_err(|e| e.to_string())
    })?.map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "success": true }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_delete(
    core: tauri::State<'_, supertool_core::logic::CoreService>,
    id: String,
) -> Result<serde_json::Value, String> {
    let _ = core.db_write(|conn| db_wg::delete(conn, &id).map_err(|e| e.to_string()))?
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "success": true }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_connect(
    wg: tauri::State<'_, WireGuardManager>,
    config_id: String,
    config_name: String,
    private_key: String,
    peer_public_key: String,
    peer_endpoint: String,
    preshared_key: Option<String>,
    address: Option<String>,
    mtu: Option<i64>,
    peer_allowed_ips: Option<String>,
    dns: Option<String>,
) -> Result<serde_json::Value, String> {
    match wg.connect(
        &config_id,
        &config_name,
        &private_key,
        &peer_public_key,
        &peer_endpoint,
        preshared_key.as_deref(),
        address.as_deref(),
        mtu,
        peer_allowed_ips.as_deref(),
        dns.as_deref(),
    )
    .await
    {
        Ok(_) => Ok(serde_json::json!({ "success": true })),
        Err(e) => {
            wg.reset_state_if_connecting();
            Err(e)
        }
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_disconnect(
    wg: tauri::State<'_, WireGuardManager>,
) -> Result<serde_json::Value, String> {
    wg.disconnect()
        .await
        .map(|_| serde_json::json!({ "success": true }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_get_status(
    wg: tauri::State<'_, WireGuardManager>,
) -> Result<serde_json::Value, String> {
    let status = wg.get_status();
    Ok(serde_json::to_value(status).map_err(|e| e.to_string())?)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_generate_keypair() -> Result<serde_json::Value, String> {
    let mgr = WireGuardManager::new();
    let (private, public) = mgr.generate_keypair()?;
    Ok(serde_json::json!({ "privateKey": private, "publicKey": public }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_derive_public_key(private_key: String) -> Result<serde_json::Value, String> {
    let public = WireGuardManager::public_key_from_private(&private_key)?;
    Ok(serde_json::json!({ "publicKey": public }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_parse_conf(content: String, name: Option<String>) -> Result<serde_json::Value, String> {
    let cfg_name = name.unwrap_or_else(|| "导入配置".to_string());
    let parsed = WireGuardManager::parse_conf(&content, &cfg_name)?;
    Ok(serde_json::to_value(&parsed).map_err(|e| e.to_string())?)
}

/// Check whether the passwordless sudoers rule is installed (macOS-only).
#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_passwordless_status() -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({
        "installed": supertool_core::logic::wireguard::is_passwordless_installed(),
    }))
}

/// Install the passwordless sudoers rule (pops up macOS auth dialog once).
#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_passwordless_install() -> Result<serde_json::Value, String> {
    supertool_core::logic::wireguard::install_passwordless().await?;
    Ok(serde_json::json!({ "success": true }))
}

/// Uninstall the passwordless sudoers rule (pops up macOS auth dialog once).
#[tauri::command(rename_all = "camelCase")]
pub async fn wireguard_passwordless_uninstall() -> Result<serde_json::Value, String> {
    supertool_core::logic::wireguard::uninstall_passwordless().await?;
    Ok(serde_json::json!({ "success": true }))
}
