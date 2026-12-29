//! W5 纯逻辑：告警指标/筛选/状态流转、备份路径校验与进度状态、Nginx 站点解析与状态。

use serde_json::{Value, json};

// ==================== 告警 ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertServiceRow {
    pub id: String, pub name: String, pub host: String, pub port: i64,
    pub check_interval: i64, pub timeout_seconds: i64, pub max_retries: i64,
    pub enabled: bool, pub last_status: String, pub last_check_at: String,
}

impl AlertServiceRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), host: s("host"),
            port: v.get("port").and_then(Value::as_i64).unwrap_or(80),
            check_interval: v.get("checkInterval").and_then(Value::as_i64).unwrap_or(60),
            timeout_seconds: v.get("timeoutSeconds").and_then(Value::as_i64).unwrap_or(5),
            max_retries: v.get("maxRetries").and_then(Value::as_i64).unwrap_or(3),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                || v.get("enabled").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
            last_status: s("lastStatus"), last_check_at: s("lastCheckAt"),
        }
    }
    pub fn to_core_params(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "host": self.host, "port": self.port,
            "checkInterval": self.check_interval, "timeoutSeconds": self.timeout_seconds,
            "maxRetries": self.max_retries, "enabled": self.enabled,
            "lastStatus": self.last_status, "lastCheckAt": self.last_check_at,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertResourceRow {
    pub id: String, pub name: String, pub category: String, pub remark: String,
    pub expire_at: String, pub alert_advance_days: i64, pub enabled: bool,
}

impl AlertResourceRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), category: s("category"), remark: s("remark"),
            expire_at: s("expireAt"),
            alert_advance_days: v.get("alertAdvanceDays").and_then(Value::as_i64).unwrap_or(30),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                || v.get("enabled").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertHistoryRow {
    pub id: String, pub alert_type: String, pub ref_id: String, pub ref_name: String,
    pub message: String, pub sent_at: String, pub acknowledged: bool,
}

impl AlertHistoryRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), alert_type: s("alertType"), ref_id: s("refId"), ref_name: s("refName"),
            message: s("message"), sent_at: s("sentAt"),
            acknowledged: v.get("acknowledged").and_then(Value::as_bool).unwrap_or(false)
                || v.get("acknowledged").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
        }
    }
    pub fn level_color(&self) -> u32 {
        let m = format!("{} {}", self.alert_type, self.message).to_lowercase();
        if m.contains("critical") || m.contains("严重") || m.contains("error") || m.contains("down") { 0xf87171 }
        else if m.contains("warn") || m.contains("警告") || m.contains("expire") { 0xf59e0b }
        else { 0x5fc8f5 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AlertStats {
    pub services: usize, pub healthy: usize, pub unhealthy: usize,
    pub resources: usize, pub histories: usize, pub unacknowledged: usize,
}

pub fn compute_alert_stats(
    services: &[AlertServiceRow], resources: &[AlertResourceRow], history: &[AlertHistoryRow],
) -> AlertStats {
    let unhealthy = services.iter().filter(|s| {
        s.enabled && !s.last_status.is_empty() && !matches!(s.last_status.as_str(), "0" | "ok" | "healthy")
    }).count();
    AlertStats {
        services: services.len(), healthy: services.len() - unhealthy, unhealthy,
        resources: resources.len(), histories: history.len(),
        unacknowledged: history.iter().filter(|h| !h.acknowledged).count(),
    }
}

pub fn filter_alert_history(rows: &[AlertHistoryRow], level: &str, keyword: &str, only_open: bool) -> Vec<AlertHistoryRow> {
    let q = keyword.trim().to_lowercase();
    rows.iter().filter(|h| match level {
        "" | "all" => true,
        "critical" => h.level_color() == 0xf87171,
        "warning" => h.level_color() == 0xf59e0b,
        "info" => h.level_color() == 0x5fc8f5,
        _ => true,
    }).filter(|h| !only_open || !h.acknowledged)
        .filter(|h| q.is_empty() || h.message.to_lowercase().contains(&q) || h.ref_name.to_lowercase().contains(&q))
        .cloned().collect()
}

/// 告警确认状态流转（隔离库内存态 → 落库 acknowledged=1）。
pub fn acknowledge_history(h: &mut AlertHistoryRow) -> bool {
    if h.acknowledged { false } else { h.acknowledged = true; true }
}

// ==================== 备份 ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupTask {
    pub id: String, pub name: String, pub source: String, pub target: String,
    pub kind: String, pub frequency: String, pub time: String, pub enabled: bool,
}

impl BackupTask {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), source: s("source"), target: s("target"),
            kind: s("kind"), frequency: s("frequency"), time: s("time"),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        }
    }
    pub fn to_core_params(&self) -> Value {
        json!({"id": self.id, "name": self.name, "source": self.source, "target": self.target,
               "kind": self.kind, "frequency": self.frequency, "time": self.time, "enabled": self.enabled})
    }
}

