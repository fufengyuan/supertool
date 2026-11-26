//! 本地文件占用清理 —— **纯逻辑 + 可注入目录**，便于单测。
//!
//! ## 为什么要做这个
//!
//! 2026-11-26 审计（`docs/lan-audit/08-resource-leaks.md`）发现：局域网/IM 相关目录
//! **全部没有任何清理机制**，长期使用后只增不减。实测用户机器：
//! `received_files` 2.3M、`lan_temp` 1.3M、`avatars` 288K，虽然当下不大，但
//! 传输的图片/文档会持续堆积，且**自己换头像每次都新增一个文件**（旧的从不删）。
//!
//! ## 核心设计原则：**绝不能自动删用户收到的文件**
//!
//! 这些目录里放的是用户真实收发的文件（实测 `lan_temp` 里就有用户传的
//! `微信图片_*.jpg`，`received_files` 里有 `AGENTS.md`、截图等）。误删用户文件
//! 是不可接受的——CLAUDE.md 第 23 条记录过真实事故：测试清理逻辑删掉了用户
//! 4 个无法还原的文件。
//!
//! 因此策略**按目录性质分开**：
//!
//! | 目录 | 性质 | 策略 |
//! |------|------|------|
//! | `received_files` | 用户收到的文件 | **永不自动删**；只统计占用，展示给用户 |
//! | `lan_temp` | 用户发文件时的中转副本 | **永不自动删**（可能是唯一副本）；只统计 |
//! | `im_received` | IM 收到的文件 | **永不自动删**；只统计 |
//! | `avatars` | 头像 | 只清理**未被任何引用**的旧头像（自己换头像会残留） |
//! | `tmp` | 程序自己的临时产物 | 按 mtime 清理超过 N 天的 |
//!
//! ## 安全护栏（与 CLAUDE.md 第 18/19 条一致）
//!
//! - 所有清理函数接收**注入的目录**，测试用 `tempfile`，绝不动真实数据目录。
//! - 删除前校验「目标确实在允许的根目录内」（防止路径穿越误删）。
//! - 跳过符号链接与目录（只删普通文件）。
//! - 返回的统计信息包含「失败原因」，不静默吞错。

use std::path::{Path, PathBuf};

/// 一个目录的占用统计。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DirUsage {
    pub name: String,
    pub path: String,
    /// 文件数量
    pub file_count: u64,
    /// 总字节数
    pub total_bytes: u64,
    /// 该目录是否允许自动清理（false = 用户内容，只能手动/展示）
    pub auto_cleanable: bool,
    /// 说明，用于界面提示
    pub note: String,
}

/// 清理结果。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CleanupResult {
    pub removed_files: u64,
    pub freed_bytes: u64,
    /// 失败项（路径 + 原因），不静默吞错
    pub errors: Vec<String>,
    /// 跳过项数量（保护性跳过：符号链接/目录/被引用等）
    pub skipped: u64,
}

/// 递归统计目录占用（不跟随符号链接）。
///
/// 目录不存在时返回 0（不报错——首次使用时这些目录本来就可能没有）。
pub fn dir_usage(name: &str, dir: &Path, auto_cleanable: bool, note: &str) -> DirUsage {
    let mut file_count = 0u64;
    let mut total_bytes = 0u64;
    collect_usage(dir, &mut file_count, &mut total_bytes, 0);
    DirUsage {
        name: name.to_string(),
        path: dir.to_string_lossy().to_string(),
        file_count,
        total_bytes,
        auto_cleanable,
        note: note.to_string(),
    }
}

fn collect_usage(dir: &Path, count: &mut u64, bytes: &mut u64, depth: usize) {
    // 防御过深目录（避免异常结构导致栈溢出）
    if depth > 32 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            collect_usage(&entry.path(), count, bytes, depth + 1);
        } else if meta.is_file() {
            *count += 1;
            *bytes += meta.len();
        }
    }
}

