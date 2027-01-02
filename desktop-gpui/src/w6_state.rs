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

// ==================== 记账（企业记账 AccountingBook.vue 对齐） ====================

pub const PAYMENT_METHODS: [&str; 5] = ["银行转账", "支付宝", "微信", "现金", "信用卡"];
pub const ATTACHMENT_EXTS: [&str; 7] = ["pdf", "png", "jpg", "jpeg", "gif", "bmp", "webp"];
pub const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;

pub fn kind_label(kind: &str) -> &'static str {
    if kind == "income" { "收入" } else { "支出" }
}

/// 财务类型值 -> 中文标签（禁裸英文）。
pub fn kind_from_label(label: &str) -> &'static str {
    if label == "收入" { "income" } else { "expense" }
}

pub fn status_label(status: &str) -> String {
    match status {
        "pending" => "待审批".into(),
        "approved" => "已审批".into(),
        "rejected" => "已驳回".into(),
        "reimbursed" => "已报销".into(),
        "confirmed" => "已确认".into(),
        "void" => "已作废".into(),
        other => other.to_string(),
    }
}

pub fn status_from_label(label: &str) -> &'static str {
    match label {
        "待审批" => "pending",
        "已审批" => "approved",
        "已驳回" => "rejected",
        "已报销" => "reimbursed",
        _ => "pending",
    }
}

pub fn can_approve_status(status: &str) -> bool { status == "pending" }
pub fn can_reimburse_status(status: &str) -> bool { status == "approved" }

pub fn format_amount(v: f64) -> String { format!("{:.2}", v) }

/// 千分位金额（对齐原版 formatMoney：1,234.50）。
pub fn format_money(amount: f64) -> String {
    let raw = format!("{:.2}", amount);
    let (neg, unsigned) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw.as_str()),
    };
    let (int_part, frac) = unsigned.split_once('.').unwrap_or((unsigned, "00"));
    let mut rev = String::new();
    for (i, ch) in int_part.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 { rev.push(','); }
        rev.push(ch);
    }
    let int_fmt: String = rev.chars().rev().collect();
    format!("{}{}.{}", if neg { "-" } else { "" }, int_fmt, frac)
}

pub fn format_date(date: &str) -> String { date.replace('-', "/") }

pub fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 { format!("{} B", bytes) }
    else if bytes < 1024 * 1024 { format!("{:.1} KB", bytes as f64 / 1024.0) }
    else { format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)) }
}

pub fn is_image_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
}

pub fn is_allowed_attachment_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    ATTACHMENT_EXTS.contains(&ext.as_str())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentInfo {
    pub path: String,
    pub name: String,
    pub file_type: String,
    pub size: u64,
}

impl AttachmentInfo {
    pub fn from_value(v: &Value) -> Option<Self> {
        let path = v.get("path").and_then(Value::as_str).unwrap_or("").to_string();
        let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if path.is_empty() && name.is_empty() { return None; }
        let file_type = v.get("type").and_then(Value::as_str).map(str::to_string)
            .unwrap_or_else(|| if is_image_name(&name) { "image".into() } else { "pdf".into() });
        let size = v.get("size").and_then(Value::as_u64)
            .or_else(|| v.get("size").and_then(Value::as_f64).map(|f| f.max(0.0) as u64))
            .unwrap_or(0);
        Some(Self { path, name, file_type, size })
    }
    pub fn to_value(&self) -> Value {
        json!({"path": self.path, "name": self.name, "type": self.file_type, "size": self.size})
    }
    pub fn is_image(&self) -> bool { self.file_type == "image" || is_image_name(&self.name) }
}

/// 用户刚选择/拖入的本地附件（尚未入库；保存时复制到 accounting-receipts）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFile {
    pub source_path: String,
    pub name: String,
    pub file_type: String,
    pub size: u64,
}

pub fn pending_file_from_path(path: &std::path::Path) -> Result<PendingFile, String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("附件").to_string();
    if !is_allowed_attachment_name(&name) { return Err(format!("不支持的文件格式: {}", name)); }
    let meta = std::fs::metadata(path).map_err(|_| format!("读取文件失败: {}", name))?;
    if !meta.is_file() { return Err(format!("不是有效文件: {}", name)); }
    let size = meta.len();
    if size > MAX_ATTACHMENT_BYTES { return Err(format!("附件超过 20MB 大小限制: {}", name)); }
    let file_type = if name.to_lowercase().ends_with(".pdf") { "pdf" } else { "image" };
    Ok(PendingFile { source_path: path.to_string_lossy().to_string(), name, file_type: file_type.into(), size })
}

