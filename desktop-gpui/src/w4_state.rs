//! W4 纯逻辑：Git diff 文件分组与增删行分类、日志级别/关键字高亮位置、审计筛选与脱敏 CSV 导出。

use serde_json::{Value, json};

// ==================== Git Diff 分组解析 ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffLineKind { Add, Del, Context, Hunk }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_no: Option<usize>,
    pub new_no: Option<usize>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffFile {
    pub path: String,
    pub lines: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
}

/// 解析 unified diff（`git show --no-color <hash>` 或 `git diff`），按 `diff --git` 分文件。
pub fn parse_unified_diff(diff: &str) -> Vec<DiffFile> {
    let mut files: Vec<DiffFile> = Vec::new();
    let mut current: Option<DiffFile> = None;
    let (mut old_no, mut new_no) = (0usize, 0usize);
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(f) = current.take() { files.push(f); }
            let path = rest.split(" b/").last().unwrap_or(rest).trim().trim_start_matches("a/").to_string();
            current = Some(DiffFile { path, lines: Vec::new(), added: 0, removed: 0 });
            (old_no, new_no) = (0, 0);
            continue;
        }
        let Some(file) = current.as_mut() else { continue };
        if line.starts_with("@@ ") {
            // @@ -a,b +c,d @@
            let mut nums = line.split_whitespace();
            let _ = nums.next();
            if let Some(o) = nums.next() {
                old_no = o.trim_start_matches('-').split(',').next().and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            if let Some(n) = nums.next() {
                new_no = n.trim_start_matches('+').split(',').next().and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            file.lines.push(DiffLine { kind: DiffLineKind::Hunk, old_no: None, new_no: None, text: line.to_string() });
            continue;
        }
        if line.starts_with("+++ ") || line.starts_with("--- ") || line.starts_with("index ") || line.starts_with("new file") || line.starts_with("deleted file") || line.starts_with("Binary files") {
            continue;
        }
        if let Some(text) = line.strip_prefix('+') {
            file.added += 1;
            file.lines.push(DiffLine { kind: DiffLineKind::Add, old_no: None, new_no: Some(new_no), text: text.to_string() });
            new_no += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            file.removed += 1;
            file.lines.push(DiffLine { kind: DiffLineKind::Del, old_no: Some(old_no), new_no: None, text: text.to_string() });
            old_no += 1;
        } else if let Some(text) = line.strip_prefix(' ') {
            file.lines.push(DiffLine { kind: DiffLineKind::Context, old_no: Some(old_no), new_no: Some(new_no), text: text.to_string() });
            old_no += 1;
            new_no += 1;
        }
    }
    if let Some(f) = current { files.push(f); }
    files
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStatusSummary {
    pub modified: usize,
    pub added: usize,
    pub deleted: usize,
    pub untracked: usize,
}

impl GitStatusSummary {
    pub fn total(&self) -> usize { self.modified + self.added + self.deleted + self.untracked }
    pub fn from_value(v: &Value) -> Self {
        let mut s = Self::default();
        if let Some(arr) = v.get("files").and_then(Value::as_array) {
            for f in arr {
                match f.get("type").and_then(Value::as_str).unwrap_or("") {
                    "modified" => s.modified += 1,
                    "added" => s.added += 1,
                    "deleted" => s.deleted += 1,
                    _ => s.untracked += 1,
                }
            }
        }
        s
    }
}

/// 切换分支前本地是否有未提交改动（原版拦截/确认逻辑）。
pub fn has_local_changes(status: &GitStatusSummary) -> bool { status.total() > 0 }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoRow {
    pub id: String,
    pub name: String,
    pub path: String,
    pub remote: String,
    pub branch: String,
    pub last_opened: String,
}

impl RepoRow {
    pub fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self { id: s("id"), name: s("name"), path: s("path"), remote: s("remote"), branch: s("branch"), last_opened: s("lastOpened") }
    }
    pub fn to_core_params(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "path": self.path,
            "remote": self.remote, "branch": self.branch, "lastOpened": self.last_opened,
        })
    }
}

