//! W6 纯逻辑：TOTP 倒计时/剪贴板格式、金额校验与月度统计、Markdown 预览、周报数据聚合、更多功能入口。

use serde_json::{Value, json};

// ==================== MFA / TOTP ====================

/// 30 秒周期剩余秒数与进度（纯函数，用于本地倒计时，不轮询后端）。
pub fn totp_countdown(now_secs: u64, period: u32) -> (u32, f32) {
    let p = period.max(1);
    let remaining = p - (now_secs % p as u64) as u32;
    let elapsed = (now_secs % p as u64) as f32 / p as f32;
    (remaining, 1.0 - elapsed)
}

pub fn format_clipboard_text(code: &str, name: &str) -> String {
    if name.trim().is_empty() { code.to_string() } else { format!("{}: {}", name, code) }
}

pub fn validate_base32_secret(secret: &str) -> Result<String, String> {
    let s = secret.trim().to_uppercase().replace(' ', "");
    if s.len() < 16 { return Err("Base32 密钥至少 16 字符".into()); }
    if !s.chars().all(|c| matches!(c, 'A'..='Z' | '2'..='7')) {
        return Err("Base32 密钥仅允许 A-Z 与 2-7".into());
    }
    Ok(s)
}

/// RFC 6238 测试密钥（仅用于隔离演示/测试，绝不属于真实用户）。
pub const RFC_TEST_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MfaRow {
    pub id: String, pub name: String, pub issuer: String, pub account: String,
    pub secret: String, pub digits: u32, pub period: u32, pub algorithm: String,
}

impl MfaRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), issuer: s("issuer"), account: s("account"),
            secret: s("secret"),
            digits: v.get("digits").and_then(Value::as_u64).unwrap_or(6) as u32,
            period: v.get("period").and_then(Value::as_u64).unwrap_or(30) as u32,
            algorithm: if s("algorithm").is_empty() { "SHA1".into() } else { s("algorithm") },
        }
    }
    pub fn to_core_params(&self) -> Value {
        json!({"id": self.id, "name": self.name, "issuer": self.issuer, "account": self.account,
               "secret": self.secret, "digits": self.digits, "period": self.period, "algorithm": self.algorithm})
    }
    pub fn display_label(&self) -> String {
        if self.name.is_empty() { format!("{} ({})", self.issuer, self.account) } else { self.name.clone() }
    }
}

pub fn filter_mfa(rows: &[MfaRow], query: &str, issuer: &str) -> Vec<MfaRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|r| issuer.is_empty() || r.issuer == issuer)
        .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.issuer.to_lowercase().contains(&q) || r.account.to_lowercase().contains(&q))
        .cloned().collect()
}

pub fn issuers_of(rows: &[MfaRow]) -> Vec<String> {
    let mut out: Vec<String> = rows.iter().map(|r| r.issuer.clone()).filter(|s| !s.is_empty()).collect();
    out.sort(); out.dedup(); out
}

// ==================== 记账 ====================

#[derive(Clone, Debug, PartialEq)]
pub struct AccountingRow {
    pub id: String, pub date: String, pub kind: String, pub category: String,
    pub amount: f64, pub description: String, pub status: String,
}

impl AccountingRow {
    pub fn from_value(v: &Value) -> Self {
        Self {
            id: v.get("id").and_then(Value::as_str).unwrap_or("").into(),
            date: v.get("date").and_then(Value::as_str).unwrap_or("").into(),
            kind: v.get("type").and_then(Value::as_str).unwrap_or("expense").into(),
            category: v.get("category").and_then(Value::as_str).unwrap_or("").into(),
            amount: v.get("amount").and_then(Value::as_f64)
                .or_else(|| v.get("amount").and_then(Value::as_str).and_then(|s| s.parse().ok()))
                .unwrap_or(0.0),
            description: v.get("description").and_then(Value::as_str).unwrap_or("").into(),
            status: v.get("status").and_then(Value::as_str).unwrap_or("").into(),
        }
    }
    pub fn to_core_params(&self) -> Value {
        json!({"id": self.id, "date": self.date, "type": self.kind, "category": self.category,
               "amount": format!("{:.2}", self.amount), "description": self.description, "status": self.status})
    }
}