/// 与 Tauri `upload_accounting_receipt` 同语义：把源文件复制到 app_dir/accounting-receipts，
/// 返回可持久化到 attachments_json 的附件信息（扩展名白名单 + 20MB 上限）。
pub fn store_attachment(app_dir: &std::path::Path, source: &std::path::Path, file_name: &str) -> Result<AttachmentInfo, String> {
    let receipt_dir = app_dir.join("accounting-receipts");
    std::fs::create_dir_all(&receipt_dir).map_err(|_| "创建存储目录失败".to_string())?;
    let meta = std::fs::metadata(source).map_err(|_| format!("读取文件失败: {}", file_name))?;
    if meta.len() > MAX_ATTACHMENT_BYTES { return Err("附件超过 20MB 大小限制".into()); }
    if !is_allowed_attachment_name(file_name) { return Err(format!("不支持的文件格式: {}", file_name)); }
    let ext_raw = file_name.rsplit('.').next().unwrap_or("png");
    let ext: String = ext_raw.chars().filter(|c| c.is_ascii_alphanumeric()).take(10).collect();
    let ext = if ext.is_empty() { "png".to_string() } else { ext };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let id = &id[..8.min(id.len())];
    let safe_name = format!("{}_{}.{}", chrono::Utc::now().format("%Y%m%d%H%M%S"), id, ext);
    let file_path = receipt_dir.join(safe_name);
    std::fs::copy(source, &file_path).map_err(|_| "保存附件失败".to_string())?;
    let file_type = if ext.eq_ignore_ascii_case("pdf") { "pdf" } else { "image" };
    Ok(AttachmentInfo {
        path: file_path.to_string_lossy().to_string(),
        name: file_name.to_string(),
        file_type: file_type.to_string(),
        size: meta.len(),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccountingRow {
    pub id: String,
    pub date: String,
    pub kind: String,
    pub category: String,
    pub amount: f64,
    pub description: String,
    pub status: String,
    pub voucher_number: String,
    pub entity: String,
    pub project: String,
    pub supplier: String,
    pub invoice_number: String,
    pub tax_amount: Option<f64>,
    pub payment_method: String,
    pub approver: String,
    pub attachments: Vec<AttachmentInfo>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Default for AccountingRow {
    fn default() -> Self {
        Self {
            id: String::new(), date: String::new(), kind: "expense".into(), category: String::new(),
            amount: 0.0, description: String::new(), status: "pending".into(), voucher_number: String::new(),
            entity: String::new(), project: String::new(), supplier: String::new(), invoice_number: String::new(),
            tax_amount: None, payment_method: String::new(), approver: String::new(), attachments: Vec::new(),
            created_by: String::new(), created_at: String::new(), updated_at: String::new(),
        }
    }
}

impl AccountingRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let amount = v.get("amount").and_then(Value::as_f64)
            .or_else(|| v.get("amount").and_then(Value::as_str).and_then(|s| s.parse().ok()))
            .unwrap_or(0.0);
        let tax_amount = v.get("tax_amount").and_then(Value::as_f64)
            .or_else(|| v.get("tax_amount").and_then(Value::as_str).and_then(|s| s.parse().ok()));
        let attachments = match v.get("attachments_json") {
            Some(Value::Array(arr)) => arr.iter().filter_map(AttachmentInfo::from_value).collect(),
            Some(Value::String(raw)) if !raw.trim().is_empty() => {
                serde_json::from_str::<Value>(raw).ok()
                    .and_then(|parsed| parsed.as_array().cloned())
                    .map(|arr| arr.iter().filter_map(AttachmentInfo::from_value).collect())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let status = s("status");
        Self {
            id: s("id"), date: s("date"), kind: { let k = s("type"); if k.is_empty() { "expense".into() } else { k } },
            category: s("category"), amount, description: s("description"),
            status: if status.is_empty() { "pending".into() } else { status },
            voucher_number: s("voucher_number"), entity: s("entity"), project: s("project"),
            supplier: s("supplier"), invoice_number: s("invoice_number"), tax_amount,
            payment_method: s("payment_method"), approver: s("approver"), attachments,
            created_by: s("createdBy"), created_at: s("createdAt"), updated_at: s("updatedAt"),
        }
    }

    pub fn attachments_json(&self) -> String {
        let arr: Vec<Value> = self.attachments.iter().map(AttachmentInfo::to_value).collect();
        serde_json::to_string(&arr).unwrap_or_else(|_| "[]".into())
    }

    /// 发往 core 的参数：金额/税额保持数值类型（core 用 as_f64 读取），附件为 JSON 字符串。
    pub fn to_core_params(&self) -> Value {
        json!({
            "id": self.id,
            "date": self.date,
            "type": self.kind,
            "category": self.category,
            "amount": self.amount,
            "description": self.description,
            "status": self.status,
            "voucher_number": self.voucher_number,
            "entity": self.entity,
            "project": self.project,
            "supplier": self.supplier,
            "invoice_number": self.invoice_number,
            "tax_amount": self.tax_amount.unwrap_or(0.0),
            "payment_method": self.payment_method,
            "approver": self.approver,
            "attachments_json": self.attachments_json(),
        })
    }

    pub fn kind_label(&self) -> &'static str { kind_label(&self.kind) }
    pub fn status_label(&self) -> String { status_label(&self.status) }
    pub fn can_approve(&self) -> bool { can_approve_status(&self.status) }
    pub fn can_reimburse(&self) -> bool { can_reimburse_status(&self.status) }
    pub fn signed_money(&self) -> String {
        format!("{}{}¥{}", if self.kind == "income" { "+" } else { "-" }, "", format_money(self.amount))
    }
    pub fn tax_display(&self) -> String {
        match self.tax_amount {
            Some(v) if v > 0.0 => format!("¥{}", format_money(v)),
            _ => "—".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountingCategory {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub icon: String,
    pub sort_order: i64,
    pub builtin: bool,
}

impl AccountingCategory {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let kind = { let t = s("type"); if t.is_empty() { "expense".into() } else { t } };
        Self {
            id: s("id"), name: s("name"), kind, icon: s("icon"),
            sort_order: v.get("sortOrder").and_then(Value::as_i64).unwrap_or(0),
            builtin: v.get("builtin").and_then(Value::as_bool).unwrap_or(false),
        }
    }
}

/// 原版 getEnterpriseCategories()：后端尚无分类时的内置企业分类回退。
pub fn enterprise_categories() -> Vec<AccountingCategory> {
    let mk = |id: &str, name: &str, kind: &str, icon: &str, sort_order: i64| AccountingCategory {
        id: id.into(), name: name.into(), kind: kind.into(), icon: icon.into(), sort_order, builtin: true,
    };
    vec![
        mk("e1", "服务器费用", "expense", "🖥️", 1),
        mk("e2", "办公采购", "expense", "📦", 2),
        mk("e3", "差旅费", "expense", "✈️", 3),
        mk("e4", "业务招待", "expense", "🍽️", 4),
        mk("e5", "工资薪酬", "expense", "💰", 5),
        mk("e6", "技术服务费", "expense", "🔧", 6),
        mk("e7", "房租水电", "expense", "🏢", 7),
        mk("e8", "营销推广", "expense", "📢", 8),
        mk("e9", "税费", "expense", "🏛️", 9),
        mk("e10", "其他", "expense", "📌", 10),
        mk("i1", "客户回款", "income", "💵", 1),
        mk("i2", "项目收入", "income", "📊", 2),
        mk("i3", "投资收益", "income", "📈", 3),
        mk("i4", "其他收入", "income", "💎", 4),
    ]
}

pub fn parse_accounting_categories(value: &Value) -> Vec<AccountingCategory> {
    let Some(arr) = value.get("categories").and_then(Value::as_array)
        .or_else(|| value.as_array()) else { return Vec::new(); };
    arr.iter().map(AccountingCategory::from_value).filter(|c| !c.name.is_empty()).collect()
}

/// 原版 effectiveCategories：库内有分类用库内，否则回退到内置企业分类（唯一来源）。
pub fn effective_categories(stored: &[AccountingCategory]) -> Vec<AccountingCategory> {
    if stored.is_empty() { enterprise_categories() } else { stored.to_vec() }
}

pub fn categories_for_kind(cats: &[AccountingCategory], kind: &str) -> Vec<AccountingCategory> {
    cats.iter().filter(|c| c.kind == kind).cloned().collect()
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

pub fn valid_date_str(raw: &str) -> bool {
    let s = raw.trim();
    s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

pub fn parse_tax_amount(raw: &str) -> Result<Option<f64>, String> {
    let s = raw.trim();
    if s.is_empty() { return Ok(None); }
    let v = validate_amount(s)?;
    Ok(Some(v))
}

/// 凭证表单校验：与原版 formValid（category && amount>0 && date）一致，并给出中文错误。
pub fn validate_voucher_form(date: &str, category: &str, amount_raw: &str) -> Result<f64, String> {
    if date.trim().is_empty() { return Err("请填写日期".into()); }
    if !valid_date_str(date) { return Err("日期格式应为 YYYY-MM-DD".into()); }
    if category.trim().is_empty() { return Err("请选择分类".into()); }
    let amount = validate_amount(amount_raw)?;
    if amount <= 0.0 { return Err("金额必须大于 0".into()); }
    Ok(amount)
}

pub fn compute_daily_avg(total_expense: f64, start: &str, end: &str) -> f64 {
    let days = match (chrono::NaiveDate::parse_from_str(start, "%Y-%m-%d"), chrono::NaiveDate::parse_from_str(end, "%Y-%m-%d")) {
        (Ok(s), Ok(e)) => ((e - s).num_days() + 1).max(1) as f64,
        _ => 1.0,
    };
    total_expense / days
}

pub fn compute_mom(current: f64, prev: f64) -> i64 {
    if prev == 0.0 {
        if current > 0.0 { 999 } else { 0 }
    } else {
        (((current - prev) / prev) * 100.0).round() as i64
    }
}

/// 对齐原版卡片环比文案：income Mom>=999 显示「新增」，支出恒显示百分比。
pub fn mom_label(mom: i64, income: bool) -> Option<String> {
    if mom == 0 { return None; }
    let arrow = if mom >= 0 { "↑" } else { "↓" };
    if income && mom >= 999 {
        Some(format!("{}新增 环比", arrow))
    } else {
        Some(format!("{}{}% 环比", arrow, mom.abs()))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CategoryAmount { pub category: String, pub amount: f64 }

#[derive(Clone, Debug, PartialEq)]
pub struct AccountingStats {
    pub total_income: f64,
    pub total_expense: f64,
    pub balance: f64,
    pub pending_amount: f64,
    pub reimbursed_amount: f64,
    pub daily_avg: f64,
    pub income_mom: i64,
    pub expense_mom: i64,
    pub by_category: Vec<CategoryAmount>,
}

impl Default for AccountingStats {
    fn default() -> Self {
        Self {
            total_income: 0.0, total_expense: 0.0, balance: 0.0, pending_amount: 0.0,
            reimbursed_amount: 0.0, daily_avg: 0.0, income_mom: 0, expense_mom: 0, by_category: Vec::new(),
        }
    }
}

pub fn parse_accounting_stats(current: &Value, previous: Option<&Value>, start_date: &str, end_date: &str) -> AccountingStats {
    let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let total_income = num(current, "totalIncome");
    let total_expense = num(current, "totalExpense");
    let by_category = current.get("byCategory").and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| {
            let category = v.get("category").and_then(Value::as_str).unwrap_or("").to_string();
            let amount = v.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
            if category.is_empty() { None } else { Some(CategoryAmount { category, amount }) }
        }).collect()).unwrap_or_default();
    let (income_mom, expense_mom) = match previous {
        Some(prev) => (
            compute_mom(total_income, num(prev, "totalIncome")),
            compute_mom(total_expense, num(prev, "totalExpense")),
        ),
        None => (0, 0),
    };
    AccountingStats {
        total_income, total_expense, balance: total_income - total_expense,
        pending_amount: num(current, "pendingAmount"),
        reimbursed_amount: num(current, "reimbursedAmount"),
        daily_avg: compute_daily_avg(total_expense, start_date, end_date),
        income_mom, expense_mom, by_category,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CategoryShare { pub category: String, pub amount: f64, pub percent: i64 }

pub fn top_expense_categories(stats: &AccountingStats) -> Vec<CategoryShare> {
    if stats.total_expense <= 0.0 { return Vec::new(); }
    let mut items: Vec<CategoryAmount> = stats.by_category.iter().filter(|c| c.amount > 0.0).cloned().collect();
    items.sort_by(|a, b| b.amount.partial_cmp(&a.amount).unwrap_or(std::cmp::Ordering::Equal));
    items.into_iter().take(5).map(|c| CategoryShare {
        percent: ((c.amount / stats.total_expense) * 100.0).round() as i64,
        category: c.category, amount: c.amount,
    }).collect()
}

mod date_util {
    use chrono::{Datelike, Duration, NaiveDate};

    pub fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap_or_else(|| NaiveDate::from_ymd_opt(2000, 1, 1).unwrap())
    }

    pub fn last_day(y: i32, m: u32) -> u32 {
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        (ymd(ny, nm, 1) - Duration::days(1)).day()
    }

    pub fn shift_month(y: i32, m: u32, delta: i32) -> (i32, u32) {
        let total = y * 12 + (m as i32 - 1) + delta;
        (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
    }

    pub fn fmt(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }
}

/// 统计周期日期区间（YYYY-MM-DD，含首尾），对齐原版 getDateRange。
pub fn accounting_period_range(period: &str, custom_start: &str, custom_end: &str, today: chrono::NaiveDate) -> (String, String) {
    use chrono::Datelike;
    use date_util::*;
    let y = today.year();
    let m = today.month();
    match period {
        "lastMonth" => {
            let (py, pm) = shift_month(y, m, -1);
            (fmt(ymd(py, pm, 1)), fmt(ymd(py, pm, last_day(py, pm))))
        }
        "quarter" => {
            let q_start = ((m - 1) / 3) * 3 + 1;
            let q_end = q_start + 2;
            (fmt(ymd(y, q_start, 1)), fmt(ymd(y, q_end, last_day(y, q_end))))
        }
        "year" => (fmt(ymd(y, 1, 1)), fmt(ymd(y, 12, 31))),
        "custom" => {
            if custom_start.trim().is_empty() || custom_end.trim().is_empty() {
                (fmt(ymd(y, m, 1)), fmt(ymd(y, m, last_day(y, m))))
            } else {
                (custom_start.trim().to_string(), custom_end.trim().to_string())
            }
        }
        _ => (fmt(ymd(y, m, 1)), fmt(ymd(y, m, last_day(y, m)))),
    }
}

/// 上一周期区间，用于环比（自定义周期无上一周期）。
pub fn accounting_previous_range(period: &str, today: chrono::NaiveDate) -> Option<(String, String)> {
    use chrono::Datelike;
    use date_util::*;
    let y = today.year();
    let m = today.month();
    match period {
        "month" => {
            let (py, pm) = shift_month(y, m, -1);
            Some((fmt(ymd(py, pm, 1)), fmt(ymd(py, pm, last_day(py, pm)))))
        }
        "lastMonth" => {
            let (py, pm) = shift_month(y, m, -2);
            Some((fmt(ymd(py, pm, 1)), fmt(ymd(py, pm, last_day(py, pm)))))
        }
        "quarter" => {
            let cur_q_start = ((m - 1) / 3) * 3 + 1;
            let (py, pm) = shift_month(y, cur_q_start, -3);
            let (ey, em) = shift_month(py, pm, 2);
            Some((fmt(ymd(py, pm, 1)), fmt(ymd(ey, em, last_day(ey, em)))))
        }
        "year" => Some((fmt(ymd(y - 1, 1, 1)), fmt(ymd(y - 1, 12, 31)))),
        _ => None,
    }
}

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountingQuery {
    pub start_date: String,
    pub end_date: String,
    pub page: usize,
    pub page_size: usize,
    pub kind: String,
    pub category: String,
    pub status: String,
    pub payment_method: String,
    pub entity: String,
    pub project: String,
    pub search: String,
}

impl AccountingQuery {
    pub fn to_params(&self) -> Value {
        let mut p = serde_json::Map::new();
        p.insert("startDate".into(), json!(self.start_date));
        p.insert("endDate".into(), json!(self.end_date));
        p.insert("page".into(), json!(self.page.max(1)));
        p.insert("pageSize".into(), json!(self.page_size.max(1)));
        if self.kind != "all" && !self.kind.is_empty() { p.insert("type".into(), json!(self.kind)); }
        if !self.category.is_empty() { p.insert("category".into(), json!(self.category)); }
        if self.status != "all" && !self.status.is_empty() { p.insert("status".into(), json!(self.status)); }
        if !self.payment_method.is_empty() { p.insert("payment_method".into(), json!(self.payment_method)); }
        if !self.entity.is_empty() { p.insert("entity".into(), json!(self.entity)); }
        if !self.project.is_empty() { p.insert("project".into(), json!(self.project)); }
        if !self.search.is_empty() { p.insert("search".into(), json!(self.search)); }
        Value::Object(p)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrendPoint { pub month: String, pub income: f64, pub expense: f64, pub count: u32 }

/// 合并 core get_accounting_trend 返回的 [{month,type,total}]，按月份升序（对齐原版 loadTrend）。
pub fn parse_accounting_trend(value: &Value) -> Vec<TrendPoint> {
    let Some(arr) = value.as_array() else { return Vec::new(); };
    let mut map: std::collections::BTreeMap<String, TrendPoint> = std::collections::BTreeMap::new();
    for row in arr {
        let month = row.get("month").and_then(Value::as_str).unwrap_or("").to_string();
        if month.is_empty() { continue; }
        let total = row.get("total").and_then(Value::as_f64).unwrap_or(0.0);
        let entry = map.entry(month.clone()).or_insert_with(|| TrendPoint { month, income: 0.0, expense: 0.0, count: 0 });
        match row.get("type").and_then(Value::as_str).unwrap_or("") {
            "income" => entry.income = total,
            "expense" => entry.expense = total,
            _ => {}
        }
        entry.count += 1;
    }
    map.into_values().collect()
}

pub fn trend_max(points: &[TrendPoint]) -> f64 {
    let mut max = 0.0_f64;
    for p in points { max = max.max(p.income).max(p.expense); }
    if max > 0.0 { max } else { 1.0 }
}

/// 原版坐标系：图表高 200，纵向基线 y=170，最高 y=20（150px 绘图区）。
pub fn trend_value_y(value: f64, max: f64) -> f32 {
    let max = if max > 0.0 { max } else { 1.0 };
    (170.0 - (value / max) * 150.0) as f32
}

pub fn trend_bar_height(value: f64, max: f64) -> f32 {
    (170.0 - trend_value_y(value, max)).max(0.0)
}

pub fn format_axis_value(val: f64) -> String {
    if val >= 10000.0 { format!("{:.1}万", val / 10000.0) }
    else if val >= 1000.0 { format!("{:.1}k", val / 1000.0) }
    else { format!("{}", val.round() as i64) }
}

pub fn trend_grid_lines(max: f64) -> Vec<(f32, String)> {
    let max = if max > 0.0 { max } else { 1.0 };
    (0..=4).map(|i| {
        let val = ((max / 4.0) * i as f64).round();
        (trend_value_y(val, max), format_axis_value(val))
    }).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct BudgetItem { pub id: String, pub category: String, pub amount: f64, pub period: String }

impl BudgetItem {
    pub fn from_value(v: &Value) -> Self {
        Self {
            id: v.get("id").and_then(Value::as_str).unwrap_or("").into(),
            category: v.get("category").and_then(Value::as_str).unwrap_or("").into(),
            amount: v.get("amount").and_then(Value::as_f64).unwrap_or(0.0),
            period: v.get("period").and_then(Value::as_str).unwrap_or("monthly").into(),
        }
    }
    pub fn period_label(&self) -> &'static str { if self.period == "yearly" { "年度" } else { "月度" } }
}

pub fn parse_budgets(value: &Value) -> Vec<BudgetItem> {
    value.as_array().map(|arr| arr.iter().map(BudgetItem::from_value).filter(|b| !b.category.is_empty()).collect()).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct BudgetAlert { pub category: String, pub budget: f64, pub spent: f64, pub percent: f64, pub over: bool }

impl BudgetAlert {
    pub fn from_value(v: &Value) -> Self {
        Self {
            category: v.get("category").and_then(Value::as_str).unwrap_or("").into(),
            budget: v.get("budget").and_then(Value::as_f64).unwrap_or(0.0),
            spent: v.get("spent").and_then(Value::as_f64).unwrap_or(0.0),
            percent: v.get("percent").and_then(Value::as_f64).unwrap_or(0.0),
            over: v.get("over").and_then(Value::as_bool).unwrap_or(false),
        }
    }
    pub fn percent_round(&self) -> i64 { self.percent.round() as i64 }
}

pub fn parse_budget_alerts(value: &Value) -> Vec<BudgetAlert> {
    value.as_array().map(|arr| arr.iter().map(BudgetAlert::from_value).filter(|a| !a.category.is_empty()).collect()).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemplateItem {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub category: String,
    pub amount: f64,
    pub description: String,
    pub entity: String,
    pub project: String,
    pub supplier: String,
    pub payment_method: String,
    pub tax_rate: f64,
    pub use_count: i64,
}

impl TemplateItem {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            id: s("id"), name: s("name"), kind: { let t = s("type"); if t.is_empty() { "expense".into() } else { t } },
            category: s("category"),
            amount: v.get("amount").and_then(Value::as_f64).unwrap_or(0.0),
            description: s("description"), entity: s("entity"), project: s("project"),
            supplier: s("supplier"), payment_method: s("payment_method"),
            tax_rate: v.get("tax_rate").and_then(Value::as_f64).unwrap_or(0.0),
            use_count: v.get("use_count").and_then(Value::as_i64).unwrap_or(0),
        }
    }
}

pub fn parse_templates(value: &Value) -> Vec<TemplateItem> {
    value.as_array().map(|arr| arr.iter().map(TemplateItem::from_value).filter(|t| !t.name.is_empty()).collect()).unwrap_or_default()
}

/// 从当前凭据推算模板税额/税率（对齐原版 saveAsTemplate：tax_amount / amount * 100，四舍五入整数）。
pub fn template_tax_rate(tax_amount: Option<f64>, amount: f64) -> f64 {
    match tax_amount {
        Some(t) if t > 0.0 && amount > 0.0 => ((t / amount) * 100.0).round(),
        _ => 0.0,
    }
}

/// 使用模板时预填税额（对齐原版 useTemplate：amount * tax_rate / 100）。
pub fn template_tax_amount(amount: f64, tax_rate: f64) -> f64 {
    if tax_rate > 0.0 && amount > 0.0 { (amount * tax_rate).round() / 100.0 } else { 0.0 }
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
    HubEntry { label: "磁盘清理", desc: "缓存与项目产物清理、空间占用分析（rind）", group: "系统", target: HubTarget::Native(23) },
    HubEntry { label: "设置", desc: "AI 模型配置、数据备份与审计日志", group: "系统", target: HubTarget::Native(7) },
    HubEntry { label: "消息", desc: "局域网聊天、LocalSend 文件互传与 RustDesk 远控", group: "业务", target: HubTarget::Native(24) },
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
            AccountingRow { id: "1".into(), date: "2026-12-01".into(), kind: "income".into(), category: "工资".into(), amount: 10000.0, description: "月薪".into(), status: "".into(), ..Default::default() },
            AccountingRow { id: "2".into(), date: "2026-12-02".into(), kind: "expense".into(), category: "餐饮".into(), amount: 300.0, description: "午餐".into(), status: "".into(), ..Default::default() },
            AccountingRow { id: "3".into(), date: "2026-12-03".into(), kind: "expense".into(), category: "交通".into(), amount: 100.0, description: "地铁".into(), status: "".into(), ..Default::default() },
            AccountingRow { id: "4".into(), date: "2026-11-03".into(), kind: "expense".into(), category: "餐饮".into(), amount: 999.0, description: "上月".into(), status: "".into(), ..Default::default() },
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
        assert!(MORE_HUB_ENTRIES.iter().any(|e| e.label == "设置" && matches!(e.target, HubTarget::Native(7))));
        // 防止以后再漏同步：全部已迁原生模块（NavId）在更多功能清单中必须 native 且可直达
        let native_only = [1u8, 7, 8, 12, 13, 14, 17, 18, 21, 22, 23, 24];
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

#[cfg(test)]
mod accounting_state_tests {
    use super::*;
    use chrono::NaiveDate;
    use serde_json::json;

    #[test]
    fn money_date_labels_and_enterprise_category_fallback() {
        assert_eq!(format_money(1234.5), "1,234.50");
        assert_eq!(format_money(1234567.891), "1,234,567.89");
        assert_eq!(format_money(-12.0), "-12.00");
        assert_eq!(format_date("2026-12-30"), "2026/12/30");
        assert_eq!(kind_label("expense"), "支出");
        assert_eq!(kind_label("income"), "收入");
        assert_eq!(kind_from_label("收入"), "income");
        assert_eq!(kind_from_label("支出"), "expense");
        assert_eq!(status_label("pending"), "待审批");
        assert_eq!(status_label("approved"), "已审批");
        assert_eq!(status_label("rejected"), "已驳回");
        assert_eq!(status_label("reimbursed"), "已报销");
        assert_eq!(format_file_size(1024), "1.0 KB");
        assert_eq!(format_file_size(2 * 1024 * 1024), "2.0 MB");

        // 无分类时回退 14 个内置企业分类（10 支出 + 4 收入）
        let fallback = effective_categories(&[]);
        assert_eq!(fallback.len(), 14);
        assert!(fallback.iter().all(|c| c.builtin));
        assert_eq!(categories_for_kind(&fallback, "expense").len(), 10);
        assert_eq!(categories_for_kind(&fallback, "income").len(), 4);
        // 有库内分类时只用库内（不混入内置）
        let stored = vec![AccountingCategory { id: "c1".into(), name: "云服务".into(), kind: "expense".into(), icon: "☁".into(), sort_order: 1, builtin: false }];
        assert_eq!(effective_categories(&stored).len(), 1);
        let parsed = parse_accounting_categories(&json!([{"id":"c9","name":"云服务","type":"expense","icon":"☁","sortOrder":3}]));
        assert_eq!(parsed[0].name, "云服务");
        assert_eq!(parsed[0].kind, "expense");
        assert!(!parsed[0].builtin);
    }

    #[test]
    fn period_ranges_and_previous_ranges_cross_year() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        assert_eq!(accounting_period_range("month", "", "", today), ("2026-12-01".into(), "2026-12-31".into()));
        assert_eq!(accounting_period_range("lastMonth", "", "", today), ("2026-11-01".into(), "2026-11-30".into()));
        assert_eq!(accounting_period_range("quarter", "", "", today), ("2026-10-01".into(), "2026-12-31".into()));
        assert_eq!(accounting_period_range("year", "", "", today), ("2026-01-01".into(), "2026-12-31".into()));
        assert_eq!(accounting_period_range("custom", "2026-01-05", "2026-02-06", today), ("2026-01-05".into(), "2026-02-06".into()));
        assert_eq!(accounting_previous_range("month", today), Some(("2026-11-01".into(), "2026-11-30".into())));
        assert_eq!(accounting_previous_range("lastMonth", today), Some(("2026-10-01".into(), "2026-10-31".into())));
        assert_eq!(accounting_previous_range("quarter", today), Some(("2026-07-01".into(), "2026-09-30".into())));
        assert_eq!(accounting_previous_range("year", today), Some(("2025-01-01".into(), "2025-12-31".into())));
        assert_eq!(accounting_previous_range("custom", today), None);

        // 1 月与 Q1 跨年回退
        let jan = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        assert_eq!(accounting_period_range("lastMonth", "", "", jan), ("2025-12-01".into(), "2025-12-31".into()));
        assert_eq!(accounting_period_range("quarter", "", "", jan), ("2026-01-01".into(), "2026-03-31".into()));
        assert_eq!(accounting_previous_range("quarter", jan), Some(("2025-10-01".into(), "2025-12-31".into())));
        // 23 日为当前月最后一天的下一个月边界测试通过 last_day 处理
        let dec = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert_eq!(accounting_period_range("lastMonth", "", "", dec), ("2026-11-01".into(), "2026-11-30".into()));
    }

    #[test]
    fn stats_compute_daily_avg_mom_and_top_categories() {
        let cur = json!({
            "totalIncome": 1000.0, "totalExpense": 2500.0, "balance": -1500.0,
            "pendingAmount": 800.0, "reimbursedAmount": 300.0,
            "byCategory": [
                {"category":"差旅费","amount":1500.0},
                {"category":"办公采购","amount":600.0},
                {"category":"其他","amount":400.0}
            ]
        });
        let prev = json!({"totalIncome": 0.0, "totalExpense": 2000.0});
        let st = parse_accounting_stats(&cur, Some(&prev), "2026-12-01", "2026-12-10");
        assert_eq!(st.total_income, 1000.0);
        assert_eq!(st.balance, -1500.0);
        assert_eq!(st.pending_amount, 800.0);
        assert_eq!(st.reimbursed_amount, 300.0);
        assert!((st.daily_avg - 250.0).abs() < 0.001);
        assert_eq!(st.income_mom, 999);
        assert_eq!(st.expense_mom, 25);
        assert_eq!(mom_label(999, true).as_deref(), Some("↑新增 环比"));
        assert_eq!(mom_label(-25, false).as_deref(), Some("↓25% 环比"));
        assert_eq!(mom_label(0, false), None);
        let top = top_expense_categories(&st);
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].category, "差旅费");
        assert_eq!(top[0].percent, 60);
        assert_eq!(top[1].percent, 24);
    }

    #[test]
    fn trend_merges_months_sorts_and_computes_geometry() {
        let raw = json!([
            {"month":"2026-11","type":"income","total":500.0},
            {"month":"2026-11","type":"expense","total":200.0},
            {"month":"2026-12","type":"income","total":1500.0},
            {"month":"2026-12","type":"expense","total":800.0}
        ]);
        let pts = parse_accounting_trend(&raw);
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0].month, "2026-11");
        assert_eq!(pts[0].income, 500.0);
        assert_eq!(pts[0].expense, 200.0);
        assert_eq!(pts[1].month, "2026-12");
        assert_eq!(pts[1].count, 2);
        assert_eq!(trend_max(&pts), 1500.0);
        assert!((trend_value_y(1500.0, 1500.0) - 20.0).abs() < 0.01);
        assert!((trend_value_y(0.0, 1500.0) - 170.0).abs() < 0.01);
        assert!((trend_bar_height(800.0, 1500.0) - 80.0).abs() < 0.5);
        let grid = trend_grid_lines(1500.0);
        assert_eq!(grid.len(), 5);
        assert_eq!(grid[4].1, "1.5k");
        assert_eq!(format_axis_value(12000.0), "1.2万");
        assert_eq!(format_axis_value(500.0), "500");
        assert_eq!(trend_max(&[]), 1.0);
    }

    #[test]
    fn voucher_form_validation_tax_and_query_params() {
        assert_eq!(validate_voucher_form("2026-12-30", "差旅费", "128.50").unwrap(), 128.5);
        assert!(validate_voucher_form("", "差旅费", "128.5").unwrap_err().contains("日期"));
        assert!(validate_voucher_form("2026-13-40", "差旅费", "128.5").unwrap_err().contains("YYYY-MM-DD"));
        assert!(validate_voucher_form("2026-12-30", "", "128.5").unwrap_err().contains("分类"));
        assert!(validate_voucher_form("2026-12-30", "差旅费", "0").unwrap_err().contains("大于 0"));
        assert_eq!(parse_tax_amount("").unwrap(), None);
        assert_eq!(parse_tax_amount("7.71").unwrap(), Some(7.71));
        assert!(parse_tax_amount("-1").is_err());
        let q = AccountingQuery {
            start_date: "2026-12-01".into(), end_date: "2026-12-31".into(), page: 2, page_size: 50,
            kind: "expense".into(), category: "差旅费".into(), status: "pending".into(),
            payment_method: "支付宝".into(), entity: "总部".into(), project: "P1".into(), search: "机票".into(),
        };
        let p = q.to_params();
        assert_eq!(p["type"], "expense");
        assert_eq!(p["page"], 2);
        assert_eq!(p["payment_method"], "支付宝");
        assert_eq!(p["search"], "机票");
        // all/空 不传入参数
        let q2 = AccountingQuery { start_date: "2026-12-01".into(), end_date: "2026-12-31".into(), page: 1, page_size: 50, kind: "all".into(), ..Default::default() };
        let p2 = q2.to_params();
        assert!(p2.get("type").is_none());
        assert!(p2.get("status").is_none());
    }

    #[test]
    fn row_params_keep_numeric_amount_full_fields_and_attachments_json() {
        let row = AccountingRow {
            id: "r1".into(), date: "2026-12-30".into(), kind: "expense".into(), category: "差旅费".into(),
            amount: 128.5, description: "机票".into(), status: "pending".into(),
            voucher_number: "PZ-1".into(), entity: "总部".into(), project: "P1".into(),
            supplier: "携程".into(), invoice_number: "INV-9".into(), tax_amount: Some(7.71),
            payment_method: "支付宝".into(), approver: "王经理".into(),
            attachments: vec![AttachmentInfo { path: "/tmp/a.png".into(), name: "a.png".into(), file_type: "image".into(), size: 12 }],
            ..Default::default()
        };
        let params = row.to_core_params();
        assert!(params["amount"].is_number(), "amount 必须是数值，否则 core add 会落库为 0");
        assert_eq!(params["amount"].as_f64(), Some(128.5));
        assert_eq!(params["tax_amount"].as_f64(), Some(7.71));
        assert_eq!(params["payment_method"], "支付宝");
        assert!(params["attachments_json"].is_string());
        assert!(params["attachments_json"].as_str().unwrap().contains("a.png"));
        // 回读 core 返回的 JSON（attachments_json 为数组）
        let back = AccountingRow::from_value(&json!({
            "id":"r1","date":"2026-12-30","type":"expense","category":"差旅费","amount":128.5,
            "description":"机票","status":"pending","voucher_number":"PZ-1","entity":"总部","project":"P1",
            "supplier":"携程","invoice_number":"INV-9","tax_amount":7.71,"payment_method":"支付宝","approver":"王经理",
            "attachments_json":[{"path":"/tmp/a.png","name":"a.png","type":"image","size":12}]
        }));
        assert_eq!(back, row);
        assert_eq!(back.tax_display(), "¥7.71");
        assert_eq!(back.signed_money(), "-¥128.50");
        assert_eq!(back.attachments.len(), 1);
        assert!(back.can_approve() && !back.can_reimburse());
        assert_eq!(template_tax_rate(Some(7.71), 128.5), 6.0);
        assert_eq!(template_tax_amount(100.0, 6.0), 6.0);
    }

    #[test]
    fn attachment_validation_and_store_copy_under_receipts() {
        let dir = std::env::temp_dir().join(format!("acc-state-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("receipt.png");
        std::fs::write(&png, b"fake-png-bytes").unwrap();
        let bad = dir.join("evil.exe");
        std::fs::write(&bad, b"x").unwrap();
        let pending = pending_file_from_path(&png).unwrap();
        assert_eq!(pending.name, "receipt.png");
        assert_eq!(pending.file_type, "image");
        assert_eq!(pending.size, 14);
        assert!(pending_file_from_path(&bad).unwrap_err().contains("不支持的文件格式"));
        let app_dir = dir.join("app");
        let stored = store_attachment(&app_dir, &png, "receipt.png").unwrap();
        assert!(stored.path.contains("accounting-receipts"));
        assert!(std::path::Path::new(&stored.path).is_file());
        assert_eq!(std::fs::read(&stored.path).unwrap(), b"fake-png-bytes");
        assert_eq!(stored.name, "receipt.png");
        assert!(stored.is_image());
        let pdf = dir.join("f.pdf");
        std::fs::write(&pdf, b"%PDF").unwrap();
        let stored_pdf = store_attachment(&app_dir, &pdf, "f.pdf").unwrap();
        assert!(!stored_pdf.is_image());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn budget_template_parsing() {
        let budgets = parse_budgets(&json!([{"id":"b1","category":"差旅费","amount":5000.0,"period":"monthly"}]));
        assert_eq!(budgets[0].period_label(), "月度");
        let alerts = parse_budget_alerts(&json!([{"category":"差旅费","budget":5000.0,"spent":5500.0,"percent":110.0,"over":true}]));
        assert!(alerts[0].over && alerts[0].percent_round() == 110);
        let tpls = parse_templates(&json!([{"id":"t1","name":"月租服务器","type":"expense","category":"服务器费用","amount":300.0,"description":"月租","use_count":3,"tax_rate":6.0,"supplier":"云厂商","payment_method":"银行转账"}]));
        assert_eq!(tpls[0].name, "月租服务器");
        assert_eq!(tpls[0].use_count, 3);
        assert_eq!(tpls[0].payment_method, "银行转账");
    }
}
