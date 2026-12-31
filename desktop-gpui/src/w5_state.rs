//! W5 纯逻辑：告警指标/筛选/状态流转、备份路径校验与进度状态、Nginx 站点解析与状态。

use chrono::{DateTime, Datelike, Local, Months, NaiveDate, NaiveDateTime, TimeZone};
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
        let enabled = match v.get("enabled") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().unwrap_or(1) != 0,
            _ => true,
        };
        let last_status = match v.get("lastStatus") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        Self {
            id: s("id"), name: s("name"), host: s("host"),
            port: v.get("port").and_then(Value::as_i64).unwrap_or(80),
            check_interval: v.get("checkInterval").and_then(Value::as_i64).unwrap_or(60),
            timeout_seconds: v.get("timeoutSeconds").and_then(Value::as_i64).unwrap_or(5),
            max_retries: v.get("maxRetries").and_then(Value::as_i64).unwrap_or(3),
            enabled,
            last_status, last_check_at: s("lastCheckAt"),
        }
    }
    pub fn status_kind(&self) -> &'static str {
        match self.last_status.trim().to_ascii_lowercase().as_str() {
            "" => "untested",
            "1" | "ok" | "healthy" | "up" | "true" => "ok",
            _ => "down",
        }
    }
    pub fn status_label(&self) -> &'static str {
        match self.status_kind() { "ok" => "正常", "down" => "异常", _ => "未检测" }
    }
    pub fn status_color(&self) -> u32 {
        match self.status_kind() { "ok" => 0x10b981, "down" => 0xf87171, _ => 0x8b99ad }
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
        let enabled = match v.get("enabled") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().unwrap_or(1) != 0,
            _ => true,
        };
        Self {
            id: s("id"), name: s("name"), category: s("category"), remark: s("remark"),
            expire_at: s("expireAt"),
            alert_advance_days: v.get("alertAdvanceDays").and_then(Value::as_i64).unwrap_or(30),
            enabled,
        }
    }
}

/// 资源到期状态（与 AlertView.vue `resourceExpireInfo` 同口径）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlertExpireInfo {
    pub days: Option<i64>,
    /// unknown / expired / warning / ok
    pub status: &'static str,
}

pub fn parse_alert_date(s: &str) -> Option<NaiveDate> {
    let t = s.trim();
    if t.is_empty() { return None; }
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) { return Some(dt.date_naive()); }
    let head = t.get(..10).unwrap_or(t);
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

pub fn resource_expire_info(expire_at: &str, advance_days: i64, today: NaiveDate) -> AlertExpireInfo {
    let Some(exp) = parse_alert_date(expire_at) else {
        return AlertExpireInfo { days: None, status: "unknown" };
    };
    let days = (exp - today).num_days();
    let status = if days < 0 {
        "expired"
    } else if days <= advance_days.max(0) {
        "warning"
    } else {
        "ok"
    };
    AlertExpireInfo { days: Some(days), status }
}

pub fn resource_status_label(status: &str) -> &'static str {
    match status { "expired" => "已过期", "warning" => "即将到期", "ok" => "正常", _ => "未知" }
}

pub fn resource_status_color(status: &str) -> u32 {
    match status { "expired" => 0xf87171, "warning" => 0xf59e0b, "ok" => 0x10b981, _ => 0x8b99ad }
}

pub fn resource_remaining_label(info: AlertExpireInfo) -> String {
    match info.days {
        None => "—".to_string(),
        Some(d) if d < 0 => "已过期".to_string(),
        Some(d) => format!("{}天", d),
    }
}

pub fn format_alert_date(date_str: &str) -> String {
    match parse_alert_date(date_str) {
        Some(d) => format!("{:04}/{:02}/{:02}", d.year(), d.month(), d.day()),
        None => "—".to_string(),
    }
}