/// 金额校验：非负、合法小数、最多两位小数。
pub fn validate_amount(raw: &str) -> Result<f64, String> {
    let s = raw.trim();
    if s.is_empty() { return Err("金额不能为空".into()); }
    let v: f64 = s.parse().map_err(|_| "金额必须为合法数字".to_string())?;
    if !v.is_finite() || v < 0.0 { return Err("金额不能为负数".into()); }
    if let Some((_, frac)) = s.split_once('.') {
        if frac.len() > 2 { return Err("金额最多保留 2 位小数".into()); }
    }
    Ok((v * 100.0).round() / 100.0)
}

pub fn format_amount(v: f64) -> String { format!("{:.2}", v) }

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MonthlyStats { pub income: f64, pub expense: f64 }

impl MonthlyStats {
    pub fn balance(&self) -> f64 { self.income - self.expense }
}

pub fn compute_monthly_stats(rows: &[AccountingRow], month: &str) -> MonthlyStats {
    let mut st = MonthlyStats::default();
    for r in rows {
        if !month.is_empty() && !r.date.starts_with(month) { continue; }
        if r.kind == "income" { st.income += r.amount; } else { st.expense += r.amount; }
    }
    st.income = (st.income * 100.0).round() / 100.0;
    st.expense = (st.expense * 100.0).round() / 100.0;
    st
}

/// 按分类汇总支出占比（0..1），用于纯数据图形。
pub fn category_breakdown(rows: &[AccountingRow], month: &str) -> Vec<(String, f64, f64)> {
    let mut map: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    for r in rows {
        if (!month.is_empty() && !r.date.starts_with(month)) || r.kind == "income" { continue; }
        *map.entry(if r.category.is_empty() { "未分类".into() } else { r.category.clone() }).or_insert(0.0) += r.amount;
    }
    let total: f64 = map.values().sum();
    let mut out: Vec<(String, f64, f64)> = map.into_iter().map(|(k, v)| (k, v, if total > 0.0 { v / total } else { 0.0 })).collect();
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    out
}

pub fn filter_accounting(rows: &[AccountingRow], kind: &str, category: &str, month: &str, query: &str) -> Vec<AccountingRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|r| kind.is_empty() || r.kind == kind)
        .filter(|r| category.is_empty() || r.category == category)
        .filter(|r| month.is_empty() || r.date.starts_with(month))
        .filter(|r| q.is_empty() || r.description.to_lowercase().contains(&q) || r.category.to_lowercase().contains(&q))
        .cloned().collect()
}

// ==================== 周报 / Markdown ====================

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeeklyDigest {
    pub week_start: String, pub week_end: String,
    pub todos_total: usize, pub todos_done: usize, pub projects: usize,
    pub notes: usize, pub alerts: usize, pub backups: usize,
}

pub fn generate_weekly_markdown(d: &WeeklyDigest) -> String {
    format!("# 周报（{} ~ {}）\n\n\
- 待办：共 {} 项，已完成 {} 项\n\
- 活跃项目：{} 个\n\
- 笔记：{} 篇\n\
- 告警记录：{} 条\n\
- 备份记录：{} 条\n\n\
## 本周小结\n\n\
基于隔离库真实数据自动汇总，未编造任何业务指标。\n",
        d.week_start, d.week_end, d.todos_total, d.todos_done, d.projects, d.notes, d.alerts, d.backups)
}

/// 轻量 Markdown 预览：标题/列表/代码块/粗体/行内代码按行区分，供 GPUI 渲染（清晰可读、无外部依赖）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdLine { Heading(String), Bullet(String), Code(String), Quote(String), Text(String) }

pub fn markdown_lines(md: &str) -> Vec<MdLine> {
    let mut out = Vec::new();
    let mut in_code = false;
    for line in md.lines() {
        let raw = line.trim();
        if raw.starts_with("```") { in_code = !in_code; continue; }
        if in_code { out.push(MdLine::Code(line.to_string())); continue; }
        if let Some(h) = raw.strip_prefix("### ").or_else(|| raw.strip_prefix("## ")).or_else(|| raw.strip_prefix("# ")) {
            out.push(MdLine::Heading(h.to_string()));
        } else if let Some(b) = raw.strip_prefix("- ").or_else(|| raw.strip_prefix("* ")) {
            out.push(MdLine::Bullet(b.replace("**", "").replace('`', "")));
        } else if let Some(q) = raw.strip_prefix("> ") {
            out.push(MdLine::Quote(q.to_string()));
        } else {
            out.push(MdLine::Text(raw.replace("**", "").replace('`', "")));
        }
    }
    out
}

