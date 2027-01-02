//! SFTP 文件列表解析、展示格式化、面包屑/排序与本地保存路径安全处理（纯逻辑，可单测）。

use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SftpEntry {
    pub name: String,
    pub path: String,
    pub file_type: String,
    pub size: u64,
    pub modify_time: String,
    pub permissions: String,
    pub is_symlink: bool,
    pub link_target: Option<String>,
}

impl SftpEntry {
    pub fn is_dir(&self) -> bool {
        self.file_type == "directory" || self.file_type == "dir"
    }

    /// 真实目录（排除指向目录的符号链接）：删除/递归下载/计数只能对真实目录递归。
    pub fn is_real_dir(&self) -> bool {
        self.is_dir() && !self.is_symlink
    }
}

/// core `SftpFile` 序列化字段：`type`（directory/file）、`modifyTime`（RFC3339）、
/// `isSymlink`、`linkTarget`。兼容历史测试里的 `file_type` 字段。
pub fn parse_sftp_files(value: &Value, current_dir: &str) -> Result<Vec<SftpEntry>, String> {
    let arr = value
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "sftp_list_dir 返回值缺少 files 数组".to_string())?;
    let base = current_dir.trim_end_matches('/');
    Ok(arr
        .iter()
        .filter_map(|v| {
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if name == "." || name == ".." {
                return None;
            }
            let path = if base.is_empty() || base == "/" {
                format!("/{}", name)
            } else {
                format!("{}/{}", base, name)
            };
            let raw_type = v
                .get("type")
                .or_else(|| v.get("file_type"))
                .and_then(Value::as_str)
                .unwrap_or("file")
                .to_string();
            let is_symlink = v
                .get("isSymlink")
                .and_then(Value::as_bool)
                .unwrap_or(raw_type == "symlink");
            let link_target = v
                .get("linkTarget")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
            let file_type = if raw_type == "symlink" {
                // 链接若未带目标信息，按文件处理；core 会跟随 stat 给出 directory/file
                "file".to_string()
            } else {
                raw_type
            };
            Some(SftpEntry {
                name,
                path,
                file_type,
                size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
                modify_time: v
                    .get("modifyTime")
                    .or_else(|| v.get("modify_time"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                permissions: v
                    .get("permissions")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                is_symlink,
                link_target,
            })
        })
        .collect())
}

/// 从 sftp_list_dir 返回值读取解析后的真实目录路径（如 `~` → `/home/user`）。
pub fn response_path(value: &Value, fallback: &str) -> String {
    value
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| s.trim().starts_with('/'))
        .unwrap_or(fallback)
        .to_string()
}

pub fn parent_dir(path: &str) -> String {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        None | Some(0) => "/".to_string(),
        Some(idx) => p[..idx].to_string(),
    }
}

/// 拼接远端路径（dir 为绝对路径）。
pub fn join_remote(dir: &str, name: &str) -> String {
    let dir = dir.trim_end_matches('/');
    if dir.is_empty() || dir == "/" {
        format!("/{}", name.trim_start_matches('/'))
    } else {
        format!("{}/{}", dir, name.trim_start_matches('/'))
    }
}

/// 校验用户输入的单级文件名（新建文件夹 / 重命名）。
pub fn validate_entry_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("名称不能为空".into());
    }
    if name == "." || name == ".." {
        return Err("名称不能是 . 或 ..".into());
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err("名称不能包含路径分隔符".into());
    }
    if name.chars().count() > 255 {
        return Err("名称过长".into());
    }
    Ok(name.to_string())
}

/// 下载到本地时只取文件名，避免远端 `../` 逃逸出 Lite 下载目录。
pub fn safe_download_path(download_dir: &Path, remote_path: &str, name: &str) -> PathBuf {
    let file_name = Path::new(name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "download.bin".to_string());
    let clean: String = file_name
        .chars()
        .map(|c| if c == '/' || c == '\\' || c == '\0' { '_' } else { c })
        .collect();
    let _ = remote_path;
    download_dir.join(if clean.is_empty() { "download.bin" } else { &clean })
}

/// core `SftpFile.permissions` 是 `format!("{:o}", stat.perm)` 的八进制 st_mode
/// （例如 `40755` = `0o40755` 目录、`120777` = 符号链接、`100644` = 普通文件）。
/// 转成用户可读的标准权限串 `drwxr-xr-x` / `-rw-r--r--` / `lrwxrwxrwx`。
pub fn format_permissions(raw: &str) -> String {
    let Ok(mode) = u32::from_str_radix(raw.trim(), 8) else {
        return raw.to_string();
    };
    let file_type = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let mut out = String::with_capacity(10);
    out.push(file_type);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        out.push(if bits & 4 != 0 { 'r' } else { '-' });
        out.push(if bits & 2 != 0 { 'w' } else { '-' });
        out.push(if bits & 1 != 0 {
            if mode & 0o4000 != 0 && shift == 6 { 's' }
            else if mode & 0o2000 != 0 && shift == 3 { 's' }
            else { 'x' }
        } else {
            if mode & 0o4000 != 0 && shift == 6 { 'S' }
            else if mode & 0o2000 != 0 && shift == 3 { 'S' }
            else { '-' }
        });
    }
    out
}