pub fn to_date_input_value(date_str: &str) -> String {
    match parse_alert_date(date_str) {
        Some(d) => d.format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

pub fn one_year_later(today: NaiveDate) -> NaiveDate {
    today.checked_add_months(Months::new(12)).unwrap_or(today)
}

/// 资源分类下拉选项（含「请选择分类」占位与「自定义」）。
pub const ALERT_RESOURCE_CATEGORIES: [&str; 8] = ["请选择分类", "域名", "服务器", "证书", "许可证", "SSL", "其他", "自定义"];
pub const ALERT_RESOURCE_PRESETS: [&str; 6] = ["域名", "服务器", "证书", "许可证", "SSL", "其他"];
pub const ALERT_HISTORY_LEVELS: [(&str, &str); 4] = [("", "全部级别"), ("critical", "严重"), ("warning", "警告"), ("info", "信息")];
pub const ALERT_EMAIL_ENCRYPTIONS: [(&str, &str); 3] = [
    ("ssl", "SSL/TLS（端口 465）"),
    ("starttls", "STARTTLS（端口 587）"),
    ("none", "不加密（端口 25）"),
];

pub fn resource_category_index(category: &str) -> usize {
    if category.trim().is_empty() { return 0; }
    ALERT_RESOURCE_CATEGORIES.iter().position(|c| *c == category.trim()).unwrap_or(7)
}

pub fn history_level_index(level: &str) -> usize {
    ALERT_HISTORY_LEVELS.iter().position(|(k, _)| *k == level).unwrap_or(0)
}

pub fn email_encryption_index(enc: &str) -> usize {
    ALERT_EMAIL_ENCRYPTIONS.iter().position(|(k, _)| *k == enc).unwrap_or(0)
}

pub fn email_encryption_default_port(enc: &str) -> i64 {
    match enc { "starttls" => 587, "none" => 25, _ => 465 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertHistoryRow {
    pub id: String, pub alert_type: String, pub ref_id: String, pub ref_name: String,
    pub message: String, pub sent_at: String, pub acknowledged: bool,
}

impl AlertHistoryRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let acknowledged = v.get("acknowledged").and_then(Value::as_bool).unwrap_or(false)
            || v.get("acknowledged").and_then(Value::as_i64).map(|n| n != 0).unwrap_or(false);
        Self {
            id: s("id"), alert_type: s("alertType"), ref_id: s("refId"), ref_name: s("refName"),
            message: s("message"), sent_at: s("sentAt"), acknowledged,
        }
    }
    /// 历史告警级别：service_down=严重，resource_expiry=警告，service_recovered=信息。
    pub fn level_key(&self) -> &'static str {
        let t = self.alert_type.to_ascii_lowercase();
        if t.contains("critical") || t.contains("down") || t.contains("error") || t.contains("严重") {
            "critical"
        } else if t.contains("warn") || t.contains("expir") || t.contains("警告") || t.contains("到期") {
            "warning"
        } else if t.contains("recover") || t.contains("info") || t.contains("恢复") || t.contains("信息") {
            "info"
        } else {
            let m = self.message.to_ascii_lowercase();
            if m.contains("critical") || m.contains("严重") || m.contains("error") || m.contains("失败") {
                "critical"
            } else if m.contains("warn") || m.contains("警告") || m.contains("expire") || m.contains("到期") {
                "warning"
            } else {
                "info"
            }
        }
    }
    pub fn level_label(&self) -> &'static str {
        match self.level_key() { "critical" => "严重", "warning" => "警告", _ => "信息" }
    }
    pub fn level_color(&self) -> u32 {
        match self.level_key() { "critical" => 0xf87171, "warning" => 0xf59e0b, _ => 0x5fc8f5 }
    }
    pub fn type_label(&self) -> &'static str {
        match self.alert_type.as_str() {
            "service_recovered" => "已恢复",
            "service_down" => "服务异常",
            "resource_expiry" => "到期告警",
            _ => "告警",
        }
    }
    pub fn type_color(&self) -> u32 {
        match self.alert_type.as_str() {
            "service_recovered" => 0x10b981,
            "service_down" => 0xf87171,
            "resource_expiry" => 0xf59e0b,
            _ => self.level_color(),
        }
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
    let healthy = services.iter().filter(|s| s.status_kind() == "ok").count();
    let unhealthy = services.iter().filter(|s| s.status_kind() == "down").count();
    AlertStats {
        services: services.len(), healthy, unhealthy,
        resources: resources.len(), histories: history.len(),
        unacknowledged: history.iter().filter(|h| !h.acknowledged).count(),
    }
}

pub fn filter_alert_services(rows: &[AlertServiceRow], keyword: &str) -> Vec<AlertServiceRow> {
    let q = keyword.trim().to_lowercase();
    rows.iter().filter(|s| q.is_empty()
        || s.name.to_lowercase().contains(&q)
        || s.host.to_lowercase().contains(&q)
        || s.port.to_string().contains(&q))
        .cloned().collect()
}

