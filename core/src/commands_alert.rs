//! alert 命令层下沉：get/test/save_email_config + alert_service/resource/history CRUD +
//! trigger_alert_check 写侧。
//!
//! 自 `tauri/src/commands/alert.rs` 整体下沉，让 GUI（tauri 薄壳）与 webserver 共享
//! 同一份业务实现。桌面端 IPC 契约（命令名 / 参数名 / 参数序 / 返回值 / 事件名 /
//! 事件 payload）逐字节不变。
//!
//! ## 事件下沉模式（AlertNotifySink）
//! 桌面端 `app.emit("alert:notification", json)` 替换为 `AlertNotifySink` 回调：
//! - tauri 薄壳注入「app.emit 转发」闭包；
//! - webserver 注入「EventBus.emit_json 转发」闭包；
//! - CLI / 测试传 `None` 即静默。

use chrono::Timelike;
use lettre::AsyncTransport;
use std::sync::Arc;

use crate::db::alert::{AlertEmailConfig, AlertHistory, AlertResource, AlertService};
use crate::encryption::{encrypt_password, try_decrypt_password};
use crate::logic::CoreService;
use uuid::Uuid;

/// 「alert:notification」事件回调。payload = {"count": n, "results": [...]}。
pub type AlertNotifySink = Option<Arc<dyn Fn(serde_json::Value) + Send + Sync>>;

/// Build SMTP transport based on encryption mode
pub fn build_smtp_transport(
    host: &str,
    port: u16,
    encryption: &str,
    username: &str,
    password: &str,
) -> Result<lettre::AsyncSmtpTransport<lettre::Tokio1Executor>, String> {
    use lettre::transport::smtp::client::Tls;
    use lettre::transport::smtp::client::TlsParameters;

    let creds = lettre::transport::smtp::authentication::Credentials::new(
        username.to_string(),
        password.to_string(),
    );
    let tls_params =
        TlsParameters::new(host.to_string()).map_err(|e| format!("创建 TLS 参数失败: {}", e))?;

    // Auto-detect encryption from port: 465=SSL, 587=STARTTLS, 25=none
    // Port takes priority over user config to prevent mismatches
    let effective_enc = match port {
        465 => "ssl",
        587 => "starttls",
        _ => encryption,
    };

    let builder = match effective_enc {
        "ssl" => {
            // Port 465: implicit TLS — TLS handshake happens before any SMTP dialogue
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(host)
                .port(port)
                .tls(Tls::Wrapper(tls_params))
                .timeout(Some(std::time::Duration::from_secs(30)))
                .credentials(creds)
        }
        "starttls" => {
            // Port 587: STARTTLS — plain connection first, upgrades to TLS via STARTTLS command
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::starttls_relay(host)
                .map_err(|e| format!("创建 SMTP 传输失败: {}", e))?
                .port(port)
                .timeout(Some(std::time::Duration::from_secs(30)))
                .credentials(creds)
        }
        _ => {
            // No encryption (port 25)
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(host)
                .port(port)
                .tls(Tls::None)
                .timeout(Some(std::time::Duration::from_secs(30)))
                .credentials(creds)
        }
    };
    Ok(builder.build())
}