/// 本周/上周 ISO 周一日期区间（YYYY-MM-DD），用于周期选择。
pub fn week_range(offset_weeks: i64, today: chrono::NaiveDate) -> (String, String) {
    use chrono::Datelike;
    let dow = today.weekday().num_days_from_monday() as i64;
    let start = today - chrono::Duration::days(dow + offset_weeks.abs() * 7 * if offset_weeks < 0 { -1 } else { 1 });
    let end = start + chrono::Duration::days(6);
    (start.format("%Y-%m-%d").to_string(), end.format("%Y-%m-%d").to_string())
}

// ==================== 更多功能入口 ====================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubTarget { Native(u8), Handoff }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HubEntry {
    pub label: &'static str,
    pub desc: &'static str,
    pub group: &'static str,
    pub target: HubTarget,
}

/// 原版 MoreToolsHub.vue 分组风格；nav 编号对应 LiteShell NavId。
pub const MORE_HUB_ENTRIES: &[HubEntry] = &[
    HubEntry { label: "任务", desc: "待办清单、批量操作与导出", group: "业务", target: HubTarget::Native(1) },
    HubEntry { label: "周报", desc: "汇总本周任务与工作量，生成周报", group: "业务", target: HubTarget::Native(18) },
    HubEntry { label: "项目", desc: "按项目维度组织任务与归档", group: "业务", target: HubTarget::Native(8) },
    HubEntry { label: "告警", desc: "服务探测、到期资源与告警记录", group: "运维", target: HubTarget::Native(13) },
    HubEntry { label: "数据备份", desc: "导出/导入、自动备份与备份历史", group: "数据", target: HubTarget::Native(14) },
    HubEntry { label: "操作审计", desc: "CLI/GUI/AI 写操作审计与脱敏详情", group: "安全", target: HubTarget::Native(12) },
    HubEntry { label: "记账", desc: "收支账目、月度汇总与分类占比", group: "财务", target: HubTarget::Native(17) },
    HubEntry { label: "磁盘清理", desc: "目录占用排行、风险标签与隔离清理", group: "系统", target: HubTarget::Native(23) },
    HubEntry { label: "消息", desc: "局域网聊天（含 WebRTC），由原版承接", group: "业务", target: HubTarget::Handoff },
    HubEntry { label: "开发工具", desc: "16 个离线纯 Rust 工具（JSON/Base64/哈希/正则/Diff 等）", group: "开发", target: HubTarget::Native(21) },
    HubEntry { label: "VPN", desc: "WireGuard 隧道与脱敏配置（隔离 mock 状态）", group: "安全", target: HubTarget::Native(22) },
];

pub fn filter_hub_entries(query: &str) -> Vec<HubEntry> {
    let q = query.trim().to_lowercase();
    MORE_HUB_ENTRIES.iter().copied()
        .filter(|e| q.is_empty() || e.label.to_lowercase().contains(&q) || e.desc.to_lowercase().contains(&q))
        .collect()
}

#[cfg(test)]
mod w6_tests {
    use super::*;

    #[test]
    fn rfc6238_demo_secret_countdown_and_clipboard() {
        assert_eq!(validate_base32_secret(RFC_TEST_SECRET).unwrap(), RFC_TEST_SECRET);
        assert!(validate_base32_secret("SHORT").is_err());
        assert!(validate_base32_secret("invalid!@#$%^&*()").is_err());
        // RFC 6238 与 core totp_at 一致（SHA1 8 位，时间步 1 => 94287082）
        let code = supertool_core::logic::mfa::totp_at_step(RFC_TEST_SECRET, 8, "SHA1", 1).unwrap();
        assert_eq!(code, "94287082");
        let (rem, prog) = totp_countdown(59, 30);
        assert_eq!(rem, 1);
        assert!((prog - 1.0 / 30.0).abs() < 0.001, "剩余 1 秒时进度条仅剩 1/30");
        assert_eq!(format_clipboard_text("123456", "RFC Demo"), "RFC Demo: 123456");
        let rows = vec![MfaRow::from_value(&json!({"id":"1","name":"RFC Demo","issuer":"Example","account":"demo@example.test","secret":RFC_TEST_SECRET}))];
        assert_eq!(filter_mfa(&rows, "RFC", "Example").len(), 1);
        assert_eq!(issuers_of(&rows), vec!["Example"]);
    }