/// 清理 `dir` 下 mtime 早于 `max_age_secs` 的普通文件（不递归）。
///
/// 为什么**不递归**：临时目录理论上只有一层；递归会显著扩大误删面
/// （例如某天有子目录放了用户数据）。只清一层是有意的保守选择。
///
/// 跳过：符号链接、目录、以及任何解析后不在 `dir` 内的路径。
pub fn clean_old_files(dir: &Path, max_age_secs: u64) -> CleanupResult {
    let mut result = CleanupResult::default();

    let Ok(canonical_dir) = dir.canonicalize() else {
        // 目录不存在 → 无事可做，不算错误
        return result;
    };

    let Ok(entries) = std::fs::read_dir(&canonical_dir) else {
        result.errors.push(format!("无法读取目录: {}", dir.display()));
        return result;
    };

    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();

        // 只处理普通文件；符号链接/目录一律跳过（保护性）
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            result.skipped += 1;
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            result.skipped += 1;
            continue;
        }

        // 二次确认：目标必须真的在本目录内（防符号链接/硬链接穿越）
        let Ok(canonical_target) = path.canonicalize() else {
            result.skipped += 1;
            continue;
        };
        if !canonical_target.starts_with(&canonical_dir) {
            result.skipped += 1;
            continue;
        }

        // 时间判定
        let age = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if age < max_age_secs {
            continue;
        }

        match std::fs::remove_file(&path) {
            Ok(()) => {
                result.removed_files += 1;
                result.freed_bytes += meta.len();
            }
            Err(e) => result.errors.push(format!("{}: {}", path.display(), e)),
        }
    }
    result
}

/// 清理**未被引用**的旧头像文件。
///
/// 背景：自己换头像时 `commands_lan.rs` 用时间戳命名（`avatar_<ts>.<ext>`），
/// 每换一次就多一个文件，旧的从不删除（实测用户已有 3 个）。
///
/// 注意：对端头像是 `peer_<userId>.<ext>`，按 id 覆盖，**有界**，不在清理范围。
///
/// `keep` 是当前仍在使用的文件名集合（来自 `avatar:` 引用）。**必须精确匹配**，
/// 不做模糊匹配——宁可少删，也不能删掉正在用的头像。
pub fn clean_unused_avatars(avatars_dir: &Path, keep: &[String]) -> CleanupResult {
    let mut result = CleanupResult::default();

    let Ok(canonical_dir) = avatars_dir.canonicalize() else {
        return result;
    };
    let Ok(entries) = std::fs::read_dir(&canonical_dir) else {
        result.errors.push(format!("无法读取头像目录: {}", avatars_dir.display()));
        return result;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            result.skipped += 1;
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            result.skipped += 1;
            continue;
        }

        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();

        // 只清 `avatar_*`（自己换头像的残留）；`peer_*` 是按 id 覆盖的，不动
        if !file_name.starts_with("avatar_") {
            result.skipped += 1;
            continue;
        }
        // 仍在引用 → 保留
        if keep.iter().any(|k| k == &file_name) {
            result.skipped += 1;
            continue;
        }

        let Ok(canonical_target) = path.canonicalize() else {
            result.skipped += 1;
            continue;
        };
        if !canonical_target.starts_with(&canonical_dir) {
            result.skipped += 1;
            continue;
        }

        match std::fs::remove_file(&path) {
            Ok(()) => {
                result.removed_files += 1;
                result.freed_bytes += meta.len();
            }
            Err(e) => result.errors.push(format!("{}: {}", path.display(), e)),
        }
    }
    result
}

/// 把字节数格式化成易读形式（用于界面展示）。
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