/// Build email message with multiple recipients (comma-separated)
pub fn build_email(
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<lettre::Message, String> {
    let mut builder = lettre::message::Message::builder().from(
        from.parse()
            .map_err(|e| format!("发件人邮箱格式错误: {}", e))?,
    );
    for addr in to.split(',') {
        let addr = addr.trim();
        if !addr.is_empty() {
            builder = builder.to(addr
                .parse()
                .map_err(|e| format!("收件人邮箱格式错误 '{}': {}", addr, e))?);
        }
    }
    builder
        .subject(subject)
        .body(body.to_string())
        .map_err(|e| format!("构建邮件失败: {}", e))
}

// ==================== Email Sending ====================

/// Send an alert email using SMTP config from DB.
pub(crate) async fn send_alert_email(
    core: &CoreService,
    subject: &str,
    body: &str,
) -> Result<(), String> {
    let config = core
        .get_email_config()
        .await?
        .ok_or_else(|| "邮件配置未设置".to_string())?;

    let host = config
        .smtp_host
        .ok_or_else(|| "SMTP 主机未配置".to_string())?;
    let username = config.smtp_username.unwrap_or_default();
    let from = config
        .from_email
        .ok_or_else(|| "发件人邮箱未配置".to_string())?;
    let to = config
        .to_email
        .ok_or_else(|| "收件人邮箱未配置".to_string())?;
    let port = config.smtp_port as u16;
    let encryption = &config.smtp_encryption;
    let encrypted_pw = config.smtp_password.unwrap_or_default();
    let password = try_decrypt_password(&encrypted_pw);

    let email = build_email(&from, &to, subject, body)?;
    let mailer = build_smtp_transport(&host, port, encryption, &username, &password)?;

    mailer
        .send(email)
        .await
        .map_err(|e| format!("发送邮件失败: {}", e))?;

    log::info!("[Alert] Alert email sent: {}", subject);
    Ok(())
}

// ==================== Email Config Commands（core 版） ====================

pub async fn get_email_config_core(
    core: &CoreService,
) -> Result<Option<AlertEmailConfig>, String> {
    core.get_email_config().await
}

pub async fn test_email_config_core(
    smtp_host: String,
    smtp_port: i64,
    smtp_username: Option<String>,
    smtp_password: Option<String>,
    from_email: String,
    to_email: String,
    smtp_encryption: String,
) -> Result<String, String> {
    let pwd = smtp_password.unwrap_or_default();
    let password = if pwd.starts_with("enc:")
        || pwd.starts_with("$argon")
        || (pwd.len() > 20
            && pwd
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='))
    {
        try_decrypt_password(&pwd)
    } else {
        pwd
    };

    let email = build_email(
        &from_email,
        &to_email,
        "SuperTool 告警测试",
        "这是一封测试邮件，来自 SuperTool 告警系统。",
    )?;
    let mailer = build_smtp_transport(
        &smtp_host,
        smtp_port as u16,
        &smtp_encryption,
        &smtp_username.unwrap_or_default(),
        &password,
    )?;

    mailer
        .send(email)
        .await
        .map_err(|e| format!("发送邮件失败: {}", e))?;

    log::info!("[Alert] Test email sent successfully");
    Ok("测试邮件发送成功".to_string())
}

pub async fn save_email_config_core(
    core: &CoreService,
    smtp_host: Option<String>,
    smtp_port: i64,
    smtp_username: Option<String>,
    smtp_password: Option<String>,
    from_email: Option<String>,
    to_email: Option<String>,
    smtp_encryption: String,
) -> Result<(), String> {
    let mut password = smtp_password.unwrap_or_default();
    // Encrypt password if it's plaintext
    // Known encrypted formats: "enc:" prefix (legacy), "$argon" (Argon2), or our AES-256-GCM base64
    // Our encrypted format: base64 of 12-byte nonce + ciphertext, typically 40-100 chars
    // Safe approach: try to decrypt. If it succeeds and differs from input, it was already encrypted.
    if !password.is_empty() && !password.starts_with("enc:") && !password.starts_with("$argon") {
        let decrypted = try_decrypt_password(&password);
        if decrypted == password {
            // Decryption returned same string → it's plaintext → encrypt it
            password = encrypt_password(&password).await.map_err(|e| e.to_string())?;
        }
        // else: already encrypted, keep as-is
    }
    let config = AlertEmailConfig {
        id: 1,
        smtp_host,
        smtp_port,
        smtp_username,
        smtp_password: Some(password),
        smtp_encryption: smtp_encryption,
        from_email,
        to_email,
        updated_at: String::new(),
    };
    core.save_email_config(config).await
}

// ==================== Alert Service / Resource / History（core 版） ====================

pub async fn get_alert_services_core(core: &CoreService) -> Result<Vec<AlertService>, String> {
    core.get_alert_services().await
}

pub async fn add_alert_service_core(
    core: &CoreService,
    service: AlertService,
) -> Result<(), String> {
    let mut service = service;
    if service.id.is_empty() {
        service.id = Uuid::new_v4().to_string();
    }
    core.add_alert_service(service).await
}

pub async fn update_alert_service_core(
    core: &CoreService,
    service: AlertService,
) -> Result<(), String> {
    core.update_alert_service(service).await
}

pub async fn delete_alert_service_core(core: &CoreService, id: String) -> Result<(), String> {
    core.delete_alert_service(&id).await
}

pub async fn get_alert_resources_core(core: &CoreService) -> Result<Vec<AlertResource>, String> {
    core.get_alert_resources().await
}

pub async fn add_alert_resource_core(
    core: &CoreService,
    resource: AlertResource,
) -> Result<(), String> {
    let mut resource = resource;
    if resource.id.is_empty() {
        resource.id = Uuid::new_v4().to_string();
    }
    core.add_alert_resource(resource).await
}

pub async fn update_alert_resource_core(
    core: &CoreService,
    resource: AlertResource,
) -> Result<(), String> {
    core.update_alert_resource(resource).await
}

pub async fn delete_alert_resource_core(core: &CoreService, id: String) -> Result<(), String> {
    core.delete_alert_resource(&id).await
}

pub async fn get_alert_history_core(core: &CoreService) -> Result<Vec<AlertHistory>, String> {
    core.get_alert_history().await
}

// ==================== Trigger Alert Check（core 版） ====================

pub async fn trigger_alert_check_core(
    core: &CoreService,
    alert_sink: AlertNotifySink,
) -> Result<serde_json::Value, String> {
    let results = run_alert_check(core).await;
    let count = results.len();
    // Emit event to frontend
    if !results.is_empty() {
        if let Some(cb) = &alert_sink {
            cb(serde_json::json!({
                "count": count,
                "results": results,
            }));
        }
    }
    Ok(serde_json::json!({
        "checked": true,
        "alerts": count,
    }))
}

/// Run a single alert check cycle — checks services and resources, sends emails, logs history.
pub async fn run_alert_check(core: &CoreService) -> Vec<serde_json::Value> {
    let mut results = Vec::new();

    // Check services
    let service_results = core.check_alert_services().await;
    for result in service_results {
        let json_result = serde_json::json!({
            "alertType": result.alert_type,
            "refId": result.ref_id,
            "refName": result.ref_name,
            "host": result.host,
            "port": result.port,
            "category": result.category,
            "message": result.message,
        });

        // Write to alert_history
        let history = AlertHistory {
            id: Uuid::new_v4().to_string(),
            alert_type: result.alert_type.clone(),
            ref_id: result.ref_id.clone(),
            ref_name: result.ref_name.clone(),
            message: result.message.clone(),
            sent_at: String::new(), // will be set by DB default
        };
        if let Err(e) = core.insert_alert_history(history).await {
            log::error!("[Alert] Failed to insert alert history: {}", e);
        }

        // Send email
        let subject = match result.alert_type.as_str() {
            "service_down" => format!("[告警] 服务 {} 无法连接", result.ref_name),
            "service_recovered" => format!("[恢复] 服务 {} 已恢复", result.ref_name),
            _ => format!("[告警] {}", result.ref_name),
        };
        if let Err(e) = send_alert_email(core, &subject, &result.message).await {
            log::error!("[Alert] Failed to send email: {}", e);
        }

        results.push(json_result);
    }

    // Check nginx upstream node health（对齐 nginxWebUI 节点监控）
    // 仅探测；状态变化时产出告警并走同一套 历史+邮件 通道
    let upstream_results = core.check_nginx_upstream_health_alerts(3).await;
    for result in upstream_results {
        let json_result = serde_json::json!({
            "alertType": result.alert_type,
            "refId": result.ref_id,
            "refName": result.ref_name,
            "host": result.host,
            "port": result.port,
            "category": result.category,
            "message": result.message,
        });

        let history = AlertHistory {
            id: Uuid::new_v4().to_string(),
            alert_type: result.alert_type.clone(),
            ref_id: result.ref_id.clone(),
            ref_name: result.ref_name.clone(),
            message: result.message.clone(),
            sent_at: String::new(),
        };
        if let Err(e) = core.insert_alert_history(history).await {
            log::error!("[Alert] Failed to insert upstream alert history: {}", e);
        }

        let subject = match result.alert_type.as_str() {
            "upstream_down" => format!("[告警] 负载节点 {} 无法连接", result.ref_name),
            "upstream_recovered" => format!("[恢复] 负载节点 {} 已恢复", result.ref_name),
            _ => format!("[告警] {}", result.ref_name),
        };
        if let Err(e) = send_alert_email(core, &subject, &result.message).await {
            log::error!("[Alert] Failed to send upstream alert email: {}", e);
        }

        results.push(json_result);
    }

    // Check resources 3x per day (9:00, 13:00, 20:00)
    let hour = chrono::Local::now().hour();
    let should_check_resources = matches!(hour, 9 | 13 | 20);
    let resource_results = if should_check_resources {
        core.check_expiring_resources().await
    } else {
        Vec::new()
    };
    for result in resource_results {
        let json_result = serde_json::json!({
            "alertType": result.alert_type,
            "refId": result.ref_id,
            "refName": result.ref_name,
            "host": result.host,
            "port": result.port,
            "category": result.category,
            "message": result.message,
        });

        // Write to alert_history
        let history = AlertHistory {
            id: Uuid::new_v4().to_string(),
            alert_type: result.alert_type.clone(),
            ref_id: result.ref_id.clone(),
            ref_name: result.ref_name.clone(),
            message: result.message.clone(),
            sent_at: String::new(),
        };
        if let Err(e) = core.insert_alert_history(history).await {
            log::error!("[Alert] Failed to insert alert history: {}", e);
        }

        // Send email
        let subject = format!("[到期告警] {}", result.ref_name);
        if let Err(e) = send_alert_email(core, &subject, &result.message).await {
            log::error!("[Alert] Failed to send email: {}", e);
        }

        results.push(json_result);
    }

    results
}