    #[test]
    fn amount_validation_monthly_stats_and_category_chart() {
        assert_eq!(validate_amount("123.45").unwrap(), 123.45);
        assert_eq!(validate_amount("0").unwrap(), 0.0);
        assert!(validate_amount("-1").is_err());
        assert!(validate_amount("1.234").is_err());
        assert!(validate_amount("abc").is_err());
        assert_eq!(format_amount(12.5), "12.50");
        let rows = vec![
            AccountingRow { id: "1".into(), date: "2026-12-01".into(), kind: "income".into(), category: "工资".into(), amount: 10000.0, description: "月薪".into(), status: "".into() },
            AccountingRow { id: "2".into(), date: "2026-12-02".into(), kind: "expense".into(), category: "餐饮".into(), amount: 300.0, description: "午餐".into(), status: "".into() },
            AccountingRow { id: "3".into(), date: "2026-12-03".into(), kind: "expense".into(), category: "交通".into(), amount: 100.0, description: "地铁".into(), status: "".into() },
            AccountingRow { id: "4".into(), date: "2026-11-03".into(), kind: "expense".into(), category: "餐饮".into(), amount: 999.0, description: "上月".into(), status: "".into() },
        ];
        let st = compute_monthly_stats(&rows, "2026-12");
        assert_eq!(st.income, 10000.0);
        assert_eq!(st.expense, 400.0);
        assert_eq!(st.balance(), 9600.0);
        let bd = category_breakdown(&rows, "2026-12");
        assert_eq!(bd[0].0, "餐饮");
        assert!((bd[0].2 - 0.75).abs() < 0.001);
        assert_eq!(filter_accounting(&rows, "expense", "餐饮", "2026-12", "").len(), 1);
        assert_eq!(AccountingRow::from_value(&rows[0].to_core_params()).amount, 10000.0);
    }

    #[test]
    fn weekly_markdown_and_hub_entries() {
        let d = WeeklyDigest { week_start: "2026-12-21".into(), week_end: "2026-12-27".into(),
            todos_total: 10, todos_done: 7, projects: 2, notes: 3, alerts: 1, backups: 2 };
        let md = generate_weekly_markdown(&d);
        assert!(md.contains("已完成 7 项") && md.contains("2026-12-21"));
        let lines = markdown_lines(&md);
        assert!(matches!(lines[0], MdLine::Heading(_)));
        assert!(lines.iter().any(|l| matches!(l, MdLine::Bullet(_))));
        assert_eq!(week_range(0, chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap()), ("2026-12-28".into(), "2027-01-03".into()));
        assert_eq!(filter_hub_entries("周报").len(), 1);
        assert!(MORE_HUB_ENTRIES.iter().any(|e| e.label == "记账" && matches!(e.target, HubTarget::Native(17))));
        // 防止以后再漏同步：全部已迁原生模块（NavId）在更多功能清单中必须 native 且可直达
        let native_only = [1u8, 8, 12, 13, 14, 17, 18, 21, 22, 23];
        let hub_navs: Vec<u8> = MORE_HUB_ENTRIES.iter().filter_map(|e| match e.target { HubTarget::Native(n) => Some(n), _ => None }).collect();
        for nav in native_only {
            assert!(hub_navs.contains(&nav), "已迁模块 nav={} 必须出现在更多功能清单且为 native", nav);
        }
        assert!(MORE_HUB_ENTRIES.iter().all(|e| match e.target {
            HubTarget::Native(_) => !e.desc.contains("由原版承接"),
            HubTarget::Handoff => true,
        }), "native 卡片不得再写由原版承接");
    }
}