pub fn filter_alert_resources(rows: &[AlertResourceRow], keyword: &str) -> Vec<AlertResourceRow> {
    let q = keyword.trim().to_lowercase();
    rows.iter().filter(|r| q.is_empty()
        || r.name.to_lowercase().contains(&q)
        || r.category.to_lowercase().contains(&q)
        || r.remark.to_lowercase().contains(&q))
        .cloned().collect()
}

pub fn group_alert_resources(rows: &[AlertResourceRow]) -> Vec<(String, Vec<AlertResourceRow>)> {
    let mut map: std::collections::BTreeMap<String, Vec<AlertResourceRow>> = std::collections::BTreeMap::new();
    for r in rows {
        let cat = if r.category.trim().is_empty() { "未分类".to_string() } else { r.category.clone() };
        map.entry(cat).or_default().push(r.clone());
    }
    map.into_iter().collect()
}

pub fn filter_alert_history(rows: &[AlertHistoryRow], level: &str, keyword: &str, only_open: bool) -> Vec<AlertHistoryRow> {
    let q = keyword.trim().to_lowercase();
    rows.iter().filter(|h| match level {
        "" | "all" => true,
        k => h.level_key() == k,
    }).filter(|h| !only_open || !h.acknowledged)
        .filter(|h| q.is_empty() || h.message.to_lowercase().contains(&q) || h.ref_name.to_lowercase().contains(&q))
        .cloned().collect()
}

/// 告警确认状态流转（隔离库内存态 → 落库 acknowledged=1）。
pub fn acknowledge_history(h: &mut AlertHistoryRow) -> bool {
    if h.acknowledged { false } else { h.acknowledged = true; true }
}

pub fn format_alert_time(sent_at: &str, now: DateTime<Local>) -> String {
    let t = sent_at.trim();
    if t.is_empty() { return "—".to_string(); }
    let dt: Option<DateTime<Local>> = if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        Some(d.with_timezone(&Local))
    } else {
        NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S").ok()
            .and_then(|n| Local.from_local_datetime(&n).single())
    };
    let Some(dt) = dt else { return t.to_string(); };
    let diff = now.signed_duration_since(dt);
    let secs = diff.num_seconds();
    if secs < 60 { "刚刚".to_string() }
    else if secs < 3600 { format!("{} 分钟前", secs / 60) }
    else if secs < 86400 { format!("{} 小时前", secs / 3600) }
    else { dt.format("%Y/%m/%d %H:%M").to_string() }
}

// -------- 表单校验（前端拦，后端纯透传不校验；对齐 alertFormValidation.test.ts） --------

pub fn validate_alert_service_form(
    name: &str, host: &str, port: i64, interval: i64, timeout: i64, retry: i64,
) -> Result<(), &'static str> {
    if name.trim().is_empty() { return Err("请填写服务名称"); }
    if host.trim().is_empty() { return Err("请填写探测目标（IP 或域名）"); }
    if !(1..=65535).contains(&port) { return Err("端口需为 1–65535 的整数"); }
    if interval < 10 { return Err("检查间隔需为 ≥10 的整数"); }
    if !(1..=60).contains(&timeout) { return Err("超时需为 1–60 的整数"); }
    if !(1..=20).contains(&retry) { return Err("重试次数需为 1–20 的整数"); }
    Ok(())
}

pub fn validate_alert_resource_form(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() { return Err("请填写资源名称"); }
    Ok(())
}