pub fn filter_repos(rows: &[RepoRow], query: &str) -> Vec<RepoRow> {
    let q = query.trim().to_lowercase();
    rows.iter().filter(|r| q.is_empty()
        || r.name.to_lowercase().contains(&q)
        || r.path.to_lowercase().contains(&q)
        || r.remote.to_lowercase().contains(&q)).cloned().collect()
}

// ==================== 日志过滤与关键字高亮 ====================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogLevel { #[default] All, Debug, Info, Warn, Error }

pub fn parse_log_level(line: &str) -> LogLevel {
    let upper = line.to_uppercase();
    if upper.contains("ERROR") || upper.contains("FATAL") || upper.contains("ERR!") { LogLevel::Error }
    else if upper.contains("WARN") { LogLevel::Warn }
    else if upper.contains("DEBUG") || upper.contains("TRACE") { LogLevel::Debug }
    else if upper.contains("INFO") { LogLevel::Info }
    else { LogLevel::All }
}

pub fn level_color(level: LogLevel) -> u32 {
    match level {
        LogLevel::Error => 0xf87171, LogLevel::Warn => 0xf59e0b,
        LogLevel::Info => 0x5fc8f5, LogLevel::Debug => 0x8b99ad, LogLevel::All => 0xdce3ec,
    }
}

/// 返回关键字在行内所有不区分大小写的匹配区间 `(start, end)`（UTF-8 字节偏移）。
pub fn highlight_ranges(line: &str, keyword: &str) -> Vec<(usize, usize)> {
    let kw = keyword.trim();
    if kw.is_empty() { return Vec::new(); }
    let lower = line.to_lowercase();
    let kw_lower = kw.to_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&kw_lower) {
        let s = from + rel;
        let e = s + kw.len();
        out.push((s, e));
        from = e;
    }
    out
}

pub fn filter_log_lines(lines: &[String], level: LogLevel, keyword: &str) -> Vec<String> {
    let q = keyword.trim().to_lowercase();
    lines.iter().filter(|l| match level {
        LogLevel::All => true,
        lvl => parse_log_level(l) == lvl,
    }).filter(|l| q.is_empty() || l.to_lowercase().contains(&q)).cloned().collect()
}

/// 增量追加（流式日志只追加新行，不整表重建；超出上限丢最旧行）。
pub fn append_stream_lines(buf: &mut Vec<String>, new_lines: &[String], max_lines: usize) -> usize {
    for l in new_lines {
        if buf.len() >= max_lines { buf.remove(0); }
        buf.push(l.clone());
    }
    new_lines.len()
}

// ==================== 审计筛选与脱敏 CSV ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditRow {
    pub id: i64,
    pub actor_type: String,
    pub actor_name: String,
    pub command: String,
    pub args_json: String,
    pub target: String,
    pub result: String,
    pub duration_ms: i64,
    pub created_at: String,
    pub source_ip: String,
    pub source_kind: String,
}

impl AuditRow {
    pub fn from_value(v: &Value) -> Self {
        Self {
            id: v.get("id").and_then(Value::as_i64).unwrap_or(0),
            actor_type: v.get("actorType").and_then(Value::as_str).unwrap_or("").into(),
            actor_name: v.get("actorName").and_then(Value::as_str).unwrap_or("").into(),
            command: v.get("command").and_then(Value::as_str).unwrap_or("").into(),
            args_json: v.get("argsJson").and_then(Value::as_str).unwrap_or("").into(),
            target: v.get("target").and_then(Value::as_str).unwrap_or("").into(),
            result: v.get("result").and_then(Value::as_str).unwrap_or("").into(),
            duration_ms: v.get("durationMs").and_then(Value::as_i64).unwrap_or(0),
            created_at: v.get("createdAt").and_then(Value::as_str).unwrap_or("").into(),
            source_ip: v.get("sourceIp").and_then(Value::as_str).unwrap_or("").into(),
            source_kind: v.get("sourceKind").and_then(Value::as_str).unwrap_or("").into(),
        }
    }
}

