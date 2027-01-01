//! 命令片段（对齐 MyXterm Snippets / AUTO-001）：可持久化、可搜索、只填入不执行。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub command: String,
}

const DEFAULT_SNIPPETS: &[(&str, &str)] = &[
    ("磁盘占用", "df -h"),
    ("目录", "ls -la"),
    ("当前路径", "pwd"),
    ("系统信息", "uname -a"),
    ("内存快照", "free -h"),
    ("进程快照", "top -b -n 1 | head -20"),
    ("大文件", "du -sh ./* 2>/dev/null | sort -h | tail -20"),
    ("清屏", "clear"),
];

pub fn default_snippets() -> Vec<Snippet> {
    DEFAULT_SNIPPETS
        .iter()
        .enumerate()
        .map(|(i, (name, command))| Snippet {
            id: format!("builtin-{}", i + 1),
            name: (*name).to_string(),
            command: (*command).to_string(),
        })
        .collect()
}

pub fn snippets_path(app_dir: &Path) -> PathBuf {
    app_dir.join("lite_snippets.json")
}

pub fn load_snippets(app_dir: &Path) -> Vec<Snippet> {
    match std::fs::read_to_string(snippets_path(app_dir)) {
        Ok(raw) => serde_json::from_str::<Vec<Snippet>>(&raw).unwrap_or_else(|_| default_snippets()),
        Err(_) => default_snippets(),
    }
}

pub fn save_snippets(app_dir: &Path, snippets: &[Snippet]) -> Result<(), String> {
    std::fs::create_dir_all(app_dir).map_err(|e| e.to_string())?;
    let raw = serde_json::to_string_pretty(snippets).map_err(|e| e.to_string())?;
    std::fs::write(snippets_path(app_dir), raw).map_err(|e| e.to_string())
}

/// 搜索片段：名称或命令中包含所有词（任意大小写、任意顺序）。
pub fn filter_snippets(snippets: &[Snippet], query: &str) -> Vec<Snippet> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return snippets.to_vec();
    }
    snippets
        .iter()
        .filter(|s| {
            let text = format!("{} {}", s.name, s.command).to_lowercase();
            tokens.iter().all(|t| text.contains(t))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_filter_and_roundtrip() {
        let items = default_snippets();
        assert!(items.len() >= 6);
        assert_eq!(filter_snippets(&items, "df -h").len(), 1);
        assert_eq!(filter_snippets(&items, "磁盘").len(), 1);
        assert_eq!(filter_snippets(&items, "不存在").len(), 0);
        let dir = std::env::temp_dir().join(format!("lite-snip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_snippets(&dir), items, "缺文件时给默认片段");
        let mut edited = items.clone();
        edited.push(Snippet { id: "u1".into(), name: "自定义".into(), command: "echo hi".into() });
        save_snippets(&dir, &edited).unwrap();
        assert_eq!(load_snippets(&dir), edited);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