/// 还原目标与备份源路径安全校验：禁止生产数据库与系统目录作为恢复目标或备份输出。
pub fn validate_backup_paths(source: &str, target: &str, restore_target: Option<&str>) -> Result<(), String> {
    let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_default();
    let forbidden = [".supertool/supertool.db", "/etc/", "/usr/", "/bin/", "/var/lib/"];
    for p in [source, target].into_iter().chain(restore_target) {
        if p.trim().is_empty() { continue; }
        for bad in forbidden {
            if p.contains(bad) || (!home.is_empty() && bad.starts_with(".supertool") && p.contains(&format!("{}/{}", home, bad))) {
                return Err(format!("安全拦截：禁止操作生产/系统路径 {}", bad));
            }
        }
        if p.contains("..") { return Err("安全拦截：路径禁止包含 .. 穿越".into()); }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressState {
    pub running: bool,
    pub percent: i64,
    pub stage: &'static str,
    pub done: bool,
    pub failed: bool,
}

/// 事件驱动进度合并（ProgressSink 回调，不轮询）。
pub fn apply_backup_progress(st: &mut ProgressState, percent: i64, stage: &str) {
    st.running = percent < 100;
    st.percent = percent.clamp(0, 100);
    st.stage = if stage.contains("copy") || stage.contains("导出") { "复制数据" }
        else if stage.contains("zip") || stage.contains("压缩") { "打包压缩" }
        else if percent >= 100 { "完成" } else { "准备中" };
    if percent >= 100 { st.running = false; st.done = true; }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupHistoryRow {
    pub id: String, pub name: String, pub file_path: String, pub size: u64,
    pub created_at: String, pub status: String,
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 { format!("{:.1} MB", bytes as f64 / 1048576.0) }
    else if bytes >= 1024 { format!("{:.1} KB", bytes as f64 / 1024.0) }
    else { format!("{} B", bytes) }
}

// ==================== Nginx ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NginxSiteRow {
    pub id: String, pub name: String, pub server_name: String, pub listen: String,
    pub root: String, pub enabled: bool, pub status: String,
}

impl NginxSiteRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), server_name: s("serverName"), listen: s("listen"),
            root: s("root"),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                || v.get("enabled").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false),
            status: s("status"),
        }
    }
    pub fn status_color(&self) -> u32 {
        match self.status.to_lowercase().as_str() {
            "active" | "enabled" | "ok" | "running" => 0x10b981,
            "disabled" | "stopped" => 0x8b99ad,
            "error" | "failed" => 0xf87171,
            _ => if self.enabled { 0x10b981 } else { 0x8b99ad },
        }
    }
}