/// 原版 AuditView.vue 筛选口径：发起方 / 结果 / 来源 + 关键字 + 时间范围（createdAt 字符串前缀比较）。
pub fn filter_audit(
    rows: &[AuditRow],
    actor: Option<&str>,
    result: Option<&str>,
    source: Option<&str>,
    keyword: &str,
    date_from: &str,
    date_to: &str,
) -> Vec<AuditRow> {
    let q = keyword.trim().to_lowercase();
    rows.iter()
        .filter(|r| actor.filter(|s| !s.is_empty()).is_none_or(|a| r.actor_type == a))
        .filter(|r| result.filter(|s| !s.is_empty()).is_none_or(|a| r.result == a))
        .filter(|r| source.filter(|s| !s.is_empty()).is_none_or(|a| r.source_kind == a))
        .filter(|r| date_from.is_empty() || r.created_at.starts_with(date_from))
        .filter(|r| date_to.is_empty() || r.created_at.starts_with(date_to))
        .filter(|r| q.is_empty()
            || r.command.to_lowercase().contains(&q)
            || r.target.to_lowercase().contains(&q)
            || r.actor_name.to_lowercase().contains(&q))
        .cloned()
        .collect()
}

pub fn escape_csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else { s.to_string() }
}

/// 审计详情参数/结果 JSON 与 CSV 统一经 core 脱敏，避免泄露 password/token/私钥。
pub fn redact_field(raw: &str) -> String {
    if raw.trim().is_empty() { return String::new(); }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        let redacted = supertool_core::logic::assistant_llm::safety::redact_secrets(&v);
        serde_json::to_string_pretty(&redacted).unwrap_or_else(|_| "[已隐藏]".into())
    } else {
        supertool_core::logic::assistant_llm::safety::redact_text(raw)
    }
}

pub fn audit_to_csv(rows: &[AuditRow]) -> String {
    let mut out = String::from("id,createdAt,actorType,actorName,sourceKind,sourceIp,result,durationMs,command,target,argsJson(已脱敏)\n");
    for r in rows {
        let args = redact_field(&r.args_json).replace('\n', " ");
        out.push_str(&format!("{},{},{},{},{},{},{},{},{},{},{}\n",
            r.id, escape_csv_field(&r.created_at), escape_csv_field(&r.actor_type),
            escape_csv_field(&r.actor_name), escape_csv_field(&r.source_kind),
            escape_csv_field(&r.source_ip), escape_csv_field(&r.result), r.duration_ms,
            escape_csv_field(&r.command), escape_csv_field(&r.target), escape_csv_field(&args)));
    }
    out
}

#[cfg(test)]
mod w4_tests {
    use super::*;