pub fn alert_email_required_error(smtp_host: &str, from_email: &str, to_email: &str) -> Option<&'static str> {
    if smtp_host.trim().is_empty() || from_email.trim().is_empty() || to_email.trim().is_empty() {
        Some("请先填写 SMTP 服务器、发送邮箱和接收邮箱")
    } else {
        None
    }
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
    fn alert_resource_expiry_grouping_and_enums() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let expired = resource_expire_info("2025-12-30", 30, today);
        assert_eq!(expired.status, "expired");
        assert_eq!(resource_remaining_label(expired), "已过期");
        let warning = resource_expire_info("2026-01-20T01:02:03Z", 30, today);
        assert_eq!(warning.status, "warning");
        assert_eq!(resource_remaining_label(warning), "19天");
        let ok = resource_expire_info("2026-06-01", 30, today);
        assert_eq!(ok.status, "ok");
        assert_eq!(resource_remaining_label(ok), "151天");
        let unknown = resource_expire_info("", 30, today);
        assert_eq!(unknown.status, "unknown");
        assert_eq!(resource_remaining_label(unknown), "—");
        assert_eq!(resource_status_label("expired"), "已过期");
        assert_eq!(resource_status_label("warning"), "即将到期");
        assert_eq!(format_alert_date("2026-06-01"), "2026/06/01");
        assert_eq!(to_date_input_value("2026-06-01T12:00:00Z"), "2026-06-01");
        assert_eq!(one_year_later(today), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());

        let resources = vec![
            AlertResourceRow::from_value(&json!({"id":"r1","name":"域名A","category":"域名","remark":"prod"})),
            AlertResourceRow::from_value(&json!({"id":"r2","name":"证书B","category":"证书"})),
            AlertResourceRow::from_value(&json!({"id":"r3","name":"未分类C","category":""})),
        ];
        let groups = group_alert_resources(&resources);
        assert_eq!(groups.len(), 3);
        let group_names: Vec<&str> = groups.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(group_names, vec!["域名", "未分类", "证书"]);
        assert_eq!(filter_alert_resources(&resources, "prod").len(), 1);
        assert_eq!(resource_category_index(""), 0);
        assert_eq!(resource_category_index("域名"), 1);
        assert_eq!(resource_category_index("自定义分类"), 7);
        assert_eq!(history_level_index("warning"), 2);
        assert_eq!(email_encryption_index("none"), 2);
        assert_eq!(email_encryption_default_port("starttls"), 587);
    }

    #[test]
    fn alert_history_levels_validation_and_time() {
        let h_down = AlertHistoryRow::from_value(&json!({"id":"h1","alertType":"service_down","refName":"db","message":"连接失败"}));
        let h_exp = AlertHistoryRow::from_value(&json!({"id":"h2","alertType":"resource_expiry","refName":"cert","message":"证书到期"}));
        let h_rec = AlertHistoryRow::from_value(&json!({"id":"h3","alertType":"service_recovered","refName":"api","message":"已恢复"}));
        assert_eq!(h_down.level_key(), "critical");
        assert_eq!(h_down.type_label(), "服务异常");
        assert_eq!(h_exp.level_key(), "warning");
        assert_eq!(h_exp.type_label(), "到期告警");
        assert_eq!(h_rec.level_key(), "info");
        assert_eq!(h_rec.type_label(), "已恢复");
        assert_eq!(filter_alert_history(&[h_down.clone(), h_exp.clone(), h_rec.clone()], "warning", "", false).len(), 1);
        assert_eq!(filter_alert_history(&[h_down.clone(), h_exp.clone(), h_rec.clone()], "info", "", false).len(), 1);

        assert!(validate_alert_service_form("api", "127.0.0.1", 8080, 60, 5, 3).is_ok());
        assert_eq!(validate_alert_service_form(" ", "127.0.0.1", 8080, 60, 5, 3), Err("请填写服务名称"));
        assert_eq!(validate_alert_service_form("api", "", 8080, 60, 5, 3), Err("请填写探测目标（IP 或域名）"));
        assert!(validate_alert_service_form("api", "127.0.0.1", 0, 60, 5, 3).is_err());
        assert!(validate_alert_service_form("api", "127.0.0.1", 70000, 60, 5, 3).is_err());
        assert_eq!(validate_alert_resource_form(""), Err("请填写资源名称"));
        assert!(validate_alert_resource_form("证书").is_ok());
        assert_eq!(alert_email_required_error("", "a@b.c", "d@e.f"), Some("请先填写 SMTP 服务器、发送邮箱和接收邮箱"));
        assert_eq!(alert_email_required_error("smtp.test", "a@b.c", "d@e.f"), None);

        let now = Local.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).single().unwrap();
        assert_eq!(format_alert_time("", now), "—");
        assert_eq!(format_alert_time("2026-01-01 11:59:30", now), "刚刚");
        assert_eq!(format_alert_time("2026-01-01 11:40:00", now), "20 分钟前");
        assert_eq!(format_alert_time("2026-01-01 09:00:00", now), "3 小时前");
        assert_eq!(format_alert_time("2025-12-30 09:00:00", now), "2025/12/30 09:00");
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