/// 收集某个根目录下所有 `avatar_*` 文件名（供调用方构造 keep 集合前的排查）。
pub fn list_avatar_files(avatars_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(avatars_dir) {
        for e in entries.flatten() {
            if let Some(n) = e.file_name().to_str() {
                if n.starts_with("avatar_") {
                    out.push(n.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

/// 清理受管目录的**编排层**（供 Tauri 命令调用）。
///
/// 参数全部显式传入（目录、阈值），因此可被测试用临时目录完整验证。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CleanupOutcome {
    pub usages: Vec<DirUsage>,
    pub tmp_cleanup: CleanupResult,
    pub avatar_cleanup: CleanupResult,
    pub total_freed_bytes: u64,
}

pub fn run_managed_cleanup(
    received_dir: &Path,
    lan_temp_dir: &Path,
    im_received_dir: &Path,
    avatars_dir: &Path,
    tmp_dir: &Path,
    keep_avatars: &[String],
    tmp_max_age_secs: u64,
) -> CleanupOutcome {
    let usages = vec![
        dir_usage(
            "received_files",
            received_dir,
            false,
            "局域网收到的文件（用户内容，不会自动删除）",
        ),
        dir_usage(
            "lan_temp",
            lan_temp_dir,
            false,
            "发送文件时的中转副本（可能是唯一副本，不会自动删除）",
        ),
        dir_usage(
            "im_received",
            im_received_dir,
            false,
            "IM 收到的文件（用户内容，不会自动删除）",
        ),
        dir_usage(
            "avatars",
            avatars_dir,
            true,
            "头像（自动清理未被引用的旧头像）",
        ),
        dir_usage("tmp", tmp_dir, true, "程序临时文件（按时间自动清理）"),
    ];

    let tmp_cleanup = clean_old_files(tmp_dir, tmp_max_age_secs);
    let avatar_cleanup = clean_unused_avatars(avatars_dir, keep_avatars);
    let total_freed_bytes = tmp_cleanup.freed_bytes + avatar_cleanup.freed_bytes;

    CleanupOutcome {
        usages,
        tmp_cleanup,
        avatar_cleanup,
        total_freed_bytes,
    }
}

/// 判断路径是否在给定根目录内（供调用方做最后一道校验）。
pub fn is_within(root: &Path, target: &Path) -> bool {
    match (root.canonicalize(), target.canonicalize()) {
        (Ok(r), Ok(t)) => t.starts_with(&r),
        _ => false,
    }
}

/// 便捷包装：返回受管目录的绝对路径列表（便于界面展示"这些目录各占多少"）。
pub fn managed_dirs() -> Vec<(&'static str, PathBuf)> {
    vec![
        ("received_files", crate::logic::data_dir::received_files_dir()),
        ("lan_temp", crate::logic::data_dir::lan_temp_dir()),
        ("im_received", crate::logic::data_dir::im_received_dir()),
        (
            "avatars",
            crate::logic::data_dir::resolve_data_dir().join("avatars"),
        ),
        ("tmp", crate::logic::data_dir::tmp_dir()),
    ]
}

#[cfg(test)]
mod tests {
    //! 磁盘清理的**安全性**测试。
    //!
    //! 这里是整个模块最该被测的部分：清理逻辑写错 = 删用户文件，不可逆。
    //! CLAUDE.md 第 23 条记录过真实事故（测试清掉了用户 4 个无法还原的文件），
    //! 所以每个用例都跑在 `tempfile` 隔离目录里，**绝不触碰真实数据目录**。
    use super::*;
    use std::time::{Duration, SystemTime};

    fn tmp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lanstore_{}_{}_{}",
            tag,
            std::process::id(),
            SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(path: &Path, content: &[u8]) {
        if let Some(p) = path.parent() { std::fs::create_dir_all(p).unwrap(); }
        std::fs::write(path, content).unwrap();
    }

    /// 把文件 mtime 改成 N 天前（模拟旧文件）。
    fn age_file(path: &Path, days: u64) {
        let old = SystemTime::now() - Duration::from_secs(days * 86400);
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_modified(old).unwrap();
    }

    #[test]
    fn usage_counts_files_and_bytes() {
        let root = tmp_root("usage");
        write(&root.join("a.txt"), b"12345");
        write(&root.join("sub/b.txt"), b"123");
        let u = dir_usage("t", &root, false, "");
        assert_eq!(u.file_count, 2);
        assert_eq!(u.total_bytes, 8);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_dir_is_zero_not_error() {
        let u = dir_usage("t", Path::new("/nonexistent/path/xyz"), false, "");
        assert_eq!(u.file_count, 0);
        assert_eq!(u.total_bytes, 0);
    }

    /// ★ 核心安全断言：未超龄的文件**绝不能删**。
    #[test]
    fn clean_keeps_recent_files() {
        let root = tmp_root("recent");
        let f = root.join("fresh.txt");
        write(&f, b"keep me");
        let r = clean_old_files(&root, 7 * 86400);
        assert!(f.exists(), "新文件不得被删");
        assert_eq!(r.removed_files, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// ★ 超龄的普通文件应被删除并统计字节。
    #[test]
    fn clean_removes_old_files() {
        let root = tmp_root("old");
        let old = root.join("old.txt");
        let fresh = root.join("fresh.txt");
        write(&old, b"old-content");
        write(&fresh, b"new");
        age_file(&old, 30);
        let r = clean_old_files(&root, 7 * 86400);
        assert!(!old.exists(), "超龄文件应被删");
        assert!(fresh.exists(), "新文件必须保留");
        assert_eq!(r.removed_files, 1);
        assert_eq!(r.freed_bytes, 11);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// ★ 目录不会被 `clean_old_files` 删（只删普通文件）。
    #[test]
    fn clean_never_removes_directories() {
        let root = tmp_root("dirs");
        let sub = root.join("important_dir");
        std::fs::create_dir_all(&sub).unwrap();
        write(&sub.join("inner.txt"), b"data");
        let r = clean_old_files(&root, 0); // 阈值 0 = 全部超龄
        assert!(sub.exists(), "目录必须保留");
        assert!(sub.join("inner.txt").exists(), "子目录内容不递归删除");
        let _ = r;
        let _ = std::fs::remove_dir_all(&root);
    }

    /// ★ 用户收到的文件所在目录，编排层标记为「不可自动清理」。
    #[test]
    fn user_content_dirs_marked_not_auto_cleanable() {
        let root = tmp_root("classify");
        let recv = root.join("received_files");
        let lan_t = root.join("lan_temp");
        let im = root.join("im_received");
        let av = root.join("avatars");
        let tp = root.join("tmp");
        for d in [&recv, &lan_t, &im, &av, &tp] {
            std::fs::create_dir_all(d).unwrap();
        }
        // 用户内容：即便超龄也**不能**被自动清理
        let user_file = recv.join("用户的文件.md");
        write(&user_file, b"user data");
        age_file(&user_file, 999);

        let out = run_managed_cleanup(&recv, &lan_t, &im, &av, &tp, &[], 7 * 86400);

        assert!(user_file.exists(), "用户收到的文件绝不能被自动删除");
        let recv_usage = out.usages.iter().find(|u| u.name == "received_files").unwrap();
        assert!(!recv_usage.auto_cleanable, "received_files 必须标记为不可自动清理");
        let lan_usage = out.usages.iter().find(|u| u.name == "lan_temp").unwrap();
        assert!(!lan_usage.auto_cleanable, "lan_temp 必须标记为不可自动清理");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// ★ 头像：只删未被引用的 `avatar_*`，被引用的与 `peer_*` 都必须保留。
    #[test]
    fn avatar_cleanup_respects_references() {
        let root = tmp_root("avatars");
        std::fs::create_dir_all(&root).unwrap();
        write(&root.join("avatar_111.jpg"), b"current");
        write(&root.join("avatar_222.jpg"), b"old-1");
        write(&root.join("avatar_333.png"), b"old-2");
        write(&root.join("peer_u1.png"), b"peer avatar");

        let keep = vec!["avatar_111.jpg".to_string()];
        let r = clean_unused_avatars(&root, &keep);

        assert!(root.join("avatar_111.jpg").exists(), "正在用的头像必须保留");
        assert!(!root.join("avatar_222.jpg").exists(), "旧头像应被清理");
        assert!(!root.join("avatar_333.png").exists(), "旧头像应被清理");
        assert!(root.join("peer_u1.png").exists(), "对端头像（按 id 覆盖）不得清理");
        assert_eq!(r.removed_files, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 空 keep 集合时，所有 avatar_* 都算未引用（换过多次头像后的正常清理）。
    #[test]
    fn avatar_cleanup_with_empty_keep_removes_all_avatar_files() {
        let root = tmp_root("avatars2");
        std::fs::create_dir_all(&root).unwrap();
        write(&root.join("avatar_1.jpg"), b"x");
        write(&root.join("avatar_2.jpg"), b"y");
        let r = clean_unused_avatars(&root, &[]);
        assert_eq!(r.removed_files, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn format_bytes_readable() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    }

    #[test]
    fn is_within_guards_prefix_trap() {
        let root = tmp_root("within");
        let inside = root.join("a.txt");
        write(&inside, b"x");
        assert!(is_within(&root, &inside));
        // /tmp/foo 与 /tmp/foobar 的前缀陷阱：Path::starts_with 按分量比较，不会误判
        let sibling = root.parent().unwrap().join(format!("{}bar", root.file_name().unwrap().to_string_lossy()));
        std::fs::create_dir_all(&sibling).unwrap();
        assert!(!is_within(&root, &sibling), "同前缀兄弟目录不得判定为在内部");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&sibling);
    }

    /// 符号链接不得被当作普通文件删除（保护性跳过）。
    #[cfg(unix)]
    #[test]
    fn clean_skips_symlinks() {
        let root = tmp_root("symlink");
        let target = root.parent().unwrap().join(format!("{}_target", root.file_name().unwrap().to_string_lossy()));
        write(&target, b"target-data");
        let link = root.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        age_file_link_placeholder();
        let r = clean_old_files(&root, 0);
        assert!(target.exists(), "符号链接指向的真实文件不得被删");
        assert!(r.skipped >= 1, "符号链接应被跳过");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_file(&target);
    }

    #[cfg(unix)]
    fn age_file_link_placeholder() {}
}
