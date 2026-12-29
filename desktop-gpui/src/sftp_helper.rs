//! M6 SFTP 文件列表解析与本地保存路径安全处理（纯逻辑，可单测）。

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SftpEntry {
    pub name: String,
    pub path: String,
    pub file_type: String,
    pub size: u64,
    pub permissions: String,
}

pub fn parse_sftp_files(value: &Value, current_dir: &str) -> Result<Vec<SftpEntry>, String> {
    let arr = value
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "sftp_list_dir 返回值缺少 files 数组".to_string())?;
    let base = current_dir.trim_end_matches('/');
    Ok(arr
        .iter()
        .map(|v| {
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let path = if base.is_empty() || base == "/" {
                format!("/{}", name)
            } else {
                format!("{}/{}", base, name)
            };
            SftpEntry {
                name,
                path,
                file_type: v
                    .get("file_type")
                    .and_then(Value::as_str)
                    .unwrap_or("file")
                    .to_string(),
                size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
                permissions: v
                    .get("permissions")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            }
        })
        .collect())
}

pub fn parent_dir(path: &str) -> String {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        None | Some(0) => "/".to_string(),
        Some(idx) => p[..idx].to_string(),
    }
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

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_sftp_files_and_builds_paths() {
        let v = json!({
            "success": true,
            "files": [
                {"name": "a.txt", "file_type": "file", "size": 42, "permissions": "644"},
                {"name": "dir1", "file_type": "directory", "size": 0, "permissions": "755"}
            ]
        });
        let files = parse_sftp_files(&v, "/home/fufy").unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "/home/fufy/a.txt");
        assert_eq!(files[1].path, "/home/fufy/dir1");
        assert_eq!(files[1].file_type, "directory");
        assert!(parse_sftp_files(&json!({}), "/").is_err());
    }

    #[test]
    fn parent_dir_and_safe_download_path() {
        assert_eq!(parent_dir("/home/fufy/docs"), "/home/fufy");
        assert_eq!(parent_dir("/home"), "/");
        assert_eq!(parent_dir("/"), "/");
        let p = safe_download_path(Path::new("/tmp/lite/downloads"), "/etc/../../evil", "../evil.txt");
        assert_eq!(p, PathBuf::from("/tmp/lite/downloads/evil.txt"));
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
    }

    #[test]
    fn formats_octal_st_mode_to_rwx() {
        assert_eq!(format_permissions("40755"), "drwxr-xr-x");
        assert_eq!(format_permissions("100644"), "-rw-r--r--");
        assert_eq!(format_permissions("120777"), "lrwxrwxrwx");
        assert_eq!(format_permissions("40700"), "drwx------");
        assert_eq!(format_permissions("bad"), "bad");
    }
}