/// 对齐 MyXterm PERMS 列：9 位权限（去掉类型位 d/l/-）。
pub fn perms_short(raw: &str) -> String {
    let full = format_permissions(raw);
    if full.chars().count() == 10 {
        full.chars().skip(1).collect()
    } else {
        full
    }
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes < 1024u64.pow(4) {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        format!("{:.2} TB", bytes as f64 / (1024.0f64.powi(4)))
    }
}

/// 把 RFC3339 modifyTime 格式化为列表里的紧凑时间（对齐 MyXterm MODIFIED 列）。
pub fn format_modified(iso: &str, now_secs: i64) -> String {
    let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso.trim()) else {
        return "—".to_string();
    };
    let ts = dt.timestamp();
    let diff = now_secs - ts;
    if diff >= 0 {
        if diff < 60 {
            return "now".to_string();
        }
        if diff < 3600 {
            return format!("{} min", diff / 60);
        }
        if diff < 86_400 {
            return format!("{} h", diff / 3600);
        }
        if diff < 604_800 {
            return format!("{} d", diff / 86_400);
        }
    }
    let local = dt.with_timezone(&chrono::Local);
    let same_year = local.format("%Y").to_string() == chrono::Local::now().format("%Y").to_string();
    if same_year {
        local.format("%b %d").to_string()
    } else {
        local.format("%b %Y").to_string()
    }
}

/// 把原生文件选择器返回的本地路径映射为上传队列项：(本地路径, 名称, 远端路径)。
pub fn upload_items_from_paths(
    paths: Vec<PathBuf>,
    remote_dir: &str,
) -> Vec<(String, String, String)> {
    paths
        .into_iter()
        .filter_map(|p| {
            let local = p.to_string_lossy().to_string();
            let name = p.file_name()?.to_string_lossy().to_string();
            let remote = join_remote(remote_dir, &name);
            Some((local, name, remote))
        })
        .collect()
}

/// 面包屑：`/home/fufy` → [("/", "/"), ("home", "/home"), ("fufy", "/home/fufy")]。
pub fn crumbs(path: &str) -> Vec<(String, String)> {
    let normalized = path.trim();
    if normalized.is_empty() || normalized == "/" {
        return vec![("/".to_string(), "/".to_string())];
    }
    let mut out = vec![("/".to_string(), "/".to_string())];
    let mut acc = String::new();
    for seg in normalized.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
        acc.push('/');
        acc.push_str(seg);
        out.push((seg.to_string(), acc.clone()));
    }
    out
}

