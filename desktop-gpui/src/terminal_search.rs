//! 终端 scrollback 搜索纯逻辑（大小写不敏感子串，支持循环上/下一个）。

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    /// 显示区行号（0 起）
    pub line: usize,
    /// 起始列（按 char 计，便于与 alacritty 网格列对齐）
    pub col: usize,
    /// 匹配长度（char 数）
    pub len: usize,
}

/// 在按行展开的文本中查找所有匹配；空查询返回空结果。
pub fn find_matches(lines: &[String], query: &str) -> Vec<SearchMatch> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let q_lower = q.to_lowercase();
    let q_chars: Vec<char> = q_lower.chars().collect();
    let mut out = Vec::new();
    for (line_no, line) in lines.iter().enumerate() {
        let lower = line.to_lowercase();
        let chars: Vec<char> = lower.chars().collect();
        for start in 0..chars.len().saturating_sub(q_chars.len() - 1) {
            if chars[start..start + q_chars.len()] == q_chars[..] {
                out.push(SearchMatch {
                    line: line_no,
                    col: start,
                    len: q_chars.len(),
                });
            }
        }
    }
    out
}

pub fn next_index(current: Option<usize>, count: usize, step: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match current {
        None => Some(if step < 0 { count - 1 } else { 0 }),
        Some(i) => Some(((i as isize + step).rem_euclid(count as isize)) as usize),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_case_insensitive_matches_across_lines() {
        let lines = vec![
            "hello WORLD".to_string(),
            "world again world".to_string(),
            "nothing".to_string(),
        ];
        let matches = find_matches(&lines, "world");
        assert_eq!(matches.len(), 3);
        assert_eq!(matches[0], SearchMatch { line: 0, col: 6, len: 5 });
        assert_eq!(matches[1], SearchMatch { line: 1, col: 0, len: 5 });
        assert_eq!(matches[2], SearchMatch { line: 1, col: 12, len: 5 });
        assert!(find_matches(&lines, "  ").is_empty());
    }

    #[test]
    fn navigation_wraps_around() {
        assert_eq!(next_index(None, 3, 1), Some(0));
        assert_eq!(next_index(None, 3, -1), Some(2));
        assert_eq!(next_index(Some(2), 3, 1), Some(0));
        assert_eq!(next_index(Some(0), 3, -1), Some(2));
        assert_eq!(next_index(Some(0), 0, 1), None);
    }
}
