//! ACME 证书自动续签调度。
//!
//! 对齐 nginxWebUI 的 `ScheduleTask.certTasks`（每 2h 扫一遍，签发满 60 天且
//! autoRenew=1 的证书强制续签），但落在 supertool 侧：
//! - 复用既有 `auto_backup_loop` 的「sleep + 按天去重」形态（tauri/src/auto_backup.rs），
//!   不引新调度框架；
//! - 续签成功后按需 reload nginx（参考端仅续签后 reload），
//!   让新证书立即生效。
//!
//! 注意：这是桌面端任务，应用未运行时不会续签。若需要无人值守续签，
//! 应由系统级调度（launchd/systemd）触发，本模块不覆盖该场景。

use std::sync::Arc;
use supertool_core::logic::CoreService;
use tokio::sync::Mutex;

/// 检查间隔：2 小时（与参考端 cron `0 0 0/2 * * ?` 一致）
const CHECK_INTERVAL_SECS: u64 = 2 * 60 * 60;

#[derive(Default, Clone)]
pub struct AcmeRenewState {
    /// 今天已处理过的证书 id（避免同日反复尝试同一张失败的证书）
    tried_today: Arc<Mutex<(String, Vec<String>)>>,
}

pub async fn acme_renew_loop(core: CoreService, state: AcmeRenewState) {
    log::info!("[ACME] 证书续签调度线程启动（每 2 小时检查）");
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(CHECK_INTERVAL_SECS)).await;
        if let Err(e) = tick(&core, &state).await {
            log::warn!("[ACME] 本次续签检查失败: {}", e);
        }
    }
}

async fn tick(core: &CoreService, state: &AcmeRenewState) -> Result<(), String> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();

    // 取出（并按需重置）当日已尝试集合
    let tried: Vec<String> = {
        let mut g = state.tried_today.lock().await;
        if g.0 != today {
            g.0 = today.clone();
            g.1.clear();
        }
        g.1.clone()
    };

    // 找出到期证书
    let pending = core.find_certs_needing_renewal().await;
    if pending.is_empty() {
        return Ok(());
    }

    for (cert_id, label) in pending {
        if tried.contains(&cert_id) {
            continue; // 同日已试过一次，下轮再试
        }

        log::info!("[ACME] 尝试续签证书: {}", label);
        let resp = core.renew_nginx_cert(&cert_id).await;

        let ok = matches!(&resp, Ok(r) if r.success);
        if ok {
            log::info!("[ACME] 证书 {} 续签成功", label);
            // 续签成功后 reload nginx（仅 ACME 路径需要证书变更即时生效）
            // 证书对应的服务器由 renew 内部解析，这里复用同一路径
            let _ = reload_for_cert(core, &cert_id).await;
        } else {
            let err = match &resp {
                Ok(r) => r.error.clone().unwrap_or_else(|| "未知错误".to_string()),
                Err(e) => e.clone(),
            };
            log::warn!("[ACME] 证书 {} 续签失败: {}", label, err);
            // 记入当日已尝试，避免每 2h 重复轰炸；同时留痕便于排查
            let mut g = state.tried_today.lock().await;
            if g.0 == today {
                g.1.push(cert_id.clone());
            }
            // 失败也写入告警历史（不发邮件，避免噪音；到期提醒另有 alert 通道）
            let _ = core
                .insert_alert_history(supertool_core::db::alert::AlertHistory {
                    id: uuid::Uuid::new_v4().to_string(),
                    alert_type: "cert_renew_failed".to_string(),
                    ref_id: cert_id.clone(),
                    ref_name: label.clone(),
                    message: format!("证书续签失败：{}", err),
                    sent_at: String::new(),
                })
                .await;
        }
    }

    Ok(())
}

/// 续签后尝试 reload 目标机的 nginx。
/// 失败只记日志——证书已更新，nginx 会在下次 reload/重启时读到新文件。
async fn reload_for_cert(core: &CoreService, cert_id: &str) -> Result<(), String> {
    let cid = cert_id.to_string();
    // 找到证书所属 preset 的主目标服务器；找不到就跳过 reload
    let server_id = core
        .db_read(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT COALESCE(c.serverId, '') AS cid, COALESCE(p.serverId, '') AS psid
                 FROM nginx_certs c
                 LEFT JOIN nginx_presets p ON p.id = c.presetId
                 WHERE c.id = ?1",
            )?;
            let mut rows = stmt.query_map(rusqlite::params![cid], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            let pair = rows.next().transpose()?;
            Ok::<Option<(String, String)>, rusqlite::Error>(pair)
        })
        .ok()
        .and_then(|r| r.ok())
        .flatten()
        .map(|(own, preset_sid)| if own.is_empty() { preset_sid } else { own })
        .unwrap_or_default();

    if server_id.is_empty() {
        log::debug!("[ACME] 证书 {} 无关联服务器，跳过 reload", cert_id);
        return Ok(());
    }

    // 复用 nginx 重载：test → reload。这里只调用部署链路里的 reload 部分，
    // 通过一个空 content 的 test 触发配置校验意义不大，改为显式 reload 命令。
    match core.reload_nginx_for_server(&server_id).await {
        Ok(_) => {
            log::info!("[ACME] 已重载 nginx（服务器 {}）", server_id);
            Ok(())
        }
        Err(e) => {
            log::warn!("[ACME] 重载 nginx 失败（服务器 {}）: {}", server_id, e);
            Ok(())
        }
    }
}