/// 排序文件列表：文件夹始终排在前面；key: 0 名称 / 1 大小 / 2 修改时间 / 3 权限；
/// 隐藏文件（. 开头）仅在 show_hidden 时显示。
pub fn sort_entries(
    entries: &[SftpEntry],
    key: u8,
    asc: bool,
    show_hidden: bool,
) -> Vec<SftpEntry> {
    let mut out: Vec<SftpEntry> = entries
        .iter()
        .filter(|e| show_hidden || !e.name.starts_with('.'))
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        let a_rank = if a.is_dir() { 0u8 } else { 1u8 };
        let b_rank = if b.is_dir() { 0u8 } else { 1u8 };
        let primary = a_rank.cmp(&b_rank);
        if primary != std::cmp::Ordering::Equal {
            return primary;
        }
        let ord = match key {
            1 => a.size.cmp(&b.size),
            2 => a.modify_time.cmp(&b.modify_time),
            3 => a.permissions.cmp(&b.permissions),
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        let ord = if asc { ord } else { ord.reverse() };
        ord.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_core_sftp_contract_and_hides_dot_entries() {
        let v = json!({
            "success": true,
            "path": "/home/fufy",
            "files": [
                {"name": ".", "type": "directory", "size": 0, "permissions": "40755"},
                {"name": "..", "type": "directory", "size": 0, "permissions": "40755"},
                {"name": "a.txt", "type": "file", "size": 42, "permissions": "100644",
                 "modifyTime": "2026-01-01T00:00:00+00:00", "isSymlink": false},
                {"name": "dir1", "type": "directory", "size": 0, "permissions": "40755"},
                {"name": "link", "type": "directory", "size": 12, "permissions": "120777",
                 "isSymlink": true, "linkTarget": "/etc"}
            ]
        });
        let files = parse_sftp_files(&v, response_path(&v, "/").as_str()).unwrap();
        assert_eq!(files.len(), 3, "跳过 . 与 ..");
        assert_eq!(response_path(&v, "/"), "/home/fufy");
        assert_eq!(files[0].path, "/home/fufy/a.txt");
        assert!(!files[0].is_dir());
        assert_eq!(files[0].modify_time, "2026-01-01T00:00:00+00:00");
        assert!(files[1].is_dir(), "目录 type=directory 必须识别为目录（真实合同字段 type）");
        assert!(files[2].is_symlink && files[2].link_target.as_deref() == Some("/etc"));
        assert!(parse_sftp_files(&json!({}), "/").is_err());
    }

    #[test]
    fn parent_dir_join_validate_and_safe_download_path() {
        assert_eq!(parent_dir("/home/fufy/docs"), "/home/fufy");
        assert_eq!(parent_dir("/home"), "/");
        assert_eq!(parent_dir("/"), "/");
        assert_eq!(join_remote("/", "etc"), "/etc");
        assert_eq!(join_remote("/home/fufy/", "a.txt"), "/home/fufy/a.txt");
        assert!(validate_entry_name("新文件").is_ok());
        assert!(validate_entry_name("").is_err());
        assert!(validate_entry_name("..").is_err());
        assert!(validate_entry_name("a/b").is_err());
        let p = safe_download_path(Path::new("/tmp/lite/downloads"), "/etc/../../evil", "../evil.txt");
        assert_eq!(p, PathBuf::from("/tmp/lite/downloads/evil.txt"));
    }

    #[test]
    fn sizes_posix_permissions_and_modified_labels() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.00 GB");
        assert_eq!(format_permissions("40755"), "drwxr-xr-x");
        assert_eq!(format_permissions("100644"), "-rw-r--r--");
        assert_eq!(format_permissions("120777"), "lrwxrwxrwx");
        assert_eq!(format_permissions("40700"), "drwx------");
        assert_eq!(perms_short("40755"), "rwxr-xr-x");
        assert_eq!(perms_short("100644"), "rw-r--r--");
        assert_eq!(format_permissions("bad"), "bad");
        let now = 1_767_225_600i64; // 2026-01-01T00:00:00Z
        assert_eq!(format_modified("2025-12-31T23:59:50+00:00", now), "now");
        assert_eq!(format_modified("2025-12-31T23:55:00+00:00", now), "5 min");
        assert_eq!(format_modified("2025-12-31T20:00:00+00:00", now), "4 h");
        assert_eq!(format_modified("bad", now), "—");
        assert_eq!(format_modified("", now), "—");
    }

    #[test]
    fn breadcrumbs_sort_dirs_first_hidden_and_keys() {
        assert_eq!(
            crumbs("/home/fufy"),
            vec![
                ("/".to_string(), "/".to_string()),
                ("home".to_string(), "/home".to_string()),
                ("fufy".to_string(), "/home/fufy".to_string())
            ]
        );
        assert_eq!(crumbs("/"), vec![("/".to_string(), "/".to_string())]);
        let e = |name: &str, ty: &str, size: u64, mtime: &str| SftpEntry {
            name: name.into(),
            path: format!("/d/{}", name),
            file_type: ty.into(),
            size,
            modify_time: mtime.into(),
            permissions: "".into(),
            is_symlink: false,
            link_target: None,
        };
        let entries = vec![
            e("b.log", "file", 50, "2026-01-02T00:00:00+00:00"),
            e("a.log", "file", 200, "2026-01-03T00:00:00+00:00"),
            e(".hidden", "file", 1, "2026-01-01T00:00:00+00:00"),
            e("zdir", "directory", 4096, "2026-01-01T00:00:00+00:00"),
            e("adir", "directory", 4096, "2026-01-04T00:00:00+00:00"),
        ];
        let by_name = sort_entries(&entries, 0, true, false);
        let names: Vec<&str> = by_name.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["adir", "zdir", "a.log", "b.log"], "目录在前，隐藏文件过滤");
        let by_size = sort_entries(&entries, 1, false, false);
        assert_eq!(by_size[2].name, "a.log");
        let with_hidden = sort_entries(&entries, 0, true, true);
        assert_eq!(with_hidden.len(), 5);
    }

    #[test]
    fn upload_items_map_multiple_paths_and_skip_root() {
        let items = upload_items_from_paths(
            vec![
                PathBuf::from("/tmp/upload-src/alpha.txt"),
                PathBuf::from("/tmp/other/logo.png"),
                PathBuf::from("/"),
            ],
            "/srv/app/",
        );
        assert_eq!(
            items,
            vec![
                (
                    "/tmp/upload-src/alpha.txt".to_string(),
                    "alpha.txt".to_string(),
                    "/srv/app/alpha.txt".to_string()
                ),
                (
                    "/tmp/other/logo.png".to_string(),
                    "logo.png".to_string(),
                    "/srv/app/logo.png".to_string()
                ),
            ]
        );
    }

}