    #[test]
    fn unified_diff_groups_files_with_add_del_and_line_numbers() {
        let diff = concat!(
            "diff --git a/README.md b/README.md\n",
            "index 111..222 100644\n", "--- a/README.md\n", "+++ b/README.md\n",
            "@@ -1,2 +1,3 @@\n", " # Demo\n", "-old line\n", "+new line\n", "+added line\n",
            "diff --git a/src/main.rs b/src/main.rs\n",
            "--- a/src/main.rs\n", "+++ b/src/main.rs\n",
            "@@ -5,1 +5,1 @@\n", "-fn a() {}\n", "+fn b() {}\n"
        );
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "README.md");
        assert_eq!(files[0].added, 2);
        assert_eq!(files[0].removed, 1);
        assert_eq!(files[0].lines[2].kind, DiffLineKind::Del);
        assert_eq!(files[0].lines[2].old_no, Some(2));
        assert_eq!(files[0].lines[3].kind, DiffLineKind::Add);
        assert_eq!(files[0].lines[3].new_no, Some(2));
        assert_eq!(files[1].path, "src/main.rs");
        assert_eq!(files[1].lines[1].kind, DiffLineKind::Del);
        assert_eq!(files[1].lines[2].kind, DiffLineKind::Add);
        assert_eq!(files[1].lines[2].new_no, Some(5));
    }

    #[test]
    fn git_status_and_branch_switching_guard() {
        let st = GitStatusSummary::from_value(&json!({"files":[
            {"path":"a","type":"modified"},{"path":"b","type":"untracked"}
        ]}));
        assert_eq!(st.total(), 2);
        assert!(has_local_changes(&st));
        assert!(!has_local_changes(&GitStatusSummary::default()));
        let rows = vec![RepoRow::from_value(&json!({"id":"1","name":"demo","path":"/tmp/demo","remote":"https://example.test/a.git","branch":"main"}))];
        assert_eq!(filter_repos(&rows, "DEMO").len(), 1);
        assert_eq!(RepoRow::from_value(&rows[0].to_core_params()), rows[0]);
    }

    #[test]
    fn log_level_keyword_highlight_and_incremental_append() {
        let lines = vec![
            "2026-12-29 INFO started".into(),
            "2026-12-29 WARN retry once".into(),
            "2026-12-29 ERROR failed: token=abc".into(),
            "2026-12-29 DEBUG trace".into(),
        ];
        assert_eq!(filter_log_lines(&lines, LogLevel::Error, "").len(), 1);
        assert_eq!(filter_log_lines(&lines, LogLevel::All, "RETRY").len(), 1);
        assert_eq!(filter_log_lines(&lines, LogLevel::Warn, "retry").len(), 1);
        assert_eq!(highlight_ranges("Error: token=bad and TOKEN=bad", "token"), vec![(7, 12), (21, 26)]);
        assert!(highlight_ranges("hello", "").is_empty());
        let mut buf: Vec<String> = Vec::new();
        append_stream_lines(&mut buf, &lines, 3);
        assert_eq!(buf.len(), 3);
        assert_eq!(buf[0], lines[1], "超出上限丢最旧行");
        assert_eq!(append_stream_lines(&mut buf, &["new line".into()], 3), 1);
        assert_eq!(buf.last().unwrap(), "new line");
    }

    #[test]
    fn audit_filters_redact_secrets_and_export_csv() {
        let rows = vec![
            AuditRow { id: 1, actor_type: "cli".into(), actor_name: "ops".into(), command: "deploy".into(),
                args_json: r#"{"password":"super-secret","token":"tok_1234567890","note":"ok"}"#.into(),
                target: "svc-a".into(), result: "success".into(), duration_ms: 120,
                created_at: "2026-12-29T10:00:00Z".into(), source_ip: "".into(), source_kind: "local".into() },
            AuditRow { id: 2, actor_type: "ai".into(), actor_name: "bot".into(), command: "delete, file".into(),
                args_json: "Bearer abcdefgh123456".into(), target: "svc-b".into(), result: "blocked".into(),
                duration_ms: 3, created_at: "2026-12-28T10:00:00Z".into(), source_ip: "203.0.113.1".into(), source_kind: "tunnel".into() },
        ];
        assert_eq!(filter_audit(&rows, Some("cli"), None, None, "", "", "").len(), 1);
        assert_eq!(filter_audit(&rows, None, Some("blocked"), Some("tunnel"), "", "", "").len(), 1);
        assert_eq!(filter_audit(&rows, None, None, None, "svc-b", "", "").len(), 1);
        assert_eq!(filter_audit(&rows, None, None, None, "", "2026-12-29", "").len(), 1);
        let detail = redact_field(&rows[0].args_json);
        assert!(!detail.contains("super-secret") && !detail.contains("tok_1234567890"));
        assert!(detail.contains("[已隐藏]") && detail.contains("ok"));
        let csv = audit_to_csv(&rows);
        assert!(!csv.contains("super-secret"));
        assert!(!csv.contains("abcdefgh123456"));
        assert!(csv.contains("\"delete, file\""), "CSV 逗号字段正确转义");
    }
}