/// 从 nginx 配置文本粗略提取 server_name / listen / root（用于解析结果概览与单测）。
pub fn parse_nginx_server_summary(conf: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut names = Vec::new();
    let mut listens = Vec::new();
    let mut roots = Vec::new();
    for line in conf.lines() {
        let l = line.trim().trim_end_matches(';');
        if let Some(rest) = l.strip_prefix("server_name ") { names.extend(rest.split_whitespace().map(str::to_string)); }
        if let Some(rest) = l.strip_prefix("listen ") { listens.push(rest.split_whitespace().next().unwrap_or("").to_string()); }
        if let Some(rest) = l.strip_prefix("root ") { roots.push(rest.split_whitespace().next().unwrap_or("").to_string()); }
    }
    (names, listens, roots)
}

#[cfg(test)]
mod w5_tests {
    use super::*;

    #[test]
    fn alert_stats_filters_and_acknowledge() {
        let services = vec![AlertServiceRow::from_value(&json!({"id":"1","name":"api","host":"127.0.0.1","port":8080,"enabled":true,"lastStatus":"ok"})),
            AlertServiceRow::from_value(&json!({"id":"2","name":"db","host":"127.0.0.1","port":5432,"enabled":true,"lastStatus":"down"}))];
        let resources = vec![AlertResourceRow::from_value(&json!({"id":"r1","name":"cert","expireAt":"2027-01-01"}))];
        let mut history = vec![AlertHistoryRow::from_value(&json!({"id":"h1","alertType":"critical","refName":"db","message":"连接失败"}))];
        let st = compute_alert_stats(&services, &resources, &history);
        assert_eq!(st.services, 2); assert_eq!(st.healthy, 1); assert_eq!(st.unhealthy, 1);
        assert_eq!(st.unacknowledged, 1);
        assert_eq!(filter_alert_history(&history, "critical", "", false).len(), 1);
        assert_eq!(filter_alert_history(&history, "warning", "", false).len(), 0);
        assert_eq!(filter_alert_history(&history, "", "", true).len(), 1);
        assert!(acknowledge_history(&mut history[0]));
        assert!(!acknowledge_history(&mut history[0]));
        assert_eq!(compute_alert_stats(&services, &resources, &history).unacknowledged, 0);
        assert_eq!(AlertServiceRow::from_value(&services[0].to_core_params()), services[0]);
    }

    #[test]
    fn backup_path_guard_progress_and_bytes() {
        assert!(validate_backup_paths("/tmp/w5-src", "/tmp/w5-out", None).is_ok());
        let home = dirs::home_dir().unwrap_or_default().to_string_lossy().to_string();
        assert!(validate_backup_paths("/tmp/src", &format!("{}/.supertool/supertool.db", home), None).is_err());
        assert!(validate_backup_paths("/tmp/src", "/tmp/out", Some("/etc/nginx/nginx.conf")).is_err());
        assert!(validate_backup_paths("/tmp/../etc", "/tmp/out", None).is_err());
        let mut p = ProgressState::default();
        apply_backup_progress(&mut p, 45, "copy");
        assert!(p.running && p.stage == "复制数据");
        apply_backup_progress(&mut p, 100, "done");
        assert!(!p.running && p.done);
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(1048576), "1.0 MB");
    }

    #[test]
    fn nginx_status_and_config_summary() {
        let s1 = NginxSiteRow::from_value(&json!({"id":"1","name":"mall","serverName":"example.test","listen":"80","enabled":true,"status":"active"}));
        let s2 = NginxSiteRow::from_value(&json!({"id":"2","name":"old","status":"disabled","enabled":false}));
        assert_eq!(s1.status_color(), 0x10b981);
        assert_eq!(s2.status_color(), 0x8b99ad);
        let conf = "server {\n  listen 80;\n  server_name example.test www.example.test;\n  root /tmp/nginx-w5-test/html;\n}\n";
        let (names, listens, roots) = parse_nginx_server_summary(conf);
        assert_eq!(names, vec!["example.test", "www.example.test"]);
        assert_eq!(listens, vec!["80"]);
        assert_eq!(roots, vec!["/tmp/nginx-w5-test/html"]);
    }
}
